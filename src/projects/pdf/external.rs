//! Opens a PDF at a page.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::{io, thread};

use crate::updates::system::System;

/// The program and options that show a page in the user's own PDF app, if it can.
fn command(page: usize, system: &dyn System) -> Option<(&'static str, String)> {
    let app = system.run("xdg-mime", &["query", "default", "application/pdf"])?;
    let app = app.trim().to_lowercase();
    // The names of Ubuntu's old and new viewer, and KDE's.
    let (program, option) = if app.contains("evince") {
        ("evince", "--page-index=")
    } else if app.contains("papers") {
        ("papers", "--page-index=")
    } else if app.contains("okular") {
        ("okular", "--page=")
    } else {
        return None;
    };
    system.find(program)?;
    Some((program, format!("{option}{page}")))
}

/// Returns `false` if the user's PDF app can't be told which page to show.
pub fn open_at(path: &Path, page: usize, system: &dyn System) -> io::Result<bool> {
    let Some((program, option)) = command(page, system) else {
        return Ok(false);
    };
    let mut child = Command::new(program)
        .arg(option)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Closing this app, or pressing Ctrl+C in its terminal, leaves the PDF open.
        .process_group(0)
        .spawn()?;
    // Without this, it would stay in the list of processes after it is closed.
    thread::spawn(move || child.wait());
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A computer on which this app opens PDFs.
    struct Computer(&'static str);

    impl System for Computer {
        fn run(&self, program: &str, _: &[&str]) -> Option<String> {
            assert_eq!(program, "xdg-mime");
            Some(format!("{}\n", self.0))
        }

        fn find(&self, program: &str) -> Option<PathBuf> {
            Some(Path::new("/usr/bin").join(program))
        }

        fn download(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }

        fn ubuntu(&self) -> Option<String> {
            unreachable!()
        }
    }

    #[test]
    fn tells_the_usual_viewers_the_page() {
        let started = |app| command(3, &Computer(app)).map(|(p, o)| format!("{p} {o}"));
        for (app, expected) in [
            ("org.gnome.Evince.desktop", Some("evince --page-index=3")),
            ("org.gnome.Papers.desktop", Some("papers --page-index=3")),
            ("okularApplication_pdf.desktop", Some("okular --page=3")),
            ("firefox_firefox.desktop", None),
        ] {
            assert_eq!(started(app).as_deref(), expected);
        }
    }
}
