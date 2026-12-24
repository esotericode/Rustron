//! Settings, a panel at the right side.
use super::*;
use crate::{
    app::{ACCENTS, Kind, Page},
    settings::VISIBLE,
};

const WIDE: f64 = 590.;
const LEFT: f64 = 36.;
const INNER: f64 = WIDE - 2. * LEFT;
const TOP: f64 = 118.;

pub fn draw(a: &App, c: &mut Canvas) {
    let m = &a.moves;
    let open = m.slide.at.clamp(0., 1.);
    if open == 0. {
        return;
    }
    c.hits.clear();
    c.target(-200., -200., 1680., 1120., Target::Button(Key::Back));
    let menu = a.menu();
    c.save();
    c.shift(1280. - WIDE * open, 0.);
    c.shadow(0., -60., WIDE + 400., 840., 0., 46., BLACK.fade(0.55 * open));
    c.rect(0., -200., WIDE + 1400., 1120., 0., PANEL);
    c.target(0., -200., WIDE + 400., 1120., Target::Row(usize::MAX));
    // Another page comes in from the side it lies on.
    let page = m.page.at;
    c.save();
    c.fade(1. - page.abs());
    c.shift(page * 30., 0.);
    c.text(&menu.title, LEFT + 20., HEAD, TITLE.within(INNER - 40.), TEXT);
    c.save();
    c.window(0., TOP - 6., WIDE, VISIBLE as f64 * ROW + 12., 6.);
    c.shift(0., TOP - m.top.at * ROW);
    if !menu.rows.is_empty() {
        c.rect(LEFT, m.focus.at * ROW + 2., INNER, ROW - 4., ROUND, FOCUS);
    }
    let first = m.top.at.floor().max(0.) as usize;
    for (i, e) in menu.rows.iter().enumerate().skip(first).take(VISIBLE + 1) {
        row(a, c, i, e, m.focus.at);
    }
    c.restore();
    if !menu.note.is_empty() && menu.rows.len() < VISIBLE {
        let y = TOP + menu.rows.len() as f64 * ROW + 14.;
        c.paragraph(&menu.note, LEFT + 20., y, SMALL.within(INNER - 40.), MUTED, 4);
    }
    c.restore();
    if menu.rows.len() > VISIBLE {
        let text = format!("{} / {}", a.row + 1, menu.rows.len());
        c.text(&text, LEFT + 20., FOOT, LABEL.even(), MUTED);
    }
    let verb = menu.rows.get(a.row).map_or("", |e| a.verb(e));
    let list = [(verb, Key::Accept), ("Back", Key::Back)];
    hints(
        a,
        c,
        WIDE - LEFT - 20.,
        if verb.is_empty() { &list[1..] } else { &list },
    );
    c.restore();
}
fn row(a: &App, c: &mut Canvas, i: usize, e: &crate::app::Entry, focus: f64) {
    let y = (i as f64 + 0.5) * ROW;
    // How much the highlight is here. Text and color follow it.
    let lit = (1. - (i as f64 - focus).abs()).clamp(0., 1.);
    let ink = SOFT.mix(TEXT, lit);
    let tone = MUTED.mix(accent(a), lit);
    c.target(LEFT, y - ROW / 2., INNER, ROW, Target::Row(i));
    let mut x = LEFT + 20.;
    if matches!(a.page, Page::Main) {
        icons::draw(c, e.id, x + 14., y, tone);
        x += 48.;
    }
    let mut right = LEFT + INNER - 20.;
    match e.kind {
        Kind::Page => {
            c.line(&[(right - 7., y - 7.), (right, y), (right - 7., y + 7.)], 2.2, tone);
            right -= 24.;
        }
        Kind::Choice => {
            // The arrows open up around the value while it can be changed.
            let arrow = |c: &mut Canvas, x: f64, d: f64| {
                c.line(
                    &[(x - 3. * d, y - 6.), (x + 3. * d, y), (x - 3. * d, y + 6.)],
                    2.2,
                    tone.fade(lit),
                );
            };
            arrow(c, right - 4., 1.);
            right -= 20. * lit;
            let wide = c.measure(&e.value, LABEL.within(250.));
            arrow(c, right - wide - 16., -1.);
        }
        _ => {}
    }
    let used = match e.kind {
        Kind::Switch(on) => {
            let t = a.moves.knobs.iter().find(|(id, _)| *id == e.id);
            let t = t.map_or(if on { 1. } else { 0. }, |(_, s)| s.at);
            switch(c, right - 48., y, t, accent(a));
            48.
        }
        Kind::Level => {
            let off = a.sound.as_ref().is_none_or(|s| s.muted);
            c.text(&e.value, right, y, LABEL.right().even().within(80.), tone);
            volume(
                c,
                right - 284.,
                y,
                a.moves.level.at,
                if off { MUTED } else { accent(a) },
            );
            284.
        }
        Kind::Colors => colors(a, c, right, y, ink),
        _ => c.text(&e.value, right, y, LABEL.right().within(250.), tone),
    };
    let room = right - x - used - 16.;
    let mut t = BODY.within(room);
    t.bold += 0.35 * lit;
    c.text(&e.label, x, y, t, ink);
}
fn switch(c: &mut Canvas, x: f64, y: f64, t: f64, on: Ink) {
    c.rect(x, y - 14., 48., 28., 14., LINE.mix(on, t));
    c.dot(x + 14. + 20. * t, y, 10., TEXT.mix(BACK, t));
}
fn volume(c: &mut Canvas, x: f64, y: f64, level: f64, ink: Ink) {
    const LONG: f64 = 196.;
    let filled = level.clamp(0., 1.) * LONG;
    c.rect(x, y - 4., LONG, 8., 4., LINE);
    if level > 0. {
        c.rect(x, y - 4., filled.max(8.), 8., 4., ink);
    }
    c.dot(x + filled, y, 9., ink);
    // A click sets the nearest step of 5.
    let part = LONG / 20.;
    for i in 0..=20 {
        let at = x + (i as f64 - 0.5) * part;
        c.target(at, y - 24., part, 48., Target::Volume(i * 5));
    }
}
fn colors(a: &App, c: &mut Canvas, right: f64, y: f64, ink: Ink) -> f64 {
    const STEP: f64 = 38.;
    let n = ACCENTS.len();
    for i in 0..=n {
        let x = right - 12. - (n - i) as f64 * STEP;
        match ACCENTS.get(i) {
            Some((_, color)) => c.dot(x, y, 9.5, Ink::hex(*color)),
            // Every system its own: a dot of all colors.
            None => {
                for (k, (_, color)) in ACCENTS.iter().enumerate() {
                    let from = k as f64 / n as f64 + 0.03;
                    c.arc(x, y, 6.6, from, from + 0.19, 5.4, Ink::hex(*color));
                }
            }
        }
        if i == a.state.accent {
            c.ring(x, y, 14.5, 2., ink);
        }
    }
    n as f64 * STEP + 28.
}
