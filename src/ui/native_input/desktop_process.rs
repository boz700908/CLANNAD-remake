//! A desktop dialog helper belongs to its pending game request.
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Output, Stdio},
    sync::Mutex,
};

#[derive(Default)]
struct State {
    cancelled: bool,
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

#[derive(Default)]
pub(super) struct Owner(Mutex<State>);

impl Owner {
    pub(super) fn cancel(&self) {
        let child = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            #[cfg(windows)]
            { state.job.take(); }
            state.child.take()
        };
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub(super) fn output(&self, command: &mut Command, input: Option<&[u8]>) -> io::Result<Output> {
        let (mut stdin, mut stdout, mut stderr) = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.cancelled { return Err(cancelled()); }
            if state.child.is_some() {
                return Err(io::Error::other("a dialog helper is already running"));
            }
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x08000000);
            }
            let mut child = command.spawn()?;
            #[cfg(windows)]
            match windows_job(&child) {
                Ok(job) => state.job = Some(job),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
            let pipes = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
            state.child = Some(child);
            pipes
        };
        // Drain both pipes while the window is open. Waiting for exit before
        // reading can deadlock on a long Unicode answer or an OS diagnostic.
        let errors = match std::thread::Builder::new().name("dialog-stderr".into()).spawn(move || {
            let mut data = Vec::new();
            stderr.read_to_end(&mut data).map(|_| data)
        }) {
            Ok(reader) => reader,
            Err(error) => { self.cancel(); return Err(error); }
        };
        let result = (|| {
            if let Some(input) = input { stdin.write_all(input)?; }
            drop(stdin);
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes)?;
            let status = loop {
                let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
                if state.cancelled { return Err(cancelled()); }
                if let Some(status) = state.child.as_mut().unwrap().try_wait()? {
                    state.child.take();
                    #[cfg(windows)]
                    { state.job.take(); }
                    break status;
                }
                drop(state);
                std::thread::sleep(std::time::Duration::from_millis(10));
            };
            let stderr = errors.join().map_err(|_| io::Error::other("dialog diagnostic reader stopped"))??;
            Ok(Output { status, stdout: bytes, stderr })
        })();
        if result.is_err() { self.cancel(); }
        result
    }
}

impl Drop for Owner {
    fn drop(&mut self) { self.cancel(); }
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the native dialog request was cancelled")
}

#[cfg(windows)]
fn windows_job(child: &Child) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    // An uninheritable kernel job also closes the helper if the host crashes;
    // a worker thread in the dying game cannot perform that cleanup itself.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() { return Err(io::Error::last_os_error()); }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe { SetInformationJobObject(raw, JobObjectExtendedLimitInformation,
        (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
        std::mem::size_of_val(&info) as u32) } == 0
        || unsafe { AssignProcessToJobObject(raw, child.as_raw_handle()) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

    fn python(script: &str) -> Command {
        let mut command = Command::new(if cfg!(windows) { "python" } else { "python3" });
        command.args(["-c", script]);
        command
    }

    #[test]
    fn unicode_answers_and_large_diagnostics_are_drained_together() {
        let answer = "中文 日本語 ".repeat(4096).into_bytes();
        let output = Owner::default().output(&mut python(
            "import sys; value=sys.stdin.buffer.read(); sys.stderr.buffer.write(b'x'*131072); sys.stderr.flush(); sys.stdout.buffer.write(value)"), Some(&answer)).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, answer);
        assert_eq!(output.stderr.len(), 131072);
    }

    #[test]
    fn cancelling_a_pending_request_closes_its_helper_and_allows_a_new_request() {
        let marker: PathBuf = std::env::temp_dir().join(format!("clannad-dialog-owner-{}.ready", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let owner = Arc::new(Owner::default());
        let worker_owner = Arc::clone(&owner);
        let mut command = python("import pathlib,sys,time; pathlib.Path(sys.argv[1]).write_text('ready'); time.sleep(30)");
        command.arg(&marker);
        let worker = std::thread::spawn(move || worker_owner.output(&mut command, None));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.exists() {
            if Instant::now() >= deadline { owner.cancel(); panic!("dialog helper never started"); }
            std::thread::sleep(Duration::from_millis(10));
        }
        let start = Instant::now();
        owner.cancel();
        assert_eq!(worker.join().unwrap().unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(start.elapsed() < Duration::from_secs(5), "cancellation waited for the helper's normal exit");
        let output = Owner::default().output(&mut python("print('reopened')"), None).unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "reopened");
        std::fs::remove_file(marker).unwrap();
    }

    #[test]
    fn cancellation_before_launch_does_not_start_a_helper() {
        let owner = Owner::default();
        owner.cancel();
        let error = owner.output(&mut Command::new("a-dialog-helper-that-does-not-exist"), None).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }
}
