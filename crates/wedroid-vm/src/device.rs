use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Graphics performance profile (see §3 of the development plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GpuProfile {
    /// gfxstream via virtio-gpu-rutabaga — same stack as the official
    /// Android Emulator; requires QEMU built with rutabaga.
    Gaming,
    Venus,
    /// VirGL without Vulkan or host-visible blobs.
    #[default]
    Compatibility,
    Software,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "profile", rename_all = "lowercase")]
pub enum BootProfile {
    #[default]
    Disk,
    X86_64 {
        cmdline: String,
        #[serde(default)]
        nvme: bool,
    },
}

/// Persisted configuration of an Android virtual device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeviceConfig {
    pub name: String,
    /// Path to the system qcow2 disk.
    pub image: PathBuf,
    #[serde(default)]
    pub boot: BootProfile,
    #[serde(default = "default_cpus")]
    pub cpus: u32,
    #[serde(default = "default_ram")]
    pub ram_mib: u32,
    #[serde(default)]
    pub gpu: GpuProfile,
    /// Host memory aperture in MiB for Venus or gfxstream.
    #[serde(default = "default_vram")]
    pub gpu_hostmem_mib: u32,
    #[serde(default = "default_resolution")]
    pub resolution: (u32, u32),
    /// Local port forwarded to the guest adbd (tcp:5555).
    #[serde(default = "default_adb_port")]
    pub adb_port: u16,
    /// ARM app support advertised by the x86 Android image.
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
            boot: BootProfile::default(),
            cpus: default_cpus(),
            ram_mib: default_ram(),
            gpu: GpuProfile::default(),
            gpu_hostmem_mib: default_vram(),
            resolution: default_resolution(),
            adb_port: default_adb_port(),
            arm_translation: false,
        }
    }

    /// Use the native VirGL and Venus profile without reducing custom allocations.
    pub fn optimize_for_gaming(&mut self) {
        self.cpus = self.cpus.max(4);
        self.ram_mib = self.ram_mib.max(6144);
        self.gpu = GpuProfile::Venus;
        self.gpu_hostmem_mib = self.gpu_hostmem_mib.max(4096);
    }

    /// Stable identifier safe for file names (no spaces/uppercase).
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
