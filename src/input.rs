//! Gamepads, keyboard and mouse become the same few keys.
use crate::{
    app::{App, Key, Pad},
    canvas::HitMap,
    library::Labels,
    terminal::{Mods, Stroke},
};
use sdl3::{
    GamepadSubsystem,
    event::Event,
    gamepad::{Axis, Button, ButtonLabel, Gamepad},
    joystick::PowerLevel,
    keyboard::{Keycode, Mod},
    mouse::{MouseButton, MouseWheelDirection},
};
use std::time::{Duration, Instant};

/// A stick counts as pushed from here on, out of 32767.
const PUSHED: i32 = 17_000;
/// How long a direction is held before it moves on by itself.
const FIRST: Duration = Duration::from_millis(290);

pub struct Input {
    api: GamepadSubsystem,
    pub pads: Vec<Gamepad>,
    pub keys: Vec<Key>,
    /// A key of the keyboard that is held down.
    typed: Option<(Keycode, Key)>,
    /// What is held on any device, when it repeats next, and how often it did.
    holding: Option<(Key, Instant, u32)>,
    /// Ignore everything until all buttons are released, and until this time.
    release: bool,
    guard: Instant,
    /// Look for new and removed gamepads.
    pub changed: bool,
    seen: Instant,
    wheel: f32,
    /// Alt is down. What it makes of a letter is a command, not text.
    alt: bool,
    pub cursor: bool,
}
/// What a button does. Nintendo pads swap the positions of A and B, and of X
/// and Y. Going by the printed letter keeps A for playing and B for going back.
fn map_button(b: Button, style: Labels) -> Option<Key> {
    use Button::*;
    let b = match b {
        _ if style != Labels::Nintendo => b,
        South => East,
        East => South,
        North => West,
        West => North,
        _ => b,
    };
    Some(match b {
        South => Key::Accept,
        East => Key::Back,
        Start => Key::Menu,
        North => Key::Fav,
        West => Key::Refresh,
        DPadUp => Key::Up,
        DPadDown => Key::Down,
        DPadLeft => Key::Left,
        DPadRight => Key::Right,
        LeftShoulder => Key::PrevLetter,
        RightShoulder => Key::NextLetter,
        RightStick => Key::Surprise,
        Back => Key::View,
        _ => return None,
    })
}
fn map_key(k: Keycode, typing: bool) -> Option<Key> {
    use Keycode::*;
    Some(match k {
        Up => Key::Up,
        Down => Key::Down,
        Left => Key::Left,
        Right => Key::Right,
        Escape => Key::Back,
        Return | KpEnter if typing => Key::Submit,
        Return | KpEnter => Key::Accept,
        Backspace => Key::Delete,
        F2 => Key::View,
        Tab if typing => Key::Fav,
        _ if typing => return None,
        PageUp => Key::PrevLetter,
        PageDown => Key::NextLetter,
        M => Key::Menu,
        Y => Key::Fav,
        R => Key::Refresh,
        S => Key::Surprise,
        F | Slash => Key::View,
        _ => return None,
    })
}
/// A key of a real keyboard for the terminal. None if it writes text, which
/// comes separately and in the layout of the keyboard.
fn map_stroke(k: Keycode, held: Mod) -> Option<(Stroke, Mods)> {
    use Keycode as K;
    let mods = Mods {
        shift: held.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
        ctrl: held.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
        alt: held.contains(Mod::LALTMOD),
    };
    let stroke = match k {
        K::Return | K::KpEnter => Stroke::Enter,
        K::Tab => Stroke::Tab,
        K::Escape => Stroke::Escape,
        K::Backspace => Stroke::Erase,
        K::Up => Stroke::Up,
        K::Down => Stroke::Down,
        K::Right => Stroke::Right,
        K::Left => Stroke::Left,
        K::Home => Stroke::Home,
        K::End => Stroke::End,
        K::Insert => Stroke::Insert,
        K::Delete => Stroke::Delete,
        K::PageUp => Stroke::PageUp,
        K::PageDown => Stroke::PageDown,
        _ => match k as u32 {
            f if (K::F1 as u32..=K::F12 as u32).contains(&f) => Stroke::F((f - K::F1 as u32 + 1) as u8),
            c if (mods.ctrl || mods.alt) && (0x20..0x7f).contains(&c) => Stroke::Text(c as u8 as char),
            _ => return None,
        },
    };
    Some((stroke, mods))
}
/// The labels printed on this pad, from the letter on its lower button.
fn style_of(pad: &Gamepad) -> Labels {
    match pad.button_label_for_gamepad_type(Button::South) {
        ButtonLabel::Cross => Labels::PlayStation,
        ButtonLabel::B => Labels::Nintendo,
        _ => Labels::Xbox,
    }
}
fn describe(pad: &Gamepad) -> Option<Pad> {
    let power = pad.power_info();
    let battery = match power.state {
        PowerLevel::OnBattery => Some(false),
        PowerLevel::Charging | PowerLevel::Charged => Some(true),
        _ => None,
    };
    Some(Pad {
        name: pad.name()?,
        battery: battery.filter(|_| power.percentage >= 0).map(|c| (power.percentage, c)),
    })
}
/// What else goes on by itself in the terminal: deleting, looking at older
/// lines with the triggers, and moving the cursor with the right stick.
fn held_in_terminal(pad: &Gamepad, style: Labels) -> Option<(Key, f64)> {
    let delete = if style == Labels::Nintendo {
        Button::North
    } else {
        Button::West
    };
    if pad.button(delete) {
        return Some((Key::Delete, 1.));
    }
    for (trigger, key) in [
        (Axis::TriggerLeft, Key::ScrollUp),
        (Axis::TriggerRight, Key::ScrollDown),
    ] {
        if pad.axis(trigger) as i32 > PUSHED {
            return Some((key, 1.));
        }
    }
    let (key, push) = stick(pad.axis(Axis::RightX) as i32, pad.axis(Axis::RightY) as i32)?;
    let key = match key {
        Key::Up => Key::CursorUp,
        Key::Down => Key::CursorDown,
        Key::Left => Key::CursorLeft,
        _ => Key::CursorRight,
    };
    Some((key, push))
}
/// The direction or shoulder button that is held, and how far a stick is pushed.
fn held(pad: &Gamepad) -> Option<(Key, f64)> {
    use Button::*;
    let button = [DPadUp, DPadDown, DPadLeft, DPadRight, LeftShoulder, RightShoulder]
        .into_iter()
        .find(|&b| pad.button(b));
    if let Some(button) = button {
        return map_button(button, Labels::Xbox).map(|k| (k, 1.));
    }
    stick(pad.axis(Axis::LeftX) as i32, pad.axis(Axis::LeftY) as i32)
}
fn stick(x: i32, y: i32) -> Option<(Key, f64)> {
    let far = x.abs().max(y.abs());
    if far < PUSHED {
        return None;
    }
    let key = match (x.abs() > y.abs(), x > 0, y > 0) {
        (true, true, _) => Key::Right,
        (true, false, _) => Key::Left,
        (false, _, true) => Key::Down,
        (false, _, false) => Key::Up,
    };
    // A light push scrolls slowly, a full one at full speed.
    let push = ((far - PUSHED) as f64 / (31_000 - PUSHED) as f64).min(1.);
    Some((key, 0.3 + 0.7 * push))
}
/// The same on every pad and in every emulator: both bumpers, Select and Start.
fn wants_exit(p: &Gamepad) -> bool {
    use Button::*;
    [LeftShoulder, RightShoulder, Back, Start].iter().all(|&b| p.button(b))
}
fn released(p: &Gamepad) -> bool {
    use Button::*;
    let all = [Start, South, East, North, West, Guide, Back, RightStick];
    held(p).is_none() && all.iter().all(|&b| !p.button(b))
}
/// Someone is there. A resting pad reports small stick movements all the time.
fn is_input(ev: &Event) -> bool {
    match ev {
        Event::MouseMotion { xrel, yrel, .. } => *xrel != 0. || *yrel != 0.,
        Event::KeyDown { .. }
        | Event::TextInput { .. }
        | Event::MouseButtonDown { .. }
        | Event::MouseWheel { .. }
        | Event::GamepadButtonDown { .. }
        | Event::GamepadAdded { .. } => true,
        _ => false,
    }
}
/// Time until a held key repeats where the list cannot glide.
fn repeat_after(key: Key, count: u32) -> Duration {
    Duration::from_millis(match (key, count) {
        (Key::Up | Key::Down, 8..) => 60,
        (Key::Up | Key::Down | Key::Delete, _) => 95,
        (Key::ScrollUp | Key::ScrollDown, _) => 60,
        (Key::CursorUp | Key::CursorDown | Key::CursorLeft | Key::CursorRight, _) => 95,
        _ => 180,
    })
}
impl Input {
    pub fn new(api: GamepadSubsystem) -> Self {
        let now = Instant::now();
        Self {
            api,
            pads: vec![],
            keys: vec![],
            typed: None,
            holding: None,
            release: false,
            guard: now,
            changed: true,
            seen: now,
            wheel: 0.,
            alt: false,
            cursor: false,
        }
    }
    /// A game ended or the screen woke up. What is still held was not for us.
    pub fn block(&mut self, now: Instant, time: Duration) {
        self.release = true;
        self.guard = now + time;
        self.holding = None;
        self.typed = None;
        self.keys.clear();
    }
    pub fn event(&mut self, ev: Event, a: &mut App, hits: &HitMap, scale: (f64, f64)) {
        let now = Instant::now();
        if matches!(
            ev,
            Event::GamepadAdded { .. } | Event::GamepadRemoved { .. } | Event::GamepadRemapped { .. }
        ) {
            self.changed = true;
        }
        if is_input(&ev) {
            let asleep = a.dimmed();
            a.touch();
            a.dirty |= asleep;
            if asleep && !matches!(ev, Event::GamepadAdded { .. }) {
                // It only wakes the menu.
                self.block(now, Duration::ZERO);
                return;
            }
        }
        if now < self.guard {
            return;
        }
        if let Event::KeyDown { keymod, .. } | Event::KeyUp { keymod, .. } = ev {
            self.alt = keymod.contains(Mod::LALTMOD);
        }
        if a.in_terminal().is_some() {
            return self.terminal_event(ev, a, hits, scale);
        }
        self.menu_event(ev, a, hits, scale);
    }
    /// The terminal gets nearly every key as it is.
    fn terminal_event(&mut self, ev: Event, a: &mut App, hits: &HitMap, scale: (f64, f64)) {
        match ev {
            Event::KeyDown {
                keycode: Some(k),
                keymod,
                ..
            } => {
                self.cursor = false;
                match (map_stroke(k, keymod), a.in_terminal()) {
                    (Some((Stroke::Escape, Mods { shift: true, .. })), _) => self.keys.push(Key::Leave),
                    (Some((stroke, mods)), Some(terminal)) => terminal.strike(stroke, mods),
                    _ => {}
                }
            }
            Event::KeyUp { .. } => {}
            Event::TextInput { .. } if self.alt => {}
            Event::MouseWheel { y, .. } => {
                self.cursor = true;
                self.keys.push(if y > 0. { Key::ScrollUp } else { Key::ScrollDown });
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Right,
                ..
            } => self.keys.push(Key::Leave),
            Event::GamepadButtonDown { which, button, .. } if !self.release => {
                let pad = self.pads.iter().find(|p| p.id().ok() == Some(which));
                let both = |p: &&Gamepad| p.button(Button::LeftShoulder) && p.button(Button::RightShoulder);
                if let Some(pad) = pad.filter(both) {
                    // On the way to the exit buttons. View and Menu are not keys now.
                    if wants_exit(pad) {
                        self.keys.push(Key::Leave);
                    }
                    return;
                }
                if map_button(button, a.style()) == Some(Key::Refresh) {
                    // Hold it to delete more.
                    self.cursor = false;
                    return self.press(Key::Delete, Instant::now());
                }
                self.menu_event(ev, a, hits, scale);
            }
            _ => self.menu_event(ev, a, hits, scale),
        }
    }
    fn menu_event(&mut self, ev: Event, a: &mut App, hits: &HitMap, scale: (f64, f64)) {
        let now = Instant::now();
        match ev {
            Event::KeyDown {
                keycode: Some(k),
                repeat: false,
                ..
            } => {
                self.cursor = false;
                if let Some(key) = map_key(k, a.typing()) {
                    self.press(key, now);
                    self.typed = key.repeats().then_some((k, key));
                }
            }
            Event::KeyUp { keycode: Some(k), .. } if self.typed.is_some_and(|(held, _)| held == k) => {
                self.typed = None;
            }
            Event::TextInput { text, .. } => a.type_text(&text),
            Event::MouseMotion { xrel, yrel, .. } if xrel != 0. || yrel != 0. => self.cursor = true,
            Event::MouseButtonDown { mouse_btn, x, y, .. } if self.keys.is_empty() => {
                self.cursor = true;
                match mouse_btn {
                    MouseButton::Left => {
                        let hit = hits.hit(x as f64 * scale.0, y as f64 * scale.1);
                        self.keys.extend(hit.and_then(|t| a.point(t)));
                    }
                    MouseButton::Right => self.keys.push(Key::Back),
                    _ => {}
                }
            }
            Event::MouseWheel { x, y, direction, .. } => {
                self.cursor = true;
                let sign = if direction == MouseWheelDirection::Flipped {
                    -1.
                } else {
                    1.
                };
                if y != 0. {
                    self.wheel += y * sign;
                    while self.wheel.abs() >= 1. {
                        self.keys.push(if self.wheel > 0. { Key::Up } else { Key::Down });
                        self.wheel -= self.wheel.signum();
                    }
                } else if x != 0. {
                    self.keys.push(if x * sign > 0. { Key::Right } else { Key::Left });
                }
            }
            Event::GamepadButtonDown { which, button, .. } if !self.release => {
                self.cursor = false;
                if let Some(pad) = self.pads.iter().find(|p| p.id().ok() == Some(which)) {
                    a.style = style_of(pad);
                }
                if let Some(key) = map_button(button, a.style()) {
                    self.press(key, now);
                }
            }
            _ => {}
        }
    }
    fn press(&mut self, key: Key, now: Instant) {
        self.keys.push(key);
        if key.repeats() {
            self.holding = Some((key, now + FIRST, 0));
        }
    }
    /// The window lost the focus, so releases go to someone else.
    pub fn forget(&mut self) {
        self.typed = None;
    }
    /// What is held down goes on by itself. Returns when it does so next.
    pub fn repeat(&mut self, now: Instant, a: &mut App) -> Option<Duration> {
        a.glide = 0.;
        if self.release && now > self.guard && self.pads.iter().all(released) {
            self.release = false;
        }
        if now < self.guard || self.release {
            if a.dimmed() && self.pads.iter().any(|p| held(p).is_some()) {
                a.touch();
                a.dirty = true;
            }
            return Some(Duration::from_millis(25));
        }
        let typed = self.typed.map(|(_, key)| (key, 1.));
        let (terminal, style) = (a.in_terminal().is_some(), a.style());
        let held = |pad: &Gamepad| match held(pad) {
            // Shift and Tab are for one press each.
            Some((Key::PrevLetter | Key::NextLetter, _)) if terminal => None,
            None if terminal => held_in_terminal(pad, style),
            other => other,
        };
        let Some((key, push)) = self.pads.iter().find_map(held).or(typed) else {
            self.holding = None;
            return None;
        };
        if a.dimmed() {
            // A stick sends no button event.
            a.touch();
            a.dirty = true;
            self.block(now, Duration::ZERO);
            return Some(Duration::from_millis(25));
        }
        a.touch();
        if self.holding.is_none_or(|(held, ..)| held != key) {
            self.cursor = false;
            self.press(key, now);
        }
        let (_, next, count) = self.holding.as_mut()?;
        if now >= *next {
            if matches!(key, Key::Up | Key::Down) && a.can_glide() {
                a.glide = if key == Key::Up { -push } else { push };
                return Some(Duration::ZERO);
            }
            self.keys.push(key);
            *count += 1;
            // Keep the beat when a frame lands a little late.
            *next = (*next + repeat_after(key, *count)).max(now);
        }
        Some(next.saturating_duration_since(now))
    }
    /// Open new gamepads. Returns whether the list may have changed.
    pub fn refresh(&mut self, a: &mut App, playing: bool) -> anyhow::Result<bool> {
        // Batteries drain without an event.
        let battery = a.drawer && matches!(a.page, crate::app::Page::Pads) && self.seen.elapsed().as_secs() >= 3;
        if !self.changed && !battery {
            return Ok(false);
        }
        self.changed = false;
        self.seen = Instant::now();
        self.pads.retain(Gamepad::connected);
        for id in self.api.gamepads()? {
            if !self.pads.iter().any(|p| p.id().ok() == Some(id))
                && let Ok(p) = self.api.open(id)
            {
                self.pads.push(p);
            }
        }
        if !playing {
            a.pads = self.pads.iter().filter_map(describe).collect();
            if self.pads.len() == 1 {
                a.style = style_of(&self.pads[0]);
            }
            if a.drawer {
                a.row = a.row.min(a.menu().rows.len().saturating_sub(1));
            }
            a.dirty = true;
        }
        Ok(true)
    }
    pub fn exit_held(&self) -> bool {
        self.pads.iter().any(wants_exit)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_light_push_is_slow_and_a_resting_stick_is_nothing() {
        assert_eq!(stick(3000, -9000), None);
        let (key, slow) = stick(2000, 18_000).unwrap();
        let (_, fast) = stick(0, 32_767).unwrap();
        assert!(key == Key::Down && slow < 0.4 && fast == 1.);
        assert_eq!(stick(-30_000, 20_000).unwrap().0, Key::Left);
    }
    #[test]
    fn nintendo_pads_go_by_the_printed_letter() {
        assert_eq!(map_button(Button::South, Labels::Xbox), Some(Key::Accept));
        assert_eq!(map_button(Button::East, Labels::Nintendo), Some(Key::Accept));
        assert_eq!(map_button(Button::West, Labels::Nintendo), Some(Key::Fav));
    }
    #[test]
    fn letters_are_text_while_typing() {
        assert_eq!(map_key(Keycode::M, false), Some(Key::Menu));
        assert_eq!(map_key(Keycode::M, true), None);
        assert_eq!(map_key(Keycode::Return, true), Some(Key::Submit));
    }
}
