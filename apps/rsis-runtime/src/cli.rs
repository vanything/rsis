//! Command line of a generated setup package.
//!
//! The conventions are those of Rust command-line tools: `--kebab-case`
//! switches with a one-line description each, `-h/--help` and `-V/--version`,
//! conflicting switches rejected as a usage error (exit code 2), results on
//! stdout and diagnostics on stderr.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::builder::PossibleValue;
use clap::{ArgGroup, Command, CommandFactory, FromArgMatches, Parser};
use rsis_ir::RsisError;
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{InstallMode, Profile};
use rsis_package::PackageManifest;
use rsis_platform::{MessageKind, PlatformBackend};

/// Exit codes of a generated setup package.
pub mod exit_code {
    /// The requested operation succeeded.
    pub const SUCCESS: u8 = 0;
    /// The operation failed and was rolled back, or the user cancelled it.
    pub const FAILURE: u8 = 1;
    /// The command line is invalid (reported by the argument parser).
    pub const USAGE: u8 = 2;
    /// An interrupted earlier installation was rolled back and nothing was
    /// installed; running setup again performs the requested operation.
    pub const RECOVERED: u8 = 3;
}

#[derive(Parser, Debug)]
#[command(
    name = "rsis-setup",
    group = ArgGroup::new("ui-mode").args(["silent", "passive", "gui"]),
    group = ArgGroup::new("operation").args(["uninstall", "repair", "extract"]),
    group = ArgGroup::new("install-only").args(["dir", "components", "tasks", "lang", "log"]),
)]
pub struct Args {
    /// Install without any user interface
    #[arg(long)]
    pub silent: bool,

    /// Install with progress on the console and no prompts
    #[arg(long)]
    pub passive: bool,

    /// Install with the interactive wizard
    #[arg(long)]
    pub gui: bool,

    /// Install into this directory instead of the package default
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// Components to install; repeat the option or separate ids with commas
    #[arg(long, value_name = "ID", value_delimiter = ',')]
    pub components: Option<Vec<String>>,

    /// Tasks to run; repeat the option or separate ids with commas
    #[arg(long, value_name = "ID", value_delimiter = ',')]
    pub tasks: Option<Vec<String>>,

    /// Apply a preconfigured set of components, tasks, scope and directory
    #[arg(long, value_name = "ID")]
    pub profile: Option<String>,

    /// Write the payload to a directory without installing anything
    #[arg(long, value_name = "DIR", conflicts_with_all = ["ui-mode", "install-only", "profile"])]
    pub extract: Option<PathBuf>,

    /// Remove the installed package
    #[arg(long, conflicts_with_all = ["install-only", "gui"])]
    pub uninstall: bool,

    /// Redeploy the files and rerun the actions of an installed version
    #[arg(long)]
    pub repair: bool,

    /// Language for messages and the wizard
    #[arg(long, value_name = "ID")]
    pub lang: Option<String>,

    /// Copy the install log to a file
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,
}

/// The argument parser of a setup package. It names the product and lists the
/// ids the package actually offers; without a package (the bare runtime stub)
/// it describes itself with the stub version.
pub fn command(manifest: Option<&PackageManifest>) -> Command {
    let Some(manifest) = manifest else {
        return Args::command().version(env!("CARGO_PKG_VERSION"));
    };
    let metadata = &manifest.package.metadata;
    let about = if metadata.description.is_empty() {
        format!("Installs {} {}.", metadata.name, metadata.version)
    } else {
        metadata.description.clone()
    };
    let package = &manifest.package;
    let components = named(named_choices(
        package
            .components
            .iter()
            .map(|component| (&component.id, &component.name)),
    ));
    let tasks = named(named_choices(
        package.tasks.iter().map(|task| (&task.id, &task.name)),
    ));
    let profiles = plain(plain_choices(profile_ids(package)));
    let languages = plain(language_ids(manifest));
    Args::command()
        .name(&metadata.name)
        .version(metadata.version.to_string())
        .about(about)
        .mut_arg("components", move |arg| {
            notes_when_empty(components(arg), package.components.is_empty())
        })
        .mut_arg("tasks", move |arg| {
            notes_when_empty(tasks(arg), package.tasks.is_empty())
        })
        .mut_arg("profile", move |arg| {
            notes_when_empty(profiles(arg), package.profiles.is_empty())
        })
        .mut_arg("lang", languages)
}

/// Says so in the help when the package offers nothing for a switch.
fn notes_when_empty(arg: clap::Arg, empty: bool) -> clap::Arg {
    if !empty {
        return arg;
    }
    let help = arg
        .get_help()
        .map(|help| help.to_string())
        .unwrap_or_default();
    arg.help(format!("{help}; this package defines none"))
}

fn named_choices<'a>(items: impl Iterator<Item = (&'a String, &'a String)>) -> Vec<PossibleValue> {
    items
        .map(|(id, name)| {
            if name.is_empty() {
                PossibleValue::new(id)
            } else {
                PossibleValue::new(id).help(name)
            }
        })
        .collect()
}

fn named(items: Vec<PossibleValue>) -> impl FnOnce(clap::Arg) -> clap::Arg {
    move |arg| arg.value_parser(items)
}

fn plain(ids: Vec<String>) -> impl FnOnce(clap::Arg) -> clap::Arg {
    move |arg| arg.value_parser(ids)
}

fn plain_choices<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    ids.cloned().collect()
}

fn profile_ids(package: &InstallPackage) -> impl Iterator<Item = &String> {
    package.profiles.iter().map(|profile| &profile.id)
}

/// The default language first, then every embedded language table.
fn language_ids(manifest: &PackageManifest) -> Vec<String> {
    let mut ids = vec![manifest.package.language.default_language.clone()];
    for id in manifest
        .resources
        .iter()
        .filter_map(|resource| resource.name.strip_prefix("language/"))
        .filter_map(|rest| rest.strip_suffix(".toml"))
    {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

/// The canonical switches of this process: Windows-style aliases are folded
/// into `--kebab-case` first.
pub fn switches(backend: &dyn PlatformBackend) -> Vec<OsString> {
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    rsis_platform::command_line::canonical_switches(
        backend.raw_command_line().as_deref(),
        arguments,
    )
}

/// Parses `program` followed by canonical switches. `Err` carries help and
/// version output as well as usage errors; `clap::Error::exit` handles all of
/// them with the right stream and exit code.
pub fn parse(
    program: OsString,
    canonical: impl IntoIterator<Item = OsString>,
    manifest: Option<&PackageManifest>,
) -> Result<Args, clap::Error> {
    let matches =
        command(manifest).try_get_matches_from(std::iter::once(program).chain(canonical))?;
    Args::from_arg_matches(&matches)
}

/// The mode the package runs in: an explicit switch wins, then the selected
/// profile's `mode`, then `[runtime] default-mode`.
pub fn resolve_mode(
    package: &InstallPackage,
    profile: Option<&Profile>,
    args: &Args,
) -> Result<InstallMode, RsisError> {
    let mode = if args.silent {
        InstallMode::Silent
    } else if args.passive {
        InstallMode::Passive
    } else if args.gui {
        InstallMode::Gui
    } else {
        profile.map_or(package.runtime.default_mode, |profile| profile.mode)
    };
    match mode {
        InstallMode::Silent if !package.runtime.allow_silent => Err(RsisError::Execution(
            "silent mode is disabled for this package ([runtime] allow-silent = false)".to_string(),
        )),
        InstallMode::Passive if !package.runtime.allow_passive => Err(RsisError::Execution(
            "passive mode is disabled for this package ([runtime] allow-passive = false)"
                .to_string(),
        )),
        _ => Ok(mode),
    }
}

/// Writes one line to stdout. Output is best-effort: a process without a
/// console must still finish with its real exit code.
pub fn stdout_line(text: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{text}");
    let _ = stdout.flush();
}

/// Writes one line to stderr (see [`stdout_line`]).
pub fn stderr_line(text: &str) {
    let mut stderr = std::io::stderr();
    let _ = writeln!(stderr, "{text}");
    let _ = stderr.flush();
}

/// Reports a fatal error: always on stderr and, when `interactive`, in a
/// dialog for people who started setup from Explorer or asked for the wizard.
pub fn report_error(backend: &dyn PlatformBackend, title: &str, message: &str, interactive: bool) {
    stderr_line(&format!("error: {message}"));
    if !interactive {
        return;
    }
    let Some(dialog) = backend.confirm_dialog() else {
        return;
    };
    backend.hide_console();
    dialog.show_message(title, message, MessageKind::Error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;
    use rsis_ir::types::*;
    use rsis_package::{ResourceFile, SpecialEntries};

    fn manifest() -> PackageManifest {
        PackageManifest {
            format_version: 1,
            package: InstallPackage {
                metadata: PackageMetadata {
                    id: "com.test.setup".into(),
                    name: "Rsis Test".into(),
                    version: rsis_ir::Version::new(1, 2, 3, 0),
                    publisher: String::new(),
                    description: "Package used by the command-line tests".into(),
                    url: String::new(),
                },
                runtime: RuntimeConfig::default(),
                install: InstallConfig::default(),
                uninstall: UninstallConfig::default(),
                upgrade: UpgradeConfig::default(),
                components: vec![Component {
                    id: "core".into(),
                    name: "Core files".into(),
                    description: String::new(),
                    required: true,
                    default_selected: false,
                    hidden: false,
                    dependencies: vec![],
                    conflicts: vec![],
                }],
                tasks: vec![Task {
                    id: "desktop".into(),
                    name: "Desktop shortcut".into(),
                    description: String::new(),
                    default_selected: false,
                }],
                profiles: vec![Profile {
                    id: "minimal".into(),
                    description: String::new(),
                    mode: InstallMode::Passive,
                    scope: None,
                    components: vec![],
                    tasks: vec![],
                    directory: None,
                }],
                pages: vec![],
                actions: vec![],
                hooks: vec![],
                execution: vec![],
                language: LanguageConfig::default(),
            },
            files: vec![],
            resources: vec![ResourceFile {
                name: "language/zh-CN.toml".into(),
                offset: 0,
                compressed_size: 0,
                uncompressed_size: 0,
                sha256: [0; 32],
            }],
            special: SpecialEntries::default(),
        }
    }

    fn parse(arguments: &[&str], manifest: Option<&PackageManifest>) -> Result<Args, clap::Error> {
        let canonical = rsis_platform::command_line::canonical_switches(
            None,
            arguments.iter().map(OsString::from),
        );
        super::parse(OsString::from("setup.exe"), canonical, manifest)
    }

    fn kind(arguments: &[&str], manifest: Option<&PackageManifest>) -> ErrorKind {
        parse(arguments, manifest)
            .expect_err("expected a usage error")
            .kind()
    }

    #[test]
    fn help_describes_every_switch() {
        let rendered = parse(&["--help"], Some(&manifest()))
            .expect_err("help is reported through the parser")
            .to_string();
        for expected in [
            "Package used by the command-line tests",
            "--silent",
            "--passive",
            "--gui",
            "--dir <DIR>",
            "--components <ID>",
            "--tasks <ID>",
            "--profile <ID>",
            "--extract <DIR>",
            "--uninstall",
            "--repair",
            "--lang <ID>",
            "--log <FILE>",
            "-h, --help",
            "-V, --version",
            "Install without any user interface",
            "Copy the install log to a file",
        ] {
            assert!(
                rendered.contains(expected),
                "help lacks `{expected}`:\n{rendered}"
            );
        }
    }

    #[test]
    fn help_lists_the_ids_of_the_package() {
        let rendered = parse(&["--help"], Some(&manifest()))
            .unwrap_err()
            .to_string();
        for expected in ["core", "Core files", "desktop", "minimal", "zh-CN", "en-US"] {
            assert!(
                rendered.contains(expected),
                "help lacks `{expected}`:\n{rendered}"
            );
        }
        assert!(!rendered.contains("defines none"), "{rendered}");
    }

    #[test]
    fn help_says_when_the_package_defines_no_ids() {
        let mut manifest = manifest();
        manifest.package.tasks.clear();
        manifest.package.profiles.clear();
        let rendered = parse(&["--help"], Some(&manifest)).unwrap_err().to_string();
        assert_eq!(
            rendered.matches("this package defines none").count(),
            2,
            "{rendered}"
        );
    }

    #[test]
    fn version_prints_name_and_version() {
        let error = parse(&["--version"], Some(&manifest())).unwrap_err();
        assert_eq!(error.to_string().trim(), "Rsis Test 1.2.3");
        assert_eq!(error.exit_code(), 0);
    }

    #[test]
    fn mode_switches_are_mutually_exclusive() {
        assert_eq!(
            kind(&["--silent", "--passive"], None),
            ErrorKind::ArgumentConflict
        );
        assert_eq!(
            kind(&["--silent", "--gui"], None),
            ErrorKind::ArgumentConflict
        );
        assert_eq!(
            kind(&["--passive", "--gui"], None),
            ErrorKind::ArgumentConflict
        );
    }

    #[test]
    fn extract_stands_alone() {
        for arguments in [
            &["--extract", "out", "--silent"][..],
            &["--extract", "out", "--gui"],
            &["--extract", "out", "--dir", "dir"],
            &["--extract", "out", "--components", "core"],
            &["--extract", "out", "--profile", "minimal"],
            &["--extract", "out", "--repair"],
        ] {
            assert_eq!(
                kind(arguments, Some(&manifest())),
                ErrorKind::ArgumentConflict
            );
        }
        assert!(parse(&["--extract", "out"], Some(&manifest())).is_ok());
    }

    #[test]
    fn uninstall_rejects_install_options() {
        for arguments in [
            &["--uninstall", "--dir", "dir"][..],
            &["--uninstall", "--components", "core"],
            &["--uninstall", "--tasks", "desktop"],
            &["--uninstall", "--lang", "en-US"],
            &["--uninstall", "--log", "setup.log"],
            &["--uninstall", "--gui"],
            &["--uninstall", "--repair"],
        ] {
            assert_eq!(
                kind(arguments, Some(&manifest())),
                ErrorKind::ArgumentConflict
            );
        }
        assert!(parse(&["--uninstall", "--silent"], Some(&manifest())).is_ok());
        assert!(
            parse(
                &["--uninstall", "--passive", "--profile", "minimal"],
                Some(&manifest())
            )
            .is_ok()
        );
    }

    #[test]
    fn repair_conflicts_with_extract_only() {
        assert_eq!(
            kind(&["--repair", "--extract", "out"], Some(&manifest())),
            ErrorKind::ArgumentConflict
        );
        assert!(parse(&["--repair", "--silent", "--dir", "dir"], Some(&manifest())).is_ok());
    }

    #[test]
    fn usage_errors_exit_with_code_two() {
        assert_eq!(
            parse(&["--bogus"], None).unwrap_err().exit_code(),
            i32::from(exit_code::USAGE)
        );
    }

    #[test]
    fn unknown_ids_are_usage_errors_that_list_the_choices() {
        let error = parse(&["--components", "nope"], Some(&manifest())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        let rendered = error.to_string();
        assert!(rendered.contains("invalid value 'nope'"), "{rendered}");
        assert!(rendered.contains("core"), "{rendered}");
    }

    #[test]
    fn ids_accumulate_across_repeats_and_commas() {
        let repeated = parse(
            &["--components", "core", "--components", "core"],
            Some(&manifest()),
        )
        .unwrap();
        let commas = parse(&["--components=core,core"], Some(&manifest())).unwrap();
        let expected = Some(vec!["core".to_string(), "core".to_string()]);
        assert_eq!(repeated.components, expected);
        assert_eq!(commas.components, expected);
    }

    #[test]
    fn without_a_package_every_id_is_accepted() {
        assert!(parse(&["--components", "anything"], None).is_ok());
        assert!(
            parse(&["--version"], None)
                .unwrap_err()
                .to_string()
                .contains(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn mode_prefers_switch_then_profile_then_default() {
        let manifest = manifest();
        let package = &manifest.package;
        let profile = &package.profiles[0];
        let plain = parse(&[], None).unwrap();
        assert_eq!(
            resolve_mode(package, None, &plain).unwrap(),
            InstallMode::Silent
        );
        assert_eq!(
            resolve_mode(package, Some(profile), &plain).unwrap(),
            InstallMode::Passive
        );
        let wizard = parse(&["--gui"], None).unwrap();
        assert_eq!(
            resolve_mode(package, Some(profile), &wizard).unwrap(),
            InstallMode::Gui
        );
    }

    #[test]
    fn mode_respects_the_package_switches() {
        let mut package = manifest().package;
        package.runtime.allow_silent = false;
        package.runtime.allow_passive = false;
        let quiet = parse(&["--silent"], None).unwrap();
        assert!(resolve_mode(&package, None, &quiet).is_err());
        let visible = parse(&["--passive"], None).unwrap();
        assert!(resolve_mode(&package, None, &visible).is_err());
        let wizard = parse(&["--gui"], None).unwrap();
        assert_eq!(
            resolve_mode(&package, None, &wizard).unwrap(),
            InstallMode::Gui
        );
    }
}
