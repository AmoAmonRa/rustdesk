use hbb_common::{
    anyhow::{bail, Context},
    ResultType,
};
use std::{
    collections::HashSet,
    mem::{size_of, ManuallyDrop},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    core::{implement, Interface, Ref, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0},
        Media::Audio::*,
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
                BLOB, CLSCTX_ALL, COINIT_MULTITHREADED,
            },
            Diagnostics::ToolHelp::*,
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcessId, GetProcessTimes, OpenProcess, WaitForSingleObject,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
            Variant::VT_BLOB,
        },
    },
};

pub const PREFIX: &str = "Application: ";

pub fn supported() -> bool {
    base::platform::windows::is_windows_version_or_greater(10, 0, 20348, 0, 0)
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if let Err(error) = unsafe { CloseHandle(self.0) } {
            hbb_common::log::warn!("Failed to close application audio handle: {error}");
        }
    }
}

fn creation_time(handle: HANDLE) -> ResultType<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe {
        GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)?;
    }
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

pub fn sources() -> ResultType<Vec<String>> {
    if !supported() {
        return Ok(Vec::new());
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Com;
        let audio_processes = audio_session_processes()?;
        let mut session = 0;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut session)?;
        let snapshot = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as _,
            ..Default::default()
        };
        Process32FirstW(snapshot.0, &mut entry)?;
        let mut out = Vec::new();
        loop {
            let mut process_session = 0;
            if audio_processes.contains(&entry.th32ProcessID)
                && ProcessIdToSessionId(entry.th32ProcessID, &mut process_session).is_ok()
                && process_session == session
                && entry.th32ProcessID != GetCurrentProcessId()
            {
                // Protected processes cannot be selected; they are expected to reject OpenProcess.
                if let Ok(raw) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ProcessID,
                ) {
                    let handle = Handle(raw);
                    if let Ok(created) = creation_time(handle.0) {
                        let end = entry
                            .szExeFile
                            .iter()
                            .position(|c| *c == 0)
                            .unwrap_or(entry.szExeFile.len());
                        let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                        out.push(format!(
                            "{PREFIX}{name} [{}:{created}]",
                            entry.th32ProcessID
                        ));
                    }
                }
            }
            match Process32NextW(snapshot.0, &mut entry) {
                Ok(()) => {}
                Err(error)
                    if error.code()
                        == windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() =>
                {
                    break
                }
                Err(error) => return Err(error.into()),
            }
        }
        out.sort_unstable();
        Ok(out)
    }
}

unsafe fn audio_session_processes() -> ResultType<HashSet<u32>> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    let mut processes = HashSet::new();
    for device_index in 0..devices.GetCount()? {
        let result = (|| -> windows::core::Result<()> {
            let device = devices.Item(device_index)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for session_index in 0..sessions.GetCount()? {
                let result = (|| -> windows::core::Result<()> {
                    let control = sessions.GetSession(session_index)?;
                    // Keep paused apps selectable; expired sessions and system sounds are not apps.
                    if control.GetState()? != AudioSessionStateExpired {
                        let control: IAudioSessionControl2 = control.cast()?;
                        let pid = control.GetProcessId()?;
                        if pid != 0 {
                            processes.insert(pid);
                        }
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    hbb_common::log::trace!(
                        "Audio session disappeared while listing sources: {error}"
                    );
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            hbb_common::log::trace!("Audio output unavailable while listing sources: {error}");
        }
    }
    Ok(processes)
}

fn target(source: &str) -> ResultType<(u32, u64)> {
    let identity = source
        .strip_prefix(PREFIX)
        .and_then(|s| s.rsplit_once(" ["))
        .and_then(|(_, s)| s.strip_suffix(']'))
        .and_then(|s| s.split_once(':'))
        .context("Invalid application audio source")?;
    let pid: u32 = identity.0.parse()?;
    if pid == 0 {
        bail!("Invalid application process ID");
    }
    Ok((pid, identity.1.parse()?))
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion {
    ready: mpsc::SyncSender<()>,
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        // A timed-out caller can already have dropped the receiver.
        let _ = self.ready.try_send(());
        Ok(())
    }
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

unsafe fn activate(pid: u32) -> ResultType<IAudioClient> {
    let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    });
    // The callback keeps the blob alive even if activation times out. It is not COM-allocated.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as _,
                        pBlobData: &mut *params as *mut _ as *mut u8,
                    },
                },
                ..Default::default()
            }),
        },
    });
    let (tx, rx) = mpsc::sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Completion {
        ready: tx,
        _params: params,
    }
    .into();
    let mut raw_operation = std::ptr::null_mut();
    activation_function()?(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        &*variant,
        handler.as_raw(),
        &mut raw_operation,
    )
    .ok()?;
    let operation = IActivateAudioInterfaceAsyncOperation::from_raw(raw_operation);
    rx.recv_timeout(Duration::from_secs(5))
        .context("Application audio activation timed out")?;
    let mut result = HRESULT(0);
    let mut interface = None;
    operation.GetActivateResult(&mut result, &mut interface)?;
    result.ok()?;
    Ok(interface
        .context("Application audio activation returned no interface")?
        .cast()?)
}

type Activate = unsafe extern "system" fn(
    PCWSTR,
    *const GUID,
    *const PROPVARIANT,
    *mut std::ffi::c_void,
    *mut *mut std::ffi::c_void,
) -> HRESULT;

fn activation_function() -> ResultType<Activate> {
    use winapi::um::libloaderapi::{
        FreeLibrary, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    static FUNCTION: OnceLock<Result<usize, String>> = OnceLock::new();
    // Keep the successful library reference for the process lifetime: callbacks can outlive activation.
    // Resolving dynamically preserves startup on Windows 7, which lacks this export.
    let address = FUNCTION.get_or_init(|| unsafe {
        let name: Vec<u16> = "mmdevapi.dll\0".encode_utf16().collect();
        let module = LoadLibraryExW(
            name.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let function = GetProcAddress(module, b"ActivateAudioInterfaceAsync\0".as_ptr().cast());
        if function.is_null() {
            let error = std::io::Error::last_os_error().to_string();
            FreeLibrary(module);
            return Err(error);
        }
        Ok(function as usize)
    });
    match address {
        Ok(address) => Ok(unsafe { std::mem::transmute::<usize, Activate>(*address) }),
        Err(error) => bail!("Application audio API is unavailable: {error}"),
    }
}

pub struct Capture {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                hbb_common::log::error!("Application audio worker panicked");
            }
        }
    }
}

impl Capture {
    pub fn start(
        source: &str,
        mut samples: impl FnMut(&[f32]) + Send + 'static,
        error: impl FnOnce(String) + Send + 'static,
    ) -> ResultType<Self> {
        if !supported() {
            bail!("Application audio requires Windows build 20348 or newer");
        }
        let (pid, created) = target(source)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new().name("application-audio".into()).spawn(move || {
            let result = (|| -> ResultType<()> {
                unsafe {
                    CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                    let _com = Com;
                    let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid)?);
                    if creation_time(process.0)? != created || WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 {
                        bail!("Selected application exited; select its new process in Audio input");
                    }
                    let client = activate(pid)?;
                    let format = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000,
                        nAvgBytesPerSec: 384000, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
                    client.Initialize(AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                        200_000, 0, &format, None)?;
                    let capture: IAudioCaptureClient = client.GetService()?;
                    client.Start()?;
                    if ready_tx.send(Ok(())).is_err() { client.Stop()?; return Ok(()); }
                    let mut pcm = Vec::with_capacity(960);
                    let mut packet = Vec::new();
                    while !stopping.load(Ordering::Acquire) {
                        if WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 {
                            bail!("Selected application exited; select its new process in Audio input");
                        }
                        while !stopping.load(Ordering::Acquire) && capture.GetNextPacketSize()? != 0 {
                            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                            let count = frames as usize * 2;
                            packet.resize(count, 0.0);
                            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                                if data.is_null() {
                                    capture.ReleaseBuffer(frames)?;
                                    bail!("Application audio returned a null buffer");
                                }
                                // WASAPI owns the buffer until ReleaseBuffer; copy before invoking callbacks.
                                for (i, value) in packet.iter_mut().enumerate() {
                                    *value = std::ptr::read_unaligned(data.add(i * 4).cast::<f32>());
                                }
                            } else { packet.fill(0.0); }
                            capture.ReleaseBuffer(frames)?;
                            for value in &packet {
                                pcm.push(*value);
                                if pcm.len() == 960 { samples(&pcm); pcm.clear(); }
                            }
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    client.Stop()?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                let message = format!("{e:#}");
                // Before startup the service receives the error; afterwards the stream owns recovery.
                let _ = ready_tx.try_send(Err(message.clone()));
                error(message);
            }
        })?;
        let capture = Self {
            stop,
            worker: Some(worker),
        };
        match ready_rx.recv_timeout(Duration::from_secs(7))? {
            Ok(()) => Ok(capture),
            Err(message) => bail!("{message}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_source_identity_round_trips() {
        assert_eq!(
            target("Application: browser.exe [123:456]").unwrap(),
            (123, 456)
        );
        assert!(target("Microphone").is_err());
        assert!(target("Application: browser.exe [0:456]").is_err());
        assert!(target("Application: browser.exe [123:invalid]").is_err());
    }

    #[test]
    fn rejects_a_reused_process_id_before_capturing() {
        if !supported() {
            return;
        }
        let source = format!("{PREFIX}test.exe [{}:0]", std::process::id());
        let result = Capture::start(&source, |_| panic!("Unexpected audio"), |_| {});
        assert!(result
            .err()
            .unwrap()
            .to_string()
            .contains("Selected application exited"));
    }

    #[test]
    #[ignore = "Requires a Windows desktop audio engine"]
    fn sources_exclude_processes_without_audio_sessions() {
        use std::{os::windows::process::CommandExt, process::Command};
        let mut silent = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ])
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let pid = silent.id();
        let listed = sources();
        silent.kill().unwrap();
        silent.wait().unwrap();
        assert!(listed
            .unwrap()
            .iter()
            .all(|source| target(source).unwrap().0 != pid));
    }

    // Requires a Windows desktop with a running audio engine; run explicitly on a real machine.
    #[test]
    #[ignore]
    fn captures_only_silence_from_a_silent_process_and_stops() {
        let process = Handle(unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()).unwrap()
        });
        let created = creation_time(process.0).unwrap();
        let source = format!("{PREFIX}test.exe [{}:{created}]", std::process::id());
        let (tx, rx) = mpsc::channel();
        let frames = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let received = frames.clone();
        let non_silent = Arc::new(AtomicBool::new(false));
        let unexpected = non_silent.clone();
        let capture = Capture::start(
            &source,
            move |pcm| {
                received.fetch_add(pcm.len(), Ordering::Relaxed);
                if pcm.iter().any(|v| *v != 0.0) {
                    unexpected.store(true, Ordering::Relaxed);
                }
            },
            move |error| {
                tx.send(error).unwrap();
            },
        )
        .unwrap();
        thread::sleep(Duration::from_millis(300));
        drop(capture);
        assert!(rx.try_recv().is_err());
        assert!(frames.load(Ordering::Relaxed) >= 960);
        assert!(!non_silent.load(Ordering::Relaxed));
    }
}
