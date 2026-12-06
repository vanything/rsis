# Architecture

RSIS is an installer **compiler** plus an installer **runtime**, sharing a typed
Intermediate Representation (Install IR). This document is normative.

## Two pipelines

### Compile-time (host machine, `rsis build`)

```
installer.toml
   鈹?   鈻?rsis-config        parse TOML 鈫?typed config structs, span-preserving diagnostics
   鈹?   鈻?rsis-compiler      semantic analysis 鈫?Install IR
   鈹?             路 unique ids, reference resolution (call/then/else targets)
   鈹?             路 component/task dependency DAG (cycle detection)
   鈹?             路 platform capability check (registry.* on Linux = build error)
   鈹?             路 path template static expansion
   鈹?             路 per-entry uninstall policy derivation
   鈹?             路 change-plan generation (for `rsis plan` / `rsis inspect`)
   鈻?rsis-builder       1. cargo build --release -p rsis-runtime -p rsis-uninstaller
   鈹?             2. gather payload files (glob), hash + compress (zstd)
   鈹?             3. serialize manifest (CBOR)
   鈹?             4. write package: PE stub + header + manifest + payload + footer
   鈻?Setup.exe (RPK)
```

### Run-time (target machine, `Setup.exe`)

```
Setup.exe boots (rsis-runtime)
   鈹? read own exe 鈫?footer 鈫?header 鈫?manifest (CBOR) 鈫?verify SHA-256
   鈻?crash recovery?      check journal for an active transaction 鈫?resume/rollback
   鈻?resolve mode         silent / passive / extract / uninstall (CLI flags)
   鈻?select components/tasks/profile 鈫?build InstallContext (variables)
   鈻?execute workflow     rsis-workflow engine + rsis-actions executors
   鈹?                static sections in fixed phase order, hooks around them
   鈹?                every action: validate 鈫?prepare 鈫?journal 鈫?execute
   鈻?rsis-platform-windows (Win32 API layer)   鈫?the ONLY code touching the OS
   鈻?commit              write state, ARP uninstall key, .rsis\uninstall.exe + manifest
```

### GUI wizard (Windows, Milestone 2, framework landed)

Native Win32 wizard, no GUI framework and no external runtime dependencies.
Pages are **configuration-driven**:

- `[[pages]]` (docs/config-reference.md) determines the page order and which
  pages appear: welcome, license, components, tasks, directory, summary.
  Progress and finish are implicit. Without `[[pages]]` a default sequence is
  used (components/tasks only when non-empty, directory only when
  `allow-directory-override`).
- License pages require a `source` file, embedded by the builder as
  `license/<id>` and rendered in a scrollable read-only edit control; Next is
  disabled until acceptance when `required-acceptance = true`.
- Components/tasks, initial selections, the default directory, product name
  and version all come from the same `installer.toml`.
- `rsi-platform::ui` defines the contract (`WizardPage`, `WizardCommand`,
  `WizardEvent`, `WizardSurface`); `rsi-platform-windows::Win32Wizard`
  implements it with user32 controls (STATIC/BUTTON/EDIT/PROGRESS) and
  `IFileDialog`. Win32 calls stay inside the platform crate.
- `rsi-ui::wizard::WizardController` is the state machine: page navigation,
  validation (license acceptance, non-empty directory), summary generation,
  and `WizardStep::Install(WizardOptions)`.
- The runtime runs the engine on a worker thread and forwards `EngineEvent`s
  over a channel (NSIS-style); the UI thread keeps pumping messages, so the
  wizard stays responsive while files are copied. The progress page shows a
  percentage, a step counter, the current action line and a scrollable detail
  log. The progress page is held for a minimum 700 ms so fast installs
  still show it (with a "Finalizing installation..." status); the directory
  page shows the required disk space and vertically centers the path text;
  the finish page renders a success/failure glyph.
  Cancel is available on the progress page: the UI sets an atomic flag, the
  engine checks it between actions, and a cancelled install is rolled back and
  reported as "Setup Cancelled". A single long-running action finishes before
  cancellation takes effect. Closing the window is still ignored while
  installing.
- When a payload target is locked, file actions ask the platform lock manager
  (Windows Restart Manager) to close the holding applications, retry once, and
  ask Windows to restart restartable apps after commit or rollback. `restart-replace` remains the
  reboot-scheduled fallback when the lock cannot be released.
- Windows services go through `rsis-platform::ServiceManager`; the Windows
  backend uses SCM. `service.install` creates or updates a service, and the
  uninstaller stops/deletes every service declared by `service.install` before
  removing files. Service actions require elevation and are compile-rejected
  on non-Windows targets.
- Payload files marked `shared` maintain `SharedDLLs` reference counts, and
  `dll.register`/`dll.unregister` run architecture-matched `regsvr32` in an
  isolated child process. Uninstall releases shared references and unregisters
  DLLs before deleting files.
- The builder passes package name/version/publisher/description and
  `[build] icon` into the stub build, so setup and uninstaller PE resources are
  branded per package. `rsis.exe` uses its embedded stubs by default and applies
  the same branding by patching PE resources in place; `--stubs-from-source` is
  only a development override. Interactive uninstallers ask for native
  confirmation.
- `apps/rsi-runtime/build.rs` embeds an application manifest (Common Controls
  v6 + PerMonitorV2 DPI), an application icon, and stub version information
  using build-time tools; none of them ship separately.
### Uninstall (target machine, `.rsis\uninstall.exe`)

The uninstaller removes manifest/state and app files, then copies itself to
`%TEMP%` and spawns a short-lived helper: the helper waits for the original
process to exit, deletes the original `uninstall.exe`, then removes `.rsis`
and the now-empty install directory. No reboot is required. (Batch/locked
files still fall back to reboot-scheduled deletion.)

Standalone: reads the embedded manifest + install state from
`<install_dir>\.rsis\`, walks recorded system changes, applies per-entry
uninstall policies (`uninstall-delete`), preserves user data, removes the ARP
key and the install directory. Never needs the original Setup.exe or network.

### Command-line contract

`rsis`, the setup runtime and the uninstaller follow one set of rules, so that
scripts can treat them alike (the user-facing reference is the CLI section of
`README.md`):

- Switches are `--kebab-case` and each has a one-line description in
  `-h/--help`; `-V/--version` prints `<name> <version>`. A setup package names
  its own product and lists the component, task, profile and language ids it
  offers; unknown ids are usage errors.
- `rsis-platform::command_line` folds Windows-style aliases (`/S`, `/SILENT`,
  `/D=` …) into the canonical switches before the argument parser runs. On
  Windows the raw command line resolves the NSIS form `/D=<unquoted path>`.
- Switches that do not belong together (`--silent --passive`,
  `--uninstall --dir`, `--extract` with anything else) are usage errors,
  caught before anything touches the system.
- Exit codes: `0` success, `1` failure (rolled back or cancelled), `2` usage
  error, `3` an interrupted earlier installation was rolled back and nothing
  was installed.
- Results go to stdout, progress and diagnostics to stderr. Writing is
  best-effort: a process without a console must still exit with its real code.
  Fatal errors also appear in a dialog for people who started setup from
  Explorer or asked for the wizard.
- The mode is the first that applies: an explicit switch, the selected
  profile's `mode`, `[runtime] default-mode`.
- `require-administrator` packages re-run themselves elevated, wait for that
  run and return its exit code, on install and on uninstall.
- File operations deferred to the next restart (`restart-replace`) end the run
  with `restart required: …` on stdout.

## Static sections and hooks

Declarative sections are compiled into an ordered action list:

```
pre-install hook
  directories 鈫?files 鈫?shortcuts 鈫?registry 鈫?environment
post-install hook
```

`[[actions]]` + `[[hooks]]` provide full NSIS-grade control flow around and
between the static phases (see docs/workflow-dsl.md). Both compile to the same
`ActionKind` IR 鈥?there is exactly one execution model.

## Crate dependency graph

```
rsis-ir 鈹€鈹€鈻?rsis-config 鈹€鈹€鈻?rsis-compiler 鈹€鈹€鈻?rsis-workflow
                                  鈹?     鈹€鈹€鈻?rsis-actions 鈹€鈹€鈻?rsis-platform 鈹€鈹€鈻?rsis-platform-windows
                                  鈹?     鈹€鈹€鈻?rsis-transaction                 鈹€鈹€鈻?rsis-platform-macos
                                  鈹?     鈹€鈹€鈻?rsis-package                     鈹€鈹€鈻?rsis-platform-linux
                                  鈻?                              rsis-builder 鈹€鈹€鈻?apps/rsis-cli
                              apps/rsis-runtime, apps/rsis-uninstaller
                              rsis-ui, rsis-language (leaves, consumed by runtime)
```

- `rsis-ir`: `InstallPackage`, `ActionKind`, `Version`, `RsisError`. No workspace
  deps.
- `rsis-config`: TOML schema structs + diagnostics.
- `rsis-compiler`: config 鈫?IR + all static checks + change plan.
- `rsis-workflow`: expression lexer/parser/evaluator + control-flow engine
  (condition/switch/foreach/loop/call/return, on-error policies).
- `rsis-actions`: `ActionKind` 鈫?executor registry; each executor implements
  validate/execute/rollback against platform capabilities.
- `rsis-transaction`: WAL journal, undo records, crash recovery, install state
  (including environment before-images for exact uninstall, merged across
  upgrades).
- `rsis-package`: RPK container read/write, integrity, safe extraction.
- `rsis-platform*`: capability traits; windows real, macos/linux skeleton
  (compile everywhere via `cfg` + stub fallback). Also owns the shared command
  line normalization (`rsis-platform::command_line`).
- `rsis-builder`: package assembly pipeline (library; invoked by `rsis-cli`).
- `rsis-ui`: `InstallerEvent`, the console frontend (results on stdout,
  progress on stderr) and the wizard controller.
- `rsis-language`: language tables (en-US, zh-CN).

## Core IR types (rsis-ir)

```rust
pub struct InstallPackage {
    pub metadata: PackageMetadata,     // id, name, version, publisher, ...
    pub runtime: RuntimeConfig,        // execution level, modes, ...
    pub install: InstallConfig,        // scope, paths, overwrite, ...
    pub components: Vec<Component>,    // selectable units, DAG-checked
    pub tasks: Vec<Task>,              // boolean toggles (shortcut? PATH?)
    pub profiles: Vec<Profile>,        // preset component/task/mode sets
    pub actions: Vec<ActionNode>,      // ordered IR: static + hooks + flow
    pub uninstall: UninstallConfig,    // policies, preserve patterns
    pub upgrade: UpgradeConfig,        // mode, downgrade, same-version, preserve-user-data
    pub language: LanguageConfig,
}

pub enum ActionKind {
    File(DeployFile), Directory(CreateDir), Extract(ExtractArchive),
    Shortcut(CreateShortcut), Registry(RegistryOp), Environment(EnvOp),
    Process(ProcessOp), Var(VarOp), Log(LogOp), Assert(AssertOp),
    Condition(CondOp), Switch(SwitchOp), Foreach(ForeachOp), Loop(LoopOp),
    Call(CallOp), Return(ReturnOp), Sleep(SleepOp), Dialog(DialogOp),
    Rollback(RollbackOp), Custom(CustomOp),
}
```

Data model (`ActionKind` + payload structs) is separate from executors
(`rsis-actions` registry) 鈥?the IR serializes into the manifest; executors are
compile-time bound and never serialized.

## Key design decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | TOML never executed at runtime | Runtime consumes CBOR manifest; attack surface and parse cost shrink |
| D2 | Path templates `{var}` (compile-time) vs runtime expressions `${var}` | Two clearly separated layers; static expansion is checked in the compiler |
| D3 | One IR for static sections and workflow actions | Single execution/transaction/uninstall model |
| D4 | Platform capability registry checked at compile time | "registry on Linux" fails the build, not the install |
| D5 | WAL journal + undo records | Crash-safe rollback and resume; uninstall independent of package |
| D6 | Inno Setup-inspired per-entry `uninstall-delete` policies | Precise, predictable uninstall beyond "whatever the journal recorded" |
| D7 | Size-optimized release profile, static Win32 linkage | Small single-file setups; no redistributables |
| D8 | Self-elevation (ShellExecuteEx `runas`) instead of UAC manifests | Keeps one stub binary; elevation is a runtime decision. The launcher waits for the elevated run and returns its exit code, so scripts see the real result |
| D9 | TOML-native config: tables/arrays-of-tables, native value types, literal strings, inline tables for parameterized policies; no macros | Leverages TOML (and its serde model) instead of imitating NSIS's stringly script; only the capability set references NSIS |
