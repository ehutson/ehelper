//! The categories of parts that go by a name or number rather than a value.

use std::sync::Mutex;

pub use super::entry::OTHER;
use super::entry::{CAPACITORS, INDUCTORS, POTS, RESISTORS};

const AUDIO: &str = "Audio chips";
const BIPOLAR: &str = "Bipolar transistors";
const DIODES: &str = "Diodes and photocells";
const FETS: &str = "JFETs and MOSFETs";
const LOGIC: &str = "Logic, switching and timing";
const OP_AMPS: &str = "Op-amps";
const SUPPLY: &str = "Regulators and supplies";
const LEDS: &str = "LEDs";
const SWITCHES: &str = "Switches";
const CONNECTORS: &str = "Jacks and connectors";
const TUBES: &str = "Tubes";
const TRANSFORMERS: &str = "Transformers";
const MODULES: &str = "Microcontrollers and modules";
const HARDWARE: &str = "Hardware";

/// Those of the lookup page, and some for what it doesn't cover.
pub const ALL: [&str; 15] = [
    BIPOLAR,
    FETS,
    DIODES,
    LEDS,
    OP_AMPS,
    AUDIO,
    LOGIC,
    SUPPLY,
    TUBES,
    MODULES,
    SWITCHES,
    CONNECTORS,
    TRANSFORMERS,
    HARDWARE,
    OTHER,
];

/// Parts without a value can be put with these too, such as a thermistor with the resistors.
const VALUED: [&str; 4] = [RESISTORS, POTS, CAPACITORS, INDUCTORS];

/// How part numbers start, where `#` is any digit. The first that fits counts, so exceptions
/// come before the rule: a 2N5457 is a JFET, but most 2N numbers are bipolar.
const NUMBERS: &[(&str, &[&str])] = &[
    // Thyristors and unijunction transistors, which would look bipolar.
    (
        OTHER,
        &[
            "2N506#", "2N2646", "2N2647", "2N487#", "2N6027", "2N6028", "2N639#", "2N650#",
        ],
    ),
    (
        TUBES,
        &[
            "12A#7", "12AT7", "12AU7", "12AX7", "12AY7", "12BH7", "ECC#", "EL34", "EL84", "EF86",
            "GZ34", "KT66", "KT77", "KT88", "6V6", "6L6", "6SL7", "6SN7", "6550", "5AR4", "5U4",
            "5Y3", "5751", "EZ81",
        ],
    ),
    (
        FETS,
        &[
            "2N3819", "2N382#", "2N397#", "2N409#", "2N411#", "2N422#", "2N4338", "2N4339",
            "2N4340", "2N4341", "2N4391", "2N4392", "2N4393", "2N4416", "2N485#", "2N5114",
            "2N5115", "2N5116", "2N5245", "2N5246", "2N5247", "2N5432", "2N5433", "2N5434",
            "2N5452", "2N5453", "2N5454", "2N5457", "2N5458", "2N5459", "2N5460", "2N5461",
            "2N5462", "2N5463", "2N5464", "2N5465", "2N5484", "2N5485", "2N5486", "2N5638",
            "2N5639", "2N5640", "2N5951", "2N5952", "2N5953", "2N700#", "2SK#", "2SJ#", "K####",
            "K###", "K##", "J1##", "J2##", "J3##", "MPF#", "MMBFJ#", "PMBFJ#", "SST#", "BF244",
            "BF245", "BF246", "BF247", "BF256", "BS1##", "BS2##", "BSS#", "IRF#", "IRFZ#", "IRFP#",
            "IRL#", "IRLZ#", "LSK#", "LSJ#", "LND150", "VN#", "VP#", "ZVN#", "ZVP#", "DN25#",
            "STP#", "FQP#", "AO3###", "PF5102",
        ],
    ),
    (
        BIPOLAR,
        &[
            "2N#", "2SA#", "2SB#", "2SC#", "2SD#", "BC#", "BD#", "BF#", "BU#", "BUT#", "BCP#",
            "BCX#", "MJ#", "MJE#", "MJL#", "MJW#", "MPS#", "MPSA#", "MPSH#", "TIP#", "SS80##",
            "SS85##", "SS90##", "S80##", "S85##", "S90##", "KSA#", "KSB#", "KSC#", "KSD#", "KTA#",
            "KTC#", "PN2###", "PN3###", "PN4###", "MMBT#", "PMBT#", "ZTX#", "FZT#", "NJW#", "NKT#",
            "AC1##", "AD1##", "OC4#", "OC7#", "OC8#", "OC1##", "KT3##", "GT#", "P2N#", "A###",
            "A####", "B###", "B####", "C###", "C####", "D###", "D####",
        ],
    ),
    (
        DIODES,
        &[
            "1N#", "1S#", "1SS#", "BAT#", "BAV#", "BAS#", "BAW#", "BZX#", "BZV#", "BZY#", "BYV#",
            "BYW#", "MUR#", "UF4###", "SB1##", "SB5##", "SR1##", "SR5##", "OA##", "AA1##", "D9",
            "P6KE#", "SMAJ#", "SMBJ#", "GL55##", "NSL#", "VTL5C#", "DB107", "KBP#", "W0#M",
        ],
    ),
    (
        SUPPLY,
        &[
            "78##", "79##", "78L##", "79L##", "LM78##", "LM79##", "LM78L##", "LM79L##", "L78##",
            "L79##", "MC78##", "MC79##", "LM317", "LM337", "LM350", "LM338", "LM723", "LM1117",
            "AMS1117", "LD1117", "LP2950", "LP2951", "LM29##", "LM25##", "LM26##", "MC34063",
            "TL431", "TL783", "ICL7660", "MAX1044", "TC1044", "TC962", "LT1054", "MT3608",
            "MCP17##", "XL6009",
        ],
    ),
    (
        AUDIO,
        &[
            "LM386", "JRC386", "NJM386", "LM380", "LM384", "LM3886", "LM387#", "LM388#", "LM18##",
            "LM13600", "LM13700", "LM3914", "LM3915", "LM3916", "TDA#", "TBA#", "TEA20##",
            "PT23##", "MN30##", "MN31##", "MN32##", "V30##", "V32##", "V31##", "BL30##", "BL32##",
            "BL31##", "CA3080", "SSM2###", "SA57#", "NE57#", "V571", "THAT#", "CEM3###", "AS33##",
            "AS3###", "PAM8###", "SAD1024", "SPN1001", "V2164", "TA7###", "XR2206", "ICL8038",
        ],
    ),
    (
        LOGIC,
        &[
            "NE555", "NE556", "LM555", "LM556", "NA555", "TLC555", "TLC556", "ICM7555", "ICM7556",
            "CD4###", "CD40###", "HEF4###", "HCF4###", "TC4###", "MC14###", "SN74#", "SN74HC#",
            "SN74LS#", "74HC#", "74HCT#", "74LS#", "74AHC#", "74##", "4N2#", "4N3#", "6N13#",
            "PC817", "H11F#", "MAX4##", "DG4##", "MOC30##",
        ],
    ),
    (
        OP_AMPS,
        &[
            "TL06#", "TL07#", "TL08#", "TLC27#", "TLC227#", "TLE20##", "TLV#", "NE553#", "SA553#",
            "RC4558", "RC4559", "RC4136", "JRC45##", "NJM45##", "NJM20##", "JRC20##", "4136",
            "4558", "4559", "4560", "4580", "LM301", "LM307", "LM308", "LM318", "LM324", "LM348",
            "LM358", "LM709", "LM741", "LM833", "LM837", "LM1458", "LM2904", "LM4562", "LM4558",
            "LME49###", "LF35#", "LF34#", "LF411", "LF412", "LF44#", "OPA#", "OP07", "OP27",
            "OP37", "OP275", "OP1##", "OP2##", "AD71#", "AD74#", "AD82#", "AD86##", "AD797",
            "MC1458", "MC1741", "MC3307#", "MC3317#", "MC3340#", "MC4558", "CA31##", "CA3240",
            "UA741", "UPC4558", "BA4558", "BA455#", "MCP60#", "MCP62#", "LT100#", "LT102#",
            "LT105#", "LT149#", "LM393", "LM339", "LM311", "INA#", "DRV13#",
        ],
    ),
    // CD4013 and others without their letters, after the op-amps with four digits.
    (LOGIC, &["40##", "45##", "40###"]),
    (
        MODULES,
        &[
            "ESP32", "ESP8266", "ATMEGA#", "ATTINY#", "RP2040", "RP2350", "STM32", "PIC1#",
            "PIC2#", "PIC3#", "SAMD#", "NRF5#",
        ],
    ),
];

const WORDS: &[(&str, &[&str])] = &[
    (LEDS, &["led", "leds"]),
    (
        MODULES,
        &[
            "arduino",
            "teensy",
            "pico",
            "daisy",
            "raspberry",
            "microcontroller",
            "module",
        ],
    ),
    (TRANSFORMERS, &["transformer", "transformers"]),
    (TUBES, &["tube", "valve"]),
    (
        SWITCHES,
        &[
            "switch",
            "switches",
            "footswitch",
            "toggle",
            "pushbutton",
            "button",
            "spst",
            "spdt",
            "dpst",
            "dpdt",
            "3pdt",
            "4pdt",
            "stomp",
        ],
    ),
    (
        CONNECTORS,
        &[
            "jack",
            "jacks",
            "connector",
            "connectors",
            "plug",
            "header",
            "headers",
            "terminal",
            "terminals",
            "socket",
            "sockets",
            "xlr",
            "usb",
            "clip",
        ],
    ),
    (
        HARDWARE,
        &[
            "enclosure",
            "knob",
            "knobs",
            "standoff",
            "standoffs",
            "screw",
            "screws",
            "nut",
            "nuts",
            "battery",
            "batteries",
            "heatsink",
            "bezel",
            "stripboard",
            "perfboard",
            "veroboard",
            "wire",
            "solder",
            "1590a",
            "1590b",
            "125b",
            "1590bb",
        ],
    ),
    (DIODES, &["diode", "ldr", "photocell", "vactrol"]),
    (BIPOLAR, &["npn", "pnp"]),
    (FETS, &["jfet", "mosfet", "fet"]),
    (OP_AMPS, &["op-amp", "opamp"]),
];

/// The category that a part's name or number points to.
pub fn guess(name: &str) -> Option<&'static str> {
    let words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    // "KT-88" is one number, but "AMS1117-5.0" is a number and its version.
    let first = words.first()?.to_uppercase();
    let number = match first.split_once('-') {
        Some((number, _)) if number.len() >= 4 => number.to_owned(),
        _ => first.replace('-', ""),
    };
    let by_number = NUMBERS
        .iter()
        .find(|(_, patterns)| patterns.iter().any(|pattern| starts_like(&number, pattern)));
    let by_word = || {
        let is_named = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
        WORDS.iter().find(|(_, names)| is_named(names))
    };
    by_number.or_else(by_word).map(|(category, _)| *category)
}

/// What follows has to be a digit only where the pattern says so, and a number that goes on
/// with more digits is another part: a 6550 is a tube, but 65501 isn't.
fn starts_like(number: &str, pattern: &str) -> bool {
    let mut rest = number.chars();
    for expected in pattern.chars() {
        let fits = match (expected, rest.next()) {
            ('#', Some(found)) => found.is_ascii_digit(),
            (expected, found) => found == Some(expected),
        };
        if !fits {
            return false;
        }
    }
    // Several places mean exactly that many, while a single one is the start of any number.
    let is_open = pattern.ends_with('#') && !pattern.ends_with("##");
    is_open || !rest.next().is_some_and(|next| next.is_ascii_digit())
}

/// The lasting copy of a category's name. There are only ever a few.
pub fn intern(name: &str) -> &'static str {
    static OWN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let name = name.trim();
    let same = |known: &&&'static str| known.to_lowercase() == name.to_lowercase();
    if let Some(known) = ALL.iter().chain(&VALUED).find(same) {
        return known;
    }
    let mut own = OWN.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(known) = own.iter().find(same) {
        return known;
    }
    let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
    own.push(name);
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts;

    #[test]
    fn knows_common_part_numbers() {
        for (names, category) in [
            (
                "SS9018 S9014 ss8050 2N2907 2N5210 BC182 MJE340 C945 A1015 D882 AC128 OC75 NKT275 \
                 MMBT3904 2SA1015 BF199 KSA992",
                BIPOLAR,
            ),
            (
                "2N5484 2N5460 2SK30A K30 MPF102 BF245A J175 IRF520 IRFZ44N 2N7002 BS250 LND150",
                FETS,
            ),
            ("1N60 1n270 1N4742A OA91 BZX55C9V1 GL5528 1SS133", DIODES),
            (
                "LF353 OPA1612 MC33078 LM308N JRC4580 4136 LM1458 AD712",
                OP_AMPS,
            ),
            ("MN3005 MN3207 CA3080 SA571 TDA2822 LM3914 V3205", AUDIO),
            ("CD4007 4024 40106 74HC14 TLC555 4N35 CD4046BE", LOGIC),
            ("LM2596 78L09 LM723 AMS1117-5.0 L7809CV", SUPPLY),
            ("12AX7 ECC83 6V6GT EL84 6550 12AT7WA", TUBES),
            ("ATmega328P ATtiny85 ESP32-WROOM", MODULES),
        ] {
            for name in names.split_whitespace() {
                assert_eq!(guess(name), Some(category), "{name}");
            }
        }
        for (name, category) in [
            ("red LED", Some(LEDS)),
            ("3PDT footswitch", Some(SWITCHES)),
            ("9V battery clip", Some(CONNECTORS)),
            ("1/4\" jack", Some(CONNECTORS)),
            ("Arduino Nano", Some(MODULES)),
            ("2N5060", Some(OTHER)),
            ("D9K", Some(DIODES)),
            ("65501", None),
            ("heat shrink", None),
            ("", None),
        ] {
            assert_eq!(guess(name), category, "{name}");
        }
    }

    /// Every number on the lookup page has to be guessed right as well, which tests the rules.
    #[test]
    fn agrees_with_the_lookup_page() {
        for part in parts::all() {
            assert!(ALL.contains(&part.group.as_str()), "{}", part.group);
            for number in part.main_numbers() {
                if let Some(category) = guess(number) {
                    assert_eq!(category, part.group, "{number}");
                }
            }
        }
    }

    #[test]
    fn keeps_one_copy_of_a_name() {
        assert_eq!(intern("op-amps "), OP_AMPS);
        assert!(std::ptr::eq(intern("Germanium"), intern(" germanium")));
    }
}
