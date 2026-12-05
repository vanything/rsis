use std::path::{Path, PathBuf};

use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{
    InstallConfig, LanguageConfig, PackageMetadata, RuntimeConfig, UninstallConfig, UpgradeConfig,
};
use rsis_ir::{Overwrite, Version};
use rsis_package::{Compression, PackageReader, PackageWriter, SpecialEntries};

fn sample_package() -> InstallPackage {
    InstallPackage {
        metadata: PackageMetadata {
            id: "com.rsis.pkgtest".to_string(),
            name: "PkgTest".to_string(),
            version: Version::new(2, 0, 1, 0),
            publisher: "RSIS".to_string(),
            description: String::new(),
            url: String::new(),
        },
        runtime: RuntimeConfig::default(),
        install: InstallConfig::default(),
        uninstall: UninstallConfig::default(),
        upgrade: UpgradeConfig::default(),
        components: vec![],
        tasks: vec![],
        profiles: vec![],
        pages: vec![],
        actions: vec![],
        hooks: vec![],
        execution: vec![],
        language: LanguageConfig::default(),
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rsis-pkg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_sample(path: &Path) {
    let mut writer = PackageWriter::create(path, Compression::Zstd(3)).unwrap();
    writer.write_stub(b"MZ-fake-pe-stub").unwrap();
    writer
        .add_file(
            "app.exe",
            "{install_dir}",
            None,
            Overwrite::IfDiffers,
            false,
            false,
            false,
            1_700_000_000,
            b"binary-content-".repeat(100).as_slice(),
        )
        .unwrap();
    writer
        .add_file(
            "readme.txt",
            "{install_dir}/docs",
            Some("core".to_string()),
            Overwrite::Never,
            false,
            false,
            false,
            1_700_000_001,
            b"hello readme",
        )
        .unwrap();
    writer
        .add_resource("language/en-US.toml", b"title = \"Test\"\n")
        .unwrap();
    writer
        .finish(sample_package(), SpecialEntries::default())
        .unwrap();
}

#[test]
fn round_trips_files_and_manifest() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("setup.exe");
    build_sample(&path);

    let mut reader = PackageReader::open(&path).unwrap();
    let summary = reader.summary();
    assert_eq!(summary.package_id, "com.rsis.pkgtest");
    assert_eq!(summary.version, "2.0.1");
    assert_eq!(summary.file_count, 2);
    assert_eq!(summary.resource_count, 1);

    let first = reader.read_payload(1).unwrap();
    assert_eq!(first, b"binary-content-".repeat(100));
    let second = reader.read_payload(2).unwrap();
    assert_eq!(second, b"hello readme");
    let entry = reader.file_entry(2).unwrap();
    assert_eq!(entry.target, "{install_dir}/docs");
    assert_eq!(entry.component.as_deref(), Some("core"));
    assert_eq!(entry.overwrite, Overwrite::Never);

    let resource = reader.read_resource("language/en-US.toml").unwrap();
    assert_eq!(resource, b"title = \"Test\"\n");
    reader.verify_all().unwrap();

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rejects_non_package_files() {
    let dir = temp_dir("nopkg");
    let path = dir.join("plain.txt");
    std::fs::write(&path, "just text, definitely not a package").unwrap();
    assert!(PackageReader::open(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn rejects_truncated_package() {
    let dir = temp_dir("truncated");
    let path = dir.join("setup.exe");
    build_sample(&path);
    let bytes = std::fs::read(&path).unwrap();
    let truncated = &bytes[..bytes.len() - 40];
    std::fs::write(&path, truncated).unwrap();
    assert!(PackageReader::open(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn detects_tampered_manifest() {
    let dir = temp_dir("manifest-tamper");
    let path = dir.join("setup.exe");
    build_sample(&path);
    let mut bytes = std::fs::read(&path).unwrap();
    let len = bytes.len();
    bytes[len - 64 - 3] ^= 0xFF;
    std::fs::write(&path, &bytes).unwrap();
    let error = open_error(&path);
    assert!(error.contains("manifest"), "unexpected error: {error}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn detects_tampered_payload() {
    let dir = temp_dir("payload-tamper");
    let path = dir.join("setup.exe");
    build_sample(&path);
    let reader = PackageReader::open(&path).unwrap();
    let entry = reader.file_entry(1).unwrap().clone();
    let offset = entry.offset + 4;
    drop(reader);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[offset as usize] ^= 0xFF;
    std::fs::write(&path, &bytes).unwrap();
    let mut reader = PackageReader::open(&path).unwrap();
    assert!(reader.read_payload(1).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn extracts_only_ungated_files_safely() {
    let dir = temp_dir("extract");
    let path = dir.join("setup.exe");
    build_sample(&path);
    let mut reader = PackageReader::open(&path).unwrap();
    let out = dir.join("out");
    let written = reader.extract_to(&out).unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(
        std::fs::read(out.join("app.exe")).unwrap(),
        b"binary-content-".repeat(100)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn extract_rejects_parent_dir_targets() {
    let dir = temp_dir("extract-escape");
    let path = dir.join("evil.exe");
    let mut writer = PackageWriter::create(&path, Compression::None).unwrap();
    writer.write_stub(b"stub").unwrap();
    writer
        .add_file(
            "evil.txt",
            "{install_dir}/../escape",
            None,
            Overwrite::Always,
            false,
            false,
            false,
            0,
            b"evil",
        )
        .unwrap();
    writer
        .finish(sample_package(), SpecialEntries::default())
        .unwrap();
    let mut reader = PackageReader::open(&path).unwrap();
    let out = dir.join("out");
    assert!(reader.extract_to(&out).is_err());
    assert!(!dir.join("escape").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rejects_future_format_version() {
    let dir = temp_dir("version");
    let path = dir.join("setup.exe");
    build_sample(&path);
    let mut bytes = std::fs::read(&path).unwrap();
    let len = bytes.len();
    bytes[len - 56..len - 52].copy_from_slice(&99u32.to_le_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let error = open_error(&path);
    assert!(error.contains("newer"), "unexpected error: {error}");
    std::fs::remove_dir_all(dir).unwrap();
}

fn open_error(path: &Path) -> String {
    match PackageReader::open(path) {
        Ok(_) => panic!("expected package open to fail"),
        Err(error) => error.to_string(),
    }
}
