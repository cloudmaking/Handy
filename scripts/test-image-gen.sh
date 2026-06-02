#!/usr/bin/env bash
# Test harness for the local image-generation feature.
#
#   scripts/test-image-gen.sh            # fast tests (no model download)
#   scripts/test-image-gen.sh --full     # also download a small model + run real generation
#
# The fast suite (unit + downloader integration via a local mock HTTP server)
# needs no network model and runs in seconds. --full downloads SD 1.5 (~1.6 GB)
# and runs one real GPU generation, asserting a valid PNG is produced.
set -euo pipefail

cd "$(dirname "$0")/.."
export CMAKE_POLICY_VERSION_MINIMUM=3.5
export GGML_METAL_EMBED_LIBRARY=ON
# Command Line Tools-only Macs can't build the Apple Intelligence Swift bridge.
export HANDY_FORCE_AI_STUB=1

echo "▶ Fast tests (unit + downloader mock-server integration)…"
( cd src-tauri && cargo test --lib image )
( cd src-tauri && cargo test --lib downloader )

if [[ "${1:-}" == "--full" ]]; then
  MODEL_DIR="${HANDY_TEST_MODEL_DIR:-$HOME/.cache/handy-test-models}"
  MODEL_PATH="$MODEL_DIR/stable-diffusion-v1-5-Q4_0.gguf"
  URL="https://huggingface.co/gpustack/stable-diffusion-v1-5-GGUF/resolve/main/stable-diffusion-v1-5-Q4_0.gguf"
  mkdir -p "$MODEL_DIR"
  if [[ ! -f "$MODEL_PATH" ]]; then
    echo "▶ Downloading SD 1.5 (~1.6 GB) to $MODEL_PATH…"
    curl -L --fail -o "$MODEL_PATH" "$URL"
  fi
  echo "▶ Real generation test…"
  ( cd src-tauri && HANDY_TEST_IMAGE_MODEL="$MODEL_PATH" \
      cargo test --test image_generation -- --ignored --nocapture )
fi

echo "✓ Image-generation tests passed."
