//! The games: systems at the top, titles in the middle, facts at the bottom.
use super::*;
use crate::library::Shelf;

/// Size of the selected title. Its neighbors get smaller step by step.
const SIZES: [f64; 6] = [66., 38., 31., 27., 23., 20.];
const INKS: [Ink; 6] = [
    TEXT,
    Ink::hex(0xbcc1cb),
    Ink::hex(0x939aa8),
    Ink::hex(0x7b8291),
    BACK,
    BACK,
];
const BOLD: [f64; 2] = [0.82, 0.22];
const MIDDLE: f64 = 358.;
const WIDEST: f64 = 1080.;
/// A long title shrinks this much before it is cut.
const LEAST: f64 = 0.67;

fn between(list: &[f64], k: f64) -> f64 {
    let i = (k as usize).min(list.len() - 2);
    list[i] + (list[i + 1] - list[i]) * (k - i as f64).min(1.)
}
pub fn draw(a: &App, c: &mut Canvas) {
    let m = &a.moves;
    let (open, start) = (m.slide.at.clamp(0., 1.), m.start.at.clamp(0., 1.));
    c.save();
    c.fade((1. - start) * (1. - 0.45 * open));
    // Make room for Settings: the whole menu steps back to the left.
    c.shift(-295. * open, 0.);
    c.zoom(640., 360., (1. - 0.37 * open) * (1. - 0.03 * start));
    let shown = 1. - m.launch.at.clamp(0., 1.);
    glow(a, c);
    if a.loaded {
        let n = a.shelves.len() as isize;
        for off in -3..=3 {
            let d = off as f64 + m.side.at;
            if d.abs() < 0.5 && (n > 1 || off == 0) {
                let index = (a.system as isize + off).rem_euclid(n) as usize;
                shelf(a, c, index, d);
            }
        }
        systems(a, c, shown);
        footer(a, c, shown, open);
        letter(a, c, shown);
    }
    if !a.clock.is_empty() && !a.state.hide_clock {
        c.text(
            &a.clock,
            1280. - EDGE,
            HEAD,
            LABEL.right().even(),
            MUTED.fade(shown * (1. - open)),
        );
    }
    if a.launching && !a.pads.is_empty() {
        let text = format!("Hold {} to come back here", a.exit_combo());
        c.text(&text, 640., FOOT, LABEL.center(), MUTED.fade(m.launch.at));
    }
    if let Some((text, _)) = &a.toast {
        let t = m.tip.at.clamp(0., 1.);
        let wide = c.measure(text, LABEL) + 48.;
        let y = 592. + 14. * (1. - t);
        c.rect(640. - wide / 2., y - 22., wide, 44., 22., FOCUS.fade(t * shown));
        c.text(text, 640., y, LABEL.center(), TEXT.fade(t * shown));
    }
    c.restore();
}
/// Light in the accent color behind the selected title.
fn glow(a: &App, c: &mut Canvas) {
    if a.state.hide_glow {
        return;
    }
    let launch = a.moves.launch.at.clamp(0., 1.);
    let ink = accent(a).fade(0.085 + 0.13 * launch);
    let grow = 1. + 0.35 * launch;
    c.glow(640., MIDDLE, 620. * grow, 270. * grow, ink);
}
/// All systems in a row, with the one in use in the middle.
fn systems(a: &App, c: &mut Canvas, shown: f64) {
    const GAP: f64 = 46.;
    let n = a.shelves.len() as isize;
    if n == 1 {
        c.text("Library", 640., HEAD, Type::new(26., 0.7).center(), TEXT.fade(shown));
        return;
    }
    let t = |k: f64| Type::new(26., 0.7 - 0.45 * k.min(1.)).center();
    let name = |off: isize| &a.shelves[(a.system as isize + off).rem_euclid(n) as usize].name;
    let middle = -a.moves.side.at;
    // Where each name would be with the one in use at 0.
    const REACH: isize = 5;
    let wide: Vec<f64> = (-REACH..=REACH).map(|off| c.measure(name(off), t(1.))).collect();
    let mut at = vec![0.; wide.len()];
    for i in 1..at.len() {
        at[i] = at[i - 1] + (wide[i - 1] + wide[i]) / 2. + GAP;
    }
    let view = {
        let k = (middle + REACH as f64).clamp(0., at.len() as f64 - 1.001);
        between(&at, k)
    };
    for off in -REACH..=REACH {
        let i = (off + REACH) as usize;
        let k = (off as f64 - middle).abs();
        let x = 640. + at[i] - view;
        // Fade out towards the sides, well before the clock.
        let side = (1. - ((x - 640.).abs() + wide[i] / 2. - 300.) / 140.).clamp(0., 1.);
        let ink = MUTED.mix(TEXT, 1. - k).fade(shown * side * (1. - 0.25 * k.min(2.)));
        c.text(name(off), x, HEAD, t(k), ink);
        if side > 0.3 && off != 0 {
            c.target(
                x - wide[i] / 2. - 14.,
                HEAD - 28.,
                wide[i] + 28.,
                56.,
                Target::System(off),
            );
        }
    }
}
/// The titles of one system. `d` is how many systems away from the middle it is.
fn shelf(a: &App, c: &mut Canvas, index: usize, d: f64) {
    let s = &a.shelves[index];
    let count = s.titles.len();
    // One system is gone before the next one comes in. They never overlap.
    let near = (1. - d.abs() * 2.).clamp(0., 1.);
    let launch = a.moves.launch.at.clamp(0., 1.);
    c.save();
    c.shift(d * 250., 0.);
    c.fade(near);
    if count == 0 {
        nothing(a, c, 1. - launch);
        c.restore();
        return;
    }
    let radius = a.radius();
    let step = if radius == 2 { 80. } else { 61. };
    let looped = a.looped(count);
    let travel = s.travel.at;
    let middle = (-travel).round() as isize;
    for off in middle - radius - 1..=middle + radius + 1 {
        let i = s.pos as isize + off;
        if !looped && !(0..count as isize).contains(&i) {
            continue;
        }
        let pos = i.rem_euclid(count as isize) as usize;
        let game = &s.titles[pos];
        let dist = off as f64 + travel;
        let k = dist.abs();
        if k >= radius as f64 + 1. {
            continue;
        }
        let edge = 1. - (k - radius as f64).clamp(0., 1.);
        // At a launch the chosen title stays while the rest of the menu fades.
        let stays = 1. - launch * k.min(1.);
        let i = (k as usize).min(4);
        let ink = INKS[i].mix(INKS[i + 1], k - i as f64).fade(edge * stays);
        let bold = between(&BOLD, k.min(1.));
        let name = c.fonts.cut(&game.name, WIDEST / LEAST / SIZES[0]);
        let mut size = between(&SIZES, k);
        // Measured at the bold weight, so that the size does not depend on it.
        let full = c.measure(&name, Type::new(size, 1.));
        size *= (WIDEST / full.max(1.)).min(1.) * (1. + 0.08 * launch * (1. - k).max(0.));
        let y = MIDDLE + dist * step + 23. * dist.clamp(-1., 1.);
        let wide = c.text(&name, 640., y, Type::new(size, bold).center(), ink);
        if s.id != crate::library::FAVORITES && a.state.favorites.contains(&game.path) {
            let pop = 1. + 0.9 * a.moves.star.at.clamp(0., 1.) * (1. - k).max(0.);
            let ink = accent(a).fade(edge * stays * (1. - 0.18 * k).max(0.) * (1. - launch));
            icons::star(c, 640. + wide / 2. + size * 0.52, y, size * 0.5 * pop, ink);
        }
        if index == a.system && edge > 0.3 {
            let wide = (wide + 130.).max(330.);
            c.target(640. - wide / 2., y - step / 2., wide, step, Target::Title(pos));
        }
    }
    c.restore();
}
fn nothing(a: &App, c: &mut Canvas, shown: f64) {
    let first = a.shelves.len() == 1;
    let title = if first { "Add your games" } else { "No favorites yet" };
    c.text(title, 640., 320., Type::new(48., 0.8).center(), TEXT.fade(shown));
    if !first {
        c.text(
            "Mark a game as favorite and it appears here.",
            640.,
            384.,
            BODY.center(),
            SOFT.fade(shown),
        );
        return;
    }
    let info = format!("Put ROMs in system folders under {}", a.root.display());
    c.text(&info, 640., 384., BODY.center().within(1060.), SOFT.fade(shown));
    let folders: Vec<_> = a.profiles.systems.iter().map(|s| s.folder.to_string_lossy()).collect();
    let folders = folders.join("  ·  ");
    c.text(&folders, 640., 436., SMALL.center().within(1060.), MUTED.fade(shown));
}
fn footer(a: &App, c: &mut Canvas, shown: f64, open: f64) {
    let s: &Shelf = a.shelf();
    let count = s.titles.len();
    c.save();
    c.fade(shown * (1. - open));
    let mut list = vec![];
    if count > 0 {
        list.push(("Play", Key::Accept));
        list.push((if a.is_favorite() { "Unfavorite" } else { "Favorite" }, Key::Fav));
        list.push(("Search", Key::View));
    } else if a.shelves.len() == 1 {
        list.push(("Rescan", Key::Refresh));
    }
    list.push(("Settings", Key::Menu));
    let free = hints(a, c, 1280. - EDGE, &list);
    c.restore();
    if count == 0 {
        return;
    }
    c.save();
    c.fade(shown * (1. - open));
    let mut x = EDGE;
    if !a.state.hide_position {
        let number = LABEL.even();
        let digits = count.to_string().len().max(2);
        let place = s.pos as f64 - s.travel.at;
        // A list that loops passes its end on the way to its start.
        let place = if a.looped(count) {
            place.round().rem_euclid(count as f64) + 1.
        } else {
            place.round().clamp(0., count as f64 - 1.) + 1.
        };
        x += c.text(&format!("{place:0digits$}"), x, FOOT, number, TEXT) + 14.;
        c.rect(x, FOOT - 1.5, 84., 3., 1.5, LINE);
        let filled = (s.pos as f64 - s.travel.at + 1.).clamp(1., count as f64) / count as f64;
        c.rect(x, FOOT - 1.5, (84. * filled).max(3.), 3., 1.5, accent(a));
        x += 98.;
        x += c.text(&format!("{count:0digits$}"), x, FOOT, number, MUTED) + 26.;
    }
    // System, region and play time, kept out of the title itself.
    if let Some(game) = a.current() {
        let mut facts = vec![];
        if s.is_mixed() {
            facts.push(a.profiles.systems[game.system].name.clone());
        }
        let played = a.state.stats.get(&game.path).map(|s| s.text()).unwrap_or_default();
        facts.extend([game.tags.clone(), played].into_iter().filter(|t| !t.is_empty()));
        let room = free - x;
        if room > 60. {
            c.text(&facts.join("  ·  "), x, FOOT, SMALL.within(room), MUTED);
        }
    }
    c.restore();
}
/// The first letter, large, while the list moves quickly.
fn letter(a: &App, c: &mut Canvas, shown: f64) {
    let t = a.moves.letter.at.clamp(0., 1.) * shown;
    let s = a.shelf();
    if t > 0. && !s.titles.is_empty() && !s.is_mixed() {
        let letter = s.letter(s.pos).to_string();
        let x = 1166. + 24. * (1. - t);
        c.rect(x - 46., MIDDLE - 46., 92., 92., 24., FOCUS.fade(0.8 * t));
        c.text(&letter, x, MIDDLE, Type::new(54., 0.9).center(), accent(a).fade(t));
    }
}
