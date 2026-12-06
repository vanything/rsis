# NSIS / Inno Setup Capability Analysis

Design-time analysis that drove the RSIS capability model. The machine-readable
tracking matrix lives in `compatibility.toml` (same directory) — update it
whenever an action or capability lands.

## Method

Capability extraction, not instruction translation: NSIS's 16 subsystems and
Inno Setup's section model were mapped onto a typed action/workflow model,
then each NSIS/Inno feature classified as **adopted** (same capability,
Rust-native redesign), **adapted** (capability kept, NSIS design replaced),
or **rejected** (historical design not worth inheriting). This avoids both
feature gaps and inherited flaws.

## NSIS subsystem mapping

| NSIS subsystem | RSIS home | Verdict |
|---|---|---|
| Compiler (makensis) | `rsis-compiler` + `rsis-builder` | adapted: TOML + typed IR instead of script compilation |
| Preprocessor (`!define`, `!macro`, `!ifdef`) | `[variables]` (build-time) + `[[actions]]`/`call` (runtime reuse) | adapted: no textual preprocessing of install logic |
| Package (OutFile/File/compressor) | RPK container (zstd per-file) | adapted: per-file blocks, no solid archive, integrity hashes |
| Runtime VM (opcodes) | `rsis-actions` executor registry | adapted: typed enums, no bytecode VM, no Goto spaghetti |
| Variables/registers/stack | typed context (`${...}`) + `var.set` | adapted: named typed vars replace R0–R9 + stack |
| Flow control (If/Goto/Call/Return) | `condition`/`switch`/`call`/`loop`/`foreach` + `on-error` | adapted: structured control, targets verified at compile time |
| Sections/SectionGroups | `[[components]]` (dependencies, conflicts) | adopted + DAG/conflict checking |
| Functions/callbacks | `[[actions]] function = true` + `[[hooks]]` | adapted: named phases replace `.onInit`/`.onInstSuccess` |
| Pages (MUI) | `[[pages]]` schema (reserved M1) | adopted (GUI milestone) |
| Filesystem ops | `[[files]]`, `[[directories]]`, `file.*` actions | adopted + overwrite policies, hash compare, atomic rename |
| Registry | `[[registry]]`, `registry.*` actions | adopted + per-value uninstall policy + `registry-view` (`SetRegView` parity) |
| Shortcuts | `[[shortcuts]]` | adopted |
| Environment | `[[environment]]` | adopted + exact-undo PATH, broadcasts |
| Execution (Exec/ExecWait/nsExec) | `process.*` | adapted: `CreateProcessW` directly, never cmd.exe |
| Uninstaller (WriteUninstaller) | embedded `rsis-uninstaller` + manifest | adapted: journal + policies, not inverse script |
| Plugins (DLL) | built-in capabilities only (M1) | rejected for M1: no dynamic loading; WASM milestone later |

## Inno Setup section mapping

| Inno section/feature | RSIS home | Verdict |
|---|---|---|
| `[Setup]` | `[package]`/`[runtime]`/`[install]` | adopted |
| `[Types]` (typical/compact/custom) | `[[profiles]]` | adapted |
| `[Components]` | `[[components]]` | adopted (+conflicts, hidden) |
| `[Tasks]` | `[[tasks]]` | adopted (drives `when` expressions) |
| `[Files]` flags | `overwrite` (incl. `never` for existing files), `restart-replace`, `never-uninstall`, `exclude` | adapted: hash-based `if-differs` instead of `ignoreversion` timestamp-only |
| `[Registry]` `uninsdelete*` | `uninstall-delete` on entries | adopted |
| `[Run]`/`[UninstallRun]` | `post-install` hooks + `process.start` | adapted |
| `[Code]` Pascal Script | workflow expressions + actions | rejected script VM; DSL is sandboxed, compile-checked |
| `[Setup]` `PrivilegesRequired*` | `execution-level` + `scope` | adapted: least-privilege default |
| Uninstall registry (ARP) data | automatic ARP registration (governed by `[uninstall] enabled`) | adopted (EstimatedSize, DisplayVersion, QuietUninstallString…) |
| `/SILENT` `/VERYSILENT` `/SUPPRESSMSGBOXES` | `--passive` / `--silent` + `silent-behavior` | adapted: explicit dialog policy per action |
| `/S` `/D=` `/LANG=` | `--silent` `--dir=` `--lang=` | adopted as case-insensitive aliases; `/D=` takes the unquoted remainder of the command line |
| `/LOG` | always-on journal + `--log <file>` | adopted+ (journal is normative, not optional) |
| Restart Manager | planned M2 | deferred with reboot-replace fallback |
| SharedDLLs refcounting | planned M2 | deferred |
| `regsvr32`-style DLL registration | planned M2 (arch-isolated) | deferred, never via regsvr32.exe |

## Explicitly rejected designs

1. **Stringly-typed registers and Goto** — replaced by typed variables and
   structured control flow with compile-time target verification.
2. **Solid archive as default** — per-file blocks win for partial extract,
   random access, delta upgrades; ratio loss accepted.
3. **Script interpreter at install time** — the runtime executes compiled IR
   only; no user code parses on the target machine.
4. **Shell-outs for system operations** (Exec `regsvr32`, cmd `setx`) —
   Windows API layer only.
5. **Stringly flat config** — NSIS-style loosely-typed keys replaced by typed TOML tables: native value types (string/integer/array) infer registry types, phases are named tables, parameterized policies use inline tables, and the schema is kebab-case like Cargo.
6. **Installer as font of all truth at uninstall time** — the embedded
   uninstaller + journal + policies run standalone.
