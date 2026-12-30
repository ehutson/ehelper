# ehelper

A native desktop workbench for electronics projects on Ubuntu, focused on guitar pedals and solid-state audio.

- **Projects:** point it at a folder you already have. It lists the files by kind, shows images, edits Markdown notes with a preview that looks like GitHub and draws Mermaid diagrams, edits CSV files in a grid, shows PDFs, and opens everything else in its own app. The arrow keys move through the files.
- **Find:** press Ctrl+F in a project and type, to find files by name and text in all its documents: notes, CSV files, PDFs, schematics, boards, code, and Word, Excel and LibreOffice files. Click a result to open it there.
- **KiCad schematics and boards:** view them in the app without KiCad installed. Click a part or a connection to see what it is and light up its whole net, search for either, go through the sheets, and switch board layers on and off. The view follows the file when KiCad saves it.
- **Simulation:** press Simulate beside a schematic to see DC voltages on the drawing, and its frequency response, waveform and distortion. Set the supply, signal and pots, and pick another input or output by clicking a wire. Sweep shows a pot at five positions at once. A guitar recording can be sent through the circuit, to hear it before building it. KiCad isn't needed and the schematic isn't changed. It uses [ngspice](https://ngspice.sourceforge.io).
- **Calculators:** op-amp, transistor and JFET stages, RC filters, Big Muff, Fender/Marshall/Vox and Baxandall tone controls, dividers, LED resistors, power supplies, power amps and heatsinks, levels, and standard values. Those about a circuit draw it with your values. Results can be saved to a project and reopened.
- **Look up parts:** pin orders, key values and datasheets for common pedal and solid-state audio parts, by number or type. Add your own parts, and edit or delete any part. Built-in ones can always be restored.
- **Identify parts:** resistor color bands in both directions, capacitor markings, and SMD resistor codes.
- **My parts:** what you have at home, marked have, low or out. Type `4k7, 100n, TL072 low` and press Enter to add parts, and click to change them. Add the type and ratings if you like: `10k mf 1% 1/4W`, `100n film 50V`, `100k log`. The same words find parts. Part numbers are put in a category by themselves, which you can change. Look up parts and Identify parts have the same buttons. Low and out make up the shopping list. **Missing parts** above a schematic compares it with your parts, types and ratings included, and can put what is missing on that list.
- **Updates:** tells you when a newer ehelper, KiCad or ngspice is out, and installs it with Ubuntu's own package tools.

Values can be typed the way they appear on a schematic: `4k7`, `47n`, `2M2`, `0.047u`.

## Install

Download the `.deb` file of the [newest release](https://github.com/ehutson/ehelper/releases/latest) and install it. It needs Ubuntu 24.04 or later on a normal PC (amd64).

```sh
sudo apt install ./ehelper_*.deb
```

After that, the Updates page installs newer versions.

### Build it yourself

You need [Rust](https://rustup.rs) 1.95 or later and a C compiler (`sudo apt install build-essential pkg-config libasound2-dev`).

```sh
cargo install cargo-deb
cargo deb
sudo apt install ./target/debian/ehelper_*.deb
```

To try it without installing, use `cargo run --release`. That needs `libxkbcommon-x11-0` on X11, which the package installs for you.

Simulation needs ngspice, which is normally installed along with the package. Otherwise, install it on the Updates page or with `sudo apt install ngspice`.

## Simulation models

The app finds a model from a part's value, such as `J201` or `TL072`, and asks about parts it doesn't know. Its own models are generic ones made from datasheet values, so they show gain, biasing and clipping, but not every detail of a real part. JFETs vary a lot, so they come in low, typical and high versions.

For a closer match, add the model file from the part's maker under Models. The app only reads the model definitions in it, and never runs commands. Models set in KiCad's own simulation fields are used too.

The frequency response is for a small signal that doesn't clip.

## Hearing a circuit

On the Recording page, choose a recording of a guitar plugged straight into an audio interface, or use the example riff. Files don't say how many volts they were, so set the loudest peak to what your guitar gives. A pedal takes about two seconds for each second of sound.

The original and the result are played equally loud, and you can switch between them while they play. Speakers aren't simulated, so distortion sounds harsher than through a guitar amp.

## Finding text

Capitals don't matter, and `10uF` also finds `10µF`. Several words are found when they follow each other, also over the end of a line. The up and down arrow keys go through the results.

A result in a PDF opens its page with the matches marked. Scanned PDFs have no text to search. They are listed below the results, with other documents that can't be searched.

## PDFs

Left and right go through the pages, Page Up and Page Down scroll, and Ctrl with the mouse wheel zooms. To copy text, drag over it, or double-click a word or triple-click a line, and press Ctrl+C. The app returns to the page where you were until you close it. Fit and Fit width go by the size of most pages, so a few wider ones scroll sideways.

**Open in its own app** opens the same page in Ubuntu's Document Viewer and Okular. Other apps open the first page. Use it for links, forms and comments.

PDFs are drawn and read with the package `poppler-utils`, which is installed along with the app.

## Images in notes

`![Board](../photos/board.jpg)` shows a PNG, JPEG, WebP or SVG file. The path starts at the note's own folder. If nothing is there, the app looks from the project folder, so `photos/board.jpg` works too, but other Markdown programs may not find it. Write spaces in a path as `%20`. Images on the internet aren't loaded. An image that can't be shown has a warning sign and its description in its place.

## Diagrams in notes

A block that starts with ` ```mermaid ` is drawn as a diagram in the preview. That suits signal chains, block diagrams and build steps:

````markdown
```mermaid
flowchart LR
    Guitar --> Buffer --> Clipping --> Tone --> Amp
```
````

[Mermaid's guide](https://mermaid.js.org/intro/) has the syntax and the other kinds, such as sequence, state and Gantt diagrams. If a diagram can't be drawn, its text is shown with the reason. Diagrams are drawn by the app itself, so they work offline and can look a little different than on GitHub.

## Updates

Once a day, when it starts, the app asks github.com, gitlab.com, launchpad.net and sourceforge.net for the newest version numbers. You can turn that off on the Updates page. Nothing is installed until you press the button and give your password, and for KiCad and ngspice the page shows the commands it runs.

A new ehelper is downloaded from this repository's releases, checked against GitHub's checksum and installed with apt. The page then offers to restart the app.

KiCad comes from [KiCad's own package source](https://launchpad.net/~kicad), because Ubuntu's version is often old. The app adds that source to apt when it is needed. ngspice comes from Ubuntu, which can be a few versions behind the newest release. Snap and Flatpak copies of KiCad are updated where they came from.

## Where things are kept

| What | Where |
| --- | --- |
| Project files | Where they already are |
| Notes | Markdown files in the project folder. New ones go in `notes/` |
| Project list, saved calculations, simulation settings and your parts | `~/.local/share/ehelper/ehelper.db` |
| Newest known versions of ehelper, KiCad and ngspice | `~/.local/share/ehelper/updates.json` |

Removing a project from the app never deletes its folder. Set `EHELPER_DATA_DIR` to keep the database somewhere else.

## Code layout

One module per feature: `projects`, `calculators`, `parts`, `identify`, `inventory`, `kicad`, `simulation` and `updates`. In each, `ui.rs` draws the page, with larger pieces such as `image_view.rs`, `table_editor.rs` and `circuit_ui.rs` next to it. The other files hold logic that doesn't depend on the UI. `app.rs` connects them.

`src/projects/search` searches the documents of a project in the background. `contents.rs` reads the text of each kind of file, and `matching.rs` decides what counts as the same text. The text is kept in memory until the file changes. Nothing is stored on disk.

`src/markdown` shows Markdown with GitHub's sizes, spacing and colors, taken from [github-markdown-css](https://github.com/sindresorhus/github-markdown-css). It uses [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) to read the text and [syntect](https://github.com/trishume/syntect) to color code. The fonts in `assets/fonts` are Noto Sans and Liberation Mono, under the [SIL Open Font License](assets/fonts/LICENSE.txt).

`src/projects/pdf` shows PDFs. `poppler.rs` runs Poppler's programs, `loader.rs` does that in the background, `tiles.rs` keeps the drawn pieces of pages, and `page_text.rs` knows where each word is.

`src/projects/note_images.rs` finds the images that a note links to. `src/projects/diagram.rs` draws Mermaid diagrams with the [merman](https://github.com/Latias94/merman) library, and `diagram_view.rs` shows them.

To add a calculator, describe its fields and formula in a new file in `src/calculators` and list it in `ALL` in `mod.rs`. The page, saving and reopening then work without more code. If it is about a circuit, add a drawing too (`circuit.rs`). The tests check that every drawing is fully connected, and that the filters and tone controls behave as drawn.

`src/kicad` turns a schematic or board into flat shapes in millimeters, which are drawn the same way for both. Boards are read by the `kicad-pcb` crate, and schematics by `vendor/eda-view`, our patched copy of a young library; its `CHANGES.md` lists the differences.

`tests/kicad.rs` compares drawings and nets with files exported by KiCad itself. After changing the project in `tests/kicad/pedal`, or to check against a newer KiCad, run `tests/kicad/export.sh`. `cargo run --release --example compare_kicad` does the same comparison for any other file.

`src/simulation` reads the parts and nets of a schematic (`circuit.rs`), finds a model for each part (`matching.rs`), writes a netlist (`netlist.rs`) and runs ngspice in the background (`ngspice.rs`). `recording.rs` reads and converts recordings, and `player.rs` plays them. To add a model, add its datasheet values to `models.toml`. `tests/simulation` checks circuits against hand calculations, and runs every built-in model.

`src/updates` finds what is installed (`installed.rs`), asks what is newest (`online.rs`, and `own.rs` for ehelper itself), and runs the installation (`install.rs`). Its tests replace the computer and the internet (`system.rs`). To ask the real servers, run `cargo test asks_the_real_servers -- --ignored`. After comparing the viewer with a new major version of KiCad, raise `VIEWER_KNOWS_KICAD`.

`src/inventory/entry.rs` reads typed parts and gives each one name, so `4k7` and `4700` are the same resistor. Counts are left out on purpose. The types are in `kind.rs`, and the ratings in `specs.rs`. A part's name holds its type and ratings, so they aren't stored separately. `category.rs` guesses the category of numbers that aren't on the lookup page. `needs.rs` reads the parts of a schematic and decides which of yours will do.

To add a built-in part, add it to a file in `src/parts/catalog`. Pin orders and values go under the datasheet you read them from. List pins starting at pin 1, and check that the maker numbers its drawing the same way as the app's: some makers number the TO-92 from the other side. If the datasheet only shows a drawing and you took the order from KiCad, set `source = "kicad"`.

Run the tests with `cargo test`. The simulation tests need ngspice. They include tests that drive the whole window without a display.

## Releasing a new version

1. Raise `version` in `Cargo.toml`, and merge that to `main`.
2. Tag that commit with the same version and push the tag: `git tag v0.17.0 && git push origin v0.17.0`. Making a release with a new tag on GitHub's website works too.

GitHub then runs the tests, builds the installer and puts it on the release (`.github/workflows/release.yml`). It stops if the tag and `Cargo.toml` don't match. The app finds the release once the installer is on it. Drafts and pre-releases are ignored.
