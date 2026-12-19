//! Wire contract shared by the desktop and the normal-user session host.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io::{self, Read, Write};
use uuid::Uuid;

pub const VERSION: u32 = 4;
pub const MAX_FRAME: usize = 32 * 1024 * 1024;
pub const MAX_INPUT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionId(Uuid);
impl SessionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}
impl Default for SessionId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClosePolicy {
    #[default]
    Ask,
    Keep,
    Terminate,
    Pinned,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClosePreferences {
    pub window: ClosePolicy,
    pub tabs: ClosePolicy,
    pub pinned_tabs: ClosePolicy,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Hello {
        version: u32,
    },
    Workspace,
    Settings,
    SetSettings(Value),
    StorageUsage,
    CleanupStorage,
    Diagnostics,
    ExportDiagnostics(Value),
    Archives,
    History {
        session: Option<SessionId>,
        operation: HistoryOperation,
    },
    DeleteArchive(SessionId),
    ClosePreferences,
    SetClosePreferences(ClosePreferences),
    SaveWorkspace(Value),
    Create {
        id: SessionId,
        profile: Value,
        cols: u16,
        rows: u16,
    },
    Watch {
        id: SessionId,
        profile: Value,
        cols: u16,
        rows: u16,
    },
    Attach(SessionId),
    Detach(SessionId),
    Terminate {
        id: SessionId,
        force: bool,
    },
    BroadcastInput {
        id: SessionId,
        directory: String,
        bytes: Vec<u8>,
    },
    Input {
        id: SessionId,
        bytes: Vec<u8>,
    },
    Resize {
        id: SessionId,
        cols: u16,
        rows: u16,
    },
    Poll {
        known: Vec<(SessionId, u64)>,
    },
    List,
    Close {
        preserve: Vec<SessionId>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum HistoryOperation {
    Export,
    DeleteAll,
    DeleteOutput,
    DeleteCommands,
    DeleteCommand(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchiveInfo {
    pub id: SessionId,
    pub name: String,
    pub closed_at: i64,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StorageUsage {
    pub database_bytes: u64,
    pub sessions_bytes: u64,
    pub archives_bytes: u64,
    pub other_bytes: u64,
    pub total_bytes: u64,
    pub skipped_links: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diagnostics {
    pub host: Uuid,
    pub protocol: u32,
    pub sessions: usize,
    pub live_sessions: usize,
    pub clients: usize,
    pub persistence_failed: bool,
    pub data_dir: String,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Envelope {
    /// Retried lifecycle requests retain their ID; input is never retried.
    pub id: Uuid,
    pub request: Request,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: SessionId,
    pub profile: Value,
    pub title: String,
    pub directory: Option<String>,
    pub status: String,
    pub process_id: Option<u32>,
    pub output_bytes: u64,
    pub detached: bool,
    pub created_at: u64,
    pub detached_at: Option<u64>,
    pub last_activity_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Update {
    pub info: SessionInfo,
    pub sequence: u64,
    pub base: Option<u64>,
    /// Snapshot metadata. For deltas, lines are replaced by changed row pairs.
    pub screen: Value,
    pub rows: Vec<(usize, Value)>,
    pub history: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Response {
    Hello {
        version: u32,
        host: Uuid,
    },
    Ok,
    Workspace(Option<Value>),
    Settings(Value),
    StorageUsage(StorageUsage),
    Diagnostics(Diagnostics),
    Archives(Vec<ArchiveInfo>),
    Maintenance(String),
    ClosePreferences(ClosePreferences),
    Sessions(Vec<SessionInfo>),
    Updates {
        updates: Vec<Update>,
        warning: Option<String>,
    },
    Error(String),
}

pub fn write_frame(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame exceeds limit",
        ));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    reader.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if size == 0 || size > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid IPC frame size",
        ));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// Apply only contiguous deltas; a missing base requires a new snapshot.
pub fn apply_update(current: &mut Option<(u64, Value)>, update: &Update) -> bool {
    apply_update_mut(current, &mut update.clone())
}

/// Consume screen payloads instead of cloning full scrollback at the desktop boundary.
pub fn apply_update_mut(current: &mut Option<(u64, Value)>, update: &mut Update) -> bool {
    if let Some(base) = update.base {
        let Some((sequence, screen)) = current else {
            return false;
        };
        if *sequence != base || update.sequence <= base {
            return false;
        }
        let Some(lines) = screen.get_mut("lines").and_then(Value::as_array_mut) else {
            return false;
        };
        if update.rows.iter().any(|(index, _)| *index >= lines.len()) {
            return false;
        }
        for (index, row) in update.rows.drain(..) {
            lines[index] = row;
        }
        let lines = screen["lines"].take();
        *screen = std::mem::take(&mut update.screen);
        screen["lines"] = lines;
        *sequence = update.sequence;
    } else {
        *current = Some((update.sequence, std::mem::take(&mut update.screen)));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_rejects_oversize_truncation_and_invalid_json() {
        assert!(read_frame::<Response>(&mut &(u32::MAX.to_le_bytes())[..]).is_err());
        assert!(read_frame::<Response>(&mut &[5, 0, 0, 0, b'{'][..]).is_err());
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Response::Ok).unwrap();
        assert!(matches!(
            read_frame::<Response>(&mut &bytes[..]).unwrap(),
            Response::Ok
        ));
    }
    #[test]
    fn delta_requires_exact_base_and_can_recover_with_snapshot() {
        let info = SessionInfo {
            id: SessionId::new(),
            profile: Value::Null,
            title: String::new(),
            directory: None,
            status: "Running".into(),
            process_id: None,
            output_bytes: 0,
            detached: false,
            created_at: 0,
            detached_at: None,
            last_activity_at: 0,
        };
        let mut update = Update {
            info,
            sequence: 3,
            base: Some(2),
            screen: serde_json::json!({}),
            rows: vec![(0, serde_json::json!(["new"]))],
            history: vec![],
        };
        let mut current = Some((1, serde_json::json!({"lines": [["old"]]})));
        assert!(!apply_update(&mut current, &update));
        update.base = None;
        update.screen = serde_json::json!({"lines": [["new"]]});
        assert!(apply_update(&mut current, &update));
        update.base = Some(2);
        assert!(!apply_update(&mut current, &update));
    }
}

/// Separate desktop activation channel; session-host ownership stays exclusive.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesktopRequest {
    pub version: u32,
    pub launch: Value,
}
#[cfg(test)]
mod desktop_tests {
    use super::*;
    #[test]
    fn activation_roundtrip() {
        let request = DesktopRequest {
            version: VERSION,
            launch: serde_json::json!({"directory":"C:\\My Projects", "children":true}),
        };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &request).unwrap();
        let result: DesktopRequest = read_frame(&mut bytes.as_slice()).unwrap();
        assert_eq!(result.version, VERSION);
        assert_eq!(result.launch, request.launch);
        assert!(read_frame::<DesktopRequest>(&mut b"\x00\x00\x00\x00".as_slice()).is_err());
    }
}
