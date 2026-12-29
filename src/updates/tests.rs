//! Checks what is found and offered on computers with different things installed.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::process::Command;

use super::installed::{Installed, Source};
use super::system::System;
use super::*;

const POLICY_9: &str = "kicad:
  Installed: 9.0.7-0~202601010101~ubuntu24.04.1
  Candidate: 9.0.8-0~202602020202~ubuntu24.04.1
  Version table:
     9.0.8-0~202602020202~ubuntu24.04.1 500
        500 https://ppa.launchpadcontent.net/kicad/kicad-9.0-releases/ubuntu noble/main amd64 Packages
 *** 9.0.7-0~202601010101~ubuntu24.04.1 100
        100 /var/lib/dpkg/status
";
const NOT_INSTALLED: &str = "kicad:
  Installed: (none)
  Candidate: 7.0.11+dfsg-1build4
";
const NGSPICE: &str = "ngspice:
  Installed: 42+ds-3build1
  Candidate: 42+ds-3build1
";

#[derive(Default)]
struct Fake {
    outputs: HashMap<String, String>,
    programs: HashMap<String, PathBuf>,
    pages: Vec<(&'static str, &'static str)>,
}

impl Fake {
    fn prints(mut self, command: &str, output: &str) -> Self {
        self.outputs.insert(command.to_owned(), output.to_owned());
        self
    }

    fn has(mut self, path: &str) -> Self {
        let path = PathBuf::from(path);
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        self.programs.insert(name, path);
        self
    }
}

impl System for Fake {
    fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
        let command = format!("{program} {}", arguments.join(" "));
        self.outputs.get(&command).cloned()
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        self.programs.get(program).cloned()
    }

    fn download(&self, url: &str) -> Result<String, String> {
        let page = self.pages.iter().find(|(part, _)| url.contains(part));
        page.map(|(_, text)| (*text).to_owned())
            .ok_or_else(|| "offline".to_owned())
    }

    fn open(&self, url: &str, _accept: &str) -> Result<Box<dyn Read>, String> {
        Ok(Box::new(Cursor::new(self.download(url)?)))
    }

    fn ubuntu(&self) -> Option<String> {
        Some("noble".to_owned())
    }
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn release(latest: &str, package: Option<&str>) -> KicadRelease {
    KicadRelease {
        latest: version(latest),
        package: package.map(version),
    }
}

#[test]
fn a_new_major_version_adds_its_package_source() {
    let system = Fake::default()
        .prints("apt-cache policy kicad", POLICY_9)
        .prints(
            "dpkg-query -W -f=${db:Status-Status} ${Package}\n kicad*",
            "installed kicad\nnot-installed kicad-common\ninstalled kicad-nightly\n\
             installed kicad-symbols\n",
        )
        .has("/usr/bin/kicad");
    let installed = Installed::find(Tool::Kicad, &system);
    assert_eq!(installed.kicad_sources, [9]);

    let offered = offer(
        Tool::Kicad,
        &installed,
        Some(&release("10.0.9", Some("10.0.9"))),
    )
    .unwrap();
    assert_eq!(offered.version, version("10.0.9"));
    assert_eq!(
        offered.commands,
        [
            "add-apt-repository -y -n ppa:kicad/kicad-10.0-releases",
            "apt-get update",
            "apt-get install -y --no-remove kicad kicad-symbols",
        ]
    );

    // apt's own list still helps when nothing could be asked online.
    let offered = offer(Tool::Kicad, &installed, None).unwrap();
    assert_eq!(offered.version, version("9.0.8"));
    assert_eq!(offered.commands.len(), 2);
}

#[test]
fn a_newer_patch_uses_the_source_that_is_there() {
    let system = Fake::default().prints("apt-cache policy kicad", POLICY_9);
    let installed = Installed::find(Tool::Kicad, &system);
    let release = release("9.0.9", Some("9.0.9"));
    let offered = offer(Tool::Kicad, &installed, Some(&release)).unwrap();
    assert_eq!(offered.version, version("9.0.9"));
    assert_eq!(offered.commands.len(), 2);
}

#[test]
fn kicad_is_offered_when_it_is_missing() {
    let system = Fake::default().prints("apt-cache policy kicad", NOT_INSTALLED);
    let installed = Installed::find(Tool::Kicad, &system);
    assert!(installed.copies.is_empty());
    let release = release("10.0.9", Some("10.0.8"));
    let offered = offer(Tool::Kicad, &installed, Some(&release)).unwrap();
    assert_eq!(offered.version, version("10.0.8"));
}

#[test]
fn ngspice_that_ubuntu_does_not_update_has_no_offer() {
    let system = Fake::default()
        .prints("apt-cache policy ngspice", NGSPICE)
        .has("/usr/bin/ngspice");
    let installed = Installed::find(Tool::Ngspice, &system);
    assert_eq!(installed.copies[0].version, version("42"));
    // A KiCad package is no reason to update ngspice.
    let release = release("99.0.0", Some("99.0.0"));
    assert_eq!(offer(Tool::Ngspice, &installed, Some(&release)), None);
}

#[test]
fn the_copy_that_runs_comes_first() {
    let system = Fake::default()
        .prints("apt-cache policy kicad", POLICY_9)
        .prints(
            "snap list kicad",
            "Name   Version  Rev  Tracking       Publisher  Notes\n\
             kicad  9.0.6    12   latest/stable  someone    -\n",
        )
        .prints(
            "snap info kicad",
            "name:      kicad\nchannels:\n  latest/stable:    10.0.8 2026-11-20 (14) 1GB -\n",
        )
        .has("/snap/bin/kicad");
    let installed = Installed::find(Tool::Kicad, &system);
    let sources: Vec<_> = installed.copies.iter().map(|copy| copy.source).collect();
    assert_eq!(sources, [Source::Snap, Source::Apt]);
    let release = release("10.0.9", Some("10.0.9"));
    let offered = offer(Tool::Kicad, &installed, Some(&release)).unwrap();
    assert_eq!(offered.version, version("10.0.8"));
    assert_eq!(offered.commands, ["snap refresh kicad"]);
}

#[test]
fn a_copy_built_by_hand_is_left_alone() {
    let system = Fake::default()
        .prints("apt-cache policy ngspice", NGSPICE)
        .prints(
            "/usr/local/bin/ngspice --version",
            "******\n** ngspice-45.2 : Circuit level simulation program\n",
        )
        .has("/usr/local/bin/ngspice");
    let installed = Installed::find(Tool::Ngspice, &system);
    assert_eq!(installed.copies[0].source, Source::Other);
    assert_eq!(installed.copies[0].version, version("45.2"));
    assert_eq!(installed.copies.len(), 2);
    assert_eq!(offer(Tool::Ngspice, &installed, None), None);
}

#[test]
fn reads_the_newest_releases() {
    let mut system = Fake {
        pages: vec![
            (
                "gitlab.com",
                r#"[{"name":"11.0.0-rc1"},{"name":"10.99.0"},{"name":"9.0.8"},{"name":"10.0.9"},{"name":"10.0.8"}]"#,
            ),
            (
                "kicad-10.0-releases",
                r#"{"entries":[{"binary_package_version":"10.0.9~rc1-0~ubuntu24.04.1"},
                {"binary_package_version":"10.0.8-0~ubuntu24.04.1"}]}"#,
            ),
            (
                "sourceforge.net",
                r#"{"release":{"filename":"/ng-spice-rework/47/ngspice-47_64.7z"}}"#,
            ),
        ],
        ..Fake::default()
    };
    assert_eq!(
        online::kicad(&system),
        Ok(release("10.0.9", Some("10.0.8")))
    );
    assert_eq!(online::ngspice(&system), Ok(version("47")));

    // Without packages for the newest major version, the one before it is used.
    system.pages[1] = ("kicad-10.0-releases", r#"{"entries":[]}"#);
    system.pages.push((
        "kicad-9.0-releases",
        r#"{"entries":[{"binary_package_version":"9.0.8-0~ubuntu24.04.1"}]}"#,
    ));
    assert_eq!(online::kicad(&system), Ok(release("10.0.9", Some("9.0.8"))));
    system.pages.clear();
    assert!(online::kicad(&system).unwrap_err().contains("gitlab.com"));
}

/// The checksum is that of the word `installer`.
fn releases() -> String {
    let deb = format!("_{}.deb", online::processor(std::env::consts::ARCH));
    let release = |tag: &str, early: bool, assets: &str| {
        format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":{early},"assets":[{assets}]}}"#)
    };
    let asset = |id: u32| {
        format!(r#"{{"id":{id},"name":"ehelper_1{deb}","size":9,"digest":"sha256:{SHA256}"}}"#)
    };
    let other = r#"{"id":9,"name":"ehelper_1_other.deb","size":9,"digest":null}"#;
    let all = [
        release("v99.4.0", false, ""),
        release("v99.3.0", false, other),
        release("v99.2.0", true, &asset(5)),
        release("v99.0.9", false, &asset(3)),
        release("v99.0.10", false, &format!("{other},{}", asset(4))),
    ];
    format!("[{}]", all.join(","))
}
const SHA256: &str = "9c0d294c05fc1d88d698034609bb81c0c69196327594e4c69d2915c80fd9850c";

#[test]
fn the_newest_ehelper_with_an_installer_is_offered() {
    let releases: &'static str = releases().leak();
    let mut system = Fake {
        pages: vec![("assets/4", "installer"), ("/releases", releases)],
        ..Fake::default()
    }
    .prints(
        "apt-cache policy ehelper",
        "ehelper:\n  Installed: 0.15.0-1\n  Candidate: 0.15.0-1\n",
    );
    let package = own::newest(&system).unwrap().unwrap();
    assert_eq!(package.version, version("99.0.10"));

    let installed = Installed::find(Tool::Ehelper, &system);
    let offered = own::offer(&installed, Some(&package)).unwrap();
    assert_eq!(offered.version, package.version);
    // Once it is installed, there is nothing left to offer.
    system = system.prints("apt-cache policy ehelper", "  Installed: 99.0.10-1\n");
    let installed = Installed::find(Tool::Ehelper, &system);
    assert_eq!(own::offer(&installed, Some(&package)), None);

    let file = own::download(&package, &system).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"installer");
    system.pages[0].1 = "instal";
    assert!(own::download(&package, &system).is_err());

    system.pages = vec![("/releases", "[]")];
    assert_eq!(own::newest(&system), Ok(None));
    system.pages.clear();
    assert!(own::newest(&system).unwrap_err().contains("api.github.com"));
}

#[test]
fn a_changed_installer_is_not_installed() {
    let releases: &'static str = releases().leak();
    let system = Fake {
        pages: vec![("/releases", releases)],
        ..Fake::default()
    };
    let package = own::newest(&system).unwrap().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("it's here.deb");
    // Shows the file instead of installing it.
    let run = || {
        let command = own::commands(&package, &file).unwrap().pop().unwrap();
        let shows = command.replace("apt-get install -y --no-remove", "cat");
        assert_ne!(shows, command);
        let script = format!("set -e\n{shows}");
        let output = Command::new("sh").args(["-c", &script]).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        (output.status.success(), text.contains("installer"))
    };
    std::fs::write(&file, "installer").unwrap();
    assert_eq!(run(), (true, true));
    std::fs::write(&file, "something").unwrap();
    assert_eq!(run(), (false, false));

    // It is put in a command for the administrator, so it can't be just anything.
    let odd = releases.replace(SHA256, "$(reboot)");
    let system = Fake {
        pages: vec![("/releases", odd.leak())],
        ..Fake::default()
    };
    let package = own::newest(&system).unwrap().unwrap();
    assert!(own::commands(&package, &file).is_err());
}

/// Asks the real servers. Run it with `cargo test asks_the_real_servers -- --ignored`.
#[test]
#[ignore = "needs the internet"]
fn asks_the_real_servers() {
    let system = system::ThisComputer;
    let ngspice = online::ngspice(&system).unwrap();
    assert!(ngspice >= version("47"), "{ngspice}");
    // There may be no release yet.
    own::newest(&system).unwrap();
    let kicad = online::kicad(&system).unwrap();
    assert!(kicad.latest >= version("10.0.9"), "{kicad:?}");
    assert!(kicad.package.is_some(), "{kicad:?}");
}
