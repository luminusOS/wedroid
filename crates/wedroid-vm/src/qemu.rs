use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::device::{BootProfile, DeviceConfig, GpuProfile};
use crate::VmError;

/// Directory for sockets/ephemeral state (XDG_RUNTIME_DIR/wedroid).
pub fn default_runtime_dir() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("wedroid")
}

fn resolve_qemu_binary(override_path: Option<PathBuf>, data_dir: Option<&Path>) -> PathBuf {
    if let Some(path) = override_path.filter(|path| !path.as_os_str().is_empty()) {
        return path;
    }
    if let Some(data_dir) = data_dir {
        let bundled = data_dir.join("wedroid/runtime/bin/qemu-system-x86_64");
        if bundled.is_file() {
            return bundled;
        }
    }
    PathBuf::from("qemu-system-x86_64")
}

fn qemu_binary() -> PathBuf {
    resolve_qemu_binary(
        std::env::var_os("WEDROID_QEMU").map(PathBuf::from),
        dirs::data_dir().as_deref(),
    )
}

fn render_server() -> Option<PathBuf> {
    let server = dirs::data_dir()?.join("wedroid/runtime/libexec/virgl_render_server");
    server.is_file().then_some(server)
}

/// `true` if /dev/kvm exists and is readable/writable.
pub fn kvm_available() -> bool {
    let path = Path::new("/dev/kvm");
    cfg!(target_arch = "x86_64")
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .is_ok()
}

/// QEMU display mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayMode {
    /// libmks 0.1.5 looks up org.qemu on a message bus.
    Dbus { gl: bool },
    /// No display (tests/headless).
    None,
}

/// Builds the full QEMU command line for a device.
pub fn build_args(cfg: &DeviceConfig, display: &DisplayMode, qmp_socket: &Path) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let push = |args: &mut Vec<String>, items: &[&str]| {
        args.extend(items.iter().map(|s| s.to_string()));
    };

    push(
        &mut args,
        &["-enable-kvm", "-cpu", "host", "-machine", "q35"],
    );
    if let BootProfile::X86_64 { cmdline, .. } = &cfg.boot {
        let file = |name| cfg.image.with_file_name(name).display().to_string();
        args.extend([
            "-kernel".into(),
            file("kernel"),
            "-initrd".into(),
            file("initrd"),
        ]);
        args.extend(["-append".into(), cmdline.clone()]);
    }
    args.extend(["-smp".into(), cfg.cpus.to_string()]);
    args.extend(["-m".into(), format!("{}M", cfg.ram_mib)]);

    let gpu = match display {
        DisplayMode::Dbus { gl: false } => GpuProfile::Software,
        _ => cfg.gpu,
    };
    match display {
        DisplayMode::Dbus { .. } => {
            let node = std::env::var("WEDROID_RENDER_NODE").ok();
            args.extend([
                "-display".into(),
                dbus_display(qmp_socket, gpu != GpuProfile::Software, node.as_deref()),
            ]);
        }
        DisplayMode::None => push(&mut args, &["-display", "none"]),
    }

    let disk = cfg.image.display().to_string().replace(',', ",,");
    if let BootProfile::X86_64 { nvme, .. } = &cfg.boot {
        // Android's boot device path must stay stable across graphics profiles.
        args.extend([
            "-drive".into(),
            format!("file={disk},if=none,id=super_drive,format=qcow2"),
        ]);
        let controller = if *nvme {
            "nvme,drive=super_drive,serial=wedroid0,addr=04.0"
        } else {
            "virtio-blk-pci,drive=super_drive,addr=04.0"
        };
        push(&mut args, &["-device", controller]);
    }
    match gpu {
        GpuProfile::Software => push(&mut args, &["-device", "virtio-vga"]),
        GpuProfile::Venus => {
            let adapter = match cfg.boot {
                BootProfile::Disk => "virtio-vga-gl",
                BootProfile::X86_64 { .. } => "virtio-gpu-gl-pci",
            };
            let (width, height) = cfg.resolution;
            args.extend([
                "-device".into(),
                format!(
                    "{adapter},hostmem={}M,blob=on,venus=on,addr=01.0,xres={width},yres={height}",
                    cfg.gpu_hostmem_mib
                ),
            ]);
        }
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

    if matches!(cfg.boot, BootProfile::Disk) {
        args.extend([
            "-drive".into(),
            format!("file={disk},if=virtio,format=qcow2"),
        ]);
    }

    args.extend([
        "-qmp".into(),
        format!(
            "unix:{},server=on,wait=off",
            qmp_socket.display().to_string().replace(',', ",,")
        ),
    ]);

    push(&mut args, &["-no-user-config", "-nodefaults"]);
    args
}

/// Creates an empty qcow2 disk via `qemu-img create`.
pub fn create_disk_image(path: &Path, size_gib: u32) -> Result<(), VmError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let output = Command::new("qemu-img")
        .args([
            "create",
            "-f",
            "qcow2",
            &path.display().to_string(),
            &format!("{size_gib}G"),
        ])
        .output()?;
    if !output.status.success() {
        return Err(VmError::QemuImg(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

fn dbus_display(socket: &Path, gl: bool, render_node: Option<&str>) -> String {
    let state = if gl { "on" } else { "off" };
    let mut option = format!("dbus,gl={state},addr={}", display_address(socket));
    if let Some(node) = render_node.filter(|node| gl && !node.is_empty()) {
        option.push_str(",rendernode=");
        option.push_str(&node.replace(',', ",,"));
    }
    option
}

pub fn display_address(qmp_socket: &Path) -> String {
    let mut address = String::from("unix:path=");
    for byte in qmp_socket
        .with_extension("bus")
        .as_os_str()
        .as_encoded_bytes()
    {
        if byte.is_ascii_alphanumeric() || b"/_-.".contains(byte) {
            address.push(*byte as char);
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

#[derive(Debug)]
struct DisplayBus(Child);

impl DisplayBus {
    fn start(qmp_socket: &Path) -> Result<Self, VmError> {
        let mut bus = Self(
            Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
                .arg(format!("--address={}", display_address(qmp_socket)))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| std::io::Error::new(e.kind(), format!("dbus-daemon: {e}")))?,
        );
        let stdout = bus.0.stdout.take().expect("piped bus address");
        if BufReader::new(stdout).read_line(&mut String::new())? == 0 {
            return Err(std::io::Error::other("failed to start private display bus").into());
        }
        Ok(bus)
    }
}

impl Drop for DisplayBus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A running QEMU process for a device.
#[derive(Debug)]
pub struct VmHandle {
    pub child: Child,
    pub qmp_socket: PathBuf,
    _bus: Option<DisplayBus>,
    _sockets: tempfile::TempDir,
}

impl VmHandle {
    /// Starts QEMU for `cfg`. Sockets live under `runtime_dir`.
    pub fn spawn(
        cfg: &DeviceConfig,
        display: DisplayMode,
        runtime_dir: &Path,
    ) -> Result<Self, VmError> {
        let qemu_binary = qemu_binary();
        if !cfg.image.is_file() {
            return Err(VmError::MissingImage(cfg.image.clone()));
        }
        let files: &[&str] = match cfg.boot {
            BootProfile::Disk => &[],
            BootProfile::X86_64 { .. } => &["kernel", "initrd"],
        };
        for file in files {
            let path = cfg.image.with_file_name(file);
            if !path.is_file() {
                return Err(VmError::MissingImage(path));
            }
        }
        if !kvm_available() {
            return Err(VmError::KvmUnavailable);
        }
        std::fs::create_dir_all(runtime_dir)?;
        let sockets = tempfile::Builder::new()
            .prefix("vm-")
            .tempdir_in(runtime_dir)?;
        let qmp_socket = sockets.path().canonicalize()?.join("qemu.qmp");
        let bus = match display {
            DisplayMode::Dbus { .. } => Some(DisplayBus::start(&qmp_socket)?),
            DisplayMode::None => None,
        };

        let args = build_args(cfg, &display, &qmp_socket);
        tracing::info!(device = %cfg.name, "starting {}", qemu_binary.display());

        let mut command = Command::new(&qemu_binary);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        if let Some(server) = render_server() {
            if std::env::var_os("RENDER_SERVER_EXEC_PATH").is_none() {
                command.env("RENDER_SERVER_EXEC_PATH", server);
            }
        }
        let child = command.spawn().map_err(|e| {
            std::io::Error::new(e.kind(), format!("{}: {e}", qemu_binary.display()))
        })?;

        Ok(Self {
            child,
            qmp_socket,
            _bus: bus,
            _sockets: sockets,
        })
    }

    /// `true` while the QEMU process has not exited.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Graceful shutdown via QMP; falls back to SIGKILL if QMP fails.
    pub async fn shutdown(&mut self) -> Result<(), VmError> {
        match crate::qmp::QmpClient::connect(&self.qmp_socket).await {
            Ok(mut qmp) => {
                let _ = qmp.system_powerdown().await;
            }
            Err(e) => {
                tracing::warn!("QMP unavailable ({e}); killing process");
                let _ = self.child.kill();
            }
        }
        Ok(())
    }

    /// Immediate termination (SIGKILL).
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for VmHandle {
    fn drop(&mut self) {
        // Don't leave an orphan QEMU if the app exits with the VM on.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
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
    fn render_node_only_applies_to_accelerated_dbus_displays() {
        let socket = Path::new("/tmp/vm.qmp");
        let node = Some("/dev/dri/renderD128");
        assert_eq!(
            dbus_display(socket, true, node),
            "dbus,gl=on,addr=unix:path=/tmp/vm.bus,rendernode=/dev/dri/renderD128"
        );
        assert_eq!(
            dbus_display(socket, false, node),
            "dbus,gl=off,addr=unix:path=/tmp/vm.bus"
        );
        assert_eq!(
            dbus_display(socket, true, None),
            "dbus,gl=on,addr=unix:path=/tmp/vm.bus"
        );
        assert!(
            dbus_display(socket, true, Some("/dev/dri/a,b")).ends_with("rendernode=/dev/dri/a,,b")
        );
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
    fn display_uses_a_private_bus_without_peer_mode() {
        let args = build_args(
            &cfg(),
            &DisplayMode::Dbus { gl: true },
            Path::new("/run/q.qmp"),
        );
        let s = joined(&args);
        assert!(s.contains("dbus,gl=on,addr=unix:path=/run/q.bus"));
        assert!(!s.contains("p2p=on"));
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
        let c = DeviceConfig::new("My Game!! (test)", "/x.qcow2");
        assert_eq!(c.slug(), "my-game-test");
    }

    #[test]
    fn gaming_preset_raises_resources() {
        let mut c = cfg();
        c.ram_mib = 2048;
        c.optimize_for_gaming();
        assert_eq!(c.gpu, GpuProfile::Venus);
        assert_eq!(c.ram_mib, 6144);
        assert_eq!(c.cpus, 6);
    }

    #[test]
    fn bundled_qemu_runtime_is_preferred_but_can_be_overridden() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        assert_eq!(
            resolve_qemu_binary(None, Some(data)),
            PathBuf::from("qemu-system-x86_64")
        );
        let bundled = data.join("wedroid/runtime/bin/qemu-system-x86_64");
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, b"").unwrap();
        assert_eq!(resolve_qemu_binary(None, Some(data)), bundled);
        assert_eq!(
            resolve_qemu_binary(Some(PathBuf::from("/opt/qemu")), Some(data)),
            PathBuf::from("/opt/qemu")
        );
    }
}
