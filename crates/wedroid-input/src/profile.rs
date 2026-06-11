use serde::{Deserialize, Serialize};

use crate::events::InputSource;

/// Perfil de mapeamento por jogo, armazenado em JSON com coordenadas
/// normalizadas (0–1) — ver `~/.local/share/wedroid/profiles/`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    /// Pacote Android ao qual o perfil se aplica (ex.: "com.example.jogo").
    pub package: String,
    pub name: String,
    pub bindings: Vec<Binding>,
}

impl Profile {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Entrada física que dispara um vínculo. Aceita `"key": "space"`,
/// `"button": "mouse1"` ou `"pad": "south"`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Trigger {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<String>,
}

impl Trigger {
    pub fn matches(&self, source: &InputSource) -> bool {
        match source {
            InputSource::Key(k) => self.key.as_deref() == Some(k.as_str()),
            InputSource::MouseButton(b) => self.button.as_deref() == Some(b.as_str()),
            InputSource::PadButton(p) => self.pad.as_deref() == Some(p.as_str()),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AimMode {
    /// Dedo virtual ativo enquanto houver movimento (FPS clássico).
    #[default]
    Hold,
    /// Alterna captura ao pressionar o gatilho do vínculo.
    Toggle,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SwipeDirection {
    Up,
    Down,
    Left,
    Right,
}

impl SwipeDirection {
    pub fn vector(self) -> (f64, f64) {
        match self {
            SwipeDirection::Up => (0.0, -1.0),
            SwipeDirection::Down => (0.0, 1.0),
            SwipeDirection::Left => (-1.0, 0.0),
            SwipeDirection::Right => (1.0, 0.0),
        }
    }
}

fn default_turbo_rate() -> f64 {
    10.0
}
fn default_sensitivity() -> f64 {
    1.0
}
fn default_aim_anchor() -> (f64, f64) {
    (0.5, 0.4)
}
fn default_aim_radius() -> f64 {
    0.18
}
fn default_swipe_distance() -> f64 {
    0.25
}
fn default_swipe_duration() -> u64 {
    120
}
fn default_zoom_span() -> f64 {
    0.12
}
fn default_center() -> (f64, f64) {
    (0.5, 0.5)
}
fn default_hold_ms() -> u64 {
    40
}

/// Tipos de vínculo do mapeador (ver §4 do plano de desenvolvimento).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Binding {
    /// Tecla/botão → tap mantido em (x, y).
    Tap {
        #[serde(flatten)]
        trigger: Trigger,
        pos: (f64, f64),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Tecla segurada → taps repetidos em (x, y).
    Turbo {
        #[serde(flatten)]
        trigger: Trigger,
        pos: (f64, f64),
        /// Taxa em taps por segundo.
        #[serde(default = "default_turbo_rate")]
        rate: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// WASD / analógico esquerdo → dedo arrastado num raio a partir do centro.
    /// `keys` na ordem [cima, esquerda, baixo, direita].
    Stick {
        keys: [String; 4],
        center: (f64, f64),
        radius: f64,
    },
    /// Movimento do mouse / analógico direito → arrastes relativos com
    /// recentragem automática (mira de FPS).
    Aim {
        /// "mouse" ou "pad".
        device: String,
        #[serde(default = "default_sensitivity")]
        sensitivity: f64,
        #[serde(default)]
        mode: AimMode,
        #[serde(default = "default_aim_anchor")]
        anchor: (f64, f64),
        #[serde(default = "default_aim_radius")]
        radius: f64,
    },
    /// Tecla → swipe direcional pré-definido.
    Swipe {
        #[serde(flatten)]
        trigger: Trigger,
        from: (f64, f64),
        direction: SwipeDirection,
        #[serde(default = "default_swipe_distance")]
        distance: f64,
        #[serde(default = "default_swipe_duration")]
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Roda do mouse → gesto de pinça com dois slots.
    Zoom {
        #[serde(default = "default_center")]
        center: (f64, f64),
        #[serde(default = "default_zoom_span")]
        span: f64,
    },
    /// Tecla → sequência de toques com tempos.
    Macro {
        #[serde(flatten)]
        trigger: Trigger,
        steps: Vec<MacroStep>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MacroStep {
    pub pos: (f64, f64),
    /// Espera desde o passo anterior, em milissegundos.
    #[serde(default)]
    pub delay_ms: u64,
    /// Duração do toque, em milissegundos.
    #[serde(default = "default_hold_ms")]
    pub hold_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exemplo literal do plano de desenvolvimento (§4) — precisa parsear.
    const PLAN_EXAMPLE: &str = r#"{
      "package": "com.example.arenanova",
      "name": "FPS padrão",
      "bindings": [
        { "type": "stick",  "keys": ["w","a","s","d"], "center": [0.18, 0.74], "radius": 0.16 },
        { "type": "aim",    "device": "mouse", "sensitivity": 1.4, "mode": "hold" },
        { "type": "tap",    "key": "space", "pos": [0.86, 0.80], "label": "Pular" },
        { "type": "tap",    "button": "mouse1", "pos": [0.91, 0.55], "label": "Atirar" }
      ]
    }"#;

    #[test]
    fn parses_plan_example() {
        let p = Profile::from_json(PLAN_EXAMPLE).unwrap();
        assert_eq!(p.package, "com.example.arenanova");
        assert_eq!(p.bindings.len(), 4);
        match &p.bindings[0] {
            Binding::Stick {
                keys,
                center,
                radius,
            } => {
                assert_eq!(keys[0], "w");
                assert!((center.0 - 0.18).abs() < 1e-9);
                assert!((radius - 0.16).abs() < 1e-9);
            }
            other => panic!("esperava stick, veio {other:?}"),
        }
        match &p.bindings[1] {
            Binding::Aim {
                sensitivity, mode, ..
            } => {
                assert!((sensitivity - 1.4).abs() < 1e-9);
                assert_eq!(*mode, AimMode::Hold);
            }
            other => panic!("esperava aim, veio {other:?}"),
        }
        match &p.bindings[3] {
            Binding::Tap { trigger, .. } => {
                assert_eq!(trigger.button.as_deref(), Some("mouse1"));
            }
            other => panic!("esperava tap, veio {other:?}"),
        }
    }

    #[test]
    fn json_roundtrip() {
        let p = Profile::from_json(PLAN_EXAMPLE).unwrap();
        let json = p.to_json().unwrap();
        let p2 = Profile::from_json(&json).unwrap();
        assert_eq!(p, p2);
    }
}
