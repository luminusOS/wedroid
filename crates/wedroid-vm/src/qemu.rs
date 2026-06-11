use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::device::{DeviceConfig, GpuProfile};
use crate::VmError;

/// Diretório de sockets/estado efêmero (XDG_RUNTIME_DIR/wedroid).
pub fn default_runtime_dir() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("wedroid")
}

/// `true` se /dev/kvm existe e é acessível para leitura/escrita.
pub fn kvm_available() -> bool {
    let path = Path::new("/dev/kvm");
    path.exists()
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .is_ok()
}

/// Modo de exibição do QEMU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayMode {
    /// `-display dbus,p2p=on,addr=unix:path=...` — consumido pelo libmks
    /// (caminho definitivo, zero-copy via DMA-BUF).
    DbusP2p { socket: PathBuf },
    /// Janela GTK do próprio QEMU — fallback provisório enquanto os
    /// bindings do libmks não estão prontos (Fase 0).
    Gtk,
    /// Sem display (testes/headless).
    None,
}

/// Monta a linha de comando completa do QEMU para um dispositivo.
pub fn build_args(cfg: &DeviceConfig, display: &DisplayMode, qmp_socket: &Path) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let push = |args: &mut Vec<String>, items: &[&str]| {
        args.extend(items.iter().map(|s| s.to_string()));
    };

    push(
        &mut args,
        &["-enable-kvm", "-cpu", "host", "-machine", "q35"],
    );
    args.extend(["-smp".into(), cfg.cpus.to_string()]);
    args.extend(["-m".into(), format!("{}M", cfg.ram_mib)]);

    match display {
        DisplayMode::DbusP2p { socket } => {
            args.extend([
                "-display".into(),
                format!("dbus,gl=on,p2p=on,addr=unix:path={}", socket.display()),
            ]);
        }
        DisplayMode::Gtk => push(&mut args, &["-display", "gtk,gl=on"]),
        DisplayMode::None => push(&mut args, &["-display", "none"]),
    }

    match cfg.gpu {
        GpuProfile::Gaming => {
            args.extend([
                "-device".into(),
                format!(
                    "virtio-gpu-rutabaga,gfxstream-vulkan=on,hostmem={}M,cross-domain=on",
                    cfg.gpu_hostmem_mib
                ),
            ]);
        }
        GpuProfile::Compatibility => push(&mut args, &["-device", "virtio-vga-gl"]),
    }

    push(
        &mut args,
        &[
            "-device",
            "virtio-multitouch-pci",
            "-device",
            "virtio-keyboard-pci",
            "-device",
            "virtio-tablet-pci",
        ],
    );

    push(&mut args, &["-audiodev", "pipewire,id=snd0"]);
    push(&mut args, &["-device", "virtio-sound-pci,audiodev=snd0"]);

    args.extend([
        "-netdev".into(),
        format!("user,id=n0,hostfwd=tcp:127.0.0.1:{}-:5555", cfg.adb_port),
    ]);
    push(&mut args, &["-device", "virtio-net-pci,netdev=n0"]);

    args.extend([
        "-drive".into(),
        format!("file={},if=virtio,format=qcow2", cfg.image.display()),
    ]);

    args.extend([
        "-qmp".into(),
        format!("unix:{},server,nowait", qmp_socket.display()),
    ]);

    push(&mut args, &["-no-user-config", "-nodefaults"]);
    args
}

/// Processo QEMU em execução para um dispositivo.
pub struct VmHandle {
    pub child: Child,
    pub qmp_socket: PathBuf,
    pub display_socket: Option<PathBuf>,
}

impl VmHandle {
    /// Inicia o QEMU para `cfg`. Sockets ficam em `runtime_dir`.
    pub fn spawn(
        cfg: &DeviceConfig,
        display: DisplayMode,
        runtime_dir: &Path,
        qemu_binary: &str,
    ) -> Result<Self, VmError> {
        if !kvm_available() {
            return Err(VmError::KvmUnavailable);
        }
        if !cfg.image.exists() {
            return Err(VmError::MissingImage(cfg.image.clone()));
        }
        std::fs::create_dir_all(runtime_dir)?;
        let qmp_socket = runtime_dir.join(format!("{}.qmp", cfg.slug()));
        let _ = std::fs::remove_file(&qmp_socket);

        let display_socket = match &display {
            DisplayMode::DbusP2p { socket } => Some(socket.clone()),
            _ => None,
        };
        let args = build_args(cfg, &display, &qmp_socket);
        tracing::info!(device = %cfg.name, "iniciando QEMU: {qemu_binary} {}", args.join(" "));

        let child = Command::new(qemu_binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        Ok(Self {
            child,
            qmp_socket,
            display_socket,
        })
    }

    /// `true` enquanto o processo QEMU não terminou.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Desligamento gracioso via QMP; cai para SIGKILL se o QMP falhar.
    pub async fn shutdown(&mut self) -> Result<(), VmError> {
        match crate::qmp::QmpClient::connect(&self.qmp_socket).await {
            Ok(mut qmp) => {
                let _ = qmp.system_powerdown().await;
            }
            Err(e) => {
                tracing::warn!("QMP indisponível ({e}); matando processo");
                let _ = self.child.kill();
            }
        }
        Ok(())
    }

    /// Encerramento imediato (SIGKILL).
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for VmHandle {
    fn drop(&mut self) {
        // Não deixa QEMU órfão se o app sair com a VM ligada.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        let _ = std::fs::remove_file(&self.qmp_socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> DeviceConfig {
        let mut c = DeviceConfig::new("Pixel Tab", "/tmp/android.qcow2");
        c.cpus = 6;
        c.ram_mib = 8192;
        c.adb_port = 5557;
        c
    }

    fn joined(args: &[String]) -> String {
        args.join(" ")
    }

    #[test]
    fn gaming_profile_uses_rutabaga_gfxstream() {
        let mut c = cfg();
        c.gpu = GpuProfile::Gaming;
        c.gpu_hostmem_mib = 4096;
        let args = build_args(&c, &DisplayMode::None, Path::new("/run/q.qmp"));
        let s = joined(&args);
        assert!(s.contains("virtio-gpu-rutabaga,gfxstream-vulkan=on,hostmem=4096M"));
        assert!(!s.contains("virtio-vga-gl"));
    }

    #[test]
    fn compatibility_profile_uses_virgl() {
        let args = build_args(&cfg(), &DisplayMode::None, Path::new("/run/q.qmp"));
        let s = joined(&args);
        assert!(s.contains("virtio-vga-gl"));
        assert!(!s.contains("rutabaga"));
    }

    #[test]
    fn dbus_display_points_to_socket() {
        let args = build_args(
            &cfg(),
            &DisplayMode::DbusP2p {
                socket: "/run/wedroid/d.sock".into(),
            },
            Path::new("/run/q.qmp"),
        );
        let s = joined(&args);
        assert!(s.contains("dbus,gl=on,p2p=on,addr=unix:path=/run/wedroid/d.sock"));
    }

    #[test]
    fn essential_devices_present() {
        let args = build_args(&cfg(), &DisplayMode::None, Path::new("/run/q.qmp"));
        let s = joined(&args);
        assert!(s.contains("-enable-kvm"));
        assert!(s.contains("virtio-multitouch-pci"));
        assert!(s.contains("pipewire"));
        assert!(s.contains("hostfwd=tcp:127.0.0.1:5557-:5555"));
        assert!(s.contains("-smp 6"));
        assert!(s.contains("-m 8192M"));
        assert!(s.contains("file=/tmp/android.qcow2,if=virtio,format=qcow2"));
    }

    #[test]
    fn slug_is_filesystem_safe() {
        assert_eq!(cfg().slug(), "pixel-tab");
        let c = DeviceConfig::new("Meu Jogo!! (teste)", "/x.qcow2");
        assert_eq!(c.slug(), "meu-jogo-teste");
    }

    #[test]
    fn gaming_preset_raises_resources() {
        let mut c = cfg();
        c.ram_mib = 2048;
        c.optimize_for_gaming();
        assert_eq!(c.gpu, GpuProfile::Gaming);
        assert!(c.ram_mib >= 8192);
        assert!(c.cpus >= 4);
    }
}
