use super::{events::AppEvent, state::Running};
use crate::{
    curl::{self, CurlAction as C},
    input::clipboard::TextClipboard,
    ui::{dialog::Kind, tabs::Overlay},
};
use anyhow::Result;

impl Running {
    pub(super) fn sync_curl_web_preview(&mut self) {
        #[cfg(windows)]
        {
            let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay else {
                self.web_preview = Default::default();
                return;
            };
            if !matches!(dialog.kind, Kind::Curl) {
                self.web_preview = Default::default();
                return;
            }
            let state = &mut dialog.curl_ui;
            if !state.response_preview
                || state.show_code
                || dialog.running
                || state.closing.is_some()
                || state.choice.is_some()
                || state.request_menu
                || state.url_variable.is_some()
                || state.header_suggestions.is_some()
                || state.network_open
            {
                self.web_preview.hide();
                return;
            }
            let Some(response) = &state.response else {
                self.web_preview.hide();
                return;
            };
            if !crate::web_preview::is_html(&response.headers, &response.body) {
                self.web_preview.hide();
                return;
            }
            let Some(bounds) = state.response_viewport else {
                return;
            };
            let size = self.renderer.window.inner_size();
            let Some(bounds) = bounds.intersection(crate::ui::chrome::Rect {
                x: 0.0,
                y: 0.0,
                width: size.width as f32,
                height: size.height as f32,
            }) else {
                self.web_preview.hide();
                return;
            };
            if let Err(error) = self.web_preview.show(
                &self.renderer.window,
                (state.preview_id, state.response_revision),
                bounds,
                &response.body,
                &state.response_url,
                &response.headers,
            ) {
                state.preview_error = Some(format!(
                    "Unable to show webpage preview: {error:#}\nThe Microsoft Edge WebView2 Runtime is required. Use Body to view the response source."
                ));
                self.renderer.window.request_redraw();
            }
        }
    }

    pub(super) fn curl_action(&mut self, action: C, overlay: Option<Overlay>) -> Result<()> {
        if action == C::Open {
            self.ui.api_terminal_focus = false;
            self.ui.dismiss_curl_suggestion();
            if let Some(Overlay::Dialog(dialog)) = overlay
                && matches!(dialog.kind, Kind::Curl)
            {
                self.ui.overlay = Some(Overlay::Dialog(dialog));
                return Ok(());
            }
            let mut dialog = *self.api_client.take_active();
            if let Some(error) = &self.api_client.error {
                dialog.warning.clone_from(error);
            }
            self.ui.overlay = Some(Overlay::Dialog(dialog));
            return Ok(());
        }
        if action == C::DismissSuggestion {
            self.ui.dismiss_curl_suggestion();
            return Ok(());
        }
        let Some(Overlay::Dialog(mut dialog)) = overlay else {
            return Ok(());
        };
        if !matches!(dialog.kind, Kind::Curl) {
            self.ui.overlay = Some(Overlay::Dialog(dialog));
            return Ok(());
        }
        self.api_client.dirty();
        if !matches!(
            action,
            C::HeaderSuggestion(_, _) | C::DismissHeaderSuggestions
        ) {
            dialog.pair_table_action(C::DismissHeaderSuggestions);
        }
        if matches!(
            action,
            C::NewRequest | C::SelectRequest(_) | C::CloseRequest(_)
        ) {
            let dialog = self.api_client.switch(Box::new(dialog), action);
            self.ui.overlay = Some(Overlay::Dialog(*dialog));
            return Ok(());
        }
        match action {
            C::NetworkInfo => {
                if dialog.curl_ui.response.is_some() {
                    if !dialog.curl_ui.network_open {
                        dialog.curl_ui.network_scroll = 0.0;
                    }
                    dialog.dismiss_url_variable();
                    dialog.curl_ui.network_open = true;
                    dialog.curl_ui.request_menu = false;
                    dialog.curl_ui.choice = None;
                    dialog.curl_ui.drag_field = None;
                }
            }
            C::DismissNetworkInfo => dialog.curl_ui.network_open = false,
            C::FormatJson(index) => {
                if let Err(error) = dialog.format_json(index) {
                    dialog.warning = format!("Error: {error}");
                }
            }
            C::Close => {
                dialog.curl_ui.begin_close();
            }
            C::Tab(tab) => {
                dialog.curl_ui.header_suggestions = None;
                dialog.curl_ui.dismissed_header = None;
                dialog.curl_ui.tab = tab.min(5);
                dialog.curl_ui.choice = None;
                dialog.reset_focus();
            }
            C::RequestMenu => {
                dialog.curl_ui.request_menu = !dialog.curl_ui.request_menu;
                dialog.curl_ui.request_menu_focus = self.api_client.active;
                dialog.curl_ui.choice = None;
            }
            C::DismissChoices => {
                dialog.curl_ui.choice = None;
                dialog.curl_ui.request_menu = false;
                dialog.dismiss_url_variable();
                dialog.focus_field(1);
            }
            C::SaveUrlVariable => {
                if let Err(error) = dialog.save_url_variable() {
                    dialog.warning = format!("Error: {error}");
                }
            }
            C::TableBulk(_)
            | C::TableToggle(_, _)
            | C::TableDelete(_, _)
            | C::HeaderSuggestion(_, _)
            | C::DismissHeaderSuggestions => dialog.pair_table_action(action),
            C::Choose(index, choice) => {
                if let (Some(field), Some(value)) = (
                    dialog.fields.get_mut(index),
                    curl::choices(index).get(choice),
                ) {
                    field.value = (*value).into();
                    dialog.curl_preview.clear();
                }
                dialog.curl_ui.choice = None;
                dialog.reset_focus();
            }
            C::Reveal => dialog.curl_ui.reveal = !dialog.curl_ui.reveal,
            C::ResponsePreview => {
                if !dialog.running
                    && dialog
                        .curl_ui
                        .response
                        .as_ref()
                        .is_some_and(|r| crate::web_preview::is_html(&r.headers, &r.body))
                {
                    dialog.curl_ui.show_code = false;
                    dialog.curl_ui.response_headers = false;
                    dialog.curl_ui.response_preview = true;
                    dialog.warning = "HTML preview. Scripts are disabled; images and styles may load from the web.".into();
                }
            }
            C::ResponseTab(headers) => {
                dialog.curl_ui.response_preview = false;
                dialog.curl_ui.show_code = false;
                dialog.curl_ui.response_headers = headers;
                dialog.curl_ui.response_scroll = 0.0;
                dialog.curl_ui.response_target = 0.0;
            }
            C::CopyResponse => {
                if let Some(response) = &dialog.curl_ui.response {
                    let text = if dialog.curl_ui.response_headers {
                        &response.headers
                    } else {
                        &response.body
                    };
                    dialog.warning = match self.clipboard.write(text.clone()) {
                        Ok(()) => "Response copied.".into(),
                        Err(e) => format!("Error copying response: {e:#}"),
                    };
                }
            }
            C::Stop => {
                if let Some(cancel) = &dialog.curl_ui.cancel {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            C::Cycle(index) => {
                dialog.curl_ui.request_menu = false;
                let choices = curl::choices(index);
                if let Some(field) = dialog.fields.get(index)
                    && !choices.is_empty()
                {
                    dialog.curl_ui.choice = Some(index);
                    dialog.curl_ui.choice_focus =
                        choices.iter().position(|c| *c == field.value).unwrap_or(0);
                }
            }
            C::Redirects => {
                dialog.save = !dialog.save;
                dialog.curl_preview.clear();
            }
            C::Browse => {
                if dialog.picker_id.is_none() {
                    let id = uuid::Uuid::new_v4();
                    dialog.picker_id = Some(id);
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let _ = proxy.send_event(AppEvent::CurlFile(id, pick_file()));
                    });
                    dialog.warning =
                        "Select a file in the file picker. The path can also be entered directly."
                            .into();
                }
            }
            C::Preview | C::Copy | C::Run => {
                let fields: Vec<_> = dialog.fields.iter().map(|f| f.value.clone()).collect();
                let variables = dialog
                    .fields
                    .get(crate::api_client::VARIABLES)
                    .map_or("{}", |f| f.value.as_str());
                match curl::variables::resolve_fields(&fields, variables).and_then(|fields| {
                    for table in &dialog.curl_ui.tables {
                        if !table.bulk {
                            anyhow::ensure!(
                                table.error.is_none(),
                                "Request rows: {}",
                                table.error.as_deref().unwrap_or_default()
                            );
                        }
                    }
                    curl::arguments(&fields, dialog.save)
                }) {
                    Err(error) => {
                        dialog.curl_preview.clear();
                        dialog.warning = format!("Error: {error:#}");
                    }
                    Ok(args) => {
                        if action == C::Run {
                            if !dialog.running {
                                let id = uuid::Uuid::new_v4();
                                let cancel =
                                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                                dialog.curl_ui.response_url =
                                    args.last().cloned().unwrap_or_default();
                                dialog.curl_ui.preview_error = None;
                                dialog.curl_ui.job = Some(id);
                                dialog.curl_ui.cancel = Some(cancel.clone());
                                dialog.running = true;
                                dialog.curl_ui.show_code = false;
                                dialog.curl_ui.response_scroll = 0.0;
                                dialog.curl_ui.response_target = 0.0;
                                dialog.warning =
                                    "Sending request… Stop cancels the request.".into();
                                let proxy = self.proxy.clone();
                                std::thread::spawn(move || {
                                    let result =
                                        curl::execute(args, cancel).map_err(|e| format!("{e:#}"));
                                    let _ = proxy.send_event(AppEvent::CurlResponse(id, result));
                                });
                            }
                        } else {
                            dialog.curl_ui.response_preview = false;
                            dialog.curl_preview = curl::command(&args);
                            dialog.curl_ui.response_revision += 1;
                            dialog.curl_ui.show_code = true;
                            dialog.curl_ui.response_scroll = 0.0;
                            dialog.curl_ui.response_target = 0.0;
                            dialog.warning = if action == C::Copy {
                                match self.clipboard.write(dialog.curl_preview.clone()) {
                                    Ok(()) => {
                                        "Copied for Bash / WSL. Command includes credentials."
                                            .into()
                                    }
                                    Err(error) => format!("Error copying command: {error:#}"),
                                }
                            } else {
                                "Bash / WSL syntax. Includes credentials; Send passes arguments directly to curl.".into()
                            };
                        }
                    }
                }
            }
            C::Open
            | C::DismissSuggestion
            | C::NewRequest
            | C::SelectRequest(_)
            | C::CloseRequest(_) => unreachable!(),
        }
        self.ui.overlay = Some(Overlay::Dialog(dialog));
        Ok(())
    }

    pub(super) fn curl_response(
        &mut self,
        id: uuid::Uuid,
        result: Result<curl::CurlResponse, String>,
    ) {
        let active = match &mut self.ui.overlay {
            Some(Overlay::Dialog(d)) if matches!(d.kind, Kind::Curl) => Some(d),
            _ => None,
        };
        if let Some(dialog) = self.api_client.find(active, |d| d.curl_ui.job == Some(id)) {
            dialog.running = false;
            dialog.curl_ui.job = None;
            dialog.curl_ui.cancel = None;
            dialog.curl_ui.response = Some(match result {
                Ok(response) => response,
                Err(error) => curl::CurlResponse {
                    info: None,
                    summary: "Request failed".into(),
                    headers: String::new(),
                    body: error,
                    success: false,
                },
            });
            dialog.curl_ui.response_revision += 1;
            dialog.curl_ui.network_scroll = 0.0;
            dialog.curl_ui.response_scroll = 0.0;
            dialog.curl_ui.response_target = 0.0;
            dialog.warning = "Response received. JSON is formatted automatically.".into();
            self.renderer.window.request_redraw();
        }
    }

    pub(super) fn advance_curl_sheet(&mut self) {
        if matches!(&self.ui.overlay, Some(Overlay::Dialog(d)) if matches!(d.kind, Kind::Curl) && d.curl_ui.closed())
        {
            if let Some(Overlay::Dialog(dialog)) = self.ui.overlay.take() {
                self.api_client.park(Box::new(dialog));
                for request in self.api_client.tabs.iter().flatten() {
                    if let Some(cancel) = &request.curl_ui.cancel {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }
            self.renderer.window.request_redraw();
        }
    }

    pub(super) fn curl_file_result(
        &mut self,
        id: uuid::Uuid,
        result: Result<Option<String>, String>,
    ) {
        let active = match &mut self.ui.overlay {
            Some(Overlay::Dialog(d)) if matches!(d.kind, Kind::Curl) => Some(d),
            _ => None,
        };
        self.api_client.dirty();
        if let Some(dialog) = self.api_client.find(active, |d| d.picker_id == Some(id)) {
            dialog.picker_id = None;
            match result {
                Ok(Some(path)) => {
                    dialog.fields[9].value = path;
                    dialog.curl_ui.editors[9].reset(&dialog.fields[9].value);
                    dialog.curl_preview.clear();
                    dialog.warning =
                        "File selected. Choose file, json-file or multipart as the body type."
                            .into();
                }
                Ok(None) => dialog.warning = "File selection cancelled.".into(),
                Err(error) => dialog.warning = format!("Error selecting file: {error}"),
            }
            self.renderer.window.request_redraw();
        }
    }
}

#[cfg(windows)]
fn pick_file() -> Result<Option<String>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = "All files\0*.*\0JSON files\0*.json\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Select request body or upload file\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // All dialog pointers refer to live buffers for the duration of this blocking call.
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        return String::from_utf16(&buffer[..len])
            .map(Some)
            .map_err(|e| e.to_string());
    }
    let error = unsafe { CommDlgExtendedError() };
    if error == 0 {
        Ok(None)
    } else {
        Err(format!("Windows file dialog returned {error}"))
    }
}

#[cfg(not(windows))]
fn pick_file() -> Result<Option<String>, String> {
    Err("Enter an absolute file path in the file field on this platform.".into())
}
