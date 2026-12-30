//! Where the pages are, one under the other.

use std::ops::Range;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

/// Around and between the pages.
pub const GAP: f32 = 10.0;

/// A place on a page, in the page's own points, whatever the zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Starts at 0.
    pub page: usize,
    pub at: Pos2,
}

pub struct Layout {
    /// Points on screen for a point on paper.
    pub scale: f32,
    pub size: Vec2,
    pages: Vec<Rect>,
}

impl Layout {
    /// Lays out at least one page.
    pub fn new(sizes: &[Vec2], scale: f32, view_width: f32) -> Self {
        let widest = sizes
            .iter()
            .fold(0.0_f32, |widest, size| widest.max(size.x));
        let width = (widest * scale + 2.0 * GAP).max(view_width);
        let mut top = GAP;
        let pages = sizes.iter().map(|size| {
            let size = *size * scale;
            let page = Rect::from_min_size(pos2((width - size.x) / 2.0, top), size);
            top = page.bottom() + GAP;
            page
        });
        let pages = pages.collect();
        Self {
            scale,
            size: vec2(width, top),
            pages,
        }
    }

    pub fn page(&self, page: usize) -> Rect {
        self.pages[page]
    }

    /// The pages of which something is between two heights.
    pub fn between(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.pages.partition_point(|page| page.bottom() < top);
        let end = self.pages.partition_point(|page| page.top() <= bottom);
        start..end.max(start)
    }

    /// The page at a height, or else the one below it.
    pub fn page_at(&self, y: f32) -> usize {
        let above = self.pages.partition_point(|page| page.bottom() < y);
        above.min(self.pages.len() - 1)
    }

    pub fn place(&self, position: Pos2) -> Place {
        let page = self.page_at(position.y);
        let at = (position - self.pages[page].min) / self.scale;
        Place {
            page,
            at: at.to_pos2(),
        }
    }

    pub fn position(&self, place: Place) -> Pos2 {
        // A newer version of the file can have fewer pages.
        let page = place.page.min(self.pages.len() - 1);
        self.pages[page].min + place.at.to_vec2() * self.scale
    }

    pub fn rect(&self, page: usize, on_paper: Rect) -> Rect {
        let to_screen = |at| self.position(Place { page, at });
        Rect::from_min_max(to_screen(on_paper.min), to_screen(on_paper.max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stays_the_same_at_any_zoom() {
        let sizes = [vec2(600.0, 800.0), vec2(800.0, 600.0)];
        let (small, large) = (
            Layout::new(&sizes, 0.5, 1000.0),
            Layout::new(&sizes, 2.0, 1000.0),
        );
        let place = small.place(pos2(400.0, 430.0));
        assert_eq!(place.page, 1);
        let again = large.place(large.position(place));
        assert_eq!(again.page, 1);
        assert!(again.at.distance(place.at) < 0.01);
        // Narrow pages are in the middle, and wide ones scroll sideways.
        assert_eq!(small.page(0).center().x, 500.0);
        assert_eq!(large.size.x, 1600.0 + 2.0 * GAP);
    }

    #[test]
    fn finds_the_pages_in_view() {
        let layout = Layout::new(&[vec2(100.0, 100.0); 5], 1.0, 100.0);
        assert_eq!(layout.between(0.0, 50.0), 0..1);
        assert_eq!(layout.between(105.0, 230.0), 0..3);
        assert_eq!(layout.between(1e6, 2e6), 5..5);
        assert_eq!(layout.page_at(-5.0), 0);
        assert_eq!(layout.page_at(1e6), 4);
    }
}
