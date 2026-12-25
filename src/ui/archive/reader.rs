//! One reader for the album. Replacing a request drops its receiver so a slow
//! read cannot update the next page, or hold up scrolling with stale work.
use super::*;
use std::{
    path::Path,
    sync::{Arc, Weak, mpsc},
    time::SystemTime,
};

pub(super) struct Preview {
    data: persistence::SavePreview,
    modified: Option<SystemTime>,
    backup: bool,
}

impl Preview {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let (data, source) = persistence::read_preview(path).ok()?;
        let modified = source.metadata().and_then(|m| m.modified()).ok();
        Some(Self {
            data,
            modified,
            backup: source != path,
        })
    }

    pub(super) fn card(self, ui: &Ui, slot: usize) -> Option<Card> {
        let mut card = ui.archive_card(self.data, slot, self.modified)?;
        if self.backup {
            card.saved_at = card.saved_at.replacen("保存于", "备份于", 1);
        }
        Some(card)
    }
}

pub(super) enum Event {
    Index {
        occupied: BTreeSet<usize>,
        quick: bool,
        resume: bool,
        branches: std::io::Result<Vec<PathBuf>>,
    },
    Latest(usize, Box<Preview>),
    Row(usize, Option<Box<Preview>>),
}

pub(super) enum Request {
    Open { dir: PathBuf, load: bool },
    Page(Vec<(usize, PathBuf)>),
}

impl Request {
    fn run(self, token: Weak<()>, out: mpsc::SyncSender<Event>) {
        let cancelled = || token.strong_count() == 0;
        if cancelled() {
            return;
        }
        match self {
            Self::Open { dir, load } => {
                let occupied = clannad_legacy::apply::occupied_slots(&dir);
                let mut newest = Vec::new();
                if load {
                    for &id in &occupied {
                        if cancelled() {
                            return;
                        }
                        let path = save_files::slot_path(&dir, id);
                        if let Ok(meta) = path.metadata()
                            && meta.is_file()
                        {
                            // Account saves may all have the same filesystem timestamp.
                            #[derive(Deserialize)]
                            struct Stamp {
                                #[serde(default)]
                                saved_at: Option<u64>,
                            }
                            let recorded = (meta.len() <= persistence::MAX_SAVE_BYTES)
                                .then(|| std::fs::read(&path).ok())
                                .flatten()
                                .and_then(|raw| serde_json::from_slice::<Stamp>(&raw).ok())
                                .and_then(|stamp| stamp.saved_at);
                            newest.push((std::cmp::Reverse((recorded, meta.modified().ok())), id));
                        }
                    }
                    newest.sort_unstable();
                }
                if out
                    .send(Event::Index {
                        occupied,
                        branches: if load {
                            save_files::branch_paths_in(&dir)
                        } else {
                            Ok(Vec::new())
                        },
                        quick: save_files::slot_path(&dir, 0).is_file(),
                        resume: save_files::resume_path_in(&dir).is_file(),
                    })
                    .is_err()
                {
                    return;
                }
                // Only the UI has the story catalog needed to validate a candidate.
                for (_, id) in newest {
                    if cancelled() {
                        return;
                    }
                    if let Some(data) = Preview::read(&save_files::slot_path(&dir, id))
                        && out.send(Event::Latest(id, Box::new(data))).is_err()
                    {
                        return;
                    }
                }
            }
            Self::Page(rows) => {
                for (id, path) in rows {
                    if cancelled() {
                        return;
                    }
                    let data = Preview::read(&path).map(Box::new);
                    if out.send(Event::Row(id, data)).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

type Work = (Request, Weak<()>, mpsc::SyncSender<Event>);

#[derive(Default)]
pub(super) struct Reader(Option<mpsc::Sender<Work>>);

pub(super) struct Pending {
    token: Arc<()>,
    pub events: mpsc::Receiver<Event>,
}

impl Reader {
    pub(super) fn start(&mut self, request: Request) -> Pending {
        let (out, events) = mpsc::sync_channel(2);
        let pending = Pending {
            token: Arc::new(()),
            events,
        };
        let tx = self.0.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Work>();
            if let Err(error) = std::thread::Builder::new()
                .name("archive-reader".into())
                .spawn(move || {
                    for (request, token, out) in rx {
                        request.run(token, out);
                    }
                })
            {
                eprintln!("无法启动存档预览线程：{error}");
            }
            tx
        });
        if tx
            .send((request, Arc::downgrade(&pending.token), out))
            .is_err()
        {
            self.0 = None;
        }
        pending
    }
}
