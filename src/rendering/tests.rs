use super::*;

#[test]
fn extra_blank_columns_do_not_invalidate_text_layout() {
    let mut small = vec![("prompt> ".to_owned(), FOREGROUND, Flags::empty())];
    let mut large = vec![
        (
            "prompt>                       ".to_owned(),
            FOREGROUND,
            Flags::empty(),
        ),
        ("   ".to_owned(), [255, 0, 0], Flags::BOLD),
    ];
    trim_trailing_spaces(&mut small);
    trim_trailing_spaces(&mut large);
    assert_eq!(small, large);
    assert_eq!(small[0].0, "prompt>");
    let mut spaces = vec![("    ".to_owned(), FOREGROUND, Flags::empty())];
    trim_trailing_spaces(&mut spaces);
    assert!(spaces.is_empty());
}

#[cfg(windows)]
#[test]
#[ignore = "requires a desktop and GPU; run explicitly for renderer changes"]
fn renders_fractional_scrollback_and_reuses_moved_rows() {
    use alacritty_terminal::{
        event::VoidListener, grid::Scroll, term::Config, vte::ansi::Processor,
    };
    use winit::{
        application::ApplicationHandler,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, EventLoop},
        platform::windows::EventLoopBuilderExtWindows,
        window::WindowId,
    };

    struct SmokeTest;
    impl ApplicationHandler for SmokeTest {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_title("PocketTerminal renderer test")
                            .with_visible(false),
                    )
                    .unwrap(),
            );
            crate::platform::windows::window::set_dark_background(&window, BACKGROUND).unwrap();
            let mut renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let mut term = Term::new(Config::default(), &renderer.terminal_size(), VoidListener);
            // Exercise both alpha-mask action icons and colored shell artwork
            // through the actual GPU atlas and blend pipeline.
            let mut scene = Scene::default();
            for (index, icon) in crate::ui::icons::ActionIcon::ALL.into_iter().enumerate() {
                icon.draw(&mut scene, 20.0 + index as f32 * 28.0, 60.0, 1.25);
            }
            crate::ui::icons::ShellIcon::PowerShell.draw(&mut scene, 20.0, 90.0, 1.25);
            for (index, text) in ["Settings", "Font size", "16"].into_iter().enumerate() {
                scene.label(
                    crate::ui::chrome::Rect {
                        x: 20.0,
                        y: 120.0 + index as f32 * 28.0,
                        width: 220.0,
                        height: 24.0,
                    },
                    text,
                    FOREGROUND,
                );
            }
            renderer.render_scene(&term, 0.0, &scene).unwrap();
            let mut shaped = renderer.chrome_shape_count;
            for text in ["160", "16", "1", ""] {
                scene.labels[2].text = text.into();
                renderer.render_scene(&term, 0.0, &scene).unwrap();
                assert_eq!(
                    renderer.chrome_shape_count,
                    if text == "16" { shaped } else { shaped + 1 },
                    "typing must shape only new text, and undo should reuse cached text"
                );
                shaped = renderer.chrome_shape_count;
            }
            scene.labels[0].bounds.x += 10.0;
            renderer.render_scene(&term, 0.0, &scene).unwrap();
            assert_eq!(renderer.chrome_shape_count, shaped);
            // Real glyph hit-testing, caret/selection overlays and uploaded SVGs.
            // Changing the caret or field position must reuse the shaped buffer.
            let mut editor = crate::ui::editor::TextEditor::default();
            let value = r#"{"a":[1,true]}"#;
            let mut bounds = crate::ui::chrome::Rect {
                x: 20.0,
                y: 150.0,
                width: 300.0,
                height: 38.0,
            };
            let mut scene = Scene::default();
            editor.draw(
                &mut scene,
                value,
                crate::ui::editor::EditorView {
                    field: 1,
                    bounds,
                    focused: true,
                    multiline: false,
                    masked: false,
                    json: true,
                    scale: 1.0,
                },
            );
            crate::ui::icons::ApiIcon::Send.draw_in(
                &mut scene,
                crate::ui::chrome::Rect {
                    x: 20.0,
                    y: 200.0,
                    width: 20.0,
                    height: 20.0,
                },
                [96, 165, 250],
            );
            renderer.render_scene(&term, 0.0, &scene).unwrap();
            let shaped = renderer.chrome_shape_count;
            let colors: std::collections::HashSet<_> = renderer.chrome_buffers[0]
                .layout_runs()
                .flat_map(|run| run.glyphs.iter().filter_map(|glyph| glyph.color_opt))
                .collect();
            assert!(
                colors.len() >= 5,
                "JSON colors must reach the shaped GPU glyphs"
            );
            let label = &renderer.chrome_labels[0];
            let x = label.bounds.x + cursor_x(&renderer.chrome_buffers[0], 3);
            let hit = renderer
                .editor_hit(f64::from(x), f64::from(label.bounds.y + 8.0), 1)
                .unwrap();
            assert_eq!(hit.at, 3);
            editor.move_to(value, 3, false);
            bounds.x += 21.0;
            let mut scene = Scene::default();
            editor.draw(
                &mut scene,
                value,
                crate::ui::editor::EditorView {
                    field: 1,
                    bounds,
                    focused: true,
                    multiline: false,
                    masked: false,
                    json: true,
                    scale: 1.0,
                },
            );
            renderer.render_scene(&term, 0.0, &scene).unwrap();
            assert_eq!(
                renderer.chrome_shape_count, shaped,
                "cursor movement and animation must reuse glyph layouts"
            );
            let mut parser: Processor = Processor::new();
            for index in 0..150 {
                parser.advance(
                    &mut term,
                    format!("row {index:03} \x1b[31mcolored\x1b[0m text\r\n").as_bytes(),
                );
            }
            term.scroll_display(Scroll::Delta(5));
            renderer.render(&term, 0.0).unwrap();
            let old_top = renderer.row_content[0].clone();
            term.scroll_display(Scroll::Delta(1));
            renderer.render(&term, -0.5).unwrap();
            assert_eq!(renderer.row_content[1], old_top);
            let top = term
                .topmost_line()
                .max(Line(-(term.grid().display_offset() as i32)));
            let mut selected = alacritty_terminal::selection::Selection::new(
                alacritty_terminal::selection::SelectionType::Simple,
                Point::new(top, Column(0)),
                alacritty_terminal::index::Side::Left,
            );
            selected.update(
                Point::new(top, Column(2)),
                alacritty_terminal::index::Side::Right,
            );
            term.selection = Some(selected);
            renderer.render(&term, -0.5).unwrap();
            assert_eq!(renderer.row_content[0][0].1, [244, 248, 255]);
            assert_eq!(term.selection_to_string().as_deref(), Some("row"));
            term.selection = None;
            renderer.render(&term, -0.5).unwrap();
            assert_ne!(renderer.row_content[0][0].1, [244, 248, 255]);
            for offset in [0, 1, 10, term.history_size(), 2, 0] {
                term.scroll_display(Scroll::Bottom);
                term.scroll_display(Scroll::Delta(offset as i32));
                for translation in [-0.99, -0.5, -0.01, 0.0] {
                    if offset == 0 && translation != 0.0 {
                        continue;
                    }
                    renderer.render(&term, translation).unwrap();
                }
            }
            // Exercise real native resizes and maximize/restore surfaces,
            // rather than only changing terminal dimensions in memory.
            for (width, height) in [(900, 600), (1280, 720), (950, 650)] {
                let _ = renderer
                    .window
                    .request_inner_size(winit::dpi::PhysicalSize::new(width, height));
                renderer.resize();
                term.resize(renderer.terminal_size());
                renderer.render(&term, 0.0).unwrap();
                let actual = renderer.window.inner_size();
                assert_eq!(
                    (renderer.config.width, renderer.config.height),
                    (actual.width, actual.height)
                );
            }
            for maximized in [true, false, true, false] {
                renderer.window.set_maximized(maximized);
                renderer.resize();
                term.resize(renderer.terminal_size());
                renderer.render(&term, 0.0).unwrap();
                let actual = renderer.window.inner_size();
                assert_eq!(
                    (renderer.config.width, renderer.config.height),
                    (actual.width, actual.height)
                );
            }
            event_loop.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let mut builder = EventLoop::builder();
    builder.with_any_thread(true);
    builder.build().unwrap().run_app(&mut SmokeTest).unwrap();
}

#[test]
fn text_runs_preserve_spaces_and_style_boundaries() {
    let mut line = Vec::new();
    for character in "echo  hello".chars() {
        push_span(
            &mut line,
            &character.to_string(),
            FOREGROUND,
            Flags::empty(),
        );
    }
    assert_eq!(line.len(), 1);
    assert_eq!(line[0].0, "echo  hello");
    push_span(&mut line, "!", [255, 0, 0], Flags::BOLD);
    assert_eq!(line.len(), 2);
    assert_eq!(line[1], ("!".to_owned(), [255, 0, 0], Flags::BOLD));
}
