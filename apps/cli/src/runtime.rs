use crate::Args;
use anyhow::{Context, Result};
use app_config::Config;
use crossterm::{
    event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use docker_actions::execute as execute_action;
use docker_client::DockerClient;
use docker_domain::{ContainerAction, ContainerState, LogEntry};
use docker_logs::LogBuffer;
use docker_stats::{CpuSample, calculate};
use futures::StreamExt;
use ratatui::{Terminal, backend::CrosstermBackend};
use std::{
    collections::{HashMap, HashSet},
    env,
    fs::{self, OpenOptions},
    io::{self, Stdout},
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};
use tokio::{sync::mpsc, task::JoinHandle};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use tui_core::{App, AppMessage, DetailTab, FilterField, Focus, InputMode};

pub async fn run(args: Args) -> Result<()> {
    let mut config = app_config::load(args.config.as_deref())?;
    if let Some(lines) = args.log_lines {
        anyhow::ensure!(lines > 0, "--log-lines must be greater than zero");
        config.log_lines = lines;
    }
    if let Some(level) = args.log_level {
        config.log_level = level;
    }
    if let Some(refresh_ms) = args.refresh_ms {
        anyhow::ensure!(
            (50..=5_000).contains(&refresh_ms),
            "--refresh-ms must be between 50 and 5000"
        );
        config.refresh_ms = refresh_ms;
    }
    init_tracing(&config)?;
    info!(socket = docker_client::DOCKER_SOCKET, "starting dxcker");

    let client = DockerClient::connect()?;
    let (tx, rx) = mpsc::channel(256);
    tokio::spawn(daemon_worker(client.clone(), tx.clone()));

    let mut terminal = TerminalGuard::new()?;
    ui_loop(&mut terminal.terminal, client, config, tx, rx).await
}

async fn ui_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    client: DockerClient,
    config: Config,
    tx: mpsc::Sender<AppMessage>,
    mut rx: mpsc::Receiver<AppMessage>,
) -> Result<()> {
    let mut app = App::new();
    app.log_limit = config.log_lines;
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(config.refresh_ms));
    let mut log_tasks: HashMap<String, JoinHandle<()>> = HashMap::new();

    terminal.draw(|frame| tui_widgets::draw(frame, &app))?;
    loop {
        let redraw;
        tokio::select! {
            message = rx.recv() => {
                if let Some(message) = message {
                    redraw = !matches!(&message, AppMessage::Usage(_, _) | AppMessage::Logs(_, _));
                    app.update(message);
                } else {
                    break;
                }
            }
            event = events.next() => {
                match event {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        if handle_key(&mut app, key, &client, &tx) {
                            break;
                        }
                        redraw = true;
                    }
                    Some(Ok(Event::Resize(_, _))) => redraw = true,
                    Some(Err(error)) => {
                        app.error = Some(format!("terminal input error: {error}"));
                        redraw = true;
                    }
                    None => break,
                    _ => redraw = false,
                }
            }
            _ = tick.tick() => redraw = true,
        }
        sync_selection(&mut app, &client, &tx);
        sync_logs(&app, &client, &tx, config.log_lines, &mut log_tasks);
        if redraw {
            terminal.draw(|frame| tui_widgets::draw(frame, &app))?;
        }
    }
    for (_, task) in log_tasks {
        task.abort();
    }
    Ok(())
}

fn handle_key(
    app: &mut App,
    key: KeyEvent,
    client: &DockerClient,
    tx: &mpsc::Sender<AppMessage>,
) -> bool {
    match &mut app.mode {
        InputMode::Search(value) => {
            match key.code {
                KeyCode::Esc => {
                    app.filters.query.clear();
                    app.mode = InputMode::Normal;
                }
                KeyCode::Enter => app.mode = InputMode::Normal,
                KeyCode::Backspace => {
                    value.pop();
                    app.filters.query = value.clone();
                }
                KeyCode::Char(c) => {
                    value.push(c);
                    app.filters.query = value.clone();
                }
                _ => {}
            }
            app.selected = 0;
            return false;
        }
        InputMode::LogSearch(value) => {
            match key.code {
                KeyCode::Esc => {
                    app.log_search.clear();
                    app.mode = InputMode::Normal;
                }
                KeyCode::Enter => app.mode = InputMode::Normal,
                KeyCode::Backspace => {
                    value.pop();
                    app.log_search = value.clone();
                }
                KeyCode::Char(c) => {
                    value.push(c);
                    app.log_search = value.clone();
                }
                _ => {}
            }
            return false;
        }
        InputMode::Filters(field) => {
            match key.code {
                KeyCode::Esc | KeyCode::Char('f') => app.mode = InputMode::Normal,
                KeyCode::Tab => *field = field.next(),
                KeyCode::Backspace => match field {
                    FilterField::Name => {
                        app.filters.name.pop();
                    }
                    FilterField::Image => {
                        app.filters.image.pop();
                    }
                    _ => {}
                },
                KeyCode::Char(' ') => match field {
                    FilterField::State => app.cycle_state_filter(),
                    FilterField::Health => app.cycle_health_filter(),
                    FilterField::Name => app.filters.name.push(' '),
                    FilterField::Image => app.filters.image.push(' '),
                },
                KeyCode::Char(c) => match field {
                    FilterField::Name => app.filters.name.push(c),
                    FilterField::Image => app.filters.image.push(c),
                    _ => {}
                },
                _ => {}
            }
            app.selected = 0;
            return false;
        }
        InputMode::Help => {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q')
            ) {
                app.mode = InputMode::Normal;
            }
            return false;
        }
        InputMode::Confirm { .. } => {
            match key.code {
                KeyCode::Char('y') => {
                    if let Some((id, action)) = app.confirm('y') {
                        spawn_action(client.clone(), tx.clone(), id, action);
                    }
                }
                KeyCode::Char('n') | KeyCode::Esc => {
                    app.confirm('n');
                }
                _ => {}
            }
            return false;
        }
        InputMode::Normal => {}
    }

    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Char('j') | KeyCode::Down => match app.focus {
            Focus::Projects => app.select_project(1),
            _ => app.move_selection(1),
        },
        KeyCode::Char('k') | KeyCode::Up => match app.focus {
            Focus::Projects => app.select_project(-1),
            _ => app.move_selection(-1),
        },
        KeyCode::Left => {
            app.focus = match app.focus {
                Focus::Projects => Focus::Projects,
                Focus::Containers => Focus::Projects,
                Focus::Details => Focus::Containers,
            }
        }
        KeyCode::Right => {
            app.focus = match app.focus {
                Focus::Projects => Focus::Containers,
                Focus::Containers | Focus::Details => Focus::Details,
            }
        }
        KeyCode::Enter => app.focus = Focus::Details,
        KeyCode::Tab => app.tab = app.tab.next(key.modifiers.contains(KeyModifiers::SHIFT)),
        KeyCode::BackTab => app.tab = app.tab.next(true),
        KeyCode::Char('l') => {
            app.tab = DetailTab::Logs;
            app.focus = Focus::Details;
        }
        KeyCode::Char('/') => {
            app.mode = if app.tab == DetailTab::Logs && app.focus == Focus::Details {
                InputMode::LogSearch(app.log_search.clone())
            } else {
                InputMode::Search(app.filters.query.clone())
            }
        }
        KeyCode::Char('f') => app.mode = InputMode::Filters(FilterField::Name),
        KeyCode::Char('c') => app.clear_filters(),
        KeyCode::Char('o') => app.cycle_sort(),
        KeyCode::Char('v') => app.toggle_sort_direction(),
        KeyCode::Char('!') => {
            app.alerts.pop_back();
        }
        KeyCode::Char('?') => app.mode = InputMode::Help,
        KeyCode::Char(' ') if app.tab == DetailTab::Logs => app.log_paused = !app.log_paused,
        KeyCode::Char('a') if app.tab == DetailTab::Logs => app.log_follow = !app.log_follow,
        KeyCode::Char('e') if app.tab == DetailTab::Logs => app.errors_only = !app.errors_only,
        KeyCode::Char('w') if app.tab == DetailTab::Logs => app.warnings_only = !app.warnings_only,
        KeyCode::Char('t') if app.tab == DetailTab::Logs => {
            app.show_timestamps = !app.show_timestamps
        }
        KeyCode::Char('m') if app.tab == DetailTab::Logs => app.multi_logs = !app.multi_logs,
        KeyCode::Char('s') => {
            let action = app.selected_container().map(|c| {
                if c.state.is_active() {
                    ContainerAction::Stop
                } else {
                    ContainerAction::Start
                }
            });
            request_action(app, action, client, tx);
        }
        KeyCode::Char('r') => request_action(app, Some(ContainerAction::Restart), client, tx),
        KeyCode::Char('p') => {
            let action = app.selected_container().map(|c| {
                if c.state == ContainerState::Paused {
                    ContainerAction::Unpause
                } else {
                    ContainerAction::Pause
                }
            });
            request_action(app, action, client, tx);
        }
        KeyCode::Char('x') => request_action(app, Some(ContainerAction::Kill), client, tx),
        KeyCode::Char('d') => request_action(app, Some(ContainerAction::Remove), client, tx),
        _ => {}
    }
    false
}

fn request_action(
    app: &mut App,
    action: Option<ContainerAction>,
    client: &DockerClient,
    tx: &mpsc::Sender<AppMessage>,
) {
    if let Some(action) = action
        && let Some((id, action)) = app.request_action(action)
    {
        spawn_action(client.clone(), tx.clone(), id, action);
    }
}

fn spawn_action(
    client: DockerClient,
    tx: mpsc::Sender<AppMessage>,
    id: String,
    action: ContainerAction,
) {
    tokio::spawn(async move {
        info!(container_id = %id, ?action, "executing container action");
        let result = execute_action(&client, &id, action)
            .await
            .map(|()| format!("{action:?} succeeded"))
            .map_err(|error| error.to_string());
        let _ = tx.send(AppMessage::ActionFinished(result)).await;
    });
}

fn sync_selection(app: &mut App, client: &DockerClient, tx: &mpsc::Sender<AppMessage>) {
    let Some(id) = app.selected_id().map(str::to_owned) else {
        return;
    };
    if app.details.contains_key(&id) || app.loading_details.contains(&id) {
        return;
    }
    app.loading_details.insert(id.clone());
    let client = client.clone();
    let tx = tx.clone();
    tokio::spawn(async move {
        match client.details(&id).await {
            Ok(details) => {
                let _ = tx.send(AppMessage::Details(id, details)).await;
            }
            Err(docker_client::ClientError::NotFound) => {
                let _ = tx
                    .send(AppMessage::DetailsError(id, "container disappeared".into()))
                    .await;
            }
            Err(error) => {
                let _ = tx
                    .send(AppMessage::DetailsError(id, error.to_string()))
                    .await;
            }
        }
    });
}

fn sync_logs(
    app: &App,
    client: &DockerClient,
    tx: &mpsc::Sender<AppMessage>,
    limit: usize,
    tasks: &mut HashMap<String, JoinHandle<()>>,
) {
    let wanted: HashSet<String> = if app.tab != DetailTab::Logs {
        HashSet::new()
    } else if app.multi_logs {
        app.visible()
            .into_iter()
            .map(|container| container.id.clone())
            .collect()
    } else {
        app.selected_id().map(str::to_owned).into_iter().collect()
    };
    tasks.retain(|id, task| {
        if wanted.contains(id) && !task.is_finished() {
            true
        } else {
            task.abort();
            false
        }
    });
    for id in wanted {
        tasks.entry(id.clone()).or_insert_with(|| {
            let task_id = id;
            let client = client.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
            let mut stream = client.logs(&task_id, limit);
            let mut buffer = LogBuffer::new(limit);
            while let Some(item) = stream.next().await {
                match item {
                    Ok((kind, bytes)) => {
                        let lines: Vec<LogEntry> = buffer.push(kind, &bytes);
                        if lines.is_empty() {
                            continue;
                        }
                        if tx
                            .try_send(AppMessage::Logs(task_id.clone(), lines))
                            .is_err()
                        {
                            warn!(container_id = %task_id, "dropping log UI update because channel is full");
                        }
                    }
                    Err(error) => {
                        let _ = tx.send(AppMessage::Error(error.to_string())).await;
                        break;
                    }
                }
            }
            })
        });
    }
}

async fn daemon_worker(client: DockerClient, tx: mpsc::Sender<AppMessage>) {
    let mut backoff = 1;
    loop {
        let result = match client.ping().await {
            Ok(()) => {
                backoff = 1;
                connected_session(&client, &tx).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            error!(%error, "Docker session ended");
            if tx.send(AppMessage::Error(error.to_string())).await.is_err() {
                return;
            }
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn connected_session(
    client: &DockerClient,
    tx: &mpsc::Sender<AppMessage>,
) -> Result<(), docker_client::ClientError> {
    let containers = client.containers().await?;
    tx.send(AppMessage::Containers(containers.clone()))
        .await
        .map_err(|_| docker_client::ClientError::Unavailable("UI closed".into()))?;
    let mut stats: HashMap<String, JoinHandle<()>> = HashMap::new();
    for container in containers
        .iter()
        .filter(|c| c.state == ContainerState::Running)
    {
        stats.insert(
            container.id.clone(),
            spawn_stats(client.clone(), tx.clone(), container.id.clone()),
        );
    }
    let mut events = client.events();
    let mut reconcile = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            event = events.next() => {
                let event = event.ok_or_else(|| docker_client::ClientError::Unavailable("event stream closed".into()))??;
                if event.action == "start" && !stats.contains_key(&event.container_id) {
                    stats.insert(event.container_id.clone(), spawn_stats(client.clone(), tx.clone(), event.container_id.clone()));
                }
                if matches!(event.action.as_str(), "die" | "stop" | "destroy" | "remove")
                    && let Some(task) = stats.remove(&event.container_id)
                {
                    task.abort();
                }
                tx.send(AppMessage::DockerEvent(event)).await.map_err(|_| docker_client::ClientError::Unavailable("UI closed".into()))?;
            }
            _ = reconcile.tick() => {
                let containers = client.containers().await?;
                tx.send(AppMessage::Containers(containers)).await.map_err(|_| docker_client::ClientError::Unavailable("UI closed".into()))?;
            }
        }
    }
}

fn spawn_stats(client: DockerClient, tx: mpsc::Sender<AppMessage>, id: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut stream = client.stats(&id);
        while let Some(sample) = stream.next().await {
            match sample {
                Ok(sample) => {
                    let cpu_stats = sample.cpu_stats.unwrap_or_default();
                    let previous = sample.precpu_stats.unwrap_or_default();
                    let cpu_usage = cpu_stats.cpu_usage.unwrap_or_default();
                    let previous_usage = previous.cpu_usage.unwrap_or_default();
                    let memory = sample.memory_stats.unwrap_or_default();
                    let cpu = CpuSample {
                        total: cpu_usage.total_usage.unwrap_or_default(),
                        previous_total: previous_usage.total_usage.unwrap_or_default(),
                        system: cpu_stats.system_cpu_usage.unwrap_or_default(),
                        previous_system: previous.system_cpu_usage.unwrap_or_default(),
                        online_cpus: cpu_stats.online_cpus.map(u64::from).unwrap_or_else(|| {
                            cpu_usage.percpu_usage.as_ref().map_or(1, Vec::len) as u64
                        }),
                    };
                    let memory_cache = memory
                        .stats
                        .as_ref()
                        .and_then(|stats| {
                            stats
                                .get("inactive_file")
                                .or_else(|| stats.get("total_inactive_file"))
                        })
                        .copied()
                        .unwrap_or_default();
                    let mut usage = calculate(
                        &cpu,
                        memory.usage.unwrap_or_default(),
                        memory_cache,
                        memory.limit.unwrap_or_default(),
                    );
                    for network in sample.networks.unwrap_or_default().into_values() {
                        usage.network_rx += network.rx_bytes.unwrap_or_default();
                        usage.network_tx += network.tx_bytes.unwrap_or_default();
                    }
                    for entry in sample
                        .blkio_stats
                        .unwrap_or_default()
                        .io_service_bytes_recursive
                        .unwrap_or_default()
                    {
                        match entry.op.as_deref().map(str::to_ascii_lowercase).as_deref() {
                            Some("read") => usage.block_read += entry.value.unwrap_or_default(),
                            Some("write") => usage.block_write += entry.value.unwrap_or_default(),
                            _ => {}
                        }
                    }
                    usage.pids = sample
                        .pids_stats
                        .and_then(|pids| pids.current)
                        .unwrap_or_default();
                    if tx.try_send(AppMessage::Usage(id.clone(), usage)).is_err() {
                        warn!(container_id = %id, "dropping stats UI update because channel is full");
                    }
                }
                Err(error) => {
                    warn!(container_id = %id, %error, "stats stream ended");
                    break;
                }
            }
        }
    })
}

fn init_tracing(config: &Config) -> Result<()> {
    let path = state_path().context("HOME and XDG_STATE_HOME are unset")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_new(&config.log_level).context("invalid log level")?)
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .init();
    Ok(())
}

fn state_path() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|root| root.join("dxcker/dxcker.log"))
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn new() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}
