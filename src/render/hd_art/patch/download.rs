//! Only public Release assets use the accelerator. Expected size and SHA-256
//! come from the separately fetched GitHub index, never from the accelerator.
use super::*;
use std::{fmt, io::Seek, time::Duration};

const PROXY: &str = "https://gh-proxy.org/";

#[derive(Debug)]
pub(crate) struct DownloadFailed(pub u32);
impl fmt::Display for DownloadFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("加速和直连均失败，请前往 GitHub 下载美术包。")
    }
}

#[derive(Debug)]
pub(super) struct WriteFailed;
impl fmt::Display for WriteFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("无法写入美术包，请检查剩余空间")
    }
}

fn agent(url: &str, timeout: u64) -> ureq::Agent {
    let proxy = url.starts_with(PROXY);
    let config = ureq::Agent::config_builder()
        .https_only(true)
        // GitHub redirects to its asset host. The proxy must serve the body
        // itself and may not redirect the client to an arbitrary host.
        .max_redirects(if proxy { 0 } else { 4 })
        .timeout_global(Some(Duration::from_secs(timeout)))
        .timeout_resolve(Some(Duration::from_secs(6)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(12)))
        .timeout_per_read(Some(Duration::from_secs(if proxy { 15 } else { 30 })))
        .build();
    ureq::Agent::new_with_config(config)
}

pub(super) fn request(url: &str) -> Result<ureq::BodyReader<'static>> {
    let response = agent(url, 600)
        .get(url)
        .header("Accept-Encoding", "identity")
        .call()?;
    ensure!(response.status() == 200, "下载服务未返回完整文件");
    Ok(response.into_body().into_reader())
}

fn release_url(revision: u32) -> String {
    let tag = format!("patch-v{VERSION}-{revision}");
    format!("https://github.com/{REPO}/releases/download/{tag}/clannad-remake-{tag}.zip")
}

// Only inspect ZIP directory metadata. Never accept a full response to a
// range request or let the accelerator decide which updates are suppressed.
pub(super) fn paths(revision: u32, size: u64) -> Result<Vec<String>> {
    let url = release_url(revision);
    let agent = agent(&url, 6);
    super::coverage::directory(size, |start, end| {
        let range = format!("{start}-{}", end - 1);
        let mut response = agent
            .get(&url)
            .header("Accept-Encoding", "identity")
            .header("Range", format!("bytes={range}"))
            .call()?;
        let expected = format!("bytes {range}/{size}");
        ensure!(
            response.status() == 206
                && response
                    .headers()
                    .get("Content-Range")
                    .is_some_and(|v| v == expected.as_str()),
            "无法读取美术包目录"
        );
        Ok(response
            .body_mut()
            .with_config()
            .limit(end - start)
            .read_to_vec()?)
    })
}

pub(super) fn fetch<R: Read>(
    output: &mut File,
    progress: &Progress,
    revision: u32,
    bytes: u64,
    sha256: &str,
    mut get: impl FnMut(&str) -> Result<R>,
) -> Result<()> {
    let url = release_url(revision);
    let mut attempt = |address: &str, output: &mut File| -> Result<()> {
        progress.advance(0, bytes)?;
        let actual = copy(get(address)?, output, bytes, progress)?;
        ensure!(actual.eq_ignore_ascii_case(sha256), "下载文件校验失败");
        Ok(())
    };
    // Never mix a partial proxy response with a direct response. A cancelled
    // operation or a local write failure must not trigger a second transfer.
    match attempt(&format!("{PROXY}{url}"), output) {
        Ok(()) => return Ok(()),
        Err(e) if e.is::<WriteFailed>() || progress.cancel.load(Ordering::Relaxed) => {
            return Err(e);
        }
        Err(_) => {}
    }
    output.set_len(0).context(WriteFailed)?;
    output.rewind().context(WriteFailed)?;
    progress.direct.store(true, Ordering::Relaxed);
    attempt(&url, output).map_err(|err| {
        if err.is::<WriteFailed>() || progress.cancel.load(Ordering::Relaxed) {
            err
        } else {
            err.context(DownloadFailed(revision))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn updates_proxy_first_then_clean_direct_download_then_manual() {
        let path = std::env::temp_dir().join(format!("art-download-{}", std::process::id()));
        let mut requests = Vec::new();
        let data = b"trusted";
        let checksum = digest(data);
        let direct = format!(
            "https://github.com/{REPO}/releases/download/patch-v{VERSION}-1/clannad-remake-patch-v{VERSION}-1.zip"
        );
        let accelerated = format!("{PROXY}{direct}");
        for proxy_data in [data.as_slice(), b"partial", b"cut", b"an oversized reply"] {
            requests.clear();
            let progress = Progress::default();
            let mut out = File::create(&path).unwrap();
            fetch(
                &mut out,
                &progress,
                1,
                data.len() as u64,
                &checksum,
                |address| {
                    requests.push(address.to_owned());
                    Ok(if address == direct {
                        data.as_slice()
                    } else {
                        proxy_data
                    })
                },
            )
            .unwrap();
            assert_eq!(fs::read(&path).unwrap(), data);
            assert_eq!(requests[0], accelerated);
            assert_eq!(progress.direct.load(Ordering::Relaxed), proxy_data != data);
            if proxy_data == data {
                assert_eq!(requests.len(), 1);
            } else {
                assert_eq!(requests.len(), 2);
                assert_eq!(requests[1], direct);
            }
        }
        requests.clear();
        let err = fetch(
            &mut File::create(&path).unwrap(),
            &Progress::default(),
            7,
            7,
            &checksum,
            |address| -> Result<&[u8]> {
                requests.push(address.to_owned());
                anyhow::bail!("unreachable")
            },
        )
        .unwrap_err();
        assert_eq!(requests.len(), 2);
        assert_eq!(err.downcast_ref::<DownloadFailed>().unwrap().0, 7);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn updates_do_not_retry_cancellation_or_write_errors() {
        let path = std::env::temp_dir().join(format!("art-cancel-{}", std::process::id()));
        let mut out = File::create(&path).unwrap();
        let progress = Progress::default();
        let mut attempts = 0;
        let err = fetch(&mut out, &progress, 1, 1, &digest(b"x"), |_| {
            attempts += 1;
            progress.cancel.store(true, Ordering::Relaxed);
            Ok(b"x".as_slice())
        })
        .unwrap_err();
        assert_eq!(attempts, 1);
        assert!(!err.is::<DownloadFailed>());
        attempts = 0;
        let err = fetch(
            &mut File::open(&path).unwrap(),
            &Progress::default(),
            1,
            1,
            &digest(b"x"),
            |_| {
                attempts += 1;
                Ok(b"x".as_slice())
            },
        )
        .unwrap_err();
        assert!(err.is::<WriteFailed>());
        assert_eq!(attempts, 1);
        fs::remove_file(path).unwrap();
    }
}
