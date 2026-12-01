# Contributing to FLint

Thanks for helping! A few things to know before you open a pull request.

## Licensing of contributions

FLint's two parts have different licences (see [LICENSE.md](LICENSE.md)):

- Contributions to **`plugin/`** are licensed under the **GNU AGPL v3 or later**, like the rest of the plugin.
- Contributions to **`daemon/`** are licensed under the **MIT** licence, like the rest of the daemon.
- Contributions elsewhere (docs, CI, installers, scripts) are under MIT unless the file says otherwise.

By opening a pull request you agree that your contribution is licensed this way. Please don't add code you don't have the right to contribute, or code under a licence incompatible with the part you change (for example GPL-only code in `daemon/`).

New source files in `plugin/` start with the same SPDX header as the existing ones (`// SPDX-License-Identifier: AGPL-3.0-or-later`).

## Before you open a pull request

- Read [ARCHITECTURE.md](ARCHITECTURE.md). The daemon's localhost API (§5.4) is a contract with the plugin: changes to it must keep `api_version` rules (additive changes only, unless the version is bumped) and update both sides plus §5.4.
- Daemon: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` must pass. CI runs them on Windows, macOS (Apple Silicon and Intel) and Linux.
- Plugin: it must build on Windows and macOS (CI builds both and validates the Audio Unit). Never block the audio thread or the message thread, and never send an `Origin` header to the daemon.
- Everything must keep working on **both Windows and macOS**: paths from either OS can appear in `.flp` files and sessions.
- Update [FLint_Dev_Checklist.md](FLint_Dev_Checklist.md) when you finish or add an item.

## Releases

The version lives in [`VERSION`](VERSION) (and must match `daemon/Cargo.toml`; CI checks). Pushing a tag `v<VERSION>` builds and publishes a GitHub Release; pushing a `release/**` branch runs the same build as a dry run.
