use std::collections::HashMap;
use std::time::Duration;

use crate::events::{InputSource, PadAxis, PhysicalEvent, TouchEvent, TouchKind};
use crate::profile::{Binding, Profile};

/// Número de dedos virtuais simultâneos (limite do virtio-multitouch).
const MAX_SLOTS: u32 = 10;
/// Mira: dedo é levantado após esse tempo sem movimento.
const AIM_IDLE: Duration = Duration::from_millis(150);
/// Zona morta dos analógicos.
const PAD_DEADZONE: f64 = 0.15;
/// Velocidade da mira via analógico direito (fração da tela por segundo).
const PAD_AIM_SPEED: f64 = 0.6;

#[derive(Default)]
struct SlotAllocator {
    used: [bool; MAX_SLOTS as usize],
}

impl SlotAllocator {
    fn alloc(&mut self) -> Option<u32> {
        let slot = self.used.iter().position(|u| !u)?;
        self.used[slot] = true;
        Some(slot as u32)
    }

    fn free(&mut self, slot: u32) {
        if let Some(u) = self.used.get_mut(slot as usize) {
            *u = false;
        }
    }
}

struct StickState {
    /// [cima, esquerda, baixo, direita]
    pressed: [bool; 4],
    axis: (f64, f64),
    slot: Option<u32>,
    pos: (f64, f64),
}

struct AimState {
    slot: Option<u32>,
    pos: (f64, f64),
    last_motion: Duration,
    pad_axis: (f64, f64),
}

struct TurboState {
    slot: u32,
    down: bool,
    next_toggle: Duration,
}

/// Ação agendada para execução futura (swipes, macros, pinça).
struct Scheduled {
    at: Duration,
    event: TouchEvent,
    /// Libera o slot após emitir (usado no Up final de uma sequência).
    free_slot: bool,
}

/// Tradutor de eventos físicos em toques multitoque.
///
/// O chamador alimenta [`InputMapper::handle`] com eventos e chama
/// [`InputMapper::tick`] periodicamente (ex.: a cada frame) com um relógio
/// monotônico; ambos retornam os toques a injetar, em ordem.
pub struct InputMapper {
    profile: Profile,
    viewport: (f64, f64),
    slots: SlotAllocator,
    /// binding idx → slot de tap simples ativo.
    taps: HashMap<usize, u32>,
    turbos: HashMap<usize, TurboState>,
    sticks: HashMap<usize, StickState>,
    aims: HashMap<usize, AimState>,
    scheduled: Vec<Scheduled>,
    last_tick: Option<Duration>,
}

impl InputMapper {
    pub fn new(profile: Profile) -> Self {
        let mut sticks = HashMap::new();
        let mut aims = HashMap::new();
        for (i, b) in profile.bindings.iter().enumerate() {
            match b {
                Binding::Stick { center, .. } => {
                    sticks.insert(
                        i,
                        StickState {
                            pressed: [false; 4],
                            axis: (0.0, 0.0),
                            slot: None,
                            pos: *center,
                        },
                    );
                }
                Binding::Aim { anchor, .. } => {
                    aims.insert(
                        i,
                        AimState {
                            slot: None,
                            pos: *anchor,
                            last_motion: Duration::ZERO,
                            pad_axis: (0.0, 0.0),
                        },
                    );
                }
                _ => {}
            }
        }
        Self {
            profile,
            viewport: (1920.0, 1080.0),
            slots: SlotAllocator::default(),
            taps: HashMap::new(),
            turbos: HashMap::new(),
            sticks,
            aims,
            scheduled: Vec::new(),
            last_tick: None,
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Tamanho do display em pixels — usado para normalizar deltas do mouse.
    pub fn set_viewport(&mut self, width: f64, height: f64) {
        if width > 0.0 && height > 0.0 {
            self.viewport = (width, height);
        }
    }

    /// `true` se o evento seria consumido por algum vínculo do perfil.
    pub fn consumes(&self, event: &PhysicalEvent) -> bool {
        match event {
            PhysicalEvent::Press(src) | PhysicalEvent::Release(src) => {
                self.binding_for(src).is_some()
            }
            PhysicalEvent::MouseMotion { .. } => self
                .profile
                .bindings
                .iter()
                .any(|b| matches!(b, Binding::Aim { device, .. } if device == "mouse")),
            PhysicalEvent::Scroll { .. } => self
                .profile
                .bindings
                .iter()
                .any(|b| matches!(b, Binding::Zoom { .. })),
            PhysicalEvent::PadAxis { .. } => self
                .profile
                .bindings
                .iter()
                .any(|b| matches!(b, Binding::Stick { .. } | Binding::Aim { .. })),
        }
    }

    fn binding_for(&self, source: &InputSource) -> Option<usize> {
        self.profile.bindings.iter().position(|b| match b {
            Binding::Tap { trigger, .. }
            | Binding::Turbo { trigger, .. }
            | Binding::Swipe { trigger, .. }
            | Binding::Macro { trigger, .. } => trigger.matches(source),
            Binding::Stick { keys, .. } => {
                matches!(source, InputSource::Key(k) if keys.contains(k))
            }
            _ => false,
        })
    }

    /// Processa um evento físico, retornando os toques resultantes.
    pub fn handle(&mut self, event: &PhysicalEvent, now: Duration) -> Vec<TouchEvent> {
        let mut out = Vec::new();
        match event {
            PhysicalEvent::Press(src) => self.on_press(src, now, &mut out),
            PhysicalEvent::Release(src) => self.on_release(src, &mut out),
            PhysicalEvent::MouseMotion { dx, dy } => {
                let ndx = dx / self.viewport.0;
                let ndy = dy / self.viewport.1;
                self.on_aim_delta("mouse", ndx, ndy, now, &mut out);
            }
            PhysicalEvent::Scroll { dy } => self.on_scroll(*dy, now, &mut out),
            PhysicalEvent::PadAxis { axis, value } => self.on_pad_axis(*axis, *value, &mut out),
        }
        out
    }

    /// Avança timers: turbo, recentragem/soltura da mira, sequências agendadas.
    pub fn tick(&mut self, now: Duration) -> Vec<TouchEvent> {
        let mut out = Vec::new();
        let dt = self
            .last_tick
            .map(|t| now.saturating_sub(t))
            .unwrap_or(Duration::ZERO);
        self.last_tick = Some(now);

        // Sequências agendadas (swipe, macro, pinça).
        self.scheduled.sort_by_key(|s| s.at);
        while self.scheduled.first().is_some_and(|s| s.at <= now) {
            let s = self.scheduled.remove(0);
            out.push(s.event);
            if s.free_slot {
                self.slots.free(s.event.slot);
            }
        }

        // Turbo: alterna down/up na taxa configurada.
        let mut turbo_rates: HashMap<usize, f64> = HashMap::new();
        for (&idx, _) in self.turbos.iter() {
            if let Some(Binding::Turbo { rate, .. }) = self.profile.bindings.get(idx) {
                turbo_rates.insert(idx, *rate);
            }
        }
        for (&idx, st) in self.turbos.iter_mut() {
            let rate = turbo_rates.get(&idx).copied().unwrap_or(10.0).max(0.5);
            let half = Duration::from_secs_f64(0.5 / rate);
            let pos = match self.profile.bindings.get(idx) {
                Some(Binding::Turbo { pos, .. }) => *pos,
                _ => continue,
            };
            while st.next_toggle <= now {
                st.down = !st.down;
                let kind = if st.down {
                    TouchKind::Down
                } else {
                    TouchKind::Up
                };
                out.push(TouchEvent {
                    slot: st.slot,
                    kind,
                    x: pos.0,
                    y: pos.1,
                });
                st.next_toggle += half;
            }
        }

        // Mira: movimento contínuo via analógico + soltura por inatividade.
        let aim_params: Vec<(usize, f64, (f64, f64))> = self
            .aims
            .keys()
            .filter_map(|&i| match self.profile.bindings.get(i) {
                Some(Binding::Aim { radius, anchor, .. }) => Some((i, *radius, *anchor)),
                _ => None,
            })
            .collect();
        for (idx, radius, anchor) in aim_params {
            let (mag, dir) = {
                let st = self.aims.get(&idx).unwrap();
                let (ax, ay) = st.pad_axis;
                let mag = (ax * ax + ay * ay).sqrt();
                (mag, (ax, ay))
            };
            if mag > PAD_DEADZONE && dt > Duration::ZERO {
                let scale = PAD_AIM_SPEED * dt.as_secs_f64();
                self.apply_aim_delta(
                    idx,
                    (dir.0 * scale, dir.1 * scale),
                    radius,
                    anchor,
                    now,
                    &mut out,
                );
            }
            let st = self.aims.get_mut(&idx).unwrap();
            if let Some(slot) = st.slot {
                if now.saturating_sub(st.last_motion) >= AIM_IDLE {
                    out.push(TouchEvent::up(slot, st.pos.0, st.pos.1));
                    self.slots.free(slot);
                    st.slot = None;
                    st.pos = anchor;
                }
            }
        }

        out
    }

    fn on_press(&mut self, src: &InputSource, now: Duration, out: &mut Vec<TouchEvent>) {
        let Some(idx) = self.binding_for(src) else {
            return;
        };
        match self.profile.bindings[idx].clone() {
            Binding::Tap { pos, .. } => {
                if self.taps.contains_key(&idx) {
                    return; // repetição de tecla segurada
                }
                if let Some(slot) = self.slots.alloc() {
                    self.taps.insert(idx, slot);
                    out.push(TouchEvent::down(slot, pos.0, pos.1));
                }
            }
            Binding::Turbo { pos, rate, .. } => {
                if self.turbos.contains_key(&idx) {
                    return;
                }
                if let Some(slot) = self.slots.alloc() {
                    let half = Duration::from_secs_f64(0.5 / rate.max(0.5));
                    out.push(TouchEvent::down(slot, pos.0, pos.1));
                    self.turbos.insert(
                        idx,
                        TurboState {
                            slot,
                            down: true,
                            next_toggle: now + half,
                        },
                    );
                }
            }
            Binding::Stick {
                keys,
                center,
                radius,
            } => {
                let InputSource::Key(k) = src else { return };
                let Some(ki) = keys.iter().position(|x| x == k) else {
                    return;
                };
                let st = self.sticks.get_mut(&idx).unwrap();
                if st.pressed[ki] {
                    return;
                }
                st.pressed[ki] = true;
                Self::update_stick(&mut self.slots, st, center, radius, out);
            }
            Binding::Swipe {
                from,
                direction,
                distance,
                duration_ms,
                ..
            } => {
                if let Some(slot) = self.slots.alloc() {
                    let (dx, dy) = direction.vector();
                    let to = (from.0 + dx * distance, from.1 + dy * distance);
                    out.push(TouchEvent::down(slot, from.0, from.1));
                    let steps = 4u32;
                    let total = Duration::from_millis(duration_ms.max(1));
                    for s in 1..=steps {
                        let f = s as f64 / steps as f64;
                        let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                        self.scheduled.push(Scheduled {
                            at: now + total.mul_f64(f),
                            event: TouchEvent::motion(slot, p.0, p.1),
                            free_slot: false,
                        });
                    }
                    self.scheduled.push(Scheduled {
                        at: now + total + Duration::from_millis(10),
                        event: TouchEvent::up(slot, to.0, to.1),
                        free_slot: true,
                    });
                }
            }
            Binding::Macro { steps, .. } => {
                let mut t = now;
                for step in steps {
                    t += Duration::from_millis(step.delay_ms);
                    if let Some(slot) = self.slots.alloc() {
                        self.scheduled.push(Scheduled {
                            at: t,
                            event: TouchEvent::down(slot, step.pos.0, step.pos.1),
                            free_slot: false,
                        });
                        t += Duration::from_millis(step.hold_ms.max(1));
                        self.scheduled.push(Scheduled {
                            at: t,
                            event: TouchEvent::up(slot, step.pos.0, step.pos.1),
                            free_slot: true,
                        });
                    }
                }
            }
            Binding::Aim { .. } | Binding::Zoom { .. } => {}
        }
    }

    fn on_release(&mut self, src: &InputSource, out: &mut Vec<TouchEvent>) {
        let Some(idx) = self.binding_for(src) else {
            return;
        };
        match self.profile.bindings[idx].clone() {
            Binding::Tap { pos, .. } => {
                if let Some(slot) = self.taps.remove(&idx) {
                    out.push(TouchEvent::up(slot, pos.0, pos.1));
                    self.slots.free(slot);
                }
            }
            Binding::Turbo { pos, .. } => {
                if let Some(st) = self.turbos.remove(&idx) {
                    if st.down {
                        out.push(TouchEvent::up(st.slot, pos.0, pos.1));
                    }
                    self.slots.free(st.slot);
                }
            }
            Binding::Stick {
                keys,
                center,
                radius,
            } => {
                let InputSource::Key(k) = src else { return };
                let Some(ki) = keys.iter().position(|x| x == k) else {
                    return;
                };
                let st = self.sticks.get_mut(&idx).unwrap();
                st.pressed[ki] = false;
                Self::update_stick(&mut self.slots, st, center, radius, out);
            }
            _ => {}
        }
    }

    /// Recalcula o vetor do joystick virtual e emite Down/Motion/Up.
    fn update_stick(
        slots: &mut SlotAllocator,
        st: &mut StickState,
        center: (f64, f64),
        radius: f64,
        out: &mut Vec<TouchEvent>,
    ) {
        // Teclas: [cima, esquerda, baixo, direita]. Y de tela cresce p/ baixo.
        let kx = (st.pressed[3] as i8 - st.pressed[1] as i8) as f64;
        let ky = (st.pressed[2] as i8 - st.pressed[0] as i8) as f64;
        let (ax, ay) = st.axis;
        let analog = (ax * ax + ay * ay).sqrt() > PAD_DEADZONE;
        let (mut vx, mut vy) = if analog { (ax, ay) } else { (kx, ky) };
        let mag = (vx * vx + vy * vy).sqrt();
        if mag > 1.0 {
            vx /= mag;
            vy /= mag;
        }

        if mag < f64::EPSILON {
            if let Some(slot) = st.slot.take() {
                out.push(TouchEvent::up(slot, st.pos.0, st.pos.1));
                slots.free(slot);
                st.pos = center;
            }
            return;
        }

        let target = (center.0 + vx * radius, center.1 + vy * radius);
        match st.slot {
            None => {
                if let Some(slot) = slots.alloc() {
                    st.slot = Some(slot);
                    out.push(TouchEvent::down(slot, center.0, center.1));
                    out.push(TouchEvent::motion(slot, target.0, target.1));
                    st.pos = target;
                }
            }
            Some(slot) => {
                out.push(TouchEvent::motion(slot, target.0, target.1));
                st.pos = target;
            }
        }
    }

    fn on_aim_delta(
        &mut self,
        device: &str,
        ndx: f64,
        ndy: f64,
        now: Duration,
        out: &mut Vec<TouchEvent>,
    ) {
        let params: Vec<(usize, f64, f64, (f64, f64))> = self
            .profile
            .bindings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b {
                Binding::Aim {
                    device: d,
                    sensitivity,
                    radius,
                    anchor,
                    ..
                } if d == device => Some((i, *sensitivity, *radius, *anchor)),
                _ => None,
            })
            .collect();
        for (idx, sens, radius, anchor) in params {
            self.apply_aim_delta(idx, (ndx * sens, ndy * sens), radius, anchor, now, out);
        }
    }

    fn apply_aim_delta(
        &mut self,
        idx: usize,
        (dx, dy): (f64, f64),
        radius: f64,
        anchor: (f64, f64),
        now: Duration,
        out: &mut Vec<TouchEvent>,
    ) {
        let Some(st) = self.aims.get_mut(&idx) else {
            return;
        };
        st.last_motion = now;
        let slot = match st.slot {
            Some(s) => s,
            None => {
                let Some(s) = self.slots.alloc() else { return };
                st.slot = Some(s);
                st.pos = anchor;
                out.push(TouchEvent::down(s, anchor.0, anchor.1));
                s
            }
        };
        let next = (st.pos.0 + dx, st.pos.1 + dy);
        let off = (next.0 - anchor.0, next.1 - anchor.1);
        let dist = (off.0 * off.0 + off.1 * off.1).sqrt();
        if dist >= radius {
            // Recentragem: arrasta até a borda, solta e volta ao âncora.
            let edge = (
                anchor.0 + off.0 / dist * radius,
                anchor.1 + off.1 / dist * radius,
            );
            out.push(TouchEvent::motion(slot, edge.0, edge.1));
            out.push(TouchEvent::up(slot, edge.0, edge.1));
            out.push(TouchEvent::down(slot, anchor.0, anchor.1));
            st.pos = anchor;
        } else {
            out.push(TouchEvent::motion(slot, next.0, next.1));
            st.pos = next;
        }
    }

    fn on_scroll(&mut self, dy: f64, now: Duration, out: &mut Vec<TouchEvent>) {
        let Some(Binding::Zoom { center, span }) = self
            .profile
            .bindings
            .iter()
            .find(|b| matches!(b, Binding::Zoom { .. }))
            .cloned()
        else {
            return;
        };
        let (Some(a), Some(b)) = (self.slots.alloc(), self.slots.alloc()) else {
            return;
        };
        // Pinça diagonal: dois dedos partem próximos do centro e se afastam
        // (zoom in, dy > 0) ou partem afastados e se aproximam (zoom out).
        let dir = (
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
        );
        let near = span * 0.4;
        let far = span;
        let (r0, r1) = if dy > 0.0 { (near, far) } else { (far, near) };
        let p = |r: f64| -> [(f64, f64); 2] {
            [
                (center.0 - dir.0 * r, center.1 - dir.1 * r),
                (center.0 + dir.0 * r, center.1 + dir.1 * r),
            ]
        };
        let start = p(r0);
        out.push(TouchEvent::down(a, start[0].0, start[0].1));
        out.push(TouchEvent::down(b, start[1].0, start[1].1));
        let steps = 4u32;
        let total = Duration::from_millis(80);
        for s in 1..=steps {
            let f = s as f64 / steps as f64;
            let r = r0 + (r1 - r0) * f;
            let pts = p(r);
            let at = now + total.mul_f64(f);
            self.scheduled.push(Scheduled {
                at,
                event: TouchEvent::motion(a, pts[0].0, pts[0].1),
                free_slot: false,
            });
            self.scheduled.push(Scheduled {
                at,
                event: TouchEvent::motion(b, pts[1].0, pts[1].1),
                free_slot: false,
            });
        }
        let endp = p(r1);
        let end = now + total + Duration::from_millis(10);
        self.scheduled.push(Scheduled {
            at: end,
            event: TouchEvent::up(a, endp[0].0, endp[0].1),
            free_slot: true,
        });
        self.scheduled.push(Scheduled {
            at: end,
            event: TouchEvent::up(b, endp[1].0, endp[1].1),
            free_slot: true,
        });
    }

    fn on_pad_axis(&mut self, axis: PadAxis, value: f64, out: &mut Vec<TouchEvent>) {
        match axis {
            PadAxis::LeftX | PadAxis::LeftY => {
                let stick_params: Vec<(usize, (f64, f64), f64)> = self
                    .sticks
                    .keys()
                    .filter_map(|&i| match self.profile.bindings.get(i) {
                        Some(Binding::Stick { center, radius, .. }) => Some((i, *center, *radius)),
                        _ => None,
                    })
                    .collect();
                for (idx, center, radius) in stick_params {
                    let st = self.sticks.get_mut(&idx).unwrap();
                    match axis {
                        PadAxis::LeftX => st.axis.0 = value,
                        PadAxis::LeftY => st.axis.1 = value,
                        _ => unreachable!(),
                    }
                    Self::update_stick(&mut self.slots, st, center, radius, out);
                }
            }
            PadAxis::RightX | PadAxis::RightY => {
                for st in self.aims.values_mut() {
                    match axis {
                        PadAxis::RightX => st.pad_axis.0 = value,
                        PadAxis::RightY => st.pad_axis.1 = value,
                        _ => unreachable!(),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{AimMode, MacroStep, SwipeDirection, Trigger};

    fn key(k: &str) -> InputSource {
        InputSource::Key(k.into())
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn fps_profile() -> Profile {
        Profile {
            package: "com.example.fps".into(),
            name: "teste".into(),
            bindings: vec![
                Binding::Stick {
                    keys: ["w".into(), "a".into(), "s".into(), "d".into()],
                    center: (0.2, 0.7),
                    radius: 0.1,
                },
                Binding::Aim {
                    device: "mouse".into(),
                    sensitivity: 1.0,
                    mode: AimMode::Hold,
                    anchor: (0.5, 0.4),
                    radius: 0.2,
                },
                Binding::Tap {
                    trigger: Trigger {
                        key: Some("space".into()),
                        ..Default::default()
                    },
                    pos: (0.86, 0.8),
                    label: None,
                },
                Binding::Turbo {
                    trigger: Trigger {
                        key: Some("f".into()),
                        ..Default::default()
                    },
                    pos: (0.9, 0.5),
                    rate: 10.0,
                    label: None,
                },
                Binding::Swipe {
                    trigger: Trigger {
                        key: Some("q".into()),
                        ..Default::default()
                    },
                    from: (0.5, 0.8),
                    direction: SwipeDirection::Up,
                    distance: 0.3,
                    duration_ms: 100,
                    label: None,
                },
                Binding::Zoom {
                    center: (0.5, 0.5),
                    span: 0.1,
                },
                Binding::Macro {
                    trigger: Trigger {
                        key: Some("m".into()),
                        ..Default::default()
                    },
                    steps: vec![
                        MacroStep {
                            pos: (0.1, 0.1),
                            delay_ms: 0,
                            hold_ms: 20,
                        },
                        MacroStep {
                            pos: (0.2, 0.2),
                            delay_ms: 50,
                            hold_ms: 20,
                        },
                    ],
                    label: None,
                },
            ],
        }
    }

    #[test]
    fn tap_press_release() {
        let mut m = InputMapper::new(fps_profile());
        let down = m.handle(&PhysicalEvent::Press(key("space")), ms(0));
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].kind, TouchKind::Down);
        assert!((down[0].x - 0.86).abs() < 1e-9);

        let up = m.handle(&PhysicalEvent::Release(key("space")), ms(100));
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].kind, TouchKind::Up);
        assert_eq!(up[0].slot, down[0].slot);
    }

    #[test]
    fn key_repeat_does_not_duplicate_taps() {
        let mut m = InputMapper::new(fps_profile());
        assert_eq!(
            m.handle(&PhysicalEvent::Press(key("space")), ms(0)).len(),
            1
        );
        assert!(m
            .handle(&PhysicalEvent::Press(key("space")), ms(30))
            .is_empty());
    }

    #[test]
    fn stick_moves_and_normalizes_diagonal() {
        let mut m = InputMapper::new(fps_profile());
        let ev = m.handle(&PhysicalEvent::Press(key("w")), ms(0));
        // Down no centro + Motion para cima.
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].kind, TouchKind::Down);
        assert!((ev[0].x - 0.2).abs() < 1e-9 && (ev[0].y - 0.7).abs() < 1e-9);
        assert_eq!(ev[1].kind, TouchKind::Motion);
        assert!((ev[1].y - 0.6).abs() < 1e-9, "w = cima = y menor");

        // Diagonal w+d: vetor normalizado.
        let ev = m.handle(&PhysicalEvent::Press(key("d")), ms(10));
        assert_eq!(ev.len(), 1);
        let inv = 1.0 / 2.0_f64.sqrt();
        assert!((ev[0].x - (0.2 + 0.1 * inv)).abs() < 1e-9);
        assert!((ev[0].y - (0.7 - 0.1 * inv)).abs() < 1e-9);

        // Solta tudo: Up e slot liberado.
        m.handle(&PhysicalEvent::Release(key("d")), ms(20));
        let ev = m.handle(&PhysicalEvent::Release(key("w")), ms(30));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, TouchKind::Up);
    }

    #[test]
    fn aim_recenters_at_radius_edge() {
        let mut m = InputMapper::new(fps_profile());
        m.set_viewport(1000.0, 1000.0);
        // Primeiro movimento: Down no âncora + Motion.
        let ev = m.handle(&PhysicalEvent::MouseMotion { dx: 50.0, dy: 0.0 }, ms(0));
        assert_eq!(ev[0].kind, TouchKind::Down);
        assert!((ev[0].x - 0.5).abs() < 1e-9);
        assert_eq!(ev[1].kind, TouchKind::Motion);
        assert!((ev[1].x - 0.55).abs() < 1e-9);

        // Movimento gigante estoura o raio (0.2): Motion à borda, Up, Down no âncora.
        let ev = m.handle(&PhysicalEvent::MouseMotion { dx: 400.0, dy: 0.0 }, ms(10));
        let kinds: Vec<_> = ev.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![TouchKind::Motion, TouchKind::Up, TouchKind::Down]
        );
        assert!((ev[0].x - 0.7).abs() < 1e-9, "borda do raio");
        assert!((ev[2].x - 0.5).abs() < 1e-9, "recentrado");
    }

    #[test]
    fn aim_lifts_after_idle() {
        let mut m = InputMapper::new(fps_profile());
        m.handle(&PhysicalEvent::MouseMotion { dx: 10.0, dy: 0.0 }, ms(0));
        assert!(m.tick(ms(50)).is_empty(), "ainda ativo");
        let ev = m.tick(ms(200));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, TouchKind::Up);
    }

    #[test]
    fn turbo_toggles_at_rate() {
        let mut m = InputMapper::new(fps_profile());
        let ev = m.handle(&PhysicalEvent::Press(key("f")), ms(0));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, TouchKind::Down);
        // 10 Hz → meia-fase de 50 ms. Em 200 ms: toggles em 50/100/150/200.
        let ev = m.tick(ms(200));
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[0].kind, TouchKind::Up);
        assert_eq!(ev[1].kind, TouchKind::Down);
        // Soltar com dedo "down" emite Up final.
        let ev = m.handle(&PhysicalEvent::Release(key("f")), ms(210));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, TouchKind::Up);
    }

    #[test]
    fn swipe_schedules_full_gesture() {
        let mut m = InputMapper::new(fps_profile());
        let ev = m.handle(&PhysicalEvent::Press(key("q")), ms(0));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, TouchKind::Down);
        let ev = m.tick(ms(300));
        assert_eq!(ev.last().unwrap().kind, TouchKind::Up);
        assert!((ev.last().unwrap().y - 0.5).abs() < 1e-9, "0.8 - 0.3 = 0.5");
        assert_eq!(ev.len(), 5, "4 motions + up");
    }

    #[test]
    fn zoom_uses_two_slots() {
        let mut m = InputMapper::new(fps_profile());
        let ev = m.handle(&PhysicalEvent::Scroll { dy: 1.0 }, ms(0));
        assert_eq!(ev.len(), 2);
        assert_ne!(ev[0].slot, ev[1].slot);
        let ev = m.tick(ms(200));
        let ups: Vec<_> = ev.iter().filter(|e| e.kind == TouchKind::Up).collect();
        assert_eq!(ups.len(), 2);
    }

    #[test]
    fn macro_plays_steps_in_order() {
        let mut m = InputMapper::new(fps_profile());
        assert!(m.handle(&PhysicalEvent::Press(key("m")), ms(0)).is_empty());
        let ev = m.tick(ms(500));
        let kinds: Vec<_> = ev.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TouchKind::Down,
                TouchKind::Up,
                TouchKind::Down,
                TouchKind::Up
            ]
        );
        assert!((ev[2].x - 0.2).abs() < 1e-9);
    }

    #[test]
    fn slots_are_reused_after_release() {
        let mut m = InputMapper::new(fps_profile());
        let a = m.handle(&PhysicalEvent::Press(key("space")), ms(0))[0].slot;
        m.handle(&PhysicalEvent::Release(key("space")), ms(10));
        let b = m.handle(&PhysicalEvent::Press(key("space")), ms(20))[0].slot;
        assert_eq!(a, b);
    }

    #[test]
    fn pad_left_stick_drives_virtual_stick() {
        let mut m = InputMapper::new(fps_profile());
        let ev = m.handle(
            &PhysicalEvent::PadAxis {
                axis: PadAxis::LeftX,
                value: 1.0,
            },
            ms(0),
        );
        assert_eq!(ev.len(), 2);
        assert!((ev[1].x - 0.3).abs() < 1e-9, "direita no raio máximo");
        let ev = m.handle(
            &PhysicalEvent::PadAxis {
                axis: PadAxis::LeftX,
                value: 0.0,
            },
            ms(10),
        );
        assert_eq!(ev[0].kind, TouchKind::Up);
    }

    #[test]
    fn unmapped_events_pass_through() {
        let m = InputMapper::new(fps_profile());
        assert!(!m.consumes(&PhysicalEvent::Press(key("z"))));
        assert!(m.consumes(&PhysicalEvent::Press(key("space"))));
        assert!(m.consumes(&PhysicalEvent::MouseMotion { dx: 1.0, dy: 1.0 }));
    }
}
