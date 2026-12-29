# WeDroid

**A native Android emulator for GNOME, focused on games.**
GTK4 · Libadwaita · Relm4 · Rust · QEMU/KVM · libmks

WeDroid runs x86_64 Android images directly on QEMU/KVM with `-display dbus` and
libmks, then maps keyboard, mouse and gamepad input to synthetic multitouch
events. The goal is a GameLoop-style gaming emulator that feels native to GNOME.

The full roadmap lives in
[`WeDroid-Development-Plan.md`](WeDroid-Development-Plan.md).

## Project Layout

| Crate | Role |
|---|---|
| `wedroid-app` | Relm4/Libadwaita UI: library, devices, dialogs and VM controls |
| `wedroid-vm` | QEMU command line builder, process lifecycle, QMP, snapshots and device persistence |
| `wedroid-input` | Control-mapping engine: tap, turbo, stick, aim, swipe, pinch and macro bindings |
| `wedroid-adb` | Async ADB client: APK install, foreground package detection and shell commands |
| `wedroid-images` | WeDroid-ready QEMU image catalog, downloads and checksum helpers |
| `mks-sys` | Generated FFI bindings for libmks 0.1.5 |
| `mks` | Minimal safe Rust wrappers for `MksSession`, `MksDisplay`, `MksScreen` and `MksTouchable` |

## Build And Run

```sh
cargo test --workspace
cargo run -p wedroid-app
```

System requirements: Rust 1.92 or newer, GTK 4.14 or newer, libadwaita 1.5 or
newer, QEMU 8.2 or newer with D-Bus display support, `dbus-daemon`, a
Wayland session, PipeWire, and `adb` from Android platform tools. libmks 0.1.5
is required for the `mks` and `mks-sys` crates.

## Import a QEMU package

1. Extract a trusted [AluminiumOS x86_64 package](https://github.com/DangerousAndroid/AluminiumOS/pull/12) for QEMU `q35`. The disk-only export lacks the files needed for direct boot.
2. Open **Devices → New Device → Choose Folder** and select the directory containing `manifest.json` and `SHA256SUMS`. WeDroid checks the target architecture and machine before copying.
3. Choose **Create**. WeDroid verifies the files while copying them into a private directory under `$XDG_DATA_HOME/wedroid/disks`. Allow space for a full copy per device. Removing a device preserves its files.

Version 1 packages contain `super_disk.qcow2`, `kernel`, `initrd` and `cmdline`. Checksums detect corruption; obtain packages from a trusted publisher. The direct boot profile uses the controller specified by `storage` in the manifest at PCI slot `04.0`. Packages without that field default to VirtIO.

WeDroid requires `qemu-system-x86_64` and access to `/dev/kvm` on an x86_64 host. It falls back to 2D graphics outside Wayland or when GTK reports no DMA-BUF formats. If the display stays blank despite reported DMA-BUF support, choose **GPU Profile → 2D (Software)** when creating the device. The CPU still uses KVM. Existing x86_64 disk-only devices retain their original boot path.

On a multi-GPU host, QEMU and GTK can select different GPUs. If libmks reports
`Failed to import dmabuf into GL texture`, select the DRM render node for the
GPU driving the desktop. For example, if that node is `/dev/dri/renderD128`:

```sh
GSK_RENDERER=gl WEDROID_RENDER_NODE=/dev/dri/renderD128 cargo run -p wedroid-app
```

This option affects accelerated D-Bus displays only. Leave `WEDROID_RENDER_NODE`
empty to let QEMU select a GPU.

### Use VirGL and Venus

In **Devices → New Device**, select **VirGL + Venus (Vulkan)**. The
**Optimize for Gaming** preset uses this profile and sets a minimum of four
virtual CPUs and 6 GiB of RAM. The 4 GiB `hostmem` setting is the GPU memory
aperture. When you select the GPU manually, you can keep lower CPU and memory
settings. Existing devices saved as `gaming` still use gfxstream.

This profile requires a QEMU build with `blob` and `venus` support, host
Vulkan drivers, and guest drivers for VirGL and Venus. If your virglrenderer
build uses an external render server, install the matching `virgl_render_server`
or set `RENDER_SERVER_EXEC_PATH` to its absolute path. Support for `venus=on`
in QEMU's help output alone doesn't confirm that the server works.

Direct-boot devices use `virtio-gpu-gl-pci` at PCI `01.0`. Disk-only devices
retain VGA support for firmware output. With GL unavailable, WeDroid uses the
2D adapter and keeps KVM enabled. Linux guest tests verified OpenGL ES and
Vulkan on this path. The Android 17 Googlebook recovery still fails verified boot.

### Local export before the upstream merge

From the `wedroid-images` repository, run the [pinned exporter](https://github.com/leandromqrs/AluminiumOS/blob/2342a8c320fefaa6cff8b5bf2db359b6dc0121eb/.github/scripts/export_qcow2.py) with Python 3.11+, `sfdisk`, and `qemu-img`. Supply a VM-compatible Android disk and a ZIP containing `kernel`, `initrd`, and `cmdline` from the same build:

```sh
python3 scripts/build_aluminium_qcow.py --disk super_disk.img \
  --boot x86_64-boot.zip --storage nvme --out aluminiumos-x86_64
```

For kernels expecting VirtIO, use `--storage virtio`. Import the resulting `aluminiumos-x86_64` directory. An unmodified Googlebook recovery disk is device-specific. Converting it to QCOW2 does not supply a VM boot environment.

On the ASUS Googlebook 14 recovery build `17068098`, Android detected the NVMe disk and mounted `/metadata`, then stopped at Android Verified Boot before mounting `/system`. This build is unsuitable for the built-in catalog. See [AluminiumOS issue #9](https://github.com/DangerousAndroid/AluminiumOS/issues/9).

## Current Status

- [x] Rust workspace with app, VM, input, ADB, image catalog and libmks crates
- [x] Complete control-mapping core with all 8 planned binding types
- [x] QEMU builder with gfxstream/Venus GPU profiles, QMP and `DeviceStore`
- [x] Relm4 shell with Library and Devices pages, new-device dialog and VM start/stop flow
- [x] Generated `mks-sys` bindings plus a minimal safe `mks` wrapper
- [x] QEMU D-Bus display path selected for new device launches
- [x] Embedded `MksDisplay` game view with QEMU D-Bus session hookup
- [ ] WeDroid-ready image release from `wedroid-images`
- [ ] Visual mapping editor and Wayland pointer capture

Each VM runs a private D-Bus instance. QEMU owns `org.qemu` on that bus so
libmks can connect to the display and input devices. QMP uses a separate
Unix socket for process control. WeDroid confirms Android startup only after
`getprop sys.boot_completed` returns `1` on that device. If ADB cannot confirm
startup within two minutes, the VM stays open for inspection.

WeDroid always launches `qemu-system-x86_64`. Android Emulator virtual devices
and their QCOW2 userdata files lack the system disk and boot configuration
required by the native QEMU backend.

The AOSP `aosp_cf_x86_64_desktop` target uses QEMU's `pc` machine,
firmware, and multiple disks. Its artifacts need a distinct boot profile.
The `q35` importer doesn't accept raw Cuttlefish outputs.

## Image Licensing

WeDroid does not mirror Android CI artifacts in this repository. If
`wedroid-images` derives a QEMU image from Cuttlefish artifacts, redistribution
terms must be reviewed before publishing a bundled release.
