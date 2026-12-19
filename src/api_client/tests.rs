use super::*;
use crate::curl::CurlAction as C;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        let root = std::env::current_dir()
            .unwrap()
            .join("target/api-client-tests")
            .join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("api-client.json"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn pair_rows_restore_disabled_entries_notes_and_the_latest_bulk_json() {
    use crate::curl::table::{cell, source};
    let root = Root::new();
    let mut client = ApiClient::load(Some(root.0.clone()));
    let mut dialog = client.take_active();
    dialog.fields[12].value = r#"{"tag":["a","b"]}"#.into();
    assert!(dialog.sync_pair_table(0));
    let note = cell(0, 0, 2);
    dialog.fields[note].value = "disabled tag".into();
    dialog.pair_cell_changed(note);
    dialog.pair_table_action(C::TableToggle(0, 0));
    dialog.pair_table_action(C::TableBulk(0));
    dialog.fields[source(0)].value = r#"{"tag":"c","page":2}"#.into();
    client.save(Some(&dialog), true).unwrap();
    client.park(dialog);
    drop(client);
    let mut restored = ApiClient::load(Some(root.0.clone()));
    assert!(restored.error.is_none());
    let mut dialog = restored.take_active();
    assert!(dialog.sync_pair_table(0));
    let disabled = dialog.curl_ui.tables[0]
        .rows
        .iter()
        .find(|row| !row.enabled)
        .unwrap();
    assert_eq!(disabled.key, "tag");
    assert_eq!(disabled.value, "a");
    assert_eq!(disabled.description, "disabled tag");
    assert!(
        dialog.curl_ui.tables[0]
            .rows
            .iter()
            .any(|row| row.key == "tag" && row.value == "c")
    );
    assert!(
        !dialog.curl_ui.tables[0]
            .rows
            .iter()
            .any(|row| row.enabled && row.value == "b")
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&dialog.fields[12].value).unwrap()["page"],
        2
    );
}

#[test]
fn request_tabs_keep_edits_responses_jobs_and_shared_variables() {
    let mut client = ApiClient::default();
    let mut first = client.take_active();
    first.curl_ui.editors[1].paste(&mut first.fields[1].value, "[base_url]/posts", false);
    first.fields[VARIABLES].value = r#"{"base_url":"https://example.test"}"#.into();
    first.curl_ui.response = Some(crate::curl::CurlResponse {
        info: None,
        summary: "200 OK".into(),
        body: "first response".into(),
        headers: String::new(),
        success: true,
    });
    let job = uuid::Uuid::new_v4();
    first.curl_ui.job = Some(job);
    first.running = true;
    let cancel = Arc::new(AtomicBool::new(false));
    first.curl_ui.cancel = Some(cancel.clone());
    let mut second = client.switch(first, C::NewRequest);
    assert!(
        !cancel.load(Ordering::Relaxed),
        "Switching requests must not cancel work"
    );
    assert!(second.fields[1].value.is_empty());
    assert!(second.curl_ui.response.is_none());
    assert!(second.fields[VARIABLES].value.contains("base_url"));
    client
        .find(Some(&mut second), |d| d.curl_ui.job == Some(job))
        .unwrap()
        .warning = "background completion".into();
    assert!(second.warning != "background completion");
    let first = client.switch(second, C::SelectRequest(0));
    assert_eq!(first.fields[1].value, "[base_url]/posts");
    assert_eq!(
        first.curl_ui.response.as_ref().unwrap().body,
        "first response"
    );
    assert_eq!(first.curl_ui.editors[1].cursor, first.fields[1].value.len());
    assert_eq!(first.warning, "background completion");
    let first = client.switch(first, C::CloseRequest(1));
    assert!(
        !cancel.load(Ordering::Relaxed),
        "Closing another tab must preserve this job"
    );
    let fresh = client.switch(first, C::CloseRequest(0));
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(client.tabs.len(), 1);
    assert!(fresh.fields[1].value.is_empty());
}

#[test]
fn saved_api_tabs_restore_drafts_active_tab_and_variables_without_replaying_requests() {
    let root = Root::new();
    let mut client = ApiClient::load(Some(root.0.clone()));
    let mut first = client.take_active();
    first.fields[1].value = "[base_url]/posts".into();
    first.fields[3].value = "saved-token".into();
    first.fields[VARIABLES].value = r#"{"base_url":"https://example.test","id":7}"#.into();
    first.save = true;
    first.curl_ui.tab = 3;
    first.curl_ui.split_ratio = 0.63;
    let mut second = client.switch(first, C::NewRequest);
    second.fields[0].value = "POST".into();
    second.fields[1].value = "[base_url]/users".into();
    second.fields[7].value = "json".into();
    second.fields[8].value = "{\"id\":[id]}".into();
    second.running = true;
    second.curl_ui.job = Some(uuid::Uuid::new_v4());
    client.save(Some(&second), true).unwrap();
    client.park(second);
    drop(client);

    let mut restored = ApiClient::load(Some(root.0.clone()));
    assert!(restored.error.is_none());
    assert_eq!(restored.active, 1);
    assert_eq!(restored.tabs.len(), 2);
    let second = restored.take_active();
    assert_eq!(second.fields[0].value, "POST");
    assert_eq!(second.fields[8].value, "{\"id\":[id]}");
    assert!(!second.running);
    assert!(second.curl_ui.job.is_none());
    assert!(second.curl_ui.response.is_none());
    assert!(second.fields[VARIABLES].value.contains("base_url"));
    let first = restored.switch(second, C::SelectRequest(0));
    assert_eq!(first.fields[3].value, "saved-token");
    assert!(first.save);
    assert_eq!(first.curl_ui.tab, 3);
    assert_eq!(first.curl_ui.split_ratio, 0.63);
    restored.park(first);
}

#[test]
fn autosave_ignores_cursor_moves_and_cannot_overwrite_corrupt_saved_tabs() {
    let root = Root::new();
    let mut client = ApiClient::load(Some(root.0.clone()));
    let mut dialog = client.take_active();
    dialog.curl_ui.editors[1].paste(&mut dialog.fields[1].value, "https://example.test", false);
    client.save(Some(&dialog), true).unwrap();
    let modified = std::fs::metadata(root.0.join("api-client.json"))
        .unwrap()
        .modified()
        .unwrap();
    for at in 0..10 {
        dialog.curl_ui.editors[1].move_to(&dialog.fields[1].value, at, false);
        assert!(client.save(Some(&dialog), false).unwrap().is_none());
    }
    assert_eq!(
        std::fs::metadata(root.0.join("api-client.json"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    client.park(dialog);
    drop(client);
    std::fs::write(
        root.0.join("api-client.json"),
        b"invalid existing workspace",
    )
    .unwrap();
    let mut broken = ApiClient::load(Some(root.0.clone()));
    assert!(broken.error.is_some());
    broken.save(None, true).unwrap();
    assert_eq!(
        std::fs::read(root.0.join("api-client.json")).unwrap(),
        b"invalid existing workspace"
    );
}

#[test]
fn temporary_clients_keep_tabs_in_memory_and_limit_tab_count() {
    let mut client = ApiClient::load(None);
    let mut dialog = client.take_active();
    for _ in 0..MAX_TABS + 2 {
        dialog = client.switch(dialog, C::NewRequest);
    }
    assert_eq!(client.tabs.len(), MAX_TABS);
    assert!(client.storage.is_none());
    client.park(dialog);
    assert!(client.save(None, true).unwrap().is_none());
    let dialog = client.take_active();
    assert_eq!(dialog.curl_ui.autosave, "Temporary session");
}
