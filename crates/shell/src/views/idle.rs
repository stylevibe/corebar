//! The idle screen: a big flip clock, a countdown, or the computer in big numbers.
//! Own designs, drawn with shapes only, in six colour themes. It repaints once a minute
//! (once a second for a countdown), so it costs almost no battery.
use crate::ui::*;
use smooth_core::color::{rgb, Color};
use smooth_core::config::{IdleStyle, IdleTheme};
use smooth_core::date::Date;
use smooth_core::i18n::{month, tr, weekday_short};
use smooth_core::{rect, Rect};

struct Pal {
    bg: Color,
    card: Color,
    text: Color,
    dim: Color,
    faint: Color,
    accent: Color,
    split: Color,
}

fn pal(theme: IdleTheme) -> Pal {
    // Inspired moods only: colours and simple shapes, no logos or characters.
    match theme {
        IdleTheme::Black => Pal { bg: rgb(0x050507), card: rgb(0x18181c), text: rgb(0xeeeef0), dim: rgb(0xbebec4), faint: rgb(0x78787e), accent: rgb(0xe8833a), split: rgb(0x08080a) },
        IdleTheme::Coffee => Pal { bg: rgb(0x211611), card: rgb(0x3a271c), text: rgb(0xf5dec4), dim: rgb(0xd8b995), faint: rgb(0x9a7a5c), accent: rgb(0xe8833a), split: rgb(0x170f0b) },
        IdleTheme::Magic => Pal { bg: rgb(0x100e26), card: rgb(0x262052), text: rgb(0xe6e2ff), dim: rgb(0xb9b2e8), faint: rgb(0x7d76b8), accent: rgb(0xd4af37), split: rgb(0x0a0820) },
        IdleTheme::Vintage => Pal { bg: rgb(0x18181a), card: rgb(0x343230), text: rgb(0xeee8dc), dim: rgb(0xc9bfa8), faint: rgb(0x8a8172), accent: rgb(0xb08d57), split: rgb(0x0e0e10) },
        IdleTheme::Dragon => Pal { bg: rgb(0x120a0a), card: rgb(0x401410), text: rgb(0xfae6d2), dim: rgb(0xe0b49a), faint: rgb(0x9c6a55), accent: rgb(0xe85c28), split: rgb(0x0c0606) },
        IdleTheme::Hero => Pal { bg: rgb(0x0a1026), card: rgb(0x162a5c), text: rgb(0xebf2ff), dim: rgb(0xaec6f2), faint: rgb(0x6d84b8), accent: rgb(0xdc3040), split: rgb(0x060b1c) },
    }
}

fn card(ui: &mut Ui, r: Rect, text: &str, size: f32, p: &Pal) {
    ui.p.fill(r, 18.0, p.card);
    ui.center(text, r, size, 700, p.text);
    // The split of a flip card.
    ui.p.fill(rect(r.x, r.cy() - 1.0, r.w, 2.0), 0.0, p.split);
}

pub fn draw(ui: &mut Ui) {
    let (st, a) = (ui.st, ui.p.area());
    let p = pal(st.cfg.idle.theme);
    ui.p.fill(a, 0.0, p.bg);
    // Quiet decoration: soft rings in two corners and five dots, like the bar.
    for (x, y) in [(a.x + 90.0, a.y + 90.0), (a.right() - 90.0, a.bottom() - 90.0)] {
        ui.p.ring(x, y, 64.0, 3.0, 1.0, p.accent.alpha(0.35), p.accent.alpha(0.35));
        ui.p.ring(x, y, 42.0, 2.0, 1.0, p.accent.alpha(0.22), p.accent.alpha(0.22));
        ui.p.circle(x, y, 5.0, p.accent.alpha(0.6));
    }
    for i in 0..5 {
        ui.p.circle(a.cx() + (i as f32 - 2.0) * 26.0, a.bottom() - 58.0, 4.0, if i == 2 { p.accent } else { p.faint });
    }
    let secs = st.now.rem_euclid(86_400);
    let (h24, m) = (secs / 3600, secs / 60 % 60);
    let today = Date::of(st.now);
    match st.cfg.idle.style {
        IdleStyle::FlipClock => {
            let h = if h24 % 12 == 0 { 12 } else { h24 % 12 };
            let w = (a.w * 0.30).min(430.0);
            let card_h = w * 0.92;
            let y = a.cy() - card_h / 2.0 - 30.0;
            let x = a.cx() - w - 14.0;
            card(ui, rect(x, y, w, card_h), &h.to_string(), w * 0.72, &p);
            card(ui, rect(x + w + 28.0, y, w, card_h), &format!("{m:02}"), w * 0.72, &p);
            ui.text(if h24 >= 12 { "PM" } else { "AM" }, rect(x + 22.0, y + 16.0, 80.0, 30.0), 22.0, 600, p.accent);
            let date = format!("{} {} {} {}", weekday_short(today.weekday()).trim_end_matches('.'), today.d, month(today.m), today.y);
            ui.center(&date, rect(a.x, y + card_h + 26.0, a.w, 36.0), 24.0, 500, p.dim);
            calendar(ui, rect(a.right() - 330.0, 36.0, 294.0, 250.0), today, &p);
            if let Some(b) = st.battery {
                ui.center(&format!("{} {}%", tr("Battery"), b.percent), rect(a.x, a.bottom() - 96.0, a.w, 28.0), 16.0, 500, p.faint);
            }
        }
        IdleStyle::Countdown => {
            let total = st.cfg.idle.countdown.max(1) as i64 * 60;
            let left = st.idle_at.map_or(total, |at| (total - at.elapsed().as_secs() as i64).max(0));
            let text = format!("{}:{:02}", left / 60, left % 60);
            let w = (a.w * 0.52).min(720.0);
            card(ui, rect(a.cx() - w / 2.0, a.cy() - w * 0.26, w, w * 0.52), &text, w * 0.34, &p);
            ui.center(tr("Time left"), rect(a.x, a.cy() + w * 0.30, a.w, 32.0), 20.0, 500, p.dim);
        }
        IdleStyle::Stats => {
            let s = &st.stats;
            let mem = if s.mem_total > 0 { s.mem_used as f64 / s.mem_total as f64 * 100.0 } else { 0.0 };
            let lines = [
                (tr("Processor"), format!("{:.0}%", s.cpu * 100.0)),
                (tr("Memory"), format!("{mem:.0}%")),
                (tr("Battery"), st.battery.map_or_else(|| "-".into(), |b| format!("{}%", b.percent))),
            ];
            for (i, (name, value)) in lines.iter().enumerate() {
                let w = (a.w * 0.24).min(340.0);
                let x = a.cx() + (i as f32 - 1.0) * (w + 24.0) - w / 2.0;
                card(ui, rect(x, a.cy() - w * 0.42, w, w * 0.84), value, w * 0.34, &p);
                ui.center(name, rect(x, a.cy() + w * 0.48, w, 28.0), 17.0, 500, p.dim);
            }
        }
    }
    ui.center(tr("Move the mouse or click to go back"), rect(a.x, a.bottom() - 34.0, a.w, 22.0), 13.0, 400, p.faint);
}

fn calendar(ui: &mut Ui, a: Rect, today: Date, p: &Pal) {
    if a.x < 40.0 {
        return;
    }
    ui.p.fill(a, 18.0, p.card.alpha(0.75));
    ui.center(&format!("{} {}", month(today.m), today.y), rect(a.x, a.y + 10.0, a.w, 26.0), 16.0, 600, p.text);
    let first = Date::new(today.y, today.m, 1);
    let lead = first.weekday();
    for i in 0..42usize {
        let d = first.add(i as i64 - lead as i64);
        let r = rect(a.x + 14.0 + (i % 7) as f32 * 38.0, a.y + 46.0 + (i / 7) as f32 * 32.0, 38.0, 32.0);
        if d == today {
            ui.p.fill(r.center(30.0, 30.0), 9.0, p.accent);
        }
        let col = if d == today {
            p.bg
        } else if d.m == today.m {
            p.dim
        } else {
            p.faint
        };
        ui.center(&d.d.to_string(), r, 13.0, 500, col);
    }
}
