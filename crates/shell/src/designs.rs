//! The theme designs, drawn in code when they are used. No picture files to carry: simple shapes on a
//! gradient, encoded as a PNG by the platform. All of them are our own generic drawings.
use smooth_platform::image::{self, Pixels};

const W: u32 = 1920;
const H: u32 = 1080;
type Rgb = [u8; 3];

/// A theme design as a PNG file, with the name it is saved under. `None` for the two black designs,
/// which are picture files, and for anything else.
pub fn theme(which: u8) -> Option<(&'static str, Vec<u8>)> {
    let (name, px) = picture(which)?;
    image::png(&px).ok().map(|b| (name, b))
}

fn picture(which: u8) -> Option<(&'static str, Pixels)> {
    let (name, top, bottom, draw): (&str, Rgb, Rgb, fn(&mut Canvas)) = match which {
        2 => ("corebar-coffee.png", [74, 44, 23], [24, 14, 8], coffee),
        3 => ("corebar-magic.png", [13, 18, 48], [5, 7, 20], magic),
        4 => ("corebar-vintage.png", [58, 54, 48], [18, 17, 15], vintage),
        5 => ("corebar-dragon.png", [71, 16, 12], [16, 4, 4], dragon),
        6 => ("corebar-hero.png", [10, 26, 58], [5, 10, 28], hero),
        _ => return None,
    };
    let mut c = Canvas::new(top, bottom);
    draw(&mut c);
    Some((name, Pixels { w: W, h: H, bgra: c.bgra }))
}

/// A place on the picture that looks scattered but is the same every time.
fn scatter(i: u32, salt: u32) -> (f32, f32) {
    let mut n = i.wrapping_mul(0x9e37_79b1) ^ salt.wrapping_mul(0x85eb_ca6b);
    n ^= n >> 13;
    n = n.wrapping_mul(0xc2b2_ae35);
    n ^= n >> 16;
    ((n & 0xffff) as f32 / 65535.0, (n >> 16) as f32 / 65535.0)
}

struct Canvas {
    bgra: Vec<u8>,
}
impl Canvas {
    /// A top-to-bottom gradient, darker towards the corners.
    fn new(top: Rgb, bottom: Rgb) -> Canvas {
        let mut bgra = vec![0u8; (W * H * 4) as usize];
        for y in 0..H {
            let t = y as f32 / (H - 1) as f32;
            let row = [0, 1, 2].map(|i| top[i] as f32 + (bottom[i] as f32 - top[i] as f32) * t);
            for x in 0..W {
                let (dx, dy) = ((x as f32 - W as f32 / 2.0) / (W as f32 / 2.0), (y as f32 - H as f32 / 2.0) / (H as f32 / 2.0));
                let shade = 1.0 - 0.28 * (dx * dx + dy * dy).min(1.4) / 1.4;
                let at = ((y * W + x) * 4) as usize;
                bgra[at] = (row[2] * shade) as u8;
                bgra[at + 1] = (row[1] * shade) as u8;
                bgra[at + 2] = (row[0] * shade) as u8;
                bgra[at + 3] = 255;
            }
        }
        Canvas { bgra }
    }
    fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 || a <= 0.0 {
            return;
        }
        let at = ((y as u32 * W + x as u32) * 4) as usize;
        for (i, v) in [c[2], c[1], c[0]].iter().enumerate() {
            self.bgra[at + i] = (self.bgra[at + i] as f32 * (1.0 - a) + *v as f32 * a).round() as u8;
        }
    }
    /// Paint where `dist` says how far outside the shape a point is, in pixels: inside is negative.
    /// The edge fades over one pixel, so shapes do not look jagged.
    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, alpha: f32, dist: impl Fn(f32, f32) -> f32) {
        for y in (y0.floor() as i32).max(0)..=(y1.ceil() as i32).min(H as i32 - 1) {
            for x in (x0.floor() as i32).max(0)..=(x1.ceil() as i32).min(W as i32 - 1) {
                let cover = (0.5 - dist(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend(x, y, c, cover * alpha);
                }
            }
        }
    }
    fn disc(&mut self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        self.paint(cx - r, cy - r, cx + r, cy + r, c, a, |x, y| (x - cx).hypot(y - cy) - r);
    }
    fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, c: Rgb, a: f32) {
        let reach = r + t / 2.0;
        self.paint(cx - reach, cy - reach, cx + reach, cy + reach, c, a, |x, y| ((x - cx).hypot(y - cy) - r).abs() - t / 2.0);
    }
    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Rgb, a: f32) {
        self.paint(cx - rx, cy - ry, cx + rx, cy + ry, c, a, |x, y| {
            let k = (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt();
            (k - 1.0) * rx.min(ry)
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn rrect(&mut self, cx: f32, cy: f32, hw: f32, hh: f32, rad: f32, c: Rgb, a: f32) {
        self.paint(cx - hw, cy - hh, cx + hw, cy + hh, c, a, |x, y| {
            let (qx, qy) = ((x - cx).abs() - (hw - rad), (y - cy).abs() - (hh - rad));
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, ax: f32, ay: f32, bx: f32, by: f32, t: f32, c: Rgb, a: f32) {
        let pad = t / 2.0 + 1.0;
        self.paint(ax.min(bx) - pad, ay.min(by) - pad, ax.max(bx) + pad, ay.max(by) + pad, c, a, |x, y| seg(x, y, ax, ay, bx, by) - t / 2.0);
    }
    fn poly(&mut self, pts: &[(f32, f32)], c: Rgb, a: f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
        }
        self.paint(x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, c, a, |x, y| {
            let mut inside = false;
            let mut near = f32::MAX;
            for i in 0..pts.len() {
                let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                near = near.min(seg(x, y, p.0, p.1, q.0, q.1));
                if (p.1 > y) != (q.1 > y) && x < (q.0 - p.0) * (y - p.1) / (q.1 - p.1) + p.0 {
                    inside = !inside;
                }
            }
            if inside {
                -near
            } else {
                near
            }
        });
    }
    /// Little scattered dots over the whole picture, like stars or embers.
    fn dots(&mut self, n: u32, salt: u32, c: Rgb, a: f32, big: f32) {
        for i in 0..n {
            let (u, v) = scatter(i, salt);
            self.disc(u * W as f32, v * H as f32, 1.2 + u * big, c, a * (0.4 + 0.6 * v));
        }
    }
    /// A row of dark buildings along the bottom, with a few lit windows.
    fn skyline(&mut self, salt: u32, c: Rgb, lit: Rgb) {
        let mut x = -20.0;
        let mut i = 0;
        while x < W as f32 {
            let (u, v) = scatter(i, salt);
            let (w, h) = (90.0 + u * 130.0, 90.0 + v * 220.0);
            self.rrect(x + w / 2.0, H as f32 - h / 2.0, w / 2.0, h / 2.0, 2.0, c, 0.92);
            for j in 0..14 {
                let (p, q) = scatter(i * 31 + j, salt ^ 0x5eed);
                if p > 0.45 {
                    self.rrect(x + 14.0 + p * (w - 28.0), H as f32 - h + 18.0 + q * (h - 36.0), 5.0, 7.0, 1.0, lit, 0.75);
                }
            }
            x += w + 8.0;
            i += 1;
        }
    }
}

/// How far a point is from a line segment.
fn seg(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = if dx == 0.0 && dy == 0.0 { 0.0 } else { (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0) };
    (x - (ax + dx * t)).hypot(y - (ay + dy * t))
}

const CREAM: Rgb = [243, 231, 211];
const ORANGE: Rgb = [232, 116, 36];
const GOLD: Rgb = [212, 175, 55];

fn coffee(c: &mut Canvas) {
    c.dots(70, 2, ORANGE, 0.35, 2.4);
    c.disc(960.0, 590.0, 370.0, CREAM, 0.10);
    c.ring(960.0, 590.0, 400.0, 3.0, ORANGE, 0.45);
    c.ring(960.0, 590.0, 428.0, 2.0, CREAM, 0.25);
    // Steam, three wavy lines.
    for (k, sx) in [855.0, 960.0, 1065.0].iter().enumerate() {
        let mut prev = (*sx, 405.0);
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let p = (sx + (t * 9.0 + k as f32).sin() * 26.0, 405.0 - t * 165.0);
            c.line(prev.0, prev.1, p.0, p.1, 11.0, CREAM, 0.5);
            prev = p;
        }
    }
    c.ring(1248.0, 625.0, 104.0, 36.0, CREAM, 1.0); // The handle, behind the cup.
    c.ellipse(960.0, 822.0, 350.0, 48.0, CREAM, 1.0); // The saucer.
    c.ellipse(960.0, 816.0, 285.0, 36.0, [120, 82, 52], 1.0);
    c.rrect(960.0, 630.0, 252.0, 172.0, 38.0, CREAM, 1.0); // The cup.
    c.rrect(960.0, 668.0, 252.0, 54.0, 8.0, ORANGE, 0.95); // Its band.
    c.ellipse(960.0, 466.0, 252.0, 44.0, [46, 26, 14], 1.0); // The coffee on top.
    c.ellipse(900.0, 458.0, 120.0, 20.0, [96, 58, 30], 0.8);
    for (bx, by) in [(470.0, 880.0), (1450.0, 900.0), (560.0, 960.0), (1360.0, 980.0)] {
        c.ellipse(bx, by, 56.0, 40.0, [104, 64, 34], 1.0); // Beans.
        c.line(bx - 38.0, by - 18.0, bx + 38.0, by + 18.0, 7.0, [52, 30, 16], 1.0);
    }
}

fn magic(c: &mut Canvas) {
    c.dots(170, 3, [255, 240, 200], 0.9, 2.6);
    // A crescent moon: a gold disc with a second disc bitten out of it.
    c.paint(1140.0, 110.0, 1520.0, 490.0, GOLD, 1.0, |x, y| {
        let outer = (x - 1330.0).hypot(y - 300.0) - 175.0;
        let bite = (x - 1412.0).hypot(y - 258.0) - 152.0;
        outer.max(-bite)
    });
    c.ellipse(960.0, 1210.0, 1250.0, 330.0, [8, 10, 28], 1.0); // The hill.
                                                               // A castle of towers on the hill, windows lit.
    let stone: Rgb = [26, 32, 66];
    for (cx, top, hw) in [(640.0, 470.0, 62.0), (800.0, 360.0, 78.0), (960.0, 440.0, 66.0)] {
        c.rrect(cx, (top + 900.0) / 2.0, hw, (900.0 - top) / 2.0, 4.0, stone, 1.0);
        c.poly(&[(cx - hw - 16.0, top), (cx + hw + 16.0, top), (cx, top - 120.0)], [38, 46, 92], 1.0);
        c.line(cx, top - 120.0, cx, top - 168.0, 5.0, GOLD, 1.0);
        c.poly(&[(cx, top - 168.0), (cx + 52.0, top - 152.0), (cx, top - 136.0)], GOLD, 1.0);
        for j in 0..7 {
            let (u, v) = scatter(j, cx as u32);
            c.rrect(cx - hw + 18.0 + u * (hw * 2.0 - 36.0), top + 50.0 + v * (820.0 - top), 6.0, 10.0, 3.0, [255, 205, 110], 0.95);
        }
    }
    c.rrect(800.0, 830.0, 34.0, 62.0, 16.0, [10, 12, 32], 1.0); // The door.
                                                                // A wand with a spark at its tip.
    c.line(400.0, 890.0, 660.0, 630.0, 15.0, [120, 82, 44], 1.0);
    for (dx, dy) in [(0.0, -62.0), (0.0, 62.0), (-62.0, 0.0), (62.0, 0.0), (-44.0, -44.0), (44.0, 44.0), (44.0, -44.0), (-44.0, 44.0)] {
        c.line(672.0, 618.0, 672.0 + dx, 618.0 + dy, 7.0, GOLD, 0.95);
    }
    c.disc(672.0, 618.0, 15.0, [255, 236, 180], 1.0);
    c.ellipse(520.0, 990.0, 460.0, 42.0, [255, 255, 255], 0.06); // Mist.
    c.ellipse(1400.0, 1030.0, 520.0, 46.0, [255, 255, 255], 0.05);
}

fn vintage(c: &mut Canvas) {
    for i in 0..17 {
        let x = i as f32 * 120.0;
        c.line(x, 0.0, x, H as f32, 2.0, CREAM, 0.05); // Pinstripes.
    }
    c.skyline(4, [22, 21, 19], [255, 205, 110]);
    c.disc(960.0, 560.0, 395.0, GOLD, 0.10);
    // The chain, a row of little rings over the top.
    for i in 0..15 {
        let t = i as f32 / 14.0;
        let a = std::f32::consts::PI * (1.15 + t * 0.7);
        c.ring(960.0 + a.cos() * 430.0, 560.0 + a.sin() * 430.0, 17.0, 6.0, GOLD, 0.8);
    }
    c.rrect(960.0, 212.0, 56.0, 36.0, 10.0, GOLD, 1.0); // The crown.
    c.rrect(960.0, 262.0, 20.0, 26.0, 4.0, GOLD, 1.0);
    c.disc(960.0, 580.0, 302.0, GOLD, 1.0); // The case.
    c.disc(960.0, 580.0, 270.0, CREAM, 1.0); // The face.
    c.ring(960.0, 580.0, 242.0, 3.0, [90, 74, 50], 0.8);
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        let (sin, cos) = a.sin_cos();
        c.line(960.0 + sin * 208.0, 580.0 - cos * 208.0, 960.0 + sin * 234.0, 580.0 - cos * 234.0, if i % 3 == 0 { 11.0 } else { 6.0 }, [60, 48, 32], 1.0);
    }
    // Hands at ten past ten, the way watches are shown in shop windows.
    for (a, len, t) in [(-1.05f32, 150.0, 17.0), (1.05, 205.0, 12.0)] {
        c.line(960.0, 580.0, 960.0 + a.sin() * len, 580.0 - a.cos() * len, t, [60, 48, 32], 1.0);
    }
    c.disc(960.0, 580.0, 19.0, GOLD, 1.0);
    c.disc(960.0, 580.0, 8.0, [60, 48, 32], 1.0);
}

fn dragon(c: &mut Canvas) {
    c.disc(960.0, 500.0, 335.0, [240, 120, 40], 0.92); // A low sun.
    c.ring(960.0, 500.0, 372.0, 3.0, ORANGE, 0.5);
    // Two scalloped wings in silhouette, mirrored.
    let wing = [(960.0, 470.0), (700.0, 300.0), (430.0, 210.0), (520.0, 420.0), (360.0, 400.0), (540.0, 560.0), (420.0, 580.0), (680.0, 660.0), (960.0, 640.0)];
    c.poly(&wing, [26, 5, 5], 0.96);
    c.poly(&wing.map(|p| (1920.0 - p.0, p.1)), [26, 5, 5], 0.96);
    c.ellipse(960.0, 620.0, 92.0, 190.0, [26, 5, 5], 0.96); // The body between them.
    c.poly(&[(0.0, 1080.0), (0.0, 880.0), (330.0, 760.0), (620.0, 900.0), (960.0, 800.0), (1300.0, 900.0), (1590.0, 760.0), (1920.0, 880.0), (1920.0, 1080.0)], [18, 4, 4], 1.0);
    // Flames along the bottom, big orange ones with yellow hearts.
    for (cx, w, h) in [(560.0, 120.0, 300.0), (800.0, 150.0, 400.0), (960.0, 170.0, 470.0), (1120.0, 150.0, 400.0), (1360.0, 120.0, 300.0)] {
        c.poly(&flame(cx, w, h), ORANGE, 0.95);
        c.poly(&flame(cx, w * 0.55, h * 0.62), [250, 196, 64], 0.95);
    }
    c.dots(90, 5, [255, 170, 70], 0.8, 3.0); // Embers.
}

/// A teardrop of fire standing on the bottom edge, leaning a little.
fn flame(cx: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    for side in [-1.0, 1.0] {
        for i in 0..=14 {
            let t = if side < 0.0 { i as f32 / 14.0 } else { 1.0 - i as f32 / 14.0 };
            let wide = (t * std::f32::consts::PI).sin().powf(0.65) * w * (1.0 - t * 0.55);
            pts.push((cx + side * wide + t * t * 36.0, H as f32 + 6.0 - t * h));
        }
    }
    pts
}

fn hero(c: &mut Canvas) {
    // Light rays fanning out behind the shield.
    for i in 0..12 {
        if i % 2 == 0 {
            let (a, b) = (i as f32 * std::f32::consts::TAU / 12.0, (i + 1) as f32 * std::f32::consts::TAU / 12.0);
            c.poly(&[(960.0, 560.0), (960.0 + a.cos() * 1600.0, 560.0 + a.sin() * 1600.0), (960.0 + b.cos() * 1600.0, 560.0 + b.sin() * 1600.0)], [255, 255, 255], 0.055);
        }
    }
    c.dots(60, 6, [200, 220, 255], 0.5, 2.0);
    c.skyline(6, [7, 14, 34], [255, 220, 150]);
    // The shield, layer inside layer.
    let shield = |s: f32| [(710.0, 300.0), (1210.0, 300.0), (1210.0, 610.0), (960.0, 890.0), (710.0, 610.0)].map(|p| (960.0 + (p.0 - 960.0) * s, 560.0 + (p.1 - 560.0) * s));
    c.poly(&shield(1.0), GOLD, 1.0);
    c.poly(&shield(0.93), [178, 34, 44], 1.0);
    c.poly(&shield(0.80), [16, 42, 96], 1.0);
    c.ring(960.0, 545.0, 152.0, 8.0, CREAM, 0.9);
    let mut star = Vec::new();
    for i in 0..10 {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 10.0;
        let r = if i % 2 == 0 { 128.0 } else { 52.0 };
        star.push((960.0 + a.cos() * r, 545.0 + a.sin() * r));
    }
    c.poly(&star, CREAM, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_theme_draws_a_full_opaque_picture() {
        let mut seen = Vec::new();
        for which in 2..=6 {
            let (name, px) = picture(which).unwrap();
            assert!(name.ends_with(".png"), "{name}");
            assert_eq!((px.w, px.h), (W, H));
            assert!(px.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 255));
            // Not a blank gradient: the middle differs from a corner, and themes differ from each other.
            let mid = &px.bgra[((H / 2 * W + W / 2) * 4) as usize..][..3];
            assert_ne!(mid, &px.bgra[..3], "{name}");
            let sum: u64 = px.bgra.iter().map(|b| *b as u64).sum();
            assert!(!seen.contains(&sum), "{name} looks like another theme");
            seen.push(sum);
        }
        assert!(picture(0).is_none() && picture(1).is_none() && picture(7).is_none());
    }
}
