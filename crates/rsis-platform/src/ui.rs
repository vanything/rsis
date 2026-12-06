use rsis_ir::RsisError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WizardCommand {
    Next,
    Back,
    Cancel,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckItem {
    pub id: String,
    pub label: String,
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardPage {
    Welcome {
        title: String,
        body: String,
    },
    Checklist {
        title: String,
        body: String,
        items: Vec<CheckItem>,
    },
    Directory {
        title: String,
        body: String,
        directory: String,
        allow_browse: bool,
        required_bytes: u64,
    },
    License {
        title: String,
        body: String,
        text: String,
        required_acceptance: bool,
        accepted: bool,
    },
    Summary {
        title: String,
        body: String,
    },
    Progress {
        title: String,
        body: String,
    },
    Finish {
        title: String,
        body: String,
        success: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardEvent {
    Command(WizardCommand),
    Toggle { id: String, checked: bool },
    Directory(String),
    Accepted(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    Yes,
    No,
    Cancel,
}

/// How a message the user only acknowledges is presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Warning,
    Error,
}

pub trait ConfirmDialog {
    fn confirm(&self, title: &str, message: &str) -> Result<bool, RsisError>;

    fn choose(&self, title: &str, message: &str) -> Result<ConfirmChoice, RsisError> {
        Ok(if self.confirm(title, message)? {
            ConfirmChoice::Yes
        } else {
            ConfirmChoice::Cancel
        })
    }

    /// Shows a message the user only acknowledges. Backends without a dialog
    /// do nothing; callers still write the text to stderr.
    fn show_message(&self, _title: &str, _message: &str, _kind: MessageKind) {}
}

pub trait WizardSurface {
    fn show_page(&mut self, page: WizardPage);

    fn set_progress(&mut self, done: usize, total: usize, status: &str);

    fn set_status(&mut self, status: &str);

    fn browse_directory(&mut self, current: &str) -> Option<String>;

    fn poll(&mut self) -> Option<WizardEvent>;

    fn close(&mut self);

    fn set_back_enabled(&mut self, _enabled: bool) {}

    fn set_next_label(&mut self, _label: &str) {}
}

pub trait WizardFactory {
    fn create_wizard(&self, title: &str) -> Result<Box<dyn WizardSurface>, RsisError>;
}
