use std::path::PathBuf;

fn example_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("apps")
        .join("rsis-cli")
        .join("examples")
        .join(name)
}

#[test]
fn glob_star_star_matches_files() {
    let base = example_dir("basic").canonicalize().unwrap();
    let root = base.to_string_lossy().replace('\\', "/");
    let root = root.trim_start_matches("//?/").to_string();
    let pattern = format!("{root}/dist/app/**/*");
    let matches: Vec<PathBuf> = glob::glob(&pattern)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .collect();
    assert!(
        matches.iter().any(|path| path.is_file()),
        "pattern {pattern} matched {matches:?}"
    );
}

#[test]
fn builder_packs_all_example_files() {
    let base = example_dir("basic");
    let options = rsis_builder::BuildOptions {
        config_path: base.join("installer.toml"),
        target: None,
        runtime_binary: Some(fake_stub(&base, "runtime-stub.bin")),
        uninstaller_binary: Some(fake_stub(&base, "uninstaller-stub.bin")),
        runtime_stub: None,
        uninstaller_stub: None,
        source_stubs: false,
    };
    let output = rsis_builder::build(&options).unwrap();
    assert_eq!(output.files, 3, "expected 2 payload files + uninstaller");
    let _ = std::fs::remove_file(output.output);
}

fn fake_stub(base: &std::path::Path, name: &str) -> PathBuf {
    let path = base.join(name);
    std::fs::write(&path, b"MZ-fake-stub").unwrap();
    path
}

#[test]
fn rejects_cross_target_builds() {
    let base = example_dir("basic");
    let mut options = rsis_builder::BuildOptions::new(base.join("installer.toml"));
    options.target = Some(rsis_ir::Platform::Linux);
    let error = rsis_builder::build(&options).unwrap_err().to_string();
    assert!(error.contains("cross-target"), "{error}");
}

#[test]
fn probe_glob_variants() {
    let base = example_dir("basic");
    let base = std::fs::canonicalize(&base).unwrap();
    for suffix in [
        "dist/app/*",
        "dist/app/**",
        "dist/app/**/*",
        "dist/**",
        "dist/**/*",
    ] {
        let pattern = base.join(suffix).to_string_lossy().replace('\\', "/");
        let matches: Vec<String> = glob::glob(&pattern)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|p| p.display().to_string())
            .collect();
        println!("{suffix} -> {matches:?}");
    }
}

#[test]
fn embeds_language_resources() {
    let dir = std::env::temp_dir().join(format!("rsis-language-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::create_dir_all(dir.join("langs")).unwrap();
    std::fs::write(dir.join("payload/app.txt"), "payload").unwrap();
    std::fs::write(
        dir.join("langs/en-US.toml"),
        "install.start = \"Installing LanguageTest\"\n",
    )
    .unwrap();
    let config = r#"
[package]
id = "com.rsis.language.test"
name = "LanguageTest"
version = "1.0.0"

[language]
default = "en-US"

[language.files]
en-US = "langs/en-US.toml"

[[files]]
source = "payload/**"
target = "{install_dir}"
"#;
    std::fs::write(dir.join("installer.toml"), config).unwrap();
    let mut options = rsis_builder::BuildOptions::new(dir.join("installer.toml"));
    options.runtime_binary = Some(fake_stub(&dir, "runtime-stub.bin"));
    options.uninstaller_binary = Some(fake_stub(&dir, "uninstaller-stub.bin"));
    let output = rsis_builder::build(&options).unwrap();
    let mut reader = rsis_package::PackageReader::open(&output.output).unwrap();
    let resource = reader.read_resource("language/en-US.toml").unwrap();
    let text = String::from_utf8(resource).unwrap();
    assert!(text.contains("LanguageTest"));
    assert!(reader.manifest().special.uninstaller.is_some());
    let _ = std::fs::remove_file(output.output);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embeds_license_page_resources() {
    let dir = std::env::temp_dir().join(format!("rsis-license-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::write(dir.join("payload/app.txt"), "payload").unwrap();
    std::fs::write(dir.join("LICENSE.txt"), "License text for test").unwrap();
    let config = r#"
[package]
id = "com.rsis.license.test"
name = "LicenseTest"
version = "1.0.0"

[[files]]
source = "payload/**"
target = "{install_dir}"

[[pages]]
id = "welcome"
type = "welcome"

[[pages]]
id = "license"
type = "license"
source = "LICENSE.txt"
"#;
    std::fs::write(dir.join("installer.toml"), config).unwrap();
    let mut options = rsis_builder::BuildOptions::new(dir.join("installer.toml"));
    options.runtime_binary = Some(fake_stub(&dir, "runtime-stub.bin"));
    options.uninstaller_binary = Some(fake_stub(&dir, "uninstaller-stub.bin"));
    let output = rsis_builder::build(&options).unwrap();
    let mut reader = rsis_package::PackageReader::open(&output.output).unwrap();
    let resource = reader.read_resource("license/license").unwrap();
    assert_eq!(
        String::from_utf8(resource).unwrap(),
        "License text for test"
    );
    let _ = std::fs::remove_file(output.output);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_missing_branding_icon() {
    let dir = std::env::temp_dir().join(format!("rsis-branding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::write(dir.join("payload/app.txt"), "payload").unwrap();
    let config = r#"
[package]
id = "com.rsis.branding.test"
name = "BrandingTest"
version = "1.0.0"

[build]
icon = "missing.ico"

[[files]]
source = "payload/**"
target = "{install_dir}"
"#;
    std::fs::write(dir.join("installer.toml"), config).unwrap();
    let mut options = rsis_builder::BuildOptions::new(dir.join("installer.toml"));
    options.runtime_binary = Some(fake_stub(&dir, "runtime-stub.bin"));
    options.uninstaller_binary = Some(fake_stub(&dir, "uninstaller-stub.bin"));
    let error = rsis_builder::build(&options).unwrap_err().to_string();
    assert!(
        error.contains("icon") && error.contains("not found"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_packages_with_no_matching_payload() {
    let dir = std::env::temp_dir().join(format!("rsis-empty-payload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = r#"
[package]
id = "com.rsis.empty.payload"
name = "Empty"
version = "1.0.0"

[[files]]
source = "missing/**"
target = "{install_dir}"
"#;
    std::fs::write(dir.join("installer.toml"), config).unwrap();
    let mut options = rsis_builder::BuildOptions::new(dir.join("installer.toml"));
    options.runtime_binary = Some(fake_stub(&dir, "runtime-stub.bin"));
    options.uninstaller_binary = Some(fake_stub(&dir, "uninstaller-stub.bin"));
    let error = rsis_builder::build(&options).unwrap_err().to_string();
    assert!(error.contains("no payload files matched"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}
