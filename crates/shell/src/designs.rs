//! The user's own design, drawn in code when it is used. Wallpapers themselves are real
//! photographs from Unsplash (see smooth_core::photos), never drawings.
use smooth_core::config::CustomPattern;
use smooth_platform::image::{self, Pixels};

const W: u32 = 1920;
const H: u32 = 1080;
type Rgb = [u8; 3];

/// The user's own design as a PNG file.
pub fn custom(colour: &str, pattern: CustomPattern) -> Option<Vec<u8>> {
    image::png(&custom_picture(colour, pattern)).ok()
}

/// A small copy of the user's own design, for its preview box.
pub fn custom_preview(colour: &str, pattern: CustomPattern) -> Pixels {
    shrink(&custom_picture(colour, pattern), 320)
}

fn custom_picture(colour: &str, pattern: CustomPattern) -> Pixels {
    let base = parse(colour).unwrap_or([33, 22, 17]);
    let dark = base.map(|v| (v as f32 * 0.45) as u8);
    let light = base.map(|v| (v as f32 + (255.0 - v as f32) * 0.55) as u8);
    let mut c = Canvas::new(base, dark);
    match pattern {
        CustomPattern::Rings => {
            for i in 0..7 {
                c.ring(960.0, 540.0, 90.0 + i as f32 * 72.0, 5.0, if i % 2 == 0 { light } else { ORANGE }, 0.75);
            }
            c.disc(960.0, 540.0, 34.0, ORANGE, 0.95);
        }
        CustomPattern::Dots => {
            c.dots(260, 21, light, 0.85, 5.0);
            c.disc(960.0, 540.0, 120.0, ORANGE, 0.9);
        }
        CustomPattern::Waves => {
            for row in 0..9 {
                let y = 180.0 + row as f32 * 92.0;
                let mut prev = (0.0, y);
                for i in 1..=48 {
                    let x = i as f32 * 40.0;
                    let p = (x, y + (x / 190.0 + row as f32).sin() * 34.0);
                    c.line(prev.0, prev.1, p.0, p.1, 7.0, if row % 2 == 0 { light } else { ORANGE }, 0.7);
                    prev = p;
                }
            }
        }
        CustomPattern::Plain => {
            c.disc(1500.0, 260.0, 210.0, light, 0.35);
            c.ring(1500.0, 260.0, 260.0, 4.0, ORANGE, 0.7);
        }
    }
    Pixels { w: W, h: H, bgra: c.bgra }
}

fn parse(hex: &str) -> Option<Rgb> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Shrink a picture to about `wide` pixels across, averaging each block of pixels.
fn shrink(px: &Pixels, wide: u32) -> Pixels {
    if px.w <= wide {
        return Pixels { w: px.w, h: px.h, bgra: px.bgra.clone() };
    }
    let (w, h) = (wide, (px.h * wide / px.w).max(1));
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x * px.w / w, ((x + 1) * px.w / w).max(x * px.w / w + 1));
            let (y0, y1) = (y * px.h / h, ((y + 1) * px.h / h).max(y * px.h / h + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1.min(px.h) {
                for sx in x0..x1.min(px.w) {
                    let at = ((sy * px.w + sx) * 4) as usize;
                    for i in 0..4 {
                        sum[i] += px.bgra[at + i] as u32;
                    }
                }
            }
            let n = ((x1.min(px.w) - x0) * (y1.min(px.h) - y0)).max(1);
            let at = ((y * w + x) * 4) as usize;
            for i in 0..4 {
                bgra[at + i] = (sum[i] / n) as u8;
            }
        }
    }
    Pixels { w, h, bgra }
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
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, ax: f32, ay: f32, bx: f32, by: f32, t: f32, c: Rgb, a: f32) {
        let pad = t / 2.0 + 1.0;
        self.paint(ax.min(bx) - pad, ay.min(by) - pad, ax.max(bx) + pad, ay.max(by) + pad, c, a, |x, y| seg(x, y, ax, ay, bx, by) - t / 2.0);
    }
    /// Little scattered dots over the whole picture, like stars or embers.
    fn dots(&mut self, n: u32, salt: u32, c: Rgb, a: f32, big: f32) {
        for i in 0..n {
            let (u, v) = scatter(i, salt);
            self.disc(u * W as f32, v * H as f32, 1.2 + u * big, c, a * (0.4 + 0.6 * v));
        }
    }
}

/// How far a point is from a line segment.
fn seg(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = if dx == 0.0 && dy == 0.0 { 0.0 } else { (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0) };
    (x - (ax + dx * t)).hypot(y - (ay + dy * t))
}

const ORANGE: Rgb = [232, 116, 36];

