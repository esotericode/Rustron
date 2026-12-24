//! Short, soft sounds for the menu. They are calculated at the start, so there
//! are no files to load.
use sdl3::audio::{AudioCallback, AudioFormat, AudioSpec, AudioStream, AudioStreamWithCallback};
use std::{
    f32::consts::TAU,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const RATE: i32 = 48_000;
/// The audio device closes this long after the last sound.
const OPEN_FOR: Duration = Duration::from_secs(20);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blip {
    Tick,
    Slide,
    Open,
    Back,
    Star,
    Launch,
    Stop,
}
/// Tones as (start, length, from Hz, to Hz, loudness).
fn tones(blip: Blip) -> &'static [(f32, f32, f32, f32, f32)] {
    match blip {
        Blip::Tick => &[(0., 0.028, 1500., 1150., 0.30)],
        Blip::Slide => &[(0., 0.06, 620., 880., 0.32)],
        Blip::Open => &[(0., 0.09, 523., 523., 0.30), (0.035, 0.13, 784., 784., 0.30)],
        Blip::Back => &[(0., 0.08, 659., 659., 0.26), (0.03, 0.11, 440., 440., 0.28)],
        Blip::Star => &[(0., 0.12, 988., 988., 0.26), (0.05, 0.22, 1319., 1319., 0.28)],
        Blip::Launch => &[
            (0., 0.35, 392., 392., 0.26),
            (0.07, 0.38, 523., 523., 0.26),
            (0.14, 0.55, 784., 784., 0.28),
        ],
        Blip::Stop => &[(0., 0.07, 190., 140., 0.45)],
    }
}
fn make(blip: Blip) -> Arc<[f32]> {
    let tones = tones(blip);
    let long = tones.iter().map(|t| t.0 + t.1).fold(0., f32::max);
    let mut wave = vec![0_f32; (long * RATE as f32) as usize + 1];
    for &(start, length, from, to, loud) in tones {
        let mut phase = 0_f32;
        let first = (start * RATE as f32) as usize;
        let count = (length * RATE as f32) as usize;
        for i in 0..count {
            let t = i as f32 / count as f32;
            phase += (from + (to - from) * t) / RATE as f32;
            // A quick rise and a long fall, without a click at either end.
            let shape = (t * length / 0.003).min(1.) * (1. - t).powi(3);
            let tone = (phase * TAU).sin() + 0.18 * (phase * TAU * 2.).sin();
            if let Some(v) = wave.get_mut(first + i) {
                *v += tone * shape * loud * 0.22;
            }
        }
    }
    wave.into()
}
type Voices = Arc<Mutex<Vec<(Arc<[f32]>, usize)>>>;
struct Mixer {
    voices: Voices,
    buffer: Vec<f32>,
}
impl AudioCallback<f32> for Mixer {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        self.buffer.clear();
        self.buffer.resize(requested.max(0) as usize, 0.);
        let mut voices = self.voices.lock().unwrap_or_else(PoisonError::into_inner);
        for (wave, at) in voices.iter_mut() {
            for (out, v) in self.buffer.iter_mut().zip(&wave[*at..]) {
                *out += v;
            }
            *at = (*at + self.buffer.len()).min(wave.len());
        }
        voices.retain(|(wave, at)| *at < wave.len());
        let _ = stream.put_data_f32(&self.buffer);
    }
}
pub struct Sounds {
    stream: Option<AudioStreamWithCallback<Mixer>>,
    audio: sdl3::AudioSubsystem,
    voices: Voices,
    waves: Vec<(Blip, Arc<[f32]>)>,
    last: Instant,
    failed: bool,
}
impl Sounds {
    pub fn new(audio: sdl3::AudioSubsystem) -> Self {
        use Blip::*;
        Self {
            stream: None,
            audio,
            voices: Voices::default(),
            waves: [Tick, Slide, Open, Back, Star, Launch, Stop]
                .map(|b| (b, make(b)))
                .into(),
            last: Instant::now(),
            failed: false,
        }
    }
    pub fn play(&mut self, blip: Blip) {
        let now = Instant::now();
        // Fast scrolling purrs. More ticks than this would only be noise.
        if self.failed || blip == Blip::Tick && now - self.last < Duration::from_millis(42) {
            return;
        }
        self.last = now;
        if let Some((_, wave)) = self.waves.iter().find(|(b, _)| *b == blip) {
            let mut voices = self.voices.lock().unwrap_or_else(PoisonError::into_inner);
            if voices.len() < 8 {
                voices.push((wave.clone(), 0));
            }
        }
        if self.stream.is_none() {
            let spec = AudioSpec::new(Some(RATE), Some(1), Some(AudioFormat::f32_sys()));
            let mixer = Mixer {
                voices: self.voices.clone(),
                buffer: vec![],
            };
            match self.audio.open_playback_stream(&spec, mixer) {
                Ok(stream) => {
                    let _ = stream.resume();
                    self.stream = Some(stream);
                }
                Err(e) => {
                    eprintln!("Menu sounds: {e}");
                    self.failed = true;
                }
            }
        }
    }
    /// Close the audio device: when a game takes over, or after a while.
    pub fn rest(&mut self) {
        self.stream = None;
        self.voices.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.failed = false;
    }
    /// How long until the device may close.
    pub fn idle_in(&self) -> Option<Duration> {
        self.stream
            .is_some()
            .then(|| OPEN_FOR.saturating_sub(self.last.elapsed()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_closed_device_no_longer_wakes_the_menu() {
        let Ok(audio) = sdl3::init().and_then(|sdl| sdl.audio()) else {
            return;
        };
        let mut sounds = Sounds::new(audio);
        assert_eq!(sounds.idle_in(), None);
        sounds.play(Blip::Tick);
        sounds.rest();
        assert_eq!(sounds.idle_in(), None);
    }
    #[test]
    fn sounds_are_soft_and_end_in_silence() {
        use Blip::*;
        for blip in [Tick, Slide, Open, Back, Star, Launch, Stop] {
            let wave = make(blip);
            let peak = wave.iter().fold(0_f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.02 && peak < 0.35, "{blip:?} {peak}");
            assert!(wave[0].abs() < 0.001 && wave[wave.len() - 1].abs() < 0.001);
        }
    }
}
