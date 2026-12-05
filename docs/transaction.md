# Transaction Model

Normative specification of RSIS's install journal, undo, and crash recovery.
Implemented by `rsis-transaction`, consumed by `rsis-actions` and the runtime.

## Model: plan → journal → execute → commit

Every action runs as:

```
validate(ctx)                 — no side effects
execute(ctx)                  — perform, capturing undo state
journal(record, EXECUTED)     — WAL append + flush (fsync)
```

Milestone 1 journals **after** a successful execution (single-phase). The
two-phase PREPARED marker from the original design (record *before* the
mutation) is reserved for the hardening milestone; the journal record shape
already carries the `prepared` status for forward compatibility. A crash in
the narrow window between mutation and fsync leaves one un-journaled action —
documented M1 limitation, covered by resumed-install rollback tests for all
journaled operations.

Commit (install success): write final state, mark transaction `COMMITTED`,
convert journal to the uninstall manifest input, delete undo backups.

Rollback (failure, manual `install.rollback`, or crash-recovery decision):
walk the journal newest→oldest, apply each `UndoRecord`, mark `ROLLED_BACK`.

## Journal location

| Scope | Path |
|---|---|
| `user` | `{local_app_data}\{package_id}\rsis\` |
| `machine` | `{common_app_data}\{package_id}\rsis\` |

```
rsis\
├── state.json                # install state (version, dir, components, tasks, timestamps)
├── transactions\
│   ├── active.json           # tx id + phase (present ⇔ transaction live)
│   └── <txid>\
│       ├── journal.jsonl     # WAL, one JSON record per line
│       └── backups\          # undo payloads (file copies, registry values)
└── logs\install.log          # human-readable mirror of journal + messages
```

`journal.jsonl` is append-only, flushed (`File::sync_data`) after every
record — power-loss safety at record granularity.

## Records

```rust
pub struct TxRecord {
    pub seq: u64,                    // monotonic per transaction
    pub action_id: String,
    pub action_kind: ActionKindTag,
    pub status: Prepared | Executed | Failed | RolledBack,
    pub undo: UndoRecord,
    pub timestamp: u64,
}

pub enum UndoRecord {
    None,                                    // e.g. log.*, flow markers
    CreatedFile { path },                    // delete on rollback
    OverwroteFile { path, backup: BackupId },// restore backup
    CreatedDirectory { path },               // remove if empty & we created it
    CreatedKey { root, key },                // delete key if we created it
    RegistryValue { root, key, name, prior: Option<RegistryValue> },
    EnvironmentValue { scope, name, prior: Option<String> },
    PathEntry { scope, added: String },      // PATH: remove exactly this entry
    CreatedShortcut { path },
    ProcessStarted { pid, name },            // best-effort stop
    NoUndo { reason: String },               // explicit, journaled limitation
}
```

Backups (file content, registry binary values) are written to
`backups\<BackupId>` before the mutating call.

## Rollback semantics per operation

| Operation | Undo |
|---|---|
| `deploy file (new)` | delete |
| `deploy file (overwrite)` | restore backup |
| `deploy file (reboot-replace scheduled)` | cancel pending rename, restore |
| `create directory` | remove if empty and we created it |
| `registry write` | restore prior value / delete if none |
| `registry create key` | delete key if we created it (and empty) |
| `registry delete` | restore captured value |
| `environment set` | restore prior value / delete |
| `PATH prepend/append` | remove exactly the entry we added (never rewrites unrelated entries) |
| `shortcut create` | delete |
| `process start` | attempt graceful stop of recorded pid (best effort — external side effects are out of scope) |
| `service.install (new)` | stop and delete the service we created |
| `service.install (existing)` | configuration update is not reverted (`NoUndo`) |
| `service.start` | stop if this action started it (already-running is `NoUndo`) |
| `service.stop` | start if this action stopped it (already-stopped is `NoUndo`) |
| `service.remove` | not reversible (`NoUndo`) |
| `shared file reference` | decrement `SharedDLLs` count |
| `dll.register` | unregister the DLL |
| `dll.unregister` | not reversible (`NoUndo`) |

Not-undoable actions must declare `NoUndo` with a reason; silent non-reversible
mutations are a bug class the journal design exists to prevent.

## Crash recovery

On startup (before any mode runs):

1. If `transactions\active.json` exists:
2. Validate journal integrity (parse each line; torn tail line tolerated and
   dropped — the corresponding action never executed past its last fsync).
3. Decision:
   - last record `COMMITTED` → cleanup only;
   - phase `install` → prompt-free policy: **rollback** (M1 default; resume
     is unsafe for non-idempotent actions). `--resume` flag opts into
     continuing from the last `Prepared`-but-not-`Executed` boundary.
   - phase `rollback` interrupted → complete rollback, then cleanup.
4. Write recovery outcome into `logs\install.log` and exit non-zero when the
   previous install failed (so CI/management tools can see it).

## Install state (`state.json`)

JSON: `{ package_id, version, install_dir, scope, components, tasks,
installed_at, last_transaction }`. Written at commit (also mirrored to
`<install_dir>\.rsis\state.json` for the standalone uninstaller), read by
uninstall, upgrade detection, and `rsis` tooling.

## Uninstall vs rollback

Rollback = restore machine to pre-install state (transaction scope).
Uninstall = remove the product per **user-visible policies**
(`[[registry]] uninstall-delete`, `[uninstall] preserve`, …) driven by the
committed journal + per-entry policies — the two share the UndoRecord
machinery but not the decision logic.
