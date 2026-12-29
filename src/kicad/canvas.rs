//! Draws a page of a drawing, and moves it around.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eda_view::vector::view::View;
use eda_view::vector::{
    BBox, Item, Layer, LayerId, LayerKind, Point, Scene, SceneKind, Side, schematic,
};
use eframe::egui::{
    self, Color32, CornerRadius, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, Vec2,
};

use super::board::THROUGH;
use super::details::{Index, Target};
use super::mesh::Transform;
use super::picture::Picture;
use super::schematic::PAPER;
use super::{LayerMesh, page_of, tessellate};

/// KiCad's own background for boards.
const BOARD: Color32 = Color32::from_rgb(0, 16, 35);
/// Behind what is written on a drawing.
const LABEL: Color32 = Color32::from_rgb(40, 70, 130);
/// Points around a drawing that fills the view.
const PADDING: f64 = 16.0;
/// Points per millimetre.
const ZOOM: std::ops::RangeInclusive<f64> = 0.2..=1000.0;
/// How much is left of the colors of a board around a selected net.
const DIMMED: f32 = 0.25;

/// What the view shows until the user moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Everything that was drawn, without the sheet's frame.
    Content,
    WholeSheet,
}

/// The triangles of every page and layer. Slow to make, so made only once.
pub struct Meshes(HashMap<(String, LayerId), LayerMesh>);

impl Meshes {
    pub fn new(scene: &Scene) -> Self {
        Self::of(scene, |_| true)
    }

    /// Whether anything at all is on a layer.
    pub fn has(&self, layer: LayerId) -> bool {
        self.0.keys().any(|(_, id)| *id == layer)
    }

    fn of(scene: &Scene, wanted: impl Fn(&Item) -> bool) -> Self {
        let mut items: HashMap<(String, LayerId), Vec<&Item>> = HashMap::new();
        for item in scene.items.iter().filter(|item| wanted(item)) {
            let key = (page_of(item).to_owned(), item.layer);
            items.entry(key).or_default().push(item);
        }
        Self(
            items
                .into_iter()
                .map(|(key, items)| (key, tessellate(items)))
                .collect(),
        )
    }
}

/// Everything about the drawing that a frame needs.
pub struct Contents<'a> {
    pub scene: &'a Scene,
    pub index: &'a Index,
    pub meshes: &'a Meshes,
    pub pictures: &'a [Picture],
    pub page: &'a str,
    pub hidden: &'a HashSet<String>,
}

pub struct Canvas {
    view: View,
    fit: Option<Fit>,
    size: Vec2,
    /// Boards seen from the back.
    pub flipped: bool,
    selected: Option<Target>,
    highlight: Option<Meshes>,
    textures: HashMap<usize, TextureHandle>,
    drawn: Option<(FrameKey, Vec<Arc<Mesh>>)>,
}

/// What the triangles on screen depend on.
#[derive(PartialEq)]
struct FrameKey {
    transform: Transform,
    page: String,
    hidden: HashSet<String>,
    selected: Option<Target>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            view: View::default(),
            fit: Some(Fit::Content),
            size: Vec2::ZERO,
            flipped: false,
            selected: None,
            highlight: None,
            textures: HashMap::new(),
            drawn: None,
        }
    }
}

impl Canvas {
    pub fn fit(&mut self, fit: Fit) {
        self.fit = Some(fit);
    }

    /// Forgets everything that came from an earlier version of the drawing.
    pub fn reset(&mut self) {
        self.highlight = None;
        self.selected = None;
        self.textures.clear();
        self.drawn = None;
    }

    pub fn zoom(&mut self, factor: f64) {
        let middle = self.size / 2.0;
        self.zoom_at(middle, factor);
    }

    fn zoom_at(&mut self, at: Vec2, factor: f64) {
        let factor = (self.view.scale * factor).clamp(*ZOOM.start(), *ZOOM.end()) / self.view.scale;
        self.view.zoom_at(at.x.into(), at.y.into(), factor);
        self.fit = None;
    }

    /// Brings `bounds` to the middle, and closer if it would be hard to see.
    pub fn go_to(&mut self, bounds: &BBox) {
        if bounds.is_empty() || self.size.min_elem() <= 0.0 {
            return;
        }
        let size = bounds.width().max(bounds.height()).max(1.0);
        let view = f64::from(self.size.min_elem());
        let scale = self.view.scale.clamp(view / size / 6.0, view / size);
        self.zoom(scale / self.view.scale);
        let middle = [0, 1].map(|i| (bounds.min[i] + bounds.max[i]) / 2.0);
        let at = self.view.to_screen(middle);
        self.view.pan(
            f64::from(self.size.x) / 2.0 - at[0],
            f64::from(self.size.y) / 2.0 - at[1],
        );
    }

    /// Where a layer goes in the pile, or `None` if it isn't shown.
    pub fn order(&self, layer: &Layer, hidden: &HashSet<String>) -> Option<i32> {
        if hidden.contains(&layer.name) {
            return None;
        }
        let sided = layer.side != Side::None && layer.z < THROUGH;
        Some(if sided && self.flipped {
            -layer.z
        } else {
            layer.z
        })
    }

    /// Draws the page and handles the mouse. Returns the place on the page
    /// under the pointer, and how far around it still counts.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        contents: &Contents,
        selected: Option<Target>,
    ) -> (egui::Response, Option<(Point, f64)>) {
        let size = ui.available_size().max(Vec2::splat(1.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        self.place(contents, size);
        self.handle_mouse(ui, &response, rect);
        self.select(contents.scene, selected);

        let painter = ui.painter_at(rect);
        let is_board = contents.scene.kind == SceneKind::Pcb;
        let [r, g, b] = PAPER;
        let background = if is_board {
            BOARD
        } else {
            Color32::from_rgb(r, g, b)
        };
        painter.rect_filled(rect, CornerRadius::ZERO, background);
        self.show_pictures(&painter, contents, rect);
        for mesh in self.meshes(contents, rect) {
            painter.add(Shape::mesh(mesh.clone()));
        }
        if let Some(Target::Part(group) | Target::Sheet(group)) = selected
            && let Some((page, bounds)) = contents.index.place(group)
            && page == contents.page
        {
            let frame = Rect::from_two_pos(
                self.on_screen(rect, bounds.min),
                self.on_screen(rect, bounds.max),
            );
            let color = highlight(is_board);
            painter.rect(
                frame.expand(5.0),
                CornerRadius::same(4),
                color.gamma_multiply(0.15),
                Stroke::new(2.0, color),
                StrokeKind::Outside,
            );
        }

        let pointer = response.hover_pos().map(|at| {
            let at = at - rect.min;
            let point = self.view.to_world([at.x.into(), at.y.into()]);
            (point, 4.0 / self.view.scale)
        });
        (response, pointer)
    }

    /// Writes on top of the drawing, at places on the page.
    pub fn show_labels(&self, ui: &egui::Ui, rect: Rect, labels: &[(Point, String)]) {
        let painter = ui.painter_at(rect);
        let font = egui::FontId::proportional(12.0);
        for (point, text) in labels {
            let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
            let middle = self.on_screen(rect, *point);
            let back = Rect::from_center_size(middle, galley.size() + Vec2::new(8.0, 2.0));
            painter.rect_filled(back, CornerRadius::same(3), LABEL);
            painter.galley(back.min + Vec2::new(4.0, 1.0), galley, Color32::WHITE);
        }
    }

    fn place(&mut self, contents: &Contents, size: Vec2) {
        if self.view.mirrored != self.flipped {
            self.view.set_mirrored(self.flipped, size.x.into());
        }
        if let Some(fit) = self.fit {
            let bounds = bounds(contents, fit);
            self.view
                .fit(&bounds, size.x.into(), size.y.into(), PADDING);
        } else if size != self.size {
            // The middle stays where it is.
            let change = (size - self.size) / 2.0;
            self.view.pan(change.x.into(), change.y.into());
        }
        self.size = size;
    }

    fn handle_mouse(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        let moved = response.drag_delta();
        if moved != Vec2::ZERO {
            self.view.pan(moved.x.into(), moved.y.into());
            self.fit = None;
        }
        if response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if let Some(pointer) = response.hover_pos() {
            // A pinch, or the wheel. The wheel zooms, as it does in KiCad.
            let (pinch, wheel) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            let factor = f64::from(pinch) * f64::from(wheel / 200.0).exp();
            if (factor - 1.0).abs() > 1e-6 {
                self.zoom_at(pointer - rect.min, factor);
            }
        }
    }

    fn select(&mut self, scene: &Scene, selected: Option<Target>) {
        if self.selected != selected {
            self.selected = selected;
            self.highlight = match selected {
                Some(Target::Net(net)) => Some(Meshes::of(scene, |item| item.net == Some(net))),
                _ => None,
            };
        }
    }

    fn on_screen(&self, rect: Rect, point: Point) -> Pos2 {
        let [x, y] = self.view.to_screen(point);
        rect.min + Vec2::new(x as f32, y as f32)
    }

    fn show_pictures(&mut self, painter: &egui::Painter, contents: &Contents, rect: Rect) {
        let pictures = contents.pictures.iter().enumerate();
        for (i, picture) in pictures.filter(|(_, p)| p.page == contents.page) {
            let corners = picture.corners.map(|corner| self.on_screen(rect, corner));
            let texture = self.textures.entry(i).or_insert_with(|| {
                let options = egui::TextureOptions::LINEAR
                    .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                let name = format!("kicad-picture-{i}");
                painter
                    .ctx()
                    .load_texture(name, picture.pixels.clone(), options)
            });
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(
                texture.id(),
                Rect::from_two_pos(corners[0], corners[1]),
                whole,
                Color32::WHITE,
            );
        }
    }

    /// The page's triangles where they belong on screen. They are kept as long
    /// as nothing moves, because a large board has millions.
    fn meshes(&mut self, contents: &Contents, rect: Rect) -> &[Arc<Mesh>] {
        let key = FrameKey {
            transform: Transform {
                linear: self.view.linear(),
                origin: [
                    f64::from(rect.min.x) + self.view.tx,
                    f64::from(rect.min.y) + self.view.ty,
                ],
                scale: self.view.scale,
            },
            page: contents.page.to_owned(),
            hidden: contents.hidden.clone(),
            selected: self.selected,
        };
        if self.drawn.as_ref().is_none_or(|(drawn, _)| *drawn != key) {
            let meshes = self.draw(contents, &key.transform);
            self.drawn = Some((key, meshes));
        }
        self.drawn.as_ref().map_or(&[], |(_, meshes)| meshes)
    }

    fn draw(&self, contents: &Contents, transform: &Transform) -> Vec<Arc<Mesh>> {
        let is_board = contents.scene.kind == SceneKind::Pcb;
        let mut layers: Vec<(i32, &Layer)> = contents
            .scene
            .layers
            .iter()
            .filter_map(|layer| Some((self.order(layer, contents.hidden)?, layer)))
            .collect();
        layers.sort_by_key(|(order, _)| *order);
        let mesh = |meshes: &Meshes, layer: &Layer, color: Color32, extra: f32| {
            let mesh = meshes.0.get(&(contents.page.to_owned(), layer.id))?;
            Some(Arc::new(mesh.on_screen(transform, color, extra)))
        };
        let own_color = |layer: &Layer| {
            let [r, g, b, a] = layer.color;
            Color32::from_rgba_unmultiplied(r, g, b, a)
        };
        let mut drawn = vec![];
        for (_, layer) in &layers {
            let mut color = own_color(layer);
            if is_board && self.highlight.is_some() {
                color = color.gamma_multiply(DIMMED);
            }
            drawn.extend(mesh(contents.meshes, layer, color, 0.0));
        }
        if let Some(selected) = &self.highlight {
            for (_, layer) in &layers {
                // Copper keeps its color, because that shows its layer.
                drawn.extend(if is_board {
                    mesh(selected, layer, own_color(layer), 0.5)
                } else {
                    // Wider letters would run into each other.
                    let is_text = matches!(layer.kind, LayerKind::Text | LayerKind::Sheet);
                    let extra = if is_text { 0.0 } else { 2.0 };
                    mesh(selected, layer, highlight(false), extra)
                });
            }
        }
        drawn
    }
}

fn highlight(is_board: bool) -> Color32 {
    if is_board {
        Color32::WHITE
    } else {
        Color32::from_rgb(200, 0, 160)
    }
}

fn bounds(contents: &Contents, fit: Fit) -> BBox {
    let scene = contents.scene;
    if fit == Fit::WholeSheet
        && let Some(sheet) = schematic::page_box(scene, contents.page)
    {
        return sheet;
    }
    let layers: HashSet<LayerId> = scene
        .layers
        .iter()
        .filter(|layer| match scene.kind {
            SceneKind::Pcb => layer.kind == LayerKind::EdgeCuts,
            // The frame and title block.
            _ => layer.kind != LayerKind::Drawing || layer.name == "Graphics",
        })
        .map(|layer| layer.id)
        .collect();
    let mut bounds = BBox::EMPTY;
    for item in scene.items.iter().filter(|i| layers.contains(&i.layer)) {
        if page_of(item) == contents.page {
            bounds.union(&item.prim.bbox());
        }
    }
    for picture in contents.pictures.iter().filter(|p| p.page == contents.page) {
        bounds.include(picture.corners[0]);
        bounds.include(picture.corners[1]);
    }
    if bounds.is_empty() {
        // An empty sheet, or a board without an outline.
        schematic::page_box(scene, contents.page).unwrap_or(scene.bbox)
    } else {
        bounds
    }
}
