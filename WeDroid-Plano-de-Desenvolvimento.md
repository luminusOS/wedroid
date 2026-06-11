# WeDroid — Plano de Desenvolvimento

**Emulador Android nativo para GNOME, focado em jogos**
GTK4 · Libadwaita · Relm4 · Rust · QEMU/KVM · libmks

---

## 1. Visão geral

O WeDroid é um emulador de Android para desktop Linux no estilo do GameLoop/BlueStacks, porém construído como um cidadão de primeira classe do ecossistema GNOME. Os pilares do projeto:

1. **Emulação precisa** — Android real (imagens x86_64/ARM64) rodando sobre QEMU com aceleração de hardware via KVM, em vez de "camadas de compatibilidade".
2. **GPU para jogos** — gráficos paravirtualizados (gfxstream/Venus/VirGL) com caminho de exibição *zero-copy* (DMA-BUF) do convidado até o compositor.
3. **Mapeamento de controles** — teclado, mouse e joystick traduzidos em toques multitoque dentro do Android, com editor visual de perfis por jogo (o diferencial do GameLoop).
4. **UI nativa GNOME** — GTK4 + Libadwaita seguindo o [GNOME HIG](https://developer.gnome.org/hig/), com arquitetura reativa em Relm4.

---

## 2. Stack tecnológica

| Camada | Tecnologia | Papel |
|---|---|---|
| Linguagem | Rust (edition 2021+) | Todo o código do app |
| UI | gtk4-rs, libadwaita-rs, **Relm4** | Componentes reativos, widgets Adwaita |
| Exibição | **libmks** (GNOME) | Widget `MksDisplay` que renderiza a tela do QEMU via D-Bus, com suporte a DMA-BUF/GL |
| Hipervisor | **QEMU ≥ 8.2 + KVM** | Virtualização do Android com `-display dbus` |
| GPU virtual | virtio-gpu (Venus/VirGL) ou virtio-gpu-rutabaga (**gfxstream**) | OpenGL ES + Vulkan acelerados no convidado |
| Sistema convidado | Bliss OS / Android-x86 / Android Generic Project | Imagens Android 12–14 com libndk/libhoudini (tradução ARM→x86) |
| Ponte Android | **ADB** (subprocesso ou crate `adb_client`) | Instalar APKs, detectar pacote em foco, shell |
| Gamepad | **libmanette** (ou `gilrs`) | Detecção e eventos de joystick |
| Áudio | QEMU `-audiodev pipewire` | Áudio de baixa latência |
| Disco | qcow2 + snapshots | Estados salvos por dispositivo |
| Empacotamento | Flatpak (QEMU embutido, como o GNOME Boxes) | Distribuição no Flathub |

### Sobre o libmks

O libmks conversa com o QEMU iniciado com `-display dbus` por uma conexão D-Bus ponto-a-ponto e expõe:

- `MksSession` / `MksScreen` — sessão e tela do convidado;
- `MksDisplay` — **widget GTK4** pronto para embutir na janela, com importação de *scanouts* DMA-BUF como `GdkDmabufTexture` (zero-copy, essencial para jogos);
- `MksKeyboard`, `MksMouse`, `MksTouchable` — injeção de teclado, mouse e **multitoque** no convidado. O `MksTouchable` é a peça-chave do mapeador de controles: é por ele que sintetizamos toques na tela do Android.

Não existem bindings Rust oficiais; o plano é gerar o crate `mks-rs`/`mks-sys` a partir do arquivo GIR (`Mks-1.gir`) com a ferramenta [gir](https://github.com/gtk-rs/gir), o mesmo fluxo usado por todo o gtk-rs. *(Validar na Fase 0.)*

---

## 3. Arquitetura

```
┌────────────────────────────── wedroid-app (Relm4) ──────────────────────────────┐
│  AppShell (AdwApplicationWindow)                                                │
│  ├── LibraryPage (grade de jogos)      ├── DevicesPage (dispositivos virtuais)  │
│  ├── GameView ──── embute MksDisplay   ├── MappingEditor (overlay drag-n-drop)  │
│  ├── NewDeviceDialog / PreferencesDialog                                        │
│  └── Workers assíncronos (Relm4 Worker/AsyncComponent)                          │
└───────┬───────────────────┬───────────────────┬─────────────────────────────────┘
        │                   │                   │
┌───────▼───────┐   ┌───────▼────────┐   ┌──────▼─────────┐
│  wedroid-vm   │   │ wedroid-input  │   │  wedroid-adb   │
│ ciclo de vida │   │ InputMapper:   │   │ instala APK,   │
│ do QEMU, QMP, │   │ tecla/mouse/   │   │ pacote em foco,│
│ snapshots     │   │ gamepad→toques │   │ logcat, shell  │
└───────┬───────┘   └───────┬────────┘   └──────┬─────────┘
        │                   │ MksTouchable      │ tcp:5555 (hostfwd)
┌───────▼───────────────────▼───────────────────▼─────────┐
│            QEMU + KVM  (-display dbus)                   │
│  virtio-gpu (gfxstream/Venus) · virtio-multitouch ·      │
│  virtio-snd → PipeWire · virtio-net (slirp)              │
│                 Imagem Android (qcow2)                   │
└──────────────────────────────────────────────────────────┘
```

### Fluxo de eventos de entrada (modo jogo)

1. `EventControllerKey`/`EventControllerMotion`/`GestureClick` capturam eventos **antes** do `MksDisplay` (fase de captura).
2. O `InputMapper` consulta o perfil do jogo ativo (detectado pelo ADB via pacote em primeiro plano).
3. Eventos são traduzidos em sequências de toque (`touch_down`, `touch_motion`, `touch_up`) com *slots* multitoque independentes e enviados pelo `MksTouchable`.
4. Eventos sem mapeamento podem ser repassados ao display normalmente (modo híbrido) ou descartados (modo jogo puro).

Meta de latência do mapeador: **< 10 ms** entre evento físico e toque injetado.

### Linha de comando QEMU de referência

```
qemu-system-x86_64 \
  -enable-kvm -cpu host -smp 6 -m 8G \
  -display dbus,gl=on \
  -device virtio-gpu-rutabaga,gfxstream-vulkan=on,hostmem=4G \   # perfil "Jogos"
  # alternativa ampla:  -device virtio-vga-gl                     # Venus/VirGL
  -device virtio-multitouch-pci -device virtio-keyboard-pci \
  -audiodev pipewire,id=snd0 -device virtio-sound-pci,audiodev=snd0 \
  -netdev user,id=n0,hostfwd=tcp::5555-:5555 -device virtio-net-pci,netdev=n0 \
  -drive file=device.qcow2,if=virtio,format=qcow2
```

O backend gráfico é escolhido por **perfil de desempenho**: *Jogos* (gfxstream — mesma pilha do Android Emulator oficial, melhor compatibilidade com ANGLE/Vulkan) e *Compatibilidade* (VirGL/Venus — disponível em qualquer QEMU de distro).

---

## 4. Sistema de mapeamento de controles (estilo GameLoop)

### Tipos de vínculo (bindings)

| Tipo | Entrada física | Saída no Android |
|---|---|---|
| **Toque** | tecla / botão de gamepad | tap em (x, y) |
| **Toque turbo** | tecla segurada | taps repetidos (taxa configurável) |
| **Joystick virtual** | WASD / analógico esquerdo | dedo "arrastado" dentro de um raio a partir do centro |
| **Mira livre** | movimento do mouse / analógico direito | arrastes relativos com recentragem automática (estilo FPS) |
| **Tiro** | botão esquerdo do mouse / gatilho | toque mantido na posição do botão de disparo |
| **Deslizar** | tecla | swipe direcional pré-definido |
| **Zoom** | roda do mouse | gesto de pinça com dois slots de toque |
| **Macro** | tecla | sequência de toques com tempos |

### Captura de mouse (Wayland-only)

O WeDroid tem como alvo **exclusivamente sessões Wayland** — não há fallback X11. A mira livre exige travar o ponteiro na janela, o que será implementado direto nos protocolos Wayland (via `wayland-client`/`gdk4-wayland`, obtendo o `wl_surface` da janela GTK):

- **`pointer-constraints-unstable-v1`** (`zwp_locked_pointer_v1`) — trava o cursor enquanto o modo jogo está ativo;
- **`relative-pointer-unstable-v1`** — entrega deltas brutos do mouse para a mira (sem aceleração do compositor);
- **`keyboard-shortcuts-inhibit`** (via `GdkToplevel::inhibit_system_shortcuts`) — garante que teclas como `Super` e `Alt+Tab` mapeadas cheguem ao jogo.

**Tecla de destravar (estilo virt-viewer/Boxes):** em tela cheia, a tecla de atalho **F8** (padrão, configurável; alternativa `Ctrl+Alt`) alterna entre *mouse capturado* (mira livre em FPS) e *mouse livre* (cursor visível para usar a barra OSD, menus do jogo ou sair). Um aviso OSD discreto indica o estado atual ("Mouse capturado — F8 para liberar"). A captura também é liberada automaticamente ao perder o foco da janela ou sair da tela cheia, e re-capturada com um clique sobre o display.

### Perfis

- Armazenados em JSON (`~/.local/share/wedroid/profiles/`), com coordenadas **normalizadas** (0–1) para independer da resolução:

```json
{
  "package": "com.example.arenanova",
  "name": "FPS padrão",
  "bindings": [
    { "type": "stick",  "keys": ["w","a","s","d"], "center": [0.18, 0.74], "radius": 0.16 },
    { "type": "aim",    "device": "mouse", "sensitivity": 1.4, "mode": "hold" },
    { "type": "tap",    "key": "space", "pos": [0.86, 0.80], "label": "Pular" },
    { "type": "tap",    "button": "mouse1", "pos": [0.91, 0.55], "label": "Atirar" }
  ]
}
```

- **Detecção automática**: o `AdbWorker` monitora o pacote em primeiro plano e troca o perfil ativo sem intervenção.
- **Editor visual**: arrastar e soltar emblemas sobre uma captura ao vivo da tela, com captura de tecla inline ("Pressione uma tecla…").
- Importação/exportação de perfis; futuramente, um repositório comunitário.

### Gamepads

libmanette fornece eventos já normalizados de qualquer controle reconhecido pela SDL gamecontrollerdb. Dois modos: **mapeado** (analógicos → joystick virtual/mira) e **nativo** (repasse como gamepad USB virtual ao convidado via `usb-host`/uinput, para jogos com suporte real a controle).

---

## 5. Interface (GNOME HIG)

Quatro telas principais — protótipos em SVG acompanham este plano:

1. **Janela principal** (`01-janela-principal.svg`) — `AdwApplicationWindow` com `AdwViewSwitcher` (Biblioteca | Dispositivos). Biblioteca em grade de capas com botão de jogar; chip de status do KVM. Arrastar um APK para a janela instala no dispositivo padrão.
2. **Novo dispositivo** (`02-novo-dispositivo.svg`) — `AdwDialog` com `AdwPreferencesGroup`/`AdwActionRow`: nome, imagem do sistema (catálogo com download verificado), tradução ARM, CPU/RAM/GPU/resolução e o atalho "Otimizar para jogos".
3. **Jogo em execução** (`03-jogo-em-execucao.svg`) — modo imersivo sem headerbar; barra flutuante (estilo `OSD`) com FPS, alternância do mapeamento e tela cheia; sobreposição opcional mostrando os vínculos ativos.
4. **Editor de mapeamento** (`04-editor-de-mapeamento.svg`) — tela do jogo escurecida com grade de alinhamento, emblemas arrastáveis, popover de captura de tecla e barra lateral com a paleta de controles e ajustes do perfil.

Diretrizes aplicadas: navegação plana com diálogos para tarefas pontuais, botão de ação sugerida em azul, *view switcher* na headerbar, modo escuro automático, estados vazios com `AdwStatusPage`, atalhos de teclado documentados (`Ctrl+?`).

---

## 6. Estrutura do projeto

```
wedroid/
├── Cargo.toml                  # workspace
├── crates/
│   ├── wedroid-app/            # binário: UI Relm4, componentes, fábricas
│   ├── wedroid-vm/             # config + spawn do QEMU, QMP, snapshots, perfis de GPU
│   ├── wedroid-input/          # InputMapper, esquema de perfis, gravação de macros
│   ├── wedroid-adb/            # cliente ADB assíncrono (instalação, foco, logcat)
│   ├── wedroid-images/         # catálogo de imagens, download + verificação sha256
│   └── mks/                    # bindings gerados (mks-sys + wrapper seguro)
├── data/                       # .desktop, ícones, metainfo, gschema, UI extra
├── build-aux/                  # manifesto Flatpak (org.gnome.WeDroid.json)
└── po/                         # traduções (gettext)
```

---

## 7. Roadmap

| Fase | Entregas | Estimativa |
|---|---|---|
| **0 — Spike técnico** | Boot do Bliss OS no QEMU/KVM com `-display dbus`; demo C do libmks funcionando; geração e validação dos bindings `mks-rs` (incl. `MksTouchable`); teste do gfxstream vs. Venus | 2–3 semanas |
| **1 — MVP** | Shell Relm4; criar/iniciar/parar dispositivos; tela embutida com teclado/mouse diretos; ADB automático; instalar APK por arrastar-e-soltar | 4–6 semanas |
| **2 — Jogos** | Perfis de GPU, tela cheia imersiva, overlay de FPS, áudio PipeWire, snapshots, ajuste de DPI/resolução por jogo | 4 semanas |
| **3 — Mapeamento** | Engine de bindings completa, editor visual, perfis por pacote com troca automática, suporte a gamepad (libmanette) | 6 semanas |
| **4 — Polimento** | Revisão HIG, i18n, empacotamento Flatpak com QEMU embutido, captura de tela/vídeo, onboarding | 3–4 semanas |
| **5 — Extras** | Multi-instância, repositório de perfis da comunidade, macros avançadas, modo gamepad nativo | contínuo |

---

## 8. Riscos e mitigação

- **Bindings do libmks** — não existem em Rust; mitigar gerando via `gir` na Fase 0 antes de qualquer compromisso de UI. Plano B: wrapper fino em C chamado por FFI manual.
- **gfxstream nas distros** — `virtio-gpu-rutabaga` ainda é opcional na compilação do QEMU; mitigar embutindo um QEMU próprio no Flatpak (estratégia do GNOME Boxes) e mantendo Venus/VirGL como fallback.
- **Mira com mouse no Wayland** — GTK4 não expõe *pointer lock* diretamente; o app é **Wayland-only** e usará `pointer-constraints` + `relative-pointer` via `wayland-client`, com `keyboard-shortcuts-inhibit` para os atalhos do sistema. A tecla F8 garante que o usuário nunca fique "preso" dentro do jogo. Risco residual: compositores sem esses protocolos (raros — GNOME, KDE, wlroots todos suportam).
- **Anti-cheat / Play Integrity** — jogos competitivos podem bloquear emuladores; documentar claramente e não prometer compatibilidade universal. Distribuir apps via Aurora Store/F-Droid; GApps fica a cargo do usuário.
- **Desempenho ARM→x86** — libndk/libhoudini têm custo; expor a escolha da camada de tradução por dispositivo e recomendar imagens ARM64 em hosts ARM.

## 9. Requisitos de sistema

CPU com virtualização (KVM acessível), **sessão Wayland** com os protocolos `pointer-constraints` e `relative-pointer` (GNOME, KDE, wlroots), GPU com Mesa recente (Venus/VirGL) ou driver compatível com gfxstream, 8 GiB de RAM (16 recomendado para jogos), GTK 4.14+, libadwaita 1.5+, QEMU 8.2+ (ou o embutido no Flatpak), PipeWire. Não há suporte a X11.
