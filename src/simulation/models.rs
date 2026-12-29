//! SPICE models: the ones that come with the app, and files from a maker.
//!
//! Every model is used as a subcircuit, so that all of them connect the same way.

use std::fmt::Write;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

pub const DIODE: [&str; 2] = ["A", "K"];
pub const BJT: [&str; 3] = ["C", "B", "E"];
pub const FET: [&str; 3] = ["D", "G", "S"];
pub const OP_AMP: [&str; 5] = ["+", "-", "V+", "V-", "OUT"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Diode,
    Bjt,
    Fet,
    OpAmp,
    /// A subcircuit that doesn't say what it is.
    Other,
}

impl Family {
    /// What the pins do, in the order the app's own models have them.
    pub fn terminals(self) -> &'static [&'static str] {
        match self {
            Self::Diode => &DIODE,
            Self::Bjt => &BJT,
            Self::Fet => &FET,
            Self::OpAmp => &OP_AMP,
            Self::Other => &[],
        }
    }
}

/// Which end of the datasheet's range the JFETs are at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Spread {
    Low,
    #[default]
    Typical,
    High,
}

impl Spread {
    pub const ALL: [Self; 3] = [Self::Low, Self::Typical, Self::High];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Typical => "Typical",
            Self::High => "High",
        }
    }

    /// Typical is the geometric middle: these ranges span several times the lowest value.
    fn of(self, [low, high]: [f64; 2]) -> f64 {
        match self {
            Self::Low => low,
            Self::Typical => (low * high).sqrt(),
            Self::High => high,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub name: String,
    /// Other numbers it covers.
    pub aliases: Vec<String>,
    pub family: Family,
    /// PNP or P-channel.
    pub negative: bool,
    pub note: Option<String>,
    /// The nodes of the subcircuit, in order.
    pub nodes: Vec<String>,
    body: Body,
}

#[derive(Debug, Clone, PartialEq)]
enum Body {
    BuiltIn(Parameters),
    /// A `.subckt` in a file.
    Subcircuit {
        file: String,
    },
    /// A `.model` in a file, and the letter its parts start with.
    Primitive {
        file: String,
        letter: char,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Parameters {
    Bjt(Bjt),
    Jfet(Jfet),
    Mosfet(Mosfet),
    Diode(Diode),
    OpAmp(OpAmp),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltIn {
    bjt: Vec<Bjt>,
    jfet: Vec<Jfet>,
    mosfet: Vec<Mosfet>,
    diode: Vec<Diode>,
    op_amp: Vec<OpAmp>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bjt {
    names: Vec<String>,
    #[serde(default)]
    pnp: bool,
    #[serde(default)]
    darlington: bool,
    hfe: f64,
    #[serde(default = "small_silicon")]
    saturation: f64,
    collector_pf: f64,
    emitter_pf: f64,
    transition_mhz: f64,
    note: Option<String>,
}

fn small_silicon() -> f64 {
    1e-14
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Jfet {
    names: Vec<String>,
    idss_ma: [f64; 2],
    cutoff: [f64; 2],
    input_pf: f64,
    reverse_pf: f64,
    note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mosfet {
    names: Vec<String>,
    #[serde(default)]
    p_channel: bool,
    threshold: f64,
    gain: f64,
    on_ohms: f64,
    input_pf: f64,
    reverse_pf: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Diode {
    names: Vec<String>,
    #[serde(default)]
    led: bool,
    saturation: f64,
    emission: f64,
    ohms: f64,
    capacitance_pf: f64,
    #[serde(default)]
    transit_ns: f64,
    #[serde(skip)]
    breakdown: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpAmp {
    names: Vec<String>,
    bandwidth_mhz: f64,
    slew: f64,
    #[serde(default)]
    bias_na: f64,
    headroom: [f64; 2],
}

pub static BUILT_IN: LazyLock<Vec<Model>> = LazyLock::new(|| {
    let file: BuiltIn =
        toml::from_str(include_str!("models.toml")).expect("the built-in models are valid");
    let model = |names: &[String], family, negative, note, body| Model {
        name: names[0].clone(),
        aliases: names[1..].to_vec(),
        family,
        negative,
        note,
        nodes: Family::terminals(family)
            .iter()
            .map(|&node| node.to_owned())
            .collect(),
        body: Body::BuiltIn(body),
    };
    let mut models = vec![];
    for it in file.bjt {
        let (names, note) = (it.names.clone(), it.note.clone());
        let body = Parameters::Bjt(it.clone());
        models.push(model(&names, Family::Bjt, it.pnp, note, body));
    }
    for it in file.jfet {
        let (names, note) = (it.names.clone(), it.note.clone());
        models.push(model(
            &names,
            Family::Fet,
            false,
            note,
            Parameters::Jfet(it),
        ));
    }
    for it in file.mosfet {
        let (names, negative) = (it.names.clone(), it.p_channel);
        let body = Parameters::Mosfet(it);
        models.push(model(&names, Family::Fet, negative, None, body));
    }
    for it in file.diode {
        let names = it.names.clone();
        let body = Parameters::Diode(it);
        models.push(model(&names, Family::Diode, false, None, body));
    }
    for it in file.op_amp {
        let names = it.names.clone();
        let body = Parameters::OpAmp(it);
        models.push(model(&names, Family::OpAmp, false, None, body));
    }
    models
});

/// A Zener diode with this voltage.
pub fn zener(volts: f64) -> Model {
    Model {
        name: format!("{volts} V Zener"),
        aliases: vec![],
        family: Family::Diode,
        negative: false,
        note: None,
        nodes: DIODE.map(str::to_owned).to_vec(),
        body: Body::BuiltIn(Parameters::Diode(Diode {
            names: vec![],
            led: false,
            saturation: 1e-14,
            emission: 1.0,
            ohms: 5.0,
            capacitance_pf: 100.0,
            transit_ns: 0.0,
            breakdown: Some(volts),
        })),
    }
}

impl Model {
    pub fn is_jfet(&self) -> bool {
        matches!(self.body, Body::BuiltIn(Parameters::Jfet(_)))
    }

    pub fn is_led(&self) -> bool {
        matches!(&self.body, Body::BuiltIn(Parameters::Diode(diode)) if diode.led)
    }

    /// The numbers that matter most, to compare with a datasheet.
    pub fn summary(&self) -> String {
        let Body::BuiltIn(parameters) = &self.body else {
            return String::new();
        };
        let middle = |[low, high]: [f64; 2]| Spread::Typical.of([low, high]);
        match parameters {
            Parameters::Bjt(it) if it.darlington => format!("gain {}", it.hfe * it.hfe),
            Parameters::Bjt(it) => format!("gain {}", it.hfe),
            Parameters::Jfet(it) => format!(
                "{:.2} mA, cutoff −{:.2} V",
                middle(it.idss_ma),
                middle(it.cutoff)
            ),
            Parameters::Mosfet(it) => format!("threshold {} V", it.threshold),
            Parameters::OpAmp(it) => format!("{} MHz, {} V/µs", it.bandwidth_mhz, it.slew),
            Parameters::Diode(_) => String::new(),
        }
    }

    /// The file it is from, if it isn't one of the app's own.
    pub fn file(&self) -> Option<&str> {
        match &self.body {
            Body::BuiltIn(_) => None,
            Body::Subcircuit { file } | Body::Primitive { file, .. } => Some(file),
        }
    }

    /// The subcircuit to use, defined under `name` if it doesn't exist yet.
    /// Returns the name to use and the lines to add.
    pub fn define(&self, name: &str, spread: Spread) -> (String, String) {
        let body = match &self.body {
            Body::Subcircuit { .. } => return (self.name.clone(), String::new()),
            Body::Primitive { letter: 'M', .. } => format!("M1 D G S S {}", self.name),
            Body::Primitive { letter, .. } => {
                format!("{letter}1 {} {}", self.nodes.join(" "), self.name)
            }
            Body::BuiltIn(parameters) => parameters.spice(spread),
        };
        let nodes: Vec<&str> = self.nodes.iter().map(|node| node_name(node)).collect();
        let text = format!(".subckt {name} {}\n{body}\n.ends\n", nodes.join(" "));
        (name.to_owned(), text)
    }

    /// Whether a part's value means this model. Longer matches are better.
    fn matches(&self, value: &str) -> Option<usize> {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .filter_map(|name| {
                let name = simplify(name);
                let rest = value.strip_prefix(name.as_str())?;
                // A digit would make it another part: 2N39045 isn't a 2N3904.
                let fits = rest.is_empty()
                    || name.len() >= 4 && rest.starts_with(|c: char| c.is_ascii_alphabetic());
                fits.then_some(name.len())
            })
            .max()
    }
}

/// `+` and `-` can't be names of nodes.
fn node_name(node: &str) -> &str {
    match node {
        "+" => "P",
        "-" => "N",
        "V+" => "VP",
        "V-" => "VN",
        other => other,
    }
}

impl Parameters {
    fn spice(&self, spread: Spread) -> String {
        match self {
            Self::Bjt(it) => {
                let kind = if it.pnp { "PNP" } else { "NPN" };
                // The time a transistor needs besides charging its capacitances at 5 mA.
                let charging = 0.02585 / 5e-3 * (it.collector_pf + it.emitter_pf) * 1e-12;
                let total = 1.0 / (std::f64::consts::TAU * it.transition_mhz * 1e6);
                let transit = (total - charging).max(total / 10.0);
                let model = format!(
                    ".model T {kind}(IS={:e} BF={} BR=5 VAF=80 RB=50 CJC={:e} CJE={:e} TF={transit:e})",
                    it.saturation,
                    it.hfe,
                    // These are measured in reverse, where they are smaller.
                    it.collector_pf * 1.6e-12,
                    it.emitter_pf * 1.1e-12,
                );
                if it.darlington {
                    format!("Q1 C B M T\nQ2 C M E T 5\nR1 M E 100k\n{model}")
                } else {
                    format!("Q1 C B E T\n{model}")
                }
            }
            Self::Jfet(it) => {
                let cutoff = spread.of(it.cutoff);
                let beta = spread.of(it.idss_ma) * 1e-3 / (cutoff * cutoff);
                format!(
                    "J1 D G S T\n.model T NJF(VTO={:e} BETA={beta:e} LAMBDA=0.01 IS=1e-14 CGS={:e} CGD={:e})",
                    -cutoff,
                    (it.input_pf - it.reverse_pf) * 1e-12,
                    it.reverse_pf * 1e-12
                )
            }
            Self::Mosfet(it) => {
                let (kind, sign, diode) = if it.p_channel {
                    ("PMOS", -1.0, "D S")
                } else {
                    ("NMOS", 1.0, "S D")
                };
                format!(
                    "M1 X G S S T\nR1 D X {}\nD1 {diode} B\nC1 G S {:e}\nC2 G D {:e}\n\
                     .model T {kind}(LEVEL=1 VTO={} KP={} LAMBDA=0.01)\n\
                     .model B D(IS=1e-13 N=1 RS=0.1)",
                    it.on_ohms,
                    (it.input_pf - it.reverse_pf) * 1e-12,
                    it.reverse_pf * 1e-12,
                    it.threshold * sign,
                    it.gain
                )
            }
            Self::Diode(it) => {
                let mut text = format!(
                    "D1 A K T\n.model T D(IS={:e} N={} RS={} CJO={:e} TT={:e}",
                    it.saturation,
                    it.emission,
                    it.ohms,
                    it.capacitance_pf * 1e-12,
                    it.transit_ns * 1e-9
                );
                if let Some(volts) = it.breakdown {
                    let _ = write!(text, " BV={volts} IBV=5m");
                }
                text + ")"
            }
            Self::OpAmp(it) => it.spice(),
        }
    }
}

impl OpAmp {
    /// One gain stage: a current that is limited, for the slew rate, into a capacitor,
    /// for the bandwidth. Two diodes stop it before the supplies.
    fn spice(&self) -> String {
        const STAGE: f64 = 30e-12;
        const OPEN_LOOP_GAIN: f64 = 2e5;
        const EMISSION: f64 = 0.3;
        const SATURATION: f64 = 1e-12;
        let limit = self.slew * 1e6 * STAGE;
        let slope = std::f64::consts::TAU * self.bandwidth_mhz * 1e6 * STAGE;
        let diode = EMISSION * 0.02585 * (limit / SATURATION).ln();
        let [top, bottom] = self.headroom.map(|volts| volts + diode);
        format!(
            "Rin P N 100meg\nCin P N 3p\nI1 P 0 {bias:e}\nI2 N 0 {bias:e}\n\
             Bmid MID 0 V=(V(VP)+V(VN))/2\n\
             Bgain 0 X I={limit:e}*tanh({slope:e}/{limit:e}*V(P,N))\n\
             Rgain X MID {resistance:e}\nCgain X MID {STAGE:e}\n\
             Dtop X TOP T\nVtop VP TOP {top:e}\nDbottom BOTTOM X T\nVbottom BOTTOM VN {bottom:e}\n\
             Eout E 0 X 0 1\nRout E OUT 50\n.model T D(IS={SATURATION:e} N={EMISSION})",
            bias = self.bias_na * 1e-9,
            resistance = OPEN_LOOP_GAIN / slope,
        )
    }
}

/// A maker's model file, reduced to what is safe to give to ngspice.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFile {
    pub name: String,
    pub models: Vec<Model>,
    /// Only `.model`, `.param`, `.func` and `.subckt` blocks.
    pub text: String,
}

/// What `.model` may define. Others are ngspice's add-ons, some of which start
/// programs or read files.
const PRIMITIVES: &[&str] = &[
    "d", "npn", "pnp", "lpnp", "njf", "pjf", "nmf", "pmf", "nmos", "pmos", "vdmos", "sw", "csw",
    "vswitch", "iswitch", "r", "res", "c", "cap", "l", "ind", "core", "ltra", "txl", "urc",
];

impl ModelFile {
    /// Reads a file. A model file can hold commands for ngspice, including ones that
    /// run programs, so everything that isn't known to be part of a model is left out.
    pub fn read(name: &str, contents: &str) -> Result<Self, String> {
        let mut file = Self {
            name: name.to_owned(),
            models: vec![],
            text: String::new(),
        };
        let mut in_control = false;
        // The definition being read, which counts only if all of it can be used.
        let mut block = Block::default();
        let mut refused = None;
        for line in logical_lines(contents) {
            let mut words = line.split_whitespace();
            let command = words.next().unwrap_or_default().to_lowercase();
            if in_control || command == ".control" {
                in_control = command != ".endc";
                continue;
            }
            let inside = block.depth > 0;
            match command.as_str() {
                ".subckt" => {
                    let model = subcircuit(name, words)
                        .ok_or_else(|| format!("{name} has a .subckt without a name"))?;
                    if !inside {
                        block.model = Some(model);
                    }
                    block.depth += 1;
                }
                ".ends" if inside => block.depth -= 1,
                ".model" => match primitive(name, &line) {
                    Ok(model) if !inside => block.model = model,
                    Ok(_) => {}
                    Err(problem) => {
                        block.is_refused = true;
                        refused.get_or_insert(problem);
                    }
                },
                ".param" | ".params" | ".func" => {}
                ".if" | ".elseif" | ".else" | ".endif" if inside => {}
                _ if inside && command.starts_with(|c: char| c.is_ascii_alphabetic()) => {}
                _ => continue,
            }
            block.text.push_str(&line);
            block.text.push('\n');
            if block.depth == 0 {
                let block = std::mem::take(&mut block);
                if !block.is_refused {
                    file.text.push_str(&block.text);
                    file.models.extend(block.model);
                }
            }
        }
        if block.depth > 0 {
            return Err(format!("{name} ends in the middle of a .subckt"));
        }
        if file.models.is_empty() {
            return Err(refused
                .unwrap_or_else(|| format!("{name} has no .model or .subckt that can be used")));
        }
        Ok(file)
    }
}

/// One definition at the top level of a file.
#[derive(Default)]
struct Block {
    text: String,
    depth: u32,
    model: Option<Model>,
    is_refused: bool,
}

/// Joins continued lines, and drops comments. ngspice runs some comments as commands.
fn logical_lines(contents: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for line in contents.split(['\n', '\r']) {
        let clean = line.replace(|c: char| c.is_control(), " ");
        let clean = clean.split(';').next().unwrap_or_default().trim();
        if clean.is_empty() || clean.starts_with(['*', '$', '#']) {
            continue;
        }
        if let Some(more) = clean.strip_prefix('+') {
            if let Some(last) = lines.last_mut() {
                last.push(' ');
                last.push_str(more.trim());
            }
            continue;
        }
        lines.push(clean.to_owned());
    }
    lines
}

fn subcircuit<'a>(file: &str, mut words: impl Iterator<Item = &'a str>) -> Option<Model> {
    let name = words.next()?.to_owned();
    let nodes: Vec<String> = words
        .take_while(|word| !word.contains('=') && !word.ends_with(':'))
        .map(str::to_owned)
        .collect();
    let has = |wanted: &[&str]| {
        let named = |want: &&str| nodes.iter().any(|node| node.eq_ignore_ascii_case(want));
        nodes.len() == wanted.len() && wanted.iter().all(named)
    };
    let family = if has(&BJT) {
        Family::Bjt
    } else if has(&FET) {
        Family::Fet
    } else if has(&DIODE) {
        Family::Diode
    } else if nodes.len() == 5 {
        Family::OpAmp
    } else {
        Family::Other
    };
    Some(Model {
        name,
        aliases: vec![],
        family,
        negative: false,
        note: None,
        nodes,
        body: Body::Subcircuit {
            file: file.to_owned(),
        },
    })
}

/// Reads `.model NAME TYPE(...)`. Returns nothing for one that isn't a part by itself.
fn primitive(file: &str, line: &str) -> Result<Option<Model>, String> {
    let spaced = line.replace(['(', ')'], " ");
    let mut words = spaced.split_whitespace().skip(1);
    let name = words.next().unwrap_or_default().to_owned();
    let mut kind = words.next().unwrap_or_default().to_lowercase();
    if kind.starts_with("ako:") {
        kind = words.next().unwrap_or_default().to_lowercase();
    }
    if !PRIMITIVES.contains(&kind.as_str()) {
        return Err(format!(
            "{file}: “{name}” is a kind of model that can't be used ({kind})"
        ));
    }
    let p_channel = || {
        spaced
            .to_lowercase()
            .split_whitespace()
            .any(|w| w == "pchan")
    };
    let (family, letter, negative) = match kind.as_str() {
        "d" => (Family::Diode, 'D', false),
        "npn" => (Family::Bjt, 'Q', false),
        "pnp" => (Family::Bjt, 'Q', true),
        "njf" => (Family::Fet, 'J', false),
        "pjf" => (Family::Fet, 'J', true),
        "nmos" => (Family::Fet, 'M', false),
        "pmos" => (Family::Fet, 'M', true),
        "vdmos" => (Family::Fet, 'V', p_channel()),
        _ => return Ok(None),
    };
    let nodes = family.terminals().iter().map(|&n| n.to_owned()).collect();
    Ok(Some(Model {
        name,
        aliases: vec![],
        family,
        negative,
        note: None,
        nodes,
        body: Body::Primitive {
            file: file.to_owned(),
            // A power MOSFET has no fourth pin.
            letter: if letter == 'V' { 'm' } else { letter },
        },
    }))
}

/// Everything a part can be matched with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub files: Vec<ModelFile>,
}

impl Library {
    /// Files come first, because the user chose them.
    pub fn models(&self) -> impl Iterator<Item = &Model> {
        self.files
            .iter()
            .flat_map(|file| &file.models)
            .chain(BUILT_IN.iter())
    }

    pub fn named(&self, name: &str) -> Option<&Model> {
        self.models()
            .find(|model| model.name.eq_ignore_ascii_case(name))
    }

    pub fn in_file(&self, file: &str, name: &str) -> Option<&Model> {
        let file = self.files.iter().find(|known| known.name == file)?;
        let mut models = file.models.iter();
        models.find(|model| model.name.eq_ignore_ascii_case(name))
    }

    /// The model for a part number, if there is one of the right kind.
    pub fn for_value(&self, value: &str, family: Family) -> Option<&Model> {
        let value = simplify(value);
        let mut best: Option<(usize, &Model)> = None;
        for model in self.models() {
            let fits = model.family == family || model.family == Family::Other;
            if let Some(length) = model.matches(&value)
                && fits
                && best.is_none_or(|(longest, _)| length > longest)
            {
                best = Some((length, model));
            }
        }
        best.map(|(_, model)| model)
    }
}

fn simplify(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(value: &str, family: Family) -> Option<String> {
        let library = Library::default();
        library.for_value(value, family).map(|m| m.name.clone())
    }

    #[test]
    fn part_numbers_find_their_model() {
        let bjt = |value| name(value, Family::Bjt);
        assert_eq!(bjt("2N3904TA").as_deref(), Some("2N3904"));
        assert_eq!(bjt("BC547B").as_deref(), Some("BC546"));
        assert_eq!(bjt("BC549CTA").as_deref(), Some("BC546C"));
        assert_eq!(bjt("bc337-40").as_deref(), Some("BC337-40"));
        assert_eq!(bjt("2N39045"), None);
        assert_eq!(bjt("TL072"), None);
        assert_eq!(name("TL072CP", Family::OpAmp).as_deref(), Some("TL071"));
        assert_eq!(name("1N4148W", Family::Diode).as_deref(), Some("1N4148"));
    }

    #[test]
    fn a_number_has_one_built_in_model() {
        let mut seen = std::collections::HashSet::new();
        for model in BUILT_IN.iter() {
            for name in std::iter::once(&model.name).chain(&model.aliases) {
                assert!(seen.insert(simplify(name)), "{name} is there twice");
            }
        }
    }

    #[test]
    fn a_file_keeps_its_models_and_nothing_else() {
        let text = "My models\n\
            .control\nshell touch /tmp/oops\n.endc\n\
            *# shell touch /tmp/oops\n\
            \x0b.control\nshell touch /tmp/oops\n.endc\n\
            .include /etc/passwd\n+ more\n\
            .model Q2N9 NPN(IS=1e-14\n* a comment\n+ BF=200)\n\
            .SUBCKT OPX IN+ IN- VCC VEE OUT PARAMS: G=1\n\
            .control\nshell touch /tmp/oops\n.endc\n\
            R1 IN+ OUT 1k ; note\n.include x\n.ends\n\
            R9 0 1 1k\n.end\n";
        let file = ModelFile::read("x.lib", text).unwrap();
        assert_eq!(
            file.text,
            ".model Q2N9 NPN(IS=1e-14 BF=200)\n\
             .SUBCKT OPX IN+ IN- VCC VEE OUT PARAMS: G=1\n\
             R1 IN+ OUT 1k\n.ends\n"
        );
        assert_eq!(file.models.len(), 2);
        assert_eq!(file.models[1].nodes.len(), 5);
    }

    #[test]
    fn add_ons_that_run_programs_are_refused() {
        for kind in ["d_process", "filesource", "d_cosim", ""] {
            let text = format!(".subckt A 1 2\nA1 1 2 M\n.model M {kind}(file=\"x\")\n.ends");
            assert!(ModelFile::read("x.lib", &text).is_err(), "{kind}");
            // The rest of the file is still good.
            let more = format!("{text}\n.model Q2N9 NPN(BF=9)");
            let file = ModelFile::read("x.lib", &more).unwrap();
            assert_eq!(file.text, ".model Q2N9 NPN(BF=9)\n", "{kind}");
        }
    }
}
