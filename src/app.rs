//! What the menu shows and how it reacts. No drawing and no devices in here.
pub use crate::settings::{Entry, Kind, Page, Row};
use crate::{
    host::{About, Device, Look, Network, Response, Sound, Task, Topic},
    keyboard::Keyboard,
    library::*,
    motion::{RATE, Spring},
    search::Search,
    sound::Blip,
    terminal::Terminal,
};
use anyhow::Result;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
    Menu,
    Fav,
    Refresh,
    Delete,
    Submit,
    /// View, Select or minus: search, and show the password.
    View,
    PrevLetter,
    NextLetter,
    Surprise,
    /// Only in the terminal: the triggers, the right stick, and the exit buttons.
    ScrollUp,
    ScrollDown,
    CursorUp,
    CursorDown,
    CursorLeft,
    CursorRight,
    Leave,
}
impl Key {
    pub fn direction(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }
    pub fn repeats(self) -> bool {
        use Key::*;
        self.direction()
            || matches!(self, PrevLetter | NextLetter | Delete | ScrollUp | ScrollDown)
            || matches!(self, CursorUp | CursorDown | CursorLeft | CursorRight)
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Target {
    Button(Key),
    Row(usize),
    Volume(i32),
    Title(usize),
    /// A system next to the one in use, by how many steps.
    System(isize),
    Cap(usize, usize),
    Found(usize),
}
/// The accent colors. After the last one follows "by system".
pub const ACCENTS: [(&str, u32); 4] = [
    ("Mint", 0x84efd1),
    ("Sky", 0x91c8ff),
    ("Lilac", 0xc3b0ff),
    ("Peach", 0xffb698),
];
/// A color for each system, all equally bright so that none stands out.
fn color_of(id: &str) -> u32 {
    match id {
        FAVORITES => 0xffc98a,
        "nes" => 0xff9f9a,
        "snes" => 0xc3b0ff,
        "gb" => 0xbfe08f,
        "gbc" => 0x8fe6c4,
        "gba" => 0xa9b4ff,
        "mastersystem" => 0xffa58f,
        "genesis" => 0x91c8ff,
        "gamegear" => 0x86dcf2,
        "n64" => 0xf5d57c,
        "gamecube" => 0xb9a8ff,
        "wii" => 0x9ee4f5,
        "ps2" => 0x9dbcff,
        "ports" => 0xffaed6,
        _ => 0x84efd1,
    }
}
/// When the menu dims without input, in seconds. It turns black after twice that.
pub const DIM: [(&str, u64); 4] = [
    ("After 5 minutes", 300),
    ("After 10 minutes", 600),
    ("After 30 minutes", 1800),
    ("Off", 0),
];
pub fn games(n: usize) -> String {
    if n == 1 { "1 game".into() } else { format!("{n} games") }
}
/// The line of a log that most likely says what went wrong.
pub fn reason(log: &str) -> Option<String> {
    let lines: Vec<&str> = log.lines().skip(1).map(str::trim).filter(|l| !l.is_empty()).collect();
    let bad = |l: &&&str| {
        let l = l.to_lowercase();
        // Desktop helpers that a TV does not have. They never stop a game.
        let harmless = l.contains("xdg-screensaver") || l.contains("qt.qpa");
        let words = [
            "error",
            "failed",
            "cannot",
            "could not",
            "unable",
            "missing",
            "not found",
        ];
        !harmless && words.iter().any(|w| l.contains(w))
    };
    let line = lines.iter().rfind(bad)?;
    // "[ERROR] [Content]: Text" and terminal colors.
    let mut text = String::new();
    let mut rest = line.chars();
    while let Some(c) = rest.next() {
        if c == '\u{1b}' {
            rest.by_ref().find(|c| c.is_ascii_alphabetic());
        } else if !c.is_control() {
            text.push(c);
        }
    }
    let mut text = text.trim();
    while let Some((_, after)) = text.strip_prefix('[').and_then(|t| t.split_once(']')) {
        text = after.trim_start_matches(':').trim();
    }
    (!text.is_empty()).then(|| text.chars().take(180).collect())
}
pub enum Effect {
    None,
    Launch(String, Command),
    Job(Task, Option<String>),
    Scan,
    Desktop,
    Quit,
}
pub struct Password {
    pub net: Network,
    pub secret: String,
    pub board: Keyboard,
    pub upper: bool,
    pub visible: bool,
}
impl Password {
    pub fn new(net: Network) -> Self {
        let mut p = Self {
            net,
            secret: String::new(),
            board: Keyboard::new(&["1234567890"], &["Shift"]),
            upper: false,
            visible: false,
        };
        p.fill();
        p
    }
    fn fill(&mut self) {
        let letters = if self.upper {
            ["!@#$%^&*()", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM", "_+{}:\"<>?|~"]
        } else {
            ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm", "-=[];',./\\`"]
        };
        let show = if self.visible { "Hide" } else { "Show" };
        self.board
            .fill(&letters, &["Shift", "Space", "Delete", show, "Connect"]);
    }
    pub fn append(&mut self, text: &str) {
        for c in text.chars() {
            if !c.is_control() && self.secret.len() + c.len_utf8() <= 64 {
                self.secret.push(c);
            }
        }
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.fill();
    }
}
/// A screen in front of the menu, which is blurred meanwhile.
pub enum Pane {
    Search(Search),
    Password(Password),
    Terminal,
}
pub struct Dialog {
    pub text: String,
    /// Something is going on. It closes by itself.
    pub busy: bool,
}
pub struct Pad {
    pub name: String,
    /// Percent, and whether it is charging. None on a cable or if unknown.
    pub battery: Option<(i32, bool)>,
}
/// Everything that moves. Each spring follows what the menu is, never the reverse.
#[derive(Default)]
pub struct Moves {
    /// Settings: 0 closed, 1 open.
    pub slide: Spring,
    /// How far the systems still are from the one in use.
    pub side: Spring,
    /// The highlight and the first visible row in Settings.
    pub focus: Spring,
    pub top: Spring,
    /// 1 just after another Settings page opened. The sign is the direction.
    pub page: Spring,
    pub dialog: Spring,
    pub pane: Spring,
    pub launch: Spring,
    pub level: Spring,
    pub tip: Spring,
    pub letter: Spring,
    pub sleep: Spring,
    pub star: Spring,
    /// 1 at the start of the program, then 0.
    pub start: Spring,
    pub tint: [Spring; 3],
    pub knobs: Vec<(Row, Spring)>,
}
pub struct App {
    pub profiles: Profiles,
    pub root: PathBuf,
    pub demo: bool,
    pub appliance: bool,
    /// The file that asks the TV session for the desktop. None without one.
    pub desktop: Option<PathBuf>,
    pub state: State,
    pub state_path: PathBuf,
    pub shelves: Vec<Shelf>,
    pub system: usize,
    pub drawer: bool,
    pub page: Page,
    pub row: usize,
    /// Pages to return to, each with its selected row.
    pub(crate) trail: Vec<(Page, usize)>,
    /// What the dialog says. It stays while the dialog fades out.
    pub dialog: Option<Dialog>,
    pub asking: bool,
    /// A message that came while the dialog was busy.
    next_note: Option<String>,
    pub pane: Option<Pane>,
    pub pane_open: bool,
    /// A shell. It goes on while its screen is closed.
    pub terminal: Option<Terminal>,
    pub pads: Vec<Pad>,
    /// The labels printed on the pad that was used last.
    pub style: Labels,
    pub about: Option<About>,
    /// False until there is a library to show.
    pub loaded: bool,
    /// A short note that goes away on its own.
    pub toast: Option<(String, Instant)>,
    /// When anyone last pressed something.
    pub touched: Instant,
    /// What the system reported last. None until it has answered.
    pub wifi: Option<Vec<Network>>,
    pub devices: Option<Vec<Device>>,
    pub sound: Option<Sound>,
    /// Why the last search failed, shown on its page.
    pub(crate) trouble: [String; 2],
    pub(crate) searching: [bool; 2],
    /// Counts changes per topic, so an older answer cannot undo a newer one.
    pub(crate) stamps: [u64; 5],
    /// Work to do in the background without holding up the menu.
    pub quiet: Vec<Task>,
    pub blips: Vec<Blip>,
    pub moves: Moves,
    pub launching: bool,
    /// A held direction: how far, from -1 to 1, and for how long.
    pub glide: f64,
    glide_time: f64,
    rolling: bool,
    /// The list spins to a random game.
    spinning: bool,
    letter_until: Instant,
    streak: (Option<Instant>, u32),
    pub last_change: Instant,
    pub dirty: bool,
    pub unsaved: bool,
    /// The time of day as shown, empty if it is not known.
    pub clock: String,
    pub meter: String,
}
impl App {
    pub fn new(
        profiles: Profiles,
        root: PathBuf,
        state_path: PathBuf,
        demo: bool,
        appliance: bool,
    ) -> Result<Self> {
        let (mut state, note) = if demo {
            let mut state = State {
                accent: ACCENTS.len(),
                system: "snes".into(),
                ..State::default()
            };
            let game = |s: &str, name: &str| root.join(s).join(name);
            state.positions.insert("snes".into(), game("snes", "Super Mario World"));
            for (at, name) in [
                ("snes", "Super Metroid"),
                ("n64", "Star Fox 64"),
                ("snes", "Super Mario World"),
            ] {
                state.favorites.insert(game(at, name));
                state.played(&game(at, name));
                state.count(&game(at, name), 12_000);
            }
            (state, None)
        } else if let Some(old) = State::adopt(&state_path) {
            (old, None)
        } else {
            let new = !state_path.exists();
            let (mut state, note) = State::load_or_reset(&state_path);
            if new {
                state.accent = ACCENTS.len();
            }
            (state, note)
        };
        state.accent %= ACCENTS.len() + 1;
        let first = if demo {
            Some(profiles.scan(&root, true).shelves)
        } else {
            None
        };
        let known = first.or_else(|| index::load(&state_path.with_file_name("library.index"), &profiles, &root));
        let loaded = known.is_some();
        let (shelves, system) = restore(known.unwrap_or_default(), &state, &[]);
        let now = Instant::now();
        let mut app = Self {
            profiles,
            root,
            demo,
            appliance,
            desktop: None,
            state,
            state_path,
            shelves,
            system,
            drawer: false,
            page: Page::Main,
            row: 0,
            trail: vec![],
            dialog: None,
            asking: false,
            next_note: None,
            pane: None,
            pane_open: false,
            terminal: None,
            pads: vec![],
            style: Labels::Xbox,
            about: demo.then(demo_about),
            loaded,
            toast: None,
            touched: now,
            wifi: demo.then(demo_networks),
            devices: demo.then(Vec::new),
            sound: demo.then(demo_sound),
            trouble: Default::default(),
            searching: [false; 2],
            stamps: [0; 5],
            quiet: vec![],
            blips: vec![],
            moves: Moves::default(),
            launching: false,
            glide: 0.,
            glide_time: 0.,
            rolling: false,
            spinning: false,
            letter_until: now,
            streak: (None, 0),
            last_change: now,
            dirty: true,
            unsaved: false,
            clock: String::new(),
            meter: String::new(),
        };
        app.moves.start.snap(1.);
        app.moves.level.snap(if demo { 0.65 } else { 0. });
        app.moves.tint = app.tint().map(Spring::new);
        if let Some(note) = note {
            app.notify(note);
        }
        Ok(app)
    }
    pub fn shelf(&self) -> &Shelf {
        &self.shelves[self.system]
    }
    pub fn current(&self) -> Option<&Game> {
        self.shelf().titles.get(self.shelf().pos)
    }
    pub fn is_favorite(&self) -> bool {
        self.current().is_some_and(|g| self.state.favorites.contains(&g.path))
    }
    pub fn search(&self) -> Option<&Search> {
        match &self.pane {
            Some(Pane::Search(s)) if self.pane_open => Some(s),
            _ => None,
        }
    }
    pub fn password(&mut self) -> Option<&mut Password> {
        match &mut self.pane {
            Some(Pane::Password(p)) if self.pane_open => Some(p),
            _ => None,
        }
    }
    /// Letters from a keyboard are text now, not commands.
    pub fn typing(&self) -> bool {
        self.pane_open && !self.asking
    }
    pub fn type_text(&mut self, text: &str) {
        if self.asking || !self.pane_open {
            return;
        }
        match &mut self.pane {
            Some(Pane::Search(s)) => s.add(text),
            Some(Pane::Password(p)) => p.append(text),
            Some(Pane::Terminal) => self.terminal.iter_mut().for_each(|t| t.write(text)),
            None => {}
        }
        self.dirty = true;
    }
    /// The terminal that is on screen and takes every key.
    pub fn in_terminal(&mut self) -> Option<&mut Terminal> {
        let here = self.typing() && matches!(self.pane, Some(Pane::Terminal));
        self.terminal.as_mut().filter(|_| here)
    }
    /// Open the terminal, or return to the one that is still running.
    pub(crate) fn open_terminal(&mut self) {
        if self.terminal.as_ref().is_none_or(Terminal::over) {
            // The TV has a shell of its own that explains itself.
            let own = Path::new("/usr/local/bin/tv-shell");
            let program = (self.appliance && own.is_file()).then_some(own);
            match Terminal::open(program, !self.pads.is_empty()) {
                Ok(terminal) => self.terminal = Some(terminal),
                Err(e) => return self.notify(format!("The terminal cannot start\n{e}")),
            }
        }
        self.open_pane(Pane::Terminal);
    }
    /// The program that runs in the terminal, on screen or not.
    pub fn job(&self) -> Option<String> {
        self.terminal.as_ref()?.job()
    }
    pub fn blip(&mut self, blip: Blip) {
        if !self.state.silent {
            self.blips.push(blip);
        }
    }
    /// The accent color as it should be.
    fn tint(&self) -> [f64; 3] {
        let color = match ACCENTS.get(self.state.accent) {
            Some((_, color)) => *color,
            None => color_of(&self.shelf().id),
        };
        [16, 8, 0].map(|shift| (color >> shift & 255) as f64 / 255.)
    }

    /// Move everything by `dt` seconds.
    pub fn update(&mut self, dt: f64) {
        let calm = self.state.reduce_motion;
        if self.terminal.as_ref().is_some_and(Terminal::over) {
            match self.pane {
                Some(Pane::Terminal) if self.pane_open => self.close_pane(),
                Some(Pane::Terminal) => {}
                _ => self.terminal = None,
            }
        }
        let on = |b| if b { 1. } else { 0. };
        let now = Instant::now();
        let (row, top) = (self.row as f64, self.first_row() as f64);
        let level = self.sound.as_ref().map_or(0., |s| s.volume as f64 / 100.);
        let noting = self.toast.as_ref().is_some_and(|(_, until)| now < *until);
        let dark = self.darkness();
        let tint = self.tint();
        let letter = on(now < self.letter_until);
        let (drawer, asking, pane, launching) = (self.drawer, self.asking, self.pane_open, self.launching);
        let m = &mut self.moves;
        let mut moved = m.slide.step(on(drawer), dt, calm)
            | m.side.step(0., dt, calm)
            | m.focus.step(row, dt, calm)
            | m.top.step(top, dt, calm)
            | m.page.step(0., dt, calm)
            | m.dialog.step(on(asking), dt, calm)
            | m.pane.step(on(pane), dt, calm)
            | m.launch.step_at(if launching { 11. } else { 16. }, on(launching), dt, calm)
            | m.level.step(level, dt, calm)
            | m.tip.step(on(noting), dt, calm)
            | m.letter.step(letter, dt, calm)
            | m.star.step_at(16., 0., dt, calm)
            | m.start.step_at(9., 0., dt, calm)
            // Dim slowly, wake up at once.
            | m.sleep.step_at(if dark > 0. { 4. } else { RATE }, dark, dt, calm);
        for (spring, goal) in m.tint.iter_mut().zip(tint) {
            moved |= spring.step_at(12., goal, dt, calm);
        }
        if drawer {
            let rows = self.menu().rows;
            for e in rows {
                if let Kind::Switch(state) = e.kind {
                    let knobs = &mut self.moves.knobs;
                    match knobs.iter_mut().find(|(id, _)| *id == e.id) {
                        Some((_, spring)) => moved |= spring.step_at(34., on(state), dt, calm),
                        None => knobs.push((e.id, Spring::new(on(state)))),
                    }
                }
            }
        }
        if self.moves.tip.at == 0. && !noting {
            self.toast = None;
        }
        if self.moves.dialog.at == 0. && !self.asking {
            self.dialog = None;
        }
        if self.moves.pane.at == 0. && !self.pane_open {
            self.pane = None;
        }
        match &mut self.pane {
            Some(Pane::Search(s)) => moved |= s.update(dt, calm),
            Some(Pane::Password(p)) => moved |= p.board.update(dt, calm),
            Some(Pane::Terminal) => moved |= self.terminal.as_mut().is_some_and(|t| t.update(dt, calm)),
            None => {}
        }
        if self.can_glide() && self.glide != 0. {
            self.roll(dt);
            moved = true;
        } else {
            if std::mem::take(&mut self.rolling) {
                self.remember();
            }
            self.glide_time = 0.;
            let rate = if self.spinning { 5. } else { RATE };
            let system = self.system;
            for (i, shelf) in self.shelves.iter_mut().enumerate() {
                let before = shelf.travel.at.round();
                moved |= shelf
                    .travel
                    .step_at(if i == system { rate } else { RATE }, 0., dt, calm);
                if self.spinning && i == system && shelf.travel.at.round() != before && !self.state.silent {
                    self.blips.push(Blip::Tick);
                }
            }
            self.spinning &= self.shelf().travel.at != 0.;
        }
        self.dirty |= moved;
    }
    /// Holding a direction moves the list without steps.
    pub fn can_glide(&self) -> bool {
        self.browsing() && !self.state.reduce_motion && self.shelf().titles.len() > 1
    }
    fn browsing(&self) -> bool {
        self.loaded && !self.drawer && !self.pane_open && !self.asking && !self.launching
    }
    /// Roll at an even speed. The selected title is always the one where the
    /// list would come to rest now, so letting go ends in one soft stop.
    fn roll(&mut self, dt: f64) {
        let n = self.shelf().titles.len();
        let looped = self.looped(n);
        self.glide_time += dt;
        self.rolling = true;
        self.spinning = false;
        let ahead = self.glide.signum();
        let ramp = (self.glide_time / 2.2).min(1.);
        let fastest = (n as f64 / 1.5).clamp(7., 30.);
        let want = self.glide * (9. + (fastest - 9.).max(0.) * ramp * ramp).min(fastest);
        let s = &mut self.shelves[self.system];
        let mut speed = -s.travel.speed;
        speed += (want - speed) * (1. - (-dt * 10.).exp());
        let mut middle = s.pos as f64 - s.travel.at + speed * dt;
        let last = n as f64 - 1.;
        if !looped && !(0. ..=last).contains(&middle) {
            middle = middle.clamp(0., last);
            speed = 0.;
        }
        let rest = middle + speed / RATE;
        let mut next = if ahead > 0. {
            (rest - 1e-6).ceil()
        } else {
            (rest + 1e-6).floor()
        };
        if !looped {
            next = next.clamp(0., last);
        }
        s.travel.at = next - middle;
        s.travel.speed = -speed;
        let pos = (next as isize).rem_euclid(n as isize) as usize;
        if pos != s.pos {
            s.pos = pos;
            self.blip(Blip::Tick);
        }
        if speed.abs() > 13. && self.shelf().id != RECENT {
            self.letter_until = Instant::now() + Duration::from_millis(600);
        }
    }
    fn darkness(&self) -> f64 {
        let limit = Duration::from_secs(DIM[self.state.dim % DIM.len()].1);
        let rest = self.touched.elapsed();
        let busy = self.asking && self.dialog.as_ref().is_some_and(|d| d.busy);
        if limit.is_zero() || rest < limit || self.launching || busy {
            0.
        } else if rest < limit * 2 {
            0.8
        } else {
            1.
        }
    }
    /// The next press only brings the menu back.
    pub fn dimmed(&self) -> bool {
        self.darkness() > 0.
    }
    pub fn touch(&mut self) {
        self.touched = Instant::now();
    }
    /// When something changes although nobody presses anything.
    pub fn next_change(&self) -> Duration {
        let mut soon = Duration::from_secs(60);
        let limit = Duration::from_secs(DIM[self.state.dim % DIM.len()].1);
        let rest = self.touched.elapsed();
        for at in [limit, limit * 2] {
            if !at.is_zero() && rest < at {
                soon = soon.min(at - rest);
            }
        }
        let now = Instant::now();
        if let Some((_, until)) = &self.toast {
            soon = soon.min(until.saturating_duration_since(now));
        }
        if self.letter_until > now {
            soon = soon.min(self.letter_until - now);
        }
        if self.unsaved {
            soon = soon.min(SAVE_AFTER.saturating_sub(self.last_change.elapsed()));
        }
        soon + Duration::from_millis(1)
    }
    pub fn style(&self) -> Labels {
        match self.state.labels {
            Labels::Automatic => self.style,
            chosen => chosen,
        }
    }
    /// Titles shown above and below the selected one.
    pub fn radius(&self) -> isize {
        if self.state.five { 2 } else { 3 }
    }
    /// A short list is drawn once from top to bottom. A longer one is a loop.
    pub fn looped(&self, count: usize) -> bool {
        !self.state.stop_at_ends && count as isize >= 2 * self.radius() + 3
    }
    fn select(&mut self, next: usize, step: f64) {
        let looped = self.looped(self.shelf().titles.len());
        // Enough rows to fill the screen. A long jump glides in from there.
        let limit = self.radius() as f64 + 3.;
        self.spinning = false;
        let s = &mut self.shelves[self.system];
        let rows = if looped { step } else { next as f64 - s.pos as f64 };
        s.travel.shift(rows, limit);
        s.pos = next;
        let now = Instant::now();
        let quick = self.streak.0.is_some_and(|t| (now - t).as_millis() < 160);
        self.streak = (Some(now), if quick { self.streak.1 + 1 } else { 0 });
        if self.streak.1 >= 6 {
            self.letter_until = now + Duration::from_millis(600);
        }
        self.remember();
    }
    /// Pick any game of this system and let the list spin there.
    fn surprise(&mut self) {
        let n = self.shelf().titles.len();
        if n < 2 {
            return;
        }
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let mut x = seed.map_or(1, |d| d.as_nanos() as u64) | 1;
        for (left, right) in [(13, 7), (17, 5)] {
            x ^= x << left;
            x ^= x >> right;
        }
        let by = 1 + (x >> 8) as usize % (n - 1);
        let pos = self.shelf().pos;
        let next = (pos + by) % n;
        let mut rows = next as f64 - pos as f64;
        if self.looped(n) {
            rows = by as f64;
            while rows < 30. {
                rows += n as f64;
            }
        }
        self.select(next, 0.);
        if !self.state.reduce_motion {
            let s = &mut self.shelves[self.system];
            // Far lists pass by as quickly as near ones.
            s.travel.at = rows.clamp(-48., 48.);
            self.spinning = true;
        }
    }
    pub(crate) fn mark(&mut self) {
        self.unsaved = true;
        self.last_change = Instant::now();
        self.dirty = true;
    }
    pub fn save_soon(&mut self) {
        if self.unsaved && self.last_change.elapsed() > SAVE_AFTER {
            self.save();
        }
    }
    pub fn save(&mut self) {
        if !self.demo
            && self.unsaved
            && let Err(e) = self.state.store(&self.state_path)
        {
            self.notify(format!("Could not save preferences: {e}"));
        }
        self.unsaved = false;
    }
    fn remember(&mut self) {
        let s = &self.shelves[self.system];
        self.state.system = s.id.clone();
        if let Some(g) = s.titles.get(s.pos) {
            self.state.positions.insert(s.id.clone(), g.path.clone());
        }
        self.mark();
    }
    pub fn load_shelves(&mut self, shelves: Vec<Shelf>) {
        (self.shelves, self.system) = restore(shelves, &self.state, &self.shelves);
        self.loaded = true;
        self.moves.side.snap(0.);
        self.dirty = true;
        // The matches point into the old lists.
        if let Some(Pane::Search(s)) = &mut self.pane {
            let text = std::mem::take(&mut s.text);
            let mut fresh = Search::new(&self.shelves);
            fresh.add(&text);
            (s.found, s.pos, s.text) = (vec![], 0, text);
            std::mem::swap(&mut fresh.board, &mut s.board);
            *s = fresh;
        }
    }
    fn star(&mut self) {
        let Some(path) = self.current().map(|g| g.path.clone()) else {
            return;
        };
        let removed = self.state.favorites.remove(&path);
        if !removed {
            self.state.favorites.insert(path);
            self.moves.star.snap(1.);
        }
        self.blip(if removed { Blip::Back } else { Blip::Star });
        let before = self.shelf().pos;
        self.rebuild();
        let s = &mut self.shelves[self.system];
        if removed && s.id == FAVORITES && !s.titles.is_empty() {
            // Close the gap: the next title moves up, or the one before it down.
            s.travel.shift(if s.pos == before { 1. } else { -1. }, 1.);
        }
        self.remember();
    }
    /// Make the mixed shelves again after a change.
    fn rebuild(&mut self) {
        let own = self.shelves.iter().filter(|s| !s.is_mixed()).cloned().collect();
        self.load_shelves(own);
    }
    /// The selected game was started. Its place in Recently played changes once
    /// it is over, so the title does not move while the menu fades.
    pub fn played(&mut self) -> Option<PathBuf> {
        if self.drawer {
            return None;
        }
        let path = self.current()?.path.clone();
        self.state.played(&path);
        self.unsaved = true;
        self.save();
        Some(path)
    }
    /// Say what was started and why it closed, from its log.
    pub fn crashed(&mut self, name: &str, ran: Duration, log: &Path) {
        let what = if ran < Duration::from_secs(10) {
            "did not start"
        } else {
            "stopped unexpectedly"
        };
        let log = std::fs::read(log).unwrap_or_default();
        let why = reason(&String::from_utf8_lossy(&log)).unwrap_or("The emulator gave no reason.".into());
        self.notify(format!("{name} {what}\n{why}"));
    }
    /// An emulator closed. `game` is what was played, and for how long.
    pub fn returned(&mut self, game: Option<(PathBuf, Duration)>) {
        self.launching = false;
        if let Some((path, time)) = game {
            self.state.count(&path, time.as_secs());
            self.mark();
        }
        self.touch();
        self.rebuild();
        if self.drawer {
            self.peek();
        }
    }
    /// A scan is done. Returns whether the library changed.
    pub fn rescanned(&mut self, library: Library, asked: bool) -> bool {
        let own = |shelves: &[Shelf]| -> Vec<Game> {
            let own = shelves.iter().filter(|s| !s.is_mixed());
            own.flat_map(|s| &s.titles).cloned().collect()
        };
        let (before, after) = (own(&self.shelves), own(&library.shelves));
        let changed = before != after || !self.loaded;
        if changed {
            self.load_shelves(library.shelves);
        }
        if !asked {
            return changed;
        }
        if library.skipped > 0 {
            self.notify(format!(
                "{} folders or files could not be read and were left out.",
                library.skipped
            ));
        } else if after.is_empty() {
            self.notify(format!("No games found under {}", self.root.display()));
        } else {
            let paths = |v: &[Game]| -> HashSet<PathBuf> { v.iter().map(|g| g.path.clone()).collect() };
            let (before, after) = (paths(&before), paths(&after));
            let (new, gone) = (after.difference(&before).count(), before.difference(&after).count());
            self.say(match (new, gone) {
                (0, 0) => "No new games".into(),
                (1, 0) => "1 new game".into(),
                (_, 0) => format!("{new} new games"),
                (0, _) => format!("{} removed", games(gone)),
                _ => format!("{new} new, {gone} removed"),
            });
        }
        changed
    }
    /// Show a short note without waiting for anyone to close it.
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + Duration::from_millis(2500)));
        self.dirty = true;
    }
    pub fn notify(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.is_busy() {
            self.next_note = Some(text);
            return;
        }
        self.dialog = Some(Dialog { text, busy: false });
        self.asking = true;
        self.dirty = true;
    }
    pub fn is_busy(&self) -> bool {
        self.asking && self.dialog.as_ref().is_some_and(|d| d.busy)
    }
    pub fn wait_for(&mut self, text: &str) {
        self.dialog = Some(Dialog {
            text: text.into(),
            busy: true,
        });
        self.asking = true;
        self.dirty = true;
    }
    pub(crate) fn close_pane(&mut self) {
        self.pane_open = false;
        if let Some(Pane::Password(p)) = &mut self.pane {
            p.hide();
        }
        self.dirty = true;
    }
    pub(crate) fn open_pane(&mut self, pane: Pane) {
        self.pane = Some(pane);
        self.pane_open = true;
        self.dirty = true;
    }
    /// The answer to a job the user waited for. It is newer than any search.
    pub fn finished(&mut self, topic: Topic, answer: Result<Response>) {
        self.asking = false;
        self.dirty = true;
        match answer {
            Ok(r) => {
                self.stamps[topic as usize] += 1;
                match topic {
                    Topic::Wifi => self.back_to(Page::Wifi),
                    Topic::Bluetooth => self.back_to(Page::Bluetooth),
                    _ => {}
                }
                self.fill(r);
                if let Some(note) = self.next_note.take() {
                    self.notify(note);
                }
            }
            Err(e) => {
                self.next_note = None;
                self.notify(format!("{e:#}"));
            }
        }
    }
    /// An answer from the background. More may follow unless it is the last.
    pub fn heard(&mut self, topic: Topic, stamp: u64, peek: bool, last: bool, answer: Result<Response>) {
        let list = matches!(topic, Topic::Wifi | Topic::Bluetooth);
        self.dirty = true;
        if last && !peek && list {
            self.searching[topic as usize] = false;
        }
        if stamp != self.stamp(topic) {
            return;
        }
        match answer {
            Ok(r) => self.fill(r),
            Err(_) if peek => {}
            Err(e) if list => self.trouble[topic as usize] = format!("{e:#}"),
            Err(e) => {
                self.notify(format!("{e:#}"));
                self.later(Task::Sound);
            }
        }
    }
    fn fill(&mut self, r: Response) {
        match r {
            Response::Joined(ssid, nets) => {
                self.close_pane();
                self.refill(Page::Wifi, |a| a.wifi = Some(nets));
                let rows = self.menu().rows;
                if self.page == Page::Wifi
                    && let Some(at) = rows.iter().position(|e| e.label == ssid)
                {
                    self.row = at;
                }
            }
            Response::Networks(v) => self.refill(Page::Wifi, |a| a.wifi = Some(v)),
            Response::Devices(v) => self.refill(Page::Bluetooth, |a| a.devices = Some(v)),
            Response::Sound(v) => {
                if self.sound.is_none() {
                    self.moves.level.snap(v.volume as f64 / 100.);
                }
                self.refill(Page::Outputs, |a| a.sound = Some(v))
            }
            Response::About(v) => self.about = Some(v),
            Response::Done => {}
        }
    }
    pub fn stamp(&self, topic: Topic) -> u64 {
        self.stamps[topic as usize]
    }
    /// Refresh the status shown on the first page of Settings.
    pub fn peek(&mut self) {
        for task in [Task::Wifi(Look::Peek), Task::Bluetooth(Look::Peek), Task::Sound] {
            self.later(task);
        }
    }
    pub(crate) fn later(&mut self, task: Task) {
        if !self.demo {
            self.quiet.push(task);
        }
    }
    fn password_key(&mut self, key: Key) -> Effect {
        let Some(pass) = self.password() else {
            return Effect::None;
        };
        let mut submit = false;
        match key {
            Key::Back => {
                self.close_pane();
                self.blip(Blip::Back);
                return Effect::None;
            }
            Key::Up | Key::Down | Key::Left => {
                pass.board.go(key);
            }
            Key::Right => {
                if !pass.board.go(key) {
                    pass.board.pick(pass.board.row, 0);
                }
            }
            Key::Delete | Key::Refresh => {
                pass.secret.pop();
            }
            Key::Fav => pass.upper = !pass.upper,
            Key::View => pass.visible = !pass.visible,
            Key::Submit | Key::Menu => submit = true,
            Key::Accept => match pass.board.key().to_owned().as_str() {
                "Connect" => submit = true,
                "Delete" => {
                    pass.secret.pop();
                }
                "Shift" => pass.upper = !pass.upper,
                "Show" | "Hide" => pass.visible = !pass.visible,
                "Space" => pass.append(" "),
                s => pass.append(s),
            },
            _ => {}
        }
        if submit {
            pass.hide();
            return Effect::Job(Task::Join(pass.net.clone()), Some(pass.secret.clone()));
        }
        pass.fill();
        self.blip(Blip::Tick);
        Effect::None
    }
    fn search_key(&mut self, key: Key) -> Effect {
        // Without a gamepad nobody needs the keyboard on screen.
        let typed = self.pads.is_empty();
        let Some(Pane::Search(s)) = &mut self.pane else {
            return Effect::None;
        };
        let any = !s.found.is_empty();
        let list = any && (s.in_list || typed);
        let before = (s.pos, s.in_list, s.board.row, s.board.col, s.text.len());
        match key {
            Key::View | Key::Menu => return self.leave_pane(),
            Key::Back if s.in_list && !typed => s.in_list = false,
            Key::Back => return self.leave_pane(),
            Key::Submit if any => return self.choose(true),
            Key::Accept if list => return self.choose(true),
            // Show it in its list, for its favorite and the games around it.
            Key::Fav if list => return self.choose(false),
            Key::Delete | Key::Refresh => s.delete(),
            Key::Fav => s.add(" "),
            Key::Up | Key::Down if list => s.walk(key),
            Key::Left if list => s.in_list = false,
            Key::Right if list || typed => {}
            Key::NextLetter if any => s.in_list = true,
            Key::PrevLetter => s.in_list = false,
            Key::Right => {
                if !s.board.go(key) {
                    if any {
                        s.in_list = true;
                    } else {
                        s.board.pick(s.board.row, 0);
                    }
                }
            }
            Key::Up | Key::Down | Key::Left if !typed => {
                s.board.go(key);
            }
            Key::Accept if !typed => match s.board.key().to_owned().as_str() {
                "Space" => s.add(" "),
                "Delete" => s.delete(),
                "Clear" => s.clear(),
                letter => s.add(letter),
            },
            _ => {}
        }
        if before != (s.pos, s.in_list, s.board.row, s.board.col, s.text.len()) {
            self.blip(Blip::Tick);
        }
        Effect::None
    }
    fn terminal_key(&mut self, key: Key) -> Effect {
        if self.terminal.as_mut().is_some_and(|t| t.press(key)) {
            self.blip(Blip::Tick);
            return Effect::None;
        }
        self.leave_pane()
    }
    fn leave_pane(&mut self) -> Effect {
        self.close_pane();
        self.blip(Blip::Back);
        Effect::None
    }
    /// Go to the game that was found, and play it.
    fn choose(&mut self, play: bool) -> Effect {
        let Some((shelf, title)) = self.search().and_then(|s| s.found.get(s.pos).copied()) else {
            return Effect::None;
        };
        self.system = shelf;
        self.shelves[shelf].pos = title;
        self.shelves[shelf].travel.snap(0.);
        self.moves.side.snap(0.);
        self.remember();
        self.close_pane();
        if play {
            return self.play();
        }
        self.blip(Blip::Open);
        Effect::None
    }
    fn play(&mut self) -> Effect {
        let Some(g) = self.current() else {
            return Effect::Scan;
        };
        if self.demo {
            self.notify("Demo titles only. Run with --roms and your own game folder to play.");
            return Effect::None;
        }
        let cores = std::env::var_os("HOME")
            .filter(|_| self.appliance)
            .map(|home| PathBuf::from(home).join(".config/retroarch/cores"));
        match self.profiles.play(g, cores.as_deref()) {
            Ok(cmd) => Effect::Launch(g.name.clone(), cmd),
            Err(e) => {
                self.notify(e.to_string());
                Effect::None
            }
        }
    }
    // A click selects the same item as navigation, then uses the normal
    // activation path, including dialogs, confirmation and demo restrictions.
    pub fn point(&mut self, target: Target) -> Option<Key> {
        if self.is_busy() || self.launching {
            return None;
        }
        if self.asking {
            return Some(Key::Accept);
        }
        self.dirty = true;
        match target {
            Target::Button(k) => Some(k),
            Target::Cap(row, col) => {
                let board = match &mut self.pane {
                    Some(Pane::Search(s)) => {
                        s.in_list = false;
                        &mut s.board
                    }
                    Some(Pane::Password(p)) => &mut p.board,
                    Some(Pane::Terminal) => &mut self.terminal.as_mut()?.board,
                    None => return None,
                };
                board.pick(row, col).then_some(Key::Accept)
            }
            Target::Found(i) => {
                if let Some(Pane::Search(s)) = &mut self.pane
                    && i < s.found.len()
                {
                    s.pos = i;
                    s.in_list = true;
                    return Some(Key::Accept);
                }
                None
            }
            Target::Row(i) if self.drawer && !self.pane_open && i < self.menu().rows.len() => {
                self.row = i;
                Some(Key::Accept)
            }
            Target::Volume(level) if self.drawer && !self.pane_open => {
                self.row = self.menu().rows.iter().position(|e| e.id == Row::Volume)?;
                self.set_volume(level, false);
                None
            }
            Target::System(by) if self.browsing() => {
                self.turn_system(by);
                None
            }
            Target::Title(i) if self.browsing() && i < self.shelf().titles.len() => {
                if self.shelf().pos == i {
                    return Some(Key::Accept);
                }
                let s = self.shelf();
                let (n, by) = (s.titles.len() as isize, i as isize - s.pos as isize);
                // Take the short way round when the list loops.
                let by = (by + n / 2).rem_euclid(n) - n / 2;
                self.select(i, by as f64);
                None
            }
            _ => None,
        }
    }
    fn turn_system(&mut self, by: isize) {
        let n = self.shelves.len() as isize;
        if n > 1 {
            self.system = (self.system as isize + by).rem_euclid(n) as usize;
            self.moves.side.shift(by as f64, 2.5);
            self.blip(Blip::Slide);
            self.remember();
        }
    }
    pub fn handle(&mut self, k: Key) -> Effect {
        self.dirty = true;
        if self.is_busy() || self.launching {
            return Effect::None;
        }
        if self.asking {
            if !k.direction() {
                self.asking = false;
                self.blip(Blip::Back);
            }
            return Effect::None;
        }
        if self.pane_open {
            return match self.pane {
                Some(Pane::Search(_)) => self.search_key(k),
                Some(Pane::Terminal) => self.terminal_key(k),
                _ => self.password_key(k),
            };
        }
        if k == Key::Menu {
            self.toggle_drawer();
            return Effect::None;
        }
        if self.drawer {
            return self.menu_key(k);
        }
        if !self.loaded {
            return Effect::None;
        }
        let size = self.shelf().titles.len();
        if size == 0 && self.shelves.len() == 1 && (k.direction() || k == Key::Accept) {
            self.toggle_drawer();
            return Effect::None;
        }
        match k {
            Key::Up | Key::Down if size > 1 => {
                let step = if k == Key::Up { -1isize } else { 1 };
                let next = self.shelf().pos as isize + step;
                if self.state.stop_at_ends && !(0..size as isize).contains(&next) {
                    // Give way a little, so that the press was not for nothing.
                    self.shelves[self.system].travel.speed -= step as f64 * 7.;
                    self.blip(Blip::Stop);
                    return Effect::None;
                }
                self.select(next.rem_euclid(size as isize) as usize, step as f64);
                self.blip(Blip::Tick);
            }
            // Recently played is not in alphabetical order.
            Key::PrevLetter | Key::NextLetter if self.shelf().id != RECENT => {
                let forward = k == Key::NextLetter;
                if let Some(next) = self.shelf().jump(forward, !self.state.stop_at_ends) {
                    let rows = next.abs_diff(self.shelf().pos) as f64;
                    self.select(next, if forward { rows } else { -rows });
                    self.letter_until = Instant::now() + Duration::from_millis(800);
                    self.blip(Blip::Slide);
                }
            }
            Key::Left | Key::Right => self.turn_system(if k == Key::Left { -1 } else { 1 }),
            Key::Fav => self.star(),
            Key::Refresh => return Effect::Scan,
            Key::Surprise => self.surprise(),
            Key::View if self.shelves.iter().any(|s| !s.titles.is_empty()) => {
                let search = Search::new(&self.shelves);
                self.open_pane(Pane::Search(search));
                self.blip(Blip::Open);
            }
            Key::Accept => return self.play(),
            _ => {}
        }
        Effect::None
    }
}
const SAVE_AFTER: Duration = Duration::from_millis(400);

fn demo_networks() -> Vec<Network> {
    let net = |ssid: &str, security: &str, active, saved: &[&str]| Network {
        ssid: ssid.into(),
        security: security.into(),
        active,
        saved: saved.iter().map(|s| s.to_string()).collect(),
    };
    vec![
        net("Living room", "WPA2", true, &["demo"]),
        net("Upstairs", "WPA2", false, &["demo"]),
        net("Neighbor", "WPA2", false, &[]),
        net("Cafe", "", false, &[]),
    ]
}
fn demo_about() -> About {
    About {
        address: "192.168.1.20".into(),
        space: "412 GB of 954 GB".into(),
    }
}
fn demo_sound() -> Sound {
    let output = |label: &str| crate::host::Output {
        name: label.into(),
        label: label.into(),
    };
    Sound {
        volume: 65,
        muted: false,
        outputs: vec![output("TV"), output("USB headset")],
        current: "TV".into(),
    }
}
