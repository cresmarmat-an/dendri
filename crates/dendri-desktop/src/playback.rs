/*!
    One continuous stream to the speakers for Dendri's voice. Spoken lines are
    pushed in as samples and play back to back with nothing between them, so a
    reply made in pieces sounds like one. Before, each piece was its own sound
    file, and every switch from one file to the next left a small gap.

    On Windows a `Playback` owns a thread that keeps the default output
    device's shared-mode buffer topped up from its queue, writing silence when
    the queue is empty or held. Windows converts the stream's rate and channel
    count to the device's own. Other systems drop what they are given.
*/

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

/// What the playback thread shares with its owner.
#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    stop: AtomicBool,
}

#[derive(Default)]
struct Queue {
    samples: VecDeque<f32>,
    /// Nothing plays while held, so a reply can build up before it starts.
    held: bool,
    /// Until when the device has real sound to play, rather than silence.
    sounding_until: Option<Instant>,
}

/// A mono stream to the default output device at one sample rate, until dropped.
pub struct Playback {
    shared: Arc<Shared>,
    rate: u32,
    thread: Option<thread::JoinHandle<()>>,
}

impl Playback {
    /// Opens the stream on its own thread. Sound plays once a device takes it.
    pub fn start(rate: u32) -> Self {
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("dendri-playback".into())
            .spawn(move || imp::play(&thread_shared, rate))
            .map_err(|error| tracing::warn!(%error, "could not start Dendri's sound output"))
            .ok();
        Self {
            shared,
            rate,
            thread,
        }
    }

    /// Samples per second the stream plays at.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Queues samples, -1 to 1, after anything already queued.
    pub fn push(&self, samples: &[f32]) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.samples.extend(samples);
        }
    }

    /// Holds or releases what is queued; held sound waits and plays nothing.
    pub fn hold(&self, held: bool) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.held = held;
        }
    }

    /// Drops everything queued. What the device already has finishes in a few milliseconds.
    pub fn clear(&self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.samples.clear();
            queue.sounding_until = None;
        }
    }

    /// Seconds of sound queued and not yet handed to the device.
    pub fn queued_secs(&self) -> f32 {
        self.shared.queue.lock().map_or(0.0, |queue| {
            queue.samples.len() as f32 / self.rate.max(1) as f32
        })
    }

    /// True while real sound is coming out, which is what the mascot's mouth follows.
    pub fn is_sounding(&self) -> bool {
        self.shared.queue.lock().is_ok_and(|queue| {
            !queue.held && !queue.samples.is_empty()
                || queue
                    .sounding_until
                    .is_some_and(|until| Instant::now() < until)
        })
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The thread checks the flag every few milliseconds and ends.
            let _ = thread.join();
        }
    }
}

/** Fills `out` from the queue, or with silence while it is empty or held, and
returns how many of the samples written are real sound. */
fn fill(queue: &mut Queue, out: &mut [f32]) -> usize {
    let mut real = 0;
    for slot in out.iter_mut() {
        *slot = if queue.held {
            0.0
        } else if let Some(sample) = queue.samples.pop_front() {
            real += 1;
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    real
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::{Duration, Instant};

    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    };
    use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    use super::{fill, Shared};

    /// How much sound the device holds, in 100 nanosecond units: a tenth of a second.
    const BUFFER_TICKS: i64 = 1_000_000;
    /// How often the device's buffer is topped up.
    const TOP_UP_EVERY: Duration = Duration::from_millis(10);
    /// How long to wait before opening the device again after it went away.
    const REOPEN_AFTER: Duration = Duration::from_millis(500);

    pub fn play(shared: &Shared, rate: u32) {
        // SAFETY: this thread owns no other COM state and uninitializes before it ends.
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        while !shared.stop.load(Ordering::Relaxed) {
            match open(rate) {
                Ok((client, render)) => {
                    if let Err(error) = feed(shared, &client, &render, rate) {
                        tracing::warn!(%error, "Dendri's sound output stopped; opening it again");
                    }
                    // SAFETY: the client is live and was started by open.
                    let _ = unsafe { client.Stop() };
                }
                Err(error) => tracing::warn!(%error, "could not open the speakers"),
            }
            if !shared.stop.load(Ordering::Relaxed) {
                thread::sleep(REOPEN_AFTER);
            }
        }
        if initialized {
            // SAFETY: balances the successful CoInitializeEx above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }

    fn open(rate: u32) -> windows::core::Result<(IAudioClient, IAudioRenderClient)> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: COM is initialized on this thread; every call gets valid arguments.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_TICKS,
                0,
                &format,
                None,
            )?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            Ok((client, render))
        }
    }

    /// Keeps the device's buffer full until the owner stops or the device fails.
    fn feed(
        shared: &Shared,
        client: &IAudioClient,
        render: &IAudioRenderClient,
        rate: u32,
    ) -> windows::core::Result<()> {
        // SAFETY: the client is live for the whole loop.
        let size = unsafe { client.GetBufferSize()? };
        while !shared.stop.load(Ordering::Relaxed) {
            // SAFETY: the client is live; the padding is at most the buffer size.
            let padding = unsafe { client.GetCurrentPadding()? };
            let free = size.saturating_sub(padding);
            if free > 0 {
                // SAFETY: the render client hands out `free` float frames, written before release.
                unsafe {
                    let data = render.GetBuffer(free)?;
                    let out = std::slice::from_raw_parts_mut(data.cast::<f32>(), free as usize);
                    if let Ok(mut queue) = shared.queue.lock() {
                        let real = fill(&mut queue, out);
                        if real > 0 {
                            // The device plays what it already held first, then this.
                            let ahead = padding as u64 + real as u64;
                            let secs = Duration::from_micros(ahead * 1_000_000 / u64::from(rate));
                            queue.sounding_until = Some(Instant::now() + secs);
                        }
                    } else {
                        out.fill(0.0);
                    }
                    render.ReleaseBuffer(free, 0)?;
                }
            }
            thread::sleep(TOP_UP_EVERY);
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::Duration;

    use super::Shared;

    /** No sound output here yet: queued sound is dropped as if played, so callers
    never wait on it. Held sound waits, as it does on Windows. */
    pub fn play(shared: &Shared, _rate: u32) {
        while !shared.stop.load(Ordering::Relaxed) {
            if let Ok(mut queue) = shared.queue.lock() {
                if !queue.held {
                    queue.samples.clear();
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_sound_plays_in_order_then_silence() {
        let mut queue = Queue::default();
        queue.samples.extend([0.5, -0.5, 2.0]);
        let mut out = [9.0; 5];
        assert_eq!(fill(&mut queue, &mut out), 3);
        assert_eq!(out, [0.5, -0.5, 1.0, 0.0, 0.0], "loud samples are clipped");
    }

    #[test]
    fn held_sound_waits() {
        let mut queue = Queue {
            held: true,
            ..Queue::default()
        };
        queue.samples.extend([0.5, 0.5]);
        let mut out = [9.0; 2];
        assert_eq!(fill(&mut queue, &mut out), 0);
        assert_eq!(out, [0.0, 0.0]);
        assert_eq!(queue.samples.len(), 2);
    }

    #[test]
    fn a_stream_takes_sound_and_clears_without_blocking() {
        let playback = Playback::start(24_000);
        playback.hold(true);
        playback.push(&[0.1; 2400]);
        assert!((playback.queued_secs() - 0.1).abs() < 1e-3);
        playback.clear();
        assert_eq!(playback.queued_secs(), 0.0);
        assert_eq!(playback.rate(), 24_000);
    }
}
