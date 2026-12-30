//! Drives the whole window the way a user would, without a display.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use ehelper::app::App;
use ehelper::db;
use ehelper::projects::Store;
use ehelper::updates::system::System;
use ehelper::updates::ui::UpdatesPage;

/// A computer with an old KiCad, so that the tests don't depend on this one.
struct OldKicad;

impl System for OldKicad {
    fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
        let policy = "  Installed: 9.0.7-0~ubuntu24.04.1\n  Candidate: 9.0.7-0~ubuntu24.04.1\n";
        (program == "apt-cache" && arguments == ["policy", "kicad"]).then(|| policy.to_owned())
    }

    fn find(&self, _program: &str) -> Option<PathBuf> {
        None
    }

    fn download(&self, url: &str) -> Result<String, String> {
        let text = if url.contains("gitlab.com") {
            r#"[{"name":"10.0.9"}]"#
        } else if url.contains("launchpad.net") {
            r#"{"entries":[{"binary_package_version":"10.0.9-0~ubuntu24.04.1"}]}"#
        } else {
            return Err("no answer".to_owned());
        };
        Ok(text.to_owned())
    }

    fn ubuntu(&self) -> Option<String> {
        Some("noble".to_owned())
    }
}

type Window = Harness<'static, Option<App>>;

fn window(data: &Path) -> Window {
    let database = data.join("test.db");
    let mut window = Harness::builder()
        .with_size([1200.0, 800.0])
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    let store = Store::new(db::open(&database).unwrap());
                    let answers = database.with_file_name("updates.json");
                    let updates = UpdatesPage::new(Arc::new(OldKicad), &answers);
                    App::new(store, updates, ui.ctx()).unwrap()
                })
                .show(ui);
            },
            None,
        );
    window.run_steps(3);
    window
}

fn click(window: &mut Window, label: &str) {
    // The same words can also be a heading, so prefer the button.
    let button = window.query_by_role_and_label(Role::Button, label);
    button.unwrap_or_else(|| window.get_by_label(label)).click();
    window.run_steps(3);
}

fn type_into(window: &mut Window, label: &str, text: &str) {
    let field = window.get_by_role_and_label(Role::TextInput, label);
    field.focus();
    window.run_steps(1);
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.run_steps(1);
    window
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    window.run_steps(3);
}

fn wait_for(window: &mut Window, label: &str) {
    let start = Instant::now();
    while window.query_by_label(label).is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "no “{label}”");
        thread::sleep(Duration::from_millis(10));
        window.run_steps(1);
    }
}

fn add_project(window: &mut Window, folder: &Path, name: &str) {
    click(window, "Add project…");
    type_into(window, "Folder", folder.to_str().unwrap());
    type_into(window, "Name", name);
    click(window, "Add");
}

#[test]
fn saves_a_calculation_to_a_project_and_opens_it_again() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(folder.path().join("fuzz.kicad_sch"), "").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "fuzz.kicad_sch");

    click(&mut app, "Calculators");
    click(&mut app, "RC filter");
    type_into(&mut app, "Resistor", "10k");
    type_into(&mut app, "Capacitor", "10n");
    assert!(app.query_by_label("1.592 kHz").is_some());
    type_into(&mut app, "Save as", "Treble cut");
    click(&mut app, "Save");

    // A new window reads everything back from disk.
    drop(app);
    let mut app = window(data.path());
    click(&mut app, "Fuzz");
    assert!(app.query_by_label("Treble cut").is_some());
    click(&mut app, "Open");
    assert!(app.query_by_label("1.592 kHz").is_some());
    type_into(&mut app, "Capacitor", "1n");
    click(&mut app, "Update");
    click(&mut app, "Projects");
    assert!(app.query_by_label("15.92 kHz").is_some());
    assert!(app.query_by_label("1.592 kHz").is_none());
}

#[test]
fn leaving_a_note_saves_it_but_never_over_an_outside_change() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    click(&mut app, "New note…");
    type_into(&mut app, "Title", "Bias");
    click(&mut app, "Create");
    let path = folder.path().join("notes/bias.md");

    let write = |app: &mut Window, text: &str| {
        app.get_by_role(Role::MultilineTextInput).focus();
        app.run_steps(1);
        app.get_by_role(Role::MultilineTextInput).type_text(text);
        app.run_steps(1);
    };
    write(&mut app, "first");
    click(&mut app, "Calculators");
    assert!(fs::read_to_string(&path).unwrap().contains("first"));

    click(&mut app, "Projects");
    write(&mut app, "second");
    fs::write(&path, "from another editor").unwrap();
    click(&mut app, "Calculators");
    assert_eq!(fs::read_to_string(&path).unwrap(), "from another editor");
    click(&mut app, "Keep what's here");
    assert!(fs::read_to_string(&path).unwrap().contains("second"));
}

#[test]
fn removing_a_project_leaves_its_folder_alone() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(folder.path().join("fuzz.kicad_sch"), "keep me").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    click(&mut app, "Remove…");
    click(&mut app, "Remove");
    assert!(app.query_by_label("Fuzz").is_none());
    let kept = fs::read_to_string(folder.path().join("fuzz.kicad_sch")).unwrap();
    assert_eq!(kept, "keep me");
}

#[test]
fn color_bands_and_value_follow_each_other() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "Identify parts");
    click(&mut app, "Band 3: Orange");
    assert!(app.query_by_label("47 kΩ ±5%").is_some());
    type_into(&mut app, "Value", "220");
    assert!(app.query_by_label("220 Ω ±5%").is_some());
}

/// Also fails if a label uses a character that the app's fonts don't have.
#[test]
fn every_calculator_can_be_shown() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "Calculators");
    for calculator in ehelper::calculators::ALL {
        click(&mut app, calculator.name);
        assert!(app.query_by_label(calculator.summary).is_some());
    }
}

fn copy_pedal(folder: &Path) {
    let pedal = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kicad/pedal");
    for name in [
        "pedal.kicad_pro",
        "pedal.kicad_sch",
        "output.kicad_sch",
        "pedal.kicad_pcb",
    ] {
        fs::copy(pedal.join(name), folder.join(name)).unwrap();
    }
}

fn find_in_drawing(window: &mut Window, text: &str) {
    let find = |window: &Window| {
        let fields = window.query_all_by_role(Role::TextInput);
        fields.last().unwrap().clone().focus();
    };
    find(window);
    window.run_steps(1);
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.run_steps(1);
    let fields = window.query_all_by_role(Role::TextInput);
    fields.last().unwrap().type_text(text);
    window.run_steps(1);
    window.key_press(egui::Key::Enter);
    window.run_steps(3);
}

#[test]
fn a_schematic_shows_its_parts_and_connections() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_pedal(folder.path());
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "pedal.kicad_sch");
    click(&mut app, "pedal.kicad_sch");
    wait_for(&mut app, "Main sheet");

    find_in_drawing(&mut app, "u1a");
    assert!(app.query_by_label("Package_DIP:DIP-8").is_some());
    // From the part to a net, and from there to a part on the other sheet.
    click(&mut app, "/BOOST");
    assert!(app.query_by_label("4 pins").is_some());
    click(&mut app, "C6");
    assert!(app.query_by_label("1u").is_some());

    // The part is now in the middle, so a click there selects it again.
    let clear = egui::pos2(500.0, 780.0);
    let middle = egui::pos2(720.0, 465.0);
    for (at, selected) in [(clear, false), (middle, true)] {
        click_at(&mut app, at);
        assert_eq!(app.query_by_label("1u").is_some(), selected, "at {at}");
    }

    // KiCad saves a new value, and the part stays selected.
    let sheet = folder.path().join("output.kicad_sch");
    let text = fs::read_to_string(&sheet).unwrap();
    fs::write(&sheet, text.replace("\"1u\"", "\"2u2\"")).unwrap();
    app.run_steps(130);
    wait_for(&mut app, "2u2");
}

#[test]
fn a_board_hides_layers_and_a_damaged_one_says_so() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_pedal(folder.path());
    fs::write(folder.path().join("broken.kicad_pcb"), "(kicad_pcb (").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "pedal.kicad_pcb");
    click(&mut app, "pedal.kicad_pcb");
    wait_for(&mut app, "F.Silkscreen");
    // The arrow keys still go through the files, here to the damaged board and back.
    press(&mut app, egui::Key::ArrowUp);
    wait_for(&mut app, "Try again");
    press(&mut app, egui::Key::ArrowDown);
    wait_for(&mut app, "F.Silkscreen");
    let shown = |app: &Window, layer: &str| {
        let toggled = app.get_by_role_and_label(Role::CheckBox, layer);
        toggled.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(shown(&app, "F.Cu") && shown(&app, "B.Cu"));
    click(&mut app, "Front");
    assert!(shown(&app, "F.Cu") && !shown(&app, "B.Cu"));
    find_in_drawing(&mut app, "u1");
    assert!(app.query_by_label("Front of the board").is_some());
}

fn click_at(window: &mut Window, at: egui::Pos2) {
    window.hover_at(at);
    window.run_steps(1);
    for pressed in [true, false] {
        window.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        window.run_steps(1);
    }
    window.run_steps(3);
}

/// Needs ngspice installed.
#[test]
fn a_pedal_is_simulated_and_remembers_its_settings() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let drive = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/simulation/drive");
    for name in ["drive.kicad_pro", "drive.kicad_sch"] {
        fs::copy(drive.join(name), folder.path().join(name)).unwrap();
    }
    let open = |app: &mut Window| {
        wait_for(app, "drive.kicad_sch");
        click(app, "drive.kicad_sch");
        wait_for(app, "Simulate");
        click(app, "Simulate");
        click(app, "Distortion");
        wait_for(app, "Total harmonic distortion");
    };
    let knob = |app: &Window| {
        let sliders = app.query_all_by_role(Role::Slider);
        let values: Vec<_> = sliders
            .map(|s| s.accesskit_node().numeric_value())
            .collect();
        values
    };
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Drive");
    open(&mut app);
    assert_eq!(knob(&app), [Some(50.0), Some(50.0)]);
    // The JFET has three versions, and the level is a field that can be wrong.
    assert!(app.query_by_label("Typical").is_some());
    type_into(&mut app, "Level", "loud");
    assert!(app.query_by_label("Level: “loud” isn't a value").is_some());
    assert!(app.query_by_label("Total harmonic distortion").is_none());
    type_into(&mut app, "Level", "10m");
    wait_for(&mut app, "Total harmonic distortion");
    click(&mut app, "High");

    // One pot at several positions.
    app.get_by_role_and_label(Role::ComboBox, "Sweep").click();
    app.run_steps(3);
    click(&mut app, "RV1 A500k Drive");
    app.run_steps(3);
    assert!(app.query_by_label("Total harmonic distortion").is_none());

    // The example needs no file. Without a sound device, playing it says so.
    click(&mut app, "Recording");
    type_into(&mut app, "Length", "90");
    let problem = "The length has to be between 0.1 and 60 seconds";
    assert!(app.query_by_label(problem).is_some());
    type_into(&mut app, "Length", "0.2");
    wait_for(&mut app, "5.0 s");
    click(&mut app, "Run");
    wait_for(&mut app, "Save the result…");
    let old = "The settings changed. Run it again to hear them.";
    assert!(app.query_by_label(old).is_none());
    type_into(&mut app, "Length", "0.3");
    assert!(app.query_by_label(old).is_some());
    type_into(&mut app, "Length", "0.2");
    assert!(app.query_by_label(old).is_none());
    click(&mut app, "Distortion");
    app.get_by_role_and_label(Role::ComboBox, "Sweep").click();
    app.run_steps(3);
    click(&mut app, "No pot");

    drop(app);
    let mut app = window(data.path());
    click(&mut app, "Drive");
    open(&mut app);
    let level = app.get_by_role_and_label(Role::TextInput, "Level");
    assert_eq!(level.accesskit_node().value().as_deref(), Some("10m"));
}

#[test]
fn a_part_without_a_model_is_asked_about() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_pedal(folder.path());
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "pedal.kicad_sch");
    click(&mut app, "pedal.kicad_sch");
    wait_for(&mut app, "Simulate");
    click(&mut app, "Simulate");
    assert!(app.query_by_label("There is no model for “4013”").is_some());
    app.get_by_role(Role::ComboBox).click();
    app.run_steps(3);
    click(&mut app, "Leave it out");
    assert!(app.query_by_label("There is no model for “4013”").is_none());
    click(&mut app, "Waveform");
    assert!(app.query_by_label("Show the input").is_some());
}

#[test]
fn typing_a_part_number_shows_its_pins() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "Look up parts");
    type_into(&mut app, "Part number or type", "bs170");
    assert!(
        app.query_by_label("TO-92: 1 Drain, 2 Gate, 3 Source")
            .is_some()
    );
    type_into(&mut app, "Part number or type", "XYZ123");
    assert!(app.query_by_label("“XYZ123” isn't in the list.").is_some());
}

#[test]
fn a_part_is_added_edited_and_deleted() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "My parts");
    type_into(&mut app, "Add or find parts", "xq128");
    press(&mut app, egui::Key::Enter);

    click(&mut app, "Look up parts");
    type_into(&mut app, "Part number or type", "xq128");
    click(&mut app, "Add a part…");
    click(&mut app, "Save part");
    assert!(app.query_by_label("Choose a category").is_some());
    app.get_by_role_and_label(Role::ComboBox, "Category")
        .click();
    app.run_steps(3);
    click(&mut app, "Bipolar transistors");
    type_into(&mut app, "What it is", "PNP, germanium");
    click(&mut app, "Add pins");
    for (pin, name) in [
        ("Pin 1", "Collector"),
        ("Pin 2", "Base"),
        ("Pin 3", "Emitter"),
    ] {
        type_into(&mut app, pin, name);
    }
    click(&mut app, "Save part");
    let pins = "TO-92: 1 Collector, 2 Base, 3 Emitter";
    assert!(app.query_by_label(pins).is_some());
    assert!(app.query_by_label("XQ128 in my parts:").is_some());

    // My parts takes over the category, also after a restart.
    drop(app);
    let mut app = window(data.path());
    click(&mut app, "My parts");
    assert!(app.query_by_label("Bipolar transistors").is_some());
    click(&mut app, "XQ128");
    assert!(app.query_by_label(pins).is_some());

    // A form with something in it isn't lost by leaving the page.
    click(&mut app, "Edit");
    type_into(&mut app, "What it is", "PNP, leaky");
    click(&mut app, "My parts");
    click(&mut app, "XQ128");
    assert!(
        app.query_by_label("Save or cancel this to see XQ128")
            .is_some()
    );
    click(&mut app, "Save part");
    assert!(app.query_by_label("PNP, leaky").is_some());

    click(&mut app, "Delete");
    assert!(app.query_by_label(pins).is_none());
    click(&mut app, "Undo");
    assert!(app.query_by_label(pins).is_some());

    // A built-in part that was deleted is still offered.
    type_into(&mut app, "Part number or type", "bs170");
    click(&mut app, "Delete");
    assert!(app.query_by_label("“bs170” isn't in the list.").is_some());
    click(&mut app, "Restore BS170");
    assert!(
        app.query_by_label("TO-92: 1 Drain, 2 Gate, 3 Source")
            .is_some()
    );
}

/// Also fails if a drawing or value uses a character that the app's fonts don't have.
#[test]
fn every_part_can_be_shown() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "Look up parts");
    for part in ehelper::parts::all() {
        type_into(&mut app, "Part number or type", &part.name);
        assert!(app.query_by_label(&part.kind).is_some(), "{}", part.name);
    }
}

fn press(window: &mut Window, key: egui::Key) {
    window.key_press(key);
    window.run_steps(3);
}

#[test]
fn arrow_keys_go_through_files_and_images() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='400' height='800'/>";
    for name in ["a.svg", "b.svg"] {
        fs::write(folder.path().join(name), svg).unwrap();
    }
    fs::write(folder.path().join("z.txt"), "").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "a.svg");
    // The list and the open file both show the name.
    let is_open = |app: &Window, name: &str| app.query_all_by_label(name).count() == 2;

    press(&mut app, egui::Key::ArrowDown);
    assert!(is_open(&app, "a.svg"));
    click(&mut app, "Fit width");
    press(&mut app, egui::Key::ArrowRight);
    assert!(is_open(&app, "b.svg"));
    press(&mut app, egui::Key::ArrowRight);
    assert!(is_open(&app, "b.svg"), "right stays within the images");
    press(&mut app, egui::Key::ArrowDown);
    assert!(is_open(&app, "z.txt"));
    press(&mut app, egui::Key::ArrowUp);
    click(&mut app, "Previous");
    assert!(is_open(&app, "a.svg"));
}

#[test]
fn csv_edits_are_saved_and_can_be_undone() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = folder.path().join("bom.csv");
    fs::write(&path, "Ref,Value\nR1,4k7\nR2,10k\n").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "bom.csv");
    click(&mut app, "bom.csv");

    type_into(&mut app, "B2", "47k, 1%");
    press(&mut app, egui::Key::Enter);
    app.get_by_role_and_label(Role::TextInput, "B3")
        .type_text("0");
    app.run_steps(3);
    // The arrow keys belong to the cell while it is being typed in.
    press(&mut app, egui::Key::ArrowDown);
    click(&mut app, "Add row");
    click(&mut app, "Calculators");
    let edited = "Ref,Value\nR1,\"47k, 1%\"\nR2,10k0\n,\n";
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);

    click(&mut app, "Projects");
    for _ in 0..3 {
        click(&mut app, "Undo");
    }
    click(&mut app, "Calculators");
    let original = "Ref,Value\nR1,4k7\nR2,10k\n";
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn offers_a_newer_kicad() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    wait_for(&mut app, "Updates (1)");
    click(&mut app, "Updates (1)");
    wait_for(&mut app, "Update to KiCad 10.0.9");
    wait_for(&mut app, "sourceforge.net can't be reached (no answer)");
    click(&mut app, "What this runs");
    wait_for(&mut app, "Copy");
    app.get_by_label_contains("sudo add-apt-repository -y -n ppa:kicad/kicad-10.0-releases");

    // The answers are there at the next start, without asking again.
    let saved = fs::read_to_string(data.path().join("updates.json")).unwrap();
    assert!(saved.contains("\"package\""), "{saved}");
}

#[test]
fn parts_are_added_and_changed_without_leaving_the_box() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "My parts");
    // The box has the focus from the start, and again after each Enter.
    for text in ["4k7", "tl072 low, red LED"] {
        app.event(egui::Event::Text(text.to_owned()));
        app.run_steps(2);
        press(&mut app, egui::Key::Enter);
    }
    assert!(app.query_by_label("Added 2 parts").is_some());
    click(&mut app, "4.7 kΩ: Out");
    // Clicking a button doesn't take the focus away.
    app.event(egui::Event::Text("4k7".to_owned()));
    app.run_steps(2);
    assert!(app.query_by_label("red LED").is_none());
    type_into(&mut app, "Add or find parts", " ");
    click(&mut app, "Remove red LED");
    click(&mut app, "Undo");
    assert!(app.query_by_label("red LED").is_some());

    type_into(&mut app, "Add or find parts", "4700");
    assert!(app.query_by_label("red LED").is_none());
    assert!(
        app.query_by_label("Enter changes 4.7 kΩ from out to have")
            .is_some()
    );
    type_into(&mut app, "Add or find parts", " ");
    click(&mut app, "Shopping list (2)");
    assert!(app.query_by_label("red LED").is_none());

    // The other pages show and change the same list.
    click(&mut app, "Identify parts");
    // Once for the color bands and once for the SMD code.
    assert_eq!(app.query_all_by_label("4.7 kΩ in my parts:").count(), 2);
    click(&mut app, "100 nF: Have");
    click(&mut app, "My parts");
    click(&mut app, "TL072");
    click(&mut app, "TL072: Have");

    drop(app);
    let mut app = window(data.path());
    click(&mut app, "My parts");
    assert!(app.query_by_label("All (4)").is_some());
    click(&mut app, "Shopping list (1)");
    click(&mut app, "Got everything");
    assert!(app.query_by_label("Nothing is low or out.").is_some());
}

#[test]
fn a_range_adds_an_assortment_but_keeps_known_levels() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "My parts");
    app.event(egui::Event::Text("10k low".to_owned()));
    app.run_steps(2);
    press(&mut app, egui::Key::Enter);
    click(&mut app, "Add a range…");
    click(&mut app, "Add 60 values");
    assert!(app.query_by_label("All (61)").is_some());
    assert!(app.query_by_label("Shopping list (1)").is_some());
    click(&mut app, "Undo");
    assert!(app.query_by_label("All (1)").is_some());
}

#[test]
fn a_note_shows_its_diagrams_and_the_text_of_a_broken_one() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = folder.path().join("chain.md");
    let good = "```mermaid\nflowchart LR\n  Guitar --> Fuzz\n```\n";
    let broken = "```mermaid\nflowchart LR\n  A[Guitar --> B\n```\n";
    // The same diagram twice must not confuse the window.
    fs::write(&path, format!("# Chain\n\n{good}\n{good}\n{broken}\nEnd")).unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "chain.md");
    click(&mut app, "chain.md");
    click(&mut app, "Preview");

    assert_eq!(app.query_all_by_label("Diagram").count(), 2);
    let text = "flowchart LR\n  A[Guitar --> B";
    assert!(app.query_by_label(text).is_some());
    let problem = "Can't draw this diagram";
    assert!(app.query_by_label_contains(problem).is_some());
    assert!(app.query_by_label("End").is_some());

    // The drawing follows the text.
    click(&mut app, "Both");
    app.get_by_role(Role::MultilineTextInput).focus();
    app.run_steps(1);
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.run_steps(1);
    app.get_by_role(Role::MultilineTextInput).type_text(good);
    app.run_steps(3);
    assert_eq!(app.query_all_by_label("Diagram").count(), 1);
    assert!(app.query_by_label_contains(problem).is_none());
}

#[test]
fn a_note_can_be_ticked_off_and_followed_in_the_preview() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = folder.path().join("todo.md");
    let filler = "Text\n\n".repeat(60);
    let text = format!(
        "Go to [the parts](#parts--tools).\n\n- [ ] Etch é\n  - [x] Drill\n\n\
         | Part | Done |\n|---|---|\n| R1 | **yes** |\n\n{filler}## Parts & tools\n\n{filler}"
    );
    fs::write(&path, &text).unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "todo.md");
    click(&mut app, "todo.md");
    click(&mut app, "Preview");
    assert!(app.query_by_label("yes").is_some());

    for label in ["Etch é", "Drill"] {
        app.get_by_role_and_label(Role::CheckBox, label).click();
        app.run_steps(3);
    }
    // Leaving the note saves it.
    click(&mut app, "Calculators");
    let ticked = text.replace("[ ] Etch", "[x] Etch");
    let ticked = ticked.replace("[x] Drill", "[ ] Drill");
    assert_eq!(fs::read_to_string(&path).unwrap(), ticked);

    click(&mut app, "Projects");
    let heading = |app: &Window| app.get_by_label("Parts & tools").rect().top();
    assert!(heading(&app) > 800.0);
    app.get_by_role_and_label(Role::Link, "the parts").click();
    // Scrolling there takes a moment.
    app.run_steps(60);
    let top = heading(&app);
    assert!((50.0..250.0).contains(&top), "{top}");
}

#[test]
fn a_note_shows_the_images_in_its_folders() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let save = |name: &str, width, height| {
        let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 60, 20, 255]));
        picture.save(folder.path().join(name)).unwrap();
    };
    for name in ["notes", "photos", "other"] {
        fs::create_dir(folder.path().join(name)).unwrap();
    }
    save("notes/near.png", 101, 50);
    save("photos/my board.png", 102, 50);
    save("notes/still.webp", 103, 50);
    save("other/near.png", 105, 50);
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="104" height="50"/>"#;
    fs::write(folder.path().join("photos/plan.svg"), svg).unwrap();
    let links = [
        "near.png",
        "../photos/my%20board.png",
        "still.webp",
        "/photos/plan.svg",
        "later.png",
    ];
    let text = links.map(|link| format!("![]({link})\n\n")).concat();
    fs::write(folder.path().join("notes/bias.md"), text).unwrap();
    fs::write(folder.path().join("other/near.md"), "![](near.png)").unwrap();

    let mut app = window(data.path());
    // The tests have no font with the warning sign that stands in for a missing picture.
    app.ctx
        .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    add_project(&mut app, folder.path(), "Fuzz");
    wait_for(&mut app, "notes/bias.md");
    click(&mut app, "notes/bias.md");
    click(&mut app, "Preview");
    // Whatever can't be shown is a small warning sign instead.
    wait_for_images(&mut app, &[101, 102, 103, 104]);

    // A picture that is added later appears without opening the note again.
    save("notes/later.png", 106, 50);
    wait_for_images(&mut app, &[101, 102, 103, 104, 106]);

    // The same link in another folder is another picture.
    click(&mut app, "other/near.md");
    wait_for_images(&mut app, &[105]);
}

/// Waits until the pictures more than 100 points wide have just these widths.
fn wait_for_images(window: &mut Window, expected: &[i32]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        window.run_steps(2);
        let images = window.query_all_by_role(Role::Image);
        let mut widths: Vec<i32> = images.map(|i| i.rect().width().round() as i32).collect();
        widths.retain(|width| *width > 100);
        widths.sort_unstable();
        if widths == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{widths:?} instead of {expected:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_schematic_lists_the_parts_that_are_missing() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_pedal(folder.path());
    let mut app = window(data.path());
    click(&mut app, "My parts");
    let parts = "22n, 1M, 100k, 4k7 low, 10k 1%, 10u 25V, 1u, 470k, tl072cp, 2n3904, red LED";
    app.event(egui::Event::Text(parts.to_owned()));
    app.run_steps(2);
    press(&mut app, egui::Key::Enter);

    click(&mut app, "Projects");
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "pedal.kicad_sch");
    click(&mut app, "pedal.kicad_sch");
    wait_for(&mut app, "Missing parts");
    click(&mut app, "Missing parts");
    // The 4.7 µF capacitor, the BC549s and the 4013. The parts that aren't fitted don't count.
    assert!(app.query_by_label("3 of 14 missing").is_some());
    assert!(app.query_by_label("47 pF").is_none());
    // Two of the parts are on another sheet, which opens with a click.
    click(&mut app, "Q3");

    click(&mut app, "Add to shopping list");
    click(&mut app, "BC549: Have");
    assert!(app.query_by_label("2 of 14 missing").is_some());
    click(&mut app, "Undo");
    assert!(app.query_by_label("3 of 14 missing").is_some());
    click(&mut app, "My parts");
    assert!(app.query_by_label("Shopping list (4)").is_some());
}

/// The smallest PDF with a line of text on its second page.
fn pdf_with(text: &str) -> String {
    let content = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let page = "/Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]";
    format!(
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
         2 0 obj<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>endobj\n\
         3 0 obj<<{page}>>endobj\n\
         4 0 obj<<{page}/Contents 5 0 R/Resources<</Font<</F1 6 0 R>>>>>>endobj\n\
         5 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n\
         6 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
         trailer<</Root 1 0 R>>\n%%EOF\n",
        content.len()
    )
}

fn wait_for_part(window: &mut Window, label: &str) {
    let start = Instant::now();
    while window.query_all_by_label_contains(label).next().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "no “{label}”");
        thread::sleep(Duration::from_millis(10));
        window.run_steps(1);
    }
}

fn click_part(window: &mut Window, label: &str) {
    wait_for_part(window, label);
    window.get_by_label_contains(label).click();
    window.run_steps(3);
}

#[test]
fn finds_text_in_documents_and_opens_it_there() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_pedal(folder.path());
    let write = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
    write("ideas.md", "# Ideas\n\nThe TL072 is quiet.\n");
    write("prices.csv", "Part,Price\nTL072,0.80\n");
    write("amp.pdf", &pdf_with("Use a TL072 here"));
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "ideas.md");

    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    app.run_steps(2);
    app.event(egui::Event::Text("tl072".to_owned()));
    app.run_steps(3);
    wait_for(&mut app, "ideas.md (1)");
    wait_for(&mut app, "pedal.kicad_sch (3)");
    // Until then, a new result can move the others away from under a click.
    let start = Instant::now();
    while app.query_by_label("Searching…").is_some() {
        assert!(start.elapsed() < Duration::from_secs(20), "still searching");
        thread::sleep(Duration::from_millis(10));
        app.run_steps(1);
    }

    click_part(&mut app, "Page 2");
    wait_for(&mut app, "of 2");
    app.run_steps(3);
    let page = |app: &Window| app.get_by_label("Page").value();
    assert_eq!(page(&app).as_deref(), Some("2"));

    click_part(&mut app, "A2  ");
    let cell = app.get_by_role_and_label(Role::TextInput, "A2");
    assert_eq!(cell.value().as_deref(), Some("TL072"));

    // The part is selected on the drawing, so its details are shown.
    app.query_all_by_label_contains("U1 · TL072")
        .next()
        .unwrap()
        .click();
    app.run_steps(3);
    wait_for(&mut app, "U1A");

    // The next result down, without the mouse, and back up to the note.
    click_part(&mut app, "Line 3");
    let note = |app: &Window| app.query_by_role(Role::MultilineTextInput).is_some();
    assert!(
        note(&app),
        "a note opens for editing, where the text is marked"
    );
    press(&mut app, egui::Key::ArrowDown);
    assert!(!note(&app));
    press(&mut app, egui::Key::ArrowUp);
    assert!(note(&app));

    // What is typed in the note can be found once it is saved.
    app.get_by_role(Role::MultilineTextInput).focus();
    app.run_steps(1);
    app.get_by_role(Role::MultilineTextInput)
        .type_text("Also TL072CP. ");
    app.run_steps(8);
    wait_for(&mut app, "ideas.md (2)");

    click(&mut app, "Clear");
    assert!(app.query_by_label("In documents").is_none());
    assert!(note(&app));
}

/// The texts that were copied while running a few frames.
fn copied(window: &mut Window) -> Vec<String> {
    let mut texts = vec![];
    for _ in 0..3 {
        window.step();
        for command in &window.output().platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                texts.push(text.clone());
            }
        }
    }
    texts
}

#[test]
fn a_pdf_is_paged_through_and_its_text_copied() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = folder.path().join("amp.pdf");
    fs::write(&path, pdf_with("Use a TL072 here")).unwrap();
    fs::write(folder.path().join("broken.pdf"), "%PDF-1.4").unwrap();
    let mut app = window(data.path());
    add_project(&mut app, folder.path(), "Boost");
    wait_for(&mut app, "amp.pdf");
    click(&mut app, "amp.pdf");
    wait_for(&mut app, "of 2");
    app.run_steps(3);

    let page = |app: &Window| app.get_by_label("Page").value();
    assert_eq!(page(&app).as_deref(), Some("1"));
    for (key, expected) in [
        (egui::Key::ArrowRight, "2"),
        (egui::Key::ArrowLeft, "1"),
        (egui::Key::End, "2"),
        (egui::Key::Home, "1"),
    ] {
        press(&mut app, key);
        assert_eq!(page(&app).as_deref(), Some(expected), "{key:?}");
    }
    click(&mut app, "Next");
    assert_eq!(page(&app).as_deref(), Some("2"));

    // The whole page is in view, so its place on screen is easy to work out.
    click(&mut app, "Fit");
    press(&mut app, egui::Key::End);
    let view = egui::Rect::from_min_max(egui::pos2(490.0, 200.0), egui::pos2(1190.0, 790.0));
    let start = Instant::now();
    let word = 'found: loop {
        assert!(start.elapsed() < Duration::from_secs(20), "no text");
        for x in (view.left() as i32..view.right() as i32).step_by(12) {
            for y in (view.top() as i32..view.bottom() as i32).step_by(6) {
                app.hover_at(egui::pos2(x as f32, y as f32));
                app.step();
                if app.output().platform_output.cursor_icon == egui::CursorIcon::Text {
                    break 'found egui::pos2(x as f32, y as f32);
                }
            }
        }
    };
    let press_mouse = |app: &mut Window, at: egui::Pos2, pressed: bool| {
        app.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        app.step();
    };
    // From before the first word to beyond the last.
    let (before, beyond) = (word - egui::vec2(30.0, 0.0), word + egui::vec2(300.0, 0.0));
    press_mouse(&mut app, before, true);
    app.hover_at(beyond);
    app.step();
    press_mouse(&mut app, beyond, false);
    app.event(egui::Event::Copy);
    assert_eq!(copied(&mut app), ["Use a TL072 here"]);

    press(&mut app, egui::Key::ArrowDown);
    wait_for(&mut app, "This file is damaged or has a password.");
}

#[test]
fn parts_have_types_ratings_and_categories() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "My parts");
    let add = |app: &mut Window, text: &str| {
        type_into(app, "Add or find parts", text);
        press(app, egui::Key::Enter);
    };
    // A chosen type stays for the next parts.
    type_into(&mut app, "Add or find parts", "10k");
    click(&mut app, "metal film");
    click(&mut app, "1%");
    add(&mut app, "10k");
    add(&mut app, "22k");
    assert!(app.query_by_label("Added 22 kΩ metal film 1%").is_some());

    // "10k" now means the chosen type, and either of the two without a choice.
    add(&mut app, "10k carbon 5%, 22n film 50V, 47n film");
    type_into(&mut app, "Add or find parts", "10k low");
    let hint = "Enter changes 10 kΩ metal film 1% from have to low";
    assert!(app.query_by_label(hint).is_some());
    click(&mut app, "metal film");
    click(&mut app, "1%");
    let question = "Which one? You have 10 kΩ carbon film 5% and 10 kΩ metal film 1%. \
                    Type more of it, or pick below.";
    assert!(app.query_by_label(question).is_some());

    // Several at once, and then one.
    type_into(&mut app, "Add or find parts", " ");
    click(&mut app, "Set type and ratings of 2…");
    click(&mut app, "100V");
    click(&mut app, "Save");
    let change = "Change 22 nF film 50V";
    assert!(app.query_by_label(change).is_some(), "it was set already");
    assert!(app.query_by_label("Change 47 nF film 100V").is_some());
    click(&mut app, change);
    click(&mut app, "polyester");
    click(&mut app, "Save");
    assert!(app.query_by_label("Change 22 nF polyester 50V").is_some());
    type_into(&mut app, "Add or find parts", "polyester");
    assert!(app.query_by_label("Change 47 nF film 100V").is_none());

    // The number shows what it is, and a wrong guess can be put right.
    add(&mut app, "ss9018, gizmo");
    type_into(&mut app, "Add or find parts", " ");
    assert!(app.query_by_label("Bipolar transistors").is_some());
    click(&mut app, "Change gizmo");
    type_into(&mut app, "Name", "Gizmo 2");
    type_into(&mut app, "or a new one", "Synth parts");
    click(&mut app, "Save");
    drop(app);
    let mut app = window(data.path());
    click(&mut app, "My parts");
    assert!(app.query_by_label("Synth parts").is_some());
    click(&mut app, "Change Gizmo 2");
    click(&mut app, "Hardware");
    click(&mut app, "Save");
    assert!(app.query_by_label("Synth parts").is_none());
    assert!(app.query_by_label("Moved Gizmo 2 to Hardware").is_some());
}
