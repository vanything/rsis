use std::path::PathBuf;

use rsis_ir::RsisError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessLaunch {
    pub exe: PathBuf,
    pub arguments: String,
    pub working_dir: Option<PathBuf>,
    pub wait: bool,
    pub timeout_ms: Option<u64>,
}

pub trait ProcessManager {
    fn start(&self, launch: &ProcessLaunch) -> Result<i64, RsisError>;

    /// Starts a child that shares this process's console, so its console
    /// output reaches the same terminal. Without a console the child runs
    /// without a window, exactly like `start`.
    fn start_attached(&self, launch: &ProcessLaunch) -> Result<i64, RsisError> {
        self.start(launch)
    }

    fn pids_by_image_name(&self, image_name: &str) -> Result<Vec<u32>, RsisError>;

    fn stop_by_image_name(
        &self,
        image_name: &str,
        timeout_ms: u64,
        force: bool,
    ) -> Result<(), RsisError>;

    fn wait_for_exit(&self, image_name: &str, timeout_ms: Option<u64>) -> Result<(), RsisError>;

    fn stop_by_pid(&self, _pid: u32, _timeout_ms: u64, _force: bool) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "process.stop by pid is not implemented on this platform".to_string(),
        ))
    }

    fn start_elevated(&self, _launch: &ProcessLaunch) -> Result<i64, RsisError> {
        Err(RsisError::NotImplemented(
            "elevated process start is not implemented on this platform".to_string(),
        ))
    }
}
