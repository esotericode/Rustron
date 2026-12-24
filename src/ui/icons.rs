//! Line icons for Settings, about 26 wide.
use crate::{
    app::Row,
    canvas::{Canvas, Ink},
};

pub fn draw(c: &mut Canvas, id: Row, x: f64, y: f64, ink: Ink) {
    const THICK: f64 = 2.2;
    c.save();
    c.shift(x, y);
    match id {
        Row::Wifi => {
            for r in [6.5, 12.5, 18.5] {
                c.arc(0., 9.5, r, 0.63, 0.87, THICK, ink);
            }
            c.dot(0., 9.5, 1.9, ink);
        }
        Row::Bluetooth => c.line(
            &[(-6.5, -6.), (6.5, 6.), (0., 12.), (0., -12.), (6.5, -6.), (-6.5, 6.)],
            THICK,
            ink,
        ),
        Row::Pads => {
            c.frame(-14., -8.5, 28., 17., 8.5, THICK, ink);
            c.line(&[(-9., 0.), (-3., 0.)], THICK, ink);
            c.line(&[(-6., -3.), (-6., 3.)], THICK, ink);
            c.dot(4.5, 2., 1.7, ink);
            c.dot(8., -2., 1.7, ink);
        }
        Row::Display => {
            c.frame(-13., -11., 26., 18., 3.5, THICK, ink);
            c.line(&[(-5.5, 11.5), (5.5, 11.5)], THICK, ink);
        }
        Row::Looks => {
            for q in [-1., 1.] {
                c.line(&[(-12., 6. * q), (q * 5. - 4.5, 6. * q)], THICK, ink);
                c.line(&[(q * 5. + 4.5, 6. * q), (12., 6. * q)], THICK, ink);
                c.ring(q * 5., q * 6., 3.6, THICK, ink);
            }
        }
        Row::Emulators => {
            c.frame(-12., -12., 24., 24., 4., THICK, ink);
            c.line(&[(-3.5, -5.5), (5., 0.), (-3.5, 5.5), (-3.5, -5.5)], THICK, ink);
        }
        Row::Terminal => {
            c.line(&[(-11., -7.5), (-3.5, 0.), (-11., 7.5)], THICK, ink);
            c.line(&[(1., 8.), (12., 8.)], THICK, ink);
        }
        Row::Desktop => {
            c.frame(-12.5, -10.5, 25., 21., 3.5, THICK, ink);
            c.line(&[(-12., -4.), (12., -4.)], THICK, ink);
        }
        Row::About => {
            c.ring(0., 0., 11.5, THICK, ink);
            c.line(&[(0., -0.5), (0., 5.5)], THICK, ink);
            c.dot(0., -5.2, 1.6, ink);
        }
        _ => {
            c.arc(0., 1., 10.5, -0.14, 0.64, THICK, ink);
            c.line(&[(0., -11.5), (0., 0.)], THICK, ink);
        }
    }
    c.restore();
}
/// A star with five points, for favorites.
pub fn star(c: &mut Canvas, x: f64, y: f64, size: f64, ink: Ink) {
    c.text("★", x, y, crate::canvas::Type::new(size, 0.5).center(), ink);
}
