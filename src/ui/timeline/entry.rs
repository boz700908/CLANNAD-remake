//! Each open timeline has at most one route worker. Browsing prepares an
//! entry but cannot change the live director or the player's continue point.
use super::{Director, MAP, canonical_entry, visits::Visit};
use std::{
    sync::{Arc, Weak, mpsc},
    time::Instant,
};

pub(super) struct Prepared {
    pub director: Director,
    pub visit: Option<u64>,
    pub exact: bool,
}

struct Job {
    node: usize,
    bookmark: Option<(u64, String, super::PlaybackSnapshot)>,
    live: Weak<()>,
    reply: mpsc::Sender<Option<Prepared>>,
}

impl Job {
    fn run(self, source: &Director) {
        let cancelled = || self.live.strong_count() == 0;
        if cancelled() {
            return;
        }
        if let Some((id, message, stage)) = self.bookmark {
            let mut director = source.clone();
            if director
                .upgrade_snapshot(stage)
                .and_then(|saved| director.restore(saved, &message))
                .is_ok()
            {
                let _ = self.reply.send(Some(Prepared {
                    director,
                    visit: Some(id),
                    exact: true,
                }));
                return;
            }
        }
        let entry =
            canonical_entry(source, &MAP.nodes[self.node], cancelled).map(|(director, exact)| {
                Prepared {
                    director,
                    visit: None,
                    exact,
                }
            });
        let _ = self.reply.send(entry);
    }
}

struct Pending {
    node: usize,
    visit: Option<u64>,
    _live: Arc<()>,
    result: mpsc::Receiver<Option<Prepared>>,
    confirmed: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Loader {
    worker: Option<mpsc::Sender<Job>>,
    pending: Option<Pending>,
}

impl Loader {
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn confirmed(&self) -> Option<(usize, Instant)> {
        let pending = self.pending.as_ref()?;
        Some((pending.node, pending.confirmed?))
    }

    pub fn request(
        &mut self,
        node: usize,
        source: &Director,
        visit: Option<&Visit>,
        enter: bool,
    ) -> std::io::Result<()> {
        let id = visit.map(|v| v.id);
        if let Some(task) = &mut self.pending
            && (task.node, task.visit) == (node, id)
        {
            if enter {
                task.confirmed.get_or_insert_with(Instant::now);
            } else {
                task.confirmed = None;
            }
            return Ok(());
        }
        self.cancel();
        if self.worker.is_none() {
            let source = source.clone();
            let (tx, jobs) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("timeline-entry".into())
                .spawn(move || {
                    while let Ok(job) = jobs.recv() {
                        job.run(&source);
                    }
                })?;
            self.worker = Some(tx);
        }
        let live = Arc::new(());
        let (reply, result) = mpsc::channel();
        let job = Job {
            node,
            reply,
            live: Arc::downgrade(&live),
            bookmark: visit.map(|v| (v.id, v.message.clone(), v.stage.clone())),
        };
        if self.worker.as_ref().unwrap().send(job).is_err() {
            self.worker = None;
            return Err(std::io::Error::other("时间线线程已停止"));
        }
        self.pending = Some(Pending {
            node,
            visit: id,
            _live: live,
            result,
            confirmed: enter.then(Instant::now),
        });
        Ok(())
    }

    // An explicit double click or Enter is required to consume a result.
    pub fn poll(&mut self) -> Option<Result<Prepared, &'static str>> {
        self.confirmed()?;
        let ready = match self.pending.as_ref()?.result.try_recv() {
            Ok(result) => result.ok_or("无法定位这个剧情入口"),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.worker = None;
                Err("时间线线程已停止，请重新选择")
            }
        };
        self.cancel();
        Some(ready)
    }
}
