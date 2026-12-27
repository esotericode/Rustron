//! A shell inside the menu. `alacritty_terminal` runs it and keeps its screen.
//! This is what buttons and keys mean to it. No drawing in here.
use crate::{app::Key, keyboard::Keyboard, motion::Spring, work};
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty,
    vte::ansi::Rgb,
};
use std::{
    fs::File,
    os::fd::AsRawFd,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};

pub const COLUMNS: usize = 100;
/// Lines of text without the keyboard on screen, and with it.
pub const LINES: [usize; 2] = [23, 14];

/// A key as programs in a terminal know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    Text(char),
    Enter,
    Tab,
    Escape,
    /// The Backspace key.
    Erase,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    F(u8),
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}
/// What xterm sends for a key.
fn encode(stroke: Stroke, mods: Mods, app_cursor: bool) -> String {
    let n = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.ctrl as u8;
    let letter = |start: &str, c: char| match n {
        1 => format!("\x1b{start}{c}"),
        _ => format!("\x1b[1;{n}{c}"),
    };
    let arrow = |c| letter(if app_cursor { "O" } else { "[" }, c);
    let number = |k: u8| match n {
        1 => format!("\x1b[{k}~"),
        _ => format!("\x1b[{k};{n}~"),
    };
    let c = match stroke {
        Stroke::Up => return arrow('A'),
        Stroke::Down => return arrow('B'),
        Stroke::Right => return arrow('C'),
        Stroke::Left => return arrow('D'),
        Stroke::End => return arrow('F'),
        Stroke::Home => return arrow('H'),
        Stroke::Insert => return number(2),
        Stroke::Delete => return number(3),
        Stroke::PageUp => return number(5),
        Stroke::PageDown => return number(6),
        Stroke::F(k @ 1..=4) => return letter("O", (b'O' + k) as char),
        Stroke::F(k) => return number([15, 17, 18, 19, 20, 21, 23, 24][(k as usize - 5).min(7)]),
        Stroke::Tab if mods.shift => return "\x1b[Z".into(),
        Stroke::Enter => '\r',
        Stroke::Tab => '\t',
        Stroke::Escape => '\x1b',
        Stroke::Erase if mods.ctrl => '\x08',
        Stroke::Erase => '\x7f',
        Stroke::Text(c) if mods.ctrl => match c {
            ' ' | '2' => '\0',
            '@'..='_' | 'a'..='z' => (c as u8 & 0x1f) as char,
            '3'..='7' => (c as u8 - 0x18) as char,
            '/' | '-' => '\x1f',
            '8' | '?' => '\x7f',
            _ => c,
        },
        Stroke::Text(c) => c,
    };
    if mods.alt { format!("\x1b{c}") } else { c.into() }
}
/// The colors programs ask for by number. 256 is text and 257 the background.
pub fn color(index: usize) -> u32 {
    const NAMED: [u32; 16] = [
        0x2a2f39, 0xe5646c, 0x93cf80, 0xe8c37d, 0x5f93f2, 0xb592f0, 0x5cc5d8, 0xd3d8e2, //
        0x6d7585, 0xff9f9a, 0xb4e5a0, 0xf8dca0, 0x91b8ff, 0xd0b8ff, 0x90e2f0, 0xf4f6fb,
    ];
    let step = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u32 };
    match index {
        0..=15 => NAMED[index],
        16..=231 => {
            let n = index - 16;
            step(n / 36) << 16 | step(n / 6 % 6) << 8 | step(n % 6)
        }
        232..=255 => (8 + 10 * (index as u32 - 232)) * 0x010101,
        257 => 0x12151a,
        _ => 0xe6e9f0,
    }
}
struct Size(usize);
impl Dimensions for Size {
    fn columns(&self) -> usize {
        COLUMNS
    }
    fn screen_lines(&self) -> usize {
        self.0
    }
    fn total_lines(&self) -> usize {
        self.0
    }
}
/// The two threads meet here: one reads what programs print, one draws.
#[derive(Default)]
struct Shared {
    shell: OnceLock<EventLoopSender>,
    /// There is something new to draw. The menu is woken only for the first.
    changed: AtomicBool,
    over: AtomicBool,
}
#[derive(Clone, Default)]
pub struct Wire(Arc<Shared>);
impl Wire {
    fn send(&self, text: impl Into<String>) {
        let bytes = text.into().into_bytes();
        // Sending nothing would stop the other side.
        if let Some(shell) = self.0.shell.get().filter(|_| !bytes.is_empty()) {
            let _ = shell.send(Msg::Input(bytes.into()));
        }
    }
}
impl EventListener for Wire {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                if !self.0.changed.swap(true, SeqCst) {
                    work::wake();
                }
            }
            Event::Exit => {
                self.0.over.store(true, SeqCst);
                work::wake();
            }
            Event::PtyWrite(text) => self.send(text),
            Event::ColorRequest(index, answer) => {
                let [_, r, g, b] = color(index).to_be_bytes();
                self.send(answer(Rgb { r, g, b }));
            }
            _ => {}
        }
    }
}

pub struct Terminal {
    pub screen: Arc<FairMutex<Term<Wire>>>,
    wire: Wire,
    /// Our end of the terminal, to ask which program is in front.
    line: File,
    pub board: Keyboard,
    /// The keyboard is on screen, and how much of it.
    pub keys: bool,
    pub rise: Spring,
    /// Shift, Ctrl and Alt on screen count for the next key.
    pub mods: Mods,
    /// How many lines the text still has to move.
    pub glide: Spring,
}
impl Terminal {
    /// Start this program, or the shell of the user.
    pub fn open(program: Option<&Path>, keys: bool) -> std::io::Result<Self> {
        let set = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let options = tty::Options {
            shell: program.map(|p| tty::Shell::new(p.to_string_lossy().into(), vec![])),
            working_directory: std::env::var_os("HOME").map(Into::into),
            drain_on_exit: true,
            env: [set("TERM", "xterm-256color"), set("COLORTERM", "truecolor")].into(),
        };
        let lines = LINES[keys as usize];
        let pty = tty::new(&options, window(lines), 0)?;
        let line = pty.file().try_clone()?;
        let wire = Wire::default();
        let screen = Term::new(Config::default(), &Size(lines), wire.clone());
        let screen = Arc::new(FairMutex::new(screen));
        let events = EventLoop::new(screen.clone(), wire.clone(), pty, true, false)?;
        let _ = wire.0.shell.set(events.channel());
        events.spawn();
        let mut terminal = Self {
            screen,
            wire,
            line,
            board: Keyboard::new(&["q"], &[""]),
            keys,
            rise: Spring::new(keys as u8 as f64),
            mods: Mods::default(),
            glide: Spring::default(),
        };
        terminal.label();
        // Start in the middle, near most letters.
        terminal.board.pick(2, 5);
        terminal.board.update(1., true);
        Ok(terminal)
    }
    /// Write the letters on the keys.
    fn label(&mut self) {
        let rows = if self.mods.shift {
            ["~!@#$%^&*()_+", "QWERTYUIOP{}", "ASDFGHJKL:\"", "ZXCVBNM<>?"]
        } else {
            ["`1234567890-=", "qwertyuiop[]", "asdfghjkl;'", "zxcvbnm,./"]
        };
        let bar = if self.mods.shift { "|" } else { "\\" };
        // Every row is 15 wide, like the keyboard on a desk.
        let ends: [(&[_], &[_]); 4] = [
            (&[], &[("Delete", 2.)]),
            (&[("Tab", 1.5)], &[(bar, 1.5)]),
            (&[("Ctrl", 1.75)], &[("Enter", 2.25)]),
            (&[("Shift", 2.25)], &[("Ctrl C", 2.75)]),
        ];
        let named = |keys: &[(&str, f64)]| -> Vec<_> { keys.iter().map(|(s, w)| (s.to_string(), *w)).collect() };
        let mut all: Vec<Vec<_>> = rows
            .iter()
            .zip(ends)
            .map(|(row, (left, right))| {
                let letters = row.chars().map(|c| (c.to_string(), 1.)).collect();
                [named(left), letters, named(right)].concat()
            })
            .collect();
        all.push(named(&[
            ("Esc", 1.5),
            ("Alt", 1.5),
            ("Space", 8.),
            ("←", 1.),
            ("↓", 1.),
            ("↑", 1.),
            ("→", 1.),
        ]));
        self.board.shape(all);
    }
    /// The shell has ended.
    pub fn over(&self) -> bool {
        self.wire.0.over.load(SeqCst)
    }
    /// The program in front, unless it is only a shell waiting for a command.
    pub fn job(&self) -> Option<String> {
        // SAFETY: only asks about a file that is open.
        let group = unsafe { libc::tcgetpgrp(self.line.as_raw_fd()) };
        let name = std::fs::read_to_string(format!("/proc/{group}/comm")).ok()?;
        let name = name.trim();
        let waits = ["bash", "fish", "sh", "su", "tv-shell", "zsh"].contains(&name);
        (group > 0 && !waits && !self.over()).then(|| name.into())
    }
    /// End the program in front.
    pub fn signal(&self, signal: i32) {
        // SAFETY: the kernel checks the group. The shell itself is not a job.
        unsafe {
            let group = libc::tcgetpgrp(self.line.as_raw_fd());
            if group > 0 && self.job().is_some() {
                libc::kill(-group, signal);
            }
        }
    }
    /// Text from a keyboard on the desk.
    pub fn write(&mut self, text: &str) {
        self.follow();
        self.wire.send(text);
    }
    pub fn strike(&mut self, stroke: Stroke, mods: Mods) {
        let app_cursor = self.screen.lock().mode().contains(TermMode::APP_CURSOR);
        self.write(&encode(stroke, mods, app_cursor));
    }
    /// A key on screen, with what was pressed before it.
    fn tap(&mut self, stroke: Stroke) {
        let mods = std::mem::take(&mut self.mods);
        self.label();
        self.strike(stroke, mods);
    }
    /// What a button does. Returns false to leave the terminal.
    pub fn press(&mut self, key: Key) -> bool {
        match key {
            Key::Leave => return false,
            Key::View => self.show_keys(!self.keys),
            Key::Fav => self.tap(Stroke::Text(' ')),
            Key::Refresh | Key::Delete => self.tap(Stroke::Erase),
            Key::Menu | Key::Submit => self.tap(Stroke::Enter),
            Key::NextLetter => self.tap(Stroke::Tab),
            Key::ScrollUp => self.scroll(3),
            Key::ScrollDown => self.scroll(-3),
            Key::CursorUp => self.tap(Stroke::Up),
            Key::CursorDown => self.tap(Stroke::Down),
            Key::CursorLeft => self.tap(Stroke::Left),
            Key::CursorRight => self.tap(Stroke::Right),
            _ if self.keys => return self.press_keys(key),
            // Without the keyboard, the pad steers the program itself.
            Key::Up => self.tap(Stroke::Up),
            Key::Down => self.tap(Stroke::Down),
            Key::Left => self.tap(Stroke::Left),
            Key::Right => self.tap(Stroke::Right),
            Key::Accept => self.tap(Stroke::Enter),
            Key::Back => self.tap(Stroke::Escape),
            Key::PrevLetter => {
                self.mods.shift = true;
                self.tap(Stroke::Tab);
            }
            Key::Surprise => {}
        }
        true
    }
    fn press_keys(&mut self, key: Key) -> bool {
        match key {
            Key::Back => return false,
            Key::PrevLetter => self.mods.shift = !self.mods.shift,
            Key::Accept => match self.board.key().to_owned().as_str() {
                "Shift" => self.mods.shift = !self.mods.shift,
                "Ctrl" => self.mods.ctrl = !self.mods.ctrl,
                "Alt" => self.mods.alt = !self.mods.alt,
                "Ctrl C" => {
                    self.mods = Mods {
                        ctrl: true,
                        ..Mods::default()
                    };
                    self.tap(Stroke::Text('c'));
                }
                "Delete" => self.tap(Stroke::Erase),
                "Tab" => self.tap(Stroke::Tab),
                "Enter" => self.tap(Stroke::Enter),
                "Esc" => self.tap(Stroke::Escape),
                "Space" => self.tap(Stroke::Text(' ')),
                "←" => self.tap(Stroke::Left),
                "↓" => self.tap(Stroke::Down),
                "↑" => self.tap(Stroke::Up),
                "→" => self.tap(Stroke::Right),
                letter => {
                    let letter = letter.chars().next();
                    letter.into_iter().for_each(|c| self.tap(Stroke::Text(c)))
                }
            },
            _ => {
                if !self.board.go(key) {
                    self.board.pick(self.board.row, 0);
                }
            }
        }
        self.label();
        true
    }
    /// The text gets the room of the keyboard, or gives it back.
    fn show_keys(&mut self, keys: bool) {
        self.keys = keys;
        self.mods = Mods::default();
        self.label();
        let lines = LINES[keys as usize];
        let mut screen = self.screen.lock();
        let before = screen.grid().cursor.point.line.0;
        screen.resize(Size(lines));
        let moved = screen.grid().cursor.point.line.0 - before;
        if !screen.mode().contains(TermMode::ALT_SCREEN) {
            // The lines have other numbers now. Move there from where they were.
            self.glide.at -= moved as f64;
        }
        drop(screen);
        if let Some(shell) = self.wire.0.shell.get() {
            let _ = shell.send(Msg::Resize(window(lines)));
        }
    }
    /// Look at older lines, or move on in a program that has its own pages.
    fn scroll(&mut self, by: i32) {
        let mut screen = self.screen.lock();
        if screen.mode().contains(TermMode::ALT_SCREEN) {
            drop(screen);
            self.strike(if by > 0 { Stroke::PageUp } else { Stroke::PageDown }, Mods::default());
            return;
        }
        let before = screen.grid().display_offset() as f64;
        screen.scroll_display(Scroll::Delta(by));
        let moved = screen.grid().display_offset() as f64 - before;
        self.glide.shift(-moved, LINES[0] as f64);
    }
    /// Back to the newest line.
    fn follow(&mut self) {
        let mut screen = self.screen.lock();
        let older = screen.grid().display_offset() as f64;
        if older > 0. {
            screen.scroll_display(Scroll::Bottom);
            self.glide.shift(older, LINES[0] as f64);
        }
    }
    pub fn update(&mut self, dt: f64, calm: bool) -> bool {
        self.wire.0.changed.swap(false, SeqCst)
            | self.board.update(dt, calm)
            | self.glide.step(0., dt, calm)
            | self.rise.step(self.keys as u8 as f64, dt, calm)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(shell) = self.wire.0.shell.get() {
            let _ = shell.send(Msg::Shutdown);
        }
    }
}
fn window(lines: usize) -> WindowSize {
    WindowSize {
        num_lines: lines as u16,
        num_cols: COLUMNS as u16,
        // In pixels of the TV, for programs that draw pictures.
        cell_width: 17,
        cell_height: 37,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const NONE: Mods = Mods {
        shift: false,
        ctrl: false,
        alt: false,
    };
    /// What is on the screen, line by line.
    fn shown(t: &Terminal) -> String {
        let screen = t.screen.lock();
        let cells = screen.grid().display_iter().map(|cell| cell.c);
        let lines: Vec<String> = cells
            .collect::<Vec<_>>()
            .chunks(COLUMNS)
            .map(|line| line.iter().collect::<String>().trim_end().to_owned())
            .collect();
        lines.join("\n")
    }
    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "waited in vain: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn sh() -> Terminal {
        let t = Terminal::open(Some(Path::new("/bin/sh")), true).unwrap();
        until("a prompt", || !shown(&t).trim().is_empty());
        t
    }
    /// Move to a key with the pad and press it.
    fn tap(t: &mut Terminal, name: &str) {
        let find = |t: &Terminal| {
            let rows = t.board.rows.iter().enumerate();
            rows.flat_map(|(i, row)| row.iter().enumerate().map(move |(j, key)| (i, j, key.clone())))
                .find(|(.., key)| key == name)
        };
        if find(t).is_none() {
            t.press(Key::PrevLetter);
        }
        let (row, col, _) = find(t).unwrap_or_else(|| panic!("no key {name}"));
        for _ in 0..80 {
            let key = match (t.board.row.cmp(&row), t.board.col.cmp(&col)) {
                (std::cmp::Ordering::Less, _) => Key::Down,
                (std::cmp::Ordering::Greater, _) => Key::Up,
                (_, std::cmp::Ordering::Less) => Key::Right,
                (_, std::cmp::Ordering::Greater) => Key::Left,
                _ => break,
            };
            t.press(key);
        }
        assert_eq!(t.board.key(), name);
        t.press(Key::Accept);
    }
    #[test]
    fn keys_send_what_programs_expect() {
        let ctrl = Mods { ctrl: true, ..NONE };
        let send = |stroke, mods| encode(stroke, mods, false);
        assert_eq!(send(Stroke::Up, NONE), "\x1b[A");
        assert_eq!(encode(Stroke::Up, NONE, true), "\x1bOA");
        assert_eq!(send(Stroke::Left, ctrl), "\x1b[1;5D");
        assert_eq!(send(Stroke::Text('c'), ctrl), "\x03");
        assert_eq!(send(Stroke::Text('['), ctrl), "\x1b");
        assert_eq!(send(Stroke::Text(' '), ctrl), "\0");
        assert_eq!(send(Stroke::Text('x'), Mods { alt: true, ..NONE }), "\x1bx");
        assert_eq!(send(Stroke::Tab, Mods { shift: true, ..NONE }), "\x1b[Z");
        assert_eq!(send(Stroke::Delete, NONE), "\x1b[3~");
        let f: Vec<_> = (1..=12).map(|k| send(Stroke::F(k), NONE)).collect();
        assert_eq!(f[..5], ["\x1bOP", "\x1bOQ", "\x1bOR", "\x1bOS", "\x1b[15~"]);
        assert_eq!(f[5..8], ["\x1b[17~", "\x1b[18~", "\x1b[19~"]);
        assert_eq!(f[8..], ["\x1b[20~", "\x1b[21~", "\x1b[23~", "\x1b[24~"]);
    }
    #[test]
    fn a_command_can_be_typed_with_the_pad() {
        let mut t = sh();
        for key in [
            "e", "c", "h", "o", "Space", "$", "(", "(", "6", "*", "7", ")", ")", "|", "c", "a", "t",
        ] {
            tap(&mut t, key);
        }
        // Shift was only for one key each time.
        assert_eq!(t.mods, NONE);
        t.press(Key::Menu);
        until("the answer", || shown(&t).lines().any(|l| l == "42"));
    }
    #[test]
    fn ctrl_c_stops_a_program_and_exit_ends_the_shell() {
        let mut t = sh();
        assert_eq!(t.job(), None);
        t.write("sleep 60\r");
        until("sleep runs", || t.job().as_deref() == Some("sleep"));
        tap(&mut t, "Ctrl C");
        until("sleep ends", || t.job().is_none());
        t.write("sleep 61\r");
        until("sleep runs", || t.job().is_some());
        t.signal(libc::SIGTERM);
        until("sleep ends again", || t.job().is_none());
        assert!(!t.over());
        t.write("exit\r");
        until("the shell ends", || t.over());
    }
    #[test]
    fn old_lines_come_back_and_typing_returns_to_the_newest() {
        let mut t = sh();
        t.write("seq 1 90\r");
        until("the numbers", || shown(&t).lines().any(|l| l == "90"));
        for _ in 0..200 {
            t.press(Key::ScrollUp);
        }
        assert!(shown(&t).lines().any(|l| l == "1"), "{}", shown(&t));
        while t.update(1. / 60., false) {}
        t.press(Key::Fav);
        assert!(shown(&t).lines().any(|l| l == "90"));
        assert!(t.glide.at > 0., "the way back is animated");
    }
    #[test]
    fn hiding_the_keyboard_makes_room_and_the_text_stays_put() {
        let mut t = sh();
        t.write("seq 1 90; stty size\r");
        until("the size", || shown(&t).contains("14 100"));
        while t.update(1. / 60., false) {}
        t.press(Key::View);
        // The cursor went from the last line to the new last line.
        assert_eq!(t.glide.at, LINES[1] as f64 - LINES[0] as f64);
        assert_eq!(shown(&t).lines().count(), LINES[0]);
        t.write("stty size\r");
        until("the new size", || shown(&t).contains("23 100"));
        // Now the pad steers programs: up is the last command.
        t.press(Key::Up);
        t.press(Key::Accept);
        until("the same again", || shown(&t).matches("23 100").count() == 2);
        assert!(t.press(Key::Back) && !t.press(Key::Leave));
    }
}
