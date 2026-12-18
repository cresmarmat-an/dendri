/*!
    Watches for Esc pressed twice in quick succession anywhere on the desktop, so
    the user can stop a run from whatever app has focus. The key is only
    observed, never swallowed: every app still gets its Esc as usual. Presses
    Dendri itself sends are ignored, so its own key presses cannot stop it.
*/

use std::time::Duration;

use crate::DesktopError;

/// Spots a second Esc press that comes soon enough after the first.
#[derive(Debug, Clone)]
pub struct DoublePress {
    window_ms: u32,
    first_at: Option<u32>,
    held: bool,
}

impl DoublePress {
    pub fn new(window: Duration) -> Self {
        Self {
            window_ms: u32::try_from(window.as_millis()).unwrap_or(u32::MAX),
            first_at: None,
            held: false,
        }
    }

    /** Esc went down at `at_ms`, a millisecond clock that may wrap. Returns true
    when this press is the second of a pair. Auto-repeat while the key is held
    counts as one press. */
    pub fn key_down(&mut self, at_ms: u32) -> bool {
        if self.held {
            return false;
        }
        self.held = true;
        match self.first_at {
            Some(first) if at_ms.wrapping_sub(first) <= self.window_ms => {
                self.first_at = None;
                true
            }
            _ => {
                self.first_at = Some(at_ms);
                false
            }
        }
    }

    pub fn key_up(&mut self) {
        self.held = false;
    }

    /// Any other key between the two presses means they were not a pair.
    pub fn other_key(&mut self) {
        self.first_at = None;
    }
}

/// Keeps watching while it lives; dropping it stops the watch.
pub struct EscapeWatch {
    inner: imp::Watch,
}

impl EscapeWatch {
    /// Starts watching. `on_double` runs on the watching thread, so keep it short.
    pub fn start(
        window: Duration,
        on_double: impl Fn() + Send + 'static,
    ) -> Result<Self, DesktopError> {
        imp::Watch::start(DoublePress::new(window), Box::new(on_double)).map(|inner| Self { inner })
    }
}

impl Drop for EscapeWatch {
    fn drop(&mut self) {
        self.inner.stop();
    }
}

type OnDouble = Box<dyn Fn() + Send>;

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
        HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
        WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::{DoublePress, OnDouble};
    use crate::DesktopError;

    /// Virtual-key code of the Esc key.
    const ESCAPE_KEY: u32 = 0x1B;

    thread_local! {
        /// The watch state, owned by the thread the hook runs on.
        static WATCHING: RefCell<Option<(DoublePress, OnDouble)>> = const { RefCell::new(None) };
    }

    pub struct Watch {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Watch {
        pub fn start(press: DoublePress, on_double: OnDouble) -> Result<Self, DesktopError> {
            let (ready, started) = mpsc::channel();
            let thread = std::thread::Builder::new()
                .name("dendri-escape-watch".into())
                .spawn(move || watch(press, on_double, &ready))
                .map_err(|error| DesktopError::Keyboard(error.to_string()))?;
            match started.recv() {
                Ok(Ok(thread_id)) => Ok(Self {
                    thread_id,
                    thread: Some(thread),
                }),
                Ok(Err(error)) => {
                    let _ = thread.join();
                    Err(error)
                }
                Err(_) => Err(DesktopError::Keyboard(
                    "the keyboard watch ended before it started".into(),
                )),
            }
        }

        pub fn stop(&mut self) {
            let Some(thread) = self.thread.take() else {
                return;
            };
            // SAFETY: posts a quit message to the watch thread's own queue.
            if let Err(error) =
                unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
            {
                /* The thread keeps running until the process ends, which only costs
                an idle hook, so it is left detached rather than waited on forever. */
                tracing::warn!("could not stop the Esc watch: {error}");
                return;
            }
            if thread.join().is_err() {
                tracing::warn!("the Esc watch thread panicked");
            }
        }
    }

    fn watch(
        press: DoublePress,
        on_double: OnDouble,
        ready: &mpsc::Sender<Result<u32, DesktopError>>,
    ) {
        WATCHING.with(|slot| *slot.borrow_mut() = Some((press, on_double)));
        // SAFETY: the hook procedure lives for the whole program; no module handle is needed for a low-level hook.
        let hook = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) } {
            Ok(hook) => hook,
            Err(error) => {
                let _ = ready.send(Err(DesktopError::Keyboard(error.to_string())));
                return;
            }
        };
        // SAFETY: reads this thread's id.
        let thread_id = unsafe { GetCurrentThreadId() };
        if ready.send(Ok(thread_id)).is_ok() {
            let mut message = MSG::default();
            /* A low-level hook is called through this thread's message queue, so the
            loop must keep running; it ends on the quit message from `stop`. */
            // SAFETY: `message` is a valid out pointer for the whole loop.
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {}
        }
        // SAFETY: the hook was installed above by this thread.
        if let Err(error) = unsafe { UnhookWindowsHookEx(hook) } {
            tracing::warn!("could not remove the Esc watch: {error}");
        }
        WATCHING.with(|slot| slot.borrow_mut().take());
    }

    unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && lparam.0 != 0 {
            // SAFETY: for HC_ACTION, `lparam` points to the event's KBDLLHOOKSTRUCT.
            let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            if !event.flags.contains(LLKHF_INJECTED) {
                notice(wparam.0 as u32, event.vkCode, event.time);
            }
        }
        // SAFETY: passes the event on unchanged, so no app loses its key.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    fn notice(message: u32, key: u32, at_ms: u32) {
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        WATCHING.with(|slot| {
            let mut slot = slot.borrow_mut();
            let Some((press, on_double)) = slot.as_mut() else {
                return;
            };
            match (key == ESCAPE_KEY, down, up) {
                (true, true, _) if press.key_down(at_ms) => on_double(),
                (true, _, true) => press.key_up(),
                (false, true, _) => press.other_key(),
                _ => {}
            }
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{DoublePress, OnDouble};
    use crate::DesktopError;

    pub struct Watch;

    impl Watch {
        pub fn start(_press: DoublePress, _on_double: OnDouble) -> Result<Self, DesktopError> {
            Err(DesktopError::Keyboard(
                "watching the keyboard is only supported on Windows".into(),
            ))
        }

        pub fn stop(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> DoublePress {
        DoublePress::new(Duration::from_millis(400))
    }

    #[test]
    fn two_quick_presses_are_a_pair() {
        let mut press = pair();
        assert!(!press.key_down(1_000));
        press.key_up();
        assert!(press.key_down(1_300));
    }

    #[test]
    fn slow_presses_are_not_a_pair_but_start_a_new_one() {
        let mut press = pair();
        assert!(!press.key_down(1_000));
        press.key_up();
        assert!(!press.key_down(1_500));
        press.key_up();
        assert!(press.key_down(1_800));
    }

    #[test]
    fn holding_the_key_is_one_press() {
        let mut press = pair();
        assert!(!press.key_down(1_000));
        assert!(!press.key_down(1_030));
        assert!(!press.key_down(1_060));
    }

    #[test]
    fn a_pair_is_used_up_once_it_fires() {
        let mut press = pair();
        press.key_down(0);
        press.key_up();
        assert!(press.key_down(100));
        press.key_up();
        assert!(!press.key_down(200));
    }

    #[test]
    fn another_key_in_between_breaks_the_pair() {
        let mut press = pair();
        press.key_down(0);
        press.key_up();
        press.other_key();
        assert!(!press.key_down(100));
    }

    #[cfg(windows)]
    #[test]
    fn the_watch_starts_and_stops_cleanly() {
        let watch = EscapeWatch::start(Duration::from_millis(400), || {});
        assert!(
            watch.is_ok(),
            "{:?}",
            watch.err().map(|error| error.to_string())
        );
        drop(watch);
    }

    #[test]
    fn the_clock_may_wrap_between_presses() {
        let mut press = pair();
        press.key_down(u32::MAX - 50);
        press.key_up();
        assert!(press.key_down(100));
    }
}
