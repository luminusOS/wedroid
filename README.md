# WeDroid

**A native Android emulator for GNOME, focused on games.**
GTK4 · Libadwaita · Relm4 · Rust · QEMU/KVM · libmks

WeDroid runs x86_64 Android images directly on QEMU/KVM with `-display dbus` and
libmks, then maps keyboard, mouse and gamepad input to synthetic multitouch
events. The app opens on a single image picker: download an image, select it and
play. Device configuration is created automatically and only kept in memory.

The full roadmap lives in
[`WeDroid-Development-Plan.md`](WeDroid-Development-Plan.md).

## Project Layout

| Crate | Role |
|---|---|
| `wedroid-app` | Relm4/Libadwaita UI: image picker, download progress, VM controls and game view |
| `wedroid-vm` | QEMU command line builder, process lifecycle, QMP, snapshots and device persistence |
| `wedroid-input` | Control-mapping engine: tap, turbo, stick, aim, swipe, pinch and macro bindings |
| `wedroid-adb` | Async ADB client: APK install, foreground package detection and shell commands |
| `wedroid-images` | WeDroid image catalog, split-part downloads, verified package extraction and checksums |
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

WeDroid looks for `qemu-system-x86_64` in this order:

1. `WEDROID_QEMU`, when set.
2. `$XDG_DATA_HOME/wedroid/runtime/bin/qemu-system-x86_64`.
3. `PATH`.

When `$XDG_DATA_HOME/wedroid/runtime/libexec/virgl_render_server` exists,
WeDroid sets `RENDER_SERVER_EXEC_PATH` to it for the VM process unless that
variable is already set. It always uses native QEMU on an x86_64 host with
`/dev/kvm`; Android Emulator virtual devices and ARM64 guests are not
supported.

On a multi-GPU host, QEMU and GTK can select different GPUs. If libmks reports
`Failed to import dmabuf into GL texture`, select the DRM render node for the
GPU driving the desktop. For example, if that node is `/dev/dri/renderD128`:

```sh
GSK_RENDERER=gl WEDROID_RENDER_NODE=/dev/dri/renderD128 cargo run -p wedroid-app
```

This option affects accelerated D-Bus displays only. Leave `WEDROID_RENDER_NODE`
empty to let QEMU select a GPU.

## Images

The built-in catalog lists WeDroid-ready x86_64 packages published by
`wedroid-images`. No manual device creation, folder import or persisted device
configuration is required.

Select an image and choose **Download & Play**. WeDroid downloads release parts
in order into `$XDG_DATA_HOME/wedroid/images`, verifies the size and SHA-256 of
the complete archive, extracts it to `$XDG_DATA_HOME/wedroid/images/<id>/`, and
checks the package's own `SHA256SUMS` before replacing an existing install. A
verified package contains:

```text
manifest.json
cmdline
kernel
initrd
super_disk.qcow2
SHA256SUMS
```

The package manifest selects the storage controller (`nvme` or `virtio`). The
app builds the direct-boot QEMU `q35` configuration automatically, using
`virtio-gpu-gl-pci` with VirGL and Venus for graphics when DMA-BUF is
available, and falling back to `virtio-vga` 2D graphics while keeping KVM
enabled. The first boot uses 4 virtual CPUs, 6 GiB of RAM, 1280 × 720, and a
4 GiB GPU host memory aperture.

Only one VM runs at a time. **Stop** shuts it down through QMP and kills it if
it does not exit within ten seconds. **Back** returns to the image picker while
keeping the VM running; select the running image and choose **Show Game** to
return to its display. WeDroid keeps the game view open if ADB cannot confirm
Android startup within two minutes.

The built-in catalog offers **Googlebook Android 17** (`googlebook-x86_64-q35`,
package build 17068098), published in the
[`wedroid-images` `x86_64-qcow2` release](https://github.com/luminusOS/wedroid-images/releases/tag/x86_64-qcow2).
It uses a compatibility vendor overlay with software KeyMint, nonsecure
Gatekeeper, Cuttlefish composer and VM boot-control service plus guest Mesa
VirGL/Venus drivers. The modified `vendor_a` is not dm-verity verified; the
other verified partitions keep Android Verified Boot enabled. The
[`wedroid-images`](https://github.com/luminusOS/wedroid-images) repository
contains the packaging recipes, release workflow and package format details.

### Use VirGL and Venus

Direct-boot packages use `virtio-gpu-gl-pci` at PCI `01.0` with `blob=on`,
`venus=on` and a host memory aperture. This requires a QEMU build with `blob`
and `venus` support, host Vulkan drivers, and guest drivers for VirGL and
Venus. Support for `venus=on` in QEMU's help output alone doesn't confirm that
the render server works. With GL unavailable, WeDroid uses the 2D adapter and
keeps KVM enabled.

## Current Status

- [x] Rust workspace with app, VM, input, ADB, image catalog and libmks crates
- [x] Complete control-mapping core with all 8 planned binding types
- [x] QEMU builder with GPU profiles, QMP and direct-boot `q35` packages
- [x] Relm4 image picker with split-part downloads, verified extraction and auto configuration
- [x] Generated `mks-sys` bindings plus a minimal safe `mks` wrapper
- [x] Embedded `MksDisplay` game view with QEMU D-Bus session hookup
- [x] WeDroid-ready Googlebook Android 17 image release from `wedroid-images`
- [ ] Visual mapping editor and Wayland pointer capture

Each VM runs a private D-Bus instance. QEMU owns `org.qemu` on that bus so
libmks can connect to the display and input devices. QMP uses a separate Unix
socket for process control.

## Image Licensing

WeDroid does not mirror Android artifacts in this repository. Redistribution
terms for a packaged image must be reviewed and confirmed before it is added to
the built-in catalog or published as a release. Stock recovery content that is
not permitted to be redistributed must not be published.
