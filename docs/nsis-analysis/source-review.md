# NSIS source review and RSIS gap analysis

Reviewed revision: NSIS `a96303eae3115221471bb127fa916a13d8bf9ecd`
(2026-11-10), cloned into `nsis/` (shallow). Sources consulted:
`Source/exehead/{Main.c,exec.c,util.c,Ui.c,fileform.c,fileform.h}`,
`Source/{build.cpp,fileform.cpp,script.cpp}`, `Include/MUI2.nsh`.

The goal is not to copy NSIS, but to check the RSIS design and
implementation for gaps or unreasonable choices against a mature
production installer of the same class.

---

## 1. How NSIS works (relevant parts)

- **Container**: `exehead` stub + appended compressed data. The tail starts
  with `firstheader` (`FH_SIG 0xDEADBEEF`, `NullsoftInst` magic ints, header
  length, total length) and an **optional CRC32** (`FH_FLAGS_NO_CRC` /
  `FH_FLAGS_FORCE_CRC`; `Source/exehead/fileform.h:217-246`,
  `Source/build.cpp:2717-2756`). `/NCRC` disables the check at runtime.
- **Runtime**: `Main.c` parses `/S`, `/NCRC`, `/D=` (must be last), validates
  the temp directory, then loads headers (`Main.c:228-280`).
- **Uninstaller**: generated at build time from the uninstaller script/data
  (`WriteUninstaller`, `Source/build.cpp:2900-3349`). When an installed
  uninstaller runs, it **copies itself to `%TEMP%\~nsuXXXX.tmp`** and
  re-executes with `_?=$INSTDIR\` so the original directory can be deleted
  immediately (`Source/exehead/Main.c:360-420`). The temp directory is
  created with a restricted ACL (`CreateRestrictedDirectory`) and the temp
  path is validated.
- **UI threading**: the dialog thread pumps messages; section execution runs
  on a **worker thread** (`install_thread`, `Source/exehead/Ui.c:1631`;
  `CreateThread` at `Ui.c:1742`). The UI stays responsive and repaints while
  files are copied.
- **Files**: overwrite policies `on/off/try/ifnewer/ifdiff`, timestamp-only
  comparison for "ifnewer", read-only attribute cleared before overwrite,
  and an Abort/Retry/Ignore prompt when a file cannot be written
  (`Source/exehead/exec.c:514-560`).
- **Reboot**: `MoveFileEx(MOVEFILE_DELAY_UNTIL_REBOOT)` is used for delete,
  rename and RMDir with `/REBOOTOK` (`util.c:628-648`,
  `exec.c:440-455`).
- **Registry**: `DeleteRegTree` implements recursive deletion and the
  `onlyifnosubkeys` / `onlyifnovalues` variants
  (`Source/exehead/exec.c:170-230`). `SetRegView` selects the alternate
  WOW64 view; the 32-bit stub defaults to the 32-bit view.
- **Branding**: icon, `VIProductVersion`/version resources and branding text
  are compiled **per build** by `makensis`.
- **No single-instance mutex** anywhere in the runtime.
- **No transactional rollback**: a failed script leaves partial state.

---

## 2. Comparison

| Area | NSIS | RSIS today | Assessment |
|---|---|---|---|
| Container integrity | signature + lengths + optional CRC32 | magic + versioned footer + per-payload SHA-256, tamper tests | RSIS stronger |
| Compression | zlib/bzip2/LZMA, solid by default | zstd per file, no solid mode | Deliberate tradeoff (random access, per-file hashing); document size cost |
| Install worker thread | yes (`install_thread`) | worker thread + UI message pump | Equivalent |
| Silent/CLI | `/S`, `/NCRC`, `/D=` | `/S`, `/D=`, passive; SHA always verified | Equivalent, stricter (no `/NCRC`) |
| Uninstaller self-removal | copy to restricted temp dir, `_?=` | copy to `%TEMP%` helper, retry loop, reboot-delete | Equivalent idea; helper hardening weaker |
| Reboot operations | delay-until-reboot delete/rename/rmdir | `schedule_reboot_delete` only for restart-replace and cleanup | **Gap (P1)** |
| File overwrite modes | on/off/try/ifnewer/ifdiff + retry UI | always/never/if-newer/if-differs, hard error | Mostly equivalent; no `try`/retry UX (P2) |
| Read-only targets | cleared before overwrite | cleared in Win32 FS backend | OK |
| Registry views | 32-bit stub defaults WOW64 32-bit | 64-bit native default, `registry-view` config | Deliberate; document |
| Registry delete | recursive tree, if-empty variants | `key` and `key-if-empty` both `RegDeleteKeyExW`, errors swallowed | **Gap (P1)** |
| Environment | plugin (`EnVar`), not core | built-in, broadcast change | Better; undo is not exact (P1) |
| Temp hardening | restricted ACL temp dir, temp validation | plain `%TEMP%` file copy, no ACL/hash check | **Gap (P1 security)** |
| Branding/resources | per-build icon + version info | fixed stub resources ("RSIS Installer 0.1.0.0"), static icon | **Gap (P1)** |
| Path handling | runtime `validate_filename`, limited canonicalization | compile-time rejection of `..`, install-time reparse rejection | Better on install; uninstaller trusts lexical paths (P1) |
| Concurrency | none | none; but journal/state make overlap worse | **Gap (P1)** |
| Rollback | none | transaction + journal + tests | Better |
| Signing | external | documented pipeline, not implemented | Known M1 gap |
| Languages/RTL | built-in language tables | English template only | Known M1/M2 gap |
| Page model | imperative pages + callbacks | declarative `[[pages]]` | Deliberate; callbacks missing |
| Finish page | run app / show readme checkboxes | static finish | Feature gap (P2) |
| Progress detail | section list + progress bar | status line + bar | Feature gap (P2) |

---

## 3. Findings in RSIS (prioritized)

### P0-1 Installation runs on the UI thread (resolved)

`apps/rsis-runtime/src/main.rs:341` calls `engine.run()` synchronously after
the wizard returns `WizardStep::Install`. Engine events call
`surface.set_progress` / `set_status`, but the Win32 surface only does
`SendMessage(PBM_SETPOS)` and `SetWindowText`
(`crates/rsis-platform-windows/src/native/ui.rs:672-694`); the message loop
is not pumped during the run (`poll`/`pump_messages` is only used while the
wizard is waiting for input, `ui.rs:706-748`). NSIS avoids this with a worker
thread (`Ui.c:1631,1742`).

Impact: a large install makes the window unresponsive (no painting, cannot
move/close, Windows may mark it "Not Responding") even though progress values
are being set. With many small payloads the issue is masked.

Resolved: the runtime now runs the engine on a worker thread
(`run_install_worker`) and forwards events over an `mpsc` channel while the
UI thread pumps messages. The progress page additionally shows a percentage,
step counter and a scrollable detail log. Cancel remains disabled until
cooperative cancellation exists.

### P1-1 Setup executable branding is not per package

`apps/rsis-runtime/build.rs:37-52` compiles the stub resources once with
`ProductName = "RSIS Installer"`, `FileVersion = 0.1.0.0` and the static
`assets/app.ico`. The builder embeds package resources
(`crates/rsis-builder/src/lib.rs:190-215`) but never patches the executable's
PE version information or icon, and there is no `[package] icon` /
installer-icon config. NSIS compiles icons, version info and branding text
per build.

Impact: every shipped `*-Setup.exe` reports the wrong product/version in
Explorer properties, task manager and signature dialogs; the icon does not
match the product, which undermines trust (Windows SmartScreen/UAC display
these).

Recommended fix: at minimum expose `[package] icon` and write the package
name/version into the output PE (builder-side PE resource patching, e.g. an
`editpe`-style step or a dedicated resource object); keep the generic stub
resources only as fallback for `rsis build --no-branding`.

### P1-2 Registry delete semantics are wrong

The uninstaller maps both variants to the same call:

```rust
UninstallDelete::Key | UninstallDelete::KeyIfEmpty => {
    let _ = registry.delete_key(*root, &key);
}
```

(`apps/rsis-uninstaller/src/main.rs`, `remove_registry_entries`), and the
Win32 backend performs a single `RegDeleteKeyExW` without walking subkeys and
without surfacing failure (`crates/rsis-platform-windows/src/native/registry.rs:221-236`).
NSIS distinguishes `onlyifnosubkeys` / `onlyifnovalues` and walks the tree
(`exec.c:170-230`).

Impact: `uninstall-delete = "key"` can leave nested keys behind (deletion of
a non-empty key fails and the error is discarded), and `"key-if-empty"`
deletes a non-empty key when the platform allows it. This contradicts the
documented config semantics.

Recommended fix: implement an NSIS-style `DeleteRegTree` in the registry
platform layer (recursive delete for `key`; values+subkeys emptiness check for
`key-if-empty`), propagate errors, and add tests.

### P1-3 Cleanup helper has a weak trust boundary

`spawn_cleanup_helper` copies the running uninstaller to
`%TEMP%\rsis-uninstall-cleanup-<pid>-<nanos>.exe` and executes it
(`apps/rsis-uninstaller/src/main.rs:525-545`) without verifying the copied
bytes and without a restrictive directory ACL. NSIS creates a restricted
temp directory and validates the temp path before copying
(`Source/exehead/Main.c:365-420`, `CreateRestrictedDirectory`).

Impact: on shared/permissive temp layouts, or when a machine-scope
uninstaller runs elevated, a local attacker who can write the temp path can
race/plant the helper executable or its target (symlink) and get code
execution in the elevated context; at best the helper is a predictable
temporary artifact.

Recommended fix: create the helper inside a fresh directory with an
owner/admin-only DACL (or at least `create_new` semantics plus a SHA-256
comparison against the running uninstaller immediately before launch), and
delete the directory on failure. Long term, sign the uninstaller and verify
the signature (Authenticode) before executing extracted code.

### P1-4 Uninstaller deletion follows reparse points

Uninstall-time paths are only checked lexically (`starts_with(install_root)`)
and the empty-directory prune recurses with `path.is_dir()`
(`apps/rsis-uninstaller/src/main.rs`, `remove_files` / `prune_empty_dirs`).
If a directory inside the install root is replaced by a junction/symlink,
`prune_empty_dirs` walks outside the install tree and can remove empty
directories there; file targets under such a junction are also deleted
outside the tree. The install engine rejects reparse points
(`crates/rsis-actions/src/exec.rs`), but the uninstaller does not.

Impact: an elevated uninstaller can be steered into deleting content outside
the product directory. NSIS is also mostly lexical here, but RSIS advertises
stronger extraction safety, so the asymmetry is worth closing.

Recommended fix: use `symlink_metadata`/`FILE_ATTRIBUTE_REPARSE_POINT` checks
before traversing or deleting; canonicalize each target's parent and require
it to stay under the canonical install root; skip reparse points in
`prune_empty_dirs`.

### P1-5 No single-instance protection

Neither NSIS nor RSIS has a global mutex, but RSIS writes a journal and
`state.json` under `.rsis`, so two concurrent setups/uninstallers for the same
product can interleave backups and leave an unrecoverable state. NSIS has no
shared journal, so the failure mode is less damaging there.

Recommended fix: acquire a named mutex (Win32) or file lock keyed by package
id + install directory at entry, return a clear "another instance is running"
error, and release it on all exits (including rollback).

### P1-6 Environment undo is not exact

Uninstall for `EnvironmentSet` with `Prepend`/`Append` removes **all**
case-insensitive occurrences of the rendered value
(`apps/rsis-uninstaller/src/main.rs`, `remove_environment_entries`). If the
user already had the same entry before installation, or added it again later,
uninstall removes entries this product did not add. `Set` deletes the
variable only when equal to the rendered value.

Impact: violates the AGENTS invariant "uninstall removes only entries this
product added" in realistic PATH scenarios.

Recommended fix: persist the original variable value (and existence) in
`state.json` during install and restore it on uninstall; fall back to the
current filtered removal only when no snapshot exists.

### P1-7 Locked files during uninstall have no reboot fallback

`remove_files` logs a warning and continues; there is no
`MoveFileEx(DELAY_UNTIL_REBOOT)` fallback (NSIS `/REBOOTOK`), and
`cleanup_mode` gives up on `.rsis` after ~5 seconds. In-use files therefore
stay installed with only a log line.

Recommended fix: add a per-entry `reboot-ok`/`force-reboot` policy and
schedule pending deletes for locked files, exposing "restart required" at the
end. NSIS uses `MoveFileOnReboot` for the same purpose.

### P1-8 Uninstall manifest is not authenticated

`manifest.bin` (CBOR) and `state.json` are plain files under `.rsis`;
tampering plus an elevated uninstaller is a path to privileged actions
(within install-root limits). NSIS's compiled uninstaller data has no real
integrity story either (CRC is optional and often stripped); the actual fix
is Authenticode signing, which is already listed as a known M1 gap. Keep the
finding tied to signing rather than adding custom crypto.

### P2-1 Overwrite "try" mode and retry UX

RSIS supports `always/never/if-newer/if-differs` but returns a hard error for
locked/denied targets, whereas NSIS offers `try` and Abort/Retry/Ignore.
Hard failure is transactionally safe; document the difference and consider a
future `try` mode with (optionally) a silent-only fallback.

### P2-2 Progress detail and section sizes (partially resolved)

The progress page now shows a percentage, step counter and live detail log.
Section sizes and elapsed time are still missing; add them if needed.

### P2-3 Finish page options

NSIS MUI can offer "run application" / "show readme" on the finish page.
RSIS's finish page is static. Add to `[[pages]]`/`[run]` if product parity is
wanted.

### P2-4 Languages, RTL, custom UI

NSIS has language tables, RTL flags, custom dialogs and page callbacks.
RSIS is English-only with a declarative page model and no callbacks. Known
M1/M2 scope; keep documenting it rather than stretching the IR per page.

### P2-5 Compressor/solid modes

NSIS supports zlib/bzip2/LZMA and solid compression. RSIS uses zstd per file.
This is a reasonable tradeoff for random access and per-file SHA-256
verification, but package sizes will be larger; note it in the package format
docs and keep the door open for a solid data block later.

### P2-6 `/NCRC` is intentionally absent

RSIS always verifies hashes. Keep it that way; document that `--no-verify`
does not exist and should not be added without a strong reason (NSIS allows
it mainly for legacy pipelines).

### P2-7 Cleanup helper noise / retry

`cleanup_mode` schedules a reboot delete of the helper on every run even when
it has already been removed, and gives up silently on `.rsis` after ~5s.
Consider a bounded retry with a final "pending delete on reboot" for the
directory contents and suppressing duplicate `PendingFileRenameOperations`
entries.

### P2-8 Registry view default vs NSIS

A 32-bit NSIS stub defaults to the WOW64 32-bit view; RSIS is a 64-bit
binary and defaults to the native (64-bit) view, with `registry-view` to
override. This is correct for a 64-bit installer but should be called out for
projects ported from NSIS.

---

## 4. Where RSIS is already better

- Transactional install with rollback/undo journal and tests; NSIS leaves
  partial state on failure.
- SHA-256 per payload and manifest tamper/truncation tests; NSIS CRC32 is
  optional and can be disabled at runtime.
- Compile-time rejection of `..`/absolute target injection and install-time
  reparse rejection; NSIS relies on runtime name validation only.
- Typed IR + declarative config + unit/integration tests; NSIS is an
  imperative script language with a large runtime.
- Automatic ARP registration, structured logging, and uninstall derived from
  the manifest + state (no script duplication).
- Read-only target clearing is already implemented in the Win32 FS backend.

---

## 5. Deliberate differences (no action, but document)

1. Single appended payload with footer vs NSIS header-at-front data: both
   are single-file; RSIS re-verifies each payload by hash.
2. zstd per file vs solid LZMA: size vs random access/streaming.
3. No `/NCRC`: always verify.
4. Native 64-bit registry view default.
5. Declarative pages vs imperative page callbacks.
6. Helper-based uninstaller self-removal vs `_?=` temp copy; same goal,
   different I/O profile.
7. Per-user default scope vs NSIS's machine/admin default; this is a product
   decision and should stay visible in docs.

---

## 6. Suggested work order

1. P0: move installation to a worker thread; pump the UI loop.
2. P1: per-package icon + version resource patching in the builder.
3. P1: registry `DeleteRegTree` semantics (`key` vs `key-if-empty`).
4. P1: uninstaller reparse checks + cleanup helper ACL/hash.
5. P1: single-instance lock keyed by product/install dir.
6. P1: persist env before-images and restore exactly on uninstall.
7. P1: locked-file reboot fallback for uninstall.
8. P2: finish-page run/readme, progress details, language/RTL, overwrite
   `try` UX.

---

## Appendix: quick source map

| Topic | NSIS |
|---|---|
| Header/lengths/CRC | `Source/exehead/fileform.h:217-246`, `Source/build.cpp:2717-2756` |
| Runtime args | `Source/exehead/Main.c:228-280` |
| Uninstaller temp copy `_?=` | `Source/exehead/Main.c:360-420` |
| Worker thread | `Source/exehead/Ui.c:1631,1742` |
| File overwrite | `Source/exehead/exec.c:514-560` |
| Reboot move | `Source/exehead/util.c:628-648` |
| Registry delete/view | `Source/exehead/exec.c:170-230`, `util.c:653-666` |
| Uninstaller generation | `Source/build.cpp:2900-3349` |
| Version/icon/branding | `makensis` script handling (not a runtime file) |
