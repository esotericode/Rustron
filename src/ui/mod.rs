//! What it all looks like. Sizes, colors and shared parts are here, so every
//! screen uses the same ones.
mod icons;
mod library;
mod panes;
mod settings;
mod terminal;
use crate::{
    app::{App, Key, Pane, Target},
    canvas::{Canvas, Ink, Type},
    gpu::Veil,
    library::Labels,
};

pub const BACK: Ink = Ink::hex(0x0e1014);
pub const PANEL: Ink = Ink::hex(0x171a20);
/// The highlight behind a selected row.
pub const FOCUS: Ink = Ink::hex(0x2a2f39);
pub const LINE: Ink = Ink::hex(0x444a57);
pub const TEXT: Ink = Ink::hex(0xf4f6fb);
pub const SOFT: Ink = Ink::hex(0xbfc5d0);
pub const MUTED: Ink = Ink::hex(0x8f96a5);
pub const BLACK: Ink = Ink::hex(0);

/// Space to the edges of the screen, and the heights of the first and last line.
pub const EDGE: f64 = 64.;
pub const HEAD: f64 = 66.;
pub const FOOT: f64 = 656.;
/// One row in Settings and in lists.
pub const ROW: f64 = 56.;
pub const ROUND: f64 = 12.;

pub const TITLE: Type = Type::new(38., 0.75);
pub const BODY: Type = Type::new(24., 0.2);
pub const LABEL: Type = Type::new(21., 0.2);
pub const SMALL: Type = Type::new(18., 0.25);

pub fn accent(a: &App) -> Ink {
    let [r, g, b] = a.moves.tint.map(|s| s.at.clamp(0., 1.) as f32);
    Ink([r, g, b, 1.])
}
pub fn draw(a: &App, c: &mut Canvas) -> Veil {
    let m = &a.moves;
    c.save();
    if a.state.inset {
        c.zoom(640., 360., 0.93);
    }
    library::draw(a, c);
    settings::draw(a, c);
    // A dialog can open in front of a pane. Then the pane is blurred with the rest.
    let (pane, dialog) = (m.pane.at.clamp(0., 1.), m.dialog.at.clamp(0., 1.));
    let blur_pane = dialog == 0. && pane > 0.;
    let mut veil = Veil::default();
    if let Some(shown) = &a.pane {
        c.hits.clear();
        if blur_pane {
            veil = Veil {
                blur: pane as f32,
                dark: 0.84 * pane as f32,
            };
            c.bring_front();
        } else {
            c.cover(BACK.fade(0.94 * pane));
        }
        c.save();
        c.fade(pane);
        c.zoom(640., 360., 1.03 - 0.03 * pane);
        match shown {
            Pane::Search(s) => panes::search(a, s, c),
            Pane::Password(p) => panes::password(a, p, c),
            Pane::Terminal => a.terminal.iter().for_each(|t| terminal::draw(a, t, c)),
        }
        c.restore();
    }
    if let Some(d) = &a.dialog
        && dialog > 0.
    {
        c.hits.clear();
        veil = Veil {
            blur: dialog as f32,
            dark: 0.55 * dialog as f32,
        };
        c.bring_front();
        panes::dialog(a, d, dialog, c);
    }
    c.restore();
    if !a.meter.is_empty() && a.state.meter {
        c.text(&a.meter, 20., 22., Type::new(15., 0.2).even(), MUTED);
    }
    c.cover(BLACK.fade(m.sleep.at));
    veil
}

/// What the buttons do, from right to left at the bottom of a screen. The first
/// one is the main action. Returns where the free space on the left ends.
pub fn hints(a: &App, c: &mut Canvas, mut right: f64, list: &[(&str, Key)]) -> f64 {
    let y = FOOT;
    for (i, (text, key)) in list.iter().enumerate() {
        let main = i == 0;
        let ink = if main { TEXT } else { SOFT };
        let wide = c.text(text, right, y, LABEL.right(), ink);
        let end = right - wide - 11.;
        let start = end - button(a, c, end, y, *key, main);
        c.target(start - 12., y - 27., right - start + 24., 54., Target::Button(*key));
        right = start - 28.;
    }
    right
}
/// A button of the gamepad or keyboard in use, ending at `right`. Returns its width.
fn button(a: &App, c: &mut Canvas, right: f64, y: f64, key: Key, main: bool) -> f64 {
    let style = a.style();
    let typed = a.pads.is_empty();
    let name = match (key, typed) {
        (Key::Accept | Key::Submit, true) => "Enter",
        (Key::Back, true) => "Esc",
        (Key::Menu, true) => "M",
        (Key::View, true) if a.pane_open => "F2",
        (Key::View, true) => "/",
        (Key::Fav, true) if a.pane_open => "Tab",
        (Key::Fav, true) => "Y",
        (Key::Refresh, true) => "R",
        (Key::Leave, true) => "Shift Esc",
        (Key::Accept, _) if style == Labels::PlayStation => "×",
        (Key::Back, _) if style == Labels::PlayStation => "○",
        (Key::Fav, _) if style == Labels::PlayStation => "△",
        (Key::Refresh, _) if style == Labels::PlayStation => "□",
        (Key::Accept, _) => "A",
        (Key::Back, _) => "B",
        (Key::Fav, _) => "Y",
        (Key::Refresh, _) => "X",
        (Key::View, _) if style == Labels::PlayStation => "Select",
        (Key::View, _) if style == Labels::Nintendo => "–",
        (Key::View, _) => "View",
        (Key::Menu | Key::Submit, _) if style == Labels::Nintendo => "+",
        (Key::PrevLetter, _) if style == Labels::PlayStation => "L1",
        (Key::NextLetter, _) if style == Labels::PlayStation => "R1",
        (Key::PrevLetter, _) if style == Labels::Nintendo => "L",
        (Key::NextLetter, _) if style == Labels::Nintendo => "R",
        (Key::PrevLetter, _) => "LB",
        (Key::NextLetter, _) => "RB",
        _ => "",
    };
    let t = Type::new(if name.chars().count() > 1 { 15. } else { 18. }, 0.8);
    let wide = if name.chars().count() > 1 {
        c.measure(name, t) + 20.
    } else {
        30.
    };
    let round = if typed { 8. } else { 15. };
    let (x, top) = (right - wide, y - 15.);
    let ink = if main {
        c.rect(x, top, wide, 30., round, accent(a));
        BACK
    } else {
        c.rect(x, top, wide, 30., round, FOCUS);
        TEXT
    };
    if name.is_empty() {
        for dy in [-5., 0., 5.] {
            c.line(&[(x + 9.5, y + dy), (x + 20.5, y + dy)], 1.8, ink);
        }
    }
    c.text(name, x + wide / 2., y, t.center(), ink);
    wide
}
/// A cursor, three quarters as high as the text.
fn caret(c: &mut Canvas, x: f64, y: f64, size: f64, ink: Ink) {
    c.rect(x, y - size * 0.46, 2.5, size * 0.92, 1.2, ink);
}
