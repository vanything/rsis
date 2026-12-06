# Platform Capabilities

Normative capability matrix. `rsis-compiler` consults this model at build time:
an action whose capability is `unavailable` on the package's target platform
is a **build error**; `planned` actions compile with a **warning** and fail
at runtime with `NotImplemented`. Implemented by `rsis-platform` (model) and
`rsis-platform-{windows,macos,linux}` (backends).

## Capability matrix (M1)

| Capability | Windows | Linux | macOS |
|---|---|---|---|
| filesystem.read/copy/move/delete | 鉁?implemented | 鉁?implemented | 鉁?implemented |
| filesystem.reboot_replace | 鉁?implemented (`MoveFileExW` delayed) | 鉂?unavailable | 鉂?unavailable |
| directory.create/delete | 鉁?| 鉁?| 鉁?|
| registry.* | 鉁?implemented (HKCU/HKLM/HKCR/HKU/HKCC) | 鉂?unavailable | 鉂?unavailable |
| shortcut.create/delete | 鉁?implemented (`IShellLinkW` via COM) | 鉁?implemented (`.desktop` + icon) | 鈿狅笍 planned (alias/Finder) |
| environment (user) | 鉁?implemented (registry + `WM_SETTINGCHANGE`) | 鈿狅笍 planned (M4; returns `NotImplemented`) | 鈿狅笍 planned (M3; returns `NotImplemented`) |
| environment (machine) | 鉁?implemented (requires elevation) | 鉂?unavailable | 鉂?unavailable |
| process.start/stop/wait | 鉁?implemented (`CreateProcessW`, no cmd.exe) | 鉁?implemented | 鉁?implemented |
| known-folders resolution | 鉁?implemented (`SHGetKnownFolderPath`) | 鉁?XDG | 鉁?implemented |
| elevation | 鉁?implemented (self-elevation `runas`) | 鉂?n/a | 鉂?n/a (AuthorizationServices planned) |
| ARP uninstall key | 鉁?implemented | n/a (package-manager metadata planned M4) | n/a |
| service management | 鉁?implemented (SCM, requires elevation) | 鉂?unavailable (systemd planned M4) | 鉂?unavailable (launchd planned M3) |
| restart-manager | 鉁?implemented (close/restart locked-file holders) | 鉂?unavailable | 鉂?unavailable |
| shared files | 鉁?implemented (`SharedDLLs` ref counts) | 鉂?unavailable | 鉂?unavailable |
| DLL registration | 鉁?implemented (`regsvr32 /s`, arch-matched) | 鉂?unavailable | 鉂?unavailable |
| code-signing | 鈿狅笍 planned (Authenticode, M2) | 鈿狅笍 planned | 鈿狅笍 planned (M3) |

Legend: 鉁?implemented 路 鈿狅笍 planned (compiles with warning, runtime
`NotImplemented`) 路 鉂?unavailable (compile error on that target).

## Backend selection

Platform crates compile on **every** host via `#[cfg(target_os = "鈥?)]`
around native modules; a stub backend returning `UnsupportedPlatform`
serves non-native hosts, so the workspace always builds. Native code is
verified on non-host platforms via `cargo check --target 鈥.

```rust
pub fn current() -> &'static dyn PlatformBackend {
    #[cfg(target_os = "windows")] { &rsis_platform_windows::BACKEND }
    #[cfg(not(target_os = "windows"))] { &STUB }   // 鈥nalogous per OS
}
```

## Permission model

```rust
pub enum ExecutionLevel { AsInvoker, HighestAvailable, RequireAdmin }
pub enum Scope { User, Machine }   // install scope
```

- `[runtime] execution-level = "require-administrator"` → runtime checks token
  membership; an unelevated start re-runs itself elevated via
  `ShellExecuteExW` (verb `runas`), waits for that run and exits with its exit
  code. The uninstaller does the same, so `setup.exe --uninstall --silent` and
  `QuietUninstallString` also work for machine-wide packages.
- `[install] scope = "machine"` implies admin; user + machine registry root
  mismatches are **compile errors** (`HKLM` under `scope = "user"` without
  `execution_level` that permits it).
- Executors declare required scope per action; the engine refuses at
  validate-time rather than half-failing mid-install.

## Windows implementation notes

| Concern | Approach |
|---|---|
| File copy | `CopyFile2` / `CopyFileExW` progress callback |
| In-use files | Restart Manager closes holders and asks Windows to restart restartable apps; retries once; `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` remains the `restart-replace` fallback |
| Services | SCM (`OpenSCManagerW`/`CreateServiceW`/`ControlService`/`DeleteService`); no `sc.exe` shell-out |
| Shared DLLs | `HK{CU,LM}\Software\Microsoft\Windows\CurrentVersion\SharedDLLs` reference counts |
| DLL registration | Architecture-matched `regsvr32 /s` child process; never loads a foreign-arch DLL into the installer |
| Branding | `[build] icon` + `[package]` name/version/publisher/description embedded as PE resources |
| Environment broadcast | `SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, "Environment")` |
| Shortcuts | `CoInitializeEx` 鈫?`IShellLinkW` + `IPersistFile`, per-call init/teardown |
| Known folders | `SHGetKnownFolderPath` (no legacy `%var%` expansion for security paths) |
| Registry | `RegCreateKeyExW`/`RegSetValueExW`/`RegQueryValueExW`/`RegDeleteKeyExW`; `[install] registry-view` maps to `KEY_WOW64_32KEY`/`KEY_WOW64_64KEY` (NSIS `SetRegView` parity) |
| Encoding | UTF-16 (`PCWSTR`) everywhere; no ANSI calls |
| Console | Setup and uninstaller are console programs: results on stdout, progress and diagnostics on stderr. `hide_console` hides a console only when the process owns it alone (started from Explorer) and leaves a shell's window alone |
| Command line | `rsis-platform::command_line` folds Windows-style `/SWITCH` aliases (NSIS, Inno Setup) into the canonical `--kebab-case` switches; the raw command line (`GetCommandLineW`) resolves the NSIS form `/D=<path with spaces>` |
| Long paths | `\\?\` prefix on all path normalization |

## Linux implementation notes (M1 scope)

- Filesystem via `std::fs` + mode bits; no `chmod`/`chown` shell-outs
  (`std::os::unix::fs::PermissionsExt`).
- Shortcuts: XDG data dirs (respect `XDG_DATA_HOME`/`XDG_CONFIG_HOME` + `$HOME`
  fallback) for `applications/*.desktop` and icon integration; `.desktop`
  entries are written directly.
- Environment, process termination, and elevation return `NotImplemented` in
  M1 (M4); process start and `/proc` based enumeration are implemented.

## macOS implementation notes (M1 scope)

- Filesystem + known dirs (`/Applications`, `~/Library/鈥) implemented.
- `.app` bundle directory layout helper (Info.plist authored by config);
  alias/Finder integration, LaunchAgents, signing/notarization: planned M3.
