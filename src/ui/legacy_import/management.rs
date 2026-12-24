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
        if state.running() {
            return true;
        }
        if state.first_run || matches!(state.stage, Stage::Home) {
            return false;
        }
        self.reset_legacy_import();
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
        if !matches!(state.stage, Stage::Export(_)) {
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

    pub(super) fn draw_management(&mut self, f: &mut Frame) -> bool {
        let state = &self.legacy_import;
        if matches!(
            state.stage,
            Stage::Editing
                | Stage::Installation
                | Stage::Running(_)
                | Stage::Preview(_)
                | Stage::Done { .. }
        ) {
            return false;
        }
        let buttons = &mut self.buttons;
        let cursor = self.cursor;
        buttons.clear();
        f.begin_modal();
        let wide = matches!(state.stage, Stage::Export(_));
        let x = if wide { 465. } else { 743. };
        management_background(f, self.surface_bounds, x);
        let left = x + 52.;
        let width = 1228. - left;
        if !state.running() {
            import_button(
                f,
                buttons,
                cursor,
                "transfer.back",
                if matches!(state.stage, Stage::Home) {
                    "‹  特别收录"
                } else {
                    "‹  存档管理"
                },
                [1090., 30., 138., 39.],
                Action::Back,
                false,
            );
        }
        if let Stage::Export(data) = &state.stage {
            draw_export(f, buttons, cursor, state, data, left, width);
            return true;
        }
        extras::label(
            f,
            "transfer.en",
            "Save Data",
            [left, 136., width, 110.],
            76.,
            extras::ROMAN,
            extras::GREEN,
            1.,
        );
        label(
            f,
            "transfer.cn",
            "存档管理",
            [left, 247., width, 46.],
            26.,
            INK,
            false,
        );
        f.text.last_mut().unwrap().accessible_heading = Some(0);
        f.rect([left + 124., 266., 48., 1.], [0.65, 0.54, 0.36, 1.]);
        if matches!(state.stage, Stage::Home) {
            for (i, (name, desc, control)) in [
                ("导入存档", "从原版游戏或其他设备继续", Control::Import),
                ("导出存档", "将当前进度保存为原版存档", Control::Export),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 326. + i as f32 * 108.;
                let rect = [left, y, width, 108.];
                let hover = contains(rect, cursor);
                if hover {
                    f.rect(rect, [0.905, 0.93, 0.87, 1.]);
                }
                f.rect([left, y, width, 1.], [0.78, 0.82, 0.73, 1.]);
                let ink = [0.21, 0.38, 0.31, 1.];
                let h = if i == 0 { 1. } else { -1. };
                let y0 = y + 43. + 10. * h;
                for (a, b) in [
                    ([0., -19. * h], [0., 0.]),
                    ([-6., -6. * h], [0., 0.]),
                    ([6., -6. * h], [0., 0.]),
                ] {
                    settings_design::line(
                        f,
                        [left + 26. + a[0], y0 + a[1]],
                        [left + 26. + b[0], y0 + b[1]],
                        ink,
                    );
                }
                for (a, b) in [
                    ([-17., 0.], [-17., 10.]),
                    ([-17., 10.], [17., 10.]),
                    ([17., 10.], [17., 0.]),
                ] {
                    settings_design::line(
                        f,
                        [left + 26. + a[0], y + 55. + a[1]],
                        [left + 26. + b[0], y + 55. + b[1]],
                        ink,
                    );
                }
                label(
                    f,
                    &format!("transfer.option{i}"),
                    name,
                    [left + 70., y + 17., width - 110., 39.],
                    24.,
                    INK,
                    false,
                );
                label(
                    f,
                    &format!("transfer.hint{i}"),
                    desc,
                    [left + 70., y + 57., width - 90., 32.],
                    16.,
                    MUTED,
                    false,
                );
                label(
                    f,
                    &format!("transfer.more{i}"),
                    "›",
                    [1210., y + 31., 24., 42.],
                    26.,
                    ACCENT,
                    false,
                );
                let mut button = Button::named(format!("transfer/option/{i}"), name, rect, Action::LegacyImport(control));
                for text in f.text.iter_mut().filter(|text| text.id == format!("transfer.option{i}") || text.id == format!("transfer.hint{i}")) {
                    button.add_caption(text);
                }
                buttons.push(button);
            }
            f.rect([left, 542., width, 1.], [0.78, 0.82, 0.73, 1.]);
        } else if let Stage::Exported(path, count) = &state.stage {
            label(
                f,
                "transfer.ready",
                &if *count == 0 {
                    "已导出进度，未包含存档位".into()
                } else {
                    format!("已导出 {count} 个存档和游戏进度")
                },
                [left, 330., width, 43.],
                24.,
                INK,
                true,
            );
            label(
                f,
                "transfer.where",
                &display_path(path),
                [left, 393., width, 140.],
                16.,
                MUTED,
                false,
            );
            label(
                f,
                "transfer.tip",
                "在另一台设备选择此目录即可导入。",
                [left, 540., width, 55.],
                16.,
                INK,
                false,
            );
            import_button(
                f,
                buttons,
                cursor,
                "transfer.done",
                "完成",
                [left, 620., 140., 46.],
                Action::Back,
                true,
            );
        } else {
            label(
                f,
                "transfer.wait",
                if matches!(state.stage, Stage::Preparing(_)) {
                    "正在核对存档与剧情位置…"
                } else {
                    "正在导出并回读检查…"
                },
                [left, 350., width, 60.],
                20.,
                INK,
                false,
            );
            f.announce_last_text();
        }
        true
    }
}

fn management_background(f: &mut Frame, [left, top, width, height]: Rect, split: f32) {
    // Extend only the artwork and paper past the safe area, as in Extras.
    let start = f.quads.len();
    extras::cover(f, "uphill", [left, top, split - left, height], 0.46, 1.);
    f.rect(
        [split, top, left + width - split, height],
        [0.973, 0.974, 0.942, 1.],
    );
    f.rect([split + 52., top, 6., 64. - top], [0.65, 0.72, 0.57, 1.]);
    for quad in &mut f.quads[start..] {
        quad.placement = crate::render::layout::Placement::Surface;
    }
}

pub(super) fn selectors(
    f: &mut Frame,
    buttons: &mut Vec<Button>,
    cursor: (f32, f32),
    p: &Preview,
    global: bool,
    read: bool,
) {
    import_button(
        f,
        buttons,
        cursor,
        "import.all",
        if p.selected.is_empty() {
            "全选档位"
        } else {
            "取消全选"
        },
        [887., 183., 119., 37.],
        Action::LegacyImport(Control::All),
        false,
    );
    if p.retry {
        return;
    }
    import_button(
        f,
        buttons,
        cursor,
        "import.global",
        if global {
            "✓  全局进度"
        } else {
            "全局进度"
        },
        [466., 183., 145., 37.],
        Action::LegacyImport(Control::Global),
        global,
    );
    if !p.plan.progress.read_nodes.is_empty() {
        import_button(
            f,
            buttons,
            cursor,
            "import.read",
            &format!(
                "{}已读 {}",
                if read { "✓  " } else { "" },
                p.plan.progress.read_nodes.len()
            ),
            [621., 183., 170., 37.],
            Action::LegacyImport(Control::Read),
            read,
        );
    }
}

pub(super) const EXPORT_ROWS: Rect = [517., 291., 711., ROW_HEIGHT * VISIBLE_ROWS as f32];

fn draw_export(
    f: &mut Frame,
    buttons: &mut Vec<Button>,
    cursor: (f32, f32),
    state: &State,
    data: &transfer::Export,
    left: f32,
    width: f32,
) {
    label(
        f,
        "transfer.heading",
        state.path_title(),
        [left, 77., width, 53.],
        31.,
        INK,
        true,
    );
    label(
        f,
        "transfer.path_label",
        state.path_label(),
        [left, 141., 120., 31.],
        16.,
        INK,
        false,
    );
    let path = [left, 173., width - 144., 49.];
    f.rect(path, [1., 1., 0.99, 1.]);
    outline(f, path, if state.input_focused { ACCENT } else { BORDER });
    let shown = if state.root.is_empty() {
        "请选择导出的目标文件夹".to_string()
    } else {
        field_tail(&state.root)
    };
    label(
        f,
        "transfer.path",
        &shown,
        [left + 12., 184., width - 168., 30.],
        16.,
        MUTED,
        false,
    );
    path_input(f, buttons, "transfer/path", path, ["transfer.path_label", "transfer.path"]);
    import_button(
        f,
        buttons,
        cursor,
        "transfer.folder",
        "选择文件夹",
        [left + width - 139., 173., 139., 49.],
        Action::LegacyImport(Control::Browse),
        true,
    );
    label(
        f,
        "transfer.summary",
        &format!("游戏存档   {} / {}", data.selected.len(), data.rows.len()),
        [left, 247., width - 160., 32.],
        19.,
        INK,
        true,
    );
    import_button(
        f,
        buttons,
        cursor,
        "transfer.all",
        if data.needs_template() {
            "选择模板"
        } else if data.selected.is_empty() {
            "全选档位"
        } else {
            "取消全选"
        },
        [1100., 240., 128., 38.],
        Action::LegacyImport(if data.needs_template() {
            Control::Template
        } else {
            Control::All
        }),
        false,
    );
    for (i, row) in data
        .rows
        .iter()
        .enumerate()
        .skip(data.scroll)
        .take(VISIBLE_ROWS)
    {
        let y = 291. + (i - data.scroll) as f32 * ROW_HEIGHT;
        let rect = [left, y, width - 12., ROW_HEIGHT];
        let yes = data.selected.contains(&i);
        f.rect([left, y, width - 12., 1.], [0.81, 0.85, 0.77, 1.]);
        let (desc, target) = match &row.data {
            Ok(pos) => {
                if contains(rect, cursor) || data.focus == Some(i) {
                    f.rect(rect, [0.885, 0.93, 0.86, 1.]);
                }

                (
                    format!(
                        "{}   {}",
                        pos.title,
                        pos.text.chars().take(13).collect::<String>()
                    ),
                    if yes {
                        format!("{:04}.sav", row.slot - 1)
                    } else {
                        "跳过".into()
                    },
                )
            }
            Err(reason) => (reason.chars().take(26).collect(), "无法导出".into()),
        };
        let check = [left + 5., y + 11., 16., 16.];
        if yes {
            f.rect(check, [0.19, 0.36, 0.27, 1.]);
            settings_design::line(f, [left + 8., y + 19.], [left + 12., y + 23.], [1.; 4]);
            settings_design::line(f, [left + 12., y + 23.], [left + 18., y + 15.], [1.; 4]);
        } else {
            outline(f, check, BORDER);
        }
        for (key, value, x, w) in [
            ("label", &row.label, 33., 108.),
            ("desc", &desc, 142., 438.),
            ("target", &target, 595., 104.),
        ] {
            label(
                f,
                &format!("transfer.{key}{i}"),
                value,
                [left + x, y + 7., w, 26.],
                15.,
                if yes { INK } else { MUTED },
                false,
            );
        }
        let id = format!("transfer/slot/{i}");
        let mut button = Button::named(id.clone(), if yes { "已选中" } else { "未选中" }, rect, Action::LegacyImport(Control::Toggle(i)));
        button.enabled = row.data.is_ok();
        for text in f.text.iter_mut().filter(|text| ["label", "desc", "target"].iter().any(|part| text.id == format!("transfer.{part}{i}"))) {
            button.add_caption(text);
        }
        buttons.push(button);
    }
    if data.rows.is_empty() {
        label(
            f,
            "transfer.empty",
            "暂无游戏存档，仍可导出全局进度。",
            [left, 310., width, 35.],
            16.,
            MUTED,
            false,
        );
    }
    draw_scrollbar(f, EXPORT_ROWS, data.rows.len(), data.scroll);
    let p = &data.progress;
    label(
        f,
        "transfer.global",
        &format!(
            "全局进度随档导出    {} 张 CG  ·  {} 首音乐  ·  {} 项成就",
            p.cg.len(),
            p.music.len(),
            p.achievements.len()
        ),
        [left, 497., width - 190., 36.],
        16.,
        INK,
        false,
    );
    if !p.read.is_empty() && !data.read_available {
        label(
            f,
            "transfer.no_read",
            "缺少 read.sav，已读记录将跳过",
            [977., 493., 251., 35.],
            15.,
            MUTED,
            false,
        );
    } else if !p.read.is_empty() {
        import_button(
            f,
            buttons,
            cursor,
            "transfer.read",
            &format!(
                "{}已读记录  {}",
                if data.read { "✓  " } else { "" },
                p.read.len()
            ),
            [1040., 489., 188., 40.],
            Action::LegacyImport(Control::Read),
            data.read,
        );
    }
    label(
        f,
        "transfer.scope",
        "新建独立的 savedata_zh 文件夹，保留本机存档。收藏、回顾和时间线记录仅保留在本机。",
        [left, 549., width, 55.],
        15.,
        MUTED,
        false,
    );
    label(
        f,
        "transfer.error",
        &state.note,
        [left, 616., width - 178., 70.],
        15.,
        INK,
        false,
    );
    if !data.can_write() {
        label(
            f,
            "transfer.unavailable",
            "暂无可导出内容",
            [1062., 616., 166., 49.],
            16.,
            MUTED,
            false,
        );
        return;
    }
    import_button(
        f,
        buttons,
        cursor,
        "transfer.write",
        if data.selected.is_empty() {
            "仅导出进度"
        } else {
            "确认导出"
        },
        [1062., 616., 166., 49.],
        Action::LegacyImport(Control::Write),
        true,
    );
}

#[test]
fn save_management_and_export_cover_the_surface() {
    use crate::render::layout::{Layout, Placement};
    for (screen, safe) in [
        ([2160., 1080.], [0., 0., 2160., 1080.]),
        ([1920., 1080.], [0., 0., 1920., 1080.]),
        ([2400., 1080.], [92., 0., 2260., 1040.]),
        ([1600., 1200.], [0., 24., 1600., 1128.]),
    ] {
        let layout = Layout::new(screen, safe, true);
        for split in [743., 465.] {
            let mut f = Frame::default();
            management_background(&mut f, layout.surface_bounds(), split);
            assert_eq!(f.quads.len(), 3);
            assert!(f.quads.iter().all(|q| q.placement == Placement::Surface));
            let edge = layout.ui.point([split, 0.])[0];
            for (quad, (start, end)) in f.quads.iter().zip([(0., edge), (edge, screen[0])]) {
                let [x, y, w, h] = quad.rect;
                let [left, top] = layout.ui.point([x, y]);
                let [right, bottom] = layout.ui.point([x + w, y + h]);
                assert!((left - start).abs() < 0.01 && (right - end).abs() < 0.01);
                assert!(top.abs() < 0.01 && (bottom - screen[1]).abs() < 0.01);
            }
        }
    }
}
