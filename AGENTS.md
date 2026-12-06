# AGENTS.md

Working conventions for AI agents (and humans) contributing to RSIS.

## What this project is

RSIS is a cross-platform installer compiler + runtime written in Rust.
`installer.toml` → semantic validation → Install IR → single self-contained
executable (Windows end-to-end in Milestone 1; macOS/Linux skeletons).
Design documents under `docs/` are **normative**: when code and docs disagree,
fix the docs deliberately, then the code — never let them drift silently.

## Commands

```console
cargo build                          # whole workspace
cargo test                           # all unit + integration tests
cargo clippy --all-targets           # lint (must be clean)
cargo fmt --check                    # formatting

# Cross-check non-host platform code (Linux targets are installed):
cargo check --target x86_64-unknown-linux-gnu
# macOS: requires `rustup target add aarch64-apple-darwin` (check only, no link)

# End-to-end suite (Windows host only). The suite executes real setup
# binaries, so build the release stubs first:
cargo build --release -p rsis-runtime -p rsis-uninstaller
cargo test --test e2e

# Build a sample package and exercise it:
cargo run -p rsis-cli -- build apps/rsis-cli/examples/basic/installer.toml
```

## Workspace rules

- `crates/*` are library crates. `apps/*` are binary entry points
  (`rsis-cli`, `rsis-runtime`, `rsis-uninstaller`).
- `apps/rsis-cli` embeds prebuilt runtime/uninstaller stubs in
  `apps/rsis-cli/assets/`; after changing runtime/uninstaller code, refresh them
  with `scripts/update-embedded-stubs.ps1` and rebuild the CLI. Packaging uses
  the embedded stubs by default (plus PE resource branding); `--stubs-from-source`
  is the explicit development override.
- Apps may depend only on `crates/*`. Apps must **not** depend on each other.
  `rsis-builder` (a library) invokes `cargo build -p rsis-runtime` /
  `-p rsis-uninstaller` to produce stub binaries — they are build *objects*,
  not code dependencies.
- Dependency direction: `rsis-ir` is the base (no workspace deps);
  `rsis-config` → `rsis-compiler` → {`rsis-workflow`, `rsis-actions`,
  `rsis-transaction`, `rsis-package`, `rsis-platform`} → `rsis-builder` → apps.
  No cycles.
- Platform crates (`rsis-platform-*`) must compile on **all** hosts: put native
  code behind `#[cfg(target_os = "...")]` modules and provide a stub backend
  that returns `NotImplemented`/`UnsupportedPlatform` errors otherwise.
- Runtime has **zero external runtime dependencies**: only compile-time
  crates (`serde`, `toml`, `ciborium`, `zstd`, `sha2`, `uuid`, `clap`,
  `thiserror`, `glob`, `windows`). Build-time-only tools (e.g. `winres` for the
  runtime manifest) are acceptable as `[build-dependencies]` and never ship.
  Never add a crate that requires shipping DLLs, script interpreters, or
  network services at install time.

## Conventions

- Edition 2024, `workspace = true` inheritance for version/license/metadata.
- Config schema (`installer.toml`): keys and enum values are lowercase
  `kebab-case` (Cargo-manifest style); Rust struct field identifiers stay
  `snake_case` and rely on `#[serde(rename_all = "kebab-case")]`. Policy values
  are verbs (`fail`, `skip`, `abort`); booleans are predicates (`allow-*`,
  `remove-*`, `never-*`, `restart-*`). One concept keeps one name across
  sections. Runtime expression variables (`${install_dir}`) remain
  `snake_case` — they are identifiers, not config keys.
- Errors: `thiserror` enums per crate; `rsis-ir::RsisError` is the cross-crate
  umbrella. No `unwrap()`/`expect()`/`panic!()` in runtime or library code
  paths — return errors; installer code must always be able to roll back.
  `RsisError::message()` is the text for the person running a generated
  binary; `Display` adds the category for logs.
- Command lines (`rsis`, the setup runtime, the uninstaller) follow the
  contract in `docs/architecture.md`: clap derive with a doc comment on every
  command and switch, `-V/--version`, conflicting switches rejected by the
  parser, results on stdout and diagnostics on stderr, exit codes 0/1/2/3.
  Windows-style `/SWITCH` aliases go through `rsis-platform::command_line`,
  never a hand-written `match` in an app. Console output is best-effort
  (`writeln!` with the result ignored): `println!`/`eprintln!` panic when a
  process has no console, which would replace the real exit code.
- Action implementations live in `rsis-actions`; every action MUST have unit
  tests covering the success, failure, and rollback path.
- Windows API code goes in `rsis-platform-windows`, never scattered into
  actions or runtime. Use the `windows` crate with narrow feature flags.
  The GUI wizard follows the same rule: Win32 window/control primitives live
  in `rsis-platform-windows` behind the `rsis-platform::ui::WizardSurface`
  contract; page logic lives in `rsis-ui`; the runtime only wires them.
- Registry in tests: only under `HKCU\Software\RsisTest\`. Always clean up and
  assert cleanup. Filesystem in tests: only under `std::env::temp_dir()`.
- Release profile is size-optimized (`opt-level = "z"`, LTO, strip) — the
  runtime stub becomes part of every shipped setup exe; avoid heavyweight
  dependencies.

## Security invariants (never regress)

1. Extraction canonicalizes every target path; reject `..` escapes, absolute
   path injection, and reparse/symlink traps (Zip-Slip family).
2. Every payload file carries a SHA-256; verify before trusting.
3. Never invoke `cmd.exe`/PowerShell to perform system operations — use the
   Windows API layer.
4. Environment changes (esp. PATH) are recorded for exact-undo; uninstall
   removes only entries this product added.

## When you change…

- The TOML schema → update `docs/config-reference.md` + `rsis-config` tests.
- Actions/expressions → update `docs/workflow-dsl.md` + compatibility matrix
  (`docs/nsis-analysis/compatibility.toml`).
- The package format → bump the format version and update
  `docs/package-format.md`; readers must reject unknown newer versions.
- Behavior visible to users → update `README.md` examples.
- The command line of any program → update the CLI section of `README.md`, the
  command-line contract in `docs/architecture.md`, and the tests next to the
  parser (`cli` tests in `apps/rsis-runtime`, `tests/e2e.rs`).

## Known milestone-1 limitations

- GUI wizard is pages-driven with a worker-thread install, live progress and
  in-install cancellation with rollback (checked between actions; a single
  long action finishes before cancellation takes effect). Uninstaller
  confirmation and per-package branding resources landed; MUI-style
  theming/callbacks are pending.
- No Authenticode signing (intentionally skipped; pipeline documented in
  `docs/package-format.md`).
- Windows services are implemented through SCM in `rsis-platform-windows`
  (`service.install/start/stop/remove`, cleanup on uninstall). launchd/systemd
  service actions are compile-rejected until the macOS/Linux backends land.
- Linux/macOS backends are minimal skeletons; do not assume they execute on
  the Windows dev host.
