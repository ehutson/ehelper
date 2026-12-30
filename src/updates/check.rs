//! Looks for newer versions in the background, and remembers the answers between starts.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io, thread};

use serde::{Deserialize, Serialize};

use super::installed::Installed;
use super::online::{self, KicadRelease};
use super::own::{self, Package};
use super::system::System;
use super::version::Version;
use super::{Offer, Tool, offer};

const DAY: u64 = 24 * 60 * 60;

/// Kept in a file, so that the app only has to ask once a day.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Whether to ask without being told to.
    pub automatic: bool,
    /// Seconds since 1970 when everything was last answered.
    pub checked_at: Option<u64>,
    pub ehelper: Option<Package>,
    pub kicad: Option<KicadRelease>,
    pub ngspice: Option<Version>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            automatic: true,
            checked_at: None,
            ehelper: None,
            kicad: None,
            ngspice: None,
        }
    }
}

enum Answer {
    Installed(Box<[Installed; 3]>),
    Ehelper(Result<Option<Package>, String>),
    Kicad(Result<KicadRelease, String>),
    Ngspice(Result<Version, String>),
}

pub struct Checker {
    system: Arc<dyn System>,
    file: PathBuf,
    pub saved: Saved,
    /// In the order of [`Tool::ALL`]. `None` until the first look is done.
    installed: Option<[Installed; 3]>,
    /// Why newer versions couldn't be looked up.
    pub problems: Vec<String>,
    running: Option<Receiver<Answer>>,
    asked_online: bool,
}

impl Checker {
    pub fn new(system: Arc<dyn System>, file: &Path) -> Self {
        // A damaged file only means asking again.
        let saved = fs::read(file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            system,
            file: file.to_owned(),
            saved,
            installed: None,
            problems: Vec::new(),
            running: None,
            asked_online: false,
        }
    }

    /// Looks at this computer, and asks online if that was a day ago.
    pub fn start(&mut self, wake: impl Fn() + Send + 'static) {
        let now = now();
        // A clock that was wrong can leave a time in the future.
        let is_recent = |at: u64| at <= now && now - at < DAY;
        let is_due = !self.saved.checked_at.is_some_and(is_recent);
        self.look(self.saved.automatic && is_due, wake);
    }

    pub fn look(&mut self, online: bool, wake: impl Fn() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let system = Arc::clone(&self.system);
        thread::spawn(move || {
            let send = |answer| {
                // Fails when a newer look replaced this one.
                let _ = sender.send(answer);
                wake();
            };
            let installed = Tool::ALL.map(|tool| Installed::find(tool, &*system));
            send(Answer::Installed(Box::new(installed)));
            if online {
                send(Answer::Ehelper(own::newest(&*system)));
                send(Answer::Kicad(online::kicad(&*system)));
                send(Answer::Ngspice(online::ngspice(&*system)));
            }
            drop(sender);
            wake();
        });
        self.running = Some(receiver);
        self.asked_online = online;
        if online {
            self.problems.clear();
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Takes in what was found since the last call.
    pub fn receive(&mut self) {
        while let Some(running) = &self.running {
            match running.try_recv() {
                Ok(Answer::Installed(installed)) => self.installed = Some(*installed),
                Ok(Answer::Ehelper(Ok(package))) => self.saved.ehelper = package,
                Ok(Answer::Kicad(Ok(release))) => self.saved.kicad = Some(release),
                Ok(Answer::Ngspice(Ok(version))) => self.saved.ngspice = Some(version),
                Ok(
                    Answer::Ehelper(Err(problem))
                    | Answer::Kicad(Err(problem))
                    | Answer::Ngspice(Err(problem)),
                ) => {
                    self.problems.push(problem);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    if self.asked_online {
                        if self.problems.is_empty() {
                            self.saved.checked_at = Some(now());
                        }
                        if let Err(error) = self.save() {
                            self.problems
                                .push(format!("Can't save the answers: {error}"));
                        }
                    }
                }
            }
        }
    }

    pub fn save(&self) -> io::Result<()> {
        fs::write(&self.file, serde_json::to_vec_pretty(&self.saved)?)
    }

    pub fn installed(&self, tool: Tool) -> Option<&Installed> {
        self.installed.as_ref().map(|all| &all[tool as usize])
    }

    pub fn latest(&self, tool: Tool) -> Option<&Version> {
        match tool {
            Tool::Ehelper => self.saved.ehelper.as_ref().map(|package| &package.version),
            Tool::Kicad => self.saved.kicad.as_ref().map(|release| &release.latest),
            Tool::Ngspice => self.saved.ngspice.as_ref(),
        }
    }

    pub fn offer(&self, tool: Tool) -> Option<Offer> {
        let installed = self.installed(tool)?;
        match tool {
            Tool::Ehelper => own::offer(installed, self.saved.ehelper.as_ref()),
            _ => offer(tool, installed, self.saved.kicad.as_ref()),
        }
    }

    /// How many installed programs have a newer version to install.
    pub fn updates(&self) -> usize {
        let has_update = |tool: &&Tool| {
            let is_installed = self
                .installed(**tool)
                .is_some_and(|found| !found.copies.is_empty());
            is_installed && self.offer(**tool).is_some()
        };
        Tool::ALL.iter().filter(has_update).count()
    }

    /// Hours since everything was last answered.
    pub fn age(&self) -> Option<u64> {
        Some(now().saturating_sub(self.saved.checked_at?) / 3600)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}
