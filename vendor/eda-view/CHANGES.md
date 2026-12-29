# Changes in this copy

This is part of `crates/eda-view` from https://github.com/meawoppl/pastebom.com at
commit `0212832`, under its MIT license (see `LICENSE` and `NOTICE.md`). Everything
that isn't about schematics, stroke fonts and vector scenes was left out.

`tests/kicad.rs` in the main crate compares the result with KiCad's own exports.

Fixed:

- Mirrored symbols were flipped along the wrong axis.
- Text of fields ignored how the symbol is turned.
- Symbols with a `lib_name` weren't drawn at all.
- Pins without a length were drawn 2.54 mm long.
- Default line width, letters in the frame, label positions, text box margins
  and wrapping, and the 0.25 mm that KiCad lifts free text.

Added:

- `schematic/nets.rs`: nets across the whole hierarchy, named as KiCad names
  them, with buses, bus aliases, sheet pins and power symbols.
- `schematic/labels.rs`: outlines of global and hierarchical labels, with the
  project's own proportions, and net class flags.
- `schematic/text_variables.rs`: `${NAME}` in texts.
- Texts and curves inside symbols, unit letters (U1A), crosses over parts that
  aren't fitted, rule areas, embedded pictures (`Scene::images`), field names
  (`show_name`), and `field:NAME`, `hidden_pin:NUMBER`, `hidden_pin_name:NUMBER` and
  `exclude_from_sim` properties of symbols.
