#![cfg(target_os = "windows")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rsis_ir::Platform;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt as _;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap()
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"))
}

fn stub(name: &str) -> PathBuf {
    let path = target_dir().join("release").join(name);
    if !path.is_file() {
        panic!(
            "missing release stub {}; run `cargo build --release -p rsis-runtime -p rsis-uninstaller` first",
            path.display()
        );
    }
    path
}

struct Project {
    name: String,
    dir: PathBuf,
    install_dir: PathBuf,
    links_dir: PathBuf,
    package_id: String,
    registry_key: String,
}

impl Project {
    fn new(name: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("rsis-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = Project {
            name: name.to_string(),
            install_dir: dir.join("app"),
            links_dir: dir.join("links"),
            package_id: format!("com.rsis.e2e.{name}"),
            registry_key: format!("Software\\RsisTest\\E2E_{name}"),
            dir,
        };
        project.cleanup_state();
        project.cleanup_registry();
        project
    }

    fn state_base(&self) -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|base| PathBuf::from(base).join(&self.package_id).join("rsis"))
    }

    fn cleanup_state(&self) {
        if let Some(package_dir) =
            std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join(&self.package_id))
        {
            let _ = std::fs::remove_dir_all(&package_dir);
            assert!(
                !package_dir.exists(),
                "the package state was left behind at {}",
                package_dir.display()
            );
        }
    }

    fn write_config(&self, version: &str, extra_actions: &str, extra_hooks: &str) {
        let links = self.links_dir.to_string_lossy().replace('\\', "/");
        let registry_key = self.registry_key.replace('\\', "/");
        let config = format!(
            r#"
[package]
id = "{package_id}"
name = "RsisE2E"
version = "{version}"
publisher = "RSIS E2E"

[install]
scope = "user"
default-directory = "{{local_app_data}}/Programs/RsisE2E-E2E-{name}"

[uninstall]
enabled = true

[[components]]
id = "core"
name = "Core"
required = true

[[files]]
source = "payload/**"
target = "{{install_dir}}"

[[shortcuts]]
name = "RsisE2E"
target = "{{install_dir}}/app.txt"
location = "custom"
custom-location = "{links}"

[[registry]]
root = "HKCU"
key = "{registry_key}"
name = "Version"
value = "{{version}}"
uninstall-delete = "key"

{extra_actions}
{extra_hooks}
"#,
            package_id = self.package_id,
            name = self.name,
        );
        std::fs::write(self.dir.join("installer.toml"), config).unwrap();
    }

    fn write_payload(&self, content: &str) {
        let payload = self.dir.join("payload");
        std::fs::create_dir_all(payload.join("nested")).unwrap();
        std::fs::write(payload.join("app.txt"), content).unwrap();
        std::fs::write(payload.join("nested/inner.txt"), "nested file").unwrap();
    }

    fn build(&self) -> PathBuf {
        let mut options = rsis_builder::BuildOptions::new(self.dir.join("installer.toml"));
        options.target = Some(Platform::Windows);
        options.runtime_binary = Some(stub("rsis-runtime.exe"));
        options.uninstaller_binary = Some(stub("rsis-uninstaller.exe"));
        rsis_builder::build(&options).unwrap().output
    }

    fn cleanup_registry(&self) {
        for key in [
            format!(r"HKCU\{}", self.registry_key),
            format!(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                self.package_id
            ),
        ] {
            let _ = Command::new("reg").args(["delete", &key, "/f"]).output();
        }
    }

    fn registry_value(&self, name: &str) -> Option<String> {
        let output = Command::new("reg")
            .args(["query", &format!(r"HKCU\{}", self.registry_key), "/v", name])
            .output()
            .unwrap();
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        text.lines()
            .find(|line| line.contains(name))
            .and_then(|line| line.split_whitespace().last().map(str::to_string))
    }

    fn arp_key_exists(&self) -> bool {
        Command::new("reg")
            .args([
                "query",
                &format!(
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                    self.package_id
                ),
            ])
            .output()
            .unwrap()
            .status
            .success()
    }

    fn install(&self, setup: &Path) -> Output {
        run(
            setup,
            &["--silent", "--dir", self.install_dir.to_str().unwrap()],
        )
    }

    fn cleanup(&self) {
        self.cleanup_registry();
        self.cleanup_state();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_until(timeout_ms: u64, mut check: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if check() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
fn run(exe: &Path, args: &[&str]) -> Output {
    Command::new(exe).args(args).output().unwrap()
}

#[test]
fn install_verify_upgrade_uninstall() {
    let project = Project::new("flow");
    project.cleanup_registry();
    project.write_config("1.0.0", "", "");
    project.write_payload("version one");
    let setup = project.build();

    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");
    assert!(
        install.stdout.is_empty() && install.stderr.is_empty(),
        "a silent install prints nothing on success: {install:?}"
    );
    assert_eq!(
        std::fs::read_to_string(project.install_dir.join("app.txt")).unwrap(),
        "version one"
    );
    assert_eq!(project.registry_value("Version").as_deref(), Some("1.0.0"));
    assert!(project.arp_key_exists());
    assert!(project.links_dir.join("RsisE2E.lnk").is_file());
    assert!(project.install_dir.join(".rsis/uninstall.exe").is_file());

    project.write_config("2.0.0", "", "");
    project.write_payload("version two");
    let setup = project.build();
    let upgrade = project.install(&setup);
    assert!(upgrade.status.success(), "upgrade failed: {upgrade:?}");
    assert_eq!(
        std::fs::read_to_string(project.install_dir.join("app.txt")).unwrap(),
        "version two"
    );
    assert_eq!(project.registry_value("Version").as_deref(), Some("2.0.0"));

    let uninstaller = project.install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["--silent"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    assert!(!project.install_dir.join("app.txt").exists());
    assert!(!project.links_dir.join("RsisE2E.lnk").exists());
    assert!(project.registry_value("Version").is_none());
    assert!(!project.arp_key_exists());
    assert!(
        wait_until(5_000, || !project.install_dir.exists()),
        "uninstaller should remove the install dir (including .rsis) without a reboot"
    );

    project.cleanup();
}

fn user_env(name: &str) -> Option<String> {
    let output = Command::new("reg")
        .args(["query", r"HKCU\Environment", "/v", name])
        .output()
        .unwrap();
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    text.lines()
        .find(|line| line.contains(name))
        .and_then(|line| line.split_whitespace().last().map(str::to_string))
}

#[test]
fn environment_is_restored_exactly_on_uninstall() {
    let project = Project::new("env-exact");
    project.cleanup_registry();
    let name = "RsisE2EEnvExact";
    let _ = Command::new("reg")
        .args([
            "add",
            r"HKCU\Environment",
            "/v",
            name,
            "/t",
            "REG_SZ",
            "/d",
            "before",
            "/f",
        ])
        .output();
    let extra_actions = format!(
        r#"
[[environment]]
name = "{name}"
value = "after"
mode = "set"
scope = "user"
"#
    );
    project.write_config("1.0.0", &extra_actions, "");
    project.write_payload("env payload");
    let setup = project.build();

    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");
    assert_eq!(user_env(name).as_deref(), Some("after"));

    let uninstaller = project.install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["--silent"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    assert_eq!(
        user_env(name).as_deref(),
        Some("before"),
        "uninstall must restore the exact pre-install value"
    );

    let _ = Command::new("reg")
        .args(["delete", r"HKCU\Environment", "/v", name, "/f"])
        .output();
    project.cleanup();
}
#[test]
fn repair_restores_modified_payload_files() {
    let project = Project::new("repair");
    project.cleanup_registry();
    project.write_config("1.0.0", "", "");
    project.write_payload("original content");
    let setup = project.build();

    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");
    let app = project.install_dir.join("app.txt");
    assert_eq!(std::fs::read_to_string(&app).unwrap(), "original content");
    std::fs::write(&app, "corrupted content").unwrap();

    let repair = run(
        &setup,
        &[
            "--silent",
            "--repair",
            "--dir",
            project.install_dir.to_str().unwrap(),
        ],
    );
    assert!(repair.status.success(), "repair failed: {repair:?}");
    assert_eq!(
        std::fs::read_to_string(&app).unwrap(),
        "original content",
        "repair must re-deploy modified payload files"
    );

    let uninstaller = project.install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["--silent"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    project.cleanup();
}
#[test]
fn failing_install_rolls_back() {
    let project = Project::new("rollback");
    project.cleanup_registry();
    let extra_actions = r#"
[[actions]]
id = "force_failure"
type = "assert"
expression = "1 == 2"
message = "forced failure"
"#;
    let extra_hooks = r#"
[hooks]
post-install = ["force_failure"]
"#;
    project.write_config("1.0.0", extra_actions, extra_hooks);
    project.write_payload("should be rolled back");
    let setup = project.build();

    let install = project.install(&setup);
    assert!(!install.status.success(), "install unexpectedly succeeded");
    assert!(!project.install_dir.join("app.txt").exists());
    assert!(!project.arp_key_exists());
    assert!(project.registry_value("Version").is_none());

    project.cleanup();
}

#[test]
fn corrupt_package_is_rejected() {
    let project = Project::new("corrupt");
    project.write_config("1.0.0", "", "");
    project.write_payload("payload");
    let setup = project.build();
    let bytes = std::fs::read(&setup).unwrap();
    std::fs::write(&setup, &bytes[..bytes.len() - 100]).unwrap();
    if let Ok(output) = Command::new(&setup).arg("--silent").output() {
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert!(
            stderr.contains("RSIS") || stderr.contains("package"),
            "unexpected stderr: {stderr}"
        );
    }
    project.cleanup();
}

#[test]
fn extract_mode_writes_payload_only() {
    let project = Project::new("extract");
    project.write_config("1.0.0", "", "");
    project.write_payload("extract me");
    let setup = project.build();
    let destination = project.dir.join("extracted");
    let result = run(&setup, &["--extract", destination.to_str().unwrap()]);
    assert!(result.status.success(), "extract failed: {result:?}");
    assert_eq!(
        std::fs::read_to_string(destination.join("app.txt")).unwrap(),
        "extract me"
    );
    project.cleanup();
}

#[test]
fn passive_mode_prints_progress() {
    let project = Project::new("passive");
    project.write_config("1.0.0", "", "");
    project.write_payload("passive payload");
    let setup = project.build();
    let output = Command::new(&setup)
        .args(["--passive", "--dir", project.install_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "passive install failed: {output:?}"
    );
    // Progress is a diagnostic and goes to stderr; stdout only carries results.
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        stderr.contains('%') || stderr.contains("deploy.file"),
        "expected progress output on stderr, got: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        stdout.contains("done:") && !stdout.contains('%'),
        "stdout should only carry the result, got: {stdout}"
    );
    assert!(project.install_dir.join("app.txt").is_file());
    project.cleanup();
}

#[test]
fn setup_switches_are_checked_before_anything_runs() {
    let project = Project::new("switches");
    project.write_config("1.2.3", "", "");
    project.write_payload("never installed");
    let setup = project.build();

    let version = run(&setup, &["--version"]);
    assert!(version.status.success(), "{version:?}");
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        "RsisE2E 1.2.3"
    );
    let help = run(&setup, &["--help"]);
    assert!(help.status.success(), "{help:?}");
    let help = String::from_utf8_lossy(&help.stdout).to_string();
    for expected in [
        "--silent",
        "--components <ID>",
        "Install without any user interface",
    ] {
        assert!(help.contains(expected), "help lacks `{expected}`:\n{help}");
    }
    for conflicting in [
        &["--silent", "--passive"][..],
        &["--extract", "out", "--silent"],
        &["--uninstall", "--dir", "dir"],
        &["--uninstall", "--repair"],
        &["--components", "nope"],
        &["/COMPONENTS=nope"],
    ] {
        let output = run(&setup, conflicting);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{conflicting:?} should be a usage error: {output:?}"
        );
    }
    assert!(!project.state_base().unwrap().exists());
    project.cleanup();
}

#[test]
fn nsis_style_switches_install_an_unquoted_directory() {
    let project = Project::new("nsis");
    project.cleanup_registry();
    project.write_config("1.0.0", "", "");
    project.write_payload("nsis payload");
    let setup = project.build();
    let install_dir = project.dir.join("directory with spaces");

    // The canonical NSIS line: `/S` and an unquoted `/D=` path with spaces.
    let output = Command::new(&setup)
        .raw_arg(format!("/SILENT /D={}", install_dir.display()))
        .output()
        .unwrap();
    assert!(output.status.success(), "install failed: {output:?}");
    assert_eq!(
        std::fs::read_to_string(install_dir.join("app.txt")).unwrap(),
        "nsis payload"
    );
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        stderr.contains('%') || stderr.contains("deploy.file"),
        "Inno's /SILENT keeps console progress: {stderr}"
    );

    let uninstaller = install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["/S"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    assert!(wait_until(5_000, || !install_dir.exists()));
    project.cleanup();
}

#[test]
fn setup_uninstall_runs_the_uninstaller_and_returns_its_exit_code() {
    let project = Project::new("setup-uninstall");
    project.cleanup_registry();
    project.write_config("1.0.0", "", "");
    project.write_payload("payload");
    let setup = project.build();
    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");

    let uninstall = run(&setup, &["--uninstall", "--silent"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    assert!(wait_until(5_000, || {
        !project.install_dir.join(".rsis").exists()
    }));

    let again = run(&setup, &["--uninstall", "--silent"]);
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    let stderr = String::from_utf8_lossy(&again.stderr).to_string();
    assert!(stderr.contains("not installed"), "{stderr}");
    project.cleanup();
}

#[test]
fn uninstaller_passive_mode_prints_progress() {
    let project = Project::new("uninstall-passive");
    project.cleanup_registry();
    project.write_config("1.0.0", "", "");
    project.write_payload("payload");
    let setup = project.build();
    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");

    let uninstaller = project.install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["--passive"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    let stderr = String::from_utf8_lossy(&uninstall.stderr).to_string();
    assert!(stderr.contains("removing files"), "{stderr}");
    let stdout = String::from_utf8_lossy(&uninstall.stdout).to_string();
    assert!(stdout.contains("done:"), "{stdout}");
    project.cleanup();
}

#[test]
fn interrupted_transaction_is_rolled_back_on_next_start() {
    let project = Project::new("recovery");
    project.write_config("1.0.0", "", "");
    project.write_payload("payload");
    let setup = project.build();

    let victim = project.dir.join("victim.txt");
    std::fs::write(&victim, "created by crashed install").unwrap();
    let base = project.state_base().unwrap();
    let tx_id = "11111111-2222-3333-4444-555555555555";
    let tx_dir = base.join("transactions").join(tx_id);
    std::fs::create_dir_all(tx_dir.join("backups")).unwrap();
    let record = rsis_transaction::TxRecord {
        seq: 1,
        action_id: "file:0".to_string(),
        action_kind: "deploy.file".to_string(),
        status: rsis_transaction::RecordStatus::Executed,
        undo: rsis_transaction::UndoRecord::CreatedFile {
            path: victim.to_string_lossy().to_string(),
        },
        timestamp: 0,
    };
    std::fs::write(
        tx_dir.join("journal.jsonl"),
        format!("{}\n", serde_json::to_string(&record).unwrap()),
    )
    .unwrap();
    std::fs::write(
        base.join("transactions").join("active.json"),
        format!(r#"{{"id":"{tx_id}","phase":"install","started":0}}"#),
    )
    .unwrap();

    let output = Command::new(&setup)
        .args(["--silent", "--dir", project.install_dir.to_str().unwrap()])
        .output()
        .unwrap();
    // Recovery stops before installing: the documented exit code tells
    // automation to run setup a second time.
    assert_eq!(
        output.status.code(),
        Some(3),
        "expected the recovery exit code 3: {output:?}"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("rolled back"),
        "{output:?}"
    );
    assert!(
        !project.install_dir.join("app.txt").exists(),
        "recovery must not install in the same run: {output:?}"
    );
    assert!(
        !victim.exists(),
        "recovery should roll back files created by the interrupted install"
    );

    let install = project.install(&setup);
    assert!(install.status.success(), "second run failed: {install:?}");
    assert!(project.install_dir.join("app.txt").is_file());
    project.cleanup();
}

#[test]
fn uninstall_preserves_configured_patterns() {
    let project = Project::new("preserve");
    project.cleanup_registry();
    let links = project.links_dir.to_string_lossy().replace('\\', "/");
    let registry_key = project.registry_key.replace('\\', "/");
    let config = format!(
        r#"
[package]
id = "{package_id}"
name = "RsisE2E"
version = "1.0.0"

[install]
scope = "user"

[uninstall]
enabled = true
preserve = ["keep/**"]

[[components]]
id = "core"
name = "Core"
required = true

[[files]]
source = "payload/**"
target = "{{install_dir}}"

[[files]]
source = "payload-keep/**"
target = "{{install_dir}}/keep"

[[shortcuts]]
name = "RsisE2E"
target = "{{install_dir}}/app.txt"
location = "custom"
custom-location = "{links}"

[[registry]]
root = "HKCU"
key = "{registry_key}"
name = "Version"
value = "{{version}}"
uninstall-delete = "key"
"#,
        package_id = project.package_id,
    );
    std::fs::write(project.dir.join("installer.toml"), config).unwrap();
    std::fs::create_dir_all(project.dir.join("payload")).unwrap();
    std::fs::write(project.dir.join("payload/app.txt"), "app file").unwrap();
    std::fs::create_dir_all(project.dir.join("payload-keep")).unwrap();
    std::fs::write(project.dir.join("payload-keep/kept.txt"), "user data").unwrap();
    let setup = project.build();

    let install = project.install(&setup);
    assert!(install.status.success(), "install failed: {install:?}");
    assert!(project.install_dir.join("keep/kept.txt").is_file());

    let uninstaller = project.install_dir.join(".rsis/uninstall.exe");
    let uninstall = run(&uninstaller, &["--silent"]);
    assert!(
        uninstall.status.success(),
        "uninstall failed: {uninstall:?}"
    );
    assert!(wait_until(5_000, || {
        !project.install_dir.join(".rsis").exists()
    }));
    assert!(!project.install_dir.join("app.txt").exists());
    assert_eq!(
        std::fs::read_to_string(project.install_dir.join("keep/kept.txt")).unwrap(),
        "user data"
    );
    project.cleanup();
}
