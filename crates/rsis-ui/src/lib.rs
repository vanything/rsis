pub mod wizard;

use std::io::Write;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallerEvent {
    ActionStarted { action: String, kind: String },
    ActionCompleted { action: String },
    ActionSkipped { action: String },
    ActionFailed { action: String, message: String },
    Progress { done: usize, total: usize },
    Message { level: String, text: String },
    Warning(String),
    Error(String),
    Finished { success: bool, message: String },
}

pub trait Ui {
    fn emit(&mut self, event: InstallerEvent);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiMode {
    Silent,
    Passive,
}

pub struct ConsoleUi {
    mode: UiMode,
    use_color: bool,
}

impl ConsoleUi {
    pub fn new(mode: UiMode) -> Self {
        Self {
            mode,
            use_color: false,
        }
    }

    pub fn with_color(mut self, use_color: bool) -> Self {
        self.use_color = use_color;
        self
    }

    /// Results go to stdout; diagnostics and progress go to stderr, so that
    /// redirected output stays machine-readable.
    fn write(&self, error: bool, text: &str) {
        if error {
            let mut stderr = std::io::stderr();
            let _ = writeln!(stderr, "{text}");
            let _ = stderr.flush();
        } else {
            let mut stdout = std::io::stdout();
            let _ = writeln!(stdout, "{text}");
            let _ = stdout.flush();
        }
    }
}

impl Ui for ConsoleUi {
    fn emit(&mut self, event: InstallerEvent) {
        match (&self.mode, &event) {
            (UiMode::Silent, InstallerEvent::Error(_))
            | (UiMode::Silent, InstallerEvent::Finished { success: false, .. }) => match &event {
                InstallerEvent::Error(message) => self.write(true, &format!("error: {message}")),
                InstallerEvent::Finished { message, .. } => {
                    self.write(true, &format!("failed: {message}"))
                }
                _ => {}
            },
            (UiMode::Silent, _) => {}
            (UiMode::Passive, InstallerEvent::Progress { done, total }) => {
                if *total > 0 {
                    let percent = done
                        .saturating_mul(100)
                        .checked_div(*total)
                        .unwrap_or(0)
                        .min(100);
                    let shown = (*done).min(*total);
                    self.write(true, &format!("[{percent:>3}%] {shown}/{total}"));
                }
            }
            (UiMode::Passive, InstallerEvent::ActionStarted { action, kind }) => {
                self.write(true, &format!("  > {kind} [{action}]"));
            }
            (UiMode::Passive, InstallerEvent::ActionSkipped { action }) => {
                self.write(true, &format!("  - skipped [{action}]"));
            }
            (UiMode::Passive, InstallerEvent::Message { level, text }) => {
                self.write(true, &format!("  {level}: {text}"));
            }
            (UiMode::Passive, InstallerEvent::Warning(message)) => {
                self.write(true, &format!("warning: {message}"));
            }
            (UiMode::Passive, InstallerEvent::Error(message)) => {
                self.write(true, &format!("error: {message}"));
            }
            (UiMode::Passive, InstallerEvent::Finished { success, message }) => {
                if *success {
                    self.write(false, &format!("done: {message}"));
                } else {
                    self.write(true, &format!("failed: {message}"));
                }
            }
            (UiMode::Passive, _) => {
                let _ = self.use_color;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_mode_ignores_progress() {
        let mut ui = ConsoleUi::new(UiMode::Silent);
        ui.emit(InstallerEvent::Progress { done: 1, total: 2 });
        ui.emit(InstallerEvent::ActionStarted {
            action: "a".to_string(),
            kind: "log.info".to_string(),
        });
    }

    #[test]
    fn passive_mode_handles_all_events() {
        let mut ui = ConsoleUi::new(UiMode::Passive);
        for event in [
            InstallerEvent::ActionStarted {
                action: "a".to_string(),
                kind: "log.info".to_string(),
            },
            InstallerEvent::ActionCompleted {
                action: "a".to_string(),
            },
            InstallerEvent::ActionSkipped {
                action: "b".to_string(),
            },
            InstallerEvent::ActionFailed {
                action: "c".to_string(),
                message: "boom".to_string(),
            },
            InstallerEvent::Progress { done: 1, total: 4 },
            InstallerEvent::Message {
                level: "info".to_string(),
                text: "hi".to_string(),
            },
            InstallerEvent::Warning("w".to_string()),
            InstallerEvent::Error("e".to_string()),
            InstallerEvent::Finished {
                success: true,
                message: "ok".to_string(),
            },
        ] {
            ui.emit(event);
        }
    }
}
