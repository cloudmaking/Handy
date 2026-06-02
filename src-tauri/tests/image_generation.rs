//! Integration test for the local image-generation pipeline.
//!
//! Ignored by default because it needs a real model file (hundreds of MB to
//! several GB) and runs GPU inference. Provide a model via the
//! `HANDY_TEST_IMAGE_MODEL` env var and run with `--ignored`:
//!
//!   CMAKE_POLICY_VERSION_MINIMUM=3.5 GGML_METAL_EMBED_LIBRARY=ON \
//!   HANDY_TEST_IMAGE_MODEL=/path/to/model.gguf \
//!   cargo test --test image_generation -- --ignored --nocapture
use handy_app_lib::{ImageGenParams, ImageGenerationManager};
use std::path::{Path, PathBuf};

/// Parse a PNG file's magic bytes and IHDR dimensions without an image decoder.
/// PNG layout: 8-byte signature, then the IHDR chunk whose data starts at byte
/// 16 with width (BE u32) and height (BE u32).
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 24 || bytes[..8] != SIG {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

#[test]
#[ignore = "needs HANDY_TEST_IMAGE_MODEL and runs real GPU inference"]
fn generates_valid_png_from_model() {
    let model = std::env::var("HANDY_TEST_IMAGE_MODEL")
        .expect("set HANDY_TEST_IMAGE_MODEL to a local .gguf model path");
    let model_path = PathBuf::from(&model);
    assert!(model_path.exists(), "model not found: {model}");

    let out = std::env::temp_dir().join("handy_test_generation.png");
    let _ = std::fs::remove_file(&out);

    // 1 step keeps the test fast; we only assert the output is a valid image of
    // the requested dimensions, not its visual quality.
    let params = ImageGenParams {
        prompt: "a red apple on a wooden table".into(),
        steps: 1,
        cfg: 1.0,
        width: 512,
        height: 512,
        seed: 42,
    };

    let manager = ImageGenerationManager::new();
    manager
        .generate_to_file(&model_path, &params, &out)
        .expect("generation should succeed");

    assert!(out.exists(), "output PNG was not written");
    let bytes = std::fs::read(&out).expect("read output");
    let (w, h) = png_dimensions(&bytes).expect("output should be a valid PNG");
    assert_eq!((w, h), (512, 512), "unexpected dimensions");

    let _ = std::fs::remove_file(&out);
}

/// Generation must fail cleanly when the model path is bogus. Ignored by default
/// because it links and initializes the native sd.cpp backend.
#[test]
#[ignore = "initializes the native sd.cpp backend"]
fn missing_model_returns_error_not_panic() {
    let out = std::env::temp_dir().join("handy_test_missing_model.png");
    let params = ImageGenParams {
        prompt: "anything".into(),
        steps: 1,
        cfg: 1.0,
        width: 512,
        height: 512,
        seed: 1,
    };
    let manager = ImageGenerationManager::new();
    let result = manager.generate_to_file(
        Path::new("/nonexistent/model-does-not-exist.gguf"),
        &params,
        &out,
    );
    assert!(result.is_err(), "expected an error for a missing model");
}
