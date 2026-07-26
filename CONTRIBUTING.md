# Contributing to dxcker

Thanks for helping improve dxcker. Bug reports, focused feature proposals,
documentation fixes, and code contributions are welcome.

## Before opening a pull request

For substantial changes, open an issue first so the design and scope can be
agreed on. Keep pull requests focused and avoid unrelated refactors.

You need Rust 1.88 or newer, Docker Engine, and permission to access the local
Docker socket.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --locked
```

Run the application locally with:

```bash
cargo run -p dxcker
```

## Architecture rules

- Keep Bollard and Docker API types out of the TUI crates.
- Keep renderer work non-blocking; Docker streams must use bounded channels.
- Add focused tests for state transitions, calculations, filtering, or actions.
- Never include container environment values, logs, credentials, or socket
  contents in issues and test fixtures.

## Pull requests

Describe the user-visible change, how it was tested, and any security impact.
By contributing, you agree that your contribution is licensed under the
project's [MIT License](LICENSE).
