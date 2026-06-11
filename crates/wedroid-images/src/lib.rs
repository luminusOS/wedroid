//! Catálogo de imagens de sistema Android e download verificado.
//!
//! O catálogo embutido lista builds conhecidas (Bliss OS etc.); o download
//! grava em arquivo temporário, confere o sha256 em streaming e só então
//! move para o destino final.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("download: {0}")]
    Http(#[from] reqwest::Error),
    #[error("sha256 não confere: esperado {expected}, obtido {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("catálogo inválido: {0}")]
    Catalog(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X86_64,
    Arm64,
}

/// Uma imagem de sistema disponível para download.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageEntry {
    /// Identificador estável (ex.: "blissos-16-gapps").
    pub id: String,
    /// Nome exibido na UI.
    pub name: String,
    pub android_version: String,
    pub arch: Arch,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    /// Camada de tradução ARM incluída (libndk/libhoudini), se houver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm_translation: Option<String>,
}

/// Catálogo embutido. URLs e hashes reais entram na Fase 1, validados
/// contra os espelhos oficiais do Bliss OS / Android Generic Project.
const BUILTIN_CATALOG: &str = include_str!("catalog.json");

pub fn builtin_catalog() -> Result<Vec<ImageEntry>, ImageError> {
    Ok(serde_json::from_str(BUILTIN_CATALOG)?)
}

/// Calcula o sha256 de um arquivo em streaming (sem carregar na RAM).
pub fn file_sha256(path: &Path) -> Result<String, ImageError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Confere o sha256 de `path` contra `expected` (case-insensitive).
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

/// Progresso de download: (bytes baixados, total se conhecido).
pub type Progress = (u64, Option<u64>);

/// Baixa `entry.url` para `dest`, verificando o sha256 antes de mover.
///
/// `on_progress` é chamado a cada chunk recebido.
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
    if !actual.eq_ignore_ascii_case(&entry.sha256) {
        tokio::fs::remove_file(&partial).await.ok();
        return Err(ImageError::ChecksumMismatch {
            expected: entry.sha256.to_lowercase(),
            actual,
        });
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
        assert!(!catalog.is_empty());
        assert!(catalog.iter().any(|e| e.arch == Arch::X86_64));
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
