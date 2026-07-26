use bollard::{
    Docker,
    container::LogOutput,
    models::ContainerStatsResponse,
    query_parameters::{
        EventsOptionsBuilder, ListContainersOptionsBuilder, LogsOptionsBuilder,
        RemoveContainerOptionsBuilder, StatsOptionsBuilder,
    },
};
use chrono::{DateTime, Utc};
use docker_domain::{
    Container, ContainerAction, ContainerDetails, ContainerState, DockerEvent, HealthStatus,
    LogStream, Mount, Network, Port, ProcessList,
};
use futures::{Stream, StreamExt, TryStreamExt, stream};
use std::{collections::BTreeMap, pin::Pin};
use thiserror::Error;

pub const DOCKER_SOCKET: &str = "/var/run/docker.sock";
type BoxStream<T> = Pin<Box<dyn Stream<Item = Result<T, ClientError>> + Send>>;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("Docker socket permission denied at {DOCKER_SOCKET}; Docker access is root-equivalent")]
    PermissionDenied,
    #[error("Docker daemon unavailable: {0}")]
    Unavailable(String),
    #[error("container disappeared")]
    NotFound,
    #[error("Docker API error: {0}")]
    Api(String),
}

impl From<bollard::errors::Error> for ClientError {
    fn from(error: bollard::errors::Error) -> Self {
        let text = error.to_string();
        if text.contains("Permission denied") || text.contains("permission denied") {
            Self::PermissionDenied
        } else if text.contains("404")
            || text.contains("not found")
            || text.contains("No such container")
        {
            Self::NotFound
        } else if text.contains("connect") {
            Self::Unavailable(text)
        } else {
            Self::Api(text)
        }
    }
}

#[derive(Clone)]
pub struct DockerClient {
    docker: Docker,
}

impl DockerClient {
    pub fn connect() -> Result<Self, ClientError> {
        let docker = Docker::connect_with_unix(DOCKER_SOCKET, 120, bollard::API_DEFAULT_VERSION)?;
        Ok(Self { docker })
    }

    pub async fn ping(&self) -> Result<(), ClientError> {
        match std::os::unix::net::UnixStream::connect(DOCKER_SOCKET) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(ClientError::PermissionDenied);
            }
            Err(error) => return Err(ClientError::Unavailable(error.to_string())),
        }
        self.docker.ping().await?;
        Ok(())
    }

    pub async fn containers(&self) -> Result<Vec<Container>, ClientError> {
        let options = ListContainersOptionsBuilder::default().all(true).build();
        let summaries = self.docker.list_containers(Some(options)).await?;
        let containers = summaries
            .into_iter()
            .map(|item| {
                let status = item.status.unwrap_or_default();
                let health = item
                    .health
                    .and_then(|health| health.status)
                    .map(|health| HealthStatus::parse(Some(health.as_ref())))
                    .unwrap_or_else(|| {
                        if status.contains("(unhealthy)") {
                            HealthStatus::Unhealthy
                        } else if status.contains("(healthy)") {
                            HealthStatus::Healthy
                        } else if status.contains("(health: starting)") {
                            HealthStatus::Starting
                        } else {
                            HealthStatus::None
                        }
                    });
                let labels: BTreeMap<_, _> = item.labels.unwrap_or_default().into_iter().collect();
                let project = labels
                    .get(docker_domain::COMPOSE_PROJECT_LABEL)
                    .cloned()
                    .unwrap_or_else(|| "orphaned".into());
                Container {
                    id: item.id.unwrap_or_default(),
                    name: item
                        .names
                        .and_then(|n| n.into_iter().next())
                        .unwrap_or_default()
                        .trim_start_matches('/')
                        .into(),
                    project,
                    image: item.image.unwrap_or_default(),
                    state: ContainerState::parse(
                        &item
                            .state
                            .map(|state| state.to_string())
                            .unwrap_or_default(),
                    ),
                    health,
                    status,
                    created_at: item
                        .created
                        .and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0)),
                    ports: item
                        .ports
                        .unwrap_or_default()
                        .into_iter()
                        .map(|port| Port {
                            private_port: port.private_port,
                            public_port: port.public_port,
                            ip: port.ip,
                            protocol: port
                                .typ
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| "tcp".into()),
                        })
                        .collect(),
                    labels,
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>();
        stream::iter(containers)
            .map(|mut container| async move {
                let info = self.docker.inspect_container(&container.id, None).await?;
                container.restart_count = info.restart_count.unwrap_or_default().max(0) as u64;
                if let Some(state) = info.state {
                    if let Some(status) = state.status {
                        container.state = ContainerState::parse(status.as_ref());
                    }
                    if let Some(health) = state.health.and_then(|health| health.status) {
                        container.health = HealthStatus::parse(Some(health.as_ref()));
                    }
                    container.started_at = state
                        .started_at
                        .and_then(|stamp| DateTime::parse_from_rfc3339(&stamp).ok())
                        .map(|stamp| stamp.with_timezone(&Utc));
                }
                Ok::<Container, bollard::errors::Error>(container)
            })
            .buffer_unordered(16)
            .map_err(ClientError::from)
            .try_collect()
            .await
    }

    pub async fn details(&self, id: &str) -> Result<ContainerDetails, ClientError> {
        let info = self.docker.inspect_container(id, None).await?;
        let config = info.config.unwrap_or_default();
        let networks = info
            .network_settings
            .and_then(|settings| settings.networks)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, endpoint)| Network {
                name,
                ip_address: endpoint.ip_address.unwrap_or_default(),
                gateway: endpoint.gateway.unwrap_or_default(),
                mac_address: endpoint.mac_address.unwrap_or_default(),
            })
            .collect();
        let mounts = info
            .mounts
            .unwrap_or_default()
            .into_iter()
            .map(|mount| Mount {
                kind: mount.typ.map(|v| v.to_string()).unwrap_or_default(),
                source: mount.source.unwrap_or_default(),
                destination: mount.destination.unwrap_or_default(),
                mode: mount.mode.unwrap_or_default(),
                read_write: mount.rw.unwrap_or(false),
            })
            .collect();
        let mut details = ContainerDetails {
            networks,
            mounts,
            environment: config.env.unwrap_or_default(),
            ..Default::default()
        };
        details.processes = self.processes(id).await.unwrap_or_default();
        Ok(details)
    }

    pub async fn processes(&self, id: &str) -> Result<ProcessList, ClientError> {
        let top = self.docker.top_processes(id, None).await?;
        Ok(ProcessList {
            titles: top.titles.unwrap_or_default(),
            rows: top.processes.unwrap_or_default(),
        })
    }

    pub fn events(&self) -> BoxStream<DockerEvent> {
        let filters = std::collections::HashMap::from([("type", vec!["container"])]);
        let options = EventsOptionsBuilder::default().filters(&filters).build();
        Box::pin(self.docker.events(Some(options)).map(|event| {
            let event = event?;
            Ok(DockerEvent {
                container_id: event.actor.and_then(|a| a.id).unwrap_or_default(),
                action: event.action.map(|a| a.to_string()).unwrap_or_default(),
            })
        }))
    }

    pub fn stats(&self, id: &str) -> BoxStream<ContainerStatsResponse> {
        let options = StatsOptionsBuilder::default()
            .stream(true)
            .one_shot(false)
            .build();
        Box::pin(
            self.docker
                .stats(id, Some(options))
                .map(|result| result.map_err(Into::into)),
        )
    }

    pub fn logs(&self, id: &str, tail: usize) -> BoxStream<(LogStream, Vec<u8>)> {
        let tail = tail.to_string();
        let options = LogsOptionsBuilder::default()
            .follow(true)
            .stdout(true)
            .stderr(true)
            .timestamps(true)
            .tail(&tail)
            .build();
        Box::pin(self.docker.logs(id, Some(options)).map(|result| {
            let output = result?;
            let stream = match output {
                LogOutput::StdErr { .. } => LogStream::Stderr,
                LogOutput::StdOut { .. } => LogStream::Stdout,
                _ => LogStream::Console,
            };
            Ok((stream, output.as_ref().to_vec()))
        }))
    }

    pub async fn action(&self, id: &str, action: ContainerAction) -> Result<(), ClientError> {
        match action {
            ContainerAction::Start => self.docker.start_container(id, None).await?,
            ContainerAction::Stop => self.docker.stop_container(id, None).await?,
            ContainerAction::Restart => self.docker.restart_container(id, None).await?,
            ContainerAction::Pause => self.docker.pause_container(id).await?,
            ContainerAction::Unpause => self.docker.unpause_container(id).await?,
            ContainerAction::Kill => self.docker.kill_container(id, None).await?,
            ContainerAction::Remove => {
                let options = RemoveContainerOptionsBuilder::default()
                    .force(false)
                    .build();
                self.docker.remove_container(id, Some(options)).await?
            }
        }
        Ok(())
    }
}
