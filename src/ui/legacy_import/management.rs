use super::*;
use clannad_remake::persistence;
use std::collections::BTreeMap;

impl Preview {
    /// Reserve free original numbers before filling gaps with displaced rows.
    pub(super) fn allocate(&mut self) {
        let mut used = self.occupied.clone();
        let mut pending = vec![];
        self.plan.rejected.clear();
        for (i, row) in self.plan.slots.iter_mut().enumerate() {
            row.target_slot = 0;
            if !self.selected.contains(&i) || !row.selectable() {
                continue;
            }
            let n = row.source_index as usize + 1;
            if used.insert(n) {
                row.target_slot = n;
            } else {
                pending.push(i);
            }
        }
        let mut gaps = (1..).filter(|i| !used.contains(i));
        for i in pending {
            self.plan.slots[i].target_slot = gaps.next().unwrap();
        }
    }
}

pub(super) fn skip_duplicates(plan: &mut ImportPlan, dir: &Path, occupied: &BTreeSet<usize>) {
    // A shared line alone cannot identify a save. The same scene can be
    // reached with different choices and route flags.
    let mut seen = BTreeSet::new();
    for n in occupied {
        let Ok((saved, _)) = persistence::read_preview(&save_files::slot_path(dir, *n)) else {
            continue;
        };
        let Some(d) = saved.direction else { continue };
        let mut local = d
            .state
            .flags
            .into_iter()
            .filter(|(k, v)| *v != 0 && legacy::tables::local_slot(k).is_some())
            .collect::<BTreeMap<_, _>>();
        if let Some(book) = legacy::tables::bookmark(&saved.node_id) {
            transfer::normalize_date(book.scene, &mut local);
        }
        seen.insert((saved.node_id, local, d.state.return_stack));
    }
    for slot in &mut plan.slots {
        let Some(id) = &slot.node_id else { continue };
        let mut local = slot.local_flags.clone();
        local.retain(|_, v| *v != 0);
        transfer::normalize_date(&slot.scene, &mut local);
        if !seen.insert((id.clone(), local, slot.return_stack.clone())) {
            slot.blocked = Some("已有相同存档".into());
            slot.node_id = None;
            slot.target_slot = 0;
        }
    }
}

impl Ui {
    pub(in crate::ui) fn legacy_import_back(&mut self) -> bool {
        let state = &mut self.legacy_import;
        if state.running() || state.motion.closing.is_some() {
            return true;
        }
        if state.undo_confirm {
            state.undo_confirm = false;
            return true;
        }
        if state.first_run || matches!(state.stage, Stage::Home) {
            return false;
        }
        let exporting = matches!(
            state.stage,
            Stage::Installation | Stage::Export(_) | Stage::Exported(..)
        );
        self.reset_legacy_import();
        self.legacy_import.home_focus = Some(exporting);
        true
    }

    pub(super) fn prepare_export(&mut self) {
        let state = &mut self.legacy_import;
        let Ok(root) = setup::normalize_path(&state.root) else {
            state.note = "请选择原版安装目录。".into();
            return;
        };
        let installation = state.original_root.clone();
        let profile = self.save_dir.clone();
        let director = self.director.clone();
        let story = self.engine.story.id.clone();
        state.input_focused = false;
        state.note.clear();
        state.stage = Stage::Preparing(std::thread::spawn(move || {
            transfer::Export::prepare(&root, installation.as_deref(), profile, &story, &director)
        }));
    }

    pub(super) fn write_export(&mut self) {
        let state = &mut self.legacy_import;
        let Ok(parent) = setup::normalize_path(&state.root) else {
            state.note = "请选择保存位置。".into();
            return;
        };
        if !matches!(&state.stage, Stage::Export(data) if data.can_write()) {
            return;
        }
        let Stage::Export(data) = std::mem::replace(&mut state.stage, Stage::Home) else {
            unreachable!()
        };
        state.input_focused = false;
        state.note.clear();
        state.stage = Stage::Writing(std::thread::spawn(move || {
            let result = data.write(&parent);
            (data, result)
        }));
    }

    pub(super) fn poll_export(&mut self) {
        let state = &mut self.legacy_import;
        let ready = match &state.stage {
            Stage::Preparing(job) => job.is_finished(),
            Stage::Writing(job) => job.is_finished(),
            _ => false,
        };
        if !ready {
            return;
        }
        let result = match std::mem::replace(&mut state.stage, Stage::Home) {
            Stage::Preparing(job) => job
                .join()
                .map_err(|_| anyhow::anyhow!("读取存档中断"))
                .and_then(|r| r)
                .map(|mut data| {
                    data.bind(&self.engine);
                    #[cfg(target_os = "horizon")]
                    {
                        state.root = display_path(&transfer::sd_destination());
                    }
                    #[cfg(not(target_os = "horizon"))]
                    state.root.clear();
                    Stage::Export(Box::new(data))
                }),
            Stage::Writing(job) => {
                job.join()
                    .map_err(|_| anyhow::anyhow!("导出中断"))
                    .map(|(data, result)| match result {
                        Ok(path) => Stage::Exported(path, data.selected.len()),
                        Err(error) => {
                            state.note = error.to_string();
                            eprintln!("无法完成导出：{error:#}");
                            Stage::Export(data)
                        }
                    })
            }
            _ => unreachable!(),
        };
        match result {
            Ok(stage) => state.stage = stage,
            Err(error) => {
                state.stage = Stage::Installation;
                state.note = format!("{error}");
                eprintln!("存档导出失败：{error:#}");
                if !has_saves(Path::new(&state.root)) {
                    state.root = state
                        .original_root
                        .as_deref()
                        .map(display_path)
                        .unwrap_or_default();
                }
            }
        }
    }
}
