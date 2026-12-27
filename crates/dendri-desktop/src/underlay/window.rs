// The window under a drawing, and whether it is still where it was.

/// A window and where it was when a drawing was put over it.
pub struct Place(imp::Place);

impl Place {
    /// The topmost window at a point that is not Dendri's own.
    pub fn under(at: (i32, i32)) -> Option<Self> {
        imp::Place::under(at).map(Self)
    }

    /// Whether the window moved, closed, was minimized or has another window over `at` now.
    pub fn left(&self, at: (i32, i32)) -> bool {
        self.0.left(at)
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetWindowLongW, GetWindowRect, IsIconic, IsWindow, IsWindowVisible, GA_ROOT,
        GWL_EXSTYLE, GWL_STYLE, WS_CAPTION, WS_EX_TOOLWINDOW,
    };

    use crate::reach::imp::window_under;

    pub struct Place {
        window: HWND,
        rect: RECT,
    }

    impl Place {
        pub fn under(at: (i32, i32)) -> Option<Self> {
            let window = root_under(at)?;
            Some(Self {
                window,
                rect: rect_of(window)?,
            })
        }

        pub fn left(&self, at: (i32, i32)) -> bool {
            // SAFETY: plain reads that also take a handle whose window is gone.
            let here = unsafe {
                IsWindow(Some(self.window)).as_bool()
                    && IsWindowVisible(self.window).as_bool()
                    && !IsIconic(self.window).as_bool()
            };
            if !here || rect_of(self.window) != Some(self.rect) {
                return true;
            }
            root_under(at).is_some_and(|top| top != self.window && is_app_window(top))
        }
    }

    fn root_under(at: (i32, i32)) -> Option<HWND> {
        let window = window_under(at, true)?;
        // SAFETY: asks for the top-level window of a handle Windows handed out.
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        (!root.is_invalid()).then_some(root)
    }

    fn rect_of(window: HWND) -> Option<RECT> {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid out pointer.
        unsafe { GetWindowRect(window, &mut rect) }.ok()?;
        Some(rect)
    }

    /// A window with a title bar; menus, tooltips and pop-ups pass over a drawing without ending it.
    fn is_app_window(window: HWND) -> bool {
        // SAFETY: plain reads of a window's styles.
        let (style, extended) = unsafe {
            (
                GetWindowLongW(window, GWL_STYLE) as u32,
                GetWindowLongW(window, GWL_EXSTYLE) as u32,
            )
        };
        style & WS_CAPTION.0 == WS_CAPTION.0 && extended & WS_EX_TOOLWINDOW.0 == 0
    }
}

#[cfg(not(windows))]
mod imp {
    /// No drawings are shown over other apps here, so no window is ever watched.
    pub enum Place {}

    impl Place {
        pub fn under(_at: (i32, i32)) -> Option<Self> {
            None
        }

        pub fn left(&self, _at: (i32, i32)) -> bool {
            match *self {}
        }
    }
}
