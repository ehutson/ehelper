//! Opens files in the KiCad that is installed, whichever way it was installed.
//!
//! Ubuntu's default app for a file isn't used: it is a text editor when KiCad's
//! file types aren't registered, as with the Snap.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use crate::updates::system::System;

const FLATPAK: &str = "org.kicad.KiCad";

/// The part of KiCad that opens a file, or `None` if KiCad doesn't.
pub fn program_for(file: &Path) -> Option<&'static str> {
    match file.extension()?.to_str()? {
        "kicad_sch" => Some("eeschema"),
        "kicad_pcb" => Some("pcbnew"),
        "kicad_pro" => Some("kicad"),
        _ => None,
    }
}

/// How to start a part of KiCad, before the name of the file.
fn command(program: &str, system: &dyn System) -> Option<Vec<OsString>> {
    // The Snap names its programs `kicad`, `kicad.eeschema` and `kicad.pcbnew`.
    let in_snap = format!("kicad.{program}");
    if let Some(path) = system.find(program).or_else(|| system.find(&in_snap)) {
        return Some(vec![path.into()]);
    }
    system.run("flatpak", &["info", FLATPAK])?;
    let run = format!("--command={program}");
    Some(["flatpak", "run", &run, FLATPAK].map(OsString::from).into())
}

/// Starts a part of KiCad with a file, and doesn't wait for it.
pub fn open(program: &str, file: &Path, system: &dyn System) -> Result<(), String> {
    let command = command(program, system).ok_or(
        "KiCad wasn't found on this computer. The Updates page can install it. \
         If you use its AppImage, open the file from there.",
    )?;
    start(&command, file).map_err(|error| format!("Can't start KiCad: {error}"))
}

fn start(command: &[OsString], file: &Path) -> io::Result<()> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Closing this app, or pressing Ctrl+C in its terminal, leaves KiCad open.
        .process_group(0)
        .spawn()?;
    // Without this, it would stay in the list of processes after it is closed.
    thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A computer with these programs, and perhaps the Flatpak.
    struct Computer(&'static [&'static str], bool);

    impl System for Computer {
        fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
            assert_eq!((program, arguments), ("flatpak", &["info", FLATPAK][..]));
            self.1.then(String::new)
        }

        fn find(&self, program: &str) -> Option<PathBuf> {
            let mut paths = self.0.iter().map(PathBuf::from);
            paths.find(|path| path.ends_with(program))
        }

        fn download(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }

        fn ubuntu(&self) -> Option<String> {
            unreachable!()
        }
    }

    fn started(file: &str, computer: &Computer) -> Option<String> {
        let command = command(program_for(Path::new(file))?, computer)?;
        Some(command.join(" ".as_ref()).into_string().unwrap())
    }

    #[test]
    fn starts_the_editor_of_each_kind_of_installation() {
        let package = Computer(&["/usr/bin/kicad", "/usr/bin/eeschema"], true);
        let snap = Computer(&["/snap/bin/kicad", "/snap/bin/kicad.pcbnew"], false);
        let flatpak = Computer(&[], true);
        for (file, computer, expected) in [
            ("a.kicad_sch", &package, "/usr/bin/eeschema"),
            ("a.kicad_pro", &package, "/usr/bin/kicad"),
            ("a.kicad_pcb", &snap, "/snap/bin/kicad.pcbnew"),
            ("a.kicad_pro", &snap, "/snap/bin/kicad"),
            (
                "a.kicad_sch",
                &flatpak,
                "flatpak run --command=eeschema org.kicad.KiCad",
            ),
        ] {
            assert_eq!(started(file, computer).as_deref(), Some(expected));
        }
    }

    #[test]
    fn says_when_there_is_no_kicad() {
        let nothing = Computer(&[], false);
        let error = open("eeschema", Path::new("a.kicad_sch"), &nothing).unwrap_err();
        assert!(error.starts_with("KiCad wasn't found"));
        assert_eq!(program_for(Path::new("notes.md")), None);
    }
}
