/// GPU-independent physical-pixel scene shared by tab controls and the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
impl Rect {
    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right > x && bottom > y).then_some(Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x as f64
            && y >= self.y as f64
            && x < (self.x + self.width) as f64
            && y < (self.y + self.height) as f64
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Label {
    pub monospace: bool,
    pub syntax: Vec<super::json::ColorSpan>,
    pub editor: Option<super::editor::EditorLabel>,
    pub editable: bool,
    pub caret: bool,
    pub bounds: Rect,
    pub text: String,
    pub color: [u8; 3],
    pub bold: bool,
    pub right_aligned: bool,
    pub centered: bool,
    pub size: Option<f32>,
    pub clip: Option<Rect>,
}
impl Label {
    pub fn text_bounds(&self) -> Rect {
        let clip = self.clip.unwrap_or(self.bounds);
        if self.editable {
            self.bounds.intersection(clip).unwrap_or(Rect {
                width: 0.0,
                height: 0.0,
                ..self.bounds
            })
        } else {
            clip
        }
    }
}
#[derive(Default)]
pub(crate) struct Scene {
    pub colors: super::theme::Palette,
    pub triangles: Vec<Triangle>,
    pub labels: Vec<Label>,
    pub icons: Vec<Icon>,
}
pub(crate) struct Icon {
    pub id: u16,
    pub color: Option<[u8; 3]>,
    pub bounds: Rect,
    pub clip: Option<Rect>,
}
pub(crate) struct Triangle {
    pub points: [[f32; 2]; 3],
    pub color: [u8; 3],
    pub coverage: [f32; 3],
}
impl Scene {
    /// Clip a scrolling layer, including antialias coverage, before appending it.
    pub fn clip_to(&mut self, viewport: Rect) {
        let mut clipped = Vec::with_capacity(self.triangles.len());
        for triangle in self.triangles.drain(..) {
            if triangle.points.iter().all(|p| {
                p[0] >= viewport.x
                    && p[0] <= viewport.x + viewport.width
                    && p[1] >= viewport.y
                    && p[1] <= viewport.y + viewport.height
            }) {
                clipped.push(triangle);
                continue;
            }
            let mut polygon: Vec<_> = triangle.points.into_iter().zip(triangle.coverage).collect();
            for (axis, edge, minimum) in [
                (0, viewport.x, true),
                (0, viewport.x + viewport.width, false),
                (1, viewport.y, true),
                (1, viewport.y + viewport.height, false),
            ] {
                let mut output = Vec::new();
                if let Some(mut previous) = polygon.last().copied() {
                    for current in polygon {
                        let inside = |p: ([f32; 2], f32)| {
                            if minimum {
                                p.0[axis] >= edge
                            } else {
                                p.0[axis] <= edge
                            }
                        };
                        if inside(previous) != inside(current) {
                            let t =
                                (edge - previous.0[axis]) / (current.0[axis] - previous.0[axis]);
                            let mut point = [
                                previous.0[0] + t * (current.0[0] - previous.0[0]),
                                previous.0[1] + t * (current.0[1] - previous.0[1]),
                            ];
                            point[axis] = edge;
                            output.push((point, previous.1 + t * (current.1 - previous.1)));
                        }
                        if inside(current) {
                            output.push(current);
                        }
                        previous = current;
                    }
                }
                polygon = output;
            }
            if let Some(first) = polygon.first() {
                for edge in polygon[1..].windows(2) {
                    clipped.push(Triangle {
                        points: [first.0, edge[0].0, edge[1].0],
                        coverage: [first.1, edge[0].1, edge[1].1],
                        color: triangle.color,
                    });
                }
            }
        }
        self.triangles = clipped;
        self.labels.retain_mut(|label| {
            label.clip = label.clip.unwrap_or(label.bounds).intersection(viewport);
            label.clip.is_some()
        });
        self.icons.retain_mut(|icon| {
            icon.clip = icon.clip.unwrap_or(icon.bounds).intersection(viewport);
            icon.clip.is_some()
        });
    }
    pub fn append(&mut self, mut layer: Self) {
        self.triangles.append(&mut layer.triangles);
        self.labels.append(&mut layer.labels);
        self.icons.append(&mut layer.icons);
    }
    pub fn obscure_icons(&mut self, count: usize, panel: Rect) {
        let mut foreground = self.icons.split_off(count);
        self.icons.retain(|icon| {
            let r = icon.bounds;
            r.x + r.width <= panel.x
                || r.x >= panel.x + panel.width
                || r.y + r.height <= panel.y
                || r.y >= panel.y + panel.height
        });
        self.icons.append(&mut foreground);
    }
    /// Labels share a text pass, so clip existing labels before painting a popup.
    pub fn obscure_labels(&mut self, count: usize, panel: Rect) {
        let mut foreground = self.labels.split_off(count);
        let mut visible = Vec::new();
        for label in self.labels.drain(..) {
            let r = label.clip.unwrap_or(label.bounds);
            let left = r.x.max(panel.x);
            let top = r.y.max(panel.y);
            let right = (r.x + r.width).min(panel.x + panel.width);
            let bottom = (r.y + r.height).min(panel.y + panel.height);
            if right <= left || bottom <= top {
                visible.push(label);
                continue;
            }
            for clip in [
                Rect {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: top - r.y,
                },
                Rect {
                    x: r.x,
                    y: bottom,
                    width: r.width,
                    height: r.y + r.height - bottom,
                },
                Rect {
                    x: r.x,
                    y: top,
                    width: left - r.x,
                    height: bottom - top,
                },
                Rect {
                    x: right,
                    y: top,
                    width: r.x + r.width - right,
                    height: bottom - top,
                },
            ] {
                if clip.width > 0.0 && clip.height > 0.0 {
                    let mut part = label.clone();
                    part.clip = Some(clip);
                    visible.push(part);
                }
            }
        }
        visible.append(&mut foreground);
        self.labels = visible;
    }
    fn triangle(&mut self, points: [[f32; 2]; 3], color: [u8; 3], coverage: [f32; 3]) {
        self.triangles.push(Triangle {
            points,
            color,
            coverage,
        });
    }

    /// A one-physical-pixel coverage fringe softens the edge without a shadow.
    fn edge(
        &mut self,
        a: [f32; 2],
        b: [f32; 2],
        outer_a: [f32; 2],
        outer_b: [f32; 2],
        color: [u8; 3],
    ) {
        self.triangle([a, b, outer_a], color, [1.0, 1.0, 0.0]);
        self.triangle([outer_a, b, outer_b], color, [0.0, 1.0, 0.0]);
    }

    fn smooth_outline(&mut self, points: &[[f32; 2]], color: [u8; 3]) {
        if points.len() < 3 {
            return;
        }
        let count = points.len();
        let area: f32 = (0..count)
            .map(|i| {
                let a = points[i];
                let b = points[(i + 1) % count];
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        let direction = area.signum();
        let normals: Vec<_> = (0..count)
            .map(|i| {
                let a = points[i];
                let b = points[(i + 1) % count];
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let length = dx.hypot(dy).max(0.001);
                [direction * dy / length, -direction * dx / length]
            })
            .collect();
        let outer: Vec<_> = (0..count)
            .map(|i| {
                let a = normals[(i + count - 1) % count];
                let b = normals[i];
                let denominator = (1.0 + a[0] * b[0] + a[1] * b[1]).max(0.25);
                [
                    points[i][0] + (a[0] + b[0]) / denominator,
                    points[i][1] + (a[1] + b[1]) / denominator,
                ]
            })
            .collect();
        for i in 0..count {
            let next = (i + 1) % count;
            self.edge(points[i], points[next], outer[i], outer[next], color);
        }
    }
    pub fn fill(&mut self, rect: Rect, color: [u8; 3]) {
        self.polygon(
            &[
                [rect.x, rect.y],
                [rect.x + rect.width, rect.y],
                [rect.x + rect.width, rect.y + rect.height],
                [rect.x, rect.y + rect.height],
            ],
            color,
        );
    }
    /// Convex vector shapes retain their draw order with backgrounds and icons.
    pub fn polygon(&mut self, points: &[[f32; 2]], color: [u8; 3]) {
        for edge in points[1..].windows(2) {
            self.triangle([points[0], edge[0], edge[1]], color, [1.0; 3]);
        }
    }
    pub fn rounded(&mut self, rect: Rect, radius: f32, top_only: bool, color: [u8; 3]) {
        let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0);
        let mut points = Vec::with_capacity(52);
        for (cx, cy, start, curved) in [
            (rect.x + radius, rect.y + radius, 180.0_f32, true),
            (rect.x + rect.width - radius, rect.y + radius, 270.0, true),
            (
                rect.x + rect.width - radius,
                rect.y + rect.height - radius,
                0.0,
                !top_only,
            ),
            (
                rect.x + radius,
                rect.y + rect.height - radius,
                90.0,
                !top_only,
            ),
        ] {
            if curved {
                for step in 0..=12 {
                    let angle = (start + step as f32 * 7.5).to_radians();
                    points.push([cx + radius * angle.cos(), cy + radius * angle.sin()]);
                }
            } else {
                points.push([
                    if start == 0.0 {
                        rect.x + rect.width
                    } else {
                        rect.x
                    },
                    rect.y + rect.height,
                ]);
            }
        }
        self.polygon(&points, color);
        self.smooth_outline(&points, color);
    }
    /// Concave shoulders flare the bottom of a tab into the surface below it.
    pub fn outward_bottom_corners(&mut self, rect: Rect, radius: f32, color: [u8; 3]) {
        let radius = radius.min(rect.height / 2.0).max(0.0);
        let bottom = rect.y + rect.height;
        for (edge, side) in [(rect.x, -1.0), (rect.x + rect.width, 1.0)] {
            let anchor = [edge, bottom];
            let mut previous = [edge, bottom - radius];
            let mut previous_outer = [edge + side, bottom - radius];
            for step in 1..=16 {
                let angle = step as f32 * std::f32::consts::FRAC_PI_2 / 16.0;
                let point = [
                    edge + side * radius * (1.0 - angle.cos()),
                    bottom - radius + radius * angle.sin(),
                ];
                // Each wedge fills only the area outside the quarter circle;
                // a convex polygon fan would fill across this concave edge.
                self.triangle([anchor, previous, point], color, [1.0; 3]);
                let outer = [point[0] + side * angle.cos(), point[1] - angle.sin()];
                self.edge(previous, point, previous_outer, outer, color);
                previous = point;
                previous_outer = outer;
            }
        }
    }

    pub fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32, color: [u8; 3]) {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let length = dx.hypot(dy).max(0.001);
        let offset = [-dy / length * width * 0.5, dx / length * width * 0.5];
        self.polygon(
            &[
                [from[0] + offset[0], from[1] + offset[1]],
                [to[0] + offset[0], to[1] + offset[1]],
                [to[0] - offset[0], to[1] - offset[1]],
                [from[0] - offset[0], from[1] - offset[1]],
            ],
            color,
        );
    }
    pub fn label(&mut self, bounds: Rect, text: impl Into<String>, color: [u8; 3]) {
        self.label_weight(bounds, text, color, false);
    }
    pub fn label_right(&mut self, bounds: Rect, text: impl Into<String>, color: [u8; 3]) {
        self.labels.push(Label {
            monospace: false,
            syntax: Vec::new(),
            editor: None,
            editable: false,
            caret: false,
            bounds,
            text: text.into(),
            color,
            bold: false,
            right_aligned: true,
            centered: false,
            size: None,
            clip: None,
        });
    }
    pub fn label_weight(
        &mut self,
        bounds: Rect,
        text: impl Into<String>,
        color: [u8; 3],
        bold: bool,
    ) {
        self.labels.push(Label {
            monospace: false,
            syntax: Vec::new(),
            editor: None,
            editable: false,
            caret: false,
            bounds,
            text: text.into(),
            color,
            bold,
            right_aligned: false,
            centered: false,
            size: None,
            clip: None,
        });
    }
    pub fn heading(&mut self, bounds: Rect, text: impl Into<String>, color: [u8; 3], size: f32) {
        self.label_weight(bounds, text, color, true);
        self.labels.last_mut().unwrap().size = Some(size);
    }
    pub fn label_centered(&mut self, bounds: Rect, text: impl Into<String>, color: [u8; 3]) {
        self.label_weight(bounds, text, color, true);
        self.labels.last_mut().unwrap().centered = true;
    }
}
