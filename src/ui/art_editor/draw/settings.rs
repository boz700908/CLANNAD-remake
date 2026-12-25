//! The settings importer has no scene selection. Only the two decorative
//! remake textures are used here, regardless of which art mode is active.
use super::*;
use clannad_remake::assets::art;

impl Editor {
    pub(super) fn settings_import(&self, p: &mut Canvas) {
        let y = 222.;
        p.card([368., y, 544., 276.]);
        let cursor = p.cursor;
        if self.more {
            p.cursor = (-1., -1.);
        }
        p.image(
            [385., y + 15., 45., 37.],
            CONFIRM_TEXTURE,
            [0., 0., 160. / 384., 130. / 144.],
        );
        p.text([438., y + 12., 130., 42.], "美术自定义", 20., INK, true);
        p.f.text.last_mut().unwrap().accessible_heading = Some(0);
        p.rule(570., y + 33., 801.);
        let help = p.target([811., y + 12., 42., 42.], Control::More);
        p.circle(
            832.,
            y + 33.,
            20.,
            PINE,
            if self.more { 0.1 } else { 0.09 * help },
        );
        rounded(p.f, [823., y + 24., 18., 18.], color(INK, 0.9), 9., 1.3);
        p.text([823., y + 11.5, 18., 42.], "?", 14., INK, false);
        let close = p.target([857., y + 12., 42., 42.], Control::Close);
        p.circle(878., y + 33., 20., PINE, 0.09 * close);
        p.f.icon([868., y + 23., 20., 20.], UiIcon::Close, color(INK, 0.94));

        let r = [392., y + 68., 496., 150.];
        let hot = p.target(r, Control::Pick);
        let mint = [232, 244, 237];
        rounded(p.f, r, color(mint, 1.), 5., 0.);
        if let Some(bg) = art("BG014") {
            p.image([516., r[1], 372., 150.], bg.texture, [0., 0.14, 1., 0.716]);
            p.f.horizontal_gradient([516., r[1], 70., 150.], color(mint, 1.), color(mint, 0.98));
            p.f.horizontal_gradient([586., r[1], 169., 150.], color(mint, 0.98), color(mint, 0.));
        }
        if let Some(actor) = art("CGNG10") {
            let width = 252. + hot * 7.;
            let left = 777. - width * 0.5;
            let visible = r[0] + r[2] - left;
            p.image(
                [left, r[1], visible, 150.],
                actor.texture,
                [0., 0.005, visible / width, 150. / (width * 0.75)],
            );
        }
        rounded(p.f, r, color(PINE, 0.14 + hot * 0.54), 5., 1.);
        p.icon(Icon::AddImage, 428., y + 116. - hot, 23., PINE);
        p.text([451., y + 96., 145., 40.], "导入图片", 21., PINE, true);
        p.bind_caption(Control::Pick);
        p.text(
            [417., y + 131., 240., 30.],
            "读取 art-edit/import 目录",
            15.,
            INK,
            true,
        );
        p.bind_caption(Control::Pick);
        p.text(
            [417., y + 164., 204., 26.],
            "PNG    WebP    ZIP",
            14.,
            MUTED,
            true,
        );
        p.bind_caption(Control::Pick);
        if self.error.is_empty() {
            p.text(
                [392., y + 223., 300., 44.],
                "确认预览后才会替换",
                14.,
                MUTED,
                true,
            );
        } else {
            let label = shorten(&self.error, 44);
            let split = label.chars().count() > 22;
            for (i, part) in label.chars().collect::<Vec<_>>().chunks(22).enumerate() {
                let top = y + 223. + if split { i as f32 * 21. } else { 11. };
                p.text(
                    [392., top, 345., 22.],
                    part.iter().collect::<String>(),
                    14.,
                    AMBER,
                    true,
                );
            }
        }
        if custom::has_changes() {
            p.link(
                [746., y + 223., 148., 44.],
                Control::Reset(true),
                "全部恢复默认",
                Some(Icon::Restore),
                false,
            );
        }

        if self.more {
            p.f.begin_overlay();
            p.cursor = cursor;
            p.hovered = None;
            p.card([609., y + 60., 278., 111.]);
            for (i, (key, value)) in [
                ("命名", "用素材编号，如 CGNG10.png"),
                ("尺寸", "与导出的图片一致"),
                ("立绘", "保留透明背景"),
            ]
            .into_iter()
            .enumerate()
            {
                let top = y + 71. + i as f32 * 30.;
                p.text([626., top, 40., 29.], key, 15., PINE, true);
                p.text([672., top, 208., 29.], value, 14., INK, true);
            }
        }
    }
}
