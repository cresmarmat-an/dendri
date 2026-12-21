/*!
    The larger recognizer, downloaded when the user asks in Settings, Voice. It
    hears languages other than English much better than the Whisper base model
    Dendri ships with, but it is too large for the zip, so each release carries
    its files and Dendri fetches them from the release it came from.

    Each file is written beside its final name, checked against the SHA-256 in
    `voice.toml` while it arrives, and only then renamed into place, so a broken
    or cut-off download is never loaded. `HearingDownload` is shared between the
    page that shows it and the task that runs it.
*/

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dendri_voice::LargerHearing;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

/// Where release files are downloaded from: this repository's release for this version.
const RELEASE_FILES: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/releases/download/v",
    env!("CARGO_PKG_VERSION")
);
/// The ending a file has while it is still arriving.
const PARTIAL: &str = "part";

/// Where the larger recognizer stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HearingState {
    /// This build names no larger recognizer.
    Unavailable,
    Missing,
    Downloading {
        done: u64,
        total: u64,
    },
    Failed(String),
    Ready,
}

/// The larger recognizer's files and the download that fetches them.
#[derive(Clone)]
pub struct HearingDownload {
    dir: PathBuf,
    larger: Option<LargerHearing>,
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    state: HearingState,
    cancel: Option<CancellationToken>,
}

impl HearingDownload {
    /// Looks in `dir` for files downloaded before.
    pub fn new(dir: PathBuf, larger: Option<LargerHearing>) -> Self {
        let state = match &larger {
            None => HearingState::Unavailable,
            Some(larger) if all_present(&dir, larger) => HearingState::Ready,
            Some(_) => HearingState::Missing,
        };
        Self {
            dir,
            larger,
            shared: Arc::new(Mutex::new(Shared {
                state,
                cancel: None,
            })),
        }
    }

    pub fn state(&self) -> HearingState {
        self.shared
            .lock()
            .map_or(HearingState::Missing, |shared| shared.state.clone())
    }

    /// The model's name and download size, when this build names one.
    pub fn model(&self) -> Option<(&str, u64)> {
        self.larger
            .as_ref()
            .map(|larger| (larger.name.as_str(), larger.bytes()))
    }

    /// The folder to load the larger recognizer from, once it is complete.
    pub fn ready_dir(&self) -> Option<PathBuf> {
        (self.state() == HearingState::Ready).then(|| self.dir.clone())
    }

    /** Marks the download as started and returns what cancels it, or None when
    it is running already, finished, or this build names no model. */
    pub fn begin(&self) -> Option<CancellationToken> {
        let total = self.larger.as_ref()?.bytes();
        let mut shared = self.shared.lock().ok()?;
        if matches!(
            shared.state,
            HearingState::Downloading { .. } | HearingState::Ready | HearingState::Unavailable
        ) {
            return None;
        }
        let cancel = CancellationToken::new();
        shared.state = HearingState::Downloading { done: 0, total };
        shared.cancel = Some(cancel.clone());
        Some(cancel)
    }

    /// Downloads every file not yet in place; `begin` must have returned `cancel`.
    pub async fn run(&self, http: reqwest::Client, cancel: CancellationToken) {
        let Some(larger) = self.larger.clone() else {
            return;
        };
        let started = std::time::Instant::now();
        let result = self.fetch_all(&http, &larger, &cancel).await;
        let state = match result {
            Ok(()) => {
                tracing::info!(
                    model = %larger.name,
                    elapsed_s = started.elapsed().as_secs(),
                    "downloaded the larger recognizer"
                );
                HearingState::Ready
            }
            Err(_) if cancel.is_cancelled() => {
                tracing::info!("the larger recognizer's download was cancelled");
                HearingState::Missing
            }
            Err(problem) => {
                tracing::warn!(%problem, "the larger recognizer did not download");
                HearingState::Failed(problem)
            }
        };
        self.set(state);
    }

    /// Stops a download under way; what arrived so far is deleted.
    pub fn cancel(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            if let Some(cancel) = shared.cancel.take() {
                cancel.cancel();
            }
        }
    }

    /// Deletes the downloaded files, so Dendri hears with Whisper base again.
    pub fn remove(&self) -> std::io::Result<()> {
        self.cancel();
        if let Some(larger) = &self.larger {
            for (file, _, _) in larger.files() {
                for path in [self.dir.join(file), partial(&self.dir.join(file))] {
                    match std::fs::remove_file(&path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            self.set(HearingState::Missing);
        }
        Ok(())
    }

    fn set(&self, state: HearingState) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.state = state;
            shared.cancel = None;
        }
    }

    /// Adds `bytes` to the progress shown.
    fn advance(&self, bytes: u64) {
        if let Ok(mut shared) = self.shared.lock() {
            if let HearingState::Downloading { done, .. } = &mut shared.state {
                *done += bytes;
            }
        }
    }

    async fn fetch_all(
        &self,
        http: &reqwest::Client,
        larger: &LargerHearing,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|error| format!("could not make {}: {error}", self.dir.display()))?;
        for (file, sha256, bytes) in larger.files() {
            let target = self.dir.join(file);
            if present(&target, bytes) {
                self.advance(bytes);
                continue;
            }
            let url = format!("{RELEASE_FILES}/{file}");
            let fetched = self.fetch(http, &url, &target, sha256, bytes, cancel).await;
            if fetched.is_err() {
                // A partial file is never kept, so the next try starts clean.
                let _ = std::fs::remove_file(partial(&target));
            }
            fetched?;
        }
        Ok(())
    }

    /// Downloads one file to `target`, checking its size and SHA-256 before it is renamed into place.
    async fn fetch(
        &self,
        http: &reqwest::Client,
        url: &str,
        target: &Path,
        sha256: &str,
        bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        tracing::info!(%url, bytes, "downloading part of the larger recognizer");
        let mut response = http
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("{url} did not download: {error}"))?;
        let temporary = partial(target);
        let mut out = std::fs::File::create(&temporary)
            .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
        let mut hasher = Sha256::new();
        let mut received = 0_u64;
        loop {
            let chunk = tokio::select! {
                chunk = response.chunk() => chunk.map_err(|error| format!("the download broke off: {error}"))?,
                () = cancel.cancelled() => return Err("cancelled".to_owned()),
            };
            let Some(chunk) = chunk else {
                break;
            };
            received += chunk.len() as u64;
            if received > bytes {
                return Err(format!("{url} is larger than expected"));
            }
            hasher.update(&chunk);
            out.write_all(&chunk)
                .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
            self.advance(chunk.len() as u64);
        }
        out.flush()
            .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
        drop(out);
        let found = hex(&hasher.finalize());
        if received != bytes || found != sha256 {
            return Err(format!(
                "{url} arrived damaged ({received} bytes, SHA-256 {found}); try again"
            ));
        }
        std::fs::rename(&temporary, target)
            .map_err(|error| format!("could not save {}: {error}", target.display()))
    }
}

/// Whether every file is in `dir` at its full size. Its hash was checked when it arrived.
fn all_present(dir: &Path, larger: &LargerHearing) -> bool {
    larger
        .files()
        .iter()
        .all(|(file, _, bytes)| present(&dir.join(file), *bytes))
}

fn present(path: &Path, bytes: u64) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == bytes)
}

fn partial(target: &Path) -> PathBuf {
    target.with_extension(PARTIAL)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn larger() -> LargerHearing {
        LargerHearing {
            name: "Test model".into(),
            encoder: "encoder.onnx".into(),
            encoder_sha256: String::new(),
            encoder_bytes: 3,
            decoder: "decoder.onnx".into(),
            decoder_sha256: String::new(),
            decoder_bytes: 2,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dendri-hearing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn files_of_the_right_size_count_as_downloaded_and_can_be_removed() {
        let dir = scratch("ready");
        let missing = HearingDownload::new(dir.clone(), Some(larger()));
        assert_eq!(missing.state(), HearingState::Missing);
        assert_eq!(missing.ready_dir(), None);
        std::fs::write(dir.join("encoder.onnx"), b"abc").unwrap();
        std::fs::write(dir.join("decoder.onnx"), b"toolong").unwrap();
        assert_eq!(
            HearingDownload::new(dir.clone(), Some(larger())).state(),
            HearingState::Missing,
            "a file of the wrong size is not finished"
        );
        std::fs::write(dir.join("decoder.onnx"), b"ab").unwrap();
        let ready = HearingDownload::new(dir.clone(), Some(larger()));
        assert_eq!(ready.state(), HearingState::Ready);
        assert_eq!(ready.ready_dir(), Some(dir.clone()));
        assert!(ready.begin().is_none(), "nothing to download");
        ready.remove().unwrap();
        assert_eq!(ready.state(), HearingState::Missing);
        assert!(!dir.join("encoder.onnx").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_starts_once_and_can_be_cancelled() {
        let dir = scratch("begin");
        let download = HearingDownload::new(dir.clone(), Some(larger()));
        let cancel = download.begin().expect("the first start goes ahead");
        assert_eq!(
            download.state(),
            HearingState::Downloading { done: 0, total: 5 }
        );
        assert!(download.begin().is_none(), "a second start is ignored");
        download.advance(2);
        assert_eq!(
            download.state(),
            HearingState::Downloading { done: 2, total: 5 }
        );
        download.cancel();
        assert!(cancel.is_cancelled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_model_nothing_is_offered() {
        let download = HearingDownload::new(scratch("none"), None);
        assert_eq!(download.state(), HearingState::Unavailable);
        assert!(download.model().is_none());
        assert!(download.begin().is_none());
    }

    #[test]
    fn the_release_address_names_this_version() {
        assert!(RELEASE_FILES.starts_with("https://github.com/"));
        assert!(RELEASE_FILES.ends_with(concat!("/v", env!("CARGO_PKG_VERSION"))));
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }
}
