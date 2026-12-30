//! The idle screen: a big flip clock, a countdown, or the computer in big numbers.
//! Own design, drawn with shapes only. It repaints once a minute (once a second for a
//! countdown), so it costs almost no battery.
use crate::state::*;
use crate::ui::*;
use smooth_core::color::rgb;
use smooth_core::config::IdleStyle;
use smooth_core::date::Date;
use smooth_core::i18n::{month, tr, weekday_short};
use smooth_core::rect;

fn card(ui: &mut Ui, r: Rect, text: &str, size: f32) {
    ui.p.fill(r, 18.0, rgb(0x18181c));
    ui.center(text, r, size, 700, rgb(0xeeeef0));
    // The split of a flip card.
    ui.p.fill(rect(r.x, r.cy() - 1.0, r.w, 2.0), 0.0, rgb(0x08080a));
}

pub fn draw(ui: &mut Ui) {
    let (st, a) = (ui.st, ui.p.area());
    ui.p.fill(a, 0.0, rgb(0x050507));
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
            card(ui, rect(x, y, w, card_h), &h.to_string(), w * 0.72);
            card(ui, rect(x + w + 28.0, y, w, card_h), &format!("{m:02}"), w * 0.72);
            ui.text(if h24 >= 12 { "PM" } else { "AM" }, rect(x + 22.0, y + 16.0, 80.0, 30.0), 22.0, 600, rgb(0xb4b4ba));
            let date = format!("{} {} {} {}", weekday_short(today.weekday()).trim_end_matches('.'), today.d, month(today.m), today.y);
            ui.center(&date, rect(a.x, y + card_h + 26.0, a.w, 36.0), 24.0, 500, rgb(0xbebec4));
            calendar(ui, rect(a.right() - 330.0, 36.0, 294.0, 250.0), today);
            if let Some(b) = st.battery {
                ui.center(&format!("{} {}%", tr("Battery"), b.percent), rect(a.x, a.bottom() - 64.0, a.w, 28.0), 16.0, 500, rgb(0x96969c));
            }
        }
        IdleStyle::Countdown => {
            let total = st.cfg.idle.countdown.max(1) as i64 * 60;
            let left = st.idle_at.map_or(total, |at| (total - at.elapsed().as_secs() as i64).max(0));
            let text = format!("{}:{:02}", left / 60, left % 60);
            let w = (a.w * 0.52).min(720.0);
            card(ui, rect(a.cx() - w / 2.0, a.cy() - w * 0.26, w, w * 0.52), &text, w * 0.34);
            ui.center(tr("Time left"), rect(a.x, a.cy() + w * 0.30, a.w, 32.0), 20.0, 500, rgb(0xb4b4ba));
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
                card(ui, rect(x, a.cy() - w * 0.42, w, w * 0.84), value, w * 0.34);
                ui.center(name, rect(x, a.cy() + w * 0.48, w, 28.0), 17.0, 500, rgb(0xb4b4ba));
            }
        }
    }
    ui.center(tr("Move the mouse or click to go back"), rect(a.x, a.bottom() - 34.0, a.w, 22.0), 13.0, 400, rgb(0x78787e));
}

fn calendar(ui: &mut Ui, a: Rect, today: Date) {
    if a.x < 40.0 {
        return;
    }
    ui.p.fill(a, 18.0, rgb(0x121215));
    ui.center(&format!("{} {}", month(today.m), today.y), rect(a.x, a.y + 10.0, a.w, 26.0), 16.0, 600, rgb(0xdcdce0));
    let first = Date::new(today.y, today.m, 1);
    let lead = first.weekday();
    for i in 0..42usize {
        let d = first.add(i as i64 - lead as i64);
        let r = rect(a.x + 14.0 + (i % 7) as f32 * 38.0, a.y + 46.0 + (i / 7) as f32 * 32.0, 38.0, 32.0);
        if d == today {
            ui.p.fill(r.center(30.0, 30.0), 9.0, ui.c.accent);
        }
        let col = if d == today {
            ui.c.on_accent
        } else if d.m == today.m {
            rgb(0xd2d2d6)
        } else {
            rgb(0x69696e)
        };
        ui.center(&d.d.to_string(), r, 13.0, 500, col);
    }
}
