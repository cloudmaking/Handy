use anyhow::Result;
use diffusion_rs::api::{gen_img, ConfigBuilder, ModelConfigBuilder};
use log::{debug, info};
use std::path::Path;
use std::sync::Mutex;

/// Parameters for a single text-to-image generation.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageGenParams {
    pub prompt: String,
    pub steps: u32,
    pub cfg: f32,
    pub width: u32,
    pub height: u32,
    /// RNG seed; negative means random.
    pub seed: i64,
}

/// Round `v` to the nearest multiple of 64, with a floor of 64.
/// stable-diffusion.cpp requires latent dimensions to be multiples of 64;
/// passing other sizes produces corrupt output or aborts.
fn round_to_multiple_of_64(v: u32) -> u32 {
    let snapped = ((v + 32) / 64) * 64;
    snapped.max(64)
}

impl ImageGenParams {
    /// Clamp parameters to values the backend accepts: at least one step and
    /// width/height snapped to a multiple of 64 (min 64).
    pub fn normalized(&self) -> ImageGenParams {
        ImageGenParams {
            prompt: self.prompt.clone(),
            steps: self.steps.max(1),
            cfg: self.cfg,
            width: round_to_multiple_of_64(self.width),
            height: round_to_multiple_of_64(self.height),
            seed: self.seed,
        }
    }
}

/// Wraps the stable-diffusion.cpp backend (via `diffusion-rs`).
///
/// Generation is heavy and uses the GPU, so calls are serialized behind a mutex.
/// The model is loaded from disk on each call for simplicity and to avoid holding
/// non-`Send` native contexts in shared state; callers run this inside
/// `spawn_blocking`. Caching a loaded model is a possible future optimization.
pub struct ImageGenerationManager {
    generation_lock: Mutex<()>,
}

impl Default for ImageGenerationManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageGenerationManager {
    pub fn new() -> Self {
        Self {
            generation_lock: Mutex::new(()),
        }
    }

    /// Generate an image and write it as a PNG to `output`.
    ///
    /// This is a blocking call (the underlying inference runs synchronously) and
    /// must be invoked off the UI thread.
    pub fn generate_to_file(
        &self,
        model_path: &Path,
        params: &ImageGenParams,
        output: &Path,
    ) -> Result<()> {
        let _guard = self
            .generation_lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Image generation lock poisoned"))?;

        let params = params.normalized();
        info!(
            "Generating image: model={:?} steps={} {}x{}",
            model_path, params.steps, params.width, params.height
        );

        let config = ConfigBuilder::default()
            .prompt(params.prompt.clone())
            .output(output.to_path_buf())
            .steps(params.steps as i32)
            .cfg_scale(params.cfg)
            .width(params.width as i32)
            .height(params.height as i32)
            .seed(params.seed)
            .batch_count(1)
            .build()
            .map_err(|e| anyhow::anyhow!("Failed to build generation config: {e:?}"))?;

        let mut model_config = ModelConfigBuilder::default()
            .model(model_path.to_path_buf())
            .build()
            .map_err(|e| anyhow::anyhow!("Failed to build model config: {e:?}"))?;

        gen_img(&config, &mut model_config)
            .map_err(|e| anyhow::anyhow!("Image generation failed: {e:?}"))?;

        if !output.exists() {
            return Err(anyhow::anyhow!(
                "Generation reported success but no output file was written"
            ));
        }

        debug!("Image written to {:?}", output);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(w: u32, h: u32, steps: u32) -> ImageGenParams {
        ImageGenParams {
            prompt: "test".into(),
            steps,
            cfg: 1.0,
            width: w,
            height: h,
            seed: -1,
        }
    }

    #[test]
    fn round_to_multiple_of_64_snaps_and_floors() {
        assert_eq!(round_to_multiple_of_64(0), 64);
        assert_eq!(round_to_multiple_of_64(1), 64);
        assert_eq!(round_to_multiple_of_64(63), 64);
        assert_eq!(round_to_multiple_of_64(96), 128); // ties round up
        assert_eq!(round_to_multiple_of_64(500), 512);
        assert_eq!(round_to_multiple_of_64(512), 512);
        assert_eq!(round_to_multiple_of_64(513), 512);
    }

    #[test]
    fn normalized_clamps_steps_and_dims() {
        let n = params(500, 513, 0).normalized();
        assert_eq!(n.steps, 1, "steps must be at least 1");
        assert_eq!(n.width, 512);
        assert_eq!(n.height, 512);
    }

    #[test]
    fn normalized_leaves_valid_params_unchanged() {
        let p = params(512, 768, 4);
        assert_eq!(p.normalized(), p);
    }
}
