use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rsis_ir::RsisError;
use rsis_ir::action::ActionKind;
use rsis_ir::action::OnError;
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::EnvironmentSnapshot;
use rsis_transaction::{RecordStatus, Transaction, UndoRecord};
use rsis_workflow::Value;

use crate::context::InstallContext;
use crate::exec;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("action '{id}' failed: {message}")]
    Action { id: String, message: String },
    #[error("manual rollback: {message}")]
    ManualRollback { message: String },
    #[error("expression error in '{action}': {message}")]
    Expression { action: String, message: String },
    #[error("internal error: {0}")]
    Internal(String),
    #[error("installation cancelled")]
    Cancelled,
}

impl From<RsisError> for EngineError {
    fn from(error: RsisError) -> Self {
        EngineError::Internal(error.message())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    Started {
        action: String,
        kind: String,
        detail: Option<String>,
    },
    Completed {
        action: String,
    },
    Failed {
        action: String,
        message: String,
    },
    Skipped {
        action: String,
    },
    Message {
        level: &'static str,
        text: String,
    },
    Progress {
        done: usize,
        total: usize,
    },
}

#[derive(Debug, Default)]
pub struct RunOutcome {
    pub completed: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

enum Signal {
    Completed,
    Returned,
}

pub struct Engine<'a> {
    context: InstallContext<'a>,
    transaction: Transaction,
    events: &'a mut dyn FnMut(EngineEvent),
    action_count: usize,
    done_count: usize,
    cancel: Option<Arc<AtomicBool>>,
}

const MAX_CALL_DEPTH: usize = 64;
const MAX_LOOP_ITERATIONS: u32 = 10_000;

impl<'a> Engine<'a> {
    pub fn new(
        context: InstallContext<'a>,
        transaction: Transaction,
        events: &'a mut dyn FnMut(EngineEvent),
    ) -> Self {
        Self {
            action_count: context.package.execution.len(),
            done_count: 0,
            cancel: None,
            context,
            transaction,
            events,
        }
    }

    pub fn set_cancel_flag(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = Some(cancel);
    }

    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
    }

    pub fn package(&self) -> &InstallPackage {
        self.context.package
    }

    pub fn context(&self) -> &InstallContext<'a> {
        &self.context
    }

    pub fn context_mut(&mut self) -> &mut InstallContext<'a> {
        &mut self.context
    }

    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    pub fn transaction_mut(&mut self) -> &mut Transaction {
        &mut self.transaction
    }

    pub fn take_lock_sessions(&self) -> Vec<Box<dyn rsis_platform::FileLockSession>> {
        self.context.take_lock_sessions()
    }

    pub fn environment_snapshots(&self) -> Vec<EnvironmentSnapshot> {
        self.context.environment_snapshots()
    }

    pub fn shared_files_added(&self) -> Vec<String> {
        self.context.shared_files_added()
    }

    /// Whether any file operation had to be scheduled for the next restart.
    pub fn restart_required(&self) -> bool {
        self.context.restart_required()
    }

    pub fn into_transaction(self) -> Transaction {
        self.transaction
    }

    pub fn commit(self) -> Result<(), RsisError> {
        self.transaction.commit()
    }

    pub fn run(&mut self) -> Result<RunOutcome, EngineError> {
        if let Some(registry) = self.context.backend.registry() {
            registry.set_view(self.context.package.install.registry_view);
        }
        let execution = self.context.package.execution.clone();
        let mut outcome = RunOutcome::default();
        match self.run_ids(&execution, 0)? {
            Signal::Completed | Signal::Returned => {}
        }
        outcome.completed = self.completed_ids();
        Ok(outcome)
    }

    fn completed_ids(&self) -> Vec<String> {
        self.transaction
            .records()
            .map(|records| {
                records
                    .into_iter()
                    .filter(|record| record.status == RecordStatus::Executed)
                    .map(|record| record.action_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn emit(&mut self, event: EngineEvent) {
        (self.events)(event);
    }

    fn run_ids(&mut self, ids: &[String], depth: usize) -> Result<Signal, EngineError> {
        let mut index = 0;
        while index < ids.len() {
            if self.cancelled() {
                return Err(EngineError::Cancelled);
            }
            let id = ids[index].clone();
            let Some(node) = self.context.package.actions.iter().find(|a| a.id == id) else {
                return Err(EngineError::Internal(format!(
                    "execution references unknown action '{id}'"
                )));
            };
            let node = node.clone();
            let signal = self.run_action(&node, depth)?;
            match signal {
                Signal::Returned => return Ok(Signal::Returned),
                Signal::Completed => {}
            }
            index += 1;
        }
        Ok(Signal::Completed)
    }

    fn run_action(
        &mut self,
        node: &rsis_ir::ActionNode,
        depth: usize,
    ) -> Result<Signal, EngineError> {
        if !node.platform.is_empty() && !node.platform.contains(&rsis_ir::Platform::current()) {
            return Ok(Signal::Completed);
        }
        if let Some(when) = &node.when {
            let value = self
                .context
                .eval(when)
                .map_err(|error| EngineError::Expression {
                    action: node.id.clone(),
                    message: error.to_string(),
                })?;
            match value {
                Value::Bool(false) => {
                    self.emit(EngineEvent::Skipped {
                        action: node.id.clone(),
                    });
                    return Ok(Signal::Completed);
                }
                Value::Bool(true) => {}
                other => {
                    return Err(EngineError::Expression {
                        action: node.id.clone(),
                        message: format!("'when' must be bool, got {}", other.kind_name()),
                    });
                }
            }
        }
        match &node.kind {
            ActionKind::Condition {
                expression,
                then_branch,
                else_branch,
            } => {
                let value =
                    self.context
                        .eval(expression)
                        .map_err(|error| EngineError::Expression {
                            action: node.id.clone(),
                            message: error.message(),
                        })?;
                let branch = if matches!(value, Value::Bool(true)) {
                    then_branch
                } else {
                    else_branch
                };
                self.run_ids(branch, depth)?;
                Ok(Signal::Completed)
            }
            ActionKind::Switch {
                expression,
                cases,
                default_branch,
            } => {
                let value =
                    self.context
                        .eval(expression)
                        .map_err(|error| EngineError::Expression {
                            action: node.id.clone(),
                            message: error.message(),
                        })?;
                let rendered = value.to_string();
                let branch = cases.get(&rendered).unwrap_or(default_branch);
                self.run_ids(branch, depth)?;
                Ok(Signal::Completed)
            }
            ActionKind::Foreach {
                items,
                item_var,
                steps,
            } => {
                let value = self
                    .context
                    .eval(items)
                    .map_err(|error| EngineError::Expression {
                        action: node.id.clone(),
                        message: error.message(),
                    })?;
                let Value::List(values) = value else {
                    return Err(EngineError::Expression {
                        action: node.id.clone(),
                        message: format!("foreach items must be list, got {}", value.kind_name()),
                    });
                };
                for item in values {
                    self.context
                        .variables
                        .set(format!("var.{item_var}"), item.clone());
                    let signal = self.run_ids(steps, depth)?;
                    match signal {
                        Signal::Returned => return Ok(Signal::Returned),
                        Signal::Completed => {}
                    }
                }
                Ok(Signal::Completed)
            }
            ActionKind::Loop {
                while_expr,
                steps,
                max_iterations,
            } => {
                if *max_iterations == 0 || *max_iterations > MAX_LOOP_ITERATIONS {
                    return Err(EngineError::Action {
                        id: node.id.clone(),
                        message: format!("loop max-iterations must be 1..={MAX_LOOP_ITERATIONS}"),
                    });
                }
                let mut iterations = 0u32;
                loop {
                    let value =
                        self.context
                            .eval(while_expr)
                            .map_err(|error| EngineError::Expression {
                                action: node.id.clone(),
                                message: error.message(),
                            })?;
                    if !matches!(value, Value::Bool(true)) {
                        break;
                    }
                    if iterations >= *max_iterations {
                        return Err(EngineError::Action {
                            id: node.id.clone(),
                            message: format!("loop exceeded max-iterations ({max_iterations})"),
                        });
                    }
                    iterations += 1;
                    let signal = self.run_ids(steps, depth)?;
                    match signal {
                        Signal::Returned => return Ok(Signal::Returned),
                        Signal::Completed => {}
                    }
                }
                Ok(Signal::Completed)
            }
            ActionKind::Call { function } => {
                if depth + 1 > MAX_CALL_DEPTH {
                    return Err(EngineError::Action {
                        id: node.id.clone(),
                        message: format!("call depth exceeded {MAX_CALL_DEPTH}"),
                    });
                }
                let target = function.clone();
                self.run_ids(&[target], depth + 1)?;
                Ok(Signal::Completed)
            }
            ActionKind::Return { .. } => Ok(Signal::Returned),
            ActionKind::ManualRollback { message } => Err(EngineError::ManualRollback {
                message: message.clone(),
            }),
            _ => self.run_leaf(node),
        }
    }

    fn run_leaf(&mut self, node: &rsis_ir::ActionNode) -> Result<Signal, EngineError> {
        let detail = match &node.kind {
            ActionKind::DeployFile { payload_id } => {
                self.context.payload.info(*payload_id).ok().map(|info| {
                    let target = self
                        .context
                        .interpolate_text(&info.target)
                        .unwrap_or_else(|_| info.target.clone());
                    std::path::PathBuf::from(target)
                        .join(&info.name)
                        .display()
                        .to_string()
                })
            }
            _ => None,
        };
        self.emit(EngineEvent::Started {
            action: node.id.clone(),
            kind: node.kind.type_name().to_string(),
            detail,
        });
        let mut attempt = 0;
        loop {
            match exec::execute(&mut self.context, node) {
                Ok(outcome) => {
                    self.record(node, RecordStatus::Executed, outcome.undo)?;
                    if let Some((name, value)) = outcome.output {
                        self.context.set_var(&name, value);
                    }
                    if let Some((level, text)) = outcome.message {
                        self.emit(EngineEvent::Message { level, text });
                    }
                    self.done_count += 1;
                    self.emit(EngineEvent::Progress {
                        done: self.done_count,
                        total: self.action_count,
                    });
                    self.emit(EngineEvent::Completed {
                        action: node.id.clone(),
                    });
                    return Ok(Signal::Completed);
                }
                Err(error) => {
                    if attempt < node.retries {
                        attempt += 1;
                        std::thread::sleep(std::time::Duration::from_millis(node.retry_delay_ms));
                        continue;
                    }
                    self.record(node, RecordStatus::Failed, UndoRecord::None)?;
                    self.emit(EngineEvent::Failed {
                        action: node.id.clone(),
                        message: error.message(),
                    });
                    match &node.on_error {
                        OnError::Continue => {
                            self.emit(EngineEvent::Message {
                                level: "warning",
                                text: format!("action '{}' failed, continuing", node.id),
                            });
                            return Ok(Signal::Completed);
                        }
                        OnError::Rollback => {
                            return Err(EngineError::ManualRollback {
                                message: error.message(),
                            });
                        }
                        OnError::Goto(target) => {
                            self.emit(EngineEvent::Message {
                                level: "warning",
                                text: format!("action '{}' failed, jumping to '{target}'", node.id),
                            });
                            let Some(target_node) = self
                                .context
                                .package
                                .actions
                                .iter()
                                .find(|action| action.id == *target)
                                .cloned()
                            else {
                                return Err(EngineError::Internal(format!(
                                    "on-error goto target '{target}' not found"
                                )));
                            };
                            return self.run_leaf(&target_node);
                        }
                        OnError::Abort => {
                            return Err(EngineError::Action {
                                id: node.id.clone(),
                                message: error.message(),
                            });
                        }
                    }
                }
            }
        }
    }

    fn record(
        &mut self,
        node: &rsis_ir::ActionNode,
        status: RecordStatus,
        undo: UndoRecord,
    ) -> Result<(), RsisError> {
        self.transaction
            .record(&node.id, node.kind.type_name(), status, undo)?;
        Ok(())
    }
}
