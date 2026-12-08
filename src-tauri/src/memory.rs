//! Memory used by the app and the WebView2 processes it started.
//!
//! Figures are the private working set, the measure behind Task Manager's "Memory" column.
//! Windows only: on macOS the WebKit processes are not children of the app.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

/// Totals for one process tree, split by the session data folder each WebView2 browser uses.
#[derive(Debug, Default)]
pub struct MemorySample {
    /// The app itself plus the WebView2 processes drawing its own interface.
    pub app: Usage,
    /// Keyed by the folder name under `sessions/`.
    pub sessions: HashMap<String, Usage>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Usage {
    pub bytes: u64,
    pub processes: u32,
}

impl Usage {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.processes += 1;
    }
}

/// Reads the session folder from a WebView2 command line (`...\sessions\<folder>\EBWebView`).
fn session_folder(command_line: &str) -> Option<&str> {
    let (_, after_flag) = command_line.split_once("--user-data-dir=")?;
    let value = match after_flag.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => after_flag.split(" --").next()?,
    };
    let (_, after_sessions) = value.split_once("\\sessions\\")?;
    after_sessions.split('\\').next().filter(|s| !s.is_empty())
}

/// Samples `root_pid` and all of its descendants. `None` where this is not supported.
#[cfg(not(windows))]
pub fn sample(_root_pid: u32) -> Option<MemorySample> {
    None
}

#[cfg(windows)]
pub use windows_impl::sample;

#[cfg(windows)]
mod windows_impl {
    use std::collections::{HashMap, HashSet};
    use std::mem::{size_of, zeroed};

    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::{session_folder, MemorySample};

    struct Process(HANDLE);

    impl Drop for Process {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Process {
        fn open(pid: u32) -> Option<Self> {
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }

        fn created_at(&self) -> Option<u64> {
            let mut created: FILETIME = unsafe { zeroed() };
            let (mut exited, mut kernel, mut user) = (created, created, created);
            let ok = unsafe {
                GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user)
            };
            (ok != 0).then(|| {
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
            })
        }

        fn private_working_set(&self) -> Option<u64> {
            let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { zeroed() };
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
            let ok = unsafe {
                K32GetProcessMemoryInfo(
                    self.0,
                    (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2)
                        .cast::<PROCESS_MEMORY_COUNTERS>(),
                    size,
                )
            };
            (ok != 0).then_some(counters.PrivateWorkingSetSize as u64)
        }

        fn command_line(&self) -> Option<String> {
            // u64 storage keeps the leading UNICODE_STRING aligned; 64 KiB covers the longest line.
            let mut buffer = vec![0u64; 8_300];
            let mut written = 0u32;
            let status = unsafe {
                NtQueryInformationProcess(
                    self.0,
                    ProcessCommandLineInformation,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * size_of::<u64>()) as u32,
                    &mut written,
                )
            };
            if status < 0 {
                return None;
            }
            // SAFETY: on success the buffer starts with a UNICODE_STRING pointing into itself.
            unsafe {
                let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
                if text.Buffer.is_null() {
                    return None;
                }
                let chars = std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2);
                Some(String::from_utf16_lossy(chars))
            }
        }
    }

    fn children_by_parent() -> Option<HashMap<u32, Vec<u32>>> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = Process(snapshot);
        let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        while more != 0 {
            children
                .entry(entry.th32ParentProcessID)
                .or_default()
                .push(entry.th32ProcessID);
            more = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        Some(children)
    }

    pub fn sample(root_pid: u32) -> Option<MemorySample> {
        let children = children_by_parent()?;
        let root = Process::open(root_pid)?;
        let root_created = root.created_at()?;

        let mut result = MemorySample::default();
        result.app.add(root.private_working_set()?);

        let mut seen = HashSet::from([root_pid]);
        // (pid, parent's creation time, session folder inherited from the browser process)
        let mut pending: Vec<(u32, u64, Option<String>)> = children
            .get(&root_pid)
            .into_iter()
            .flatten()
            .map(|&pid| (pid, root_created, None))
            .collect();

        while let Some((pid, parent_created, inherited)) = pending.pop() {
            if !seen.insert(pid) {
                continue;
            }
            // A process can exit between the snapshot and here.
            let Some(process) = Process::open(pid) else {
                continue;
            };
            let Some(created) = process.created_at() else {
                continue;
            };
            // Windows reuses process ids, so an older process is not really a child.
            if created < parent_created {
                continue;
            }
            let Some(bytes) = process.private_working_set() else {
                continue;
            };
            let folder = inherited.or_else(|| {
                process
                    .command_line()
                    .as_deref()
                    .and_then(session_folder)
                    .map(str::to_owned)
            });
            match &folder {
                Some(name) => result.sessions.entry(name.clone()).or_default().add(bytes),
                None => result.app.add(bytes),
            }
            for &child in children.get(&pid).into_iter().flatten() {
                pending.push((child, created, folder.clone()));
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_session_folder_from_command_line() {
        let quoted = r#"msedgewebview2.exe --embedded-browser-webview=1 --user-data-dir="C:\Users\A B\AppData\Roaming\app\sessions\ab12-cd\EBWebView" --lang=en"#;
        assert_eq!(session_folder(quoted), Some("ab12-cd"));
        let bare = r"msedgewebview2.exe --user-data-dir=C:\data\sessions\work\EBWebView --lang=en";
        assert_eq!(session_folder(bare), Some("work"));
        let shell = r#"msedgewebview2.exe --user-data-dir="C:\data\com.example.app\EBWebView""#;
        assert_eq!(session_folder(shell), None);
        assert_eq!(session_folder("sitesangam.exe"), None);
    }

    #[cfg(windows)]
    #[test]
    fn samples_a_child_process_and_its_session() {
        let marker = r"--user-data-dir=C:\x\sessions\probe\EBWebView";
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 4 127.0.0.1 >nul & rem", marker])
            .spawn()
            .expect("spawn probe process");
        let result = sample(std::process::id()).expect("sample own process tree");
        let _ = child.kill();
        let _ = child.wait();

        assert!(result.app.bytes > 0);
        let probe = result.sessions.get("probe").expect("probe session found");
        assert!(probe.processes >= 1 && probe.bytes > 0);
    }
}
