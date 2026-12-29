//! WeDroid control-mapping engine.
//!
//! Translates physical events (keyboard, mouse, gamepad) into normalized
//! (0–1) multitouch sequences ready to be injected through `MksTouchable`.
//! No GTK dependency: the whole core is testable in isolation.

pub mod events;
pub mod mapper;
pub mod profile;

pub use events::{InputSource, PhysicalEvent, TouchEvent, TouchKind};
pub use mapper::InputMapper;
pub use profile::{AimMode, Binding, Profile, SwipeDirection};
