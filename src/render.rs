//! Draws the bar into a premultiplied BGRA buffer.
use crate::{config::Config, menu::Row, metrics::Stats};
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

const HEIGHT: f32 = 30.0;
/// The logo cell, the only part that takes the mouse.
const LOGO: f32 = 38.0;
const ROW: f32 = 25.0;
const PAD: f32 = 12.0;
const GAP: f32 = 7.0;
const SEP: f32 = 21.0;
const SEGMENTS: usize = 8;
const SEG_W: f32 = 5.0;
const SEG_STEP: f32 = 7.5;
const SLANT: f32 = 3.0;

const CYAN: [u8; 3] = [0, 229, 255];
const AMBER: [u8; 3] = [255, 176, 0];
const RED: [u8; 3] = [255, 59, 92];
const TEXT: [u8; 3] = [232, 244, 255];
const DIM: [u8; 3] = [138, 160, 184];

pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
    /// Left edge and width of the logo cell.
    pub logo: (u32, u32),
}

struct Item {
    label: String,
    frac: f32,
    value: String,
}

pub struct Renderer {
    font: FontRef<'static>,
}

fn gib(b: u64) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

/// One decimal while it fits in `width` characters, none after that.
/// The bar must not change width between refreshes, or the logo would move.
fn number(v: f64, width: usize) -> String {
    let s = format!("{v:>width$.1}");
    if s.len() <= width { s } else { format!("{v:>width$.0}") }
}

/// Always 4 characters.
fn rate(bytes: f64) -> String {
    let k = bytes / 1024.0;
    if k < 999.5 {
        format!("{k:>3.0}K")
    } else if k / 1024.0 < 999.5 {
        format!("{:>3.0}M", k / 1024.0)
    } else {
        format!("{}G", number(k / 1048576.0, 3))
    }
}

fn space(bytes: u64) -> String {
    let g = gib(bytes);
    if g < 999.5 {
        format!("{g:>3.0}G")
    } else {
        format!("{}T", number(g / 1024.0, 3))
    }
}

fn level(frac: f32) -> [u8; 3] {
    match frac {
        f if f >= 0.9 => RED,
        f if f >= 0.7 => AMBER,
        _ => CYAN,
    }
}

fn frac(used: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { used as f32 / total as f32 }
}

fn items(s: &Stats, cfg: &Config) -> Vec<Item> {
    let item = |label: &str, frac, value| Item { label: label.into(), frac, value };
    let all = [
        item("CPU", s.cpu, format!("{:>3.0}%", s.cpu * 100.0)),
        item(
            "RAM",
            frac(s.ram_used, s.ram_total),
            format!("{}/{:.0}G", number(gib(s.ram_used), 4), gib(s.ram_total)),
        ),
        item("SWAP", frac(s.swap_used, s.swap_total), format!("{}G", number(gib(s.swap_used), 4))),
        item(
            "LIMIT",
            frac(s.limit_total.saturating_sub(s.limit_left), s.limit_total),
            format!("{}G left", number(gib(s.limit_left), 4)),
        ),
        item("DISK", s.disk_busy, format!("R {} W {}/s", rate(s.read), rate(s.write))),
        item(
            &s.volume,
            frac(s.vol_total.saturating_sub(s.vol_free), s.vol_total),
            format!("{} free", space(s.vol_free)),
        ),
    ];
    all.into_iter().zip(cfg.show).filter(|(_, on)| *on).map(|(i, _)| i).collect()
}

fn paint(c: [u8; 3], a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c[0], c[1], c[2], a));
    p.anti_alias = true;
    p
}

fn slanted(x: f32, y: f32, w: f32, h: f32, slant: f32) -> Option<Path> {
    let mut b = PathBuilder::new();
    b.move_to(x + slant, y);
    b.line_to(x + slant + w, y);
    b.line_to(x + w, y + h);
    b.line_to(x, y + h);
    b.close();
    b.finish()
}

fn polygon(points: &[(f32, f32)]) -> Option<Path> {
    let mut b = PathBuilder::new();
    b.move_to(points[0].0, points[0].1);
    for p in &points[1..] {
        b.line_to(p.0, p.1);
    }
    b.close();
    b.finish()
}

/// The Zenux Z, cut into three armour plates on a 20 x 20 grid.
const Z: [(&[(f32, f32)], [u8; 3]); 3] = [
    (&[(2.0, 2.0), (18.0, 2.0), (18.0, 5.0), (16.5, 6.5), (5.0, 6.5)], CYAN),
    (&[(9.5, 7.5), (15.5, 7.5), (10.5, 12.5), (4.5, 12.5)], TEXT),
    (&[(18.0, 18.0), (2.0, 18.0), (2.0, 15.0), (3.5, 13.5), (15.0, 13.5)], CYAN),
];

fn into_frame(pm: Pixmap, logo: (u32, u32)) -> Frame {
    let (w, h) = (pm.width(), pm.height());
    let mut bgra = pm.take();
    for p in bgra.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Frame { w, h, bgra, logo }
}

/// Panel with two cut corners.
fn panel(w: f32, h: f32, cut: f32, o: f32) -> Option<Path> {
    let mut b = PathBuilder::new();
    b.move_to(cut, o);
    b.line_to(w - o, o);
    b.line_to(w - o, h - cut);
    b.line_to(w - cut, h - o);
    b.line_to(o, h - o);
    b.line_to(o, cut);
    b.close();
    b.finish()
}

impl Renderer {
    pub fn new() -> Self {
        let font = FontRef::try_from_slice(include_bytes!("../assets/font.ttf"));
        Renderer { font: font.expect("the built-in font is valid") }
    }

    fn width(&self, text: &str, px: f32) -> f32 {
        let f = self.font.as_scaled(PxScale::from(px));
        text.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
    }

    fn text(&self, pm: &mut Pixmap, text: &str, x: f32, mid: f32, px: f32, c: [u8; 3]) {
        let f = self.font.as_scaled(PxScale::from(px));
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        // Centre on digit height, which looks right for a line of numbers.
        let cap = f
            .outline_glyph(f.scaled_glyph('0'))
            .map_or(px * 0.7, |g| -g.px_bounds().min.y);
        let base = (mid + cap / 2.0).round();
        let mut x = x;
        let data = pm.data_mut();
        for ch in text.chars() {
            let mut g = f.scaled_glyph(ch);
            g.position = point(x, base);
            x += f.h_advance(g.id);
            let Some(o) = f.outline_glyph(g) else { continue };
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px >= w || py >= h {
                    return;
                }
                let i = ((py * w + px) * 4) as usize;
                let cov = cov.clamp(0.0, 1.0);
                for (k, src) in [c[0], c[1], c[2], 255].into_iter().enumerate() {
                    let v = src as f32 * cov + data[i + k] as f32 * (1.0 - cov);
                    data[i + k] = v.round() as u8;
                }
            });
        }
    }

    /// Draws the bar, smaller than asked if it would not fit in `max_w`: the logo must stay on screen.
    pub fn draw(&self, stats: &Stats, cfg: &Config, scale: f32, max_w: i32) -> Frame {
        let f = self.draw_at(stats, cfg, scale);
        if f.w as i32 <= max_w || max_w <= 0 {
            return f;
        }
        self.draw_at(stats, cfg, scale * 0.99 * max_w as f32 / f.w as f32)
    }

    fn draw_at(&self, stats: &Stats, cfg: &Config, s: f32) -> Frame {
        let (label_px, value_px) = (12.5 * s, 15.0 * s);
        let bar_w = (SEGMENTS as f32 * SEG_STEP + SLANT) * s;
        let items = items(stats, cfg);
        let item_w = |i: &Item| {
            self.width(&i.label, label_px) + bar_w + self.width(&i.value, value_px) + 2.0 * GAP * s
        };
        let logo_w = (LOGO * s).round();
        let mut total = logo_w;
        if !items.is_empty() {
            total += items.iter().map(item_w).sum::<f32>()
                + (items.len() - 1) as f32 * SEP * s
                + 2.0 * PAD * s;
        }
        let (w, h) = (total.ceil() as u32, (HEIGHT * s).ceil() as u32);
        let mut pm = Pixmap::new(w.max(1), h.max(1)).expect("the bar has a sane size");
        let id = Transform::identity();
        let (fw, fh) = (w as f32, h as f32);

        if let Some(p) = panel(fw, fh, 8.0 * s, 0.5) {
            let alpha = (cfg.opacity as f32 * 2.55).round() as u8;
            pm.fill_path(&p, &paint([8, 12, 20], alpha), FillRule::Winding, id, None);
            let stroke = Stroke { width: s, ..Stroke::default() };
            pm.stroke_path(&p, &paint(CYAN, alpha / 2), &stroke, id, None);
        }

        // The logo stays solid at any opacity, so the bar can always be found.
        let logo_x = if cfg.logo_left { 0.0 } else { fw - logo_w };
        if let Some(cell) = panel(logo_w, fh, 8.0 * s, 0.5) {
            let at = Transform::from_translate(logo_x, 0.0);
            pm.fill_path(&cell, &paint([10, 26, 40], 235), FillRule::Winding, at, None);
            let stroke = Stroke { width: s, ..Stroke::default() };
            pm.stroke_path(&cell, &paint(CYAN, 200), &stroke, at, None);
        }
        let at = Transform::from_row(s, 0.0, 0.0, s, logo_x + logo_w / 2.0 - 10.0 * s, fh / 2.0 - 10.0 * s);
        for (points, color) in Z {
            if let Some(p) = polygon(points) {
                let glow = Stroke { width: 2.5, ..Stroke::default() };
                pm.stroke_path(&p, &paint(CYAN, 40), &glow, at, None);
                pm.fill_path(&p, &paint(color, 255), FillRule::Winding, at, None);
            }
        }

        let mid = fh / 2.0;
        let mut x = PAD * s + if cfg.logo_left { logo_w } else { 0.0 };
        for (n, item) in items.iter().enumerate() {
            if n > 0 {
                if let Some(p) = slanted(x - SEP * s / 2.0 - SLANT * s / 2.0, mid - 7.0 * s, s, 14.0 * s, SLANT * s) {
                    pm.fill_path(&p, &paint(DIM, 90), FillRule::Winding, id, None);
                }
            }
            self.text(&mut pm, &item.label, x, mid, label_px, DIM);
            x += self.width(&item.label, label_px) + GAP * s;

            let color = level(item.frac);
            let lit = (item.frac.clamp(0.0, 1.0) * SEGMENTS as f32).ceil() as usize;
            for k in 0..SEGMENTS {
                let sx = x + k as f32 * SEG_STEP * s;
                let on = k < lit;
                if on {
                    if let Some(p) = slanted(sx - 1.5 * s, mid - 7.5 * s, (SEG_W + 3.0) * s, 15.0 * s, SLANT * s) {
                        pm.fill_path(&p, &paint(color, 45), FillRule::Winding, id, None);
                    }
                }
                if let Some(p) = slanted(sx, mid - 5.5 * s, SEG_W * s, 11.0 * s, SLANT * s) {
                    let fill = if on { paint(color, 255) } else { paint(DIM, 55) };
                    pm.fill_path(&p, &fill, FillRule::Winding, id, None);
                }
            }
            x += bar_w + GAP * s;
            let vc = if item.frac >= 0.7 { color } else { TEXT };
            self.text(&mut pm, &item.value, x, mid, value_px, vc);
            x += self.width(&item.value, value_px) + SEP * s;
        }

        into_frame(pm, (logo_x as u32, logo_w as u32))
    }

    /// A menu in the bar's style, for systems without a native one.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn draw_menu(&self, rows: &[Row], hover: Option<usize>, s: f32) -> Frame {
        let px = 13.0 * s;
        let row = ROW * s;
        let widest = rows.iter().map(|r| self.width(&r.text, px)).fold(0.0, f32::max);
        let (w, h) = (widest + 46.0 * s, rows.len() as f32 * row + 12.0 * s);
        let mut pm = Pixmap::new(w.ceil() as u32, h.ceil() as u32).expect("the menu has a sane size");
        let id = Transform::identity();
        if let Some(p) = panel(pm.width() as f32, pm.height() as f32, 8.0 * s, 0.5) {
            pm.fill_path(&p, &paint([8, 12, 20], 245), FillRule::Winding, id, None);
            let stroke = Stroke { width: s, ..Stroke::default() };
            pm.stroke_path(&p, &paint(CYAN, 160), &stroke, id, None);
        }
        for (i, r) in rows.iter().enumerate() {
            let top = 6.0 * s + i as f32 * row;
            let mid = top + row / 2.0;
            if r.action.is_some() && hover == Some(i) {
                if let Some(p) = slanted(4.0 * s, top, w - 11.0 * s, row, SLANT * s) {
                    pm.fill_path(&p, &paint(CYAN, 60), FillRule::Winding, id, None);
                }
            }
            if r.checked {
                if let Some(p) = slanted(13.0 * s, mid - 5.0 * s, SEG_W * s, 10.0 * s, SLANT * s) {
                    pm.fill_path(&p, &paint(CYAN, 255), FillRule::Winding, id, None);
                }
            }
            let (x, color) = if r.action.is_some() { (28.0, TEXT) } else { (12.0, DIM) };
            self.text(&mut pm, &r.text, x * s, mid, px, color);
        }
        into_frame(pm, (0, 0))
    }

    /// The row under a point of a menu drawn at the same scale.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn menu_row(rows: &[Row], y: i32, s: f32) -> Option<usize> {
        let i = ((y as f32 - 6.0 * s) / (ROW * s)).floor();
        (i >= 0.0 && (i as usize) < rows.len()).then_some(i as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_keep_their_width() {
        for b in [0.0, 900.0, 1023.0 * 1024.0, 5e6, 1047.9e6, 1.05e9, 7e9, 10.7e9, 14e9] {
            assert_eq!(rate(b).len(), 4, "{b} -> {}", rate(b));
        }
        assert_eq!(rate(85.0 * 1048576.0), " 85M");
        assert_eq!(space(217 << 30), "217G");
        assert_eq!(space(2 << 40), "2.0T");
    }

    #[test]
    fn big_memory_keeps_the_width() {
        let r = Renderer::new();
        let at = |gb: u64| Stats { ram_used: gb << 30, limit_left: gb << 30, ram_total: 128 << 30, ..Stats::default() };
        let w = |gb| r.draw(&at(gb), &Config::default(), 1.0, 9999).w;
        assert_eq!(w(99), w(100));
        assert_eq!([number(99.94, 4), number(99.96, 4), number(9.0, 4)], ["99.9", " 100", " 9.0"]);
    }

    #[test]
    fn shrinks_to_fit_small_screens() {
        let r = Renderer::new();
        let cfg = Config { logo_left: false, ..Config::default() };
        let f = r.draw(&Stats::default(), &cfg, 1.5, 1000);
        assert!(f.w <= 1000 && f.w > 950, "{}", f.w);
        assert_eq!(f.logo.0 + f.logo.1, f.w);
    }

    #[test]
    fn menu_rows_match_the_mouse() {
        let rows = crate::menu::rows(crate::menu::build(&Config::default(), false));
        let f = Renderer::new().draw_menu(&rows, None, 2.0);
        assert_eq!(Renderer::menu_row(&rows, 0, 2.0), None);
        assert_eq!(Renderer::menu_row(&rows, 13, 2.0), Some(0));
        assert_eq!(Renderer::menu_row(&rows, f.h as i32 - 14, 2.0), Some(rows.len() - 1));
        assert_eq!(rows.last().and_then(|r| r.action), Some(crate::config::Action::Quit));
    }

    #[test]
    fn bar_size_is_stable_and_pixels_are_premultiplied() {
        let r = Renderer::new();
        let cfg = Config::default();
        let idle = Stats { ram_total: 16 << 30, limit_total: 18 << 30, volume: "C:".into(), ..Stats::default() };
        let busy = Stats { cpu: 1.0, ram_used: 15 << 30, read: 3e9, write: 9e8, disk_busy: 1.0, ..idle.clone() };
        let (a, b) = (r.draw(&idle, &cfg, 1.0, 9999), r.draw(&busy, &cfg, 1.0, 9999));
        assert_eq!((a.w, a.h), (b.w, b.h));
        assert_eq!(b.bgra.len(), (b.w * b.h * 4) as usize);
        // The logo sits at the end facing the middle, and survives hiding everything else.
        assert_eq!(a.logo.0, 0);
        let right = r.draw(&idle, &Config { logo_left: false, ..cfg.clone() }, 1.0, 9999);
        assert_eq!(right.logo.0 + right.logo.1, right.w);
        let only = r.draw(&idle, &Config { show: [false; 6], opacity: 0, ..cfg.clone() }, 1.0, 9999);
        assert_eq!((only.w, only.logo), (a.logo.1, a.logo));
        assert!(only.bgra.chunks(4).any(|p| p[3] == 255));
        assert!(b.bgra.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }
}
