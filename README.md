# dxcker

[![CI](https://github.com/alanersia/dxcker/actions/workflows/ci.yml/badge.svg)](https://github.com/alanersia/dxcker/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust: 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org/)

`dxcker` is an open-source, keyboard-first Docker operations cockpit for people
who have outgrown `docker ps`. It groups Compose workloads, keeps unhealthy and
restarting containers visible, streams resource usage and logs, and performs
common lifecycle actions without leaving the terminal.

The main table includes live CPU, memory, network I/O, disk I/O, and process
counts on wide terminals. Overview keeps compact CPU/memory history sparklines,
while Logs can merge every filtered container into one searchable stream.

> **Status:** early MVP. Linux and the local `/var/run/docker.sock` endpoint are
> supported.

## Screenshot

<!-- Replace this block with docs/screenshots/overview.png when the first release screenshot is captured. -->

```text
┌ Projects ──────────┬ Containers ──────────────────────────────────────────┐
│ all             30 │ NAME       PROJECT     STATUS       CPU      MEMORY │
│ collamn          8 │ api        collamn     healthy      3%       220 MB │
│ zapvision        6 │ worker     zapvision   restarting   87%      280 MB │
│ orphaned         3 │ redis      orphaned    running      0%        32 MB │
├────────────────────┴──────────────────────────────────────────────────────┤
│ Overview │ Logs │ Ports │ Networks │ Volumes │ Env │ Processes           │
│ Selected container details or live logs                                  │
└───────────────────────────────────────────────────────────────────────────┘
```

## Architecture

Docker API types stop at `docker-client`; the renderer only reads application
state. Bounded channels apply backpressure to lifecycle events and shed
replaceable stats/log redraws when the terminal cannot keep up.

```mermaid
flowchart LR
    D[Docker socket] --> C[docker-client]
    C --> E[docker-events]
    C --> S[docker-stats]
    C --> L[docker-logs]
    C --> A[docker-actions]
    E & S & L & A --> Q[bounded Tokio channels]
    Q --> T[tui-core state]
    T --> W[tui-widgets / Ratatui]
    P[docker-projects] --> T
    CFG[app-config] --> CLI[apps/cli]
    CLI --> C
```

The Cargo workspace is split by responsibility:

- `apps/cli` owns startup, terminal cleanup, tasks, and keyboard dispatch.
- `docker-domain` contains Docker-independent types and filtering rules.
- `docker-client`, `docker-events`, `docker-stats`, `docker-logs`,
  `docker-projects`, and `docker-actions` contain Docker operations.
- `tui-core` owns event-driven state; `tui-widgets` renders it.
- `app-config` loads and validates user settings.

## Installation

Requirements:

- Rust stable (Ratatui 0.30 currently requires Rust 1.88 or newer)
- Docker Engine with a local Unix socket
- permission to access `/var/run/docker.sock`

```bash
git clone https://github.com/alanersia/dxcker
cd dxcker
cargo install --path apps/cli
dxcker
```

To run without installing:

```bash
cargo run --release -p dxcker
```

## Usage and configuration

No arguments are required. `dxcker` automatically discovers all containers,
including stopped containers, and groups them by
`com.docker.compose.project`.

```bash
dxcker --help
dxcker --log-lines 20000 --refresh-ms 250 --log-level dxcker=debug
dxcker --config ./dxcker.toml
```

The default configuration path is
`$XDG_CONFIG_HOME/dxcker/config.toml`, or `~/.config/dxcker/config.toml`:

```toml
log_lines = 10000
log_level = "info"
refresh_ms = 250
```

CLI flags override the file. Logs from dxcker itself are written to
`$XDG_STATE_HOME/dxcker/dxcker.log`, or
`~/.local/state/dxcker/dxcker.log`.

## Keybindings

| Key | Action |
| --- | --- |
| `j` / `k`, arrows | Move selection |
| Left / Right | Focus projects, containers, or details |
| Enter | Inspect selected container |
| `l` | Open live logs |
| `s` | Start or stop |
| `r` | Restart |
| `p` | Pause or unpause |
| `x` | Kill, after confirmation |
| `d` | Remove, after confirmation |
| `/` | Container search; log search while viewing logs |
| `f` | Filters; Tab changes field and Space cycles enum values |
| `c` | Clear search and all filters |
| `o` / `v` | Cycle sort column / reverse sort direction |
| `!` | Dismiss the latest status-change alert |
| Tab / Shift-Tab | Switch detail tabs |
| `?` | Help |
| `q` | Quit |
| Esc | Cancel or close |

In Logs, `m` toggles a merged multi-container stream, Space pauses updates,
`a` toggles follow mode, `e` and `w` filter errors and warnings, and `t`
toggles timestamps.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo run -p dxcker
```

## Docker socket security

Access to the Docker socket is effectively root access: a process controlling
Docker can mount the host filesystem or start privileged containers. Do not
make the socket world-writable and do not grant Docker-group membership to
untrusted users. `dxcker` never changes socket permissions and confirms kill
and remove actions before sending them.

The Environment tab can reveal secrets passed to a container. Environment
values and container log payloads are not written to dxcker's tracing log.

## Roadmap

- Saved filter views and themes
- Remote Docker contexts with explicit TLS configuration
- Release packages for common Linux distributions
- Better high-volume log virtualization

## Contributing and security

Contributions are welcome; read [CONTRIBUTING.md](CONTRIBUTING.md) before
opening a pull request. Please report vulnerabilities privately as described
in [SECURITY.md](SECURITY.md), and follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

dxcker is licensed under the [MIT License](LICENSE). See
[CHANGELOG.md](CHANGELOG.md) for release history.
