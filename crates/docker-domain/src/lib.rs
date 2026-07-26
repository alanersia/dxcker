use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

pub const COMPOSE_PROJECT_LABEL: &str = "com.docker.compose.project";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerState {
    Created,
    Running,
    Paused,
    Restarting,
    Removing,
    Exited,
    Dead,
    #[default]
    Unknown,
}

impl ContainerState {
    pub fn parse(value: &str) -> Self {
        match value {
            "created" => Self::Created,
            "running" => Self::Running,
            "paused" => Self::Paused,
            "restarting" => Self::Restarting,
            "removing" => Self::Removing,
            "exited" => Self::Exited,
            "dead" => Self::Dead,
            _ => Self::Unknown,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Restarting)
    }
}

impl fmt::Display for ContainerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", format!("{self:?}").to_lowercase())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthStatus {
    Healthy,
    Unhealthy,
    Starting,
    None,
    #[default]
    Unknown,
}

impl HealthStatus {
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("healthy") => Self::Healthy,
            Some("unhealthy") => Self::Unhealthy,
            Some("starting") => Self::Starting,
            None => Self::None,
            _ => Self::Unknown,
        }
    }
}

impl fmt::Display for HealthStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", format!("{self:?}").to_lowercase())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceUsage {
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    pub memory_limit: u64,
    pub network_rx: u64,
    pub network_tx: u64,
    pub block_read: u64,
    pub block_write: u64,
    pub pids: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub private_port: u16,
    pub public_port: Option<u16>,
    pub ip: Option<String>,
    pub protocol: String,
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.public_port {
            Some(public) => write!(
                f,
                "{}:{}→{}/{}",
                self.ip.as_deref().unwrap_or("0.0.0.0"),
                public,
                self.private_port,
                self.protocol
            ),
            None => write!(f, "{}/{}", self.private_port, self.protocol),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub project: String,
    pub image: String,
    pub state: ContainerState,
    pub health: HealthStatus,
    pub status: String,
    pub created_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub restart_count: u64,
    pub ports: Vec<Port>,
    pub labels: BTreeMap<String, String>,
    pub usage: ResourceUsage,
}

impl Container {
    pub fn severity(&self) -> u8 {
        match (self.health, self.state) {
            (HealthStatus::Unhealthy, _) => 0,
            (_, ContainerState::Restarting) => 1,
            (_, ContainerState::Exited | ContainerState::Dead) => 2,
            (_, ContainerState::Paused) => 3,
            (_, ContainerState::Created | ContainerState::Removing) => 4,
            (HealthStatus::Healthy, ContainerState::Running) => 6,
            _ => 5,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub name: String,
    pub ip_address: String,
    pub gateway: String,
    pub mac_address: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mount {
    pub kind: String,
    pub source: String,
    pub destination: String,
    pub mode: String,
    pub read_write: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessList {
    pub titles: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerDetails {
    pub ports: Vec<Port>,
    pub networks: Vec<Network>,
    pub mounts: Vec<Mount>,
    pub environment: Vec<String>,
    pub processes: ProcessList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerEvent {
    pub container_id: String,
    pub action: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Kill,
    Remove,
}

impl ContainerAction {
    pub fn destructive(self) -> bool {
        matches!(self, Self::Kill | Self::Remove)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStream {
    Stdout,
    Stderr,
    Console,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: Option<DateTime<Utc>>,
    pub stream: LogStream,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterSet {
    pub project: Option<String>,
    pub state: Option<ContainerState>,
    pub health: Option<HealthStatus>,
    pub image: String,
    pub name: String,
    pub query: String,
}

pub fn fuzzy_match(haystack: &str, needle: &str) -> bool {
    let mut chars = needle.chars().flat_map(char::to_lowercase);
    let mut wanted = chars.next();
    if wanted.is_none() {
        return true;
    }
    for ch in haystack.chars().flat_map(char::to_lowercase) {
        if Some(ch) == wanted {
            wanted = chars.next();
            if wanted.is_none() {
                return true;
            }
        }
    }
    false
}

impl FilterSet {
    pub fn matches(&self, container: &Container) -> bool {
        // ponytail: linear search is right for local Docker lists; index it only
        // if real users manage thousands of containers.
        let query_matches = || {
            [
                container.id.as_str(),
                container.name.as_str(),
                container.image.as_str(),
                container.project.as_str(),
                container.status.as_str(),
                &container.state.to_string(),
                &container.health.to_string(),
            ]
            .into_iter()
            .any(|value| fuzzy_match(value, &self.query))
                || container
                    .ports
                    .iter()
                    .any(|port| fuzzy_match(&port.to_string(), &self.query))
                || container.labels.iter().any(|(key, value)| {
                    fuzzy_match(key, &self.query) || fuzzy_match(value, &self.query)
                })
        };
        self.project
            .as_ref()
            .is_none_or(|v| &container.project == v)
            && self.state.is_none_or(|v| container.state == v)
            && self.health.is_none_or(|v| container.health == v)
            && fuzzy_match(&container.image, &self.image)
            && fuzzy_match(&container.name, &self.name)
            && (self.query.is_empty() || query_matches())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(name: &str, state: ContainerState, health: HealthStatus) -> Container {
        Container {
            name: name.into(),
            image: "postgres:17".into(),
            project: "demo".into(),
            state,
            health,
            ..Default::default()
        }
    }

    #[test]
    fn filters_combine_and_fuzzy_match() {
        let mut c = container(
            "payments-api",
            ContainerState::Running,
            HealthStatus::Healthy,
        );
        c.id = "abc123".into();
        c.labels.insert("team".into(), "platform".into());
        c.ports.push(Port {
            private_port: 5432,
            ..Default::default()
        });
        let filters = FilterSet {
            project: Some("demo".into()),
            state: Some(ContainerState::Running),
            health: Some(HealthStatus::Healthy),
            image: "pg17".into(),
            name: "papi".into(),
            query: "demo".into(),
        };
        assert!(filters.matches(&c));
        assert!(
            FilterSet {
                query: "pltfrm".into(),
                ..Default::default()
            }
            .matches(&c)
        );
        assert!(
            FilterSet {
                query: "5432".into(),
                ..Default::default()
            }
            .matches(&c)
        );
        assert!(
            !FilterSet {
                name: "worker".into(),
                ..filters
            }
            .matches(&c)
        );
    }

    #[test]
    fn severity_puts_problems_first() {
        assert!(
            container("bad", ContainerState::Running, HealthStatus::Unhealthy).severity()
                < container("ok", ContainerState::Running, HealthStatus::Healthy).severity()
        );
        assert!(
            container("restart", ContainerState::Restarting, HealthStatus::None).severity()
                < container("exit", ContainerState::Exited, HealthStatus::None).severity()
        );
    }
}
