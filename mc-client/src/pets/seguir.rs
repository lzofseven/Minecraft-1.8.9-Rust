//! "Seguir como lobo" (porte do `WolfFollow`): a regra de seguimento de todos os pets. Pura: o mundo entra por
//! uma função `stand(x, z, de_y)` que devolve a altura onde o corpo pode ficar (ou pairar), ou NaN.
//!
//! Por atualização (uma a cada 2 ticks): quem está parado fica exatamente onde está, virando para o dono, e só
//! começa a andar quando o dono passa de `START_AT`; anda até um ponto livre a uns `REST` do dono (do lado de
//! onde vem) e para a `ARRIVE` dele; corre quando o dono está longe (`RUN_FROM`); teleporta para o lado do dono
//! além de `TELEPORT_AT` (ou `TELEPORT_HIGH` de altura) ou depois de travado por `stuck_limit` atualizações.

/// Distâncias em blocos, passos em blocos por atualização. Sobe no máximo um bloco e desce no máximo `DROP`.
pub const START_AT: f64 = 4.0;
pub const REST: f64 = 2.0;
pub const ARRIVE: f64 = 0.35;
pub const TELEPORT_AT: f64 = 24.0;
pub const TELEPORT_HIGH: f64 = 8.0;
pub const STEP_UP: f64 = 1.05;
pub const DROP: f64 = 4.0;
pub const WALK: f64 = 0.43;
pub const RUN: f64 = 0.62;
pub const RUN_FROM: f64 = 10.0;
pub const ACCEL: f64 = 0.07;
/// Atualizações travado antes de teleportar (6 s).
pub const PET_STUCK: i32 = 60;
/// Até onde, abaixo de um pet de chão, se procura um piso quando o dele sumiu; além disso (o void) ele some.
pub const FALL_MAX: f64 = 24.0;

pub type Terreno<'a> = &'a dyn Fn(f64, f64, f64) -> f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passo {
    Parada,
    Anda,
    Teleporta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resultado {
    Ficou,
    Andou,
    SemChao,
}

#[derive(Clone, Debug)]
pub struct WolfFollow {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub walking: bool,
    pub speed: f64,
    goal_x: f64,
    goal_z: f64,
    goal_ox: f64,
    goal_oz: f64,
    pub stuck: i32,
    /// A distância andada pela última `update`.
    pub moved: f64,
    stuck_limit: i32,
}

/// Yaw do Minecraft de uma direção (0 = +Z, 90 = -X).
pub fn yaw_of(dx: f64, dz: f64) -> f64 {
    (-dx).atan2(dz).to_degrees()
}

/// O yaw `de` virado para `para` em no máximo `max` graus, pelo caminho curto (sem normalizar).
pub fn turn(de: f64, para: f64, max: f64) -> f64 {
    let diff = ((para - de) % 360.0 + 540.0) % 360.0 - 180.0;
    de + diff.clamp(-max, max)
}

pub fn follow(walking: bool, owner: f64, goal: f64) -> Passo {
    if owner > TELEPORT_AT {
        return Passo::Teleporta;
    }
    if !walking {
        return if owner > START_AT { Passo::Anda } else { Passo::Parada };
    }
    if goal <= ARRIVE { Passo::Parada } else { Passo::Anda }
}

/// O ritmo do próximo passo: ganha `ACCEL` por atualização até andar (correr com o dono longe) e freia perto.
pub fn accelerate(speed: f64, goal: f64, owner: f64) -> f64 {
    let max = if owner > RUN_FROM { RUN } else { WALK };
    let brake = (goal * 0.55).max(0.08);
    (speed + ACCEL).min(max.min(brake)).max(0.0)
}

const RAIOS: [f64; 3] = [REST, REST * 0.75, REST * 1.3];
const DESVIOS: [f64; 10] = [0.0, 35.0, -35.0, 70.0, -70.0, 110.0, -110.0, 150.0, -150.0, 180.0];

/// O primeiro lugar livre perto de (ox, oy, oz), vindo da direção `yaw`: [x, z, piso].
pub fn free_near(terreno: Terreno, ox: f64, oy: f64, oz: f64, yaw: f64) -> Option<[f64; 3]> {
    for r in RAIOS {
        for off in DESVIOS {
            let a = (yaw + off).to_radians();
            let (x, z) = (ox - a.sin() * r, oz + a.cos() * r);
            let g = terreno(x, z, oy);
            if !g.is_nan() {
                return Some([x, z, g]);
            }
        }
    }
    None
}

/// Onde um pet de chão em (x, y, z) descansa: o próprio piso, ou o primeiro abaixo (até `FALL_MAX`); NaN no void.
pub fn floor_below(terreno: Terreno, x: f64, z: f64, y: f64) -> f64 {
    let g = terreno(x, z, y);
    if !g.is_nan() {
        return g;
    }
    let mut from = y - DROP;
    while from >= y - FALL_MAX {
        let g = terreno(x, z, from);
        if !g.is_nan() && g < y {
            return g;
        }
        from -= DROP;
    }
    f64::NAN
}

impl WolfFollow {
    pub fn new(stuck_limit: i32) -> Self {
        Self { x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, walking: false, speed: 0.0, goal_x: f64::NAN, goal_z: 0.0, goal_ox: f64::NAN, goal_oz: 0.0, stuck: 0, moved: 0.0, stuck_limit }
    }

    /// Para de andar (o movimento mudou, ou um teleporte).
    pub fn halt(&mut self) {
        self.walking = false;
        self.speed = 0.0;
        self.stuck = 0;
        self.goal_x = f64::NAN;
        self.goal_ox = f64::NAN;
    }

    /// Pula para um lugar livre atrás do dono, virado para ele. Falso (nada muda) sem permissão ou sem lugar.
    pub fn teleport_near(&mut self, terreno: Terreno, ox: f64, oy: f64, oz: f64, oyaw: f64, allowed: bool) -> bool {
        if !allowed {
            return false;
        }
        let Some(s) = free_near(terreno, ox, oy, oz, oyaw + 180.0) else { return false };
        self.x = s[0];
        self.z = s[1];
        self.y = s[2];
        self.yaw = yaw_of(ox - self.x, oz - self.z);
        self.halt();
        true
    }

    /// Uma atualização. `can_teleport`: o pet pode pular para o dono agora.
    pub fn update(&mut self, terreno: Terreno, ox: f64, oy: f64, oz: f64, oyaw: f64, can_teleport: bool) -> Resultado {
        self.moved = 0.0;
        let (odx, odz) = (ox - self.x, oz - self.z);
        let dist = odx.hypot(odz);
        if dist > TELEPORT_AT || (oy - self.y).abs() > TELEPORT_HIGH {
            if self.teleport_near(terreno, ox, oy, oz, oyaw, can_teleport) {
                return Resultado::Ficou;
            }
            self.halt();
            return Resultado::SemChao;
        }
        if !self.walking && follow(false, dist, 0.0) == Passo::Anda {
            self.walking = true;
            self.stuck = 0;
        }
        if !self.walking {
            self.speed = 0.0;
            self.yaw = turn(self.yaw, yaw_of(odx, odz), 8.0);
            return Resultado::Ficou;
        }
        // O ponto: escolhido de novo quando o dono se mexe, do lado de onde o pet vem.
        if self.goal_ox.is_nan() || (ox - self.goal_ox).hypot(oz - self.goal_oz) > 0.75 {
            let Some(f) = free_near(terreno, ox, oy, oz, yaw_of(self.x - ox, self.z - oz)) else {
                self.halt();
                return Resultado::SemChao;
            };
            self.goal_ox = ox;
            self.goal_oz = oz;
            self.goal_x = f[0];
            self.goal_z = f[1];
        }
        let (gdx, gdz) = (self.goal_x - self.x, self.goal_z - self.z);
        let goal = gdx.hypot(gdz);
        if follow(true, dist, goal) == Passo::Parada {
            self.halt();
            self.yaw = turn(self.yaw, yaw_of(odx, odz), 8.0);
            return Resultado::Ficou;
        }
        self.speed = accelerate(self.speed, goal, dist);
        let len = self.speed.min(goal);
        let (mx, mz) = (gdx / goal * len, gdz / goal * len);
        // Bloqueado em frente: desliza pela parede (um eixo), como um mob.
        for t in [[mx, mz], [mx, 0.0], [0.0, mz]] {
            if t[0].abs() + t[1].abs() < 1e-4 {
                continue;
            }
            let g = terreno(self.x + t[0], self.z + t[1], self.y);
            if g.is_nan() {
                continue;
            }
            self.x += t[0];
            self.z += t[1];
            self.y = if (g - self.y).abs() < 0.02 { g } else { self.y + (g - self.y) * if g > self.y { 0.7 } else { 0.45 } };
            self.stuck = 0;
            self.moved = t[0].hypot(t[1]);
            self.yaw = turn(self.yaw, yaw_of(t[0], t[1]), 20.0);
            return Resultado::Andou;
        }
        self.speed = 0.0;
        self.stuck += 1;
        if self.stuck > self.stuck_limit && dist > START_AT && self.teleport_near(terreno, ox, oy, oz, oyaw, can_teleport) {
            return Resultado::Ficou;
        }
        self.yaw = turn(self.yaw, yaw_of(odx, odz), 8.0);
        Resultado::Ficou
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plano(_: f64, _: f64, _: f64) -> f64 {
        64.0
    }

    fn em(x: f64, z: f64) -> WolfFollow {
        let mut w = WolfFollow::new(PET_STUCK);
        w.x = x;
        w.y = 64.0;
        w.z = z;
        w
    }

    #[test]
    fn parado_fica_ate_o_dono_passar_de_4_blocos() {
        let mut w = em(0.0, 0.0);
        assert_eq!(w.update(&plano, 3.9, 64.0, 0.0, 0.0, true), Resultado::Ficou);
        assert_eq!((w.x, w.z), (0.0, 0.0));
        assert_eq!(w.update(&plano, 4.5, 64.0, 0.0, 0.0, true), Resultado::Andou);
        assert!(w.walking && w.x > 0.0);
    }

    #[test]
    fn anda_ate_perto_do_dono_e_para_virado_para_ele() {
        let mut w = em(0.0, 0.0);
        for _ in 0..200 {
            w.update(&plano, 8.0, 64.0, 0.0, 0.0, true);
        }
        assert!(!w.walking);
        let d = (8.0 - w.x).hypot(w.z);
        assert!((d - REST).abs() < ARRIVE + 0.05, "parou a {d} do dono");
        // O dono está em +x: yaw -90.
        assert!((crate::pets::motion::wrap(w.yaw) + 90.0).abs() < 1.0, "yaw {}", w.yaw);
    }

    #[test]
    fn longe_demais_teleporta_para_o_lado_do_dono() {
        let mut w = em(0.0, 0.0);
        assert_eq!(w.update(&plano, 30.0, 64.0, 0.0, 0.0, true), Resultado::Ficou);
        assert!((30.0 - w.x).hypot(w.z) <= REST * 1.3 + 1e-9);
        let mut w = em(0.0, 0.0);
        assert_eq!(w.update(&plano, 30.0, 64.0, 0.0, 0.0, false), Resultado::SemChao);
        assert_eq!(w.x, 0.0);
    }

    #[test]
    fn travado_por_muito_tempo_teleporta() {
        // Uma parede em x = 1: nada além dela é chão, a não ser em volta do dono.
        let parede = |x: f64, _z: f64, _y: f64| if x > 1.0 && x < 5.0 { f64::NAN } else { 64.0 };
        let mut w = em(0.0, 0.0);
        let mut teleportou = false;
        for _ in 0..(PET_STUCK + 40) {
            w.update(&parede, 8.0, 64.0, 0.0, 0.0, true);
            if w.x > 5.0 {
                teleportou = true;
                break;
            }
        }
        assert!(teleportou, "ficou preso em x = {}", w.x);
    }

    #[test]
    fn corre_com_o_dono_longe_e_freia_perto() {
        assert_eq!(accelerate(1.0, 20.0, 12.0), RUN);
        assert_eq!(accelerate(1.0, 20.0, 6.0), WALK);
        assert!(accelerate(1.0, 0.2, 6.0) < 0.12);
    }

    #[test]
    fn piso_abaixo_acha_o_proximo_ou_o_void() {
        let degrau = |_x: f64, _z: f64, y: f64| if y < 58.0 { 50.0 } else { f64::NAN };
        assert_eq!(floor_below(&degrau, 0.0, 0.0, 64.0), 50.0);
        let nada = |_x: f64, _z: f64, _y: f64| f64::NAN;
        assert!(floor_below(&nada, 0.0, 0.0, 64.0).is_nan());
    }
}
