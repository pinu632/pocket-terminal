use super::{SavedSession, SavedWorkspace};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub(super) struct Database(pub Connection);
impl Database {
    pub fn open(root: &Path) -> Result<Self> {
        let connection = Connection::open(root.join("pocket-terminal.db"))?;
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        connection.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;",
        )?;
        let version: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            version <= 2,
            "Database was created by a newer PocketTerminal version"
        );
        if version == 0 {
            connection.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE sessions(id TEXT PRIMARY KEY, metadata TEXT NOT NULL, closed_at INTEGER);
                CREATE TABLE workspaces(id INTEGER PRIMARY KEY CHECK(id=1), layout TEXT NOT NULL);
                CREATE TABLE tabs(id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id),
                    workspace_id INTEGER NOT NULL REFERENCES workspaces(id), position INTEGER NOT NULL,
                    is_open INTEGER NOT NULL CHECK(is_open IN(0,1)), metadata TEXT NOT NULL);
                CREATE INDEX open_tabs ON tabs(is_open,position);
                CREATE TABLE commands(id INTEGER PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id),
                    command TEXT NOT NULL, directory TEXT, executed_at INTEGER NOT NULL,
                    completed_at INTEGER, exit_code INTEGER, UNIQUE(session_id,executed_at,command));
                CREATE INDEX command_session ON commands(session_id,id);
                PRAGMA user_version=1; COMMIT;")?;
        }
        if version <= 1 {
            connection.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE commands_v2(id INTEGER PRIMARY KEY,session_id TEXT NOT NULL REFERENCES sessions(id),
                    command TEXT NOT NULL,directory TEXT,observed_at INTEGER NOT NULL,executed_at INTEGER,
                    completed_at INTEGER,exit_code INTEGER,duration_ms INTEGER,UNIQUE(session_id,observed_at,command));
                INSERT INTO commands_v2(id,session_id,command,directory,observed_at)
                    SELECT id,session_id,command,directory,executed_at FROM commands;
                DROP TABLE commands;
                ALTER TABLE commands_v2 RENAME TO commands;
                CREATE INDEX command_session ON commands(session_id,id);
                ALTER TABLE sessions ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE sessions ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE sessions ADD COLUMN recovery_state TEXT NOT NULL DEFAULT 'RESTORABLE';
                CREATE TABLE checkpoints(session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                    version INTEGER NOT NULL,sequence INTEGER NOT NULL,rows INTEGER NOT NULL,columns INTEGER NOT NULL,
                    bytes INTEGER NOT NULL,checksum INTEGER NOT NULL,created_at INTEGER NOT NULL);
                PRAGMA user_version=2; COMMIT;")?;
        }
        Ok(Self(connection))
    }
    pub fn load(&self) -> Result<Option<SavedWorkspace>> {
        let layout: Option<String> = self
            .0
            .query_row("SELECT layout FROM workspaces WHERE id=1", [], |r| r.get(0))
            .optional()?;
        let Some(layout) = layout else {
            return Ok(None);
        };
        let (workspace, window): (crate::workspace::Workspace, Option<super::WindowState>) =
            serde_json::from_str(&layout)?;
        let mut sessions = std::collections::HashMap::new();
        for tab in workspace
            .tabs
            .iter()
            .chain(&workspace.detached)
            .chain(&workspace.recently_closed)
            .chain(workspace.named.iter().flat_map(|w| &w.tabs))
        {
            let metadata: String = self.0.query_row(
                "SELECT metadata FROM sessions WHERE id=?1 AND closed_at IS NULL",
                [super::key(tab.session)],
                |r| r.get(0),
            )?;
            let session: SavedSession = serde_json::from_str(&metadata)?;
            ensure!(
                !session.profile.private,
                "Private session found in persistent workspace"
            );
            sessions.insert(tab.session, session);
        }
        Ok(Some(SavedWorkspace {
            workspace,
            sessions,
            window,
        }))
    }
    pub fn save(&mut self, image: &SavedWorkspace) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("INSERT INTO workspaces(id,layout) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET layout=excluded.layout",
            [serde_json::to_string(&(&image.workspace,&image.window))?])?;
        tx.execute("UPDATE tabs SET is_open=0", [])?;
        tx.execute(
            "UPDATE sessions SET closed_at=COALESCE(closed_at,?1)",
            [super::now()],
        )?;
        for (position, tab) in image
            .workspace
            .tabs
            .iter()
            .chain(&image.workspace.detached)
            .chain(&image.workspace.recently_closed)
            .chain(image.workspace.named.iter().flat_map(|w| &w.tabs))
            .enumerate()
        {
            let session = &image.sessions[&tab.session];
            ensure!(!session.profile.private, "Private sessions cannot be saved");
            tx.execute(
                "INSERT INTO sessions(id,metadata,closed_at,created_at,updated_at) VALUES(?1,?2,NULL,?3,?3)
                ON CONFLICT(id) DO UPDATE SET metadata=excluded.metadata,closed_at=NULL,updated_at=excluded.updated_at",
                params![super::key(tab.session), serde_json::to_string(session)?,super::now()],
            )?;
            tx.execute("INSERT INTO tabs(id,session_id,workspace_id,position,is_open,metadata) VALUES(?1,?2,1,?3,1,?4)
                ON CONFLICT(id) DO UPDATE SET position=excluded.position,is_open=1,metadata=excluded.metadata",
                params![serde_json::to_string(&tab.id)?,super::key(tab.session),position,serde_json::to_string(tab)?])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn command(
        &self,
        id: crate::session::SessionId,
        command: &str,
        directory: Option<&str>,
        timestamp: i64,
        limit: usize,
    ) -> Result<()> {
        self.0.execute("INSERT OR IGNORE INTO commands(session_id,command,directory,observed_at) VALUES(?1,?2,?3,?4)",
            params![super::key(id),command,directory,timestamp])?;
        self.0.execute(
            "DELETE FROM commands WHERE session_id=?1 AND id NOT IN
            (SELECT id FROM commands WHERE session_id=?1 ORDER BY id DESC LIMIT ?2)",
            params![super::key(id), limit],
        )?;
        Ok(())
    }
    pub fn history(&self, id: crate::session::SessionId, limit: usize) -> Result<Vec<String>> {
        let mut statement = self.0.prepare("SELECT command FROM (SELECT id,command FROM commands WHERE session_id=?1 ORDER BY id DESC LIMIT ?2) ORDER BY id")?;
        Ok(statement
            .query_map(params![super::key(id), limit], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
}
