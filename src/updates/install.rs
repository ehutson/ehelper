//! Runs an installation as the administrator, after Ubuntu has asked for the password.

use std::fs;
use std::io;
use std::process::{Child, Command, Stdio};

use tempfile::{NamedTempFile, TempPath};

use super::Offer;

/// What to run after the password. Another package manager may be busy, so apt waits for it.
/// Nothing may ask a question, because nobody could answer it.
fn script(commands: &[String]) -> String {
    // pkexec's own exit codes also stand for things like a missing command, so any failure
    // in here becomes 1.
    let mut script = "trap '[ $? -eq 0 ] || exit 1' EXIT\nset -e\n\
                      export DEBIAN_FRONTEND=noninteractive\n"
        .to_owned();
    for command in commands {
        script += &command.replace(
            "apt-get ",
            "apt-get -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confold ",
        );
        // This also fails when a source that has nothing to do with it is broken.
        if command == "apt-get update" {
            script += " || true";
        }
        script.push('\n');
    }
    script
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The password dialog was closed, or the password was wrong.
    NotAllowed,
    Failed,
}

impl Outcome {
    fn of(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::Done,
            // These are pkexec's own.
            Some(126 | 127) => Self::NotAllowed,
            _ => Self::Failed,
        }
    }
}

pub struct Installation {
    pub offer: Offer,
    child: Child,
    /// A file rather than a pipe, so that apt can finish if the app is closed.
    log: NamedTempFile,
    pub outcome: Option<Outcome>,
    /// Kept until it is installed.
    _download: Option<TempPath>,
}

impl Installation {
    /// `download` is the file that the commands install, if there is one.
    pub fn start(offer: Offer, download: Option<TempPath>) -> io::Result<Self> {
        Self::start_with("pkexec", offer, download)
    }

    fn start_with(
        administrator: &str,
        offer: Offer,
        download: Option<TempPath>,
    ) -> io::Result<Self> {
        let log = NamedTempFile::new()?;
        let child = Command::new(administrator)
            .args(["/bin/sh", "-c", &script(&offer.commands)])
            .stdin(Stdio::null())
            .stdout(log.reopen_to_append()?)
            .stderr(log.reopen_to_append()?)
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => io::Error::other(
                    "Ubuntu's password dialog (pkexec) is missing. \
                     Run the commands in a terminal instead.",
                ),
                _ => error,
            })?;
        Ok(Self {
            offer,
            child,
            log,
            outcome: None,
            _download: download,
        })
    }

    /// Returns true once, when it ends.
    pub fn has_just_ended(&mut self) -> bool {
        if self.outcome.is_some() {
            return false;
        }
        self.outcome = match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(Outcome::of(status.code())),
            Err(_) => Some(Outcome::Failed),
        };
        self.outcome.is_some()
    }

    pub fn log(&self) -> String {
        let text = fs::read(self.log.path()).unwrap_or_default();
        String::from_utf8_lossy(&text).into_owned()
    }
}

trait Append {
    fn reopen_to_append(&self) -> io::Result<fs::File>;
}

impl Append for NamedTempFile {
    fn reopen_to_append(&self) -> io::Result<fs::File> {
        fs::OpenOptions::new().append(true).open(self.path())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::updates::Tool;
    use crate::updates::version::Version;

    fn run(commands: &[&str]) -> (Outcome, String) {
        let offer = Offer {
            tool: Tool::Kicad,
            version: Version::parse("1").unwrap(),
            commands: commands.iter().map(|&c| c.to_owned()).collect(),
            package: None,
        };
        // `env` runs the commands without asking for a password.
        let mut installation = Installation::start_with("env", offer, None).unwrap();
        while !installation.has_just_ended() {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!installation.has_just_ended());
        (installation.outcome.clone().unwrap(), installation.log())
    }

    #[test]
    fn keeps_the_output_and_stops_at_a_failure() {
        let (outcome, log) = run(&["echo one", "echo two >&2"]);
        assert_eq!((outcome, log.as_str()), (Outcome::Done, "one\ntwo\n"));
        let (outcome, log) = run(&["echo one", "false", "echo two"]);
        assert_eq!((outcome, log.as_str()), (Outcome::Failed, "one\n"));
        // The shell reports a missing command the way pkexec reports a wrong password.
        assert_eq!(run(&["no-such-command"]).0, Outcome::Failed);
        assert_eq!(Outcome::of(Some(126)), Outcome::NotAllowed);
    }

    #[test]
    fn a_broken_source_does_not_stop_it() {
        let commands = ["apt-get update", "apt-get install -y x"].map(str::to_owned);
        let script = script(&commands);
        assert!(script.contains(" update || true\n"), "{script}");
        assert!(script.ends_with(" install -y x\n"), "{script}");
    }
}
