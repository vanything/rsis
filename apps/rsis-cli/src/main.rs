use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

const EMBEDDED_RUNTIME_STUB: &[u8] = include_bytes!("../assets/runtime-stub.exe");
const EMBEDDED_UNINSTALLER_STUB: &[u8] = include_bytes!("../assets/uninstaller-stub.exe");

use rsis_builder::BuildError;
use rsis_ir::Platform;
use rsis_package::PackageReader;

/// Prints a line to stdout without failing the process when stdout is gone.
macro_rules! say {
    ($($argument:tt)*) => {
        let _ = writeln!(std::io::stdout(), $($argument)*);
    };
}

#[derive(Parser, Debug)]
#[command(
    name = "rsis",
    version,
    about = "RSIS installer compiler and package tools",
    propagate_version = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Platforms in the vocabulary of `installer.toml`.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Target {
    Windows,
    Macos,
    Linux,
}

impl Target {
    fn platform(self) -> Platform {
        match self {
            Target::Windows => Platform::Windows,
            Target::Macos => Platform::Macos,
            Target::Linux => Platform::Linux,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Compile the config, pack the payload and write the setup executable
    Build {
        /// Path to installer.toml
        config: PathBuf,

        /// Target platform; only the host platform can be built
        #[arg(long, value_enum)]
        target: Option<Target>,

        /// Build the runtime and uninstaller from this source tree instead of
        /// using the embedded stubs
        #[arg(long)]
        stubs_from_source: bool,

        /// Use this runtime executable instead of the embedded stub
        #[arg(long, value_name = "PATH", env = "RSIS_RUNTIME_BIN")]
        runtime_stub: Option<PathBuf>,

        /// Use this uninstaller executable instead of the embedded stub
        #[arg(long, value_name = "PATH", env = "RSIS_UNINSTALLER_BIN")]
        uninstaller_stub: Option<PathBuf>,
    },

    /// Parse and semantically validate a config without writing anything
    Validate {
        /// Path to installer.toml
        config: PathBuf,

        /// Platform to check the config against (defaults to the host)
        #[arg(long, value_enum)]
        target: Option<Target>,
    },

    /// Print the install plan of a config
    Plan {
        /// Path to installer.toml
        config: PathBuf,

        /// Platform to plan for (defaults to the host)
        #[arg(long, value_enum)]
        target: Option<Target>,
    },

    /// Read a built setup package
    Inspect {
        /// Path to a built setup executable
        package: PathBuf,

        /// List the payload files
        #[arg(long)]
        files: bool,

        /// List the actions and their execution order
        #[arg(long)]
        actions: bool,

        /// Verify the SHA-256 of every payload file
        #[arg(long)]
        verify: bool,

        /// Print JSON instead of text (always with files and actions)
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let matches = command().get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            stderr_line(&format!("error: {message}"));
            ExitCode::from(1)
        }
    }
}

/// The argument parser. `rsis build --version` names the tool, not the
/// subcommand, the way `cargo build --version` does.
fn command() -> clap::Command {
    let mut command = Cli::command();
    for subcommand in command.get_subcommands_mut() {
        *subcommand = std::mem::take(subcommand).display_name("rsis");
    }
    command
}

fn stderr_line(text: &str) {
    let mut stderr = std::io::stderr();
    let _ = writeln!(stderr, "{text}");
    let _ = stderr.flush();
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Build {
            config,
            target,
            stubs_from_source,
            runtime_stub,
            uninstaller_stub,
        } => {
            let mut options = rsis_builder::BuildOptions::new(&config);
            options.target = target.map(Target::platform);
            options.runtime_stub = Some(EMBEDDED_RUNTIME_STUB.to_vec());
            options.uninstaller_stub = Some(EMBEDDED_UNINSTALLER_STUB.to_vec());
            options.source_stubs = stubs_from_source;
            options.runtime_binary = runtime_stub;
            options.uninstaller_binary = uninstaller_stub;
            let output = rsis_builder::build(&options).map_err(describe)?;
            for warning in &output.warnings {
                stderr_line(&format!("warning: {warning}"));
            }
            say!("built {}", output.output.display());
            say!(
                "  {} file(s), {} bytes uncompressed",
                output.files,
                output.total_uncompressed
            );
            Ok(())
        }
        Command::Validate { config, target } => {
            let compiled = compile(&config, target)?;
            for warning in &compiled.warnings {
                stderr_line(&format!("warning: {}", warning.message));
            }
            say!(
                "{} {} is valid for {}",
                compiled.package.metadata.name,
                compiled.package.metadata.version,
                target
                    .map_or_else(Platform::current, Target::platform)
                    .as_str()
            );
            Ok(())
        }
        Command::Plan { config, target } => {
            let compiled = compile(&config, target)?;
            say!(
                "{} {} ({})",
                compiled.package.metadata.name,
                compiled.package.metadata.version,
                compiled.package.metadata.id
            );
            say!(
                "target: {}",
                target
                    .map_or_else(Platform::current, Target::platform)
                    .as_str()
            );
            say!(
                "requires elevation: {}",
                if compiled.plan.requires_elevation {
                    "yes"
                } else {
                    "no"
                }
            );
            say!("actions:");
            for item in &compiled.plan.items {
                let component = item
                    .component
                    .as_deref()
                    .map(|component| format!(" [component: {component}]"))
                    .unwrap_or_default();
                let when = item
                    .when
                    .as_deref()
                    .map(|when| format!(" when {when}"))
                    .unwrap_or_default();
                say!(
                    "  [{phase}] {kind}: {description}{component}{when}",
                    phase = item.phase,
                    kind = item.kind,
                    description = item.description
                );
            }
            for warning in &compiled.warnings {
                stderr_line(&format!("warning: {}", warning.message));
            }
            Ok(())
        }
        Command::Inspect {
            package,
            files,
            actions,
            verify,
            json,
        } => {
            let mut reader = PackageReader::open(&package).map_err(|error| error.message())?;
            if json {
                return inspect_json(&mut reader, verify);
            }
            let summary = reader.summary();
            say!("package: {} ({})", summary.package_name, summary.package_id);
            say!("version: {}", summary.version);
            say!("format: {}", summary.format_version);
            say!("compression: {}", summary.compression_name());
            say!("files: {}", summary.file_count);
            say!("resources: {}", summary.resource_count);
            say!("payload bytes: {}", summary.uncompressed_bytes);
            say!(
                "elevation: {}",
                if reader.manifest().package.plan_requires_elevation() {
                    "required"
                } else {
                    "not required"
                }
            );
            if files {
                say!("--- files ---");
                for entry in &reader.manifest().files {
                    say!(
                        "  #{} {}/{} ({} bytes)",
                        entry.id,
                        entry.target,
                        entry.name,
                        entry.uncompressed_size
                    );
                }
            }
            if actions {
                say!("--- actions ---");
                for action in &reader.manifest().package.actions {
                    say!(
                        "  {}: {}{}",
                        action.id,
                        action.kind.type_name(),
                        action
                            .when
                            .as_deref()
                            .map(|when| format!(" when {when}"))
                            .unwrap_or_default()
                    );
                }
                say!("--- execution ---");
                say!("  {}", reader.manifest().package.execution.join(" -> "));
            }
            if verify {
                reader.verify_all().map_err(|error| error.message())?;
                say!("integrity: all payload hashes verified");
            }
            Ok(())
        }
    }
}

/// Reads, parses and compiles a config, reporting every failure as one line.
fn compile(config: &Path, target: Option<Target>) -> Result<rsis_compiler::Compiled, String> {
    let text = std::fs::read_to_string(config)
        .map_err(|error| format!("cannot read '{}': {error}", config.display()))?;
    let parsed = rsis_config::parse_config(&text).map_err(|error| error.to_string())?;
    rsis_compiler::compile(
        &parsed,
        target.map_or_else(Platform::current, Target::platform),
    )
    .map_err(|error| error.to_string())
}

/// Builder failures reach the user as plain sentences, without the internal
/// error category of the library.
fn describe(error: BuildError) -> String {
    match error {
        BuildError::Config(error) => error.to_string(),
        BuildError::Compile(error) => error.to_string(),
        BuildError::Package(error) => error.message(),
        BuildError::Io(error) => error.to_string(),
        BuildError::Message(message) => message,
    }
}

fn inspect_json(reader: &mut PackageReader, verify: bool) -> Result<(), String> {
    let summary = reader.summary();
    let package = &reader.manifest().package;
    let files: Vec<serde_json::Value> = reader
        .manifest()
        .files
        .iter()
        .map(|file| {
            serde_json::json!({
                "id": file.id,
                "target": file.target,
                "name": file.name,
                "component": file.component,
                "bytes": file.uncompressed_size,
                "sha256": rsis_package::format::sha256_hex(&file.sha256),
            })
        })
        .collect();
    let actions: Vec<serde_json::Value> = package
        .actions
        .iter()
        .map(|action| {
            serde_json::json!({
                "id": action.id,
                "type": action.kind.type_name(),
                "when": action.when,
            })
        })
        .collect();
    let mut report = serde_json::json!({
        "name": summary.package_name,
        "id": summary.package_id,
        "version": summary.version,
        "format_version": summary.format_version,
        "compression": summary.compression_name(),
        "requires_elevation": package.plan_requires_elevation(),
        "resources": summary.resource_count,
        "uncompressed_bytes": summary.uncompressed_bytes,
        "files": files,
        "actions": actions,
        "execution": package.execution,
    });
    if verify {
        reader.verify_all().map_err(|error| error.message())?;
        report["verified"] = serde_json::Value::Bool(true);
    }
    say!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?
    );
    Ok(())
}

trait PlanElevation {
    fn plan_requires_elevation(&self) -> bool;
}

impl PlanElevation for rsis_ir::InstallPackage {
    fn plan_requires_elevation(&self) -> bool {
        self.install.scope == rsis_ir::types::Scope::Machine
            || self.runtime.execution_level == rsis_ir::types::ExecutionLevel::RequireAdministrator
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    fn error(arguments: &[&str]) -> clap::Error {
        command()
            .try_get_matches_from(std::iter::once("rsis").chain(arguments.iter().copied()))
            .expect_err("expected a usage error")
    }

    #[test]
    fn help_describes_every_command_and_option() {
        let mut cli = command();
        let rendered = cli.render_long_help().to_string();
        for expected in [
            "Compile the config, pack the payload and write the setup executable",
            "Parse and semantically validate a config without writing anything",
            "Print the install plan of a config",
            "Read a built setup package",
        ] {
            assert!(
                rendered.contains(expected),
                "help lacks `{expected}`:\n{rendered}"
            );
        }
        for (name, expected) in [
            ("build", "Path to installer.toml"),
            ("build", "--target <TARGET>"),
            ("build", "--stubs-from-source"),
            ("build", "--runtime-stub <PATH>"),
            ("build", "--uninstaller-stub <PATH>"),
            ("validate", "Path to installer.toml"),
            ("validate", "--target <TARGET>"),
            ("plan", "Print the install plan"),
            ("inspect", "Path to a built setup executable"),
            ("inspect", "--files"),
            ("inspect", "--actions"),
            ("inspect", "--verify"),
            ("inspect", "--json"),
        ] {
            let rendered = cli
                .find_subcommand_mut(name)
                .unwrap_or_else(|| panic!("`{name}` is not a subcommand"))
                .render_long_help()
                .to_string();
            assert!(
                rendered.contains(expected),
                "`rsis {name}` help lacks `{expected}`:\n{rendered}"
            );
        }
    }

    #[test]
    fn version_is_available_on_every_command() {
        let expected = format!("rsis {}", env!("CARGO_PKG_VERSION"));
        for arguments in [
            &["--version"][..],
            &["build", "--version"],
            &["inspect", "-V"],
        ] {
            let version = command()
                .try_get_matches_from(std::iter::once("rsis").chain(arguments.iter().copied()))
                .expect_err("--version is reported through the parser");
            assert_eq!(version.to_string().trim(), expected, "{arguments:?}");
            assert_eq!(version.exit_code(), 0);
        }
    }

    #[test]
    fn targets_use_the_config_vocabulary() {
        for (name, platform) in [
            ("windows", Platform::Windows),
            ("macos", Platform::Macos),
            ("linux", Platform::Linux),
        ] {
            assert_eq!(Target::from_str(name, false).unwrap().platform(), platform);
        }
    }

    #[test]
    fn unknown_target_is_a_usage_error_naming_the_choices() {
        let rendered = error(&["validate", "x.toml", "--target", "mars"]).to_string();
        assert!(rendered.contains("invalid value 'mars'"), "{rendered}");
        for target in ["windows", "macos", "linux"] {
            assert!(rendered.contains(target), "{rendered}");
        }
    }

    #[test]
    fn usage_errors_exit_with_code_two() {
        assert_eq!(error(&["--bogus"]).exit_code(), 2);
        assert_eq!(
            error(&["build", "a.toml", "--output", "x"]).kind(),
            ErrorKind::UnknownArgument
        );
        assert_eq!(error(&["build"]).kind(), ErrorKind::MissingRequiredArgument);
    }
}
