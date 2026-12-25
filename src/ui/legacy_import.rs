//! The same save import dialog is available after original resource setup and in Extras.

mod management;
mod sheet;
mod transfer;
use super::*;
use crate::audio::setup;
use clannad_legacy::apply::{self, Applied};
use clannad_legacy::plan::{self, Conflict, ImportPlan, Selection};
use clannad_remake::{legacy, legacy_cli};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "horizon"))]
use std::sync::atomic::AtomicBool;
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Debug)]
pub enum Control {
    Close,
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
    motion: sheet::Motion,
    home_focus: Option<bool>,
    analysis: Option<std::thread::JoinHandle<anyhow::Result<Preview>>>,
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
    picker: Option<setup::Job>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            motion: Default::default(),
            home_focus: cfg!(target_os = "horizon").then_some(false),
            analysis: None,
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
            picker: None,
        }
    }
}

impl State {
    pub(super) fn native_window_open(&self) -> bool { self.picker.is_some() }
    pub(super) fn accessibility_scope(&self) -> &'static str {
        if self.analysis.is_some() { return "analysis"; }
        if self.undo_confirm { return "undo"; }
        match self.stage {
            Stage::Home => "home",
            Stage::Installation => "installation",
            Stage::Preparing(_) => "preparing",
            Stage::Export(_) => "export",
            Stage::Writing(_) => "writing",
            Stage::Exported(..) => "exported",
            Stage::Editing => "editing",
            Stage::Preview(_) => "preview",
            Stage::Running(_) => "running",
            Stage::Done { .. } => "done",
        }
    }
    fn path_label(&self) -> &'static str {
        match self.stage {
            Stage::Installation => "游戏或存档目录",
            Stage::Export(_) => "保存位置",
            _ => "原存档位置",
        }
    }
    #[cfg(target_os = "horizon")]
    fn has_sd_import(&self) -> bool {
        self.original_root
            .as_deref()
            .is_some_and(|root| has_saves(root) || sd_incoming().join("global.sav").is_file())
    }

    pub(super) fn running(&self) -> bool {
        self.analysis.is_some()
            || matches!(
                self.stage,
                Stage::Running(_) | Stage::Preparing(_) | Stage::Writing(_)
            )
    }
}

const ROW_HEIGHT: f32 = 39.;
const VISIBLE_ROWS: usize = 5;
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
const PLAN_ROWS: Rect = [392., 265., 496., ROW_HEIGHT * VISIBLE_ROWS as f32];
const FAILURE_ROWS: Rect = [392., 256., 496., ROW_HEIGHT * VISIBLE_ROWS as f32];

fn scroll_list(scroll: &mut usize, count: usize, delta: isize) {
    *scroll = scroll
        .saturating_add_signed(delta)
        .min(count.saturating_sub(VISIBLE_ROWS));
}

impl Ui {
    pub(super) fn native_legacy_path_editable(&self) -> bool {
        self.view == View::LegacyImport
            && !self.legacy_import.running()
            && self.legacy_import.motion.closing.is_none()
            && matches!(
                self.legacy_import.stage,
                Stage::Editing | Stage::Installation | Stage::Export(_) | Stage::Preview(_)
            )
    }
    pub(super) fn native_legacy_path(&self) -> String {
        self.legacy_import.root.clone()
    }
    pub(super) fn native_legacy_field(&self) -> (&'static str, &'static str) {
        (
            self.legacy_import.layout().0,
            self.legacy_import.path_label(),
        )
    }
    pub(super) fn apply_native_legacy_path(&mut self, value: String) {
        if self.native_legacy_path_editable() {
            if matches!(self.legacy_import.stage, Stage::Preview(_)) {
                self.legacy_import.stage = Stage::Editing;
            }
            self.legacy_import.root = value;
            self.legacy_import.note.clear();
            self.legacy_import.input_focused = false;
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

    pub(super) fn accessibility_legacy_editing(&self) -> bool {
        self.view == View::LegacyImport
            && self.legacy_import.input_focused
            && matches!(
                self.legacy_import.stage,
                Stage::Editing | Stage::Installation | Stage::Export(_)
            )
    }
    pub(super) fn accessibility_legacy_blur(&mut self) {
        self.legacy_import.input_focused = false;
    }
    pub(crate) fn legacy_import_source(&mut self, root: &Path) {
        if root.join(legacy::ENGINE_EXE).is_file() {
            self.legacy_import.original_root = Some(root.to_path_buf());
        }
    }

    #[cfg(target_os = "horizon")]
    pub(crate) fn has_sd_import(&self) -> bool {
        self.legacy_import.has_sd_import()
    }

    pub(crate) fn offer_legacy_import(&mut self) {
        self.reset_legacy_import();
        self.legacy_import.first_run = true;
        self.legacy_import.stage = Stage::Editing;
        self.perform(Action::Open(View::LegacyImport));
    }

    pub(super) fn reset_legacy_import(&mut self) {
        let state = &mut self.legacy_import;
        #[cfg(not(target_os = "horizon"))]
        {
            state.root = state
                .original_root
                .as_deref()
                .map(display_path)
                .unwrap_or_default();
        }
        #[cfg(target_os = "horizon")]
        {
            state.root = display_path(&sd_default_source());
        }
        state.stage = Stage::Home;
        state.home_focus = cfg!(target_os = "horizon").then_some(false);
        state.undo = None;
        state.undo_confirm = false;
        state.include_read = true;
        state.include_global = true;
        state.note.clear();
        state.first_run = false;
        state.input_focused = false;
        state.picker = None;
    }

    pub(super) fn legacy_import_control(&mut self, control: Control) -> Signal {
        if matches!(control, Control::Focus)
            && self.native_input_action(&Action::LegacyImport(Control::Focus))
        {
            return Signal::None;
        }
        let state = &mut self.legacy_import;
        if state.running() || state.motion.closing.is_some() {
            return Signal::None;
        }
        match control {
            Control::Close => {
                if self.settings.no_window_animation {
                    state.stage = Stage::Home;
                    state.undo_confirm = false;
                    return self.perform_inner(Action::Back);
                }
                state.motion.closing = Some(Instant::now());
            }
            Control::Import => {
                self.reset_legacy_import();
                self.legacy_import.stage = Stage::Editing;
                #[cfg(target_os = "horizon")]
                let available = self.has_sd_import();
                #[cfg(not(target_os = "horizon"))]
                let available = self
                    .legacy_import
                    .original_root
                    .as_deref()
                    .is_some_and(has_saves);
                if available {
                    self.legacy_import_analyse(Selection::All);
                }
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
                    if data.selected.len() < data.rows.iter().filter(|row| row.data.is_ok()).count()
                    {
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
                    if p.selected.len() < p.plan.slots.iter().filter(|s| s.selectable()).count() {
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
            #[cfg(target_os = "horizon")]
            Control::Focus => return self.legacy_import_control(Control::Browse),
            #[cfg(not(target_os = "horizon"))]
            Control::Focus => {
                if matches!(state.stage, Stage::Preview(_)) {
                    state.stage = Stage::Editing;
                    state.note.clear();
                }
                state.input_focused = true;
            }
            Control::Browse => {
                #[cfg(target_os = "horizon")]
                {
                    if matches!(state.stage, Stage::Export(_)) {
                        return Signal::None;
                    }
                    // A transfer can be supplied independently of the installed game.
                    let original = sd_source();
                    let incoming = sd_incoming();
                    if incoming.join("global.sav").is_file()
                        && state.root != display_path(&incoming)
                    {
                        state.root = display_path(&incoming);
                        state.note.clear();
                    } else {
                        state.root = display_path(&original);
                        state.note = if has_saves(&original) {
                            String::new()
                        } else {
                            "请用 prepare-original.py 准备原版存档，或将 savedata_zh 放入 SD 卡的 import 目录。".into()
                        };
                    }
                    if matches!(state.stage, Stage::Preview(_)) {
                        state.stage = Stage::Editing;
                        if state.note.is_empty() {
                            self.legacy_import_analyse(Selection::All);
                        }
                    }
                }
                #[cfg(not(target_os = "horizon"))]
                if state.picker.is_none() {
                    let initial = setup::normalize_path(&state.root).ok();
                    state.picker = Some(setup::choose_directory(initial, None));
                }
            }
            #[cfg(target_os = "horizon")]
            Control::Detect => {
                if matches!(state.stage, Stage::Preview(_)) {
                    state.stage = Stage::Editing;
                }
                state.root = display_path(&sd_default_source());
                state.note = if state.has_sd_import() {
                    String::new()
                } else {
                    "请准备原版目录，并将 savedata_zh 放入 SD 卡的 import 目录。".into()
                };
                if state.note.is_empty() && matches!(state.stage, Stage::Editing) {
                    self.legacy_import_analyse(Selection::All);
                }
            }
            #[cfg(not(target_os = "horizon"))]
            Control::Detect => {
                let root = state
                    .original_root
                    .as_ref()
                    .filter(|root| has_saves(root))
                    .cloned();
                let result = root.map_or_else(
                    || {
                        crate::audio::setup::steam_installs(&AtomicBool::new(false))
                            .map(|paths| paths.into_iter().find(|path| has_saves(path)))
                    },
                    |root| Ok(Some(root)),
                );
                match result {
                    Ok(Some(root)) => {
                        state.root = display_path(&root);
                        state.note.clear();
                        if matches!(state.stage, Stage::Editing | Stage::Preview(_)) {
                            state.stage = Stage::Editing;
                            self.legacy_import_analyse(Selection::All);
                        }
                    }
                    Ok(None) => state.note = "未找到原版存档，请选择原版游戏安装目录。".into(),
                    Err(error) => state.note = format!("自动查找失败：{error}"),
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
                        state.undo_confirm = true;
                    } else if let Err(e) = undo.restore() {
                        state.undo_confirm = false;
                        state.note = format!("无法撤销：{e}");
                    } else {
                        state.undo_confirm = false;
                        state.undo = None;
                        state.stage = Stage::Done {
                            failures: vec![],
                            scroll: 0,
                        };
                        state.note = "已恢复导入前的本机存档和进度。".into();
                        #[cfg(target_os = "horizon")]
                        if let Err(error) = clannad_remake::switch::commit_saves() {
                            state.note = format!("撤销后提交存档失败：{error}");
                        }
                        self.reload_imported_progress();
                    }
                }
            }
            Control::Apply => self.legacy_import_apply(),
        }
        self.accessibility_update_suspension();
        Signal::None
    }

    pub(super) fn legacy_import_key(&mut self, key: &Key) -> Option<Signal> {
        use NamedKey::{
            ArrowDown, ArrowUp, Backspace, Enter, Escape, PageDown, PageUp, Space, Tab,
        };
        let ctrl = self.settings_ctrl();
        if self.legacy_import.running() || self.legacy_import.motion.closing.is_some() {
            return Some(Signal::None);
        }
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
        if matches!(key, Key::Named(Escape)) {
            return Some(self.perform(Action::Back));
        }
        match &mut state.stage {
            Stage::Home => match key {
                Key::Named(ArrowDown | ArrowUp | Tab) => {
                    state.home_focus = Some(
                        state
                            .home_focus
                            .map_or(matches!(key, Key::Named(ArrowUp)), |export| !export),
                    );
                }
                Key::Named(Enter | Space) => {
                    let control = if state.home_focus == Some(true) {
                        Control::Export
                    } else {
                        Control::Import
                    };
                    return Some(self.legacy_import_control(control));
                }
                Key::Character(s) if s.eq_ignore_ascii_case("e") => {
                    return Some(self.legacy_import_control(Control::Export));
                }
                _ => {}
            },
            Stage::Export(data) if !state.input_focused => match key {
                Key::Named(Enter) => self.write_export(),
                Key::Named(NamedKey::ArrowLeft) => {
                    return Some(self.legacy_import_control(Control::Read));
                }
                Key::Named(NamedKey::ArrowRight) => {
                    let control = if data.needs_template() {
                        Control::Template
                    } else {
                        Control::All
                    };
                    return Some(self.legacy_import_control(control));
                }
                #[cfg(not(target_os = "horizon"))]
                Key::Named(Tab) => state.input_focused = true,
                Key::Named(ArrowUp | ArrowDown) if !data.rows.is_empty() => {
                    let delta = if matches!(key, Key::Named(ArrowDown)) {
                        1
                    } else {
                        -1
                    };
                    focus_list_row(&mut data.focus, &mut data.scroll, data.rows.len(), delta);
                }
                Key::Named(Space) => {
                    if let Some(i) = data.focus {
                        data.toggle(i);
                    }
                }
                #[cfg(not(target_os = "horizon"))]
                Key::Character(s) if ctrl && s.eq_ignore_ascii_case("v") => {
                    if let Ok(path) = clipboard_text() {
                        state.root = path.trim().to_owned();
                        state.input_focused = true;
                    }
                }
                _ => {}
            },
            Stage::Exported(..) | Stage::Done { .. } if matches!(key, Key::Named(Enter)) => {
                let control = if state.undo_confirm {
                    Control::Undo
                } else {
                    Control::Close
                };
                return Some(self.perform(Action::LegacyImport(control)));
            }
            Stage::Editing | Stage::Installation | Stage::Export(_) => match key {
                #[cfg(target_os = "horizon")]
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                    return Some(self.legacy_import_control(Control::Browse));
                }
                Key::Named(Enter) if cfg!(target_os = "horizon") && state.root.is_empty() => {
                    return Some(self.legacy_import_control(Control::Browse));
                }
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
                #[cfg(target_os = "horizon")]
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) if !preview.retry => {
                    return Some(self.legacy_import_control(Control::Browse));
                }
                #[cfg(not(target_os = "horizon"))]
                Key::Character(s) if ctrl && s.eq_ignore_ascii_case("v") && !preview.retry => {
                    return Some(self.legacy_import_control(Control::Focus));
                }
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
        state.input_focused = false;
        state.note.clear();
        let root = state.root.clone();
        let installation = state.original_root.clone();
        let save_dir = self.save_dir.clone();
        state.analysis = Some(std::thread::spawn(move || {
            let root = crate::audio::setup::normalize_path(&root).map_err(anyhow::Error::msg)?;
            let source = legacy::Source::open_with_installation(&root, installation.as_deref())?;
            let mut snapshot = legacy::Snapshot::from_source(source, None)?;
            legacy_cli::protect_source(&snapshot.source, &save_dir)?;
            let installed =
                snapshot.source.save_dir.parent() == Some(snapshot.source.root.as_path());
            let stats = installed
                .then(|| find_stats(&snapshot.source.root))
                .flatten()
                .and_then(|path| {
                    snapshot.steam = legacy::steam::Stats::read(&path).ok();
                    snapshot.steam.as_ref().map(|_| path)
                });
            let occupied = apply::occupied_slots(&save_dir);
            let mut plan = plan::build(&snapshot, &selection, Conflict::Append, &occupied)?;
            management::skip_duplicates(&mut plan, &save_dir, &occupied);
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
        }));
    }

    fn poll_import_preview(&mut self) {
        let state = &mut self.legacy_import;
        let Some(job) = state.analysis.take_if(|job| job.is_finished()) else {
            return;
        };
        let result = job
            .join()
            .map_err(|_| anyhow::anyhow!("读取存档中断"))
            .and_then(|preview| preview);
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

    pub(super) fn legacy_import_wheel(&mut self, y: f32) {
        if y == 0. {
            return;
        }
        let delta = if y > 0. { -1 } else { 1 };
        match &mut self.legacy_import.stage {
            Stage::Export(data) if contains(PLAN_ROWS, self.cursor) => {
                scroll_list(&mut data.scroll, data.rows.len(), delta)
            }
            Stage::Preview(preview) if contains(PLAN_ROWS, self.cursor) => preview.scroll(delta),
            Stage::Done { failures, scroll } if contains(FAILURE_ROWS, self.cursor) => {
                scroll_list(scroll, failures.len(), delta);
            }
            _ => {}
        }
    }

    pub(super) fn legacy_import_tick(&mut self) {
        if self.view != View::LegacyImport {
            return;
        }
        if self
            .legacy_import
            .motion
            .closing
            .is_some_and(|t| t.elapsed().as_millis() >= sheet::EXIT_MS)
        {
            self.legacy_import.motion = Default::default();
            self.legacy_import.stage = Stage::Home;
            self.legacy_import.undo_confirm = false;
            self.perform(Action::Back);
            return;
        }
        self.poll_import_preview();
        self.poll_export();
        let state = &mut self.legacy_import;
        if let Some(result) = state.picker.as_ref().and_then(setup::Job::directory_result) {
            state.picker = None;
            if matches!(
                state.stage,
                Stage::Editing | Stage::Preview(_) | Stage::Installation | Stage::Export(_)
            ) {
                match result {
                    Ok(Some(path)) => {
                        state.root = display_path(&path);
                        state.note.clear();
                        state.input_focused = false;
                        if matches!(state.stage, Stage::Editing | Stage::Preview(_)) {
                            state.stage = Stage::Editing;
                            self.legacy_import_analyse(Selection::All);
                            return;
                        }
                    }
                    Err(error) => state.note = error,
                    _ => {}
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
        #[cfg(target_os = "horizon")]
        if let Err(error) = clannad_remake::switch::commit_saves() {
            state.note.push_str(&format!("存档提交失败：{error}"));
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

#[cfg(target_os = "horizon")]
fn sd_source() -> PathBuf {
    Path::new(clannad_remake::switch::SD_ROOT).join("original")
}

#[cfg(target_os = "horizon")]
fn sd_incoming() -> PathBuf {
    Path::new(clannad_remake::switch::SD_ROOT).join("import/savedata_zh")
}

#[cfg(target_os = "horizon")]
fn sd_default_source() -> PathBuf {
    let original = sd_source();
    let incoming = sd_incoming();
    if !has_saves(&original) && incoming.join("global.sav").is_file() {
        incoming
    } else {
        original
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

#[cfg(target_os = "linux")]
fn clipboard_text() -> Result<String, String> {
    arboard::Clipboard::new()
        .map_err(|error| error.to_string())?
        .get_text()
        .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "linux"))]
fn clipboard_text() -> Result<String, String> {
    Err("当前平台尚未接入剪贴板。".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn interrupted_import_picker_restores_navigation_and_displays_the_error() {
        use super::*;
        let (mut ui, path) = super::super::tests::temporary_ui("import-picker-interruption");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::LegacyImport));
        ui.perform(Action::LegacyImport(Control::Import));
        ui.frame();
        let (sender, receiver) = std::sync::mpsc::channel();
        ui.legacy_import.picker = Some(setup::Job {
            receiver,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });
        drop(sender);
        ui.accessibility_update_suspension();
        assert!(ui.native_window_active());
        ui.update();
        assert!(!ui.native_window_active());
        assert!(!ui.accessibility.is_suspended());
        let frame = ui.frame();
        assert!(frame.text.iter().any(|text| text.value.contains("中断")));
        if cfg!(feature = "accessibility") {
            assert!(
                ui.accessibility
                    .targets()
                    .iter()
                    .any(|target| target.name.contains("中断"))
            );
        }
        ui.perform(Action::Back);
        assert!(matches!(ui.legacy_import.stage, Stage::Home));
        std::fs::remove_dir_all(path).unwrap();
    }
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
            let mut isolated = Frame::default();
            ui.draw_legacy_import(&mut isolated);
            let ids = |frame: &Frame| frame.text[frame.accessible_modal_start.unwrap()..]
                .iter().map(|text| text.id.clone()).collect::<Vec<_>>();
            assert_eq!(ids(&frame), ids(&isolated), "outer-page text must not change inner focus IDs");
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
                let targets = ui.accessibility.targets();
                let input_index = targets.iter().position(|target| target.id == "import/source").unwrap();
                let detect_index = targets.iter().position(|target| matches!(target.action, Action::LegacyImport(Control::Detect))).unwrap();
                assert!(input_index < detect_index, "the left field label must precede the right lookup button");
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

    #[test]
    fn analysing_saves_keeps_tab_inside_the_busy_sheet() {
        let (mut ui, path) = super::super::tests::temporary_ui("import-busy-input");
        ui.view = View::LegacyImport;
        ui.legacy_import.stage = Stage::Editing;
        ui.native_input.intercept_requests = true;
        let (finish, wait) = std::sync::mpsc::channel();
        ui.legacy_import.analysis = Some(std::thread::spawn(move || {
            let _ = wait.recv();
            Err(anyhow::anyhow!("test finished"))
        }));
        ui.legacy_import_key(&Key::Named(NamedKey::Tab));
        assert!(!ui.native_window_active());
        finish.send(()).unwrap();
        let _ = ui.legacy_import.analysis.take().unwrap().join();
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
            if from_extras {
                assert_eq!(ui.view, View::LegacyImport, "Back returns to the save manager entry picker");
                assert!(matches!(ui.legacy_import.stage, Stage::Home));
                ui.frame();
                ui.perform(Action::LegacyImport(Control::Close));
            }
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
    use super::*;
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
        assert!(frame.frost.is_some());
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

    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_import_progress_choices_report_their_real_selected_state() {
        let (mut ui, path) = super::super::tests::temporary_ui("a11y-import-progress-choices");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::LegacyImport));
        let mut plan = ImportPlan::default();
        plan.progress.read_nodes.insert("hill.question".into());
        ui.legacy_import.stage = Stage::Preview(Box::new(Preview {
            plan,
            selected: Default::default(),
            occupied: Default::default(),
            scroll: 0,
            focused: None,
            save_root: "savedata_zh".into(),
            stats: None,
            retry: false,
        }));
        ui.frame();
        for id in ["import.global", "import.read"] {
            assert!(ui.buttons.iter().any(|button| {
                button
                    .semantic
                    .as_ref()
                    .is_some_and(|(key, name)| key == id && name.contains("已选中"))
            }));
            let target = ui.accessibility.targets().iter()
                .find(|target| target.id == id).unwrap();
            assert_eq!(target.name.matches("已选中").count(), 1, "{}", target.name);
            assert!(!target.name.contains("未选中"), "{}", target.name);
        }
        ui.perform(Action::LegacyImport(Control::Global));
        ui.frame();
        assert!(!ui.legacy_import.include_global);
        assert!(ui.buttons.iter().any(|button| {
            button
                .semantic
                .as_ref()
                .is_some_and(|(key, name)| key == "import.global" && name.contains("未选中"))
        }));
        let target = ui.accessibility.targets().iter()
            .find(|target| target.id == "import.global").unwrap();
        assert_eq!(target.name.matches("未选中").count(), 1, "{}", target.name);
        ui.perform(Action::LegacyImport(Control::Read));
        ui.frame();
        assert!(!ui.legacy_import.include_read);
        assert!(ui.buttons.iter().any(|button| {
            button
                .semantic
                .as_ref()
                .is_some_and(|(key, name)| key == "import.read" && name.contains("未选中"))
        }));
        let target = ui.accessibility.targets().iter()
            .find(|target| target.id == "import.read").unwrap();
        assert_eq!(target.name.matches("未选中").count(), 1, "{}", target.name);
        std::fs::remove_dir_all(path).ok();
    }
    #[test]
    fn finish_dismisses_the_sheet_but_back_keeps_the_entry_picker() {
        let (mut ui, path) = super::super::tests::temporary_ui("save-manager-result");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Extras));
        ui.perform(Action::Open(View::LegacyImport));
        ui.legacy_import.stage = Stage::Exported(path.clone(), 1);
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::LegacyImport);
        assert!(matches!(ui.legacy_import.stage, Stage::Home));
        let frame = ui.frame();
        assert!(frame.frost.is_some());
        assert_eq!(
            frame
                .quads
                .iter()
                .filter(|q| q.texture == crate::render::SAVE_BOOKS_TEXTURE)
                .count(),
            2
        );
        ui.legacy_import.stage = Stage::Done {
            failures: vec![],
            scroll: 0,
        };
        ui.legacy_import.note = "已导入 1 个存档。".into();
        let frame = ui.frame();
        let rect = frame.text.iter().find(|t| t.value == "完成").unwrap().rect;
        let at = (rect[0] + rect[2] / 2., rect[1] + rect[3] / 2.);
        let action = ui
            .buttons
            .iter()
            .rev()
            .find(|b| contains(b.rect, at))
            .unwrap()
            .action
            .clone();
        ui.perform(action);
        assert_eq!(ui.view, View::Extras);
        assert!(ui.legacy_import.note.is_empty());
        ui.perform(Action::Open(View::LegacyImport));
        assert!(matches!(ui.legacy_import.stage, Stage::Home));
        ui.settings.no_window_animation = false;
        ui.legacy_import.stage = Stage::Exported(path.clone(), 1);
        ui.legacy_import_key(&Key::Named(NamedKey::Enter));
        assert!(ui.legacy_import.motion.closing.is_some());
        let closing = ui.frame();
        assert!(closing.text.iter().any(|t| t.value == "导出完成"));
        assert!(ui.buttons.is_empty());
        ui.legacy_import.motion.closing = Some(Instant::now() - std::time::Duration::from_secs(1));
        ui.legacy_import_tick();
        assert_eq!(ui.view, View::Extras);
        ui.perform(Action::Back);
        assert_eq!(ui.view, View::Title);
        let _ = std::fs::remove_dir_all(path);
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
