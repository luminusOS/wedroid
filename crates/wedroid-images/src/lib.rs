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
pub use package::{
    import_package, install_package_archive, package_arch, package_info, verify_package_dir,
    ImportedPackage, PackageInfo,
};

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("download: {0}")]
    Http(#[from] reqwest::Error),
    #[error("sha256 mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("size mismatch: expected {expected} bytes, got {actual}")]
    SizeMismatch { expected: u64, actual: u64 },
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
    /// Gzipped tar archive containing a direct-boot QEMU package.
    Package,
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
    /// Primary download URL, or the first entry when `parts` is empty.
    pub url: String,
    /// Alternative URLs that together form the same file. Used for release
    /// assets split below the hosting provider's per-file size limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// Lowercase hex sha256 of the complete file. `None` when the publisher
    /// provides no checksum — the download is then accepted unverified (logged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Total size in bytes of the complete file.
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
            ImageKind::Package => "tar.gz",
        };
        format!("{}.{ext}", self.id)
    }

    /// URLs to fetch in order. When the release is split, every part is
    /// concatenated into the same local file before verification.
    pub fn download_urls(&self) -> Vec<&str> {
        if self.parts.is_empty() {
            vec![self.url.as_str()]
        } else {
            self.parts.iter().map(String::as_str).collect()
        }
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
    let urls = entry.download_urls();
    let expected_total = (entry.size_bytes > 0).then_some(entry.size_bytes);

    let mut file = tokio::fs::File::create(&partial).await?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut fallback_total: Option<u64> = None;

    for url in &urls {
        let response = reqwest::get(*url).await?.error_for_status()?;
        if urls.len() == 1 {
            fallback_total = response.content_length();
        } else if let Some(length) = response.content_length() {
            fallback_total = Some(fallback_total.unwrap_or(0).saturating_add(length));
        }
        let total = expected_total.or(fallback_total);
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            received += chunk.len() as u64;
            on_progress((received, total));
        }
    }
    file.flush().await?;
    drop(file);

    if let Some(expected) = expected_total {
        if received != expected {
            tokio::fs::remove_file(&partial).await.ok();
            return Err(ImageError::SizeMismatch {
                expected,
                actual: received,
            });
        }
    }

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
            assert!(matches!(entry.kind, ImageKind::Disk | ImageKind::Package));
            assert!(entry.url.starts_with("https://"));
            for url in entry.download_urls() {
                assert!(url.starts_with("https://"), "{url}");
            }
            if !entry.parts.is_empty() {
                assert_eq!(entry.download_urls()[0], entry.parts[0]);
            }
        }
    }

    #[test]
    fn split_download_urls_take_precedence() {
        let mut entry: ImageEntry = serde_json::from_str(
            r#"{
                "id": "split",
                "name": "Split",
                "android_version": "Android 11",
                "arch": "x86_64",
                "url": "https://example.invalid/first",
                "parts": ["https://example.invalid/part-00", "https://example.invalid/part-01"],
                "size_bytes": 4
            }"#,
        )
        .unwrap();
        assert_eq!(
            entry.download_urls(),
            vec![
                "https://example.invalid/part-00",
                "https://example.invalid/part-01"
            ]
        );
        entry.parts.clear();
        assert_eq!(entry.download_urls(), vec!["https://example.invalid/first"]);
    }

    #[tokio::test]
    async fn downloads_split_parts_into_one_verified_file() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for body in [&b"hello "[..], &b"world"[..]] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(body).unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("image.qcow2");
        let entry: ImageEntry = serde_json::from_str(&format!(
            r#"{{
                "id": "split",
                "name": "Split",
                "android_version": "Android 11",
                "arch": "x86_64",
                "url": "http://{address}/part0",
                "parts": ["http://{address}/part0", "http://{address}/part1"],
                "sha256": "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
                "size_bytes": 11
            }}"#
        ))
        .unwrap();
        let mut progress = Vec::new();
        download_image(&entry, &dest, |value| progress.push(value))
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
        assert_eq!(progress.last(), Some(&(11, Some(11))));
        assert!(!dest.with_extension("part").exists());
    }

    #[tokio::test]
    async fn rejects_wrong_size_and_removes_the_partial_file() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            stream.write_all(b"data").unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("image.qcow2");
        let entry: ImageEntry = serde_json::from_str(&format!(
            r#"{{
                "id": "short",
                "name": "Short",
                "android_version": "Android 11",
                "arch": "x86_64",
                "url": "http://{address}/image",
                "size_bytes": 10
            }}"#
        ))
        .unwrap();
        let error = download_image(&entry, &dest, |_| {}).await.unwrap_err();
        server.join().unwrap();
        assert!(matches!(
            error,
            ImageError::SizeMismatch {
                expected: 10,
                actual: 4
            }
        ));
        assert!(!dest.exists());
        assert!(!dest.with_extension("part").exists());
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
