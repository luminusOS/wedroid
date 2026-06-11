# WeDroid

**Emulador Android nativo para GNOME, focado em jogos.**
GTK4 · Libadwaita · Relm4 · Rust · QEMU/KVM · libmks

Android real (Bliss OS / Android-x86) sobre QEMU com aceleração KVM, GPU
paravirtualizada (gfxstream/VirGL) e mapeamento de teclado/mouse/gamepad em
toques multitoque — no estilo GameLoop, mas cidadão de primeira classe do
GNOME. Plano completo em [`WeDroid-Plano-de-Desenvolvimento.md`](WeDroid-Plano-de-Desenvolvimento.md).

## Estrutura

| Crate | Papel |
|---|---|
| `wedroid-app` | UI Relm4/Libadwaita (Biblioteca, Dispositivos, diálogos) |
| `wedroid-vm` | Linha de comando QEMU, spawn, QMP, snapshots, persistência |
| `wedroid-input` | Engine de mapeamento: tap, turbo, stick, mira, swipe, pinça, macro |
| `wedroid-adb` | Cliente ADB: instalar APK, pacote em foco, shell |
| `wedroid-images` | Catálogo de imagens Android, download com sha256 |
| `crates/mks` | (pendente, Fase 0) bindings do libmks via gir |

## Compilar e rodar

```sh
cargo test            # engine + vm + adb + imagens
cargo run -p wedroid-app
```

Requisitos: Rust ≥ 1.92, GTK 4.14+, libadwaita 1.5+, QEMU 8.2+, /dev/kvm
acessível, sessão Wayland. `adb` (android-tools) para a ponte com o convidado.

## Estado atual (Fase 0/1 — fundação)

- [x] Workspace + 5 crates, 27 testes
- [x] Engine de mapeamento completa (todos os 8 tipos de vínculo do plano)
- [x] Builder QEMU com perfis de GPU (gfxstream/Venus) + QMP + store
- [x] Shell do app: Biblioteca/Dispositivos, novo dispositivo, start/stop de VM
- [ ] Bindings libmks (`MksDisplay` embutido) — bloqueado: libmks ausente no host;
      fallback provisório usa `-display gtk` do QEMU (ver `crates/mks/README.md`)
- [ ] Download real de imagens (catálogo tem placeholders)
- [ ] Editor visual de mapeamento, captura de mouse Wayland (Fases 2–3)
