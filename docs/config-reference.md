# installer.toml Reference

Normative reference for the RSIS installer configuration schema.
Every field here is implemented by `rsis-config` (parsing) and `rsis-compiler`
(validation). Anything not listed here is rejected with a diagnostic.

## Overview

```toml
[package]        product identity
[build]          packaging options
[runtime]        execution modes, elevation
[install]        scope, paths, overwrite policy
[uninstall]      uninstall behavior
[upgrade]        upgrade/downgrade policy
[language]       language files + fallback
[variables]      build-time variables (resolved at compile time)
[[profiles]]     named install presets
[[components]]   selectable units (carry files)
[[tasks]]        boolean toggles (drive conditions)
[[pages]]        wizard pages (drives the GUI wizard)
[[directories]]  directories to create
[[files]]        payload deployment
[[shortcuts]]    shell shortcuts
[[registry]]     registry entries
[[environment]]  environment variables / PATH
[[actions]]      named runtime actions / functions
[[hooks]]        attach actions to install phases
```

Evaluation order at install time:

```
pre-install hook 鈫?directories 鈫?files 鈫?shortcuts 鈫?registry 鈫?environment
鈫?post-install hook 鈫?commit (state, ARP key, embedded uninstaller)
```

`when` expressions (runtime, `${...}` syntax 鈥?see docs/workflow-dsl.md) and
`platform` filters are accepted on every entry table unless noted.

## Naming conventions

The schema follows one rule set, applied without exceptions:

- **Keys**: lowercase `kebab-case` (`execution-level`, `pre-install`) 鈥?the
  same style Rust's official Cargo manifest uses.
- **Enum values**: lowercase `kebab-case`; policy values are verbs where the
  field asks "what happens" (`overwrite = "if-newer"`, `same-version = "skip"`,
  `mode = "abort"`, `missing = "fail"`).
- **Booleans** read as predicates with a fixed prefix vocabulary:
  `allow-*`, `remove-*`, `preserve-*`, `never-*`, `restart-*`.
- **One concept, one name**: the same idea is spelled identically in every
  section (`close-processes` in `[install]` and `[uninstall]`, `overwrite` in
  `[install]` and `[[files]]`, `component` as the gate everywhere).
- **No redundant switches**: behavior that is always correct is not exposed as
  a toggle (payload hashes are always verified; failures always roll back; the
  uninstaller/ARP registration is governed solely by `[uninstall] enabled`).
- **Identifiers vs. values**: keys and enum values are kebab-case; runtime
  expression variables keep Rust-style `snake_case` (`${install_dir}`,
  `${selected_components}`) because they are identifiers, not config keys.
- **Reserved for later milestones** is explicit and documented (`[[pages]]`,
  `sign`, `side-by-side`); nothing silently accepts-and-ignores.

---

## [package]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | string | 鉁?| 鈥?| Stable product identifier (reverse-DNS recommended, e.g. `com.example.axiom`). Used for state dir, ARP key, mutex names. |
| `name` | string | 鉁?| 鈥?| Display name. |
| `version` | string | 鉁?| 鈥?| Version, numeric quad `major.minor.patch.build` (build optional). Compared numerically, not lexicographically. |
| `publisher` | string | | `""` | Publisher display name (ARP). |
| `description` | string | | `""` | Product description. |
| `url` | string | | `""` | Publisher/product URL (ARP `URLInfoAbout`). |

## [build]

| Field | Type | Default | Description |
|---|---|---|---|
| `output` | string | `out/<name>-Setup.exe` | Output path (relative to the config file). |
| `compression` | `none\|zstd` | `zstd` | Payload compression. |
| `compression-level` | int 1鈥?2 | `15` | zstd level. |
| `icon` | path | 鈥?| `.ico` embedded as the setup/uninstaller icon and the wizard icon; version/company resources come from `[package]`. Applied whenever the builder brands the stub itself (embedded stubs or `--stubs-from-source`); a stub passed with `--runtime-stub` is used unchanged. |
| `sign` | reserved | `false` | Authenticode; not implemented in M1 (see docs/package-format.md). |

## [runtime]

| Field | Type | Default | Description |
|---|---|---|---|
| `execution-level` | `as-invoker\|highest-available\|require-administrator` | `as-invoker` | Elevation policy (Windows UAC manifest vocabulary). `require-administrator` re-runs setup elevated through UAC at startup, waits for that run and returns its exit code (for install and uninstall alike). |
| `default-mode` | `silent\|passive\|gui` | `silent` | Mode used when neither a mode switch nor a profile says otherwise: an explicit `--silent`/`--passive`/`--gui` wins, then the selected profile's `mode`. `gui` opens the native Win32 wizard when the package runs interactively (Windows). |
| `allow-silent` | bool | `true` | Permit `--silent`. |
| `allow-passive` | bool | `true` | Permit `--passive`. |
| `allow-extract` | bool | `true` | Permit `--extract <dir>`. |

## [install]

| Field | Type | Default | Description |
|---|---|---|---|
| `scope` | `user\|machine` | `user` | `user` installs under the profile, unelevated; `machine` requires admin and writes HKLM/Program Files. |
| `default-directory` | string (path template) | `{local_app_data}\Programs\{package_name}` | Default install dir. |
| `allow-directory-override` | bool | `true` | `--dir` accepted. |
| `overwrite` | see below | `if-newer` | Default file overwrite policy (entries may override). |
| `registry-view` | `native\|x86\|x64` | `native` | Registry redirection view (NSIS `SetRegView`). `native`/`x64` = 64-bit view, `x86` = WOW6432 view. |
| `close-processes` | [string] | `[]` | Process image names (e.g. `Axiom.exe`) stopped before file operations (upgrade-relevant). |

### [install.paths] 鈥?per-platform default directory

```toml
[install.paths]
windows = "{local_app_data}\\Programs\\Axiom"
macos   = "/Applications/Axiom.app"
linux   = "{home}/.local/opt/axiom"
```

Overrides `default-directory` for the matching platform.

### Path template variables

Expanded by the compiler (statically, where possible) or by the runtime
(`{install_dir}` and user-supplied `--dir`):

`{install_dir}` `{package_name}` `{package_id}` `{version}`
`{home}` `{local_app_data}` `{app_data}` `{program_files}` `{program_files_x86}`
`{program_files_common}` `{common_app_data}` `{desktop}` `{start_menu}`
`{common_start_menu}` `{programs}` `{common_programs}` `{startup}`
`{common_startup}` `{temp}` `{windows}` `{system}`

Static templates are fully expanded at compile time; templates containing
`{install_dir}` or `{temp}` remain runtime-resolved (checked for validity).

## [uninstall]

| Field | Type | Default | Description |
|---|---|---|---|
| `enabled` | bool | `true` | Write the embedded uninstaller, manifest, state copy and Add/Remove Programs key. When `false` nothing uninstall-related is written. |
| `preserve-user-data` | bool | `true` | Do not touch `{app_data}`, `{local_app_data}` subdirs of the product. |
| `preserve` | [string] (globs, relative to `{install_dir}`) | `[]` | Extra paths preserved on uninstall, e.g. `["data/**", "config/*.json"]`. |
| `remove-shortcuts` | bool | `true` | |
| `remove-registry` | bool | `true` | Remove only entries this product created or policies allow. |
| `remove-environment` | bool | `true` | Restore the exact pre-install value (or absence) recorded in `state.json`; entries the product did not add are untouched. |
| `close-processes` | [string] | `[]` | Process image names stopped before deleting files. |

Files still in use are scheduled with `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)`;
uninstall exits successfully and reports `restart required: …` on stdout
(`--silent`, `--passive`) or in a dialog (started interactively). Legacy state
files without environment snapshots fall back to removing only the added
entry.

## [upgrade]

| Field | Type | Default | Description |
|---|---|---|---|
| `mode` | `in-place\|side-by-side\|abort` | `in-place` | `side-by-side` reserved (M2) 鈥?rejected in M1; `abort` refuses to install over an existing product. |
| `allow-downgrade` | bool | `false` | Older version over newer 鈫?install or abort. |
| `same-version` | `repair\|skip\|fail\|reinstall\|prompt` | `repair` | Behavior when installed == new version. `repair` re-deploys selected payload files and re-applies actions; `skip`/`fail` exit or error; `reinstall` runs normally; `prompt` asks **Yes = repair / No = uninstall then reinstall / Cancel** in GUI mode (silent/passive default to repair). `--repair` bypasses the policy. |
| `preserve-user-data` | bool | `true` | |

## [language]

| Field | Type | Default | Description |
|---|---|---|---|
| `default` | string | `"en-US"` | Fallback language. |

```toml
[language.files]
en-US = "langs/en-US.toml"
zh-CN = "langs/zh-CN.toml"
```

Runtime picks from `--lang` or the OS locale. Unknown ids fall back to
`default`. Message files are embedded at build time as `language/<id>.toml`
resources. Both flat (`"install.start" = "鈥?`) and nested
(`[install]\nstart = "鈥?`) key styles are flattened to dotted keys.

## [variables]

Build-time string variables, referenced as `{var.name}` in any path template.
Resolved **statically** by the compiler (the ISPP-preprocessor replacement 鈥?safe, no conditional compilation of the install logic itself).

```toml
[variables]
company = "Example"
```

## [[profiles]]

| Field | Type | Required | Description |
|---|---|---|---|
| `id` | string | 鉁?| Unique. |
| `description` | string | | |
| `mode` | `silent\|passive` | `silent` | Mode used when the profile is selected with `--profile <id>` and no mode switch is given. |
| `scope` | `user\|machine` | from `[install]` | |
| `components` | [string] | 鉁?| Exact component set (required components are always unioned in). |
| `tasks` | [string] | `[]` | Task set. |
| `directory` | path template | | Override default directory. |

Selected with `--profile <id>`; CLI `--components/--tasks` take precedence
over the profile, and an explicit `--silent`/`--passive`/`--gui` over `mode`.

## [[components]]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | string | 鉁?| 鈥?| Unique, referenced by entries' `component` field. |
| `name` | string | 鉁?| | Display name (language key for the GUI). |
| `description` | string | | `""` | |
| `required` | bool | | `false` | Always installed, cannot be deselected. |
| `default` | bool | | `false` | Pre-selected when user chooses nothing else. |
| `hidden` | bool | | `false` | Installed but never shown/optional. |
| `dependencies` | [string] | | `[]` | Must-be-selected components (DAG, cycles = build error). |
| `conflicts` | [string] | | `[]` | Mutually exclusive components. |

## [[tasks]]

Boolean toggles surfaced as `${task.<id>}` in `when` expressions and as
checkboxes in the future GUI.

| Field | Type | Required | Default |
|---|---|---|---|
| `id` | string | 鉁?| 鈥?|
| `name` | string | 鉁?| |
| `description` | string | | `""` |
| `default` | bool | | `false` |

```toml
[[tasks]]
id = "desktop_shortcut"
name = "Create desktop shortcut"
default = true

[[shortcuts]]
name = "Axiom"
target = "{install_dir}\\Axiom.exe"
location = "desktop"
when = "${task.desktop_shortcut}"
```

## [[pages]]

Wizard pages. When present, they **drive the GUI wizard** in the order
declared; when absent, a default sequence is used (Welcome 鈫?Components if
any 鈫?Tasks if any 鈫?Directory if `allow-directory-override`). `Progress` and
`Finish` are implicit and always shown last.

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `id` | string | 鉁?| 鈥?| Unique page id (used for license resources and diagnostics). |
| `type` | `welcome\|license\|components\|tasks\|directory\|summary\|progress\|finish` | 鉁?| 鈥?| Page kind. Duplicate `welcome`/`components`/`tasks`/`directory`/`summary` entries keep the first; multiple license pages are allowed (unique ids). |
| `enabled` | bool | | `true` | Disabled pages are skipped. |
| `source` | string | license only | 鈥?| Plain-text license file, embedded at build time as `license/<id>` and shown in a scrollable read-only box. |
| `required-acceptance` | bool | | `true` | License page: Next stays disabled until the box is checked; the compiler requires `source`. |

```toml
[[pages]]
id = "welcome"
type = "welcome"

[[pages]]
id = "license"
type = "license"
source = "LICENSE.txt"
required-acceptance = true

[[pages]]
id = "components"
type = "components"

[[pages]]
id = "directory"
type = "directory"

[[pages]]
id = "summary"
type = "summary"
```

Page content is generated from the package: component/task lists come from
`[[components]]`/`[[tasks]]`, the directory page uses `[install]` defaults,
and the summary reflects the live selections before installation.
## [[directories]]

| Field | Type | Required | Description |
|---|---|---|---|
| `path` | path template | 鉁?| |
| `create-all` | bool (default `true`) | | Create intermediate dirs. |
| `never-uninstall` | bool (default `false`) | | Keep directory on uninstall (checked only if empty). |

## [[files]]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `source` | glob | 鉁?| 鈥?| Relative to project root; `**` recurses. |
| `target` | path template | 鉁?| `{install_dir}` | Destination directory (file names preserved). |
| `overwrite` | `always\|never\|if-newer\|if-differs` | from `[install]` | `if-newer` uses embedded timestamp; `if-differs` uses SHA-256. |
| `restart-replace` | bool | | `false` | If in use, schedule reboot replacement (`MoveFileExW` delayed); the install then ends with `restart required: …` on stdout. |
| `shared` | bool | | `false` | Reference-counted via `SharedDLLs`; uninstall keeps the file while other products reference it. |
| `never-uninstall` | bool | | `false` | e.g. license files user modified. |
| `component` | string | | | Gate on component selection. |
| `exclude` | [glob] | | `[]` | Exclusions applied to `source`. |

`shared = true` is Windows-only and maintains a reference count in
`SharedDLLs`; uninstall deletes the file only when the last product releases it.
If a target file is locked during install/upgrade/repair, the runtime uses the
Windows Restart Manager to close the holding applications, retries the file
operation once, and asks Windows to restart restartable applications after commit or rollback.
`restart-replace = true` still schedules a reboot replacement if Restart
Manager cannot release the file. The wizard's finish page and the last line on
stdout then say that a restart is required.

## [[shortcuts]]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `name` | string | 鉁?| 鈥?| Shortcut display name. |
| `description` | string | | `""` | |
| `target` | path template | 鉁?| 鈥?| Executable / document. |
| `arguments` | string | | `""` | |
| `working-dir` | path template | | target's dir | |
| `icon` | string | | target | Icon `path[,index]`. |
| `location` | `desktop\|start_menu\|programs\|startup\|custom` | | `programs` | Start-menu Programs submenu named after the product. |
| `custom-location` | path template | | 鈥?| Required when `location = "custom"`. |
| `component` / `when` / `platform` | | | | Standard gates. |

## [[registry]]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `root` | `HKCU\|HKLM\|HKCR\|HKU\|HKCC` | 鉁?| 鈥?| |
| `key` | string | 鉁?| 鈥?| Subkey path, `/` or `\` separated. |
| `name` | string | | `(Default)` | Value name. |
| `value` | TOML value | 鉁?| 鈥?| Native TOML type selects the registry type: string 鈫?`string`, integer 鈫?`dword`/`qword`, array of strings 鈫?`multi-string`. |
| `type` | `string\|expand-string\|dword\|qword\|multi-string` | | inferred | Override: `expand-string` for `REG_EXPAND_SZ`, `qword` for large integers, or an explicit type for strings. |
| `uninstall-delete` | `value\|key\|key-if-empty\|never` | | `value` | Uninstall policy: this value / whole key / key only if empty / never. |
| `component` / `when` / `platform` | | | | Standard gates. |

## [[environment]]

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `name` | string | 鉁?| 鈥?| Variable name (`PATH` is special-cased). |
| `value` | string | 鉁?| 鈥?| Path template allowed. |
| `mode` | `prepend\|append\|set\|remove` | | `set` | `PATH` prepend/append uses `;`, skips duplicates, records exact-undo. |
| `scope` | `user\|machine` | | `user` | `machine` requires elevation. Broadcasts `WM_SETTINGCHANGE`. |
| `component` / `when` / `platform` | | | | Standard gates. |

## [[actions]] 鈥?named runtime actions / functions

Full reference for action types and their fields: **docs/workflow-dsl.md**.
Shape:

```toml
[[actions]]
id = "stop_runtime"          # unique
type = "process.stop"        # action type
name = "AxiomRuntime.exe"
timeout-ms = 10000
on-error = "abort"           # abort | continue | rollback
# or parameterized (inline table):
# on-error = { goto = "recovery_action" }
retries = 0
retry-delay-ms = 500
# ...type-specific fields
```

An action with `id` and no `on-error`/`when` of its own can be `call`ed as a
function (`function = true` marks pure reusable units).

## [hooks]

Attach ordered action sequences to phases. Each key is a phase; the value is
an ordered array of action ids:

```toml
[hooks]
pre-install  = ["stop_running_app"]
post-install = ["register_shell"]
pre-uninstall  = ["backup_user_data"]
post-uninstall = []
on-upgrade   = []
```

| Key | Value | Meaning |
|---|---|---|
| `pre-install` / `post-install` | [string] | Around the static install phases |
| `pre-uninstall` / `post-uninstall` | [string] | Around uninstall |
| `on-upgrade` | [string] | Extra steps when an older version was detected |
| `on-error` / `on-success` | [string] | Reserved lifecycle hooks (validated, executed by the engine) |

---

## Validation summary (compiler)

1. Required fields present; enum values valid; numeric ranges.
2. All `id` fields unique across their table; references resolvable
   (`component`, task refs in `when`, `[hooks]` action lists, `call` targets,
   `on-error = { goto = ... }` targets).
3. Component dependency DAG acyclic; `conflicts` symmetric-enforced.
4. Platform capability check: `[[registry]]`, `location = ...`-specific
   behaviors etc. on non-Windows targets 鈫?error; reserved action types
   (e.g. `custom`) 鈫?**warning**, runtime `NotImplemented`.
5. Path templates: unknown variable 鈫?error; unexpandable runtime variables
   allowed only where documented.
6. Expressions in `when` parse and type-check against declared variables,
   components, and tasks.
7. Upgrade/uninstall policies consistent (`side-by-side` in M1 鈫?error).
