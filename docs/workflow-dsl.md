# Workflow DSL

Normative reference for the RSIS expression language and runtime action system.
Implemented by `rsis-workflow` (expressions, control flow) and `rsis-actions`
(executors). The TOML surface is defined in docs/config-reference.md.

## Two variable layers

| Layer | Syntax | Resolved | Example |
|---|---|---|---|
| Path templates | `{name}` | Compiler (statically) or runtime (`{install_dir}`, `{temp}`) | `target = "{install_dir}\\bin"` |
| Expressions | `${name}` | Runtime, typed evaluator | `when = "${task.path} && ${old_version} != null"` |

Path templates produce **strings** (paths). Expressions produce **typed
values** and may appear in: `when` on any entry, `value` on `var.set` /
dynamic `registry.write`, loop/foreach collections, condition/switch
selectors, `assert` checks.

## Expression language

### Types

`string` · `int` (i64) · `bool` · `null` · `list<T>` (strings or ints)

### Literals

```
"utf8 string"      42      true      false      null
```

Escapes in strings: `\"` `\\` `\n` `\r` `\t` `\0`.

### Variables

```
${install_dir}              string   resolved install directory
${install_scope}            "user"|"machine"
${mode}                     "silent"|"passive"|"extract"|"uninstall"
${package_name} ${package_id} ${version}
${old_version}              string|null   version found on machine, else null
${selected_components}      list<string>
${selected_tasks}           list<string>
${component.<id>}           bool      component selected
${task.<id>}                bool      task selected
${var.<name>}               anything set by var.set
```

`version_compare(a, b)` must be used for version ordering — never string
relational operators.

### Operators (precedence low → high)

| Prec | Operators | Notes |
|---|---|---|
| 1 | `\|\|` | short-circuit |
| 2 | `&&` | short-circuit |
| 3 | `==` `!=` `=` `<` `<=` `>` `>=` | `<`…`>` ints only; `==`/`!=` any equal-kind pair, `null`-aware |
| 4 | `+` `-` | int arithmetic; `+` also string/list concatenation |
| 5 | `*` `/` `%` | ints; `/` and `%` by zero = error |
| 6 | unary `!` `-` | |

`==` between different kinds is a **type error** (caught at compile time where
the operand kinds are known).

### Built-in functions

| Function | Signature | Description |
|---|---|---|
| `len(x)` | list\|string → int | |
| `contains(haystack, needle)` | list, T → bool; string, string → bool | |
| `file_exists(path)` | string → bool | Absolute or install-dir-relative |
| `dir_exists(path)` | string → bool | |
| `version_compare(a, b)` | string, string → int | `<0` a<b, `0` equal, `>0` a>b; numeric quad semantics |
| `env(name)` | string → string\|null | Process environment (read-only) |
| `trim(s)` / `lower(s)` / `upper(s)` | string → string | |

### Grammar

```
expr        := or
or          := and  { "||" and }
and         := cmp  { "&&" cmp }
cmp         := add  { ("=="|"!="|"<"|"<="|">"|">=") add }
add         := mul  { ("+"|"-") mul }
mul         := unary { ("*"|"/"|"%") unary }
unary       := ("!"|"-") unary | primary
primary     := literal | var | ident "(" args ")" | "(" expr ")"
var         := "${" ident { "." ident | "[" int "]" } "}"
```

Parsing is a hand-written recursive-descent/precedence-climbing parser in
`rsis-workflow` — no external parser dependency, no `unsafe`, no eval.

## Runtime actions

### Common fields (every `[[actions]]` entry)

| Field | Default | Description |
|---|---|---|
| `id` | required | Unique action id. |
| `type` | required | One of the types below. |
| `when` | — | Expression gate; skipped (not failed) when false. |
| `on-error` | `abort` | `abort` \| `continue` \| `rollback`, or a table `{ goto = "<action-id>" }`. |
| `retries` | `0` | Retries before on-error applies. |
| `retry-delay-ms` | `500` | Delay between retries (linear backoff). |
| `function` | `false` | Marks a reusable unit (only callable, never auto-run). |
| `platform` | all | Platform filter, compile-time checked. |

### Action types

| Type | Fields | Description |
|---|---|---|
| `process.start` | `exe` (template), `arguments` (string, templates), `wait` (bool, default false), `timeout-ms` (int, default `infinite` when absent), `elevated` (bool), `output-var` (id) | Starts a process. With `wait` + `output-var`, exit code → int var. Never uses cmd.exe. |
| `process.stop` | `image` (process image name) or `pid-var`, `timeout-ms`, `force` | Graceful close then terminate. |
| `process.wait` | `image`, `timeout-ms` | Wait for exit. |
| `registry.read` | `root`, `key`, `name`, `output-var`, `missing` = `null\|fail\|default`, `default` | Reads into a typed var. |
| `registry.write` | `root`, `key`, `name`, `value` (literal or `${...}`), `type` | For dynamic values; static `[[registry]]` preferred. |
| `registry.delete` | `root`, `key`, `name`, `missing` = `ignore\|fail` | |
| `file.delete` | `path` (template), `missing` = `ignore\|fail`, `restart-replace` | |
| `file.copy` | `source`, `target`, `overwrite` | Runtime copies (payload deployment is `[[files]]`, not this). |
| `file.move` | `source`, `target`, `overwrite` | |
| `file.hash` | `path`, `output-var` | SHA-256 hex → string. |
| `var.set` | `name`, `value` (any expression result) | |
| `log.info` / `log.warning` / `log.error` | `message` (string, templates + `${}` concat) | Also journal entry. |
| `assert` | `expression`, `message` | Failure = action error (respecting `on-error`). |
| `sleep` | `ms` | |
| `dialog.message` / `dialog.confirm` | `message`, `title`, `silent-behavior` = `fail\|default`, `default` (bool for confirm) | GUI milestone; in silent mode applies `silent-behavior`. |
| `condition` | `expression`, `then` = [ids], `else` = [ids] | Sequential execution of branch action lists. |
| `switch` | `expression`, `cases` = { value: [ids] }, `default` = [ids] | Equality match. |
| `foreach` | `items` (list expression), `item-var`, `steps` = [ids] | Binds `${var.<item-var>}` per iteration. |
| `loop` | `while` (expression), `steps` = [ids], `max-iterations` (required, hard cap) | `var.set` inside can build state; cap reached = error. |
| `call` | `function` (action id) | Calls a `function = true` action; recursion depth cap 64. |
| `return` | `value` (optional) | Ends current function call. |
| `install.rollback` | `message` | Manual, journaled rollback trigger. |
| `service.install` | `name`, `display-name`, `binary-path` (template), `arguments`, `start` = `demand\|auto\|disabled` | Creates or updates a Windows service via SCM. Requires elevation. |
| `service.start` / `service.stop` | `name` | Starts/stops a Windows service; waits for stop completion. |
| `service.remove` | `name` | Stops and deletes a Windows service. Uninstall removes services declared by `service.install`. |
| `dll.register` / `dll.unregister` | `path` (template), `component` | Runs `DllRegisterServer`/`DllUnregisterServer` through the architecture-matched `regsvr32` as an isolated process. |
| `custom` | `kind`, `args` | Reserved for extension milestones. |

### Control-flow semantics

- Branch targets (`then`/`else`/`cases`/`steps`/`call`/`on-error = { goto = ... }`) reference
  action ids; **all** targets are compile-time verified to exist.
- Flow actions are themselves journaled as no-op markers (for accurate resume
  logs), but their children execute under their own journal entries.
- `foreach`/`loop` bodies run sequentially; iteration state is not persisted
  across crash-resume — the whole flow action re-runs (idempotency of leaf
  actions is required and documented per executor).

### Error handling semantics

| `on-error` | Behavior after retries exhausted |
|---|---|
| `abort` (default) | Stop the install; run rollback of completed actions; exit code non-zero. |
| `continue` | Journal the failure; proceed. |
| `rollback` | Same as abort but with the action's message as reason. |
| `{ goto = "<id>" }` | Resume at the given action (manual recovery path). |

Process-external side effects (started programs, service stop side effects,
DLL registration by a third party) are best-effort undone only — documented
limitation.

## Install-mode policies

| Mode | `dialog.*` | UI events | Default answers |
|---|---|---|---|
| `silent` | `fail` unless `silent-behavior = "default"` | none | components: defaults + required |
| `passive` | `default` | console progress (stderr) | same as silent |
| `extract` | never run (payload only) | none | — |
| `uninstall` | as install modes | | |

The mode is the first that applies: an explicit `--silent`/`--passive`/`--gui`,
the selected profile's `mode`, then `[runtime] default-mode`. An action that
defers a file operation to the next restart (`restart-replace` on a deployed
or deleted file) does not fail: the run ends successfully and stdout reports
`restart required: …`.

## Static checks (compiler)

1. Expression parse + kind-check where inferable (unknown variable = error).
2. All control-flow targets exist and are not themselves `function = true`
   unless called via `call`.
3. `loop.max-iterations` present and `> 0` and ≤ 10 000.
4. Capability check per `type` × target platform (see
   docs/platform-capabilities.md).
5. No direct recursion cycles in `call` graphs (depth cap is a runtime guard).
