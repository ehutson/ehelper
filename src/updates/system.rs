//! What the update check needs from the computer and the internet. Tests replace it.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs};

pub trait System: Send + Sync {
    /// What a program printed, or `None` if it is missing or failed.
    fn run(&self, program: &str, arguments: &[&str]) -> Option<String>;
    /// Where the shell would find a program.
    fn find(&self, program: &str) -> Option<PathBuf>;
    fn download(&self, url: &str) -> Result<String, String>;
    /// Starts reading a page or file, which can be large. `accept` is the kind that is wanted.
    fn open(&self, _url: &str, _accept: &str) -> Result<Box<dyn Read>, String> {
        Err("no answer".to_owned())
    }
    /// The name that package sources use for this Ubuntu, such as `noble`.
    fn ubuntu(&self) -> Option<String>;
}

/// The computer that the app runs on.
pub struct ThisComputer;

impl System for ThisComputer {
    fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
        let output = Command::new(program)
            .args(arguments)
            // Other languages would translate the words that are looked for.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        output.status.success().then_some(text)
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        env::split_paths(&env::var_os("PATH")?)
            .map(|folder| folder.join(program))
            .find(|path| path.is_file())
    }

    fn download(&self, url: &str) -> Result<String, String> {
        let agent = agent(Duration::from_secs(30));
        let read = || agent.get(url).call()?.body_mut().read_to_string();
        read().map_err(|error| error.to_string())
    }

    fn open(&self, url: &str, accept: &str) -> Result<Box<dyn Read>, String> {
        // Long enough for an installer over a slow connection.
        let answer = agent(Duration::from_secs(15 * 60))
            .get(url)
            .header("Accept", accept)
            .call()
            .map_err(|error| error.to_string())?;
        Ok(Box::new(answer.into_body().into_reader()))
    }

    fn ubuntu(&self) -> Option<String> {
        let about = fs::read_to_string("/etc/os-release").ok()?;
        let name = about
            .lines()
            .find_map(|line| line.strip_prefix("UBUNTU_CODENAME="))?;
        Some(name.trim_matches('"').to_owned())
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}
