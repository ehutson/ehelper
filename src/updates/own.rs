//! Newer versions of ehelper itself, from its releases on GitHub.

use std::env::consts::ARCH;
use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use tempfile::{NamedTempFile, TempPath};

use super::installed::Installed;
use super::online::processor;
use super::system::System;
use super::version::Version;
use super::{Offer, Tool};

const RELEASES: &str = "https://api.github.com/repos/ehutson/ehelper/releases";
/// Where the package puts the app.
pub const PROGRAM: &str = "/usr/bin/ehelper";

/// The version that is running now. After an update that is still the old one.
pub fn running() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo only accepts valid versions")
}

/// An installer that can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub version: Version,
    id: u64,
    size: u64,
    sha256: String,
}

/// The newest release that has an installer for this kind of processor.
pub fn newest(system: &dyn System) -> Result<Option<Package>, String> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        draft: bool,
        prerelease: bool,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        id: u64,
        name: String,
        size: u64,
        digest: Option<String>,
    }
    let mut text = String::new();
    ask(system, RELEASES, "application/vnd.github+json")?
        .read_to_string(&mut text)
        .map_err(|error| format!("GitHub's answer was cut off ({error})"))?;
    let releases: Vec<Release> = serde_json::from_str(&text)
        .map_err(|_| "api.github.com gave an answer the app can't read".to_owned())?;

    let ending = format!("_{}.deb", processor(ARCH));
    let packages = releases.into_iter().filter_map(|release| {
        if release.draft || release.prerelease {
            return None;
        }
        let version = Version::parse(release.tag_name.strip_prefix('v')?)?;
        // A release has no installer yet while GitHub is still building it.
        let mut assets = release.assets.into_iter();
        let asset = assets.find(|asset| asset.name.ends_with(&ending))?;
        let sha256 = asset.digest?.strip_prefix("sha256:")?.to_owned();
        Some(Package {
            version,
            id: asset.id,
            size: asset.size,
            sha256,
        })
    });
    Ok(packages.max_by(|a, b| a.version.cmp(&b.version)))
}

pub fn offer(installed: &Installed, newest: Option<&Package>) -> Option<Offer> {
    let package = newest?;
    let current = match installed.copies.first() {
        Some(copy) => copy.version.clone(),
        None => running(),
    };
    (package.version > current).then(|| Offer {
        tool: Tool::Ehelper,
        version: package.version.clone(),
        commands: Vec::new(),
        package: Some(package.clone()),
    })
}

/// Fetches the installer. The file is deleted when the path is dropped.
pub fn download(package: &Package, system: &dyn System) -> Result<TempPath, String> {
    let url = format!("{RELEASES}/assets/{}", package.id);
    let body = ask(system, &url, "application/octet-stream")?;
    let save = || {
        let mut file = NamedTempFile::with_suffix(".deb")?;
        let size = io::copy(&mut body.take(package.size + 1), &mut file)?;
        if size != package.size {
            return Err(io::Error::other("the file isn't complete"));
        }
        Ok(file.into_temp_path())
    };
    save().map_err(|error: io::Error| {
        format!(
            "ehelper {} couldn't be downloaded ({error})",
            package.version
        )
    })
}

/// What installs a downloaded file, as the administrator.
///
/// It is copied to a place that only the administrator can change before it is checked, so
/// that no other program can swap it in between.
pub fn commands(package: &Package, file: &Path) -> Result<Vec<String>, String> {
    let is_hash =
        package.sha256.len() == 64 && package.sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !is_hash {
        return Err("GitHub gave a checksum the app can't read".to_owned());
    }
    let file = file
        .to_str()
        .ok_or("The folder for temporary files has a name the app can't use")?
        .replace('\'', r"'\''");
    Ok(vec![
        "apt-get update".to_owned(),
        format!(
            "(
folder=$(mktemp -d)
trap 'rm -rf \"$folder\"' EXIT
chmod 755 \"$folder\"
cp '{file}' \"$folder/ehelper.deb\"
chmod 644 \"$folder/ehelper.deb\"
echo \"{}  $folder/ehelper.deb\" | sha256sum --check
apt-get install -y --no-remove \"$folder/ehelper.deb\"
)",
            package.sha256
        ),
    ])
}

fn ask(system: &dyn System, url: &str, accept: &str) -> Result<Box<dyn Read>, String> {
    system
        .open(url, accept)
        .map_err(|error| format!("api.github.com can't be reached ({error})"))
}
