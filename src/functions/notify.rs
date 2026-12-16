use crate::winapi::ComGuard;
use anyhow::Result;
use windows::{
    core::{w, HSTRING},
    Data::Xml::Dom::XmlDocument,
    Win32::{
        Foundation::WIN32_ERROR,
        System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_WRITE,
            REG_OPTION_NON_VOLATILE, REG_SZ,
        },
    },
    UI::Notifications::{ToastNotification, ToastNotificationManager},
};

/// AppUserModelId used to route our toasts. It must be registered under HKCU
/// for an unpackaged desktop app before `CreateToastNotifierWithId` works.
const AUMID: &str = "OvernightDaemon.Toast";

pub fn ensure_registered() {
    unsafe {
        let mut key = windows::Win32::System::Registry::HKEY::default();
        let code = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Classes\\AppUserModelId\\OvernightDaemon.Toast"),
            None,
            w!(""),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if code != WIN32_ERROR(0) {
            log::warn!("unable to register notification app id: code {}", code.0);
            return;
        }
        let display: Vec<u16> = "Overnight Daemon"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = std::slice::from_raw_parts(display.as_ptr() as *const u8, display.len() * 2);
        let code = RegSetValueExW(key, w!("DisplayName"), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        if code != WIN32_ERROR(0) {
            log::warn!("unable to set notification display name: code {}", code.0);
        }
    }
}

pub fn toast(title: &str, body: &str) -> Result<()> {
    let _com = ComGuard::new();
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\">\
         <text>{}</text><text>{}</text></binding></visual></toast>",
        escape_xml(title),
        escape_xml(body)
    );
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml.as_str()))?;
    let notification = ToastNotification::CreateToastNotification(&document)?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    notifier.Show(&notification)?;
    Ok(())
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_xml_text() {
        assert_eq!(
            escape_xml("a<b>&\"c\" & 'd'"),
            "a&lt;b&gt;&amp;&quot;c&quot; &amp; &apos;d&apos;"
        );
    }
}
