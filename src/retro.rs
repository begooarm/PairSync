use eframe::egui::{Color32 as C, *};
use std::path::{Path, PathBuf};
pub const SIGN: &str = "..........#...../..........##..../..#########y#.../.#wwwwwwwwyyy#../.#yyyyyyyyyyyy#./.#yoooooooooy#../.#o########y#.../.##.......##..../....##.......##./...#g########t#./..#mgggggggggt#./.#mggggggggggg#./..#gtttttttttt#./...#g#########../....##........../.....#..........";
pub const PC: &str = ".##############./.#wwwwwwwwwwwb#./.#wddddddddddb#./.#wdttttttttsb#./.#wdtmttttttsb#./.#wdttmtttttsb#./.#wdtmttmmmtsb#./.#wdttttttttsb#./.#wssssssssssb#./.#wbbbbbbbbtbb#./.##############./.....#sss#....../.##############./.#wwwwwwwwwwwb#./.#bsb#####bbgb#./.##############.";
pub const LAP: &str = "..############../..#wwwwwwwwsb#../..#wdddddddds#../..#wdtttmttds#../..#wdttmttmds#../..#wdtmttmtds#../..#wdtttmttds#../..#wdttttttds#../..#wdddddddds#../..#ssssssssss#../.##############./.#wssssssssssb#./#wbddddddddddbb#/#wwwwbbbbbbwwww#/#ssssssssssssss#/################";
pub const FILE: &str = "..#########...../..#wwwwwww##..../..#wwwwwww#w#.../..#wwwwwww####../..#wwwwwwwwww#../..#wwttttttww#../..#wwwwwwwwww#../..#wwttttttww#../..#wwwwwwwwww#../..#wwttttwwww#../..#wwwwwwwwww#../..#wwwwwwwwww#../..#wwwwwwwwww#../..############..";
const fn rgb(n: u32) -> C {
    C::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
fn pixel(ch: u8) -> C {
    match ch {
        b'#' => rgb(0x161f25),
        b'w' => C::WHITE,
        b's' => rgb(0x929794),
        b'g' => rgb(0x4ddf94),
        b't' => rgb(0x168256),
        b'y' => rgb(0xffcb4f),
        b'o' => rgb(0xc67524),
        b'b' => rgb(0xd6d6c9),
        b'd' => rgb(0x35494a),
        b'm' => rgb(0xbaffcd),
        _ => C::TRANSPARENT,
    }
}
pub fn icon() -> IconData {
    let mut rgba = vec![];
    for row in SIGN.split('/') {
        for _ in 0..4 {
            for ch in row.bytes() {
                for _ in 0..4 {
                    rgba.extend(pixel(ch).to_array());
                }
            }
        }
    }
    IconData {
        rgba,
        width: 64,
        height: 64,
    }
}
pub fn sprite(p: &Painter, r: Rect, pattern: &str) {
    let z = r.width() / 16.;
    for (y, row) in pattern.split('/').enumerate() {
        for (x, c) in row.bytes().enumerate() {
            if c != b'.' {
                p.rect_filled(
                    Rect::from_min_size(r.min + vec2(x as f32, y as f32) * z, Vec2::splat(z)),
                    0,
                    pixel(c),
                );
            }
        }
    }
}
pub fn sign(ui: &mut Ui, n: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(n), Sense::hover());
    sprite(ui.painter(), r, SIGN);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    System,
    Classic,
    Crt,
}
impl Theme {
    pub fn path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("PairSync/theme.txt"))
    }
    pub fn load(path: Option<&Path>) -> Self {
        match path
            .and_then(|p| std::fs::read_to_string(p).ok())
            .as_deref()
        {
            Some("crt") => Self::Crt,
            Some("classic") => Self::Classic,
            _ => Self::System,
        }
    }
    pub fn save(self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?
        }
        std::fs::write(
            path,
            match self {
                Self::Crt => "crt",
                Self::Classic => "classic",
                Self::System => "system",
            },
        )
    }
    pub fn apply(self, ctx: &Context) {
        ctx.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Classic => ThemePreference::Light,
            Self::Crt => ThemePreference::Dark,
        });
        for (mode, theme) in [
            (eframe::egui::Theme::Light, Self::Classic),
            (eframe::egui::Theme::Dark, Self::Crt),
        ] {
            ctx.set_visuals_of(mode, theme.visuals());
        }
    }
    fn visuals(self) -> Visuals {
        let mut v = if self == Self::Crt {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        let t = self.palette();
        v.override_text_color = Some(t.text);
        v.panel_fill = t.bg;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, t.line);
        v.selection.bg_fill = t.bar;
        v.selection.stroke = Stroke::new(2_f32, C::WHITE);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::ZERO;
            w.fg_stroke = Stroke::new(2_f32, t.text);
            w.bg_fill = t.panel;
        }
        v
    }
    pub fn palette(self) -> Palette {
        match self {
            Self::System => {
                unreachable!("Resolve system theme via egui before selecting a palette")
            }
            Self::Classic => Palette {
                bg: rgb(0xd6d4c9),
                panel: rgb(0xfffef6),
                text: rgb(0x202523),
                dim: rgb(0x40473f),
                line: rgb(0xb4b5aa),
                accent: rgb(0x005d53),
                bar: rgb(0x005d5d),
                red: rgb(0xa02b17),
                hi: C::WHITE,
                lo: rgb(0x595c54),
                screen: rgb(0x102e2d),
            },
            Self::Crt => Palette {
                bg: rgb(0x353a3a),
                panel: rgb(0x1b2221),
                text: rgb(0xe4e8de),
                dim: rgb(0xc0ccc4),
                line: rgb(0x525d57),
                accent: rgb(0x85f4af),
                bar: rgb(0x125246),
                red: rgb(0xff9a7d),
                hi: rgb(0x747d79),
                lo: rgb(0x090d0c),
                screen: rgb(0x091c15),
            },
        }
    }
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: C,
    pub panel: C,
    pub text: C,
    pub dim: C,
    pub line: C,
    pub accent: C,
    pub bar: C,
    pub red: C,
    hi: C,
    lo: C,
    screen: C,
}
pub fn colors(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode {
        Theme::Crt
    } else {
        Theme::Classic
    }
    .palette()
}
fn bevel(p: &Painter, r: Rect, t: Palette, down: bool) {
    let (a, b) = if down { (t.lo, t.hi) } else { (t.hi, t.lo) };
    p.line(
        vec![r.left_bottom(), r.left_top(), r.right_top()],
        Stroke::new(2_f32, a),
    );
    p.line(
        vec![r.left_bottom(), r.right_bottom(), r.right_top()],
        Stroke::new(2_f32, b),
    );
}
pub fn button(ui: &mut Ui, s: &str, primary: bool) -> bool {
    let t = colors(ui);
    let gal = ui
        .painter()
        .layout_no_wrap(s.into(), FontId::proportional(15.), C::WHITE);
    let (r, response) = ui.allocate_exact_size(
        vec2(
            gal.size().x + if primary { 60. } else { 28. },
            if primary { 36. } else { 31. },
        ),
        Sense::click(),
    );
    let down = response.is_pointer_button_down_on();
    let p = ui.painter();
    let color = if primary && ui.visuals().dark_mode {
        t.bar
    } else {
        t.bg
    };
    p.rect_filled(
        r,
        0,
        if response.hovered() {
            color.lerp_to_gamma(t.hi, 0.2)
        } else {
            color
        },
    );
    bevel(p, r.shrink(1.), t, down);
    if primary || response.has_focus() {
        p.rect_stroke(
            r.expand(1.),
            0,
            Stroke::new(1_f32, if response.has_focus() { t.accent } else { t.lo }),
            StrokeKind::Outside,
        );
    }
    let c = r.center() + Vec2::splat(if down { 1. } else { 0. });
    if primary {
        sprite(
            p,
            Rect::from_center_size(pos2(c.x - r.width() / 2. + 21., c.y), Vec2::splat(22.)),
            SIGN,
        );
    }
    p.galley_with_override_text_color(
        c - gal.size() / 2. + vec2(if primary { 14. } else { 0. }, 0.),
        gal,
        t.text,
    );
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
pub fn card(ui: &mut Ui, screen: bool, add: impl FnOnce(&mut Ui)) {
    let t = colors(ui);
    let res = Frame::new()
        .fill(if screen { t.screen } else { t.panel })
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if screen && ui.visuals().dark_mode {
                let r = ui.available_rect_before_wrap();
                for i in 0..15 {
                    ui.painter().hline(
                        r.x_range(),
                        r.top() + i as f32 * 3.,
                        Stroke::new(1_f32, rgb(0x113023)),
                    );
                }
            }
            add(ui);
        });
    bevel(ui.painter(), res.response.rect, t, true);
}
pub fn pixel_family() -> FontFamily {
    FontFamily::Name("PairSync names".into())
}
pub fn named_text(prefix: &str, name: &str, suffix: &str, size: f32, color: C) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    let normal = TextFormat::simple(FontId::proportional(size), color);
    job.append(prefix, 0., normal.clone());
    job.append(
        name,
        0.,
        TextFormat::simple(FontId::new(size + 2., pixel_family()), color),
    );
    job.append(suffix, 0., normal);
    job
}
pub fn device(ui: &mut Ui, name: &str, sub: &str, local: bool, screen: bool) {
    let t = colors(ui);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(44.), Sense::hover());
        sprite(ui.painter(), r, if local { PC } else { LAP });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.add(
                Label::new(
                    RichText::new(name)
                        .family(pixel_family())
                        .size(18.)
                        .color(if screen { rgb(0xffd174) } else { t.text }),
                )
                .truncate(),
            )
            .on_hover_text(name);
            ui.add(
                Label::new(RichText::new(sub).monospace().size(14.).color(if screen {
                    rgb(0x98f1b5)
                } else {
                    t.dim
                }))
                .truncate(),
            )
            .on_hover_text(sub);
        });
    });
}
pub fn progress(ui: &mut Ui, f: f32) {
    let t = colors(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12., 32.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0, t.panel);
    bevel(p, r, t, true);
    let step = (r.width() - 12.) / 40.;
    for i in 0..40 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(6. + step * i as f32, 6.), vec2(step - 3., 20.)),
            0,
            if i < (f * 40.) as i32 {
                t.accent
            } else {
                t.line
            },
        );
    }
    ui.label(format!("{:.0} %", f * 100.));
}
pub fn exchange(ui: &mut Ui, outgoing: Option<bool>) {
    card(ui, true, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
        let p = ui.painter();
        for (x, icon) in [(r.left() + 24., PC), (r.right() - 24., LAP)] {
            sprite(
                p,
                Rect::from_center_size(pos2(x, r.center().y), Vec2::splat(48.)),
                icon,
            );
        }
        let y = r.center().y;
        let span = (r.left() + 76.)..=(r.right() - 76.);
        for i in 0..40 {
            let x = lerp(span.clone(), i as f32 / 39.);
            p.line_segment(
                [pos2(x, y), pos2(x + 5., y)],
                Stroke::new(2_f32, rgb(0x398568)),
            );
        }
        if let Some(sent) = outgoing {
            let u = ui.input(|i| i.time.fract()) as f32;
            let x = lerp(span, if sent { u } else { 1. - u });
            sprite(
                p,
                Rect::from_center_size(pos2(x, y), Vec2::splat(32.)),
                FILE,
            );
        }
    });
}
