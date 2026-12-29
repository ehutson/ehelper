//! Simulates circuits whose behavior is known. These need ngspice installed.

use std::collections::BTreeMap;
use std::path::Path;

use ehelper::kicad;
use ehelper::simulation::circuit::{Circuit, Part, Pin};
use ehelper::simulation::models::{BUILT_IN, Family, Library, ModelFile, Spread};
use ehelper::simulation::netlist::{self, Netlist};
use ehelper::simulation::ngspice::{Error, Stop, bias_and_response, play_through, waveforms};
use ehelper::simulation::results::{Distortion, Waveform};
use ehelper::simulation::setup::{Pick, Setup};

/// Builds a circuit from lines such as `R1 10k IN OUT`. Pins of other parts have
/// their names: `Q1 2N3904 C=OUT B=IN E=GND`.
fn circuit(text: &str) -> Circuit {
    let mut circuit = Circuit::default();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut words = line.split_whitespace();
        let mut part = Part {
            reference: words.next().unwrap().to_owned(),
            value: words.next().unwrap().to_owned(),
            ..Part::default()
        };
        for (word, number) in words.zip(1..) {
            let (name, net) = word.split_once('=').unwrap_or(("", word));
            let known = circuit.nets.iter().find(|(_, known)| *known == net);
            let id = known.map_or(circuit.nets.len() as u32 + 1, |(id, _)| *id);
            circuit.nets.insert(id, net.to_owned());
            part.pins.push(Pin {
                number: number.to_string(),
                name: if name == "OUT" { "" } else { name }.to_owned(),
                kind: if name == "OUT" { "output" } else { "passive" }.to_owned(),
                unit: 1,
                net: Some(id),
            });
        }
        circuit.parts.push(part);
    }
    circuit
}

fn written(circuit: &Circuit, setup: &Setup) -> Netlist {
    netlist::write(circuit, setup, &Library::default()).unwrap_or_else(|e| panic!("{e:#?}"))
}

struct Found {
    circuit: Circuit,
    bias: BTreeMap<u32, f64>,
    response: Vec<[f64; 2]>,
    output: Waveform,
    distortion: Distortion,
}

impl Found {
    fn volts(&self, net: &str) -> f64 {
        self.bias[&self.circuit.net(net).unwrap()]
    }

    fn gain(&self, frequency: f64) -> f64 {
        let near = |p: &&[f64; 2]| ((p[0] / frequency).ln().abs() * 1e6) as u64;
        self.response.iter().min_by_key(near).unwrap()[1]
    }
}

fn simulate(text: &str, change: impl Fn(&mut Setup), spread: Spread) -> Found {
    let circuit = circuit(text);
    let mut setup = Setup::guess(&circuit);
    "1".clone_into(&mut setup.source);
    change(&mut setup);
    let netlist = written(&circuit, &setup);
    let stop = Stop::default();
    let (bias, response) = bias_and_response(&netlist, spread, &stop)
        .unwrap_or_else(|e| panic!("{e}\n{}", netlist.deck(spread)));
    let [_, output] = waveforms(&netlist, spread, &stop).unwrap();
    Found {
        circuit,
        bias,
        response,
        distortion: output.distortion(netlist.frequency).unwrap(),
        output,
    }
}

fn typical(text: &str) -> Found {
    simulate(text, |_| (), Spread::Typical)
}

fn assert_near(value: f64, expected: f64, tolerance: f64) {
    let near = (value - expected).abs() <= tolerance;
    assert!(near, "{value} is not within {tolerance} of {expected}");
}

#[test]
fn a_filter_is_3_db_down_at_its_corner() {
    // 1 / (2π · 10k · 15.9155n) = 1 kHz. The load is far larger than 10k.
    let found = simulate(
        "R1 10k IN OUT
         C1 15.9155n OUT GND",
        |setup| "1G".clone_into(&mut setup.load),
        Spread::Typical,
    );
    assert_near(found.gain(1000.0), -3.01, 0.02);
    assert_near(found.gain(10.0), 0.0, 0.01);
    assert_near(found.gain(10_000.0), -20.04, 0.05);
    assert_near(found.distortion.fundamental, 0.1 / 2f64.sqrt(), 0.0005);
    assert!(found.distortion.total() < 1e-3, "{:?}", found.distortion);
}

#[test]
fn an_op_amp_amplifies_until_it_meets_its_supplies() {
    let boost = "C1 1u IN A
        R1 1M A REF
        R2 10k +9V REF
        R3 10k REF GND
        C2 100u REF GND
        U1 TL072 +=A -=B OUT=C V+=+9V V-=GND
        R4 90k C B
        R5 10k B D
        C3 100u D GND
        C4 10u C OUT";
    let small = typical(boost);
    assert_near(small.volts("C"), 4.5, 0.05);
    // 1 + 90k / 10k
    assert_near(small.gain(1000.0), 20.0, 0.05);
    assert!(small.distortion.total() < 0.002, "{:?}", small.distortion);

    let loud = simulate(boost, |s| "1".clone_into(&mut s.level), Spread::Typical);
    // From 1.5 V above ground to 1.5 V below 9 V.
    let [low, high] = loud.output.range();
    assert_near(high - low, 6.0, 0.4);
    assert!(loud.distortion.total() > 0.1);
}

#[test]
fn a_transistor_stage_has_the_gain_of_its_resistors() {
    let found = typical(
        "C1 10u IN B
         R1 100k +9V B
         R2 22k B GND
         R3 4k7 +9V C
         R4 1k E GND
         Q1 2N3904 C=C B=B E=E
         C2 10u C OUT",
    );
    let current = found.volts("E") / 1000.0;
    // The base divider gives 1.62 V, less what the base current takes from it.
    assert_near(found.volts("B") - found.volts("E"), 0.65, 0.03);
    assert_near(found.volts("B"), 1.62 - 18_000.0 * current / 200.0, 0.02);
    assert_near(found.volts("C"), 9.0 - 4700.0 * current, 0.05);
    let gain = 4700.0 / (1000.0 + 0.02585 / current);
    assert_near(found.gain(1000.0), 20.0 * gain.log10(), 0.2);
}

#[test]
fn a_pnp_stage_is_the_same_upside_down() {
    let found = typical(
        "C1 10u IN B
         R1 100k -9V B
         R2 22k B GND
         R3 4k7 -9V C
         R4 1k E GND
         Q1 2N3906 C=C B=B E=E
         C2 10u C OUT",
    );
    assert_near(found.volts("B") - found.volts("E"), -0.65, 0.03);
    assert!(found.gain(1000.0) > 12.0);
}

#[test]
fn jfets_show_the_spread_of_their_datasheet() {
    let stage = "C1 100n IN G
        R1 1M G GND
        R2 10k +9V D
        R3 1k S GND
        C2 100u S GND
        Q1 J201 D=D G=G S=S
        C3 1u D OUT";
    let current = |spread| {
        let found = simulate(stage, |_| (), spread);
        found.volts("S") / 1000.0
    };
    let [low, typical, high] = Spread::ALL.map(current);
    assert!(low < typical && typical < high);
    // Solves I = Idss · (1 − I · 1k / 0.67 V)² with 0.447 mA, the middle of the ranges.
    assert_near(typical, 0.211e-3, 0.01e-3);
}

#[test]
fn diodes_clip_at_their_forward_voltage() {
    let clipper = |diode: &str| {
        let text = format!(
            "R1 1k IN OUT
             D1 {diode} A=OUT K=GND
             D2 {diode} A=GND K=OUT"
        );
        simulate(&text, |s| "5".clone_into(&mut s.level), Spread::Typical)
    };
    let peak = |found: &Found| found.output.range()[1];
    let silicon = clipper("1N4148");
    assert_near(peak(&silicon), 0.69, 0.04);
    // Both halves are the same, so only odd harmonics appear.
    let [second, third] = [
        silicon.distortion.harmonics[0],
        silicon.distortion.harmonics[1],
    ];
    assert!(second < 0.002 && third > 0.1, "{:?}", silicon.distortion);
    assert!(peak(&clipper("1N34A")) < peak(&silicon));
    assert_near(peak(&clipper("1N4001")), 0.6, 0.06);
}

#[test]
fn a_zener_and_a_battery_make_a_supply() {
    let found = typical(
        "BT1 9V +=BAT -=GND
         R1 1k BAT Z
         D1 BZX55C5V1 A=GND K=Z
         R2 1k IN OUT",
    );
    assert_near(found.volts("BAT"), 9.0, 0.01);
    assert_near(found.volts("Z"), 5.1, 0.05);
}

#[test]
fn pots_and_switches_change_the_circuit() {
    let volume = |value: &str, turned: f64| {
        let text = format!("RV1 {value} GND OUT IN");
        let found = simulate(
            &text,
            |setup| {
                "1G".clone_into(&mut setup.load);
                setup.pots.insert("RV1".to_owned(), turned);
            },
            Spread::Typical,
        );
        found.gain(1000.0)
    };
    assert_near(volume("B100k", 0.5), -6.02, 0.05);
    assert_near(volume("A100k", 0.5), -20.0, 0.05);
    assert_near(volume("A100k", 1.0), 0.0, 0.01);

    let text = "SW1 Mode A OUT B
        R1 1k IN A
        R2 1k IN B
        R3 1k B GND
        R4 1G OUT GND";
    let switched = |second| {
        let change = |setup: &mut Setup| {
            setup.switches.insert("SW1".to_owned(), second);
        };
        simulate(text, change, Spread::Typical).gain(1000.0)
    };
    assert_near(switched(false), 0.0, 0.05);
    assert_near(switched(true), -6.02, 0.05);
}

/// Every model has to work in ngspice and behave like the part it stands for.
#[test]
fn every_built_in_model_works() {
    for model in BUILT_IN.iter() {
        let sign = if model.negative { "-" } else { "+" };
        let name = model.name.replace(' ', "_");
        let supply = format!("{sign}9V");
        let (text, spreads): (String, &[Spread]) = match model.family {
            Family::Diode => (
                format!("R1 1k {supply} X\nD1 {name} A=X K=GND\nR2 1k IN OUT"),
                &[],
            ),
            Family::Bjt => (
                format!(
                    "C1 10u IN B\nR1 1M X B\nR3 4k7 {supply} X\nQ1 {name} C=X B=B E=GND\nC2 10u X OUT"
                ),
                &[],
            ),
            Family::Fet => (
                format!(
                    "C1 10u IN G\nR1 1M X G\nR2 1M G GND\nR3 1k {supply} X\n\
                     Q1 {name} D=X G=G S=S\nR4 100 S GND\nC2 10u X OUT"
                ),
                &Spread::ALL,
            ),
            _ => (
                format!("R1 1M IN X\nR2 1M IN GND\nU1 {name} +=IN -=OUT OUT=OUT V+=+9V V-=-9V"),
                &[],
            ),
        };
        let mut circuit = circuit(&text);
        for part in &mut circuit.parts {
            part.value = part.value.replace('_', " ");
        }
        let mut setup = Setup::guess(&circuit);
        if model.family == Family::OpAmp {
            setup.input = Some("IN".to_owned());
        }
        let netlist = written(&circuit, &setup);
        for &spread in if spreads.is_empty() {
            &[Spread::Typical]
        } else {
            spreads
        } {
            let answer = bias_and_response(&netlist, spread, &Stop::default());
            let (bias, response) = answer.unwrap_or_else(|e| panic!("{}: {e}", model.name));
            if let Some(x) = circuit.net("X").filter(|_| model.family != Family::OpAmp) {
                // Neither off nor a short circuit.
                let volts = bias[&x].abs();
                assert!((0.03..8.99).contains(&volts), "{}: {volts} V", model.name);
            }
            let gain = response.iter().find(|p| p[0] >= 1000.0).unwrap()[1];
            let expected = match model.family {
                Family::OpAmp => -0.1..0.1,
                Family::Bjt => 6.0..60.0,
                // The drain resistor is far too large for the strongest JFETs.
                _ => -40.0..40.0,
            };
            assert!(expected.contains(&gain), "{}: {gain} dB", model.name);
        }
    }
}

#[test]
fn a_makers_model_replaces_the_apps_own() {
    let text = "* made up\n.SUBCKT MYAMP 1 2 3 4 5\nE1 5 0 1 2 1e5\nR1 1 2 1MEG\nR2 3 4 1MEG\n.ENDS\n\
        .MODEL MYDIODE D(IS=1e-9 N=1.9)";
    let library = Library {
        files: vec![ModelFile::read("maker.lib", text).unwrap()],
    };
    let mut circuit = circuit(
        "R1 1k IN A
         R2 10k A OUT
         U1 MYAMP +=GND -=A OUT=OUT V+=+9V V-=GND
         D1 MYDIODE A=IN K=GND
         D2 1N4148 A=IN K=GND",
    );
    let mut setup = Setup::guess(&circuit);
    let pick = Pick::Model {
        name: "MYDIODE".to_owned(),
        pins: vec![],
    };
    setup.picks.insert("D2".to_owned(), pick);
    let netlist = netlist::write(&circuit, &setup, &library).unwrap();
    let answer = bias_and_response(&netlist, Spread::Typical, &Stop::default());
    let gain = answer.unwrap().1[0][1];
    // The source has 10k, which is in series with the 1k.
    assert_near(gain, 20.0 * (10.0 / 11.0f64).log10(), 0.05);

    // Without the file, both are asked about again.
    let blocked = netlist::write(&circuit, &setup, &Library::default()).unwrap_err();
    assert_eq!(blocked.parts.len(), 3);
    circuit.parts.retain(|part| part.reference.starts_with('R'));
    assert!(netlist::write(&circuit, &setup, &Library::default()).is_ok());
}

fn sine(frequency: f64, volts: f64, seconds: f64) -> Vec<f32> {
    let step = std::f64::consts::TAU * frequency / 48_000.0;
    let samples = 0..(seconds * 48_000.0) as usize;
    samples
        .map(|i| (volts * (step * i as f64).sin()) as f32)
        .collect()
}

/// The strength of one frequency in the second half.
fn strength(samples: &[f32], frequency: f64) -> f64 {
    let half = &samples[samples.len() / 2..];
    let step = std::f64::consts::TAU * frequency / 48_000.0;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, sample) in half.iter().enumerate() {
        re += f64::from(*sample) * (step * i as f64).cos();
        im += f64::from(*sample) * (step * i as f64).sin();
    }
    re.hypot(im) * 2.0 / half.len() as f64
}

#[test]
fn a_recording_comes_out_like_a_test_signal() {
    // Two tones at once, half of one and a tenth of the other.
    let filter = circuit("R1 10k IN OUT\nR2 10k OUT GND\nC1 1.59n OUT GND");
    let mut setup = Setup::guess(&filter);
    "1".clone_into(&mut setup.source);
    let netlist = written(&filter, &setup);
    let (low, high) = (sine(200.0, 0.5, 0.2), sine(10_000.0, 0.5, 0.2));
    let both: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
    let stop = Stop::default();
    let found = play_through(&netlist, Spread::Typical, &both, &stop).unwrap();
    assert_eq!(found.len(), both.len());
    let (_, response) = bias_and_response(&netlist, Spread::Typical, &stop).unwrap();
    for frequency in [200.0, 10_000.0] {
        let expected = response.iter().find(|p| p[0] >= frequency * 0.999).unwrap()[1];
        let gain = 20.0 * (strength(&found, frequency) / 0.5).log10();
        assert_near(gain, expected, 0.3);
    }

    // Clipping gives the same harmonics as the distortion page.
    let clipper = circuit("R1 1k IN OUT\nD1 1N4148 A=OUT K=GND\nD2 1N4148 A=GND K=OUT");
    let mut setup = Setup::guess(&clipper);
    "1".clone_into(&mut setup.level);
    let netlist = written(&clipper, &setup);
    let [_, wave] = waveforms(&netlist, Spread::Typical, &stop).unwrap();
    let expected = wave.distortion(1000.0).unwrap();
    let signal = sine(1000.0, 1.0, 0.1);
    let found = play_through(&netlist, Spread::Typical, &signal, &stop).unwrap();
    let share = |n: f64| strength(&found, n * 1000.0) / strength(&found, 1000.0);
    assert_near(share(3.0), expected.harmonics[1], 0.002);
    assert_near(share(9.0), expected.harmonics[7], 0.002);
    // 25 kHz and up don't fit, and would come back as other notes.
    assert!(share(23.0 / 2.0) < 1e-3);

    stop.stop();
    let stopped = play_through(&netlist, Spread::Typical, &signal, &stop);
    assert_eq!(stopped, Err(Error::Stopped));
}

fn pedal() -> Circuit {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kicad/pedal");
    let drawing = kicad::load(&folder.join("pedal.kicad_sch"), &folder).unwrap();
    Circuit::from_scene(&drawing.scene)
}

#[test]
fn a_schematic_can_be_simulated_as_it_is() {
    let circuit = pedal();
    let mut setup = Setup::guess(&circuit);
    assert_eq!(setup.input.as_deref(), Some("Net-(J1-Tip)"));
    assert_eq!(setup.output.as_deref(), Some("/Output stage/OUT"));
    assert_eq!(setup.supplies.len(), 1);

    // Only the logic chip has no model.
    let blocked = netlist::write(&circuit, &setup, &Library::default()).unwrap_err();
    let parts: Vec<_> = blocked.parts.iter().map(|part| &part.reference).collect();
    assert_eq!(parts, ["U2"]);
    setup.picks.insert("U2".to_owned(), Pick::LeaveOut);
    let netlist = written(&circuit, &setup);
    let (bias, response) = bias_and_response(&netlist, Spread::Typical, &Stop::default()).unwrap();
    // The bias is half the supply, and the gain 1 + 100k / 4k7.
    assert_near(bias[&circuit.net("/BOOST").unwrap()], 4.5, 0.1);
    let gain = response.iter().find(|p| p[0] >= 1000.0).unwrap()[1];
    assert_near(gain, 20.0 * (1.0 + 100.0 / 4.7f64).log10(), 0.3);
}
