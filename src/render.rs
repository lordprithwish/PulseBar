//! Draws the bar into a premultiplied BGRA buffer.
use crate::{config::Config, metrics::Stats};
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

const HEIGHT: f32 = 30.0;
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

/// Always 4 characters, so the bar never changes width between refreshes.
fn rate(bytes: f64) -> String {
    let k = bytes / 1024.0;
    if k < 999.5 {
        format!("{k:>3.0}K")
    } else if k / 1024.0 < 999.5 {
        format!("{:>3.0}M", k / 1024.0)
    } else {
        format!("{:>3.1}G", k / 1048576.0)
    }
}

fn space(bytes: u64) -> String {
    let g = gib(bytes);
    if g < 999.5 {
        format!("{g:>3.0}G")
    } else {
        format!("{:>3.1}T", g / 1024.0)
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
            format!("{:>4.1}/{:.0}G", gib(s.ram_used), gib(s.ram_total)),
        ),
        item("SWAP", frac(s.swap_used, s.swap_total), format!("{:>4.1}G", gib(s.swap_used))),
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

    pub fn draw(&self, stats: &Stats, cfg: &Config, scale: f32) -> Frame {
        let s = scale;
        let (label_px, value_px) = (12.5 * s, 15.0 * s);
        let bar_w = (SEGMENTS as f32 * SEG_STEP + SLANT) * s;
        let items = items(stats, cfg);
        let item_w = |i: &Item| {
            self.width(&i.label, label_px) + bar_w + self.width(&i.value, value_px) + 2.0 * GAP * s
        };
        let total = items.iter().map(item_w).sum::<f32>()
            + (items.len().saturating_sub(1)) as f32 * SEP * s
            + 2.0 * PAD * s;
        let (w, h) = (total.ceil() as u32, (HEIGHT * s).ceil() as u32);
        let mut pm = Pixmap::new(w.max(1), h.max(1)).expect("the bar has a sane size");
        let id = Transform::identity();
        let (fw, fh) = (w as f32, h as f32);

        if let Some(p) = panel(fw, fh, 8.0 * s, 0.5) {
            // Unlocked must be grabbable, and Windows ignores clicks on fully clear pixels.
            let opacity = if cfg.locked { cfg.opacity } else { cfg.opacity.max(50) };
            let alpha = (opacity as f32 * 2.55).round() as u8;
            pm.fill_path(&p, &paint([8, 12, 20], alpha), FillRule::Winding, id, None);
            let (edge, a) = if cfg.locked { (CYAN, alpha / 2) } else { (AMBER, 255) };
            let stroke = Stroke { width: s, ..Stroke::default() };
            pm.stroke_path(&p, &paint(edge, a), &stroke, id, None);
        }

        let mid = fh / 2.0;
        let mut x = PAD * s;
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

        let mut bgra = pm.take();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        Frame { w: w.max(1), h: h.max(1), bgra }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_keep_their_width() {
        for b in [0.0, 900.0, 1023.0 * 1024.0, 5e6, 1047.9e6, 1.05e9, 7e9] {
            assert_eq!(rate(b).len(), 4, "{b} -> {}", rate(b));
        }
        assert_eq!(rate(85.0 * 1048576.0), " 85M");
        assert_eq!(space(217 << 30), "217G");
        assert_eq!(space(2 << 40), "2.0T");
    }

    #[test]
    fn bar_size_is_stable_and_pixels_are_premultiplied() {
        let r = Renderer::new();
        let cfg = Config::default();
        let idle = Stats { ram_total: 16 << 30, volume: "C:".into(), ..Stats::default() };
        let busy = Stats { cpu: 1.0, ram_used: 15 << 30, read: 3e9, write: 9e8, disk_busy: 1.0, ..idle.clone() };
        let (a, b) = (r.draw(&idle, &cfg, 1.0), r.draw(&busy, &cfg, 1.0));
        assert_eq!((a.w, a.h), (b.w, b.h));
        assert_eq!(b.bgra.len(), (b.w * b.h * 4) as usize);
        assert!(b.bgra.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }
}
