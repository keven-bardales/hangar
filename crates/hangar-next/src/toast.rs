//! Desktop notifications on Windows: Windows' own toasts, as the GTK window shows them, under
//! the same application id so both windows replace each other's toast of a session. A click
//! reaches the window through [`clicks`], which hands it the session's id.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::core::{HSTRING, IInspectable, Result, w};

const APP: &str = "dev.keven.Hangar";
const GROUP: &str = "sessions";

/// Where a click on a toast goes: the sender of the window's [`clicks`] stream.
static CLICKED: OnceLock<Mutex<Option<Sender<String>>>> = OnceLock::new();

/// The toasts on screen by session; a click is only reported while its toast is alive.
static SHOWN: OnceLock<Mutex<Vec<(String, ToastNotification)>>> = OnceLock::new();

fn lock<T>(
    cell: &'static OnceLock<Mutex<T>>,
    empty: fn() -> T,
) -> std::sync::MutexGuard<'static, T> {
    cell.get_or_init(|| Mutex::new(empty())).lock().unwrap_or_else(|e| e.into_inner())
}

/// The ids of the sessions whose toast was clicked, from now on.
pub fn clicks() -> Receiver<String> {
    let (sender, receiver) = channel();
    *lock(&CLICKED, || None) = Some(sender);
    receiver
}

/// Windows drops the toasts of a program it does not know. This is what a program without an
/// installer package has to write to be known.
fn register() -> Result<()> {
    let name: Vec<u16> = "Hangar".encode_utf16().chain([0]).collect();
    // SAFETY: the data pointer and its length in bytes describe `name`, which outlives the call.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Classes\\AppUserModelId\\dev.keven.Hangar"),
            w!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr().cast()),
            (name.len() * 2) as u32,
        )
    }
    .ok()
}

/// The text of a toast. Session names are free text, so XML's own characters are escaped, and
/// the control characters XML forbids are dropped.
fn toast_xml(title: &str, body: &str) -> String {
    let safe = |text: &str| -> String {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    };
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>\
         </binding></visual><audio silent=\"true\"/></toast>",
        safe(title),
        safe(body)
    )
}

/// Shows a notification of the session `pane`, in place of its previous one.
pub fn show(pane: &str, title: &str, body: &str) -> Result<()> {
    register()?;
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(toast_xml(title, body)))?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.SetTag(&HSTRING::from(pane))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    let id = pane.to_string();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
        // Windows calls this on a thread of its own; the window hears it through the channel.
        if let Some(sender) = lock(&CLICKED, || None).as_ref() {
            let _ = sender.send(id.clone());
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
    let mut shown = lock(&SHOWN, Vec::new);
    shown.retain(|(p, _)| p != pane);
    shown.push((pane.to_string(), toast));
    Ok(())
}

/// Takes a session's toast back, once its session was opened.
pub fn withdraw(pane: &str) {
    let mut shown = lock(&SHOWN, Vec::new);
    let before = shown.len();
    shown.retain(|(p, _)| p != pane);
    if shown.len() != before
        && let Ok(history) = ToastNotificationManager::History()
    {
        let _ = history.RemoveGroupedTagWithId(
            &HSTRING::from(pane),
            &HSTRING::from(GROUP),
            &HSTRING::from(APP),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_name_cannot_break_the_toast() {
        let xml = XmlDocument::new().unwrap();
        xml.LoadXml(&HSTRING::from(toast_xml("a <b> & \u{1}\"c\"", "x"))).unwrap();
        assert_eq!(xml.InnerText().unwrap().to_string(), "a <b> & \"c\"x");
        // Hangar plays its own chime, so the system's toast sound stays off.
        assert!(toast_xml("a", "b").contains("<audio silent=\"true\"/>"));
    }
}
