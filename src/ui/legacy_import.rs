//! The same save import dialog is available after original resource setup and in Extras.

mod management;
mod transfer;
use super::*;
use crate::audio::setup;
use clannad_legacy::apply::{self, Applied};
use clannad_legacy::plan::{self, Conflict, ImportPlan, Selection};
use clannad_remake::{legacy, legacy_cli};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Debug)]
pub enum Control {
    Import,
    Export,
    Template,
    Prepare,
    Write,
    Read,
    Global,
    All,
    Focus,
    Browse,
    Detect,
    Analyse,
    Toggle(usize),
    Edit,
    Apply,
    Undo,
    Retry,
}

enum Stage {
    Home,
    Installation,
    Preparing(std::thread::JoinHandle<anyhow::Result<transfer::Export>>),
    Export(Box<transfer::Export>),
    Writing(std::thread::JoinHandle<(Box<transfer::Export>, anyhow::Result<PathBuf>)>),
    Exported(PathBuf, usize),
    Editing,
    Preview(Box<Preview>),
    Running(Box<Run>),
    Done {
        failures: Vec<(u32, String)>,
        scroll: usize,
    },
}

struct Preview {
    plan: ImportPlan,
    selected: BTreeSet<usize>,
    occupied: BTreeSet<usize>,
    scroll: usize,
    focused: Option<usize>,
    save_root: String,
    stats: Option<PathBuf>,
    retry: bool,
}

impl Preview {
    fn toggle(&mut self, index: usize) {
        if self
            .plan
            .slots
            .get(index)
            .is_some_and(|slot| slot.selectable())
            && !self.selected.remove(&index)
        {
            self.selected.insert(index);
        }
        self.allocate();
    }

    fn selection_valid(&self) -> bool {
        self.selected
            .iter()
            .all(|index| self.plan.slots[*index].importable())
    }

    fn scroll(&mut self, delta: isize) {
        scroll_list(&mut self.scroll, self.plan.slots.len(), delta);
    }

    fn focus_row(&mut self, delta: isize) {
        focus_list_row(
            &mut self.focused,
            &mut self.scroll,
            self.plan.slots.len(),
            delta,
        );
    }
}

struct Run {
    preview: Box<Preview>,
    applied: Applied,
    queue: VecDeque<usize>,
    director: clannad_remake::direction::Director,
}

pub struct State {
    original_root: Option<PathBuf>,
    root: String,
    stage: Stage,
    note: String,
    first_run: bool,
    undo: Option<apply::Undo>,
    undo_confirm: bool,
    include_read: bool,
    include_global: bool,
    input_focused: bool,
    #[cfg(target_os = "android")]
    picker: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            original_root: None,
            root: String::new(),
            stage: Stage::Home,
            undo: None,
            undo_confirm: false,
            include_read: true,
            include_global: true,
            note: String::new(),
            first_run: false,
            input_focused: false,
            #[cfg(target_os = "android")]
            picker: false,
        }
    }
}

impl State {
    pub(super) fn native_window_open(&self) -> bool {
        #[cfg(target_os = "android")]
        { self.picker }
        #[cfg(not(target_os = "android"))]
        { false }
    }
    fn path_title(&self) -> &'static str {
        match self.stage {
            Stage::Installation => "选择原版存档来源",
            Stage::Export(_) => "导出存档",
            _ => "游戏存档导入",
        }
    }
    fn path_label(&self) -> &'static str {
        match self.stage {
            Stage::Installation => "游戏或存档目录",
            Stage::Export(_) => "保存位置",
            _ => "原存档位置",
        }
    }
    pub(super) fn running(&self) -> bool {
        matches!(
            self.stage,
            Stage::Running(_) | Stage::Preparing(_) | Stage::Writing(_)
        )
    }
}

const INK: [u8; 4] = [35, 65, 53, 255];
const MUTED: [u8; 4] = [82, 108, 95, 255];
const ACCENT: [u8; 4] = [49, 93, 69, 255];
const BORDER: [u8; 4] = [202, 215, 200, 255];
const ROW_HEIGHT: f32 = 38.;
const VISIBLE_ROWS: usize = 5;
const PLAN_ROWS: Rect = [267., 291., 746., ROW_HEIGHT * VISIBLE_ROWS as f32];
const FAILURE_ROWS: Rect = [267., 263., 746., ROW_HEIGHT * VISIBLE_ROWS as f32];
fn focus_list_row(focus: &mut Option<usize>, scroll: &mut usize, count: usize, delta: isize) {
    if count == 0 {
        return;
    }
    let index = focus
        .map_or(*scroll, |index| index.saturating_add_signed(delta))
        .min(count - 1);
    *focus = Some(index);
    *scroll = (*scroll)
        .min(index)
        .max((index + 1).saturating_sub(VISIBLE_ROWS));
}

fn scroll_list(scroll: &mut usize, count: usize, delta: isize) {
    *scroll = scroll
        .saturating_add_signed(delta)
        .min(count.saturating_sub(VISIBLE_ROWS));
}

impl Ui {
    pub(super) fn native_legacy_path(&self) -> String {
        self.legacy_import.root.clone()
    }
    pub(super) fn native_legacy_field(&self) -> (&'static str, &'static str) {
        (
            self.legacy_import.path_title(),
            self.legacy_import.path_label(),
        )
    }
    pub(super) fn accessibility_legacy_toggle(&self, control: &Control) -> Option<bool> {
        match control {
            Control::Global => Some(self.legacy_import.include_global),
            Control::Read => Some(match &self.legacy_import.stage {
                Stage::Export(data) => data.read,
                _ => self.legacy_import.include_read,
            }),
            _ => None,
        }
    }
    pub(super) fn apply_native_legacy_path(&mut self, value: String) {
        if matches!(
            self.legacy_import.stage,
            Stage::Editing | Stage::Installation | Stage::Export(_)
        ) {
            self.legacy_import.root = value;
            self.legacy_import.note.clear();
            self.legacy_import.input_focused = false;
        }
    }
    pub(super) fn accessibility_legacy_reveal(&mut self, id: &str) {
        match &mut self.legacy_import.stage {
            Stage::Export(data) => {
                if let Some(index) = id
                    .strip_prefix("transfer/slot/")
                    .and_then(|id| id.parse::<usize>().ok())
                    .filter(|index| *index < data.rows.len())
                {
                    data.focus = Some(index);
                    focus_list_row(&mut data.focus, &mut data.scroll, data.rows.len(), 0);
                }
            }
            Stage::Preview(preview) => {
                if let Some(index) = id
                    .strip_prefix("import/slot/")
                    .and_then(|id| id.parse::<u32>().ok())
                    .and_then(|number| {
                        preview
                            .plan
                            .slots
                            .iter()
                            .position(|slot| slot.source_index == number)
                    })
                {
                    preview.focused = Some(index);
                    preview.focus_row(0);
                }
            }
            Stage::Done { failures, scroll } => {
                if let Some(index) = id
                    .strip_prefix("screen/text/import.failure.")
                    .and_then(|id| id.parse::<u32>().ok())
                    .and_then(|number| failures.iter().position(|(source, _)| *source == number))
                {
                    let mut focus = Some(index);
                    focus_list_row(&mut focus, scroll, failures.len(), 0);
                }
            }
            _ => {}
        }
    }
    pub(super) fn accessibility_legacy_row_key(&mut self, id: &str, key: &Key) -> Option<String> {
        let delta = match key {
            Key::Named(NamedKey::ArrowUp) => -1,
            Key::Named(NamedKey::ArrowDown) => 1,
            _ => return None,
        };
        match &mut self.legacy_import.stage {
            Stage::Export(data) => {
                let at = id.strip_prefix("transfer/slot/")?.parse::<usize>().ok()?;
                if at >= data.rows.len()
                    || (delta < 0 && at == 0)
                    || (delta > 0 && at + 1 == data.rows.len())
                {
                    return None;
                }
                data.focus = Some(at);
                focus_list_row(&mut data.focus, &mut data.scroll, data.rows.len(), delta);
                Some(format!("transfer/slot/{}", data.focus?))
            }
            Stage::Preview(preview) => {
                let number = id.strip_prefix("import/slot/")?.parse::<u32>().ok()?;
                let at = preview
                    .plan
                    .slots
                    .iter()
                    .position(|slot| slot.source_index == number)?;
                if (delta < 0 && at == 0) || (delta > 0 && at + 1 == preview.plan.slots.len()) {
                    return None;
                }
                preview.focused = Some(at);
                preview.focus_row(delta);
                Some(format!(
                    "import/slot/{}",
                    preview.plan.slots[preview.focused?].source_index
                ))
            }
            Stage::Done { failures, scroll } => {
                let number = id
                    .strip_prefix("screen/text/import.failure.")?
                    .parse::<u32>()
                    .ok()?;
                let at = failures.iter().position(|(source, _)| *source == number)?;
                if (delta < 0 && at == 0) || (delta > 0 && at + 1 == failures.len()) {
                    return None;
                }
                let mut focus = Some(at);
                focus_list_row(&mut focus, scroll, failures.len(), delta);
                Some(format!("screen/text/import.failure.{}", failures[focus?].0))
            }
            _ => None,
        }
    }
    pub(super) fn accessibility_legacy_editing(&self) -> bool {
        self.view == View::LegacyImport
            && self.legacy_import.input_focused
            && matches!(self.legacy_import.stage, Stage::Editing)
    }
    pub(super) fn accessibility_legacy_blur(&mut self) {
        self.legacy_import.input_focused = false;
    }
    pub(crate) fn legacy_import_source(&mut self, root: &Path) {
        if root.join(legacy::ENGINE_EXE).is_file() || is_document_tree(root) {
            self.legacy_import.original_root = Some(root.to_path_buf());
        }
    }

    pub(crate) fn offer_legacy_import(&mut self) {
        self.reset_legacy_import();
        self.legacy_import.first_run = true;
        self.legacy_import.stage = Stage::Editing;
        self.perform(Action::Open(View::LegacyImport));
    }

    pub(super) fn reset_legacy_import(&mut self) {
        let state = &mut self.legacy_import;
        state.root = state
            .original_root
            .as_deref()
            .map(display_path)
            .unwrap_or_default();
        state.stage = Stage::Home;
        state.undo = None;
        state.undo_confirm = false;
        state.include_read = true;
        state.include_global = true;
        state.note.clear();
        state.first_run = false;
        state.input_focused = false;
        #[cfg(target_os = "android")]
        {
            state.picker = false;
        }
    }

    pub(super) fn legacy_import_control(&mut self, control: Control) -> Signal {
        if !self.legacy_import.running()
            && matches!(control, Control::Focus)
            && self.native_input_action(&Action::LegacyImport(Control::Focus))
        {
            return Signal::None;
        }
        let state = &mut self.legacy_import;
        if state.running() {
            return Signal::None;
        }
        match control {
            Control::Import => {
                self.reset_legacy_import();
                self.legacy_import.stage = Stage::Editing;
            }
            Control::Export => {
                self.reset_legacy_import();
                self.legacy_import.stage = Stage::Installation;
                if !self.legacy_import.root.is_empty() {
                    self.prepare_export();
                }
            }
            Control::Template => {
                state.stage = Stage::Installation;
                state.root.clear();
                state.note = "可选其他设备的原版存档目录，或先在原版普通对白处保存一次。".into();
                state.input_focused = false;
            }
            Control::Prepare => self.prepare_export(),
            Control::Write => self.write_export(),
            Control::Read => match &mut state.stage {
                Stage::Export(data) if data.read_available => data.read = !data.read,
                Stage::Preview(_) => state.include_read = !state.include_read,
                _ => {}
            },
            Control::Global => state.include_global = !state.include_global,
            Control::All => match &mut state.stage {
                Stage::Export(data) => {
                    if data.selected.is_empty() {
                        data.selected = data
                            .rows
                            .iter()
                            .enumerate()
                            .filter(|(_, row)| row.data.is_ok())
                            .map(|(i, _)| i)
                            .collect()
                    } else {
                        data.selected.clear()
                    }
                }
                Stage::Preview(p) => {
                    if p.selected.is_empty() {
                        p.selected = p
                            .plan
                            .slots
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| s.selectable())
                            .map(|(i, _)| i)
                            .collect()
                    } else {
                        p.selected.clear()
                    }
                    p.allocate();
                }
                _ => {}
            },
            Control::Focus => state.input_focused = true,
            Control::Browse => {
                #[cfg(target_os = "android")]
                if !state.picker {
                    match android::choose(matches!(state.stage, Stage::Export(_))) {
                        Ok(()) => state.picker = true,
                        Err(error) => state.note = error.to_string(),
                    }
                }
                #[cfg(not(target_os = "android"))]
                {
                    state.input_focused = true;
                }
            }
            Control::Detect => {
                if let Some(root) = state
                    .original_root
                    .as_deref()
                    .filter(|root| has_saves(root) || is_document_tree(root))
                {
                    state.root = display_path(root);
                    state.note.clear();
                } else {
                    state.note = "请选择含有原版程序和存档的游戏文件夹。".into();
                }
            }
            Control::Toggle(index) => {
                if let Stage::Export(data) = &mut state.stage {
                    data.toggle(index);
                }
                if let Stage::Preview(preview) = &mut state.stage {
                    preview.toggle(index);
                    state.note = if preview.selection_valid() {
                        String::new()
                    } else {
                        "所选存档无法分配档位，请重新检查。".into()
                    };
                }
            }
            Control::Edit => {
                state.stage = Stage::Editing;
                state.note.clear();
                state.input_focused = false;
            }
            Control::Analyse => self.legacy_import_analyse(Selection::All),
            Control::Retry => {
                if let Stage::Done { failures, .. } = &state.stage {
                    let slots = failures.iter().map(|(index, _)| *index).collect();
                    self.legacy_import_analyse(Selection::Slots(slots));
                }
            }
            Control::Undo => {
                if !matches!(state.stage, Stage::Done { .. }) {
                    return Signal::None;
                }
                if let Some(undo) = &state.undo {
                    if !state.undo_confirm {
                        state.note = "撤销后会移除本次导入的档位，恢复导入前的进度。".into();
                        state.undo_confirm = true;
                    } else if let Err(e) = undo.restore() {
                        state.note = format!("无法撤销：{e}");
                    } else {
                        state.undo = None;
                        state.stage = Stage::Done {
                            failures: vec![],
                            scroll: 0,
                        };
                        state.note = "已恢复导入前的本机存档和进度。".into();
                        self.reload_imported_progress();
                    }
                }
            }
            Control::Apply => self.legacy_import_apply(),
        }
        self.accessibility_update_suspension();
        self.accessibility_update_suspension();
        Signal::None
    }

    pub(super) fn legacy_import_key(&mut self, key: &Key) -> Option<Signal> {
        use NamedKey::{
            ArrowDown, ArrowUp, Backspace, Enter, Escape, PageDown, PageUp, Space, Tab,
        };
        let ctrl = self.settings_ctrl();
        if matches!(
            self.legacy_import.stage,
            Stage::Editing | Stage::Installation | Stage::Export(_)
        ) && (matches!(key, Key::Named(Tab))
            || (ctrl && matches!(key,Key::Character(text) if text.eq_ignore_ascii_case("v"))))
            && self.native_input_action(&Action::LegacyImport(Control::Focus))
        {
            return Some(Signal::None);
        }
        let state = &mut self.legacy_import;
        if state.running() {
            return Some(Signal::None);
        }
        if matches!(key, Key::Named(Escape)) {
            return Some(self.perform(Action::Back));
        }
        match &mut state.stage {
            Stage::Home => match key {
                Key::Named(Enter) => return Some(self.legacy_import_control(Control::Import)),
                Key::Character(s) if s.eq_ignore_ascii_case("e") => {
                    return Some(self.legacy_import_control(Control::Export));
                }
                _ => {}
            },
            Stage::Export(data) if !state.input_focused => match key {
                Key::Named(Enter) => self.write_export(),
                Key::Named(Tab) => state.input_focused = true,
                Key::Named(ArrowUp | ArrowDown) if !data.rows.is_empty() => {
                    let delta = if matches!(key, Key::Named(ArrowDown)) {
                        1
                    } else {
                        -1
                    };
                    let i = data
                        .focus
                        .map_or(data.scroll, |n| n.saturating_add_signed(delta))
                        .min(data.rows.len() - 1);
                    data.focus = Some(i);
                    data.scroll = data.scroll.min(i).max((i + 1).saturating_sub(VISIBLE_ROWS));
                }
                Key::Named(Space) => {
                    if let Some(i) = data.focus {
                        data.toggle(i);
                    }
                }
                Key::Character(s) if ctrl && s.eq_ignore_ascii_case("v") => {
                    if let Ok(path) = clipboard_text() {
                        state.root = path.trim().to_owned();
                        state.input_focused = true;
                    }
                }
                _ => {}
            },
            Stage::Exported(..) if matches!(key, Key::Named(Enter)) => {
                return Some(self.perform(Action::Back));
            }
            Stage::Editing | Stage::Installation | Stage::Export(_) => match key {
                Key::Named(Enter) => match state.stage {
                    Stage::Installation => self.prepare_export(),
                    Stage::Export(_) => state.input_focused = false,
                    _ => self.legacy_import_analyse(Selection::All),
                },
                Key::Named(Tab) => state.input_focused = !state.input_focused,
                Key::Named(Backspace) if state.input_focused => {
                    if ctrl {
                        state.root.clear();
                    } else {
                        state.root.pop();
                    }
                    state.note.clear();
                }
                Key::Character(text) if ctrl && text.eq_ignore_ascii_case("v") => {
                    match clipboard_text() {
                        Ok(pasted) => {
                            state.root =
                                pasted.trim().chars().filter(|c| !c.is_control()).collect();
                            state.input_focused = true;
                            state.note.clear();
                        }
                        Err(error) => state.note = format!("无法读取剪贴板：{error}"),
                    }
                }
                Key::Character(text) if state.input_focused && !ctrl => {
                    state.root.extend(text.chars().filter(|c| !c.is_control()));
                    state.note.clear();
                }
                _ => {}
            },
            Stage::Preview(preview) => match key {
                Key::Named(Enter) => self.legacy_import_apply(),
                Key::Named(ArrowDown) => preview.focus_row(1),
                Key::Named(ArrowUp) => preview.focus_row(-1),
                Key::Named(PageDown) => preview.scroll(VISIBLE_ROWS as isize),
                Key::Named(PageUp) => preview.scroll(-(VISIBLE_ROWS as isize)),
                Key::Named(Space) => {
                    if let Some(index) = preview.focused {
                        preview.toggle(index);
                        state.note = if preview.selection_valid() {
                            String::new()
                        } else {
                            "所选存档无法分配档位，请重新检查。".into()
                        };
                    }
                }
                _ => {}
            },
            Stage::Done { failures, scroll } => match key {
                Key::Named(Enter) => return Some(self.perform(Action::Back)),
                Key::Named(ArrowDown) => scroll_list(scroll, failures.len(), 1),
                Key::Named(ArrowUp) => scroll_list(scroll, failures.len(), -1),
                _ => {}
            },
            _ => {}
        }
        Some(Signal::None)
    }

    fn legacy_import_analyse(&mut self, selection: Selection) {
        let retry = matches!(selection, Selection::Slots(_));
        let state = &mut self.legacy_import;
        let result = (|| {
            let root =
                crate::audio::setup::normalize_path(&state.root).map_err(anyhow::Error::msg)?;
            #[cfg(target_os = "android")]
            let staged = is_document_tree(&root)
                .then(|| android::copy_source(&root, state.original_root.as_deref(), false))
                .transpose()?;
            #[cfg(target_os = "android")]
            let root = staged
                .as_ref()
                .map_or(root.as_path(), |(copy, _)| copy.path());
            let source =
                legacy::Source::open_with_installation(&root, state.original_root.as_deref())?;
            let mut snapshot = legacy::Snapshot::from_source(source, None)?;
            legacy_cli::protect_source(&snapshot.source, &self.save_dir)?;
            let installed =
                snapshot.source.save_dir.parent() == Some(snapshot.source.root.as_path());
            let stats = installed
                .then(|| find_stats(&snapshot.source.root))
                .flatten()
                .and_then(|path| {
                    snapshot.steam = legacy::steam::Stats::read(&path).ok();
                    snapshot.steam.as_ref().map(|_| path)
                });
            let occupied = apply::occupied_slots(&self.save_dir);
            let mut plan = plan::build(&snapshot, &selection, Conflict::Append, &occupied)?;
            management::skip_duplicates(&mut plan, &self.save_dir, &occupied);
            if retry {
                plan.progress = Default::default();
            }
            let selected = plan
                .slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.importable())
                .map(|(index, _)| index)
                .collect();
            let mut result = Preview {
                plan,
                selected,
                occupied,
                scroll: 0,
                focused: None,
                save_root: snapshot
                    .source
                    .save_dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                stats,
                retry,
            };
            result.allocate();
            Ok::<_, anyhow::Error>(result)
        })();
        match result {
            Ok(preview) => {
                state.note.clear();
                state.stage = Stage::Preview(Box::new(preview));
            }
            Err(error) => state.note = format!("无法读取原版存档：{error}"),
        }
    }

    fn legacy_import_apply(&mut self) {
        let state = &mut self.legacy_import;
        let Stage::Preview(preview) = &mut state.stage else {
            return;
        };
        if !preview.selection_valid() {
            state.note = "所选存档无法分配档位，请重新检查。".into();
            return;
        }
        let with_read = state.include_read && !preview.plan.progress.read_nodes.is_empty();
        if preview.selected.is_empty() && (preview.retry || !state.include_global && !with_read) {
            return;
        }
        let undo = match apply::Undo::capture(&self.save_dir, &preview.plan) {
            Ok(undo) => undo,
            Err(error) => {
                state.note = format!("无法备份当前进度：{error}");
                return;
            }
        };
        let applied = if preview.retry || !state.include_global && !with_read {
            if preview.selected.is_empty() {
                return;
            }
            preview.plan.progress = Default::default();
            Applied::default()
        } else {
            let mut partial = preview.plan.progress.clone();
            if !state.include_global {
                partial = plan::PlanProgress {
                    read_nodes: partial.read_nodes,
                    ..Default::default()
                };
            }
            if !with_read {
                partial.read_nodes.clear();
                partial.read_bits = 0;
                partial.read_scenes = 0;
            }
            let incoming = ImportPlan {
                progress: partial,
                ..Default::default()
            };
            match apply::apply_progress(&incoming, &self.save_dir) {
                Ok(applied) => {
                    preview.plan.progress = incoming.progress;
                    applied
                }
                Err(error) => {
                    state.note = format!("导入进度失败：{error:#}");
                    return;
                }
            }
        };
        let Stage::Preview(preview) = std::mem::replace(&mut state.stage, Stage::Editing) else {
            unreachable!()
        };
        state.note.clear();
        state.undo = Some(undo);
        state.undo_confirm = false;
        state.stage = Stage::Running(Box::new(Run {
            queue: preview.selected.iter().copied().collect(),
            applied,
            preview,
            director: self.director.clone(),
        }));
    }

    pub(super) fn legacy_import_list_hit(&self, pointer: (f32, f32)) -> bool {
        match self.legacy_import.stage {
            Stage::Export(_) => contains(management::EXPORT_ROWS, pointer),
            Stage::Preview(_) => contains(PLAN_ROWS, pointer),
            Stage::Done { ref failures, .. } => {
                !failures.is_empty() && contains(FAILURE_ROWS, pointer)
            }
            _ => false,
        }
    }

    pub(super) fn legacy_import_wheel(&mut self, y: f32) {
        if y == 0. {
            return;
        }
        let delta = if y > 0. { -1 } else { 1 };
        match &mut self.legacy_import.stage {
            Stage::Export(data) => scroll_list(&mut data.scroll, data.rows.len(), delta),
            Stage::Preview(preview) if contains(PLAN_ROWS, self.cursor) => preview.scroll(delta),
            Stage::Done { failures, scroll } if contains(FAILURE_ROWS, self.cursor) => {
                scroll_list(scroll, failures.len(), delta);
            }
            _ => {}
        }
    }

    pub(super) fn legacy_import_tick(&mut self) {
        self.poll_export();
        let state = &mut self.legacy_import;
        #[cfg(target_os = "android")]
        if state.picker
            && let Some(result) = android::picked()
        {
            state.picker = false;
            if matches!(
                state.stage,
                Stage::Editing | Stage::Installation | Stage::Export(_)
            ) {
                match result {
                    Ok(Some(uri)) => {
                        state.root = display_path(&uri);
                        state.note.clear();
                    }
                    Ok(None) => {}
                    Err(error) => state.note = error,
                }
            }
        }
        let Stage::Running(run) = &mut state.stage else {
            return;
        };
        if let Some(index) = run.queue.pop_front() {
            let slot = &run.preview.plan.slots[index];
            let result = (|| {
                let bookmark = legacy::slots::slot_snapshot(&self.engine, &mut run.director, slot)?;
                legacy::slots::write_slot(&self.save_dir, slot.target_slot, &bookmark)
            })();
            match result {
                Ok(true) => run.applied.slots.push(slot.target_slot),
                Ok(false) => run
                    .applied
                    .skipped
                    .push((slot.source_index, "目标档位已被占用".into())),
                Err(error) => run
                    .applied
                    .skipped
                    .push((slot.source_index, error.to_string())),
            }
            return;
        }
        let written = run.applied.slots.len();
        let failed = run.applied.skipped.len();
        let achievements = run.preview.plan.progress.achievements.len();
        let cg = run.preview.plan.progress.cg.len();
        state.note = if run.preview.retry {
            format!("已导入 {written} 个存档。")
        } else {
            format!("已导入 {written} 个存档、{achievements} 项成就和 {cg} 张 CG。")
        };
        if failed > 0 {
            state.note.push_str(&format!(" {failed} 个存档导入失败。"));
        }
        if let Err(error) = apply::write_manifest(
            &run.preview.plan,
            &run.applied,
            &self.save_dir,
            &run.preview.save_root,
            run.preview.stats.as_deref().and_then(Path::to_str),
            &legacy_cli::now_stamp(),
        ) {
            eprintln!("无法保存导入清单：{error}");
        }
        if let Some(undo) = &mut state.undo
            && let Err(error) = undo.finish(&run.applied)
        {
            state.undo = None;
            state.note.push_str(&format!(" 无法启用撤销：{error}"));
        }
        state.stage = Stage::Done {
            failures: std::mem::take(&mut run.applied.skipped),
            scroll: 0,
        };
        self.reload_imported_progress();
    }

    fn reload_imported_progress(&mut self) {
        self.story_progress = super::progress::load(&self.story_progress_path, &self.director);
        self.achievements = achievements::State::load(&self.save_dir, &self.story_progress);
        self.music_room = music_room::State::load(&self.save_dir);
        self.cg_gallery = cg_gallery::State::load(&self.save_dir);
        self.read_progress = crate::settings::read_json(&self.read_progress_path)
            .unwrap_or_else(|error| {
                eprintln!("无法重新读取已读记录：{error}");
                None
            })
            .unwrap_or_default();
        self.install_story_globals();
    }
}

fn has_saves(root: &Path) -> bool {
    root.join(legacy::ENGINE_EXE).is_file()
        && legacy::SAVE_DIRS
            .iter()
            .any(|dir| root.join(dir).join("global.sav").is_file())
}

fn find_stats(root: &Path) -> Option<PathBuf> {
    // Attach a timestamp only when the Steam statistics belong to a single account.
    let mut matches = root
        .ancestors()
        .take(6)
        .filter_map(|path| std::fs::read_dir(path.join("appcache/stats")).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("UserGameStats_") && name.ends_with("_324160.bin")
        });
    let path = matches.next()?.path();
    matches.next().is_none().then_some(path)
}
/// `canonicalize` on Windows returns `\\?\D:\...`; strip it for display and reuse.
fn strip_verbatim(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    text.to_string()
}

fn display_path(path: &std::path::Path) -> String {
    strip_verbatim(&path.display().to_string())
}

fn clipboard_text() -> Result<String, String> {
    Err("请使用系统选择器选择文件夹。".into())
}

fn is_document_tree(path: &Path) -> bool {
    cfg!(target_os = "android")
        && path
            .to_str()
            .is_some_and(|path| path.starts_with("content://"))
}

#[cfg(target_os = "android")]
mod android;

impl Ui {
    pub(super) fn draw_legacy_import(&mut self, f: &mut Frame) {
        if self.draw_management(f) {
            return;
        }
        if self.navigation.last() == Some(&View::Extras) {
            self.draw_extras(f);
        } else {
            self.draw_title_background(f);
            self.title_layers(f, 1., 1., false);
        }
        self.buttons.clear();
        let state = &self.legacy_import;
        let buttons = &mut self.buttons;
        let cursor = self.cursor;
        let footer_y = match state.stage {
            Stage::Editing | Stage::Installation => 372.,
            Stage::Preview(_) => 558.,
            Stage::Done { ref failures, .. } if !failures.is_empty() => 470.,
            _ => 284.,
        };
        paper_card(f, 64., footer_y - 64. + 80.);
        label(
            f,
            "import.heading",
            state.path_title(),
            [298., 95., 714., 46.],
            29.,
            INK,
            true,
        );
        label(
            f,
            "import.intro",
            if matches!(state.stage, Stage::Installation) {
                "选择 Steam 中文版目录，或使用其他设备的 savedata_zh 提供存档格式。"
            } else if state.first_run && !state.root.is_empty() {
                "已沿用刚才选择的原版游戏目录，可以继续导入存档。"
            } else {
                "选择原版安装目录，或从其他设备带来的 savedata_zh 文件夹。"
            },
            [298., 150., 714., 30.],
            16.,
            MUTED,
            false,
        );

        let (note, secondary, primary) = match &state.stage {
            Stage::Editing | Stage::Installation => {
                label(
                    f,
                    "import.source",
                    state.path_label(),
                    [298., 191., 180., 27.],
                    14.,
                    INK,
                    false,
                );
                import_button(
                    f,
                    buttons,
                    cursor,
                    "import.detect",
                    "自动查找",
                    [927., 186., 84., 32.],
                    Action::LegacyImport(Control::Detect),
                    false,
                );
                let field = [298., 220., 714., 56.];
                f.rect(field, [0.973, 0.980, 0.965, 1.]);
                outline(f, field, if state.input_focused { ACCENT } else { BORDER });
                let input = [299., 221., 573., 54.];
                let placeholder = state.root.is_empty();
                let path = if placeholder {
                    "选择原版安装目录或存档文件夹".to_owned()
                } else {
                    field_tail(&state.root)
                };
                label(
                    f,
                    "import.path",
                    &path,
                    [312., 235., 547., 28.],
                    16.,
                    if placeholder { MUTED } else { INK },
                    false,
                );
                path_input(
                    f,
                    buttons,
                    "import/source",
                    input,
                    ["import.source", "import.path"],
                );
                f.rect([873., 221., 138., 54.], [0.937, 0.957, 0.922, 1.]);
                import_button(
                    f,
                    buttons,
                    cursor,
                    "import.browse",
                    "选择文件夹",
                    [873., 220., 139., 56.],
                    Action::LegacyImport(Control::Browse),
                    false,
                );
                label(
                    f,
                    "import.source_hint",
                    "程序默认会在游戏安装目录内查找 savedata_zh 或 SAVEDATA，也可直接选择该文件夹。",
                    [298., 286., 714., 30.],
                    14.,
                    MUTED,
                    false,
                );
                (
                    if state.first_run {
                        "也可稍后从 Extras 导入。".to_owned()
                    } else {
                        "原版存档仅用于读取。".to_owned()
                    },
                    Some((
                        if state.first_run {
                            "暂时跳过"
                        } else {
                            "取消"
                        },
                        Action::Back,
                    )),
                    Some(if matches!(state.stage, Stage::Installation) {
                        ("预览导出", Action::LegacyImport(Control::Prepare))
                    } else {
                        ("预览导入", Action::LegacyImport(Control::Analyse))
                    }),
                )
            }
            Stage::Preview(preview) => {
                draw_preview(
                    f,
                    buttons,
                    cursor,
                    preview,
                    state.note.is_empty(),
                    state.include_global,
                    state.include_read,
                );
                import_button(
                    f,
                    buttons,
                    cursor,
                    "import.return",
                    "‹  返回修改",
                    [267., footer_y + 15., 107., 46.],
                    Action::LegacyImport(Control::Edit),
                    false,
                );
                (
                    String::new(),
                    Some((
                        if state.first_run {
                            "暂时跳过"
                        } else {
                            "取消"
                        },
                        Action::Back,
                    )),
                    (preview.selection_valid()
                        && (!preview.selected.is_empty()
                            || !preview.retry
                                && (state.include_global
                                    || state.include_read
                                        && !preview.plan.progress.read_nodes.is_empty())))
                    .then_some((
                        if preview.selected.is_empty() {
                            "仅导入进度"
                        } else {
                            "确认导入"
                        },
                        Action::LegacyImport(Control::Apply),
                    )),
                )
            }
            Stage::Running(run) => (
                format!(
                    "正在导入存档 {}/{}",
                    run.preview.selected.len() - run.queue.len(),
                    run.preview.selected.len()
                ),
                None,
                None,
            ),
            Stage::Done { failures, scroll } => {
                if state.undo.is_some() {
                    import_button(
                        f,
                        buttons,
                        cursor,
                        "import.undo",
                        if state.undo_confirm {
                            "确认撤销"
                        } else {
                            "撤销本次导入"
                        },
                        [267., footer_y + 15., 156., 46.],
                        Action::LegacyImport(Control::Undo),
                        false,
                    );
                }
                if !failures.is_empty() {
                    draw_failures(f, failures, *scroll);
                }
                (
                    String::new(),
                    (!failures.is_empty())
                        .then_some(("重试失败项", Action::LegacyImport(Control::Retry))),
                    Some(("完成", Action::Back)),
                )
            }
            _ => unreachable!(),
        };
        if !state.note.is_empty() {
            label(
                f,
                "import.feedback",
                &state.note,
                [
                    267.,
                    if matches!(&state.stage, Stage::Done { failures, .. } if !failures.is_empty())
                    {
                        198.
                    } else {
                        footer_y - 47.
                    },
                    746.,
                    43.,
                ],
                14.,
                INK,
                false,
            );
            f.announce_last_text();
        }
        f.rect([267., footer_y, 746., 1.], [0.85, 0.89, 0.84, 1.]);
        label(
            f,
            "import.note",
            &note,
            [267., footer_y + 27., 455., 34.],
            14.,
            MUTED,
            false,
        );
        if matches!(state.stage, Stage::Running(_)) {
            f.announce_last_text();
        }
        if let Some((caption, action)) = secondary {
            import_button(
                f,
                buttons,
                cursor,
                "import.secondary",
                caption,
                [755., footer_y + 15., 120., 46.],
                action,
                false,
            );
        }
        if let Some((caption, action)) = primary {
            import_button(
                f,
                buttons,
                cursor,
                "import.primary",
                caption,
                [885., footer_y + 15., 128., 46.],
                action,
                true,
            );
        }
    }
}

fn draw_preview(
    f: &mut Frame,
    buttons: &mut Vec<Button>,
    cursor: (f32, f32),
    preview: &Preview,
    show_hint: bool,
    global: bool,
    read: bool,
) {
    label(
        f,
        "import.review",
        if preview.retry {
            "确认重试的存档"
        } else {
            "确认导入内容"
        },
        [267., 189., 260., 34.],
        21.,
        INK,
        true,
    );
    management::selectors(f, buttons, cursor, preview, global, read);
    for (index, (name, count)) in [
        ("存档位", preview.selected.len()),
        ("成就", preview.plan.progress.achievements.len()),
        ("已解锁 CG", preview.plan.progress.cg.len()),
        ("音乐", preview.plan.progress.music.len()),
    ]
    .into_iter()
    .take(if preview.retry || !global { 1 } else { 4 })
    .enumerate()
    {
        let x = 267. + 187. * index as f32;
        f.rect([x, 226., 178., 27.], [0.96, 0.98, 0.95, 1.]);
        label(
            f,
            &format!("import.total.{index}"),
            &format!("{name}  {count}"),
            [x + 10., 229., 159., 24.],
            14.,
            INK,
            false,
        );
    }
    for (id, value, rect, right) in [
        ("source", "原版存档", [270., 260., 232., 27.], false),
        ("destination", "重制版档位", [566., 260., 168., 27.], false),
        ("action", "处理", [825., 260., 174., 27.], true),
    ] {
        label(
            f,
            &format!("import.column.{id}"),
            value,
            rect,
            14.,
            MUTED,
            false,
        );
        f.text.last_mut().unwrap().style.right_aligned = right;
    }
    if preview.plan.slots.is_empty() {
        label(
            f,
            "import.no_slots",
            if preview.retry {
                "原版文件夹里已找不到这些存档。"
            } else {
                "未找到可预览的原版存档，可继续导入成就和图鉴。"
            },
            [270., 292., 710., 32.],
            15.,
            MUTED,
            false,
        );
    }
    let [x, y, width, _] = PLAN_ROWS;
    for (index, slot) in preview
        .plan
        .slots
        .iter()
        .enumerate()
        .skip(preview.scroll)
        .take(VISIBLE_ROWS)
    {
        let row_y = y + (index - preview.scroll) as f32 * ROW_HEIGHT;
        let rect = [x, row_y, width - 11., ROW_HEIGHT];
        let selected = preview.selected.contains(&index);
        let available = slot.selectable();
        f.rect([x, row_y, width - 11., 1.], [0.86, 0.90, 0.85, 1.]);
        if available {
            if contains(rect, cursor) || preview.focused == Some(index) {
                f.rect(rect, [0.90, 0.94, 0.88, 0.60]);
            }
        }
        let square = [271., row_y + 11., 16., 16.];
        if selected {
            f.rect(square, [0.19, 0.36, 0.27, 1.]);
            let [sx, sy, _, _] = square;
            settings_design::line(f, [sx + 3., sy + 8.], [sx + 7., sy + 12.], [1.; 4]);
            settings_design::line(f, [sx + 7., sy + 12.], [sx + 13., sy + 4.], [1.; 4]);
        } else {
            outline(f, square, if available { MUTED } else { BORDER });
        }
        let description = slot.day.map_or_else(
            || {
                if slot.scene.is_empty() {
                    format!("{:04}", slot.source_index)
                } else {
                    format!("{:04}  {}", slot.source_index, slot.scene)
                }
            },
            |day| {
                format!(
                    "{:04}  {} 月 {} 日",
                    slot.source_index,
                    day / 100,
                    day % 100
                )
            },
        );
        let target = if selected && slot.importable() {
            format!("{:02}", slot.target_slot)
        } else {
            "—".to_owned()
        };
        let status = if !available || (selected && !slot.importable()) {
            if slot.blocked.as_deref() == Some("已有相同存档") {
                "已有相同存档"
            } else if slot.scene.is_empty() {
                "无法读取存档"
            } else if slot.node_id.is_some() {
                "无法分配档位"
            } else {
                "找不到剧情位置"
            }
        } else if selected {
            "导入"
        } else {
            "跳过"
        };
        let id = format!("import/slot/{}", slot.source_index);
        let name = format!(
            "{description}，目标档位{target}，{status}，{}",
            if selected { "已选中" } else { "未选中" }
        );
        if available {
            buttons.push(Button::named(
                id,
                name,
                rect,
                Action::LegacyImport(Control::Toggle(index)),
            ));
        } else if cfg!(feature = "accessibility") {
            buttons.push(Button::disabled(id, name, rect));
        }
        for (column, value, rect, right) in [
            (
                "source",
                description.as_str(),
                [298., row_y + 7., 246., 27.],
                false,
            ),
            (
                "target",
                target.as_str(),
                [566., row_y + 7., 168., 27.],
                false,
            ),
            ("status", status, [779., row_y + 7., 220., 27.], true),
        ] {
            label(
                f,
                &format!("import.slot.{index}.{column}"),
                value,
                rect,
                15.,
                if selected { INK } else { MUTED },
                false,
            );
            f.text.last_mut().unwrap().style.right_aligned = right;
        }
    }
    draw_scrollbar(f, PLAN_ROWS, preview.plan.slots.len(), preview.scroll);
    if show_hint {
        label(
            f,
            "import.conflict_hint",
            "优先保留编号，冲突时另排空位，已有存档不会被覆盖。",
            [267., 496., 746., 28.],
            14.,
            MUTED,
            false,
        );
        label(
            f,
            "import.history_hint",
            "可从导入的位置继续游玩，之前的分支历史无法恢复。",
            [267., 523., 746., 26.],
            14.,
            MUTED,
            false,
        );
    }
}

fn draw_failures(f: &mut Frame, failures: &[(u32, String)], scroll: usize) {
    let [x, y, width, _] = FAILURE_ROWS;
    label(
        f,
        "import.failed_title",
        "导入失败的档位",
        [x, y - 26., width, 26.],
        15.,
        INK,
        false,
    );
    for (index, (number, reason)) in failures.iter().skip(scroll).take(VISIBLE_ROWS).enumerate() {
        let y = y + index as f32 * ROW_HEIGHT;
        f.rect([x, y, width - 11., 1.], [0.86, 0.90, 0.85, 1.]);
        label(
            f,
            &format!("import.failure.{number}"),
            &format!("{number:04}  {reason}"),
            [x + 3., y + 8., width - 19., 26.],
            15.,
            MUTED,
            false,
        );
    }
    draw_scrollbar(f, FAILURE_ROWS, failures.len(), scroll);
}

fn draw_scrollbar(f: &mut Frame, [x, y, width, height]: Rect, count: usize, scroll: usize) {
    if count > VISIBLE_ROWS {
        let thumb = (height * VISIBLE_ROWS as f32 / count as f32).max(22.);
        let offset = (height - thumb) * scroll as f32 / (count - VISIBLE_ROWS) as f32;
        f.rect([x + width - 4., y, 4., height], [0.92, 0.95, 0.91, 1.]);
        f.rect(
            [x + width - 4., y + offset, 4., thumb],
            [0.46, 0.58, 0.49, 1.],
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn import_button(
    f: &mut Frame,
    buttons: &mut Vec<Button>,
    cursor: (f32, f32),
    id: &str,
    caption: &str,
    rect: Rect,
    action: Action,
    primary: bool,
) {
    let hover = contains(rect, cursor);
    if primary || hover {
        let fill = match (primary, hover) {
            (true, true) => [0.15, 0.30, 0.22, 1.],
            (true, false) => [0.19, 0.36, 0.27, 1.],
            _ => [0.88, 0.93, 0.87, 1.],
        };
        f.rect(rect, fill);
    }
    let [x, y, width, height] = rect;
    label(
        f,
        id,
        caption,
        [x, y + (height - 23.) / 2., width, 27.],
        15.,
        if primary { [255; 4] } else { ACCENT },
        false,
    );
    f.text.last_mut().unwrap().style.centered = true;
    buttons.push(Button::named(id, caption, rect, action));
}

fn path_input(f: &mut Frame, buttons: &mut Vec<Button>, id: &str, rect: Rect, captions: [&str; 2]) {
    let mut input: Option<Button> = None;
    for text in f
        .text
        .iter_mut()
        .filter(|text| captions.contains(&text.id.as_str()))
    {
        if let Some(input) = &mut input {
            input.add_caption(text);
        } else {
            input = Some(Button::captioned(
                id,
                rect,
                Action::LegacyImport(Control::Focus),
                text,
            ));
        }
    }
    buttons.push(input.expect("path field must draw its label and value"));
}

fn field_tail(value: &str) -> String {
    let mut width = 0.;
    for (offset, ch) in value.char_indices().rev() {
        width += if ch.is_ascii() { 8.5 } else { 16. };
        if width > 526. {
            return format!("…{}", &value[offset + ch.len_utf8()..]);
        }
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_all_transfer_stages_exclude_outer_and_outgoing_layers() {
        let (mut ui, path) = super::super::tests::temporary_ui("a11y-transfer-layers");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::LegacyImport));
        let stages = [
            Stage::Home,
            Stage::Editing,
            Stage::Installation,
            Stage::Preparing(std::thread::spawn(|| {
                Err(anyhow::anyhow!("fixture result"))
            })),
            Stage::Done {
                failures: vec![(1, "示例失败原因".into())],
                scroll: 0,
            },
            Stage::Exported(path.join("savedata_zh"), 1),
        ];
        for stage in stages {
            ui.legacy_import.stage = stage;
            let mut frame = Frame::default();
            frame.text(
                "outer-page",
                "外层页面不应出现在当前焦点",
                [0., 0., 600., 60.],
                20.,
                [255; 4],
            );
            ui.draw_legacy_import(&mut frame);
            assert!(frame.accessible_modal_start.is_some_and(|start| start > 0));
            frame.text(
                "menu_outgoing_sheet:old-page",
                "已退出页面的内容不应被聚焦",
                [0., 90., 600., 60.],
                20.,
                [255; 4],
            );
            ui.accessibility_frame(&mut frame);
            assert!(
                ui.accessibility
                    .targets()
                    .iter()
                    .all(|target| !target.name.contains("不应"))
            );
            assert!(ui.accessibility.targets().iter().all(|target| matches!(
                target.action,
                Action::LegacyImport(_) | Action::Back | Action::Ignore
            )));
            if matches!(ui.legacy_import.stage, Stage::Editing | Stage::Installation) {
                let input = ui
                    .accessibility
                    .targets()
                    .iter()
                    .find(|target| target.id == "import/source")
                    .unwrap();
                assert!(input.name.starts_with(ui.legacy_import.path_label()));
                assert!(
                    !ui.accessibility
                        .targets()
                        .iter()
                        .any(|target| target.id == "screen/text/import.source")
                );
            }
        }
        std::fs::remove_dir_all(path).unwrap();
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_import_lists_scroll_through_unavailable_rows_and_failure_details() {
        let (mut ui, path) = super::super::tests::temporary_ui("a11y-import-whole-lists");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::LegacyImport));
        ui.legacy_import.stage = Stage::Preview(Box::new(Preview {
            plan: ImportPlan {
                slots: (0..20)
                    .map(|source_index| PlanSlot {
                        source_index,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            },
            selected: Default::default(),
            occupied: Default::default(),
            scroll: 0,
            focused: None,
            save_root: "savedata_zh".into(),
            stats: None,
            retry: false,
        }));
        ui.frame();
        let before = ui.director.snapshot();
        ui.accessibility_focus("import/slot/0");
        for index in 0..20 {
            let expected = format!("import/slot/{index}");
            assert_eq!(ui.accessibility.navigation_focus(), Some(expected.as_str()));
            assert!(
                ui.accessibility
                    .targets()
                    .iter()
                    .any(|target| target.id == expected && target.name.contains("不可用"))
            );
            ui.key_pressed(&Key::Named(NamedKey::Enter));
            let Stage::Preview(preview) = &ui.legacy_import.stage else {
                panic!("unavailable row activated")
            };
            assert!(preview.selected.is_empty());
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        }
        assert!(
            !ui.accessibility
                .navigation_focus()
                .unwrap()
                .starts_with("import/slot/")
        );
        assert_eq!(ui.director.snapshot(), before);
        ui.legacy_import.stage = Stage::Done {
            failures: (500..516)
                .map(|index| (index, format!("无法读取档位 {index}，请核对文件")))
                .collect(),
            scroll: 0,
        };
        ui.frame();
        ui.accessibility_focus("screen/text/import.failure.500");
        for number in 500..516 {
            let expected = format!("screen/text/import.failure.{number}");
            assert_eq!(ui.accessibility.navigation_focus(), Some(expected.as_str()));
            ui.key_pressed(&Key::Named(NamedKey::Enter));
            assert!(matches!(ui.legacy_import.stage, Stage::Done { .. }));
            ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
        }
        assert!(
            !ui.accessibility
                .navigation_focus()
                .unwrap()
                .starts_with("screen/text/import.failure.")
        );
        assert_eq!(ui.director.snapshot(), before);
        std::fs::remove_dir_all(path).ok();
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_import_modal_excludes_background_text_from_every_entry_and_stage() {
        for from_extras in [false, true] {
            let (mut ui, path) = super::super::tests::temporary_ui(if from_extras {
                "a11y-import-extras-background"
            } else {
                "a11y-import-first-background"
            });
            ui.settings.no_window_animation = true;
            if from_extras {
                ui.perform(Action::Open(View::Extras));
                ui.extras.progress = 1.;
                ui.frame();
                ui.perform(Action::Open(View::LegacyImport));
            } else {
                ui.offer_legacy_import();
            }
            for stage in 0..3 {
                if stage == 1 {
                    ui.legacy_import.stage = Stage::Preview(Box::new(Preview {
                        plan: ImportPlan {
                            slots: vec![PlanSlot {
                                source_index: 7,
                                ..Default::default()
                            }],
                            ..Default::default()
                        },
                        selected: Default::default(),
                        occupied: Default::default(),
                        scroll: 0,
                        focused: None,
                        save_root: "savedata_zh".into(),
                        stats: None,
                        retry: false,
                    }));
                } else if stage == 2 {
                    ui.legacy_import.stage = Stage::Done {
                        failures: vec![(7, "导入失败说明".into())],
                        scroll: 0,
                    };
                }
                let frame = ui.frame();
                let foreground = frame.accessible_modal_start.expect("import modal boundary");
                for text in &frame.text[..foreground] {
                    assert!(
                        !ui.accessibility
                            .targets()
                            .iter()
                            .any(|target| target.id == format!("screen/text/{}", text.id)),
                        "outer text leaked into import stage {stage}: {}",
                        text.id
                    );
                }
                assert!(
                    ui.accessibility.targets().iter().all(|target| {
                        ui.buttons.iter().any(|button| {
                            button
                                .semantic
                                .as_ref()
                                .is_some_and(|(id, _)| *id == target.id)
                        }) || frame.text[foreground..]
                            .iter()
                            .any(|text| target.id == format!("screen/text/{}", text.id))
                            || target.id == "screen/status"
                    }),
                    "only current modal controls and descriptions are navigable"
                );
                for _ in 0..ui.accessibility.targets().len() + 2 {
                    ui.key_pressed(&Key::Named(NamedKey::ArrowDown));
                    assert!(ui.accessibility.navigation_focus().is_some());
                    assert_eq!(ui.view, View::LegacyImport);
                }
            }
            ui.perform(Action::Back);
            assert_eq!(
                ui.view,
                if from_extras {
                    View::Extras
                } else {
                    View::Title
                }
            );
            std::fs::remove_dir_all(path).ok();
        }
    }
    use clannad_legacy::plan::PlanSlot;

    #[test]
    fn first_setup_and_extras_open_the_same_modal() {
        let (mut ui, path) = super::super::tests::temporary_ui("legacy-first-setup");
        ui.settings.no_window_animation = true;
        let original = path.join("original-game");
        std::fs::create_dir_all(&original).unwrap();
        std::fs::write(original.join(legacy::ENGINE_EXE), []).unwrap();
        ui.legacy_import_source(&original);
        ui.offer_legacy_import();
        assert_eq!(ui.view, View::LegacyImport);
        assert_eq!(ui.legacy_import.root, display_path(&original));
        let frame = ui.frame();
        assert!(frame.frost.is_none());
        assert!(frame.text.iter().any(|text| text.value == "游戏存档导入"));
        assert!(frame.text.iter().any(|text| text.value == "暂时跳过"));
        ui.legacy_import_key(&Key::Named(NamedKey::Escape));
        assert_eq!(ui.view, View::Title);
        assert!(!ui.save_dir.join("import-manifest.json").exists());

        ui.perform(Action::Open(View::Extras));
        ui.frame();
        let entry = ui
            .buttons
            .iter()
            .find(|button| matches!(button.action, Action::Open(View::LegacyImport)))
            .expect("Extras import entry")
            .action
            .clone();
        ui.perform(entry);
        let frame = ui.frame();
        assert!(frame.text.iter().any(|text| text.value == "存档管理"));
        assert!(frame.text.iter().any(|text| text.value == "导出存档"));
        ui.perform(Action::LegacyImport(Control::Import));
        let frame = ui.frame();
        assert!(frame.text.iter().any(|text| text.value == "取消"));
        assert!(
            !ui.buttons
                .iter()
                .any(|button| matches!(button.action, Action::Open(_)))
        );
        ui.perform(Action::Back);
        assert!(matches!(ui.legacy_import.stage, Stage::Home));
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::Extras);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn checked_rows_keep_original_numbers_and_leave_unselected_gaps() {
        let (mut ui, path) = super::super::tests::temporary_ui("legacy-capacity");
        std::fs::create_dir_all(&ui.save_dir).unwrap();
        std::fs::write(ui.slot(1), b"existing").unwrap();
        ui.perform(Action::Open(View::LegacyImport));
        let occupied = apply::occupied_slots(&ui.save_dir);
        let selected = (1..120).collect();
        let mut plan = ImportPlan {
            slots: (0..120)
                .map(|index| PlanSlot {
                    source_index: 3 + index * 20,
                    node_id: Some("chapter2.ryou.02002430".into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        plan.allocate(&selected, Conflict::Append, &occupied);
        ui.legacy_import.stage = Stage::Preview(Box::new(Preview {
            plan,
            selected,
            occupied,
            scroll: 0,
            focused: None,
            save_root: "savedata_zh".into(),
            stats: None,
            retry: false,
        }));
        ui.perform(Action::LegacyImport(Control::Toggle(0)));
        let Stage::Preview(preview) = &ui.legacy_import.stage else {
            panic!("preview")
        };
        assert!(preview.selection_valid());
        assert_eq!(preview.plan.slots[0].target_slot, 4);
        assert_eq!(preview.plan.slots[119].target_slot, 2384);
        assert!(preview.selected.contains(&0));
        assert!(!ui.save_dir.join("story-progress.json").exists());

        ui.perform(Action::LegacyImport(Control::Toggle(79)));
        let Stage::Preview(preview) = &ui.legacy_import.stage else {
            panic!("preview")
        };
        assert!(preview.selection_valid());
        assert_eq!(preview.plan.slots[0].target_slot, 4);
        assert_eq!(preview.plan.slots[79].target_slot, 0);
        assert_eq!(preview.plan.slots[80].target_slot, 1604);
        assert_eq!(preview.plan.slots[119].target_slot, 2384);
        assert!(ui.legacy_import.note.is_empty());
        ui.perform(Action::LegacyImport(Control::Toggle(79)));
        ui.perform(Action::LegacyImport(Control::Apply));
        while ui.legacy_import.running() {
            ui.legacy_import_tick();
        }
        assert_eq!(std::fs::read(ui.slot(1)).unwrap(), b"existing");
        assert_eq!(
            apply::occupied_slots(&ui.save_dir),
            std::iter::once(1)
                .chain((0..120).map(|i| 4 + 20 * i))
                .collect()
        );
        assert!(ui.legacy_import.note.contains("已导入 120 个存档"));
        let manifest = legacy::manifest::Manifest::load(&ui.save_dir).unwrap();
        assert!(manifest.slots.iter().enumerate().all(
            |(i, record)| record.slot == 4 + 20 * i && record.source_index == 3 + i as u32 * 20
        ));
        ui.perform(Action::Back);
        ui.perform(Action::Load(2384));
        assert_eq!(ui.engine.node().id, "chapter2.ryou.02002430");
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn scrolling_preview_preserves_occupied_slots_even_if_filled_after_preview() {
        let (mut ui, path) = super::super::tests::temporary_ui("legacy-scroll");
        ui.perform(Action::Open(View::LegacyImport));
        ui.legacy_import.stage = Stage::Preview(Box::new(Preview {
            plan: ImportPlan {
                slots: (0..10)
                    .map(|source_index| PlanSlot {
                        source_index,
                        scene: "seen5418".into(),
                        line: 10,
                        node_id: Some("chapter5.yukine.08000010".into()),
                        line_adjusted: false,
                        day: Some(419),
                        local_flags: Default::default(),
                        return_stack: vec![],
                        target_slot: if source_index == 0 {
                            0
                        } else {
                            source_index as usize + 1
                        },
                        blocked: None,
                    })
                    .collect(),
                ..Default::default()
            },
            selected: (1..10).collect(),
            occupied: BTreeSet::from([1]),
            scroll: 0,
            focused: None,
            save_root: "savedata_zh".into(),
            stats: None,
            retry: false,
        }));
        ui.frame();
        assert_eq!(
            ui.buttons
                .iter()
                .filter(|button| {
                    matches!(button.action, Action::LegacyImport(Control::Toggle(_)))
                })
                .count(),
            VISIBLE_ROWS
        );
        ui.perform(Action::LegacyImport(Control::Toggle(0)));
        ui.cursor = (500., 310.);
        for _ in 0..8 {
            ui.legacy_import_wheel(-1.);
        }
        let Stage::Preview(preview) = &ui.legacy_import.stage else {
            panic!("preview")
        };
        assert_eq!(preview.scroll, 5);
        assert!(preview.selected.contains(&0));
        let frame = ui.frame();
        assert!(frame.text.iter().any(|text| text.value == "原版存档"));
        assert!(frame.text.iter().any(|text| text.value == "确认导入"));
        assert!(
            ui.buttons
                .iter()
                .any(|button| matches!(button.action, Action::LegacyImport(Control::Toggle(9))))
        );
        assert!(
            !ui.buttons
                .iter()
                .any(|button| matches!(button.action, Action::LegacyImport(Control::Toggle(0))))
        );
        // Keep the first two rows, then open the surviving import through the usual loader.
        let Stage::Preview(preview) = &mut ui.legacy_import.stage else {
            panic!("preview");
        };
        preview.selected = BTreeSet::from([0, 1]);
        preview
            .plan
            .allocate(&preview.selected, Conflict::Append, &preview.occupied);
        let existing = ui.save_dir.join("slot-1.json");
        clannad_remake::persistence::write_snapshot(&existing, &ui.engine.snapshot()).unwrap();
        let original = std::fs::read(&existing).unwrap();

        // A slot can be filled by another game window after the preview was prepared.
        let occupied_after_preview = ui.save_dir.join("slot-2.json");
        std::fs::write(&occupied_after_preview, &original).unwrap();
        ui.perform(Action::LegacyImport(Control::Apply));
        while ui.legacy_import.running() {
            ui.legacy_import_tick();
        }
        assert_eq!(std::fs::read(existing).unwrap(), original);
        assert_eq!(std::fs::read(occupied_after_preview).unwrap(), original);
        assert!(ui.save_dir.join("slot-3.json").exists());
        let frame = ui.frame();
        assert!(
            frame
                .text
                .iter()
                .any(|text| text.value == "0000  目标档位已被占用")
        );
        assert!(
            ui.buttons
                .iter()
                .any(|button| matches!(button.action, Action::LegacyImport(Control::Retry)))
        );
        ui.perform(Action::Back);
        ui.perform(Action::Load(3));
        assert_eq!(ui.engine.node().id, "chapter5.yukine.08000010");
        assert!(ui.director.state.date.starts_with("4月19日"));
        assert_eq!(ui.director.state.resource, "BG019C");
        assert_eq!(ui.view, View::Play);
        ui.reveal_all = true;
        ui.perform(Action::Advance);
        assert_eq!(ui.engine.node().id, "chapter5.yukine.08000020");
        assert_eq!(ui.director.state.resource, "BG019C");
        std::fs::remove_dir_all(path).unwrap();
    }
}

fn paper_card(frame: &mut Frame, y: f32, height: f32) {
    frame.begin_modal();
    frame.rect([0., 0., 1280., 720.], [0.07, 0.20, 0.16, 0.06]);
    // A few translucent expanded rectangles give the card its quiet paper shadow.
    for (spread, alpha) in [(18., 0.018), (12., 0.025), (7., 0.035), (3., 0.045)] {
        frame.rect(
            [
                230. - spread,
                y + 8. - spread,
                820. + spread * 2.,
                height + spread * 2.,
            ],
            [0.12, 0.22, 0.17, alpha],
        );
        frame.quads.last_mut().unwrap().rounding = [3. + spread, 0.];
    }
    frame.rect([230., y, 820., height], [1., 1., 1., 1.]);
    frame.quads.last_mut().unwrap().rounding = [3., 0.];
    // The notch is drawn in the card's white, with no image or duplicated asset.
    frame.rect([256., y - 9., 22., 65.], [0.247, 0.424, 0.318, 1.]);
    frame.rect([259.2, y + 49., 15.6, 15.6], [1., 1., 1., 1.]);
    let notch = frame.quads.last_mut().unwrap();
    notch.rotation = std::f32::consts::FRAC_PI_4;
    notch.pivot = [267., y + 56.8];
}
fn outline(frame: &mut Frame, r: Rect, c: [u8; 4]) {
    let c = c.map(|v| v as f32 / 255.);
    for rect in [
        [r[0], r[1], r[2], 1.],
        [r[0], r[1] + r[3] - 1., r[2], 1.],
        [r[0], r[1], 1., r[3]],
        [r[0] + r[2] - 1., r[1], 1., r[3]],
    ] {
        frame.rect(rect, c);
    }
}
fn label(
    frame: &mut Frame,
    id: &str,
    value: &str,
    rect: Rect,
    size: f32,
    color: [u8; 4],
    heading: bool,
) {
    frame.styled_text(
        id,
        value,
        rect,
        size,
        color,
        TextStyle {
            weight: if heading {
                glyphon::Weight::SEMIBOLD
            } else {
                glyphon::Weight::NORMAL
            },
            ..Default::default()
        },
    );
    frame.text.last_mut().unwrap().set_fixed_font(if heading {
        "Noto Serif CJK SC"
    } else {
        "Noto Sans CJK SC"
    });
}
