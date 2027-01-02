/*!
    What keeping Dendri's windows moving smoothly needs to know of the system:
    how often the display shows a new picture, how much of the processor this
    thread has used, and a way to run ahead of Dendri's own background work.
*/

use std::time::Duration;

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use windows::Win32::Foundation::{FILETIME, HWND};
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows::Win32::System::Threading::{
        GetCurrentThread, GetThreadTimes, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };

    /// Length of one file time step.
    const FILE_TIME_STEP: u64 = 100;

    pub fn refresh_period() -> Option<Duration> {
        let mut timing = DWM_TIMING_INFO {
            cbSize: u32::try_from(size_of::<DWM_TIMING_INFO>()).ok()?,
            ..Default::default()
        };
        // SAFETY: `timing` is sized as the call wants and outlives it; no window means the whole desktop.
        unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing) }.ok()?;
        let rate = timing.rateRefresh;
        let (pictures, seconds) = (rate.uiNumerator, rate.uiDenominator);
        (pictures > 0 && seconds > 0)
            .then(|| Duration::from_secs_f64(f64::from(seconds) / f64::from(pictures)))
    }

    pub fn thread_time() -> Option<Duration> {
        let [mut created, mut ended, mut system, mut own] = [FILETIME::default(); 4];
        // SAFETY: the handle stands for this thread and every pointer is a valid out pointer.
        unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut ended,
                &mut system,
                &mut own,
            )
        }
        .ok()?;
        let steps =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        Some(Duration::from_nanos(
            (steps(system) + steps(own)) * FILE_TIME_STEP,
        ))
    }

    pub fn put_this_thread_first() {
        // SAFETY: changes only the calling thread.
        let raised = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        if let Err(error) = raised {
            tracing::debug!(%error, "the drawing thread keeps its usual priority");
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::time::Duration;

    /// Only Windows is asked so far.
    pub fn refresh_period() -> Option<Duration> {
        None
    }

    pub fn thread_time() -> Option<Duration> {
        let mut spent = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `spent` is a valid out pointer.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut spent) } != 0 {
            return None;
        }
        Some(Duration::new(
            u64::try_from(spent.tv_sec).ok()?,
            u32::try_from(spent.tv_nsec).ok()?,
        ))
    }

    /// Other systems share the processor fairly by themselves and need a permission to do more.
    pub fn put_this_thread_first() {}
}

/// How long the display shows one picture, where the system says.
pub fn refresh_period() -> Option<Duration> {
    imp::refresh_period()
}

/// How much processor time the calling thread has used since it started.
pub fn thread_time() -> Option<Duration> {
    imp::thread_time()
}

/** Puts the calling thread, which draws the windows, ahead of threads that
compute in the background, such as a speech model that loads. */
pub fn put_this_thread_first() {
    imp::put_this_thread_first();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_adds_to_the_threads_time() {
        let before = thread_time().expect("the system counts it");
        let started = std::time::Instant::now();
        let mut sum = 0u64;
        // Longer than the steps Windows counts in.
        while started.elapsed() < Duration::from_millis(60) {
            sum = std::hint::black_box(sum.wrapping_add(1));
        }
        assert!(thread_time().expect("the system counts it") > before);
    }

    #[test]
    fn a_display_shows_a_sensible_number_of_pictures() {
        if let Some(period) = refresh_period() {
            let rate = 1.0 / period.as_secs_f64();
            assert!((20.0..1000.0).contains(&rate), "{rate} a second");
        }
    }
}
