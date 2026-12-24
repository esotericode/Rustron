//! A running emulator, from its start to the return to the menu.
use crate::app::App;
use anyhow::{Context, Result};
use std::{
    fs,
    io::Write,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub struct Running {
    child: Child,
    pub name: String,
    /// Where its messages went. None for the terminal, which may end as it likes.
    log: Option<PathBuf>,
    /// The game that is played. None for a tool or an emulator on its own.
    pub game: Option<PathBuf>,
    /// Another window is in front of the menu.
    pub covered: bool,
    /// The menu window is gone.
    pub hidden: bool,
    since: Instant,
    held: Option<Instant>,
    asked: Option<Instant>,
}
impl Running {
    pub fn start(a: &mut App, name: &str, mut command: Command) -> Result<Self> {
        a.save();
        let parent = a.state_path.parent().unwrap_or(Path::new("."));
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
        // Opening a shell to diagnose an emulator must preserve the emulator log.
        let shell = command.get_program() == "xterm";
        let path = parent.join(if shell { "terminal.log" } else { "last-launch.log" });
        let mut log = fs::File::create(&path)?;
        let program = command.get_program().to_string_lossy().to_string();
        writeln!(log, "Launching {name} with {program}")?;
        let child = command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("Cannot open {program}"))?;
        Ok(Self::new(child, name.into(), (!shell).then_some(path)))
    }
    fn new(child: Child, name: String, log: Option<PathBuf>) -> Self {
        Self {
            child,
            name,
            log,
            game: None,
            covered: false,
            hidden: false,
            since: Instant::now(),
            held: None,
            asked: None,
        }
    }
    /// True once it is over. Tells the app what happened.
    pub fn ended(&mut self, a: &mut App) -> Result<bool> {
        let Some(exit) = self.child.try_wait()? else {
            return Ok(false);
        };
        let time = self.since.elapsed();
        if !exit.success()
            && self.asked.is_none()
            && let Some(log) = &self.log
        {
            a.crashed(&self.name, time, log);
        }
        a.returned(self.game.take().map(|game| (game, time)));
        Ok(true)
    }
    /// Keep the title and the exit buttons on screen until the emulator shows
    /// something. Give up after a while in case that was missed.
    pub fn can_hide(&self, now: Instant) -> bool {
        now - self.since > Duration::from_millis(if self.covered { 900 } else { 15_000 })
    }
    /// End the emulator when the exit buttons have been held long enough.
    pub fn watch_exit(&mut self, pressed: bool, now: Instant) {
        if let Some(signal) = self.exit_signal(pressed, now) {
            eprintln!("Exit buttons held. Sending signal {signal}.");
            // SAFETY: the child leads its own process group and has not been reaped.
            unsafe {
                libc::kill(-(self.child.id() as i32), signal);
            }
        }
    }
    /// Ask politely once so that saves are written. Force it only if the
    /// emulator is still there much later and the buttons are held again.
    fn exit_signal(&mut self, pressed: bool, now: Instant) -> Option<i32> {
        if !pressed {
            self.held = None;
            return None;
        }
        let since = *self.held.get_or_insert(now);
        if now - since < Duration::from_millis(700) {
            return None;
        }
        match self.asked {
            None => {
                self.asked = Some(now);
                Some(libc::SIGTERM)
            }
            Some(asked) if since > asked + Duration::from_secs(8) => Some(libc::SIGKILL),
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exit_asks_first_and_forces_only_much_later() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let id = child.id();
        let mut game = Running::new(Command::new("true").spawn().unwrap(), "Test".into(), None);
        let start = Instant::now();
        let mut at = |ms: u64, pressed| game.exit_signal(pressed, start + Duration::from_millis(ms));
        assert_eq!(at(0, true), None);
        assert_eq!(at(500, true), None);
        assert_eq!(at(800, true), Some(libc::SIGTERM));
        assert_eq!(at(900, true), None);
        // Still held after 20 seconds: it was one long press.
        assert_eq!(at(20_000, true), None);
        assert_eq!(at(20_100, false), None);
        assert_eq!(at(20_200, true), None);
        assert_eq!(at(21_000, true), Some(libc::SIGKILL));
        assert!(id > 0);
        child.kill().unwrap();
        child.wait().unwrap();
        game.child.wait().unwrap();
    }
}
