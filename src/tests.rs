use crate::{
    app::{self, App, Effect, Key, Page, Pane, Target},
    canvas::Canvas,
    gpu::Gpu,
    host::{Device, Network, Output, Response as Answer, Sound, Task, Topic},
    input::Input,
    library::{self, Profiles, State},
    settings::Row,
    terminal::Terminal,
    ui,
};
use anyhow::anyhow;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn net(ssid: &str, active: bool, saved: &[&str]) -> Network {
    Network {
        ssid: ssid.into(),
        security: "WPA2".into(),
        active,
        saved: saved.iter().map(|s| s.to_string()).collect(),
    }
}
fn device(label: &str, paired: bool, connected: bool) -> Device {
    Device {
        addr: format!("AA:22:33:44:55:{:02}", label.len()),
        label: label.into(),
        paired,
        connected,
    }
}
fn answer(a: &mut App, r: Answer) {
    let topic = match r {
        Answer::Joined(..) | Answer::Networks(_) => Topic::Wifi,
        Answer::Devices(_) => Topic::Bluetooth,
        _ => Topic::Sound,
    };
    a.heard(topic, a.stamp(topic), false, true, Ok(r));
}
/// Move to a row by its label.
fn pick(a: &mut App, label: &str) {
    a.row = a.menu().rows.iter().position(|e| e.label == label).unwrap();
}
fn choose(a: &mut App, label: &str) -> Effect {
    pick(a, label);
    a.handle(Key::Accept)
}
fn settings() -> App {
    let mut a = demo();
    a.demo = false;
    a.appliance = true;
    a.toggle_drawer();
    a.quiet.clear();
    a
}
/// Sample games, without the sample preferences.
fn demo() -> App {
    let profiles = Profiles::load(Path::new("profiles")).unwrap();
    let mut a = App::new(profiles, "/demo".into(), "state".into(), true, false).unwrap();
    a.state = State {
        system: "snes".into(),
        positions: a.state.positions.clone(),
        ..State::default()
    };
    a.state.positions.remove(library::RECENT);
    let own = a.shelves.iter().filter(|s| !s.is_mixed()).cloned().collect();
    a.load_shelves(own);
    a.moves.start.snap(0.);
    a
}
fn settle(a: &mut App) {
    for _ in 0..200 {
        a.update(1. / 60.);
    }
}
/// Press the left mouse button in the middle of something.
fn click(a: &mut App, target: Target) -> Effect {
    settle(a);
    let mut c = Canvas::new().unwrap();
    c.begin(1920, 1080);
    ui::draw(a, &mut c);
    let (x, y) = c
        .hits
        .middle(target)
        .unwrap_or_else(|| panic!("{target:?} is not on screen"));
    let hit = c.hits.hit(x, y).unwrap();
    assert_eq!(hit, target, "something else is in front");
    match a.point(hit) {
        Some(key) => a.handle(key),
        None => Effect::None,
    }
}
fn note(a: &App) -> Option<&str> {
    a.dialog.as_ref().filter(|_| a.asking).map(|d| d.text.as_str())
}
fn secret(a: &App) -> &app::Password {
    match &a.pane {
        Some(Pane::Password(p)) if a.pane_open => p,
        _ => panic!("no password screen"),
    }
}
/// Where the list is drawn, counted in rows from the first title.
fn drawn(a: &App) -> f64 {
    a.shelf().pos as f64 - a.shelf().travel.at
}
fn many(a: &mut App, n: usize) {
    let mut shelf = a.shelves[a.system].clone();
    let game = shelf.titles[0].clone();
    shelf.titles = (0..n)
        .map(|i| library::Game {
            name: format!("{} title {i}", (b'A' + (i * 26 / n) as u8) as char),
            sort: format!("{} title {i:03}", (b'a' + (i * 26 / n) as u8) as char),
            path: format!("/{i}").into(),
            ..game.clone()
        })
        .collect();
    a.shelves[a.system].pos = 0;
    a.load_shelves(vec![shelf]);
}
#[test]
fn fast_scrolling_never_skips() {
    // Presses every 45 ms, then irregular mashing, at 60 frames a second.
    let mut a = demo();
    many(&mut a, 500);
    a.handle(Key::Down);
    let (mut before, mut speed, mut presses) = (0., 0_f64, 1);
    for frame in 1..240 {
        if frame < 120 && frame % 3 == 0 || [130, 131, 133, 134, 140].contains(&frame) {
            a.handle(Key::Down);
            presses += 1;
        }
        a.update(1. / 60.);
        let now = drawn(&a);
        let step = now - before;
        assert!(step >= -1e-9, "moved backwards at frame {frame}");
        assert!(step < 1., "skipped a title at frame {frame}: {step}");
        assert!((step - speed).abs() < 0.35, "jerk at frame {frame}: {speed} to {step}");
        (before, speed) = (now, step);
    }
    assert_eq!(a.shelf().pos, presses);
    assert_eq!(drawn(&a), presses as f64);
}
#[test]
fn a_single_press_starts_gently() {
    let mut a = demo();
    many(&mut a, 50);
    a.handle(Key::Down);
    a.update(1. / 60.);
    assert!(drawn(&a) > 0. && drawn(&a) < 0.2);
}
#[test]
fn short_lists_run_back_instead_of_wrapping() {
    let mut a = demo();
    many(&mut a, 3);
    a.handle(Key::Up);
    assert_eq!(a.shelf().pos, 2);
    assert_eq!(drawn(&a), 0.);
    a.update(1. / 60.);
    assert!(drawn(&a) > 0.);
}
#[test]
fn remember_game_and_favorite() {
    let mut a = demo();
    a.handle(Key::Down);
    let name = a.current().unwrap().name.clone();
    a.handle(Key::Fav);
    assert!(a.is_favorite());
    a.handle(Key::Right);
    a.handle(Key::Left);
    assert_eq!(a.current().unwrap().name, name);
    let txt = toml::to_string(&a.state).unwrap();
    let state: library::State = toml::from_str(&txt).unwrap();
    let (s, i) = library::restore(a.profiles.scan(&a.root, true).shelves, &state, &[]);
    assert_eq!(s[i].titles[s[i].pos].name, name);
    assert_eq!(s[0].titles[0].name, name);
}
#[test]
fn empty_library_setup_and_return() {
    let mut a = demo();
    a.load_shelves(vec![]);
    for k in [Key::Menu, Key::Up, Key::Up, Key::Up, Key::Up, Key::Accept] {
        a.handle(k);
    }
    assert!(matches!(a.page, Page::Emulators));
    for expected in ["RetroArch", "Dolphin", "PCSX2"] {
        let Effect::Launch(name, cmd) = a.handle(Key::Accept) else {
            panic!()
        };
        assert_eq!(name, expected);
        assert!(cmd.get_args().all(|arg| arg == "--menu"));
        a.handle(Key::Down);
    }
    a.handle(Key::Back);
    assert!(matches!(a.page, Page::Main));
    assert_eq!(a.row, 5);
    a.handle(Key::Back);
    assert!(!a.drawer);
}
#[test]
fn open_terminal_from_empty_library() {
    let mut a = demo();
    a.demo = false;
    a.appliance = true;
    a.load_shelves(vec![]);
    for k in [Key::Menu, Key::Up, Key::Up, Key::Up] {
        a.handle(k);
    }
    assert_eq!(a.menu().rows[a.row].label, "Terminal");
    assert!(matches!(a.handle(Key::Right), Effect::None));
    assert!(matches!(a.handle(Key::Accept), Effect::None));
    assert!(a.in_terminal().is_some());
    // The buttons for leaving a game work here too.
    a.handle(Key::Leave);
    assert!(a.in_terminal().is_none());
    assert!(matches!(a.page, Page::Main));
    assert_eq!(a.menu().rows[a.row].label, "Terminal");
    a.handle(Key::Down);
    a.handle(Key::Down);
    a.handle(Key::Accept);
    assert!(matches!(a.page, Page::Power));
}
/// Wait for a program in the terminal while the menu goes on.
fn wait(a: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(a) {
        assert!(start.elapsed() < Duration::from_secs(10), "waited in vain: {what}");
        std::thread::sleep(Duration::from_millis(5));
        a.update(1. / 60.);
    }
}
#[test]
fn the_terminal_goes_on_while_it_is_closed() {
    let mut a = settings();
    a.pads.push(app::Pad {
        name: "Pad".into(),
        battery: None,
    });
    a.desktop = Some("wish".into());
    choose(&mut a, "Terminal");
    assert!(a.in_terminal().unwrap().keys, "a pad needs the keyboard on screen");
    // Not every shell reads what is typed before it is ready.
    a.terminal = Terminal::open(Some(Path::new("/bin/sh")), true).ok();
    a.type_text("exec sleep 60\r");
    wait(&mut a, "sleep runs", |a| a.job().as_deref() == Some("sleep"));
    a.handle(Key::Back);
    settle(&mut a);
    assert!(a.pane.is_none() && a.terminal.is_some());
    // Settings shows it, and the desktop does not end it by surprise.
    pick(&mut a, "Terminal");
    assert_eq!(a.menu().rows[a.row].value, "sleep");
    assert!(matches!(choose(&mut a, "Desktop"), Effect::None));
    assert!(note(&a).unwrap().starts_with("sleep is still running"));
    a.handle(Key::Accept);
    choose(&mut a, "Power");
    choose(&mut a, "Shut down");
    assert!(a.menu().note.starts_with("sleep is still running"));
    a.back_to(Page::Main);
    choose(&mut a, "Terminal");
    a.in_terminal().unwrap().signal(libc::SIGTERM);
    // With the shell, its screen goes away.
    wait(&mut a, "the shell ends", |a| a.terminal.is_none());
    assert!(!a.pane_open && a.drawer);
    assert!(matches!(choose(&mut a, "Desktop"), Effect::Desktop));
}
#[test]
fn the_desktop_is_offered_only_where_there_is_one() {
    let mut a = settings();
    assert!(a.menu().rows.iter().all(|e| e.id != Row::Desktop));
    a.desktop = Some("wish".into());
    assert!(matches!(choose(&mut a, "Desktop"), Effect::Desktop));
    // It sits next to the terminal, and Power is still in reach.
    assert_eq!(a.menu().rows[a.row - 1].label, "Terminal");
    choose(&mut a, "Power");
    assert!(matches!(a.page, Page::Power));
}
#[test]
fn saved_network_connects_and_forgetting_asks_first() {
    let mut a = settings();
    choose(&mut a, "Wi-Fi");
    let nets = vec![net("Work", true, &["x"]), net("Home", false, &["id"])];
    answer(&mut a, Answer::Networks(nets));
    choose(&mut a, "Home");
    assert!(!a.pane_open);
    assert!(matches!(choose(&mut a, "Connect"), Effect::Job(Task::Use(_), None)));
    assert!(matches!(choose(&mut a, "Forget this network"), Effect::None));
    assert_eq!(a.menu().rows[a.row].id, Row::Cancel);
    a.handle(Key::Accept);
    assert_eq!(a.menu().rows[a.row].id, Row::Forget);
    a.handle(Key::Accept);
    assert!(matches!(choose(&mut a, "Forget network"), Effect::Job(Task::Forget(n), None) if n.ssid == "Home"));
    a.finished(
        Topic::Wifi,
        Ok(Answer::Networks(vec![
            net("Work", true, &["x"]),
            net("Home", false, &[]),
        ])),
    );
    assert_eq!(
        (a.page.clone(), a.menu().rows[a.row].label.as_str()),
        (Page::Wifi, "Home")
    );
    choose(&mut a, "Work");
    choose(&mut a, "Forget this network");
    assert!(a.menu().note.contains("disconnects now"));
}
#[test]
fn lists_open_at_once_and_keep_the_selection() {
    let mut a = settings();
    a.heard(
        Topic::Wifi,
        0,
        true,
        true,
        Ok(Answer::Networks(vec![net("B", false, &[]), net("C", false, &[])])),
    );
    choose(&mut a, "Wi-Fi");
    assert!(!a.is_busy());
    assert_eq!(a.menu().rows[0].value, "Scanning…");
    pick(&mut a, "C");
    // Asking again while a search runs does not start another.
    a.quiet.clear();
    choose(&mut a, "Scan again");
    assert!(a.quiet.is_empty());
    pick(&mut a, "C");
    a.heard(
        Topic::Wifi,
        0,
        false,
        false,
        Ok(Answer::Networks(vec![
            net("A", true, &[]),
            net("B", false, &[]),
            net("C", false, &[]),
        ])),
    );
    assert_eq!(a.menu().rows[a.row].label, "C");
    assert_eq!(a.menu().rows[0].value, "Scanning…");
    answer(&mut a, Answer::Networks(vec![net("A", true, &[])]));
    assert_eq!((a.row, a.menu().rows[0].value.as_str()), (1, ""));
    a.handle(Key::Back);
    assert_eq!((a.page.clone(), a.menu().rows[0].value.as_str()), (Page::Main, "A"));
}
#[test]
fn an_older_search_cannot_undo_a_connection() {
    let mut a = settings();
    choose(&mut a, "Wi-Fi");
    let before = a.stamp(Topic::Wifi);
    a.finished(
        Topic::Wifi,
        Ok(Answer::Joined("New".into(), vec![net("New", true, &["id"])])),
    );
    a.heard(
        Topic::Wifi,
        before,
        false,
        true,
        Ok(Answer::Networks(vec![net("Old", true, &["id"])])),
    );
    assert_eq!(a.menu().rows[1].label, "New");
    assert_eq!(a.menu().rows[0].value, "");
}
#[test]
fn a_failed_search_explains_itself_on_its_page() {
    let mut a = settings();
    a.heard(Topic::Wifi, 0, true, true, Err(anyhow!("no adapter")));
    assert!(note(&a).is_none());
    choose(&mut a, "Wi-Fi");
    a.heard(Topic::Wifi, 0, false, true, Err(anyhow!("no adapter")));
    assert!(note(&a).is_none());
    assert_eq!(a.menu().note, "no adapter");
}
#[test]
fn volume_needs_one_press_per_step() {
    let mut a = settings();
    let sound = Sound {
        volume: 65,
        muted: false,
        outputs: ["TV", "Headset"]
            .map(|s| Output {
                name: s.into(),
                label: s.into(),
            })
            .into(),
        current: "TV".into(),
    };
    answer(&mut a, Answer::Sound(sound.clone()));
    choose(&mut a, "Display & audio");
    for _ in 0..3 {
        a.handle(Key::Right);
    }
    assert!(note(&a).is_none() && !a.is_busy());
    assert_eq!(a.menu().rows[a.row].value, "80%");
    assert!(matches!(a.quiet[..], [.., Task::Volume(80, false)]));
    a.handle(Key::Accept);
    assert_eq!(a.menu().rows[a.row].value, "Muted");
    // A reading from before the change does not move the bar back.
    a.heard(Topic::Sound, 0, true, true, Ok(Answer::Sound(sound)));
    a.handle(Key::Right);
    assert_eq!(a.menu().rows[a.row].value, "85%");
    for _ in 0..9 {
        a.handle(Key::Right);
    }
    assert_eq!(a.menu().rows[a.row].value, "100%");
    a.sound.as_mut().unwrap().volume = 63;
    a.handle(Key::Left);
    assert_eq!(a.menu().rows[a.row].value, "60%");
    // Halfway along the bar.
    click(&mut a, Target::Volume(50));
    assert_eq!(a.menu().rows[a.row].value, "50%");
    choose(&mut a, "Audio output");
    assert_eq!(a.menu().rows[a.row].value, "In use");
    choose(&mut a, "Headset");
    assert_eq!(a.menu().rows[a.row].value, "In use");
    assert!(matches!(a.quiet.last(), Some(Task::SetOutput(name)) if name == "Headset"));
}
#[test]
fn bluetooth_devices_can_be_disconnected_and_forgotten() {
    let mut a = settings();
    choose(&mut a, "Controllers");
    choose(&mut a, "Bluetooth devices");
    let found = vec![
        device("Pad", true, true),
        device("Speaker", true, false),
        device("Phone 2", false, false),
    ];
    answer(&mut a, Answer::Devices(found));
    assert!(matches!(choose(&mut a, "Phone 2"), Effect::Job(Task::Pair(_), None)));
    choose(&mut a, "Speaker");
    assert!(matches!(a.handle(Key::Accept), Effect::Job(Task::Connect(_), None)));
    a.handle(Key::Back);
    choose(&mut a, "Pad");
    assert!(matches!(a.handle(Key::Accept), Effect::Job(Task::Disconnect(_), None)));
    choose(&mut a, "Forget this device");
    assert!(matches!(choose(&mut a, "Forget device"), Effect::Job(Task::Remove(d), None) if d.label == "Pad"));
    a.finished(
        Topic::Bluetooth,
        Ok(Answer::Devices(vec![device("Speaker", true, false)])),
    );
    assert_eq!((a.page.clone(), a.row), (Page::Bluetooth, 1));
    a.handle(Key::Back);
    assert_eq!(a.menu().rows[a.row].id, Row::Bluetooth);
    assert_eq!(a.page, Page::Pads);
}
#[test]
fn power_asks_and_cancel_is_first() {
    let mut a = settings();
    choose(&mut a, "Power");
    choose(&mut a, "Shut down");
    assert!(matches!(a.handle(Key::Accept), Effect::None));
    assert_eq!((a.page.clone(), a.row), (Page::Power, 2));
    a.handle(Key::Accept);
    a.handle(Key::Down);
    assert!(matches!(
        a.handle(Key::Accept),
        Effect::Job(Task::Power("poweroff"), None)
    ));
}
#[test]
fn unfavoriting_stays_in_place() {
    let mut a = demo();
    for _ in 0..6 {
        a.handle(Key::Fav);
        a.handle(Key::Down);
    }
    a.system = 0;
    a.handle(Key::Down);
    a.handle(Key::Down);
    let next = a.shelf().titles[a.shelf().pos + 1].name.clone();
    let pos = a.shelf().pos;
    a.handle(Key::Fav);
    assert_eq!((a.shelf().pos, a.current().unwrap().name.clone()), (pos, next));
    assert_eq!(a.shelf().travel.at, 1.);
    // The last one hands over to the title before it.
    a.handle(Key::Down);
    a.handle(Key::Down);
    a.handle(Key::Fav);
    assert_eq!((a.shelf().pos, a.shelf().titles.len()), (3, 4));
    for _ in 0..4 {
        a.handle(Key::Fav);
    }
    assert!(a.shelf().titles.is_empty() && a.shelf().id == library::FAVORITES);
}
#[test]
fn a_started_game_leads_recently_played() {
    let mut a = demo();
    assert!(a.shelves.iter().all(|s| s.id != library::RECENT));
    let first = a.current().unwrap().path.clone();
    a.played();
    assert_eq!(a.current().unwrap().path, first);
    a.returned(None);
    assert_eq!(
        (a.current().unwrap().path.clone(), a.shelves[1].titles.len()),
        (first, 1)
    );
    a.handle(Key::Down);
    a.played();
    a.returned(None);
    a.system = 1;
    a.handle(Key::Down);
    let older = a.current().unwrap().path.clone();
    a.played();
    a.returned(None);
    assert_eq!((a.system, a.shelf().pos, &a.current().unwrap().path), (1, 0, &older));
    a.handle(Key::NextLetter);
    assert_eq!(a.shelf().pos, 0);
    // An emulator opened from Settings is not a game.
    a.toggle_drawer();
    a.played();
    assert_eq!(a.state.recent.len(), 2);
}
#[test]
fn a_rescan_says_what_changed() {
    let mut a = demo();
    let scan = |a: &App, drop: usize| {
        let mut lib = a.profiles.scan(&a.root, true);
        lib.shelves[0].titles.truncate(10 - drop);
        lib
    };
    for (drop, asked, said) in [
        (0, false, None),
        (0, true, Some("No new games")),
        (3, true, Some("3 games removed")),
        (2, true, Some("1 new game")),
        (0, true, Some("2 new games")),
    ] {
        let lib = scan(&a, drop);
        a.rescanned(lib, asked);
        assert_eq!(a.toast.as_ref().map(|t| t.0.as_str()), said);
        assert!(note(&a).is_none());
    }
    // It leaves by itself.
    a.toast.as_mut().unwrap().1 = Instant::now();
    for _ in 0..100 {
        a.update(1. / 60.);
    }
    assert!(a.toast.is_none());
}
#[test]
fn nothing_is_offered_before_the_first_scan() {
    let profiles = Profiles::load(Path::new("profiles")).unwrap();
    let mut a = App::new(profiles, "/none".into(), "/none/state".into(), false, true).unwrap();
    a.handle(Key::Accept);
    a.handle(Key::Down);
    assert!(!a.loaded && !a.drawer);
    a.load_shelves(vec![]);
    a.handle(Key::Accept);
    assert!(a.drawer);
}
#[test]
fn identical_pads_keep_their_selection() {
    let mut a = settings();
    choose(&mut a, "Bluetooth");
    let twin = |n: u8| Device {
        addr: format!("AA:22:33:44:55:0{n}"),
        ..device("Pad", true, false)
    };
    answer(&mut a, Answer::Devices(vec![twin(1), twin(2)]));
    a.row = 2;
    answer(&mut a, Answer::Devices(vec![twin(1), twin(2)]));
    assert_eq!(a.row, 2);
    answer(&mut a, Answer::Devices(vec![twin(2), twin(1)]));
    assert_eq!(a.row, 1);
}
#[test]
fn an_idle_menu_dims_and_then_turns_black() {
    let mut a = demo();
    let mut after = |secs: u64, dim: usize| {
        a.state.dim = dim;
        a.touched = Instant::now().checked_sub(Duration::from_secs(secs)).unwrap();
        for _ in 0..400 {
            a.update(1. / 60.);
        }
        (a.dimmed(), a.moves.sleep.at)
    };
    assert_eq!(after(0, 0), (false, 0.));
    assert_eq!(after(310, 0), (true, 0.8));
    assert_eq!(after(610, 0), (true, 1.));
    assert_eq!(after(310, 1), (false, 0.));
    assert_eq!(after(4000, 3), (false, 0.));
}
#[test]
fn a_crash_is_explained() {
    let log = "Launching X with retroarch\n[INFO] fine\n\u{1b}[31m[ERROR] [Content]: Failed to load content.\u{1b}[0m\n\
               qt.qpa.services: Failed to register\n/usr/bin/xdg-screensaver: line 9: xset: command not found\nbye\n";
    assert_eq!(app::reason(log).as_deref(), Some("Failed to load content."));
    assert_eq!(app::reason("Launching Error with x\nall good\n"), None);
    let mut a = demo();
    a.crashed("Contra", Duration::from_secs(2), Path::new("/none"));
    assert_eq!(note(&a), Some("Contra did not start\nThe emulator gave no reason."));
}
#[test]
fn preferences_change_in_place() {
    let mut a = settings();
    choose(&mut a, "Appearance");
    // From the first color back to "by system", and on again.
    a.handle(Key::Left);
    assert_eq!(a.menu().rows[0].value, "By system");
    a.handle(Key::Right);
    assert_eq!(a.menu().rows[0].value, "Mint");
    pick(&mut a, "Clock");
    a.handle(Key::Right);
    assert!(!a.state.hide_clock, "Right turns on, and it was on");
    a.handle(Key::Left);
    assert!(a.state.hide_clock);
    a.handle(Key::Accept);
    assert!(!a.state.hide_clock && a.drawer && a.page == Page::Looks);
}
#[test]
fn wifi_password_can_be_shown_and_tried_again() {
    let mut a = settings();
    choose(&mut a, "Wi-Fi");
    answer(&mut a, Answer::Networks(vec![net("Test", false, &[])]));
    choose(&mut a, "Test");
    a.type_text("Secret Mry! @23");
    assert!(!secret(&a).visible);
    a.handle(Key::View);
    assert!(secret(&a).visible);
    click(&mut a, Target::Cap(5, 3));
    assert!(!secret(&a).visible);
    a.handle(Key::View);
    let Effect::Job(Task::Join(_), Some(v)) = a.handle(Key::Submit) else {
        panic!()
    };
    assert_eq!(v, "Secret Mry! @23");
    assert!(!secret(&a).visible);
    a.wait_for("Connecting…");
    assert!(matches!(a.handle(Key::Back), Effect::None) && a.is_busy());
    a.finished(Topic::Wifi, Err(anyhow!("Failed")));
    assert_eq!(note(&a), Some("Failed"));
    a.handle(Key::Accept);
    assert_eq!(secret(&a).secret, v);
    let joined = Answer::Joined("Test".into(), vec![net("Test", true, &["id"])]);
    a.finished(Topic::Wifi, Ok(joined));
    assert!(!a.pane_open && note(&a).is_none());
    assert_eq!((a.page.clone(), a.row), (Page::Wifi, 1));
    settle(&mut a);
    assert!(a.pane.is_none(), "the password is forgotten");
}
#[test]
fn every_character_of_a_password_can_be_typed() {
    let mut p = app::Password::new(net("x", false, &[]));
    let mut a = demo();
    let mut all: Vec<String> = p.board.rows.concat();
    p.upper = true;
    a.pane = Some(Pane::Password(p));
    a.pane_open = true;
    a.handle(Key::Right);
    all.extend(secret(&a).board.rows.concat());
    for c in '!'..='~' {
        assert!(all.contains(&c.to_string()), "{c} is missing");
    }
}
#[test]
fn search_finds_and_starts_a_game_of_another_system() {
    let mut a = demo();
    a.demo = false;
    a.pads.push(app::Pad {
        name: "Pad".into(),
        battery: None,
    });
    a.handle(Key::View);
    // P, one row down and three to the right of A, G, M.
    for key in [Key::Down, Key::Down, Key::Right, Key::Right, Key::Right, Key::Accept] {
        a.handle(key);
    }
    assert_eq!(a.search().unwrap().text, "p");
    a.type_text("ikmin");
    assert_eq!(a.search().unwrap().found.len(), 2);
    a.handle(Key::NextLetter);
    a.handle(Key::Down);
    // The file does not exist, so it says so instead of starting.
    assert!(matches!(a.handle(Key::Accept), Effect::None));
    assert_eq!(a.current().unwrap().name, "Pikmin 2");
    assert_eq!(a.shelf().id, "gamecube");
    assert!(note(&a).unwrap().contains("no longer") && !a.pane_open);
}
#[test]
fn search_with_a_real_keyboard_needs_no_letters_on_screen() {
    let mut a = demo();
    a.handle(Key::View);
    assert!(a.typing());
    a.type_text("star");
    a.handle(Key::Down);
    let s = a.search().unwrap();
    assert_eq!((s.pos, s.found.len()), (1, 3));
    a.handle(Key::Fav);
    assert_eq!(
        (a.current().unwrap().name.as_str(), a.pane_open),
        ("Star Fox 64", false)
    );
    a.handle(Key::View);
    a.type_text("zzz");
    a.handle(Key::Submit);
    assert!(a.pane_open, "nothing to play");
    a.handle(Key::Back);
    assert!(!a.pane_open);
}
#[test]
fn holding_glides_evenly_and_letting_go_stops_softly() {
    let mut a = demo();
    many(&mut a, 500);
    a.state.silent = true;
    a.handle(Key::Down);
    let (mut before, mut speed) = (0., 0.);
    let mut fastest = 0_f64;
    for frame in 0..400 {
        a.glide = if (17..200).contains(&frame) { 1. } else { 0. };
        a.update(1. / 60.);
        let now = drawn(&a);
        let step = now - before;
        assert!(step >= -1e-6, "moved backwards at frame {frame}: {step}");
        assert!((step - speed).abs() < 0.13, "jerk at frame {frame}: {speed} to {step}");
        (before, speed) = (now, step);
        fastest = fastest.max(step);
    }
    assert!(fastest > 0.4 && fastest < 0.55, "{fastest}");
    assert_eq!(drawn(&a), a.shelf().pos as f64);
    assert!(a.shelf().pos > 40);
    // The place is remembered once it stops.
    let shelf = a.shelf();
    assert_eq!(a.state.positions[&shelf.id], shelf.titles[shelf.pos].path);
}
#[test]
fn gliding_covers_the_same_way_at_any_frame_rate() {
    let run = |fps: usize| {
        let mut a = demo();
        many(&mut a, 500);
        for _ in 0..fps {
            a.glide = 1.;
            a.update(1. / fps as f64);
        }
        drawn(&a)
    };
    assert!((run(60) - run(120)).abs() < 0.25, "{} {}", run(60), run(120));
}
#[test]
fn gliding_stops_at_the_ends_when_asked_to() {
    let mut a = demo();
    many(&mut a, 30);
    a.state.stop_at_ends = true;
    for _ in 0..300 {
        a.glide = 1.;
        a.update(1. / 60.);
        assert!(drawn(&a) <= 29.);
    }
    assert_eq!((a.shelf().pos, drawn(&a)), (29, 29.));
    // One more press gives way and comes back.
    a.glide = 0.;
    a.handle(Key::Down);
    a.update(1. / 60.);
    assert!(drawn(&a) > 29. && a.shelf().pos == 29);
    settle(&mut a);
    assert_eq!(drawn(&a), 29.);
}
#[test]
fn a_random_game_is_another_one_and_the_list_gets_there() {
    let mut a = demo();
    many(&mut a, 40);
    for _ in 0..20 {
        let before = a.shelf().pos;
        a.handle(Key::Surprise);
        assert_ne!(a.shelf().pos, before);
        let wanted = a.shelf().pos;
        a.update(1. / 60.);
        assert!(a.shelf().travel.at.abs() > 5.);
        for _ in 0..240 {
            a.update(1. / 60.);
        }
        assert_eq!(drawn(&a), wanted as f64);
    }
}
#[test]
fn play_time_is_counted() {
    let mut a = demo();
    let game = a.played().unwrap();
    a.launching = true;
    a.returned(Some((game.clone(), Duration::from_secs(1500))));
    a.returned(Some((game.clone(), Duration::from_secs(300))));
    assert_eq!((a.state.stats[&game].seconds, a.state.stats[&game].count), (1800, 2));
    assert!(!a.launching);
    a.toggle_drawer();
    assert!(a.played().is_none(), "an emulator opened from Settings is not a game");
}
#[test]
fn an_unchanged_library_does_not_disturb_anyone() {
    let mut a = demo();
    a.handle(Key::Down);
    a.update(1. / 60.);
    let at = drawn(&a);
    let lib = a.profiles.scan(&a.root, true);
    assert!(!a.rescanned(lib, false));
    assert_eq!(drawn(&a), at);
}
#[test]
fn a_note_waits_until_the_job_is_done() {
    let mut a = settings();
    a.wait_for("Pairing…");
    a.notify("Something else");
    assert_eq!(note(&a), Some("Pairing…"));
    a.finished(Topic::Bluetooth, Ok(Answer::Done));
    assert_eq!(note(&a), Some("Something else"));
}
#[test]
fn the_mouse_reaches_everything() {
    let mut a = demo();
    let pos = a.shelf().pos;
    click(&mut a, Target::Title(pos + 1));
    assert_eq!(a.shelf().pos, pos + 1);
    click(&mut a, Target::System(1));
    assert_eq!(a.shelf().id, "n64");
    a.state.inset = true;
    click(&mut a, Target::Button(Key::Menu));
    assert!(a.drawer);
    click(&mut a, Target::Row(4));
    assert_eq!(a.page, Page::Looks);
    a.notify("Notice");
    click(&mut a, Target::Button(Key::Accept));
    assert!(note(&a).is_none() && a.page == Page::Looks);
    settle(&mut a);
    click(&mut a, Target::Button(Key::Back));
    assert_eq!(a.page, Page::Main);
    click(&mut a, Target::Button(Key::Back));
    click(&mut a, Target::Button(Key::View));
    a.type_text("star");
    click(&mut a, Target::Found(1));
    assert_eq!(a.current().unwrap().name, "Star Fox 64");
}
#[test]
fn every_page_draws_without_answers_from_the_system() {
    let mut a = settings();
    (a.wifi, a.devices, a.sound) = (None, None, None);
    let mut c = Canvas::new().unwrap();
    for label in [
        "Wi-Fi",
        "Bluetooth",
        "Controllers",
        "Display & audio",
        "Appearance",
        "Emulators",
        "About",
        "Power",
    ] {
        choose(&mut a, label);
        for key in [Key::Right, Key::Left, Key::Up, Key::Down] {
            a.update(1. / 60.);
            c.begin(1280, 720);
            ui::draw(&a, &mut c);
            a.handle(key);
            if a.page == Page::Main {
                choose(&mut a, label);
            }
        }
        while a.page != Page::Main {
            a.handle(Key::Back);
        }
        assert!(a.drawer);
    }
}
/// The left and right edges of a title while it moves, from what is sent to the
/// graphics chip.
#[test]
fn long_titles_do_not_shake() {
    let long = "The Legend of the Mystical Ninja and the Quest for Another Wonderfully Long Cartridge Label - Special Edition";
    for len in [20, 34, 40, 46, 52, 60, 75, 108] {
        let mut a = demo();
        many(&mut a, 30);
        a.state.hide_position = true;
        a.state.hide_glow = true;
        let system = a.system;
        a.shelves[system].titles[1].name = long[..len].trim().into();
        a.handle(Key::Down);
        let mut c = Canvas::new().unwrap();
        let mut last: Option<(f32, f32)> = None;
        while a.shelf().travel.at != 0. {
            a.update(1. / 120.);
            c.begin(1920, 1080);
            ui::draw(&a, &mut c);
            // The title is the widest line. All letters of a line have one size.
            let mut lines: std::collections::HashMap<u32, (f32, f32)> = Default::default();
            for s in c.layers[0].iter().filter(|s| s.id[0] == 1) {
                let line = lines.entry(s.b[1].to_bits()).or_insert((f32::MAX, 0.));
                *line = (line.0.min(s.rect[0]), line.1.max(s.rect[0] + s.rect[2]));
            }
            let (l, r) = lines
                .into_values()
                .filter(|(l, r)| ((l + r) / 2. - 960.).abs() < 30.)
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
                .unwrap();
            if a.shelf().travel.at > 0.45 {
                continue;
            }
            assert!(((l + r) / 2. - 960.).abs() < 6., "a {len} letter title is off center");
            if let Some((left, right)) = last {
                let (dl, dr) = (l - left, r - right);
                assert!(dl <= 0.05 && dr >= -0.05, "a {len} letter title shakes: {dl} {dr}");
            }
            last = Some((l, r));
        }
        assert!(last.is_some());
    }
}
/// Needs a graphics chip or the software Vulkan driver. Skipped without either.
fn gpu() -> Option<(sdl3::VideoSubsystem, Gpu)> {
    sdl3::hint::set("SDL_VIDEO_DRIVER", "offscreen");
    let video = sdl3::init().ok()?.video().ok()?;
    let [r, g, b, _] = ui::BACK.0;
    let gpu = Gpu::new(None, [r, g, b]).map_err(|e| eprintln!("Skipped: {e}")).ok()?;
    Some((video, gpu))
}
#[test]
fn the_chip_draws_what_was_asked_for() {
    let Some((_video, mut gpu)) = gpu() else { return };
    let mut c = Canvas::new().unwrap();
    c.begin(640, 360);
    let white = crate::canvas::Ink::hex(0xffffff);
    c.rect(100., 100., 200., 100., 0., white);
    c.text("H", 900., 360., crate::canvas::Type::new(400., 1.).center(), white);
    let shot = gpu.capture(&c, Default::default()).unwrap();
    let at = |x: usize, y: usize| shot[(y * 640 + x) * 3];
    assert_eq!((at(100, 75), at(40, 75), at(160, 75)), (255, 14, 14));
    // Both stems and the bar of the H, and the gaps above and below the bar.
    let row = |y: usize| (320..620).filter(|x| at(*x, y) > 128).count();
    assert!(row(180) > row(140) + 40, "{} {}", row(180), row(140));
    assert_eq!(at(450, 140), 14);
    assert_eq!(at(450, 180), 255);
    // Behind a dialog the same picture is dark and soft.
    let veil = crate::gpu::Veil { blur: 1., dark: 0.5 };
    let shot = gpu.capture(&c, veil).unwrap();
    let at = |x: usize, y: usize| shot[(y * 640 + x) * 3];
    assert!((120..135).contains(&at(100, 75)) && (10..120).contains(&at(49, 75)));
}
/// SDL wants one thread for itself, so tests/check runs this one alone.
#[test]
#[ignore]
fn a_pad_drives_the_terminal() {
    use sdl3::{gamepad::Button, sys::joystick::*};
    sdl3::hint::set("SDL_VIDEO_DRIVER", "offscreen");
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    let sdl = sdl3::init().unwrap();
    let mut input = Input::new(sdl.gamepad().unwrap());
    let mut events = sdl.event_pump().unwrap();
    // SAFETY: SDL copies the description, and the pad stays open until the end.
    let pad = unsafe {
        let mut desc: SDL_VirtualJoystickDesc = std::mem::zeroed();
        desc.version = size_of::<SDL_VirtualJoystickDesc>() as u32;
        desc.r#type = SDL_JOYSTICK_TYPE_GAMEPAD.0 as u16;
        (desc.naxes, desc.nbuttons) = (6, 15);
        (desc.axis_mask, desc.button_mask) = (0x3f, 0x7fff);
        SDL_OpenJoystick(SDL_AttachVirtualJoystick(&desc))
    };
    assert!(!pad.is_null());
    let axis = |axis, value| unsafe { assert!(SDL_SetJoystickVirtualAxis(pad, axis, value)) };
    let button = |b: Button, down| unsafe { assert!(SDL_SetJoystickVirtualButton(pad, b as i32, down)) };
    // Triggers that nobody touches.
    for trigger in [4, 5] {
        axis(trigger, i16::MIN);
    }
    let mut a = settings();
    a.terminal = Terminal::open(Some(Path::new("/bin/sh")), true).ok();
    let mut run = |a: &mut App, ms: u64| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            input.refresh(a, false).unwrap();
            for event in events.poll_iter() {
                input.event(event, a, &Default::default(), (1., 1.));
            }
            input.repeat(Instant::now(), a);
            for key in std::mem::take(&mut input.keys) {
                a.handle(key);
            }
            a.update(1. / 60.);
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    // The line the cursor is in.
    let line = |a: &App| {
        let screen = a.terminal.as_ref().unwrap().screen.lock();
        let cells = &screen.grid()[screen.grid().cursor.point.line];
        let text: String = cells.into_iter().map(|c| c.c).collect();
        text.trim_end().to_owned()
    };
    run(&mut a, 200);
    assert_eq!(a.pads.len(), 1);
    choose(&mut a, "Terminal");
    let empty = line(&a);
    let press = |a: &mut App, run: &mut dyn FnMut(&mut App, u64), b, ms| {
        button(b, true);
        run(a, ms);
        button(b, false);
        run(a, 60);
    };
    // One letter, although the button is held.
    press(&mut a, &mut run, Button::South, 600);
    assert_eq!(line(&a), format!("{empty} g"));
    // Holding X deletes on and on.
    a.type_text("abcdef");
    press(&mut a, &mut run, Button::West, 1300);
    assert_eq!(line(&a), empty);
    // Shift is on after one press, however long, and off after the letter.
    press(&mut a, &mut run, Button::LeftShoulder, 600);
    assert!(a.terminal.as_ref().unwrap().mods.shift);
    press(&mut a, &mut run, Button::DPadRight, 40);
    press(&mut a, &mut run, Button::South, 40);
    assert_eq!(line(&a), format!("{empty} H"));
    press(&mut a, &mut run, Button::West, 40);
    // Menu runs the command, and the right stick brings it back.
    a.type_text("seq 1 60");
    press(&mut a, &mut run, Button::Start, 200);
    axis(3, -32000);
    run(&mut a, 60);
    axis(3, 0);
    run(&mut a, 100);
    assert_eq!(line(&a), format!("{empty} seq 1 60"));
    // The left trigger looks at older lines.
    axis(4, i16::MAX);
    run(&mut a, 700);
    axis(4, i16::MIN);
    run(&mut a, 60);
    let older = |a: &App| a.terminal.as_ref().unwrap().screen.lock().grid().display_offset();
    assert!(older(&a) > 9, "{}", older(&a));
    // The exit buttons leave, and do not run what is typed.
    let four = [Button::LeftShoulder, Button::RightShoulder, Button::Back, Button::Start];
    for b in four {
        button(b, true);
        run(&mut a, 30);
    }
    assert!(!a.pane_open && a.drawer);
    for b in four {
        button(b, false);
    }
    run(&mut a, 60);
    assert!(line(&a).ends_with("seq 1 60"), "{}", line(&a));
    // So does B.
    choose(&mut a, "Terminal");
    press(&mut a, &mut run, Button::East, 40);
    assert!(!a.pane_open && a.drawer);
    unsafe { SDL_CloseJoystick(pad) };
}
/// Timing depends on the machine, so run this by hand:
/// cargo test --release draw_speed -- --ignored --nocapture
#[test]
#[ignore]
fn draw_speed() {
    let (_video, mut gpu) = gpu().unwrap();
    let mut c = Canvas::new().unwrap();
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        println!("{w}x{h}");
        for (label, key, every) in [
            ("browse", Key::Down, 6),
            ("glide", Key::Back, 1000),
            ("letters", Key::NextLetter, 12),
            ("systems", Key::Right, 15),
            ("settings", Key::Menu, 20),
            ("search", Key::View, 20),
        ] {
            let mut a = demo();
            if label != "systems" {
                many(&mut a, 500);
            }
            let (mut cpu, mut all) = (vec![], vec![]);
            for i in 0..300 {
                if i % every == 0 {
                    a.handle(key);
                }
                a.glide = if label == "glide" { 1. } else { 0. };
                let start = Instant::now();
                a.update(1. / 60.);
                c.begin(w, h);
                let veil = ui::draw(&a, &mut c);
                cpu.push(start.elapsed().as_secs_f64() * 1000.);
                gpu.time(&c, veil).unwrap();
                all.push(start.elapsed().as_secs_f64() * 1000.);
            }
            let sorted = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                format!("median {:.2}, p95 {:.2}, most {:.2}", v[150], v[285], v[299])
            };
            println!(
                "  {label:9} processor: {}   with graphics: {}",
                sorted(&mut cpu),
                sorted(&mut all)
            );
        }
    }
}
