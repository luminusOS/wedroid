//! Ciclo de vida das máquinas virtuais Android do WeDroid.
//!
//! Constrói a linha de comando do QEMU a partir de um [`DeviceConfig`],
//! gerencia o processo (spawn/parada), fala QMP e persiste os dispositivos
//! em disco.

pub mod device;
pub mod qemu;
pub mod qmp;
pub mod store;

pub use device::{DeviceConfig, GpuProfile};
pub use qemu::{kvm_available, VmHandle};
pub use store::DeviceStore;

#[derive(Debug, thiserror::Error)]
pub enum VmError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("QMP: {0}")]
    Qmp(String),
    #[error("KVM indisponível (/dev/kvm inacessível)")]
    KvmUnavailable,
    #[error("imagem do sistema não encontrada: {0}")]
    MissingImage(std::path::PathBuf),
}
