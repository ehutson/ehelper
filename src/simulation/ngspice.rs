//! Runs the installed ngspice and reads what it calculated.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use eda_view::vector::NetId;

use super::models::Spread;
use super::netlist::Netlist;
use super::results::{Bias, Waveform};

/// A pedal takes a tenth of a second. After this it isn't going to work.
const LIMIT: Duration = Duration::from_secs(20);

/// Periods that are kept, after the circuit has settled.
pub const PERIODS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("ngspice isn't installed")]
    NotInstalled,
    #[error("ngspice can't be started: {0}")]
    CannotStart(String),
    #[error("ngspice found no answer: {0}")]
    Failed(String),
    #[error("ngspice took more than {} seconds", LIMIT.as_secs())]
    TooSlow,
    /// Another simulation took over.
    #[error("Stopped")]
    Stopped,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::CannotStart(error.to_string())
    }
}

/// Lets another thread stop a simulation.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The voltages at rest, and the gain in dB from the source to the output.
pub fn bias_and_response(
    netlist: &Netlist,
    spread: Spread,
    stop: &Stop,
) -> Result<(Bias, Vec<[f64; 2]>), Error> {
    let commands = format!(
        "op\nwrite op.raw\nac dec 40 10 40k\nwrite ac.raw v(n{})\n",
        netlist.output
    );
    let folder = run(netlist.deck(spread), &commands, &["op.raw", "ac.raw"], stop)?;
    let op = Raw::read(&folder.path().join("op.raw"))?;
    let mut bias: Bias = op
        .names
        .iter()
        .zip(&op.columns)
        .filter_map(|(name, column)| Some((net_of(name)?, column.first()?[0])))
        .collect();
    bias.extend(netlist.ground.iter().map(|net| (*net, 0.0)));

    let ac = Raw::read(&folder.path().join("ac.raw"))?;
    let [frequencies, gains] = &ac.columns[..] else {
        return Err(Error::Failed("the response is missing".to_owned()));
    };
    let response = frequencies
        .iter()
        .zip(gains)
        .map(|(frequency, [re, im])| [frequency[0], 20.0 * re.hypot(*im).max(1e-12).log10()])
        .collect();
    Ok((bias, response))
}

/// The input and output over a few periods, once the circuit has settled.
pub fn waveforms(netlist: &Netlist, spread: Spread, stop: &Stop) -> Result<[Waveform; 2], Error> {
    let period = 1.0 / netlist.frequency;
    // Clipping moves the charge on coupling capacitors, which takes a while.
    let settling = (0.06 / period).ceil().max(5.0) * period;
    let end = settling + f64::from(PERIODS) * period;
    let step = period / 400.0;
    let (input, output) = (netlist.input, netlist.output);
    let commands = format!(
        "tran {step:e} {end:e} {settling:e} {step:e}\nwrite tran.raw v(n{input}) v(n{output})\n"
    );
    let folder = run(netlist.deck(spread), &commands, &["tran.raw"], stop)?;
    let raw = Raw::read(&folder.path().join("tran.raw"))?;
    let wave = |net: NetId| {
        let column = raw
            .names
            .iter()
            .position(|name| net_of(name) == Some(net))?;
        let points = raw.columns[0].iter().zip(&raw.columns[column]);
        let points: Vec<[f64; 2]> = points.map(|(t, v)| [t[0] - settling, v[0]]).collect();
        // Running out of steps ends a simulation early.
        let last = points.last()?[0];
        (last > (f64::from(PERIODS) - 0.5) * period).then_some(Waveform { points })
    };
    match (wave(input), wave(output)) {
        (Some(input), Some(output)) => Ok([input, output]),
        _ => Err(Error::Failed("it stopped early".to_owned())),
    }
}

/// Runs the commands and returns the folder with the files they wrote.
fn run(
    deck: &str,
    commands: &str,
    expected: &[&str],
    stop: &Stop,
) -> Result<tempfile::TempDir, Error> {
    let folder = tempfile::tempdir()?;
    let path = |name: &str| folder.path().join(name);
    // ngspice reads this before its own settings in the home folder. Makers write their
    // models for PSpice and LTspice.
    fs::write(path(".spiceinit"), "set ngbehavior=ltpsa\n")?;
    fs::write(
        path("circuit.cir"),
        format!(
            "* ehelper\n{deck}.options rshunt=1e12 reltol=1e-4\n\
             .control\nset filetype=binary\n{commands}.endc\n.end\n"
        ),
    )?;
    let log = File::create(path("log"))?;
    let child = Command::new("ngspice")
        .args(["-b", "circuit.cir"])
        .current_dir(folder.path())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Error::NotInstalled,
            _ => error.into(),
        })?;
    wait(child, stop)?;
    if expected.iter().any(|name| !path(name).exists()) {
        let log = fs::read(path("log")).unwrap_or_default();
        return Err(Error::Failed(reason(&String::from_utf8_lossy(&log))));
    }
    Ok(folder)
}

fn wait(mut child: Child, stop: &Stop) -> Result<(), Error> {
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        let result = if stop.is_stopped() {
            Err(Error::Stopped)
        } else if start.elapsed() > LIMIT {
            Err(Error::TooSlow)
        } else {
            thread::sleep(Duration::from_millis(3));
            continue;
        };
        let _ = child.kill();
        let _ = child.wait();
        return result;
    }
}

/// The line of the log that says most about what went wrong.
fn reason(log: &str) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim).collect();
    let about = |words: &[&str]| {
        let says = |line: &&&str| words.iter().any(|w| line.to_lowercase().contains(w));
        lines.iter().find(says).map(|line| (*line).to_owned())
    };
    about(&["error"])
        .or_else(|| about(&["singular", "too small", "failed", "unknown"]))
        .unwrap_or_else(|| "it gave no reason".to_owned())
}

fn net_of(name: &str) -> Option<NetId> {
    let name = name.to_lowercase();
    let name = name
        .strip_prefix("v(")
        .map_or(&*name, |n| n.trim_end_matches(')'));
    name.strip_prefix('n')?.parse().ok()
}

/// ngspice's own file format. Each number has a real and an imaginary part.
#[derive(Debug, PartialEq)]
struct Raw {
    names: Vec<String>,
    columns: Vec<Vec<[f64; 2]>>,
}

impl Raw {
    fn read(path: &Path) -> Result<Self, Error> {
        let bytes = fs::read(path)?;
        Self::parse(&bytes).ok_or_else(|| Error::Failed("its results can't be read".to_owned()))
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        const START: &[u8] = b"Binary:\n";
        let start = bytes.windows(START.len()).position(|w| w == START)?;
        let header = String::from_utf8_lossy(&bytes[..start]);
        let field = |name: &str| {
            let mut lines = header.lines();
            lines.find_map(|line| line.strip_prefix(name).map(str::trim))
        };
        let parts = if field("Flags:")?.contains("complex") {
            2
        } else {
            1
        };
        let count: usize = field("No. Variables:")?.parse().ok()?;
        let names: Vec<String> = header
            .lines()
            .skip_while(|line| !line.starts_with("Variables:"))
            .skip(1)
            .filter_map(|line| line.split_whitespace().nth(1))
            .map(str::to_owned)
            .collect();
        if names.len() != count || count == 0 {
            return None;
        }
        let numbers: Vec<f64> = bytes[start + START.len()..]
            .as_chunks()
            .0
            .iter()
            .map(|chunk| f64::from_le_bytes(*chunk))
            .collect();
        let mut columns = vec![vec![]; count];
        for point in numbers.chunks_exact(count * parts) {
            for (column, value) in columns.iter_mut().zip(point.chunks_exact(parts)) {
                column.push([value[0], value.get(1).copied().unwrap_or_default()]);
            }
        }
        (!columns[0].is_empty()).then_some(Self { names, columns })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_complex_results() {
        let mut file = b"Title: x\nFlags: complex\nNo. Variables: 2\nNo. Points: 1\nVariables:\n\
            \t0\tfrequency\tfrequency\tgrid=3\n\t1\tv(n7)\tvoltage\nBinary:\n"
            .to_vec();
        for number in [10.0, 0.0, 3.0, 4.0f64] {
            file.extend(number.to_le_bytes());
        }
        let raw = Raw::parse(&file).unwrap();
        assert_eq!(raw.columns, [[[10.0, 0.0]], [[3.0, 4.0]]]);
        assert_eq!(net_of(&raw.names[1]), Some(7));
        assert_eq!(net_of("model0.n3"), None);
        assert_eq!(Raw::parse(b"Binary:\n"), None);
    }

    #[test]
    fn says_why_it_failed() {
        let log = "Circuit: x\nNote: fine\nError: no such model\ndone";
        assert_eq!(reason(log), "Error: no such model");
    }
}
