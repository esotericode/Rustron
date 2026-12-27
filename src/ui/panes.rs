//! Screens and dialogs in front of the blurred menu.
use super::*;
use crate::{
    app::{Dialog, Password},
    keyboard::Keyboard,
    search::{Search, VISIBLE},
};

/// The keyboard on screen. `active` is off while a list next to it is in use.
pub fn keyboard(a: &App, c: &mut Canvas, board: &Keyboard, area: [f64; 4], active: bool) {
    let [x, y, w, h] = area;
    let step = h / board.rows.len() as f64;
    const GAP: f64 = 6.;
    for (i, row) in board.rows.iter().enumerate() {
        for j in 0..row.len() {
            let (from, to) = board.span(i, j);
            let (l, t, wide) = (x + from * w, y + i as f64 * step, (to - from) * w);
            c.rect(
                l + GAP / 2.,
                t + GAP / 2.,
                wide - GAP,
                step - GAP,
                ROUND - 2.,
                FOCUS.fade(0.62),
            );
            c.target(l, t, wide, step, Target::Cap(i, j));
        }
    }
    let [row, from, to] = board.mark.map(|s| s.at);
    if active {
        let (l, t) = (x + from * w, y + row * step);
        c.rect(
            l + GAP / 2.,
            t + GAP / 2.,
            (to - from) * w - GAP,
            step - GAP,
            ROUND - 2.,
            accent(a),
        );
    }
    for (i, row) in board.rows.iter().enumerate() {
        for (j, key) in row.iter().enumerate() {
            let (from, to) = board.span(i, j);
            let wide = (to - from) * w;
            let on = active && (i, j) == (board.row, board.col);
            let t = Type::new(if key.chars().count() > 1 { 19. } else { 23. }, 0.5);
            let (cx, cy) = (x + from * w + wide / 2., y + (i as f64 + 0.5) * step);
            c.text(key, cx, cy, t.center().within(wide - 14.), if on { BACK } else { TEXT });
        }
    }
}
pub fn search(a: &App, s: &Search, c: &mut Canvas) {
    let typed = a.pads.is_empty();
    c.target(-200., -200., 1680., 1120., Target::Button(Key::Back));
    let query = Type::new(40., 0.7);
    let wide = if s.text.is_empty() {
        c.text("Search all games", EDGE, HEAD + 6., query, LINE);
        -5.
    } else {
        c.text(&s.text, EDGE, HEAD + 6., query, TEXT)
    };
    // A space at the end has a width too.
    let space = if s.text.ends_with(' ') { 10. } else { 0. };
    caret(c, EDGE + wide + 5. + space, HEAD + 6., 40., accent(a));
    const TOP: f64 = 132.;
    let (left, width) = if typed {
        (EDGE, 1280. - 2. * EDGE)
    } else {
        (532., 1280. - EDGE - 532.)
    };
    if !typed {
        keyboard(a, c, &s.board, [EDGE, TOP, 412., 448.], !s.in_list);
    }
    let in_list = typed || s.in_list;
    if s.found.is_empty() && !s.text.trim().is_empty() {
        c.text("No games found", left + 20., TOP + ROW / 2., BODY, MUTED);
    }
    c.save();
    c.window(left - 10., TOP - 6., width + 20., VISIBLE as f64 * ROW + 12., 6.);
    c.shift(0., TOP - s.top.at * ROW);
    if !s.found.is_empty() && in_list {
        c.rect(left, s.focus.at * ROW + 2., width, ROW - 4., ROUND, FOCUS);
    }
    let first = s.top.at.floor().max(0.) as usize;
    for (i, (shelf, title)) in s.found.iter().enumerate().skip(first).take(VISIBLE + 1) {
        let Some(game) = a.shelves.get(*shelf).and_then(|s| s.titles.get(*title)) else {
            continue;
        };
        let y = (i as f64 + 0.5) * ROW;
        let lit = if in_list {
            (1. - (i as f64 - s.focus.at).abs()).clamp(0., 1.)
        } else {
            0.
        };
        let ink = MUTED.mix(accent(a), lit);
        let used = c.text(&a.shelves[*shelf].name, left + width - 20., y, SMALL.right(), ink);
        let mut t = BODY.within(width - used - 60.);
        t.bold += 0.35 * lit;
        c.text(&game.name, left + 20., y, t, SOFT.mix(TEXT, lit));
        c.target(left, y - ROW / 2., width, ROW, Target::Found(i));
    }
    c.restore();
    if !s.found.is_empty() {
        c.text(&crate::app::games(s.found.len()), EDGE, FOOT, LABEL, MUTED);
    }
    let list: &[_] = match (in_list && !s.found.is_empty(), typed) {
        (true, true) => &[("Play", Key::Accept), ("Show in list", Key::Fav), ("Close", Key::Back)],
        (true, false) => &[
            ("Play", Key::Accept),
            ("Show in list", Key::Fav),
            ("Letters", Key::Back),
        ],
        (false, true) => &[("Close", Key::Back)],
        (false, false) => &[
            ("Type", Key::Accept),
            ("Space", Key::Fav),
            ("Delete", Key::Refresh),
            ("Close", Key::Back),
        ],
    };
    hints(a, c, 1280. - EDGE, list);
}
pub fn password(a: &App, p: &Password, c: &mut Canvas) {
    const LEFT: f64 = 150.;
    const WIDE: f64 = 980.;
    let title = format!("Connect to {}", p.net.ssid);
    c.text(&title, 640., HEAD, TITLE.center().within(1100.), TEXT);
    c.rect(LEFT + 3., 110., WIDE - 6., 66., ROUND, PANEL);
    c.frame(LEFT + 3., 110., WIDE - 6., 66., ROUND, 1.5, LINE);
    let count = p.secret.chars().count();
    let x = LEFT + 27.;
    let end = if count == 0 {
        c.text("Password", x, 143., BODY, MUTED);
        x - 4.
    } else if p.visible {
        // Up to 64 letters have to fit in one line.
        let mut t = Type::new(26., 0.4);
        t.size = (26. * 850. / c.measure(&p.secret, t).max(1.)).min(26.);
        x + c.text(&p.secret, x, 143., t, TEXT)
    } else {
        let step = (850. / count as f64).min(17.);
        for i in 0..count {
            c.dot(x + 5. + i as f64 * step, 143., (step * 0.3).min(5.), accent(a));
        }
        x + count as f64 * step
    };
    caret(c, end + 3., 143., 30., accent(a));
    c.text(&count.to_string(), LEFT + WIDE - 24., 143., SMALL.right().even(), MUTED);
    keyboard(a, c, &p.board, [LEFT, 194., WIDE, 408.], true);
    let show = if p.visible { "Hide" } else { "Show" };
    let list = [
        ("Connect", Key::Submit),
        ("Shift", Key::Fav),
        (show, Key::View),
        ("Cancel", Key::Back),
    ];
    hints(a, c, LEFT + WIDE - 3., &list);
}
pub fn dialog(a: &App, d: &Dialog, t: f64, c: &mut Canvas) {
    const WIDE: f64 = 760.;
    const INNER: f64 = WIDE - 104.;
    let mut parts = d.text.split('\n');
    let first = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    // A single short text is the title itself. The height follows the text.
    let head = Type::new(27., 0.7).center().within(INNER);
    let body = Type::new(21., 0.2).center().within(INNER);
    let mut lines = vec![(head, TEXT, c.wrap(first, head, 4))];
    if rest.is_empty() && lines[0].2.len() > 1 {
        lines = vec![(BODY.center().within(INNER), TEXT, c.wrap(first, BODY.within(INNER), 6))];
    }
    for text in rest {
        lines.push((body, SOFT, c.wrap(text, body, 4)));
    }
    let tall: f64 = lines.iter().map(|(t, _, v)| t.size * 1.42 * v.len() as f64).sum();
    let tall = tall + 14. * (lines.len() - 1) as f64;
    let foot = if d.busy { 0. } else { 62. };
    let high = tall + 88. + foot;
    c.save();
    c.fade(t);
    c.zoom(640., 360., 0.95 + 0.05 * t);
    let (x, top) = (640. - WIDE / 2., 360. - high / 2.);
    c.shadow(x, top + 14., WIDE, high, 22., 50., BLACK.fade(0.6));
    c.rect(x, top, WIDE, high, 22., PANEL);
    c.frame(x, top, WIDE, high, 22., 1.2, LINE.fade(0.6));
    let mut y = top + 44.;
    for (kind, ink, v) in lines {
        for line in v {
            c.text(&line, 640., y + kind.size * 0.71, Type { width: 0., ..kind }, ink);
            y += kind.size * 1.42;
        }
        y += 14.;
    }
    if !d.busy {
        c.save();
        c.shift(0., top + high - 50. - FOOT);
        hints(a, c, x + WIDE - 44., &[("OK", Key::Accept)]);
        c.restore();
        c.target(-200., -200., 1680., 1120., Target::Button(Key::Accept));
    }
    c.restore();
}
