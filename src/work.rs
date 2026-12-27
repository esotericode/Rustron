//! Work that takes time runs beside the menu and wakes it with the answer.
use crate::{
    app::App,
    host::{self, Task, Topic},
    library::Library,
};
use anyhow::Result;
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

pub enum Answer {
    Scanned(Library),
    /// The user waited for this one.
    Finished(Topic, Result<host::Response>),
    Background {
        topic: Topic,
        stamp: u64,
        peek: bool,
        last: bool,
        answer: Result<host::Response>,
    },
}
/// End the sleep of the main loop.
pub fn wake() {
    // SAFETY: SDL allows this call from every thread and copies the event.
    // Zeros are valid for all kinds of events.
    unsafe {
        let mut event: sdl3::sys::events::SDL_Event = std::mem::zeroed();
        event.r#type = sdl3::sys::events::SDL_EVENT_USER.0;
        sdl3::sys::events::SDL_PushEvent(&mut event);
    }
}
/// Sends an answer and ends the sleep of the main loop.
#[derive(Clone)]
struct Reply(Sender<Answer>);
impl Reply {
    fn send(&self, answer: Answer) {
        let _ = self.0.send(answer);
        wake();
    }
    fn quiet(&self, topic: Topic, stamp: u64, peek: bool, last: bool, answer: Result<host::Response>) {
        self.send(Answer::Background {
            topic,
            stamp,
            peek,
            last,
            answer,
        });
    }
}
pub struct Work {
    reply: Reply,
    answers: Receiver<Answer>,
    sound: Sender<(Task, u64)>,
    pending: usize,
    pub scanning: bool,
}
impl Work {
    pub fn new() -> Self {
        let (tx, answers) = mpsc::channel();
        let reply = Reply(tx);
        // Sound changes run in order. Everything else overlaps freely.
        let (sound, tasks) = mpsc::channel::<(Task, u64)>();
        let out = reply.clone();
        thread::spawn(move || {
            let mut next = None;
            while let Some(first) = next.take().or_else(|| tasks.recv().ok()) {
                let ((task, stamp), after) = host::latest(first, &tasks, |(_, stamp)| {
                    // Still count it as answered.
                    out.quiet(Topic::Sound, stamp, false, true, Ok(host::Response::Done))
                });
                next = after;
                let peek = task.is_peek();
                out.quiet(Topic::Sound, stamp, peek, true, host::run(task, None, &|_| {}));
            }
        });
        Self {
            reply,
            answers,
            sound,
            pending: 0,
            scanning: false,
        }
    }
    /// Something is on its way.
    pub fn is_waiting(&self) -> bool {
        self.pending > 0 || self.scanning
    }
    pub fn scan(&mut self, a: &App) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let (profiles, root, demo, reply) = (a.profiles.clone(), a.root.clone(), a.demo, self.reply.clone());
        thread::spawn(move || reply.send(Answer::Scanned(profiles.scan(&root, demo))));
    }
    /// Start what the app put on its list.
    pub fn start(&mut self, a: &mut App) {
        for task in std::mem::take(&mut a.quiet) {
            let (topic, stamp) = (task.topic(), a.stamp(task.topic()));
            self.pending += 1;
            if topic == Topic::Sound {
                let _ = self.sound.send((task, stamp));
                continue;
            }
            let reply = self.reply.clone();
            thread::spawn(move || {
                let peek = task.is_peek();
                let early = |r| reply.quiet(topic, stamp, peek, false, Ok(r));
                let answer = host::run(task, None, &early);
                reply.quiet(topic, stamp, peek, true, answer);
            });
        }
    }
    /// A job the user waits for.
    pub fn job(&mut self, task: Task, pass: Option<String>) {
        let reply = self.reply.clone();
        self.pending += 1;
        thread::spawn(move || {
            let topic = task.topic();
            reply.send(Answer::Finished(topic, host::run(task, pass, &|_| {})));
        });
    }
    pub fn next(&mut self) -> Option<Answer> {
        let answer = self.answers.try_recv().ok()?;
        match &answer {
            Answer::Scanned(_) => self.scanning = false,
            Answer::Finished(..) | Answer::Background { last: true, .. } => self.pending -= 1,
            _ => {}
        }
        Some(answer)
    }
}
