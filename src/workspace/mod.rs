pub mod discovery;
pub mod launch;

use crate::session::SessionId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(Uuid);
impl TabId {
    pub const NONE: Self = Self(Uuid::nil());
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub session: SessionId,
    pub name: Option<String>,
    pub pinned: bool,
    pub color: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub detached: Vec<Tab>,
    #[serde(default)]
    pub recently_closed: Vec<Tab>,
    pub active: TabId,
    #[serde(default)]
    pub named: Vec<NamedWorkspace>,
    #[serde(default)]
    pub current: Option<Uuid>,
}

impl Workspace {
    pub fn new(session: SessionId) -> Self {
        let tab = Tab::new(session);
        Self {
            named: Vec::new(),
            current: None,
            active: tab.id,
            tabs: vec![tab],
            detached: Vec::new(),
            recently_closed: Vec::new(),
        }
    }
    pub fn active_index(&self) -> usize {
        self.tabs
            .iter()
            .position(|t| t.id == self.active)
            .unwrap_or(0)
    }
    pub fn active(&self) -> &Tab {
        &self.tabs[self.active_index()]
    }
    pub fn add(&mut self, session: SessionId) {
        let tab = Tab::new(session);
        self.active = tab.id;
        self.tabs.push(tab);
    }
    pub fn reorder(&mut self, id: TabId, target: usize) {
        let Some(from) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let pinned = self.tabs.iter().filter(|t| t.pinned).count();
        let target = if self.tabs[from].pinned {
            target.min(pinned.saturating_sub(1))
        } else {
            target.max(pinned).min(self.tabs.len() - 1)
        };
        let tab = self.tabs.remove(from);
        self.tabs.insert(target, tab);
    }
    pub fn toggle_pin(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs[index].pinned = !self.tabs[index].pinned;
        self.tabs.sort_by_key(|t| !t.pinned);
    }
    pub fn close(&mut self, ids: &[TabId]) -> Vec<SessionId> {
        let previous = self.active_index();
        let mut removed = Vec::new();
        self.tabs.retain(|tab| {
            if ids.contains(&tab.id) {
                removed.push(tab.session);
                false
            } else {
                true
            }
        });
        if !self.tabs.iter().any(|t| t.id == self.active)
            && let Some(tab) = self
                .tabs
                .get(previous.min(self.tabs.len().saturating_sub(1)))
        {
            self.active = tab.id;
        }
        removed
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NamedWorkspace {
    pub id: Uuid,
    pub name: String,
    pub tabs: Vec<Tab>,
    pub active: TabId,
    pub favorite: bool,
    pub last_opened: u64,
    #[serde(default)]
    pub startup_command: Option<String>,
}
impl Workspace {
    pub fn sync_current(&mut self) {
        if let Some(saved) = self.named.iter_mut().find(|w| Some(w.id) == self.current) {
            saved.tabs = self.tabs.clone();
            saved.active = self.active;
        }
    }
    pub fn save_named(&mut self, name: &str) -> anyhow::Result<Uuid> {
        let name = name.trim();
        anyhow::ensure!(!self.tabs.is_empty(), "Cannot save an empty workspace");
        anyhow::ensure!(
            !name.is_empty() && name.chars().count() <= 128,
            "Workspace names need 1 to 128 characters"
        );
        anyhow::ensure!(
            !self.named.iter().any(|w| w.name.eq_ignore_ascii_case(name)),
            "Workspace name already exists"
        );
        self.sync_current();
        let id = Uuid::new_v4();
        self.named.push(NamedWorkspace {
            id,
            name: name.into(),
            tabs: self.tabs.clone(),
            active: self.active,
            favorite: false,
            last_opened: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            startup_command: None,
        });
        self.current = Some(id);
        Ok(id)
    }
    pub fn switch_named(&mut self, id: Uuid) -> anyhow::Result<()> {
        self.sync_current();
        let saved = self
            .named
            .iter_mut()
            .find(|w| w.id == id)
            .ok_or_else(|| anyhow::anyhow!("Workspace no longer exists"))?;
        anyhow::ensure!(!saved.tabs.is_empty(), "Workspace has no tabs");
        saved.last_opened = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.tabs = saved.tabs.clone();
        self.active = saved.active;
        self.current = Some(id);
        Ok(())
    }
    pub fn rename_named(&mut self, id: Uuid, name: &str) -> anyhow::Result<()> {
        let name = name.trim();
        anyhow::ensure!(
            !name.is_empty() && name.chars().count() <= 128,
            "Workspace names need 1 to 128 characters"
        );
        anyhow::ensure!(
            !self
                .named
                .iter()
                .any(|w| w.id != id && w.name.eq_ignore_ascii_case(name)),
            "Workspace name already exists"
        );
        self.named
            .iter_mut()
            .find(|w| w.id == id)
            .ok_or_else(|| anyhow::anyhow!("Workspace no longer exists"))?
            .name = name.into();
        Ok(())
    }
    pub fn delete_named(&mut self, id: Uuid) {
        self.named.retain(|w| w.id != id);
        if self.current == Some(id) {
            self.current = None;
        }
    }
}

impl Tab {
    fn new(session: SessionId) -> Self {
        Self {
            id: TabId(Uuid::new_v4()),
            session,
            name: None,
            pinned: false,
            color: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_workspaces_preserve_layout_sessions_and_validate_names() {
        let mut workspace = Workspace::new(SessionId::new());
        workspace.tabs[0].name = Some("API".into());
        workspace.tabs[0].color = 3;
        let first_session = workspace.tabs[0].session;
        let a = workspace.save_named("Backend").unwrap();
        assert!(workspace.save_named("backend").is_err());
        assert!(workspace.save_named("  ").is_err());
        workspace.add(SessionId::new());
        let b = workspace.save_named("Full stack").unwrap();
        workspace.switch_named(a).unwrap();
        assert_eq!(workspace.tabs.len(), 2); // last edits were synced before save-as
        workspace.tabs.pop();
        workspace.switch_named(b).unwrap();
        assert_eq!(workspace.tabs.len(), 2);
        workspace.switch_named(a).unwrap();
        assert_eq!(workspace.tabs.len(), 1);
        assert_eq!(workspace.tabs[0].session, first_session);
        assert_eq!(workspace.tabs[0].name.as_deref(), Some("API"));
        assert_eq!(workspace.tabs[0].color, 3);
        assert!(workspace.rename_named(a, "Full stack").is_err());
        workspace.rename_named(a, "API only").unwrap();
        let json = serde_json::to_value(&workspace).unwrap();
        let restored: Workspace = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.named.len(), 2);
        assert_eq!(restored.current, Some(a));
        let mut legacy = json;
        legacy.as_object_mut().unwrap().remove("named");
        legacy.as_object_mut().unwrap().remove("current");
        assert!(
            serde_json::from_value::<Workspace>(legacy)
                .unwrap()
                .named
                .is_empty()
        );
        workspace.delete_named(a);
        assert_eq!(workspace.current, None);
        assert_eq!(workspace.tabs[0].session, first_session);
    }
    #[test]
    fn identities_survive_reorder_serialization_and_closing_neighbors() {
        let mut workspace = Workspace::new(SessionId::new());
        let first = workspace.active().clone();
        workspace.add(SessionId::new());
        let second = workspace.active().clone();
        workspace.add(SessionId::new());
        workspace.toggle_pin(first.id);
        workspace.reorder(second.id, 0);
        assert_eq!(workspace.tabs[0].id, first.id);
        workspace.reorder(second.id, 2);
        workspace.active = second.id;
        let json = serde_json::to_string(&workspace).unwrap();
        let mut restored: Workspace = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.active().session, second.session);
        assert_ne!(
            serde_json::to_string(&second.id).unwrap(),
            serde_json::to_string(&second.session).unwrap()
        );
        restored.close(&[first.id]);
        assert_eq!(restored.active, second.id);
        restored.close(&[second.id]);
        assert_eq!(restored.tabs.len(), 1);
        assert_eq!(restored.active, restored.tabs[0].id);
    }
}
