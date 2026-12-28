//! Drives the whole window the way a user would, without a display.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Role};
use egui_kittest::{Harness, kittest::Queryable};
use ehelper::app::App;
use ehelper::db;
use ehelper::projects::Store;

type Window = Harness<'static, Option<App>>;

fn window(data: &Path) -> Window {
    let database = data.join("test.db");
    let mut window = Harness::builder()
        .with_size([1200.0, 800.0])
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    let store = Store::new(db::open(&database).unwrap());
                    App::new(store, ui.ctx()).unwrap()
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
        assert!(start.elapsed() < Duration::from_secs(5), "no “{label}”");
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

/// Also fails if a drawing or value uses a character that the app's fonts don't have.
#[test]
fn every_part_can_be_shown() {
    let data = tempfile::tempdir().unwrap();
    let mut app = window(data.path());
    click(&mut app, "Look up parts");
    for part in ehelper::parts::ALL.iter() {
        type_into(&mut app, "Part number or type", &part.name);
        assert!(app.query_by_label(&part.kind).is_some(), "{}", part.name);
    }
}
