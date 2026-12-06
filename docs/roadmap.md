# Roadmap

## Milestone 1 (current) 鈥?Windows end-to-end + cross-platform skeleton

Deliverables:

- TOML schema (full surface, normative: `docs/config-reference.md`).
- Compiler: parse 鈫?validate 鈫?Install IR 鈫?change plan.
- Workflow engine: expressions, condition/switch/foreach/loop/call/return,
  `on-error` policies.
- Windows platform backend: filesystem (incl. reboot-replace), registry,
  shortcuts (COM `IShellLinkW`), environment (registry + `WM_SETTINGCHANGE`
  broadcast, exact-undo PATH entries), processes, known folders,
  self-elevation.
- RPK package format; `rsis build / validate / plan / inspect`.
- Runtime: silent/passive/extract/uninstall modes, console UI, language packs.
- Transaction: WAL journal, rollback, crash recovery on next start.
- Embedded standalone uninstaller; ARP (Add/Remove Programs) registration.
- Upgrade: in-place, version-compare, downgrade policy, process close.
- Examples: `basic` (minimal package) and `hello` (real Win32 executable). E2E test suite.

Out of scope in M1 (explicitly): GUI wizard, Authenticode, MSI, launchd/
systemd service execution, AppImage/DMG/PKG/DEB/RPM generation, incremental
upgrades, WASM/dynamic plugins.

## Milestone 2 鈥?Windows completeness

- Win32 native wizard UI: pages-driven wizard, uninstaller confirmation dialog,
  and per-package setup icon/version/company resources landed. MUI-style
  theming/callbacks still pending.
- Authenticode signing toolchain (append-then-sign pipeline) 鈥?intentionally
  not implemented.
- Windows service install/start/stop/remove landed (SCM; uninstall cleans up
  services declared by `service.install`).
- `--repair` full mode landed (payload re-deploy + action replay); Restart
  Manager integration closes holders and asks Windows to restart restartable applications.
- Shared-file reference counting (`SharedDLLs`) and DLL registration
  (`dll.register`/`dll.unregister`) with arch-safe `regsvr32` isolation landed.
- Standalone `rsis.exe` packaging landed: embedded runtime/uninstaller stubs
  with fallback to source builds, plus toolchain-free per-package PE branding.
- Command-line contract landed: help and version for every program, conflict
  checking before anything runs, NSIS/Inno switch aliases (including an
  unquoted `/D=`), documented exit codes, progress on stderr, a self-elevation
  that waits and returns the elevated exit code, and a restart-required notice.

## Milestone 3 鈥?macOS backend

- `.app` bundle layout, DMG generation, alias/Finder integration.
- LaunchAgents/LaunchDaemons; code signing + notarization pipeline.
- PKG (native installer) generation.

## Milestone 4 鈥?Linux backend

- AppImage generation (AppDir + runtime), XDG desktop/icon integration.
- systemd user/system services; DEB/RPM generation with native lifecycle
  helper binaries.

## Milestone 5 鈥?Scale & extension

- Incremental/delta upgrades (hash-diff), large-package streaming.
- Advanced UI (Direct2D), custom page schema.
- Crash-recovery hardening, fuzzing of package parser.
- Optional embedded extension mechanism (WASM) 鈥?only if size budget allows.
