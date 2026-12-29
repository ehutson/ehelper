//! The types that resistors, capacitors and pots come in.

use super::entry::{CAPACITORS, POTS, RESISTORS};

/// Such as metal film. Written after the value: "10 kΩ metal film".
#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: &'static str,
    pub group: &'static str,
    /// Other ways to type it, in lower case.
    words: &'static [&'static str],
    /// The type that this is a variety of, so that it will do where that is asked for.
    broader: Option<&'static str>,
    /// How a pot's taper is printed on it, as in B100K.
    pub letter: Option<char>,
}

const fn kind(
    group: &'static str,
    name: &'static str,
    broader: Option<&'static str>,
    words: &'static [&'static str],
) -> Kind {
    Kind {
        name,
        group,
        words,
        broader,
        letter: None,
    }
}

const fn taper(letter: char, name: &'static str, words: &'static [&'static str]) -> Kind {
    Kind {
        name,
        group: POTS,
        words,
        broader: None,
        letter: Some(letter),
    }
}

/// In the order the page offers them.
pub static ALL: &[Kind] = &[
    kind(RESISTORS, "metal film", None, &["metal", "mf"]),
    kind(RESISTORS, "carbon film", None, &["carbon", "cf"]),
    kind(
        RESISTORS,
        "carbon comp",
        None,
        &["carbon composition", "cc"],
    ),
    kind(
        RESISTORS,
        "metal oxide",
        None,
        &["metal oxide film", "oxide", "mox"],
    ),
    kind(RESISTORS, "wirewound", None, &["wire wound", "ww"]),
    kind(RESISTORS, "SMD", None, &["smt", "thick film"]),
    kind(
        CAPACITORS,
        "ceramic",
        None,
        &["ceramic disc", "disc", "mlcc", "cer"],
    ),
    kind(CAPACITORS, "C0G", Some("ceramic"), &["cog", "np0", "npo"]),
    kind(CAPACITORS, "X7R", Some("ceramic"), &[]),
    kind(CAPACITORS, "film", None, &["box film", "film box"]),
    kind(
        CAPACITORS,
        "polyester",
        Some("film"),
        &["mylar", "mkt", "polyester film", "pet"],
    ),
    kind(
        CAPACITORS,
        "polypropylene",
        Some("film"),
        &["mkp", "pp", "polypropylene film", "polyprop"],
    ),
    kind(
        CAPACITORS,
        "polystyrene",
        Some("film"),
        &["styroflex", "polystyrene film"],
    ),
    kind(
        CAPACITORS,
        "electrolytic",
        None,
        &["elco", "lytic", "aluminum electrolytic", "elec"],
    ),
    kind(
        CAPACITORS,
        "bipolar",
        Some("electrolytic"),
        &[
            "bipolar electrolytic",
            "non-polar",
            "nonpolar",
            "non-polarized",
            "np",
            "bp",
        ],
    ),
    kind(CAPACITORS, "tantalum", None, &["tant"]),
    kind(CAPACITORS, "silver mica", None, &["mica"]),
    taper('B', "linear", &["lin", "linear taper"]),
    taper(
        'A',
        "audio",
        &["log", "logarithmic", "audio taper", "log taper"],
    ),
    taper(
        'C',
        "reverse audio",
        &[
            "reverse log",
            "rev audio",
            "rev log",
            "reverse",
            "rev",
            "antilog",
            "anti-log",
            "reverse audio taper",
            "reverse log taper",
        ],
    ),
    taper('W', "W taper", &["w-taper"]),
    kind(
        POTS,
        "trimmer",
        None,
        &["trim", "trimpot", "trim pot", "trimmer pot"],
    ),
    kind(
        POTS,
        "multi-turn trimmer",
        Some("trimmer"),
        &["multiturn trimmer", "multi-turn", "multiturn"],
    ),
];

pub fn of_group(group: &str) -> impl Iterator<Item = &'static Kind> {
    ALL.iter().filter(move |kind| kind.group == group)
}

pub fn from_letter(letter: char) -> Option<&'static Kind> {
    ALL.iter()
        .find(|kind| kind.letter == Some(letter.to_ascii_uppercase()))
}

/// The types that this text names, such as "mf".
pub fn named(text: &str) -> impl Iterator<Item = &'static Kind> {
    let text = text.trim().to_lowercase();
    ALL.iter().filter(move |kind| kind.is_called(&text))
}

/// Takes the type out of the words that follow a value.
pub fn take(group: &str, words: &mut Vec<String>) -> Option<&'static Kind> {
    let mut best: Option<&'static Kind> = None;
    // The longest names first, because "metal oxide" isn't "metal".
    for length in (1..=words.len().min(3)).rev() {
        let mut start = 0;
        while start + length <= words.len() {
            let text = words[start..start + length].join(" ").to_lowercase();
            let found = of_group(group).find(|kind| kind.is_called(&text));
            match (found, best) {
                (Some(found), None) => best = Some(found),
                // "film polyester" is polyester.
                (Some(found), Some(known)) if found.will_do_for(known) => best = Some(found),
                (Some(found), Some(known)) if known.will_do_for(found) => {}
                _ => {
                    start += 1;
                    continue;
                }
            }
            words.drain(start..start + length);
        }
    }
    best
}

impl Kind {
    fn is_called(&self, text: &str) -> bool {
        self.name.eq_ignore_ascii_case(text) || self.words.contains(&text)
    }

    pub fn will_do_for(&self, wanted: &Kind) -> bool {
        self == wanted || self.group == wanted.group && self.broader == Some(wanted.name)
    }

    pub fn is_trimmer(&self) -> bool {
        self.name == "trimmer" || self.broader == Some("trimmer")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_name_means_one_type() {
        let mut seen = HashSet::new();
        for kind in ALL {
            for word in kind.words.iter().chain([&kind.name]) {
                assert!(seen.insert((kind.group, word.to_lowercase())), "{word}");
            }
            for word in kind.words {
                assert_eq!(*word, word.to_lowercase());
            }
            if let Some(broader) = kind.broader {
                assert!(of_group(kind.group).any(|other| other.name == broader));
            }
        }
    }

    #[test]
    fn takes_the_type_and_leaves_the_rest() {
        for (group, text, name, rest) in [
            (RESISTORS, "1% mf", Some("metal film"), "1%"),
            (RESISTORS, "Metal Oxide 2W", Some("metal oxide"), "2W"),
            (RESISTORS, "carbon", Some("carbon film"), ""),
            (RESISTORS, "carbon composition", Some("carbon comp"), ""),
            (CAPACITORS, "film polyester 100V", Some("polyester"), "100V"),
            (CAPACITORS, "np0 ceramic", Some("C0G"), ""),
            (CAPACITORS, "bipolar electrolytic", Some("bipolar"), ""),
            (CAPACITORS, "ceramic tantalum", Some("ceramic"), "tantalum"),
            (CAPACITORS, "blue", None, "blue"),
            (POTS, "rev log dual", Some("reverse audio"), "dual"),
        ] {
            let mut words: Vec<String> = text.split(' ').map(str::to_owned).collect();
            let found = take(group, &mut words).map(|kind| kind.name);
            assert_eq!((found, words.join(" ").as_str()), (name, rest), "{text}");
        }
    }
}
