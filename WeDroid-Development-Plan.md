# WeDroid Development Plan

**Native Android emulator for GNOME, focused on games**
GTK4 · Libadwaita · Relm4 · Rust · QEMU/KVM · libmks

---

## 1. Overview

WeDroid is an Android emulator for Linux desktops in the style of GameLoop or
BlueStacks, but built as a first-class GNOME application. The project rests on
four pillars:

1. **Accurate emulation** — Android images running directly on QEMU with KVM
   acceleration, not a compatibility layer.
2. **Gaming GPU path** — paravirtualized graphics (gfxstream/Venus/VirGL) with
   a zero-copy DMA-BUF display path from guest to compositor.
3. **Control mapping** — keyboard, mouse and gamepad input translated into
   Android multitouch events, with a visual per-game profile editor.
4. **Native GNOME UI** — GTK4 + Libadwaita, following the GNOME HIG, with a
   reactive Relm4 architecture.

---

## 2. Technical Stack

| Layer | Technology | Role |
|---|---|---|
| Language | Rust 2021+ | Application code |
| UI | gtk4-rs, libadwaita-rs, Relm4 | Reactive GNOME components |
| Display | libmks | `MksDisplay` widget for QEMU `-display dbus`, including DMA-BUF/GL |
| Hypervisor | QEMU 8.2+ + KVM | Android virtualization |
| Virtual GPU | virtio-gpu-rutabaga/gfxstream or virtio-vga-gl/Venus/VirGL | OpenGL ES and Vulkan acceleration |
| Guest OS | WeDroid QEMU x86_64 image | Android userspace packaged for the QEMU device model |
| Android bridge | ADB subprocess | APK install, foreground package detection, shell commands |
| Gamepad | libmanette or gilrs | Controller discovery and normalized events |
| Audio | QEMU `-audiodev pipewire` | Low-latency audio |
| Image storage | WeDroid-ready qcow2 or emulator-style image bundle | Immutable system artifacts, mutable per-device state |
| Packaging | Flatpak | Flathub distribution with bundled QEMU/libmks where needed |

### libmks

libmks talks to QEMU started with `-display dbus` over a peer-to-peer D-Bus
connection and exposes:

- `MksSession` / `MksScreen` for the guest session and screen;
- `MksDisplay`, a GTK4 widget that renders the guest display and imports
  DMA-BUF scanouts as `GdkDmabufTexture`;
- `MksKeyboard`, `MksMouse` and `MksTouchable` for input injection.

The repository now contains generated `mks-sys` FFI bindings and a small safe
`mks` wrapper. The primary runtime is direct QEMU with `-display dbus`; libmks
is not optional for the final display/input path.

---

## 3. Architecture

```mermaid
flowchart TB
    subgraph app["wedroid-app (Relm4)"]
        shell["AppShell<br/>AdwApplicationWindow"]
        library["LibraryPage<br/>game library"]
        devices["DevicesPage<br/>virtual devices"]
        game["GameView<br/>embeds MksDisplay"]
        editor["MappingEditor<br/>drag-and-drop overlay"]
        dialog["NewDeviceDialog<br/>PreferencesDialog"]
        workers["Async workers<br/>Relm4 Worker / AsyncComponent"]

        shell --> library
        shell --> devices
        shell --> game
        shell --> editor
        shell --> dialog
        shell --> workers
    end

    subgraph crates["Core crates"]
        vm["wedroid-vm<br/>QEMU lifecycle, QMP, snapshots"]
        input["wedroid-input<br/>keyboard/mouse/gamepad to touch events"]
        adb["wedroid-adb<br/>APK install, foreground package, shell"]
        images["wedroid-images<br/>QEMU image builds, conversion, sha256"]
        mks["mks / mks-sys<br/>MksDisplay and MksTouchable wrappers"]
    end

    subgraph sources["Image sources"]
        cuttlefish["AOSP Cuttlefish artifacts<br/>optional conversion source"]
        lineage["LineageOS/AOSP source builds"]
    end

    subgraph qemu["QEMU + KVM (-display dbus)"]
        gpu["virtio-gpu<br/>gfxstream / Venus / VirGL"]
        touch["virtio-multitouch"]
        audio["virtio-snd to PipeWire"]
        net["virtio-net<br/>slirp + tcp:5555 hostfwd"]
        android["WeDroid QEMU image<br/>qcow2 or kernel/system/vendor/userdata bundle"]
    end

    devices --> vm
    dialog --> vm
    dialog --> images
    game --> mks
    game --> input
    game --> adb

    cuttlefish --> images
    lineage --> images
    images --> android
    vm --> qemu
    mks -->|"D-Bus display + input"| qemu
    input -->|"MksTouchable events"| mks
    adb -->|"tcp:5555 hostfwd"| net

    gpu --> android
    touch --> android
    audio --> android
    net --> android
```

### Input Flow

1. GTK key, pointer and gesture controllers capture physical events before they
   reach the display widget.
2. `InputMapper` checks the active game profile, chosen through ADB foreground
   package detection.
3. Events are translated into `Down`, `Motion` and `Up` touch events with
   independent multitouch slots.
4. The app sends those events through `MksTouchable`.
5. Unmapped events can pass through normally or be consumed by game mode.

Target mapper latency: under 10 ms from physical input to injected touch.

### Reference QEMU Command

```sh
qemu-system-x86_64 \
  -enable-kvm -cpu host -smp 6 -m 8G \
  -display dbus,gl=on,p2p=on,addr=unix:path=/run/user/1000/wedroid/display.sock \
  -device virtio-gpu-rutabaga,gfxstream-vulkan=on,hostmem=4G,cross-domain=on \
  -device virtio-multitouch-pci -device virtio-keyboard-pci -device virtio-tablet-pci \
  -audiodev pipewire,id=snd0 -device virtio-sound-pci,audiodev=snd0 \
  -netdev user,id=n0,hostfwd=tcp:127.0.0.1:5555-:5555 -device virtio-net-pci,netdev=n0 \
  -drive file=wedroid-system.qcow2,if=virtio,format=qcow2
```

Cuttlefish artifacts can be used only as an input to `wedroid-images` if they
can be converted into this QEMU/libmks runtime shape. The app should not call
`launch_cvd` or depend on Cuttlefish WebRTC.

---

## 4. Control Mapping

| Binding | Physical Input | Android Output |
|---|---|---|
| Tap | key / gamepad button | held tap at `(x, y)` |
| Turbo tap | held key | repeated taps at a configured rate |
| Virtual stick | WASD / left analog stick | dragged finger inside a radius |
| Free aim | mouse motion / right analog stick | relative drags with automatic recentering |
| Fire | mouse button / trigger | held touch on the fire button position |
| Swipe | key | predefined directional swipe |
| Zoom | mouse wheel | two-slot pinch gesture |
| Macro | key | timed touch sequence |

Profiles are stored as JSON under `~/.local/share/wedroid/profiles/` and use
normalized coordinates from 0 to 1 so they are resolution independent.

Example:

```json
{
  "package": "com.example.arenanova",
  "name": "Default FPS",
  "bindings": [
    { "type": "stick", "keys": ["w", "a", "s", "d"], "center": [0.18, 0.74], "radius": 0.16 },
    { "type": "aim", "device": "mouse", "sensitivity": 1.4, "mode": "hold" },
    { "type": "tap", "key": "space", "pos": [0.86, 0.80], "label": "Jump" },
    { "type": "tap", "button": "mouse1", "pos": [0.91, 0.55], "label": "Fire" }
  ]
}
```

### Wayland Pointer Capture

The target environment is Wayland only. Free aim requires pointer locking and
relative pointer events:

- `pointer-constraints-unstable-v1` locks the cursor during game mode;
- `relative-pointer-unstable-v1` provides raw deltas;
- `keyboard-shortcuts-inhibit` keeps mapped keys available to the game.

F8 toggles between captured mouse and free cursor. Capture is released on focus
loss or when leaving fullscreen.

---

## 5. UI

The current SVG mockups are:

1. `01-main-window.svg` — main library window with view switcher and KVM status.
2. `02-new-device.svg` — device creation dialog with hardware and image options.
3. `03-game-running.svg` — immersive game view with OSD and mapping overlay.
4. `04-mapping-editor.svg` — live-screen mapping editor with draggable badges.

The implemented app currently has the Library and Devices pages plus the new
device dialog. The game view and editor are planned follow-up work.

---

## 6. Repository Layout

```text
wedroid/
  Cargo.toml
  crates/
    wedroid-app/
    wedroid-vm/
    wedroid-input/
    wedroid-adb/
    wedroid-images/
    mks-sys/
    mks/
  data/
  build-aux/
```

---

## 7. Roadmap

| Phase | Deliverables | Estimate |
|---|---|---|
| 0 — Technical spike | QEMU/KVM boot with `-display dbus`, libmks bindings, `MksDisplay`, touch injection smoke test | 2-3 weeks |
| 1 — MVP | Relm4 shell, create/start/stop devices, embedded display, ADB, drag-and-drop APK install | 4-6 weeks |
| 2 — Games | GPU profiles, fullscreen, FPS overlay, PipeWire audio, snapshots, per-game resolution/DPI | 4 weeks |
| 3 — Mapping | Full binding editor, per-package profile switching, gamepad support | 6 weeks |
| 4 — Polish | HIG review, i18n, Flatpak packaging, screenshots/video, onboarding | 3-4 weeks |
| 5 — Extras | Multi-instance, community profile repository, advanced macros, native gamepad mode | Ongoing |

---

## 8. Risks

- **Image bring-up** — converting Cuttlefish artifacts may produce partition
  images, but a bootable QEMU image still needs a matching kernel, ramdisk,
  device tree/boot configuration and fstab.
- **libmks runtime validation** — bindings and the app-side D-Bus display
  wiring compile, but the path still needs a live QEMU/libmks smoke test with a
  bootable WeDroid qcow2.
- **Wayland pointer lock** — GTK does not expose all pointer-lock details
  directly; the app will use Wayland protocols through `wayland-client` and
  `gdk4-wayland`.
- **Anti-cheat / Play Integrity** — competitive games may block emulators; the
  project should avoid promising universal compatibility.
- **ARM translation cost** — libndk/libhoudini can be slow; expose the choice
  per device and prefer native guest architecture when possible.

---

## 9. System Requirements

CPU virtualization with accessible KVM, Wayland with pointer constraints and
relative pointer support, a recent Mesa stack, 8 GiB RAM minimum (16 GiB
recommended for games), GTK 4.14+, libadwaita 1.5+, QEMU 8.2+ or bundled QEMU,
PipeWire, ADB, and libmks 0.1.5.

There is no X11 support target.
