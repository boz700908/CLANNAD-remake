//! A save is prepared on a private director. Only the main thread commits it,
//! after both the story and stage positions have passed validation.
use super::*;
use anyhow::{Result, ensure};
use clannad_remake::story::Snapshot;
use std::{collections::HashMap, sync::mpsc};

const ASYNC_BYTES: u64 = 128 * 1024;

struct Request {
    path: PathBuf,
    director: Director,
    aliases: HashMap<String, String>,
    story: String,
}

struct Prepared {
    saved: Snapshot,
    director: Director,
    missing: Vec<PlaybackSnapshot>,
    recovered: bool,
}

impl Request {
    fn prepare(mut self, cancelled: impl Fn() -> bool) -> Result<Prepared> {
        let (mut saved, source) = persistence::read_protected(&self.path)?;
        ensure!(saved.version == 1, "存档版本暂不支持");
        ensure!(saved.story_id == self.story, "这份存档属于另一部故事");
        ensure!(saved.history.len() <= 1000, "存档历史数据过长");
        ensure!(
            saved.direction_history.len() <= saved.history.len(),
            "演出历史长度无效"
        );
        for id in std::iter::once(&mut saved.node_id).chain(&mut saved.history) {
            if let Some(canonical) = self.aliases.get(id) {
                id.clone_from(canonical);
            }
        }
        let d = &mut self.director;
        if let Some(stage) = saved.direction.take() {
            d.restore(stage, &saved.node_id)?;
            saved.direction = Some(d.snapshot());
        } else {
            d.seek(&saved.node_id)?;
        }
        let old = std::mem::take(&mut saved.direction_history);
        saved.direction_history.reserve(old.len());
        for (id, stage) in saved.history.iter().zip(old) {
            ensure!(!cancelled(), "已取消读取");
            let stage = d.upgrade_snapshot(stage)?;
            d.validate_snapshot(&stage, id)?;
            saved.direction_history.push(stage);
        }
        if let Some(stage) = saved.direction_pending.take() {
            let stage = d.upgrade_snapshot(stage)?;
            d.validate_snapshot(&stage, &saved.node_id)?;
            saved.direction_pending = Some(stage);
        } else if saved.direction.is_some()
            && !d.is_message()
            && d.state.message.as_ref() == Some(&saved.node_id)
        {
            let mut replay = d.clone();
            replay.seek(&saved.node_id)?;
            saved.direction_pending = Some(replay.snapshot());
        }
        // Do not count reconstructed legacy history as actually visited scenes.
        let mut missing = Vec::new();
        if saved.direction_history.len() < saved.history.len() {
            let mut replay = d.clone();
            for id in &saved.history[saved.direction_history.len()..] {
                ensure!(!cancelled(), "已取消读取");
                replay.seek(id)?;
                missing.push(replay.snapshot());
            }
        }
        Ok(Prepared {
            saved,
            director: self.director,
            missing,
            recovered: source != self.path,
        })
    }
}

type Work = (Request, std::sync::Weak<()>, mpsc::Sender<Result<Prepared>>);

#[derive(Default)]
pub(super) struct Loader {
    worker: Option<mpsc::Sender<Work>>,
    pending: Option<(std::sync::Arc<()>, mpsc::Receiver<Result<Prepared>>)>,
}

impl Loader {
    fn submit(&mut self, request: Request) -> Result<()> {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel::<Work>();
            std::thread::Builder::new()
                .name("save-restore".into())
                .spawn(move || {
                    for (req, token, output) in rx {
                        let cancelled = || token.strong_count() == 0;
                        if !cancelled() {
                            let _ = output.send(req.prepare(cancelled));
                        }
                    }
                })?;
            self.worker = Some(tx);
        }
        let token = std::sync::Arc::new(());
        let (tx, rx) = mpsc::channel();
        if self
            .worker
            .as_ref()
            .unwrap()
            .send((request, std::sync::Arc::downgrade(&token), tx))
            .is_err()
        {
            self.worker = None;
            anyhow::bail!("存档读取线程已停止");
        }
        self.pending = Some((token, rx));
        Ok(())
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }
}

impl Ui {
    fn restore_request(&self, path: PathBuf) -> Request {
        let aliases = self
            .engine
            .story
            .node_aliases
            .keys()
            .filter_map(|alias| Some((alias.clone(), self.engine.node_by_id(alias)?.id.clone())))
            .collect();
        Request {
            path,
            director: self.director.clone(),
            aliases,
            story: self.engine.story.id.clone(),
        }
    }

    // Synchronous entry for startup checks and tools that inspect the result immediately.
    pub fn load(&mut self, slot: usize) {
        self.loader.cancel();
        let result = self.restore_request(self.slot(slot)).prepare(|| false);
        self.finish_load(result);
    }

    pub(super) fn load_progress(&mut self, path: PathBuf) {
        let large = path.metadata().is_ok_and(|m| m.len() >= ASYNC_BYTES)
            || path
                .with_extension("json.bak")
                .metadata()
                .is_ok_and(|m| m.len() >= ASYNC_BYTES);
        let request = self.restore_request(path);
        if large {
            match self.loader.submit(request) {
                Ok(()) => self.notify("正在读取存档…"),
                Err(e) => self.notify(format!("读取失败：{e}")),
            }
        } else {
            self.finish_load(request.prepare(|| false));
        }
    }

    pub(super) fn poll_load(&mut self) -> bool {
        let Some((_, result)) = &self.loader.pending else {
            return false;
        };
        self.last_tick = Instant::now();
        let result = match result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(_) => Err(anyhow::anyhow!("存档读取线程已停止")),
            Ok(result) => result,
        };
        self.loader.cancel();
        let before = self.view;
        self.finish_load(result);
        self.after_action(before);
        true
    }

    fn finish_load(&mut self, result: Result<Prepared>) {
        let restored = result.and_then(|mut load| {
            let saved = &mut load.saved;
            self.engine.restore_position(saved)?;
            let review = saved.review;
            self.director = load.director;
            self.timeline.journal.cursor = saved
                .timeline_visit
                .filter(|(id, _)| !review && self.timeline.journal.by_id.contains_key(id));
            if !review {
                if self.timeline.journal.cursor.is_none() {
                    self.timeline.journal.restore_slot(
                        saved,
                        &self.engine,
                        &self.archive,
                        &self.director,
                    );
                }
                self.timeline.journal.resume = self.timeline.journal.cursor.map(|c| c.0);
            }
            self.direction_history = std::mem::take(&mut saved.direction_history);
            self.direction_history.append(&mut load.missing);
            self.departure = saved
                .direction_pending
                .take()
                .or_else(|| self.director.is_message().then(|| self.director.snapshot()));
            Ok((review, load.recovered))
        });
        match restored {
            Ok((review, recovered)) => {
                self.toast = None;
                self.stop_skipping();
                self.review_mode = review;
                self.choices = Default::default();
                self.automatic = false;
                if self.director.is_story_ending() {
                    self.restore_ending_progress();
                } else {
                    self.install_story_globals();
                }
                self.navigation.clear();
                self.line_changed();
                self.last_tick = Instant::now();
                self.resume_story_view();
                if recovered {
                    self.notify("存档损坏，已从备份恢复进度");
                } else if self.view != View::Title {
                    self.notify("已回到存档位置");
                }
            }
            Err(error) => self.notify(format!("读取失败：{error}")),
        }
    }
}

#[cfg(test)]
pub(super) fn wait_for_load(ui: &mut Ui) {
    use std::time::Duration;
    let start = Instant::now();
    while ui.loader.busy() {
        ui.poll_load();
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn skipping_warms_future_art_and_only_flushes_new_read_ids() {
        let (mut ui, root) = crate::ui::tests::temporary_ui("skip-hints");
        ui.perform(Action::Jump("hill.question".into()));
        ui.review_mode = false;
        ui.reveal_all = true;
        ui.read_progress.nodes.clear();
        ui.set_skip_held(true);
        ui.record_read();
        ui.record_read();
        assert_eq!(ui.pending_read_count, 1);
        ui.set_skip_held(false);
        assert_eq!(ui.pending_read_count, 0);
        assert!(!ui.read_dirty);

        let mut d = Director::parse(
            r#"{"steps":[
            {"kind":"message","node_id":"a"},
            {"kind":"scene","resource":"BG018","portraits":["CGNG13Z"],"duration_ms":0},
            {"kind":"scene","resource":"BG018","portraits":["CGNG13Z"],"duration_ms":0},
            {"kind":"scene","resource":"KURO","duration_ms":0},
            {"kind":"scene","resource":"BG011","duration_ms":0},
            {"kind":"scene","resource":"BG031","duration_ms":0},
            {"kind":"scene","resource":"BG033","duration_ms":0},
            {"kind":"message","node_id":"b"}]}"#,
        )
        .unwrap();
        d.tick(0);
        let before = d.snapshot();
        let mut fast = Frame::default();
        fast.fast_forward = true;
        ui.lookahead.hint(&d, &mut fast);
        assert_eq!(fast.upcoming.len(), 4);
        let mut normal = Frame::default();
        ui.lookahead.hint(&d, &mut normal);
        assert_eq!(normal.upcoming.len(), 5);
        assert_eq!(fast.upcoming, normal.upcoming[..4]);
        assert_eq!(before, d.snapshot());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn large_load_can_be_cancelled_and_invalid_history_never_commits() {
        let (mut ui, root) = crate::ui::tests::temporary_ui("background-restore");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Jump("hill.question".into()));
        let mut saved = ui.engine.snapshot();
        saved.review = true;
        saved.direction = Some(ui.director.snapshot());
        saved.history = vec![saved.node_id.clone(); 256];
        saved.direction_history = vec![ui.director.snapshot(); saved.history.len()];
        persistence::write_snapshot(&ui.slot(1), &saved).unwrap();
        ui.perform(Action::Jump("chapter1.01100".into()));
        let start = ui.director.snapshot();
        ui.perform(Action::Load(1));
        assert!(ui.loader.busy());
        ui.perform(Action::Back);
        assert!(!ui.poll_load());
        assert_eq!(ui.director.snapshot(), start);
        let id = saved.history.pop().unwrap();
        saved.history.push("unknown".into());
        persistence::write_snapshot(&ui.slot(2), &saved).unwrap();
        ui.perform(Action::Load(2));
        wait_for_load(&mut ui);
        assert_eq!(ui.engine.node().id, "chapter1.01100");
        assert_eq!(ui.director.snapshot(), start);
        let started = Instant::now();
        ui.perform(Action::Load(1));
        let submit = started.elapsed();
        assert_eq!(ui.director.snapshot(), start);
        // Exercise the real application update loop, not the test-only worker
        // polling helper: a merged-out call here used to strand large saves.
        while ui.loader.busy() {
            ui.update();
            assert!(started.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(1));
        }
        eprintln!(
            "256 entries: queued in {submit:?}, restored in {:?}",
            started.elapsed()
        );
        assert_eq!(ui.engine.node().id, id);
        assert_eq!(ui.engine.history_len(), 256);
        assert_eq!(ui.direction_history.len(), 256);
        std::fs::remove_dir_all(root).unwrap();
    }
}
