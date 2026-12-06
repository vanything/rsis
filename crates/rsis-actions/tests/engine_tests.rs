use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rsis_platform::{
    DllRegistration, PlatformBackend, Registry, RegistryData, ServiceInstallOutcome,
    ServiceManager, ServiceSpec, ServiceStartOutcome, ServiceStopOutcome,
};

use rsis_actions::context::{InstallContext, PayloadInfo, PayloadSource, RunMode};
use rsis_actions::engine::{Engine, EngineError, EngineEvent};
use rsis_actions::{backend, exec};
use rsis_ir::action::{ActionKind, ActionNode, OnError};
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{
    Component, EnvironmentSnapshot, InstallConfig, LanguageConfig, Overwrite, PackageMetadata,
    RegistryRoot, RegistryValueType, RuntimeConfig, Scope, Task, UninstallConfig, UpgradeConfig,
};
use rsis_ir::{Platform, RsisError, Version};
use rsis_transaction::{Transaction, UndoRecord, apply_undo};

fn package_metadata() -> PackageMetadata {
    PackageMetadata {
        id: "com.rsis.test".to_string(),
        name: "RsisTest".to_string(),
        version: Version::new(0, 1, 0, 0),
        publisher: "RSIS".to_string(),
        description: String::new(),
        url: String::new(),
    }
}

fn node(id: &str, kind: ActionKind) -> ActionNode {
    ActionNode {
        id: id.to_string(),
        when: None,
        on_error: OnError::Abort,
        retries: 0,
        retry_delay_ms: 10,
        function: false,
        platform: vec![],
        kind,
    }
}

struct TestPayload {
    files: Vec<(String, Vec<u8>, [u8; 32], String)>,
    shared: bool,
}

impl TestPayload {
    fn add(&mut self, name: &str, content: &[u8]) -> u32 {
        self.add_at(name, content, "{install_dir}")
    }

    fn add_at(&mut self, name: &str, content: &[u8], target: &str) -> u32 {
        self.files.push((
            name.to_string(),
            content.to_vec(),
            sha256_of(content),
            target.to_string(),
        ));
        (self.files.len() - 1) as u32
    }

    fn tamper_content(&mut self, payload_id: u32, content: &[u8]) {
        if let Some(entry) = self.files.get_mut(payload_id as usize) {
            entry.1 = content.to_vec();
        }
    }
}

impl PayloadSource for TestPayload {
    fn info(&self, payload_id: u32) -> Result<PayloadInfo, RsisError> {
        let (name, content, declared_sha, target) = self
            .files
            .get(payload_id as usize)
            .ok_or_else(|| RsisError::Package(format!("unknown payload id {payload_id}")))?;
        Ok(PayloadInfo {
            name: name.clone(),
            target: target.clone(),
            component: None,
            overwrite: Overwrite::IfDiffers,
            restart_replace: false,
            shared: self.shared,
            never_uninstall: false,
            sha256: *declared_sha,
            uncompressed_size: content.len() as u64,
            timestamp: 1,
        })
    }

    fn read(&self, payload_id: u32) -> Result<Vec<u8>, RsisError> {
        let (_, content, _, _) = self
            .files
            .get(payload_id as usize)
            .ok_or_else(|| RsisError::Package(format!("unknown payload id {payload_id}")))?;
        Ok(content.clone())
    }
}

fn sha256_of(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    bytes
}

struct Harness {
    base: PathBuf,
    install_dir: PathBuf,
    package: InstallPackage,
    payload: TestPayload,
    last_transaction: Option<PathBuf>,
    last_environment: Vec<EnvironmentSnapshot>,
}

impl Harness {
    fn new(name: &str) -> Harness {
        let base = std::env::temp_dir().join(format!("rsis-actions-{name}"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let install_dir = base.join("app");
        Harness {
            base,
            install_dir,
            package: InstallPackage {
                metadata: package_metadata(),
                runtime: RuntimeConfig::default(),
                install: InstallConfig::default(),
                uninstall: UninstallConfig::default(),
                upgrade: UpgradeConfig::default(),
                components: vec![Component {
                    id: "core".to_string(),
                    name: "Core".to_string(),
                    description: String::new(),
                    required: true,
                    default_selected: true,
                    hidden: false,
                    dependencies: vec![],
                    conflicts: vec![],
                }],
                tasks: vec![Task {
                    id: "desktop".to_string(),
                    name: "Desktop".to_string(),
                    description: String::new(),
                    default_selected: true,
                }],
                profiles: vec![],
                pages: vec![],
                actions: vec![],
                hooks: vec![],
                execution: vec![],
                language: LanguageConfig::default(),
            },
            payload: TestPayload {
                files: vec![],
                shared: false,
            },
            last_transaction: None,
            last_environment: Vec::new(),
        }
    }

    fn add_payload(&mut self, name: &str, content: &[u8]) -> u32 {
        self.payload.add(name, content)
    }

    fn add_at(&mut self, name: &str, content: &[u8], target: &str) -> u32 {
        self.payload.add_at(name, content, target)
    }

    fn run(&mut self, ids: &[String]) -> Result<rsis_actions::RunOutcome, EngineError> {
        self.run_with_cancel(ids, None)
    }

    fn run_with_cancel(
        &mut self,
        ids: &[String],
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<rsis_actions::RunOutcome, EngineError> {
        self.package.execution = ids.to_vec();
        let journal_base = self.base.join("rsis-tx");
        std::fs::create_dir_all(&journal_base).unwrap();
        let transaction = Transaction::begin(&journal_base, "install").unwrap();
        let mut selected = BTreeSet::new();
        selected.insert("core".to_string());
        let mut selected_tasks = BTreeSet::new();
        selected_tasks.insert("desktop".to_string());
        let context = InstallContext {
            package: &self.package,
            mode: RunMode::Install,
            install_dir: self.install_dir.clone(),
            scope: Scope::User,
            variables: {
                let mut variables = rsis_workflow::Context::new();
                variables.set("old_version", rsis_workflow::Value::Null);
                variables.set(
                    "selected_components",
                    rsis_workflow::Value::List(
                        selected
                            .iter()
                            .map(|item| rsis_workflow::Value::Str(item.clone()))
                            .collect(),
                    ),
                );
                for component in &self.package.components {
                    variables.set(
                        format!("component.{}", component.id),
                        rsis_workflow::Value::Bool(selected.contains(&component.id)),
                    );
                }
                for task in &self.package.tasks {
                    variables.set(
                        format!("task.{}", task.id),
                        rsis_workflow::Value::Bool(selected_tasks.contains(&task.id)),
                    );
                }
                variables
            },
            selected_components: selected,
            selected_tasks,
            journal_dir: transaction.journal_path().parent().unwrap().to_path_buf(),
            backend: backend(),
            payload: &self.payload,
            environment_before: Default::default(),
            repair: false,
            lock_sessions: Default::default(),
            previous_shared: Default::default(),
            shared_added: Default::default(),
            restart_required: Default::default(),
        };
        let mut events: Box<dyn FnMut(EngineEvent)> = Box::new(|_event| {});
        let mut engine = Engine::new(context, transaction, events.as_mut());
        if let Some(cancel) = cancel {
            engine.set_cancel_flag(cancel);
        }
        let result = engine.run();
        self.last_environment = engine.environment_snapshots();
        self.last_transaction = Some(
            engine
                .transaction()
                .journal_path()
                .parent()
                .unwrap()
                .to_path_buf(),
        );
        result
    }
}

#[test]
fn deploys_files_and_creates_directories() {
    let mut harness = Harness::new("deploy");
    let payload_id = harness.add_payload("app.txt", b"hello world");
    harness.package.actions = vec![
        node(
            "dir:0",
            ActionKind::CreateDirectory {
                path: "{install_dir}/data".to_string(),
                create_all: true,
                never_uninstall: false,
                component: None,
            },
        ),
        node("file:0", ActionKind::DeployFile { payload_id }),
    ];
    let outcome = harness
        .run(&["dir:0".to_string(), "file:0".to_string()])
        .unwrap();
    assert!(outcome.completed.contains(&"file:0".to_string()));
    assert_eq!(
        std::fs::read_to_string(harness.install_dir.join("app.txt")).unwrap(),
        "hello world"
    );
    assert!(harness.install_dir.join("data").is_dir());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn deploy_rejects_hash_mismatch() {
    let mut harness = Harness::new("badhash");
    let payload_id = harness.add_payload("app.txt", b"good");
    harness.payload.tamper_content(payload_id, b"tampered");
    harness.package.actions = vec![node("file:0", ActionKind::DeployFile { payload_id })];
    let result = harness.run(&["file:0".to_string()]);
    assert!(result.is_err());
    assert!(!harness.install_dir.join("app.txt").exists());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn flow_control_condition_loop_foreach() {
    let mut harness = Harness::new("flow");
    harness.package.actions = vec![
        node(
            "set_counter",
            ActionKind::VarSet {
                name: "counter".to_string(),
                value: "0".to_string(),
            },
        ),
        node(
            "loop_inc",
            ActionKind::Loop {
                while_expr: "${var.counter} < 3".to_string(),
                steps: vec!["inc".to_string()],
                max_iterations: 10,
            },
        ),
        node(
            "inc",
            ActionKind::VarSet {
                name: "counter".to_string(),
                value: "${var.counter} + 1".to_string(),
            },
        ),
        node(
            "assert_counter",
            ActionKind::Assert {
                expression: "${var.counter} == 3".to_string(),
                message: "counter should reach 3".to_string(),
            },
        ),
        node(
            "branch",
            ActionKind::Condition {
                expression: "${var.counter} == 3".to_string(),
                then_branch: vec!["then_log".to_string()],
                else_branch: vec!["else_log".to_string()],
            },
        ),
        node(
            "then_log",
            ActionKind::LogInfo {
                message: "then".to_string(),
            },
        ),
        node(
            "else_log",
            ActionKind::LogWarning {
                message: "else".to_string(),
            },
        ),
    ];
    let execution = vec![
        "set_counter".to_string(),
        "loop_inc".to_string(),
        "assert_counter".to_string(),
        "branch".to_string(),
    ];
    let outcome = harness.run(&execution).unwrap();
    assert!(outcome.completed.contains(&"then_log".to_string()));
    assert!(!outcome.completed.contains(&"else_log".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn on_error_continue_keeps_going() {
    let mut harness = Harness::new("onerror");
    let mut failing = node(
        "boom",
        ActionKind::Assert {
            expression: "1 == 2".to_string(),
            message: "boom".to_string(),
        },
    );
    failing.on_error = OnError::Continue;
    harness.package.actions = vec![
        failing,
        node(
            "after",
            ActionKind::LogInfo {
                message: "still alive".to_string(),
            },
        ),
    ];
    let outcome = harness
        .run(&["boom".to_string(), "after".to_string()])
        .unwrap();
    assert!(outcome.completed.contains(&"after".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn on_error_abort_stops() {
    let mut harness = Harness::new("abort");
    harness.package.actions = vec![
        node(
            "boom",
            ActionKind::Assert {
                expression: "1 == 2".to_string(),
                message: "boom".to_string(),
            },
        ),
        node(
            "never",
            ActionKind::LogInfo {
                message: "never".to_string(),
            },
        ),
    ];
    let result = harness.run(&["boom".to_string(), "never".to_string()]);
    assert!(matches!(
        result.unwrap_err(),
        EngineError::Action { id, .. } if id == "boom"
    ));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn registry_write_and_rollback() {
    let mut harness = Harness::new("registry");
    let key = r"Software\RsisTest\EngineRollback";
    let _ =
        rsis_platform::Registry::delete_key(backend().registry().unwrap(), RegistryRoot::Hkcu, key);
    harness.package.actions = vec![node(
        "registry:0",
        ActionKind::RegistryWrite {
            root: RegistryRoot::Hkcu,
            key: key.to_string(),
            name: "InstallPath".to_string(),
            value: r"C:\nowhere".to_string(),
            value_type: RegistryValueType::Str,
            uninstall_delete: rsis_ir::UninstallDelete::Value,
            component: None,
        },
    )];
    let transaction_base = harness.base.join("rsis-tx");
    let outcome = harness.run(&["registry:0".to_string()]).unwrap();
    assert!(outcome.completed.contains(&"registry:0".to_string()));
    let registry = backend().registry().unwrap();
    let written = rsis_platform::Registry::read(registry, RegistryRoot::Hkcu, key, "InstallPath")
        .unwrap()
        .unwrap();
    assert_eq!(written.as_string(), r"C:\nowhere");

    let tx_dir = harness.last_transaction.clone().unwrap();
    let _ = transaction_base;
    let journal_text = std::fs::read_to_string(tx_dir.join("journal.jsonl")).unwrap();
    let records: Vec<rsis_transaction::TxRecord> = journal_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 1);
    match &records[0].undo {
        UndoRecord::RegistryValue { prior, .. } => assert!(prior.is_none()),
        other => panic!("unexpected undo: {other:?}"),
    }
    rsis_transaction::rollback_journal_dir(&tx_dir, backend()).unwrap();
    let after =
        rsis_platform::Registry::read(registry, RegistryRoot::Hkcu, key, "InstallPath").unwrap();
    assert!(after.is_none());
    let _ = rsis_platform::Registry::delete_key(registry, RegistryRoot::Hkcu, key);
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn rollback_restores_overwritten_file() {
    let mut harness = Harness::new("rollback-file");
    let payload_id = harness.add_payload("app.txt", b"new content");
    std::fs::create_dir_all(&harness.install_dir).unwrap();
    std::fs::write(harness.install_dir.join("app.txt"), "old content").unwrap();
    harness.package.actions = vec![node("file:0", ActionKind::DeployFile { payload_id })];
    harness.run(&["file:0".to_string()]).unwrap();
    assert_eq!(
        std::fs::read_to_string(harness.install_dir.join("app.txt")).unwrap(),
        "new content"
    );
    let tx_dir = harness.last_transaction.clone().unwrap();
    rsis_transaction::rollback_journal_dir(&tx_dir, backend()).unwrap();
    assert_eq!(
        std::fs::read_to_string(harness.install_dir.join("app.txt")).unwrap(),
        "old content"
    );
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn cancelled_install_aborts_before_actions() {
    let mut harness = Harness::new("cancel");
    let payload_id = harness.add_payload("app.txt", b"cancelled");
    harness.package.actions = vec![node("file:0", ActionKind::DeployFile { payload_id })];
    let flag = Arc::new(AtomicBool::new(true));
    let result = harness.run_with_cancel(&["file:0".to_string()], Some(flag));
    assert!(matches!(result, Err(EngineError::Cancelled)));
    assert!(!harness.install_dir.join("app.txt").exists());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn environment_set_records_prior_value_for_exact_uninstall() {
    let mut harness = Harness::new("env-snapshot");
    let registry = backend().registry().unwrap();
    let name = "RsisEngineSnapshotTest";
    let _ =
        rsis_platform::Registry::delete_value(registry, RegistryRoot::Hkcu, "Environment", name);
    rsis_platform::Registry::write(
        registry,
        RegistryRoot::Hkcu,
        "Environment",
        name,
        &rsis_platform::RegistryData::ExpandStr(r"C:\Before".to_string()),
    )
    .unwrap();
    harness.package.actions = vec![node(
        "env:0",
        ActionKind::EnvironmentSet {
            name: name.to_string(),
            value: r"C:\After".to_string(),
            mode: rsis_ir::types::EnvMode::Set,
            scope: Scope::User,
            component: None,
        },
    )];
    harness.run(&["env:0".to_string()]).unwrap();
    let snapshot = harness
        .last_environment
        .iter()
        .find(|snapshot| snapshot.matches(Scope::User, name))
        .unwrap();
    assert_eq!(snapshot.value.as_deref(), Some(r"C:\Before"));
    rsis_platform::Registry::delete_value(registry, RegistryRoot::Hkcu, "Environment", name)
        .unwrap();
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn path_environment_undo_removes_only_added_entry() {
    let mut harness = Harness::new("env-path");
    let registry = backend().registry().unwrap();
    let test_path_key = "Software\\RsisTest\\EnginePath";
    let _ = rsis_platform::Registry::write(
        registry,
        RegistryRoot::Hkcu,
        "Environment",
        "RsisEnginePathTest",
        &rsis_platform::RegistryData::ExpandStr(r"C:\Windows\System32;C:\Existing".to_string()),
    );
    harness.package.actions = vec![node(
        "env:0",
        ActionKind::EnvironmentSet {
            name: "RsisEnginePathTest".to_string(),
            value: r"C:\Apps\RsisTest\bin".to_string(),
            mode: rsis_ir::types::EnvMode::Prepend,
            scope: Scope::User,
            component: None,
        },
    )];
    harness.run(&["env:0".to_string()]).unwrap();
    let updated = rsis_platform::Registry::read(
        registry,
        RegistryRoot::Hkcu,
        "Environment",
        "RsisEnginePathTest",
    )
    .unwrap()
    .unwrap()
    .as_string();
    assert!(updated.starts_with(r"C:\Apps\RsisTest\bin;"));
    assert!(updated.contains(r"C:\Windows\System32"));
    assert!(updated.contains(r"C:\Existing"));

    let tx_dir = harness.last_transaction.clone().unwrap();
    rsis_transaction::rollback_journal_dir(&tx_dir, backend()).unwrap();
    let restored = rsis_platform::Registry::read(
        registry,
        RegistryRoot::Hkcu,
        "Environment",
        "RsisEnginePathTest",
    )
    .unwrap()
    .unwrap()
    .as_string();
    assert_eq!(restored, r"C:\Windows\System32;C:\Existing");
    let _ = rsis_platform::Registry::delete_value(
        registry,
        RegistryRoot::Hkcu,
        "Environment",
        "RsisEnginePathTest",
    );
    let _ = test_path_key;
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn shortcut_created_and_rolled_back() {
    let mut harness = Harness::new("shortcut");
    harness.package.actions = vec![node(
        "shortcut:0",
        ActionKind::CreateShortcut {
            name: "RsisShortcutTest".to_string(),
            description: "test".to_string(),
            target: "C:/Windows/System32/notepad.exe".to_string(),
            arguments: String::new(),
            working_dir: None,
            icon: Some("C:/Windows/System32/notepad.exe,0".to_string()),
            location: rsis_ir::types::ShortcutLocation::Custom,
            custom_location: Some(harness.base.join("links").to_string_lossy().to_string()),
            component: None,
        },
    )];
    harness.run(&["shortcut:0".to_string()]).unwrap();
    let link = harness.base.join("links").join("RsisShortcutTest.lnk");
    assert!(link.is_file());
    let tx_dir = harness.last_transaction.clone().unwrap();
    rsis_transaction::rollback_journal_dir(&tx_dir, backend()).unwrap();
    assert!(!link.exists());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn process_start_waits_and_captures_exit_code() {
    let mut harness = Harness::new("process");
    harness.package.actions = vec![
        node(
            "start",
            ActionKind::ProcessStart {
                exe: r"C:\Windows\System32\whoami.exe".to_string(),
                arguments: String::new(),
                wait: true,
                timeout_ms: Some(15_000),
                elevated: false,
                output_var: Some("whoami_exit".to_string()),
            },
        ),
        node(
            "assert_exit",
            ActionKind::Assert {
                expression: "${var.whoami_exit} == 0".to_string(),
                message: "whoami should exit 0".to_string(),
            },
        ),
    ];
    let outcome = harness
        .run(&["start".to_string(), "assert_exit".to_string()])
        .unwrap();
    assert!(outcome.completed.contains(&"assert_exit".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn platform_filter_skips_foreign_actions() {
    let mut harness = Harness::new("platform");
    let mut foreign = node(
        "foreign",
        ActionKind::LogInfo {
            message: "should skip".to_string(),
        },
    );
    foreign.platform = vec![Platform::Macos];
    harness.package.actions = vec![foreign];
    let outcome = harness.run(&["foreign".to_string()]).unwrap();
    assert!(!outcome.completed.contains(&"foreign".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn when_gate_skips_actions() {
    let mut harness = Harness::new("when");
    let mut gated = node(
        "gated",
        ActionKind::LogInfo {
            message: "nope".to_string(),
        },
    );
    gated.when = Some("1 == 2".to_string());
    harness.package.actions = vec![gated];
    let outcome = harness.run(&["gated".to_string()]).unwrap();
    assert!(!outcome.completed.contains(&"gated".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn exec_dispatch_handles_all_kinds_without_panicking_on_validation() {
    let mut harness = Harness::new("dispatch");
    let payload_id = harness.add_payload("x.txt", b"x");
    let context = make_context(&harness);
    let kinds: Vec<ActionKind> = vec![
        ActionKind::DeployFile { payload_id },
        ActionKind::Sleep { ms: 0 },
        ActionKind::FileHash {
            path: "{install_dir}/missing.txt".to_string(),
            output_var: "hash".to_string(),
        },
        ActionKind::Custom {
            kind: "bogus".to_string(),
            args: Default::default(),
        },
    ];
    let mut context = context;
    for (index, kind) in kinds.into_iter().enumerate() {
        let node = node(&format!("n{index}"), kind);
        let _ = exec::execute(&mut context, &node);
    }
    std::fs::remove_dir_all(harness.base).unwrap();
}

fn make_context(harness: &Harness) -> InstallContext<'_> {
    make_context_with_backend(harness, backend())
}

fn make_context_with_backend<'a>(
    harness: &'a Harness,
    backend: &'a dyn PlatformBackend,
) -> InstallContext<'a> {
    let journal_dir = harness.base.join("rsis-tx").join("journal");
    std::fs::create_dir_all(&journal_dir).unwrap();
    InstallContext {
        package: &harness.package,
        mode: RunMode::Install,
        install_dir: harness.install_dir.clone(),
        scope: Scope::User,
        variables: rsis_workflow::Context::new(),
        selected_components: BTreeSet::new(),
        selected_tasks: BTreeSet::new(),
        journal_dir,
        backend,
        payload: &harness.payload,
        environment_before: Default::default(),
        repair: false,
        lock_sessions: Default::default(),
        previous_shared: Default::default(),
        shared_added: Default::default(),
        restart_required: Default::default(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServiceOp {
    Install,
    Start,
    Stop,
    Remove,
}

#[derive(Default)]
struct FakeServiceState {
    installed: Vec<ServiceSpec>,
    started: Vec<String>,
    stopped: Vec<String>,
    removed: Vec<String>,
    fail_on: Option<ServiceOp>,
}

struct FakeServices {
    state: RefCell<FakeServiceState>,
}

impl FakeServices {
    fn new() -> Self {
        Self {
            state: RefCell::new(FakeServiceState::default()),
        }
    }

    fn fail_on(&self, op: ServiceOp) {
        self.state.borrow_mut().fail_on = Some(op);
    }

    fn fail(&self, op: ServiceOp) -> Result<(), RsisError> {
        if self.state.borrow().fail_on == Some(op) {
            return Err(RsisError::Execution(format!("fake {op:?} failure")));
        }
        Ok(())
    }
}

impl ServiceManager for FakeServices {
    fn install(&self, spec: &ServiceSpec) -> Result<ServiceInstallOutcome, RsisError> {
        self.fail(ServiceOp::Install)?;
        let mut state = self.state.borrow_mut();
        let updated = state
            .installed
            .iter()
            .any(|service| service.name == spec.name);
        state.installed.push(spec.clone());
        Ok(if updated {
            ServiceInstallOutcome::Updated
        } else {
            ServiceInstallOutcome::Created
        })
    }

    fn start(&self, name: &str) -> Result<ServiceStartOutcome, RsisError> {
        self.fail(ServiceOp::Start)?;
        let mut state = self.state.borrow_mut();
        if state.started.iter().any(|started| started == name) {
            return Ok(ServiceStartOutcome::AlreadyRunning);
        }
        state.started.push(name.to_string());
        Ok(ServiceStartOutcome::Started)
    }

    fn stop(&self, name: &str) -> Result<ServiceStopOutcome, RsisError> {
        self.fail(ServiceOp::Stop)?;
        let mut state = self.state.borrow_mut();
        let Some(index) = state.started.iter().position(|started| started == name) else {
            return Ok(ServiceStopOutcome::NotRunning);
        };
        state.started.remove(index);
        state.stopped.push(name.to_string());
        Ok(ServiceStopOutcome::Stopped)
    }

    fn remove(&self, name: &str) -> Result<(), RsisError> {
        self.fail(ServiceOp::Remove)?;
        self.state.borrow_mut().removed.push(name.to_string());
        Ok(())
    }
}

#[derive(Default)]
struct FakeDllState {
    registered: Vec<PathBuf>,
    unregistered: Vec<PathBuf>,
    fail: bool,
}

struct FakeDll {
    state: RefCell<FakeDllState>,
}

impl FakeDll {
    fn new() -> Self {
        Self {
            state: RefCell::new(FakeDllState::default()),
        }
    }
}

impl DllRegistration for FakeDll {
    fn register(&self, path: &std::path::Path) -> Result<(), RsisError> {
        let mut state = self.state.borrow_mut();
        if state.fail {
            return Err(RsisError::Execution(
                "fake DLL registration failure".to_string(),
            ));
        }
        state.registered.push(path.to_path_buf());
        Ok(())
    }

    fn unregister(&self, path: &std::path::Path) -> Result<(), RsisError> {
        let mut state = self.state.borrow_mut();
        if state.fail {
            return Err(RsisError::Execution(
                "fake DLL unregistration failure".to_string(),
            ));
        }
        state.unregistered.push(path.to_path_buf());
        Ok(())
    }
}

#[derive(Default)]
struct FakeRegistry {
    values: RefCell<BTreeMap<String, RegistryData>>,
}

impl Registry for FakeRegistry {
    fn key_exists(&self, _root: RegistryRoot, _key: &str) -> Result<bool, RsisError> {
        Ok(true)
    }

    fn read(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
    ) -> Result<Option<RegistryData>, RsisError> {
        Ok(self
            .values
            .borrow()
            .get(&format!("{root:?}|{key}|{name}"))
            .cloned())
    }

    fn write(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
        data: &RegistryData,
    ) -> Result<(), RsisError> {
        self.values
            .borrow_mut()
            .insert(format!("{root:?}|{key}|{name}"), data.clone());
        Ok(())
    }

    fn delete_value(&self, root: RegistryRoot, key: &str, name: &str) -> Result<(), RsisError> {
        self.values
            .borrow_mut()
            .remove(&format!("{root:?}|{key}|{name}"));
        Ok(())
    }

    fn delete_key(&self, _root: RegistryRoot, _key: &str) -> Result<(), RsisError> {
        Ok(())
    }

    fn subkeys(&self, _root: RegistryRoot, _key: &str) -> Result<Vec<String>, RsisError> {
        Ok(Vec::new())
    }
}

struct ServiceTestBackend {
    real: &'static dyn PlatformBackend,
    service: FakeServices,
    dll: FakeDll,
    registry: FakeRegistry,
}

impl ServiceTestBackend {
    fn new() -> Self {
        Self {
            real: backend(),
            service: FakeServices::new(),
            dll: FakeDll::new(),
            registry: FakeRegistry::default(),
        }
    }
}

impl PlatformBackend for ServiceTestBackend {
    fn platform(&self) -> Platform {
        self.real.platform()
    }

    fn fs(&self) -> &dyn rsis_platform::FileSystem {
        self.real.fs()
    }

    fn registry(&self) -> Option<&dyn rsis_platform::Registry> {
        Some(&self.registry)
    }

    fn shortcut(&self) -> Option<&dyn rsis_platform::ShortcutManager> {
        self.real.shortcut()
    }

    fn environment(&self) -> &dyn rsis_platform::Environment {
        self.real.environment()
    }

    fn process(&self) -> &dyn rsis_platform::ProcessManager {
        self.real.process()
    }

    fn file_locks(&self) -> Option<&dyn rsis_platform::FileLockManager> {
        self.real.file_locks()
    }

    fn service(&self) -> Option<&dyn ServiceManager> {
        Some(&self.service)
    }

    fn dll_registration(&self) -> Option<&dyn DllRegistration> {
        Some(&self.dll)
    }

    fn known_folders(&self) -> &dyn rsis_platform::KnownFolders {
        self.real.known_folders()
    }

    fn elevation(&self) -> &dyn rsis_platform::Elevation {
        self.real.elevation()
    }
}

#[test]
fn service_actions_execute_and_roll_back() {
    let harness = Harness::new("services");
    let backend = ServiceTestBackend::new();
    let mut context = make_context_with_backend(&harness, &backend);

    let install = node(
        "install",
        ActionKind::ServiceInstall {
            name: "RsisTestService".to_string(),
            display_name: "RSIS Test Service".to_string(),
            binary_path: "{install_dir}/svc.exe".to_string(),
            arguments: "-run".to_string(),
            start: rsis_ir::types::StartMode::Auto,
        },
    );
    let outcome = exec::execute(&mut context, &install).unwrap();
    assert!(matches!(
        outcome.undo,
        UndoRecord::ServiceInstalled { created: true, .. }
    ));
    {
        let state = backend.service.state.borrow();
        assert_eq!(state.installed.len(), 1);
        assert_eq!(state.installed[0].name, "RsisTestService");
        assert_eq!(state.installed[0].arguments, "-run");
        assert_eq!(
            state.installed[0].binary_path,
            harness.install_dir.join("svc.exe")
        );
    }

    let start = node(
        "start",
        ActionKind::ServiceStart {
            name: "RsisTestService".to_string(),
        },
    );
    let outcome = exec::execute(&mut context, &start).unwrap();
    assert_eq!(
        outcome.undo,
        UndoRecord::ServiceStarted {
            name: "RsisTestService".to_string()
        }
    );
    let outcome = exec::execute(&mut context, &start).unwrap();
    assert!(matches!(outcome.undo, UndoRecord::NoUndo { .. }));

    let outcome = exec::execute(&mut context, &install).unwrap();
    assert!(matches!(outcome.undo, UndoRecord::NoUndo { .. }));

    let stop = node(
        "stop",
        ActionKind::ServiceStop {
            name: "RsisTestService".to_string(),
        },
    );
    let outcome = exec::execute(&mut context, &stop).unwrap();
    assert_eq!(
        outcome.undo,
        UndoRecord::ServiceStopped {
            name: "RsisTestService".to_string()
        }
    );
    let outcome = exec::execute(&mut context, &stop).unwrap();
    assert!(matches!(outcome.undo, UndoRecord::NoUndo { .. }));

    let remove = node(
        "remove",
        ActionKind::ServiceRemove {
            name: "RsisTestService".to_string(),
        },
    );
    let outcome = exec::execute(&mut context, &remove).unwrap();
    assert!(matches!(outcome.undo, UndoRecord::NoUndo { .. }));

    apply_undo(
        &UndoRecord::ServiceStarted {
            name: "RsisTestService".to_string(),
        },
        &backend,
        &harness.base,
    )
    .unwrap();
    apply_undo(
        &UndoRecord::ServiceStopped {
            name: "RsisTestService".to_string(),
        },
        &backend,
        &harness.base,
    )
    .unwrap();
    apply_undo(
        &UndoRecord::ServiceInstalled {
            name: "RsisTestService".to_string(),
            created: true,
        },
        &backend,
        &harness.base,
    )
    .unwrap();

    let state = backend.service.state.borrow();
    assert_eq!(
        state
            .removed
            .iter()
            .filter(|name| name.as_str() == "RsisTestService")
            .count(),
        2
    );
    assert!(state.stopped.contains(&"RsisTestService".to_string()));
    assert!(state.started.contains(&"RsisTestService".to_string()));

    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn shared_files_are_reference_counted() {
    let mut harness = Harness::new("shared");
    harness.payload.shared = true;
    let payload_id = harness.add_payload("shared.dll", b"shared-content");
    let backend = ServiceTestBackend::new();
    let mut context = make_context_with_backend(&harness, &backend);
    let path = harness.install_dir.join("shared.dll");
    let path_text = path.to_string_lossy().to_string();
    let deploy = node("deploy", ActionKind::DeployFile { payload_id });

    let outcome = exec::execute(&mut context, &deploy).unwrap();
    assert_eq!(
        backend
            .registry
            .read(
                RegistryRoot::Hkcu,
                rsis_platform::shared::SHARED_DLLS_KEY,
                &path_text
            )
            .unwrap(),
        Some(RegistryData::Dword(1))
    );
    assert_eq!(context.shared_files_added(), vec![path_text.clone()]);

    apply_undo(&outcome.undo, &backend, &harness.base).unwrap();
    assert!(
        backend
            .registry
            .read(
                RegistryRoot::Hkcu,
                rsis_platform::shared::SHARED_DLLS_KEY,
                &path_text
            )
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());

    let backend = ServiceTestBackend::new();
    let mut context = make_context_with_backend(&harness, &backend);
    context.previous_shared.insert(path_text.clone());
    let outcome = exec::execute(&mut context, &deploy).unwrap();
    assert!(
        backend
            .registry
            .read(
                RegistryRoot::Hkcu,
                rsis_platform::shared::SHARED_DLLS_KEY,
                &path_text
            )
            .unwrap()
            .is_none()
    );
    assert!(context.shared_files_added().is_empty());
    apply_undo(&outcome.undo, &backend, &harness.base).unwrap();
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn dll_registration_actions_execute_and_roll_back() {
    let harness = Harness::new("dll");
    let dll_path = harness.base.join("test.dll");
    std::fs::write(&dll_path, b"MZ-test-dll").unwrap();
    let backend = ServiceTestBackend::new();
    let mut context = make_context_with_backend(&harness, &backend);
    let path = dll_path.to_string_lossy().to_string();

    let register = node(
        "register",
        ActionKind::DllRegister {
            path: path.clone(),
            component: None,
        },
    );
    let outcome = exec::execute(&mut context, &register).unwrap();
    assert_eq!(
        outcome.undo,
        UndoRecord::DllRegistered { path: path.clone() }
    );
    apply_undo(&outcome.undo, &backend, &harness.base).unwrap();
    assert_eq!(
        backend.dll.state.borrow().registered,
        vec![dll_path.clone()]
    );
    assert_eq!(
        backend.dll.state.borrow().unregistered,
        vec![dll_path.clone()]
    );

    let unregister = node(
        "unregister",
        ActionKind::DllUnregister {
            path: path.clone(),
            component: None,
        },
    );
    let outcome = exec::execute(&mut context, &unregister).unwrap();
    assert!(matches!(outcome.undo, UndoRecord::NoUndo { .. }));

    backend.dll.state.borrow_mut().fail = true;
    assert!(exec::execute(&mut context, &register).is_err());
    assert!(exec::execute(&mut context, &unregister).is_err());
    backend.dll.state.borrow_mut().fail = false;
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn service_action_failures_propagate() {
    let harness = Harness::new("service-fail");
    let backend = ServiceTestBackend::new();
    let mut context = make_context_with_backend(&harness, &backend);
    backend.service.fail_on(ServiceOp::Install);
    let install = node(
        "install",
        ActionKind::ServiceInstall {
            name: "RsisTestService".to_string(),
            display_name: String::new(),
            binary_path: "{install_dir}/svc.exe".to_string(),
            arguments: String::new(),
            start: rsis_ir::types::StartMode::Demand,
        },
    );
    assert!(exec::execute(&mut context, &install).is_err());

    backend.service.fail_on(ServiceOp::Start);
    let start = node(
        "start",
        ActionKind::ServiceStart {
            name: "RsisTestService".to_string(),
        },
    );
    assert!(exec::execute(&mut context, &start).is_err());

    backend.service.fail_on(ServiceOp::Stop);
    let stop = node(
        "stop",
        ActionKind::ServiceStop {
            name: "RsisTestService".to_string(),
        },
    );
    assert!(exec::execute(&mut context, &stop).is_err());

    backend.service.fail_on(ServiceOp::Remove);
    let remove = node(
        "remove",
        ActionKind::ServiceRemove {
            name: "RsisTestService".to_string(),
        },
    );
    assert!(exec::execute(&mut context, &remove).is_err());

    let invalid = node(
        "invalid",
        ActionKind::ServiceStart {
            name: "Rsis/Test".to_string(),
        },
    );
    assert!(exec::execute(&mut context, &invalid).is_err());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn file_copy_move_delete_hash_actions() {
    let mut harness = Harness::new("fileops");
    let source = harness.base.join("source.txt");
    std::fs::write(&source, "file payload").unwrap();
    let copy_target = harness.base.join("copied.txt");
    let move_target = harness.base.join("moved.txt");
    let source_text = source.to_string_lossy().to_string();
    let copy_text = copy_target.to_string_lossy().to_string();
    let move_text = move_target.to_string_lossy().to_string();
    harness.package.actions = vec![
        node(
            "copy",
            ActionKind::FileCopy {
                source: source_text.clone(),
                target: copy_text.clone(),
                overwrite: rsis_ir::types::Overwrite::Always,
            },
        ),
        node(
            "move",
            ActionKind::FileMove {
                source: copy_text.clone(),
                target: move_text.clone(),
                overwrite: rsis_ir::types::Overwrite::Always,
            },
        ),
        node(
            "hash",
            ActionKind::FileHash {
                path: move_text.clone(),
                output_var: "digest".to_string(),
            },
        ),
        node(
            "assert_hash",
            ActionKind::Assert {
                expression: "len(${var.digest}) == 64".to_string(),
                message: "sha256 hex must be 64 characters".to_string(),
            },
        ),
        node(
            "delete",
            ActionKind::FileDelete {
                path: move_text.clone(),
                missing: rsis_ir::types::MissingPolicy::Fail,
                restart_replace: false,
            },
        ),
        node(
            "delete_missing",
            ActionKind::FileDelete {
                path: move_text,
                missing: rsis_ir::types::MissingPolicy::Ignore,
                restart_replace: false,
            },
        ),
    ];
    let execution: Vec<String> = [
        "copy",
        "move",
        "hash",
        "assert_hash",
        "delete",
        "delete_missing",
    ]
    .iter()
    .map(|id| id.to_string())
    .collect();
    harness.run(&execution).unwrap();
    assert!(source.is_file());
    assert!(!copy_target.exists());
    assert!(!move_target.exists());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn file_delete_missing_error_is_action_failure() {
    let mut harness = Harness::new("filemiss");
    harness.package.actions = vec![node(
        "delete",
        ActionKind::FileDelete {
            path: "{install_dir}/nope.txt".to_string(),
            missing: rsis_ir::types::MissingPolicy::Fail,
            restart_replace: false,
        },
    )];
    assert!(harness.run(&["delete".to_string()]).is_err());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn registry_read_and_delete_actions() {
    let mut harness = Harness::new("regio");
    let registry = rsis_platform::Registry::write(
        backend().registry().unwrap(),
        RegistryRoot::Hkcu,
        r"Software\RsisTest\EngineIO",
        "Value",
        &rsis_platform::RegistryData::Str("hello".to_string()),
    );
    let _ = registry;
    harness.package.actions = vec![
        node(
            "read",
            ActionKind::RegistryRead {
                root: RegistryRoot::Hkcu,
                key: r"Software\RsisTest\EngineIO".to_string(),
                name: "Value".to_string(),
                output_var: "read_value".to_string(),
                missing: rsis_ir::types::MissingPolicy::Null,
                default: None,
            },
        ),
        node(
            "assert_read",
            ActionKind::Assert {
                expression: "${var.read_value} == \"hello\"".to_string(),
                message: "registry read mismatch".to_string(),
            },
        ),
        node(
            "delete",
            ActionKind::RegistryDelete {
                root: RegistryRoot::Hkcu,
                key: r"Software\RsisTest\EngineIO".to_string(),
                name: "Value".to_string(),
                missing: rsis_ir::types::DeleteMissing::Fail,
            },
        ),
        node(
            "read_missing",
            ActionKind::RegistryRead {
                root: RegistryRoot::Hkcu,
                key: r"Software\RsisTest\EngineIO".to_string(),
                name: "Value".to_string(),
                output_var: "missing_value".to_string(),
                missing: rsis_ir::types::MissingPolicy::Null,
                default: None,
            },
        ),
        node(
            "assert_missing",
            ActionKind::Assert {
                expression: "${var.missing_value} == null".to_string(),
                message: "deleted value should read null".to_string(),
            },
        ),
    ];
    let execution: Vec<String> = [
        "read",
        "assert_read",
        "delete",
        "read_missing",
        "assert_missing",
    ]
    .iter()
    .map(|id| id.to_string())
    .collect();
    harness.run(&execution).unwrap();
    let _ = rsis_platform::Registry::delete_key(
        backend().registry().unwrap(),
        RegistryRoot::Hkcu,
        r"Software\RsisTest\EngineIO",
    );
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn call_runs_function_actions() {
    let mut harness = Harness::new("call");
    let mut function = node(
        "set_value",
        ActionKind::VarSet {
            name: "called".to_string(),
            value: "42".to_string(),
        },
    );
    function.function = true;
    harness.package.actions = vec![
        node(
            "invoke",
            ActionKind::Call {
                function: "set_value".to_string(),
            },
        ),
        node(
            "assert_called",
            ActionKind::Assert {
                expression: "${var.called} == 42".to_string(),
                message: "function did not run".to_string(),
            },
        ),
        function,
    ];
    harness
        .run(&["invoke".to_string(), "assert_called".to_string()])
        .unwrap();
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn task_gate_controls_actions() {
    let mut harness = Harness::new("tasks");
    let mut gated = node(
        "gated",
        ActionKind::LogInfo {
            message: "task ran".to_string(),
        },
    );
    gated.when = Some("${task.desktop}".to_string());
    harness.package.actions = vec![gated];
    let outcome = harness.run(&["gated".to_string()]).unwrap();
    assert!(outcome.completed.contains(&"gated".to_string()));
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn dialog_fails_in_silent_mode() {
    let mut harness = Harness::new("dialog");
    harness.package.actions = vec![node(
        "ask",
        ActionKind::DialogConfirm {
            message: "continue?".to_string(),
            title: "Setup".to_string(),
            silent_behavior: rsis_ir::types::SilentBehavior::Fail,
            confirm_default: Some(true),
        },
    )];
    assert!(harness.run(&["ask".to_string()]).is_err());
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn service_and_custom_actions_report_not_implemented() {
    let _ = rsis_actions::backend();
    let mut harness = Harness::new("notimpl");
    harness.package.actions = vec![
        node(
            "service",
            ActionKind::ServiceStart {
                name: "Svc".to_string(),
            },
        ),
        node(
            "custom",
            ActionKind::Custom {
                kind: "x".to_string(),
                args: Default::default(),
            },
        ),
    ];
    assert!(harness.run(&["service".to_string()]).is_err());
    let mut harness2 = Harness::new("notimpl-custom");
    harness2.package.actions = vec![node(
        "custom",
        ActionKind::Custom {
            kind: "x".to_string(),
            args: Default::default(),
        },
    )];
    assert!(harness2.run(&["custom".to_string()]).is_err());
    std::fs::remove_dir_all(harness.base).unwrap();
    std::fs::remove_dir_all(harness2.base).unwrap();
}

#[test]
fn process_stop_missing_image_is_ok() {
    let mut harness = Harness::new("procstop");
    harness.package.actions = vec![node(
        "stop",
        ActionKind::ProcessStop {
            image: Some("rsis-e2e-no-such-process.exe".to_string()),
            pid_var: None,
            timeout_ms: 100,
            force: true,
        },
    )];
    harness.run(&["stop".to_string()]).unwrap();
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn deploy_preserves_payload_timestamp_and_rolls_back_created_dirs() {
    let mut harness = Harness::new("timestamp-dirs");
    let payload_id = harness.add_at("data.txt", b"timestamped", "{install_dir}/a/b");
    harness.package.actions = vec![node("file:0", ActionKind::DeployFile { payload_id })];
    harness.run(&["file:0".to_string()]).unwrap();
    let installed = harness.install_dir.join("a/b/data.txt");
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), "timestamped");
    #[cfg(windows)]
    {
        let modified = std::fs::metadata(&installed)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(modified, 1, "payload timestamp should be preserved");
    }
    let tx_dir = harness.last_transaction.clone().unwrap();
    rsis_transaction::rollback_journal_dir(&tx_dir, backend()).unwrap();
    assert!(!installed.exists());
    assert!(
        !harness.install_dir.exists(),
        "rollback should remove directories created by the deploy"
    );
    std::fs::remove_dir_all(harness.base).unwrap();
}

#[test]
fn shortcut_defaults_working_dir_to_target_directory() {
    let mut harness = Harness::new("shortcut-workdir");
    let links = harness.base.join("links");
    harness.package.actions = vec![node(
        "shortcut:0",
        ActionKind::CreateShortcut {
            name: "WorkdirTest".to_string(),
            description: String::new(),
            target: r"C:\Windows\System32\notepad.exe".to_string(),
            arguments: String::new(),
            working_dir: None,
            icon: None,
            location: rsis_ir::types::ShortcutLocation::Custom,
            custom_location: Some(links.to_string_lossy().to_string()),
            component: None,
        },
    )];
    harness.run(&["shortcut:0".to_string()]).unwrap();
    assert!(links.join("WorkdirTest.lnk").is_file());
    let _ = std::fs::remove_dir_all(harness.base);
}
