/*!
    The microphone's live level, so the user can see that Dendri hears them, and
    its name, so a silent microphone can be named in the message and the log.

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
        eCapture, eConsole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };

    use super::{report, Shared};

    /// How often the meter is read.
    const READ_EVERY: Duration = Duration::from_millis(40);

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
    use super::{report, Shared};

    pub fn watch(shared: &Shared) {
        report(
            shared,
            Err("this system has no microphone meter yet".to_owned()),
        );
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
