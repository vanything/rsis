# RPK 鈥?RSIS Package Format

Normative specification of the RSIS package container, format version **7**.
Readers must reject packages with an unknown **newer** format version
(forward incompatibility is deliberate). Version 2 renamed every manifest key
to `kebab-case` as part of the schema naming pass; the binary layout is
unchanged from version 1. Version 7 adds the `shared` payload flag for
`SharedDLLs` reference counting. Implemented by `rsis-package`
(build side: `rsis-builder`; read side: `rsis-runtime`, `rsis-uninstaller`,
`rsis-cli inspect`).

## Layout

```
鈹屸攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹? offset 0
鈹? PE stub                   鈹? rsis-runtime.exe (release build, size-optimized)
鈹溾攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹? data_start
鈹? Header (48 bytes)         鈹? magic "RSISPKG1" 鈥?鈹溾攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹? payload_offset
鈹? Payload blocks            鈹? per-file compressed blobs
鈹溾攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹? manifest_offset
鈹? Manifest (CBOR)           鈹? PackageManifest, sha256 in footer
鈹溾攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹? file end - 64
鈹? Footer (64 bytes)         鈹? magic "RSISFTR1" 鈥?鈹斺攢鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹€鈹?```

Offsets recorded in the header are authoritative; the manifest is written
after the payload so payload offsets are known when it is serialized.

## Header (48 bytes, at `data_start`)

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | magic `RSISPKG1` (ASCII) |
| 8 | 4 | `format_version` = 7 (u32 LE) |
| 12 | 8 | `manifest_offset` (u64 LE, absolute) |
| 20 | 8 | `manifest_len` (u64 LE) |
| 28 | 8 | `payload_offset` (u64 LE, absolute) |
| 36 | 8 | `payload_len` (u64 LE) |
| 44 | 4 | reserved (0) |

## Footer (64 bytes, at end of file)

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | magic `RSISFTR1` (ASCII) |
| 8 | 4 | `format_version` = 7 (u32 LE) |
| 12 | 8 | `header_offset` = `data_start` (u64 LE) |
| 20 | 32 | `manifest_sha256` (SHA-256 of manifest bytes) |
| 52 | 4 | `payload_compression` = 0 none / 1 zstd (u32 LE) |
| 56 | 8 | reserved (0) |

Boot sequence (`rsis-runtime`): open own exe 鈫?seek `len-64` 鈫?verify footer
magic/version 鈫?seek `header_offset` 鈫?verify header magic 鈫?read manifest
range 鈫?hash 鈫?parse CBOR 鈫?payload blocks read on demand.

## Manifest (CBOR)

```rust
pub struct PackageManifest {
    pub format_version: u32,            // = 7
    pub package: PackageMetadata,       // id, name, version, publisher, 鈥?    pub runtime: RuntimeConfig,
    pub install: InstallConfig,
    pub uninstall: UninstallConfig,
    pub upgrade: UpgradeConfig,
    pub components: Vec<Component>,
    pub tasks: Vec<Task>,
    pub profiles: Vec<Profile>,
    pub actions: Vec<ActionNode>,       // compiled IR (static + hooks + flow)
    pub files: Vec<PayloadFile>,        // payload index
    pub resources: Vec<ResourceFile>,   // language tables, license texts
    pub special: SpecialEntries,        // embedded uninstaller marker
}

pub struct PayloadFile {
    pub id: u32,
    pub source_path: String,            // as declared (diagnostics)
    pub target: String,                 // path template
    pub component: Option<String>,
    pub when: Option<String>,           // expression source (kept for plan UI)
    pub overwrite: Overwrite,           // always|never|if-newer|if-differs
    pub restart_replace: bool,
    pub shared: bool,                   // SharedDLLs reference counting
    pub never_uninstall: bool,
    pub offset: u64,                    // absolute into file
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub sha256: [u8; 32],               // of uncompressed bytes
    pub timestamp: u64,                 // mtime seconds (for if-newer)
}
```

The manifest stores **compiled IR actions**, never TOML. Expression sources
are retained where needed for `plan`/`inspect` display.

## Payload blocks

Each `PayloadFile` occupies `[offset, offset+compressed_size)`:

| Bytes | Field |
|---|---|
| 4 | method (0 stored / 1 zstd) 鈥?must match footer compression unless 0 |
| rest | compressed (or raw) bytes; zstd frame, per-file independent (no solid archive) |

Extraction contract per file:

1. Read block, decompress (`method` 0 鈫?copy).
2. Hash uncompressed bytes; mismatch 鈫?**fail install** (no partial trust).
3. Canonicalize target path (rules below); reject violations.
4. Write to temp sibling + rename (atomic-ish replace, avoids half-written
   files and narrows TOCTOU).

Solid compression is intentionally not used: per-file access, partial
`--extract`, and future delta upgrades weigh more than ratio.

## Special entries

- `__uninstaller__`: the `rsis-uninstaller.exe` binary, recorded as a payload
  entry with a reserved id (`special.uninstaller`); installed to
  `<install_dir>\.rsis\uninstall.exe`, co-located with its manifest/state. It is kept out of the app root so a payload file named `uninstall.exe` can never clash with it (ARP and `setup --uninstall` still reach it). At the end of uninstall a helper copied to `%TEMP%` removes the original uninstaller and the `.rsis` directory without requiring a reboot.
- `.rsis/manifest.bin`: full manifest (CBOR) written at install commit.
- `.rsis/state.json`: install state mirror (see docs/transaction.md).

## Integrity model

| Layer | Mechanism |
|---|---|
| Container | magic + version + footer/header cross-check |
| Manifest | SHA-256 in footer |
| Each payload file | SHA-256 in manifest (of uncompressed content) |
| Whole file | out of scope 鈥?Authenticode covers it (below) |

CRC-style checks are never used as a security boundary.

## Security: extraction path rules

Implemented once in `rsis-package`, used by every consumer:

1. Join base + target, then **canonicalize**; the result must remain under
   the base directory (rejects `..`, rooted, and drive-relative inputs 鈥?   Zip-Slip family).
2. Reject NTFS reserved device names where relevant.
3. Before writing any path: if it exists and is a **reparse point**
   (symlink/junction), refuse and follow-free handling only after explicit
   replacement semantics (the runtime refuses; never write through).
4. Payload is written to a sibling temp name then renamed into place.

## Authenticode (M2, documented contract)

Windows PE signing hashes the file as laid out; appending data **after**
signing invalidates it. The supported pipeline is therefore:

```
build (PE + data appended) 鈫?signtool sign setup.exe 鈫?distribute
```

Never sign the stub before appending. `signtool` may be used out-of-process
by `rsis sign` in M2; the runtime itself never signs. Signature verification
of the running setup is provided by Windows `WinVerifyTrust` (M2).
