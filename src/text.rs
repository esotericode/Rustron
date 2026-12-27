//! Text as curves. A letter is described to the graphics chip once, at a light
//! and a bold weight. The shader draws it at any size, position and weight, so
//! moving text is as sharp as text at rest and nothing has to be prepared.
use rustybuzz::{
    Face, Feature, UnicodeBuffer,
    ttf_parser::{GlyphId, OutlineBuilder, Tag},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    rc::Rc,
};

/// The weights at both ends of the scale. A text asks for something between.
const WEIGHTS: [f32; 2] = [420., 720.];
/// Closer than the font's own spacing, in parts of the text size.
const TRACKING: f32 = -0.014;
type Point = [f32; 2];

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    /// Where its data starts in the band buffer. None for a space.
    pub data: Option<u32>,
    /// Left, bottom, right and top around both weights. The unit is the text size.
    pub bounds: [f32; 4],
    /// Horizontal position at both weights.
    pub x: [f32; 2],
    pub y: f32,
}
/// One letter for a cell of the terminal, at size 1.
#[derive(Clone, Copy, Debug)]
pub struct Letter {
    pub data: u32,
    pub bounds: [f32; 4],
    pub width: f32,
    /// It comes from the font of the terminal, so it fits a cell.
    pub own: bool,
}
/// The space a letter of the terminal takes at size 1: its width, and how far
/// the font reaches above and below the line.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub width: f32,
    pub above: f32,
    pub below: f32,
}
/// A shaped line of text at size 1.
pub struct Run {
    pub glyphs: Vec<Glyph>,
    pub width: [f32; 2],
}
impl Run {
    pub fn wide(&self, bold: f32) -> f64 {
        (self.width[0] + (self.width[1] - self.width[0]) * bold) as f64
    }
}
struct Font {
    /// The same font at both weights.
    faces: [Face<'static>; 2],
    known: HashMap<u16, (Option<u32>, [f32; 4])>,
}
/// What the shader reads. Both lists only grow.
#[derive(Default)]
pub struct Outlines {
    pub curves: Vec<[f32; 12]>,
    pub bands: Vec<u32>,
}
pub struct Fonts {
    fonts: Vec<Font>,
    runs: [HashMap<String, Rc<Run>>; 2],
    cuts: HashMap<(String, u32), Rc<str>>,
    /// The font of the terminal: regular, bold, italic and both. Read when needed.
    cells: Vec<Font>,
    letters: HashMap<(char, u8), Option<Letter>>,
    /// Every font of the system, opened when a letter is missing from the first.
    others: Option<fontdb::Database>,
    missing: HashSet<char>,
    pub outlines: Outlines,
}
fn open(data: &'static [u8], index: u32) -> Option<Font> {
    let mut faces = [Face::from_slice(data, index)?, Face::from_slice(data, index)?];
    for (face, weight) in faces.iter_mut().zip(WEIGHTS) {
        face.set_variation(Tag::from_bytes(b"wght"), weight);
    }
    Some(Font {
        faces,
        known: HashMap::new(),
    })
}
impl Fonts {
    pub fn new() -> anyhow::Result<Self> {
        const FIRST: [&str; 4] = [
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/inter/InterVariable.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ];
        let mut fonts = Self {
            fonts: vec![],
            runs: Default::default(),
            cuts: HashMap::new(),
            cells: vec![],
            letters: HashMap::new(),
            others: None,
            missing: HashSet::new(),
            outlines: Outlines::default(),
        };
        let first = FIRST.iter().filter(|p| Path::new(p).is_file()).find_map(|p| {
            // Fonts stay open until the program ends.
            open(Box::leak(std::fs::read(p).ok()?.into_boxed_slice()), 0)
        });
        match first {
            Some(font) => fonts.fonts.push(font),
            None => anyhow::ensure!(fonts.borrow_font('A'), "No usable font. Install adwaita-fonts."),
        }
        Ok(fonts)
    }
    /// Find any font with this letter, such as one for Japanese titles.
    fn borrow_font(&mut self, c: char) -> bool {
        let db = self.others.get_or_insert_with(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            db
        });
        let mut best: Option<(u32, fontdb::ID)> = None;
        for info in db.faces() {
            let name = info.families.first().map_or("", |f| &f.0);
            let odd = info.weight.0.abs_diff(500) as u32
                + if info.style == fontdb::Style::Normal { 0 } else { 2000 }
                + if name.contains("Sans") { 0 } else { 900 }
                + if name.contains("Mono") { 700 } else { 0 };
            if best.is_some_and(|(least, _)| least <= odd) {
                continue;
            }
            let has = db.with_face_data(info.id, |data, index| {
                rustybuzz::ttf_parser::Face::parse(data, index).is_ok_and(|f| {
                    f.glyph_index(c).is_some() && (f.tables().glyf.is_some() || f.tables().cff.is_some())
                })
            });
            if has == Some(true) {
                best = Some((odd, info.id));
            }
        }
        let font = best.and_then(|(_, id)| {
            db.with_face_data(id, |data, index| {
                open(Box::leak(data.to_vec().into_boxed_slice()), index)
            })?
        });
        let found = font.is_some();
        self.fonts.extend(font);
        found
    }
    fn font_for(&mut self, c: char) -> usize {
        let has = |f: &Font| f.faces[0].glyph_index(c).is_some();
        if let Some(i) = self.fonts.iter().position(has) {
            return i;
        }
        if !c.is_control() && self.missing.insert(c) && self.borrow_font(c) {
            return self.fonts.len() - 1;
        }
        0
    }
    /// The measures of a cell. The first call reads the font.
    pub fn cell(&mut self) -> Cell {
        const STYLES: [&str; 4] = ["Regular", "Bold", "Italic", "BoldItalic"];
        if self.cells.is_empty() {
            let read =
                |style: &&str| std::fs::read(format!("/usr/share/fonts/Adwaita/AdwaitaMono-{style}.ttf")).ok();
            let files: Option<Vec<_>> = STYLES.iter().map(read).collect();
            let fonts = files.into_iter().flatten();
            self.cells = fonts.filter_map(|f| open(Box::leak(f.into_boxed_slice()), 0)).collect();
        }
        let Some(font) = self.cells.first() else {
            // Letters of the menu font, each in the middle of its cell.
            return Cell {
                width: 0.6,
                above: 0.95,
                below: 0.25,
            };
        };
        let face = &font.faces[0];
        let em = face.units_per_em() as f32;
        let zero = face.glyph_index('0').and_then(|id| face.glyph_hor_advance(id));
        Cell {
            width: zero.map_or(0.6, |w| w as f32 / em),
            above: face.ascender() as f32 / em,
            below: -face.descender() as f32 / em,
        }
    }
    /// A letter for one cell. `style` is 1 for bold, 2 for italic and 3 for both.
    pub fn letter(&mut self, c: char, style: u8) -> Option<Letter> {
        if let Some(known) = self.letters.get(&(c, style)) {
            return *known;
        }
        let at = style as usize;
        let own = self.cells.get(at).is_some_and(|f| f.faces[0].glyph_index(c).is_some());
        let other = if own { 0 } else { self.font_for(c) };
        let font = if own {
            &mut self.cells[at]
        } else {
            &mut self.fonts[other]
        };
        let face = &font.faces[0];
        let em = face.units_per_em() as f32;
        let made = face.glyph_index(c).and_then(|id| {
            let width = face.glyph_hor_advance(id).unwrap_or(0) as f32 / em;
            let (data, bounds) = *font
                .known
                .entry(id.0)
                .or_insert_with(|| self.outlines.add(&font.faces, id, em));
            data.map(|data| Letter {
                data,
                bounds,
                width,
                own,
            })
        });
        self.letters.insert((c, style), made);
        made
    }
    /// Shape a line once and remember it. `even` gives all digits one width.
    pub fn run(&mut self, s: &str, even: bool) -> Rc<Run> {
        if let Some(run) = self.runs[even as usize].get(s) {
            return run.clone();
        }
        let mut run = Run {
            glyphs: Vec::with_capacity(s.len()),
            width: [0.; 2],
        };
        let mut parts: Vec<(usize, String)> = vec![];
        for c in s.chars() {
            let c = if c.is_control() { ' ' } else { c };
            let font = match parts.last() {
                Some(&(font, _)) if c == ' ' => font,
                _ => self.font_for(c),
            };
            match parts.last_mut() {
                Some((last, text)) if *last == font => text.push(c),
                _ => parts.push((font, c.into())),
            }
        }
        for (font, text) in parts {
            self.shape(font, &text, even, &mut run);
        }
        let run = Rc::new(run);
        let kept = &mut self.runs[even as usize];
        if kept.len() > 6000 {
            kept.clear();
        }
        kept.insert(s.to_owned(), run.clone());
        run
    }
    fn shape(&mut self, font: usize, text: &str, even: bool, run: &mut Run) {
        let font = &mut self.fonts[font];
        let features = [Feature::new(Tag::from_bytes(b"tnum"), 1, ..)];
        let features = if even { &features[..] } else { &[] };
        let shaped = font.faces.each_ref().map(|face| {
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(text);
            rustybuzz::shape(face, features, buffer)
        });
        let em = font.faces[0].units_per_em() as f32;
        // Both weights choose the same letters. If they ever do not, use one.
        let ids = |i: usize| shaped[i].glyph_infos().iter().map(|g| g.glyph_id);
        let bold = if ids(0).eq(ids(1)) { 1 } else { 0 };
        let places = [shaped[0].glyph_positions(), shaped[bold].glyph_positions()];
        for (i, id) in ids(0).enumerate() {
            let id = id as u16;
            let (data, bounds) = *font
                .known
                .entry(id)
                .or_insert_with(|| self.outlines.add(&font.faces, GlyphId(id), em));
            let at = |k: usize| run.width[k] + places[k][i].x_offset as f32 / em;
            run.glyphs.push(Glyph {
                data,
                bounds,
                x: [at(0), at(1)],
                y: places[0][i].y_offset as f32 / em,
            });
            for (width, place) in run.width.iter_mut().zip(places) {
                *width += place[i].x_advance as f32 / em + TRACKING;
            }
        }
    }
    /// The text itself if it fits in `width` times its size, or its beginning
    /// with "…". What tells two versions apart stays: "Long title… (Rev 2)".
    /// Always measured at the bold weight, so the cut never moves with focus.
    pub fn cut(&mut self, s: &str, width: f64) -> Rc<str> {
        let key = (s.to_owned(), (width.max(0.) * 32.) as u32);
        if let Some(known) = self.cuts.get(&key) {
            return known.clone();
        }
        let mut fits = |s: &str| self.run(s, false).wide(1.) <= width;
        let mut made: Rc<str> = s.into();
        if !fits(s) {
            let tail = s
                .rfind(" (")
                .filter(|&at| at > 0 && s.ends_with(')') && s.len() - at < 40)
                .map_or("", |at| &s[at..]);
            let ends: Vec<usize> = s[..s.len() - tail.len()].char_indices().map(|(at, _)| at).collect();
            let cut = |n: usize| format!("{}…{tail}", s[..ends[n]].trim_end());
            let (mut fit, mut over) = (0, ends.len());
            while over - fit > 1 {
                let half = (fit + over) / 2;
                if fits(&cut(half)) { fit = half } else { over = half }
            }
            made = cut(fit).into();
        }
        if self.cuts.len() > 6000 {
            self.cuts.clear();
        }
        self.cuts.insert(key, made.clone());
        made
    }
}

#[derive(Default)]
struct Pen {
    parts: Vec<[Point; 3]>,
    start: Point,
    at: Point,
    em: f32,
}
impl Pen {
    fn point(&self, x: f32, y: f32) -> Point {
        [x / self.em, y / self.em]
    }
    fn straight(&mut self, to: Point) {
        let middle = [(self.at[0] + to[0]) / 2., (self.at[1] + to[1]) / 2.];
        self.parts.push([self.at, middle, to]);
        self.at = to;
    }
}
impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.point(x, y);
        self.at = self.start;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.straight(self.point(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let to = self.point(x, y);
        self.parts.push([self.at, self.point(x1, y1), to]);
        self.at = to;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p = [self.at, self.point(x1, y1), self.point(x2, y2), self.point(x, y)];
        let on = |t: f32, k: usize| {
            let u = 1. - t;
            u * u * u * p[0][k] + 3. * u * u * t * p[1][k] + 3. * u * t * t * p[2][k] + t * t * t * p[3][k]
        };
        // Four simple curves are closer to one cubic than a pixel can show.
        for i in 0..4 {
            let (a, b) = (i as f32 / 4., (i + 1) as f32 / 4.);
            let mid = (a + b) / 2.;
            let ends = [[on(a, 0), on(a, 1)], [on(b, 0), on(b, 1)]];
            let control = [0, 1].map(|k| 2. * on(mid, k) - (ends[0][k] + ends[1][k]) / 2.);
            self.parts.push([self.at, control, ends[1]]);
            self.at = ends[1];
        }
    }
    fn close(&mut self) {
        self.straight(self.start);
    }
}
impl Outlines {
    fn add(&mut self, faces: &[Face; 2], id: GlyphId, em: f32) -> (Option<u32>, [f32; 4]) {
        let [mut light, bold] = faces.each_ref().map(|face| {
            let mut pen = Pen { em, ..Pen::default() };
            face.outline_glyph(id, &mut pen);
            pen.parts
        });
        if light.is_empty() {
            return (None, [0.; 4]);
        }
        let bold = if bold.len() == light.len() { bold } else { light.clone() };
        let still = |c: &[Point; 3]| c[0] == c[1] && c[1] == c[2];
        let mut both: Vec<[[Point; 3]; 2]> = light.drain(..).zip(bold).map(|(a, b)| [a, b]).collect();
        both.retain(|[a, b]| !(still(a) && still(b)));
        let reach = |c: &[[Point; 3]; 2], k: usize| {
            let all = c.iter().flatten().map(|p| p[k]);
            (all.clone().fold(f32::MAX, f32::min), all.fold(f32::MIN, f32::max))
        };
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for c in &both {
            for k in 0..2 {
                let (low, high) = reach(c, k);
                bounds[k] = bounds[k].min(low);
                bounds[k + 2] = bounds[k + 2].max(high);
            }
        }
        let first = self.curves.len() as u32;
        for [a, b] in &both {
            let mut flat = [0.; 12];
            for (to, from) in flat.iter_mut().zip(a.iter().chain(b).flatten()) {
                *to = *from;
            }
            self.curves.push(flat);
        }
        // A pixel only looks at the curves of its own band.
        let n = (both.len() / 4).clamp(1, 12);
        let base = self.bands.len();
        self.bands.push((n | n << 16) as u32);
        self.bands.resize(base + 1 + 4 * n, 0);
        for (axis, slots) in [(1, 0), (0, n)] {
            let (from, size) = (bounds[axis], (bounds[axis + 2] - bounds[axis]).max(1e-6) / n as f32);
            for band in 0..n {
                let (low, high) = (from + band as f32 * size - 1e-4, from + (band + 1) as f32 * size + 1e-4);
                let start = self.bands.len();
                for (i, c) in both.iter().enumerate() {
                    let (a, b) = reach(c, axis);
                    if a <= high && b >= low && a != b {
                        self.bands.push(first + i as u32);
                    }
                }
                let entry = base + 1 + (slots + band) * 2;
                self.bands[entry] = start as u32;
                self.bands[entry + 1] = (self.bands.len() - start) as u32;
            }
        }
        (Some(base as u32), bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bold_is_wider_and_letters_are_described_once() {
        let mut f = Fonts::new().unwrap();
        let run = f.run("Metroid", false);
        assert_eq!(run.glyphs.len(), 7);
        assert!(run.width[1] > run.width[0]);
        let size = f.outlines.curves.len();
        f.run("diorteM", false);
        assert_eq!(f.outlines.curves.len(), size);
    }
    #[test]
    fn digits_can_share_one_width() {
        let mut f = Fonts::new().unwrap();
        assert_eq!(f.run("111", true).width, f.run("888", true).width);
        assert_ne!(f.run("111", false).width, f.run("888", false).width);
    }
    #[test]
    fn letters_of_the_terminal_share_one_width() {
        let mut f = Fonts::new().unwrap();
        let cell = f.cell();
        for style in 0..4 {
            for c in "iW0{─█".chars() {
                let letter = f.letter(c, style).unwrap();
                assert!(letter.own && letter.width == cell.width, "{c} {letter:?} {cell:?}");
            }
        }
        assert!(f.letter(' ', 0).is_none());
        assert_ne!(f.letter('a', 0).unwrap().data, f.letter('a', 1).unwrap().data);
    }
    #[test]
    fn long_text_keeps_its_ending() {
        let mut f = Fonts::new().unwrap();
        let s = "The Legend of the Mystical Ninja and the Quest for a Longer Label (Rev 2)";
        let cut = f.cut(s, 20.);
        assert!(cut.ends_with("… (Rev 2)") && f.run(&cut, false).wide(1.) <= 20.);
        assert_eq!(&*f.cut("Tetris", 20.), "Tetris");
        // Even with no room at all there is something to draw.
        assert_eq!(&*f.cut("Tetris", 0.), "…");
    }
    #[test]
    fn bands_hold_every_curve_a_ray_can_meet() {
        let mut f = Fonts::new().unwrap();
        let g = f.run("&", false).glyphs[0];
        let (base, o) = (g.data.unwrap() as usize, &f.outlines);
        let n = (o.bands[base] & 0xffff) as usize;
        for band in 0..n {
            let y = g.bounds[1] + (g.bounds[3] - g.bounds[1]) * (band as f32 + 0.5) / n as f32;
            let (start, count) = (
                o.bands[base + 1 + band * 2] as usize,
                o.bands[base + 2 + band * 2] as usize,
            );
            let listed = &o.bands[start..start + count];
            for (i, c) in o.curves.iter().enumerate() {
                let ys = [c[1], c[3], c[5]];
                let crosses = ys.iter().any(|v| *v < y) && ys.iter().any(|v| *v > y);
                assert!(!crosses || listed.contains(&(i as u32)));
            }
        }
    }
}
