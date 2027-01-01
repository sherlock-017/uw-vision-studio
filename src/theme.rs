//! Consistent desktop spacing, contrast and line icons across workspaces.
use egui::*;
// The interface has a fixed dark palette, independent of Windows app mode.
pub const BG: Color32 = rgb(0x0e1117);
pub const BAR: Color32 = rgb(0x141920);
pub const PANEL: Color32 = rgb(0x191f28);
pub const RAISED: Color32 = rgb(0x222b37);
pub const HOVER: Color32 = rgb(0x2c3949);
pub const EDGE: Color32 = rgb(0x303b49);
pub const TEXT: Color32 = rgb(0xeef3fa);
pub const SUB: Color32 = rgb(0xb3c1d2);
pub const DIM: Color32 = rgb(0x93a5ba);
pub const MINT: Color32 = rgb(0x59dbbe);
pub const TEAL: Color32 = rgb(0x173e3d);
pub const AMBER: Color32 = rgb(0xffbf69);
pub const RED: Color32 = rgb(0xff8888);
pub const INK: Color32 = rgb(0x082628);
pub const BLUE: Color32 = rgb(0x84bafa);
pub const BLUE_BG: Color32 = rgb(0x1d3552);
pub const FOCUS: Color32 = rgb(0x539cf6);
pub const ACCENT: Color32 = rgb(0x2467cf);
pub const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
/// Keep the whole workbench reachable on small Windows desktops, taking
/// title bar, taskbar and DPI from the *actual* client area. Restore the
/// user's requested scale when the window is enlarged again.
#[derive(Clone, Copy, Default)]
struct ClientZoom {
    requested: f32,
    last: f32,
}
pub fn fit_client(ctx: &Context) {
    let current = ctx.zoom_factor();
    let size = ctx.content_rect().size() * current;
    if size.x < 300. || size.y < 200. {
        return;
    }
    let id = Id::new("client-zoom");
    let next = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ClientZoom>(id);
        if (current - state.last).abs() > 0.001 {
            state.requested = current;
        }
        let limit = (((size.x / 1060.).min(size.y / 680.) + 1e-4) * 100.).floor() / 100.;
        let chosen = state.requested.min(limit).max(0.72);
        state.last = chosen;
        chosen
    });
    if (next - current).abs() > 0.001 {
        ctx.set_zoom_factor(next);
    }
}
pub fn setup(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/Deng.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert("zh".into(), FontData::from_owned(data).into());
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.get_mut(&family).unwrap().push("zh".into());
            }
            break;
        }
    }
    for (key, path) in [
        ("ui", "C:/Windows/Fonts/segoeui.ttf"),
        ("ui-bold", "C:/Windows/Fonts/seguisb.ttf"),
        ("zh-bold", "C:/Windows/Fonts/msyhbd.ttc"),
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert(key.into(), FontData::from_owned(data).into());
            if key == "ui" {
                fonts
                    .families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, key.into());
            }
        }
    }
    let mut family = vec![];
    for key in ["ui-bold", "zh-bold"] {
        if fonts.font_data.contains_key(key) {
            family.push(key.to_owned())
        }
    }
    family.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), family);
    ctx.set_fonts(fonts);
    let mut st = Style {
        visuals: Visuals::dark(),
        ..Style::default()
    };
    st.visuals.panel_fill = BG;
    st.visuals.window_fill = BAR;
    st.visuals.window_stroke = Stroke::new(1_f32, EDGE);
    st.visuals.window_corner_radius = CornerRadius::same(12);
    st.visuals.override_text_color = Some(TEXT);
    st.visuals.extreme_bg_color = BG;
    st.visuals.faint_bg_color = PANEL;
    st.visuals.selection.bg_fill = BLUE_BG;
    st.visuals.selection.stroke = Stroke::new(1_f32, BLUE);
    st.visuals.hyperlink_color = BLUE;
    st.visuals.text_cursor.stroke = Stroke::new(1.5_f32, BLUE);
    st.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, SUB);
    st.visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    st.visuals.widgets.noninteractive.bg_fill = PANEL;
    st.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, EDGE);
    for (v, fill) in [
        (&mut st.visuals.widgets.inactive, RAISED),
        (&mut st.visuals.widgets.hovered, HOVER),
        (&mut st.visuals.widgets.active, BLUE_BG),
        (&mut st.visuals.widgets.open, BLUE_BG),
    ] {
        v.weak_bg_fill = fill;
        v.bg_fill = fill;
        v.fg_stroke = Stroke::new(1.4_f32, TEXT);
        v.bg_stroke = Stroke::new(1_f32, EDGE);
        v.corner_radius = CornerRadius::same(6);
        v.expansion = 0.;
    }
    st.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, rgb(0x516479));
    st.visuals.widgets.active.bg_stroke = Stroke::new(1_f32, FOCUS);
    st.visuals.widgets.open.bg_stroke = Stroke::new(1_f32, FOCUS);
    st.visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, BLUE);
    st.visuals.slider_trailing_fill = true;
    st.visuals.disabled_alpha = 0.62;
    st.visuals.interact_cursor = Some(CursorIcon::PointingHand);
    st.spacing.item_spacing = vec2(8., 8.);
    st.spacing.button_padding = vec2(10., 6.);
    st.spacing.interact_size = vec2(32., 30.);
    st.spacing.combo_height = 340.;
    st.spacing.scroll.dormant_handle_opacity = 0.6;
    st.spacing.scroll.floating_width = 3.5;
    st.spacing.scroll.bar_width = 7.;
    st.spacing.scroll.foreground_color = true;
    st.spacing.text_edit_width = 150.;
    st.spacing.window_margin = Margin::same(17);
    for (k, s) in [
        (TextStyle::Body, 14.),
        (TextStyle::Button, 14.),
        (TextStyle::Small, 12.),
        (TextStyle::Heading, 19.),
    ] {
        st.text_styles.insert(k, FontId::proportional(s));
    }
    // eframe receives the system preference after app construction. Set both
    // slots before the first frame so a late change cannot reset widget colors.
    ctx.set_theme(Theme::Dark);
    ctx.set_style_of(Theme::Light, st.clone());
    ctx.set_style_of(Theme::Dark, st);
}
pub fn title(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).font(heavy(16.)).color(TEXT));
}
pub fn sub(ui: &mut Ui, t: impl Into<String>) {
    ui.label(RichText::new(t.into()).size(13.).color(SUB));
}
pub fn line(ui: &mut Ui) {
    ui.add_space(3.);
    ui.separator();
    ui.add_space(3.);
}
pub fn tag(ui: &mut Ui, t: impl Into<String>, c: Color32) {
    ui.label(RichText::new(t.into()).size(13.).color(c));
}
pub fn primary(ui: &mut Ui, t: &str) -> Response {
    ui.add(
        Button::new(RichText::new(t).color(Color32::WHITE).font(heavy(14.)))
            .fill(ACCENT)
            .stroke(Stroke::NONE),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn chip(ui: &mut Ui, t: impl Into<String>, on: bool) -> Response {
    ui.add(
        Button::new(RichText::new(t.into()).color(if on { BLUE } else { SUB }))
            .fill(if on { BLUE_BG } else { RAISED })
            .stroke(if on {
                Stroke::new(1_f32, rgb(0x335c8e))
            } else {
                Stroke::NONE
            }),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn txt(p: &Painter, at: Pos2, align: Align2, t: impl ToString, s: f32, c: Color32) {
    p.text(at, align, t, FontId::proportional(s), c);
}
pub fn mono(p: &Painter, at: Pos2, align: Align2, t: impl ToString, s: f32, c: Color32) {
    p.text(at, align, t, FontId::monospace(s), c);
}
pub fn plate(p: &Painter, r: Rect, c: Color32) {
    p.rect_filled(r, 9, c);
    p.rect_stroke(r, 9, Stroke::new(1_f32, EDGE), StrokeKind::Inside);
}
pub fn child(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Ui {
    let mut u = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    u.set_clip_rect(r.intersect(ui.clip_rect()));
    u
}
pub fn panel(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Ui {
    plate(ui.painter(), r, PANEL);
    child(ui, r.shrink(14.), id)
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn image_rect(r: Rect, aspect: f32) -> Rect {
    let size = if r.aspect_ratio() > aspect {
        vec2(r.height() * aspect, r.height())
    } else {
        vec2(r.width(), r.width() / aspect)
    };
    Rect::from_center_size(r.center(), size)
}
pub fn pic(p: &Painter, r: Rect, id: TextureId) {
    p.add(
        egui::epaint::RectShape::filled(r, 6, Color32::WHITE)
            .with_texture(id, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))),
    );
}
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Drive,
    Layout,
    Chart,
    Library,
    Folder,
    Help,
    Camera,
    Grid,
    Split,
    Adjust,
    Play,
    Pause,
    Next,
    Reset,
    Record,
    Expand,
    Close,
    Eye,
    Save,
    Back,
    Light,
    Target,
    Wave,
    Arrow,
    Off,
    Plus,
    Copy,
    Search,
    Check,
    Import,
    Export,
    Spark,
    Chevron,
    Pencil,
    Stop,
    Trash,
    Lock,
    More,
    Table,
    Bolt,
    List,
    ArrowRight,
    Home,
    ZoomIn,
    ZoomOut,
    Undo,
    Redo,
}
pub fn icon(p: &Painter, at: Pos2, i: Icon, s: f32, c: Color32) {
    let tr = |x: f32, y: f32| at + vec2(x - 12., y - 12.) * (s / 24.);
    let st = Stroke::new((s / 13.5).clamp(1.25, 2.1), c);
    let path = |a: &[(f32, f32)]| {
        p.add(Shape::line(a.iter().map(|&(x, y)| tr(x, y)).collect(), st));
    };
    let ring = |x, y, r: f32| {
        p.circle_stroke(tr(x, y), s * r / 24., st);
    };
    let sq = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(tr(x, y), vec2(w, h) * (s / 24.)),
            2,
            st,
            StrokeKind::Middle,
        );
    };
    match i {
        Icon::Plus => {
            path(&[(12., 4.), (12., 20.)]);
            path(&[(4., 12.), (20., 12.)]);
        }
        Icon::Copy => {
            sq(8., 8., 13., 13.);
            path(&[(5., 16.), (3., 16.), (3., 3.), (16., 3.), (16., 5.)]);
        }
        Icon::Search | Icon::ZoomIn | Icon::ZoomOut => {
            ring(10., 10., 7.);
            path(&[(15., 15.), (21., 21.)]);
            if i != Icon::Search {
                path(&[(7., 10.), (13., 10.)])
            }
            if i == Icon::ZoomIn {
                path(&[(10., 7.), (10., 13.)])
            }
        }
        Icon::Check => path(&[(4., 12.), (10., 18.), (20., 6.)]),
        Icon::Import | Icon::Export => {
            path(&[(3., 15.), (3., 21.), (21., 21.), (21., 15.)]);
            path(&[(12., 3.), (12., 15.)]);
            if i == Icon::Import {
                path(&[(7., 10.), (12., 15.), (17., 10.)])
            } else {
                path(&[(7., 8.), (12., 3.), (17., 8.)])
            }
        }
        Icon::Spark => {
            path(&[
                (10., 4.),
                (12., 11.),
                (19., 13.),
                (12., 15.),
                (10., 22.),
                (8., 15.),
                (1., 13.),
                (8., 11.),
                (10., 4.),
            ]);
            path(&[(19., 2.), (19., 8.)]);
            path(&[(16., 5.), (22., 5.)]);
        }
        Icon::Chevron => path(&[(5., 9.), (12., 16.), (19., 9.)]),
        Icon::Pencil => {
            path(&[
                (4., 15.),
                (16., 3.),
                (21., 8.),
                (9., 20.),
                (3., 21.),
                (4., 15.),
            ]);
            path(&[(13., 6.), (18., 11.)]);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_two_pos(tr(5., 5.), tr(19., 19.)), 1, c);
        }
        Icon::Trash => {
            path(&[(3., 6.), (21., 6.)]);
            path(&[(6., 6.), (7., 21.), (17., 21.), (18., 6.)]);
            path(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]);
        }
        Icon::Lock => {
            sq(5., 10., 14., 11.);
            path(&[
                (8., 10.),
                (8., 6.),
                (10., 3.),
                (14., 3.),
                (16., 6.),
                (16., 10.),
            ]);
            path(&[(12., 14.), (12., 17.)]);
        }
        Icon::More => {
            for x in [5., 12., 19.] {
                p.circle_filled(tr(x, 12.), s * 0.08, c);
            }
        }
        Icon::Table => {
            sq(2., 4., 20., 16.);
            path(&[(2., 10.), (22., 10.)]);
            path(&[(9., 4.), (9., 20.)]);
            path(&[(2., 15.), (22., 15.)]);
        }
        Icon::List => {
            for y in [5., 12., 19.] {
                path(&[(3., y), (5., y)]);
                path(&[(9., y), (21., y)]);
            }
        }
        Icon::Bolt => path(&[
            (13., 2.),
            (5., 14.),
            (12., 14.),
            (11., 22.),
            (19., 10.),
            (12., 10.),
            (13., 2.),
        ]),
        Icon::ArrowRight => {
            path(&[(12., 4.), (20., 12.), (12., 20.)]);
            path(&[(3., 12.), (20., 12.)]);
        }
        Icon::Home => path(&[
            (2., 11.),
            (12., 3.),
            (22., 11.),
            (20., 11.),
            (20., 21.),
            (14., 21.),
            (14., 14.),
            (10., 14.),
            (10., 21.),
            (4., 21.),
            (4., 11.),
            (2., 11.),
        ]),
        Icon::Undo | Icon::Redo => {
            let d = if i == Icon::Undo { 1. } else { -1. };
            path(&[(12. - 4. * d, 4.), (12. - 9. * d, 9.), (12. - 4. * d, 14.)]);
            path(&[
                (12. - 9. * d, 9.),
                (12. + 2. * d, 9.),
                (12. + 6. * d, 10.),
                (12. + 8. * d, 13.),
                (12. + 9. * d, 19.),
            ]);
        }
        Icon::Drive => {
            ring(12., 12., 9.5);
            path(&[(16., 6.8), (13., 13.2), (7., 17.), (10.3, 10.6), (16., 6.8)]);
        }
        Icon::Layout => {
            path(&[
                (2., 7.),
                (12., 2.),
                (22., 7.),
                (12., 12.),
                (2., 7.),
                (2., 17.),
                (12., 22.),
                (22., 17.),
                (22., 7.),
            ]);
            path(&[(12., 12.), (12., 22.)]);
        }
        Icon::Chart => {
            path(&[(3., 3.), (3., 21.), (22., 21.)]);
            for (x, y) in [(8., 13.), (13., 6.), (18., 9.)] {
                path(&[(x, y), (x, 17.)]);
            }
        }
        Icon::Library => {
            for y in [3., 14.] {
                sq(2., y, 20., 7.);
                path(&[(6., y + 3.5), (8., y + 3.5)])
            }
        }
        Icon::Folder => {
            path(&[
                (2., 6.),
                (2., 4.),
                (9., 4.),
                (12., 7.),
                (22., 7.),
                (22., 20.),
                (2., 20.),
                (2., 6.),
            ]);
            path(&[(2., 10.), (22., 10.)]);
        }
        Icon::Help => {
            ring(12., 12., 9.5);
            path(&[
                (9., 9.),
                (10., 7.4),
                (13., 7.),
                (15., 9.),
                (14.5, 11.),
                (12., 13.),
                (12., 14.),
            ]);
            ring(12., 17.2, 0.4)
        }
        Icon::Camera => {
            sq(2., 5., 14., 14.);
            path(&[(16., 10.), (22., 6.), (22., 18.), (16., 14.)]);
        }
        Icon::Grid => {
            for x in [3., 14.] {
                for y in [3., 14.] {
                    sq(x, y, 7., 7.)
                }
            }
        }
        Icon::Split => {
            sq(2., 3., 20., 18.);
            path(&[(12., 3.), (12., 21.)]);
        }
        Icon::Adjust => {
            for (x, y) in [(8., 5.), (16., 12.), (10., 19.)] {
                path(&[(2., y), (x - 2., y)]);
                ring(x, y, 2.1);
                path(&[(x + 2., y), (22., y)])
            }
        }
        Icon::Next | Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![tr(6., 3.), tr(19., 12.), tr(6., 21.)],
                c,
                Stroke::NONE,
            ));
            if i == Icon::Next {
                path(&[(21., 4.), (21., 20.)]);
            }
        }
        Icon::Pause => {
            for x in [6., 14.] {
                p.rect_filled(
                    Rect::from_min_size(tr(x, 4.), vec2(4., 16.) * s / 24.),
                    1,
                    c,
                );
            }
        }
        Icon::Reset => {
            let points = (0..24)
                .map(|j| {
                    let a = j as f32 * 0.214 - 2.87;
                    tr(12. + 8.7 * a.cos(), 12. + 8.7 * a.sin())
                })
                .collect();
            p.add(Shape::line(points, st));
            path(&[(2., 4.), (3., 10.), (9., 9.)]);
        }
        Icon::Record => {
            ring(12., 12., 9.5);
            p.circle_filled(at, s * 0.21, c);
        }
        Icon::Expand => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    path(&[
                        (12. + 3. * x, 12. + 9. * y),
                        (12. + 9. * x, 12. + 9. * y),
                        (12. + 9. * x, 12. + 3. * y),
                    ])
                }
            }
        }
        Icon::Close => {
            path(&[(5., 5.), (19., 19.)]);
            path(&[(19., 5.), (5., 19.)]);
        }
        Icon::Eye | Icon::Off => {
            path(&[
                (1., 12.),
                (5., 7.5),
                (12., 5.),
                (19., 7.5),
                (23., 12.),
                (19., 16.5),
                (12., 19.),
                (5., 16.5),
                (1., 12.),
            ]);
            ring(12., 12., 3.);
            if i == Icon::Off {
                path(&[(3., 2.), (21., 22.)]);
            }
        }
        Icon::Save => {
            path(&[
                (3., 3.),
                (17., 3.),
                (21., 7.),
                (21., 21.),
                (3., 21.),
                (3., 3.),
            ]);
            sq(7., 12., 10., 9.);
            path(&[(8., 3.), (8., 8.), (15., 8.), (15., 3.)]);
        }
        Icon::Back => {
            path(&[(12., 4.), (4., 12.), (12., 20.)]);
            path(&[(4., 12.), (21., 12.)]);
        }
        Icon::Light => {
            ring(12., 12., 4.8);
            for j in 0..8 {
                let a = j as f32 * std::f32::consts::FRAC_PI_4;
                path(&[
                    (12. + 8. * a.cos(), 12. + 8. * a.sin()),
                    (12. + 11. * a.cos(), 12. + 11. * a.sin()),
                ])
            }
        }
        Icon::Target => {
            ring(12., 12., 7.8);
            ring(12., 12., 2.);
            for (x, y) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                path(&[(12. + 11. * x, 12. + 11. * y), (12. + 6. * x, 12. + 6. * y)]);
            }
        }
        Icon::Wave => {
            for y in [7., 12., 17.] {
                path(&[(1., y), (7., y - 3.), (16., y + 1.), (23., y - 2.)]);
            }
        }
        Icon::Arrow => path(&[(9., 5.), (16., 12.), (9., 19.)]),
    }
}
pub fn action(
    ui: &mut Ui,
    r: Rect,
    id: impl std::hash::Hash,
    ic: Icon,
    t: &str,
    on: bool,
) -> Response {
    command(
        ui,
        r,
        id,
        Some(ic),
        t,
        if on { Tone::Selected } else { Tone::Quiet },
    )
}

pub fn heavy(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("semibold".into()))
}
pub fn strong(p: &Painter, at: Pos2, a: Align2, t: impl ToString, s: f32, c: Color32) {
    p.text(at, a, t, heavy(s), c);
}
pub fn fit_text(p: &Painter, r: Rect, t: impl ToString, font: FontId, c: Color32) {
    if r.width() <= 1. {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(t.to_string(), font, c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let galley = p.layout_job(job);
    p.galley(
        pos2(r.left(), r.center().y - galley.rect.height() * 0.5),
        galley,
        c,
    );
}
pub fn subtitle(p: &Painter, r: Rect, t: impl ToString) {
    fit_text(p, r, t, FontId::proportional(13.), SUB)
}
pub fn divider(p: &Painter, r: Rect) {
    p.hline(r.x_range(), r.top(), Stroke::new(1_f32, EDGE));
}
pub fn separator(p: &Painter, x: f32, y: f32, h: f32) {
    p.vline(x, y - h * 0.5..=y + h * 0.5, Stroke::new(1_f32, EDGE));
}
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Secondary,
    Quiet,
    Danger,
    Selected,
}
pub fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    crate::shots::track(&id, r.intersect(ui.clip_rect()));
    ui.interact(r, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn command(
    ui: &mut Ui,
    r: Rect,
    id: impl std::hash::Hash,
    ic: Option<Icon>,
    t: &str,
    tone: Tone,
) -> Response {
    let resp = hit(ui, r, id);
    let p = ui.painter();
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let (fg, bg, line) = match tone {
        Tone::Primary => (
            Color32::WHITE,
            if hot { rgb(0x307ae1) } else { ACCENT },
            if hot { BLUE } else { rgb(0x397ddc) },
        ),
        Tone::Secondary => (
            if hot { Color32::WHITE } else { TEXT },
            if hot { HOVER } else { RAISED },
            if hot { DIM } else { EDGE },
        ),
        Tone::Quiet => (
            if hot { TEXT } else { SUB },
            if hot { HOVER } else { Color32::TRANSPARENT },
            Color32::TRANSPARENT,
        ),
        Tone::Danger => (
            RED,
            if hot {
                rgb(0x42252b)
            } else {
                Color32::TRANSPARENT
            },
            Color32::TRANSPARENT,
        ),
        Tone::Selected => (BLUE, BLUE_BG, rgb(0x325781)),
    };
    if bg != Color32::TRANSPARENT {
        p.rect_filled(r, 6, bg);
    }
    if line != Color32::TRANSPARENT || resp.has_focus() {
        p.rect_stroke(
            r,
            6,
            Stroke::new(1_f32, if resp.has_focus() { FOCUS } else { line }),
            StrokeKind::Inside,
        );
    }
    let size = if r.height() <= 29. { 12.5 } else { 13.5 };
    let font = if tone == Tone::Primary {
        heavy(size)
    } else {
        FontId::proportional(size)
    };
    let text = p.layout_no_wrap(t.to_owned(), font, fg);
    let icon_w = if ic.is_none() {
        0.
    } else if t.is_empty() {
        17.
    } else {
        23.
    };
    let start = r.center().x - (text.size().x + icon_w) * 0.5;
    if let Some(ic) = ic {
        icon(p, pos2(start + 8.5, r.center().y), ic, 17., fg)
    }
    if !t.is_empty() {
        p.galley(
            pos2(start + icon_w, r.center().y - text.size().y * 0.5),
            text,
            fg,
        );
    }
    resp
}
pub fn badge(p: &Painter, at: Pos2, t: &str, c: Color32) {
    let g = p.layout_no_wrap(t.to_owned(), FontId::proportional(12.), c);
    let r = rect(at.x, at.y - 10.5, g.size().x + 14., 21.);
    p.rect_filled(r, 4, c.gamma_multiply(0.13));
    p.galley(r.center() - g.size() * 0.5, g, c);
}
pub fn fill_bar(p: &Painter, r: Rect, value: f32, fg: Color32) {
    p.rect_filled(r, 3, EDGE);
    let l = r.width() * value.clamp(0., 1.);
    if l > 0. {
        p.rect_filled(rect(r.left(), r.top(), l, r.height()), 3, fg);
    }
}
pub fn brand(p: &Painter, center: Pos2, s: f32) {
    let r = Rect::from_center_size(center, vec2(s, s));
    p.rect_filled(r, s * 0.25, ACCENT);
    let tr = |x: f32, y: f32| r.min + vec2(x, y) * s;
    for (dy, c) in [(0., Color32::WHITE), (0.21, rgb(0x8ae1ff))] {
        let pts = (0..=32)
            .map(|i| {
                let x = i as f32 / 32.;
                tr(
                    0.155 + x * 0.69,
                    0.395 + dy + 0.075 * (x * std::f32::consts::TAU).sin(),
                )
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(s * 0.088, c)));
    }
}
pub fn pad_row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}
pub fn segment(ui: &mut Ui, r: Rect, key: &str, items: &[&str], current: usize) -> Option<usize> {
    let p = ui.painter().clone();
    p.rect_filled(r, 6, BG);
    let w = (r.width() - 6.) / items.len() as f32;
    let mut clicked = None;
    for (i, t) in items.iter().enumerate() {
        let b = rect(
            r.left() + 3. + i as f32 * w,
            r.top() + 3.,
            w,
            r.height() - 6.,
        );
        let res = hit(ui, b, (key, i));
        let on = current == i;
        if on || res.hovered() {
            p.rect_filled(b, 4, if on { rgb(0x304052) } else { RAISED });
        }
        let col = if on || res.hovered() { TEXT } else { SUB };
        txt(&p, b.center(), Align2::CENTER_CENTER, t, 13., col);
        if res.clicked() {
            clicked = Some(i)
        }
    }
    clicked
}
