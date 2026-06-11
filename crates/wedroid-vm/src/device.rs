use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Perfil de desempenho gráfico (ver §3 do plano).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GpuProfile {
    /// gfxstream via virtio-gpu-rutabaga — mesma pilha do Android Emulator
    /// oficial; requer QEMU compilado com rutabaga.
    Gaming,
    /// Venus/VirGL via virtio-vga-gl — disponível em qualquer QEMU de distro.
    #[default]
    Compatibility,
}

/// Configuração persistida de um dispositivo virtual Android.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeviceConfig {
    pub name: String,
    /// Caminho do qcow2 do sistema.
    pub image: PathBuf,
    #[serde(default = "default_cpus")]
    pub cpus: u32,
    #[serde(default = "default_ram")]
    pub ram_mib: u32,
    #[serde(default)]
    pub gpu: GpuProfile,
    /// Memória de vídeo do gfxstream em MiB (apenas perfil Gaming).
    #[serde(default = "default_vram")]
    pub gpu_hostmem_mib: u32,
    #[serde(default = "default_resolution")]
    pub resolution: (u32, u32),
    /// Porta local encaminhada para o adbd do convidado (tcp:5555).
    #[serde(default = "default_adb_port")]
    pub adb_port: u16,
    /// Habilita tradução ARM→x86 (libndk/libhoudini) na imagem, se suportado.
    #[serde(default)]
    pub arm_translation: bool,
}

fn default_cpus() -> u32 {
    4
}
fn default_ram() -> u32 {
    4096
}
fn default_vram() -> u32 {
    2048
}
fn default_resolution() -> (u32, u32) {
    (1280, 720)
}
fn default_adb_port() -> u16 {
    5555
}

impl DeviceConfig {
    pub fn new(name: impl Into<String>, image: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            image: image.into(),
            cpus: default_cpus(),
            ram_mib: default_ram(),
            gpu: GpuProfile::default(),
            gpu_hostmem_mib: default_vram(),
            resolution: default_resolution(),
            adb_port: default_adb_port(),
            arm_translation: false,
        }
    }

    /// Preset "Otimizar para jogos": mais CPU/RAM e gfxstream.
    pub fn optimize_for_gaming(&mut self) {
        let host_cpus = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(4);
        self.cpus = (host_cpus.saturating_sub(2)).clamp(4, 8);
        self.ram_mib = self.ram_mib.max(8192);
        self.gpu = GpuProfile::Gaming;
        self.gpu_hostmem_mib = self.gpu_hostmem_mib.max(4096);
    }

    /// Identificador estável para nomes de arquivo (sem espaços/maiúsculas).
    pub fn slug(&self) -> String {
        self.name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    }
}
