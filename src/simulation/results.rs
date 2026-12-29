//! What a simulation found out.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eda_view::vector::NetId;

use super::ngspice::{self, Error, PERIODS, Stop};
use super::runner::Run;

/// The voltage of each net without a signal.
pub type Bias = BTreeMap<NetId, f64>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Waveform {
    /// Seconds and volts.
    pub points: Vec<[f64; 2]>,
}

/// How much of a sine wave comes out as other frequencies.
#[derive(Debug, Clone, PartialEq)]
pub struct Distortion {
    /// The peak voltage of the test frequency itself.
    pub fundamental: f64,
    /// The 2nd to 10th harmonic, as a share of the fundamental.
    pub harmonics: Vec<f64>,
}

const HARMONICS: u32 = 10;

impl Waveform {
    /// Compares whole periods with sine waves. Returns nothing if there is no signal.
    pub fn distortion(&self, frequency: f64) -> Option<Distortion> {
        const SAMPLES: u32 = 512;
        let count = SAMPLES * PERIODS;
        let mut points = self.points.windows(2).peekable();
        let mut samples = vec![];
        for i in 0..count {
            let time = f64::from(i) / f64::from(SAMPLES) / frequency;
            while points.peek().is_some_and(|pair| pair[1][0] < time) {
                points.next();
            }
            let pair = points.peek().copied()?;
            let ([t0, v0], [t1, v1]) = (pair[0], pair[1]);
            let share = if t1 > t0 {
                (time - t0) / (t1 - t0)
            } else {
                0.0
            };
            samples.push(v0 + (v1 - v0) * share.clamp(0.0, 1.0));
        }
        let level = |harmonic: u32| {
            let step = std::f64::consts::TAU * f64::from(harmonic) / f64::from(SAMPLES);
            let (mut re, mut im) = (0.0, 0.0);
            for (i, sample) in samples.iter().enumerate() {
                let angle = step * i as f64;
                re += sample * angle.cos();
                im += sample * angle.sin();
            }
            re.hypot(im) * 2.0 / f64::from(count)
        };
        let fundamental = level(1);
        (fundamental > 1e-9).then(|| Distortion {
            fundamental,
            harmonics: (2..=HARMONICS).map(|n| level(n) / fundamental).collect(),
        })
    }

    /// The lowest and highest voltage.
    pub fn range(&self) -> [f64; 2] {
        let volts = self.points.iter().map(|point| point[1]);
        volts.fold([f64::MAX, f64::MIN], |[low, high], v| {
            [low.min(v), high.max(v)]
        })
    }
}

impl Distortion {
    pub fn total(&self) -> f64 {
        self.harmonics.iter().map(|h| h * h).sum::<f64>().sqrt()
    }
}

/// One answer, with the key of its run. They arrive one by one, the quick ones first.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Quick(u8, Result<(Bias, Vec<[f64; 2]>), Error>),
    Waves(u8, Result<Waves, Error>),
}

/// What an oscilloscope would show.
#[derive(Debug, Clone, PartialEq)]
pub struct Waves {
    pub input: Waveform,
    pub output: Waveform,
    /// Of the output, if a signal gets there.
    pub distortion: Option<Distortion>,
}

/// A simulation in the background. Dropping it stops ngspice.
pub struct Simulation {
    answers: Receiver<Answer>,
    stop: Stop,
}

impl Simulation {
    /// `wake` is called after each answer.
    pub fn start(runs: Vec<Run>, wake: impl Fn() + Clone + Send + 'static) -> Self {
        let (sender, answers) = mpsc::channel();
        let stop = Stop::default();
        for Run {
            key,
            netlist,
            spread,
        } in runs
        {
            let stop = stop.clone();
            let (sender, wake) = (sender.clone(), wake.clone());
            thread::spawn(move || {
                let quick = ngspice::bias_and_response(&netlist, spread, &stop);
                let works = quick.is_ok();
                // Nobody is listening if a newer simulation took over.
                if sender.send(Answer::Quick(key, quick)).is_err() {
                    return;
                }
                wake();
                if works {
                    let waves = ngspice::waveforms(&netlist, spread, &stop);
                    let waves = waves.map(|[input, output]| Waves {
                        distortion: output.distortion(netlist.frequency),
                        input,
                        output,
                    });
                    let _ = sender.send(Answer::Waves(key, waves));
                    wake();
                }
            });
        }
        Self { answers, stop }
    }

    /// The next answer that is ready, and whether more will come.
    pub fn next(&self) -> (Option<Answer>, bool) {
        match self.answers.try_recv() {
            Ok(answer) => (Some(answer), true),
            Err(TryRecvError::Empty) => (None, true),
            Err(TryRecvError::Disconnected) => (None, false),
        }
    }
}

impl Drop for Simulation {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_wave_has_odd_harmonics() {
        let points = (0..=20_000)
            .map(|i| {
                let time = f64::from(i) / 4000.0;
                [time / 100.0, if time.fract() < 0.5 { 1.0 } else { -1.0 }]
            })
            .collect();
        let found = Waveform { points }.distortion(100.0).unwrap();
        assert!((found.fundamental - 4.0 / std::f64::consts::PI).abs() < 0.01);
        assert!(found.harmonics[0] < 0.01);
        assert!((found.harmonics[1] - 1.0 / 3.0).abs() < 0.01);
        assert!((found.harmonics[3] - 1.0 / 5.0).abs() < 0.01);
    }
}
