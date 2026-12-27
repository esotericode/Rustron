//! The window and the loop that keeps everything going. While something moves:
//! wait for the screen, take the newest input, move, draw. Otherwise: sleep.
use crate::{
    app::{App, Effect, Key},
    canvas::Canvas,
    game::{Exit, Running},
    gpu::Gpu,
    host,
    input::Input,
    library::index,
    motion::Pacer,
    sound::{Blip, Sounds},
    ui,
    work::{Answer, Work},
};
use anyhow::Result;
use sdl3::{
    event::{Event, WindowEvent},
    keyboard::Keycode,
    video::Window,
};
use std::{
    thread,
    time::{Duration, Instant},
};

/// How evenly frames arrive, for the frame meter.
#[derive(Default)]
struct Meter {
    last: Option<Instant>,
    gaps: Vec<f64>,
    work: Vec<f64>,
}
impl Meter {
    fn frame(&mut self, start: Instant, moving: bool) {
        let gap = self.last.replace(start).map(|l| (start - l).as_secs_f64() * 1000.);
        if moving && let Some(gap) = gap {
            self.gaps.push(gap);
        }
        self.work.push(start.elapsed().as_secs_f64() * 1000.);
    }
    fn text(&mut self) -> Option<String> {
        if self.gaps.len() < 120 {
            return None;
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let most = |v: &[f64]| v.iter().fold(0_f64, |a, b| a.max(*b));
        let text = format!(
            "{:.1} fps   longest frame {:.1} ms   work {:.2} ms, most {:.2}",
            1000. / mean(&self.gaps),
            most(&self.gaps),
            mean(&self.work),
            most(&self.work)
        );
        self.gaps.clear();
        self.work.clear();
        Some(text)
    }
}
struct Shell {
    app: App,
    canvas: Canvas,
    gpu: Gpu,
    window: Window,
    input: Input,
    work: Work,
    sounds: Sounds,
    pacer: Pacer,
    meter: Meter,
    game: Option<Running>,
    /// The window in use is ours.
    focused: bool,
    /// A program from the terminal is in front, and its exit buttons.
    aside: Option<Exit>,
    /// The user asked for the scan that is running.
    asked: bool,
    full: bool,
    minute: i64,
}
/// Run until the user quits. For tests, `frames` ends it early and `script`
/// holds keys to press on the way.
pub fn run(app: App, full: bool, frames: Option<u32>, script: Vec<Key>) -> Result<()> {
    // Notice the exit buttons while an emulator has the focus.
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    sdl3::hint::set("SDL_APP_NAME", "Rustron Next");
    let start = Instant::now();
    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let mut window = video.window("Rustron Next", 1280, 720);
    window.position_centered().resizable().high_pixel_density();
    if full {
        window.fullscreen();
    }
    let mut window = window.build()?;
    window.set_minimum_size(640, 360)?;
    let [r, g, b, _] = ui::BACK.0;
    let gpu = Gpu::new(Some(&window), [r, g, b])?;
    let pacer = Pacer::new(gpu.refresh());
    let mut shell = Shell {
        canvas: Canvas::new()?,
        input: Input::new(sdl.gamepad()?),
        work: Work::new(),
        sounds: Sounds::new(sdl.audio()?),
        meter: Meter::default(),
        game: None,
        focused: true,
        aside: None,
        asked: false,
        minute: -1,
        app,
        gpu,
        window,
        pacer,
        full,
    };
    sdl.mouse().show_cursor(false);
    let mut cursor = false;
    let text = video.text_input();
    let mut events = sdl.event_pump()?;
    if !shell.app.demo {
        shell.work.scan(&shell.app);
    }
    let mut moving = true;
    let mut wait = Duration::ZERO;
    let mut drawn = 0;
    let mut script = script.into_iter();
    loop {
        if shell.step_aside(Instant::now())? {
            for event in events.poll_iter() {
                shell.event(event)?;
            }
            thread::sleep(Duration::from_millis(60));
            (moving, wait) = (false, Duration::ZERO);
            continue;
        }
        // The screen sets the pace. Input is read after the wait, so that a
        // press is on screen with the very next frame.
        let mut frame = if moving { shell.gpu.acquire()? } else { None };
        if moving && frame.is_none() {
            thread::sleep(Duration::from_millis(8));
        }
        let first = if moving { None } else { events.wait_event_timeout(wait) };
        let now = Instant::now();
        if !moving {
            shell.pacer.rest();
        }
        let dt = shell.pacer.step(now);
        for event in first.into_iter().chain(events.poll_iter()) {
            if !shell.event(event)? {
                shell.app.save();
                return Ok(());
            }
        }
        let playing = shell.play(now)?;
        if shell.game.as_ref().is_some_and(|g| g.hidden) {
            // Pads report hundreds of times a second during play. Look at
            // their state now and then instead of waking for every report.
            thread::sleep(Duration::from_millis(60));
            (moving, wait) = (false, Duration::ZERO);
            continue;
        }
        if frames.is_some() && !playing && drawn % 30 == 29 {
            shell.input.keys.extend(script.next());
        }
        let held = if playing {
            None
        } else {
            shell.input.repeat(now, &mut shell.app)
        };
        if !shell.act()? {
            shell.app.save();
            return Ok(());
        }
        if shell.input.cursor != cursor {
            cursor = shell.input.cursor;
            sdl.mouse().show_cursor(cursor);
        }
        if shell.app.typing() != text.is_active(&shell.window) {
            if shell.app.typing() {
                text.start(&shell.window);
            } else {
                text.stop(&shell.window);
            }
        }
        if shell.sounds.idle_in().is_some_and(|t| t.is_zero()) {
            shell.sounds.rest();
        }
        shell.tell_time();
        shell.app.save_soon();
        shell.app.update(dt);
        for blip in std::mem::take(&mut shell.app.blips) {
            shell.sounds.play(blip);
        }
        let was_moving = moving;
        moving = std::mem::take(&mut shell.app.dirty);
        if moving || frame.is_some() {
            if frame.is_none() {
                frame = shell.gpu.acquire()?;
            }
            if let Some(frame) = frame {
                shell.canvas.begin(frame.w, frame.h);
                let veil = ui::draw(&shell.app, &mut shell.canvas);
                shell.gpu.present(frame, &shell.canvas, veil)?;
                shell.meter.frame(now, was_moving);
                if drawn == 0 {
                    eprintln!("First frame after {} ms.", start.elapsed().as_millis());
                }
                drawn += u32::from(!playing);
            }
            if shell.app.state.meter
                && let Some(text) = shell.meter.text()
            {
                shell.app.meter = text;
            }
            if frames.is_some_and(|n| drawn >= n) {
                eprintln!("{}", shell.meter.text().unwrap_or(shell.app.meter));
                return Ok(());
            }
        }
        // A test with a set number of frames never rests.
        moving |= frames.is_some() && !playing;
        wait = shell.sleep(held, playing);
    }
}
impl Shell {
    /// Returns false to quit.
    fn event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::CloseRequested,
                ..
            } => return Ok(self.game.is_some()),
            Event::Window { win_event, .. } => {
                match win_event {
                    WindowEvent::FocusGained => self.focused = true,
                    WindowEvent::FocusLost => self.focused = false,
                    _ => {}
                }
                if matches!(
                    win_event,
                    WindowEvent::FocusLost | WindowEvent::Hidden | WindowEvent::Minimized
                ) {
                    self.input.forget();
                    if let Some(p) = self.app.password() {
                        p.hide();
                    }
                    if let Some(game) = &mut self.game {
                        game.covered |= matches!(win_event, WindowEvent::FocusLost);
                    }
                }
                self.app.dirty = true;
                return Ok(true);
            }
            Event::KeyDown {
                keycode: Some(Keycode::F10),
                ..
            } if !self.app.appliance && self.game.is_none() && self.app.in_terminal().is_none() => {
                return Ok(false);
            }
            Event::KeyDown {
                keycode: Some(Keycode::F11),
                repeat: false,
                ..
            } => {
                self.full = !self.full;
                self.window.set_fullscreen(self.full)?;
                return Ok(true);
            }
            _ => {}
        }
        if self.game.is_none() && self.aside.is_none() {
            let (w, h) = self.window.size();
            let scale = (
                self.canvas.size.0 / w.max(1) as f64,
                self.canvas.size.1 / h.max(1) as f64,
            );
            self.input.event(event, &mut self.app, &self.canvas.hits, scale);
        } else if matches!(event, Event::GamepadAdded { .. } | Event::GamepadRemoved { .. }) {
            self.input.changed = true;
        }
        Ok(true)
    }
    /// A program from the terminal has a window of its own in front of the menu.
    /// Leave the machine and the pads to it, as for a game.
    fn step_aside(&mut self, now: Instant) -> Result<bool> {
        let covered = !self.focused && self.full && self.game.is_none();
        if let Some(job) = covered.then(|| self.app.job()).flatten() {
            let exit = self.aside.get_or_insert_with(|| {
                eprintln!("{job} has a window in front. The menu waits.");
                self.gpu.leave();
                self.sounds.rest();
                Exit::default()
            });
            if let Some(signal) = exit.signal(self.input.exit_held(), now)
                && let Some(terminal) = &self.app.terminal
            {
                terminal.signal(signal);
            }
            return Ok(true);
        }
        if self.aside.take().is_some() {
            eprintln!("The menu is back.");
            self.gpu.enter()?;
            self.input.block(now, Duration::from_millis(350));
            self.app.touch();
            self.app.dirty = true;
        }
        Ok(false)
    }
    /// Look after the running emulator. Returns whether there is one.
    fn play(&mut self, now: Instant) -> Result<bool> {
        if self.input.refresh(&mut self.app, self.game.is_some())?
            && self.app.appliance
            && let Some(pad) = self.app.pads.first()
            && let Err(e) = host::seed_dolphin(&pad.name)
        {
            eprintln!("Dolphin profile: {e}");
        }
        let Some(game) = &mut self.game else {
            return Ok(false);
        };
        if game.ended(&mut self.app)? {
            self.game = None;
            self.window.show();
            self.window.raise();
            self.gpu.enter()?;
            // Play time must not depend on what the screen does next.
            self.app.save();
            self.input.changed = true;
            self.input.block(now, Duration::from_millis(350));
            self.app.dirty = true;
            return Ok(false);
        }
        game.watch_exit(self.input.exit_held(), now);
        if !game.hidden && game.can_hide(now) {
            game.hidden = true;
            eprintln!("{} is in front: {}. The menu is hidden.", game.name, game.covered);
            // Leave the machine to the game.
            self.gpu.leave();
            self.window.hide();
            self.sounds.rest();
        }
        Ok(true)
    }
    /// Handle answers and keys. Returns false to quit.
    fn act(&mut self) -> Result<bool> {
        while let Some(answer) = self.work.next() {
            match answer {
                Answer::Scanned(library) => {
                    if self.app.rescanned(library, std::mem::take(&mut self.asked)) && !self.app.demo {
                        let path = self.app.state_path.with_file_name("library.index");
                        let (profiles, root) = (&self.app.profiles, &self.app.root);
                        if let Err(e) = index::save(&path, profiles, root, &self.app.shelves) {
                            eprintln!("Library index: {e:#}");
                        }
                    }
                }
                Answer::Finished(topic, answer) => self.app.finished(topic, answer),
                Answer::Background {
                    topic,
                    stamp,
                    peek,
                    last,
                    answer,
                } => self.app.heard(topic, stamp, peek, last, answer),
            }
        }
        for key in std::mem::take(&mut self.input.keys) {
            match self.app.handle(key) {
                Effect::None => {}
                Effect::Quit => return Ok(false),
                Effect::Desktop => {
                    // The session looks for this file once the menu is gone.
                    let Some(file) = &self.app.desktop else { continue };
                    match std::fs::write(file, "") {
                        Ok(()) => return Ok(false),
                        Err(e) => self.app.notify(format!("The desktop cannot start\n{e}")),
                    }
                }
                Effect::Scan => {
                    self.asked = true;
                    self.app.say("Looking for games…");
                    self.work.scan(&self.app);
                }
                Effect::Job(..) if self.app.demo => {
                    self.app.notify("Hardware controls are disabled in demo mode.")
                }
                Effect::Job(job, pass) => {
                    self.app.wait_for(job.waiting().unwrap_or("One moment…"));
                    self.work.job(job, pass);
                }
                Effect::Launch(..) if self.app.demo => self
                    .app
                    .notify("Demo mode. Start normally to open installed emulators."),
                Effect::Launch(name, command) => {
                    match Running::start(&mut self.app, &name, command) {
                        Ok(mut game) => {
                            game.game = self.app.played();
                            self.game = Some(game);
                            self.app.launching = true;
                            self.app.blip(Blip::Launch);
                        }
                        Err(e) => self.app.notify(format!("{e:#}")),
                    }
                    break;
                }
            }
        }
        self.work.start(&mut self.app);
        Ok(true)
    }
    /// Keep the clock right. A console without a time zone shows none.
    fn tell_time(&mut self) {
        // SAFETY: localtime_r only writes to the struct it is given.
        let (minute, text) = unsafe {
            let now = libc::time(std::ptr::null_mut());
            if now / 60 == self.minute {
                return;
            }
            let mut t: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&now, &mut t).is_null() || t.tm_zone.is_null() {
                return;
            }
            let zone = std::ffi::CStr::from_ptr(t.tm_zone).to_bytes();
            let known = zone != b"UTC" || self.app.demo;
            (
                now / 60,
                if known {
                    time_text(t.tm_hour, t.tm_min, half_day())
                } else {
                    String::new()
                },
            )
        };
        self.minute = minute;
        self.app.clock = text;
        self.app.dirty = true;
    }
    /// How long nothing will change if nobody presses anything.
    fn sleep(&self, held: Option<Duration>, playing: bool) -> Duration {
        let mut time = self.app.next_change();
        if playing {
            time = time.min(Duration::from_millis(25));
        }
        if self.work.is_waiting() {
            // The answer wakes us. This is only a safety net.
            time = time.min(Duration::from_millis(500));
        }
        if self.app.drawer && !self.input.pads.is_empty() {
            time = time.min(Duration::from_secs(3));
        }
        let second = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() % 60);
        time = time.min(Duration::from_secs(60 - second));
        for soon in [held, self.sounds.idle_in()].into_iter().flatten() {
            time = time.min(soon);
        }
        time
    }
}
fn time_text(hour: i32, minute: i32, half_day: bool) -> String {
    if half_day {
        let part = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02} {part}", (hour + 11) % 12 + 1)
    } else {
        format!("{hour}:{minute:02}")
    }
}
/// Whether people here write 9:41 PM instead of 21:41.
fn half_day() -> bool {
    let set = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let place = set("LC_ALL").or_else(|| set("LC_TIME")).or_else(|| set("LANG"));
    place.is_some_and(|p| {
        ["en_US", "en_CA", "en_AU", "en_PH", "en_IN"]
            .iter()
            .any(|h| p.starts_with(h))
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times_read_as_people_write_them() {
        assert_eq!(time_text(0, 5, true), "12:05 AM");
        assert_eq!(time_text(12, 0, true), "12:00 PM");
        assert_eq!(time_text(21, 41, true), "9:41 PM");
        assert_eq!(time_text(21, 41, false), "21:41");
    }
}
