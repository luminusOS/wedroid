# mks / mks-sys — Rust bindings for libmks

This directory contains the safe `mks` wrapper crate. The generated FFI crate
lives next to it in `../mks-sys`.

## Current State

`mks-sys` is generated from `Mks-1.gir` and validates against `libmks-1`
0.1.5 through `pkg-config` and ABI tests. The safe `mks` crate currently wraps
the first objects WeDroid needs:

- `Session` from a `gio::DBusConnection`;
- `Screen` lookup from a session;
- `Display` as a `gtk4::Widget` subclass;
- `Touchable::send_event()` for synthetic multitouch input.

The app creates an `MksSession` from QEMU's D-Bus display socket and attaches
the active screen to `MksDisplay` in the Relm4 game view.

## Regenerating `mks-sys`

The GIR files shipped by some distros can trip `gir` on transitive
dependencies such as `freetype2-2.0.gir`. Use the gtk-rs GIR set and copy the
host `Mks-1.gir` into it:

```sh
curl -L https://github.com/gtk-rs/gir-files/archive/refs/heads/master.tar.gz \
  -o /tmp/wedroid-gir-files.tar.gz
mkdir -p /tmp/wedroid-gir-files
tar -xf /tmp/wedroid-gir-files.tar.gz -C /tmp/wedroid-gir-files --strip-components=1
cp /usr/share/gir-1.0/Mks-1.gir /tmp/wedroid-gir-files/Mks-1.gir
cd crates/mks-sys
gir -c Gir.toml -d /tmp/wedroid-gir-files
```

After regenerating, keep `crates/mks-sys/Cargo.toml` on crates.io gtk-rs
dependencies rather than the `git` dependencies emitted by `gir`.
