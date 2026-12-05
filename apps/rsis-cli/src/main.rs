use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

const EMBEDDED_RUNTIME_STUB: &[u8] = include_bytes!("../assets/runtime-stub.exe");
const EMBEDDED_UNINSTALLER_STUB: &[u8] = include_bytes!("../assets/uninstaller-stub.exe");

use rsis_ir::Platform;
use rsis_package::PackageReader;

#[derive(Parser, Debug)]
#[command(name = "rsis", about = "RSIS installer compiler and package tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    Build {
        config: PathBuf,
        #[arg(long)]
        target: Option<String>,
        /// Build runtime/uninstaller from this source tree instead of using embedded stubs.
        #[arg(long)]
        stubs_from_source: bool,
    },
    Validate {
        config: PathBuf,
        #[arg(long)]
        target: Option<String>,
    },
    Plan {
        config: PathBuf,
        #[arg(long)]
        target: Option<String>,
    },
    Inspect {
        package: PathBuf,
        #[arg(long)]
        files: bool,
        #[arg(long)]
        actions: bool,
        #[arg(long)]
        verify: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Build {
            config,
            target,
            stubs_from_source,
        } => {
            let mut options = rsis_builder::BuildOptions::new(&config);
            options.target = parse_target(target.as_deref())?;
            options.runtime_stub = Some(EMBEDDED_RUNTIME_STUB.to_vec());
            options.uninstaller_stub = Some(EMBEDDED_UNINSTALLER_STUB.to_vec());
            options.source_stubs = stubs_from_source;
            let output = rsis_builder::build(&options).map_err(|error| error.to_string())?;
            for warning in &output.warnings {
                eprintln!("warning: {warning}");
            }
            println!("built {}", output.output.display());
            println!(
                "  {} file(s), {} bytes uncompressed",
                output.files, output.total_uncompressed
            );
            Ok(())
        }
        Command::Validate { config, target } => {
            let text = std::fs::read_to_string(&config)
                .map_err(|error| format!("cannot read '{}': {error}", config.display()))?;
            let parsed = rsis_config::parse_config(&text).map_err(|error| error.to_string())?;
            let target = parse_target(target.as_deref())?.unwrap_or_else(Platform::current);
            let compiled =
                rsis_compiler::compile(&parsed, target).map_err(|error| error.to_string())?;
            for warning in &compiled.warnings {
                eprintln!("warning: {}", warning.message);
            }
            println!(
                "{} {} is valid for {}",
                compiled.package.metadata.name,
                compiled.package.metadata.version,
                target.as_str()
            );
            Ok(())
        }
        Command::Plan { config, target } => {
            let text = std::fs::read_to_string(&config)
                .map_err(|error| format!("cannot read '{}': {error}", config.display()))?;
            let parsed = rsis_config::parse_config(&text).map_err(|error| error.to_string())?;
            let target = parse_target(target.as_deref())?.unwrap_or_else(Platform::current);
            let compiled =
                rsis_compiler::compile(&parsed, target).map_err(|error| error.to_string())?;
            println!(
                "{} {} ({})",
                compiled.package.metadata.name,
                compiled.package.metadata.version,
                compiled.package.metadata.id
            );
            println!("target: {}", target.as_str());
            println!(
                "requires elevation: {}",
                if compiled.plan.requires_elevation {
                    "yes"
                } else {
                    "no"
                }
            );
            println!("actions:");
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
                println!(
                    "  [{phase}] {kind}: {description}{component}{when}",
                    phase = item.phase,
                    kind = item.kind,
                    description = item.description
                );
            }
            for warning in &compiled.warnings {
                eprintln!("warning: {}", warning.message);
            }
            Ok(())
        }
        Command::Inspect {
            package,
            files,
            actions,
            verify,
        } => {
            let mut reader = PackageReader::open(&package).map_err(|error| error.to_string())?;
            let summary = reader.summary();
            println!("package: {} ({})", summary.package_name, summary.package_id);
            println!("version: {}", summary.version);
            println!("format: {}", summary.format_version);
            println!("compression: {}", summary.compression_method);
            println!("files: {}", summary.file_count);
            println!("resources: {}", summary.resource_count);
            println!("payload bytes: {}", summary.uncompressed_bytes);
            println!(
                "elevation: {}",
                if reader.manifest().package.plan_requires_elevation() {
                    "required"
                } else {
                    "not required"
                }
            );
            if files {
                println!("--- files ---");
                for entry in &reader.manifest().files {
                    println!(
                        "  #{} {}/{} ({} bytes)",
                        entry.id, entry.target, entry.name, entry.uncompressed_size
                    );
                }
            }
            if actions {
                println!("--- actions ---");
                for action in &reader.manifest().package.actions {
                    println!(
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
                println!("--- execution ---");
                println!("  {}", reader.manifest().package.execution.join(" -> "));
            }
            if verify {
                reader.verify_all().map_err(|error| error.to_string())?;
                println!("integrity: all payload hashes verified");
            }
            Ok(())
        }
    }
}

fn parse_target(target: Option<&str>) -> Result<Option<Platform>, String> {
    match target {
        None => Ok(None),
        Some(text) => {
            let platform = Platform::parse(text)
                .ok_or_else(|| format!("unknown target '{text}' (expected windows/macos/linux)"))?;
            Ok(Some(platform))
        }
    }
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
