use super::table::*;
use serde_json::{Value, json};

#[test]
fn repeated_pairs_and_original_types_survive_edits_and_disabled_rows_stay_out_of_json() {
    let mut table = Table::default();
    table
        .import(r#"{"tag":["one","two"],"limit":10,"active":true}"#)
        .unwrap();
    let tag = table
        .rows
        .iter_mut()
        .find(|row| row.value == "one")
        .unwrap();
    tag.description = "first tag".into();
    tag.enabled = false;
    let values: Value = serde_json::from_str(&table.json().unwrap()).unwrap();
    assert_eq!(values, json!({"tag":"two", "limit":10, "active":true}));
    table.import(&values.to_string()).unwrap();
    let disabled = table.rows.iter().find(|row| !row.enabled).unwrap();
    assert_eq!(disabled.description, "first tag");
    assert_eq!(disabled.value, "one");
    let tag = table.rows.iter_mut().find(|row| !row.enabled).unwrap();
    tag.enabled = true;
    assert_eq!(
        serde_json::from_str::<Value>(&table.json().unwrap()).unwrap()["tag"],
        json!(["two", "one"])
    );
    let before = table.rows.clone();
    assert!(table.import("{bad").is_err());
    assert_eq!(table.rows, before);
    assert!(table.import(r#"{"nested":{}}"#).is_err());
    assert_eq!(table.rows, before);
}

#[test]
fn header_suggestions_filter_names_and_values_without_restricting_custom_headers() {
    assert_eq!(suggestions("", 0, "content-t"), vec!["Content-Type"]);
    assert!(suggestions("", 0, "x-api").contains(&"X-API-Key".into()));
    assert!(suggestions("CONTENT-TYPE", 1, "json").contains(&"application/json".into()));
    assert_eq!(
        suggestions("Authorization", 1, "bear"),
        vec!["Bearer [token]"]
    );
    assert!(suggestions("X-Custom-Thing", 1, "anything").is_empty());
    assert!(!suggestions("Accept", 1, "").contains(&"Bearer [token]".into()));
    for table in 0..2 {
        for row in 0..MAX_ROWS {
            for column in 0..3 {
                assert_eq!(
                    position(cell(table, row, column)),
                    Some((table, row, column))
                );
            }
        }
    }
}
