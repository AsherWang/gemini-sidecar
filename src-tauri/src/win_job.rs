use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// RAII wrapper around a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// When dropped, the Windows kernel immediately terminates every child and grandchild process
/// assigned to the job (`cmd.exe -> npm.cmd -> node.exe -> vite / esbuild / chromium`),
/// preventing orphaned processes from locking ports or project directories.
pub struct WinJobObject {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

unsafe impl Send for WinJobObject {}
unsafe impl Sync for WinJobObject {}

impl WinJobObject {
    pub fn new() -> Option<Self> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::JobObjects::{
                CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };

            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                windows_sys::Win32::Foundation::CloseHandle(handle);
                return None;
            }
            Some(Self { handle })
        }

        #[cfg(not(windows))]
        {
            Some(Self {})
        }
    }

    pub fn assign_pid(&self, pid: u32) -> bool {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
            };

            let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if proc_handle.is_null() {
                return false;
            }
            let ok = AssignProcessToJobObject(self.handle, proc_handle);
            CloseHandle(proc_handle);
            ok != 0
        }

        #[cfg(not(windows))]
        {
            let _ = pid;
            false
        }
    }
}

impl Drop for WinJobObject {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

/// Fallback explicit tree termination via `taskkill /T /F /PID <pid>` on Windows.
pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
    }
}

/// Win32 Named Mutex + Auto-Reset Event single-instance guard.
/// If another `gemini-sidecar.exe` is already running in the current user session,
/// signals the primary instance to wake and focus its main window, then returns `None`.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    mutex_handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    event_handle: windows_sys::Win32::Foundation::HANDLE,
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    pub fn try_acquire() -> Option<Self> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::{
                CloseHandle, GetLastError, ERROR_ALREADY_EXISTS,
            };
            use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent};

            let event_name: Vec<u16> = "Local\\GeminiSidecar_Focus_Event\0"
                .encode_utf16()
                .collect();
            let mutex_name: Vec<u16> = "Local\\GeminiSidecar_SingleInstance_Mutex\0"
                .encode_utf16()
                .collect();

            let event_handle = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
            let mutex_handle = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
            let last_err = GetLastError();

            if mutex_handle.is_null() {
                if !event_handle.is_null() {
                    CloseHandle(event_handle);
                }
                return Some(Self {
                    mutex_handle: std::ptr::null_mut(),
                    event_handle: std::ptr::null_mut(),
                });
            }

            if last_err == ERROR_ALREADY_EXISTS {
                if !event_handle.is_null() {
                    SetEvent(event_handle);
                    CloseHandle(event_handle);
                }
                CloseHandle(mutex_handle);
                return None;
            }

            Some(Self {
                mutex_handle,
                event_handle,
            })
        }

        #[cfg(not(windows))]
        {
            Some(Self {})
        }
    }

    pub fn spawn_focus_listener<F>(&self, on_focus_signal: F)
    where
        F: Fn() + Send + 'static,
    {
        #[cfg(windows)]
        {
            if self.event_handle.is_null() {
                return;
            }
            let raw_event = self.event_handle as isize;
            std::thread::spawn(move || unsafe {
                use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
                use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};

                let ev = raw_event as HANDLE;
                loop {
                    let res = WaitForSingleObject(ev, INFINITE);
                    if res == WAIT_OBJECT_0 {
                        on_focus_signal();
                    } else {
                        break;
                    }
                }
            });
        }
        #[cfg(not(windows))]
        {
            let _ = on_focus_signal;
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            if !self.event_handle.is_null() {
                CloseHandle(self.event_handle);
                self.event_handle = std::ptr::null_mut();
            }
            if !self.mutex_handle.is_null() {
                CloseHandle(self.mutex_handle);
                self.mutex_handle = std::ptr::null_mut();
            }
        }
    }
}
