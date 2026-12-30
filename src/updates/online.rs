//! Asks which versions are the newest, and which of KiCad's packages fit this Ubuntu.

use std::env::consts::ARCH;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::system::System;
use super::version::Version;

const KICAD_TAGS: &str =
    "https://gitlab.com/api/v4/projects/kicad%2Fcode%2Fkicad/repository/tags?per_page=100";
const NGSPICE_RELEASE: &str = "https://sourceforge.net/projects/ngspice/best_release.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KicadRelease {
    pub latest: Version,
    /// The newest one that KiCad's own package source has for this Ubuntu.
    pub package: Option<Version>,
}

pub fn kicad(system: &dyn System) -> Result<KicadRelease, String> {
    #[derive(Deserialize)]
    struct Tag {
        name: String,
    }
    let tags: Vec<Tag> = json(system, KICAD_TAGS)?;
    let mut releases: Vec<Version> = tags
        .iter()
        .filter_map(|tag| Version::parse(&tag.name))
        .filter(Version::is_final)
        .collect();
    releases.sort_by(|a, b| b.cmp(a));
    let latest = releases.first().ok_or("KiCad's list has no releases")?;

    // Packages for a new major version can take a while, so the one before it counts too.
    let mut majors: Vec<u32> = releases.iter().map(Version::major).collect();
    majors.dedup();
    let mut package = None;
    if let Some(ubuntu) = system.ubuntu() {
        for major in majors.into_iter().take(2) {
            package = kicad_package(system, major, &ubuntu)?;
            if package.is_some() {
                break;
            }
        }
    }
    Ok(KicadRelease {
        latest: latest.clone(),
        package,
    })
}

/// The name of KiCad's own package source for a major version.
pub fn kicad_source(major: u32) -> String {
    format!("kicad-{major}.0-releases")
}

/// Ubuntu's name for a kind of processor.
pub fn processor(arch: &str) -> &str {
    match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

fn kicad_package(system: &dyn System, major: u32, ubuntu: &str) -> Result<Option<Version>, String> {
    #[derive(Deserialize)]
    struct Packages {
        entries: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        binary_package_version: String,
    }
    let processor = processor(ARCH);
    const LAUNCHPAD: &str = "https://api.launchpad.net/1.0";
    let packages: Packages = json(
        system,
        &format!(
            "{LAUNCHPAD}/~kicad/+archive/ubuntu/{}?ws.op=getPublishedBinaries\
             &binary_name=kicad&exact_match=true&status=Published\
             &distro_arch_series={LAUNCHPAD}/ubuntu/{ubuntu}/{processor}",
            kicad_source(major)
        ),
    )?;
    // Release candidates are put in the same place.
    Ok(packages
        .entries
        .iter()
        .filter_map(|package| Version::parse(&package.binary_package_version))
        .filter(Version::is_final)
        .max())
}

pub fn ngspice(system: &dyn System) -> Result<Version, String> {
    #[derive(Deserialize)]
    struct Best {
        release: Release,
    }
    #[derive(Deserialize)]
    struct Release {
        filename: String,
    }
    let best: Best = json(system, NGSPICE_RELEASE)?;
    // It looks like `/ng-spice-rework/47/ngspice-47_64.7z`.
    best.release
        .filename
        .split('/')
        .find_map(Version::parse)
        .ok_or_else(|| "ngspice's release has no number".to_owned())
}

fn json<T: DeserializeOwned>(system: &dyn System, url: &str) -> Result<T, String> {
    let host = url.split('/').nth(2).unwrap_or(url);
    let text = system
        .download(url)
        .map_err(|error| format!("{host} can't be reached ({error})"))?;
    serde_json::from_str(&text).map_err(|_| format!("{host} gave an answer the app can't read"))
}
