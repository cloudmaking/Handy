//! Delivery of generated images: save to a folder, copy to the clipboard, and
//! auto-paste into the focused application. Mirrors the text paste pipeline used
//! for transcription so behaviour is consistent across the app.

use crate::input::{self, EnigoState};
use crate::settings::AppSettings;
use std::path::{Path, PathBuf};
use tauri::image::Image;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Build the timestamped filename for a generated image.
///
/// Pure helper kept separate so it can be unit-tested without a running app.
pub fn timestamped_filename(timestamp: i64) -> String {
    format!("handy-image-{timestamp}.png")
}

/// Resolve the directory where generated images should be saved.
///
/// Uses the user-configured directory when set, otherwise falls back to the OS
/// pictures directory under a `Handy` subfolder, and finally to the app data dir.
pub fn resolve_output_dir(app: &AppHandle, settings: &AppSettings) -> PathBuf {
    if let Some(dir) = settings
        .image_output_dir
        .as_ref()
        .filter(|d| !d.trim().is_empty())
    {
        return PathBuf::from(dir);
    }

    if let Ok(pictures) = app.path().picture_dir() {
        return pictures.join("Handy");
    }

    crate::portable::app_data_dir(app)
        .map(|d| d.join("images"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Copy the generated PNG into `dir`, creating it if needed. Returns the final path.
pub fn save_to_folder(temp_png: &Path, dir: &Path, timestamp: i64) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Failed to create output directory {dir:?}: {e}"))?;
    let dest = dir.join(timestamped_filename(timestamp));
    std::fs::copy(temp_png, &dest).map_err(|e| format!("Failed to save image to {dest:?}: {e}"))?;
    Ok(dest)
}

/// Write the PNG at `png_path` onto the system clipboard as an image.
pub fn copy_image_to_clipboard(app: &AppHandle, png_path: &Path) -> Result<(), String> {
    let image = Image::from_path(png_path)
        .map_err(|e| format!("Failed to load image for clipboard: {e}"))?;
    app.clipboard()
        .write_image(&image)
        .map_err(|e| format!("Failed to write image to clipboard: {e}"))
}

/// Place the image on the clipboard and paste it into the focused field.
///
/// Must be called on the main thread because keyboard simulation (enigo) requires
/// it on macOS. Returns an error if the input system is not yet initialized.
pub fn paste_image(app: &AppHandle, png_path: &Path) -> Result<(), String> {
    copy_image_to_clipboard(app, png_path)?;

    let enigo_state = app
        .try_state::<EnigoState>()
        .ok_or_else(|| "Input system not initialized (accessibility permissions?)".to_string())?;
    let mut enigo = enigo_state
        .0
        .lock()
        .map_err(|_| "Enigo lock poisoned".to_string())?;

    // Small delay so the clipboard write settles before the paste keystroke.
    std::thread::sleep(std::time::Duration::from_millis(80));
    input::send_paste_ctrl_v(&mut enigo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamped_filename_format() {
        assert_eq!(
            timestamped_filename(1717362000),
            "handy-image-1717362000.png"
        );
    }

    #[test]
    fn save_to_folder_copies_file_and_creates_dir() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src.png");
        std::fs::write(&src, b"\x89PNG fake").unwrap();
        let out = tmp.path().join("nested").join("out");

        let dest = save_to_folder(&src, &out, 42).unwrap();

        assert_eq!(dest, out.join("handy-image-42.png"));
        assert!(dest.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"\x89PNG fake");
    }
}
