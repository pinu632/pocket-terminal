use crate::ui::icons::{ActionIcon, ApiIcon, ProjectIcon, ShellIcon};
use anyhow::{Context, Result};
use glyphon::{ContentType, RasterizeCustomGlyphRequest, RasterizedCustomGlyph};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};

/// Parse bundled SVGs once. Glyphon's shared atlas caches their rendered pixels
/// by icon and physical size, including separate entries for each DPI scale.
pub(super) struct SvgIcons {
    trees: Vec<Tree>,
}

impl SvgIcons {
    pub fn new() -> Result<Self> {
        let trees = ShellIcon::ALL
            .into_iter()
            .map(ShellIcon::svg)
            .chain(ActionIcon::ALL.into_iter().map(ActionIcon::svg))
            .chain(ProjectIcon::ALL.into_iter().map(ProjectIcon::svg))
            .chain(ApiIcon::ALL.into_iter().map(ApiIcon::svg))
            .enumerate()
            .map(|(index, svg)| {
                Tree::from_data(svg, &Options::default())
                    .with_context(|| format!("Parsing bundled icon {index}"))
            })
            .collect::<Result<_>>()?;
        Ok(Self { trees })
    }

    fn render(&self, id: u16, width: u32, height: u32) -> Option<Pixmap> {
        let tree = self.trees.get(usize::from(id))?;
        let mut pixmap = Pixmap::new(width, height)?;
        let size = tree.size();
        let transform = if id >= ShellIcon::ALL.len() as u16 && !ActionIcon::is_tab_control(id) {
            // Uploaded SVG canvases have different amounts of empty padding.
            // Fit the painted bounds into a shared slot with a 5% margin.
            let bounds = tree.root().abs_stroke_bounding_box();
            let scale = (width as f32 * 0.9 / bounds.width().max(0.001))
                .min(height as f32 * 0.9 / bounds.height().max(0.001));
            Transform::from_scale(scale, scale).post_translate(
                (width as f32 - bounds.width() * scale) / 2.0 - bounds.x() * scale,
                (height as f32 - bounds.height() * scale) / 2.0 - bounds.y() * scale,
            )
        } else {
            // Tab controls share a canvas and stroke width. Preserve those metrics
            // instead of enlarging narrow chevrons to their painted bounds.
            let scale = (width as f32 / size.width()).min(height as f32 / size.height());
            Transform::from_scale(scale, scale).post_translate(
                (width as f32 - size.width() * scale) / 2.0,
                (height as f32 - size.height() * scale) / 2.0,
            )
        };
        resvg::render(tree, transform, &mut pixmap.as_mut());
        Some(pixmap)
    }

    pub fn rasterize(&self, request: RasterizeCustomGlyphRequest) -> Option<RasterizedCustomGlyph> {
        let pixmap = self.render(
            request.id,
            u32::from(request.width),
            u32::from(request.height),
        )?;
        let action_mask = request.id >= ShellIcon::ALL.len() as u16
            && request.id < ProjectIcon::Maven as u16
            && request.id != ActionIcon::Palette as u16;
        if action_mask || request.id >= ApiIcon::Send as u16 || ProjectIcon::uses_mask(request.id) {
            // An alpha mask lets Glyphon apply the menu color once, without
            // multiplying SVG edge coverage twice during alpha blending.
            Some(RasterizedCustomGlyph {
                data: pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect(),
                content_type: ContentType::Mask,
            })
        } else {
            // tiny-skia stores premultiplied RGBA; Glyphon's color pipeline
            // uses straight-alpha blending, so colored artwork needs conversion.
            Some(RasterizedCustomGlyph {
                data: pixmap
                    .pixels()
                    .iter()
                    .flat_map(|pixel| {
                        let color = pixel.demultiply();
                        [color.red(), color.green(), color.blue(), color.alpha()]
                    })
                    .collect(),
                content_type: ContentType::Color,
            })
        }
    }

    pub fn window_icon(&self) -> Result<winit::window::Icon> {
        let pixmap = self
            .render(ShellIcon::Terminal as u16, 64, 64)
            .context("Rendering application icon")?;
        // SVG pixels are premultiplied; winit's native icon expects straight RGBA.
        let rgba = pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect();
        winit::window::Icon::from_rgba(rgba, 64, 64).context("Creating application icon")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_edges_use_coverage_masks_and_straight_color_alpha() {
        let icons = SvgIcons::new().unwrap();
        let request = |id| RasterizeCustomGlyphRequest {
            id,
            width: 25,
            height: 25,
            x_bin: glyphon::SubpixelBin::Zero,
            y_bin: glyphon::SubpixelBin::Zero,
            scale: 1.0,
        };
        let plus = icons.rasterize(request(ActionIcon::Plus as u16)).unwrap();
        assert_eq!(plus.content_type, ContentType::Mask);
        assert_eq!(plus.data.len(), 25 * 25);
        assert_eq!(plus.data[12 * 25 + 12], 255);
        assert_eq!(plus.data[0], 0);
        assert!(plus.data.iter().any(|&alpha| alpha > 0 && alpha < 255));

        let id = ActionIcon::Palette as u16;
        let colored = icons.rasterize(request(id)).unwrap();
        assert_eq!(colored.content_type, ContentType::Color);
        let rendered = icons.render(id, 25, 25).unwrap();
        let mut checked_edge = false;
        for (pixel, rgba) in rendered
            .pixels()
            .iter()
            .zip(colored.data.as_chunks::<4>().0)
        {
            if pixel.alpha() > 0 && pixel.alpha() < 255 {
                let straight = pixel.demultiply();
                assert_eq!(
                    *rgba,
                    [
                        straight.red(),
                        straight.green(),
                        straight.blue(),
                        straight.alpha()
                    ]
                );
                checked_edge = true;
            }
        }
        assert!(checked_edge);
    }

    #[test]
    fn supplied_svgs_render_at_menu_and_high_dpi_sizes() {
        let icons = SvgIcons::new().unwrap();
        for id in ShellIcon::ALL
            .into_iter()
            .map(|icon| icon as u16)
            .chain(ActionIcon::ALL.into_iter().map(|icon| icon as u16))
            .chain(ProjectIcon::ALL.into_iter().map(|icon| icon as u16))
            .chain(ApiIcon::ALL.into_iter().map(|icon| icon as u16))
        {
            for size in [16, 18, 24, 27, 36, 64] {
                let pixmap = icons.render(id, size, size).unwrap();
                assert!(
                    pixmap.pixels().iter().any(|pixel| pixel.alpha() != 0),
                    "empty icon {}",
                    id
                );
                assert_eq!(pixmap.data().len(), size as usize * size as usize * 4);
                if id >= ProjectIcon::Maven as u16 {
                    let glyph = icons
                        .rasterize(RasterizeCustomGlyphRequest {
                            id,
                            width: size as u16,
                            height: size as u16,
                            x_bin: glyphon::SubpixelBin::Zero,
                            y_bin: glyphon::SubpixelBin::Zero,
                            scale: 1.0,
                        })
                        .unwrap();
                    let (content_type, channels) =
                        if id >= ApiIcon::Send as u16 || ProjectIcon::uses_mask(id) {
                            (ContentType::Mask, 1)
                        } else {
                            (ContentType::Color, 4)
                        };
                    assert_eq!(glyph.content_type, content_type);
                    assert_eq!(glyph.data.len(), size as usize * size as usize * channels);
                }
                if id == ActionIcon::Checkmark as u16 || id == ActionIcon::Trash as u16 {
                    assert_eq!(
                        pixmap.pixels()[0].alpha(),
                        0,
                        "icon must not paint a background tile"
                    );
                }
                if id == ActionIcon::Checkmark as u16 {
                    assert!(
                        pixmap.pixels().iter().filter(|p| p.alpha() != 0).count()
                            < pixmap.pixels().len() / 2
                    );
                }
            }
        }
        icons.window_icon().unwrap();
    }
}
