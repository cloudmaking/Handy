use crate::managers::image_model::{ImageModelInfo, ImageModelManager};
use crate::settings::{get_settings, write_settings};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

/// Absolute path to the directory where downloaded image models are stored.
fn image_models_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    crate::portable::app_data_dir(app)
        .map(|d| d.join("image-models"))
        .map_err(|e| format!("Failed to resolve app data directory: {e}"))
}

#[tauri::command]
#[specta::specta]
pub async fn get_available_image_models(
    image_model_manager: State<'_, Arc<ImageModelManager>>,
) -> Result<Vec<ImageModelInfo>, String> {
    Ok(image_model_manager.get_available_models())
}

#[tauri::command]
#[specta::specta]
pub async fn download_image_model(
    app_handle: AppHandle,
    image_model_manager: State<'_, Arc<ImageModelManager>>,
    model_id: String,
) -> Result<(), String> {
    let result = image_model_manager
        .download_model(&model_id)
        .await
        .map_err(|e| e.to_string());

    if let Err(ref error) = result {
        let _ = app_handle.emit(
            "image-model-download-failed",
            serde_json::json!({ "model_id": &model_id, "error": error }),
        );
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_image_download(
    image_model_manager: State<'_, Arc<ImageModelManager>>,
    model_id: String,
) -> Result<(), String> {
    image_model_manager
        .cancel_download(&model_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_image_model(
    app_handle: AppHandle,
    image_model_manager: State<'_, Arc<ImageModelManager>>,
    model_id: String,
) -> Result<(), String> {
    // Clear the selection if we are deleting the active model.
    let settings = get_settings(&app_handle);
    if settings.selected_image_model == model_id {
        let mut settings = settings;
        settings.selected_image_model = String::new();
        write_settings(&app_handle, settings);
    }

    image_model_manager
        .delete_model(&model_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn set_active_image_model(
    app_handle: AppHandle,
    image_model_manager: State<'_, Arc<ImageModelManager>>,
    model_id: String,
) -> Result<(), String> {
    let info = image_model_manager
        .get_model_info(&model_id)
        .ok_or_else(|| format!("Image model not found: {model_id}"))?;
    if !info.is_downloaded {
        return Err(format!("Image model not downloaded: {model_id}"));
    }

    let mut settings = get_settings(&app_handle);
    settings.selected_image_model = model_id;
    write_settings(&app_handle, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_current_image_model(app_handle: AppHandle) -> Result<String, String> {
    Ok(get_settings(&app_handle).selected_image_model)
}

/// Return the folder where downloaded image models live, so the UI can show it
/// and let advanced users drop in their own `.gguf` models.
#[tauri::command]
#[specta::specta]
pub async fn get_image_models_dir(app_handle: AppHandle) -> Result<String, String> {
    Ok(image_models_dir(&app_handle)?.to_string_lossy().to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn open_image_models_dir(app_handle: AppHandle) -> Result<(), String> {
    let dir = image_models_dir(&app_handle)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create models directory: {e}"))?;
    app_handle
        .opener()
        .open_path(dir.to_string_lossy().to_string(), None::<String>)
        .map_err(|e| format!("Failed to open models folder: {e}"))
}

#[tauri::command]
#[specta::specta]
pub async fn set_image_output_dir(
    app_handle: AppHandle,
    path: Option<String>,
) -> Result<(), String> {
    let mut settings = get_settings(&app_handle);
    settings.image_output_dir = path.filter(|p| !p.trim().is_empty());
    write_settings(&app_handle, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_image_auto_paste(app_handle: AppHandle, enabled: bool) -> Result<(), String> {
    let mut settings = get_settings(&app_handle);
    settings.image_auto_paste = enabled;
    write_settings(&app_handle, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_image_save_to_folder(app_handle: AppHandle, enabled: bool) -> Result<(), String> {
    let mut settings = get_settings(&app_handle);
    settings.image_save_to_folder = enabled;
    write_settings(&app_handle, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_image_copy_to_clipboard(
    app_handle: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    let mut settings = get_settings(&app_handle);
    settings.image_copy_to_clipboard = enabled;
    write_settings(&app_handle, settings);
    Ok(())
}
