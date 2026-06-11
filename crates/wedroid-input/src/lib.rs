//! Engine de mapeamento de controles do WeDroid.
//!
//! Traduz eventos físicos (teclado, mouse, gamepad) em sequências de toque
//! multitoque normalizadas (0–1), prontas para injeção via `MksTouchable`.
//! Nenhuma dependência de GTK: todo o núcleo é testável de forma isolada.

pub mod events;
pub mod mapper;
pub mod profile;

pub use events::{InputSource, PhysicalEvent, TouchEvent, TouchKind};
pub use mapper::InputMapper;
pub use profile::{AimMode, Binding, Profile, SwipeDirection};
