//! The terminal: a sheet of text, and the keyboard below it.
use super::*;
use crate::terminal::{COLUMNS, LINES, Terminal, color};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{
        TermMode,
        cell::{Cell, Flags},
        color::Colors,
    },
    vte::ansi::{Color, CursorShape, NamedColor},
};

/// One letter: 17 by 37 pixels of the TV.
const W: f64 = 34. / 3.;
const H: f64 = 74. / 3.;
const LEFT: f64 = 52.;
const WIDE: f64 = 1280. - 2. * LEFT;
const TOP: f64 = 28.;
/// From the edge of the sheet to the text.
const PAD: f64 = 14.;
const SIDE: f64 = (WIDE - COLUMNS as f64 * W) / 2.;

fn ink(colors: &Colors, c: Color) -> Ink {
    let index = match c {
        Color::Spec(c) => return Ink::hex(u32::from_be_bytes([0, c.r, c.g, c.b])),
        Color::Indexed(i) => i as usize,
        Color::Named(name) => name as usize,
    };
    match colors[index] {
        Some(c) => Ink::hex(u32::from_be_bytes([0, c.r, c.g, c.b])),
        None => Ink::hex(color(index)),
    }
}
/// The colors of a letter and of what is behind it. None is the sheet itself.
fn inks(colors: &Colors, cell: &Cell) -> (Ink, Option<Ink>) {
    let mut front = ink(colors, cell.fg);
    let plain = cell.bg == Color::Named(NamedColor::Background);
    let mut back = (!plain).then(|| ink(colors, cell.bg));
    if cell.flags.contains(Flags::INVERSE) {
        (front, back) = (back.unwrap_or(ink(colors, cell.bg)), Some(front));
    }
    if cell.flags.contains(Flags::DIM) {
        front = front.fade(0.6);
    }
    (front, back)
}
pub fn draw(a: &App, t: &Terminal, c: &mut Canvas) {
    c.target(-200., -200., 1680., 1120., Target::Button(Key::Leave));
    let rise = t.rise.at.clamp(0., 1.);
    let text = LINES.map(|n| n as f64 * H);
    let high = text[0] + (text[1] - text[0]) * rise + 2. * PAD;
    c.rect(LEFT, TOP, WIDE, high, 16., PANEL.fade(0.72));
    c.frame(LEFT, TOP, WIDE, high, 16., 1.2, LINE.fade(0.5));
    // A click on the text is not a click beside it.
    c.target(LEFT, TOP, WIDE, high, Target::Row(usize::MAX));
    c.save();
    c.window(LEFT, TOP + PAD - 3., WIDE, high - 2. * PAD + 6., 3.);
    c.shift(LEFT + SIDE, TOP + PAD);
    sheet(a, t, high, c);
    c.restore();
    if rise > 0. {
        c.save();
        // It goes down with the edge of the sheet and out of sight.
        c.fade(rise);
        c.window(0., 0., 1280., 634., 12. * (1. - rise));
        let top = TOP + text[1] + 2. * PAD + 9.;
        c.shift(0., (text[0] - text[1]) * (1. - rise));
        let (step, area) = ((632. - top) / 5., [LEFT - 3., top, WIDE + 6., 632. - top]);
        panes::keyboard(a, c, &t.board, area, true);
        let on = [("Shift", t.mods.shift), ("Ctrl", t.mods.ctrl), ("Alt", t.mods.alt)];
        for (i, row) in t.board.rows.iter().enumerate() {
            for (j, key) in row.iter().enumerate() {
                if on.contains(&(key.as_str(), true)) {
                    let (from, to) = t.board.span(i, j);
                    let (x, y) = (area[0] + from * area[2], top + i as f64 * step);
                    let wide = (to - from) * area[2];
                    c.frame(x + 3., y + 3., wide - 6., step - 6., ROUND - 2., 2., accent(a));
                }
            }
        }
        c.restore();
    }
    let list: &[_] = match (a.pads.is_empty(), t.keys) {
        (true, _) => &[("Close", Key::Leave)],
        (_, true) => &[
            ("Type", Key::Accept),
            ("Space", Key::Fav),
            ("Delete", Key::Refresh),
            ("Enter", Key::Menu),
            ("Tab", Key::NextLetter),
            ("Shift", Key::PrevLetter),
            ("Hide keys", Key::View),
            ("Close", Key::Back),
        ],
        (_, false) => &[
            ("Enter", Key::Accept),
            ("Esc", Key::Back),
            ("Space", Key::Fav),
            ("Delete", Key::Refresh),
            ("Tab", Key::NextLetter),
            ("Keyboard", Key::View),
        ],
    };
    hints(a, c, LEFT + WIDE - 12., list);
}
/// The lines of text that are in view. The first one is at the height 0.
fn sheet(a: &App, t: &Terminal, high: f64, c: &mut Canvas) {
    let screen = t.screen.lock();
    let (grid, colors) = (screen.grid(), screen.colors());
    let view = grid.display_offset() as f64 + t.glide.at;
    let newest = grid.screen_lines() as i32 - 1;
    let first = ((-view).floor() as i32).max(-(grid.history_size() as i32));
    let last = ((-view + high / H).ceil() as i32).min(newest);
    let cursor = grid.cursor.point;
    let shape = match screen.cursor_style().shape {
        _ if !screen.mode().contains(TermMode::SHOW_CURSOR) => CursorShape::Hidden,
        shape => shape,
    };
    for line in first..=last {
        let y = (line as f64 + view) * H;
        let row = &grid[Line(line)];
        // Neighbors of one color are one box.
        let mut from = 0;
        while from < COLUMNS {
            let back = inks(colors, &row[Column(from)]).1;
            let more = (from..COLUMNS).take_while(|&i| inks(colors, &row[Column(i)]).1 == back);
            let to = from + more.count();
            if let Some(back) = back {
                c.tile(from as f64 * W, y, (to - from) as f64 * W, H, back);
            }
            from = to;
        }
        for i in 0..COLUMNS {
            let cell = &row[Column(i)];
            let wide = if cell.flags.contains(Flags::WIDE_CHAR) { 2. } else { 1. } * W;
            let x = i as f64 * W;
            let mut front = inks(colors, cell).0;
            if (Line(line), Column(i)) == (cursor.line, cursor.column) {
                match shape {
                    CursorShape::Block => {
                        c.tile(x, y, wide, H, accent(a));
                        front = BACK;
                    }
                    CursorShape::Underline => c.tile(x, y + H - 3., wide, 2., accent(a)),
                    CursorShape::Beam => c.tile(x, y, 2., H, accent(a)),
                    CursorShape::HollowBlock => c.frame(x, y, wide, H, 0., 1.5, accent(a)),
                    CursorShape::Hidden => {}
                }
            }
            if cell.flags.contains(Flags::HIDDEN) {
                continue;
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                c.tile(x, y + H - 4., wide, 1.4, front);
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                c.tile(x, y + H * 0.52, wide, 1.4, front);
            }
            let style = cell.flags.contains(Flags::BOLD) as u8 + 2 * cell.flags.contains(Flags::ITALIC) as u8;
            for letter in [cell.c].iter().chain(cell.zerowidth().into_iter().flatten()) {
                if *letter != ' ' {
                    c.letter(*letter, style, [x, y, wide, H], front);
                }
            }
        }
    }
    let older = grid.history_size() as f64;
    if view > 0. && older > 0. {
        // Where this is in all lines there are.
        let (all, room) = (older + newest as f64 + 1., high - 2. * PAD);
        let long = (room * (newest as f64 + 1.) / all).max(24.);
        let y = (room - long) * (1. - view / older).clamp(0., 1.);
        c.rect(COLUMNS as f64 * W + SIDE - 9., y, 3., long, 1.5, MUTED);
    }
}
