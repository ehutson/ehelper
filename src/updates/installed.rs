//! Finds the copies of each program on this computer, and what their package managers offer.

use std::path::Path;

use super::Tool;
use super::system::System;
use super::version::Version;

const FLATPAK: &str = "org.kicad.KiCad";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Apt,
    Snap,
    Flatpak,
    /// Built or unpacked by hand.
    Other,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Apt => "Ubuntu package",
            Self::Snap => "Snap",
            Self::Flatpak => "Flatpak",
            Self::Other => "installed by hand",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub source: Source,
    pub version: Version,
    /// The version its package manager has now.
    pub offered: Option<Version>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// The copy that starts when the program is run comes first.
    pub copies: Vec<Copy>,
    /// What `apt install` would install now.
    pub apt_offers: Option<Version>,
    /// Every package of it that is installed. KiCad's libraries are separate ones, and apt
    /// only updates those that it is told to.
    pub packages: Vec<String>,
    /// Majors of the KiCad package sources that apt already uses.
    pub kicad_sources: Vec<u32>,
}

impl Installed {
    pub fn find(tool: Tool, system: &dyn System) -> Self {
        let policy = system
            .run("apt-cache", &["policy", tool.package()])
            .unwrap_or_default();
        let field = |name: &str| {
            let mut lines = policy.lines().map(str::trim);
            lines.find_map(|line| Version::parse(line.strip_prefix(name)?))
        };
        let apt_offers = field("Candidate:");
        let mut copies = Vec::new();
        if let Some(version) = field("Installed:") {
            copies.push(Copy {
                source: Source::Apt,
                version,
                offered: apt_offers.clone(),
            });
        }
        if tool == Tool::Kicad {
            copies.extend(snap(system));
            copies.extend(flatpak(system));
        }

        // The program that runs decides which copy matters most.
        if let Some(path) = system.find(tool.program()) {
            let source = source_of(&path);
            if let Some(at) = copies.iter().position(|copy| copy.source == source) {
                copies[..=at].rotate_right(1);
            } else if source == Source::Other
                && let Some(version) = ask_program(tool, &path, system)
            {
                let copy = Copy {
                    source,
                    version,
                    offered: None,
                };
                copies.insert(0, copy);
            }
        }
        Self {
            copies,
            apt_offers,
            packages: packages(tool, system),
            kicad_sources: kicad_sources(&policy),
        }
    }
}

fn packages(tool: Tool, system: &dyn System) -> Vec<String> {
    const FORMAT: &str = "-f=${db:Status-Status} ${Package}\n";
    let pattern = format!("{}*", tool.package());
    let list = system.run("dpkg-query", &["-W", FORMAT, &pattern]);
    list.unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("installed "))
        // Development versions of KiCad are installed next to the normal one.
        .filter(|name| !name.contains("nightly"))
        .map(str::to_owned)
        .collect()
}

fn source_of(path: &Path) -> Source {
    if path.starts_with("/usr/bin") || path.starts_with("/bin") {
        Source::Apt
    } else if path.starts_with("/snap") || path.starts_with("/var/lib/snapd") {
        Source::Snap
    } else {
        Source::Other
    }
}

fn ask_program(tool: Tool, path: &Path, system: &dyn System) -> Option<Version> {
    match tool {
        // It would open another window.
        Tool::Ehelper => None,
        Tool::Kicad => {
            let cli = path.with_file_name("kicad-cli");
            Version::parse(&system.run(cli.to_str()?, &["version"])?)
        }
        Tool::Ngspice => {
            let text = system.run(path.to_str()?, &["--version"])?;
            Version::parse(text.split_once("ngspice-")?.1)
        }
    }
}

fn snap(system: &dyn System) -> Option<Copy> {
    let list = system.run("snap", &["list", "kicad"])?;
    let version = list
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .find(|words| words.first() == Some(&"kicad"))
        .and_then(|words| Version::parse(words.get(1)?))?;
    let offered = system.run("snap", &["info", "kicad"]).and_then(|info| {
        let mut lines = info.lines().map(str::trim);
        lines.find_map(|line| Version::parse(line.strip_prefix("latest/stable:")?))
    });
    Some(Copy {
        source: Source::Snap,
        version,
        offered,
    })
}

fn flatpak(system: &dyn System) -> Option<Copy> {
    let version = |text: String| {
        let mut lines = text.lines().map(str::trim);
        lines.find_map(|line| Version::parse(line.strip_prefix("Version:")?))
    };
    Some(Copy {
        source: Source::Flatpak,
        version: version(system.run("flatpak", &["info", FLATPAK])?)?,
        offered: system
            .run("flatpak", &["remote-info", "flathub", FLATPAK])
            .and_then(version),
    })
}

/// Finds `…/kicad/kicad-10.0-releases/ubuntu` in the list of places that have the package.
fn kicad_sources(policy: &str) -> Vec<u32> {
    policy
        .split_whitespace()
        .filter_map(|word| {
            let (_, rest) = word.split_once("/kicad/kicad-")?;
            let (number, _) = rest.split_once(".0-releases")?;
            number.parse().ok()
        })
        .collect()
}
