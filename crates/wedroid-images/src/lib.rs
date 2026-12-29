//! Android system image catalog and verified downloads.
//!
//! The built-in catalog lists WeDroid-ready QEMU images.
//!
//! Downloads stream to a `.part` file, hash as they go, and only move
//! to the final destination after the (optional) sha256 check passes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod package;
pub use package::{import_package, package_arch, ImportedPackage};

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("download: {0}")]
    Http(#[from] reqwest::Error),
    #[error("sha256 mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("invalid catalog: {0}")]
    Catalog(#[from] serde_json::Error),
    #[error("invalid QEMU package: {0}")]
    Package(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X86_64,
    #[serde(other)]
    Unsupported,
}

/// What the downloaded file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    /// Ready-to-boot disk image.
    #[default]
    Disk,
}

/// A system image available for download.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageEntry {
    /// Stable identifier.
    pub id: String,
    /// Name shown in the UI.
    pub name: String,
    pub android_version: String,
    pub arch: Arch,
    #[serde(default)]
    pub kind: ImageKind,
    pub url: String,
    /// Lowercase hex sha256. `None` when the publisher provides no
    /// checksum — the download is then accepted unverified (logged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub size_bytes: u64,
    /// Bundled ARM translation layer (libndk/libhoudini), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm_translation: Option<String>,
}

impl ImageEntry {
    /// File name for the local copy of this download.
    pub fn file_name(&self) -> String {
        let ext = match self.kind {
            ImageKind::Disk => "qcow2",
        };
        format!("{}.{ext}", self.id)
    }
}

/// Built-in catalog. It intentionally does not point to raw Cuttlefish artifacts:
/// those must be converted by `wedroid-images` before the app can boot them.
const BUILTIN_CATALOG: &str = include_str!("catalog.json");

pub fn builtin_catalog() -> Result<Vec<ImageEntry>, ImageError> {
    Ok(serde_json::from_str(BUILTIN_CATALOG)?)
}

/// Streams a file's sha256 (no full read into RAM).
pub fn file_sha256(path: &Path) -> Result<String, ImageError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Verifies a file's sha256 against `expected` (case-insensitive).
pub fn verify_sha256(path: &Path, expected: &str) -> Result<(), ImageError> {
    let actual = file_sha256(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(ImageError::ChecksumMismatch {
            expected: expected.to_lowercase(),
            actual,
        })
    }
}

/// Download progress: (bytes received, total when known).
pub type Progress = (u64, Option<u64>);

/// Downloads `entry.url` into `dest`, verifying sha256 before the move
/// when the entry carries a checksum.
///
/// `on_progress` is called for every received chunk.
pub async fn download_image(
    entry: &ImageEntry,
    dest: &Path,
    mut on_progress: impl FnMut(Progress),
) -> Result<PathBuf, ImageError> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let partial = dest.with_extension("part");

    let response = reqwest::get(&entry.url).await?.error_for_status()?;
    let total = response.content_length();
    let mut stream = response.bytes_stream();
    let mut file = tokio::fs::File::create(&partial).await?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        received += chunk.len() as u64;
        on_progress((received, total));
    }
    file.flush().await?;
    drop(file);

    let actual = hex::encode(hasher.finalize());
    match &entry.sha256 {
        Some(expected) if !actual.eq_ignore_ascii_case(expected) => {
            tokio::fs::remove_file(&partial).await.ok();
            return Err(ImageError::ChecksumMismatch {
                expected: expected.to_lowercase(),
                actual,
            });
        }
        Some(_) => {}
        None => {
            tracing::warn!(
                id = %entry.id,
                sha256 = %actual,
                "catalog entry has no checksum; accepting download unverified"
            );
        }
    }
    tokio::fs::rename(&partial, dest).await?;
    Ok(dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn builtin_catalog_parses() {
        let catalog = builtin_catalog().unwrap();
        for entry in &catalog {
            assert_eq!(entry.kind, ImageKind::Disk);
            assert!(entry.url.starts_with("https://"));
        }
    }

    #[test]
    fn sha256_verifies() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(b"wedroid").unwrap();
        // sha256("wedroid")
        let expected = "79f123819f4b97833e9cb0efcfe33831373e76816ca9996412593541a9138eed";
        let actual = file_sha256(f.path()).unwrap();
        assert_eq!(actual, expected);
        verify_sha256(f.path(), &expected.to_uppercase()).unwrap();
        assert!(matches!(
            verify_sha256(f.path(), &"0".repeat(64)),
            Err(ImageError::ChecksumMismatch { .. })
        ));
    }
}
