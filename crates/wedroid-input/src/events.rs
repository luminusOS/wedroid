use serde::{Deserialize, Serialize};

/// Origem física de um vínculo: tecla, botão de mouse ou botão de gamepad.
///
/// Teclas usam nomes minúsculos estáveis ("w", "space", "shift_l");
/// botões de mouse usam "mouse1".."mouse5"; gamepad usa nomes do
/// SDL gamecontrollerdb ("south", "east", "leftshoulder", ...).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputSource {
    Key(String),
    MouseButton(String),
    PadButton(String),
}

/// Evento físico vindo dos controllers GTK / libmanette, já abstraído.
#[derive(Debug, Clone, PartialEq)]
pub enum PhysicalEvent {
    Press(InputSource),
    Release(InputSource),
    /// Deltas de movimento do mouse em pixels (relative-pointer).
    MouseMotion {
        dx: f64,
        dy: f64,
    },
    /// Rolagem vertical: positivo = afastar (zoom in).
    Scroll {
        dy: f64,
    },
    /// Eixo analógico de gamepad, valores em [-1, 1].
    PadAxis {
        axis: PadAxis,
        value: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

/// Fase de um evento de toque sintetizado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchKind {
    Down,
    Motion,
    Up,
}

/// Toque sintetizado em coordenadas normalizadas (0–1).
///
/// `slot` identifica o dedo virtual — compatível com os slots
/// multitoque do `MksTouchable`/virtio-multitouch (até 10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchEvent {
    pub slot: u32,
    pub kind: TouchKind,
    pub x: f64,
    pub y: f64,
}

impl TouchEvent {
    pub fn down(slot: u32, x: f64, y: f64) -> Self {
        Self {
            slot,
            kind: TouchKind::Down,
            x,
            y,
        }
    }
    pub fn motion(slot: u32, x: f64, y: f64) -> Self {
        Self {
            slot,
            kind: TouchKind::Motion,
            x,
            y,
        }
    }
    pub fn up(slot: u32, x: f64, y: f64) -> Self {
        Self {
            slot,
            kind: TouchKind::Up,
            x,
            y,
        }
    }
}
