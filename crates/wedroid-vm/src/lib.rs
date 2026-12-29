//! Lifecycle of WeDroid's Android virtual machines.
//!
//! Builds the QEMU command line from a [`DeviceConfig`], manages the
//! process (spawn/stop), speaks QMP and persists devices on disk.

pub mod device;
pub mod qemu;
pub mod qmp;
pub mod store;

pub use device::{BootProfile, DeviceConfig, GpuProfile};
pub use qemu::{kvm_available, VmHandle};
pub use store::DeviceStore;

#[derive(Debug, thiserror::Error)]
pub enum VmError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("QMP: {0}")]
    Qmp(String),
    #[error("an x86_64 host with access to /dev/kvm is required")]
    KvmUnavailable,
    #[error("system image not found: {0}")]
    MissingImage(std::path::PathBuf),
    #[error("qemu-img failed: {0}")]
    QemuImg(String),
}
