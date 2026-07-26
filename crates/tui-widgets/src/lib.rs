use chrono::Utc;
use docker_domain::{Container, HealthStatus, LogStream};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Cell, Clear, List, ListItem, Paragraph, Row, Table, TableState, Tabs, Wrap,
    },
};
use tui_core::{App, DetailTab, FilterField, Focus, InputMode};

const BORDER: Color = Color::DarkGray;
const ACCENT: Color = Color::Cyan;

pub fn draw(frame: &mut Frame<'_>, app: &App) {
    let area = frame.area();
    if area.width < 60 || area.height < 18 {
        frame.render_widget(
            Paragraph::new("dxcker needs at least 60×18\nResize the terminal or press q to quit")
                .alignment(Alignment::Center)
                .block(Block::bordered().title(" dxcker ")),
            area,
        );
        return;
    }
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(55),
            Constraint::Min(9),
            Constraint::Length(1),
        ])
        .split(area);
    let upper = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(22), Constraint::Min(38)])
        .split(vertical[0]);
    projects(frame, app, upper[0]);
    containers(frame, app, upper[1]);
    details(frame, app, vertical[1]);
    status(frame, app, vertical[2]);
    modal(frame, app, area);
}

fn block<'a>(title: &'a str, focused: bool) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if focused { ACCENT } else { BORDER }))
        .title(format!(" {title} "))
}

fn projects(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let projects = app.projects();
    let items = projects.iter().enumerate().map(|(i, (name, count))| {
        let style = if i == app.selected_project {
            Style::default().fg(Color::Black).bg(ACCENT)
        } else {
            Style::default()
        };
        ListItem::new(Line::from(vec![
            Span::styled(format!("{name:<14}"), style),
            Span::styled(format!("{count:>4}"), style),
        ]))
    });
    frame.render_widget(
        List::new(items).block(block("Projects", app.focus == Focus::Projects)),
        area,
    );
}

fn containers(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let wide = area.width >= 150;
    let rows = app.visible().into_iter().map(|container| {
        let mut cells = vec![
            Cell::from(container.name.clone()),
            Cell::from(container.project.clone()),
            Cell::from(container.image.clone()),
            Cell::from(display_status(container)),
            Cell::from(format!("{:.1}%", container.usage.cpu_percent)),
            Cell::from(format!(
                "{}/{}",
                format_bytes(container.usage.memory_bytes),
                format_bytes(container.usage.memory_limit)
            )),
        ];
        if wide {
            cells.extend([
                Cell::from(format!(
                    "↓{} ↑{}",
                    format_bytes(container.usage.network_rx),
                    format_bytes(container.usage.network_tx)
                )),
                Cell::from(format!(
                    "R{} W{}",
                    format_bytes(container.usage.block_read),
                    format_bytes(container.usage.block_write)
                )),
                Cell::from(container.usage.pids.to_string()),
            ]);
        }
        Row::new(cells).style(state_style(container))
    });
    let mut state = TableState::default().with_selected(Some(app.selected));
    let widths = if wide {
        vec![
            Constraint::Percentage(15),
            Constraint::Percentage(12),
            Constraint::Percentage(17),
            Constraint::Length(11),
            Constraint::Length(8),
            Constraint::Length(15),
            Constraint::Length(17),
            Constraint::Length(17),
            Constraint::Length(6),
        ]
    } else if area.width >= 105 {
        vec![
            Constraint::Percentage(19),
            Constraint::Percentage(15),
            Constraint::Percentage(23),
            Constraint::Percentage(19),
            Constraint::Length(8),
            Constraint::Length(11),
        ]
    } else {
        vec![
            Constraint::Percentage(30),
            Constraint::Percentage(20),
            Constraint::Percentage(28),
            Constraint::Length(12),
            Constraint::Length(8),
            Constraint::Length(0),
        ]
    };
    let mut headings = vec!["NAME", "PROJECT", "IMAGE", "STATUS", "CPU", "MEMORY"];
    if wide {
        headings.extend(["NET I/O", "DISK I/O", "PIDS"]);
    }
    let title = format!(
        "Containers · sort:{} {}",
        app.sort_field.title(),
        if app.sort_reverse { "↓" } else { "↑" }
    );
    let table = Table::new(rows, widths)
        .header(Row::new(headings).style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)))
        .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .block(block(&title, app.focus == Focus::Containers));
    frame.render_stateful_widget(table, area, &mut state);
}

fn details(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(3)])
        .split(area);
    let selected = DetailTab::ALL
        .iter()
        .position(|tab| *tab == app.tab)
        .unwrap_or(0);
    let titles = DetailTab::ALL
        .iter()
        .map(|tab| Line::from(tab.title()))
        .collect::<Vec<_>>();
    frame.render_widget(
        Tabs::new(titles)
            .select(selected)
            .style(Style::default().fg(Color::Gray))
            .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
            .divider(" │ ")
            .block(Block::default().borders(Borders::TOP | Borders::LEFT | Borders::RIGHT)),
        chunks[0],
    );
    let block = block(app.tab.title(), app.focus == Focus::Details);
    let Some(container) = app.selected_container() else {
        frame.render_widget(
            Paragraph::new("No containers match the active filters").block(block),
            chunks[1],
        );
        return;
    };
    match app.tab {
        DetailTab::Overview => overview(frame, app, container, chunks[1], block),
        DetailTab::Logs => logs(frame, app, container, chunks[1], block),
        DetailTab::Ports => {
            let lines = container
                .ports
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            frame.render_widget(List::new(lines).block(block), chunks[1]);
        }
        DetailTab::Networks
        | DetailTab::Volumes
        | DetailTab::Environment
        | DetailTab::Processes => {
            let details = app.details.get(&container.id);
            let lines: Vec<String> = match (app.tab, details) {
                (_, None) => vec!["Loading…".into()],
                (DetailTab::Networks, Some(d)) => d
                    .networks
                    .iter()
                    .map(|n| {
                        format!(
                            "{}  ip={}  gateway={}  mac={}",
                            n.name, n.ip_address, n.gateway, n.mac_address
                        )
                    })
                    .collect(),
                (DetailTab::Volumes, Some(d)) => d
                    .mounts
                    .iter()
                    .map(|m| {
                        format!(
                            "{}  {} → {}  {} {}",
                            m.kind,
                            m.source,
                            m.destination,
                            m.mode,
                            if m.read_write { "rw" } else { "ro" }
                        )
                    })
                    .collect(),
                (DetailTab::Environment, Some(d)) => d.environment.clone(),
                (DetailTab::Processes, Some(d)) => {
                    let mut lines = vec![d.processes.titles.join("  ")];
                    lines.extend(d.processes.rows.iter().map(|row| row.join("  ")));
                    lines
                }
                _ => Vec::new(),
            };
            frame.render_widget(List::new(lines).block(block), chunks[1]);
        }
    }
}

fn overview(frame: &mut Frame<'_>, app: &App, c: &Container, area: Rect, block: Block<'_>) {
    let uptime = c
        .started_at
        .map(|start| {
            let seconds = (Utc::now() - start).num_seconds().max(0);
            format!(
                "{}d {:02}h {:02}m",
                seconds / 86_400,
                seconds / 3_600 % 24,
                seconds / 60 % 60
            )
        })
        .unwrap_or_else(|| "—".into());
    let memory = format!(
        "{} / {}",
        format_bytes(c.usage.memory_bytes),
        format_bytes(c.usage.memory_limit)
    );
    let cpu_history = app
        .history
        .get(&c.id)
        .map(|items| {
            items
                .iter()
                .map(|usage| usage.cpu_percent)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let memory_history = app
        .history
        .get(&c.id)
        .map(|items| {
            items
                .iter()
                .map(|usage| usage.memory_bytes as f64)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!(
                "Name {}  Project {}  ID {}",
                c.name,
                c.project,
                short_id(&c.id)
            )),
            Line::from(format!(
                "Image {}  State {}  Health {}",
                c.image, c.state, c.health
            )),
            Line::from(format!(
                "Uptime {uptime}  Restarts {}  PIDs {}",
                c.restart_count, c.usage.pids
            )),
            Line::from(format!("CPU {:.1}%  Memory {memory}", c.usage.cpu_percent)),
            Line::from(format!(
                "Network ↓{} ↑{}  Disk R{} W{}",
                format_bytes(c.usage.network_rx),
                format_bytes(c.usage.network_tx),
                format_bytes(c.usage.block_read),
                format_bytes(c.usage.block_write)
            )),
            Line::from(format!("CPU history  {}", sparkline(&cpu_history))),
            Line::from(format!("MEM history  {}", sparkline(&memory_history))),
        ])
        .block(block)
        .wrap(Wrap { trim: false }),
        area,
    );
}

fn logs(frame: &mut Frame<'_>, app: &App, c: &Container, area: Rect, block: Block<'_>) {
    let search = app.log_search.to_lowercase();
    let mut entries = if app.multi_logs {
        app.logs
            .iter()
            .flat_map(|(id, lines)| {
                let name = app
                    .containers
                    .iter()
                    .find(|container| &container.id == id)
                    .map(|container| container.name.as_str())
                    .unwrap_or(id.as_str());
                lines.iter().map(move |line| (name, line))
            })
            .collect::<Vec<_>>()
    } else {
        app.logs
            .get(&c.id)
            .into_iter()
            .flatten()
            .map(|line| (c.name.as_str(), line))
            .collect::<Vec<_>>()
    };
    entries.sort_by_key(|(_, line)| line.timestamp);
    let lines = entries
        .into_iter()
        .filter(|(_, line)| {
            let text = line.text.to_lowercase();
            let warning = text.contains("warn");
            let error = ["error", "fatal", "panic"]
                .iter()
                .any(|value| text.contains(value));
            (search.is_empty() || text.contains(&search))
                && match (app.warnings_only, app.errors_only) {
                    (false, false) => true,
                    (true, false) => warning,
                    (false, true) => error,
                    (true, true) => warning || error,
                }
        })
        .map(|(name, line)| {
            let prefix = if app.show_timestamps {
                line.timestamp
                    .map(|t| format!("{} ", t.format("%H:%M:%S%.3f")))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let color = match line.stream {
                LogStream::Stderr => Color::Red,
                _ => Color::Reset,
            };
            let source = if app.multi_logs {
                format!("{name:<16} ")
            } else {
                String::new()
            };
            ListItem::new(format!("{prefix}{source}{}", line.text))
                .style(Style::default().fg(color))
        })
        .collect::<Vec<_>>();
    let title = format!(
        "{}  [{}{}{}{}]",
        app.tab.title(),
        if app.log_paused { "paused " } else { "live " },
        if app.warnings_only { "warn " } else { "" },
        if app.errors_only { "error" } else { "" },
        if app.multi_logs { " multi" } else { "" }
    );
    let block = block.title(format!(" {title} "));
    let visible = area.height.saturating_sub(2) as usize;
    let skip = if app.log_follow {
        lines.len().saturating_sub(visible)
    } else {
        0
    };
    frame.render_widget(List::new(lines.into_iter().skip(skip)).block(block), area);
}

fn status(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let search_status = (!app.filters.query.is_empty()).then(|| {
        format!(
            "search: “{}” · {} matches · c clear",
            app.filters.query,
            app.visible().len()
        )
    });
    let message = app
        .error
        .as_deref()
        .or_else(|| app.alerts.back().map(String::as_str))
        .or(search_status.as_deref())
        .or(app.status.as_deref())
        .unwrap_or("j/k move  / search  c clear  o sort  l logs  s start/stop  ? help  q quit");
    let style = if app.error.is_some() {
        Style::default().fg(Color::Red)
    } else if !app.alerts.is_empty() {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(Paragraph::new(message).style(style), area);
}

fn modal(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let (title, body) = match &app.mode {
        InputMode::Normal => return,
        InputMode::Search(value) => (
            " Global Search ",
            format!(
                "Search name, image, project, ID, state, health, status, ports, labels:\n{value}_\nEnter apply · Esc clear"
            ),
        ),
        InputMode::LogSearch(value) => (" Log search ", format!("Contains: {value}_\nEnter apply · Esc clear")),
        InputMode::Filters(field) => {
            let marker = |f| if *field == f { "›" } else { " " };
            (" Filters ", format!(
                "{} Name: {}\n{} Image: {}\n{} State: {}\n{} Health: {}\n\nType to edit · Space cycles · Tab next · Esc close",
                marker(FilterField::Name), app.filters.name,
                marker(FilterField::Image), app.filters.image,
                marker(FilterField::State), app.filters.state.map(|v| v.to_string()).unwrap_or_else(|| "all".into()),
                marker(FilterField::Health), app.filters.health.map(|v| v.to_string()).unwrap_or_else(|| "all".into()),
            ))
        }
        InputMode::Help => (" Help ", "j/k move           Enter inspect\n←/→ focus          Tab/Shift-Tab details\n/ global search    f advanced filters\nc clear filters    o sort · v direction\nl logs             s start/stop · r restart\np pause/unpause    x kill · d remove\n! dismiss alert    ? help · q quit\nLogs: m multi · Space pause · a follow · / search · e errors · w warnings · t timestamps\nEsc cancel/back".into()),
        InputMode::Confirm { action, name, .. } => (" Confirm ", format!("{action:?} container “{name}”?\n\nPress y to confirm · n/Esc to cancel")),
    };
    let modal = centered(
        area,
        58,
        match app.mode {
            InputMode::Help => 17,
            InputMode::Filters(_) => 11,
            _ => 7,
        },
    );
    frame.render_widget(Clear, modal);
    frame.render_widget(
        Paragraph::new(body)
            .block(Block::bordered().title(title))
            .wrap(Wrap { trim: false }),
        modal,
    );
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height.min(area.height)),
        Constraint::Fill(1),
    ])
    .split(area);
    Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width.min(area.width)),
        Constraint::Fill(1),
    ])
    .split(vertical[1])[1]
}

fn display_status(c: &Container) -> String {
    if matches!(
        c.health,
        HealthStatus::Healthy | HealthStatus::Unhealthy | HealthStatus::Starting
    ) {
        c.health.to_string()
    } else {
        c.state.to_string()
    }
}

fn state_style(c: &Container) -> Style {
    match (c.health, c.state) {
        (HealthStatus::Unhealthy, _) => Style::default().fg(Color::Red),
        (_, docker_domain::ContainerState::Restarting) => Style::default().fg(Color::Yellow),
        (_, docker_domain::ContainerState::Exited | docker_domain::ContainerState::Dead) => {
            Style::default().fg(Color::DarkGray)
        }
        (HealthStatus::Healthy, _) => Style::default().fg(Color::Green),
        _ => Style::default(),
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn sparkline(values: &[f64]) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if values.is_empty() {
        return "waiting for samples…".into();
    }
    let max = values.iter().copied().fold(0.0_f64, f64::max).max(1.0);
    values
        .iter()
        .rev()
        .take(48)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|value| BARS[((value / max * 7.0).round() as usize).min(7)])
        .collect()
}

fn short_id(id: &str) -> &str {
    &id[..id.len().min(12)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_is_bounded_and_handles_empty_history() {
        assert!(sparkline(&[]).contains("waiting"));
        assert_eq!(
            sparkline(&(0..100).map(f64::from).collect::<Vec<_>>())
                .chars()
                .count(),
            48
        );
    }
}
