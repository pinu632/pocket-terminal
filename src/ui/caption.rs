use super::{
    chrome::{Rect, Scene},
    icons::ActionIcon,
    tabs::{Action, BAR_HEIGHT, TAB_CENTER},
};
use std::time::{Duration, Instant};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::ResizeDirection,
};

pub(crate) const BUTTON_WIDTH: f32 = 46.0;
pub(crate) const CONTROLS_WIDTH: f32 = 3.0 * BUTTON_WIDTH;

pub(crate) fn draw(
    scene: &mut Scene,
    width: f32,
    scale: f32,
    maximized: bool,
    pointer: Option<(f64, f64)>,
) -> Vec<(Rect, Action)> {
    let mut hits = Vec::with_capacity(3);
    let colors = scene.colors;
    for (index, action) in [Action::Minimize, Action::Maximize, Action::CloseWindow]
        .into_iter()
        .enumerate()
    {
        let x = width - CONTROLS_WIDTH + index as f32 * BUTTON_WIDTH;
        let bounds = Rect {
            x: x * scale,
            y: 0.0,
            width: BUTTON_WIDTH * scale,
            height: BAR_HEIGHT * scale,
        };
        let hovered = pointer.is_some_and(|(x, y)| bounds.contains(x, y));
        let ink = if hovered && index == 2 {
            [255, 255, 255]
        } else {
            colors.text
        };
        if hovered {
            scene.fill(
                bounds,
                if index == 2 {
                    [196, 43, 28]
                } else {
                    colors.hover
                },
            );
        }
        let cx = (x + BUTTON_WIDTH / 2.0) * scale;
        let cy = TAB_CENTER * scale;
        let point = |x, y| [cx + x * scale, cy + y * scale];
        match index {
            0 => scene.line(point(-5.0, 0.0), point(5.0, 0.0), 1.5 * scale, ink),
            1 => {
                let square = |scene: &mut Scene, x, y| {
                    for (from, to) in [
                        ((x, y), (x + 9.0, y)),
                        ((x + 9.0, y), (x + 9.0, y + 9.0)),
                        ((x + 9.0, y + 9.0), (x, y + 9.0)),
                        ((x, y + 9.0), (x, y)),
                    ] {
                        scene.line(point(from.0, from.1), point(to.0, to.1), 1.5 * scale, ink);
                    }
                };
                if maximized {
                    // Only the exposed edges of the rear square are visible.
                    scene.line(point(-2.5, -6.0), point(6.0, -6.0), 1.5 * scale, ink);
                    scene.line(point(6.0, -6.0), point(6.0, 2.5), 1.5 * scale, ink);
                    square(scene, -5.0, -3.5);
                } else {
                    square(scene, -4.5, -4.5);
                }
            }
            _ => {
                ActionIcon::TabClose.draw_tab_control(
                    scene,
                    x + BUTTON_WIDTH / 2.0,
                    TAB_CENTER,
                    scale,
                    ink,
                );
            }
        }
        hits.push((bounds, action));
    }
    hits
}

#[derive(Default)]
pub(crate) struct CaptionDrag {
    previous: Option<(PhysicalPosition<f64>, Instant)>,
}
impl CaptionDrag {
    pub fn double_click(&mut self, point: PhysicalPosition<f64>, scale: f64, now: Instant) -> bool {
        let double = self.previous.is_some_and(|(last, time)| {
            now.saturating_duration_since(time) <= Duration::from_millis(500)
                && (point.x - last.x).abs() <= 5.0 * scale
                && (point.y - last.y).abs() <= 5.0 * scale
        });
        self.previous = if double { None } else { Some((point, now)) };
        double
    }
}

/// Borderless windows still use the OS move/resize loop, outside terminal input.
pub(crate) fn resize_direction(
    point: PhysicalPosition<f64>,
    size: PhysicalSize<u32>,
    scale: f64,
    maximized: bool,
) -> Option<ResizeDirection> {
    if maximized
        || point.x < 0.0
        || point.y < 0.0
        || point.x >= f64::from(size.width)
        || point.y >= f64::from(size.height)
    {
        return None;
    }
    let border = 5.0 * scale;
    let left = point.x < border;
    let right = point.x >= f64::from(size.width) - border;
    let top = point.y < border;
    let bottom = point.y >= f64::from(size.height) - border;
    use ResizeDirection::*;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(NorthWest),
        (_, true, true, _) => Some(NorthEast),
        (true, _, _, true) => Some(SouthWest),
        (_, true, _, true) => Some(SouthEast),
        (true, _, _, _) => Some(West),
        (_, true, _, _) => Some(East),
        (_, _, true, _) => Some(North),
        (_, _, _, true) => Some(South),
        _ => None,
    }
}
