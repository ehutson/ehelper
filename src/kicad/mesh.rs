//! Turns scene geometry into triangles.
//!
//! egui can't fill concave shapes, and working out triangles again for every
//! frame would be slow. These are worked out once, and only moved after that.

use std::f64::consts::{FRAC_PI_2, TAU};

use eda_view::vector::{Item, Point, Prim, Role};
use eframe::egui::epaint::{Color32, Mesh, Pos2, Vec2, Vertex, WHITE_UV};
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
    StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
};

/// How far a curve may be off, in millimetres.
const TOLERANCE: f32 = 0.005;
/// Lines never get thinner than this many points on screen.
const MIN_LINE: f32 = 1.0;
/// Shows tracks through the copper areas they cross.
const ZONE_OPACITY: f32 = 0.55;

/// The triangles of some items, in millimetres.
#[derive(Debug, Default, Clone)]
pub struct LayerMesh {
    vertices: Vec<Corner>,
    pub indices: Vec<u32>,
}

/// A corner of a triangle. Lines keep their center and direction apart, so they
/// can be drawn wider when they would be too thin to see.
#[derive(Debug, Clone, Copy)]
struct Corner {
    center: [f32; 2],
    offset: [f32; 2],
    half_width: f32,
    opacity: f32,
}

/// Maps millimetres to the screen: `x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub linear: [f64; 4],
    pub origin: Point,
    pub scale: f64,
}

impl LayerMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Corner positions in millimetres, with lines at least `min_line` wide.
    pub fn positions(&self, min_line: f32) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.vertices.iter().map(move |v| {
            let half_width = if v.half_width > 0.0 {
                v.half_width.max(min_line / 2.0)
            } else {
                0.0
            };
            [0, 1].map(|axis| v.center[axis] + v.offset[axis] * half_width)
        })
    }

    /// The mesh as egui draws it. `extra` widens lines, in points on screen.
    pub fn on_screen(&self, transform: &Transform, color: Color32, extra: f32) -> Mesh {
        let [a, b, c, d] = transform.linear.map(|v| v as f32);
        let scale = transform.scale as f32;
        let origin = Pos2::new(transform.origin[0] as f32, transform.origin[1] as f32);
        let vertices = self
            .vertices
            .iter()
            .map(|v| {
                let mut half_width = v.half_width;
                if half_width > 0.0 {
                    half_width = (half_width * scale + extra).max(MIN_LINE / 2.0) / scale;
                }
                let x = v.center[0] + v.offset[0] * half_width;
                let y = v.center[1] + v.offset[1] * half_width;
                Vertex {
                    pos: origin + Vec2::new(a * x + c * y, b * x + d * y),
                    uv: WHITE_UV,
                    color: if v.opacity < 1.0 {
                        color.gamma_multiply(v.opacity)
                    } else {
                        color
                    },
                }
            })
            .collect();
        Mesh {
            indices: self.indices.clone(),
            vertices,
            ..Mesh::default()
        }
    }
}

/// Fills and lines of `items`, in drawing order.
pub fn tessellate<'a>(items: impl IntoIterator<Item = &'a Item>) -> LayerMesh {
    let mut builder = Builder::default();
    for item in items {
        builder.opacity = if item.role == Role::Zone {
            ZONE_OPACITY
        } else {
            1.0
        };
        builder.prim(&item.prim);
    }
    LayerMesh {
        vertices: builder.buffers.vertices,
        indices: builder.buffers.indices,
    }
}

struct Builder {
    buffers: VertexBuffers<Corner, u32>,
    fill: FillTessellator,
    stroke: StrokeTessellator,
    opacity: f32,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            buffers: VertexBuffers::new(),
            fill: FillTessellator::new(),
            stroke: StrokeTessellator::new(),
            opacity: 1.0,
        }
    }
}

impl Builder {
    fn prim(&mut self, prim: &Prim) {
        match prim {
            Prim::Polyline { points, width } => self.line(points, false, *width),
            Prim::Strokes { strokes, width } => {
                for points in strokes {
                    self.line(points, false, *width);
                }
            }
            Prim::Polygon {
                outer,
                holes,
                fill,
                stroke,
            } => {
                if *fill {
                    self.area(outer, holes);
                }
                if *stroke > 0.0 || !*fill {
                    self.line(outer, true, *stroke);
                }
            }
            Prim::Circle {
                center,
                radius,
                fill,
                stroke,
            } => {
                let ring = arc(*center, *radius, 0.0, TAU);
                if *fill {
                    self.area(&ring, &[]);
                }
                if *stroke > 0.0 || !*fill {
                    self.line(&ring, true, *stroke);
                }
            }
            Prim::Arc {
                center,
                radius,
                start,
                end,
                width,
            } => {
                let sweep = (end - start).rem_euclid(TAU);
                self.line(&arc(*center, *radius, *start, sweep), false, *width);
            }
            Prim::Hole {
                center,
                size,
                rotation,
            } => self.area(&oblong(*center, *size, *rotation), &[]),
        }
    }

    fn line(&mut self, points: &[Point], closed: bool, width: f64) {
        let Some(path) = path(points, closed) else {
            return;
        };
        let half_width = (width.max(0.01) / 2.0) as f32;
        let opacity = self.opacity;
        let options = StrokeOptions::tolerance(TOLERANCE)
            .with_line_width(half_width * 2.0)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);
        // The only possible errors are too many vertices and invalid numbers,
        // and leaving out one shape is better than drawing nothing.
        let _ = self.stroke.tessellate_path(
            &path,
            &options,
            &mut BuffersBuilder::new(&mut self.buffers, |v: StrokeVertex| Corner {
                center: v.position_on_path().to_array(),
                offset: v.normal().to_array(),
                half_width,
                opacity,
            }),
        );
    }

    fn area(&mut self, outer: &[Point], holes: &[Vec<Point>]) {
        if outer.len() < 3 {
            return;
        }
        let mut whole = Path::builder();
        for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
            if let Some(ring) = path(ring, true) {
                whole.extend_from_paths(&[ring.as_slice()]);
            }
        }
        let opacity = self.opacity;
        let options = FillOptions::tolerance(TOLERANCE).with_fill_rule(FillRule::EvenOdd);
        let _ = self.fill.tessellate_path(
            &whole.build(),
            &options,
            &mut BuffersBuilder::new(&mut self.buffers, |v: FillVertex| Corner {
                center: v.position().to_array(),
                offset: [0.0; 2],
                half_width: 0.0,
                opacity,
            }),
        );
    }
}

fn path(points: &[Point], closed: bool) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let finite = |p: &Point| p[0].is_finite() && p[1].is_finite();
    if rest.is_empty() || !points.iter().all(finite) {
        return None;
    }
    let at = |p: &Point| point(p[0] as f32, p[1] as f32);
    let mut builder = Path::builder();
    builder.begin(at(first));
    for p in rest {
        builder.line_to(at(p));
    }
    builder.end(closed);
    Some(builder.build())
}

fn arc(center: Point, radius: f64, start: f64, sweep: f64) -> Vec<Point> {
    // Enough steps to stay within the tolerance.
    let tolerance = f64::from(TOLERANCE);
    let step = 2.0 * (1.0 - tolerance / radius.max(2.0 * tolerance)).acos();
    let steps = (sweep / step).ceil().clamp(12.0, 720.0) as usize;
    (0..=steps)
        .map(|i| {
            let angle = start + sweep * i as f64 / steps as f64;
            let (sin, cos) = angle.sin_cos();
            [center[0] + radius * cos, center[1] + radius * sin]
        })
        .collect()
}

fn oblong(center: Point, size: [f64; 2], rotation: f64) -> Vec<Point> {
    let (long, short, turn) = if size[0] >= size[1] {
        (size[0], size[1], rotation)
    } else {
        (size[1], size[0], rotation + FRAC_PI_2)
    };
    let (sin, cos) = turn.sin_cos();
    let reach = (long - short) / 2.0;
    let end = |side: f64| {
        [
            center[0] + side * reach * cos,
            center[1] + side * reach * sin,
        ]
    };
    let half_turn = TAU / 2.0;
    let mut points = arc(end(1.0), short / 2.0, turn - FRAC_PI_2, half_turn);
    points.extend(arc(end(-1.0), short / 2.0, turn + FRAC_PI_2, half_turn));
    points
}
