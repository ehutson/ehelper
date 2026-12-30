//! Showing tables.

use eframe::egui::{self, Align, Rect, Stroke, StrokeKind, pos2, vec2};

use super::document::{Alignment, Table};
use super::text::{Base, Clicks, Layouter, Text, selectable};

/// Around the contents of a cell.
const PADDING: egui::Vec2 = vec2(13.0, 6.0);
const LINE: f32 = 1.0;

pub fn show(
    ui: &mut egui::Ui,
    layouter: &Layouter<'_>,
    table: &Table,
    anchor: Option<&str>,
    clicks: &mut Clicks,
) {
    let columns = table.alignments.len();
    let available = ui.available_width();
    let chrome = columns as f32 * (2.0 * PADDING.x + LINE) + LINE;
    let bold = Layouter {
        base: Base {
            bold: true,
            ..layouter.base
        },
        ..*layouter
    };
    let lay_out = |ui: &egui::Ui, row: usize, column: usize, width: f32, align| {
        let layouter = if row == 0 { &bold } else { layouter };
        // Rows can have fewer cells than the header.
        let cell = table.rows[row].get(column).map_or(&[][..], Vec::as_slice);
        layouter.lay_out(ui, cell, width, align)
    };

    // First see how wide the columns want to be, and how narrow they can get.
    let mut limits = vec![(0.0_f32, 0.0_f32); columns];
    for row in 0..table.rows.len() {
        for (column, (narrow, wide)) in limits.iter_mut().enumerate() {
            let text = lay_out(ui, row, column, f32::INFINITY, Align::LEFT);
            *narrow = narrow.max(text.longest_word());
            *wide = wide.max(text.size().x.ceil() + 1.0);
        }
    }
    let widths = column_widths(&limits, available - chrome);

    let rows: Vec<(f32, Vec<Text>)> = (0..table.rows.len())
        .map(|row| {
            let cells = widths.iter().enumerate().map(|(column, width)| {
                let align = match table.alignments[column] {
                    Alignment::None if row == 0 => Align::Center,
                    Alignment::None | Alignment::Left => Align::LEFT,
                    Alignment::Center => Align::Center,
                    Alignment::Right => Align::RIGHT,
                };
                lay_out(ui, row, column, *width, align)
            });
            let cells: Vec<Text> = cells.collect();
            let height = cells.iter().map(|text| text.size().y).fold(0.0, f32::max);
            (height + 2.0 * PADDING.y, cells)
        })
        .collect();
    let size = vec2(
        widths.iter().sum::<f32>() + chrome,
        rows.iter().map(|(height, _)| height + LINE).sum::<f32>() + LINE,
    );

    let paint = |ui: &mut egui::Ui| {
        let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let mut top = area.top() + LINE;
        for (row, (height, cells)) in rows.into_iter().enumerate() {
            let mut left = area.left() + LINE;
            for (column, text) in cells.into_iter().enumerate() {
                let width = widths[column];
                let cell =
                    Rect::from_min_size(pos2(left, top), vec2(width + 2.0 * PADDING.x, height));
                // The header doesn't count.
                let fill = if row > 0 && row % 2 == 0 {
                    layouter.theme.shaded
                } else {
                    layouter.theme.background
                };
                let border = Stroke::new(LINE, layouter.theme.border);
                ui.painter()
                    .rect(cell, 0.0, fill, border, StrokeKind::Outside);
                let inside = cell.shrink2(PADDING);
                let response = ui.interact(
                    Rect::from_center_size(inside.center(), vec2(width, text.size().y)),
                    ui.scope_id().with((row, column)),
                    selectable(),
                );
                let x = match text.align() {
                    Align::Min => inside.left(),
                    Align::Center => inside.center().x,
                    Align::Max => inside.right(),
                };
                let position = pos2(x, response.rect.top());
                text.show_at(ui, &response, position, anchor, clicks);
                left = cell.right() + LINE;
            }
            top += height + LINE;
        }
    };
    if size.x <= available {
        paint(ui);
    } else {
        egui::ScrollArea::horizontal().show(ui, paint);
    }
}

/// Shares out the space the way browsers do. `limits` has the narrowest and the best width of each
/// column.
fn column_widths(limits: &[(f32, f32)], available: f32) -> Vec<f32> {
    let narrowest: f32 = limits.iter().map(|(narrow, _)| narrow).sum();
    let best: f32 = limits.iter().map(|(_, wide)| wide).sum();
    let share = if best <= available {
        1.0
    } else {
        ((available - narrowest) / (best - narrowest)).clamp(0.0, 1.0)
    };
    let widths = limits.iter().map(|(narrow, wide)| {
        // Rounded so that the lines between the columns are sharp.
        (narrow + share * (wide - narrow)).floor()
    });
    widths.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_space() {
        let limits = [(20.0, 50.0), (40.0, 250.0)];
        assert_eq!(column_widths(&limits, 400.0), [50.0, 250.0]);
        assert_eq!(column_widths(&limits, 180.0), [35.0, 145.0]);
        // Too little space for the longest words, so the table scrolls.
        assert_eq!(column_widths(&limits, 30.0), [20.0, 40.0]);
        // Nothing to give away.
        assert_eq!(column_widths(&[(20.0, 20.0)], 10.0), [20.0]);
    }
}
