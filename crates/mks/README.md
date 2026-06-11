# mks — bindings Rust do libmks (Fase 0, pendente)

Este diretório receberá os crates `mks-sys` (FFI gerado) e `mks` (wrapper
seguro) para o [libmks](https://gitlab.gnome.org/GNOME/libmks), que fornece o
widget GTK4 `MksDisplay` e a injeção de entrada (`MksKeyboard`, `MksMouse`,
`MksTouchable`) para QEMU iniciado com `-display dbus`.

## Estado

**Bloqueado neste host**: o libmks não está instalado (Fedora imutável /
rpm-ostree, sem `libmks-devel` em camada). O app usa, por enquanto,
`-display gtk` do próprio QEMU como fallback provisório
(`wedroid_vm::qemu::DisplayMode::Gtk`).

## Como gerar (quando o libmks estiver disponível)

1. Instalar libmks + arquivo GIR:
   `rpm-ostree install libmks-devel` (reboot) **ou** compilar do fonte
   (meson) num toolbox e apontar `PKG_CONFIG_PATH`/`GI_TYPELIB_PATH`.
2. Instalar a ferramenta gir: `cargo install gir` (projeto gtk-rs).
3. Gerar o `-sys`:
   ```
   gir -m sys -d /usr/share/gir-1.0 -o mks-sys  # consome Mks-1.gir
   ```
4. Gerar o wrapper seguro com um `Gir.toml` apontando para `Mks-1.gir`
   (modo `normal`), como fazem todos os crates gtk-rs.
5. Validar: exemplo mínimo embutindo `MksDisplay` numa janela GTK4 e
   sintetizando toques via `MksTouchable.send_event()`.

Plano B (documentado no plano §8): wrapper fino em C chamado por FFI manual.

Critério de aceite da Fase 0: boot do Bliss OS com `-display dbus,p2p=on`,
tela renderizada via `MksDisplay` com DMA-BUF (zero-copy) e um tap sintético
registrado no Android.
