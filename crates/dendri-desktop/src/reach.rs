/*!
    Acting on other apps without taking the user's pointer. Dendri first asks the
    control itself through UI Automation: press a button, tick a box, pick an
    item, open a menu, show a context menu, scroll a list or set a field's text.
    Where a control offers none of that, the mouse messages go straight to the
    window under the point. Neither moves the real cursor, so the user keeps
    working while Dendri does.

    Some programs read the hardware directly and ignore both: games and other
    full-screen canvases. `Reach` reports those calls as undelivered, and the
    caller decides whether to borrow the real pointer for a moment.
*/

use crate::controls::{arranged, Control, Controls};
use crate::{Button, ScreenRect};

/// How an action reached the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Through the control's own UI Automation pattern, named here.
    Automation(&'static str),
    /// As mouse messages posted to the window under the point.
    Messages,
}

/// The window under a point and the program that owns it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowAt {
    /// The window class, such as `Chrome_WidgetWin_1`.
    pub class: String,
    /// The program's file name without its extension, such as `chrome`.
    pub program: String,
}

impl WindowAt {
    /// Whether any of `names` is this window's class or program, ignoring case.
    pub fn matches<S: AsRef<str>>(&self, names: &[S]) -> bool {
        names.iter().map(|name| name.as_ref().trim()).any(|name| {
            !name.is_empty()
                && (name.eq_ignore_ascii_case(&self.class)
                    || name.eq_ignore_ascii_case(&self.program))
        })
    }
}

/// Which of the two ways may be tried for one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ways {
    pub automation: bool,
    pub messages: bool,
}

impl Ways {
    pub const ALL: Self = Self {
        automation: true,
        messages: true,
    };
    pub const NONE: Self = Self {
        automation: false,
        messages: false,
    };

    pub fn any(self) -> bool {
        self.automation || self.messages
    }
}

/**
    Reaches controls in other apps. Create it on the thread that uses it: it
    sets up COM for that thread and must stay there.
*/
pub struct Reach {
    imp: imp::Reach,
}

impl Reach {
    /// Connects to UI Automation, waiting at most `timeout_ms` for any one app to answer.
    pub fn new(timeout_ms: u32) -> Self {
        Self {
            imp: imp::Reach::new(timeout_ms),
        }
    }

    /// Like `new`, but Dendri's own windows count as apps too, so a test can act on its own window.
    #[cfg(all(test, windows))]
    pub(crate) fn including_own(timeout_ms: u32) -> Self {
        let mut imp = imp::Reach::new(timeout_ms);
        imp.skip_own = false;
        Self { imp }
    }

    /// Whether this system can act on apps without the real pointer at all.
    pub fn available(&self) -> bool {
        cfg!(windows)
    }

    /// The window under a point, skipping Dendri's own.
    pub fn window_at(&self, at: (i32, i32)) -> Option<WindowAt> {
        self.imp.window_at(at)
    }

    /// Clicks at a point `count` times, or returns `None` when no allowed way reached it.
    pub fn click(&self, at: (i32, i32), button: Button, count: u32, ways: Ways) -> Option<Route> {
        self.imp.click(at, button, count.clamp(1, 3), ways)
    }

    /// Scrolls by wheel notches at a point; positive `down` scrolls down, positive `right` right.
    pub fn scroll(&self, at: (i32, i32), down: i32, right: i32, ways: Ways) -> Option<Route> {
        if down == 0 && right == 0 {
            return Some(Route::Messages);
        }
        self.imp.scroll(at, down, right, ways)
    }

    /// Lets the window under a point see the mouse there, for hover effects. Best effort.
    pub fn hover(&self, at: (i32, i32), ways: Ways) -> bool {
        ways.messages && self.imp.hover(at)
    }

    /// Replaces the text of the field at a point. `None` when the field takes no text this way.
    pub fn set_text(&self, at: (i32, i32), text: &str) -> Option<Route> {
        self.imp.set_text(at, text)
    }

    /** The controls of the window the user works in: the foreground window
    unless it is Dendri's own, then the topmost other window. Only those
    showing at least partly inside `area` count, at most `limit` of them.
    Empty where the system has no UI Automation. */
    pub fn controls(&self, area: ScreenRect, limit: usize) -> Controls {
        if limit == 0 {
            return Controls::default();
        }
        let (window, found) = self.imp.controls();
        arranged(window, found, area, limit)
    }

    /** Clicks a listed control through its own UI Automation pattern, the
    control itself rather than whatever is on top at its spot. `None` when it
    has no pattern for this click; then a click at its middle is the way. */
    pub fn click_control(&self, control: &Control, button: Button, count: u32) -> Option<Route> {
        self.imp.click_control(control, button, count.clamp(1, 3))
    }

    /// Replaces the text of a listed field directly. `None` when it takes no text this way.
    pub fn set_control_text(&self, control: &Control, text: &str) -> Option<Route> {
        self.imp.set_control_text(control, text)
    }

    /// Whether the field at a point, or the one that has the keyboard, is a password box.
    pub fn is_password(&self, at: Option<(i32, i32)>) -> bool {
        self.imp.is_password(at)
    }

    /// The selected text where the keyboard is, up to `longest` characters, if the app says.
    #[cfg(windows)]
    pub fn selected_text(&self, longest: usize) -> Option<String> {
        self.imp.selected_text(longest)
    }
}

#[cfg(windows)]
pub(crate) mod imp {
    use std::path::Path;

    use windows::core::{Interface, BSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::SystemServices::{
        MK_LBUTTON, MK_MBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, CUIAutomation8, ExpandCollapseState_Collapsed, ExpandCollapseState_LeafNode,
        IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationElement3,
        IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationScrollPattern,
        IUIAutomationSelectionItemPattern, IUIAutomationTextPattern, IUIAutomationTogglePattern,
        IUIAutomationValuePattern, ScrollAmount, ScrollAmount_LargeDecrement,
        ScrollAmount_LargeIncrement, ScrollAmount_NoAmount, ScrollAmount_SmallDecrement,
        ScrollAmount_SmallIncrement, UIA_DataItemControlTypeId, UIA_ExpandCollapsePatternId,
        UIA_InvokePatternId, UIA_ListItemControlTypeId, UIA_ScrollPatternId,
        UIA_SelectionItemPatternId, UIA_TextPatternId, UIA_TogglePatternId,
        UIA_TreeItemControlTypeId, UIA_ValuePatternId, UIA_CONTROLTYPE_ID, UIA_E_TIMEOUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ChildWindowFromPointEx, GetClassLongW, GetClassNameW, GetTopWindow, GetWindow,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        SystemParametersInfoW, WindowFromPoint, CS_DBLCLKS, CWP_SKIPDISABLED, CWP_SKIPINVISIBLE,
        CWP_SKIPTRANSPARENT, GCL_STYLE, GWL_EXSTYLE, GW_HWNDNEXT, SPI_GETWHEELSCROLLLINES,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WHEEL_DELTA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MBUTTONDBLCLK, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WS_EX_TRANSPARENT,
    };

    use super::{Route, Ways, WindowAt};
    use crate::controls::Control;
    use crate::Button;

    /// Parents above the element under the point that are checked for a pattern.
    const PATTERN_DEPTH: usize = 4;
    /// Lines a wheel notch scrolls when Windows does not say; this is Windows' own default.
    const WHEEL_LINES_WHEN_UNKNOWN: u32 = 3;
    /// What Windows reports when one wheel notch scrolls a whole page.
    const WHEEL_PAGESCROLL: u32 = u32::MAX;
    /// Longest window class name Windows allows, plus its terminator.
    const CLASS_NAME_CAPACITY: usize = 257;
    /// Longest path a program's file name is read from.
    const PROGRAM_PATH_CAPACITY: usize = 1024;

    pub struct Reach {
        automation: Option<IUIAutomation>,
        /// Whether this thread's COM setup is ours to undo.
        com: bool,
        /// Dendri's own windows are passed over; only tests turn this off.
        pub skip_own: bool,
    }

    impl Reach {
        pub fn new(timeout_ms: u32) -> Self {
            // SAFETY: sets up COM for this thread; undone in `Drop` when it succeeded.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            Self {
                automation: connect(timeout_ms),
                com,
                skip_own: true,
            }
        }

        pub fn window_at(&self, at: (i32, i32)) -> Option<WindowAt> {
            let hwnd = window_under(at, self.skip_own)?;
            Some(WindowAt {
                class: class_name(hwnd),
                program: program_name(hwnd).unwrap_or_default(),
            })
        }

        pub fn click(
            &self,
            at: (i32, i32),
            button: Button,
            count: u32,
            ways: Ways,
        ) -> Option<Route> {
            if ways.automation {
                if let Some(route) = self.automation_click(at, button, count) {
                    return Some(route);
                }
            }
            let posted = ways.messages
                && window_under(at, self.skip_own)
                    .is_some_and(|hwnd| post_click(hwnd, at, button, count));
            posted.then_some(Route::Messages)
        }

        pub fn scroll(&self, at: (i32, i32), down: i32, right: i32, ways: Ways) -> Option<Route> {
            if ways.automation {
                if let Some(route) = self.automation_scroll(at, down, right) {
                    return Some(route);
                }
            }
            let posted = ways.messages
                && window_under(at, self.skip_own)
                    .is_some_and(|hwnd| post_scroll(hwnd, at, down, right));
            posted.then_some(Route::Messages)
        }

        pub fn hover(&self, at: (i32, i32)) -> bool {
            let Some(hwnd) = window_under(at, self.skip_own) else {
                return false;
            };
            client_point(hwnd, at).is_some_and(|client| post(hwnd, WM_MOUSEMOVE, 0, client))
        }

        pub fn set_text(&self, at: (i32, i32), text: &str) -> Option<Route> {
            let element = self.element_at(at)?;
            self.set_text_on(&element, at, text)
        }

        pub fn is_password(&self, at: Option<(i32, i32)>) -> bool {
            let element = match at {
                Some(at) => self.element_at(at),
                None => self
                    .automation
                    .as_ref()
                    // SAFETY: a COM call with no arguments.
                    .and_then(|automation| unsafe { automation.GetFocusedElement() }.ok()),
            };
            // SAFETY: a COM call on an element this thread holds.
            element.is_some_and(|element| {
                unsafe { element.CurrentIsPassword() }.is_ok_and(|flag| flag.as_bool())
            })
        }

        /// The selected text where the keyboard is, up to `longest` characters, if the app says.
        pub fn selected_text(&self, longest: usize) -> Option<String> {
            let automation = self.automation.as_ref()?;
            let longest = i32::try_from(longest).unwrap_or(i32::MAX);
            // SAFETY: COM calls on objects this thread holds.
            unsafe {
                let element = automation.GetFocusedElement().ok()?;
                let pattern: IUIAutomationTextPattern =
                    element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
                let ranges = pattern.GetSelection().ok()?;
                let count = ranges.Length().ok()?;
                let parts: Vec<String> = (0..count)
                    .filter_map(|index| ranges.GetElement(index).ok()?.GetText(longest).ok())
                    .map(|text| text.to_string())
                    .collect();
                Some(parts.join("\n"))
            }
        }

        pub fn controls(&self) -> (String, Vec<Control>) {
            match self.automation.as_ref() {
                Some(automation) => crate::controls::imp::controls(automation),
                None => (String::new(), Vec::new()),
            }
        }

        pub fn click_control(
            &self,
            control: &Control,
            button: Button,
            count: u32,
        ) -> Option<Route> {
            let element = control.handle.0.as_ref()?;
            self.act_on(element, control.center(), button, count)
        }

        pub fn set_control_text(&self, control: &Control, text: &str) -> Option<Route> {
            let element = control.handle.0.as_ref()?;
            self.set_text_on(element, control.center(), text)
        }

        /// Sets the text of `element`, or of the nearest parent at `at` that holds text.
        fn set_text_on(
            &self,
            element: &IUIAutomationElement,
            at: (i32, i32),
            text: &str,
        ) -> Option<Route> {
            for element in self.lineage(element, at) {
                // SAFETY: a COM call on an element this thread holds.
                let Ok(value) = (unsafe {
                    element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                }) else {
                    continue;
                };
                // SAFETY: as above.
                let read_only =
                    unsafe { value.CurrentIsReadOnly() }.is_ok_and(|flag| flag.as_bool());
                // SAFETY: as above.
                let password =
                    unsafe { element.CurrentIsPassword() }.is_ok_and(|flag| flag.as_bool());
                if read_only || password {
                    return None;
                }
                focus(&element);
                // SAFETY: as above; the text is copied into a new BSTR for the call.
                return delivered(unsafe { value.SetValue(&BSTR::from(text)) })
                    .then_some(Route::Automation("set its text"));
            }
            None
        }

        fn automation_click(&self, at: (i32, i32), button: Button, count: u32) -> Option<Route> {
            let element = self.element_at(at)?;
            self.act_on(&element, at, button, count)
        }

        /// Clicks `element` through its own pattern, or a parent's that still covers `at`.
        fn act_on(
            &self,
            element: &IUIAutomationElement,
            at: (i32, i32),
            button: Button,
            count: u32,
        ) -> Option<Route> {
            if button == Button::Left {
                focus(element);
            }
            let lineage = self.lineage(element, at);
            match (button, count) {
                (Button::Left, 1) => lineage.iter().find_map(press),
                (Button::Left, 2) => lineage.iter().find_map(open_item),
                (Button::Right, 1) => context_menu(element),
                _ => None,
            }
        }

        fn automation_scroll(&self, at: (i32, i32), down: i32, right: i32) -> Option<Route> {
            let element = self.element_at(at)?;
            let lines = wheel_lines();
            for element in self.lineage(&element, at) {
                // SAFETY: a COM call on an element this thread holds.
                let Ok(scroll) = (unsafe {
                    element.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                }) else {
                    continue;
                };
                // SAFETY: as above.
                let vertical = unsafe { scroll.CurrentVerticallyScrollable() }
                    .is_ok_and(|flag| flag.as_bool());
                // SAFETY: as above.
                let sideways = unsafe { scroll.CurrentHorizontallyScrollable() }
                    .is_ok_and(|flag| flag.as_bool());
                if (down != 0 && !vertical) || (right != 0 && !sideways) {
                    continue;
                }
                let steps = |notches: i32| notches.unsigned_abs().saturating_mul(lines.steps);
                for _ in 0..steps(down) {
                    let amount = lines.amount(down > 0);
                    // SAFETY: as above.
                    if !delivered(unsafe { scroll.Scroll(ScrollAmount_NoAmount, amount) }) {
                        return None;
                    }
                }
                for _ in 0..steps(right) {
                    let amount = lines.amount(right > 0);
                    // SAFETY: as above.
                    if !delivered(unsafe { scroll.Scroll(amount, ScrollAmount_NoAmount) }) {
                        return None;
                    }
                }
                return Some(Route::Automation("scroll it"));
            }
            None
        }

        /// The element under a point, unless it is one of Dendri's own.
        fn element_at(&self, at: (i32, i32)) -> Option<IUIAutomationElement> {
            let automation = self.automation.as_ref()?;
            // SAFETY: a COM call with a plain point.
            let element =
                unsafe { automation.ElementFromPoint(POINT { x: at.0, y: at.1 }) }.ok()?;
            // SAFETY: as above.
            let process = unsafe { element.CurrentProcessId() }.ok()?;
            // SAFETY: reads this process's id.
            let ours =
                u32::try_from(process).is_ok_and(|id| id == unsafe { GetCurrentProcessId() });
            (!ours || !self.skip_own).then_some(element)
        }

        /// The element and the parents that still cover the point, nearest first.
        fn lineage(
            &self,
            element: &IUIAutomationElement,
            at: (i32, i32),
        ) -> Vec<IUIAutomationElement> {
            let mut chain = vec![element.clone()];
            let Some(automation) = self.automation.as_ref() else {
                return chain;
            };
            // SAFETY: a COM call; the walker is released when dropped.
            let Ok(walker) = (unsafe { automation.ControlViewWalker() }) else {
                return chain;
            };
            while chain.len() < PATTERN_DEPTH {
                let Some(last) = chain.last() else { break };
                // SAFETY: as above.
                let Ok(parent) = (unsafe { walker.GetParentElement(last) }) else {
                    break;
                };
                // SAFETY: as above.
                let covers = unsafe { parent.CurrentBoundingRectangle() }
                    .is_ok_and(|rect| contains(rect, at));
                if !covers {
                    break;
                }
                chain.push(parent);
            }
            chain
        }
    }

    impl Drop for Reach {
        fn drop(&mut self) {
            self.automation = None;
            if self.com {
                // SAFETY: balances the successful `CoInitializeEx` on this same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// UI Automation with time limits where Windows offers them, so a hung app cannot hold Dendri.
    fn connect(timeout_ms: u32) -> Option<IUIAutomation> {
        // SAFETY: creates an in-process COM object on a thread with COM set up.
        let limited: windows::core::Result<IUIAutomation2> =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) };
        match limited {
            Ok(automation) => {
                // SAFETY: plain setters on the object just created.
                unsafe {
                    let _ = automation.SetConnectionTimeout(timeout_ms);
                    let _ = automation.SetTransactionTimeout(timeout_ms);
                }
                automation.cast().ok()
            }
            Err(error) => {
                tracing::debug!(%error, "UI Automation without time limits");
                // SAFETY: as above.
                unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                    .inspect_err(|error| tracing::warn!(%error, "UI Automation is not available"))
                    .ok()
            }
        }
    }

    /** Whether a pattern call took effect. A time-out counts: some apps answer
    only after the dialog the call opened is closed, so the call did happen. */
    fn delivered(result: windows::core::Result<()>) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => error.code().0 as u32 == UIA_E_TIMEOUT,
        }
    }

    fn contains(rect: RECT, (x, y): (i32, i32)) -> bool {
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    }

    fn control_type(element: &IUIAutomationElement) -> Option<UIA_CONTROLTYPE_ID> {
        // SAFETY: a COM call on an element this thread holds.
        unsafe { element.CurrentControlType() }.ok()
    }

    fn is_item(element: &IUIAutomationElement) -> bool {
        control_type(element).is_some_and(|kind| {
            [
                UIA_ListItemControlTypeId,
                UIA_TreeItemControlTypeId,
                UIA_DataItemControlTypeId,
            ]
            .contains(&kind)
        })
    }

    /// Gives an element keyboard focus, which also brings its window forward, so typing lands there.
    fn focus(element: &IUIAutomationElement) {
        // SAFETY: a COM call on an element this thread holds.
        let focusable =
            unsafe { element.CurrentIsKeyboardFocusable() }.is_ok_and(|flag| flag.as_bool());
        if focusable {
            // SAFETY: as above.
            if let Err(error) = unsafe { element.SetFocus() } {
                tracing::debug!(%error, "could not focus the element");
            }
        }
    }

    /// What a single left click does to this element, done through its own pattern.
    fn press(element: &IUIAutomationElement) -> Option<Route> {
        if is_item(element) {
            // SAFETY: a COM call on an element this thread holds.
            if let Ok(item) = unsafe {
                element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
            } {
                // SAFETY: as above.
                return delivered(unsafe { item.Select() })
                    .then_some(Route::Automation("select it"));
            }
        }
        // SAFETY: as above.
        if let Ok(toggle) = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        } {
            // SAFETY: as above.
            return delivered(unsafe { toggle.Toggle() }).then_some(Route::Automation("toggle it"));
        }
        // SAFETY: as above.
        if let Ok(invoke) = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        } {
            // SAFETY: as above.
            return delivered(unsafe { invoke.Invoke() }).then_some(Route::Automation("press it"));
        }
        // SAFETY: as above.
        if let Ok(expand) = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )
        } {
            // SAFETY: as above.
            let state = unsafe { expand.CurrentExpandCollapseState() }.ok()?;
            if state == ExpandCollapseState_LeafNode {
                return None;
            }
            let result = if state == ExpandCollapseState_Collapsed {
                // SAFETY: as above.
                unsafe { expand.Expand() }
            } else {
                // SAFETY: as above.
                unsafe { expand.Collapse() }
            };
            return delivered(result).then_some(Route::Automation("open or close it"));
        }
        // SAFETY: as above.
        if let Ok(item) = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            )
        } {
            // SAFETY: as above.
            return delivered(unsafe { item.Select() }).then_some(Route::Automation("select it"));
        }
        None
    }

    /// A double click on a list, tree or grid item opens it, which its Invoke pattern does.
    fn open_item(element: &IUIAutomationElement) -> Option<Route> {
        if !is_item(element) {
            return None;
        }
        // SAFETY: a COM call on an element this thread holds.
        let invoke = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        }
        .ok()?;
        // SAFETY: as above.
        delivered(unsafe { invoke.Invoke() }).then_some(Route::Automation("open it"))
    }

    fn context_menu(element: &IUIAutomationElement) -> Option<Route> {
        let element: IUIAutomationElement3 = element.cast().ok()?;
        // SAFETY: a COM call on an element this thread holds.
        delivered(unsafe { element.ShowContextMenu() })
            .then_some(Route::Automation("show its menu"))
    }

    /// How far one wheel notch scrolls, from the user's own Windows setting.
    struct WheelLines {
        steps: u32,
        page: bool,
    }

    impl WheelLines {
        fn amount(&self, forward: bool) -> ScrollAmount {
            match (self.page, forward) {
                (true, true) => ScrollAmount_LargeIncrement,
                (true, false) => ScrollAmount_LargeDecrement,
                (false, true) => ScrollAmount_SmallIncrement,
                (false, false) => ScrollAmount_SmallDecrement,
            }
        }
    }

    fn wheel_lines() -> WheelLines {
        let mut lines: u32 = WHEEL_LINES_WHEN_UNKNOWN;
        // SAFETY: `lines` is a valid u32 the call writes into.
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some(std::ptr::from_mut(&mut lines).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if read.is_err() {
            lines = WHEEL_LINES_WHEN_UNKNOWN;
        }
        if lines == WHEEL_PAGESCROLL {
            return WheelLines {
                steps: 1,
                page: true,
            };
        }
        WheelLines {
            steps: lines.max(1),
            page: false,
        }
    }

    fn is_ours(hwnd: HWND) -> bool {
        let mut process = 0u32;
        // SAFETY: `process` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        // SAFETY: reads this process's id.
        process == unsafe { GetCurrentProcessId() }
    }

    fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked = 0u32;
        // SAFETY: `cloaked` is a valid u32 whose size is passed.
        let read = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                std::ptr::from_mut(&mut cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        read.is_ok() && cloaked != 0
    }

    /// Whether a top-level window could be the one a click at `at` lands on.
    fn takes_point(hwnd: HWND, at: (i32, i32), skip_own: bool) -> bool {
        // SAFETY: plain reads of a window handle Windows handed out.
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        // SAFETY: as above.
        let see_through =
            unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0;
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid out pointer.
        let measured = unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok();
        visible
            && !see_through
            && measured
            && contains(rect, at)
            && !is_cloaked(hwnd)
            && !(skip_own && is_ours(hwnd))
    }

    /** The deepest window under a point that is not Dendri's. Dendri's windows
    may sit on top, so this walks the windows below them in stacking order. */
    pub fn window_under(at: (i32, i32), skip_own: bool) -> Option<HWND> {
        let point = POINT { x: at.0, y: at.1 };
        // SAFETY: plain hit test.
        let hit = unsafe { WindowFromPoint(point) };
        if !hit.is_invalid() && !(skip_own && is_ours(hit)) {
            return Some(hit);
        }
        // SAFETY: lists top-level windows in stacking order.
        let mut next = unsafe { GetTopWindow(None) }.ok();
        while let Some(top) = next {
            if takes_point(top, at, skip_own) {
                return Some(deepest_child(top, at));
            }
            // SAFETY: as above.
            next = unsafe { GetWindow(top, GW_HWNDNEXT) }.ok();
        }
        None
    }

    fn deepest_child(top: HWND, at: (i32, i32)) -> HWND {
        let mut deepest = top;
        loop {
            let Some(client) = client_point(deepest, at) else {
                return deepest;
            };
            // SAFETY: a hit test inside a window Windows handed out.
            let child = unsafe {
                ChildWindowFromPointEx(
                    deepest,
                    client,
                    CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
                )
            };
            if child.is_invalid() || child == deepest {
                return deepest;
            }
            deepest = child;
        }
    }

    fn client_point(hwnd: HWND, at: (i32, i32)) -> Option<POINT> {
        let mut point = POINT { x: at.0, y: at.1 };
        // SAFETY: `point` is a valid in and out pointer.
        unsafe { ScreenToClient(hwnd, &mut point) }
            .as_bool()
            .then_some(point)
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buffer = [0u16; CLASS_NAME_CAPACITY];
        // SAFETY: `buffer` is a valid out buffer whose length the slice passes.
        let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
        let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
    }

    pub(crate) fn program_name(hwnd: HWND) -> Option<String> {
        let mut process = 0u32;
        // SAFETY: `process` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        // SAFETY: asks only for the right to read the program's name.
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }.ok()?;
        let mut buffer = vec![0u16; PROGRAM_PATH_CAPACITY];
        let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: `buffer` holds `length` u16s and `length` is a valid in and out pointer.
        let read = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        };
        // SAFETY: closes the handle opened above, once.
        let _ = unsafe { CloseHandle(handle) };
        read.ok()?;
        let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
        let path = String::from_utf16_lossy(&buffer[..length]);
        Path::new(&path)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
    }

    /// Packs a point into a mouse message's `LPARAM`, low word x and high word y.
    fn packed(point: POINT) -> isize {
        let low = u32::from(point.x as u16);
        let high = u32::from(point.y as u16);
        ((high << 16) | low) as i32 as isize
    }

    fn post(hwnd: HWND, message: u32, wparam: usize, point: POINT) -> bool {
        // SAFETY: posts a plain mouse message; nothing points into this process.
        unsafe { PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(packed(point))) }.is_ok()
    }

    struct ButtonMessages {
        down: u32,
        up: u32,
        double: u32,
        held: MODIFIERKEYS_FLAGS,
    }

    fn button_messages(button: Button) -> Option<ButtonMessages> {
        match button {
            Button::Left => Some(ButtonMessages {
                down: WM_LBUTTONDOWN,
                up: WM_LBUTTONUP,
                double: WM_LBUTTONDBLCLK,
                held: MK_LBUTTON,
            }),
            Button::Right => Some(ButtonMessages {
                down: WM_RBUTTONDOWN,
                up: WM_RBUTTONUP,
                double: WM_RBUTTONDBLCLK,
                held: MK_RBUTTON,
            }),
            Button::Middle => Some(ButtonMessages {
                down: WM_MBUTTONDOWN,
                up: WM_MBUTTONUP,
                double: WM_MBUTTONDBLCLK,
                held: MK_MBUTTON,
            }),
            _ => None,
        }
    }

    fn takes_double_clicks(hwnd: HWND) -> bool {
        // SAFETY: plain read of a window class's style.
        (unsafe { GetClassLongW(hwnd, GCL_STYLE) } & CS_DBLCLKS.0) != 0
    }

    /// Posts the messages Windows itself sends for a click, in the same order.
    fn post_click(hwnd: HWND, at: (i32, i32), button: Button, count: u32) -> bool {
        let Some(messages) = button_messages(button) else {
            return false;
        };
        let Some(client) = client_point(hwnd, at) else {
            return false;
        };
        let double = takes_double_clicks(hwnd);
        let held = messages.held.0 as usize;
        let mut sent = post(hwnd, WM_MOUSEMOVE, 0, client);
        for index in 0..count {
            let press = if index == 1 && double {
                messages.double
            } else {
                messages.down
            };
            sent &= post(hwnd, press, held, client);
            sent &= post(hwnd, messages.up, 0, client);
        }
        sent
    }

    /// Posts wheel messages; a wheel message carries screen coordinates, not client ones.
    fn post_scroll(hwnd: HWND, at: (i32, i32), down: i32, right: i32) -> bool {
        let screen = POINT { x: at.0, y: at.1 };
        let notch = WHEEL_DELTA as i32;
        let wheel = |message: u32, notches: i32, forward_sign: i32| {
            let delta = (notch * forward_sign) as i16 as u16;
            let wparam = (usize::from(delta)) << 16;
            (0..notches.unsigned_abs()).all(|_| post(hwnd, message, wparam, screen))
        };
        let vertical = down == 0 || wheel(WM_MOUSEWHEEL, down, -down.signum());
        let sideways = right == 0 || wheel(WM_MOUSEHWHEEL, right, right.signum());
        vertical && sideways
    }

    #[cfg(test)]
    mod tests {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc;
        use std::thread;
        use std::time::{Duration, Instant};

        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
            GetMessageW, GetWindowTextW, PostMessageW, PostQuitMessage, RegisterClassW,
            TranslateMessage, BN_CLICKED, HMENU, MSG, WINDOW_EX_STYLE, WM_CLOSE, WM_COMMAND,
            WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WNDCLASSW, WS_CHILD, WS_EX_TOPMOST, WS_POPUP,
            WS_VISIBLE,
        };

        use super::packed;
        use crate::reach::{Reach, Route, Ways};
        use crate::Button;

        /// Button presses the test window's parent was told about.
        static PRESSES: AtomicUsize = AtomicUsize::new(0);
        /// Left button downs the plain canvas received.
        static CANVAS_DOWNS: AtomicUsize = AtomicUsize::new(0);
        /// Left button ups the plain canvas received.
        static CANVAS_UPS: AtomicUsize = AtomicUsize::new(0);
        /// Where the test window sits on screen.
        const ORIGIN: (i32, i32) = (200, 200);
        /// The size of each child in the test window.
        const CHILD: (i32, i32) = (120, 40);
        /// Space around each child.
        const GAP: i32 = 10;
        /// How long posted messages get to arrive.
        const ARRIVAL: Duration = Duration::from_secs(3);
        /// How long one automation call may take in the test.
        const AUTOMATION_TIMEOUT_MS: u32 = 2000;

        unsafe extern "system" fn parent_proc(
            hwnd: HWND,
            message: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            match message {
                WM_COMMAND if (wparam.0 >> 16) as u32 == BN_CLICKED => {
                    PRESSES.fetch_add(1, Ordering::SeqCst);
                }
                WM_DESTROY => unsafe { PostQuitMessage(0) },
                _ => {}
            }
            // SAFETY: default handling for the test window.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }

        unsafe extern "system" fn canvas_proc(
            hwnd: HWND,
            message: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            match message {
                WM_LBUTTONDOWN => {
                    CANVAS_DOWNS.fetch_add(1, Ordering::SeqCst);
                }
                WM_LBUTTONUP => {
                    CANVAS_UPS.fetch_add(1, Ordering::SeqCst);
                }
                _ => {}
            }
            // SAFETY: default handling for the test window.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }

        fn register(class: PCWSTR, proc: windows::Win32::UI::WindowsAndMessaging::WNDPROC) {
            let description = WNDCLASSW {
                lpfnWndProc: proc,
                lpszClassName: class,
                ..Default::default()
            };
            // SAFETY: the class struct is valid; registering twice only fails harmlessly.
            unsafe { RegisterClassW(&description) };
        }

        fn child(parent: HWND, class: PCWSTR, slot: i32) -> HWND {
            // SAFETY: plain child window creation under a window this thread owns.
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!(""),
                    WS_CHILD | WS_VISIBLE,
                    GAP + slot * (CHILD.0 + GAP),
                    GAP,
                    CHILD.0,
                    CHILD.1,
                    Some(parent),
                    Some(HMENU(std::ptr::null_mut())),
                    None,
                    None,
                )
            }
            .expect("a test child opens")
        }

        /// The screen point at the middle of a child slot.
        fn middle_of(slot: i32) -> (i32, i32) {
            (
                ORIGIN.0 + GAP + slot * (CHILD.0 + GAP) + CHILD.0 / 2,
                ORIGIN.1 + GAP + CHILD.1 / 2,
            )
        }

        /// Opens a topmost window with a button, a plain canvas and an edit box on its own thread.
        fn open_app() -> (thread::JoinHandle<()>, isize, isize) {
            let (sender, receiver) = mpsc::channel();
            let app = thread::spawn(move || {
                let parent_class = w!("DendriReachTestParent");
                let canvas_class = w!("DendriReachTestCanvas");
                register(parent_class, Some(parent_proc));
                register(canvas_class, Some(canvas_proc));
                // SAFETY: plain window creation with a registered class and no parent.
                let parent = unsafe {
                    CreateWindowExW(
                        WS_EX_TOPMOST,
                        parent_class,
                        w!("Dendri reach test"),
                        WS_POPUP | WS_VISIBLE,
                        ORIGIN.0,
                        ORIGIN.1,
                        GAP + 3 * (CHILD.0 + GAP),
                        CHILD.1 + 2 * GAP,
                        None,
                        None,
                        None,
                        None,
                    )
                }
                .expect("the test window opens");
                child(parent, w!("BUTTON"), 0);
                child(parent, canvas_class, 1);
                let edit = child(parent, w!("EDIT"), 2);
                sender
                    .send((parent.0 as isize, edit.0 as isize))
                    .expect("the test reads the window handles");
                let mut message = MSG::default();
                // SAFETY: a plain message loop for windows this thread owns.
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
                    // SAFETY: as above.
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                // SAFETY: the window may already be gone; failing then is harmless.
                let _ = unsafe { DestroyWindow(parent) };
            });
            let (parent, edit) = receiver.recv().expect("the test window opens");
            (app, parent, edit)
        }

        fn wait_for(done: impl Fn() -> bool) -> bool {
            let started = Instant::now();
            while started.elapsed() < ARRIVAL {
                if done() {
                    return true;
                }
                thread::sleep(Duration::from_millis(20));
            }
            done()
        }

        fn cursor() -> POINT {
            let mut point = POINT::default();
            // SAFETY: writes the cursor position into a local.
            unsafe { GetCursorPos(&mut point) }.expect("the cursor position is readable");
            point
        }

        fn text_of(hwnd: HWND) -> String {
            let mut buffer = [0u16; 64];
            // SAFETY: the buffer outlives the call and its length is passed with it.
            let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
            String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
        }

        #[test]
        fn a_point_packs_like_makelparam() {
            assert_eq!(packed(POINT { x: 10, y: 20 }), (20 << 16) | 10);
            assert_eq!(packed(POINT { x: 0, y: 0 }), 0);
        }

        #[test]
        fn controls_are_worked_without_moving_the_real_pointer() {
            let (app, parent, edit) = open_app();
            let parent = HWND(parent as *mut _);
            let edit = HWND(edit as *mut _);
            let reach = Reach::including_own(AUTOMATION_TIMEOUT_MS);
            let pointer_before = cursor();

            let pressed = reach.click(middle_of(0), Button::Left, 1, Ways::ALL);
            assert_eq!(pressed, Some(Route::Automation("press it")));
            assert!(
                wait_for(|| PRESSES.load(Ordering::SeqCst) == 1),
                "the button was pressed once"
            );

            let tapped = reach.click(middle_of(1), Button::Left, 1, Ways::ALL);
            assert_eq!(
                tapped,
                Some(Route::Messages),
                "a plain canvas has no pattern to use"
            );
            assert!(
                wait_for(|| CANVAS_DOWNS.load(Ordering::SeqCst) == 1
                    && CANVAS_UPS.load(Ordering::SeqCst) == 1),
                "the canvas got one press and one release"
            );

            let typed = reach.set_text(middle_of(2), "hello from dendri");
            assert_eq!(typed, Some(Route::Automation("set its text")));
            assert!(wait_for(|| text_of(edit) == "hello from dendri"));

            assert_eq!(
                reach.click(middle_of(1), Button::Left, 1, Ways::NONE),
                None,
                "nothing is tried when no way is allowed"
            );
            let pointer_after = cursor();
            assert_eq!(
                (pointer_before.x, pointer_before.y),
                (pointer_after.x, pointer_after.y),
                "the real pointer never moved"
            );

            // SAFETY: asks the window's own thread to close it.
            unsafe { PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0)) }
                .expect("the test window takes WM_CLOSE");
            app.join().expect("the test window's thread ends");
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Route, Ways, WindowAt};
    use crate::controls::Control;
    use crate::Button;

    /// Elsewhere Dendri has no way past the real pointer yet, so every call reports undelivered.
    pub struct Reach;

    impl Reach {
        pub fn new(_timeout_ms: u32) -> Self {
            Self
        }

        pub fn window_at(&self, _at: (i32, i32)) -> Option<WindowAt> {
            None
        }

        pub fn is_password(&self, _at: Option<(i32, i32)>) -> bool {
            false
        }

        pub fn click(
            &self,
            _at: (i32, i32),
            _button: Button,
            _count: u32,
            _ways: Ways,
        ) -> Option<Route> {
            None
        }

        pub fn scroll(
            &self,
            _at: (i32, i32),
            _down: i32,
            _right: i32,
            _ways: Ways,
        ) -> Option<Route> {
            None
        }

        pub fn hover(&self, _at: (i32, i32)) -> bool {
            false
        }

        pub fn set_text(&self, _at: (i32, i32), _text: &str) -> Option<Route> {
            None
        }

        pub fn controls(&self) -> (String, Vec<Control>) {
            (String::new(), Vec::new())
        }

        pub fn click_control(
            &self,
            _control: &Control,
            _button: Button,
            _count: u32,
        ) -> Option<Route> {
            None
        }

        pub fn set_control_text(&self, _control: &Control, _text: &str) -> Option<Route> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Ways, WindowAt};

    #[test]
    fn a_window_matches_by_class_or_program_ignoring_case() {
        let window = WindowAt {
            class: "UnityWndClass".into(),
            program: "Game".into(),
        };
        assert!(window.matches(&["unitywndclass"]));
        assert!(window.matches(&[" game "]));
        assert!(!window.matches(&[String::from("chrome"), String::new()]));
    }

    #[test]
    fn no_ways_means_nothing_may_be_tried() {
        assert!(!Ways::NONE.any());
        assert!(Ways::ALL.any());
    }
}
