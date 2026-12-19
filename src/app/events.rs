use crate::session::{SessionEvent, SessionId};
pub(crate) enum AppEvent {
    #[cfg(windows)]
    WorkspaceSaved(uuid::Uuid, Vec<u8>, Result<(), String>),
    CurlFile(uuid::Uuid, Result<Option<String>, String>),
    CurlResponse(uuid::Uuid, Result<crate::curl::CurlResponse, String>),
    Broadcast(uuid::Uuid, SessionId, String),
    Launch(crate::workspace::launch::LaunchRequest),
    Discovery(
        uuid::Uuid,
        Result<crate::workspace::discovery::Discovery, String>,
    ),
    Maintenance(
        uuid::Uuid,
        Result<pocket_terminal_protocol::Response, String>,
    ),
    Session(SessionId, uuid::Uuid, SessionEvent),
    Storage(crate::persistence::StorageEvent),
    Output(SessionId, uuid::Uuid, Vec<u8>, crate::session::flow::Permit),
}
