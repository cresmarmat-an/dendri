/*!
    The microphone's live level, so the user can see that Dendri hears them, and
    its name, so a silent microphone can be named in the message and the log.
    `Recording` captures the microphone itself for Dendri's own speech recognizer.

    On Windows a `MicMeter` reads the default recording device's peak meter on a
    thread of its own, which never touches the caller's COM state. The meter only
    moves while something records, which is the speech recognizer while Dendri
    listens. Other systems report no microphone.
*/

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// What the meter thread shares with its owner.
#[derive(Default)]
struct Shared {
    /// Peak level as `f32` bits, 0 to 1.
    level: AtomicU32,
    stop: AtomicBool,
    /// The device's name once it is known, or why there is none.
    device: Mutex<Option<Result<String, String>>>,
}

/// Reads the default microphone's level until dropped.
pub struct MicMeter {
    shared: Arc<Shared>,
}

impl MicMeter {
    pub fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("dendri-mic-meter".into())
            .spawn(move || imp::watch(&thread_shared));
        if let Err(error) = spawned {
            if let Ok(mut device) = shared.device.lock() {
                *device = Some(Err(error.to_string()));
            }
        }
        Self { shared }
    }

    /// The latest peak level, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /** The microphone's name, `Err` with why there is none, or `None` while the
    meter is still starting. */
    pub fn device(&self) -> Option<Result<String, String>> {
        self.shared
            .device
            .lock()
            .ok()
            .and_then(|device| device.clone())
    }
}

impl Drop for MicMeter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Receives recorded sound: 16 kHz mono samples, -1 to 1, from the recording thread.
pub type SoundSink = Box<dyn FnMut(&[f32]) + Send>;

/// Records the default microphone at 16 kHz mono until dropped.
pub struct Recording {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Recording {
    /** Starts recording; `sound` gets each batch of samples. Windows converts the
    microphone's own format and rate. Fails when there is no microphone or desktop
    apps may not use it. */
    pub fn start(sound: SoundSink) -> Result<Self, RecordingError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = std::sync::mpsc::channel();
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("dendri-recording".into())
            .spawn(move || imp::record(sound, &thread_stop, &ready))
            .map_err(|error| RecordingError::Other(error.to_string()))?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err(RecordingError::Other("the recording thread stopped".into())),
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The thread checks the flag every few milliseconds and ends.
            let _ = thread.join();
        }
    }
}

/// Why recording could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordingError {
    #[error("no microphone is connected")]
    NoMicrophone,
    #[error("desktop apps may not use the microphone")]
    Blocked,
    #[error("{0}")]
    Other(String),
}

fn report(shared: &Shared, device: Result<String, String>) {
    match &device {
        Ok(name) => tracing::info!(microphone = %name, "listening through this microphone"),
        Err(problem) => tracing::warn!(%problem, "no microphone to listen through"),
    }
    if let Ok(mut slot) = shared.device.lock() {
        *slot = Some(device);
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    };
    use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };

    use super::{report, RecordingError, Shared, SoundSink};

    /// How often the meter is read.
    const READ_EVERY: Duration = Duration::from_millis(40);
    /// How often recorded sound is collected.
    const COLLECT_EVERY: Duration = Duration::from_millis(10);
    /// The rate Dendri's recognizer hears at, which Windows converts to.
    const RECORD_RATE: u32 = 16_000;
    /// How much sound Windows holds between collections, in 100 nanosecond units: half a second.
    const BUFFER_TICKS: i64 = 5_000_000;
    /// Windows' error when no audio device is found.
    const NOT_FOUND: u32 = 0x8007_0490;
    /// Access denied, which Windows returns when desktop apps may not use the microphone.
    const ACCESS_DENIED: u32 = 0x8007_0005;

    pub fn record(
        mut sound: SoundSink,
        stop: &std::sync::atomic::AtomicBool,
        ready: &std::sync::mpsc::Sender<Result<(), RecordingError>>,
    ) {
        // SAFETY: this thread owns no other COM state and uninitializes before it ends.
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        match open_recording() {
            Ok((client, capture)) => {
                let _ = ready.send(Ok(()));
                if let Err(error) = collect(&capture, &mut sound, stop) {
                    tracing::warn!(%error, "recording from the microphone stopped");
                }
                // SAFETY: the client is live and was started by open_recording.
                let _ = unsafe { client.Stop() };
            }
            Err(error) => {
                let _ = ready.send(Err(recording_error(&error)));
            }
        }
        if initialized {
            // SAFETY: balances the successful CoInitializeEx above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }

    fn recording_error(error: &windows::core::Error) -> RecordingError {
        match error.code().0 as u32 {
            NOT_FOUND => RecordingError::NoMicrophone,
            ACCESS_DENIED => RecordingError::Blocked,
            _ => RecordingError::Other(error.message()),
        }
    }

    fn open_recording() -> windows::core::Result<(IAudioClient, IAudioCaptureClient)> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 1,
            nSamplesPerSec: RECORD_RATE,
            nAvgBytesPerSec: RECORD_RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: COM is initialized on this thread; every call gets valid arguments.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_TICKS,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok((client, capture))
        }
    }

    /// Hands every recorded packet to `sound` until `stop` is set.
    fn collect(
        capture: &IAudioCaptureClient,
        sound: &mut SoundSink,
        stop: &std::sync::atomic::AtomicBool,
    ) -> windows::core::Result<()> {
        let mut samples = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            // SAFETY: the capture client is live; each buffer is released before the next.
            unsafe {
                while capture.GetNextPacketSize()? > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0_u32;
                    let mut flags = 0_u32;
                    capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    samples.clear();
                    if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                        samples.resize(frames as usize, 0.0);
                    } else {
                        let recorded =
                            std::slice::from_raw_parts(data.cast::<f32>(), frames as usize);
                        samples.extend_from_slice(recorded);
                    }
                    capture.ReleaseBuffer(frames)?;
                    sound(&samples);
                }
            }
            thread::sleep(COLLECT_EVERY);
        }
        Ok(())
    }

    pub fn watch(shared: &Shared) {
        // SAFETY: this thread owns no other COM state and uninitializes before it ends.
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        match open() {
            Ok((name, meter)) => {
                report(shared, Ok(name));
                while !shared.stop.load(Ordering::Relaxed) {
                    // SAFETY: the meter is a live COM object owned by this thread.
                    let peak = unsafe { meter.GetPeakValue() }.unwrap_or(0.0);
                    shared.level.store(peak.to_bits(), Ordering::Relaxed);
                    thread::sleep(READ_EVERY);
                }
            }
            Err(error) => report(shared, Err(error.message())),
        }
        if initialized {
            // SAFETY: balances the successful CoInitializeEx above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }

    fn open() -> windows::core::Result<(String, IAudioMeterInformation)> {
        // SAFETY: COM is initialized on this thread; every call gets valid arguments.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?;
            let name = friendly_name(&device).unwrap_or_else(|_| "your microphone".to_owned());
            let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None)?;
            Ok((name, meter))
        }
    }

    fn friendly_name(device: &IMMDevice) -> windows::core::Result<String> {
        // SAFETY: the store and value come from a live device; the string is freed after copying.
        unsafe {
            let store = device.OpenPropertyStore(STGM_READ)?;
            let value = store.GetValue(&PKEY_Device_FriendlyName)?;
            let text = PropVariantToStringAlloc(&value)?;
            let name = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as *const _));
            Ok(name)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{report, RecordingError, Shared, SoundSink};

    pub fn watch(shared: &Shared) {
        report(
            shared,
            Err("this system has no microphone meter yet".to_owned()),
        );
    }

    /// Recording works on Windows only so far.
    pub fn record(
        _sound: SoundSink,
        _stop: &std::sync::atomic::AtomicBool,
        ready: &std::sync::mpsc::Sender<Result<(), RecordingError>>,
    ) {
        let _ = ready.send(Err(RecordingError::Other(
            "recording works on Windows only so far".into(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_meter_starts_reports_a_device_or_why_not_and_stops() {
        let meter = MicMeter::start();
        let mut device = None;
        for _ in 0..100 {
            device = meter.device();
            if device.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            device.is_some(),
            "the meter never said whether it found a microphone"
        );
        assert!((0.0..=1.0).contains(&meter.level()));
    }
}
