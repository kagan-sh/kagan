use std::collections::BTreeMap;

use gpui::App;
use kg_domain::OpError;
use kg_protocol::HostId;

use super::HostClient;
use super::remote::{RemoteConfig, RemoteHostClient, RemoteTarget};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EndpointKind {
    Local,
    Lan,
    Tailscale,
    Relay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEndpoint {
    pub kind: EndpointKind,
    pub target: RemoteTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostBookmark {
    pub host_id: HostId,
    pub alias: String,
    pub endpoints: Vec<HostEndpoint>,
}

impl HostBookmark {
    pub fn ordered_endpoints(&self) -> Vec<&HostEndpoint> {
        let mut ordered: Vec<&HostEndpoint> = self.endpoints.iter().collect();
        ordered.sort_by_key(|endpoint| endpoint.kind);
        ordered
    }

    pub fn connect(&self, config: &RemoteConfig) -> Result<RemoteHostClient, OpError> {
        let mut last_error = None;
        for endpoint in self.ordered_endpoints() {
            match RemoteHostClient::connect_with_config(endpoint.target.clone(), config.clone()) {
                Ok(client) => return Ok(client),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error
            .unwrap_or_else(|| OpError::Invalid("the host bookmark has no endpoints".into())))
    }
}

#[derive(Debug)]
pub struct HostRegistry {
    pub local: HostClient,
    pub remotes: BTreeMap<HostId, HostClient>,
    bookmarks: BTreeMap<HostId, HostBookmark>,
    active: Option<HostId>,
}

impl HostRegistry {
    #[must_use]
    pub fn new(local: HostClient) -> Self {
        Self {
            local,
            remotes: BTreeMap::new(),
            bookmarks: BTreeMap::new(),
            active: None,
        }
    }

    pub fn add_bookmark(&mut self, bookmark: HostBookmark) {
        self.bookmarks.insert(bookmark.host_id, bookmark);
    }

    pub fn remove_bookmark(&mut self, host_id: &HostId) -> Option<HostBookmark> {
        self.remotes.remove(host_id);
        if self.active.as_ref() == Some(host_id) {
            self.active = None;
        }
        self.bookmarks.remove(host_id)
    }

    #[must_use]
    pub fn bookmarks(&self) -> Vec<&HostBookmark> {
        self.bookmarks.values().collect()
    }

    pub fn add_remote(&mut self, host_id: HostId, client: HostClient) {
        self.remotes.insert(host_id, client);
    }

    pub fn connect_bookmark(
        &mut self,
        bookmark: HostBookmark,
        config: &RemoteConfig,
        cx: &mut App,
    ) -> Result<HostId, OpError> {
        let host_id = bookmark.host_id;
        let remote = bookmark.connect(config)?;
        let client = HostClient::from_remote(remote, cx);
        self.bookmarks.insert(host_id, bookmark);
        self.remotes.insert(host_id, client);
        self.active = Some(host_id);
        Ok(host_id)
    }

    pub fn select(&mut self, host_id: Option<&HostId>) -> Result<(), OpError> {
        if let Some(id) = host_id
            && !self.remotes.contains_key(id)
        {
            return Err(OpError::NotFound(format!("host {id} is not connected")));
        }
        self.active = host_id.copied();
        Ok(())
    }

    #[must_use]
    pub fn active_host_id(&self) -> Option<&HostId> {
        self.active.as_ref()
    }

    #[must_use]
    pub fn active_client(&self) -> &HostClient {
        self.active
            .as_ref()
            .and_then(|id| self.remotes.get(id))
            .unwrap_or(&self.local)
    }

    #[must_use]
    pub fn lookup(&self, host_id: &HostId) -> Option<&HostClient> {
        self.remotes.get(host_id)
    }

    #[must_use]
    pub fn lookup_alias(&self, alias: &str) -> Option<&HostClient> {
        self.bookmarks
            .values()
            .find(|bookmark| bookmark.alias == alias)
            .and_then(|bookmark| self.remotes.get(&bookmark.host_id))
    }

    #[must_use]
    pub fn find(&self, query: &str) -> Option<&HostClient> {
        match query.parse::<HostId>() {
            Ok(host_id) => self.lookup(&host_id),
            Err(_) => self.lookup_alias(query),
        }
    }
}
