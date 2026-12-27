/*!
    Notifications in the corner of the screen and in Windows' notification
    center. A click on one, or on a button in it, comes back to Dendri while it
    runs.

    Windows shows a notification under the name of an app it knows. The Store
    copy has one from its package. The zip copy writes its own name and icon to
    the user's registry the first time it needs them.
*/

use std::path::Path;
use std::sync::Arc;

use crate::DesktopError;

/// A button under a notification's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// What comes back when it is pressed.
    pub answer: String,
}

/// A notification.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub text: String,
    /// What comes back when the notification itself is clicked.
    pub answer: String,
    pub choices: Vec<Choice>,
    /// Stays on screen until the user answers, with a sound that repeats, for reminders.
    pub stays: bool,
}

/// What hears the answers. Windows calls it on a thread of its own.
pub type OnAnswer = Arc<dyn Fn(String) + Send + Sync>;

/// Shows notifications and hears the answers.
pub struct Notifications {
    inner: imp::Notifications,
}

impl Notifications {
    /** Sets Dendri up to show notifications. `icon` is a picture file for the
    zip copy's name in the notification center; the Store copy has its own. */
    pub fn new(icon: &Path, on_answer: OnAnswer) -> Self {
        Self {
            inner: imp::Notifications::new(icon, on_answer),
        }
    }

    /// Shows `notification`, or says why Windows will not, such as when the user turned them off.
    pub fn show(&self, notification: &Notification) -> Result<(), DesktopError> {
        self.inner.show(notification)
    }
}

/// The notification as the XML Windows takes.
#[cfg_attr(not(windows), allow(dead_code))]
fn as_xml(notification: &Notification) -> String {
    let mut xml = format!(
        "<toast launch=\"{}\"{}><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>",
        escaped(&notification.answer),
        if notification.stays {
            " scenario=\"reminder\""
        } else {
            ""
        },
        escaped(&notification.title),
        escaped(&notification.text),
    );
    if !notification.choices.is_empty() {
        xml.push_str("<actions>");
        for choice in &notification.choices {
            xml.push_str(&format!(
                "<action content=\"{}\" arguments=\"{}\"/>",
                escaped(&choice.label),
                escaped(&choice.answer)
            ));
        }
        xml.push_str("</actions>");
    }
    xml.push_str("</toast>");
    xml
}

/// Text safe inside XML: marks that mean something there written out, and control characters dropped.
fn escaped(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&apos;"),
            '\n' => safe.push_str("&#10;"),
            other if other.is_control() => {}
            other => safe.push(other),
        }
    }
    safe
}

#[cfg(windows)]
mod imp {
    use std::path::Path;
    use std::sync::Mutex;

    use windows::core::{IInspectable, Interface, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::UI::Notifications::{
        NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
        ToastNotifier,
    };

    use super::{as_xml, Notification, OnAnswer};
    use crate::{registry, DesktopError};

    /// What Windows knows the zip copy of Dendri by.
    const APP_ID: &str = "Cresmar.Dendri";
    /// Where an app without a package says its name and icon.
    const APP_IDS: &str = "Software\\Classes\\AppUserModelId";
    const APP_NAME: &str = "Dendri";
    /// Notifications kept so a late click still reaches Dendri.
    const MOST_KEPT: usize = 16;

    pub struct Notifications {
        packaged: bool,
        on_answer: OnAnswer,
        /// Windows drops the click of a notification nobody holds any more.
        shown: Mutex<Vec<ToastNotification>>,
    }

    fn failed(error: windows::core::Error) -> DesktopError {
        DesktopError::Notify(error.message())
    }

    impl Notifications {
        pub fn new(icon: &Path, on_answer: OnAnswer) -> Self {
            let packaged = dendri_core::in_package();
            if !packaged {
                name_this_app(icon);
            }
            Self {
                packaged,
                on_answer,
                shown: Mutex::new(Vec::new()),
            }
        }

        fn notifier(&self) -> windows::core::Result<ToastNotifier> {
            if self.packaged {
                ToastNotificationManager::CreateToastNotifier()
            } else {
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
            }
        }

        pub fn show(&self, notification: &Notification) -> Result<(), DesktopError> {
            let notifier = self.notifier().map_err(failed)?;
            // Windows cannot always say, such as before the first notification; then it is tried.
            let setting = notifier.Setting().unwrap_or(NotificationSetting::Enabled);
            if setting != NotificationSetting::Enabled {
                return Err(DesktopError::Notify(
                    "notifications are turned off in Windows Settings > System > Notifications"
                        .into(),
                ));
            }
            let document = XmlDocument::new().map_err(failed)?;
            document
                .LoadXml(&HSTRING::from(as_xml(notification)))
                .map_err(failed)?;
            let toast = ToastNotification::CreateToastNotification(&document).map_err(failed)?;
            let on_answer = self.on_answer.clone();
            toast
                .Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                    move |_, arguments| {
                        let answer = arguments
                            .ok()?
                            .cast::<ToastActivatedEventArgs>()?
                            .Arguments()?;
                        on_answer(answer.to_string_lossy());
                        Ok(())
                    },
                ))
                .map_err(failed)?;
            notifier.Show(&toast).map_err(failed)?;
            if let Ok(mut shown) = self.shown.lock() {
                if shown.len() >= MOST_KEPT {
                    shown.remove(0);
                }
                shown.push(toast);
            }
            Ok(())
        }
    }

    /// Tells Windows what to call this program in the notification center.
    fn name_this_app(icon: &Path) {
        let key = format!("{APP_IDS}\\{APP_ID}");
        let named = registry::write(&key, "DisplayName", APP_NAME)
            .and_then(|()| registry::write(&key, "IconUri", &icon.display().to_string()));
        if let Err(error) = named {
            tracing::warn!(%error, "notifications may show without Dendri's name");
        }
        // SAFETY: the id is NUL-terminated by HSTRING and copied by Windows.
        let set = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) };
        if let Err(error) = set {
            tracing::warn!(%error, "notifications may not reach Dendri");
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::{Notification, OnAnswer};
    use crate::DesktopError;

    pub struct Notifications;

    impl Notifications {
        pub fn new(_icon: &Path, _on_answer: OnAnswer) -> Self {
            Self
        }

        pub fn show(&self, _notification: &Notification) -> Result<(), DesktopError> {
            Err(DesktopError::Notify(
                "notifications work on Windows only so far".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_anywhere_cannot_break_out_of_the_notification() {
        let notification = Notification {
            title: "Done & \"dusted\"".into(),
            text: "</text><text>5 < 6\u{0}\nnext".into(),
            answer: "open".into(),
            choices: vec![Choice {
                label: "Snooze <10>".into(),
                answer: "snooze:'1'".into(),
            }],
            stays: true,
        };
        let xml = as_xml(&notification);
        assert!(xml.contains("<text>Done &amp; &quot;dusted&quot;</text>"));
        assert!(xml.contains("<text>&lt;/text&gt;&lt;text&gt;5 &lt; 6&#10;next</text>"));
        assert!(xml.contains("scenario=\"reminder\""));
        assert!(xml.contains(
            "<action content=\"Snooze &lt;10&gt;\" arguments=\"snooze:&apos;1&apos;\"/>"
        ));
        assert_eq!(xml.matches("<text>").count(), 2);
    }

    #[test]
    fn a_plain_notification_has_no_buttons_and_leaves_by_itself() {
        let xml = as_xml(&Notification::default());
        assert!(!xml.contains("<actions>"));
        assert!(!xml.contains("scenario"));
    }

    /// Windows takes the XML; showing it needs a signed-in desktop, so only parsing is checked.
    #[cfg(windows)]
    #[test]
    fn windows_reads_the_notification() {
        let xml = as_xml(&Notification {
            title: "Mag-ingat \u{2026} \u{1F600}".into(),
            text: "a & b".into(),
            answer: "open".into(),
            choices: vec![Choice {
                label: "Done".into(),
                answer: "done:1".into(),
            }],
            stays: true,
        });
        let document = windows::Data::Xml::Dom::XmlDocument::new().expect("a document");
        document
            .LoadXml(&windows::core::HSTRING::from(xml))
            .expect("the notification is valid XML");
    }
}
