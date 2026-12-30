//! Draws a package with its pins named.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind,
    pos2, vec2,
};

use super::{Package, Pinout};

const BODY: Color32 = Color32::from_rgb(52, 54, 60);
const METAL: Color32 = Color32::from_rgb(168, 172, 180);
const PRINT: Color32 = Color32::from_rgb(225, 225, 225);
const FONT_SIZE: f32 = 14.0;
/// Between the pins of a package that is listed instead of drawn.
const LINE: f32 = 22.0;

pub fn draw(ui: &mut egui::Ui, pinout: &Pinout) {
    let size = match pinout.package {
        Package::To92 | Package::To126 | Package::Sot32 => vec2(300.0, 170.0),
        Package::To220 => vec2(300.0, 200.0),
        Package::To220x5 => vec2(300.0, 200.0),
        Package::To220x11 => vec2(560.0, 200.0),
        Package::To18 => vec2(300.0, 180.0),
        Package::To3 => vec2(420.0, 190.0),
        Package::Sot23 => vec2(300.0, 150.0),
        Package::Dip8 | Package::Dip14 | Package::Dip16 => {
            vec2(360.0, 24.0 + 26.0 * (pinout.pins.len() / 2) as f32)
        }
        Package::AxialDiode => vec2(340.0, 70.0),
        Package::Other => vec2(360.0, 4.0 + LINE * pinout.pins.len() as f32),
    };
    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
    // The drawing is only paint, so this is what a screen reader has to go on.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, describe(pinout)));
    let sketch = Sketch {
        painter: ui.painter_at(area),
        area,
        text: ui.visuals().strong_text_color(),
        weak: ui.visuals().weak_text_color(),
        pins: &pinout.pins,
        from_right: pinout.package == Package::Sot32,
    };
    match pinout.package {
        Package::To92 => sketch.to92(),
        Package::To126 | Package::Sot32 => sketch.tabbed(90.0, 34.0, false),
        Package::To220 => sketch.tabbed(110.0, 36.0, true),
        Package::To220x5 => sketch.tabbed(230.0, 50.0, true),
        Package::To220x11 => sketch.tabbed(500.0, 46.0, true),
        Package::To18 => sketch.to18(),
        Package::To3 => sketch.to3(),
        Package::Sot23 => sketch.sot23(),
        Package::Dip8 | Package::Dip14 | Package::Dip16 => sketch.dip(),
        Package::AxialDiode => sketch.axial_diode(),
        Package::Other => sketch.list(),
    }
}

/// The pin order in words, such as “TO-92: 1 Emitter, 2 Base, 3 Collector”.
fn describe(pinout: &Pinout) -> String {
    let pins: Vec<_> = (1..)
        .zip(&pinout.pins)
        .map(|(number, name)| format!("{number} {name}"))
        .collect();
    format!("{}: {}", pinout.package.name(), pins.join(", "))
}

struct Sketch<'a> {
    painter: Painter,
    area: Rect,
    text: Color32,
    weak: Color32,
    pins: &'a [String],
    /// Pin 1 is the rightmost lead instead of the leftmost.
    from_right: bool,
}

impl Sketch<'_> {
    fn write(&self, at: Pos2, align: Align2, text: impl ToString, color: Color32) {
        self.painter
            .text(at, align, text, FontId::proportional(FONT_SIZE), color);
    }

    fn list(&self) {
        for (index, name) in self.pins.iter().enumerate() {
            let at = self.area.left_top() + vec2(28.0, LINE * (index as f32 + 0.5));
            self.write(at, Align2::RIGHT_CENTER, index + 1, self.weak);
            self.write(at + vec2(14.0, 0.0), Align2::LEFT_CENTER, name, self.text);
        }
    }

    fn lead(&self, from: Pos2, to: Pos2) {
        self.painter
            .line_segment([from, to], Stroke::new(5.0, METAL));
    }

    /// All leads pointing down, as the TO-92, TO-126 and TO-220 do. Pin 1 is normally on the left.
    fn leads_down(&self, body_bottom: f32, spacing: f32) {
        // Side by side, long names only fit when the leads are bent apart on paper.
        let label_spacing = if self.pins.len() == 3 { 92.0 } else { spacing };
        let middle = (self.pins.len() - 1) as f32 / 2.0;
        let lead_end = self.area.bottom() - 42.0;
        for (index, name) in self.pins.iter().enumerate() {
            let from_left = index as f32 - middle;
            let offset = if self.from_right {
                -from_left
            } else {
                from_left
            };
            let x = self.area.center().x + offset * spacing;
            let label_x = self.area.center().x + offset * label_spacing;
            let bend = pos2(x, body_bottom + 14.0);
            self.lead(pos2(x, body_bottom), bend);
            self.lead(bend, pos2(label_x, lead_end));
            let number_at = pos2(label_x, lead_end + 3.0);
            self.write(number_at, Align2::CENTER_TOP, index + 1, self.weak);
            let name_at = pos2(label_x, lead_end + 20.0);
            self.write(name_at, Align2::CENTER_TOP, name, self.text);
        }
    }

    fn to92(&self) {
        let body = Rect::from_center_size(
            pos2(self.area.center().x, self.area.top() + 44.0),
            vec2(100.0, 76.0),
        );
        self.leads_down(body.bottom(), 30.0);
        self.painter.rect_filled(body, 3.0, BODY);
        self.write(body.center(), Align2::CENTER_CENTER, "flat side", PRINT);
    }

    fn tabbed(&self, width: f32, spacing: f32, tall_tab: bool) {
        let center = self.area.center().x;
        let tab_height = if tall_tab { 40.0 } else { 0.0 };
        let body = Rect::from_min_size(
            pos2(center - width / 2.0, self.area.top() + 6.0 + tab_height),
            vec2(width, 72.0),
        );
        self.leads_down(body.bottom(), spacing);
        self.painter.rect_filled(body, 3.0, BODY);
        let hole = if tall_tab {
            let tab =
                Rect::from_min_max(pos2(body.left(), self.area.top() + 6.0), body.right_top());
            self.painter.rect_filled(tab, 3.0, METAL);
            tab.center()
        } else {
            body.center_top() + vec2(0.0, 18.0)
        };
        self.painter.circle_filled(
            hole,
            8.0,
            self.painter.ctx().global_style().visuals.panel_fill,
        );
        let print_at = body.center() + vec2(0.0, if tall_tab { 0.0 } else { 14.0 });
        self.write(print_at, Align2::CENTER_CENTER, "printed side", PRINT);
    }

    /// From below, the leads run clockwise from the one next to the tab.
    fn to18(&self) {
        let center = self.area.center();
        let radius = 58.0;
        let toward_tab = vec2(1.0, -1.0).normalized();
        self.painter.line_segment(
            [center, center + toward_tab * (radius + 14.0)],
            Stroke::new(18.0, METAL),
        );
        self.painter.circle_filled(center, radius, METAL);
        self.painter.circle_filled(center, radius - 9.0, BODY);
        let places = [
            (vec2(1.0, 0.0), Align2::LEFT_CENTER, vec2(8.0, 0.0)),
            (vec2(0.0, 1.0), Align2::CENTER_TOP, vec2(0.0, 6.0)),
            (vec2(-1.0, 0.0), Align2::RIGHT_CENTER, vec2(-8.0, 0.0)),
        ];
        for (index, (direction, align, gap)) in places.into_iter().enumerate() {
            self.dot(center + direction * 28.0, index);
            let name_at = center + direction * radius + gap;
            self.write(name_at, align, &self.pins[index], self.text);
        }
    }

    /// From below with the two leads right of the middle, pin 1 is the upper one.
    fn to3(&self) {
        let center = self.area.center() - vec2(30.0, 10.0);
        let (half_width, half_height) = (125.0, 76.0);
        let outline = vec![
            center + vec2(-half_width, -16.0),
            center + vec2(-34.0, -half_height),
            center + vec2(34.0, -half_height),
            center + vec2(half_width, -16.0),
            center + vec2(half_width, 16.0),
            center + vec2(34.0, half_height),
            center + vec2(-34.0, half_height),
            center + vec2(-half_width, 16.0),
        ];
        self.painter
            .add(egui::Shape::convex_polygon(outline, METAL, Stroke::NONE));
        let background = self.painter.ctx().global_style().visuals.panel_fill;
        for side in [-1.0, 1.0] {
            self.painter
                .circle_filled(center + vec2(side * 100.0, 0.0), 11.0, background);
        }
        for (index, y) in [(0, -36.0), (1, 36.0)] {
            let pin = center + vec2(12.0, y);
            self.painter.circle_filled(pin, 14.0, BODY);
            self.dot(pin, index);
            let name_at = pos2(center.x + half_width + 8.0, pin.y);
            self.painter.line_segment(
                [pin + vec2(15.0, 0.0), name_at - vec2(4.0, 0.0)],
                Stroke::new(1.0, self.weak),
            );
            self.write(name_at, Align2::LEFT_CENTER, &self.pins[index], self.text);
        }
        self.write(
            pos2(center.x, self.area.bottom()),
            Align2::CENTER_BOTTOM,
            format!("Case: {}", self.pins[2]),
            self.text,
        );
    }

    fn sot23(&self) {
        let body = Rect::from_center_size(self.area.center(), vec2(110.0, 50.0));
        let places = [
            (pos2(body.left() + 20.0, body.bottom()), 1.0),
            (pos2(body.right() - 20.0, body.bottom()), 1.0),
            (pos2(body.center().x, body.top()), -1.0),
        ];
        for (index, (root, down)) in places.into_iter().enumerate() {
            let end = root + vec2(0.0, 14.0 * down);
            self.painter
                .line_segment([root, end], Stroke::new(14.0, METAL));
            let align = if down > 0.0 {
                Align2::CENTER_TOP
            } else {
                Align2::CENTER_BOTTOM
            };
            let label = format!("{} {}", index + 1, self.pins[index]);
            self.write(end + vec2(0.0, 4.0 * down), align, label, self.text);
        }
        self.painter.rect_filled(body, 3.0, BODY);
    }

    /// Pin 1 is left of the notch, and the numbers run down the left and up the right.
    fn dip(&self) {
        let rows = self.pins.len() / 2;
        let body =
            Rect::from_center_size(self.area.center(), vec2(100.0, self.area.height() - 4.0));
        self.painter.rect_filled(body, 3.0, BODY);
        for (index, name) in self.pins.iter().enumerate() {
            let (row, edge, out, outside, inside) = if index < rows {
                let row = index;
                (
                    row,
                    body.left(),
                    -1.0,
                    Align2::RIGHT_CENTER,
                    Align2::LEFT_CENTER,
                )
            } else {
                let row = self.pins.len() - 1 - index;
                (
                    row,
                    body.right(),
                    1.0,
                    Align2::LEFT_CENTER,
                    Align2::RIGHT_CENTER,
                )
            };
            let y = body.top() + 23.0 + 26.0 * row as f32;
            self.painter.line_segment(
                [pos2(edge, y), pos2(edge + out * 14.0, y)],
                Stroke::new(8.0, METAL),
            );
            self.write(pos2(edge + out * 20.0, y), outside, name, self.text);
            self.write(pos2(edge - out * 7.0, y), inside, index + 1, PRINT);
        }
        let notch = Rect::from_center_size(body.center_top() + vec2(0.0, 5.0), vec2(22.0, 10.0));
        let round = CornerRadius {
            nw: 0,
            ne: 0,
            sw: 10,
            se: 10,
        };
        self.painter.rect_filled(notch, round, METAL);
    }

    fn axial_diode(&self) {
        let y = self.area.top() + 22.0;
        self.lead(
            pos2(self.area.left() + 40.0, y),
            pos2(self.area.right() - 40.0, y),
        );
        let body = Rect::from_center_size(pos2(self.area.center().x, y), vec2(110.0, 34.0));
        self.painter.rect_filled(body, 6.0, BODY);
        let band = Rect::from_min_size(body.left_top() + vec2(12.0, 0.0), vec2(12.0, 34.0));
        self.painter.rect_filled(band, 0.0, PRINT);
        self.painter
            .rect_stroke(body, 6.0, Stroke::new(1.0, self.weak), StrokeKind::Outside);
        let name_y = self.area.bottom();
        for (x, name) in [
            (self.area.left() + 60.0, &self.pins[0]),
            (self.area.right() - 60.0, &self.pins[1]),
        ] {
            self.write(pos2(x, name_y), Align2::CENTER_BOTTOM, name, self.text);
        }
    }

    /// The end of a lead that points at the reader.
    fn dot(&self, at: Pos2, index: usize) {
        self.painter.circle_filled(at, 9.0, METAL);
        self.write(at, Align2::CENTER_CENTER, index + 1, Color32::BLACK);
    }
}
