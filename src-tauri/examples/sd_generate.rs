//! Headless image-generation harness.
//!
//! Generates an image from a local stable-diffusion.cpp model without launching
//! the app — useful for verifying the generation pipeline programmatically.
//!
//! Build/run (macOS):
//!   CMAKE_POLICY_VERSION_MINIMUM=3.5 GGML_METAL_EMBED_LIBRARY=ON \
//!   cargo run --example sd_generate -- <model.gguf> "<prompt>" out.png [steps] [w] [h]
use handy_app_lib::{ImageGenParams, ImageGenerationManager};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!(
            "usage: {} <model.gguf> \"<prompt>\" <out.png> [steps] [width] [height]",
            args[0]
        );
        std::process::exit(2);
    }

    let model = PathBuf::from(&args[1]);
    let prompt = args[2].clone();
    let out = PathBuf::from(&args[3]);
    let steps: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(4);
    let width: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(512);
    let height: u32 = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(512);

    let params = ImageGenParams {
        prompt,
        steps,
        cfg: 1.0,
        width,
        height,
        seed: 42,
    };

    let manager = ImageGenerationManager::new();
    match manager.generate_to_file(&model, &params, &out) {
        Ok(()) => println!("OK wrote {out:?}"),
        Err(e) => {
            eprintln!("generation failed: {e}");
            std::process::exit(1);
        }
    }
}
