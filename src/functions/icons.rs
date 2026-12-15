use crate::app::TrayStatus;
use anyhow::{Context, Result};
use image::{load_from_memory_with_format, ImageFormat};
use tray_icon::Icon;

const DOWNLOADING: &[u8] = include_bytes!("../../assets/tray/downloading.ico");
const DISABLED: &[u8] = include_bytes!("../../assets/tray/disabled.ico");
const ERROR: &[u8] = include_bytes!("../../assets/tray/error.ico");
const WATCHING: &[u8] = include_bytes!("../../assets/tray/watching.ico");

pub fn status_icon(status: TrayStatus) -> Result<Icon> {
    let bytes = match status {
        TrayStatus::Watching => WATCHING,
        TrayStatus::Downloading => DOWNLOADING,
        TrayStatus::Error => ERROR,
        TrayStatus::Disabled => DISABLED,
    };
    let image = load_from_memory_with_format(bytes, ImageFormat::Ico)
        .with_context(|| format!("unable to decode {} tray icon", status.label()))?;
    let rgba = image.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    Icon::from_rgba(rgba.into_raw(), width, height)
        .with_context(|| format!("unable to create {} tray icon", status.label()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_status_icons_decode() {
        for status in [
            TrayStatus::Watching,
            TrayStatus::Downloading,
            TrayStatus::Error,
            TrayStatus::Disabled,
        ] {
            status_icon(status).unwrap();
        }
    }
}
