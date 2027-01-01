/*!
    Keeps Dendri's frameless windows truly frameless, and lets clicks fall
    through the clear parts of a window that asks for it.

    winit never makes a plain popup window. Even a window without decorations
    keeps a caption, a system menu and minimize and maximize boxes; winit only
    hides them by shrinking the frame to nothing, and it writes that full style
    back every time one of its window flags changes. Whenever Windows paints the
    frame itself (on every focus change, title change or frame recalculation)
    those buttons can flash over the window. On top of that, winit's click-through
    switch adds and removes the layered style without setting layered attributes,
    which blanks the window on every switch.

    So each frameless Dendri window gets a window procedure in front of winit's
    that rewrites every style change into a caption-less popup, keeps the
    click-through bits it was asked for, and never lets Windows paint a frame.
    winit still sees every message it needs. This is the Windows counterpart of a
    borderless panel that is never resized or restyled after it is made.
*/

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::Graphics::Gdi::{
        FillRect, GetStockObject, RedrawWindow, BLACK_BRUSH, HBRUSH, HDC, RDW_ERASE, RDW_ERASENOW,
        RDW_INTERNALPAINT, RDW_INVALIDATE, RDW_UPDATENOW,
    };
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetClientRect, GetWindow, GetWindowLongPtrW,
        GetWindowRect, IsWindowVisible, IsZoomed, SetLayeredWindowAttributes, SetWindowLongPtrW,
        SetWindowPos, GWLP_WNDPROC, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, HWND_TOPMOST,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, MA_NOACTIVATE, STYLESTRUCT, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
        WINDOW_LONG_PTR_INDEX, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP,
        WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCPAINT,
        WM_SIZE, WM_STYLECHANGING, WNDPROC, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_CLIENTEDGE,
        WS_EX_DLGMODALFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_STATICEDGE, WS_EX_TRANSPARENT,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    use crate::own::{own_window_titled, own_windows};

    /** Physical pixels a layer stays short of the display's bottom edge. Drivers
    treat a topmost window that exactly covers a monitor as a full-screen app and
    present it directly, which drops its transparency and makes the screen flash. */
    pub(super) const FULL_SCREEN_GAP: i32 = 1;
    /// Pixels a frameless window's client area may differ from its outer size.
    const FRAMELESS_SLACK: i32 = 2;
    /// Tells the default handling of `WM_NCACTIVATE` not to repaint the frame.
    const NO_FRAME_REPAINT: isize = -1;

    /// Style bits that make a frame, a caption or its buttons.
    const FRAME_BITS: u32 = WS_CAPTION.0
        | WS_BORDER.0
        | WS_DLGFRAME.0
        | WS_THICKFRAME.0
        | WS_SYSMENU.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0;
    /// Extended style bits that draw an edge around the window.
    const EDGE_BITS: u32 =
        WS_EX_WINDOWEDGE.0 | WS_EX_CLIENTEDGE.0 | WS_EX_DLGMODALFRAME.0 | WS_EX_STATICEDGE.0;

    #[derive(Clone, Copy)]
    struct Guarded {
        /// winit's window procedure, which still gets every message.
        original: isize,
        /// Whether clicks fall through; `None` until the app asks.
        click_through: Option<bool>,
        /// A layer that never takes focus, even when Windows would give it.
        no_activate: bool,
        /// Whether the window heard where the cursor is since it was last told that it left.
        knows_cursor: bool,
    }

    static GUARDED: LazyLock<Mutex<HashMap<isize, Guarded>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    fn guarded() -> MutexGuard<'static, HashMap<isize, Guarded>> {
        // The map holds plain numbers, so a panic elsewhere cannot leave it broken.
        GUARDED.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn key(hwnd: HWND) -> isize {
        hwnd.0 as isize
    }

    pub(super) fn frameless_style(style: u32) -> u32 {
        (style & !FRAME_BITS) | WS_POPUP.0
    }

    pub(super) fn frameless_ex_style(
        style: u32,
        click_through: Option<bool>,
        no_activate: bool,
    ) -> u32 {
        let mut style = style & !EDGE_BITS;
        if no_activate {
            style |= WS_EX_NOACTIVATE.0;
        }
        if let Some(through) = click_through {
            style |= WS_EX_LAYERED.0;
            if through {
                style |= WS_EX_TRANSPARENT.0;
            } else {
                style &= !WS_EX_TRANSPARENT.0;
            }
        }
        style
    }

    unsafe extern "system" fn guard_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // Copied out so the lock is not held while winit handles the message.
        let Some(entry) = guarded().get(&key(hwnd)).copied() else {
            // SAFETY: default handling for a window whose guard is already gone.
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        };
        // SAFETY: `original` was read from this window's GWLP_WNDPROC before it was replaced.
        let original: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(entry.original) };
        let mut lparam = lparam;
        match message {
            // There is no frame to paint, and painting one is what flashes the buttons.
            WM_NCPAINT => return LRESULT(0),
            // winit tracks focus here; the default handling must not repaint the frame.
            WM_NCACTIVATE => lparam = LPARAM(NO_FRAME_REPAINT),
            /* The style alone keeps the focus where it is. Without this answer a click
            may still bring the layer in front of the tools it belongs behind. */
            WM_MOUSEACTIVATE if entry.no_activate => return LRESULT(MA_NOACTIVATE as isize),
            WM_STYLECHANGING => {
                // SAFETY: for WM_STYLECHANGING, lParam points to a STYLESTRUCT the system owns for this call.
                let change = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
                let which = wparam.0 as i32;
                if which == GWL_STYLE.0 {
                    change.styleNew = frameless_style(change.styleNew);
                } else if which == GWL_EXSTYLE.0 {
                    change.styleNew =
                        frameless_ex_style(change.styleNew, entry.click_through, entry.no_activate);
                }
            }
            /* The whole window is client area. winit moves the client down one pixel
            to get a drop shadow, and that pixel is a frame strip nothing ever paints,
            so it shows as a white line along the top. A maximized window keeps
            winit's handling, which fits it to the monitor. */
            // SAFETY: asks about a window this process owns.
            WM_NCCALCSIZE if wparam.0 != 0 && !unsafe { IsZoomed(hwnd) }.as_bool() => {
                return LRESULT(0);
            }
            WM_ERASEBKGND => {
                clear_surface(hwnd, HDC(wparam.0 as *mut _));
                return LRESULT(1);
            }
            WM_NCDESTROY => {
                guarded().remove(&key(hwnd));
            }
            WM_MOUSELEAVE => hears_of_cursor(hwnd, false),
            /* egui drops a click when it has not heard where the cursor is. That is so
            when the window only just began to catch clicks and the mouse stood still
            since. winit skips a move to the place it last heard of, even if the cursor
            was elsewhere since, so it first hears of the pixel beside it. */
            WM_MOUSEMOVE..=WM_MBUTTONUP if !entry.knows_cursor => {
                hears_of_cursor(hwnd, true);
                for place in [beside(lparam), lparam] {
                    // SAFETY: as below; a mouse move carries no pointers.
                    unsafe { CallWindowProcW(original, hwnd, WM_MOUSEMOVE, wparam, place) };
                }
            }
            _ => {}
        }
        // SAFETY: forwarding to the procedure this window had before the guard.
        let result = unsafe { CallWindowProcW(original, hwnd, message, wparam, lparam) };
        if message == WM_SIZE {
            erase_now(hwnd);
        }
        let catches = entry.no_activate && entry.click_through == Some(false);
        if catches && matches!(message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
            paint_now(hwnd);
        }
        result
    }

    /** Fills the window's own GDI surface with black. Windows composes that surface
    under whatever the renderer presents and, with the transparent window's empty blur
    region, reads black at alpha 0 as see-through. Left alone it starts out opaque
    white, which shows as a box everywhere the mascot is not drawn. */
    fn clear_surface(hwnd: HWND, context: HDC) {
        let mut client = RECT::default();
        // SAFETY: the window belongs to this process and `client` outlives the call.
        if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
            return;
        }
        // SAFETY: `context` is the device context Windows handed over with WM_ERASEBKGND,
        // and a stock brush never needs freeing.
        unsafe { FillRect(context, &client, HBRUSH(GetStockObject(BLACK_BRUSH).0)) };
    }

    /// Asks Windows to erase the window's GDI surface right away, through WM_ERASEBKGND.
    fn erase_now(hwnd: HWND) {
        // SAFETY: redraw request for a window this process owns.
        let _ = unsafe {
            RedrawWindow(
                Some(hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW,
            )
        };
    }

    /** Has the window drawn before anything else. Windows lets those in front draw
    first, and on a slow computer they can keep a layer behind them waiting, and
    with it what it heard, such as the end of a stroke. */
    fn paint_now(hwnd: HWND) {
        // SAFETY: redraw request for a window this process owns, on its own thread.
        let _ = unsafe { RedrawWindow(Some(hwnd), None, None, RDW_INTERNALPAINT | RDW_UPDATENOW) };
    }

    fn hears_of_cursor(hwnd: HWND, knows: bool) {
        if let Some(entry) = guarded().get_mut(&key(hwnd)) {
            entry.knows_cursor = knows;
        }
    }

    /// The place of a mouse message moved one pixel sideways. Its low 16 bits hold x.
    fn beside(place: LPARAM) -> LPARAM {
        LPARAM(place.0 ^ 1)
    }

    fn read(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> isize {
        // SAFETY: reading a long of a window this process owns.
        unsafe { GetWindowLongPtrW(hwnd, index) }
    }

    /// Writes a style back as it is, so the guard rewrites it, and redraws nothing else.
    fn restyle(hwnd: HWND) {
        for index in [GWL_STYLE, GWL_EXSTYLE] {
            let current = read(hwnd, index);
            // SAFETY: the guard filters the value; the window belongs to this process.
            unsafe { SetWindowLongPtrW(hwnd, index, current) };
        }
        // SAFETY: recalculates the (now empty) frame without moving, sizing or activating.
        let result = unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED
                    | SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOACTIVATE,
            )
        };
        if let Err(error) = result {
            tracing::debug!("frame recalculation skipped: {error}");
        }
    }

    fn set_attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) {
        // SAFETY: `value` lives across the call and its size is passed alongside it.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const T as *const c_void,
                std::mem::size_of::<T>() as u32,
            )
        };
        // Windows 10 lacks the corner, border and backdrop attributes; that is fine.
        if let Err(error) = result {
            tracing::debug!("window attribute {} not applied: {error}", attribute.0);
        }
    }

    /// Puts the guard in front of a window's procedure. Returns false when it already has one.
    pub(super) fn guard(hwnd: HWND) -> bool {
        let original = read(hwnd, GWLP_WNDPROC);
        if original == guard_proc as *const () as isize {
            return false;
        }
        {
            let mut map = guarded();
            if map.contains_key(&key(hwnd)) {
                return false;
            }
            // Stored before the switch, so the first message through the guard finds it.
            map.insert(
                key(hwnd),
                Guarded {
                    original,
                    click_through: None,
                    no_activate: false,
                    knows_cursor: false,
                },
            );
        }
        // SAFETY: replaces the procedure of a window this process owns, on its own thread.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_proc as *const () as isize) };
        restyle(hwnd);
        set_attribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            windows::core::BOOL(1),
        );
        set_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
        set_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
        erase_now(hwnd);
        true
    }

    /// Sets click-through on a guarded window. Returns false when it has no guard.
    pub(super) fn set_through(hwnd: HWND, through: bool) -> bool {
        set_ex(hwnd, |entry| {
            entry.click_through = Some(through);
        })
    }

    /** Changes a guarded window's extended style through `change`, writing it
    back only when something changed. Returns false when it has no guard. */
    fn set_ex(hwnd: HWND, change: impl FnOnce(&mut Guarded)) -> bool {
        let changed = {
            let mut map = guarded();
            let Some(entry) = map.get_mut(&key(hwnd)) else {
                return false;
            };
            let before = (entry.click_through, entry.no_activate);
            change(entry);
            before != (entry.click_through, entry.no_activate)
        };
        if !changed {
            return true;
        }
        let was_layered = read(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0;
        let current = read(hwnd, GWL_EXSTYLE);
        // SAFETY: the guard turns this into the wanted click-through bits.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, current) };
        if !was_layered {
            /* A layered window is not drawn until its attributes are set, so they are
            set the moment it becomes layered. No color key and no constant alpha
            leaves the compositor using the window's own per-pixel alpha; a color
            key or constant alpha makes it blend the whole surface instead, which
            shows as a tinted pane behind the drawing. */
            // SAFETY: `hwnd` is a live window of this process that is now layered.
            let result = unsafe {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0))
            };
            if let Err(error) = result {
                tracing::warn!("could not keep a click-through window visible: {error}");
            }
        }
        true
    }

    fn size(rect: &RECT) -> (i32, i32) {
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// A window counts as frameless when its client area fills its outer rectangle.
    fn is_frameless(hwnd: HWND) -> bool {
        let mut outer = RECT::default();
        let mut client = RECT::default();
        // SAFETY: both rects are valid out pointers and `hwnd` belongs to this process.
        let measured = unsafe { GetWindowRect(hwnd, &mut outer).is_ok() }
            && unsafe { GetClientRect(hwnd, &mut client).is_ok() };
        if !measured {
            return false;
        }
        let ((outer_w, outer_h), (client_w, client_h)) = (size(&outer), size(&client));
        (outer_w - client_w).abs() <= FRAMELESS_SLACK
            && (outer_h - client_h).abs() <= FRAMELESS_SLACK
    }

    fn eligible(hwnd: HWND) -> bool {
        // SAFETY: query on a window handle from this process.
        unsafe { IsWindowVisible(hwnd) }.as_bool() && is_frameless(hwnd)
    }

    pub fn guard_all() -> usize {
        let mut newly = 0;
        for hwnd in own_windows() {
            let known = guarded().contains_key(&key(hwnd));
            if !known && eligible(hwnd) && guard(hwnd) {
                newly += 1;
            }
        }
        newly
    }

    /// The window with this title, guarded. `None` until it is shown and frameless.
    fn guarded_titled(title: &str) -> Option<HWND> {
        let hwnd = own_window_titled(title)?;
        let ready = guarded().contains_key(&key(hwnd)) || (eligible(hwnd) && guard(hwnd));
        ready.then_some(hwnd)
    }

    pub fn click_through(title: &str, through: bool) -> bool {
        guarded_titled(title).is_some_and(|hwnd| set_through(hwnd, through))
    }

    /** Turns the window with this title into a layer that never takes focus and
    that clicks pass through, unless it `catches` them, then keeps it over `area`
    (physical pixels). The style is written only when it changes; other calls
    only move the window back if something else moved or resized it. Each time it
    is moved, and for as long as it `catches` clicks, the windows titled in
    `in_front` go back in front of it. */
    pub fn layer(title: &str, area: crate::ScreenRect, in_front: &[&str], catches: bool) -> bool {
        let Some(hwnd) = guarded_titled(title) else {
            return false;
        };
        let styled = set_ex(hwnd, |entry| {
            entry.click_through = Some(!catches);
            entry.no_activate = true;
        });
        let covering = styled && cover(hwnd, area, in_front);
        if covering && catches {
            // A window behind it could no longer be clicked.
            in_front
                .iter()
                .filter_map(|title| own_window_titled(title))
                .filter(|front| !is_above(*front, hwnd))
                .for_each(raise);
        }
        covering
    }

    /// Whether `front` comes before `behind` in the stacking order.
    pub(super) fn is_above(front: HWND, behind: HWND) -> bool {
        // SAFETY: walks the stacking order; a window that closes meanwhile only ends the walk.
        let above = |hwnd: &HWND| unsafe { GetWindow(*hwnd, GW_HWNDPREV) }.ok();
        std::iter::successors(above(&behind), above).any(|hwnd| hwnd == front)
    }

    /// Keeps a window over `area`, on top of all but `in_front`, without activating it.
    fn cover(hwnd: HWND, area: crate::ScreenRect, in_front: &[&str]) -> bool {
        let mut now = RECT::default();
        // SAFETY: `now` is a valid out pointer and `hwnd` belongs to this process.
        let measured = unsafe { GetWindowRect(hwnd, &mut now) }.is_ok();
        let height = (area.height - FULL_SCREEN_GAP).max(1);
        let wanted = RECT {
            left: area.x,
            top: area.y,
            right: area.x + area.width,
            bottom: area.y + height,
        };
        if measured && now == wanted {
            return true;
        }
        // SAFETY: moves a window this process owns; no activation, no frame change.
        let result = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                area.x,
                area.y,
                area.width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
        match result {
            Ok(()) => {
                in_front
                    .iter()
                    .filter_map(|title| own_window_titled(title))
                    .for_each(raise);
                true
            }
            Err(error) => {
                tracing::warn!("could not place one of Dendri's layers: {error}");
                false
            }
        }
    }

    /// Puts a window in front of the others that stay on top, where it is and without activating it.
    pub(super) fn raise(hwnd: HWND) {
        // SAFETY: restacks a window this process owns; it is not moved, resized or activated.
        let result = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
        if let Err(error) = result {
            tracing::debug!("a Dendri window stayed behind a layer: {error}");
        }
    }

    #[cfg(test)]
    pub(super) fn is_guarded(hwnd: HWND) -> bool {
        guarded().contains_key(&key(hwnd))
    }

    #[cfg(test)]
    pub(super) fn style_of(
        hwnd: HWND,
    ) -> (
        windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE,
        windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::{WINDOW_EX_STYLE, WINDOW_STYLE};
        (
            WINDOW_STYLE(read(hwnd, GWL_STYLE) as u32),
            WINDOW_EX_STYLE(read(hwnd, GWL_EXSTYLE) as u32),
        )
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn guard_all() -> usize {
        0
    }

    pub fn click_through(_title: &str, _through: bool) -> bool {
        false
    }

    pub fn layer(
        _title: &str,
        _area: crate::ScreenRect,
        _in_front: &[&str],
        _catches: bool,
    ) -> bool {
        false
    }
}

/**
    Makes every visible frameless Dendri window a caption-less popup that stays
    that way, and returns how many were newly guarded. Each window is guarded
    once; calling again only reaches windows opened since.
*/
pub fn guard_frameless_windows() -> usize {
    imp::guard_all()
}

/**
    Makes the Dendri window with this title let clicks through, or catch them
    again. Returns false when there is no such window or this system needs the
    windowing library's own switch instead.
*/
pub fn set_click_through(title: &str, through: bool) -> bool {
    imp::click_through(title, through)
}

/**
    Makes the Dendri window with this title a layer over `area` that never takes
    focus and lets every click through, or `catches` them all, and keeps it
    there. Returns false until the window is shown, and always where this system
    has no such layer.
*/
pub fn cover_with_layer(
    title: &str,
    area: crate::ScreenRect,
    in_front: &[&str],
    catches: bool,
) -> bool {
    imp::layer(title, area, in_front, catches)
}

#[cfg(all(test, windows))]
mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, RegisterClassW,
        SendMessageW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST,
        MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WINDOW_EX_STYLE,
        WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCPAINT, WM_SETTEXT,
        WNDCLASSW, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP,
        WS_SYSMENU, WS_VISIBLE,
    };

    use super::imp;
    use crate::ScreenRect;

    /// Frame paints that got past the guard to the window's own procedure.
    static FRAME_PAINTS: AtomicUsize = AtomicUsize::new(0);
    /// The lParam the window's own procedure last saw with WM_NCACTIVATE.
    static ACTIVATE_LPARAM: AtomicIsize = AtomicIsize::new(0);
    /// Rounds of churn that winit and the system put a window through.
    const CHURN_ROUNDS: usize = 200;

    thread_local! {
        /// The mouse messages that reached the window's own procedure, in order.
        static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "system" fn counting_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_NCPAINT => {
                FRAME_PAINTS.fetch_add(1, Ordering::SeqCst);
            }
            WM_NCACTIVATE => ACTIVATE_LPARAM.store(lparam.0, Ordering::SeqCst),
            WM_MOUSEMOVE | WM_LBUTTONDOWN => {
                HEARD.with_borrow_mut(|heard| heard.push((message, lparam.0)));
            }
            _ => {}
        }
        // SAFETY: default handling for the test window.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    /// A window styled the way winit styles an undecorated one.
    fn winit_like_window(title: PCWSTR) -> HWND {
        let class = w!("DendriFramelessTest");
        let description = WNDCLASSW {
            lpfnWndProc: Some(counting_proc),
            lpszClassName: class,
            ..Default::default()
        };
        // SAFETY: the class struct is valid; registering twice only fails harmlessly.
        unsafe { RegisterClassW(&description) };
        // SAFETY: plain window creation with a registered class and no parent.
        unsafe {
            CreateWindowExW(
                WS_EX_WINDOWEDGE,
                class,
                title,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                -3000,
                -3000,
                120,
                80,
                None,
                None,
                None,
                None,
            )
        }
        .expect("the test window opens")
    }

    #[test]
    fn a_guarded_window_erases_its_surface_to_see_through_black() {
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC, DeleteObject,
            FillRect, GetDC, GetPixel, ReleaseDC, SelectObject,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_ERASEBKGND};
        const WHITE: u32 = 0x00FF_FFFF;
        const BLACK: u32 = 0;

        let hwnd = winit_like_window(w!("Dendri erase test"));
        assert!(imp::guard(hwnd));
        let mut client = RECT::default();
        // SAFETY: GDI calls on a test window and a memory surface this test owns and frees.
        unsafe {
            GetClientRect(hwnd, &mut client).expect("the test window has a client area");
            let screen = GetDC(None);
            let surface = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
            let previous = SelectObject(surface, bitmap.into());
            let white = CreateSolidBrush(windows::Win32::Foundation::COLORREF(WHITE));
            FillRect(surface, &client, white);
            assert_eq!(GetPixel(surface, 0, 0).0, WHITE);

            let handled = SendMessageW(
                hwnd,
                WM_ERASEBKGND,
                Some(WPARAM(surface.0 as usize)),
                Some(LPARAM(0)),
            );
            assert_eq!(handled.0, 1, "the guard takes the erase itself");
            assert_eq!(GetPixel(surface, 0, 0).0, BLACK);
            assert_eq!(
                GetPixel(surface, client.right - 1, client.bottom - 1).0,
                BLACK
            );

            SelectObject(surface, previous);
            let _ = DeleteObject(white.into());
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(surface);
            ReleaseDC(None, screen);
            let _ = DestroyWindow(hwnd);
        }
    }

    /// A window procedure that moves the client area down one pixel, as winit does for a shadow.
    unsafe extern "system" fn shadow_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::{NCCALCSIZE_PARAMS, WM_NCCALCSIZE};
        if message == WM_NCCALCSIZE && wparam.0 != 0 {
            // SAFETY: with a non-zero wParam, lParam points to NCCALCSIZE_PARAMS for this call.
            let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
            params.rgrc[0].top += 1;
            params.rgrc[0].bottom += 1;
            return LRESULT(0);
        }
        // SAFETY: default handling for the test window.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn a_guarded_window_is_all_client_area() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

        let class = w!("DendriShadowTest");
        let description = WNDCLASSW {
            lpfnWndProc: Some(shadow_proc),
            lpszClassName: class,
            ..Default::default()
        };
        // SAFETY: the class struct is valid; registering twice only fails harmlessly.
        unsafe { RegisterClassW(&description) };
        // SAFETY: plain window creation with a registered class and no parent.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Dendri shadow test"),
                WS_POPUP | WS_VISIBLE,
                -3000,
                -3000,
                120,
                80,
                None,
                None,
                None,
                None,
            )
        }
        .expect("the test window opens");
        assert!(imp::guard(hwnd));

        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: reads geometry of a test window this thread owns, then closes it.
        unsafe {
            GetWindowRect(hwnd, &mut outer).expect("the window has a position");
            GetClientRect(hwnd, &mut client).expect("the window has a client area");
            assert!(ClientToScreen(hwnd, &mut origin).as_bool());
            let _ = DestroyWindow(hwnd);
        }
        assert_eq!((origin.x, origin.y), (outer.left, outer.top));
        assert_eq!(client.right, outer.right - outer.left);
        assert_eq!(client.bottom, outer.bottom - outer.top);
    }

    #[test]
    fn a_window_hears_where_a_click_is_before_the_click() {
        const PLACE: isize = 0x0005_0008;
        const BESIDE: isize = 0x0005_0009;
        let hwnd = winit_like_window(w!("Dendri click test"));
        assert!(imp::guard(hwnd));
        let send = |message| {
            // SAFETY: a mouse message, which carries no pointers, to a window of this thread.
            unsafe { SendMessageW(hwnd, message, None, Some(LPARAM(PLACE))) };
        };
        let first = [
            (WM_MOUSEMOVE, BESIDE),
            (WM_MOUSEMOVE, PLACE),
            (WM_LBUTTONDOWN, PLACE),
        ];
        send(WM_LBUTTONDOWN);
        assert_eq!(HEARD.take(), first, "no move was heard yet");
        send(WM_LBUTTONDOWN);
        assert_eq!(HEARD.take(), first[2..], "it knows by now");
        send(WM_MOUSELEAVE);
        send(WM_LBUTTONDOWN);
        assert_eq!(HEARD.take(), first, "the cursor was elsewhere");
        send(WM_MOUSELEAVE);
        send(WM_MOUSEMOVE);
        assert_eq!(HEARD.take()[..2], first[..2], "and came back to its place");
        // SAFETY: destroying the test window on its own thread.
        unsafe { DestroyWindow(hwnd) }.expect("the test window closes");
    }

    fn frame_bits(hwnd: HWND) -> u32 {
        let (style, _) = imp::style_of(hwnd);
        style.0 & (WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0)
    }

    #[test]
    fn a_guarded_window_never_gets_its_frame_back() {
        let hwnd = winit_like_window(w!("Dendri frameless test"));
        assert!(imp::guard(hwnd));
        assert!(!imp::guard(hwnd), "a window is guarded once");
        assert_eq!(frame_bits(hwnd), 0);
        assert_ne!(imp::style_of(hwnd).0 .0 & WS_POPUP.0, 0);

        assert!(imp::set_through(hwnd, true));
        FRAME_PAINTS.store(0, Ordering::SeqCst);
        for round in 0..CHURN_ROUNDS {
            // What winit does whenever one of its window flags changes.
            let caption = (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize;
            // SAFETY: test window owned by this thread.
            unsafe {
                SetWindowLongPtrW(hwnd, GWL_STYLE, caption);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, WS_EX_WINDOWEDGE.0 as isize);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                // Focus changes and title changes, which paint the frame by default.
                SendMessageW(
                    hwnd,
                    WM_NCACTIVATE,
                    Some(WPARAM(round % 2)),
                    Some(LPARAM(0)),
                );
                SendMessageW(hwnd, WM_NCPAINT, Some(WPARAM(1)), Some(LPARAM(0)));
                SendMessageW(
                    hwnd,
                    WM_SETTEXT,
                    None,
                    Some(LPARAM(w!("Dendri frameless test").as_ptr() as isize)),
                );
            }
            assert_eq!(frame_bits(hwnd), 0, "frame came back in round {round}");
            let WINDOW_EX_STYLE(extended) = imp::style_of(hwnd).1;
            assert_eq!(extended & WS_EX_WINDOWEDGE.0, 0);
            assert_ne!(
                extended & WS_EX_LAYERED.0,
                0,
                "layered was dropped in round {round}"
            );
            assert_ne!(extended & WS_EX_TRANSPARENT.0, 0);
        }
        assert_eq!(
            FRAME_PAINTS.load(Ordering::SeqCst),
            0,
            "Windows painted a frame over the window"
        );
        assert_eq!(ACTIVATE_LPARAM.load(Ordering::SeqCst), -1);

        assert!(imp::set_through(hwnd, false));
        assert_eq!(imp::style_of(hwnd).1 .0 & WS_EX_TRANSPARENT.0, 0);

        // SAFETY: destroying the test window on its own thread.
        unsafe { DestroyWindow(hwnd) }.expect("the test window closes");
        assert!(!imp::is_guarded(hwnd), "a closed window's guard is dropped");
    }

    #[test]
    fn a_layer_lets_clicks_through_never_activates_and_stays_put() {
        const TITLE: &str = "Dendri layer test";
        let hwnd = winit_like_window(w!("Dendri layer test"));
        assert!(imp::guard(hwnd));
        let area = ScreenRect {
            x: -2600,
            y: -2400,
            width: 640,
            height: 360,
        };
        let covered = ScreenRect {
            height: area.height - imp::FULL_SCREEN_GAP,
            ..area
        };
        assert!(imp::layer(TITLE, area, &[], false));
        let wanted = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
        assert_eq!(imp::style_of(hwnd).1 .0 & wanted, wanted);
        assert_eq!(rect_of(hwnd), covered);

        // SAFETY: test window owned by this thread.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, WS_EX_WINDOWEDGE.0 as isize);
            let _ = SetWindowPos(hwnd, None, -3000, -3000, 50, 40, SWP_NOACTIVATE);
        }
        assert_eq!(
            imp::style_of(hwnd).1 .0 & wanted,
            wanted,
            "a restyle dropped the layer bits"
        );
        assert!(imp::layer(TITLE, area, &[], false));
        assert_eq!(rect_of(hwnd), covered, "the layer went back over its area");

        // While the user draws on it, it catches clicks and still never takes focus.
        assert!(imp::layer(TITLE, area, &[], true));
        let style = imp::style_of(hwnd).1 .0;
        assert_eq!(style & WS_EX_TRANSPARENT.0, 0);
        assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
        // SAFETY: asks a test window of this thread what a click on it would do.
        let answer = unsafe { SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None) };
        assert_eq!(answer.0, MA_NOACTIVATE as isize);
        assert!(imp::click_through(TITLE, true));
        assert_eq!(imp::style_of(hwnd).1 .0 & wanted, wanted);

        // SAFETY: destroying the test window on its own thread.
        unsafe { DestroyWindow(hwnd) }.expect("the test window closes");
    }

    #[test]
    fn a_layer_goes_behind_the_windows_that_stay_in_front() {
        const LAYER: &str = "Dendri stacking test layer";
        const FRONT: &str = "Dendri stacking test front";
        let front = winit_like_window(w!("Dendri stacking test front"));
        let layer = winit_like_window(w!("Dendri stacking test layer"));
        assert!(imp::guard(layer));
        let area = ScreenRect {
            x: -2600,
            y: -2000,
            width: 640,
            height: 360,
        };
        assert!(imp::layer(LAYER, area, &[FRONT], false));
        assert!(imp::is_above(front, layer));
        assert_eq!(rect_of(layer).x, area.x);

        // While the user draws on it, whatever brings the layer forward is undone.
        imp::raise(layer);
        assert!(!imp::is_above(front, layer));
        assert!(imp::layer(LAYER, area, &[FRONT], true));
        assert!(imp::is_above(front, layer));

        // SAFETY: destroying the test windows on their own thread.
        unsafe {
            DestroyWindow(front).expect("the front window closes");
            DestroyWindow(layer).expect("the layer closes");
        }
    }

    fn rect_of(hwnd: HWND) -> ScreenRect {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid out pointer for the test window.
        unsafe { GetWindowRect(hwnd, &mut rect) }.expect("the test window has a rect");
        ScreenRect {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        }
    }

    #[test]
    fn frameless_styles_drop_every_frame_bit() {
        let caption = (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0;
        let style = imp::frameless_style(caption);
        assert_eq!(style & WS_CAPTION.0, 0);
        assert_eq!(style & WS_SYSMENU.0, 0);
        assert_ne!(style & WS_POPUP.0, 0);
        assert_ne!(style & WS_VISIBLE.0, 0);
        let untouched = imp::frameless_ex_style(WS_EX_WINDOWEDGE.0 | WS_EX_LAYERED.0, None, false);
        assert_eq!(untouched, WS_EX_LAYERED.0);
    }
}
