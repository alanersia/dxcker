use docker_domain::{
    Container, ContainerAction, ContainerDetails, DockerEvent, FilterSet, HealthStatus, LogEntry,
    ResourceUsage,
};
use docker_events::{Transition, apply};
use docker_projects::counts;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    Projects,
    #[default]
    Containers,
    Details,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    Overview,
    Logs,
    Ports,
    Networks,
    Volumes,
    Environment,
    Processes,
}

impl DetailTab {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Logs,
        Self::Ports,
        Self::Networks,
        Self::Volumes,
        Self::Environment,
        Self::Processes,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Logs => "Logs",
            Self::Ports => "Ports",
            Self::Networks => "Networks",
            Self::Volumes => "Volumes",
            Self::Environment => "Env",
            Self::Processes => "Processes",
        }
    }

    pub fn next(self, backwards: bool) -> Self {
        let i = Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0);
        Self::ALL[if backwards { (i + 6) % 7 } else { (i + 1) % 7 }]
    }
}

#[derive(Debug, Clone, Default)]
pub enum InputMode {
    #[default]
    Normal,
    Search(String),
    LogSearch(String),
    Filters(FilterField),
    Help,
    Confirm {
        action: ContainerAction,
        id: String,
        name: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FilterField {
    #[default]
    Name,
    Image,
    State,
    Health,
}

impl FilterField {
    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Image,
            Self::Image => Self::State,
            Self::State => Self::Health,
            Self::Health => Self::Name,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortField {
    #[default]
    Problems,
    Name,
    Project,
    Image,
    State,
    Cpu,
    Memory,
    Network,
    Disk,
    Pids,
}

impl SortField {
    pub fn next(self) -> Self {
        match self {
            Self::Problems => Self::Name,
            Self::Name => Self::Project,
            Self::Project => Self::Image,
            Self::Image => Self::State,
            Self::State => Self::Cpu,
            Self::Cpu => Self::Memory,
            Self::Memory => Self::Network,
            Self::Network => Self::Disk,
            Self::Disk => Self::Pids,
            Self::Pids => Self::Problems,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Problems => "problems",
            Self::Name => "name",
            Self::Project => "project",
            Self::Image => "image",
            Self::State => "state",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Network => "network",
            Self::Disk => "disk",
            Self::Pids => "pids",
        }
    }
}

#[derive(Debug, Clone)]
pub enum AppMessage {
    Containers(Vec<Container>),
    DockerEvent(DockerEvent),
    Usage(String, ResourceUsage),
    Details(String, ContainerDetails),
    DetailsError(String, String),
    Logs(String, Vec<LogEntry>),
    Connected,
    Error(String),
    ActionFinished(Result<String, String>),
}

#[derive(Debug, Default)]
pub struct App {
    pub containers: Vec<Container>,
    pub details: HashMap<String, ContainerDetails>,
    pub loading_details: HashSet<String>,
    pub logs: HashMap<String, Vec<LogEntry>>,
    pub history: HashMap<String, VecDeque<ResourceUsage>>,
    pub alerts: VecDeque<String>,
    pub filters: FilterSet,
    pub selected: usize,
    pub selected_project: usize,
    pub focus: Focus,
    pub tab: DetailTab,
    pub mode: InputMode,
    pub connected: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    pub log_paused: bool,
    pub log_follow: bool,
    pub log_search: String,
    pub warnings_only: bool,
    pub errors_only: bool,
    pub show_timestamps: bool,
    pub log_limit: usize,
    pub multi_logs: bool,
    pub sort_field: SortField,
    pub sort_reverse: bool,
}

impl App {
    pub fn new() -> Self {
        Self {
            log_follow: true,
            show_timestamps: true,
            log_limit: 10_000,
            ..Self::default()
        }
    }

    pub fn update(&mut self, message: AppMessage) {
        match message {
            AppMessage::Containers(containers) => {
                let selected = self.selected_id().map(str::to_owned);
                self.containers = containers;
                self.sort();
                self.restore_selection(selected.as_deref());
                self.connected = true;
                self.error = None;
            }
            AppMessage::DockerEvent(event) => {
                let selected = self.selected_id().map(str::to_owned);
                if let Some(index) = self
                    .containers
                    .iter()
                    .position(|c| c.id == event.container_id)
                {
                    if matches!(
                        event.action.as_str(),
                        "start"
                            | "stop"
                            | "die"
                            | "restart"
                            | "pause"
                            | "unpause"
                            | "destroy"
                            | "remove"
                            | "health_status: healthy"
                            | "health_status: unhealthy"
                    ) {
                        self.alerts.push_back(format!(
                            "{}: {}",
                            self.containers[index].name, event.action
                        ));
                        while self.alerts.len() > 20 {
                            self.alerts.pop_front();
                        }
                    }
                    if matches!(
                        apply(&mut self.containers[index], &event),
                        Transition::Removed
                    ) {
                        self.containers.remove(index);
                        self.details.remove(&event.container_id);
                        self.logs.remove(&event.container_id);
                        self.history.remove(&event.container_id);
                    }
                    self.sort();
                    self.restore_selection(selected.as_deref());
                }
            }
            AppMessage::Usage(id, usage) => {
                let selected = self.selected_id().map(str::to_owned);
                let history = self.history.entry(id.clone()).or_default();
                history.push_back(usage.clone());
                while history.len() > 60 {
                    history.pop_front();
                }
                if let Some(container) = self.containers.iter_mut().find(|c| c.id == id) {
                    container.usage = usage;
                }
                if matches!(
                    self.sort_field,
                    SortField::Cpu
                        | SortField::Memory
                        | SortField::Network
                        | SortField::Disk
                        | SortField::Pids
                ) {
                    self.sort();
                    self.restore_selection(selected.as_deref());
                }
            }
            AppMessage::Details(id, details) => {
                self.loading_details.remove(&id);
                self.details.insert(id, details);
            }
            AppMessage::DetailsError(id, error) => {
                self.loading_details.remove(&id);
                self.error = Some(error);
            }
            AppMessage::Logs(id, lines) if !self.log_paused => {
                let buffer = self.logs.entry(id).or_default();
                buffer.extend(lines);
                let excess = buffer.len().saturating_sub(self.log_limit);
                buffer.drain(..excess);
            }
            AppMessage::Logs(_, _) => {}
            AppMessage::Connected => {
                self.connected = true;
                self.error = None;
            }
            AppMessage::Error(error) => {
                self.connected = false;
                self.error = Some(error);
            }
            AppMessage::ActionFinished(result) => match result {
                Ok(message) => self.status = Some(message),
                Err(error) => self.error = Some(error),
            },
        }
    }

    pub fn projects(&self) -> BTreeMap<String, usize> {
        counts(&self.containers)
    }

    pub fn visible(&self) -> Vec<&Container> {
        self.containers
            .iter()
            .filter(|c| self.filters.matches(c))
            .collect()
    }

    pub fn selected_container(&self) -> Option<&Container> {
        self.visible().get(self.selected).copied()
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected_container().map(|c| c.id.as_str())
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.visible().len();
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        }
    }

    pub fn select_project(&mut self, delta: isize) {
        let len = self.projects().len();
        self.selected_project = (self.selected_project as isize + delta)
            .clamp(0, len.saturating_sub(1) as isize) as usize;
        let name = self.projects().keys().nth(self.selected_project).cloned();
        self.filters.project = name.filter(|name| name != "all");
        self.selected = 0;
    }

    pub fn request_action(&mut self, action: ContainerAction) -> Option<(String, ContainerAction)> {
        let container = self.selected_container()?;
        if action.destructive() {
            self.mode = InputMode::Confirm {
                action,
                id: container.id.clone(),
                name: container.name.clone(),
            };
            None
        } else {
            Some((container.id.clone(), action))
        }
    }

    pub fn confirm(&mut self, key: char) -> Option<(String, ContainerAction)> {
        let pending = match (&self.mode, key) {
            (InputMode::Confirm { action, id, .. }, 'y') => Some((id.clone(), *action)),
            (InputMode::Confirm { .. }, 'n') => None,
            _ => return None,
        };
        self.mode = InputMode::Normal;
        pending
    }

    pub fn cycle_state_filter(&mut self) {
        use docker_domain::ContainerState::*;
        self.filters.state = match self.filters.state {
            None => Some(Running),
            Some(Running) => Some(Paused),
            Some(Paused) => Some(Restarting),
            Some(Restarting) => Some(Exited),
            Some(Exited) => Some(Created),
            Some(Created) => Some(Removing),
            Some(Removing) => Some(Dead),
            Some(Dead) => Some(Unknown),
            Some(Unknown) => None,
        };
        self.selected = 0;
    }

    pub fn cycle_health_filter(&mut self) {
        self.filters.health = match self.filters.health {
            None => Some(HealthStatus::Healthy),
            Some(HealthStatus::Healthy) => Some(HealthStatus::Unhealthy),
            Some(HealthStatus::Unhealthy) => Some(HealthStatus::Starting),
            Some(HealthStatus::Starting) => Some(HealthStatus::None),
            Some(HealthStatus::None) => Some(HealthStatus::Unknown),
            Some(HealthStatus::Unknown) => None,
        };
        self.selected = 0;
    }

    pub fn cycle_sort(&mut self) {
        let selected = self.selected_id().map(str::to_owned);
        self.sort_field = self.sort_field.next();
        self.sort();
        self.restore_selection(selected.as_deref());
    }

    pub fn toggle_sort_direction(&mut self) {
        let selected = self.selected_id().map(str::to_owned);
        self.sort_reverse = !self.sort_reverse;
        self.sort();
        self.restore_selection(selected.as_deref());
    }

    pub fn clear_filters(&mut self) {
        self.filters = FilterSet::default();
        self.selected = 0;
        self.selected_project = 0;
        self.status = Some("filters cleared".into());
    }

    fn sort(&mut self) {
        let field = self.sort_field;
        let reverse = self.sort_reverse;
        self.containers.sort_by(|a, b| {
            let ordering = match field {
                SortField::Problems => {
                    (a.severity(), &a.project, &a.name).cmp(&(b.severity(), &b.project, &b.name))
                }
                SortField::Name => a.name.cmp(&b.name),
                SortField::Project => (&a.project, &a.name).cmp(&(&b.project, &b.name)),
                SortField::Image => (&a.image, &a.name).cmp(&(&b.image, &b.name)),
                SortField::State => (a.severity(), &a.name).cmp(&(b.severity(), &b.name)),
                SortField::Cpu => a.usage.cpu_percent.total_cmp(&b.usage.cpu_percent),
                SortField::Memory => a.usage.memory_bytes.cmp(&b.usage.memory_bytes),
                SortField::Network => (a.usage.network_rx + a.usage.network_tx)
                    .cmp(&(b.usage.network_rx + b.usage.network_tx)),
                SortField::Disk => (a.usage.block_read + a.usage.block_write)
                    .cmp(&(b.usage.block_read + b.usage.block_write)),
                SortField::Pids => a.usage.pids.cmp(&b.usage.pids),
            };
            let ordering = if reverse {
                ordering.reverse()
            } else {
                ordering
            };
            if ordering == Ordering::Equal {
                a.name.cmp(&b.name)
            } else {
                ordering
            }
        });
    }

    fn restore_selection(&mut self, id: Option<&str>) {
        self.selected = id
            .and_then(|id| self.visible().iter().position(|c| c.id == id))
            .unwrap_or(0);
        self.clamp_selection();
    }

    fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.visible().len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_actions_require_y() {
        let mut app = App::new();
        app.containers.push(Container {
            id: "1".into(),
            name: "db".into(),
            ..Default::default()
        });
        assert!(app.request_action(ContainerAction::Remove).is_none());
        assert!(app.confirm('q').is_none());
        assert!(matches!(app.mode, InputMode::Confirm { .. }));
        assert!(app.confirm('n').is_none());
        assert!(app.request_action(ContainerAction::Kill).is_none());
        assert_eq!(app.confirm('y'), Some(("1".into(), ContainerAction::Kill)));
    }

    #[test]
    fn sorting_is_stable_and_problem_first() {
        let mut app = App::new();
        app.update(AppMessage::Containers(vec![
            Container {
                name: "z".into(),
                state: docker_domain::ContainerState::Running,
                health: HealthStatus::Healthy,
                ..Default::default()
            },
            Container {
                name: "a".into(),
                state: docker_domain::ContainerState::Restarting,
                ..Default::default()
            },
        ]));
        assert_eq!(app.containers[0].name, "a");
    }

    #[test]
    fn keeps_bounded_history_and_sorts_live_metrics() {
        let mut app = App::new();
        app.update(AppMessage::Containers(vec![
            Container {
                id: "slow".into(),
                name: "slow".into(),
                ..Default::default()
            },
            Container {
                id: "fast".into(),
                name: "fast".into(),
                ..Default::default()
            },
        ]));
        app.sort_field = SortField::Cpu;
        for cpu in 0..65 {
            app.update(AppMessage::Usage(
                "fast".into(),
                ResourceUsage {
                    cpu_percent: cpu as f64,
                    ..Default::default()
                },
            ));
        }
        assert_eq!(app.history["fast"].len(), 60);
        assert_eq!(app.containers.last().unwrap().id, "fast");
    }
}
