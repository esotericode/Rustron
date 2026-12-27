//! What the screens draw on: a list of shapes in a space of 1280 by 720.
use crate::{app::Target, text::Fonts};
use bytemuck::{Pod, Zeroable};
use std::rc::Rc;

pub const WIDE: f64 = 1280.;
pub const HIGH: f64 = 720.;

/// A color with its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink(pub [f32; 4]);
impl Ink {
    pub const fn hex(v: u32) -> Self {
        Self([
            (v >> 16 & 255) as f32 / 255.,
            (v >> 8 & 255) as f32 / 255.,
            (v & 255) as f32 / 255.,
            1.,
        ])
    }
    pub fn fade(mut self, by: f64) -> Self {
        self.0[3] *= by.clamp(0., 1.) as f32;
        self
    }
    pub fn mix(self, to: Self, t: f64) -> Self {
        let t = t.clamp(0., 1.) as f32;
        Self([0, 1, 2, 3].map(|i| self.0[i] + (to.0[i] - self.0[i]) * t))
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}
/// How a line of text looks.
#[derive(Clone, Copy)]
pub struct Type {
    pub size: f64,
    /// From 0 (regular) to 1 (bold), and anything between.
    pub bold: f64,
    pub align: Align,
    /// Longer text ends with "…".
    pub width: f64,
    /// Digits of one width, for numbers that count.
    pub even: bool,
}
impl Type {
    pub const fn new(size: f64, bold: f64) -> Self {
        Self {
            size,
            bold,
            align: Align::Left,
            width: 0.,
            even: false,
        }
    }
    pub const fn right(mut self) -> Self {
        self.align = Align::Right;
        self
    }
    pub const fn center(mut self) -> Self {
        self.align = Align::Center;
        self
    }
    pub const fn within(mut self, width: f64) -> Self {
        self.width = width;
        self
    }
    pub const fn even(mut self) -> Self {
        self.even = true;
        self
    }
}
/// One shape, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
pub struct Shape {
    pub rect: [f32; 4],
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    pub clip: [f32; 4],
    pub id: [u32; 4],
}
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    zoom: f64,
    alpha: f64,
    clip: [f32; 4],
    feather: f32,
}
struct Region {
    area: [f64; 4],
    target: Target,
}
/// The places that react to the mouse, in pixels.
#[derive(Default)]
pub struct HitMap(Vec<Region>);
impl HitMap {
    pub fn hit(&self, x: f64, y: f64) -> Option<Target> {
        let inside = |r: &&Region| x >= r.area[0] && x < r.area[2] && y >= r.area[1] && y < r.area[3];
        self.0.iter().rev().find(inside).map(|r| r.target)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    #[cfg(test)]
    pub fn middle(&self, target: Target) -> Option<(f64, f64)> {
        let r = self.0.iter().rev().find(|r| r.target == target)?;
        Some(((r.area[0] + r.area[2]) / 2., (r.area[1] + r.area[3]) / 2.))
    }
}
pub struct Canvas {
    pub fonts: Fonts,
    /// The menu, and what lies in front of it when it is blurred.
    pub layers: [Vec<Shape>; 2],
    front: usize,
    here: Place,
    saved: Vec<Place>,
    pub hits: HitMap,
    pub size: (f64, f64),
}
impl Canvas {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            fonts: Fonts::new()?,
            layers: Default::default(),
            front: 0,
            here: Place {
                x: 0.,
                y: 0.,
                zoom: 1.,
                alpha: 1.,
                clip: [0.; 4],
                feather: 0.,
            },
            saved: vec![],
            hits: HitMap::default(),
            size: (WIDE, HIGH),
        })
    }
    pub fn begin(&mut self, w: u32, h: u32) {
        self.size = (w as f64, h as f64);
        let zoom = (self.size.0 / WIDE).min(self.size.1 / HIGH);
        self.layers.iter_mut().for_each(Vec::clear);
        self.hits.clear();
        self.front = 0;
        self.saved.clear();
        self.here = Place {
            x: (self.size.0 - WIDE * zoom) / 2.,
            y: (self.size.1 - HIGH * zoom) / 2.,
            zoom,
            alpha: 1.,
            clip: [0., 0., w as f32, h as f32],
            feather: 0.,
        };
    }
    /// Draw in front of the blur from here on.
    pub fn bring_front(&mut self) {
        self.front = 1;
    }
    pub fn save(&mut self) {
        self.saved.push(self.here);
    }
    pub fn restore(&mut self) {
        self.here = self.saved.pop().expect("restore without save");
    }
    pub fn shift(&mut self, x: f64, y: f64) {
        self.here.x += x * self.here.zoom;
        self.here.y += y * self.here.zoom;
    }
    /// Zoom around a point.
    pub fn zoom(&mut self, x: f64, y: f64, by: f64) {
        self.shift(x, y);
        self.here.zoom *= by;
        self.shift(-x, -y);
    }
    pub fn fade(&mut self, by: f64) {
        self.here.alpha *= by.clamp(0., 1.);
    }
    fn px(&self, x: f64, y: f64) -> (f64, f64) {
        (self.here.x + x * self.here.zoom, self.here.y + y * self.here.zoom)
    }
    /// Only draw between these heights. `soft` fades both edges.
    pub fn window(&mut self, x: f64, y: f64, w: f64, h: f64, soft: f64) {
        let ((l, t), (r, b)) = (self.px(x, y), self.px(x + w, y + h));
        let c = &mut self.here.clip;
        *c = [
            c[0].max(l as f32),
            c[1].max(t as f32),
            c[2].min(r as f32),
            c[3].min(b as f32),
        ];
        self.here.feather = (soft * self.here.zoom) as f32;
    }
    pub fn target(&mut self, x: f64, y: f64, w: f64, h: f64, target: Target) {
        let ((l, t), (r, b)) = (self.px(x, y), self.px(x + w, y + h));
        self.hits.0.push(Region {
            area: [l, t, r, b],
            target,
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, kind: u32, area: [f64; 4], ink: Ink, ink2: Ink, a: [f64; 4], b: [f64; 4], data: u32) {
        let alpha = self.here.alpha as f32;
        let clip = self.here.clip;
        let seen = |i: Ink| [i.0[0], i.0[1], i.0[2], i.0[3] * alpha];
        // Nothing to see: too faint, or outside of its window.
        let far = 2. + if kind == 0 { a[2] } else { 0. };
        if (ink.0[3].max(ink2.0[3])) * alpha < 0.002
            || area[0] - far > clip[2] as f64
            || area[1] - far > clip[3] as f64
            || area[0] + area[2] + far < clip[0] as f64
            || area[1] + area[3] + far < clip[1] as f64
        {
            return;
        }
        self.layers[self.front].push(Shape {
            rect: area.map(|v| v as f32),
            a: a.map(|v| v as f32),
            b: b.map(|v| v as f32),
            color: seen(ink),
            color2: seen(ink2),
            clip,
            id: [kind, data, self.here.feather.to_bits(), 0],
        });
    }
    fn area(&self, x: f64, y: f64, w: f64, h: f64) -> [f64; 4] {
        let (l, t) = self.px(x, y);
        [l, t, w * self.here.zoom, h * self.here.zoom]
    }
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, ink: Ink) {
        self.shade(x, y, w, h, r, ink, ink);
    }
    /// A box that changes color from top to bottom.
    #[allow(clippy::too_many_arguments)]
    pub fn shade(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, top: Ink, bottom: Ink) {
        let a = [r * self.here.zoom, 0., 0., 0.];
        self.put(0, self.area(x, y, w, h), top, bottom, a, [0.; 4], 0);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, thick: f64, ink: Ink) {
        let z = self.here.zoom;
        self.put(
            0,
            self.area(x, y, w, h),
            ink,
            ink,
            [r * z, thick * z, 0., 0.],
            [0.; 4],
            0,
        );
    }
    #[allow(clippy::too_many_arguments)]
    pub fn shadow(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, soft: f64, ink: Ink) {
        let z = self.here.zoom;
        self.put(
            0,
            self.area(x, y, w, h),
            ink,
            ink,
            [r * z, 0., soft * z, 0.],
            [0.; 4],
            0,
        );
    }
    pub fn dot(&mut self, x: f64, y: f64, r: f64, ink: Ink) {
        self.rect(x - r, y - r, r * 2., r * 2., r, ink);
    }
    pub fn ring(&mut self, x: f64, y: f64, r: f64, thick: f64, ink: Ink) {
        let r = r + thick / 2.;
        self.frame(x - r, y - r, r * 2., r * 2., r, thick, ink);
    }
    pub fn glow(&mut self, x: f64, y: f64, rx: f64, ry: f64, ink: Ink) {
        self.put(
            4,
            self.area(x - rx, y - ry, rx * 2., ry * 2.),
            ink,
            ink,
            [0.; 4],
            [0.; 4],
            0,
        );
    }
    /// The whole screen, also outside of 16:9.
    pub fn cover(&mut self, ink: Ink) {
        let area = [0., 0., self.size.0, self.size.1];
        self.put(0, area, ink, ink, [0.; 4], [0.; 4], 0);
    }
    pub fn line(&mut self, points: &[(f64, f64)], thick: f64, ink: Ink) {
        let half = thick * self.here.zoom / 2.;
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (self.px(pair[0].0, pair[0].1), self.px(pair[1].0, pair[1].1));
            let area = [
                ax.min(bx) - half,
                ay.min(by) - half,
                (ax - bx).abs() + half * 2.,
                (ay - by).abs() + half * 2.,
            ];
            self.put(2, area, ink, ink, [ax, ay, bx, by], [half, 0., 0., 0.], 0);
        }
    }
    /// Part of a circle. Angles go clockwise from the right, in turns.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&mut self, x: f64, y: f64, r: f64, from: f64, to: f64, thick: f64, ink: Ink) {
        let z = self.here.zoom;
        let (half, (cx, cy)) = (thick * z / 2., self.px(x, y));
        let turn = std::f64::consts::TAU;
        let (middle, open) = ((from + to) / 2. * turn, (to - from) / 2. * turn);
        let reach = r * z + half;
        let area = [cx - reach, cy - reach, reach * 2., reach * 2.];
        let b = [middle.cos(), middle.sin(), open.sin(), open.cos()];
        self.put(3, area, ink, ink, [cx, cy, r * z, half], b, 0);
    }
    pub fn measure(&mut self, s: &str, t: Type) -> f64 {
        let s = self.cut(s, t);
        self.fonts.run(&s, t.even).wide(t.bold as f32) * t.size
    }
    fn cut(&mut self, s: &str, t: Type) -> Rc<str> {
        if t.width > 0. {
            self.fonts.cut(s, t.width / t.size)
        } else {
            s.into()
        }
    }
    /// Draw a line of text centered on the height `y`. Returns its width.
    pub fn text(&mut self, s: &str, x: f64, y: f64, t: Type, ink: Ink) -> f64 {
        let s = self.cut(s, t);
        let run = self.fonts.run(&s, t.even);
        let bold = t.bold as f32;
        let wide = run.wide(bold) * t.size;
        let left = match t.align {
            Align::Left => x,
            Align::Center => x - wide / 2.,
            Align::Right => x - wide,
        };
        // Capital letters are 0.73 high. Center on those.
        let base = y + t.size * 0.364;
        for g in &run.glyphs {
            let Some(data) = g.data else { continue };
            let at = left + (g.x[0] + (g.x[1] - g.x[0]) * bold) as f64 * t.size;
            let e = g.bounds.map(|v| v as f64);
            let area = self.area(
                at + e[0] * t.size,
                base - (e[3] + g.y as f64) * t.size,
                (e[2] - e[0]).max(1e-3) * t.size,
                (e[3] - e[1]).max(1e-3) * t.size,
            );
            let b = [t.bold, t.size * self.here.zoom, 0., 0.];
            self.put(1, area, ink, ink, e, b, data);
        }
        wide
    }
    /// A box with its edges on whole pixels, so that neighbors meet without a gap.
    pub fn tile(&mut self, x: f64, y: f64, w: f64, h: f64, ink: Ink) {
        let ((l, t), (r, b)) = (self.px(x, y), self.px(x + w, y + h));
        let [l, t, r, b] = [l, t, r, b].map(f64::round);
        self.put(0, [l, t, r - l, b - t], ink, ink, [0.; 4], [0.; 4], 0);
    }
    /// One letter in a cell of the terminal. `style` as for `Fonts::letter`.
    pub fn letter(&mut self, c: char, style: u8, [x, y, w, h]: [f64; 4], ink: Ink) {
        let cell = self.fonts.cell();
        let Some(letter) = self.fonts.letter(c, style) else {
            return;
        };
        let [left, low, right, high] = letter.bounds.map(|v| v as f64);
        let (above, below) = (cell.above as f64, cell.below as f64);
        let mut size = w / if letter.own { cell.width } else { letter.width } as f64;
        let (mut from, mut base, mut tall) = (x, y + h * above / (above + below), h / (above + below));
        if !letter.own {
            // From another font: as large as the rest if there is room.
            size = size.min(tall);
            from = x + (w - letter.width as f64 * size) / 2.;
            tall = size;
        } else if !('\u{2500}'..='\u{259f}').contains(&c) {
            // Lines and blocks fill the whole cell. Letters keep their shape.
            base = y + (h + (above - below) * size) / 2.;
            tall = size;
        }
        let area = self.area(
            from + left * size,
            base - high * tall,
            (right - left).max(1e-3) * size,
            (high - low).max(1e-3) * tall,
        );
        let b = [0., size * self.here.zoom, 0., 0.];
        self.put(1, area, ink, ink, [left, low, right, high], b, letter.data);
    }
    /// Draw text over several lines from the height `y`. Returns the height used.
    pub fn paragraph(&mut self, s: &str, x: f64, y: f64, t: Type, ink: Ink, most: usize) -> f64 {
        let step = t.size * 1.42;
        let lines = self.wrap(s, t, most);
        for (i, line) in lines.iter().enumerate() {
            self.text(line, x, y + step * (i as f64 + 0.5), t, ink);
        }
        step * lines.len() as f64
    }
    pub fn wrap(&mut self, s: &str, t: Type, most: usize) -> Vec<String> {
        let free = Type { width: 0., ..t };
        let mut lines = vec![String::new()];
        for word in s.split_whitespace() {
            let line = lines.last().unwrap();
            let longer = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if line.is_empty() || self.measure(&longer, free) <= t.width || lines.len() == most {
                *lines.last_mut().unwrap() = longer;
            } else {
                lines.push(word.into());
            }
        }
        lines
    }
}
