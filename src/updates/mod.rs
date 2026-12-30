//! Tells whether ehelper, KiCad and ngspice are up to date, and installs them with Ubuntu's
//! own tools.

pub mod check;
pub mod install;
pub mod installed;
pub mod online;
pub mod own;
pub mod system;
pub mod ui;
pub mod version;

use installed::{Installed, Source};
use online::KicadRelease;
use version::Version;

/// The newest major version whose files the KiCad viewer was compared with.
pub const VIEWER_KNOWS_KICAD: u32 = 10;

/// The oldest version that simulations were tested with.
pub const NGSPICE_THAT_WORKS: u32 = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ehelper,
    Kicad,
    Ngspice,
}

impl Tool {
    pub const ALL: [Self; 3] = [Self::Ehelper, Self::Kicad, Self::Ngspice];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ehelper => "ehelper",
            Self::Kicad => "KiCad",
            Self::Ngspice => "ngspice",
        }
    }

    fn package(self) -> &'static str {
        match self {
            Self::Ehelper => "ehelper",
            Self::Kicad => "kicad",
            Self::Ngspice => "ngspice",
        }
    }

    fn program(self) -> &'static str {
        self.package()
    }

    pub fn website(self) -> &'static str {
        match self {
            Self::Ehelper => "https://github.com/ehutson/ehelper/releases",
            Self::Kicad => "https://www.kicad.org/download/",
            Self::Ngspice => "https://ngspice.sourceforge.io/download.html",
        }
    }
}

/// How to get a newer version, with the commands that do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub tool: Tool,
    pub version: Version,
    /// Run as the administrator, in this order.
    pub commands: Vec<String>,
    /// What to download first. The commands are only known after that.
    pub package: Option<own::Package>,
}

/// What can be installed that is newer than what is there, if anything. Not for ehelper itself,
/// which isn't in a package source; see [`own::offer`].
pub fn offer(tool: Tool, installed: &Installed, kicad: Option<&KicadRelease>) -> Option<Offer> {
    let copy = installed.copies.first();
    let is_newer = |version: &Version| copy.is_none_or(|copy| *version > copy.version);
    let make = |version: &Version, commands: Vec<String>| Offer {
        tool,
        version: version.clone(),
        commands,
        package: None,
    };
    match copy.map(|copy| copy.source) {
        None | Some(Source::Apt) => {
            let mut packages = vec![tool.package()];
            let others = installed.packages.iter().map(String::as_str);
            packages.extend(others.filter(|name| *name != tool.package()));
            let mut commands = vec![
                "apt-get update".to_owned(),
                format!("apt-get install -y --no-remove {}", packages.join(" ")),
            ];
            let from_kicad = kicad
                .filter(|_| tool == Tool::Kicad)
                .and_then(|release| release.package.as_ref())
                .filter(|package| installed.apt_offers.as_ref() < Some(*package));
            let version = from_kicad.or(installed.apt_offers.as_ref())?;
            if let Some(package) = from_kicad
                && !installed.kicad_sources.contains(&package.major())
            {
                let source = online::kicad_source(package.major());
                commands.insert(0, format!("add-apt-repository -y -n ppa:kicad/{source}"));
            }
            is_newer(version).then(|| make(version, commands))
        }
        Some(source @ (Source::Snap | Source::Flatpak)) => {
            let version = copy?.offered.as_ref().filter(|version| is_newer(version))?;
            let command = match source {
                Source::Snap => "snap refresh kicad",
                _ => "flatpak update -y org.kicad.KiCad",
            };
            Some(make(version, vec![command.to_owned()]))
        }
        Some(Source::Other) => None,
    }
}

#[cfg(test)]
mod tests;
