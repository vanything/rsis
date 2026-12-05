# RSIS — Rust Installer

RSIS is a cross-platform, native installer **compiler and runtime** written in Rust,
inspired by the full capability model of NSIS and Inno Setup, but rebuilt around a
typed, declarative, transactional core.

- **One TOML file** — `installer.toml` describes the whole product: metadata,
  components, tasks, files, directories, shortcuts, registry, environment,
  workflow logic, hooks, upgrade, and uninstall behavior.
- **Compiled, not interpreted** — the compiler validates the config, checks
  semantics (references, cycles, platform capabilities), and emits a typed
  **Install IR** that is packed into the package manifest. The runtime never
  parses user TOML.
- **Self-contained output** — a single executable per platform: Rust runtime
  stub + manifest + compressed payload. No script interpreters, no WebView,
  no redistributables, no PowerShell on the target machine.
- **Transactional installs** — every action is journaled (WAL). Failures roll
  back; crashed installers resume or revert on next start; uninstall works
  without the original setup package.

## Status

Milestone 1 — see [docs/roadmap.md](docs/roadmap.md).

| Platform | State |
|---|---|
| Windows (x64) | End-to-end: build → silent/passive install → upgrade → repair (`--repair` re-deploys payload; locked files closed/restarted via Restart Manager) → uninstall, with rollback and crash recovery. Windows services (`service.*` via SCM) install/start/stop/remove and are cleaned up on uninstall. |
| Linux | Skeleton backend, minimal capabilities, verified via cross `cargo check` |
| macOS | Skeleton backend, minimal capabilities, verified via cross `cargo check` |

The Windows GUI wizard is pages-driven (`welcome/license/components/tasks/
directory/summary`, implicit progress/finish), runs the install on a worker
thread, shows live progress, and supports in-install cancellation with
rollback (checked between actions; a single long action finishes first).
Per-package setup icons and version/company resources come from `[build] icon`
and `[package]`; interactive uninstallers show a native confirmation dialog
(`--silent`/`--passive` bypass it). DLL registration and `SharedDLLs` reference
counting are implemented on Windows. MUI-style theming/callbacks are still pending.
Authenticode signing is intentionally skipped; native package formats
(MSI/PKG/DMG/AppImage/DEB/RPM) are planned for later milestones.

## Standalone `rsis.exe`

The release `rsis.exe` embeds default runtime/uninstaller stubs. Copy that single
executable to a Windows machine without Rust, cargo, or this source tree and it
can still produce installers:

```console
rsis.exe build installer.toml
```

By default the builder always uses the embedded stubs and patches per-package
icon, version, publisher, and description resources without external tools.
This makes the same `rsis.exe` deterministic regardless of the host toolchain.
Developers can explicitly opt into a source build of the stubs:

```console
rsis.exe build installer.toml --stubs-from-source
```

After changing runtime/uninstaller code, refresh the embedded stubs and rebuild
the CLI:

```console
scripts\update-embedded-stubs.ps1
cargo build --release -p rsis-cli
```

## Quick start

```console
# Build the CLI (from this repository)
cargo build --release -p rsis-cli

# Validate and build an example installer package
rsis validate apps/rsis-cli/examples/basic/installer.toml
rsis build apps/rsis-cli/examples/basic/installer.toml

# Run the generated installer silently, then uninstall it
apps\rsis-cli\examples\basic\out\RSIS Basic-Setup.exe --silent
apps\rsis-cli\examples\basic\out\RSIS Basic-Setup.exe --uninstall --silent
```

## Packaging a real executable (hello example)

`apps/rsis-cli/examples/hello` packages an actual Win32 executable instead of
text stand-ins. The demo app source is `app-src/main.rs`; `build.cmd` compiles
it with `rustc` (GUI subsystem: a MessageBox stays open until dismissed), filters out `*.pdb` via `[[files]] exclude`, builds the setup,
and installs it silently:

```console
apps\rsis-cli\examples\hello\build.cmd

# double-clicking the setup opens the native GUI wizard (default-mode = "gui");
# pages (welcome/license/components/directory/summary) come from installer.toml;
# installation runs on a worker thread with a live percentage/step/detail log
# installs to %LOCALAPPDATA%\Programs\RSIS Hello (creates a desktop shortcut)
apps\rsis-cli\examples\hello\out\RSIS Hello-Setup.exe --silent
& "$env:LOCALAPPDATA\Programs\RSIS Hello\hello.exe" installed-ok

# uninstall
& "$env:LOCALAPPDATA\Programs\RSIS Hello\.rsis\uninstall.exe" --silent
```

## CLI

| Command | Description |
|---|---|
| `rsis build <installer.toml>` | Compile config, pack files, produce the setup executable |
| `rsis validate <installer.toml>` | Parse + full semantic validation, no output written |
| `rsis plan <installer.toml>` | Print the install plan: actions, files, registry, capabilities |
| `rsis inspect <setup.exe>` | Read a built package: metadata, files, actions, integrity |

Generated installers accept:

| Option | Description |
|---|---|
| `--silent` / `--passive` | Suppress (all / most) interaction; console progress in passive |
| `--gui` | Run the native Win32 wizard (default when `[runtime] default-mode = "gui"`) |
| `--dir <path>` | Override install directory |
| `--components a,b` | Override component selection |
| `--tasks a,b` | Override task selection |
| `--profile <id>` | Select a preconfigured install profile |
| `--extract <dir>` | Extract payload only, no system changes |
| `--repair` | Re-deploy all selected payload files and re-apply actions, even for the same version |
| `--uninstall` | Run uninstallation (works standalone from `.rsis\` too) |
| `--log <file>` | Copy the install log to a specific path |
| `/S`, `/SILENT`, `/VERYSILENT` | NSIS-compatible aliases for `--silent` |
| `/REPAIR` | NSIS-compatible alias for `--repair` |
| `/D=<path>` | NSIS-compatible alias for `--dir <path>` (must be the last argument, unquoted) |

## Repository layout

```
crates/   public library crates (rsis-*)
apps/     binary entry points: rsis-cli, rsis-runtime, rsis-uninstaller;
          sample installer configs live in apps/rsis-cli/examples/
docs/     normative design documents
```

End-to-end tests live in `apps/rsis-cli/tests/e2e.rs` (see `AGENTS.md` for the
pre-build step).

See [docs/architecture.md](docs/architecture.md) for the full architecture,
[docs/config-reference.md](docs/config-reference.md) for the TOML schema, and
[docs/workflow-dsl.md](docs/workflow-dsl.md) for the expression language and
runtime action system.

## Core principles

1. **Compile early** — anything that can be checked at build time is: reference
   resolution, dependency cycles, platform capability mismatch, path template
   expansion. Linux config using `registry.*` fails the build, not the install.
2. **Typed IR** — actions are Rust enums with exhaustive matching; no
   stringly-typed opcode dispatch.
3. **Least privilege** — user-scope installs run unelevated; elevation happens
   only when declared and needed (`[runtime] execution-level`).
4. **Everything reversible** — actions implement prepare/record/rollback; the
   journal survives crashes.
5. **Defense in depth** — per-file SHA-256, manifest hash, path canonicalization
   (Zip-Slip, reparse points), no shell invocation for system operations.
