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

pub fn pipe_name() -> HSTRING {
    HSTRING::from(format!(
        "\\\\.\\pipe\\gravesnip.v1.{}{}",
        session_id(),
        test_suffix()
    ))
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

/// Sends our arguments to the resident process. Retries for a short time
/// because the resident may still be creating its first pipe instance.
pub fn forward(msg: &Forwarded) -> windows::core::Result<()> {
    let data = serde_json::to_vec(msg).unwrap_or_default();
    let name = pipe_name();
    let deadline = unsafe { GetTickCount64() } + 3000;
    loop {
        let h = unsafe {
            CreateFileW(
                &name,
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match h {
            Ok(h) => {
                let mut written = 0u32;
                let r = unsafe { WriteFile(h, Some(&data), Some(&mut written), None) };
                unsafe {
                    let _ = FlushFileBuffers(h);
                    let _ = CloseHandle(h);
                }
                return r;
            }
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
