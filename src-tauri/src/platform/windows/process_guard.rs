use crate::utils::error::{AppError, AppResult};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_ALL_ACCESS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

/// Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Guarantees the managed Mihomo child process is immediately terminated by the Windows kernel
/// if Vectra exits unexpectedly or crashes, preventing orphan proxy processes.
pub struct ProcessJobGuard {
    handle: HANDLE,
}

// HANDLE is an opaque OS kernel handle safe to move across threads when guarded by a Mutex.
unsafe impl Send for ProcessJobGuard {}
unsafe impl Sync for ProcessJobGuard {}

impl ProcessJobGuard {
    pub fn create_and_assign(pid: u32) -> AppResult<Self> {
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(AppError::new(
                "JOB_OBJECT_CREATE_FAILED",
                "创建 Windows 进程托管对象失败",
            ));
        }

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        let ok = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            unsafe { CloseHandle(job) };
            return Err(AppError::new(
                "JOB_OBJECT_CONFIG_FAILED",
                "配置 Windows 进程防孤儿策略失败",
            ));
        }

        let proc_handle = unsafe { OpenProcess(PROCESS_ALL_ACCESS, 0, pid) };
        if proc_handle.is_null() {
            unsafe { CloseHandle(job) };
            return Err(AppError::new(
                "PROCESS_OPEN_FAILED",
                "无法将代理内核进程绑定至托管作业对象",
            ));
        }

        let assigned = unsafe { AssignProcessToJobObject(job, proc_handle) };
        unsafe { CloseHandle(proc_handle) };
        if assigned == 0 {
            unsafe { CloseHandle(job) };
            return Err(AppError::new(
                "JOB_OBJECT_ASSIGN_FAILED",
                "绑定代理内核至 Windows 作业对象失败",
            ));
        }

        Ok(Self { handle: job })
    }
}

impl Drop for ProcessJobGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}

/// Safely checks if `pid` is still running AND its exact executable path matches `expected_exe`.
/// Only terminates the process on an exact path match so Vectra NEVER kills unrelated apps
/// or another user-installed Mihomo instance.
pub fn terminate_if_exact_exe(pid: u32, expected_exe: &Path) -> bool {
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return false;
    }

    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    let mut terminated = false;

    if ok != 0 && len > 0 {
        let running_path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
        if paths_match_case_insensitive(&running_path, expected_exe) {
            let term = unsafe { TerminateProcess(handle, 1) };
            terminated = term != 0;
        }
    }

    unsafe { CloseHandle(handle) };
    terminated
}

fn paths_match_case_insensitive(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let canonical = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let s = canonical.to_string_lossy().to_ascii_lowercase();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    };
    norm(a) == norm(b)
}
