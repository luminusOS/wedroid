use serde::{Deserialize, Serialize};

/// Physical source of a binding: key, mouse button or gamepad button.
///
/// Keys use stable lowercase names ("w", "space", "shift_l");
/// mouse buttons use "mouse1".."mouse5"; gamepads use SDL
/// gamecontrollerdb names ("south", "east", "leftshoulder", ...).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputSource {
    Key(String),
    MouseButton(String),
    PadButton(String),
}

/// Physical event coming from GTK controllers / libmanette, already abstracted.
#[derive(Debug, Clone, PartialEq)]
pub enum PhysicalEvent {
    Press(InputSource),
    Release(InputSource),
    /// Mouse motion deltas in pixels (relative-pointer).
    MouseMotion {
        dx: f64,
        dy: f64,
    },
    /// Vertical scroll: positive = spread fingers (zoom in).
    Scroll {
        dy: f64,
    },
    /// Gamepad analog axis, values in [-1, 1].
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

/// Phase of a synthesized touch event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchKind {
    Down,
    Motion,
    Up,
}

/// Synthesized touch in normalized (0–1) coordinates.
///
/// `slot` identifies the virtual finger — matches the multitouch
/// slots of `MksTouchable`/virtio-multitouch (up to 10).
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
