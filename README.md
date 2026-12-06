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
and installs it silently. `[build] icon` brands the setup, the uninstaller and
the wizard with `app.ico`; the same file is shipped and used as the desktop
shortcut icon:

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

All three programs follow the same conventions: `--kebab-case` switches with a
one-line description in `-h/--help`, `-V/--version`, results on stdout,
progress and `error:`/`warning:` diagnostics on stderr, and exit code 2 for a
command line that is wrong.

### `rsis` — compiler and package tools

| Command | Description |
|---|---|
| `rsis build <installer.toml>` | Compile config, pack files, produce the setup executable |
| `rsis validate <installer.toml>` | Parse + full semantic validation, no output written |
| `rsis plan <installer.toml>` | Print the install plan: actions, files, registry, capabilities |
| `rsis inspect <setup.exe>` | Read a built package: metadata, files, actions, integrity |

| Option | Commands | Description |
|---|---|---|
| `--target <windows\|macos\|linux>` | `build`, `validate`, `plan` | Target platform (default: the host). `build` can only produce the host platform. |
| `--stubs-from-source` | `build` | Build the runtime and uninstaller from this source tree instead of using the embedded stubs |
| `--runtime-stub <path>`, `--uninstaller-stub <path>` | `build` | Use these stub executables; also read from `RSIS_RUNTIME_BIN` and `RSIS_UNINSTALLER_BIN` |
| `--files`, `--actions` | `inspect` | List the payload files / the actions and their execution order |
| `--verify` | `inspect` | Verify the SHA-256 of every payload file |
| `--json` | `inspect` | Print JSON instead of text (always with files and actions) |

### Generated setup executable

| Switch | Description |
|---|---|
| `--silent` | Install without any user interface; prints nothing on success |
| `--passive` | Install with progress on the console and no prompts |
| `--gui` | Run the native Win32 wizard |
| `--dir <dir>` | Install directory (needs `[install] allow-directory-override`) |
| `--components <id,…>`, `--tasks <id,…>` | Override the selection; repeat the switch or separate ids with commas |
| `--profile <id>` | Apply a preconfigured profile |
| `--extract <dir>` | Write the payload to a directory without installing anything (needs `[runtime] allow-extract`) |
| `--repair` | Redeploy the files and rerun the actions of an installed version |
| `--uninstall` | Run the uninstaller of the installed package and return its exit code |
| `--lang <id>` | Language for messages and the wizard |
| `--log <file>` | Copy the install log to a file |
| `-h/--help`, `-V/--version` | Help; `<name> <version>` of the package |

- The mode is the first that applies: an explicit mode switch, the selected
  profile's `mode`, then `[runtime] default-mode`.
- Switches that do not belong together are rejected before anything runs, for
  example `--silent --passive`, `--uninstall --dir`, or `--extract` with any
  other switch. Component, task, profile and language ids are checked against
  the package and listed in `--help`.
- After an install that had to defer in-use files to the next restart
  (`restart-replace`), stdout ends with `restart required: …`.
- A package with `execution-level = "require-administrator"` starts itself
  elevated through UAC, waits for that run and returns its exit code. For
  unattended deployments start it from an elevated context.

#### Windows-style aliases

`/SWITCH` arguments from NSIS and Inno Setup are accepted, case-insensitively:

| Alias | Canonical switch | Comes from |
|---|---|---|
| `/S`, `/VERYSILENT` | `--silent` | NSIS, Inno Setup |
| `/SILENT`, `/PASSIVE` | `--passive` | Inno Setup (`/SILENT` keeps visible progress) |
| `/SUPPRESSMSGBOXES` | with `/SILENT` or `/VERYSILENT`: no change; alone: `--silent` | Inno Setup |
| `/D=<path>`, `/DIR=<path>` | `--dir <path>` | NSIS, Inno Setup |
| `/COMPONENTS=`, `/TASKS=`, `/PROFILE=` | `--components=`, `--tasks=`, `--profile=` | Inno Setup |
| `/LANG=`, `/LOG=` | `--lang=`, `--log=` | NSIS and Inno Setup, Inno Setup |
| `/UNINSTALL`, `/REPAIR`, `/GUI` | `--uninstall`, `--repair`, `--gui` | RSIS |
| `/?`, `/HELP` | `--help` | Windows, Inno Setup |

`/D=` follows the NSIS rule: the path may stay unquoted even with spaces
(`setup.exe /S /D=C:\Program Files\App`), and switches after it are still
parsed (`setup.exe /S /D=C:\Program Files\App /LOG=C:\temp\setup.log`). Other
NSIS/Inno switches such as `/NCRC` or `/NORESTART` are unknown arguments.

#### Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Failure: changes were rolled back, or the user cancelled |
| 2 | Usage error: unknown or conflicting switch, unknown id |
| 3 | An interrupted earlier installation was rolled back and nothing was installed; run setup again |

### Uninstaller (`<install dir>\.rsis\uninstall.exe`)

| Switch | Description |
|---|---|
| (none) | Ask for confirmation, then remove the package |
| `--silent` / `/S` | Remove without any user interface; prints nothing on success |
| `--passive` | Print one line per removal step, then `done:` on stdout |

It also accepts `-h/--help`, `-V/--version` and `/SILENT`, prints
`restart required: …` when files in use are removed after the next restart,
and uses exit codes 0, 1 and 2 the same way setup does.
`setup.exe --uninstall [--silent\|--passive]` runs it and returns its exit code;
Add/Remove Programs gets both `UninstallString` and `QuietUninstallString`.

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
