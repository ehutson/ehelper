# ehelper

A native desktop workbench for electronics projects on Ubuntu, focused on guitar pedals and solid-state audio.

- **Projects:** point it at a folder you already have. It lists the files by kind, shows images, edits Markdown notes with a preview, edits CSV files in a grid, and opens everything else in its own app. The arrow keys move through the files.
- **Calculators:** op-amp, transistor and JFET stages, RC filters, Big Muff, Fender/Marshall/Vox and Baxandall tone controls, dividers, LED resistors, power supplies, power amps and heatsinks, levels, and standard values. Those about a circuit draw it with your values. Results can be saved to a project and reopened.
- **Look up parts:** pin orders, key values and datasheets for common pedal and solid-state audio parts, by number or type.
- **Identify parts:** resistor color bands in both directions, capacitor markings, and SMD resistor codes.

Values can be typed the way they appear on a schematic: `4k7`, `47n`, `2M2`, `0.047u`.

## Install

You need [Rust](https://rustup.rs) 1.95 or later and a C compiler (`sudo apt install build-essential`).

```sh
cargo install cargo-deb
cargo deb
sudo apt install ./target/debian/ehelper_*.deb
```

To try it without installing, use `cargo run --release`. That needs `libxkbcommon-x11-0` on X11, which the package installs for you.

## Where things are kept

| What | Where |
| --- | --- |
| Project files | Where they already are |
| Notes | Markdown files in the project folder. New ones go in `notes/` |
| Project list and saved calculations | `~/.local/share/ehelper/ehelper.db` |

Removing a project from the app never deletes its folder. Set `EHELPER_DATA_DIR` to keep the database somewhere else.

## Code layout

One module per feature: `projects`, `calculators`, `parts` and `identify`. In each, `ui.rs` draws the page, with larger pieces such as `image_view.rs`, `table_editor.rs` and `circuit_ui.rs` next to it. The other files hold logic that doesn't depend on the UI. `app.rs` connects them.

To add a calculator, describe its fields and formula in a new file in `src/calculators` and list it in `ALL` in `mod.rs`. The page, saving and reopening then work without more code. If it is about a circuit, add a drawing too (`circuit.rs`). The tests check that every drawing is fully connected, and that the filters and tone controls behave as drawn.

To add a part, add it to a file in `src/parts/catalog`. Pin orders and values go under the datasheet you read them from. List pins starting at pin 1, and check that the maker numbers its drawing the same way as the app's: some makers number the TO-92 from the other side. If the datasheet only shows a drawing and you took the order from KiCad, set `source = "kicad"`.

Run the tests with `cargo test`. They include tests that drive the whole window without a display.
