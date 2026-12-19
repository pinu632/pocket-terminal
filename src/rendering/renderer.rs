use crate::{
    input::selection::SelectionViewport,
    terminal::Size,
    ui::chrome::{Label, Scene},
};
use alacritty_terminal::{
    Term,
    event::EventListener,
    grid::{Dimensions, Indexed},
    index::{Column, Line, Point},
    term::cell::Flags,
    vte::ansi::{Color as AnsiColor, CursorShape},
};
use anyhow::{Context, Result};
use glyphon::{
    Attrs, Buffer, Cache, Color, CustomGlyph, Family, FontSystem, Metrics, Resolution, Shaping,
    SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Wrap,
};
use std::{collections::HashMap, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use wgpu::util::DeviceExt;
use winit::window::Window;

use super::palette::resolve_color;
#[cfg(test)]
use super::palette::{BACKGROUND, FOREGROUND};

type TextSpan = (String, [u8; 3], Flags);

fn trim_trailing_spaces(spans: &mut Vec<TextSpan>) {
    // Backgrounds/selection/underlines are drawn separately. Invisible padding
    // must not invalidate every shaped row whenever the window gains a column.
    while let Some((text, _, _)) = spans.last_mut() {
        text.truncate(text.trim_end_matches(' ').len());
        if !text.is_empty() {
            break;
        }
        spans.pop();
    }
}

fn push_span(line: &mut Vec<TextSpan>, text: &str, color: [u8; 3], flags: Flags) {
    if let Some((previous, previous_color, previous_flags)) = line.last_mut()
        && *previous_color == color
        && *previous_flags == flags
    {
        previous.push_str(text);
    } else {
        line.push((text.to_owned(), color, flags));
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct ChromeKey {
    syntax: Vec<crate::ui::json::ColorSpan>,
    text: String,
    size: u32,
    bold: bool,
    mono: bool,
}

fn cursor_x(buffer: &Buffer, byte: usize) -> f32 {
    if let Some(run) = buffer.layout_runs().next() {
        for glyph in run.glyphs {
            if byte >= glyph.start && byte <= glyph.end {
                let start = glyph.start.min(run.text.len());
                let end = glyph.end.min(run.text.len());
                let count = run.text[start..end].graphemes(true).count().max(1);
                let prefix = run.text[start..byte.min(end)].graphemes(true).count();
                let fraction = prefix as f32 / count as f32;
                return glyph.x
                    + glyph.w
                        * if glyph.level.is_rtl() {
                            1.0 - fraction
                        } else {
                            fraction
                        };
            }
        }
        return if byte == 0 { 0.0 } else { run.line_w };
    }
    0.0
}

pub struct Renderer {
    pub adapter_info: String,
    appearance: crate::persistence::Settings,
    blink_epoch: std::time::Instant,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    rectangles: wgpu::RenderPipeline,
    chrome_shapes: wgpu::RenderPipeline,
    chrome_renderer: TextRenderer,
    chrome_buffers: Vec<Arc<Buffer>>,
    chrome_cache: HashMap<ChromeKey, (Arc<Buffer>, u64)>,
    chrome_epoch: u64,
    chrome_labels: Vec<Label>,
    #[cfg(test)]
    chrome_shape_count: usize,
    svg_icons: super::icons::SvgIcons,
    icon_buffer: Buffer,
    header_height: f32,
    terminal_width: Option<f32>,
    terminal_focused: bool,
    rows: Vec<Buffer>,
    row_content: Vec<Vec<TextSpan>>,
    cached_offset: usize,
    last_scroll_translation: f32,
    cell_width: f32,
    line_height: f32,
    font_size: f32,
    logical_font_size: f32,
    line_height_percent: u16,
    logical_padding: u16,
    padding: f32,
    // Keep the native window alive until the surface has been dropped.
    pub window: Arc<Window>,
}

impl Renderer {
    pub fn editor_hit(&self, x: f64, y: f64, field: usize) -> Option<crate::ui::editor::EditorHit> {
        let (index, label) = self
            .chrome_labels
            .iter()
            .enumerate()
            .filter(|(_, l)| l.editor.as_ref().is_some_and(|e| e.field == field))
            .min_by(|(_, a), (_, b)| {
                let distance = |l: &Label| ((l.bounds.y + l.bounds.height * 0.5) as f64 - y).abs();
                distance(a).total_cmp(&distance(b))
            })?;
        let editor = label.editor.as_ref()?;
        let buffer = self.chrome_buffers.get(index)?;
        let cursor = buffer.hit(
            (x as f32 - label.bounds.x).max(0.0),
            (y as f32 - label.bounds.y).clamp(0.0, label.bounds.height - 0.1),
        );
        let byte = cursor.map_or(0, |c| c.index.min(label.text.len()));
        let at = if editor.masked {
            let col = label.text[..byte].graphemes(true).count();
            editor
                .masked_offsets
                .get(col)
                .copied()
                .unwrap_or(editor.source_end)
        } else {
            (editor.source_start + byte).min(editor.source_end)
        };
        Some(crate::ui::editor::EditorHit { field, at })
    }

    pub async fn new(window: Arc<Window>) -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .context("No compatible GPU adapter found")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("GPU does not support this window surface")?;
        let caps = surface.get_capabilities(&adapter);
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);
        let cache = Cache::new(&device);
        let viewport = Viewport::new(&device, &cache);
        let mut atlas = TextAtlas::new(&device, &queue, &cache, config.format);
        let text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let chrome_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Terminal cell backgrounds"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/rectangles.wgsl").into()),
        });
        let rectangles = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Terminal rectangles"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 20,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let chrome_shapes = super::chrome::pipeline(&device, config.format);
        let svg_icons = super::icons::SvgIcons::new()?;
        window.set_window_icon(Some(svg_icons.window_icon()?));
        let mut font_system = FontSystem::new();
        let icon_buffer = Buffer::new(&mut font_system, Metrics::new(14.0, 20.0));
        let mut renderer = Self {
            appearance: crate::persistence::Settings::default(),
            blink_epoch: std::time::Instant::now(),
            adapter_info: format!("{:?}", adapter.get_info()),
            device,
            queue,
            surface,
            config,
            font_system,
            swash_cache: SwashCache::new(),
            viewport,
            atlas,
            text_renderer,
            rectangles,
            chrome_shapes,
            chrome_renderer,
            chrome_buffers: Vec::new(),
            chrome_labels: Vec::new(),
            chrome_cache: HashMap::new(),
            chrome_epoch: 0,
            #[cfg(test)]
            chrome_shape_count: 0,
            svg_icons,
            icon_buffer,
            header_height: 0.0,
            terminal_width: None,
            terminal_focused: true,
            rows: Vec::new(),
            row_content: Vec::new(),
            cached_offset: 0,
            last_scroll_translation: 0.0,
            cell_width: 0.0,
            line_height: 0.0,
            font_size: 0.0,
            logical_font_size: 16.0,
            line_height_percent: 138,
            logical_padding: 10,
            padding: 0.0,
            window,
        };
        renderer.update_metrics();
        Ok(renderer)
    }

    fn update_metrics(&mut self) {
        let scale = self.window.scale_factor() as f32;
        self.font_size = self.logical_font_size * scale;
        self.line_height =
            (self.logical_font_size * (self.line_height_percent as f32 / 100.0) * scale).ceil();
        self.padding = (self.logical_padding as f32 * scale).ceil();
        let mut probe = Buffer::new(
            &mut self.font_system,
            Metrics::new(self.font_size, self.line_height),
        );
        probe.set_text(
            &mut self.font_system,
            "M",
            &Attrs::new().family(if self.appearance.font_family == "monospace" {
                Family::Monospace
            } else {
                Family::Name(&self.appearance.font_family)
            }),
            Shaping::Basic,
        );
        probe.shape_until_scroll(&mut self.font_system, false);
        self.cell_width = probe
            .layout_runs()
            .next()
            .map(|run| run.line_w)
            .unwrap_or(self.font_size * 0.6)
            .max(1.0);
        self.chrome_labels.clear();
        self.rows.clear();
        self.row_content.clear();
    }

    pub fn set_font_size(&mut self, size: u16) {
        let size = f32::from(size.clamp(8, 48));
        if self.logical_font_size != size {
            self.logical_font_size = size;
            self.update_metrics();
        }
    }

    pub fn apply_appearance(&mut self, settings: &crate::persistence::Settings) -> Result<()> {
        #[cfg(windows)]
        {
            crate::platform::windows::window::set_opacity(&self.window, settings.opacity_percent)?;
            crate::platform::windows::window::set_dark_background(
                &self.window,
                settings.background(),
            )?;
        }
        self.appearance = settings.clone();
        self.appearance.sessions.clear();
        self.blink_epoch = std::time::Instant::now();
        self.update_metrics();
        Ok(())
    }

    pub fn set_layout(&mut self, line_height_percent: u16, padding: u16) {
        if self.line_height_percent != line_height_percent || self.logical_padding != padding {
            self.line_height_percent = line_height_percent;
            self.logical_padding = padding;
            self.update_metrics();
        }
    }

    pub fn set_header_height(&mut self, height: f32) {
        self.header_height = height;
    }

    pub fn set_terminal_pane(&mut self, width: Option<f32>, focused: bool) {
        self.terminal_width = width;
        self.terminal_focused = focused;
    }

    pub fn cell_size(&self) -> (f32, f32) {
        (self.cell_width, self.line_height)
    }

    pub fn selection_view<T: EventListener>(&self, term: &Term<T>) -> SelectionViewport {
        SelectionViewport {
            padding: self.padding,
            top: self.padding + self.header_height,
            cell_width: self.cell_width,
            line_height: self.line_height,
            columns: term.columns(),
            rows: term.screen_lines(),
            display_offset: term.grid().display_offset(),
            history: term.history_size(),
            translation: self.last_scroll_translation,
        }
    }

    pub fn terminal_size(&self) -> Size {
        // Use the last drawable surface, never Windows' nonzero iconic client area.
        // Restores update this configuration before resizing the engine and ConPTY.
        Size {
            cols: (((self.terminal_width.unwrap_or(self.config.width as f32) - 2.0 * self.padding)
                / self.cell_width)
                .floor() as u16)
                .clamp(2, 1000),
            rows: (((self.config.height as f32 - 2.0 * self.padding - self.header_height)
                / self.line_height)
                .floor() as u16)
                .clamp(1, 1000),
        }
    }

    pub fn resize(&mut self) {
        let size = self.window.inner_size();
        if self.window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            return;
        }
        if self.config.width != size.width || self.config.height != size.height {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            self.last_scroll_translation = 0.0;
        }
        // Window resizing should not invalidate font shaping unless DPI changed.
        if self.font_size != self.logical_font_size * self.window.scale_factor() as f32 {
            self.update_metrics();
        }
    }

    #[cfg(test)]
    pub fn render<T: EventListener>(
        &mut self,
        term: &Term<T>,
        scroll_translation: f32,
    ) -> Result<()> {
        self.render_scene(term, scroll_translation, &Scene::default())
    }

    pub fn render_scene<T: EventListener>(
        &mut self,
        term: &Term<T>,
        scroll_translation: f32,
        scene: &Scene,
    ) -> Result<()> {
        let size = self.window.inner_size();
        if self.window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.resize();
                // Lost surfaces need reconfiguration even if dimensions match.
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => {
                self.window.request_redraw();
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let content = term.renderable_content();
        // Host projections can still have the previous grid width during a
        // resize. Clip to the live pane immediately without stretching glyphs.
        let terminal_right = (self.terminal_width.unwrap_or(self.config.width as f32)
            - self.padding)
            .max(self.padding)
            .min(self.config.width as f32);
        self.last_scroll_translation = scroll_translation;
        // Include the row just below the viewport so fractional scrolling never
        // reveals an empty strip at the bottom.
        let cursor_shape = match self.appearance.cursor_style {
            1 => CursorShape::Underline,
            2 => CursorShape::Block,
            3 => CursorShape::Beam,
            _ => content.cursor.shape,
        };
        let cursor_visible = !self.appearance.cursor_blink
            || !self.window.has_focus()
            || (self.blink_epoch.elapsed().as_millis() / 500).is_multiple_of(2);
        let foreground = self.appearance.foreground();
        let background = self.appearance.background();
        let mut lines = vec![Vec::new(); term.screen_lines() + 1];
        let translate_y = scroll_translation * self.line_height;
        let mut vertices = Vec::new();
        for (row, spans) in lines.iter_mut().enumerate() {
            let grid_line = row as i32 - content.display_offset as i32;
            if grid_line > term.bottommost_line().0 {
                continue;
            }
            for column in 0..term.columns() {
                let cell = &term.grid()[Line(grid_line)][Column(column)];
                let color = |value: AnsiColor| {
                    let index = match value {
                        AnsiColor::Named(named) => Some(named as usize),
                        AnsiColor::Indexed(index) => Some(index as usize),
                        _ => None,
                    };
                    if let Some(rgb) = index.and_then(|index| content.colors[index]) {
                        return [rgb.r, rgb.g, rgb.b];
                    }
                    use alacritty_terminal::vte::ansi::NamedColor;
                    match value {
                        AnsiColor::Named(NamedColor::Foreground) => foreground,
                        AnsiColor::Named(NamedColor::Background) => background,
                        _ => resolve_color(value),
                    }
                };
                let (mut fg, mut bg) = (color(cell.fg), color(cell.bg));
                if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if cell.flags.contains(Flags::DIM) {
                    fg = fg.map(|component| (f32::from(component) * 0.66) as u8);
                }
                let point = Point::new(Line(grid_line), Column(column));
                if content.selection.as_ref().is_some_and(|selection| {
                    selection.contains_cell(
                        &Indexed { point, cell },
                        content.cursor.point,
                        CursorShape::Underline,
                    ) || (cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                        && column > 0
                        && selection.contains(Point::new(Line(grid_line), Column(column - 1))))
                }) {
                    fg = [244, 248, 255];
                    bg = [57, 79, 112];
                }
                if cursor_visible
                    && content.display_offset == 0
                    && cursor_shape == CursorShape::Block
                    && point == content.cursor.point
                {
                    fg = background;
                    bg = foreground;
                }
                let x = self.padding + column as f32 * self.cell_width;
                let y =
                    self.padding + self.header_height + row as f32 * self.line_height + translate_y;
                if bg != background {
                    self.rectangle(&mut vertices, x, y, self.cell_width, self.line_height, bg);
                }
                if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                    self.rectangle(
                        &mut vertices,
                        x,
                        y + self.line_height - 2.0,
                        self.cell_width,
                        1.0,
                        fg,
                    );
                }
                if cell.flags.contains(Flags::STRIKEOUT) {
                    self.rectangle(
                        &mut vertices,
                        x,
                        y + self.line_height * 0.55,
                        self.cell_width,
                        1.0,
                        fg,
                    );
                }
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let mut text = if cell.flags.contains(Flags::HIDDEN) {
                    if cell.flags.contains(Flags::WIDE_CHAR) {
                        "  ".to_owned()
                    } else {
                        " ".to_owned()
                    }
                } else {
                    cell.c.to_string()
                };
                if !cell.flags.contains(Flags::HIDDEN)
                    && let Some(chars) = cell.zerowidth()
                {
                    text.extend(chars);
                }
                push_span(spans, &text, fg, cell.flags);
            }
            trim_trailing_spaces(spans);
        }
        if content.display_offset == 0
            && self.terminal_focused
            && content.cursor.shape != CursorShape::Hidden
            && cursor_visible
        {
            let x = self.padding + content.cursor.point.column.0 as f32 * self.cell_width;
            let y = self.padding
                + self.header_height
                + content.cursor.point.line.0 as f32 * self.line_height;
            let (cursor_y, width, height) = match cursor_shape {
                CursorShape::Block | CursorShape::HollowBlock => {
                    (y, self.cell_width, self.line_height)
                }
                CursorShape::Beam => (y, 2.0, self.line_height),
                _ => (y + self.line_height - 2.0, self.cell_width, 2.0),
            };
            if cursor_shape != CursorShape::HollowBlock {
                self.rectangle(&mut vertices, x, cursor_y, width, height, foreground);
            } else {
                self.rectangle(&mut vertices, x, y, width, 1.0, foreground);
                self.rectangle(&mut vertices, x, y + height - 1.0, width, 1.0, foreground);
                self.rectangle(&mut vertices, x, y, 1.0, height, foreground);
                self.rectangle(&mut vertices, x + width - 1.0, y, 1.0, height, foreground);
            }
        }
        while self.rows.len() < lines.len() {
            let mut buffer = Buffer::new(
                &mut self.font_system,
                Metrics::new(self.font_size, self.line_height),
            );
            buffer.set_wrap(&mut self.font_system, Wrap::None);
            buffer.set_monospace_width(&mut self.font_system, Some(self.cell_width));
            self.rows.push(buffer);
            self.row_content.push(Vec::new());
        }
        self.rows.truncate(lines.len());
        self.row_content.truncate(lines.len());
        // A scroll moves existing rows: move their shaped buffers with them.
        let distance = content
            .display_offset
            .abs_diff(self.cached_offset)
            .min(self.rows.len());
        if content.display_offset > self.cached_offset {
            self.rows.rotate_right(distance);
            self.row_content.rotate_right(distance);
        } else {
            self.rows.rotate_left(distance);
            self.row_content.rotate_left(distance);
        }
        self.cached_offset = content.display_offset;
        for ((buffer, cached), line) in self
            .rows
            .iter_mut()
            .zip(&mut self.row_content)
            .zip(&mut lines)
        {
            if cached == line {
                continue;
            }
            buffer.set_size(
                &mut self.font_system,
                Some(self.config.width as f32),
                Some(self.line_height),
            );
            buffer.set_rich_text(
                &mut self.font_system,
                line.iter().map(|(text, rgb, flags)| {
                    let attrs = Attrs::new()
                        .family(if self.appearance.font_family == "monospace" {
                            Family::Monospace
                        } else {
                            Family::Name(&self.appearance.font_family)
                        })
                        .color(Color::rgb(rgb[0], rgb[1], rgb[2]))
                        .weight(if flags.contains(Flags::BOLD) {
                            glyphon::Weight(
                                self.appearance.font_weight.saturating_add(300).min(900),
                            )
                        } else {
                            glyphon::Weight(self.appearance.font_weight)
                        })
                        .style(if flags.contains(Flags::ITALIC) {
                            glyphon::Style::Italic
                        } else {
                            glyphon::Style::Normal
                        });
                    (text.as_str(), attrs)
                }),
                &Attrs::new().family(if self.appearance.font_family == "monospace" {
                    Family::Monospace
                } else {
                    Family::Name(&self.appearance.font_family)
                }),
                Shaping::Basic,
                None,
            );
            buffer.shape_until_scroll(&mut self.font_system, false);
            *cached = std::mem::take(line);
        }
        self.viewport.update(
            &self.queue,
            Resolution {
                width: self.config.width,
                height: self.config.height,
            },
        );
        self.text_renderer.prepare(
            &self.device,
            &self.queue,
            &mut self.font_system,
            &mut self.atlas,
            &self.viewport,
            self.rows
                .iter()
                .take(lines.len())
                .enumerate()
                .map(|(row, buffer)| TextArea {
                    buffer,
                    left: self.padding,
                    top: self.padding
                        + self.header_height
                        + row as f32 * self.line_height
                        + translate_y,
                    scale: 1.0,
                    bounds: TextBounds {
                        left: self.padding as i32,
                        top: (self.padding + self.header_height) as i32,
                        right: (self.padding + term.columns() as f32 * self.cell_width)
                            .min(terminal_right) as i32,
                        bottom: (self.padding
                            + self.header_height
                            + term.screen_lines() as f32 * self.line_height)
                            as i32,
                    },
                    default_color: Color::rgb(foreground[0], foreground[1], foreground[2]),
                    custom_glyphs: &[],
                }),
            &mut self.swash_cache,
        )?;
        let mut chrome_vertices =
            super::chrome::vertices(scene, self.config.width, self.config.height);
        let scale = self.window.scale_factor() as f32;
        // Moving a popup changes placement, not its shaped text. Reuse glyph
        // buffers during animation; TextArea supplies this frame's coordinates.
        self.chrome_epoch = self.chrome_epoch.wrapping_add(1);
        self.chrome_buffers.clear();
        for label in &scene.labels {
            let size = label.size.unwrap_or(14.0 * scale);
            let key = ChromeKey {
                syntax: label.syntax.clone(),
                text: label.text.clone(),
                size: size.to_bits(),
                bold: label.bold,
                mono: label.monospace,
            };
            if let Some((buffer, epoch)) = self.chrome_cache.get_mut(&key) {
                *epoch = self.chrome_epoch;
                self.chrome_buffers.push(buffer.clone());
                continue;
            }
            let mut buffer = Buffer::new(
                &mut self.font_system,
                Metrics::new(size, label.size.map_or(20.0 * scale, |s| s * 1.35)),
            );
            buffer.set_wrap(&mut self.font_system, Wrap::None);
            // Text placement and clipping never change shaping. Shared buffers
            // survive moving sheets, scrolling, duplicate labels and resizing.
            buffer.set_size(&mut self.font_system, None, None);
            let attrs = Attrs::new()
                .family(if label.monospace {
                    Family::Monospace
                } else {
                    Family::SansSerif
                })
                .weight(glyphon::Weight(if label.bold { 600 } else { 400 }));
            if label.syntax.is_empty() {
                buffer.set_text(
                    &mut self.font_system,
                    &label.text,
                    &attrs,
                    Shaping::Advanced,
                );
            } else {
                let mut spans = Vec::with_capacity(label.syntax.len() * 2 + 1);
                let mut end = 0;
                for span in &label.syntax {
                    if span.range.start > end {
                        spans.push((&label.text[end..span.range.start], attrs.clone()));
                    }
                    let [r, g, b] = span.color;
                    spans.push((
                        &label.text[span.range.clone()],
                        attrs.clone().color(Color::rgb(r, g, b)),
                    ));
                    end = span.range.end;
                }
                if end < label.text.len() {
                    spans.push((&label.text[end..], attrs.clone()));
                }
                buffer.set_rich_text(
                    &mut self.font_system,
                    spans,
                    &attrs,
                    Shaping::Advanced,
                    None,
                );
            }
            buffer.shape_until_scroll(&mut self.font_system, false);
            #[cfg(test)]
            {
                self.chrome_shape_count += 1;
            }
            let buffer = Arc::new(buffer);
            self.chrome_buffers.push(buffer.clone());
            self.chrome_cache.insert(key, (buffer, self.chrome_epoch));
        }
        if self.chrome_cache.len() > 512 {
            let oldest = self.chrome_epoch.saturating_sub(2);
            self.chrome_cache.retain(|_, (_, epoch)| *epoch >= oldest);
        }
        self.chrome_labels = scene.labels.clone();
        // Selection and insertion positions use the actual shaped glyphs.
        for (buffer, label) in self.chrome_buffers.iter().zip(&scene.labels) {
            let Some(editor) = &label.editor else {
                continue;
            };
            let mut overlay = crate::ui::chrome::Scene::default();
            if let Some(selected) = &editor.selection {
                let a = cursor_x(buffer, selected.start);
                let b = cursor_x(buffer, selected.end);
                overlay.fill(
                    crate::ui::chrome::Rect {
                        x: label.bounds.x + a.min(b),
                        y: label.bounds.y,
                        width: (b - a).abs().max(scale),
                        height: label.bounds.height,
                    },
                    editor.selection_color,
                );
            }
            if let Some(at) = editor.caret {
                overlay.fill(
                    crate::ui::chrome::Rect {
                        x: label.bounds.x + cursor_x(buffer, at),
                        y: label.bounds.y + scale,
                        width: scale.max(1.0),
                        height: (label.bounds.height - 2.0 * scale).max(1.0),
                    },
                    editor.caret_color,
                );
            }
            overlay.clip_to(label.bounds);
            if let Some(clip) = label.clip {
                overlay.clip_to(clip);
            }
            chrome_vertices.extend(super::chrome::vertices(
                &overlay,
                self.config.width,
                self.config.height,
            ));
        }
        // Use the shaped text width so the insertion caret works for Unicode
        // and remains visible when a long value scrolls within its field.
        for (buffer, label) in self.chrome_buffers.iter().zip(&scene.labels) {
            if !label.caret {
                continue;
            }
            let text_width = buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max);
            let caret_width = scale.max(1.0);
            let bounds = crate::ui::chrome::Rect {
                x: label.bounds.x
                    + text_width.min((label.bounds.width - 2.0 * caret_width).max(0.0)),
                y: label.bounds.y + 2.0 * scale,
                width: caret_width,
                height: (label.size.unwrap_or(14.0 * scale) + 2.0 * scale).min(label.bounds.height),
            };
            let mut caret = crate::ui::chrome::Scene::default();
            caret.fill(bounds, label.color);
            caret.clip_to(label.bounds);
            if let Some(clip) = label.clip {
                caret.clip_to(clip);
            }
            chrome_vertices.extend(super::chrome::vertices(
                &caret,
                self.config.width,
                self.config.height,
            ));
        }
        let icon_glyphs: Vec<_> = scene
            .icons
            .iter()
            .map(|icon| {
                let color = icon.color.unwrap_or(scene.colors.muted);
                CustomGlyph {
                    id: icon.id,
                    left: icon.bounds.x,
                    top: icon.bounds.y,
                    width: icon.bounds.width,
                    height: icon.bounds.height,
                    color: Some(Color::rgb(color[0], color[1], color[2])),
                    snap_to_physical_pixel: true,
                    ..Default::default()
                }
            })
            .collect();
        self.chrome_renderer.prepare_with_custom(
            &self.device,
            &self.queue,
            &mut self.font_system,
            &mut self.atlas,
            &self.viewport,
            self.chrome_buffers
                .iter()
                .zip(&scene.labels)
                .map(|(buffer, label)| TextArea {
                    buffer,
                    left: label.bounds.x
                        + if label.caret {
                            let text_width = buffer
                                .layout_runs()
                                .map(|run| run.line_w)
                                .fold(0.0_f32, f32::max);
                            (label.bounds.width - 2.0 * scale.max(1.0) - text_width).min(0.0)
                        } else if label.right_aligned || label.centered {
                            let text_width = buffer
                                .layout_runs()
                                .map(|run| run.line_w)
                                .fold(0.0_f32, f32::max);
                            (label.bounds.width - text_width).max(0.0)
                                * if label.centered { 0.5 } else { 1.0 }
                        } else {
                            0.0
                        },
                    top: label.bounds.y
                        + if label.centered {
                            (label.bounds.height
                                - label.size.map_or(20.0 * scale, |size| size * 1.35))
                            .max(0.0)
                                * 0.5
                        } else {
                            0.0
                        },
                    scale: 1.0,
                    bounds: TextBounds {
                        left: label.text_bounds().x as i32,
                        top: label.text_bounds().y as i32,
                        right: (label.text_bounds().x + label.text_bounds().width) as i32,
                        bottom: (label.text_bounds().y + label.text_bounds().height) as i32,
                    },
                    default_color: Color::rgb(label.color[0], label.color[1], label.color[2]),
                    custom_glyphs: &[],
                })
                .chain(scene.icons.iter().enumerate().map(|(index, icon)| {
                    let clip = icon.clip.unwrap_or(crate::ui::chrome::Rect {
                        x: 0.0,
                        y: 0.0,
                        width: self.config.width as f32,
                        height: self.config.height as f32,
                    });
                    TextArea {
                        buffer: &self.icon_buffer,
                        left: 0.0,
                        top: 0.0,
                        scale: 1.0,
                        bounds: TextBounds {
                            left: clip.x.ceil() as i32,
                            top: clip.y.ceil() as i32,
                            right: (clip.x + clip.width).floor() as i32,
                            bottom: (clip.y + clip.height).floor() as i32,
                        },
                        default_color: Color::rgb(255, 255, 255),
                        custom_glyphs: &icon_glyphs[index..index + 1],
                    }
                })),
            &mut self.swash_cache,
            |request| self.svg_icons.rasterize(request),
        )?;
        let chrome_buffer = (!chrome_vertices.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Tab controls"),
                    contents: &chrome_vertices,
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let vertex_buffer = (!vertices.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cell rectangles"),
                    contents: &vertices,
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Terminal frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(background[0]) / 255.0,
                            g: f64::from(background[1]) / 255.0,
                            b: f64::from(background[2]) / 255.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let left = (self.padding as u32).min(self.config.width - 1);
            let top = ((self.padding + self.header_height) as u32).min(self.config.height - 1);
            pass.set_scissor_rect(
                left,
                top,
                ((term.columns() as f32 * self.cell_width).ceil() as u32)
                    .min((terminal_right - left as f32).max(0.0) as u32)
                    .min(self.config.width - left),
                ((term.screen_lines() as f32 * self.line_height).ceil() as u32)
                    .min(self.config.height - top),
            );
            if let Some(buffer) = &vertex_buffer {
                pass.set_pipeline(&self.rectangles);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..(vertices.len() / 20) as u32, 0..1);
            }
            self.text_renderer
                .render(&self.atlas, &self.viewport, &mut pass)?;
            pass.set_scissor_rect(0, 0, self.config.width, self.config.height);
            if let Some(buffer) = &chrome_buffer {
                pass.set_pipeline(&self.chrome_shapes);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..(chrome_vertices.len() / 24) as u32, 0..1);
            }
            self.chrome_renderer
                .render(&self.atlas, &self.viewport, &mut pass)?;
        }
        self.queue.submit(Some(encoder.finish()));
        self.window.pre_present_notify();
        frame.present();
        self.atlas.trim();
        Ok(())
    }

    fn rectangle(
        &self,
        vertices: &mut Vec<u8>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [u8; 3],
    ) {
        for (px, py) in [
            (x, y),
            (x + width, y),
            (x, y + height),
            (x, y + height),
            (x + width, y),
            (x + width, y + height),
        ] {
            for value in [
                2.0 * px / self.config.width as f32 - 1.0,
                1.0 - 2.0 * py / self.config.height as f32,
                f32::from(color[0]) / 255.0,
                f32::from(color[1]) / 255.0,
                f32::from(color[2]) / 255.0,
            ] {
                vertices.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
