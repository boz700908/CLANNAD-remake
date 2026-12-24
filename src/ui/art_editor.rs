//! Scene editor and settings importer. Only the scene picker can export.
//! Previewing never writes a patch or changes the current story position.
mod draw;
use super::{Action, Button, Frame, Rect, Ui, View, contains};
use crate::render::hd_art::patch::{
    self,
    custom::{self, Asset, Edit, Review},
};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Open,
    Back,
    Cancel,
    Close,
    More,
    Select(usize),
    Step(i32),
    Inspect(usize),
    Export(bool),
    Import(bool),
    Pick,
    Reset(bool),
    Apply,
    Compare,
    Details,
    ReviewItem(usize),
}
#[derive(Debug, PartialEq, Clone, Copy)]
enum Page {
    Select,
    Inspect(usize),
    Import(bool),
    Compare,
    Reset(bool),
}
enum Done {
    Checked(Review),
    Exported,
    Applied(usize),
    Restored(usize),
}

pub(super) struct Editor {
    items: Vec<Asset>,
    selected: usize,
    first: usize,
    page: Page,
    original: bool,
    from_settings: bool,
    more: bool,
    opened: Instant,
    changed: Instant,
    focus: Option<Control>,
    hover: Option<(Control, Instant)>,
    job: Option<(&'static str, mpsc::Receiver<anyhow::Result<Done>>)>,
    drops: Vec<PathBuf>,
    last_drop: Instant,
    error: String,
    review: Option<Arc<Review>>,
    index: usize,
    pair: Option<bool>,
    details: bool,
    detail_page: usize,
    split: f32,
    slider: Option<Rect>,
    dragging: bool,
}

fn shift(i: usize, d: i32, n: usize) -> usize {
    (i as i32 + d).rem_euclid(n as i32) as usize
}
fn name(a: Asset) -> &'static str {
    let id = a.resource;
    if id.starts_with("FG") {
        return super::cg_gallery::artwork_title(id).unwrap_or("剧情 CG");
    }
    if id.starts_with("BG") {
        return if id == "BG014" {
            "学校正门"
        } else {
            "场景背景"
        };
    }
    match id.get(..4).unwrap_or("") {
        "CGNG" => "古河渚",
        "CGKY" => "藤林杏",
        "CGRY" => "藤林椋",
        "CGFU" => "伊吹风子",
        "CGKT" => "一之濑琴美",
        "CGTM" => "坂上智代",
        "CGMS" => "相乐美佐枝",
        "CGSN" => "古河早苗",
        "CGAK" => "古河秋生",
        "CGME" => "春原芽衣",
        "CGSH" => "春原阳平",
        "CGUS" => "冈崎汐",
        "CGKP" => "柊胜平",
        "CGYK" => "宫泽有纪宁",
        "CGKO" => "伊吹公子",
        "CGYS" => "芳野祐介",
        "CGSI" => "冈崎史乃",
        "CGTS" => "幸村俊夫",
        "CGBT" => "牡丹",
        "CGNY" => "冈崎直幸",
        _ => "人物立绘",
    }
}
impl Editor {
    pub(super) fn accessibility_scope(&self) -> String {
        format!("/art/{:?}/{}/{}", self.page, self.more, self.details)
    }
    pub(super) fn accessibility_focus(&mut self, control: Control) { self.focus = Some(control); }
    pub(super) fn default_control(&self) -> Option<Control> {
        if self.page != Page::Select || self.more || self.job.is_some() {
            return None;
        }
        if self.from_settings {
            Some(Control::Pick)
        } else {
            self.items.get(self.selected).map(|_| Control::Select(self.selected))
        }
    }
    fn new(frame: &Frame, original: bool) -> Self {
        let mut items = Vec::new();
        if !original {
            for quad in &frame.quads {
                if quad.original.is_none()
                    && quad.tint[3].max(quad.bottom_tint[3]) > 0.
                    && let Some(a) = custom::asset(quad.texture)
                    && !items.iter().any(|p: &Asset| p.texture == a.texture)
                {
                    items.push(a);
                }
            }
            items.sort_by_key(|a| !a.resource.starts_with("CG"));
        }
        let now = Instant::now();
        Self {
            items,
            original,
            from_settings: false,
            selected: 0,
            first: 0,
            opened: now,
            changed: now,
            page: Page::Select,
            more: false,
            focus: None,
            hover: None,
            job: None,
            drops: vec![],
            last_drop: now,
            error: String::new(),
            review: None,
            index: 0,
            pair: None,
            details: false,
            detail_page: 0,
            split: 0.5,
            slider: None,
            dragging: false,
        }
    }
    fn here(&self, a: Asset) -> bool {
        self.items.iter().any(|b| b.texture == a.texture)
    }
    fn select_item(&mut self, index: usize) {
        self.selected = index;
        // Keep the visible strip still until the selection goes past either edge.
        self.first = self.first.clamp(index.saturating_sub(2), index);
        self.error.clear();
    }
    fn use_pair(&self) -> bool {
        self.pair.unwrap_or_else(|| {
            self.review
                .as_ref()
                .is_some_and(|review| review.items[self.index].art.resource.starts_with("CG"))
        })
    }
    fn goto(&mut self, page: Page) {
        self.page = page;
        self.changed = Instant::now();
        self.focus = None;
        self.hover = None;
        self.more = false;
        self.error.clear();
        self.drops.clear();
        self.slider = None;
        self.dragging = false;
        self.details = false;
        self.detail_page = 0;
        if page != Page::Compare {
            self.review = None;
        }
    }
    fn run(
        &mut self,
        caption: &'static str,
        job: impl FnOnce() -> anyhow::Result<Done> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.error.clear();
        self.more = false;
        self.focus = None;
        self.dragging = false;
        self.drops.clear();
        if std::thread::Builder::new()
            .name("art-editor".into())
            .spawn(move || {
                let _ = tx.send(job());
            })
            .is_ok()
        {
            self.job = Some((caption, rx));
        } else {
            self.error = "无法启动美术处理任务".into();
        }
    }
    fn prepare(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || (!self.from_settings && self.items.is_empty()) {
            return;
        }
        if self.page == Page::Import(false) && paths.len() > 1 {
            self.error = "多张图片请使用批量导入".into();
            return;
        }
        let global = self.from_settings;
        if !global {
            self.goto(Page::Import(
                paths.len() > 1 || self.page == Page::Import(true),
            ));
        }
        self.run("正在校验图片…", move || {
            let review = if global {
                custom::review_import(&paths)
            } else {
                custom::review(&paths)
            };
            review.map(Done::Checked)
        });
    }
    fn pick(&mut self, many: bool) {
        let picker = rfd::FileDialog::new().set_title("选择按素材编号命名的图片");
        let picker = if self.from_settings {
            picker.add_filter("图片或 ZIP 压缩包", &["png", "webp", "zip"])
        } else {
            picker.add_filter("图片", &["png", "webp"])
        };
        let paths = if many {
            picker.pick_files()
        } else {
            picker.pick_file().map(|p| vec![p])
        };
        if let Some(paths) = paths {
            self.prepare(paths);
        }
    }
    fn export(&mut self, all: bool) {
        self.more = false;
        let selected = self.items[self.selected];
        let keys = if all {
            self.items.iter().map(|a| a.texture).collect()
        } else {
            vec![selected.texture]
        };
        let (ext, stem) = if all {
            ("zip", "CLANNAD-本场景")
        } else {
            ("png", selected.resource)
        };
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("导出重制图片")
            .add_filter("重制美术", &[ext])
            .set_file_name(format!("{stem}.{ext}"))
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(ext);
            if path.exists() {
                self.error = "目标文件已存在，请在保存窗口确认覆盖".into();
                return;
            }
        }
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            self.error = format!("请使用 .{ext} 扩展名");
            return;
        }
        self.run("正在导出图片…", move || {
            custom::export(&keys, all, &path)?;
            Ok(Done::Exported)
        });
    }
    fn apply(&mut self) {
        let edit = match self.page {
            Page::Compare => Edit::Apply(self.review.as_ref().unwrap().clone()),
            Page::Reset(all) => Edit::Reset(if all {
                custom::changes()
            } else {
                vec![self.items[self.selected].texture]
            }),
            _ => return,
        };
        let restoring = matches!(edit, Edit::Reset(_));
        self.run("正在保存…", move || {
            let count = patch::install(patch::Source::Custom(edit), &patch::Progress::default())?;
            Ok(if restoring {
                Done::Restored(count)
            } else {
                Done::Applied(count)
            })
        });
    }
    fn tick(&mut self) -> Option<String> {
        if !self.drops.is_empty() && self.last_drop.elapsed() > Duration::from_millis(150) {
            let paths = std::mem::take(&mut self.drops);
            self.prepare(paths);
        }
        let result = match self.job.as_ref()?.1.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err(anyhow::anyhow!("处理图片时发生错误")),
        };
        self.job = None;
        match result {
            Err(e) => self.error = e.to_string(),
            Ok(Done::Checked(review)) => {
                self.index = 0;
                self.split = 0.5;
                self.pair = None;
                self.review = Some(Arc::new(review));
                self.goto(Page::Compare);
            }
            Ok(Done::Exported) => return Some("重制图片已导出".into()),
            Ok(Done::Restored(n)) => {
                self.goto(Page::Select);
                return Some(format!("已恢复 {n} 张默认图片"));
            }
            Ok(Done::Applied(n)) if self.from_settings => {
                self.goto(Page::Select);
                let original = std::mem::take(&mut self.original);
                return Some(if original {
                    format!("已切至重绘，应用 {n} 张")
                } else {
                    format!("已替换 {n} 张图片")
                });
            }
            Ok(Done::Applied(n)) => {
                let items = &self.review.as_ref().unwrap().items;
                let other = items.iter().filter(|c| !self.here(c.art)).count();
                if !items
                    .iter()
                    .any(|c| c.art.texture == self.items[self.selected].texture)
                    && let Some(i) = self
                        .items
                        .iter()
                        .position(|a| items.iter().any(|c| c.art.texture == a.texture))
                {
                    self.select_item(i);
                }
                self.goto(Page::Select);
                return Some(if other > 0 {
                    format!("已处理 {n} 张，其中 {other} 张在其他场景")
                } else {
                    format!("已处理 {n} 张图片")
                });
            }
        }
        None
    }
    fn step(&mut self, delta: i32) {
        match self.page {
            Page::Select if !self.more && !self.items.is_empty() => {
                self.select_item(shift(self.selected, delta, self.items.len()));
            }
            Page::Compare => {
                let review = self.review.as_ref().unwrap();
                if self.details {
                    let count = review.items.len() + review.skipped.len();
                    self.detail_page = shift(self.detail_page, delta, count.div_ceil(draw::LINES));
                } else {
                    self.index = shift(self.index, delta, review.items.len());
                    self.split = 0.5;
                }
            }
            _ => {}
        }
    }
    fn control(&mut self, control: Control) -> bool {
        use Control::*;
        if self.job.is_some() {
            return false;
        }
        match control {
            Close => return true,
            Back if self.more => self.more = false,
            Back if self.details => {
                self.details = false;
                self.focus = Some(Details);
            }
            Back if self.page == Page::Select => return true,
            Back | Cancel => self.goto(Page::Select),
            // No scene and no export targets exist when opened from settings.
            _ if self.from_settings
                && !matches!(
                    control,
                    More | Pick | Reset(true) | Apply | Compare | Details | Step(_) | ReviewItem(_)
                ) => {}
            _ if !self.from_settings && self.items.is_empty() => {}
            More => {
                self.more = !self.more;
                self.focus = None;
            }
            Select(i) if i == self.selected => self.goto(Page::Inspect(0)),
            Select(i) if i < self.items.len() => self.select_item(i),
            Inspect(i) => self.page = Page::Inspect(i),
            Step(d) => self.step(d),
            Export(all) => self.export(all),
            Import(many) => self.goto(Page::Import(many)),
            Pick if self.from_settings && self.page == Page::Select => {
                self.more = false;
                self.pick(true);
            }
            Pick => {
                if let Page::Import(many) = self.page {
                    self.pick(many)
                }
            }
            Apply => self.apply(),
            Compare if self.page == Page::Compare => {
                self.pair = Some(!self.use_pair());
                self.dragging = false;
                self.slider = None;
            }
            Reset(all) if all || custom::changed(self.items[self.selected].texture) => {
                self.goto(Page::Reset(all))
            }
            Details if self.page == Page::Compare => {
                self.details = !self.details;
                self.detail_page = self.index / draw::LINES;
                self.slider = None;
                self.dragging = false;
            }
            ReviewItem(index)
                if self.details && self.review.as_ref().is_some_and(|r| index < r.items.len()) =>
            {
                self.index = index;
                self.split = 0.5;
                self.details = false;
                self.focus = None;
            }
            _ => {}
        }
        false
    }
    pub(super) fn pointer(&mut self, p: (f32, f32)) {
        self.focus = None;
        if self.dragging
            && p != (-1., -1.)
            && let Some([x, _, w, _]) = self.slider
        {
            self.split = ((p.0 - x) / w).clamp(0., 1.);
        }
    }
    pub(super) fn press(&mut self, p: (f32, f32)) {
        if self.job.is_none() && self.slider.is_some_and(|r| contains(r, p)) {
            self.dragging = true;
            self.pointer(p);
        }
    }
    pub(super) fn end_drag(&mut self) -> bool {
        std::mem::take(&mut self.dragging)
    }
}

impl Ui {
    pub(super) fn art_comparison(&self) -> f32 {
        self.art_editor.as_ref().map_or(0.5, |editor| editor.split)
    }
    pub(super) fn adjust_art_comparison(&mut self, delta: f32) {
        if let Some(editor) = &mut self.art_editor {
            if editor.page == Page::Compare && editor.job.is_none() && editor.slider.is_some() {
                editor.split = (editor.split + delta).clamp(0., 1.);
            }
        }
    }
    pub(super) fn art_control(&mut self, control: Control) {
        if !matches!(self.view, View::Pause | View::Settings) {
            return;
        }
        let native = self.art_editor.is_some() && matches!(control, Control::Pick | Control::Export(_));
        if native { self.begin_native_dialog(); }
        if let Some(editor) = &mut self.art_editor {
            if editor.control(control) {
                self.art_editor = None;
            }
        } else if control == Control::Open {
            if self.updates.installing_art() {
                self.notify("美术更新正在进行，请稍后再试");
                return;
            }
            let from_settings = self.view == View::Settings;
            if from_settings && (self.settings_tab != 0 || self.artwork.busy()) {
                return;
            }
            let mut frame = Frame::default();
            if !from_settings && !self.settings.original_art {
                self.draw_story_stage(
                    &mut frame,
                    &self.director.state,
                    self.director.now_ms,
                    false,
                    false,
                );
                self.draw_story_overlays(&mut frame, &self.director.state, self.director.now_ms);
            }
            let mut editor = Editor::new(&frame, self.settings.original_art);
            editor.from_settings = from_settings;
            self.art_editor = Some(editor);
        }
        self.buttons.clear();
        if native { self.end_native_dialog(); }
    }
    pub(super) fn poll_art_editor(&mut self) {
        if let Some(editor) = &mut self.art_editor
            && let Some(message) = editor.tick()
        {
            // Only a committed settings import can transition out of original mode.
            if editor.from_settings && !editor.original && self.settings.original_art {
                self.change_setting(super::settings::SettingChange::OriginalArt(false));
            }
            self.notify(message);
        }
    }
    pub(crate) fn art_drop(&mut self, path: PathBuf) {
        if self.native_window_active() { return; }
        if let Some(e) = &mut self.art_editor
            && e.job.is_none()
            && (e.from_settings || !e.items.is_empty())
            && matches!(e.page, Page::Select | Page::Import(_))
        {
            e.last_drop = Instant::now();
            e.drops.push(path);
        }
    }
    pub(super) fn art_key(&mut self, key: &Key) {
        use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Escape, Space, Tab};
        let Some(editor) = &mut self.art_editor else {
            return;
        };
        if editor.job.is_some() {
            return;
        }
        let controls: Vec<_> = self
            .buttons
            .iter()
            .filter_map(|b| match b.action {
                Action::Customize(c) => Some(c),
                _ => None,
            })
            .collect();
        let action = match key {
            Key::Named(Escape) => Control::Back,
            Key::Named(ArrowLeft | ArrowRight)
                if !editor.more
                    && (editor.page == Page::Compare
                        || (!editor.from_settings && editor.page == Page::Select)) =>
            {
                let d = if matches!(key, Key::Named(ArrowLeft)) {
                    -1
                } else {
                    1
                };
                if editor.page == Page::Select {
                    editor.focus = None
                }
                Control::Step(d)
            }
            Key::Named(Tab | ArrowDown | ArrowUp | ArrowRight | ArrowLeft)
                if !controls.is_empty() =>
            {
                let d = if matches!(key, Key::Named(ArrowUp | ArrowLeft)) {
                    -1
                } else {
                    1
                };
                let index = controls
                    .iter()
                    .position(|c| Some(*c) == editor.focus)
                    .map(|i| shift(i, d, controls.len()))
                    .unwrap_or(0);
                editor.focus = Some(controls[index]);
                return;
            }
            Key::Named(Enter | Space) => {
                if let Some(c) = editor.focus.filter(|c| controls.contains(c)) {
                    c
                } else if let Some(control) = editor.default_control() {
                    control
                } else {
                    return;
                }
            }
            _ => return,
        };
        self.art_control(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clannad_remake::assets::art;
    #[test]
    fn native_window_prevents_background_art_drops_and_restores_the_same_editor() {
        let (mut ui,path)=super::super::tests::temporary_ui("art-native-drop-owner");
        ui.settings.no_window_animation=true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::Customize(Control::Open));
        assert!(ui.art_editor.as_ref().unwrap().from_settings);
        let image=path.join("CGNG10.png");
        ui.begin_native_dialog();
        ui.art_drop(image.clone());
        assert!(ui.art_editor.as_ref().unwrap().drops.is_empty());
        ui.end_native_dialog();
        ui.art_drop(image.clone());
        assert_eq!(ui.art_editor.as_ref().unwrap().drops,vec![image]);
        std::fs::remove_dir_all(path).unwrap();
    }
    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_art_import_reuses_captions_and_excludes_settings_behind_it() {
        let (mut ui, path) = super::super::tests::temporary_ui("a11y-art-modal");
        ui.settings.no_window_animation = true;
        ui.perform(Action::Open(View::Settings));
        ui.perform(Action::Customize(Control::Open));
        let frame = ui.frame();
        let start = frame.accessible_modal_start.unwrap();
        assert!(ui.accessibility.targets().iter().all(|target| matches!(target.action,
            Action::Customize(_) | Action::Ignore)));
        for text in frame.text.iter().skip(start) {
            if let Some(owner) = &text.accessible_owner {
                let target = ui.accessibility.targets().iter().find(|target| &target.id == owner).unwrap();
                assert!(target.name.contains(&clannad_remake::accessibility::speech::clean(&text.value)));
            }
        }
        let target = ui.accessibility.targets().iter().find(|target| target.id == "art/Pick").unwrap();
        assert!(target.name.contains("导入图片") && target.name.contains("PNG"));
        ui.escape();
        assert!(ui.art_editor.is_none());
        assert_eq!(ui.view, View::Settings);
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn art_editor_settings_only_switches_after_a_successful_import() {
        let (mut ui, root) = super::super::tests::temporary_ui("art-editor-settings");
        ui.perform(Action::Open(View::Settings));
        ui.settings_tab = 0;
        ui.settings.original_art = true;
        ui.menu.tick(440, true);
        ui.frame();
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Customize(Control::Open)))
        );
        ui.perform(Action::Customize(Control::Open));
        ui.frame();
        assert!(
            ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Customize(Control::Pick)))
        );
        assert!(
            !ui.buttons
                .iter()
                .any(|b| matches!(b.action, Action::Customize(Control::Export(_))))
        );
        ui.perform(Action::Customize(Control::More));
        assert!(
            ui.frame()
                .text
                .iter()
                .any(|t| t.value.contains("CGNG10.png"))
        );
        ui.perform(Action::Back);
        assert!(!ui.art_editor.as_ref().unwrap().more);

        let complete = |ui: &mut Ui, outcome| {
            let (tx, rx) = mpsc::channel();
            ui.art_editor.as_mut().unwrap().job = Some(("导入", rx));
            tx.send(outcome).unwrap();
            ui.poll_art_editor();
        };
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("images.zip");
        custom::export(&[art("CGNG10").unwrap().texture], true, &file).unwrap();
        let preview = || {
            Ok(Done::Checked(
                custom::review_import(std::slice::from_ref(&file)).unwrap(),
            ))
        };
        complete(&mut ui, preview());
        let frame = ui.frame();
        assert!(frame.edit_preview.is_some());
        assert!(frame.text.iter().any(|t| t.value.contains("切换并应用")));
        assert!(!frame.text.iter().any(|t| t.value.contains("其他场景")));
        #[cfg(feature = "accessibility")]
        {
            ui.perform(Action::Customize(Control::Compare));
            ui.frame();
            ui.accessibility_focus("art/comparison");
            let settings = serde_json::to_value(&ui.settings).unwrap();
            let before = ui.art_comparison();
            ui.key_pressed(&Key::Named(NamedKey::ArrowRight));
            assert!((ui.art_comparison() - before - 0.01).abs() < 0.0001);
            assert_eq!(serde_json::to_value(&ui.settings).unwrap(), settings);
            assert!(ui.accessibility.targets().iter().any(|target| target.id == "art/comparison" && target.name.contains("51%")));
        }
        ui.perform(Action::Customize(Control::Cancel));
        assert!(ui.settings.original_art);
        assert!(ui.art_editor.as_ref().unwrap().review.is_none());
        complete(&mut ui, preview());
        complete(&mut ui, Err(anyhow::anyhow!("写入失败")));
        assert!(ui.settings.original_art);
        complete(&mut ui, Ok(Done::Applied(1)));
        assert!(!ui.settings.original_art);
        assert!(ui.art_editor.as_ref().unwrap().review.is_none());
        ui.perform(Action::ReturnFromSettings);
        assert!(ui.art_editor.is_none());
        assert_eq!(ui.view, View::Settings);
        std::fs::remove_dir_all(root).ok();
    }
    #[test]
    fn art_editor_pause_scene_filters_original_and_keeps_position() {
        let (mut ui, root) = super::super::tests::temporary_ui("art-editor-pause");
        ui.perform(Action::Jump("hill.question".into()));
        ui.director.state.resource = "BG044".into();
        ui.director.state.portraits = vec!["CGNG10".into(), "CGRY10".into()];
        ui.director.state.transition = None;
        ui.settings.original_art = false;
        ui.perform(Action::Open(View::Pause));
        ui.menu.tick(440, true);
        let frame = ui.frame();
        assert!(frame.text.iter().any(|t| t.value == "美术自定义"));
        let before = ui.director.snapshot();
        ui.perform(Action::Customize(Control::Open));
        let frame = ui.frame();
        let e = ui.art_editor.as_ref().unwrap();
        assert_eq!(e.items.len(), 3);
        assert_eq!(e.items[0].resource, "CGNG10");
        assert!(frame.text.iter().any(|t| t.value == "替换图片"));
        #[cfg(feature = "accessibility")]
        assert_eq!(ui.accessibility.navigation_focus(), Some("art/Select(0)"));
        ui.menu_key(&Key::Named(NamedKey::Enter));
        ui.frame();
        assert!(matches!(
            ui.art_editor.as_ref().unwrap().page,
            Page::Inspect(0)
        ));
        ui.escape();
        ui.escape();
        assert!(ui.art_editor.is_none());
        assert_eq!(ui.view, View::Pause);
        assert_eq!(before, ui.director.snapshot());
        ui.settings.original_art = true;
        ui.perform(Action::Customize(Control::Open));
        ui.frame();
        assert!(ui.art_editor.as_ref().unwrap().items.is_empty());
        assert!(!ui.buttons.iter().any(|b| matches!(
            b.action,
            Action::Customize(Control::Export(_) | Control::Pick | Control::Import(_))
        )));
        std::fs::remove_dir_all(root).ok();
    }
    #[test]
    fn art_editor_cross_scene_review_warns_and_can_be_cancelled() {
        let root = std::env::temp_dir().join(format!("art-editor-preview-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bg = art("BG044").unwrap();
        let portrait = art("CGNG10").unwrap();
        let mut stage = Frame::default();
        stage.image(bg.sprite_rect, bg.texture, 1.);
        stage.image(bg.sprite_rect, bg.texture, 1.);
        stage.image(portrait.sprite_rect, portrait.texture, 0.);
        let mut e = Editor::new(&stage, false);
        assert_eq!(e.items.len(), 1);
        let file = root.join("CGNG10.png");
        custom::export(&[portrait.texture], false, &file).unwrap();
        e.prepare(vec![file, root.join("skip.png")]);
        let deadline = Instant::now() + Duration::from_secs(45);
        while e.job.is_some() {
            assert!(Instant::now() < deadline);
            e.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(e.error.is_empty(), "{}", e.error);
        let draw = |e: &mut Editor| {
            let mut frame = Frame::default();
            e.draw(&mut frame, &mut vec![], (-1., -1.), false);
            frame
        };
        let frame = draw(&mut e);
        assert!(frame.edit_preview.is_some());
        assert!(
            frame
                .text
                .iter()
                .any(|t| t.value.contains("其他场景") && t.value.contains("已跳过 1"))
        );
        e.control(Control::Details);
        assert!(draw(&mut e).text.iter().any(|t| t.value == "skip.png"));
        e.control(Control::Details);
        e.control(Control::Compare);
        draw(&mut e);
        let [x, y, w, _] = e.slider.unwrap();
        e.press((x + w * 0.7, y + 5.));
        assert!(e.end_drag() && (e.split - 0.7).abs() < 0.001);
        e.control(Control::Back);
        assert!(e.review.is_none() && e.job.is_none() && e.page == Page::Select);
        assert!(draw(&mut e).edit_preview.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
