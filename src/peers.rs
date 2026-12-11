use std::collections::HashMap;
use iroh::EndpointId;
use serde::{Deserialize, Serialize};

const PEERS_FILE: &str = "peers.json";

#[derive(Default, Serialize, Deserialize)]
pub struct Peers {
    peers: HashMap<String, EndpointId>,
}

impl Peers {
    pub fn load() -> anyhow::Result<Self> {
        match std::fs::read_to_string(PEERS_FILE) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let tmp = format!("{PEERS_FILE}.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, PEERS_FILE)?;
        Ok(())
    }

    pub fn add(&mut self, name: String, id: EndpointId) {
        self.peers.retain(|_, v| *v != id);
        self.peers.insert(name, id);
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.peers.remove(name).is_some()
    }

    pub fn resolve(&self, name_or_id: &str) -> anyhow::Result<EndpointId> {
        if let Some(id) = self.peers.get(name_or_id) {
            return Ok(*id);
        }
        name_or_id
            .parse()
            .map_err(|_| anyhow::anyhow!("'{name_or_id}' is neither a saved device nor a valid id"))
    }

    pub fn name_of(&self, id: &EndpointId) -> Option<&str> {
        self.peers.iter().find(|(_, v)| *v == id).map(|(k, _)| k.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &EndpointId)> {
        self.peers.iter()
    }
}