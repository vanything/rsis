mod cli;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};

use rsis_actions::context::{InstallContext, PayloadInfo, PayloadSource, RunMode};
use rsis_actions::engine::{Engine, EngineError, EngineEvent};
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{EnvironmentSnapshot, ExecutionLevel, InstallMode, PageType, Scope};
use rsis_ir::{Platform, RsisError};
use rsis_package::{PackageReader, SpecialEntries};
use rsis_platform::ui::{WizardCommand, WizardEvent, WizardSurface};
use rsis_platform::{ConfirmChoice, PlatformBackend, ProcessLaunch, RegistryData};
use rsis_transaction::{InstallState, RecordStatus, Transaction, UndoRecord};
use rsis_ui::wizard::{WizardController, WizardStep};
use rsis_ui::{ConsoleUi, InstallerEvent, Ui, UiMode};
use rsis_workflow::{Context as VariableContext, Value};
use std::collections::BTreeMap;

use cli::Args;

const RESTART_REQUIRED_INSTALL: &str =
    "restart required: some files were in use and will be replaced after the next restart";

fn main() -> ExitCode {
    let backend = rsis_actions::backend();
    let switches = cli::switches(backend);
    let program = std::env::args_os().next().unwrap_or_default();
    let loaded = load_package();
    let args = match cli::parse(
        program,
        switches.iter().cloned(),
        loaded.as_ref().ok().map(|reader| reader.manifest()),
    ) {
        Ok(args) => args,
        Err(error) => {
            // Help and version go to stdout with exit code 0, usage errors to stderr with 2.
            let code = if error.use_stderr() {
                cli::exit_code::USAGE
            } else {
                cli::exit_code::SUCCESS
            };
            let _ = error.print();
            return ExitCode::from(code);
        }
    };
    // Silent and passive runs never open a dialog; otherwise people who started
    // setup from Explorer, or asked for the wizard, get to see what went wrong.
    let interactive = !args.silent && !args.passive && (args.gui || backend.owns_console());
    let reader = match loaded {
        Ok(reader) => reader,
        Err(error) => {
            cli::report_error(backend, "RSIS setup", &error.message(), interactive);
            return ExitCode::from(cli::exit_code::FAILURE);
        }
    };
    let title = reader.manifest().package.metadata.name.clone();
    match run(reader, args, &switches) {
        Ok(code) => code,
        Err(error) => {
            cli::report_error(backend, &title, &error.message(), interactive);
            ExitCode::from(cli::exit_code::FAILURE)
        }
    }
}

/// Opens the package this executable carries. Help and version output must
/// work even for a damaged package, so callers decide when this is fatal.
fn load_package() -> Result<PackageReader, RsisError> {
    let exe = std::env::current_exe().map_err(|error| {
        RsisError::Execution(format!("cannot locate the setup executable: {error}"))
    })?;
    PackageReader::open(&exe).map_err(|error| match &error {
        RsisError::Package(message) if message.starts_with("missing RSIS package footer") => {
            RsisError::Package(format!(
                "this executable is not an RSIS setup package ({message})"
            ))
        }
        _ => error,
    })
}

fn run(
    mut reader: PackageReader,
    mut args: Args,
    switches: &[OsString],
) -> Result<ExitCode, RsisError> {
    let backend = rsis_actions::backend();
    let package = reader.manifest().package.clone();
    let special = reader.manifest().special.clone();

    let mut language = rsis_language::LanguageRegistry::new(rsis_language::builtin_english());
    let resource_names: Vec<String> = reader
        .manifest()
        .resources
        .iter()
        .map(|resource| resource.name.clone())
        .collect();
    for name in resource_names {
        if let Some(id) = name
            .strip_prefix("language/")
            .and_then(|rest| rest.strip_suffix(".toml"))
            && let Ok(bytes) = reader.read_resource(&name)
            && let Ok(text) = String::from_utf8(bytes)
            && let Ok(table) = rsis_language::LanguageTable::parse(id, &text)
        {
            language.add(table);
        }
    }
    if let Some(language_id) = &args.lang {
        language.select(language_id);
    }

    if let Some(destination) = args.extract {
        if !package.runtime.allow_extract {
            return Err(RsisError::Execution(
                "extraction is disabled for this package ([runtime] allow-extract = false)"
                    .to_string(),
            ));
        }
        let written = reader.extract_to(&destination)?;
        cli::stdout_line(&format!(
            "extracted {} file(s) to {}",
            written.len(),
            destination.display()
        ));
        return Ok(ExitCode::from(cli::exit_code::SUCCESS));
    }

    // Nothing below may touch the system unelevated, so this comes first.
    if let Some(code) = ensure_elevation(backend, &package, switches, args.passive)? {
        return Ok(code);
    }

    let profile = match &args.profile {
        Some(id) => Some(
            package
                .profile(id)
                .cloned()
                .ok_or_else(|| unknown_id("profile", id, profile_ids(&package)))?,
        ),
        None => None,
    };
    let scope = profile
        .as_ref()
        .and_then(|profile| profile.scope)
        .unwrap_or(package.install.scope);
    let base = state_base(backend, &package, scope)?;

    match rsis_transaction::check_recovery(&base)? {
        rsis_transaction::RecoveryOutcome::Clean => {}
        rsis_transaction::RecoveryOutcome::NeedsCleanup => {
            let active = rsis_transaction::journal_base(&base).join("active.json");
            let _ = std::fs::remove_file(active);
        }
        rsis_transaction::RecoveryOutcome::NeedsRollback { journal, .. } => {
            if let Some(registry) = backend.registry() {
                registry.set_view(package.install.registry_view);
            }
            let journal_dir = journal
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| RsisError::Rollback("invalid journal location".to_string()))?;
            rsis_transaction::rollback_journal_dir(&journal_dir, backend)?;
            let active = rsis_transaction::journal_base(&base).join("active.json");
            let _ = std::fs::remove_file(active);
            cli::stderr_line(
                "an earlier installation was interrupted; its changes were rolled back and \
                 nothing was installed. Run setup again to install",
            );
            return Ok(ExitCode::from(cli::exit_code::RECOVERED));
        }
    }

    if args.uninstall {
        return run_embedded_uninstaller(backend, &package, &base, &args);
    }

    let mode = cli::resolve_mode(&package, profile.as_ref(), &args)?;
    let mut console_ui = if mode == InstallMode::Gui {
        None
    } else {
        Some(ConsoleUi::new(match mode {
            InstallMode::Silent => UiMode::Silent,
            InstallMode::Passive => UiMode::Passive,
            InstallMode::Gui => UiMode::Silent,
        }))
    };

    if mode == InstallMode::Gui {
        backend.hide_console();
    }

    let mut repair = args.repair;
    let mut state = InstallState::read(&base)?;
    let existing_state = state.clone();
    if let Some(existing) = &existing_state {
        let old = rsis_ir::Version::parse(&existing.version)?;
        if old == package.metadata.version {
            if !repair {
                match package.upgrade.same_version {
                    rsis_ir::types::SameVersionPolicy::Skip => {
                        if let Some(ui) = &mut console_ui {
                            ui.emit(InstallerEvent::Finished {
                                success: true,
                                message: format!(
                                    "{} {} is already installed",
                                    package.metadata.name, existing.version
                                ),
                            });
                        }
                        return Ok(ExitCode::from(cli::exit_code::SUCCESS));
                    }
                    rsis_ir::types::SameVersionPolicy::Fail => {
                        return Err(RsisError::Execution(format!(
                            "version {} is already installed ([upgrade] same-version = \"fail\")",
                            existing.version
                        )));
                    }
                    rsis_ir::types::SameVersionPolicy::Repair => repair = true,
                    rsis_ir::types::SameVersionPolicy::Reinstall => {}
                    rsis_ir::types::SameVersionPolicy::Prompt => {
                        if mode == InstallMode::Gui
                            && let Some(dialog) = backend.confirm_dialog()
                        {
                            let title = format!("{} is already installed", package.metadata.name);
                            let message = format!(
                                "{} {} is already installed.\n\nYes: repair the existing installation\nNo: uninstall it and install again\nCancel: exit setup",
                                package.metadata.name, existing.version
                            );
                            match dialog.choose(&title, &message)? {
                                ConfirmChoice::Yes => repair = true,
                                ConfirmChoice::No => {
                                    uninstall_existing(backend, &existing.install_dir)?;
                                    state = None;
                                    repair = false;
                                }
                                ConfirmChoice::Cancel => {
                                    return Ok(ExitCode::from(cli::exit_code::FAILURE));
                                }
                            }
                        } else {
                            repair = true;
                        }
                    }
                }
            }
        } else if package.metadata.version < old && !package.upgrade.allow_downgrade {
            return Err(RsisError::Execution(format!(
                "installed version {} is newer than {} (downgrade not allowed)",
                existing.version, package.metadata.version
            )));
        }
    }

    let (components, tasks) = resolve_selection(&package, profile.as_ref(), &args)?;

    let payload = ReaderPayload {
        reader: RefCell::new(reader),
    };

    let mut wizard_session: Option<(Box<dyn WizardSurface>, WizardController)> = None;
    let mut progress_shown: Option<std::time::Instant> = None;
    if mode == InstallMode::Gui {
        let (default_components, default_tasks) =
            resolve_selection(&package, profile.as_ref(), &args)?;
        let default_dir =
            resolve_install_dir(backend, &package, profile.as_ref(), &args, &payload)?;
        let subtitle = format!("Version {}", package.metadata.version);
        let mut surface = backend
            .create_wizard(&package.metadata.name, &subtitle)
            .ok_or_else(|| {
                RsisError::UnsupportedPlatform(
                    "the GUI wizard is not available on this platform".to_string(),
                )
            })?;
        let mut licenses = BTreeMap::new();
        for page in package
            .pages
            .iter()
            .filter(|page| page.page_type == PageType::License)
        {
            if let Ok(bytes) = payload.read_resource(&format!("license/{}", page.id))
                && let Ok(text) = String::from_utf8(bytes)
            {
                licenses.insert(page.id.clone(), text);
            }
        }
        let mut controller = WizardController::new(
            &package,
            &default_dir.to_string_lossy(),
            &default_components,
            &default_tasks,
            licenses,
        );
        controller.set_install_bytes(payload.total_uncompressed());
        controller.show_current(&mut *surface);
        loop {
            match surface.poll() {
                None => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Some(event) => match controller.handle(event) {
                    WizardStep::None => controller.show_current(&mut *surface),
                    WizardStep::Install(options) => {
                        controller.set_install_bytes(payload.total_uncompressed());
                        controller.show_current(&mut *surface);
                        progress_shown = Some(std::time::Instant::now());
                        args.dir = Some(PathBuf::from(&options.install_dir));
                        args.components = Some(options.components.into_iter().collect());
                        args.tasks = Some(options.tasks.into_iter().collect());
                        break;
                    }
                    WizardStep::Cancel | WizardStep::Close => {
                        surface.close();
                        return Ok(ExitCode::from(cli::exit_code::FAILURE));
                    }
                },
            }
        }
        wizard_session = Some((surface, controller));
    }

    let mut variables = VariableContext::new();
    let install_dir = resolve_install_dir(backend, &package, profile.as_ref(), &args, &payload)?;
    populate_variables(
        &mut variables,
        &package,
        scope,
        mode,
        &install_dir,
        &components,
        &tasks,
        state.as_ref(),
    );

    for name in &package.install.close_processes {
        let _ = backend.process().stop_by_image_name(name, 5000, false);
    }

    let transaction = Transaction::begin(&base, "install")?;
    let journal_dir = transaction
        .journal_path()
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| RsisError::Execution("invalid journal path".to_string()))?;

    let mut runtime_ui = match (wizard_session, console_ui.take()) {
        (Some((surface, controller)), _) => RuntimeUi::Wizard {
            surface,
            controller,
        },
        (None, Some(console)) => RuntimeUi::Console(console),
        (None, None) => {
            return Err(RsisError::Execution(
                "no frontend is available for this installation".to_string(),
            ));
        }
    };

    let finish_name = package.metadata.name.clone();
    let finish_dir = install_dir.clone();
    let worker_base = base.clone();
    let previous_environment = state
        .as_ref()
        .map(|state| state.environment.clone())
        .unwrap_or_default();
    let previous_shared = state
        .as_ref()
        .map(|state| state.shared_files.clone())
        .unwrap_or_default();
    let cancel_requested = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel_requested.clone();
    let (sender, receiver) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        run_install_worker(
            package,
            payload,
            special,
            transaction,
            journal_dir,
            variables,
            install_dir,
            scope,
            components,
            tasks,
            worker_base,
            previous_environment,
            previous_shared,
            repair,
            worker_cancel,
            sender,
        );
    });

    let mut done: Option<InstallDone> = None;
    let mut ui_log: Vec<String> = Vec::new();
    loop {
        if let RuntimeUi::Wizard {
            surface,
            controller,
        } = &mut runtime_ui
            && let Some(event) = surface.poll()
            && matches!(
                event,
                WizardEvent::Command(WizardCommand::Cancel)
                    | WizardEvent::Command(WizardCommand::Close)
            )
            && !cancel_requested.swap(true, Ordering::SeqCst)
        {
            controller.show_status(&mut **surface, "Cancelling installation...");
        }
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok(InstallMsg::Event(event)) => runtime_ui.engine_event(event, &mut ui_log),
                Ok(InstallMsg::Done(result)) => {
                    done = Some(result);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if done.is_some() {
            break;
        }
        if disconnected {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = worker.join();
    let done = done.ok_or_else(|| {
        RsisError::Execution("the installation worker terminated unexpectedly".to_string())
    })?;

    let finish_message = if done.success {
        format!("{}: {}", language.t("install.done"), finish_dir.display())
    } else {
        done.error
            .clone()
            .unwrap_or_else(|| "installation failed".to_string())
    };
    if done.restart_required {
        ui_log.push(RESTART_REQUIRED_INSTALL.to_string());
    }
    ui_log.push(finish_message.clone());
    write_logs(&base, &args.log, &ui_log, done.success);

    if let RuntimeUi::Wizard {
        surface,
        controller,
    } = &mut runtime_ui
    {
        if let Some(started) = progress_shown {
            let minimum = std::time::Duration::from_millis(700);
            if started.elapsed() < minimum {
                controller.show_status(
                    &mut **surface,
                    if done.cancelled {
                        "Cancelling installation..."
                    } else if done.success {
                        "Finalizing installation..."
                    } else {
                        "Cleaning up..."
                    },
                );
                while started.elapsed() < minimum {
                    let _ = surface.poll();
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
        let message = if done.cancelled {
            "Installation was cancelled. Changes were rolled back.".to_string()
        } else if done.success {
            let restart = if done.restart_required {
                "\n\nA restart is required to complete the installation."
            } else {
                ""
            };
            format!(
                "Setup has finished installing {} on your computer.{restart}\n\nClick Close to exit.",
                finish_name
            )
        } else {
            done.error
                .clone()
                .unwrap_or_else(|| "installation failed".to_string())
        };
        if done.cancelled {
            controller.show_cancelled(&mut **surface, &message);
        } else {
            controller.show_finish(&mut **surface, done.success, &message);
        }
        wait_wizard_close(&mut **surface);
        surface.close();
    } else if let Some(message) = &done.error {
        runtime_ui.emit(InstallerEvent::Error(message.clone()));
    } else {
        if done.restart_required {
            cli::stdout_line(RESTART_REQUIRED_INSTALL);
        }
        runtime_ui.emit(InstallerEvent::Finished {
            success: true,
            message: finish_message.clone(),
        });
    }

    if let Some(error) = done.error {
        Err(RsisError::Execution(error))
    } else {
        Ok(ExitCode::from(cli::exit_code::SUCCESS))
    }
}

fn wait_wizard_close(surface: &mut dyn WizardSurface) {
    loop {
        match surface.poll() {
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
            Some(WizardEvent::Command(WizardCommand::Close))
            | Some(WizardEvent::Command(WizardCommand::Cancel)) => break,
            Some(_) => {}
        }
    }
}

/// Re-runs setup elevated when the package requires administrator rights.
/// Returns the exit code to propagate when the elevated run did the work.
fn ensure_elevation(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    switches: &[OsString],
    visible: bool,
) -> Result<Option<ExitCode>, RsisError> {
    if package.runtime.execution_level == ExecutionLevel::RequireAdministrator
        && !backend.elevation().is_elevated()
    {
        backend.hide_console();
        let code = backend.elevation().self_elevate(switches, visible)?;
        return Ok(Some(ExitCode::from(code.clamp(0, 255) as u8)));
    }
    Ok(None)
}

fn run_embedded_uninstaller(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    base: &Path,
    args: &Args,
) -> Result<ExitCode, RsisError> {
    if !package.uninstall.enabled {
        return Err(RsisError::Execution(
            "this package was built with [uninstall] enabled = false and cannot be uninstalled"
                .to_string(),
        ));
    }
    let state = InstallState::read(base)?
        .ok_or_else(|| RsisError::Execution("this package is not installed".to_string()))?;
    let install_dir = PathBuf::from(&state.install_dir);
    let uninstaller = install_dir.join(".rsis").join(uninstaller_binary_name());
    if !uninstaller.is_file() {
        return Err(RsisError::Execution(format!(
            "the uninstaller is missing at {}",
            uninstaller.display()
        )));
    }
    // Without a mode switch the uninstaller asks for confirmation itself.
    let mode = if args.passive {
        "--passive"
    } else if args.silent {
        "--silent"
    } else {
        ""
    };
    let launch = ProcessLaunch {
        exe: uninstaller,
        arguments: mode.to_string(),
        working_dir: Some(std::env::temp_dir()),
        wait: true,
        timeout_ms: None,
    };
    let code = backend.process().start_attached(&launch)?;
    Ok(ExitCode::from(code.clamp(0, 255) as u8))
}

/// The error for an id that the package does not know, naming the known ones.
fn unknown_id(what: &str, id: &str, mut known: Vec<String>) -> RsisError {
    known.sort();
    if known.is_empty() {
        RsisError::Execution(format!("this package defines no {what}"))
    } else {
        RsisError::Execution(format!(
            "unknown {what} '{id}' (available: {})",
            known.join(", ")
        ))
    }
}

fn profile_ids(package: &InstallPackage) -> Vec<String> {
    package
        .profiles
        .iter()
        .map(|profile| profile.id.clone())
        .collect()
}

fn uninstall_existing(backend: &dyn PlatformBackend, install_dir: &str) -> Result<(), RsisError> {
    let install_dir = PathBuf::from(install_dir);
    let uninstaller = install_dir.join(".rsis").join(uninstaller_binary_name());
    if !uninstaller.is_file() {
        return Err(RsisError::Execution(format!(
            "the uninstaller is missing at {}",
            uninstaller.display()
        )));
    }
    let launch = rsis_platform::ProcessLaunch {
        exe: uninstaller,
        arguments: "--silent".to_string(),
        working_dir: Some(std::env::temp_dir()),
        wait: true,
        timeout_ms: Some(120_000),
    };
    let code = backend.process().start(&launch)?;
    if code != 0 {
        return Err(RsisError::Execution(format!(
            "existing installation uninstaller exited with code {code}"
        )));
    }
    let rsis_dir = install_dir.join(".rsis");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while rsis_dir.exists() {
        if std::time::Instant::now() >= deadline {
            return Err(RsisError::Execution(
                "timed out waiting for the existing installation to uninstall".to_string(),
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

fn uninstaller_binary_name() -> &'static str {
    if cfg!(windows) {
        "uninstall.exe"
    } else {
        "uninstall"
    }
}

pub struct ReaderPayload {
    reader: RefCell<PackageReader>,
}

impl ReaderPayload {
    fn read_raw(&self, payload_id: u32) -> Result<Vec<u8>, RsisError> {
        self.reader.borrow_mut().read_payload(payload_id)
    }

    fn read_resource(&self, name: &str) -> Result<Vec<u8>, RsisError> {
        self.reader.borrow_mut().read_resource(name)
    }

    fn manifest_bytes(&self) -> Result<Vec<u8>, RsisError> {
        let manifest = self.reader.borrow().manifest().clone();
        let mut bytes = Vec::new();
        ciborium::ser::into_writer(&manifest, &mut bytes).map_err(|error| {
            RsisError::Package(format!("manifest serialization failed: {error}"))
        })?;
        Ok(bytes)
    }

    fn total_uncompressed(&self) -> u64 {
        self.reader.borrow().summary().uncompressed_bytes
    }
}

impl PayloadSource for ReaderPayload {
    fn info(&self, payload_id: u32) -> Result<PayloadInfo, RsisError> {
        let entry = self.reader.borrow().file_entry(payload_id)?.clone();
        Ok(PayloadInfo {
            name: entry.name,
            target: entry.target,
            component: entry.component,
            overwrite: entry.overwrite,
            restart_replace: entry.restart_replace,
            shared: entry.shared,
            never_uninstall: entry.never_uninstall,
            sha256: entry.sha256,
            uncompressed_size: entry.uncompressed_size,
            timestamp: entry.timestamp,
        })
    }

    fn read(&self, payload_id: u32) -> Result<Vec<u8>, RsisError> {
        self.read_raw(payload_id)
    }
}

fn state_base(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    scope: Scope,
) -> Result<PathBuf, RsisError> {
    let folder = match scope {
        Scope::User => rsis_platform::KnownFolder::LocalAppData,
        Scope::Machine => rsis_platform::KnownFolder::CommonAppData,
    };
    let root = backend.known_folders().path(folder)?;
    Ok(root.join(&package.metadata.id).join("rsis"))
}

fn resolve_install_dir(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    profile: Option<&rsis_ir::types::Profile>,
    args: &Args,
    payload: &ReaderPayload,
) -> Result<PathBuf, RsisError> {
    if let Some(dir) = &args.dir {
        if !package.install.allow_directory_override {
            return Err(RsisError::Execution(
                "--dir is not allowed for this package ([install] allow-directory-override = false)"
                    .to_string(),
            ));
        }
        return Ok(normalize_install_dir(dir.clone()));
    }
    if let Some(profile) = profile
        && let Some(dir) = &profile.directory
    {
        return interpolate_literal(backend, package, dir).map(normalize_install_dir);
    }
    if let Some(dir) = package.install.paths.get(Platform::current().as_str()) {
        return interpolate_literal(backend, package, dir).map(normalize_install_dir);
    }
    if let Some(dir) = &package.install.default_directory {
        return interpolate_literal(backend, package, dir).map(normalize_install_dir);
    }
    let default_folder = match package.install.scope {
        Scope::User => rsis_platform::KnownFolder::LocalAppData,
        Scope::Machine => rsis_platform::KnownFolder::ProgramFiles,
    };
    let mut base = backend.known_folders().path(default_folder)?;
    if package.install.scope == Scope::User {
        base.push("Programs");
    }
    let _ = payload;
    Ok(normalize_install_dir(base.join(&package.metadata.name)))
}

fn normalize_install_dir(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        path
    }
}

fn interpolate_literal(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    text: &str,
) -> Result<PathBuf, RsisError> {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(RsisError::Execution(format!("bad template '{text}'")));
        };
        let placeholder = &after[..end];
        let replacement = match placeholder {
            "package_name" => package.metadata.name.clone(),
            "package_id" => package.metadata.id.clone(),
            "version" => package.metadata.version.to_string(),
            "temp" => std::env::temp_dir().to_string_lossy().to_string(),
            other => {
                let folder =
                    rsis_platform::KnownFolder::from_template_name(other).ok_or_else(|| {
                        RsisError::Execution(format!("unknown template variable '{{{other}}}'"))
                    })?;
                backend
                    .known_folders()
                    .path(folder)?
                    .to_string_lossy()
                    .to_string()
            }
        };
        result.push_str(&rest[..start]);
        result.push_str(&replacement);
        rest = &rest[start + 1 + end + 1..];
    }
    result.push_str(rest);
    Ok(PathBuf::from(result))
}

fn resolve_selection(
    package: &InstallPackage,
    profile: Option<&rsis_ir::types::Profile>,
    args: &Args,
) -> Result<(BTreeSet<String>, BTreeSet<String>), RsisError> {
    let mut components: BTreeSet<String> = match (&args.components, profile) {
        (Some(list), _) => list.iter().cloned().collect(),
        (None, Some(profile)) => profile.components.iter().cloned().collect(),
        (None, None) => package
            .components
            .iter()
            .filter(|component| component.required || component.default_selected)
            .map(|component| component.id.clone())
            .collect(),
    };
    let tasks: BTreeSet<String> = match (&args.tasks, profile) {
        (Some(list), _) => list.iter().cloned().collect(),
        (None, Some(profile)) => profile.tasks.iter().cloned().collect(),
        (None, None) => package
            .tasks
            .iter()
            .filter(|task| task.default_selected)
            .map(|task| task.id.clone())
            .collect(),
    };
    for id in &components {
        if package.component(id).is_none() {
            let known = package
                .components
                .iter()
                .map(|component| component.id.clone())
                .collect();
            return Err(unknown_id("component", id, known));
        }
    }
    for id in &tasks {
        if package.task(id).is_none() {
            let known = package.tasks.iter().map(|task| task.id.clone()).collect();
            return Err(unknown_id("task", id, known));
        }
    }
    for component in &package.components {
        if component.required {
            components.insert(component.id.clone());
        }
    }
    let mut queue: Vec<String> = components.iter().cloned().collect();
    while let Some(id) = queue.pop() {
        if let Some(component) = package.component(&id) {
            for dependency in &component.dependencies {
                if components.insert(dependency.clone()) {
                    queue.push(dependency.clone());
                }
            }
        }
    }
    for id in components.clone() {
        if let Some(component) = package.component(&id) {
            for conflict in &component.conflicts {
                if components.contains(conflict) {
                    return Err(RsisError::Execution(format!(
                        "components '{id}' and '{conflict}' conflict"
                    )));
                }
            }
        }
    }
    Ok((components, tasks))
}

#[allow(clippy::too_many_arguments)]
fn populate_variables(
    variables: &mut VariableContext,
    package: &InstallPackage,
    scope: Scope,
    mode: InstallMode,
    install_dir: &Path,
    components: &BTreeSet<String>,
    tasks: &BTreeSet<String>,
    state: Option<&InstallState>,
) {
    variables.set(
        "install_dir",
        Value::Str(install_dir.to_string_lossy().to_string()),
    );
    variables.set(
        "install_scope",
        Value::Str(
            match scope {
                Scope::User => "user",
                Scope::Machine => "machine",
            }
            .to_string(),
        ),
    );
    variables.set(
        "mode",
        Value::Str(
            match mode {
                InstallMode::Silent => "silent",
                InstallMode::Passive => "passive",
                InstallMode::Gui => "gui",
            }
            .to_string(),
        ),
    );
    variables.set("package_name", Value::Str(package.metadata.name.clone()));
    variables.set("package_id", Value::Str(package.metadata.id.clone()));
    variables.set("version", Value::Str(package.metadata.version.to_string()));
    variables.set(
        "old_version",
        match state {
            Some(state) => Value::Str(state.version.clone()),
            None => Value::Null,
        },
    );
    variables.set(
        "selected_components",
        Value::List(components.iter().map(|id| Value::Str(id.clone())).collect()),
    );
    variables.set(
        "selected_tasks",
        Value::List(tasks.iter().map(|id| Value::Str(id.clone())).collect()),
    );
    for component in &package.components {
        variables.set(
            format!("component.{}", component.id),
            Value::Bool(components.contains(&component.id)),
        );
    }
    for task in &package.tasks {
        variables.set(
            format!("task.{}", task.id),
            Value::Bool(tasks.contains(&task.id)),
        );
    }
}

#[allow(clippy::large_enum_variant)]
enum RuntimeUi {
    Console(ConsoleUi),
    Wizard {
        surface: Box<dyn WizardSurface>,
        controller: WizardController,
    },
}

impl RuntimeUi {
    fn emit(&mut self, event: InstallerEvent) {
        if let RuntimeUi::Console(ui) = self {
            ui.emit(event);
        }
    }

    fn engine_event(&mut self, event: EngineEvent, log_lines: &mut Vec<String>) {
        match &event {
            EngineEvent::Started { action, kind, .. } => {
                log_lines.push(format!("start {kind} [{action}]"));
            }
            EngineEvent::Completed { action } => log_lines.push(format!("done [{action}]")),
            EngineEvent::Failed { action, message } => {
                log_lines.push(format!("FAILED [{action}]: {message}"));
            }
            EngineEvent::Message { level, text } => {
                log_lines.push(format!("{level}: {text}"));
            }
            _ => {}
        }
        match self {
            RuntimeUi::Console(ui) => match event {
                EngineEvent::Started { action, kind, .. } => {
                    ui.emit(InstallerEvent::ActionStarted { action, kind });
                }
                EngineEvent::Completed { action } => {
                    ui.emit(InstallerEvent::ActionCompleted { action });
                }
                EngineEvent::Skipped { action } => {
                    ui.emit(InstallerEvent::ActionSkipped { action });
                }
                EngineEvent::Failed { action, message } => {
                    ui.emit(InstallerEvent::ActionFailed { action, message });
                }
                EngineEvent::Message { level, text } => {
                    ui.emit(InstallerEvent::Message {
                        level: level.to_string(),
                        text,
                    });
                }
                EngineEvent::Progress { done, total } => {
                    ui.emit(InstallerEvent::Progress { done, total });
                }
            },
            RuntimeUi::Wizard {
                surface,
                controller,
            } => match event {
                EngineEvent::Started {
                    action,
                    kind,
                    detail,
                } => {
                    let label = detail.unwrap_or_else(|| format!("{kind} [{action}]"));
                    controller.show_status(&mut **surface, &label);
                }
                EngineEvent::Failed { action, message } => {
                    controller.show_status(
                        &mut **surface,
                        &format!("action '{action}' failed: {message}"),
                    );
                }
                EngineEvent::Message { level, text } => {
                    controller.show_status(&mut **surface, &format!("{level}: {text}"));
                }
                EngineEvent::Progress { done, total } => {
                    controller.show_progress(&mut **surface, done, total, "");
                }
                _ => {}
            },
        }
    }
}

enum InstallMsg {
    Event(EngineEvent),
    Done(InstallDone),
}

struct InstallDone {
    success: bool,
    error: Option<String>,
    cancelled: bool,
    restart_required: bool,
}

#[allow(clippy::too_many_arguments)]
fn run_install_worker(
    package: InstallPackage,
    payload: ReaderPayload,
    special: SpecialEntries,
    transaction: Transaction,
    journal_dir: PathBuf,
    variables: VariableContext,
    install_dir: PathBuf,
    scope: Scope,
    components: BTreeSet<String>,
    tasks: BTreeSet<String>,
    base: PathBuf,
    previous_environment: Vec<EnvironmentSnapshot>,
    previous_shared: Vec<String>,
    repair: bool,
    cancel: Arc<AtomicBool>,
    sender: mpsc::Sender<InstallMsg>,
) {
    let backend = rsis_actions::backend();
    let context = InstallContext {
        package: &package,
        mode: RunMode::Install,
        install_dir: install_dir.clone(),
        scope,
        variables,
        selected_components: components.clone(),
        selected_tasks: tasks.clone(),
        journal_dir,
        backend,
        payload: &payload,
        environment_before: Default::default(),
        repair,
        lock_sessions: Default::default(),
        previous_shared: previous_shared.iter().cloned().collect(),
        shared_added: Default::default(),
        restart_required: Default::default(),
    };
    let mut events = |event: EngineEvent| {
        let _ = sender.send(InstallMsg::Event(event));
    };
    let mut engine = Engine::new(context, transaction, &mut events);
    engine.set_cancel_flag(cancel);
    let run_result = engine.run();
    let lock_sessions = engine.take_lock_sessions();
    let restart_required = engine.restart_required();

    let mut error: Option<String> = None;
    let mut cancelled = false;
    let success = match run_result {
        Ok(_outcome) => {
            let environment = engine.environment_snapshots();
            let shared_added = engine.shared_files_added();
            let mut tx = engine.into_transaction();
            match post_commit(
                &mut tx,
                backend,
                &package,
                &payload,
                &special,
                &base,
                &install_dir,
                scope,
                &components,
                &tasks,
                &environment,
                &previous_environment,
                &shared_added,
                &previous_shared,
            ) {
                Ok(()) => match tx.commit() {
                    Ok(()) => true,
                    Err(commit_error) => {
                        error = Some(format!("commit failed: {commit_error}"));
                        false
                    }
                },
                Err(commit_error) => {
                    let text = commit_error.message();
                    if let Err(rollback_error) = tx.rollback(backend) {
                        cli::stderr_line(&format!("rollback failed: {}", rollback_error.message()));
                    }
                    error = Some(text);
                    false
                }
            }
        }
        Err(engine_error) => {
            let tx = engine.into_transaction();
            let (text, is_cancel) = match &engine_error {
                EngineError::Action { id, message } => {
                    (format!("action '{id}' failed: {message}"), false)
                }
                EngineError::ManualRollback { message } => {
                    (format!("rollback requested: {message}"), false)
                }
                EngineError::Expression { action, message } => {
                    (format!("expression error in '{action}': {message}"), false)
                }
                EngineError::Internal(message) => (message.clone(), false),
                EngineError::Cancelled => ("installation cancelled".to_string(), true),
            };
            cancelled = is_cancel;
            if let Err(rollback_error) = tx.rollback(backend) {
                cli::stderr_line(&format!("rollback failed: {}", rollback_error.message()));
            }
            error = Some(text);
            false
        }
    };
    for mut session in lock_sessions {
        if let Err(error) = session.restart() {
            cli::stderr_line(&format!(
                "could not restart closed applications: {}",
                error.message()
            ));
        }
    }
    let _ = sender.send(InstallMsg::Done(InstallDone {
        success,
        error,
        cancelled,
        restart_required,
    }));
}
fn merged_shared_files(added: &[String], previous: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = previous.to_vec();
    for path in added {
        if !merged.iter().any(|existing| existing == path) {
            merged.push(path.clone());
        }
    }
    merged.sort();
    merged
}

fn merged_environment(
    environment: &[EnvironmentSnapshot],
    previous: &[EnvironmentSnapshot],
) -> Vec<EnvironmentSnapshot> {
    let mut merged = previous.to_vec();
    for snapshot in environment {
        if !merged
            .iter()
            .any(|existing| existing.matches(snapshot.scope, &snapshot.name))
        {
            merged.push(snapshot.clone());
        }
    }
    merged
}

#[allow(clippy::too_many_arguments)]
fn post_commit(
    tx: &mut Transaction,
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    payload: &ReaderPayload,
    special: &SpecialEntries,
    base: &Path,
    install_dir: &Path,
    scope: Scope,
    components: &BTreeSet<String>,
    tasks: &BTreeSet<String>,
    environment: &[EnvironmentSnapshot],
    previous_environment: &[EnvironmentSnapshot],
    shared_added: &[String],
    previous_shared: &[String],
) -> Result<(), RsisError> {
    let state = InstallState {
        package_id: package.metadata.id.clone(),
        version: package.metadata.version.to_string(),
        install_dir: install_dir.to_string_lossy().to_string(),
        scope,
        components: components.iter().cloned().collect(),
        tasks: tasks.iter().cloned().collect(),
        installed_at: now_unix(),
        last_transaction: Some(tx.id.to_string()),
        environment: merged_environment(environment, previous_environment),
        shared_files: merged_shared_files(shared_added, previous_shared),
    };
    let state_bytes = serde_json::to_vec_pretty(&state)
        .map_err(|error| RsisError::Execution(format!("state serialization failed: {error}")))?;
    std::fs::create_dir_all(base)?;
    write_tracked(
        tx,
        backend,
        &rsis_transaction::state_path(base),
        &state_bytes,
        "commit:state",
    )?;

    if !package.uninstall.enabled {
        return Ok(());
    }

    let rsis_dir = install_dir.join(".rsis");
    std::fs::create_dir_all(&rsis_dir)?;

    if let Some(uninstaller_id) = special.uninstaller {
        let data = payload.read_raw(uninstaller_id)?;
        write_tracked(
            tx,
            backend,
            &rsis_dir.join(uninstaller_binary_name()),
            &data,
            "commit:uninstaller",
        )?;
    }

    let manifest_bytes = payload.manifest_bytes()?;
    write_tracked(
        tx,
        backend,
        &rsis_dir.join("manifest.bin"),
        &manifest_bytes,
        "commit:manifest",
    )?;
    write_tracked(
        tx,
        backend,
        &rsis_dir.join("state.json"),
        &state_bytes,
        "commit:state-copy",
    )?;

    let estimated_kb = (payload.total_uncompressed() / 1024).max(1) as u32;
    write_arp(tx, backend, package, install_dir, scope, estimated_kb)?;

    Ok(())
}

fn write_tracked(
    tx: &mut Transaction,
    backend: &dyn PlatformBackend,
    path: &Path,
    data: &[u8],
    label: &str,
) -> Result<(), RsisError> {
    let path_text = path.to_string_lossy().to_string();
    let undo = if backend.fs().file_exists(path) {
        let backup_id = format!("{}.bak", label.replace(':', "_"));
        tx.backup_file(path, &backup_id)?;
        UndoRecord::OverwroteFile {
            path: path_text,
            backup_id,
        }
    } else {
        UndoRecord::CreatedFile { path: path_text }
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, data)?;
    tx.record(label, "commit.file", RecordStatus::Executed, undo)?;
    Ok(())
}

fn write_arp(
    tx: &mut Transaction,
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    install_dir: &Path,
    scope: Scope,
    estimated_kb: u32,
) -> Result<(), RsisError> {
    let Some(registry) = backend.registry() else {
        return Ok(());
    };
    let root = if scope == Scope::Machine {
        rsis_ir::types::RegistryRoot::Hklm
    } else {
        rsis_ir::types::RegistryRoot::Hkcu
    };
    let key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
        package.metadata.id
    );
    let uninstaller = install_dir
        .join(".rsis")
        .join(uninstaller_binary_name())
        .to_string_lossy()
        .to_string();
    let mut values: Vec<(String, RegistryData, &str)> = vec![
        (
            "DisplayName".into(),
            RegistryData::Str(package.metadata.name.clone()),
            "name",
        ),
        (
            "DisplayVersion".into(),
            RegistryData::Str(package.metadata.version.to_string()),
            "version",
        ),
        (
            "InstallLocation".into(),
            RegistryData::Str(install_dir.to_string_lossy().to_string()),
            "location",
        ),
        (
            "DisplayIcon".into(),
            RegistryData::Str(format!("{uninstaller},0")),
            "icon",
        ),
        (
            "UninstallString".into(),
            RegistryData::Str(format!("\"{uninstaller}\"")),
            "uninstall-string",
        ),
        (
            "QuietUninstallString".into(),
            RegistryData::Str(format!("\"{uninstaller}\" --silent")),
            "quiet-uninstall-string",
        ),
        (
            "EstimatedSize".into(),
            RegistryData::Dword(estimated_kb),
            "size",
        ),
        ("NoModify".into(), RegistryData::Dword(1), "nomodify"),
        ("NoRepair".into(), RegistryData::Dword(1), "norepair"),
        (
            "InstallDate".into(),
            RegistryData::Str(install_date()),
            "date",
        ),
    ];
    if !package.metadata.publisher.is_empty() {
        values.push((
            "Publisher".into(),
            RegistryData::Str(package.metadata.publisher.clone()),
            "publisher",
        ));
    }
    if !package.metadata.url.is_empty() {
        values.push((
            "URLInfoAbout".into(),
            RegistryData::Str(package.metadata.url.clone()),
            "url",
        ));
        values.push((
            "HelpLink".into(),
            RegistryData::Str(package.metadata.url.clone()),
            "help",
        ));
    }
    for (name, data, label) in values {
        let key_existed = registry.key_exists(root, &key)?;
        let prior = if key_existed {
            registry.read(root, &key, &name)?
        } else {
            None
        };
        registry.write(root, &key, &name, &data)?;
        let undo = if key_existed {
            UndoRecord::RegistryValue {
                root: root.as_str().to_string(),
                key: key.clone(),
                name: name.clone(),
                prior: prior.map(|prior| rsis_transaction::data_to_snapshot(&prior)),
            }
        } else {
            UndoRecord::CreatedRegistryKey {
                root: root.as_str().to_string(),
                key: key.clone(),
            }
        };
        tx.record(
            &format!("commit:arp:{label}"),
            "commit.registry",
            RecordStatus::Executed,
            undo,
        )?;
    }
    Ok(())
}

fn install_date() -> String {
    let seconds = now_unix();
    let days = (seconds / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}{month:02}{day:02}")
}

fn civil_from_days(days_since_epoch: i64) -> (i32, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn write_logs(base: &Path, log_path: &Option<PathBuf>, lines: &[String], success: bool) {
    let mut text = String::new();
    text.push_str(&format!(
        "=== {} ===\n",
        if success {
            "install completed"
        } else {
            "install failed"
        }
    ));
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    let target = rsis_transaction::log_path(base);
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&target, &text);
    if let Some(path) = log_path {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, &text);
    }
}
