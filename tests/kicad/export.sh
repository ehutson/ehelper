#!/bin/sh
# Exports the test projects with KiCad's own command line tool, for
# tests/kicad.rs to compare our drawings with. Run it after changing a project:
#
#   tests/kicad/export.sh
#
# Without KiCad 10, run it in KiCad's container:
#
#   docker run --rm -u "$(id -u)" -e HOME=/tmp -v "$PWD/tests/kicad:/kicad" \
#     kicad/kicad:10.0.9 /kicad/export.sh
set -eu
cd "$(dirname "$0")"
for project in */*.kicad_pro; do
    file="${project%.kicad_pro}"
    out="$(dirname "$project")/exports"
    rm -rf "$out"
    mkdir "$out"
    if [ -f "$file.kicad_sch" ]; then
        kicad-cli sch export svg -n -b -o "$out" "$file.kicad_sch"
        kicad-cli sch export netlist --format kicadsexpr -o "$out/net.txt" "$file.kicad_sch"
    fi
    if [ -f "$file.kicad_pcb" ]; then
        kicad-cli pcb export svg --mode-multi --black-and-white \
            --exclude-drawing-sheet --page-size-mode 0 --drill-shape-opt 0 \
            -l F.Cu,B.Cu,F.Silkscreen,B.Silkscreen,F.Fab,B.Fab,F.Courtyard,Edge.Cuts,User.Drawings \
            -o "$out" "$file.kicad_pcb"
    fi
done
