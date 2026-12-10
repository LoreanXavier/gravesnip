//! Single instance: a named mutex decides who is resident, a named pipe
//! carries the arguments of every later launch to the resident process.
//!
//! A second launch only connects, writes one JSON line and exits, so it
//! costs a process start and nothing else.

use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::*;

pub struct InstanceLock(HANDLE);

// The mutex handle is only closed on drop.
unsafe impl Send for InstanceLock {}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn session_id() -> u32 {
    let mut s = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
    }
    s
}

/// Test hook: `GRAVESNIP_INSTANCE=<name>` runs a separate resident (for
/// tests on a hidden desktop next to a real one).
fn test_suffix() -> String {
    std::env::var("GRAVESNIP_INSTANCE")
        .map(|s| format!(".{s}"))
        .unwrap_or_default()
}

pub fn mutex_name() -> HSTRING {
    // Local\ is already per session; the version suffix lets a future
    // incompatible protocol run side by side during an update.
    HSTRING::from(format!("Local\\gravesnip.resident.v1{}", test_suffix()))
}

/// Held by a running `--install` / `--uninstall`.
pub fn setup_mutex_name() -> HSTRING {
    HSTRING::from(format!("Local\\gravesnip.setup.v1{}", test_suffix()))
}

/// A setup (install, update or uninstall) holds or waits for its mutex.
/// While it runs, the install folder's `.new` and `.old<n>` files are its
/// rollback copies and must not be cleaned up.
pub fn setup_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &setup_mutex_name()) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}
pub fn pipe_name() -> HSTRING {
    HSTRING::from(format!(
        "\\\\.\\pipe\\gravesnip.v1.{}{}",
        session_id(),
        test_suffix()
    ))
}

/// Whether a resident holds the mutex. Only opens it: unlike
/// `try_acquire`, this never creates it, so a resident that is starting
/// right now is not turned away.
pub fn resident_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &mutex_name()) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Returns the lock if we are the first instance in this session.
pub fn try_acquire() -> Option<InstanceLock> {
    unsafe {
        let h = CreateMutexW(None, true, &mutex_name()).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(InstanceLock(h))
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct Forwarded {
    pub args: Vec<String>,
    pub cwd: String,
    /// Tick count at launch, used for latency measurements.
    pub t0: u64,
}

/// Connects to the resident's pipe. Retries for up to `wait_ms` because
/// the resident may still be creating its first pipe instance.
fn connect(wait_ms: u64) -> windows::core::Result<HANDLE> {
    let name = pipe_name();
    let deadline = unsafe { GetTickCount64() } + wait_ms;
    loop {
        let h = unsafe {
            CreateFileW(
                &name,
                FILE_GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match h {
            Ok(h) => return Ok(h),
            Err(e) => {
                if unsafe { GetTickCount64() } > deadline {
                    return Err(e);
                }
                unsafe {
                    let _ = WaitNamedPipeW(&name, 50);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}

fn send(h: HANDLE, msg: &Forwarded) -> windows::core::Result<()> {
    send_with(h, msg, true)
}

/// Writes one message and closes the pipe. `flush` waits until the
/// resident has read it, which never ends if the resident is frozen; the
/// bytes stay readable after we close either way (the server's inbound
/// buffer is 64 KB, far more than one message).
fn send_with(h: HANDLE, msg: &Forwarded, flush: bool) -> windows::core::Result<()> {
    let data = serde_json::to_vec(msg).unwrap_or_default();
    let mut written = 0u32;
    let r = unsafe { WriteFile(h, Some(&data), Some(&mut written), None) };
    unsafe {
        if flush {
            let _ = FlushFileBuffers(h);
        }
        let _ = CloseHandle(h);
    }
    r
}

/// Sends our arguments to the resident process.
pub fn forward(msg: &Forwarded) -> windows::core::Result<()> {
    send(connect(3000)?, msg)
}

/// Set by a resident that refuses `--quit --unless-busy` (a recording or
/// unsaved work is open). Same suffix as the mutex, so a test run never
/// sees the user's resident and the other way round.
pub fn busy_event_name() -> HSTRING {
    HSTRING::from(format!("Local\\gravesnip.busy.v1{}", test_suffix()))
}

/// Tells a waiting setup that this resident will not quit now.
pub fn signal_busy() {
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &busy_event_name()) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Quit {
    /// No resident in this session (for this instance name).
    NotRunning,
    /// The resident process has exited (not only released its mutex).
    Exited,
    /// It answered that a recording or unsaved work is open.
    Busy,
    /// It did not exit in time.
    TimedOut,
}

/// Asks the resident to quit and waits until its process is gone, so
/// every file it had open or mapped (the exe, resources.pri) is free.
/// `--unless-busy` lets a current resident refuse while recording or with
/// unsaved work; residents from before this change ignore that word and
/// quit right away, as they always did.
///
/// Bounded by `timeout_ms` (plus up to 3 s to connect) even when the
/// resident is frozen: the message is not flushed.
pub fn quit_resident(timeout_ms: u32) -> Quit {
    if !resident_running() {
        return Quit::NotRunning;
    }
    let Ok(pipe) = connect(3000) else {
        // The mutex is held but nobody serves the pipe: wait for the mutex.
        return wait_for_mutex(timeout_ms);
    };
    let mut pid = 0u32;
    let process = unsafe {
        GetNamedPipeServerProcessId(pipe, &mut pid)
            .ok()
            .and_then(|_| {
                OpenProcess(
                    PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    pid,
                )
                .ok()
            })
    };
    let busy = unsafe { CreateEventW(None, true, false, &busy_event_name()).ok() };
    if let Some(b) = busy {
        unsafe {
            let _ = ResetEvent(b);
        }
    }
    let sent = send_with(
        pipe,
        &Forwarded {
            args: vec!["--quit".into(), "--unless-busy".into()],
            cwd: String::new(),
            t0: 0,
        },
        false,
    );
    let r = match (sent, process) {
        (Err(_), _) => Quit::TimedOut,
        (Ok(()), Some(p)) => {
            let mut hs = vec![p];
            hs.extend(busy);
            match unsafe { WaitForMultipleObjects(&hs, false, timeout_ms) } {
                WAIT_OBJECT_0 => Quit::Exited,
                w if busy.is_some() && w.0 == WAIT_OBJECT_0.0 + 1 => Quit::Busy,
                _ => Quit::TimedOut,
            }
        }
        (Ok(()), None) => wait_for_mutex(timeout_ms),
    };
    unsafe {
        if let Some(p) = process {
            let _ = CloseHandle(p);
        }
        if let Some(b) = busy {
            let _ = CloseHandle(b);
        }
    }
    r
}

fn wait_for_mutex(timeout_ms: u32) -> Quit {
    let end = unsafe { GetTickCount64() } + timeout_ms as u64;
    loop {
        if !resident_running() {
            return Quit::Exited;
        }
        if unsafe { GetTickCount64() } > end {
            return Quit::TimedOut;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Runs the pipe server on its own thread. `on_message` is called on that
/// thread for every complete message.
pub fn serve(on_message: impl Fn(Forwarded) + Send + 'static) {
    std::thread::Builder::new()
        .name("gravesnip pipe".into())
        .spawn(move || {
            let name = pipe_name();
            loop {
                let h = unsafe {
                    CreateNamedPipeW(
                        &name,
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE
                            | PIPE_READMODE_BYTE
                            | PIPE_WAIT
                            | PIPE_REJECT_REMOTE_CLIENTS,
                        PIPE_UNLIMITED_INSTANCES,
                        0,
                        64 * 1024,
                        0,
                        None,
                    )
                };
                if h == INVALID_HANDLE_VALUE {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                let connected = unsafe { ConnectNamedPipe(h, None) }.is_ok()
                    || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                if connected {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let mut n = 0u32;
                        let ok = unsafe { ReadFile(h, Some(&mut chunk), Some(&mut n), None) };
                        if ok.is_err() || n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n as usize]);
                        if buf.len() > 1 << 20 {
                            break;
                        }
                    }
                    if let Ok(m) = serde_json::from_slice::<Forwarded>(&buf) {
                        on_message(m);
                    }
                }
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                    let _ = CloseHandle(h);
                }
            }
        })
        .expect("pipe thread");
}
