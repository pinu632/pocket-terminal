//! Expand named placeholders without confusing JSON arrays with variables.
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

fn name(text: &str) -> bool {
    let mut bytes = text.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// URL placeholders, excluding escaped brackets, IPv6 addresses and literals.
pub fn url_tokens(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('[').map(|i| at + i) {
        if text.as_bytes().get(start + 1) == Some(&b'[') {
            at = text[start + 2..]
                .find("]]")
                .map_or(text.len(), |i| start + 2 + i + 2);
        } else if let Some(end) = text[start + 1..].find(']').map(|i| start + 1 + i) {
            let key = &text[start + 1..end];
            if name(key) && !matches!(key, "true" | "false" | "null") {
                tokens.push(start..end + 1);
            }
            at = end + 1;
        } else {
            break;
        }
    }
    tokens
}

pub fn resolve_fields(fields: &[String], variables: &str) -> Result<Vec<String>> {
    let values: BTreeMap<String, Value> = serde_json::from_str(variables)
        .map_err(|e| anyhow::anyhow!("Variables must be a JSON object: {e}"))?;
    for (key, value) in &values {
        ensure!(
            name(key),
            "Invalid variable name: {key}. Use letters, digits, _, - or . and start with a letter or _."
        );
        ensure!(
            !matches!(key.as_str(), "true" | "false" | "null"),
            "Variable name {key} is reserved for JSON literals"
        );
        ensure!(
            !value.is_array() && !value.is_object(),
            "Variable {key} must be a string, number, boolean or null"
        );
    }
    fields
        .iter()
        .take(super::FIELDS.len())
        .enumerate()
        .map(|(i, text)| {
            let json = matches!(i, 6 | 12)
                || (i == 8
                    && fields
                        .get(7)
                        .is_some_and(|mode| matches!(mode.as_str(), "json" | "multipart")));
            expand(text, &values, &mut Vec::new(), json)
        })
        .collect()
}

fn value(key: &str, values: &BTreeMap<String, Value>, stack: &mut Vec<String>) -> Result<Value> {
    ensure!(
        !stack.iter().any(|k| k == key),
        "Circular variable reference involving [{key}]"
    );
    ensure!(
        stack.len() < 32,
        "Variable references are nested too deeply"
    );
    let value = values
        .get(key)
        .ok_or_else(|| anyhow::anyhow!("Undefined variable [{key}]. Add it in Variables."))?;
    if let Value::String(text) = value {
        stack.push(key.to_string());
        let result = expand(text, values, stack, false);
        stack.pop();
        Ok(Value::String(result?))
    } else {
        Ok(value.clone())
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn expand(
    text: &str,
    values: &BTreeMap<String, Value>,
    stack: &mut Vec<String>,
    json: bool,
) -> Result<String> {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut i = 0;
    let mut quoted = false;
    let mut escaped = false;
    while i < bytes.len() {
        if bytes[i] == b'['
            && (!json
                || quoted
                || bytes
                    .get(i + 1)
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_'))
        {
            let literal = bytes.get(i + 1) == Some(&b'[');
            let start = i + if literal { 2 } else { 1 };
            if let Some(end) = text[start..].find(']').map(|n| start + n) {
                let key = &text[start..end];
                if name(key) && !(json && !quoted && matches!(key, "true" | "false" | "null")) {
                    if literal && bytes.get(end + 1) == Some(&b']') {
                        output.push('[');
                        output.push_str(key);
                        output.push(']');
                        i = end + 2;
                        continue;
                    }
                    if !literal {
                        let resolved = value(key, values, stack)?;
                        let replacement = if json && !quoted {
                            serde_json::to_string(&resolved)?
                        } else if json {
                            let encoded = serde_json::to_string(&plain(&resolved))?;
                            encoded[1..encoded.len() - 1].to_string()
                        } else {
                            plain(&resolved)
                        };
                        output.push_str(&replacement);
                        ensure!(
                            output.len() <= super::super::ui::editor::LIMIT,
                            "Expanded field exceeds 64 KiB"
                        );
                        i = end + 1;
                        escaped = false;
                        continue;
                    }
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        output.push(ch);
        if json {
            if escaped {
                escaped = false;
            } else if quoted && ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = !quoted;
            }
        }
        i += ch.len_utf8();
    }
    if output.len() > super::super::ui::editor::LIMIT {
        bail!("Expanded field exceeds 64 KiB");
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fields() -> Vec<String> {
        super::super::FIELDS
            .iter()
            .map(|(_, v)| v.to_string())
            .collect()
    }

    #[test]
    fn variables_resolve_nested_urls_and_json_without_breaking_arrays_or_escaping() {
        let mut fields = fields();
        fields[1] = "[api]/posts".into();
        fields[7] = "json".into();
        fields[8] =
            r#"{"id":[user_id],"name":"[title]","flags":[true],"rows":[[1]],"nil":[null]}"#.into();
        fields[6] = r#"{"Authorization":"Bearer [token]"}"#.into();
        let values = r#"{"host":"https://example.test","api":"[host]/v1","user_id":42,"title":"Say \"hi\"\nNext","token":"abc"}"#;
        let result = resolve_fields(&fields, values).unwrap();
        assert_eq!(result[1], "https://example.test/v1/posts");
        let json: Value = serde_json::from_str(&result[8]).unwrap();
        assert_eq!(json["id"], 42);
        assert_eq!(json["name"], "Say \"hi\"\nNext");
        assert_eq!(json["flags"], serde_json::json!([true]));
        assert_eq!(json["rows"], serde_json::json!([[1]]));
        assert_eq!(json["nil"], serde_json::json!([null]));
        assert!(result[6].contains("Bearer abc"));
    }

    #[test]
    fn variables_report_missing_cycles_and_invalid_maps_and_allow_literal_brackets() {
        let mut fields = fields();
        fields[1] = "[missing]/posts".into();
        assert!(
            resolve_fields(&fields, "{}")
                .unwrap_err()
                .to_string()
                .contains("Undefined variable")
        );
        fields[1] = "[a]".into();
        assert!(
            resolve_fields(&fields, r#"{"a":"[b]","b":"[a]"}"#)
                .unwrap_err()
                .to_string()
                .contains("Circular")
        );
        fields[1] = "[[literal]]".into();
        assert_eq!(resolve_fields(&fields, "{}").unwrap()[1], "[literal]");
        for invalid in ["[]", r#"{"nested":{}}"#, r#"{"bad name":"x"}"#] {
            assert!(resolve_fields(&fields, invalid).is_err());
        }
    }
}
