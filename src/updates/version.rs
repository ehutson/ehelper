//! Version numbers as KiCad, ngspice and Ubuntu write them.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Only the program's own number. Revisions of the package, like `-0ubuntu2`, are left out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    numbers: Vec<u32>,
    /// A release candidate or another version that isn't final.
    is_early: bool,
}

impl Version {
    /// Reads `10.0.9`, or a package's version such as `42+ds-3build1`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        // Packages can start with an epoch, as in `1:10.0.9`.
        let text = match text.split_once(':') {
            Some((epoch, rest)) if epoch.bytes().all(|b| b.is_ascii_digit()) => rest,
            _ => text,
        };
        let end = text
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(text.len());
        let (numbers, rest) = text.split_at(end);
        let numbers = numbers
            .trim_end_matches('.')
            .split('.')
            .map(str::parse)
            .collect::<Result<Vec<u32>, _>>()
            .ok()?;
        let rest = rest.trim_start_matches(['~', '-', '+', '.']);
        let is_early = ["rc", "beta", "alpha"].iter().any(|w| rest.starts_with(w));
        Some(Self { numbers, is_early })
    }

    pub fn major(&self) -> u32 {
        self.numbers[0]
    }

    /// KiCad numbers its development versions `10.99`.
    pub fn is_final(&self) -> bool {
        !self.is_early && self.numbers.get(1) != Some(&99)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let length = self.numbers.len().max(other.numbers.len());
        let padded = |v: &Self| {
            let numbers = v.numbers.iter().copied().chain(std::iter::repeat(0));
            numbers.take(length).collect::<Vec<_>>()
        };
        padded(self)
            .cmp(&padded(other))
            .then(other.is_early.cmp(&self.is_early))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<_> = self.numbers.iter().map(u32::to_string).collect();
        f.write_str(&numbers.join("."))?;
        if self.is_early {
            f.write_str(" (not final)")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn reads_package_versions() {
        for (package, expected) in [
            ("42+ds-3build1", "42"),
            ("7.0.11+dfsg-1build4", "7.0.11"),
            ("10.0.9-0~202612120337~ubuntu24.04.1", "10.0.9"),
            ("1:10.0.9~ubuntu24.04.1", "10.0.9"),
            ("45.2 : Circuit level simulation program", "45.2"),
        ] {
            assert_eq!(version(package).to_string(), expected);
            assert!(version(package).is_final());
        }
        assert_eq!(Version::parse("(none)"), None);
        assert_eq!(Version::parse(""), None);
    }

    #[test]
    fn puts_versions_in_order() {
        assert!(version("10.0.9") > version("9.0.12"));
        assert!(version("10.0.10") > version("10.0.9"));
        assert!(version("11.0.0") > version("11.0.0-rc1"));
        assert!(version("11.0.0~rc1~ubuntu24.04.1") > version("10.0.9"));
        assert_eq!(version("47"), version("47.0"));
        assert!(!version("11.0.0-rc1").is_final());
        assert!(!version("10.99.0").is_final());
    }
}
