use crate::database::runtime_state_repo::{
    clear_last_core_process, load_last_core_process, save_last_core_process, PersistedCoreProcess,
};
use crate::database::{DataPaths, Database};
use crate::proxy::installer::probe_core_version;
use crate::utils::error::{AppError, AppResult};
use crate::utils::redact::redact_sensitive_text;
use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;

#[cfg(target_os = "windows")]
use crate::platform::windows::process_guard::{terminate_if_exact_exe, ProcessJobGuard};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_LOG_LINES: usize = 800;
const MAX_STDERR_FILE_BYTES: u64 = 2 * 1024 * 1024; // 2 MB auto-rotation cap

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreLogLine {
    pub id: String,
    pub timestamp: String,
    pub level: String,
    pub source: String,
    pub message: String,
}

struct RunningChild {
    pid: u32,
    child: Child,
    #[cfg(target_os = "windows")]
    _job_guard: Option<ProcessJobGuard>,
    last_runtime_yaml: PathBuf,
}

pub type CrashCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type LogCallback = Arc<dyn Fn(CoreLogLine) + Send + Sync>;

/// Manages the lifecycle of Vectra's independent Mihomo child process.
/// Guarantees duplicate-start protection, zero orphan processes via Windows Job Object,
/// redacted stdout/stderr capture, and safe stale-process cleanup restricted strictly to
/// Vectra's own core executable path.
pub struct MihomoProcessManager {
    db: Arc<Database>,
    paths: DataPaths,
    running: AsyncMutex<Option<RunningChild>>,
    logs: Arc<Mutex<VecDeque<CoreLogLine>>>,
    last_fatal_line: Arc<Mutex<Option<String>>>,
    log_seq: Arc<std::sync::atomic::AtomicU64>,
    on_log: Mutex<Option<LogCallback>>,
}

impl MihomoProcessManager {
    pub fn new(db: Arc<Database>, paths: DataPaths) -> Self {
        Self {
            db,
            paths,
            running: AsyncMutex::new(None),
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES))),
            last_fatal_line: Arc::new(Mutex::new(None)),
            log_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            on_log: Mutex::new(None),
        }
    }

    pub fn set_log_callback(&self, cb: LogCallback) {
        if let Ok(mut guard) = self.on_log.lock() {
            *guard = Some(cb);
        }
    }

    /// On app startup, inspects `runtime_state.last_core_process` and terminates ONLY if the
    /// exact running executable matches Vectra's own `core/mihomo.exe`. Never touches other apps.
    pub fn cleanup_stale_process(&self) -> bool {
        let Ok(Some(stale)) = load_last_core_process(&self.db) else {
            return false;
        };

        let expected = self.paths.core_exe_path();
        #[cfg(target_os = "windows")]
        let killed = terminate_if_exact_exe(stale.pid, &expected);
        #[cfg(not(target_os = "windows"))]
        let killed = false;

        let _ = clear_last_core_process(&self.db);
        if killed {
            self.push_log(
                "warning",
                format!("已安全清理上次异常退出遗留的 Vectra 代理内核进程 (PID {})", stale.pid),
            );
        }
        killed
    }

    pub async fn start(
        &self,
        runtime_yaml: &Path,
        on_unexpected_exit: Option<CrashCallback>,
    ) -> AppResult<u32> {
        let mut guard = self.running.lock().await;

        // Prevent duplicate start if already running
        if let Some(existing) = guard.as_mut() {
            if existing.child.try_wait().ok().flatten().is_none() {
                return Err(AppError::new(
                    "CORE_ALREADY_RUNNING",
                    "代理内核已在运行中，无需重复启动",
                ));
            }
            // Previous child already exited; clear stale handle
            *guard = None;
            let _ = clear_last_core_process(&self.db);
        }

        let core_exe = self.paths.core_exe_path();
        if !core_exe.exists() {
            return Err(AppError::new(
                "CORE_NOT_INSTALLED",
                "尚未安装 Mihomo 代理内核，请先在「设置 → 内核设置」中下载或导入内核",
            ));
        }

        let mut cmd = Command::new(&core_exe);
        cmd.current_dir(&self.paths.runtime_dir)
            .arg("-d")
            .arg(&self.paths.runtime_dir)
            .arg("-f")
            .arg(runtime_yaml)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| {
            AppError::with_detail("CORE_SPAWN_FAILED", "启动 Mihomo 代理内核进程失败", e.to_string())
        })?;

        let pid = child.id().ok_or_else(|| {
            AppError::new("CORE_NO_PID", "代理内核启动后未能获取进程标识 (PID)")
        })?;

        // Attach to Windows Job Object for kernel-enforced orphan protection
        #[cfg(target_os = "windows")]
        let job_guard = match ProcessJobGuard::create_and_assign(pid) {
            Ok(j) => Some(j),
            Err(err) => {
                self.push_log("warning", format!("未能附加 Windows 进程作业守卫：{}", err.message));
                None
            }
        };

        // Persist Vectra-owned PID + exe path for safe stale cleanup across crashes
        let _ = save_last_core_process(
            &self.db,
            &PersistedCoreProcess {
                pid,
                exe_path: core_exe.to_string_lossy().to_string(),
                started_at: chrono::Utc::now().timestamp_millis(),
            },
        );

        // Clear previous fatal header before launching a fresh core process
        if let Ok(mut f) = self.last_fatal_line.lock() {
            *f = None;
        }

        // Spawn stdout & stderr capture tasks (redacted!)
        if let Some(stdout) = child.stdout.take() {
            self.spawn_stream_reader(stdout, "info", false);
        }
        if let Some(stderr) = child.stderr.take() {
            self.spawn_stream_reader(stderr, "error", true);
        }

        // Wait briefly to catch immediate launch crashes (e.g., bad config / bind error)
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        if let Ok(Some(exit_status)) = child.try_wait() {
            let _ = clear_last_core_process(&self.db);
            let recent = self.recent_error_summary();
            return Err(AppError::with_detail(
                "CORE_EXITED_EARLY",
                format!("代理内核启动后立即退出（退出码 {:?}）", exit_status.code()),
                recent,
            ));
        }

        self.push_log("info", format!("Mihomo 代理内核已启动 (PID {pid})"));

        *guard = Some(RunningChild {
            pid,
            child,
            #[cfg(target_os = "windows")]
            _job_guard: job_guard,
            last_runtime_yaml: runtime_yaml.to_path_buf(),
        });

        // If caller wants crash notifications, polling child exit via `check_alive` is handled
        // cleanly by the ProxyCore health watcher (avoids taking ownership of Child).
        let _ = on_unexpected_exit;
        Ok(pid)
    }

    /// Checks whether the managed child process is still running.
    /// Returns `Some(exit_code)` if the process has unexpectedly exited.
    pub async fn poll_exit(&self) -> Option<Option<i32>> {
        let mut guard = self.running.lock().await;
        let running = guard.as_mut()?;
        match running.child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code();
                let pid = running.pid;
                *guard = None;
                let _ = clear_last_core_process(&self.db);
                self.push_log(
                    "error",
                    format!("检测到代理内核 (PID {pid}) 意外退出，退出码：{code:?}"),
                );
                Some(code)
            }
            _ => None,
        }
    }

    pub async fn stop(&self) -> AppResult<()> {
        let mut guard = self.running.lock().await;
        if let Some(mut running) = guard.take() {
            let pid = running.pid;
            let _ = running.child.kill().await;
            let _ = running.child.wait().await;
            let _ = clear_last_core_process(&self.db);
            self.push_log("info", format!("Mihomo 代理内核已安全停止 (PID {pid})"));
        } else {
            let _ = clear_last_core_process(&self.db);
        }
        Ok(())
    }

    /// Synchronous emergency cleanup invoked on application exit.
    pub fn stop_blocking(&self) {
        if let Ok(mut guard) = self.running.try_lock() {
            if let Some(mut running) = guard.take() {
                let pid = running.pid;
                let _ = running.child.start_kill();
                #[cfg(target_os = "windows")]
                {
                    let expected = self.paths.core_exe_path();
                    let _ = terminate_if_exact_exe(pid, &expected);
                }
            }
        }
        let _ = clear_last_core_process(&self.db);
    }

    pub async fn restart(&self, runtime_yaml: Option<&Path>) -> AppResult<u32> {
        let target_yaml = {
            let guard = self.running.lock().await;
            match runtime_yaml {
                Some(p) => p.to_path_buf(),
                None => guard
                    .as_ref()
                    .map(|r| r.last_runtime_yaml.clone())
                    .unwrap_or_else(|| self.paths.runtime_dir.join("runtime.yaml")),
            }
        };
        self.stop().await?;
        self.start(&target_yaml, None).await
    }

    pub async fn is_running(&self) -> bool {
        let mut guard = self.running.lock().await;
        if let Some(running) = guard.as_mut() {
            match running.child.try_wait() {
                Ok(None) => true,
                _ => {
                    *guard = None;
                    let _ = clear_last_core_process(&self.db);
                    false
                }
            }
        } else {
            false
        }
    }

    pub async fn get_pid(&self) -> Option<u32> {
        let mut guard = self.running.lock().await;
        if let Some(running) = guard.as_mut() {
            if running.child.try_wait().ok().flatten().is_none() {
                return Some(running.pid);
            }
            *guard = None;
            let _ = clear_last_core_process(&self.db);
        }
        None
    }

    pub fn get_version(&self) -> AppResult<String> {
        probe_core_version(&self.paths.core_exe_path())
    }

    pub fn get_logs(&self) -> Vec<CoreLogLine> {
        self.logs
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logs(&self) {
        if let Ok(mut q) = self.logs.lock() {
            q.clear();
        }
    }

    pub fn last_fatal_summary(&self) -> Option<String> {
        self.last_fatal_line.lock().ok().and_then(|g| g.clone())
    }

    fn recent_error_summary(&self) -> String {
        self.logs
            .lock()
            .map(|q| {
                q.iter()
                    .rev()
                    .take(5)
                    .map(|l| l.message.clone())
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .unwrap_or_default()
    }

    fn push_log(&self, level: &str, raw_msg: String) {
        let clean = redact_sensitive_text(&raw_msg);
        let seq = self
            .log_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entry = CoreLogLine {
            id: format!("core-{seq}"),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            level: level.to_string(),
            source: "core".to_string(),
            message: clean,
        };
        if let Ok(mut q) = self.logs.lock() {
            if q.len() >= MAX_LOG_LINES {
                q.pop_front();
            }
            q.push_back(entry.clone());
        }
        if let Ok(cb_guard) = self.on_log.lock() {
            if let Some(cb) = cb_guard.as_ref() {
                cb(entry);
            }
        }
    }

    fn spawn_stream_reader<R>(&self, reader: R, default_level: &'static str, is_stderr: bool)
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        let logs = Arc::clone(&self.logs);
        let last_fatal = Arc::clone(&self.last_fatal_line);
        let log_seq = Arc::clone(&self.log_seq);
        let on_log = self.on_log.lock().ok().and_then(|g| g.clone());
        let stderr_log_path = self.paths.logs_dir.join("core-stderr.log");

        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let level = detect_mihomo_log_level(trimmed, default_level);
                let clean = redact_sensitive_text(trimmed);

                if is_stderr {
                    // Preserve the very first Go panic / fatal error header before stack traces scroll it away
                    if is_fatal_header_line(&clean) {
                        if let Ok(mut f) = last_fatal.lock() {
                            if f.is_none() {
                                *f = Some(clean.clone());
                            }
                        }
                    }
                    append_rotated_stderr_line(&stderr_log_path, &clean);
                }

                let seq = log_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let entry = CoreLogLine {
                    id: format!("core-{seq}"),
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    level: level.to_string(),
                    source: "core".to_string(),
                    message: clean,
                };
                if let Ok(mut q) = logs.lock() {
                    if q.len() >= MAX_LOG_LINES {
                        q.pop_front();
                    }
                    q.push_back(entry.clone());
                }
                if let Some(cb) = on_log.as_ref() {
                    cb(entry);
                }
            }
        });
    }
}

fn is_fatal_header_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("panic:")
        || lower.starts_with("fatal error:")
        || lower.starts_with("runtime:")
        || lower.starts_with("exception ")
        || lower.contains("unexpected fault address")
}

fn append_rotated_stderr_line(path: &Path, clean_line: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() >= MAX_STDERR_FILE_BYTES {
            let backup = path.with_extension("log.1");
            let _ = std::fs::remove_file(&backup);
            let _ = std::fs::rename(path, &backup);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(file, "[{ts}] {clean_line}");
    }
}

fn detect_mihomo_log_level<'a>(line: &str, default_level: &'a str) -> &'a str {
    let lower = line.to_ascii_lowercase();
    if lower.contains("level=error") || lower.contains("level=fatal") {
        "error"
    } else if lower.contains("level=warning") || lower.contains("level=warn") {
        "warning"
    } else if lower.contains("level=debug") {
        "debug"
    } else if lower.contains("level=info") {
        "info"
    } else {
        default_level
    }
}
