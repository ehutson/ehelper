//! Plays a recording and what the circuit made of it, and switches between them.

use std::num::NonZero;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};

use super::recording::RATE;

/// Samples that switching takes. Switching at once would click.
const SWITCH: f32 = 480.0;

/// Plays until it's dropped.
pub struct Player {
    _sink: MixerDeviceSink,
    controls: Arc<Controls>,
}

/// What the window and the sound thread share.
#[derive(Default)]
struct Controls {
    /// The sample that is played next.
    position: AtomicUsize,
    second: AtomicBool,
}

struct Tape {
    tracks: [Arc<[f32]>; 2],
    controls: Arc<Controls>,
    /// How much of the second track is heard, from 0 to 1.
    mix: f32,
}

impl Player {
    /// Plays the first or second track from a sample on. Both have to be equally long.
    pub fn start(tracks: [Arc<[f32]>; 2], from: usize, second: bool) -> Result<Self, String> {
        let mut sink = DeviceSinkBuilder::open_default_sink()
            .map_err(|error| format!("The sound can't be played: {error}"))?;
        sink.log_on_drop(false);
        let controls = Arc::new(Controls {
            position: from.into(),
            second: second.into(),
        });
        sink.mixer().add(Tape::new(tracks, controls.clone()));
        Ok(Self {
            _sink: sink,
            controls,
        })
    }

    pub fn position(&self) -> usize {
        self.controls.position.load(Ordering::Relaxed)
    }

    pub fn go_to(&self, position: usize) {
        self.controls.position.store(position, Ordering::Relaxed);
    }

    /// Goes on with the first or second track, from the same moment.
    pub fn switch(&self, second: bool) {
        self.controls.second.store(second, Ordering::Relaxed);
    }
}

impl Tape {
    fn new(tracks: [Arc<[f32]>; 2], controls: Arc<Controls>) -> Self {
        let second = controls.second.load(Ordering::Relaxed);
        Self {
            tracks,
            controls,
            mix: f32::from(u8::from(second)),
        }
    }
}

impl Iterator for Tape {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let at = self.controls.position.fetch_add(1, Ordering::Relaxed);
        let [first, second] = [0, 1].map(|i| self.tracks[i].get(at).copied());
        let target = f32::from(u8::from(self.controls.second.load(Ordering::Relaxed)));
        self.mix += (target - self.mix).clamp(-1.0 / SWITCH, 1.0 / SWITCH);
        Some(first? * (1.0 - self.mix) + second? * self.mix)
    }
}

impl Source for Tape {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        NonZero::<u16>::MIN
    }

    fn sample_rate(&self) -> SampleRate {
        const { NonZero::new(RATE).unwrap() }
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_keeps_the_place() {
        let tracks: [Arc<[f32]>; 2] = [vec![1.0; 2000].into(), vec![-1.0; 2000].into()];
        let controls = Arc::new(Controls::default());
        let mut tape = Tape::new(tracks, controls.clone());
        assert_eq!(tape.nth(99), Some(1.0));
        controls.second.store(true, Ordering::Relaxed);
        let switching: Vec<f32> = tape.by_ref().take(500).collect();
        assert!(switching.windows(2).all(|pair| pair[0] - pair[1] < 0.01));
        assert!((switching[499] + 1.0).abs() < 1e-3);
        assert_eq!(controls.position.load(Ordering::Relaxed), 600);
        assert_eq!(tape.count(), 1400);
    }
}
