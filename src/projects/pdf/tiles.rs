//! The pictures of the pages, in pieces, so that a large page can be drawn sharply
//! without keeping all of it.

use std::collections::HashMap;
use std::ops::Range;

use eframe::egui::{Color32, Painter, Rect, TextureHandle, Vec2, pos2, vec2};

use super::poppler::Area;

/// Pixels on each side. Every graphics card can handle this size.
const SIDE: usize = 2048;
/// Pixels to keep in memory. Each takes four bytes.
const MAX_PIXELS: usize = 64_000_000;

/// A piece of a page at one zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tile {
    /// Starts at 0.
    pub page: usize,
    /// The bits of the scale, because a fraction can't be a key.
    scale: u32,
    /// The whole page, in pixels.
    size: [usize; 2],
    column: usize,
    row: usize,
}

impl Tile {
    /// Pixels for a point on paper.
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale)
    }

    pub fn area(&self) -> Area {
        let (x, y) = (self.column * SIDE, self.row * SIDE);
        Area {
            x,
            y,
            width: (self.size[0] - x).min(SIDE),
            height: (self.size[1] - y).min(SIDE),
        }
    }

    /// The pieces that cover `part` of a page. Both are in points on paper.
    pub fn covering(page: usize, size: Vec2, scale: f32, part: Rect) -> Vec<Self> {
        // Poppler rounds up. Rounding down never asks for a piece that isn't there.
        let pixels = [size.x, size.y].map(|side| ((side * scale) as usize).max(1));
        let range = |from: f32, to: f32, pixels: usize| -> Range<usize> {
            // A negative number becomes zero.
            let from = (from * scale) as usize / SIDE;
            from..((to * scale) as usize).min(pixels).div_ceil(SIDE)
        };
        let columns = range(part.left(), part.right(), pixels[0]);
        let rows = range(part.top(), part.bottom(), pixels[1]);
        rows.flat_map(|row| {
            columns.clone().map(move |column| Self {
                page,
                scale: scale.to_bits(),
                size: pixels,
                column,
                row,
            })
        })
        .collect()
    }
}

struct Picture {
    texture: TextureHandle,
    used: u64,
}

impl Picture {
    fn pixels(&self) -> usize {
        let [width, height] = self.texture.resolution();
        width * height
    }
}

#[derive(Default)]
pub struct Tiles {
    pictures: HashMap<Tile, Picture>,
    failed: HashMap<Tile, String>,
    frame: u64,
}

impl Tiles {
    pub fn add(&mut self, tile: Tile, drawn: Result<TextureHandle, String>) {
        match drawn {
            Ok(texture) => {
                let used = self.frame;
                self.pictures.insert(tile, Picture { texture, used });
            }
            Err(problem) => {
                self.failed.insert(tile, problem);
            }
        }
    }

    /// Whether a tile must still be drawn. Those that are asked for are kept.
    pub fn is_missing(&mut self, tile: &Tile) -> bool {
        if let Some(picture) = self.pictures.get_mut(tile) {
            picture.used = self.frame;
            return false;
        }
        !self.failed.contains_key(tile)
    }

    pub fn problem(&self, tiles: &[Tile]) -> Option<&str> {
        let mut problems = tiles.iter().filter_map(|tile| self.failed.get(tile));
        problems.next().map(String::as_str)
    }

    /// Shows a page with `tiles`. Until all are there, pictures from another zoom fill in.
    /// Returns whether there was anything to show.
    pub fn paint(&mut self, painter: &Painter, page: Rect, scale: f32, tiles: &[Tile]) -> bool {
        let is_complete = tiles.iter().all(|tile| self.pictures.contains_key(tile));
        let mut shown = tiles.to_vec();
        if !is_complete && let Some(first) = tiles.first() {
            let others = self.pictures.keys().filter(|tile| tile.page == first.page);
            let mut others: Vec<Tile> = others.copied().collect();
            others.retain(|tile| !tiles.contains(tile));
            // The sharpest on top.
            others.sort_by(|a, b| a.scale().total_cmp(&b.scale()));
            shown.splice(0..0, others);
        }
        let painter = painter.with_clip_rect(page.intersect(painter.clip_rect()));
        let mut is_shown = false;
        for tile in shown {
            let Some(picture) = self.pictures.get_mut(&tile) else {
                continue;
            };
            picture.used = self.frame;
            let Area { x, y, .. } = tile.area();
            let to_screen = scale / tile.scale();
            let corner = page.min + vec2(x as f32, y as f32) * to_screen;
            let rect = Rect::from_min_size(corner, picture.texture.resolution_vec2() * to_screen);
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(picture.texture.id(), rect, whole, Color32::WHITE);
            is_shown = true;
        }
        is_shown
    }

    /// Call after every frame. Forgets what wasn't used for longest.
    pub fn clean_up(&mut self) {
        let mut pixels: usize = self.pictures.values().map(Picture::pixels).sum();
        while pixels > MAX_PIXELS {
            let unused = self.pictures.iter().filter(|(_, p)| p.used < self.frame);
            let Some((tile, picture)) = unused.min_by_key(|(_, picture)| picture.used) else {
                break;
            };
            let tile = *tile;
            pixels -= picture.pixels();
            self.pictures.remove(&tile);
        }
        self.frame += 1;
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, ColorImage, TextureOptions};

    use super::*;

    fn covering(scale: f32, part: Rect) -> Vec<Tile> {
        Tile::covering(0, vec2(612.0, 792.0), scale, part)
    }

    #[test]
    fn a_page_is_cut_only_when_it_is_large() {
        let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(612.0, 792.0));
        let one = covering(2.0, whole);
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].area().width, one[0].area().height), (1224, 1584));

        let all = covering(4.0, whole);
        assert_eq!(all.len(), 4);
        let last = all[3].area();
        assert_eq!((last.x, last.width), (2048, 2448 - 2048));
        // Only what is in view, also when that is partly beside the page.
        let corner = Rect::from_min_max(pos2(-50.0, -50.0), pos2(10.0, 10.0));
        assert_eq!(covering(4.0, corner), all[..1]);
        assert_eq!(covering(4.0, whole.translate(vec2(0.0, 2000.0))), []);
    }

    #[test]
    fn forgets_the_oldest_pictures_first() {
        let ctx = egui::Context::default();
        let mut tiles = Tiles::default();
        let page = |page| {
            let part = Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0));
            Tile::covering(page, vec2(2048.0, 2048.0), 1.0, part)[0]
        };
        for number in 0..20 {
            let picture = ColorImage::filled([SIDE, SIDE], Color32::WHITE);
            let texture = ctx.load_texture("page", picture, TextureOptions::LINEAR);
            tiles.add(page(number), Ok(texture));
            tiles.is_missing(&page(0));
            tiles.clean_up();
        }
        assert!(!tiles.is_missing(&page(0)), "still in use");
        assert!(tiles.is_missing(&page(1)));
        assert!(!tiles.is_missing(&page(19)));
    }
}
