//! Games, systems, preferences and how a game is started.
use crate::motion::Spring;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use walkdir::WalkDir;

#[derive(Deserialize, Debug, Clone)]
pub struct Emulator {
    pub id: String,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub alternatives: Vec<String>,
    pub setup_args: Vec<String>,
}
#[derive(Deserialize, Debug, Clone)]
pub struct System {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    /// Other places for the same games, such as a folder inside another system's.
    #[serde(default)]
    pub also: Vec<PathBuf>,
    /// None if every file starts a game by itself, such as a PC port.
    pub emulator: Option<String>,
    pub extensions: Vec<String>,
    #[serde(default)]
    pub play_args: Vec<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub name: String,
    /// What the list is ordered by: no leading "The", and 2 comes before 10.
    pub sort: String,
    /// Region and revision tags from the file name, such as "USA · Rev 1".
    pub tags: String,
    pub path: PathBuf,
    pub system: usize,
}
#[derive(Debug, Clone)]
pub struct Profiles {
    pub emulators: Vec<Emulator>,
    pub systems: Vec<System>,
}
#[derive(Clone, Debug)]
pub struct Shelf {
    pub name: String,
    pub id: String,
    pub titles: Vec<Game>,
    pub pos: usize,
    /// How far the drawn list still is from the selected title, in rows.
    pub travel: Spring,
}
pub const FAVORITES: &str = "favorites";
pub const RECENT: &str = "recent";
/// How many games Recently played remembers.
const RECENT_MAX: usize = 20;
impl Shelf {
    pub fn new(id: &str, name: &str, titles: Vec<Game>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            titles,
            pos: 0,
            travel: Spring::default(),
        }
    }
    /// Made from titles of several systems.
    pub fn is_mixed(&self) -> bool {
        self.id == FAVORITES || self.id == RECENT
    }
    pub fn letter(&self, index: usize) -> char {
        self.titles[index]
            .sort
            .chars()
            .next()
            .filter(|c| c.is_alphabetic())
            .and_then(|c| c.to_uppercase().next())
            .unwrap_or('#')
    }
    /// The first title of the next letter. Going back stops at the start of the
    /// current letter first, like the previous-track button on a CD player.
    pub fn jump(&self, forward: bool, wrap: bool) -> Option<usize> {
        let n = self.titles.len();
        if n == 0 {
            return None;
        }
        let first = |i: usize| {
            (0..=i)
                .rev()
                .take_while(|&k| self.letter(k) == self.letter(i))
                .last()
                .unwrap_or(i)
        };
        if forward {
            let here = self.letter(self.pos);
            (self.pos..n).find(|&i| self.letter(i) != here).or(wrap.then_some(0))
        } else {
            let start = first(self.pos);
            match (start < self.pos, start) {
                (true, _) => Some(start),
                (false, 0) => wrap.then(|| first(n - 1)),
                (false, _) => Some(first(start - 1)),
            }
        }
    }
}
pub struct Library {
    pub shelves: Vec<Shelf>,
    /// Folders or files that could not be read. The rest is still listed.
    pub skipped: usize,
}
/// Split "Star Fox (USA) (Rev 2)" into the title and "USA · Rev 2".
fn split_tags(stem: &str) -> (String, String) {
    let mut title = stem.trim();
    let mut tags = vec![];
    while let Some(open) = match title.chars().last() {
        Some(')') => title.rfind('('),
        Some(']') => title.rfind('['),
        _ => None,
    } {
        let rest = title[..open].trim_end();
        if rest.is_empty() {
            break;
        }
        tags.push(title[open + 1..title.len() - 1].trim());
        title = rest;
    }
    tags.reverse();
    (title.to_owned(), tags.join(" · "))
}
/// Turn "Legend of Zelda, The - A Link to the Past" around for reading.
fn natural_title(name: &str) -> String {
    for article in ["The", "An", "A"] {
        let tail = format!(", {article}");
        for (at, _) in name.match_indices(&tail) {
            let rest = &name[at + tail.len()..];
            if at > 0 && (rest.is_empty() || rest.starts_with(" - ")) {
                return format!("{article} {}{rest}", &name[..at]);
            }
        }
    }
    name.to_owned()
}
fn sort_key(raw: &str) -> String {
    let name = natural_title(raw).to_lowercase();
    // Only an article that was moved, or "The", is certain not to be a word
    // that matters: "A" also starts names such as "A.S.P.".
    let moved = name != raw.to_lowercase();
    let name = match name.split_once(' ') {
        Some(("the", rest)) => rest,
        Some(("a" | "an", rest)) if moved => rest,
        _ => &name,
    };
    let mut key = String::new();
    let mut digits = String::new();
    for c in name.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            key += &format!("{digits:0>8}");
            digits.clear();
        }
        if c != '\0' {
            key.push(c);
        }
    }
    key
}
/// Which buttons the menu names. Automatic follows the pad in use.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Labels {
    #[default]
    Automatic,
    Xbox,
    PlayStation,
    Nintendo,
}
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct State {
    pub favorites: BTreeSet<PathBuf>,
    /// The game played last comes first.
    pub recent: Vec<PathBuf>,
    pub positions: BTreeMap<String, PathBuf>,
    pub system: String,
    pub accent: usize,
    pub reduce_motion: bool,
    pub five: bool,
    pub hide_position: bool,
    pub inset: bool,
    pub labels: Labels,
    /// Position in the list of dimming delays.
    pub dim: usize,
    pub stop_at_ends: bool,
    pub hide_clock: bool,
    pub hide_glow: bool,
    pub silent: bool,
    /// Show how evenly frames arrive.
    pub meter: bool,
    pub stats: BTreeMap<PathBuf, Stat>,
}
/// How much a game was played.
#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Stat {
    pub seconds: u64,
    pub count: u32,
    /// Unix time.
    pub last: u64,
}
fn unix_time() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}
impl Stat {
    pub fn text(&self) -> String {
        self.text_at(unix_time())
    }
    fn text_at(&self, now: u64) -> String {
        let minutes = self.seconds / 60;
        let long = match (minutes / 60, minutes % 60) {
            (0, 0) => return String::new(),
            (0, m) => format!("{m} min"),
            (h, 0) => format!("{h} h"),
            (h, m) if h < 10 => format!("{h} h {m} min"),
            (h, _) => format!("{h} h"),
        };
        match now.saturating_sub(self.last) / 86400 {
            0 => format!("Played {long}"),
            1 => format!("Played {long}, last yesterday"),
            d @ 2..60 => format!("Played {long}, last {d} days ago"),
            d => format!("Played {long}, last {} months ago", d / 30),
        }
    }
}
impl State {
    /// Start with defaults if the file is damaged. Keep the damaged copy.
    pub fn load_or_reset(path: &Path) -> (Self, Option<String>) {
        match Self::load(path) {
            Ok(state) => (state, None),
            Err(e) => {
                eprintln!("Preferences: {e:#}");
                let _ = fs::rename(path, path.with_extension("damaged.toml"));
                let note = "Your favorites and preferences could not be read, so they were reset. \
                            The old file was kept as state.damaged.toml.";
                (Self::default(), Some(note.into()))
            }
        }
    }
    /// Take over favorites and preferences from TV Console on the first start.
    /// Its own file stays as it is.
    pub fn adopt(path: &Path) -> Option<Self> {
        let old = path.parent()?.parent()?.join("tv-console/state.toml");
        (!path.exists() && old.is_file()).then(|| Self::load(&old).ok())?
    }
    /// A game that was played for `seconds` ended.
    pub fn count(&mut self, path: &Path, seconds: u64) {
        let stat = self.stats.entry(path.into()).or_default();
        stat.seconds += seconds;
        stat.count += 1;
        stat.last = unix_time();
    }
    fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        toml::from_str(&fs::read_to_string(path)?).with_context(|| format!("Reading {}", path.display()))
    }
    pub fn played(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT_MAX);
        self.positions.insert(RECENT.into(), path.into());
    }
    pub fn store(&self, path: &Path) -> Result<()> {
        replace(path, &toml::to_string(self)?)
    }
}
fn replace(path: &Path, text: &str) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    // Reach the disk before replacing the old file. TVs get unplugged.
    file.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}
/// The last scan, so that the menu is there at once on the next start. A new
/// scan follows in the background and corrects it.
pub mod index {
    use super::*;
    /// Changes when the folders, the systems or this format change.
    fn stamp(p: &Profiles, root: &Path) -> String {
        let mut stamp = format!("1\t{}", root.display());
        for s in &p.systems {
            stamp += &format!("\t{}={}", s.id, s.name);
        }
        stamp
    }
    pub fn save(path: &Path, p: &Profiles, root: &Path, shelves: &[Shelf]) -> Result<()> {
        let mut text = stamp(p, root) + "\n";
        for g in shelves.iter().filter(|s| !s.is_mixed()).flat_map(|s| &s.titles) {
            let path = g.path.to_str().unwrap_or("");
            let line = [p.systems[g.system].id.as_str(), &g.name, &g.sort, &g.tags, path];
            // The scan brings back the odd file with a tab in its name.
            if !line.iter().any(|part| part.contains(['\t', '\n', '\r'])) {
                text += &(line.join("\t") + "\n");
            }
        }
        replace(path, &text)
    }
    pub fn load(path: &Path, p: &Profiles, root: &Path) -> Option<Vec<Shelf>> {
        let text = fs::read_to_string(path).ok()?;
        let mut lines = text.lines();
        if lines.next()? != stamp(p, root) {
            return None;
        }
        let mut shelves: Vec<Shelf> = vec![];
        for line in lines {
            let [id, name, sort, tags, path] = line.split('\t').collect::<Vec<_>>().try_into().ok()?;
            let system = p.systems.iter().position(|s| s.id == id)?;
            if shelves.last().is_none_or(|s| s.id != id) {
                shelves.push(Shelf::new(id, &p.systems[system].name, vec![]));
            }
            shelves.last_mut()?.titles.push(Game {
                name: name.into(),
                sort: sort.into(),
                tags: tags.into(),
                path: path.into(),
                system,
            });
        }
        (!shelves.is_empty()).then_some(shelves)
    }
}
fn read_profiles<T: serde::de::DeserializeOwned>(dir: PathBuf) -> Result<Vec<T>> {
    let mut files = fs::read_dir(&dir)
        .with_context(|| format!("Read {}", dir.display()))?
        .map(|e| e.map(|d| d.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    files.sort();
    files
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .map(|p| toml::from_str(&fs::read_to_string(&p)?).with_context(|| format!("Parse {}", p.display())))
        .collect()
}
impl Profiles {
    pub fn load(root: &Path) -> Result<Self> {
        let mut emulators: Vec<Emulator> = read_profiles(root.join("emulators.d"))?;
        let systems: Vec<System> = read_profiles(root.join("systems.d"))?;
        emulators.sort_by_key(|e| match e.id.as_str() {
            "retroarch" => 0,
            "dolphin" => 1,
            "pcsx2" => 2,
            _ => 3,
        });
        ensure!(
            !emulators.is_empty() && !systems.is_empty(),
            "No launch profiles in {}",
            root.display()
        );
        let mut ids = HashSet::new();
        for e in &emulators {
            ensure!(
                ids.insert(&e.id) && !e.program.is_empty() && !e.setup_args.iter().any(|v| v.contains("{rom}")),
                "Invalid emulator {}",
                e.id
            );
        }
        let mut names = HashSet::new();
        for s in &systems {
            if let Some(emulator) = &s.emulator {
                ensure!(
                    ids.contains(emulator),
                    "{} references unknown emulator {emulator}",
                    s.id
                );
            }
            ensure!(
                s.id != FAVORITES && s.id != RECENT && names.insert(&s.id),
                "Duplicate or reserved id {}",
                s.id
            );
            ensure!(
                s.folders().all(|f| {
                    !f.as_os_str().is_empty()
                        && f.components().all(|c| matches!(c, std::path::Component::Normal(_)))
                }),
                "Invalid system folder"
            );
            ensure!(
                s.play_args.iter().filter(|s| *s == "{rom}").count() == usize::from(s.emulator.is_some()),
                "{} requires a standalone ROM argument, or none without an emulator",
                s.id
            );
        }
        Ok(Self { emulators, systems })
    }
    pub fn scan(&self, root: &Path, demo: bool) -> Library {
        let mut skipped = 0;
        let mut shelves = vec![];
        for (i, system) in self.systems.iter().enumerate() {
            let mut titles = vec![];
            let bases: Vec<PathBuf> = system.folders().map(|f| root.join(f)).collect();
            // A folder of another system inside this one belongs to that system.
            let taken: HashSet<PathBuf> = self
                .systems
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .flat_map(|(_, s)| s.folders().map(|f| root.join(f)))
                .collect();
            if demo {
                let samples: &[&str] = match system.id.as_str() {
                    "nes" => &[
                        "Balloon Fight",
                        "Castlevania",
                        "Contra",
                        "Dr. Mario",
                        "Excitebike",
                        "Gradius",
                        "Mega Man 2",
                        "Metroid",
                        "Ninja Gaiden",
                        "Tetris",
                    ],
                    "snes" => &[
                        "Chrono Trigger",
                        "Donkey Kong Country",
                        "EarthBound",
                        "F-Zero",
                        "Kirby Super Star",
                        "Mega Man X",
                        "Star Fox",
                        "Super Mario Kart",
                        "Super Mario World",
                        "Super Metroid",
                        "Super Punch-Out!!",
                        "Tetris Attack",
                        "Yoshi’s Island",
                    ],
                    "n64" => &[
                        "Banjo-Kazooie",
                        "Diddy Kong Racing",
                        "F-Zero X",
                        "GoldenEye 007",
                        "Mario Kart 64",
                        "Paper Mario",
                        "Pilotwings 64",
                        "Star Fox 64",
                        "Wave Race 64",
                    ],
                    "gamecube" => &[
                        "Animal Crossing",
                        "F-Zero GX",
                        "Ikaruga",
                        "Luigi’s Mansion",
                        "Metroid Prime",
                        "Pikmin",
                        "Pikmin 2",
                        "Soulcalibur II",
                        "Viewtiful Joe",
                    ],
                    "ps2" => &[
                        "Burnout 3",
                        "Devil May Cry",
                        "Final Fantasy X",
                        "Gran Turismo 4",
                        "ICO",
                        "Katamari Damacy",
                        "Shadow of the Colossus",
                        "SSX Tricky",
                        "Tekken 5",
                    ],
                    _ => &[],
                };
                for name in samples {
                    titles.push(Game {
                        name: name.to_string(),
                        sort: sort_key(name),
                        tags: String::new(),
                        path: bases[0].join(name),
                        system: i,
                    });
                }
            } else {
                let walk = |base: &PathBuf| {
                    WalkDir::new(base).follow_links(false).into_iter().filter_entry(|e| {
                        !e.file_name().to_string_lossy().starts_with('.')
                            && (e.depth() == 0 || !taken.contains(e.path()))
                    })
                };
                for entry in bases.iter().filter(|b| b.symlink_metadata().is_ok()).flat_map(walk) {
                    let file = match entry {
                        Ok(file) => file,
                        Err(e) => {
                            eprintln!("Skipped while scanning: {e}");
                            skipped += 1;
                            continue;
                        }
                    };
                    if !file.file_type().is_file() {
                        continue;
                    }
                    let path = file.into_path();
                    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                        continue;
                    };
                    if !system.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)) || path.to_str().is_none() {
                        continue;
                    }
                    let stem = path.file_stem().unwrap().to_string_lossy().replace('_', " ");
                    let (name, tags) = split_tags(&stem);
                    titles.push(Game {
                        name: natural_title(&name),
                        sort: sort_key(&name),
                        tags,
                        path,
                        system: i,
                    });
                }
            }
            if titles.is_empty() {
                continue;
            }
            // Versions of one game share a title. Add what tells them apart, and
            // fall back to the path for files that still look the same.
            relabel(&mut titles, |g, same| {
                let differs: Vec<_> = tags_of(g)
                    .filter(|t| !same.iter().all(|o| tags_of(o).any(|x| x == *t)))
                    .collect();
                match differs[..] {
                    [] => g.name.clone(),
                    _ => format!("{} ({})", g.name, differs.join(" · ")),
                }
            });
            relabel(&mut titles, |g, _| {
                let inside = bases.iter().find_map(|b| g.path.strip_prefix(b).ok());
                inside.unwrap_or(&g.path).display().to_string()
            });
            titles.sort_by_cached_key(|g| (g.sort.clone(), g.name.to_lowercase(), g.path.clone()));
            shelves.push(Shelf::new(&system.id, &system.name, titles));
        }
        Library { shelves, skipped }
    }
    fn emulator_for(&self, game: &Game) -> Option<&Emulator> {
        let id = self.systems[game.system].emulator.as_ref()?;
        self.emulators.iter().find(|e| e.id == *id)
    }
    pub fn play(&self, game: &Game, player_cores: Option<&Path>) -> Result<Command> {
        ensure!(game.path.is_file(), "Game is no longer available. Refresh the library.");
        let rom = game.path.canonicalize()?;
        let spec = &self.systems[game.system];
        let Some(emulator) = self.emulator_for(game) else {
            return Ok(Command::new(rom));
        };
        let mut cmd = emulator.base();
        let mut args = spec.play_args.iter();
        while let Some(arg) = args.next() {
            if arg == "-L" {
                let packaged = Path::new(args.next().context("Missing core after -L")?);
                // Recheck on each launch. RetroArch can install or remove a core
                // while the TV library stays open. Respect custom profile paths.
                let local = player_cores
                    .filter(|_| {
                        emulator.id == "retroarch" && packaged.parent() == Some(Path::new("/usr/lib/libretro"))
                    })
                    .and_then(|dir| packaged.file_name().map(|name| dir.join(name)))
                    .filter(|path| path.is_file());
                let core = local.as_deref().unwrap_or(packaged);
                ensure!(core.is_file(), "Missing core: {}", core.display());
                cmd.arg(arg).arg(core);
            } else if arg == "{rom}" {
                cmd.arg(&rom);
            } else {
                cmd.arg(arg);
            }
        }
        Ok(cmd)
    }
}
fn tags_of(g: &Game) -> impl Iterator<Item = &str> {
    g.tags.split(" · ").filter(|t| !t.is_empty())
}
/// Rename titles that look the same. `label` also gets all titles of its group.
fn relabel(titles: &mut [Game], label: impl Fn(&Game, &[&Game]) -> String) {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, g) in titles.iter().enumerate() {
        groups.entry(g.name.to_lowercase()).or_default().push(i);
    }
    for group in groups.into_values().filter(|g| g.len() > 1) {
        let same: Vec<&Game> = group.iter().map(|&i| &titles[i]).collect();
        let names: Vec<String> = same.iter().map(|g| label(g, &same)).collect();
        for (i, name) in group.into_iter().zip(names) {
            titles[i].name = name;
        }
    }
}
impl System {
    pub fn folders(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.folder).chain(&self.also)
    }
}
impl Emulator {
    fn base(&self) -> Command {
        let available = |s: &String| {
            Path::new(s).is_absolute() && Path::new(s).is_file()
                || std::env::var_os("PATH")
                    .is_some_and(|paths| std::env::split_paths(&paths).any(|p| p.join(s).is_file()))
        };
        let exe = std::iter::once(&self.program)
            .chain(&self.alternatives)
            .find(|s| available(s))
            .unwrap_or(&self.program);
        Command::new(exe)
    }
    pub fn setup(&self) -> Command {
        let mut cmd = self.base();
        cmd.args(&self.setup_args);
        cmd
    }
}
/// Add the mixed shelves and return to the last title of each one. `old` tells
/// where a list was, for when its selected title is gone.
pub fn restore(mut shelves: Vec<Shelf>, st: &State, old: &[Shelf]) -> (Vec<Shelf>, usize) {
    let all: HashMap<&Path, &Game> = shelves
        .iter()
        .flat_map(|s| &s.titles)
        .map(|g| (g.path.as_path(), g))
        .collect();
    let find = |p: &PathBuf| all.get(p.as_path()).map(|g| (*g).clone());
    let mut favorites: Vec<_> = st.favorites.iter().filter_map(find).collect();
    favorites.sort_by_cached_key(|g| (g.sort.clone(), g.system));
    let recent: Vec<_> = st.recent.iter().filter_map(find).collect();
    if !recent.is_empty() {
        shelves.insert(0, Shelf::new(RECENT, "Recently played", recent));
    }
    shelves.insert(0, Shelf::new(FAVORITES, "Favorites", favorites));
    let active = shelves
        .iter()
        .position(|s| s.id == st.system)
        .or_else(|| shelves.iter().position(|s| !s.is_mixed()))
        .unwrap_or(0);
    for s in &mut shelves {
        let last = st.positions.get(&s.id);
        let known = last.and_then(|last| s.titles.iter().position(|g| &g.path == last));
        let before = old.iter().find(|o| o.id == s.id).map_or(0, |o| o.pos);
        s.pos = known.unwrap_or(before.min(s.titles.len().saturating_sub(1)));
    }
    (shelves, active)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn load() -> Profiles {
        Profiles::load(Path::new("profiles")).unwrap()
    }
    #[test]
    fn setup_is_independent() {
        let p = load();
        assert!(p.emulators.len() >= 3);
        for e in &p.emulators {
            let c = e.setup();
            assert!(c.get_args().all(|s| s == "--menu"));
        }
    }
    #[test]
    fn retroarch_core_override_is_checked_at_launch() {
        let mut profiles = load();
        let tmp = std::env::temp_dir().join(format!("tv-core-test-{}", std::process::id()));
        fs::create_dir_all(&tmp).unwrap();
        let rom = tmp.join("Game file.nes");
        fs::write(&rom, []).unwrap();
        let game = Game {
            name: "Game".into(),
            sort: "game".into(),
            tags: String::new(),
            path: rom.clone(),
            system: profiles.systems.iter().position(|s| s.id == "nes").unwrap(),
        };
        let packaged = PathBuf::from(&profiles.systems[game.system].play_args[2]);
        let local = tmp.join(packaged.file_name().unwrap());
        fs::write(&local, []).unwrap();
        let cmd = profiles.play(&game, Some(&tmp)).unwrap();
        assert_eq!(cmd.get_args().nth(2).unwrap(), local);
        assert_eq!(cmd.get_args().last().unwrap(), rom.canonicalize().unwrap());
        let check_default = |result: Result<Command>| {
            if packaged.is_file() {
                assert_eq!(result.unwrap().get_args().nth(2).unwrap(), packaged);
            } else {
                assert!(result.is_err());
            }
        };
        check_default(profiles.play(&game, None));
        fs::remove_file(&local).unwrap();
        check_default(profiles.play(&game, Some(&tmp)));
        profiles.systems[game.system].play_args[2] = rom.display().to_string();
        let another = tmp.join("other");
        fs::create_dir(&another).unwrap();
        fs::write(another.join("Game file.nes"), []).unwrap();
        let cmd = profiles.play(&game, Some(&another)).unwrap();
        assert_eq!(cmd.get_args().nth(2).unwrap(), rom);
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn a_port_starts_by_itself() {
        let p = load();
        let tmp = std::env::temp_dir().join(format!("rustron-port-{}", std::process::id()));
        fs::create_dir_all(tmp.join("ports")).unwrap();
        let port = tmp.join("ports/Legend of Zelda, The - Ocarina of Time (Ship of Harkinian).sh");
        fs::write(&port, []).unwrap();
        let shelves = p.scan(&tmp, false).shelves;
        let game = &shelves[0].titles[0];
        assert_eq!(shelves[0].name, "PC Ports");
        assert_eq!(game.name, "The Legend of Zelda - Ocarina of Time");
        assert_eq!(game.tags, "Ship of Harkinian");
        let cmd = p.play(game, Some(&tmp)).unwrap();
        assert_eq!(cmd.get_program(), port.canonicalize().unwrap());
        assert_eq!(cmd.get_args().count(), 0);
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn scanner_and_game_argument() {
        let p = load();
        let tmp = std::env::temp_dir().join(format!("tv-console-test-{}", std::process::id()));
        let dir = tmp.join("gamecube/USA");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Two words (USA) & $foo.RVZ");
        fs::write(&path, []).unwrap();
        fs::write(dir.join(".hidden.rvz"), []).unwrap();
        fs::write(dir.join("manual.pdf"), []).unwrap();
        let shelves = p.scan(&tmp, false).shelves;
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].titles.len(), 1);
        let g = &shelves[0].titles[0];
        assert_eq!(g.name, "Two words (USA) & $foo");
        let cmd = p.play(g, None).unwrap();
        assert_eq!(cmd.get_args().last().unwrap(), path.canonicalize().unwrap());
        let mut st = State::default();
        st.favorites.insert(path);
        let (s, _) = restore(shelves, &st, &[]);
        assert_eq!(s[0].titles.len(), 1);
        fs::remove_dir_all(tmp).unwrap();
        assert!(p.play(&s[0].titles[0], None).is_err());
    }
    #[test]
    fn tags_leave_the_title() {
        let split = |s| {
            let (a, b) = split_tags(s);
            format!("{a}|{b}")
        };
        assert_eq!(split("Star Fox (USA) (Rev 2)"), "Star Fox|USA · Rev 2");
        assert_eq!(split("Contra (U) [!]"), "Contra|U · !");
        assert_eq!(split("(USA)"), "(USA)|");
        assert_eq!(split("Broken )"), "Broken )|");
        assert_eq!(split("Pokémon"), "Pokémon|");
    }
    #[test]
    fn one_bad_folder_keeps_the_library() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = std::env::temp_dir().join(format!("tv-scan-test-{}", std::process::id()));
        let nes = tmp.join("nes");
        fs::create_dir_all(nes.join("locked")).unwrap();
        for name in ["Contra (USA).nes", "Tetris (USA).nes", "Tetris (Japan).nes"] {
            fs::write(nes.join(name), []).unwrap();
        }
        fs::set_permissions(nes.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        let lib = load().scan(&tmp, false);
        // Root can read everything, so only the listing is certain there.
        assert!(lib.skipped <= 1);
        let names: Vec<_> = lib.shelves[0].titles.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Contra", "Tetris (Japan)", "Tetris (USA)"]);
        fs::set_permissions(nes.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn damaged_preferences_start_fresh() {
        let tmp = std::env::temp_dir().join(format!("tv-state-test-{}", std::process::id()));
        fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("state.toml");
        fs::write(&path, "favorites = [").unwrap();
        let (state, note) = State::load_or_reset(&path);
        assert!(state.favorites.is_empty() && note.is_some());
        assert!(tmp.join("state.damaged.toml").is_file() && !path.exists());
        state.store(&path).unwrap();
        assert!(State::load_or_reset(&path).1.is_none());
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn titles_read_and_sort_naturally() {
        let read = natural_title;
        assert_eq!(
            read("Legend of Zelda, The - A Link to the Past"),
            "The Legend of Zelda - A Link to the Past"
        );
        assert_eq!(read("Lion King, The"), "The Lion King");
        assert_eq!(read("Boy and His Blob, A - Trouble"), "A Boy and His Blob - Trouble");
        assert_eq!(read("Romance, Theater"), "Romance, Theater");
        assert_eq!(sort_key("Lion King, The"), "lion king");
        assert_eq!(sort_key("The Lion King"), "lion king");
        assert_eq!(sort_key("A.S.P. Air"), "a.s.p. air");
        assert_eq!(sort_key("A Way Out"), "a way out");
        assert!(sort_key("Mega Man 2") < sort_key("Mega Man 10"));
        assert!(sort_key("Mega Man") < sort_key("Mega Man 2"));
    }
    #[test]
    fn versions_show_only_what_differs() {
        let tmp = std::env::temp_dir().join(format!("tv-version-test-{}", std::process::id()));
        fs::create_dir_all(tmp.join("snes/Hacks")).unwrap();
        for name in [
            "Game, The (USA, Europe) (Rev 2) (SGB).sfc",
            "Game, The (USA, Europe) (SGB).sfc",
            "Twin (USA).sfc",
            "Hacks/Twin (USA).sfc",
        ] {
            fs::write(tmp.join("snes").join(name), []).unwrap();
        }
        let shelves = load().scan(&tmp, false).shelves;
        let names: Vec<_> = shelves[0].titles.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            names,
            ["The Game", "The Game (Rev 2)", "Hacks/Twin (USA).sfc", "Twin (USA).sfc"]
        );
        assert_eq!(shelves[0].titles[1].tags, "USA, Europe · Rev 2 · SGB");
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn a_system_can_live_inside_the_folder_of_another() {
        let tmp = std::env::temp_dir().join(format!("tv-nested-test-{}", std::process::id()));
        for name in [
            "gba/Golden Sun.zip",
            "gba/ROM Hacks/Sun.gba",
            "gba/Game Boy/Tetris.zip",
            "gba/Game Boy/ROM Hacks/Red.gb",
            "gb/Kirby.gb",
            "genesis/Game Gear/Shinobi.zip",
        ] {
            let path = tmp.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, []).unwrap();
        }
        let found: Vec<_> = load()
            .scan(&tmp, false)
            .shelves
            .iter()
            .map(|s| {
                (
                    s.id.clone(),
                    s.titles.iter().map(|g| g.name.clone()).collect::<Vec<_>>().join(","),
                )
            })
            .collect();
        let expect = [
            ("gb", "Kirby,Red,Tetris"),
            ("gba", "Golden Sun,Sun"),
            ("gamegear", "Shinobi"),
        ];
        assert_eq!(found, expect.map(|(a, b)| (a.to_owned(), b.to_owned())));
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn the_index_brings_back_the_same_library() {
        let p = load();
        let root = Path::new("/demo");
        let shelves = p.scan(root, true).shelves;
        let file = std::env::temp_dir().join(format!("rustron-index-{}", std::process::id()));
        index::save(&file, &p, root, &shelves).unwrap();
        let back = index::load(&file, &p, root).unwrap();
        let plain = |v: &[Shelf]| v.iter().map(|s| (s.id.clone(), s.titles.clone())).collect::<Vec<_>>();
        assert_eq!(plain(&back), plain(&shelves));
        // Another folder or a damaged file means starting from the scan.
        assert!(index::load(&file, &p, Path::new("/other")).is_none());
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, &text[..text.len() - 20]).unwrap();
        assert!(index::load(&file, &p, root).is_none_or(|v| v.len() <= shelves.len()));
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn favorites_come_along_from_tv_console() {
        let tmp = std::env::temp_dir().join(format!("rustron-adopt-{}", std::process::id()));
        fs::create_dir_all(tmp.join("tv-console")).unwrap();
        fs::write(
            tmp.join("tv-console/state.toml"),
            "favorites = [\"/a.nes\"]\naccent = 2\n",
        )
        .unwrap();
        let own = tmp.join("rustron-next/state.toml");
        let state = State::adopt(&own).unwrap();
        assert!(state.favorites.contains(Path::new("/a.nes")) && state.accent == 2);
        state.store(&own).unwrap();
        assert!(State::adopt(&own).is_none());
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn play_time_reads_naturally() {
        let text = |seconds, days: u64| {
            let last = 1_000_000_000;
            Stat {
                seconds,
                count: 1,
                last,
            }
            .text_at(last + days * 86400)
        };
        assert_eq!(text(30, 0), "");
        assert_eq!(text(1500, 0), "Played 25 min");
        assert_eq!(text(3600 * 3 + 1200, 1), "Played 3 h 20 min, last yesterday");
        assert_eq!(text(3600 * 40, 65), "Played 40 h, last 2 months ago");
    }
    #[test]
    fn recently_played_keeps_the_newest_first() {
        let shelves = load().scan(Path::new("/demo"), true).shelves;
        let paths: Vec<_> = shelves.iter().flat_map(|s| &s.titles).map(|g| g.path.clone()).collect();
        let mut st = State::default();
        for p in paths.iter().take(25).chain([&paths[10]]) {
            st.played(p);
        }
        st.played(Path::new("/gone"));
        let (s, active) = restore(shelves, &st, &[]);
        assert_eq!((s[1].id.as_str(), s[1].titles.len(), active), (RECENT, 19, 2));
        assert_eq!((&s[1].titles[0].path, &s[1].titles[1].path), (&paths[10], &paths[24]));
        let text = toml::to_string(&st).unwrap();
        assert_eq!(toml::from_str::<State>(&text).unwrap().recent, st.recent);
    }
    #[test]
    fn letters() {
        let game = |name: &str| Game {
            name: name.into(),
            sort: sort_key(name),
            tags: String::new(),
            path: name.into(),
            system: 0,
        };
        let mut s = Shelf {
            name: String::new(),
            id: String::new(),
            titles: ["1942", "Abadox", "Adventure", "Batman", "contra", "Castlevania"]
                .map(game)
                .into(),
            pos: 0,
            travel: Spring::default(),
        };
        let mut go = |from, forward, wrap| {
            s.pos = from;
            s.jump(forward, wrap)
        };
        assert_eq!(go(0, true, true), Some(1));
        assert_eq!(go(1, true, true), Some(3));
        assert_eq!(go(4, true, true), Some(0));
        assert_eq!(go(4, true, false), None);
        assert_eq!(go(5, false, true), Some(4));
        assert_eq!(go(3, false, true), Some(1));
        assert_eq!(go(0, false, true), Some(4));
        assert_eq!(go(0, false, false), None);
    }
}
