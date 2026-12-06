use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use rsis_compiler::compile;
use rsis_config::parse_config;
use rsis_ir::action::ActionKind;
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{PageType, Platform};
use rsis_package::{Compression, PackageReader, PackageWriter, SpecialEntries};

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("configuration: {0}")]
    Config(#[from] rsis_config::ConfigError),
    #[error("compile: {0}")]
    Compile(#[from] rsis_compiler::CompileError),
    #[error("package: {0}")]
    Package(#[from] rsis_ir::RsisError),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Message(String),
}

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub config_path: PathBuf,
    pub target: Option<Platform>,
    pub runtime_binary: Option<PathBuf>,
    pub uninstaller_binary: Option<PathBuf>,
    pub runtime_stub: Option<Vec<u8>>,
    pub uninstaller_stub: Option<Vec<u8>>,
    pub source_stubs: bool,
}

impl BuildOptions {
    pub fn new(config_path: impl Into<PathBuf>) -> Self {
        Self {
            config_path: config_path.into(),
            target: None,
            runtime_binary: None,
            uninstaller_binary: None,
            runtime_stub: None,
            uninstaller_stub: None,
            source_stubs: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BuildOutput {
    pub output: PathBuf,
    pub files: usize,
    pub total_uncompressed: u64,
    pub warnings: Vec<String>,
}

pub fn build(options: &BuildOptions) -> Result<BuildOutput, BuildError> {
    let config_text = std::fs::read_to_string(&options.config_path).map_err(|error| {
        BuildError::Message(format!(
            "cannot read '{}': {error}",
            options.config_path.display()
        ))
    })?;
    let config_dir = config_directory(&options.config_path);
    let config = parse_config(&config_text)?;
    let target = options.target.unwrap_or_else(Platform::current);
    if target != Platform::current() {
        return Err(BuildError::Message(format!(
            "cross-target build to '{}' is not implemented in milestone 1",
            target.as_str()
        )));
    }
    let compiled = compile(&config, target)?;
    let branding = Branding::from_config(&config, &config_dir)?;

    let (runtime_bytes, runtime_embedded) = load_stub(
        "rsis-runtime",
        options.runtime_binary.clone(),
        "RSIS_RUNTIME_BIN",
        options.runtime_stub.as_deref(),
        options.source_stubs,
        &branding,
    )?;
    let (uninstaller_bytes, uninstaller_embedded) = load_stub(
        "rsis-uninstaller",
        options.uninstaller_binary.clone(),
        "RSIS_UNINSTALLER_BIN",
        options.uninstaller_stub.as_deref(),
        options.source_stubs,
        &branding,
    )?;
    let runtime_bytes = if runtime_embedded {
        branding.apply_pe_resources(runtime_bytes, false)?
    } else {
        runtime_bytes
    };
    let uninstaller_bytes = if uninstaller_embedded {
        branding.apply_pe_resources(uninstaller_bytes, true)?
    } else {
        uninstaller_bytes
    };

    let output = resolve_output_path(&config, &config_dir)?;
    let compression = match config.build.compression {
        rsis_config::model::Compression::None => Compression::None,
        rsis_config::model::Compression::Zstd => {
            Compression::Zstd(config.build.compression_level as i32)
        }
    };
    let mut writer = PackageWriter::create(&output, compression)?;
    writer.write_stub(&runtime_bytes)?;

    let mut entry_payloads: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut matched_files = 0usize;
    let mut payload_files = 0usize;
    let mut total_uncompressed = 0u64;
    for (index, entry) in config.files.iter().enumerate() {
        if !entry.platform.is_empty() && !entry.platform.contains(&target) {
            continue;
        }
        let paths = expand_glob(&config_dir, &entry.source, &entry.exclude)?;
        let mut payload_ids = Vec::new();
        for path in paths {
            let data = std::fs::read(&path).map_err(|error| {
                BuildError::Message(format!(
                    "cannot read payload file '{}': {error}",
                    path.display()
                ))
            })?;
            let relative = relative_under(&config_dir, &entry.source, &path);
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .ok_or_else(|| {
                    BuildError::Message(format!("invalid file name '{}'", path.display()))
                })?;
            let subdir = relative
                .parent()
                .map(|parent| {
                    parent
                        .components()
                        .map(|component| component.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let target_dir = if subdir.is_empty() {
                entry.target.clone()
            } else {
                format!("{}/{}", entry.target.trim_end_matches(['/', '\\']), subdir)
            };
            let overwrite = entry.overwrite.unwrap_or(config.install.overwrite);
            let timestamp = std::fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| {
                    modified
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|duration| duration.as_secs())
                })
                .unwrap_or(0);
            total_uncompressed += data.len() as u64;
            let payload_id = writer.add_file(
                &name,
                &target_dir,
                entry.component.clone(),
                overwrite,
                entry.restart_replace,
                entry.shared,
                entry.never_uninstall,
                timestamp,
                &data,
            )?;
            payload_ids.push(payload_id);
            matched_files += 1;
            payload_files += 1;
        }
        entry_payloads.insert(index as u32, payload_ids);
    }

    if !config.files.is_empty() && payload_files == 0 {
        return Err(BuildError::Message(
            "no payload files matched [[files]] sources; check source globs and working directory"
                .to_string(),
        ));
    }

    let uninstaller_id = writer.add_file(
        uninstaller_binary_name(),
        "{install_dir}/.rsis",
        None,
        rsis_ir::types::Overwrite::Always,
        false,
        false,
        true,
        now_unix(),
        &uninstaller_bytes,
    )?;
    total_uncompressed += uninstaller_bytes.len() as u64;
    matched_files += 1;

    for (language_id, language_file) in &config.language.files {
        let path = config_dir.join(language_file);
        let data = std::fs::read(&path).map_err(|error| {
            BuildError::Message(format!(
                "cannot read language file '{}': {error}",
                path.display()
            ))
        })?;
        writer.add_resource(&format!("language/{language_id}.toml"), &data)?;
    }

    for page in &config.pages {
        if page.page_type == PageType::License {
            let source = page.source.as_deref().ok_or_else(|| {
                BuildError::Message(format!(
                    "[[pages]] '{}' is a license page but has no source file",
                    page.id
                ))
            })?;
            let path = config_dir.join(source);
            let data = std::fs::read(&path).map_err(|error| {
                BuildError::Message(format!(
                    "cannot read license file '{}': {error}",
                    path.display()
                ))
            })?;
            writer.add_resource(&format!("license/{}", page.id), &data)?;
        }
    }
    let mut package = compiled.package;
    expand_deploy_actions(&mut package, &entry_payloads);

    let warnings = compiled
        .warnings
        .iter()
        .map(|warning| warning.message.clone())
        .collect::<Vec<_>>();

    let special = SpecialEntries {
        uninstaller: Some(uninstaller_id),
    };
    writer.finish(package, special)?;

    let verification = PackageReader::open(&output)?;
    let summary = verification.summary();
    if summary.file_count != matched_files {
        return Err(BuildError::Message(format!(
            "package verification failed: expected {matched_files} files, manifest has {}",
            summary.file_count
        )));
    }

    Ok(BuildOutput {
        output,
        files: matched_files,
        total_uncompressed,
        warnings,
    })
}

fn uninstaller_binary_name() -> &'static str {
    if cfg!(windows) {
        "uninstall.exe"
    } else {
        "uninstall"
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn resolve_output_path(
    config: &rsis_config::model::InstallerConfig,
    config_dir: &Path,
) -> Result<PathBuf, BuildError> {
    let relative = match &config.build.output {
        Some(output) => PathBuf::from(output),
        None => PathBuf::from("out").join(format!(
            "{}-Setup{}",
            config.package.name,
            executable_suffix()
        )),
    };
    let path = if relative.is_absolute() {
        relative
    } else {
        config_dir.join(relative)
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(path)
}

fn config_directory(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn executable_suffix() -> &'static str {
    if cfg!(windows) { ".exe" } else { "" }
}

struct Branding {
    product_name: String,
    version: String,
    publisher: String,
    description: String,
    icon: Option<PathBuf>,
    version_parts: [u16; 4],
}

impl Branding {
    fn from_config(
        config: &rsis_config::model::InstallerConfig,
        config_dir: &Path,
    ) -> Result<Self, BuildError> {
        let icon = match &config.build.icon {
            Some(icon) => {
                let path = PathBuf::from(icon);
                let path = if path.is_absolute() {
                    path
                } else {
                    config_dir.join(path)
                };
                if !path.is_file() {
                    return Err(BuildError::Message(format!(
                        "[build] icon '{}' not found",
                        path.display()
                    )));
                }
                Some(path)
            }
            None => None,
        };
        let mut version_parts = [0u16; 4];
        for (index, part) in config.package.version.0.iter().enumerate() {
            version_parts[index] = u16::try_from(*part).map_err(|_| {
                BuildError::Message(format!(
                    "version component {part} does not fit a Windows version resource"
                ))
            })?;
        }
        Ok(Self {
            product_name: config.package.name.clone(),
            version: windows_version(&config.package.version),
            publisher: config.package.publisher.clone(),
            description: config.package.description.clone(),
            icon,
            version_parts,
        })
    }

    fn apply_pe_resources(&self, bytes: Vec<u8>, uninstaller: bool) -> Result<Vec<u8>, BuildError> {
        #[cfg(target_os = "windows")]
        {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQUENCE: AtomicU64 = AtomicU64::new(1);
            let suffix = if uninstaller {
                "uninstaller"
            } else {
                "runtime"
            };
            let temp = std::env::temp_dir().join(format!(
                "rsis-brand-{}-{}-{}.exe",
                std::process::id(),
                suffix,
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::write(&temp, &bytes)?;
            let description = if uninstaller {
                format!("{} Uninstaller", self.product_name)
            } else {
                self.description.clone()
            };
            let info = rsis_platform_windows::branding::BrandingInfo {
                product_name: &self.product_name,
                version: self.version_parts,
                publisher: &self.publisher,
                description: &description,
                original_filename: if uninstaller {
                    "uninstall.exe"
                } else {
                    "setup.exe"
                },
                icon: self.icon.as_deref(),
            };
            let result = rsis_platform_windows::branding::apply_to_executable(&temp, &info)
                .map_err(|error| BuildError::Message(format!("apply PE branding: {error}")));
            let patched = result.and_then(|()| {
                std::fs::read(&temp)
                    .map_err(|error| BuildError::Message(format!("read branded stub: {error}")))
            });
            let _ = std::fs::remove_file(&temp);
            patched
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = uninstaller;
            Ok(bytes)
        }
    }

    fn apply(&self, command: &mut Command) {
        command
            .env("RSIS_BRANDING_PRODUCT_NAME", &self.product_name)
            .env("RSIS_BRANDING_VERSION", &self.version)
            .env("RSIS_BRANDING_PUBLISHER", &self.publisher)
            .env("RSIS_BRANDING_DESCRIPTION", &self.description);
        match &self.icon {
            Some(icon) => {
                command.env("RSIS_BRANDING_ICON", icon);
            }
            None => {
                command.env_remove("RSIS_BRANDING_ICON");
            }
        }
    }
}

fn windows_version(version: &rsis_ir::Version) -> String {
    format!(
        "{}.{}.{}.{}",
        version.0[0], version.0[1], version.0[2], version.0[3]
    )
}

fn load_stub(
    crate_name: &str,
    explicit: Option<PathBuf>,
    env_name: &str,
    embedded: Option<&[u8]>,
    source_stubs: bool,
    branding: &Branding,
) -> Result<(Vec<u8>, bool), BuildError> {
    if let Some(path) = explicit {
        return read_stub(crate_name, &path).map(|bytes| (bytes, false));
    }
    if let Some(path) = std::env::var_os(env_name) {
        return read_stub(crate_name, &PathBuf::from(path)).map(|bytes| (bytes, false));
    }
    if source_stubs {
        let path = build_stub(crate_name, branding)?;
        return read_stub(crate_name, &path).map(|bytes| (bytes, false));
    }
    if let Some(bytes) = embedded {
        return Ok((bytes.to_vec(), true));
    }
    Err(BuildError::Message(format!(
        "no {crate_name} stub available: embedded stub missing; rerun with --stubs-from-source"
    )))
}

fn read_stub(crate_name: &str, path: &Path) -> Result<Vec<u8>, BuildError> {
    std::fs::read(path).map_err(|error| {
        BuildError::Message(format!(
            "cannot read {crate_name} stub '{}': {error}",
            path.display()
        ))
    })
}

fn workspace_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
}
fn build_stub(crate_name: &str, branding: &Branding) -> Result<PathBuf, BuildError> {
    let workspace_root = workspace_root()
        .ok_or_else(|| BuildError::Message("cannot locate workspace root".to_string()))?;
    let mut command = Command::new("cargo");
    command
        .current_dir(&workspace_root)
        .args(["build", "--release", "-p", crate_name]);
    branding.apply(&mut command);
    let status = command.status().map_err(|error| {
        BuildError::Message(format!("failed to invoke cargo for {crate_name}: {error}"))
    })?;
    if !status.success() {
        return Err(BuildError::Message(format!(
            "cargo build for {crate_name} failed with status {status}"
        )));
    }
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root.join("target"));
    let binary = target_dir
        .join("release")
        .join(format!("{crate_name}{}", executable_suffix()));
    if !binary.is_file() {
        return Err(BuildError::Message(format!(
            "built stub not found at {}",
            binary.display()
        )));
    }
    Ok(binary)
}

fn static_prefix(pattern: &str) -> String {
    let normalized = pattern.replace('\\', "/");
    let wildcard = normalized
        .find(['*', '?', '[', '{'])
        .unwrap_or(normalized.len());
    let prefix = &normalized[..wildcard];
    match prefix.rfind('/') {
        Some(index) => prefix[..index].to_string(),
        None => String::new(),
    }
}

fn glob_root(config_dir: &Path) -> PathBuf {
    let absolute = std::fs::canonicalize(config_dir)
        .or_else(|_| std::path::absolute(config_dir))
        .unwrap_or_else(|_| config_dir.to_path_buf());
    let text = absolute.to_string_lossy().to_string();
    let stripped = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix("//?/"))
        .unwrap_or(&text);
    PathBuf::from(stripped)
}

fn normalized_pattern(root: &Path, source: &str) -> String {
    let mut pattern = format!(
        "{}/{}",
        root.to_string_lossy().replace('\\', "/"),
        source.replace('\\', "/")
    );
    while pattern.ends_with('/') {
        pattern.pop();
    }
    if pattern.ends_with("/**") {
        pattern.push_str("/*");
    }
    pattern
}

fn expand_glob(
    config_dir: &Path,
    source: &str,
    excludes: &[String],
) -> Result<Vec<PathBuf>, BuildError> {
    let root = glob_root(config_dir);
    let pattern_text = normalized_pattern(&root, source);
    let mut files = Vec::new();
    let exclude_patterns: Vec<glob::Pattern> = excludes
        .iter()
        .filter_map(|exclude| glob::Pattern::new(&exclude.replace('\\', "/")).ok())
        .collect();
    let prefix = static_prefix(source);
    let base = root.join(&prefix);
    for entry in glob::glob(&pattern_text)
        .map_err(|error| BuildError::Message(format!("invalid glob '{source}': {error}")))?
    {
        let path = entry.map_err(|error| {
            BuildError::Message(format!("glob expansion for '{source}' failed: {error}"))
        })?;
        if !path.is_file() {
            continue;
        }
        let relative = path.strip_prefix(&base).unwrap_or(&path);
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        if exclude_patterns
            .iter()
            .any(|pattern| pattern.matches(&relative_text))
        {
            continue;
        }
        files.push(path);
    }
    files.sort();
    Ok(files)
}

fn relative_under(config_dir: &Path, source: &str, path: &Path) -> PathBuf {
    let prefix = static_prefix(source);
    let base = glob_root(config_dir).join(&prefix);
    path.strip_prefix(&base)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| PathBuf::from(path.file_name().unwrap_or_default()))
}

fn expand_deploy_actions(package: &mut InstallPackage, entry_payloads: &BTreeMap<u32, Vec<u32>>) {
    let mut actions = Vec::with_capacity(package.actions.len());
    for node in &package.actions {
        if let ActionKind::DeployFile { payload_id } = &node.kind {
            let Some(ids) = entry_payloads.get(payload_id) else {
                continue;
            };
            for (position, real_id) in ids.iter().enumerate() {
                let mut expanded = node.clone();
                expanded.kind = ActionKind::DeployFile {
                    payload_id: *real_id,
                };
                if position > 0 {
                    expanded.id = format!("{}:{}", node.id, position);
                }
                actions.push(expanded);
            }
        } else {
            actions.push(node.clone());
        }
    }
    let mut execution = Vec::with_capacity(package.execution.len());
    for id in &package.execution {
        let deploy =
            package
                .actions
                .iter()
                .find(|node| node.id == *id)
                .and_then(|node| match &node.kind {
                    ActionKind::DeployFile { payload_id } => Some(*payload_id),
                    _ => None,
                });
        match deploy {
            Some(entry) => {
                let Some(ids) = entry_payloads.get(&entry) else {
                    continue;
                };
                for (position, _) in ids.iter().enumerate() {
                    execution.push(if position == 0 {
                        id.clone()
                    } else {
                        format!("{id}:{position}")
                    });
                }
            }
            None => execution.push(id.clone()),
        }
    }
    package.actions = actions;
    package.execution = execution;
}

#[cfg(test)]
mod tests {
    use super::config_directory;
    use std::path::{Path, PathBuf};

    #[test]
    fn bare_config_filename_uses_current_directory() {
        assert_eq!(
            config_directory(Path::new("installer.toml")),
            PathBuf::from(".")
        );
        assert_eq!(
            config_directory(Path::new(r"D:\work\MyApp\installer.toml")),
            PathBuf::from(r"D:\work\MyApp")
        );
    }
}
