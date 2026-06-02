use crate::managers::downloader::{download_file, DownloadOutcome};
use crate::settings::{get_settings, write_settings};
use anyhow::Result;
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Metadata describing a downloadable local text-to-image model.
///
/// This mirrors the transcription [`crate::managers::model::ModelInfo`] so the
/// frontend model-picker can present the same kind of stats (size, speed,
/// quality, recommended hardware) that users rely on when choosing a model.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ImageModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub filename: String,
    pub url: Option<String>,
    pub sha256: Option<String>,
    pub size_mb: u64,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub partial_size: u64,
    /// 0.0..1.0 — higher means better image quality.
    pub quality_score: f32,
    /// 0.0..1.0 — higher means faster generation.
    pub speed_score: f32,
    /// Recommended amount of system/unified RAM (GB) for a comfortable experience.
    pub recommended_ram_gb: u32,
    /// Default number of sampling steps for this model.
    pub default_steps: u32,
    /// Default classifier-free guidance scale. Turbo/few-step models use ~1.0.
    pub default_cfg: f32,
    /// Default output dimensions in pixels.
    pub default_width: u32,
    pub default_height: u32,
    /// Whether this is the recommended model for new users.
    pub is_recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ImageDownloadProgress {
    pub model_id: String,
    pub downloaded: u64,
    pub total: u64,
    pub percentage: f64,
}

/// RAII guard that resets the `is_downloading` flag and removes the cancel flag
/// when dropped, unless explicitly disarmed on the success path.
struct DownloadCleanup<'a> {
    available_models: &'a Mutex<HashMap<String, ImageModelInfo>>,
    cancel_flags: &'a Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    model_id: String,
    disarmed: bool,
}

impl Drop for DownloadCleanup<'_> {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(self.model_id.as_str()) {
                model.is_downloading = false;
            }
        }
        self.cancel_flags.lock().unwrap().remove(&self.model_id);
    }
}

pub struct ImageModelManager {
    app_handle: AppHandle,
    models_dir: PathBuf,
    available_models: Mutex<HashMap<String, ImageModelInfo>>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl ImageModelManager {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        let models_dir = crate::portable::app_data_dir(app_handle)
            .map_err(|e| anyhow::anyhow!("Failed to get app data dir: {}", e))?
            .join("image-models");

        if !models_dir.exists() {
            fs::create_dir_all(&models_dir)?;
        }

        let mut available_models = HashMap::new();
        for model in Self::catalog() {
            available_models.insert(model.id.clone(), model);
        }

        let manager = Self {
            app_handle: app_handle.clone(),
            models_dir,
            available_models: Mutex::new(available_models),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
        };

        manager.update_download_status()?;
        manager.auto_select_model_if_needed()?;

        Ok(manager)
    }

    /// Curated catalog of single-file (`.gguf`) stable-diffusion.cpp models.
    ///
    /// Entries are ordered small → large so users on older or low-RAM machines
    /// can pick a lighter model. SDXS is a tiny one-step model for instant
    /// emoji/sticker/meme-style fun; turbo models generate in 1–4 steps; SDXL
    /// Turbo trades size for the best quality.
    fn catalog() -> Vec<ImageModelInfo> {
        vec![
            ImageModelInfo {
                id: "sdxs-tiny".to_string(),
                name: "SDXS Tiny (Instant)".to_string(),
                description:
                    "Tiny & blazing fast — one-step generation. Great for emojis, stickers, memes and quick ideas. Runs on almost anything."
                        .to_string(),
                filename: "sdxs-512-tinySDdistilled_Q8_0.gguf".to_string(),
                url: Some(
                    "https://huggingface.co/concedo/sdxs-512-tinySDdistilled-GGUF/resolve/main/sdxs-512-tinySDdistilled_Q8_0.gguf"
                        .to_string(),
                ),
                sha256: Some(
                    "409ab23582ee074c6b9d5395784fc0741b0599fb9d138686c69087c71678eb6a".to_string(),
                ),
                size_mb: 651,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                quality_score: 0.40,
                speed_score: 1.0,
                recommended_ram_gb: 4,
                default_steps: 1,
                default_cfg: 1.0,
                default_width: 512,
                default_height: 512,
                is_recommended: false,
            },
            ImageModelInfo {
                id: "sd15-q4".to_string(),
                name: "Stable Diffusion 1.5".to_string(),
                description:
                    "Smallest download. Runs on older or low-RAM machines. Slower (≈20 steps), modest quality."
                        .to_string(),
                filename: "stable-diffusion-v1-5-Q4_0.gguf".to_string(),
                url: Some(
                    "https://huggingface.co/gpustack/stable-diffusion-v1-5-GGUF/resolve/main/stable-diffusion-v1-5-Q4_0.gguf"
                        .to_string(),
                ),
                sha256: Some(
                    "c2f6e92f9d08d69cc673a1003528ac8199274b3c0eaec88d5fbefe5af67bd42b".to_string(),
                ),
                size_mb: 1666,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                quality_score: 0.50,
                speed_score: 0.45,
                recommended_ram_gb: 8,
                default_steps: 20,
                default_cfg: 7.0,
                default_width: 512,
                default_height: 512,
                is_recommended: false,
            },
            ImageModelInfo {
                id: "sd21-turbo-q4".to_string(),
                name: "SD 2.1 Turbo".to_string(),
                description:
                    "Balanced default. Fast 1–4 step generation, good quality, light download. Great on most laptops."
                        .to_string(),
                filename: "stable-diffusion-v2-1-turbo-Q4_0.gguf".to_string(),
                url: Some(
                    "https://huggingface.co/gpustack/stable-diffusion-v2-1-turbo-GGUF/resolve/main/stable-diffusion-v2-1-turbo-Q4_0.gguf"
                        .to_string(),
                ),
                sha256: None,
                size_mb: 2084,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                quality_score: 0.70,
                speed_score: 0.85,
                recommended_ram_gb: 8,
                default_steps: 4,
                default_cfg: 1.0,
                default_width: 512,
                default_height: 512,
                is_recommended: true,
            },
            ImageModelInfo {
                id: "sdxl-turbo-q4".to_string(),
                name: "SDXL Turbo".to_string(),
                description:
                    "Best quality. Fast 1–4 step generation but a larger download — best on newer chips with more RAM."
                        .to_string(),
                filename: "stable-diffusion-xl-1.0-turbo-Q4_0.gguf".to_string(),
                url: Some(
                    "https://huggingface.co/gpustack/stable-diffusion-xl-1.0-turbo-GGUF/resolve/main/stable-diffusion-xl-1.0-turbo-Q4_0.gguf"
                        .to_string(),
                ),
                sha256: None,
                size_mb: 3757,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                quality_score: 0.90,
                speed_score: 0.75,
                recommended_ram_gb: 16,
                default_steps: 4,
                default_cfg: 1.0,
                default_width: 768,
                default_height: 768,
                is_recommended: false,
            },
        ]
    }

    pub fn get_available_models(&self) -> Vec<ImageModelInfo> {
        let models = self.available_models.lock().unwrap();
        let mut list: Vec<ImageModelInfo> = models.values().cloned().collect();
        // Stable ordering by size so the UI is deterministic (small → large).
        list.sort_by_key(|m| m.size_mb);
        list
    }

    pub fn get_model_info(&self, model_id: &str) -> Option<ImageModelInfo> {
        let models = self.available_models.lock().unwrap();
        models.get(model_id).cloned()
    }

    fn update_download_status(&self) -> Result<()> {
        let mut models = self.available_models.lock().unwrap();
        for model in models.values_mut() {
            let model_path = self.models_dir.join(&model.filename);
            let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));

            model.is_downloaded = model_path.exists();
            model.is_downloading = false;
            model.partial_size = if partial_path.exists() {
                partial_path.metadata().map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
        }
        Ok(())
    }

    fn auto_select_model_if_needed(&self) -> Result<()> {
        let mut settings = get_settings(&self.app_handle);

        // Clear a stale selection that points at a model we no longer know about.
        if !settings.selected_image_model.is_empty() {
            let models = self.available_models.lock().unwrap();
            let exists = models.contains_key(&settings.selected_image_model);
            drop(models);
            if !exists {
                settings.selected_image_model = String::new();
                write_settings(&self.app_handle, settings.clone());
            }
        }

        if settings.selected_image_model.is_empty() {
            let models = self.available_models.lock().unwrap();
            if let Some(model) = models.values().find(|m| m.is_downloaded) {
                info!("Auto-selecting image model: {} ({})", model.id, model.name);
                let mut updated = settings;
                updated.selected_image_model = model.id.clone();
                write_settings(&self.app_handle, updated);
            }
        }
        Ok(())
    }

    /// Download a model with resume support and throttled progress events.
    /// The core transfer is delegated to [`download_file`]; this wrapper manages
    /// the manager's download state and emits frontend events.
    pub async fn download_model(&self, model_id: &str) -> Result<()> {
        let model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        }
        .ok_or_else(|| anyhow::anyhow!("Image model not found: {}", model_id))?;

        let url = model_info
            .url
            .clone()
            .ok_or_else(|| anyhow::anyhow!("No download URL for model"))?;
        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = true;
            }
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let mut flags = self.cancel_flags.lock().unwrap();
            flags.insert(model_id.to_string(), cancel_flag.clone());
        }

        // Guard ensures is_downloading + cancel_flags are reset on every error
        // path; disarmed on success (which also sets is_downloaded = true).
        let mut cleanup = DownloadCleanup {
            available_models: &self.available_models,
            cancel_flags: &self.cancel_flags,
            model_id: model_id.to_string(),
            disarmed: false,
        };

        // Throttle progress events to ~10/sec to keep the UI responsive.
        let mut last_emit = Instant::now();
        let throttle = Duration::from_millis(100);
        let app_handle = self.app_handle.clone();
        let id_for_progress = model_id.to_string();
        let mut emitted_verification = false;
        let on_progress = |downloaded: u64, total: u64| {
            // The single trailing call (downloaded == total) signals the transfer
            // finished and verification is about to begin.
            let finished = total > 0 && downloaded >= total;
            if last_emit.elapsed() >= throttle || downloaded == 0 || finished {
                let progress = ImageDownloadProgress {
                    model_id: id_for_progress.clone(),
                    downloaded,
                    total,
                    percentage: if total > 0 {
                        (downloaded as f64 / total as f64) * 100.0
                    } else {
                        0.0
                    },
                };
                let _ = app_handle.emit("image-model-download-progress", &progress);
                last_emit = Instant::now();
            }
            if finished && !emitted_verification {
                emitted_verification = true;
                let _ = app_handle.emit("image-model-verification-started", &id_for_progress);
            }
        };

        let outcome = download_file(
            &reqwest::Client::new(),
            &url,
            &partial_path,
            &model_path,
            model_info.sha256.as_deref(),
            model_id,
            &cancel_flag,
            on_progress,
        )
        .await?;

        if outcome == DownloadOutcome::Cancelled {
            info!("Image model download cancelled for: {}", model_id);
            // Guard resets is_downloading + cancel flag; partial is kept for resume.
            return Ok(());
        }

        cleanup.disarmed = true;
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
                model.is_downloaded = true;
                model.partial_size = 0;
            }
        }
        self.cancel_flags.lock().unwrap().remove(model_id);

        let _ = self
            .app_handle
            .emit("image-model-download-complete", model_id);
        info!("Successfully downloaded image model {}", model_id);
        Ok(())
    }

    pub fn delete_model(&self, model_id: &str) -> Result<()> {
        let model_info = self
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Image model not found: {}", model_id))?;

        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        let mut deleted = false;
        if model_path.exists() {
            fs::remove_file(&model_path)?;
            deleted = true;
        }
        if partial_path.exists() {
            fs::remove_file(&partial_path)?;
            deleted = true;
        }
        if !deleted {
            return Err(anyhow::anyhow!("No model files found to delete"));
        }

        self.update_download_status()?;
        let _ = self.app_handle.emit("image-model-deleted", model_id);
        Ok(())
    }

    pub fn get_model_path(&self, model_id: &str) -> Result<PathBuf> {
        let model_info = self
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Image model not found: {}", model_id))?;
        if !model_info.is_downloaded || model_info.is_downloading {
            return Err(anyhow::anyhow!("Model not available: {}", model_id));
        }
        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));
        if model_path.exists() && !partial_path.exists() {
            Ok(model_path)
        } else {
            Err(anyhow::anyhow!(
                "Complete model file not found: {}",
                model_id
            ))
        }
    }

    pub fn cancel_download(&self, model_id: &str) -> Result<()> {
        {
            let flags = self.cancel_flags.lock().unwrap();
            if let Some(flag) = flags.get(model_id) {
                flag.store(true, Ordering::Relaxed);
            } else {
                warn!("No active image-model download found for: {}", model_id);
            }
        }
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
            }
        }
        self.update_download_status()?;
        let _ = self
            .app_handle
            .emit("image-model-download-cancelled", model_id);
        debug!(
            "Image model download cancellation initiated for: {}",
            model_id
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_entries_are_well_formed() {
        let catalog = ImageModelManager::catalog();
        assert!(!catalog.is_empty(), "catalog must not be empty");

        let mut ids = std::collections::HashSet::new();
        for m in &catalog {
            assert!(ids.insert(m.id.clone()), "duplicate model id: {}", m.id);
            assert!(m.filename.ends_with(".gguf"), "{} is not a gguf", m.id);
            let url = m.url.as_ref().expect("catalog models must have a URL");
            assert!(url.starts_with("https://"), "{} url must be https", m.id);
            assert!(m.size_mb > 0, "{} must declare a size", m.id);
            assert!(
                (0.0..=1.0).contains(&m.quality_score),
                "{} quality out of range",
                m.id
            );
            assert!(
                (0.0..=1.0).contains(&m.speed_score),
                "{} speed out of range",
                m.id
            );
            assert!(m.default_steps > 0, "{} needs >0 steps", m.id);
            assert!(
                m.default_width > 0 && m.default_height > 0,
                "{} bad dims",
                m.id
            );
        }

        // Exactly one recommended default so the UI has a clear choice.
        let recommended = catalog.iter().filter(|m| m.is_recommended).count();
        assert_eq!(recommended, 1, "exactly one model should be recommended");
    }
}
