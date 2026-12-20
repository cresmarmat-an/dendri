/*!
    The controls of the window the user is working in, as UI Automation (the
    accessibility interface screen readers use) describes them: each button,
    field, link, tab, menu item and list item with its name and exact place on
    screen. The model reads these beside the screenshot and acts on a control
    by its number, so a click lands on the control itself instead of on a spot
    guessed from pixels. Apps that expose nothing, such as games, leave the
    list empty and the screenshot is all there is.

    The whole list comes back in one cross-process request with its
    properties cached, so even a busy window answers in a moment. Each
    control keeps a handle to itself, so acting on it reaches that very
    control instead of whatever happens to be on top at its spot. The list is
    read through `Reach`, on the thread that owns it.
*/

use crate::ScreenRect;

/// A control in an app's window.
#[derive(Debug, Clone)]
pub struct Control {
    /// What kind of control it is, in words, such as "button" or "text box".
    pub role: &'static str,
    /// Its name as the app gives it, such as "Save"; empty when it has none.
    pub name: String,
    /// Where it is, in physical screen pixels.
    pub rect: ScreenRect,
    /// It takes input; a greyed-out control does not.
    pub enabled: bool,
    /// The control itself, for acting on it directly.
    pub handle: Handle,
}

/** The control itself in UI Automation. It belongs to the thread whose
`Reach` read it, which is why `Control` cannot leave that thread. */
#[derive(Clone, Default)]
pub struct Handle(
    #[cfg(windows)] pub(crate) Option<windows::Win32::UI::Accessibility::IUIAutomationElement>,
);

impl std::fmt::Debug for Handle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Handle")
    }
}

impl Control {
    /// The middle of the control, where a click on it goes.
    pub fn center(&self) -> (i32, i32) {
        (
            self.rect.x + self.rect.width / 2,
            self.rect.y + self.rect.height / 2,
        )
    }
}

/// The controls of one window, top to bottom and left to right.
#[derive(Debug, Clone, Default)]
pub struct Controls {
    /// The window's title, such as "Untitled - Notepad".
    pub window: String,
    pub list: Vec<Control>,
    /// Controls left out because the list was full.
    pub left_out: usize,
}

/** Orders controls the way a reader scans a window, keeps those inside
`area` and big enough to act on, and cuts the list at `limit`. */
pub(crate) fn arranged(
    window: String,
    found: Vec<Control>,
    area: ScreenRect,
    limit: usize,
) -> Controls {
    let mut list: Vec<Control> = found
        .into_iter()
        .filter(|control| control.rect.width >= MIN_SIDE && control.rect.height >= MIN_SIDE)
        .filter(|control| overlaps(control.rect, area))
        .collect();
    list.sort_by_key(|control| (control.rect.y / ROW_HEIGHT, control.rect.x, control.rect.y));
    list.dedup_by(|a, b| a.rect == b.rect && a.name == b.name);
    let left_out = list.len().saturating_sub(limit);
    list.truncate(limit);
    Controls {
        window,
        list,
        left_out,
    }
}

/// Smallest side, in pixels, of a control worth listing; smaller ones are slivers.
const MIN_SIDE: i32 = 4;
/** Controls whose tops are within this many pixels count as one row when
ordering, so a row reads left to right even when its controls are a pixel
or two apart vertically. */
const ROW_HEIGHT: i32 = 8;

fn overlaps(a: ScreenRect, b: ScreenRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

#[cfg(windows)]
pub(crate) mod imp {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        IUIAutomation, IUIAutomationElement, TreeScope_Descendants, TreeScope_Element,
        UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
        UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_DataItemControlTypeId,
        UIA_EditControlTypeId, UIA_HyperlinkControlTypeId, UIA_IsEnabledPropertyId,
        UIA_IsOffscreenPropertyId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
        UIA_NamePropertyId, UIA_RadioButtonControlTypeId, UIA_SliderControlTypeId,
        UIA_SpinnerControlTypeId, UIA_SplitButtonControlTypeId, UIA_TabItemControlTypeId,
        UIA_TreeItemControlTypeId, UIA_CONTROLTYPE_ID,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetTopWindow, GetWindow, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, GA_ROOT, GW_HWNDNEXT,
    };

    use super::{Control, Handle};
    use crate::ScreenRect;

    /// Longest window title read.
    const TITLE_CAPACITY: usize = 512;

    /// The kinds of control the model can act on, and the word for each.
    const ROLES: &[(UIA_CONTROLTYPE_ID, &str)] = &[
        (UIA_ButtonControlTypeId, "button"),
        (UIA_SplitButtonControlTypeId, "split button"),
        (UIA_CheckBoxControlTypeId, "checkbox"),
        (UIA_RadioButtonControlTypeId, "option"),
        (UIA_ComboBoxControlTypeId, "dropdown"),
        (UIA_EditControlTypeId, "text box"),
        (UIA_HyperlinkControlTypeId, "link"),
        (UIA_MenuItemControlTypeId, "menu item"),
        (UIA_TabItemControlTypeId, "tab"),
        (UIA_ListItemControlTypeId, "list item"),
        (UIA_TreeItemControlTypeId, "tree item"),
        (UIA_DataItemControlTypeId, "row"),
        (UIA_SliderControlTypeId, "slider"),
        (UIA_SpinnerControlTypeId, "spinner"),
    ];

    /// The target window's title and every control it shows, read through `automation`.
    pub fn controls(automation: &IUIAutomation) -> (String, Vec<Control>) {
        let Some(hwnd) = target_window() else {
            return (String::new(), Vec::new());
        };
        match read(automation, hwnd) {
            Ok(list) => (title(hwnd), list),
            Err(error) => {
                tracing::debug!(%error, "could not read the window's controls");
                (title(hwnd), Vec::new())
            }
        }
    }

    /** Every control of a window that shows on screen, in one request: the
    properties come cached with the answer, so reading them asks the app nothing more. */
    fn read(automation: &IUIAutomation, hwnd: HWND) -> windows::core::Result<Vec<Control>> {
        // SAFETY: COM calls on a thread with COM set up; every object is released when dropped.
        unsafe {
            let root = automation.ElementFromHandle(hwnd)?;
            let cache = automation.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsEnabledPropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            cache.SetTreeScope(TreeScope_Element)?;
            cache.SetTreeFilter(&automation.ControlViewCondition()?)?;
            let on_screen = automation
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let shown_controls =
                automation.CreateAndCondition(&automation.ControlViewCondition()?, &on_screen)?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, &shown_controls, &cache)?;
            let count = found.Length()?;
            let mut list = Vec::new();
            for index in 0..count {
                if let Some(control) = found
                    .GetElement(index)
                    .ok()
                    .and_then(|element| describe(&element))
                {
                    list.push(control);
                }
            }
            Ok(list)
        }
    }

    /// A control from its cached properties, or none when it is not a kind the model acts on.
    fn describe(element: &IUIAutomationElement) -> Option<Control> {
        // SAFETY: reads properties cached with the element; no call reaches the app.
        unsafe {
            let kind = element.CachedControlType().ok()?;
            let role = ROLES.iter().find(|(id, _)| *id == kind)?.1;
            let rect = element.CachedBoundingRectangle().ok()?;
            let name = element
                .CachedName()
                .map(|name| name.to_string())
                .unwrap_or_default();
            let enabled = element.CachedIsEnabled().is_ok_and(|flag| flag.as_bool());
            Some(Control {
                role,
                name: name.split_whitespace().collect::<Vec<_>>().join(" "),
                rect: ScreenRect {
                    x: rect.left,
                    y: rect.top,
                    width: rect.right - rect.left,
                    height: rect.bottom - rect.top,
                },
                enabled,
                handle: Handle(Some(element.clone())),
            })
        }
    }

    /// The foreground window, or the topmost visible window when that is one of Dendri's own.
    fn target_window() -> Option<HWND> {
        // SAFETY: plain window queries on handles Windows hands out.
        unsafe {
            let foreground = GetForegroundWindow();
            if !foreground.is_invalid() {
                let root = GetAncestor(foreground, GA_ROOT);
                if !root.is_invalid() && !is_ours(root) {
                    return Some(root);
                }
            }
            let mut next = GetTopWindow(None).ok();
            while let Some(window) = next {
                if IsWindowVisible(window).as_bool()
                    && !is_ours(window)
                    && !title(window).is_empty()
                {
                    return Some(window);
                }
                next = GetWindow(window, GW_HWNDNEXT).ok();
            }
            None
        }
    }

    fn is_ours(hwnd: HWND) -> bool {
        let mut process = 0u32;
        // SAFETY: `process` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        // SAFETY: reads this process's id.
        process == unsafe { GetCurrentProcessId() }
    }

    fn title(hwnd: HWND) -> String {
        let mut buffer = [0u16; TITLE_CAPACITY];
        // SAFETY: `buffer` is a valid out buffer whose length the slice passes.
        let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
        let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(name: &str, x: i32, y: i32, width: i32, height: i32) -> Control {
        Control {
            role: "button",
            name: name.into(),
            rect: ScreenRect {
                x,
                y,
                width,
                height,
            },
            enabled: true,
            handle: Handle::default(),
        }
    }

    const SCREEN: ScreenRect = ScreenRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    #[test]
    fn controls_read_in_rows_and_stay_on_screen() {
        let found = vec![
            control("Second row", 10, 100, 80, 24),
            control("Right", 300, 12, 80, 24),
            control("Left", 10, 10, 80, 24),
            control("Off screen", 2_500, 10, 80, 24),
            control("Sliver", 50, 50, 2, 30),
            control("Left", 10, 10, 80, 24),
        ];
        let controls = arranged("Notepad".into(), found, SCREEN, 10);
        let names: Vec<&str> = controls.list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Left", "Right", "Second row"]);
        assert_eq!(controls.left_out, 0);
        assert_eq!(controls.list[0].center(), (50, 22));
    }

    #[test]
    fn a_full_list_says_how_many_were_left_out() {
        let found = (0..5)
            .map(|row| control("Row", 0, row * 30, 50, 20))
            .collect();
        let controls = arranged(String::new(), found, SCREEN, 3);
        assert_eq!(controls.list.len(), 3);
        assert_eq!(controls.left_out, 2);
    }
}
