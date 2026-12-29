use std::path::Path;

use wedroid_vm::qemu::{build_args, DisplayMode};
use wedroid_vm::{BootProfile, DeviceConfig, GpuProfile};

#[test]
fn legacy_devices_keep_kvm_and_disk_boot() {
    let cfg: DeviceConfig =
        serde_json::from_str(r#"{"name":"Old","image":"/disk.qcow2"}"#).unwrap();
    let args = build_args(&cfg, &DisplayMode::Dbus { gl: true }, Path::new("/tmp/qmp"));
    assert!(args.iter().any(|a| a == "-enable-kvm"));
    assert!(!args.iter().any(|a| a == "-kernel"));
    assert!(args
        .iter()
        .any(|a| a.contains("dbus,gl=on,addr=unix:path=/tmp/qmp.bus")));
    assert!(!args.iter().any(|a| a.contains("p2p=on")));
}

#[test]
fn native_package_preserves_boot_files_and_disk_slot() {
    let mut cfg = DeviceConfig::new("AluminiumOS", "/tmp/a,b/super_disk.qcow2");
    cfg.boot = BootProfile::X86_64 {
        cmdline: "console=ttyS0 test=1".into(),
        nvme: false,
    };
    let restored: DeviceConfig =
        serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(cfg, restored);
    let args = build_args(&cfg, &DisplayMode::Dbus { gl: true }, Path::new("/tmp/qmp"));
    let joined = args.join(" ");
    for expected in [
        "-enable-kvm -cpu host -machine q35",
        "-kernel /tmp/a,b/kernel",
        "-initrd /tmp/a,b/initrd",
        "file=/tmp/a,,b/super_disk.qcow2",
        "virtio-blk-pci,drive=super_drive,addr=04.0",
    ] {
        assert!(joined.contains(expected), "{joined}");
    }
    assert!(args.iter().any(|a| a == "console=ttyS0 test=1"));
    assert!(joined.contains("dbus,gl=on"));
}

#[test]
fn unsupported_saved_guests_cannot_fall_back_to_native_boot() {
    let old = r#"{"name":"Old","image":"disk.qcow2","boot":{"profile":"arm64","cmdline":"test"}}"#;
    assert!(serde_json::from_str::<DeviceConfig>(old).is_err());
}

#[test]
fn sdk_devices_cannot_launch_an_external_emulator() {
    let avd =
        r#"{"name":"Desktop","image":"/avds/Desktop.ini","boot":{"profile":"android_desktop"}}"#;
    assert!(serde_json::from_str::<DeviceConfig>(avd).is_err());
}

#[test]
fn venus_uses_virtio_gpu_with_blobs_and_preserves_the_nvme_slot() {
    let cfg: DeviceConfig = serde_json::from_str(
        r#"{"name":"Desktop","image":"/vm/disk.qcow2","gpu":"venus","gpu_hostmem_mib":4096,"resolution":[1920,1440],"boot":{"profile":"x86_64","cmdline":"console=ttyS0","nvme":true}}"#,
    ).unwrap();
    let args = build_args(&cfg, &DisplayMode::Dbus { gl: true }, Path::new("/vm/qmp"));
    let gpu = args
        .iter()
        .find(|a| a.starts_with("virtio-gpu-gl-pci,"))
        .unwrap();
    for option in [
        "hostmem=4096M",
        "blob=on",
        "venus=on",
        "addr=01.0",
        "xres=1920",
        "yres=1440",
    ] {
        assert!(gpu.split(',').any(|v| v == option), "{gpu}");
    }
    assert!(args.iter().any(|a| a.starts_with("dbus,gl=on,")));
    assert!(args
        .iter()
        .any(|a| a.starts_with("nvme,") && a.ends_with("addr=04.0")));
    assert!(args.iter().any(|a| a.contains("format=qcow2")));
    assert!(!args.iter().any(|a| a.contains("rutabaga")));
    let fallback = build_args(&cfg, &DisplayMode::Dbus { gl: false }, Path::new("/vm/qmp"));
    assert!(fallback.iter().any(|a| a == "virtio-vga"));
    assert!(fallback.iter().any(|a| a == "-enable-kvm"));
    assert!(!fallback.iter().any(|a| a.contains("venus=")));
}

#[test]
fn desktop_preset_keeps_a_vga_console_for_disk_only_devices() {
    let mut cfg = DeviceConfig::new("Desktop", "/vm/disk.qcow2");
    cfg.optimize_for_gaming();
    let args = build_args(&cfg, &DisplayMode::Dbus { gl: true }, Path::new("/vm/qmp"));
    assert!(args
        .iter()
        .any(|a| a.starts_with("virtio-vga-gl,") && a.contains("venus=on")));
    assert_eq!(
        (cfg.cpus, cfg.ram_mib, cfg.gpu_hostmem_mib),
        (4, 6144, 4096)
    );
}

#[test]
fn nvme_uses_the_same_pci_slot_without_adding_a_second_disk() {
    let cfg: DeviceConfig = serde_json::from_str(
        r#"{"name":"AluminiumOS","image":"/vm/super_disk.qcow2","boot":{"profile":"x86_64","cmdline":"console=ttyS0","nvme":true}}"#,
    ).unwrap();
    let args = build_args(
        &cfg,
        &DisplayMode::Dbus { gl: false },
        Path::new("/tmp/qmp"),
    );
    assert_eq!(args.iter().filter(|a| a.as_str() == "-drive").count(), 1);
    assert!(args
        .iter()
        .any(|a| a == "nvme,drive=super_drive,serial=wedroid0,addr=04.0"));
    assert!(!args.iter().any(|a| a.contains("virtio-blk")));
}

#[test]
fn a_saved_2d_profile_disables_gl_even_when_wayland_advertises_dmabuf() {
    let cfg: DeviceConfig = serde_json::from_str(
        r#"{"name":"AluminiumOS","image":"/vm/super_disk.qcow2","gpu":"software","boot":{"profile":"x86_64","cmdline":"console=ttyS0","nvme":true}}"#,
    ).unwrap();
    let args = build_args(&cfg, &DisplayMode::Dbus { gl: true }, Path::new("/tmp/qmp"));
    assert!(args.iter().any(|a| a.starts_with("dbus,gl=off,")));
    assert!(args.iter().any(|a| a == "virtio-vga"));
    assert!(!args.iter().any(|a| a == "virtio-vga-gl"));
    assert!(args.iter().any(|a| a.starts_with("nvme,drive=")));
    assert!(args.iter().any(|a| a == "-enable-kvm"));
}

#[test]
fn software_display_keeps_hardware_cpu_acceleration() {
    let mut cfg = DeviceConfig::new("PC", "/images/super_disk.qcow2");
    cfg.gpu = GpuProfile::Gaming;
    let args = build_args(
        &cfg,
        &DisplayMode::Dbus { gl: false },
        Path::new("/tmp/a,b/q.qmp"),
    );
    assert!(args
        .iter()
        .any(|arg| arg == "dbus,gl=off,addr=unix:path=/tmp/a%2Cb/q.bus"));
    assert!(args.iter().any(|arg| arg == "virtio-vga"));
    assert!(args.iter().any(|arg| arg == "-enable-kvm"));
    assert!(!args.iter().any(|arg| arg.contains("rutabaga")));
}

#[test]
fn x86_package_adds_direct_boot_to_q35() {
    let mut cfg = DeviceConfig::new("Native", "/images/super_disk.qcow2");
    cfg.boot = BootProfile::X86_64 {
        cmdline: "console=ttyS0".into(),
        nvme: false,
    };
    let args = build_args(&cfg, &DisplayMode::None, Path::new("/tmp/qmp")).join(" ");
    assert!(args.contains("-enable-kvm -cpu host -machine q35"));
    assert!(args.contains("-kernel /images/kernel -initrd /images/initrd"));
    assert!(!args.contains("-dtb"));
}

#[test]
fn missing_kernel_is_reported_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("super_disk.qcow2");
    std::fs::write(&image, []).unwrap();
    let mut cfg = DeviceConfig::new("AluminiumOS", image);
    cfg.boot = BootProfile::X86_64 {
        cmdline: "console=ttyS0".into(),
        nvme: false,
    };
    let err = wedroid_vm::VmHandle::spawn(&cfg, DisplayMode::None, dir.path())
        .err()
        .unwrap();
    assert!(err.to_string().contains("kernel"));
}
