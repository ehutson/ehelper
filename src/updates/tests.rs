//! Checks what is found and offered on computers with different things installed.

use std::collections::HashMap;
use std::path::PathBuf;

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

/// Asks the real servers. Run it with `cargo test asks_the_real_servers -- --ignored`.
#[test]
#[ignore = "needs the internet"]
fn asks_the_real_servers() {
    let system = system::ThisComputer;
    let ngspice = online::ngspice(&system).unwrap();
    assert!(ngspice >= version("47"), "{ngspice}");
    let kicad = online::kicad(&system).unwrap();
    assert!(kicad.latest >= version("10.0.9"), "{kicad:?}");
    assert!(kicad.package.is_some(), "{kicad:?}");
}
