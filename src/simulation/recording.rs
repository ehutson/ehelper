//! Recordings that are sent through a circuit: reading, converting and writing them.
//!
//! Everything here is mono, with samples from -1 to 1 unless they are called volts.

use std::f64::consts::PI;
use std::fs::File;
use std::path::Path;

use rodio::{Decoder, Source};

/// What the app calculates with, plays and writes.
pub const RATE: u32 = 48_000;

/// Longer files are cut off here, so that they fit in memory.
const MAX_SECONDS: usize = 20 * 60;

/// How loud both recordings are played, so that they can be compared.
const LOUDNESS: f32 = 0.2;
const MAX_PEAK: f32 = 0.95;

#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Recording {
    /// Reads a WAV, FLAC, MP3, AAC, Ogg or AIFF file and mixes its channels together.
    pub fn read(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder =
            Decoder::try_from(file).map_err(|_| "This isn't a sound file that can be read")?;
        let channels = usize::from(decoder.channels().get());
        let rate = decoder.sample_rate().get();
        let limit = MAX_SECONDS * rate as usize * channels;
        let mut samples = vec![];
        let mut sum = 0.0;
        for (sample, i) in decoder.take(limit).zip(0usize..) {
            sum += sample;
            if i % channels == channels - 1 {
                samples.push(sum / channels as f32);
                sum = 0.0;
            }
        }
        if peak(&samples) < 1e-4 {
            return Err("There is no sound in this file".to_owned());
        }
        Ok(Self { rate, samples })
    }

    /// A few plucked strings, for trying a circuit without a recording.
    pub fn example() -> Self {
        // An E minor riff that ends in a chord. Seconds and hertz.
        const NOTES: &[(f64, f64)] = &[
            (0.0, 82.41),
            (0.35, 98.0),
            (0.7, 110.0),
            (1.05, 146.83),
            (1.4, 164.81),
            (1.75, 146.83),
            (2.1, 196.0),
            (2.8, 82.41),
            (2.82, 123.47),
            (2.84, 164.81),
            (2.86, 196.0),
        ];
        let mut samples = vec![0f32; 5 * RATE as usize];
        let mut noise = 1u32;
        for (index, (start, frequency)) in NOTES.iter().enumerate() {
            // Single notes are stopped by the next one.
            let end = if index < 7 { NOTES[index + 1].0 } else { 5.0 };
            // Four strings at once are louder than one.
            let volume = if index < 7 { 1.0 } else { 0.5 };
            pluck(&mut samples, [*start, end], *frequency, volume, &mut noise);
        }
        scale(&mut samples, 1.0);
        Self {
            rate: RATE,
            samples,
        }
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.rate)
    }

    /// A piece of it at [`RATE`], with its loudest peak at 1.
    pub fn piece(&self, start: f64, seconds: f64) -> Vec<f32> {
        let at = |time: f64| ((time * f64::from(self.rate)) as usize).min(self.samples.len());
        let piece = &self.samples[at(start)..at(start + seconds)];
        let mut piece = resample(piece, f64::from(self.rate), f64::from(RATE));
        scale(&mut piece, 1.0);
        piece
    }
}

/// Adds a plucked string (Karplus and Strong's method).
fn pluck(samples: &mut [f32], seconds: [f64; 2], frequency: f64, volume: f32, noise: &mut u32) {
    // The averaging below takes half a sample.
    let period = f64::from(RATE) / frequency - 0.5;
    let length = period as usize;
    // An all-pass filter adds the part of a sample that is left, or it's out of tune.
    let rest = period - length as f64;
    let all_pass = ((1.0 - rest) / (1.0 + rest)) as f32;
    let mut string: Vec<f32> = (0..length)
        .map(|_| {
            *noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*noise >> 16) as f32 / 32768.0 - 1.0
        })
        .collect();
    let mean = string.iter().sum::<f32>() / length as f32;
    for value in &mut string {
        *value -= mean;
    }
    // A pick is softer than noise.
    for _ in 0..4 {
        for i in 0..length {
            string[i] = 0.5 * (string[i] + string[(i + length - 1) % length]);
        }
    }
    let [start, end] = seconds.map(|time| (time * f64::from(RATE)) as usize);
    let (mut last, mut last_average, mut last_out) = (0.0, 0.0, 0.0);
    for (i, sample) in samples[start..end].iter_mut().enumerate() {
        let at = i % length;
        let average = 0.499 * (string[at] + last);
        last = string[at];
        last_out = all_pass * (average - last_out) + last_average;
        last_average = average;
        string[at] = last_out;
        // Stopping a string at once would click.
        let left = (end - start - i) as f32;
        *sample += volume * last * (left / 480.0).min(1.0);
    }
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

fn scale(samples: &mut [f32], new_peak: f32) {
    let factor = new_peak / peak(samples).max(1e-9);
    samples.iter_mut().for_each(|sample| *sample *= factor);
}

/// Makes both equally loud, as loud as they can be without clipping. Otherwise the
/// louder one always seems to sound better.
pub fn match_loudness(tracks: [&[f32]; 2]) -> [Vec<f32>; 2] {
    let loudness = |samples: &[f32]| {
        let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
        (sum / samples.len().max(1) as f64).sqrt() as f32
    };
    let factors = tracks.map(|track| 1.0 / loudness(track).max(1e-9));
    let highest = peak(tracks[0]) * factors[0];
    let highest = highest.max(peak(tracks[1]) * factors[1]);
    let level = LOUDNESS.min(MAX_PEAK / highest.max(1e-9));
    [0, 1].map(|i| {
        let factor = factors[i] * level;
        tracks[i].iter().map(|sample| sample * factor).collect()
    })
}

/// Changes the sample rate, and removes what the new rate can't hold.
pub fn resample(samples: &[f32], from: f64, to: f64) -> Vec<f32> {
    // Zero crossings of the filter on each side, and steps of its table between them.
    const REACH: usize = 32;
    const STEPS: usize = 512;
    if from == to {
        return samples.to_vec();
    }
    let cutoff = (to / from).min(1.0) * 0.95;
    let table: Vec<f64> = (0..=REACH * STEPS + 1)
        .map(|i| {
            let x = i as f64 / STEPS as f64;
            let sinc = if i == 0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let window = (PI * x / REACH as f64 / 2.0).cos().max(0.0).powi(2);
            sinc * window * cutoff
        })
        .collect();
    let reach = REACH as f64 / cutoff;
    let count = (samples.len() as f64 * to / from) as usize;
    (0..count)
        .map(|i| {
            let time = i as f64 * from / to;
            let first = (time - reach).ceil().max(0.0) as usize;
            let last = ((time + reach) as usize + 1).min(samples.len());
            let mut sum = 0.0;
            for (k, sample) in samples[first..last].iter().enumerate() {
                let x = ((first + k) as f64 - time).abs() * cutoff * STEPS as f64;
                let at = (x as usize).min(REACH * STEPS);
                let weight = table[at] + (table[at + 1] - table[at]) * (x - at as f64);
                sum += weight * f64::from(*sample);
            }
            sum as f32
        })
        .collect()
}

/// Writes a WAV file with 24 bits per sample.
pub fn write_wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let write = || {
        let mut file = hound::WavWriter::create(path, spec)?;
        for sample in samples {
            file.write_sample((sample.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
        }
        file.finalize()
    };
    write().map_err(|error: hound::Error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64, rate: f64, seconds: f64) -> Vec<f32> {
        let angle = |i: usize| (i as f64 / rate * frequency * 2.0 * PI).sin() as f32;
        (0..(rate * seconds) as usize).map(angle).collect()
    }

    #[test]
    fn resampling_keeps_what_fits() {
        for (from, to) in [
            (44_100.0, 48_000.0),
            (48_000.0, 192_000.0),
            (192_000.0, 48_000.0),
        ] {
            let found = resample(&sine(5000.0, from, 0.1), from, to);
            let expected = sine(5000.0, to, 0.1);
            let middle = found.len() / 4..found.len() * 3 / 4;
            for i in middle {
                assert!((found[i] - expected[i]).abs() < 1e-3, "{from} to {to}, {i}");
            }
        }
        // It would come back as 18 kHz otherwise.
        let gone = resample(&sine(30_000.0, 192_000.0, 0.1), 192_000.0, 48_000.0);
        assert!(peak(&gone[1000..3000]) < 1e-3);
    }

    #[test]
    fn files_are_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.wav");
        let samples = sine(440.0, 48_000.0, 0.5);
        write_wav(&path, &samples).unwrap();
        let read = Recording::read(&path).unwrap();
        assert_eq!((read.rate, read.samples.len()), (RATE, samples.len()));
        assert!((read.samples[1000] - samples[1000]).abs() < 1e-4);

        write_wav(&path, &[0.0; 1000]).unwrap();
        assert!(Recording::read(&path).unwrap_err().contains("no sound"));
        std::fs::write(&path, "text").unwrap();
        assert!(
            Recording::read(&path)
                .unwrap_err()
                .contains("isn't a sound")
        );
    }

    #[test]
    fn a_piece_has_its_loudest_peak_at_one() {
        let mut samples = sine(100.0, 44_100.0, 2.0);
        samples[44_100..].iter_mut().for_each(|s| *s *= 0.25);
        let recording = Recording {
            rate: 44_100,
            samples,
        };
        let piece = recording.piece(1.0, 5.0);
        assert!((piece.len() as i64 - 48_000).abs() < 2);
        assert!((peak(&piece) - 1.0).abs() < 1e-3);
        assert!(recording.piece(9.0, 1.0).is_empty());
    }

    #[test]
    fn both_tracks_are_equally_loud() {
        let square: Vec<f32> = sine(100.0, 48_000.0, 1.0)
            .iter()
            .map(|s| 0.01 * s.signum())
            .collect();
        let tracks = match_loudness([&sine(100.0, 48_000.0, 1.0), &square]);
        assert!((peak(&tracks[0]) / peak(&tracks[1]) - 2f32.sqrt()).abs() < 0.01);
        assert!(peak(&tracks[0]) < MAX_PEAK);
    }

    #[test]
    fn the_example_is_in_tune() {
        // The first note repeats after one period of an E.
        let samples = Recording::example().samples;
        let part = &samples[4800..12_000];
        let period = (f64::from(RATE) / 82.41).round() as usize;
        let similar = |lag: usize| -> f32 { (0..6000).map(|i| part[i] * part[i + lag]).sum() };
        let best = (period - 20..period + 20).max_by(|a, b| similar(*a).total_cmp(&similar(*b)));
        assert!(best.unwrap().abs_diff(period) <= 1, "{best:?}");
    }
}
