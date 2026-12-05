use std::collections::{BTreeMap, BTreeSet};

use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::PageType;
use rsis_platform::ui::{CheckItem, WizardCommand, WizardEvent, WizardPage, WizardSurface};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardOptions {
    pub install_dir: String,
    pub components: BTreeSet<String>,
    pub tasks: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardStep {
    None,
    Install(WizardOptions),
    Cancel,
    Close,
}

enum ContentPage {
    Welcome,
    Components,
    Tasks,
    Directory,
    License {
        id: String,
        text: String,
        required: bool,
    },
    Summary,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Editing,
    Progress,
    Finish,
}

pub struct WizardController {
    product: String,
    title: String,
    components: Vec<CheckItem>,
    tasks: Vec<CheckItem>,
    required_components: BTreeSet<String>,
    directory: String,
    allow_browse: bool,
    pages: Vec<ContentPage>,
    index: usize,
    phase: Phase,
    license_accepted: BTreeMap<String, bool>,
    install_bytes: u64,
}

impl WizardController {
    pub fn new(
        package: &InstallPackage,
        default_directory: &str,
        selected_components: &BTreeSet<String>,
        selected_tasks: &BTreeSet<String>,
        licenses: BTreeMap<String, String>,
    ) -> Self {
        let components: Vec<CheckItem> = package
            .components
            .iter()
            .filter(|component| !component.hidden)
            .map(|component| CheckItem {
                id: component.id.clone(),
                label: if component.description.is_empty() {
                    component.name.clone()
                } else {
                    format!("{} — {}", component.name, component.description)
                },
                checked: component.required
                    || component.default_selected
                    || selected_components.contains(&component.id),
            })
            .collect();
        let tasks: Vec<CheckItem> = package
            .tasks
            .iter()
            .map(|task| CheckItem {
                id: task.id.clone(),
                label: task.name.clone(),
                checked: task.default_selected || selected_tasks.contains(&task.id),
            })
            .collect();
        let required_components = package
            .components
            .iter()
            .filter(|component| component.required)
            .map(|component| component.id.clone())
            .collect();
        let allow_browse = package.install.allow_directory_override;
        let mut pages = Vec::new();
        if package.pages.is_empty() {
            pages.push(ContentPage::Welcome);
            if !components.is_empty() {
                pages.push(ContentPage::Components);
            }
            if !tasks.is_empty() {
                pages.push(ContentPage::Tasks);
            }
            if allow_browse {
                pages.push(ContentPage::Directory);
            }
        } else {
            let mut seen_welcome = false;
            let mut seen_components = false;
            let mut seen_tasks = false;
            let mut seen_directory = false;
            let mut seen_summary = false;
            let mut seen_licenses = BTreeSet::new();
            for page in package.pages.iter().filter(|page| page.enabled) {
                match page.page_type {
                    PageType::Welcome => {
                        if !seen_welcome {
                            seen_welcome = true;
                            pages.push(ContentPage::Welcome);
                        }
                    }
                    PageType::License => {
                        if seen_licenses.insert(page.id.clone()) {
                            let text = licenses.get(&page.id).cloned().unwrap_or_else(|| {
                                "(license text was not embedded in this package)".to_string()
                            });
                            pages.push(ContentPage::License {
                                id: page.id.clone(),
                                text,
                                required: page.required_acceptance,
                            });
                        }
                    }
                    PageType::Components => {
                        if !seen_components && !components.is_empty() {
                            seen_components = true;
                            pages.push(ContentPage::Components);
                        }
                    }
                    PageType::Tasks => {
                        if !seen_tasks && !tasks.is_empty() {
                            seen_tasks = true;
                            pages.push(ContentPage::Tasks);
                        }
                    }
                    PageType::Directory => {
                        if !seen_directory {
                            seen_directory = true;
                            pages.push(ContentPage::Directory);
                        }
                    }
                    PageType::Summary => {
                        if !seen_summary {
                            seen_summary = true;
                            pages.push(ContentPage::Summary);
                        }
                    }
                    PageType::Progress | PageType::Finish => {}
                }
            }
            if pages.is_empty() {
                pages.push(ContentPage::Welcome);
            }
        }
        let license_accepted = pages
            .iter()
            .filter_map(|page| match page {
                ContentPage::License { id, .. } => Some((id.clone(), false)),
                _ => None,
            })
            .collect();
        Self {
            product: format!("{} {}", package.metadata.name, package.metadata.version),
            title: package.metadata.name.clone(),
            components,
            tasks,
            required_components,
            directory: default_directory.to_string(),
            allow_browse,
            pages,
            index: 0,
            phase: Phase::Editing,
            license_accepted,
            install_bytes: 0,
        }
    }

    pub fn mark_finished(&mut self) {
        self.phase = Phase::Finish;
    }

    pub fn can_back(&self) -> bool {
        self.phase == Phase::Editing && self.index > 0
    }

    pub fn is_last_content_page(&self) -> bool {
        self.phase == Phase::Editing && self.index + 1 >= self.pages.len()
    }

    pub fn current_page(&self) -> WizardPage {
        match self.phase {
            Phase::Progress => WizardPage::Progress {
                title: format!("Installing {}", self.title),
                body: format!(
                    "Please wait while {product} is being installed.",
                    product = self.product
                ),
            },
            Phase::Finish => WizardPage::Finish {
                title: format!("{} Setup Finished", self.title),
                body: String::new(),
                success: true,
            },
            Phase::Editing => match self.pages.get(self.index) {
                Some(ContentPage::Welcome) => WizardPage::Welcome {
                    title: format!("Welcome to the {} Setup", self.title),
                    body: format!(
                        "This wizard will guide you through the installation of {product}.\n\nIt is recommended that you close all other applications before continuing.\n\nClick Next to continue.",
                        product = self.product
                    ),
                },
                Some(ContentPage::Components) => WizardPage::Checklist {
                    title: "Choose Components".to_string(),
                    body: "Select the components you want to install.".to_string(),
                    items: self.components.clone(),
                },
                Some(ContentPage::Tasks) => WizardPage::Checklist {
                    title: "Select Additional Tasks".to_string(),
                    body: "Choose the optional tasks to perform during installation.".to_string(),
                    items: self.tasks.clone(),
                },
                Some(ContentPage::Directory) => WizardPage::Directory {
                    title: "Choose Install Location".to_string(),
                    body: format!(
                        "Choose the folder in which {product} will be installed.",
                        product = self.product
                    ),
                    directory: self.directory.clone(),
                    allow_browse: self.allow_browse,
                    required_bytes: self.install_bytes,
                },
                Some(ContentPage::License { id, text, required }) => WizardPage::License {
                    title: "License Agreement".to_string(),
                    body: "Please read the following license agreement. You must accept the terms to continue.".to_string(),
                    text: text.clone(),
                    required_acceptance: *required,
                    accepted: self.license_accepted.get(id).copied().unwrap_or(false),
                },
                Some(ContentPage::Summary) => WizardPage::Summary {
                    title: "Ready to Install".to_string(),
                    body: self.summary_text(),
                },
                None => WizardPage::Welcome {
                    title: format!("Welcome to the {} Setup", self.title),
                    body: String::new(),
                },
            },
        }
    }

    pub fn show_current(&self, surface: &mut dyn WizardSurface) {
        surface.set_back_enabled(self.can_back());
        surface.set_next_label(if self.is_last_content_page() {
            "Install"
        } else {
            "Next"
        });
        surface.show_page(self.current_page());
    }

    pub fn set_install_bytes(&mut self, bytes: u64) {
        self.install_bytes = bytes;
    }

    pub fn show_finish(&mut self, surface: &mut dyn WizardSurface, success: bool, message: &str) {
        self.phase = Phase::Finish;
        surface.set_back_enabled(false);
        surface.set_next_label("");
        surface.show_page(WizardPage::Finish {
            title: if success {
                format!("{} Setup Finished", self.title)
            } else {
                format!("{} Setup Failed", self.title)
            },
            body: message.to_string(),
            success,
        });
    }

    pub fn show_cancelled(&mut self, surface: &mut dyn WizardSurface, message: &str) {
        self.phase = Phase::Finish;
        surface.set_back_enabled(false);
        surface.set_next_label("");
        surface.show_page(WizardPage::Finish {
            title: format!("{} Setup Cancelled", self.title),
            body: message.to_string(),
            success: false,
        });
    }

    pub fn show_progress(
        &self,
        surface: &mut dyn WizardSurface,
        done: usize,
        total: usize,
        status: &str,
    ) {
        if self.phase == Phase::Progress {
            surface.set_progress(done, total, status);
        }
    }

    pub fn show_status(&self, surface: &mut dyn WizardSurface, status: &str) {
        if self.phase == Phase::Progress {
            surface.set_status(status);
        }
    }

    pub fn handle(&mut self, event: WizardEvent) -> WizardStep {
        match event {
            WizardEvent::Toggle { id, checked } => {
                if !self.required_components.contains(&id) {
                    if let Some(item) = self.components.iter_mut().find(|item| item.id == id) {
                        item.checked = checked;
                    } else if let Some(item) = self.tasks.iter_mut().find(|item| item.id == id) {
                        item.checked = checked;
                    }
                }
                WizardStep::None
            }
            WizardEvent::Directory(path) => {
                if self.allow_browse {
                    self.directory = path;
                }
                WizardStep::None
            }
            WizardEvent::Accepted(accepted) => {
                if let Some(ContentPage::License { id, .. }) = self.pages.get(self.index) {
                    self.license_accepted.insert(id.clone(), accepted);
                }
                WizardStep::None
            }
            WizardEvent::Command(WizardCommand::Next) => {
                if self.phase != Phase::Editing || !self.current_page_valid() {
                    return WizardStep::None;
                }
                if self.index + 1 < self.pages.len() {
                    self.index += 1;
                    WizardStep::None
                } else {
                    self.phase = Phase::Progress;
                    WizardStep::Install(self.options())
                }
            }
            WizardEvent::Command(WizardCommand::Back) => {
                if self.phase == Phase::Editing && self.index > 0 {
                    self.index -= 1;
                }
                WizardStep::None
            }
            WizardEvent::Command(WizardCommand::Cancel) => {
                if self.phase == Phase::Progress {
                    WizardStep::None
                } else {
                    WizardStep::Cancel
                }
            }
            WizardEvent::Command(WizardCommand::Close) => {
                if self.phase == Phase::Finish {
                    WizardStep::Close
                } else {
                    WizardStep::Cancel
                }
            }
        }
    }

    fn current_page_valid(&self) -> bool {
        match self.pages.get(self.index) {
            Some(ContentPage::License { id, required, .. }) => {
                !required || self.license_accepted.get(id).copied().unwrap_or(false)
            }
            Some(ContentPage::Directory) => !self.directory.trim().is_empty(),
            _ => true,
        }
    }

    fn summary_text(&self) -> String {
        let component_names: Vec<&str> = self
            .components
            .iter()
            .filter(|item| item.checked)
            .map(|item| item.label.as_str())
            .collect();
        let task_names: Vec<&str> = self
            .tasks
            .iter()
            .filter(|item| item.checked)
            .map(|item| item.label.as_str())
            .collect();
        format!(
            "Setup is ready to install {product}.\n\nDestination folder\n    {directory}\n\nComponents\n    {components}\n\nTasks\n    {tasks}\n\nClick Install to begin.",
            product = self.product,
            components = if component_names.is_empty() {
                "(none)".to_string()
            } else {
                component_names.join(", ")
            },
            tasks = if task_names.is_empty() {
                "(none)".to_string()
            } else {
                task_names.join(", ")
            },
            directory = self.directory,
        )
    }

    fn options(&self) -> WizardOptions {
        WizardOptions {
            install_dir: self.directory.clone(),
            components: self
                .components
                .iter()
                .filter(|item| item.checked)
                .map(|item| item.id.clone())
                .collect(),
            tasks: self
                .tasks
                .iter()
                .filter(|item| item.checked)
                .map(|item| item.id.clone())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_ir::Version;
    use rsis_ir::types::*;

    fn package(pages: Vec<InstallerPage>) -> InstallPackage {
        InstallPackage {
            metadata: PackageMetadata {
                id: "com.test.wizard".to_string(),
                name: "Wizard".to_string(),
                version: Version::new(1, 0, 0, 0),
                publisher: String::new(),
                description: String::new(),
                url: String::new(),
            },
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
                name: "Desktop shortcut".to_string(),
                description: String::new(),
                default_selected: false,
            }],
            profiles: vec![],
            pages,
            actions: vec![],
            hooks: vec![],
            execution: vec![],
            language: LanguageConfig::default(),
        }
    }

    fn page(id: &str, page_type: PageType) -> InstallerPage {
        InstallerPage {
            id: id.to_string(),
            page_type,
            enabled: true,
            source: None,
            required_acceptance: true,
        }
    }

    #[test]
    fn default_page_sequence_without_pages() {
        let package = package(vec![]);
        let mut wizard = WizardController::new(
            &package,
            r"C:\Apps\Wizard",
            &BTreeSet::new(),
            &BTreeSet::new(),
            BTreeMap::new(),
        );
        assert!(matches!(wizard.current_page(), WizardPage::Welcome { .. }));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(
            wizard.current_page(),
            WizardPage::Checklist { .. }
        ));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(
            wizard.current_page(),
            WizardPage::Checklist { .. }
        ));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(
            wizard.current_page(),
            WizardPage::Directory { .. }
        ));
        match wizard.handle(WizardEvent::Command(WizardCommand::Next)) {
            WizardStep::Install(options) => {
                assert!(options.components.contains("core"));
                assert!(!options.tasks.contains("desktop"));
            }
            other => panic!("unexpected step: {other:?}"),
        }
    }

    #[test]
    fn pages_follow_configuration_order_and_license_gate() {
        let pages = vec![
            page("welcome", PageType::Welcome),
            page("license", PageType::License),
            page("summary", PageType::Summary),
        ];
        let mut licenses = BTreeMap::new();
        licenses.insert("license".to_string(), "terms".to_string());
        let package = package(pages);
        let mut wizard = WizardController::new(
            &package,
            "C:\\Apps",
            &BTreeSet::new(),
            &BTreeSet::new(),
            licenses,
        );
        wizard.handle(WizardEvent::Command(WizardCommand::Next));
        assert!(matches!(wizard.current_page(), WizardPage::License { .. }));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(wizard.current_page(), WizardPage::License { .. }));
        wizard.handle(WizardEvent::Accepted(true));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(wizard.current_page(), WizardPage::Summary { .. }));
        assert!(matches!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::Install(_)
        ));
    }

    #[test]
    fn directory_page_includes_install_size() {
        let package = package(vec![page("directory", PageType::Directory)]);
        let mut wizard = WizardController::new(
            &package,
            "C:\\Apps",
            &BTreeSet::new(),
            &BTreeSet::new(),
            BTreeMap::new(),
        );
        wizard.set_install_bytes(5 * 1024 * 1024);
        match wizard.current_page() {
            WizardPage::Directory { required_bytes, .. } => {
                assert_eq!(required_bytes, 5 * 1024 * 1024);
            }
            other => panic!("unexpected page: {other:?}"),
        }
    }
    #[test]
    fn required_components_cannot_be_toggled_off() {
        let package = package(vec![]);
        let mut wizard = WizardController::new(
            &package,
            "C:\\Apps",
            &BTreeSet::new(),
            &BTreeSet::new(),
            BTreeMap::new(),
        );
        wizard.handle(WizardEvent::Command(WizardCommand::Next));
        wizard.handle(WizardEvent::Toggle {
            id: "core".to_string(),
            checked: false,
        });
        wizard.handle(WizardEvent::Command(WizardCommand::Next));
        assert!(
            wizard
                .components
                .iter()
                .any(|item| item.id == "core" && item.checked)
        );
    }

    #[test]
    fn empty_directory_blocks_progress() {
        let package = package(vec![
            page("welcome", PageType::Welcome),
            page("directory", PageType::Directory),
        ]);
        let mut wizard = WizardController::new(
            &package,
            "",
            &BTreeSet::new(),
            &BTreeSet::new(),
            BTreeMap::new(),
        );
        wizard.handle(WizardEvent::Command(WizardCommand::Next));
        assert_eq!(
            wizard.handle(WizardEvent::Command(WizardCommand::Next)),
            WizardStep::None
        );
        assert!(matches!(
            wizard.current_page(),
            WizardPage::Directory { .. }
        ));
    }
}
