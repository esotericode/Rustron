//! Settings: its pages, what each row shows and what it does.
use crate::{
    app::{ACCENTS, App, DIM, Effect, Key, Pane, Password, games},
    host::{Device, Look, Network, Task, Topic},
    library::Labels,
    sound::Blip,
};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Main,
    Wifi,
    Network(Network),
    Bluetooth,
    Device(Device),
    Pads,
    Display,
    Outputs,
    Looks,
    Emulators,
    About,
    Power,
    Ask(Ask),
}
/// Something to confirm first.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Power(usize),
    Forget(Network),
    Remove(Device),
}
/// What a row in Settings does. The numbers point into the list it came from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Wifi,
    Bluetooth,
    Pads,
    Display,
    Looks,
    Emulators,
    Terminal,
    Desktop,
    About,
    Power,
    Rescan,
    Network(usize),
    Search,
    Device(usize),
    Status,
    Connect,
    Disconnect,
    Forget,
    Labels,
    Guide,
    Pad,
    Margins,
    Dim,
    Fact,
    Volume,
    Outputs,
    Output(usize),
    Sounds,
    Accent,
    Glow,
    Motion,
    Titles,
    PositionBar,
    Clock,
    Loop,
    Meter,
    Emulator(usize),
    PowerOff(usize),
    Close,
    Cancel,
    Confirm,
}
/// How a row looks and which keys it takes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Opens another page. The only kind with an arrow.
    Page,
    /// Does something once.
    Action,
    /// Left and Right change it.
    Choice,
    /// On or off.
    Switch(bool),
    /// Left and Right change it, shown as a bar.
    Level,
    /// The same, shown as colors.
    Colors,
    /// Only information.
    Info,
}
const LABELS: [(Labels, &str); 4] = [
    (Labels::Automatic, "Automatic"),
    (Labels::Xbox, "Xbox"),
    (Labels::PlayStation, "PlayStation"),
    (Labels::Nintendo, "Nintendo"),
];
/// Rows of Settings that fit on the screen, on every page.
pub const VISIBLE: usize = 9;
pub const POWER: [(&str, &str); 3] = [("Sleep", "suspend"), ("Restart", "reboot"), ("Shut down", "poweroff")];
pub struct Entry {
    pub id: Row,
    pub label: String,
    pub value: String,
    pub kind: Kind,
}
fn row(id: Row, kind: Kind, label: &str, value: &str) -> Entry {
    Entry {
        id,
        label: label.into(),
        value: value.into(),
        kind,
    }
}
/// The rows of one page, with its title and a short note below.
pub struct Menu {
    pub title: String,
    pub rows: Vec<Entry>,
    pub note: String,
}
/// The next of `len` choices, going back only for a step of -1.
fn turn(at: usize, step: i32, len: usize) -> usize {
    (at + if step < 0 { len - 1 } else { 1 }) % len
}

impl App {
    pub(crate) fn first_row(&self) -> usize {
        let hidden = self.menu().rows.len().saturating_sub(VISIBLE);
        self.row.saturating_sub(VISIBLE - 3).min(hidden)
    }
    pub fn toggle_drawer(&mut self) {
        self.drawer = !self.drawer;
        self.blip(if self.drawer { Blip::Open } else { Blip::Back });
        if self.drawer {
            self.row = 0;
            self.page = Page::Main;
            self.trail.clear();
            self.moves.focus.snap(0.);
            self.moves.top.snap(0.);
            self.moves.page.snap(0.);
            self.peek();
        }
        self.dirty = true;
    }
    /// Look for networks or devices while their page stays usable.
    fn look_for(&mut self, task: Task) {
        let topic = task.topic() as usize;
        if !self.demo && !self.searching[topic] {
            self.searching[topic] = true;
            self.trouble[topic].clear();
            self.quiet.push(task);
        }
    }
    fn show(&mut self, page: Page, row: usize, from: f64) {
        self.page = page;
        self.row = row.min(self.menu().rows.len().saturating_sub(1));
        self.moves.focus.snap(self.row as f64);
        self.moves.top.snap(self.first_row() as f64);
        self.moves.page.snap(from);
        self.moves.knobs.clear();
        self.dirty = true;
    }
    fn open(&mut self, page: Page) {
        let from = std::mem::replace(&mut self.page, Page::Main);
        self.trail.push((from, self.row));
        self.show(page, 0, 1.);
    }
    fn back(&mut self) {
        match self.trail.pop() {
            Some((page, row)) => self.show(page, row, -1.),
            None => self.toggle_drawer(),
        }
    }
    /// Go back until this page is open, for when the page in front is outdated.
    pub(crate) fn back_to(&mut self, page: Page) {
        while self.page != page && !self.trail.is_empty() {
            self.back();
        }
    }
    /// What a row stands for. Two pads of the same kind have the same label.
    fn identity(&self, e: &Entry) -> String {
        match e.id {
            Row::Device(i) => self.devices.as_ref().and_then(|v| Some(v.get(i)?.addr.clone())),
            Row::Output(i) => self.sound.as_ref().and_then(|s| Some(s.outputs.get(i)?.name.clone())),
            _ => None,
        }
        .unwrap_or_else(|| e.label.clone())
    }
    /// Change what a list shows and keep the same item selected, also if the
    /// list is waiting behind another page.
    pub(crate) fn refill(&mut self, page: Page, change: impl FnOnce(&mut Self)) {
        let front = self.page == page;
        let at = if front {
            Some(self.row)
        } else {
            self.trail.iter().find(|(p, _)| *p == page).map(|(_, row)| *row)
        };
        let name = at.and_then(|at| Some(self.identity(self.menu_of(&page).rows.get(at)?)));
        change(self);
        self.dirty = true;
        let (Some(at), Some(name)) = (at, name) else {
            return;
        };
        let rows = self.menu_of(&page).rows;
        let now = rows
            .iter()
            .position(|e| self.identity(e) == name)
            .unwrap_or(at.min(rows.len().saturating_sub(1)));
        if front {
            self.row = now;
            // The list moved, not the person.
            self.moves.focus.at += now as f64 - at as f64;
            self.moves.top.snap(self.first_row() as f64);
        } else if let Some(entry) = self.trail.iter_mut().find(|(p, _)| *p == page) {
            entry.1 = now;
        }
    }
    /// Change the volume or mute at once and let the system follow.
    pub(crate) fn set_volume(&mut self, volume: i32, muted: bool) {
        if let Some(sound) = &mut self.sound {
            let volume = volume.clamp(0, 100);
            if (sound.volume, sound.muted) == (volume, muted) {
                return;
            }
            (sound.volume, sound.muted) = (volume, muted);
            self.stamps[Topic::Sound as usize] += 1;
            self.later(Task::Volume(volume, muted));
            self.dirty = true;
        }
    }
    pub fn menu(&self) -> Menu {
        self.menu_of(&self.page)
    }
    fn menu_of(&self, page: &Page) -> Menu {
        use Kind::{Action, Choice, Colors, Info, Level, Page as Link, Switch};
        let st = &self.state;
        let mut note = String::new();
        let (title, rows) = match page {
            Page::Main => {
                let wifi = self.wifi.as_ref().map_or("", |nets| {
                    nets.iter().find(|n| n.active).map_or("Not connected", |n| &n.ssid)
                });
                let linked: Vec<_> = self.devices.iter().flatten().filter(|d| d.connected).collect();
                let bluetooth = match linked[..] {
                    [] => String::new(),
                    [one] => one.label.clone(),
                    _ => format!("{} connected", linked.len()),
                };
                let pads = match self.pads.len() {
                    0 => String::new(),
                    n => format!("{n} connected"),
                };
                let mut rows = vec![
                    row(Row::Wifi, Link, "Wi-Fi", wifi),
                    row(Row::Bluetooth, Link, "Bluetooth", &bluetooth),
                    row(Row::Pads, Link, "Controllers", &pads),
                    row(Row::Display, Link, "Display & audio", &self.volume_text()),
                    row(Row::Looks, Link, "Appearance", ""),
                    row(Row::Emulators, Link, "Emulators", ""),
                    row(Row::Terminal, Action, "Terminal", ""),
                    row(Row::About, Link, "About", ""),
                    row(Row::Power, Link, "Power", ""),
                ];
                if self.desktop.is_some() {
                    let after = rows.iter().position(|e| e.id == Row::Terminal).map_or(0, |i| i + 1);
                    rows.insert(after, row(Row::Desktop, Action, "Desktop", ""));
                }
                ("Settings", rows)
            }
            Page::Wifi => {
                let busy = self.searching[Topic::Wifi as usize];
                let mut rows = vec![row(
                    Row::Rescan,
                    Action,
                    "Scan again",
                    if busy { "Scanning…" } else { "" },
                )];
                for (i, n) in self.wifi.iter().flatten().enumerate() {
                    let (kind, status) = if n.active {
                        (Link, "Connected")
                    } else if !n.saved.is_empty() {
                        (Link, "Saved")
                    } else if n.is_open() {
                        (Action, "Open")
                    } else {
                        (Action, "Secured")
                    };
                    rows.push(row(Row::Network(i), kind, &n.ssid, status));
                }
                note.clone_from(&self.trouble[Topic::Wifi as usize]);
                ("Wi-Fi", rows)
            }
            Page::Network(net) => {
                note = "To use a new password, forget the network and join it again.".into();
                let first = if net.active {
                    row(Row::Status, Info, "Status", "Connected")
                } else {
                    row(Row::Connect, Action, "Connect", "")
                };
                let mut rows = vec![first];
                if !net.saved.is_empty() {
                    rows.push(row(Row::Forget, Action, "Forget this network", ""));
                }
                (net.ssid.as_str(), rows)
            }
            Page::Bluetooth => {
                let busy = self.searching[Topic::Bluetooth as usize];
                let mut rows = vec![row(
                    Row::Search,
                    Action,
                    "Find new devices",
                    if busy { "Searching…" } else { "" },
                )];
                for (i, d) in self.devices.iter().flatten().enumerate() {
                    let (kind, status) = if d.connected {
                        (Link, "Connected")
                    } else if d.paired {
                        (Link, "Paired")
                    } else {
                        (Action, "New")
                    };
                    rows.push(row(Row::Device(i), kind, &d.label, status));
                }
                note.clone_from(&self.trouble[Topic::Bluetooth as usize]);
                if note.is_empty() && rows.len() == 1 {
                    note = "Put your controller in pairing mode, then choose Find new devices.".into();
                }
                ("Bluetooth", rows)
            }
            Page::Device(d) => (
                d.label.as_str(),
                vec![
                    if d.connected {
                        row(Row::Disconnect, Action, "Disconnect", "")
                    } else {
                        row(Row::Connect, Action, "Connect", "")
                    },
                    row(Row::Forget, Action, "Forget this device", ""),
                ],
            ),
            Page::Pads => {
                let labels = LABELS.iter().find(|l| l.0 == st.labels).map_or("", |l| l.1);
                let mut rows = vec![
                    row(Row::Labels, Choice, "Button labels", labels),
                    row(Row::Bluetooth, Link, "Bluetooth devices", ""),
                    row(Row::Guide, Action, "Button guide", ""),
                ];
                rows.extend(self.pads.iter().map(|p| {
                    let state = match p.battery {
                        None => "Connected".into(),
                        Some((level, true)) => format!("{level}% · Charging"),
                        Some((level, false)) => format!("Battery {level}%"),
                    };
                    row(Row::Pad, Info, &p.name, &state)
                }));
                if self.pads.is_empty() {
                    note = "No gamepad connected. USB and Bluetooth pads are detected automatically.".into();
                }
                ("Controllers", rows)
            }
            Page::Display => {
                let output = self.sound.as_ref().map_or("", |s| {
                    s.outputs.iter().find(|o| o.name == s.current).map_or("", |o| &o.label)
                });
                if self.sound.is_none() {
                    note = "No audio output found.".into();
                }
                (
                    "Display & audio",
                    vec![
                        row(Row::Volume, Level, "Volume", &self.volume_text()),
                        row(Row::Outputs, Link, "Audio output", output),
                        row(Row::Sounds, Switch(!st.silent), "Menu sounds", ""),
                        row(Row::Margins, Switch(st.inset), "Inset for TV edges", ""),
                        row(Row::Dim, Choice, "Dim when idle", DIM[st.dim % DIM.len()].0),
                    ],
                )
            }
            Page::Outputs => {
                let mut rows = vec![];
                if let Some(s) = &self.sound {
                    for (i, o) in s.outputs.iter().enumerate() {
                        let used = if o.name == s.current { "In use" } else { "" };
                        rows.push(row(Row::Output(i), Action, &o.label, used));
                    }
                }
                if rows.is_empty() {
                    note = "No audio output found.".into();
                }
                ("Audio output", rows)
            }
            Page::Looks => {
                let titles = if st.five { "5 titles" } else { "7 titles" };
                let accent = ACCENTS.get(st.accent).map_or("By system", |a| a.0);
                (
                    "Appearance",
                    vec![
                        row(Row::Accent, Colors, "Accent color", accent),
                        row(Row::Glow, Switch(!st.hide_glow), "Glow behind the title", ""),
                        row(Row::Motion, Switch(!st.reduce_motion), "Smooth motion", ""),
                        row(Row::Loop, Switch(!st.stop_at_ends), "Loop long lists", ""),
                        row(Row::PositionBar, Switch(!st.hide_position), "Position bar", ""),
                        row(Row::Clock, Switch(!st.hide_clock), "Clock", ""),
                        row(Row::Meter, Switch(st.meter), "Frame meter", ""),
                        row(Row::Titles, Choice, "Visible games", titles),
                    ],
                )
            }
            Page::Emulators => {
                note = "Open an emulator on its own for setup.".into();
                let all = self.profiles.emulators.iter().enumerate();
                (
                    "Emulators",
                    all.map(|(i, e)| row(Row::Emulator(i), Action, &e.name, "")).collect(),
                )
            }
            Page::About => {
                let own = self.shelves.iter().filter(|s| !s.is_mixed());
                let count: usize = own.map(|s| s.titles.len()).sum();
                let (address, space) = match &self.about {
                    None => ("…".into(), "…".into()),
                    Some(a) => (
                        if a.address.is_empty() {
                            "Not connected".into()
                        } else {
                            a.address.clone()
                        },
                        a.space.clone(),
                    ),
                };
                note = format!("Games are in {}", self.root.display());
                (
                    "About",
                    vec![
                        row(Row::Fact, Info, "Network address", &address),
                        row(Row::Fact, Info, "Free space", &space),
                        row(Row::Fact, Info, "Library", &games(count)),
                        row(Row::Fact, Info, "Version", env!("CARGO_PKG_VERSION")),
                    ],
                )
            }
            Page::Power => (
                "Power",
                if self.appliance {
                    let all = POWER.iter().enumerate();
                    all.map(|(i, (name, _))| row(Row::PowerOff(i), Action, name, ""))
                        .collect()
                } else {
                    note = "Desktop session".into();
                    vec![row(Row::Close, Action, "Close launcher", "")]
                },
            ),
            Page::Ask(ask) => {
                let (title, action) = match ask {
                    Ask::Power(i) => {
                        note = "This applies to the whole console.".into();
                        (POWER[*i].0, POWER[*i].0)
                    }
                    Ask::Forget(net) => {
                        note = if net.active {
                            "The console disconnects now, and remote access over Wi-Fi stops. \
                             You need the password to join again."
                        } else {
                            "You need the password to join it again."
                        }
                        .into();
                        (net.ssid.as_str(), "Forget network")
                    }
                    Ask::Remove(d) => {
                        note = "You need to pair it again to use it.".into();
                        (d.label.as_str(), "Forget device")
                    }
                };
                (
                    title,
                    vec![
                        row(Row::Cancel, Action, "Cancel", ""),
                        row(Row::Confirm, Action, action, ""),
                    ],
                )
            }
        };
        Menu {
            title: title.into(),
            rows,
            note,
        }
    }
    fn volume_text(&self) -> String {
        match &self.sound {
            None => String::new(),
            Some(s) if s.muted => "Muted".into(),
            Some(s) => format!("{}%", s.volume),
        }
    }
    /// What the Accept button does on this row.
    pub fn verb(&self, e: &Entry) -> &'static str {
        match (e.id, e.kind) {
            (Row::Volume, _) if self.sound.as_ref().is_some_and(|s| s.muted) => "Unmute",
            (Row::Volume, _) => "Mute",
            (Row::Terminal | Row::Desktop | Row::Emulator(_), _) | (_, Kind::Page) => "Open",
            (_, Kind::Choice | Kind::Colors | Kind::Switch(_)) => "Change",
            (_, Kind::Info) => "",
            _ => "Select",
        }
    }
    pub fn exit_combo(&self) -> &'static str {
        match self.style() {
            Labels::PlayStation => "L1 + R1 + Select + Start",
            Labels::Nintendo => "L + R + Minus + Plus",
            _ => "LB + RB + View + Menu",
        }
    }
    fn terminal(&self) -> Command {
        let mut cmd = Command::new("xterm");
        cmd.args([
            "-title",
            "Rustron Terminal",
            "-fa",
            "DejaVu Sans Mono",
            "-fs",
            "16",
            "-bg",
            "#0e1014",
            "-fg",
            "#eef1f6",
            "-cr",
            "#84efd1",
            "-b",
            "16",
            "-xrm",
            "XTerm*allowWindowOps: false",
        ]);
        if self.appliance {
            cmd.arg("-fullscreen");
            if std::path::Path::new("/usr/local/bin/tv-shell").is_file() {
                cmd.args(["-e", "/usr/local/bin/tv-shell"]);
            }
        }
        cmd
    }
    pub(crate) fn menu_key(&mut self, key: Key) -> Effect {
        if key == Key::Back {
            self.leave();
            return Effect::None;
        }
        let rows = self.menu().rows;
        let len = rows.len();
        let Some(entry) = rows.get(self.row) else {
            if key == Key::Left {
                self.leave();
            }
            return Effect::None;
        };
        let step = match (key, entry.kind) {
            (Key::Up, _) => {
                self.row = (self.row + len - 1) % len;
                self.blip(Blip::Tick);
                return Effect::None;
            }
            (Key::Down, _) => {
                self.row = (self.row + 1) % len;
                self.blip(Blip::Tick);
                return Effect::None;
            }
            (Key::Left, Kind::Choice | Kind::Level | Kind::Colors) => -1,
            (Key::Right, Kind::Choice | Kind::Level | Kind::Colors) => 1,
            (Key::Left, Kind::Switch(true)) | (Key::Right, Kind::Switch(false)) => 1,
            // Already there.
            (Key::Left | Key::Right, Kind::Switch(_)) => return Effect::None,
            (Key::Left, _) => {
                self.leave();
                return Effect::None;
            }
            (Key::Right, Kind::Page) | (Key::Accept, _) => 0,
            _ => return Effect::None,
        };
        if entry.kind != Kind::Info {
            self.blip(if step == 0 { Blip::Open } else { Blip::Tick });
        }
        self.activate(entry.id, step)
    }
    /// One page back, at the wish of the person.
    fn leave(&mut self) {
        if !self.trail.is_empty() {
            self.blip(Blip::Back);
        }
        self.back();
    }
    /// `step` is -1 or 1 for Left and Right on a setting, otherwise 0.
    fn activate(&mut self, id: Row, step: i32) -> Effect {
        let job = |t| Effect::Job(t, None);
        match id {
            Row::Wifi => {
                self.open(Page::Wifi);
                self.look_for(Task::Wifi(Look::Open));
            }
            Row::Bluetooth => {
                self.open(Page::Bluetooth);
                self.look_for(Task::Bluetooth(Look::Open));
            }
            Row::Pads => self.open(Page::Pads),
            Row::Display => self.open(Page::Display),
            Row::Looks => self.open(Page::Looks),
            Row::Emulators => self.open(Page::Emulators),
            Row::Power => self.open(Page::Power),
            Row::About => {
                self.open(Page::About);
                self.later(Task::About(self.root.clone()));
            }
            Row::Terminal => return Effect::Launch("Terminal".into(), self.terminal()),
            Row::Desktop => return Effect::Desktop,
            Row::Rescan => self.look_for(Task::Wifi(Look::Scan)),
            Row::Network(i) => {
                let Some(net) = self.wifi.as_ref().and_then(|v| v.get(i)).cloned() else {
                    return Effect::None;
                };
                if net.active || !net.saved.is_empty() {
                    self.open(Page::Network(net));
                } else if net.is_open() {
                    return job(Task::Join(net));
                } else {
                    self.open_pane(Pane::Password(Password::new(net)));
                }
            }
            Row::Search => self.look_for(Task::Bluetooth(Look::Scan)),
            Row::Device(i) => {
                let Some(d) = self.devices.as_ref().and_then(|v| v.get(i)).cloned() else {
                    return Effect::None;
                };
                if !d.paired && !d.connected {
                    return job(Task::Pair(d));
                }
                self.open(Page::Device(d));
            }
            Row::Connect | Row::Disconnect => match self.page.clone() {
                Page::Network(net) => return job(Task::Use(net)),
                Page::Device(d) if d.connected => return job(Task::Disconnect(d)),
                Page::Device(d) => return job(Task::Connect(d)),
                _ => {}
            },
            Row::Forget => match self.page.clone() {
                Page::Network(net) => self.open(Page::Ask(Ask::Forget(net))),
                Page::Device(d) => self.open(Page::Ask(Ask::Remove(d))),
                _ => {}
            },
            Row::Guide => {
                let combo = self.exit_combo();
                let (search, random) = match self.style() {
                    Labels::PlayStation => ("Select", "R3"),
                    Labels::Nintendo => ("Minus", "the right stick"),
                    _ => ("View", "the right stick"),
                };
                self.notify(format!(
                    "Button guide\nHold {combo} for a second to leave any game or emulator.\n\
                     The shoulder buttons jump to the next letter. {search} opens the search. \
                     Press {random} for a random game.\n\
                     In RetroArch, Guide or L3 + R3 opens its menu."
                ))
            }
            Row::Status | Row::Pad | Row::Fact => {}
            Row::Volume => {
                if let Some((volume, muted)) = self.sound.as_ref().map(|s| (s.volume, s.muted)) {
                    if step == 0 {
                        self.set_volume(volume, !muted);
                    } else {
                        // Steps of 5, also from a level set elsewhere. Louder ends mute.
                        let next = if step > 0 { volume / 5 + 1 } else { (volume + 4) / 5 - 1 };
                        self.set_volume(next * 5, muted && step < 0);
                    }
                }
            }
            Row::Outputs => {
                self.open(Page::Outputs);
                self.later(Task::Sound);
                if let Some(s) = &self.sound {
                    let used = s.outputs.iter().position(|o| o.name == s.current).unwrap_or(0);
                    self.show(Page::Outputs, used, 1.);
                }
            }
            Row::Output(i) => {
                if let Some(s) = &mut self.sound
                    && let Some(o) = s.outputs.get(i)
                    && s.current != o.name
                {
                    s.current.clone_from(&o.name);
                    let task = Task::SetOutput(o.name.clone());
                    self.stamps[Topic::Sound as usize] += 1;
                    self.later(task);
                }
            }
            Row::Emulator(i) => {
                let e = &self.profiles.emulators[i];
                return Effect::Launch(e.name.clone(), e.setup());
            }
            Row::PowerOff(i) => self.open(Page::Ask(Ask::Power(i))),
            Row::Close => return Effect::Quit,
            Row::Cancel => self.back(),
            Row::Confirm => {
                if let Page::Ask(ask) = self.page.clone() {
                    self.back();
                    return job(match ask {
                        Ask::Power(i) => Task::Power(POWER[i].1),
                        Ask::Forget(net) => Task::Forget(net),
                        Ask::Remove(d) => Task::Remove(d),
                    });
                }
            }
            Row::Labels
            | Row::Margins
            | Row::Dim
            | Row::Sounds
            | Row::Accent
            | Row::Glow
            | Row::Motion
            | Row::Titles
            | Row::PositionBar
            | Row::Clock
            | Row::Loop
            | Row::Meter => {
                let st = &mut self.state;
                match id {
                    Row::Labels => {
                        let at = LABELS.iter().position(|l| l.0 == st.labels).unwrap_or(0);
                        st.labels = LABELS[turn(at, step, LABELS.len())].0;
                    }
                    Row::Dim => st.dim = turn(st.dim % DIM.len(), step, DIM.len()),
                    Row::Accent => st.accent = turn(st.accent, step, ACCENTS.len() + 1),
                    Row::Margins => st.inset = !st.inset,
                    Row::Sounds => st.silent = !st.silent,
                    Row::Glow => st.hide_glow = !st.hide_glow,
                    Row::Motion => st.reduce_motion = !st.reduce_motion,
                    Row::Titles => st.five = !st.five,
                    Row::PositionBar => st.hide_position = !st.hide_position,
                    Row::Clock => st.hide_clock = !st.hide_clock,
                    Row::Meter => st.meter = !st.meter,
                    _ => st.stop_at_ends = !st.stop_at_ends,
                }
                self.mark()
            }
        }
        Effect::None
    }
}
