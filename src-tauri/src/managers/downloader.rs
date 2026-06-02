//! Reusable, dependency-light file downloader.
//!
//! The core download loop is intentionally decoupled from Tauri (`AppHandle`,
//! events) so it can be unit-tested against a local HTTP server without any GUI,
//! network access to real hosts, or multi-gigabyte fixtures. Managers wrap this
//! with a progress closure that emits frontend events.

use anyhow::Result;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::fs;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Result of a download attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// File fully downloaded, verified, and moved to the final path.
    Completed,
    /// Cancelled mid-stream. The `.partial` file is kept so it can resume.
    Cancelled,
}

/// Compute the SHA-256 hex digest of a file, reading in 64 KB chunks.
pub fn compute_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Verify `path` against `expected` (when provided). On mismatch or read error
/// the file is deleted so the next attempt restarts cleanly. `None` skips checks.
pub fn verify_sha256(path: &Path, expected: Option<&str>, label: &str) -> Result<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    match compute_sha256(path) {
        Ok(actual) if actual == expected => Ok(()),
        Ok(_) => {
            let _ = fs::remove_file(path);
            Err(anyhow::anyhow!(
                "Download verification failed for {label}: file is corrupt. Please retry."
            ))
        }
        Err(e) => {
            let _ = fs::remove_file(path);
            Err(anyhow::anyhow!(
                "Failed to verify download for {label}: {e}. Please retry."
            ))
        }
    }
}

/// Download `url` to `final_path`, resuming from any existing `partial_path`.
///
/// Emits progress via `on_progress(downloaded, total)`. Honors `cancel`
/// cooperatively. Verifies the SHA-256 (when `expected_sha` is set) on a blocking
/// thread before atomically moving the partial file into place.
#[allow(clippy::too_many_arguments)]
pub async fn download_file(
    client: &reqwest::Client,
    url: &str,
    partial_path: &Path,
    final_path: &Path,
    expected_sha: Option<&str>,
    label: &str,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<DownloadOutcome> {
    // Already complete — clean up any stray partial and return.
    if final_path.exists() {
        if partial_path.exists() {
            let _ = fs::remove_file(partial_path);
        }
        return Ok(DownloadOutcome::Completed);
    }

    let mut resume_from = if partial_path.exists() {
        partial_path.metadata()?.len()
    } else {
        0
    };

    let mut request = client.get(url);
    if resume_from > 0 {
        request = request.header("Range", format!("bytes={resume_from}-"));
    }
    let mut response = request.send().await?;

    // Server ignored the range request — restart from scratch to avoid corruption.
    if resume_from > 0 && response.status() == reqwest::StatusCode::OK {
        drop(response);
        let _ = fs::remove_file(partial_path);
        resume_from = 0;
        response = client.get(url).send().await?;
    }

    if !response.status().is_success() && response.status() != reqwest::StatusCode::PARTIAL_CONTENT
    {
        return Err(anyhow::anyhow!(
            "Failed to download: HTTP {}",
            response.status()
        ));
    }

    let total_size = if resume_from > 0 {
        resume_from + response.content_length().unwrap_or(0)
    } else {
        response.content_length().unwrap_or(0)
    };

    let mut downloaded = resume_from;
    let mut stream = response.bytes_stream();
    let mut file = if resume_from > 0 {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(partial_path)?
    } else {
        File::create(partial_path)?
    };

    on_progress(downloaded, total_size);

    while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            return Ok(DownloadOutcome::Cancelled);
        }
        let chunk = chunk?;
        file.write_all(&chunk)?;
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total_size);
    }

    file.flush()?;
    drop(file);

    if total_size > 0 {
        let actual = partial_path.metadata()?.len();
        if actual != total_size {
            let _ = fs::remove_file(partial_path);
            return Err(anyhow::anyhow!(
                "Download incomplete: expected {total_size} bytes, got {actual} bytes"
            ));
        }
    }

    // Hash large files off the async executor.
    let verify_path: PathBuf = partial_path.to_path_buf();
    let verify_expected = expected_sha.map(|s| s.to_string());
    let verify_label = label.to_string();
    tokio::task::spawn_blocking(move || {
        verify_sha256(&verify_path, verify_expected.as_deref(), &verify_label)
    })
    .await
    .map_err(|e| anyhow::anyhow!("SHA256 task panicked: {e}"))??;

    fs::rename(partial_path, final_path)?;
    Ok(DownloadOutcome::Completed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    /// Minimal HTTP/1.1 server that serves a fixed body and honors a single
    /// `Range: bytes=N-` request. Runs one request per accept on a thread.
    /// Returns the bound `127.0.0.1:PORT` base URL.
    fn spawn_server(body: &'static [u8], support_range: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut range_start: u64 = 0;
                let mut line = String::new();
                // Read request headers.
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line == "\r\n" || line == "\n" {
                        break;
                    }
                    if support_range {
                        if let Some(rest) = line.to_lowercase().strip_prefix("range: bytes=") {
                            if let Some(start) = rest.split('-').next() {
                                range_start = start.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }

                let (status, slice) = if support_range && range_start > 0 {
                    ("206 Partial Content", &body[range_start as usize..])
                } else {
                    ("200 OK", body)
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\r\n",
                    slice.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(slice);
                let _ = stream.flush();
            }
        });
        format!("http://{addr}")
    }

    fn sha_of(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        format!("{:x}", h.finalize())
    }

    #[tokio::test]
    async fn downloads_and_verifies() {
        const BODY: &[u8] = b"hello image generation world, this is a fake model file";
        let url = spawn_server(BODY, true);
        let dir = tempfile::TempDir::new().unwrap();
        let partial = dir.path().join("m.gguf.partial");
        let final_path = dir.path().join("m.gguf");
        let cancel = AtomicBool::new(false);
        let mut last = (0u64, 0u64);

        let outcome = download_file(
            &reqwest::Client::new(),
            &url,
            &partial,
            &final_path,
            Some(&sha_of(BODY)),
            "test",
            &cancel,
            |d, t| last = (d, t),
        )
        .await
        .unwrap();

        assert_eq!(outcome, DownloadOutcome::Completed);
        assert!(final_path.exists());
        assert!(!partial.exists());
        assert_eq!(fs::read(&final_path).unwrap(), BODY);
        assert_eq!(last.0, BODY.len() as u64);
    }

    #[tokio::test]
    async fn fails_on_sha_mismatch_and_removes_partial() {
        const BODY: &[u8] = b"some bytes that will not match the expected hash";
        let url = spawn_server(BODY, true);
        let dir = tempfile::TempDir::new().unwrap();
        let partial = dir.path().join("m.gguf.partial");
        let final_path = dir.path().join("m.gguf");
        let cancel = AtomicBool::new(false);

        let result = download_file(
            &reqwest::Client::new(),
            &url,
            &partial,
            &final_path,
            Some(&"0".repeat(64)),
            "test",
            &cancel,
            |_, _| {},
        )
        .await;

        assert!(result.is_err());
        assert!(!final_path.exists());
        assert!(!partial.exists(), "corrupt partial must be deleted");
    }

    #[tokio::test]
    async fn resumes_from_partial() {
        const BODY: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz-resume-test-payload";
        let url = spawn_server(BODY, true);
        let dir = tempfile::TempDir::new().unwrap();
        let partial = dir.path().join("m.gguf.partial");
        let final_path = dir.path().join("m.gguf");
        // Pre-seed the partial with the first 10 bytes.
        fs::write(&partial, &BODY[..10]).unwrap();
        let cancel = AtomicBool::new(false);

        let outcome = download_file(
            &reqwest::Client::new(),
            &url,
            &partial,
            &final_path,
            Some(&sha_of(BODY)),
            "test",
            &cancel,
            |_, _| {},
        )
        .await
        .unwrap();

        assert_eq!(outcome, DownloadOutcome::Completed);
        assert_eq!(fs::read(&final_path).unwrap(), BODY);
    }

    #[tokio::test]
    async fn cancel_keeps_partial() {
        const BODY: &[u8] = b"payload that should not finish because we cancel first";
        let url = spawn_server(BODY, true);
        let dir = tempfile::TempDir::new().unwrap();
        let partial = dir.path().join("m.gguf.partial");
        let final_path = dir.path().join("m.gguf");
        let cancel = AtomicBool::new(true); // cancel before any chunk is written

        let outcome = download_file(
            &reqwest::Client::new(),
            &url,
            &partial,
            &final_path,
            None,
            "test",
            &cancel,
            |_, _| {},
        )
        .await
        .unwrap();

        assert_eq!(outcome, DownloadOutcome::Cancelled);
        assert!(!final_path.exists());
    }
}
