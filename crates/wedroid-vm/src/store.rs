use std::path::{Path, PathBuf};

use crate::device::DeviceConfig;
use crate::VmError;

/// Persistência dos dispositivos em `~/.local/share/wedroid/devices/*.json`.
pub struct DeviceStore {
    dir: PathBuf,
}

impl DeviceStore {
    /// Local padrão dentro do XDG data dir do usuário.
    pub fn default_location() -> Result<Self, VmError> {
        let dir = dirs::data_dir()
            .ok_or_else(|| VmError::Io(std::io::Error::other("XDG data dir indisponível")))?
            .join("wedroid")
            .join("devices");
        Self::at(dir)
    }

    pub fn at(dir: impl Into<PathBuf>) -> Result<Self, VmError> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn list(&self) -> Result<Vec<DeviceConfig>, VmError> {
        let mut devices = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                match std::fs::read_to_string(&path)
                    .map_err(VmError::from)
                    .and_then(|s| serde_json::from_str(&s).map_err(VmError::from))
                {
                    Ok(cfg) => devices.push(cfg),
                    Err(e) => tracing::warn!("dispositivo inválido em {path:?}: {e}"),
                }
            }
        }
        devices.sort_by(|a: &DeviceConfig, b: &DeviceConfig| a.name.cmp(&b.name));
        Ok(devices)
    }

    pub fn save(&self, cfg: &DeviceConfig) -> Result<PathBuf, VmError> {
        let path = self.dir.join(format!("{}.json", cfg.slug()));
        std::fs::write(&path, serde_json::to_string_pretty(cfg)?)?;
        Ok(path)
    }

    pub fn remove(&self, cfg: &DeviceConfig) -> Result<(), VmError> {
        let path = self.dir.join(format!("{}.json", cfg.slug()));
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_list_remove_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let store = DeviceStore::at(tmp.path().join("devices")).unwrap();
        assert!(store.list().unwrap().is_empty());

        let a = DeviceConfig::new("Beta", "/b.qcow2");
        let b = DeviceConfig::new("Alfa", "/a.qcow2");
        store.save(&a).unwrap();
        store.save(&b).unwrap();

        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "Alfa", "ordenado por nome");

        store.remove(&a).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
    }
}
