use super::tabs::*;
use crate::{session::SessionId, workspace::Workspace};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[test]
fn api_dock_limits_preserve_terminal_space_and_scale_the_divider_hit_area() {
    use super::{
        dialog::{Dialog, Kind},
        tabs::Overlay,
    };
    let mut ui = TabsUi::default();
    assert_eq!(ui.api_dock_width(1200.0), 0.0);
    ui.overlay = Some(Overlay::Dialog(Dialog::new(
        Kind::Curl,
        "API".into(),
        String::new(),
    )));
    assert_eq!(ui.api_dock_width(400.0), 400.0);
    for width in [680.0, 1000.0, 1920.0] {
        for requested in [1.0, 420.0, 700.0, 10_000.0] {
            ui.api_width = requested;
            let panel = ui.api_dock_width(width);
            assert!(panel >= 420.0 && width - panel >= 200.0);
            for scale in [1.0, 1.5, 2.0] {
                let divider = (width - panel) * scale;
                assert!(ui.api_divider_at(divider as f64, 100.0 * scale as f64, width, scale));
                assert!(!ui.api_divider_at(divider as f64, 10.0, width, scale));
                assert!(ui.api_terminal_at(
                    (divider - 20.0 * scale) as f64,
                    100.0 * scale as f64,
                    width,
                    scale
                ));
                assert!(!ui.api_terminal_at(
                    (divider + 20.0 * scale) as f64,
                    100.0 * scale as f64,
                    width,
                    scale
                ));
            }
        }
    }
}

#[test]
fn new_tab_dropdown_offers_api_client_with_its_icon_and_keyboard_action() {
    use super::{
        chrome::Scene,
        icons::{ApiIcon, ShellIcon},
        menu::{Menu, MenuItem},
    };
    use crate::curl::CurlAction as C;
    let mut menu = Menu::profiles(
        vec![MenuItem::profile("CMD".into(), ShellIcon::Cmd, true, 0)],
        (16.0, 48.0),
    );
    let mut scene = Scene::default();
    let hits = menu.draw(&mut scene, 1000.0, 750.0, 1.5);
    assert!(scene.labels.iter().any(|label| label.text == "API Client"));
    assert!(
        scene
            .labels
            .iter()
            .any(|label| label.text == "Ctrl+Shift+U")
    );
    assert!(
        scene
            .icons
            .iter()
            .any(|icon| icon.id == ApiIcon::Api as u16)
    );
    assert!(
        hits.iter()
            .any(|(_, action)| *action == Action::Curl(C::Open))
    );
    menu.key(&Key::Named(NamedKey::ArrowDown));
    assert_eq!(
        menu.key(&Key::Named(NamedKey::Enter)),
        Some(Action::Curl(C::Open))
    );
}

#[test]
fn json_response_continuations_keep_value_indentation_and_string_colors() {
    use super::chrome::Scene;
    let mut dialog = crate::api_client::new_request();
    dialog.curl_ui.settled();
    let json = serde_json::to_string_pretty(&serde_json::json!([{"body":"alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega"}])).unwrap();
    dialog.curl_ui.response = Some(crate::curl::CurlResponse {
        info: None,
        summary: "200 OK".into(),
        headers: "Content-Type: application/json".into(),
        body: json.clone(),
        success: true,
    });
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 600.0, 750.0, 1.0);
    let layout = &dialog.curl_ui.response_layout;
    let row = layout
        .indents
        .iter()
        .position(|indent| *indent > 0)
        .unwrap();
    let source = &json[layout.rows[row].clone()];
    let expected = format!("{}{}", " ".repeat(layout.indents[row]), source);
    let label = scene
        .labels
        .iter()
        .find(|label| label.editor.is_none() && label.text == expected)
        .unwrap();
    assert!(label.monospace);
    assert!(
        label
            .syntax
            .iter()
            .any(|span| span.range.start == layout.indents[row])
    );
    assert_eq!(dialog.curl_ui.response.as_ref().unwrap().body, json);
}

#[test]
fn format_json_uses_the_parser_keeps_undo_and_leaves_invalid_or_oversized_input_unchanged() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut dialog = crate::api_client::new_request();
    dialog.curl_ui.settled();
    dialog.curl_ui.tab = 3;
    dialog.fields[7].value = "json".into();
    let original = r#"{"message":"hello","nested":{"ok":true,"items":[1,2,null]}}"#;
    dialog.fields[8].value = original.into();
    let (_, hits) = dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    assert!(
        hits.iter()
            .any(|(_, action)| *action == Action::Curl(C::FormatJson(8)))
    );
    assert_eq!(
        dialog.key(
            &Key::Character("F".into()),
            None,
            ModifiersState::CONTROL | ModifiersState::SHIFT
        ),
        Some(Action::Curl(C::FormatJson(8)))
    );
    dialog.format_json(8).unwrap();
    assert!(dialog.fields[8].value.contains("\n  \"message\""));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(original).unwrap(),
        serde_json::from_str::<serde_json::Value>(&dialog.fields[8].value).unwrap()
    );
    dialog.key(&Key::Character("z".into()), None, ModifiersState::CONTROL);
    assert_eq!(dialog.fields[8].value, original);
    dialog.fields[8].value = "{invalid".into();
    assert!(
        dialog
            .format_json(8)
            .unwrap_err()
            .to_string()
            .contains("line 1")
    );
    assert_eq!(dialog.fields[8].value, "{invalid");
    let large = format!("[{}]", vec!["0"; 20_000].join(","));
    dialog.fields[8].value = large.clone();
    assert!(dialog.format_json(8).is_err());
    assert_eq!(dialog.fields[8].value, large);
    dialog.fields[7].value = "raw".into();
    let (_, hits) = dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    assert!(
        !hits
            .iter()
            .any(|(_, action)| *action == Action::Curl(C::FormatJson(8)))
    );
}

#[test]
fn response_network_panel_is_bounded_scrollable_and_escape_keeps_the_api_sheet() {
    use super::{chrome::Scene, icons::ApiIcon};
    use crate::curl::{CurlAction as C, response::ResponseInfo};
    for (width, height, scale) in [
        (420.0, 350.0, 2.0),
        (1200.0, 750.0, 1.0),
        (1200.0, 750.0, 1.5),
    ] {
        let mut dialog = crate::api_client::new_request();
        dialog.curl_ui.settled();
        let metrics = serde_json::json!({"response_code":200,"http_version":"2","scheme":"https","time_total":0.283,"size_download":7946,"local_ip":"10.1.2.3","local_port":1234,"remote_ip":"1.2.3.4","remote_port":443});
        dialog.curl_ui.response = Some(crate::curl::CurlResponse {
            info: Some(ResponseInfo::capture(
                Some(&metrics),
                "HTTP/2 200",
                283.0,
                7946,
                None,
            )),
            summary: "200 OK".into(),
            headers: String::new(),
            body: String::new(),
            success: true,
        });
        let mut scene = Scene::default();
        let (_, hits) = dialog.draw(&mut scene, width, height, scale);
        assert!(scene.labels.iter().any(|label| label.text == "200 OK"));
        assert!(
            scene
                .labels
                .iter()
                .any(|label| label.text.contains("283 ms"))
        );
        assert!(
            scene
                .labels
                .iter()
                .any(|label| label.text.contains("7.76 KB"))
        );
        assert!(
            scene
                .icons
                .iter()
                .any(|icon| icon.id == ApiIcon::Internet as u16)
        );
        assert!(
            hits.iter()
                .any(|(_, action)| *action == Action::Curl(C::NetworkInfo))
        );
        dialog.curl_ui.network_open = true;
        let (sheet, hits) = dialog.draw(&mut Scene::default(), width, height, scale);
        let menu = hits
            .iter()
            .find(|(bounds, action)| {
                *action == Action::Curl(C::NetworkInfo) && bounds.height > 40.0 * scale
            })
            .unwrap()
            .0;
        assert!(menu.x >= sheet.x && menu.x + menu.width <= sheet.x + sheet.width);
        assert!(menu.y >= sheet.y && menu.y + menu.height <= sheet.y + sheet.height);
        assert!(dialog.curl_ui.editor_bounds.is_empty());
        assert!(dialog.curl_ui.network_max > 0.0);
        dialog.wheel(-3.0);
        assert!(dialog.curl_ui.network_scroll > 0.0);
        let mut ui = TabsUi::default();
        ui.overlay = Some(Overlay::Dialog(dialog));
        assert_eq!(
            ui.key(&Key::Named(NamedKey::Escape), None, ModifiersState::empty()),
            Some(Action::Curl(C::DismissNetworkInfo))
        );
    }
}

#[test]
fn header_rows_offer_keyboard_suggestions_sync_json_and_keep_cell_undo() {
    use super::chrome::Scene;
    use crate::curl::{CurlAction as C, table::cell};
    let mut dialog = crate::api_client::new_request();
    dialog.curl_ui.settled();
    dialog.curl_ui.tab = 2;
    dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    let key = cell(1, 0, 0);
    dialog.focus_field(key);
    dialog.paste("Content-T");
    dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    let choose = dialog
        .key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty())
        .unwrap();
    assert_eq!(
        choose,
        Action::Curl(C::HeaderSuggestion(key, "Content-Type".into()))
    );
    let Action::Curl(choose) = choose else {
        unreachable!()
    };
    dialog.pair_table_action(choose);
    let mut scene = Scene::default();
    let (_, hits) = dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    assert!(hits.iter().any(|(_, action)| *action
        == Action::Curl(C::HeaderSuggestion(key + 1, "application/json".into()))));
    assert!(scene.labels.iter().any(|label| label.text == "Notes"));
    dialog.pair_table_action(C::HeaderSuggestion(key + 1, "application/json".into()));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&dialog.fields[6].value).unwrap(),
        serde_json::json!({"Content-Type":"application/json"})
    );
    dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    dialog.key(&Key::Character("z".into()), None, ModifiersState::CONTROL);
    assert_eq!(dialog.curl_ui.tables[1].rows[0].value, "");
    dialog.key(&Key::Character("y".into()), None, ModifiersState::CONTROL);
    assert_eq!(dialog.curl_ui.tables[1].rows[0].value, "application/json");
    dialog.pair_table_action(C::TableToggle(1, 0));
    assert_eq!(dialog.fields[6].value, "{}");
    assert!(!dialog.curl_ui.tables[1].rows[0].enabled);
    dialog.pair_table_action(C::TableToggle(1, 0));
    assert!(dialog.fields[6].value.contains("application/json"));
    dialog.pair_table_action(C::TableDelete(1, 0));
    assert!(dialog.curl_ui.tables[1].rows.is_empty());
    assert_eq!(dialog.fields[6].value, "{}");
}

#[test]
fn pair_tables_remain_virtualized_and_bulk_edit_preserves_invalid_json() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut dialog = crate::api_client::new_request();
    dialog.curl_ui.settled();
    let rows: serde_json::Map<String, serde_json::Value> = (0..200)
        .map(|row| (format!("key_{row}"), serde_json::json!(row)))
        .collect();
    dialog.fields[12].value = serde_json::to_string(&rows).unwrap();
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1200.0, 750.0, 2.0);
    assert_eq!(dialog.curl_ui.tables[0].rows.len(), 200);
    assert!(
        scene.labels.len() < 100,
        "Only visible cells should be drawn"
    );
    dialog.pair_table_action(C::TableBulk(0));
    dialog.fields[12].value = "{unfinished".into();
    dialog.pair_table_action(C::TableBulk(0));
    assert!(dialog.curl_ui.tables[0].bulk);
    assert_eq!(dialog.fields[12].value, "{unfinished");
    assert_eq!(dialog.curl_ui.tables[0].rows.len(), 200);
    dialog.fields[12].value = r#"{"page":2}"#.into();
    dialog.pair_table_action(C::TableBulk(0));
    assert!(!dialog.curl_ui.tables[0].bulk);
    assert_eq!(dialog.curl_ui.tables[0].rows[0].key, "page");
    assert_eq!(dialog.curl_ui.tables[0].rows[0].value, "2");
}

#[test]
fn url_variables_are_colored_editable_shared_and_undoable_in_json() {
    use super::{chrome::Scene, editor::EditorHit};
    use crate::{api_client::VARIABLES, curl::CurlAction as C};
    let mut client = crate::api_client::ApiClient::default();
    let mut dialog = client.take_active();
    dialog.curl_ui.settled();
    dialog.fields[1].value = "[host]/posts/[id]".into();
    let original = r#"{"id":7,"keep":true}"#;
    dialog.fields[VARIABLES].value = original.into();
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1000.0, 750.0, 1.5);
    let url = scene
        .labels
        .iter()
        .find(|l| l.editor.as_ref().is_some_and(|e| e.field == 1))
        .unwrap();
    assert_eq!(url.syntax.len(), 2);
    assert_eq!(&url.text[url.syntax[0].range.clone()], "[host]");
    dialog.curl_point(EditorHit { field: 1, at: 3 }, false, true);
    assert_eq!(dialog.curl_ui.url_variable.as_deref(), Some("host"));
    assert!(dialog.curl_ui.drag_field.is_none());
    let (_, hits) = dialog.draw(&mut Scene::default(), 1000.0, 750.0, 1.5);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Curl(C::SaveUrlVariable))
    );
    dialog.paste("https://example.test");
    assert_eq!(
        dialog.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::Curl(C::SaveUrlVariable))
    );
    dialog.save_url_variable().unwrap();
    let values: serde_json::Value = serde_json::from_str(&dialog.fields[VARIABLES].value).unwrap();
    assert_eq!(
        values,
        serde_json::json!({"host":"https://example.test", "id":7, "keep":true})
    );
    let resolved = crate::curl::variables::resolve_fields(
        &dialog
            .fields
            .iter()
            .map(|f| f.value.clone())
            .collect::<Vec<_>>(),
        &dialog.fields[VARIABLES].value,
    )
    .unwrap();
    assert_eq!(resolved[1], "https://example.test/posts/7");
    // The JSON editor's own undo restores the entire previous map.
    dialog.curl_ui.editors[VARIABLES].key(
        &mut dialog.fields[VARIABLES].value,
        &Key::Character("z".into()),
        None,
        ModifiersState::CONTROL,
        true,
    );
    assert_eq!(dialog.fields[VARIABLES].value, original);
    dialog.open_url_variable(2);
    dialog.fields[VARIABLES + 1].value = "https://example.test".into();
    dialog.save_url_variable().unwrap();
    let second = client.switch(dialog, C::NewRequest);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&second.fields[VARIABLES].value).unwrap(),
        values
    );
}

#[test]
fn url_variable_dropdown_preserves_invalid_json_and_stays_inside_the_sheet() {
    use super::chrome::Scene;
    use crate::{api_client::VARIABLES, curl::CurlAction as C};
    for (width, height, scale) in [(420.0, 350.0, 2.0), (1200.0, 750.0, 1.0)] {
        let mut dialog = crate::api_client::new_request();
        dialog.curl_ui.settled();
        dialog.fields[1].value = "[host]/posts".into();
        dialog.fields[VARIABLES].value = "{unfinished".into();
        dialog.draw(&mut Scene::default(), width, height, scale);
        dialog.open_url_variable(2);
        let (bounds, hits) = dialog.draw(&mut Scene::default(), width, height, scale);
        for action in [C::SaveUrlVariable, C::DismissChoices] {
            let (button, _) = hits
                .iter()
                .rev()
                .find(|(_, a)| *a == Action::Curl(action.clone()))
                .unwrap();
            assert!(button.x >= bounds.x && button.x + button.width <= bounds.x + bounds.width);
            assert!(button.y >= bounds.y && button.y + button.height <= bounds.y + bounds.height);
        }
        dialog.fields[VARIABLES + 1].value = "https://example.test".into();
        assert!(dialog.save_url_variable().is_err());
        assert_eq!(dialog.fields[VARIABLES].value, "{unfinished");
        assert!(dialog.curl_ui.url_variable.is_some());
        dialog.dismiss_url_variable();
        assert!(dialog.curl_ui.url_variable.is_none());
        assert_eq!(dialog.fields[VARIABLES].value, "{unfinished");
    }
    assert!(
        crate::curl::variables::url_tokens("http://[::1]/[[literal]]/[bad name]/[true]").is_empty()
    );
}

#[test]
fn api_tabs_use_colored_method_badges_and_terminal_close_controls() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut client = crate::api_client::ApiClient::default();
    let mut first = client.take_active();
    first.fields[0].value = "POST".into();
    first.fields[1].value = "[base_url]/posts/a-long-request-path".into();
    let mut second = client.switch(first, C::NewRequest);
    second.fields[1].value = "https://example.test/users".into();
    let mut first = client.switch(second, C::SelectRequest(0));
    first.curl_ui.settled();
    for scale in [1.0, 1.5, 2.0] {
        let mut scene = Scene::default();
        let (_, hits) = first.draw(&mut scene, 1200.0, 750.0, scale);
        let method = scene
            .labels
            .iter()
            .find(|l| l.text == "POST" && l.size == Some(10.5 * scale))
            .unwrap();
        let title = scene
            .labels
            .iter()
            .find(|l| l.text.starts_with("[base_url]") && l.size == Some(14.0 * scale))
            .unwrap();
        assert_ne!(method.color, title.color);
        assert!(title.bounds.x > method.bounds.x);
        assert!(title.text.ends_with('…'));
        let close = hits
            .iter()
            .find(|(_, a)| *a == Action::Curl(C::CloseRequest(0)))
            .unwrap()
            .0;
        assert!(close.width >= 24.0 * scale && close.height >= 24.0 * scale);
        first.hover = Some(Action::Curl(C::CloseRequest(0)));
        let mut scene = Scene::default();
        let (_, hovered_hits) = first.draw(&mut scene, 1200.0, 750.0, scale);
        let center = (
            f64::from(close.x + close.width * 0.5),
            f64::from(close.y + close.height * 0.5),
        );
        assert_eq!(
            hovered_hits
                .iter()
                .rev()
                .find(|(r, _)| r.contains(center.0, center.1))
                .map(|(_, a)| a),
            Some(&Action::Curl(C::CloseRequest(0)))
        );
        first.hover = None;
    }
}

#[test]
fn api_tab_dropdown_reaches_hidden_requests_and_escape_dismisses_only_the_menu() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut client = crate::api_client::ApiClient::default();
    let mut dialog = client.take_active();
    for _ in 1..16 {
        dialog = client.switch(dialog, C::NewRequest);
    }
    dialog.curl_ui.settled();
    dialog.curl_ui.request_menu = true;
    dialog.curl_ui.request_menu_focus = 15;
    let mut scene = Scene::default();
    let (_, hits) = dialog.draw(&mut scene, 400.0, 300.0, 1.0);
    assert!(hits.iter().any(|(_, a)| *a == Action::Curl(C::RequestMenu)));
    dialog.key(&Key::Named(NamedKey::Home), None, ModifiersState::empty());
    let (_, hits) = dialog.draw(&mut Scene::default(), 400.0, 300.0, 1.0);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Curl(C::SelectRequest(0)))
    );
    dialog.key(&Key::Named(NamedKey::End), None, ModifiersState::empty());
    assert_eq!(
        dialog.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::Curl(C::SelectRequest(15)))
    );
    dialog.wheel(1.0);
    assert_eq!(dialog.curl_ui.request_menu_focus, 13);
    let mut ui = TabsUi::default();
    ui.overlay = Some(Overlay::Dialog(*dialog));
    assert_eq!(
        ui.key(&Key::Named(NamedKey::Escape), None, ModifiersState::empty()),
        Some(Action::Curl(C::DismissChoices))
    );
}

#[test]
fn adding_request_tabs_keeps_keyboard_input_in_the_original_field() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut client = crate::api_client::ApiClient::default();
    let mut first = client.take_active();
    first.curl_ui.settled();
    first.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    first.focus_field(1);
    let second = client.switch(first, C::NewRequest);
    let mut first = client.switch(second, C::SelectRequest(0));
    first.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    first.key(
        &Key::Character("x".into()),
        Some("x"),
        ModifiersState::empty(),
    );
    assert_eq!(first.fields[1].value, "x");
}

#[test]
fn api_request_tabs_and_variables_remain_reachable_at_small_sizes_and_high_dpi() {
    use super::chrome::Scene;
    use crate::curl::CurlAction as C;
    let mut client = crate::api_client::ApiClient::default();
    let mut dialog = client.take_active();
    for _ in 0..9 {
        dialog = client.switch(dialog, C::NewRequest);
    }
    dialog.curl_ui.settled();
    for (width, height, scale) in [
        (400.0, 300.0, 1.0),
        (800.0, 600.0, 1.0),
        (1200.0, 750.0, 1.5),
        (1000.0, 700.0, 2.0),
    ] {
        let mut scene = Scene::default();
        let (_, hits) = dialog.draw(&mut scene, width, height, scale);
        for action in [C::NewRequest, C::SelectRequest(9), C::Tab(5)] {
            let (bounds, _) = hits
                .iter()
                .find(|(_, a)| *a == Action::Curl(action.clone()))
                .unwrap();
            assert!(bounds.width > 0.0 && bounds.height > 0.0);
            assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= width * scale + 0.1);
        }
        assert_eq!(
            dialog.key(&Key::Character("t".into()), None, ModifiersState::CONTROL),
            Some(Action::Curl(C::NewRequest))
        );
        assert_eq!(
            dialog.key(&Key::Character("w".into()), None, ModifiersState::CONTROL),
            Some(Action::Curl(C::CloseRequest(9)))
        );
    }
    dialog.curl_ui.tab = 5;
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    assert!(scene.labels.iter().any(|l| {
        l.editor
            .as_ref()
            .is_some_and(|e| e.field == crate::api_client::VARIABLES)
    }));
}

#[test]
fn html_preview_tab_requires_html_and_fits_the_response_toolbar() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(label, value)| Field {
            label: label.to_string(),
            value: value.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    for (headers, enabled) in [
        ("Content-Type: application/json", false),
        ("Content-Type: text/html", true),
    ] {
        dialog.curl_ui.response = Some(crate::curl::CurlResponse {
            info: None,
            summary: "200 OK".into(),
            headers: headers.into(),
            body: "<h1>Preview</h1>".into(),
            success: true,
        });
        for (width, scale) in [(400.0, 1.0), (800.0, 1.0), (1200.0, 1.5)] {
            let mut scene = Scene::default();
            let (_, hits) = dialog.draw(&mut scene, width, 750.0, scale);
            let preview = hits
                .iter()
                .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::ResponsePreview));
            assert_eq!(preview.is_some(), enabled);
            if let Some((preview, _)) = preview {
                let (copy, _) = hits
                    .iter()
                    .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::CopyResponse))
                    .unwrap();
                assert!(preview.x + preview.width <= copy.x);
            }
        }
    }
    dialog.curl_ui.response_preview = true;
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    assert!(!scene.labels.iter().any(|l| l.text == "<h1>Preview</h1>"));
    assert!(dialog.curl_ui.response_viewport.is_some());
}

#[test]
fn curl_colors_json_fields_and_responses_but_keeps_raw_text_plain() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(l, v)| Field {
            label: l.to_string(),
            value: v.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    for table in &mut dialog.curl_ui.tables {
        table.bulk = true;
    }
    let json = r#"{"name":"sample","items":[1,true,null]}"#;
    for (tab, field, mode, colored) in [
        (0, 12, "none", true),
        (2, 6, "none", true),
        (3, 8, "json", true),
        (3, 8, "raw", false),
    ] {
        dialog.curl_ui.tab = tab;
        dialog.fields[7].value = mode.into();
        dialog.fields[field].value = json.into();
        let mut scene = Scene::default();
        dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
        let labels: Vec<_> = scene
            .labels
            .iter()
            .filter(|label| label.editor.as_ref().is_some_and(|e| e.field == field))
            .collect();
        assert!(!labels.is_empty());
        assert_eq!(labels.iter().any(|label| !label.syntax.is_empty()), colored);
    }
    dialog.curl_ui.response = Some(crate::curl::CurlResponse {
        info: None,
        summary: "200 OK".into(),
        headers: "Content-Type: application/json".into(),
        body: json.into(),
        success: true,
    });
    for headers in [false, true] {
        dialog.curl_ui.response_headers = headers;
        let mut scene = Scene::default();
        dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
        let response = scene
            .labels
            .iter()
            .find(|label| {
                label.editor.is_none()
                    && label.text
                        == if headers {
                            "Content-Type: application/json"
                        } else {
                            json
                        }
            })
            .unwrap();
        assert_eq!(!response.syntax.is_empty(), !headers);
    }
}

#[test]
fn curl_url_is_vertically_centered_and_tabs_use_distinct_icons() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
        icons::{ActionIcon, ApiIcon},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(l, v)| Field {
            label: l.to_string(),
            value: v.to_string(),
        })
        .collect();
    dialog.fields[1].value = "https://example.test".into();
    dialog.curl_ui.settled();
    for scale in [1.0, 1.5, 2.0] {
        let mut scene = Scene::default();
        let (_, hits) = dialog.draw(&mut scene, 1200.0, 750.0, scale);
        let url = hits
            .iter()
            .find(|(_, a)| *a == Action::Dialog(super::dialog::DialogAction::Edit(1)))
            .unwrap()
            .0;
        let text = scene
            .labels
            .iter()
            .find(|l| l.editor.as_ref().is_some_and(|e| e.field == 1))
            .unwrap();
        assert!((text.bounds.y + text.bounds.height * 0.5 - url.y - url.height * 0.5).abs() < 0.01);
        assert!(text.bounds.x > url.x, "URL text keeps its left inset");
        let tab_icons: Vec<_> = scene
            .icons
            .iter()
            .filter(|icon| (icon.bounds.y - 156.0 * scale).abs() < 0.1)
            .map(|i| i.id)
            .collect();
        assert_eq!(
            tab_icons[..5],
            vec![
                ActionIcon::Sliders as u16,
                ApiIcon::Key as u16,
                ApiIcon::List as u16,
                ApiIcon::Braces as u16,
                ActionIcon::Gear as u16
            ]
        );
    }
}

#[test]
fn curl_dropdown_options_are_padded_capitalized_and_hide_underlying_icons() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(l, v)| Field {
            label: l.to_string(),
            value: v.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    dialog.curl_ui.tab = 1;
    dialog.curl_ui.choice = Some(2);
    let mut scene = Scene::default();
    let (_, hits) = dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    for (i, expected) in ["None", "Bearer Token", "Basic Auth"].iter().enumerate() {
        let row = hits
            .iter()
            .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Choose(2, i)))
            .unwrap()
            .0;
        let label = scene
            .labels
            .iter()
            .find(|l| l.text == *expected && l.bounds.y >= row.y && l.bounds.y < row.y + row.height)
            .unwrap();
        assert!(label.bounds.x - row.x >= 10.0);
        assert!(
            (label.bounds.y + label.bounds.height * 0.5 - row.y - row.height * 0.5).abs() < 0.01
        );
    }
    dialog.curl_ui.choice = Some(0);
    let mut scene = Scene::default();
    let (_, hits) = dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    let first = hits
        .iter()
        .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Choose(0, 0)))
        .unwrap()
        .0;
    let last = hits
        .iter()
        .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Choose(0, 6)))
        .unwrap()
        .0;
    let menu = super::chrome::Rect {
        x: first.x,
        y: first.y,
        width: first.width,
        height: last.y + last.height - first.y,
    };
    assert!(scene.icons.iter().all(|icon| {
        icon.bounds
            .intersection(icon.clip.unwrap_or(icon.bounds))
            .is_none_or(|paint| paint.intersection(menu).is_none())
    }));
}

#[test]
fn curl_response_divider_resizes_with_limits_at_every_dpi() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    for scale in [1.0, 1.5, 2.0] {
        let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
        dialog.fields = crate::curl::FIELDS
            .iter()
            .map(|(l, v)| Field {
                label: l.to_string(),
                value: v.to_string(),
            })
            .collect();
        dialog.curl_ui.settled();
        dialog.draw(&mut Scene::default(), 1200.0, 750.0, scale);
        let original = dialog.curl_ui.response_viewport.unwrap().height;
        let handle = dialog.curl_ui.split_handle.unwrap();
        let x = f64::from(handle.x + handle.width * 0.5);
        let y = f64::from(handle.y + handle.height * 0.5);
        assert!(dialog.curl_ui.begin_resize(x, y, scale));
        assert!(dialog.curl_ui.resize_to(-1000.0, scale));
        dialog.draw(&mut Scene::default(), 1200.0, 750.0, scale);
        assert_eq!(dialog.curl_ui.split_top, 262.0);
        assert!(dialog.curl_ui.response_viewport.unwrap().height > original);
        assert!(dialog.curl_ui.resize_to(10000.0, scale));
        dialog.draw(&mut Scene::default(), 1200.0, 750.0, scale);
        assert_eq!(dialog.curl_ui.split_top, 558.0);
        assert!(dialog.curl_ui.response_viewport.unwrap().height >= 68.0 * scale);
        dialog.curl_ui.split_drag = None;
        dialog.curl_ui.choice = Some(0);
        assert!(!dialog.curl_ui.begin_resize(x, y, scale));
        dialog.curl_ui.choice = None;
        dialog.draw(&mut Scene::default(), 500.0, 350.0, scale);
        let handle = dialog.curl_ui.split_handle.unwrap();
        assert!(!dialog.curl_ui.begin_resize(
            f64::from(handle.x + 10.0 * scale),
            f64::from(handle.y + 5.0 * scale),
            scale
        ));
    }
}

#[test]
fn curl_sheet_is_right_aligned_and_keeps_auth_and_multiline_json_in_their_tabs() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API request".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(label, value)| Field {
            label: label.to_string(),
            value: value.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    dialog.fields[2].value = "bearer".into();
    dialog.fields[3].value = "secret-token".into();
    dialog.curl_ui.tab = 1;
    let mut scene = Scene::default();
    let (bounds, hits) = dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    assert_eq!(bounds.x, 240.0);
    assert_eq!(bounds.y, 40.0);
    assert_eq!(bounds.x + bounds.width, 1200.0);
    assert_eq!(bounds.height, 710.0);
    assert!(!scene.labels.iter().any(|l| l.text.contains("secret-token")));
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Run))
    );
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Dialog(super::dialog::DialogAction::Edit(3)))
    );
    assert!(
        !hits
            .iter()
            .any(|(_, a)| *a == Action::Dialog(super::dialog::DialogAction::Edit(6)))
    );
    dialog.fields[7].value = "json".into();
    dialog.curl_ui.tab = 3;
    dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    dialog.focus_field(8);
    dialog.paste("{\n  \"ok\": true\n}");
    assert_eq!(dialog.fields[8].value, "{\n  \"ok\": true\n}");
    dialog.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty());
    assert!(dialog.fields[8].value.ends_with("}\n"));
    for scale in [1.0, 1.5, 2.0] {
        let (bounds, hits) = dialog.draw(&mut Scene::default(), 500.0, 350.0, scale);
        assert_eq!(bounds.x, 0.0);
        assert_eq!(bounds.width, 500.0 * scale);
        assert!(hits.iter().all(|(r, _)| r.x >= 0.0
            && r.x + r.width <= 500.0 * scale + 0.1
            && r.y + r.height <= 350.0 * scale + 0.1));
    }
}

#[test]
fn curl_suggestion_is_optional_and_stays_dismissed_while_typing_the_command() {
    let mut ui = TabsUi::default();
    ui.curl_command_line("PS C:\\work> curl".into());
    assert!(ui.curl_suggestion);
    assert!(ui.is_animating());
    let started = ui.curl_hint_started;
    ui.curl_command_line("PS C:\\work> curl https://example.test".into());
    assert_eq!(
        ui.curl_hint_started, started,
        "Typing should not restart the hint animation"
    );
    ui.curl_hint_started = Some(std::time::Instant::now() - std::time::Duration::from_millis(300));
    let scene = ui.scene(1000, 650, 1.0, &[]);
    assert!(!ui.is_animating());
    assert!(scene.labels.iter().any(|l| l.text.contains("API Client")));
    assert!(!scene.labels.iter().any(|l| l.text.contains("Keep typing")));
    assert!(
        scene
            .icons
            .iter()
            .any(|icon| icon.id == super::icons::ApiIcon::Api as u16)
    );
    assert_eq!(
        ui.hit(30.0, 600.0),
        Some(Action::Curl(crate::curl::CurlAction::Open))
    );
    ui.dismiss_curl_suggestion();
    ui.curl_command_line("PS C:\\work> curl https://example.test".into());
    assert!(!ui.curl_suggestion);
    ui.curl_command_line("PS C:\\work> ".into());
    assert!(!ui.curl_suggestion);
    ui.curl_command_line("PS C:\\work> curl".into());
    assert!(ui.curl_suggestion);
}

#[test]
fn large_request_and_response_draw_only_visible_rows_and_reuse_layouts() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(l, v)| Field {
            label: l.to_string(),
            value: v.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    dialog.curl_ui.tab = 3;
    dialog.fields[7].value = "json".into();
    dialog.fields[8].value = "{\"data\":\"".to_string() + &"x".repeat(60_000) + "\"}";
    dialog.curl_ui.response = Some(crate::curl::CurlResponse {
        info: None,
        summary: "200 OK".into(),
        headers: "Content-Type: text/plain".into(),
        body: "response line\n".repeat(150_000),
        success: true,
    });
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1200.0, 750.0, 1.0);
    assert!(
        scene.labels.len() < 80,
        "offscreen text must not become draw commands"
    );
    let request_builds = dialog.curl_ui.editors[8].layout.builds;
    let response_builds = dialog.curl_ui.response_layout.builds;
    let start = std::time::Instant::now();
    dialog.focus_field(8);
    for _ in 0..100 {
        dialog.key(
            &Key::Named(NamedKey::ArrowLeft),
            None,
            ModifiersState::empty(),
        );
        dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    }
    assert_eq!(dialog.curl_ui.editors[8].layout.builds, request_builds);
    assert_eq!(dialog.curl_ui.response_layout.builds, response_builds);
    for _ in 0..20 {
        dialog.key(
            &Key::Character("a".into()),
            Some("a"),
            ModifiersState::empty(),
        );
        dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    }
    assert_eq!(
        dialog.curl_ui.response_layout.builds, response_builds,
        "typing must not re-wrap an unrelated response"
    );
    eprintln!(
        "100 cursor moves + 20 edits with a 60 KB request and 2 MB response: {:?}",
        start.elapsed()
    );
    dialog.curl_ui.tab = 1;
    let (_, hits) = dialog.draw(&mut Scene::default(), 1200.0, 750.0, 1.0);
    let selector = hits
        .iter()
        .find(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Cycle(2)))
        .unwrap();
    assert!(selector.0.width <= 210.0, "selectors must stay compact");
}

#[test]
fn curl_sheet_dropdowns_response_scroll_and_close_preserve_interaction_boundaries() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let mut dialog = Dialog::new(Kind::Curl, "API".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(label, value)| Field {
            label: label.to_string(),
            value: value.to_string(),
        })
        .collect();
    dialog.curl_ui.settled();
    dialog.curl_ui.choice = Some(0);
    let (_, hits) = dialog.draw(&mut Scene::default(), 1000.0, 650.0, 1.0);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Curl(crate::curl::CurlAction::Choose(0, 1)))
    );
    dialog.key(
        &Key::Named(NamedKey::ArrowDown),
        None,
        ModifiersState::empty(),
    );
    assert_eq!(
        dialog.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::Curl(crate::curl::CurlAction::Choose(0, 1)))
    );
    let mut ui = TabsUi::default();
    ui.overlay = Some(Overlay::Dialog(dialog));
    assert_eq!(
        ui.key(&Key::Named(NamedKey::Escape), None, ModifiersState::empty()),
        Some(Action::Curl(crate::curl::CurlAction::DismissChoices))
    );
    let Some(Overlay::Dialog(dialog)) = &mut ui.overlay else {
        panic!()
    };
    dialog.curl_ui.choice = None;
    dialog.curl_ui.response = Some(crate::curl::CurlResponse {
        info: None,
        summary: "200 OK".into(),
        headers: "Content-Type: text/plain".into(),
        body: (0..200).map(|i| format!("response line {i}\n")).collect(),
        success: true,
    });
    dialog.draw(&mut Scene::default(), 1000.0, 650.0, 1.0);
    dialog.curl_ui.over_response = true;
    dialog.wheel(-3.0);
    assert!(dialog.curl_ui.response_target > dialog.curl_ui.response_scroll);
    dialog.curl_ui.scroll_at -= std::time::Duration::from_millis(50);
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert!(
        dialog.curl_ui.response_scroll > 0.0
            && dialog.curl_ui.response_scroll < dialog.curl_ui.response_target
    );
    assert!(!scene.labels.iter().any(|l| l.text == "response line 0"));
    let cancel = Arc::new(AtomicBool::new(false));
    dialog.curl_ui.cancel = Some(cancel.clone());
    ui.overlay = None;
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn editable_fields_show_a_caret_only_for_keyboard_focus_and_offer_a_text_pointer() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, Field, Kind},
    };
    let mut dialog = Dialog::new(Kind::Children, "Directories".into(), String::new());
    dialog.fields = vec![
        Field {
            label: "Search".into(),
            value: String::new(),
        },
        Field {
            label: "Workspace".into(),
            value: "Workspace".into(),
        },
    ];
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert_eq!(scene.labels.iter().filter(|label| label.caret).count(), 1);
    assert!(
        scene
            .labels
            .iter()
            .any(|label| label.caret && label.text.is_empty())
    );
    dialog.focus_field(1);
    dialog.hover = Some(Action::Dialog(super::dialog::DialogAction::Edit(0)));
    let mut scene = Scene::default();
    dialog.draw(&mut scene, 1000.0, 650.0, 1.0);
    let focused: Vec<_> = scene.labels.iter().filter(|label| label.caret).collect();
    assert_eq!(focused.len(), 1);
    assert_eq!(focused[0].text, "Workspace");

    let workspace = Workspace::new(SessionId::new());
    let mut ui = TabsUi::default();
    let value = "Unicode text: 日本語 ".repeat(40);
    ui.overlay = Some(Overlay::Edit {
        kind: EditKind::Rename(workspace.active),
        value: value.clone(),
        selected: false,
    });
    let scene = ui.scene(1000, 650, 1.0, &[]);
    let field = scene.labels.iter().find(|label| label.caret).unwrap();
    assert_eq!(field.text, value);
    assert!(ui.text_input_at(
        f64::from(field.bounds.x + 2.0),
        f64::from(field.bounds.y + 2.0)
    ));
    assert!(!ui.text_input_at(1.0, 1.0));
}

#[test]
fn close_confirmation_keeps_long_session_details_compact_and_preserves_its_title() {
    use super::{
        chrome::Scene,
        menu::{DetailTone, Menu},
    };
    for (width, height) in [(400.0, 300.0), (1000.0, 650.0)] {
        for scale in [1.0, 1.25, 2.0] {
            let mut menu = Menu::confirmation(1, true, false, (12.0, 48.0));
            menu.set_details(vec![
                (
                    r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe".into(),
                    DetailTone::Text,
                ),
                ("PowerShell · Running".into(), DetailTone::Success),
                (
                    r"C:\Users\Developer\Desktop\a very long project directory\terminal".into(),
                    DetailTone::Muted,
                ),
            ]);
            let mut scene = Scene::default();
            let hits = menu.draw(&mut scene, width, height, scale);
            let bounds = menu.bounds().unwrap();
            assert!(bounds.y + bounds.height <= height * scale);
            assert!(
                scene
                    .labels
                    .iter()
                    .any(|label| label.text.starts_with("Close window?"))
            );
            assert!(
                scene
                    .labels
                    .iter()
                    .all(|label| label.size.unwrap_or(14.0 * scale) <= 18.0 * scale)
            );
            let status = scene
                .labels
                .iter()
                .find(|label| label.text == "PowerShell · Running")
                .unwrap();
            assert_eq!(status.color, scene.colors.success);
            assert_eq!(status.size, Some(13.0 * scale));
            assert!(
                hits.iter()
                    .all(|(rect, _)| rect.y + rect.height <= bounds.y + bounds.height)
            );
        }
    }
}

#[test]
fn directory_dialog_filters_disables_empty_confirmation_and_stays_in_bounds() {
    use super::{
        chrome::Scene,
        dialog::{Dialog, DialogAction, Entry, Field, Kind},
    };
    let mut dialog = Dialog::new(
        Kind::Children,
        "Child directories".into(),
        "C:\\Projects".into(),
    );
    dialog.fields = vec![
        Field {
            label: "Search".into(),
            value: String::new(),
        },
        Field {
            label: "Workspace name".into(),
            value: "Projects".into(),
        },
    ];
    dialog.profiles = vec!["CMD".into()];
    dialog.entries = (0..100)
        .map(|i| Entry {
            title: format!("Project {i}"),
            detail: format!("C:\\Projects\\{i}"),
            selected: false,
            project: i % 2 == 0,
            project_icon: None,
            session: None,
        })
        .collect();
    for (width, height) in [(400.0, 300.0), (1000.0, 650.0)] {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut scene = Scene::default();
            let (bounds, hits) = dialog.draw(&mut scene, width, height, scale);
            assert!(bounds.x >= 0.0 && bounds.y >= 0.0);
            assert!(
                bounds.x + bounds.width <= width * scale
                    && bounds.y + bounds.height <= height * scale
            );
            assert!(
                !hits
                    .iter()
                    .any(|(_, a)| *a == Action::Dialog(DialogAction::Open))
            );
            for (r, _) in hits {
                assert!(
                    r.x >= bounds.x
                        && r.y >= bounds.y
                        && r.x + r.width <= bounds.x + bounds.width + 0.1
                        && r.y + r.height <= bounds.y + bounds.height + 0.1
                );
            }
            dialog.wheel(-100.0);
            let (_, hits) = dialog.draw(&mut Scene::default(), width, height, scale);
            assert!(
                hits.iter()
                    .all(|(r, _)| r.y + r.height <= (height - 8.0) * scale + 0.1)
            );
        }
    }
    dialog.projects_only = true;
    assert_eq!(dialog.filtered().len(), 50);
    dialog.fields[0].value = "Project 9".into();
    assert_eq!(dialog.filtered().len(), 5);
    dialog.entries[90].selected = true;
    let (_, hits) = dialog.draw(&mut Scene::default(), 1000.0, 650.0, 1.0);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Dialog(DialogAction::Open))
    );
}

#[test]
fn broadcast_dialog_requires_preview_and_wraps_full_unicode_command() {
    use super::{
        chrome::Scene,
        dialog::{self, Dialog, DialogAction, Entry, Field, Kind},
    };
    let command = "echo नमस्ते ".repeat(25);
    assert_eq!(dialog::wrap_text(&command, 30).concat(), command);
    assert_eq!(
        dialog::wrap_text("Use immediate children.", 18),
        ["Use immediate ", "children."]
    );
    let mut dialog = Dialog::new(Kind::Broadcast, "Broadcast".into(), "Review targets".into());
    dialog.fields.push(Field {
        label: "Command".into(),
        value: command,
    });
    dialog.entries.push(Entry {
        title: "API".into(),
        detail: "C:\\api".into(),
        selected: true,
        project: false,
        project_icon: None,
        session: Some(SessionId::new()),
    });
    let (_, hits) = dialog.draw(&mut Scene::default(), 1000.0, 650.0, 1.0);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Dialog(DialogAction::Preview))
    );
    assert!(
        !hits
            .iter()
            .any(|(_, a)| *a == Action::Dialog(DialogAction::Execute))
    );
    dialog.preview = true;
    let (_, hits) = dialog.draw(&mut Scene::default(), 400.0, 300.0, 1.5);
    assert!(
        hits.iter()
            .any(|(_, a)| *a == Action::Dialog(DialogAction::Execute))
    );
    assert!(!hits.iter().any(|(_, a)| matches!(
        a,
        Action::Dialog(DialogAction::Edit(_) | DialogAction::Toggle(_))
    )));
}

#[test]
fn scrolling_settings_keeps_partial_rows_and_clips_their_controls() {
    use super::{
        chrome::Scene,
        settings::{Field, Section},
        settings_page::{SettingRow, SettingsPage},
    };
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut page = SettingsPage::default();
        page.section(Section::Appearance);
        page.rows = (0..5)
            .map(|index| SettingRow {
                section: Section::Appearance,
                title: format!("Title {index}"),
                description: format!("Description {index}"),
                value: "Dark".into(),
                checked: None,
                action: Action::EditSetting(if index == 0 {
                    Field::Theme
                } else {
                    Field::CursorStyle
                }),
            })
            .collect();
        page.draw(&mut Scene::default(), 1000.0, 650.0, scale);
        page.wheel(-1.0); // 28 logical pixels: the first row is partially above the viewport.
        let mut scene = Scene::default();
        let hits = page.draw(&mut scene, 1000.0, 650.0, scale);
        assert!(
            hits.iter()
                .any(|(_, action)| *action == Action::EditSetting(Field::Theme))
        );
        let description = scene
            .labels
            .iter()
            .find(|label| label.text == "Description 0")
            .expect("Partially visible row must remain rendered");
        let clip = description.clip.unwrap();
        assert_eq!(clip.y, 282.0 * scale);
        assert!(description.bounds.y < clip.y);
        page.wheel(-2.0); // 84 total: controls at both viewport edges are only partly visible.
        let mut scene = Scene::default();
        let hits = page.draw(&mut scene, 1000.0, 650.0, scale);
        let first = hits
            .iter()
            .find(|(_, action)| *action == Action::EditSetting(Field::Theme))
            .unwrap()
            .0;
        assert_eq!(first.y, 282.0 * scale);
        assert!((first.height - 4.0 * scale).abs() < 0.01);
        for (bounds, _) in hits
            .iter()
            .filter(|(_, action)| matches!(action, Action::EditSetting(_)))
        {
            assert!(bounds.y >= 282.0 * scale && bounds.y + bounds.height <= 612.0 * scale + 0.01);
        }
        assert!(scene.icons.iter().any(|icon| {
            icon.clip
                .is_some_and(|clip| clip.height < icon.bounds.height)
        }));
        for label in scene.labels.iter().filter(|label| {
            label.text.starts_with("Title ")
                || label.text.starts_with("Description ")
                || label.text == "Dark"
        }) {
            let clip = label.clip.unwrap();
            assert!(clip.y >= 282.0 * scale && clip.y + clip.height <= 612.0 * scale + 0.01);
        }
    }
}

#[test]
fn tabs_settings_and_menus_follow_the_selected_theme() {
    use super::settings_page::SettingsPage;
    let workspace = Workspace::new(SessionId::new());
    let mut tabs = vec![TabDisplay {
        id: workspace.active,
        name: "Terminal".into(),
        icon: super::icons::ShellIcon::PowerShell,
        active: true,
        pinned: false,
        color: 0,
        status: "",
        unread: false,
    }];
    let color_at = |scene: &super::chrome::Scene, p: [f32; 2]| {
        scene
            .triangles
            .iter()
            .rev()
            .find(|triangle| {
                let cross = |a: [f32; 2], b: [f32; 2]| {
                    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
                };
                let [a, b, c] = triangle.points;
                let edges = [cross(a, b), cross(b, c), cross(c, a)];
                edges.iter().all(|e| *e >= 0.0) || edges.iter().all(|e| *e <= 0.0)
            })
            .unwrap()
            .color
    };
    for theme in [0, 1, 2] {
        let chrome_background = crate::persistence::Settings {
            theme,
            ..Default::default()
        }
        .background();
        let mut ui = TabsUi::default();
        ui.theme = theme;
        tabs[0].active = true;
        tabs.truncate(1);
        let scene = ui.scene(1000, 650, 1.0, &tabs);
        assert_eq!(color_at(&scene, [80.0, 35.0]), chrome_background);
        assert_eq!(
            scene
                .labels
                .iter()
                .find(|l| l.text == "Terminal")
                .unwrap()
                .color,
            scene.colors.text
        );
        if theme == 2 {
            assert_eq!(color_at(&scene, [80.0, 7.0]), scene.colors.accent);
        }
        tabs[0].active = false;
        tabs.push(TabDisplay {
            id: crate::workspace::TabId::NONE,
            name: "Settings".into(),
            icon: super::icons::ShellIcon::Terminal,
            active: true,
            pinned: false,
            color: 0,
            status: "",
            unread: false,
        });
        ui.settings = Some(SettingsPage::default());
        let scene = ui.scene(1000, 650, 1.0, &tabs);
        assert_eq!(color_at(&scene, [800.0, 500.0]), chrome_background);
        for section in super::settings::Section::ALL {
            let icon = scene
                .icons
                .iter()
                .find(|icon| icon.id == section.icon() as u16)
                .unwrap();
            assert_eq!(
                icon.color,
                Some(if section == super::settings::Section::General {
                    scene.colors.text
                } else {
                    scene.colors.muted
                })
            );
        }
        assert!(
            scene
                .labels
                .iter()
                .filter(|l| l.text == "Settings")
                .all(|l| l.color == scene.colors.text)
        );
        ui.menu(vec![("Theme choice".into(), Action::Cancel)]);
        let scene = ui.scene(1000, 650, 1.0, &tabs);
        assert_eq!(
            scene
                .labels
                .iter()
                .find(|l| l.text == "Theme choice")
                .unwrap()
                .color,
            scene.colors.text
        );
        let luminance = |rgb: [u8; 3]| {
            let linear = rgb.map(|c| {
                let c = f64::from(c) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            });
            linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
        };
        for ink in [scene.colors.text, scene.colors.muted] {
            for bg in [
                scene.colors.background,
                scene.colors.strip,
                scene.colors.surface,
                scene.colors.hover,
            ] {
                let a = luminance(ink);
                let b = luminance(bg);
                assert!(
                    (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                    "Unreadable theme {theme}: {ink:?} on {bg:?}"
                );
            }
        }
    }
}

#[test]
fn settings_search_inline_editing_and_named_choices() {
    use super::{
        settings::{Field, Section},
        settings_page::{SettingRow, SettingsPage},
    };
    let mut settings = crate::persistence::Settings::default();
    Field::CommandColorScheme
        .apply(&mut settings, "aurora")
        .unwrap();
    assert_eq!(settings.command_color_scheme.as_deref(), Some("aurora"));
    assert_eq!(Field::CommandColorScheme.display(&settings), "Aurora");
    for invalid in [
        "#FFF",
        "#GG0000",
        "#12345678",
        "red",
        "$(exit)",
        "\u{00e9}1234",
    ] {
        assert!(
            Field::CommandColorScheme
                .apply(&mut settings, invalid)
                .is_err()
        );
        assert_eq!(settings.command_color_scheme.as_deref(), Some("aurora"));
    }
    Field::CommandColorScheme
        .apply(&mut settings, "shell")
        .unwrap();
    assert_eq!(settings.command_color_scheme, None);
    for (field, expected) in [
        (Field::Theme, "Dark"),
        (Field::CursorStyle, "Underline"),
        (Field::FontWeight, "Regular"),
        (Field::CommandColorScheme, "Shell default"),
    ] {
        assert_eq!(field.display(&settings), expected);
        for (label, value) in field.choices() {
            assert!(label.parse::<u64>().is_err());
            field.apply(&mut settings, value).unwrap();
            assert_eq!(field.display(&settings), *label);
        }
    }
    let mut page = SettingsPage::default();
    page.rows = vec![
        SettingRow {
            section: Section::Appearance,
            title: "Color theme".into(),
            description: "Terminal colors".into(),
            value: "Dark".into(),
            checked: None,
            action: Action::EditSetting(Field::Theme),
        },
        SettingRow {
            section: Section::General,
            title: "Restore workspace".into(),
            description: "Reopen tabs".into(),
            value: String::new(),
            checked: Some(true),
            action: Action::ToggleSetting(super::settings::Toggle::RestoreWorkspace),
        },
    ];
    page.key(&Key::Character("f".into()), None, ModifiersState::CONTROL);
    page.paste("appearance theme\n");
    assert_eq!(page.filtered().len(), 1);
    assert_eq!(page.filtered()[0].value, "Dark");
    page.key(&Key::Named(NamedKey::Tab), None, ModifiersState::empty());
    assert_eq!(
        page.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::EditSetting(Field::Theme))
    );
    page.editor = Some((Field::FontFamily, "old".into(), true));
    page.paste("Cascadia Mono");
    assert_eq!(
        page.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::ApplySetting(
            Field::FontFamily,
            "Cascadia Mono".into()
        ))
    );
    page.key(&Key::Named(NamedKey::Escape), None, ModifiersState::empty());
    assert!(page.editor.is_none());
    page.section(Section::General);
    let mut scene = super::chrome::Scene::default();
    page.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert!(
        scene
            .icons
            .iter()
            .any(|icon| icon.id == super::icons::ActionIcon::Checkmark as u16)
    );
    page.section(Section::Appearance);
    let mut scene = super::chrome::Scene::default();
    page.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert!(
        scene
            .icons
            .iter()
            .any(|icon| icon.id == super::icons::ActionIcon::ChevronDown as u16)
    );
    let mut choices = super::menu::Menu::choices(
        vec![
            (
                "Dark".into(),
                Action::ApplySetting(Field::Theme, "0".into()),
            ),
            (
                "Light".into(),
                Action::ApplySetting(Field::Theme, "1".into()),
            ),
        ],
        (30.0, 100.0),
        240.0,
        1,
    );
    assert_eq!(
        choices.key(&Key::Named(NamedKey::Enter)),
        Some(Action::ApplySetting(Field::Theme, "1".into()))
    );
    let mut scene = super::chrome::Scene::default();
    choices.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert!(
        scene
            .icons
            .iter()
            .any(|icon| icon.id == super::icons::ActionIcon::Checkmark as u16)
    );
    assert!(
        !scene
            .labels
            .iter()
            .any(|label| label.text.contains("(selected)"))
    );
    page.editor = Some((Field::FontSize, "22".into(), false));
    page.blur_for_action(Some(&Action::EditSetting(Field::FontSize)));
    assert_eq!(page.editor.as_ref().unwrap().1, "22");
    page.blur_for_action(Some(&Action::ApplySetting(Field::FontSize, "22".into())));
    assert!(page.editor.is_some());
    page.blur_for_action(Some(&Action::ClosePreferences));
    assert!(page.editor.is_none());
    page.focus_search();
    page.blur_for_action(None);
    assert!(!page.search_focused);

    use pocket_terminal_protocol::ClosePolicy::{Ask, Keep};
    let mut menu = super::menu::Menu::actions(
        vec![
            ("Window: ask".into(), Action::SetClosePreference(true, Ask)),
            (
                "Window: keep".into(),
                Action::SetClosePreference(true, Keep),
            ),
            ("Tabs: ask".into(), Action::SetClosePreference(false, Ask)),
            ("Tabs: keep".into(), Action::SetClosePreference(false, Keep)),
        ],
        (30.0, 100.0),
    );
    menu.mark_current(|action| {
        matches!(
            action,
            Action::SetClosePreference(true, Keep) | Action::SetClosePreference(false, Ask)
        )
    });
    assert_eq!(
        menu.key(&Key::Named(NamedKey::Enter)),
        Some(Action::SetClosePreference(true, Keep))
    );
    let mut scene = super::chrome::Scene::default();
    menu.draw(&mut scene, 1000.0, 650.0, 1.0);
    assert_eq!(
        scene
            .icons
            .iter()
            .filter(|icon| icon.id == super::icons::ActionIcon::Checkmark as u16)
            .count(),
        2
    );
}

#[test]
fn command_scheme_dropdown_previews_match_shell_palettes_in_each_theme() {
    use super::{chrome::Scene, menu::Menu, settings::Field, theme::Palette};
    for theme in [0, 1, 2] {
        for scale in [1.0, 1.5, 2.0] {
            let mut menu = Menu::choices(
                Field::CommandColorScheme
                    .choices()
                    .iter()
                    .map(|(name, key)| {
                        (
                            (*name).into(),
                            Action::ApplySetting(Field::CommandColorScheme, (*key).into()),
                        )
                    })
                    .collect(),
                (30.0, 100.0),
                520.0,
                1,
            );
            let mut scene = Scene {
                colors: Palette::new(theme).settings(),
                ..Scene::default()
            };
            let hits = menu.draw(&mut scene, 1000.0, 650.0, scale);
            assert_eq!(hits.len(), 4);
            assert_eq!(
                menu.key(&Key::Named(NamedKey::Enter)),
                Some(Action::ApplySetting(
                    Field::CommandColorScheme,
                    "aurora".into()
                ))
            );
            assert_eq!(
                scene
                    .icons
                    .iter()
                    .filter(|icon| icon.id == super::icons::ActionIcon::Checkmark as u16)
                    .count(),
                1
            );
            for scheme in crate::session::command_colors::SCHEMES {
                assert!(scene.labels.iter().any(|label| label.text == scheme.name));
                for color in scheme.colors(theme == 1) {
                    assert!(
                        scene
                            .triangles
                            .iter()
                            .any(|triangle| triangle.color == color)
                    );
                }
            }
            for role in crate::session::command_colors::ROLES {
                assert_eq!(
                    scene
                        .labels
                        .iter()
                        .filter(|label| label.text == role)
                        .count(),
                    3
                );
            }
        }
    }
}

#[test]
fn settings_controls_stay_reachable_in_small_windows_and_at_high_dpi() {
    use super::{
        chrome::Scene,
        settings::{Field, Section},
        settings_page::{SettingRow, SettingsPage},
    };
    for (width, height) in [(400.0, 300.0), (640.0, 480.0), (1000.0, 650.0)] {
        for scale in [1.0, 1.5, 2.0] {
            let mut page = SettingsPage::default();
            page.section(Section::Appearance);
            page.rows = (0..12)
                .map(|i| SettingRow {
                    section: Section::Appearance,
                    title: format!("Setting {i}"),
                    description: "Description".into(),
                    value: "Dark".into(),
                    checked: None,
                    action: Action::EditSetting(if i == 11 {
                        Field::Padding
                    } else {
                        Field::Theme
                    }),
                })
                .collect();
            let mut scene = Scene::default();
            let hits = page.draw(&mut scene, width, height, scale);
            assert!(
                hits.iter()
                    .any(|(_, a)| *a == Action::EditSetting(Field::Theme))
            );
            page.wheel(-10000.0);
            let hits = page.draw(&mut Scene::default(), width, height, scale);
            assert!(
                hits.iter()
                    .any(|(_, a)| *a == Action::EditSetting(Field::Padding))
            );
            for (bounds, _) in hits {
                assert!(bounds.y >= BAR_HEIGHT * scale);
                assert!(bounds.y + bounds.height <= height * scale);
                assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= width * scale);
            }
        }
    }
}

#[test]
fn popup_background_text_is_clipped_while_foreground_stays_visible() {
    use super::chrome::{Rect, Scene};
    let mut scene = Scene::default();
    scene.label(
        Rect {
            x: 10.0,
            y: 10.0,
            width: 200.0,
            height: 24.0,
        },
        "Background setting",
        [255; 3],
    );
    scene.label(
        Rect {
            x: 60.0,
            y: 10.0,
            width: 100.0,
            height: 24.0,
        },
        "Dark",
        [255; 3],
    );
    let panel = Rect {
        x: 50.0,
        y: 0.0,
        width: 120.0,
        height: 50.0,
    };
    scene.obscure_labels(1, panel);
    assert_eq!(scene.labels.last().unwrap().text, "Dark");
    assert_eq!(scene.labels.last().unwrap().clip, None);
    for label in scene
        .labels
        .iter()
        .filter(|l| l.text == "Background setting")
    {
        let clip = label.clip.unwrap();
        assert!(clip.x + clip.width <= panel.x || clip.x >= panel.x + panel.width);
    }
}

#[test]
fn borderless_resize_and_caption_gestures_respect_dpi_and_maximize() {
    use super::caption::{CaptionDrag, resize_direction};
    use std::time::{Duration, Instant};
    use winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        window::ResizeDirection,
    };
    for scale in [1.0, 1.5, 2.0] {
        let size = PhysicalSize::new((800.0 * scale) as u32, (600.0 * scale) as u32);
        assert_eq!(
            resize_direction(
                PhysicalPosition::new(2.0 * scale, 2.0 * scale),
                size,
                scale,
                false
            ),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            resize_direction(
                PhysicalPosition::new(799.0 * scale, 599.0 * scale),
                size,
                scale,
                false
            ),
            Some(ResizeDirection::SouthEast)
        );
        assert_eq!(
            resize_direction(
                PhysicalPosition::new(400.0 * scale, 3.0 * scale),
                size,
                scale,
                true
            ),
            None
        );
        assert_eq!(
            resize_direction(
                PhysicalPosition::new(100.0 * scale, 30.0 * scale),
                size,
                scale,
                false
            ),
            None
        );
    }
    let mut caption = CaptionDrag::default();
    let now = Instant::now();
    assert!(!caption.double_click(PhysicalPosition::new(100.0, 10.0), 1.0, now));
    assert!(caption.double_click(
        PhysicalPosition::new(101.0, 10.0),
        1.0,
        now + Duration::from_millis(150)
    ));
    assert!(!caption.double_click(
        PhysicalPosition::new(100.0, 10.0),
        1.0,
        now + Duration::from_millis(200)
    ));
    assert!(!caption.double_click(
        PhysicalPosition::new(400.0, 10.0),
        1.0,
        now + Duration::from_millis(300)
    ));
}

#[test]
fn crowded_tabs_remain_accessible_at_different_scales() {
    let mut workspace = Workspace::new(SessionId::new());
    for _ in 0..19 {
        workspace.add(SessionId::new());
    }
    let tabs: Vec<_> = workspace
        .tabs
        .iter()
        .map(|tab| TabDisplay {
            id: tab.id,
            icon: super::icons::ShellIcon::PowerShell,
            name: "A tab".into(),
            active: tab.id == workspace.active,
            pinned: false,
            color: 0,
            status: "●",
            unread: false,
        })
        .collect();
    let mut ui = TabsUi::default();
    for scale in [1.0, 1.5, 2.0] {
        ui.scene((400.0 * scale) as u32, (300.0 * scale) as u32, scale, &tabs);
        assert!((0..280).any(|x| matches!(ui.hit(f64::from(x) * f64::from(scale), 16.0 * f64::from(scale)), Some(Action::Select(id)) if id == workspace.active)));
        assert!(matches!(
            ui.hit(186.0 * f64::from(scale), 23.0 * f64::from(scale)),
            Some(Action::New)
        ));
        assert!(matches!(
            ui.hit(226.0 * f64::from(scale), 23.0 * f64::from(scale)),
            Some(Action::Profiles)
        ));
        for (x, expected) in [
            (285.0, Action::Minimize),
            (331.0, Action::Maximize),
            (377.0, Action::CloseWindow),
        ] {
            assert_eq!(
                ui.hit(
                    x * f64::from(scale),
                    f64::from(BAR_HEIGHT / 2.0) * f64::from(scale)
                ),
                Some(expected)
            );
        }
        ui.first = 0;
        ui.wheel(-0.4, tabs.len());
        assert_eq!(ui.first, 0);
        ui.wheel(-0.7, tabs.len());
        assert_eq!(ui.first, 1);
        ui.scene((400.0 * scale) as u32, (300.0 * scale) as u32, scale, &tabs);
        assert_eq!(
            ui.tab_at(30.0 * f64::from(scale), 30.0 * f64::from(scale)),
            Some(tabs[1].id)
        );
        assert_eq!(
            ui.hit(
                377.0 * f64::from(scale),
                f64::from(BAR_HEIGHT / 2.0) * f64::from(scale)
            ),
            Some(Action::CloseWindow)
        );
        ui.reveal(tabs.len() - 1);
    }
    ui.profile_menu(
        (0..25)
            .map(|i| {
                super::menu::MenuItem::profile(
                    format!("Item {i}"),
                    super::icons::ShellIcon::PowerShell,
                    i == 0,
                    i,
                )
            })
            .collect(),
    );
    for _ in 0..24 {
        ui.key(
            &Key::Named(NamedKey::ArrowDown),
            None,
            ModifiersState::empty(),
        );
    }
    let scene = ui.scene(400, 300, 1.0, &tabs);
    assert!(scene.labels.iter().any(|l| l.text == "Item 24"));
    let label = scene.labels.iter().find(|l| l.text == "Item 24").unwrap();
    assert_eq!(
        ui.hit(
            f64::from(label.bounds.x + 2.0),
            f64::from(label.bounds.y + 10.0)
        ),
        Some(Action::Profile(24))
    );
    assert!(matches!(
        ui.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::Profile(24))
    ));
    assert_eq!(
        ui.hit(377.0, f64::from(BAR_HEIGHT / 2.0)),
        Some(Action::CloseWindow)
    );
}

#[test]
fn rename_input_replaces_selection_and_handles_unicode() {
    let workspace = Workspace::new(SessionId::new());
    let mut ui = TabsUi::default();
    ui.overlay = Some(Overlay::Edit {
        kind: EditKind::Rename(workspace.active),
        value: "old".into(),
        selected: true,
    });
    ui.key(
        &Key::Character("中".into()),
        Some("中"),
        ModifiersState::empty(),
    );
    ui.key(
        &Key::Character("é".into()),
        Some("é"),
        ModifiersState::empty(),
    );
    ui.key(
        &Key::Named(NamedKey::Backspace),
        None,
        ModifiersState::empty(),
    );
    assert!(matches!(&ui.overlay, Some(Overlay::Edit { value, .. }) if value == "中"));
    assert!(matches!(
        ui.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty()),
        Some(Action::Submit)
    ));
}
