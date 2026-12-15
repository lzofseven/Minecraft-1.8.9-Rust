//! Tatu-Bola: um tatu de carapaça dourada que anda farejando atrás do dono e vira bola para rolar quando precisa
//! correr. Pular: uma cambalhota no ar (rolando, um pulinho); agachar: vira bola onde está; parado um tempo,
//! cava um buraco e dorme só com a carapaça de fora. Clique: carinho (fica em pé nas patas de trás); clique
//! esquerdo: "chute a bola" — ele rola, quica nas paredes e volta correndo.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::PI;

const OPEN_EYE: &str = "bloco:minecraft:black_concrete";
const SHUT_EYE: &str = "bloco:minecraft:brown_terracotta";
const BALL_UP: f64 = 0.215;
const RADIUS: f64 = 0.2;
const NECK_UP: f64 = 0.165;
const NECK_FWD: f64 = 0.253;
const HIND: f64 = 0.1375;
const SINK: f64 = 0.12;
const HEAD_SINK: f64 = 0.06;
const TUCK_PITCH: f64 = 70.0;
const REST_PITCH: f64 = 18.0;
const STAND_PITCH: f64 = 38.0;
const RUN_PACE: f64 = 0.26;
const LEAD: f64 = 4.0;
const WALK_MIN: f64 = 0.14;
const WALK_MAX: f64 = 0.62;
const RUN_BACK: f64 = 0.5;
const ROLL_MAX: f64 = 0.95;
const TUCK_MAX: f64 = 0.3;
const CLIMB: f64 = 1.05;
const TURN: f64 = 35.0;
const GAIT_PER_BLOCK: f64 = 13.0;
const GAIT_FAST: f64 = 0.8 * PI;
const CURL_RATE: f64 = 0.25;
const CURL_FAST: f64 = 0.5;
const UNCURL_RATE: f64 = 0.2;
const GRAVITY: f64 = 0.18;
const BOUNCE: f64 = 0.5;
const BOUNCE_MIN: f64 = 0.15;
const STEP_POP: f64 = 0.24;
const STEP_HOP: f64 = 0.16;
const MAX_SPIN: f64 = 80.0;
const KICK_SPEED: f64 = 0.72;
const FRICTION: f64 = 0.86;
const MIN_SPEED: f64 = 0.035;
const RESTITUTION: f64 = 0.7;
const KICK_POP: f64 = 0.26;
const MAX_ROLL: f64 = 6.0;
const MAX_FROM_OWNER: f64 = 10.0;
const KICK_COOLDOWN: i64 = 60;
const JUMP_COOLDOWN: i64 = 40;
const CUDDLE_COOLDOWN: i64 = 40;
const KICK_REST: i64 = 8;
const SHAKE_TICKS: i64 = 12;
const STAND_TICKS: i64 = 30;
const REST_AFTER: i64 = 200;
const DIG_TICKS: i64 = 30;
const FLIP_VY: f64 = 0.55;
const FLIP_SPIN: f64 = 60.0;
const JUMP_HOP: f64 = 0.42;
const TERRA: u32 = 0x8B5A2B;

/// Quanto a bola gira (graus) ao rolar `moved` blocos.
fn spin_step(moved: f64) -> f64 {
    (moved.max(0.0) / RADIUS).to_degrees().min(MAX_SPIN)
}

/// O eixo da bola para rolar na direção `travel`: o mais perto do atual, com o sentido do giro (+1 ou -1).
fn roll_axis(current: f64, travel: f64) -> (f64, f64) {
    if motion::wrap(travel - current).abs() <= 90.0 { (motion::wrap(travel), 1.0) } else { (motion::wrap(travel + 180.0), -1.0) }
}

/// A fase do passinho: avança com a distância; rápido demais, pula para o próximo passo inteiro.
fn gait(phase: f64, moved: f64) -> f64 {
    let step = moved.max(0.0) * GAIT_PER_BLOCK;
    let next = if step >= GAIT_FAST { ((phase / PI).floor() + 1.0) * PI + PI / 2.0 } else { phase + step };
    next % (2.0 * PI)
}

/// A queda de um quadro: [altura, velocidade vertical, impacto]. Subindo um degrau, dá um pulinho; a bola quica.
fn fall(y: f64, vy: f64, floor: f64, ball: bool, frames: f64) -> [f64; 3] {
    if y < floor - 1e-6 {
        let big = floor - y > 0.3;
        let pop = match (ball, big) {
            (true, true) => STEP_POP,
            (true, false) => STEP_POP * 0.5,
            (false, true) => STEP_HOP,
            (false, false) => 0.0,
        };
        return [floor, vy.max(pop), 0.0];
    }
    if y <= floor + 1e-6 && vy <= 0.0 {
        return [floor, 0.0, 0.0];
    }
    let v = vy - GRAVITY * frames;
    let h = y + v * frames;
    if h > floor {
        return [h, v, 0.0];
    }
    let impact = -v;
    [floor, if ball && impact > BOUNCE_MIN { impact * BOUNCE } else { 0.0 }, impact]
}

/// A bola chutada: anda com atrito, quica nas paredes e para depois de `max` blocos ou longe demais do dono.
struct Roll {
    x: f64,
    z: f64,
    vx: f64,
    vz: f64,
    traveled: f64,
    done: bool,
    max: f64,
}

impl Roll {
    fn new(x: f64, z: f64, yaw: f64, speed: f64, max: f64) -> Self {
        let r = yaw.to_radians();
        Self { x, z, vx: -r.sin() * speed, vz: r.cos() * speed, traveled: 0.0, done: false, max }
    }

    fn step(&mut self, wall: impl Fn(f64, f64) -> bool, ox: f64, oz: f64) -> bool {
        if self.done {
            return false;
        }
        let (mut nx, mut nz) = (self.x + self.vx, self.z);
        if wall(nx, nz) {
            self.vx = -self.vx * RESTITUTION;
            nx = self.x;
        }
        nz = self.z + self.vz;
        // Um canto conta as duas paredes.
        if wall(nx, nz) {
            self.vz = -self.vz * RESTITUTION;
            nz = self.z;
        }
        let (from, to) = ((self.x - ox).hypot(self.z - oz), (nx - ox).hypot(nz - oz));
        if to > MAX_FROM_OWNER && to > from {
            self.done = true;
            return false;
        }
        let mut d = (nx - self.x).hypot(nz - self.z);
        if self.traveled + d >= self.max {
            let k = if d > 1e-9 { (self.max - self.traveled) / d } else { 0.0 };
            nx = self.x + (nx - self.x) * k;
            nz = self.z + (nz - self.z) * k;
            d = self.max - self.traveled;
            self.done = true;
        }
        self.x = nx;
        self.z = nz;
        self.traveled += d;
        self.vx *= FRICTION;
        self.vz *= FRICTION;
        if self.vx.hypot(self.vz) < MIN_SPEED {
            self.done = true;
        }
        !self.done
    }
}

fn walk_speed(d: f64) -> f64 {
    (WALK_MIN + (d - 1.0) * 0.2).clamp(WALK_MIN, WALK_MAX)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Walk,
    Roll,
    Kick,
    Flip,
    Tuck,
    Rest,
}

pub struct Tatu {
    ball_bone: usize,
    body_bone: usize,
    head_bone: usize,
    ball_parts: Vec<usize>,
    body_parts: Vec<usize>,
    head_parts: Vec<usize>,
    shell_front: usize,
    shell_back: usize,
    tail: usize,
    legs: [usize; 4],
    shield: usize,
    nose: usize,
    ear_l: usize,
    ear_r: usize,
    eye_l: usize,
    eye_r: usize,
    mode: Mode,
    mode_at: i64,
    last_frame: i64,
    hide_until: i64,
    px: f64,
    py: f64,
    pz: f64,
    floor: f64,
    vy: f64,
    heading: f64,
    body_pitch: f64,
    body_roll: f64,
    ball_yaw: f64,
    spin: f64,
    curl: f64,
    stand: f64,
    sink: f64,
    gait: f64,
    leg_swing: f64,
    head_yaw: f64,
    head_pitch: f64,
    head_roll: f64,
    pawing: bool,
    eyes_shut: bool,
    ovx: f64,
    ovz: f64,
    last_a: Option<(f64, f64, i64)>,
    run_seen: i64,
    rest_ticks: i64,
    shake_pending: bool,
    run_back: bool,
    ear_left: bool,
    shake_at: i64,
    stand_until: i64,
    stuck_for: i64,
    sniff_at: i64,
    sniff_until: i64,
    blink_at: i64,
    blink_until: i64,
    ear_at: i64,
    ear_until: i64,
    stand_at: i64,
    kick: Option<Roll>,
    kick_done_at: i64,
    flip_spun: f64,
    landed_at: i64,
    snore_at: i64,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let partes_de = |osso: usize| (0..rig.parts()).filter(|&i| rig.model.parts[i].bone == osso).collect::<Vec<_>>();
    let (ball_bone, body_bone, head_bone) = (rig.bone("bola"), rig.bone("corpo"), rig.bone("cabeca"));
    Box::new(Tatu {
        ball_parts: partes_de(ball_bone),
        body_parts: partes_de(body_bone),
        head_parts: partes_de(head_bone),
        ball_bone,
        body_bone,
        head_bone,
        shell_front: rig.part("casco_frente"),
        shell_back: rig.part("casco_tras"),
        tail: rig.part("cauda"),
        legs: [rig.part("perna_fe"), rig.part("perna_fd"), rig.part("perna_te"), rig.part("perna_td")],
        shield: rig.part("escudo"),
        nose: rig.part("nariz"),
        ear_l: rig.part("orelha_e"),
        ear_r: rig.part("orelha_d"),
        eye_l: rig.part("olho_e"),
        eye_r: rig.part("olho_d"),
        mode: Mode::Walk,
        mode_at: 0,
        last_frame: -1,
        hide_until: -1,
        px: 0.0,
        py: 0.0,
        pz: 0.0,
        floor: 0.0,
        vy: 0.0,
        heading: 0.0,
        body_pitch: 0.0,
        body_roll: 0.0,
        ball_yaw: 0.0,
        spin: 0.0,
        curl: 0.0,
        stand: 0.0,
        sink: 1.0,
        gait: 0.0,
        leg_swing: 0.0,
        head_yaw: 0.0,
        head_pitch: 0.0,
        head_roll: 0.0,
        pawing: false,
        eyes_shut: false,
        ovx: 0.0,
        ovz: 0.0,
        last_a: None,
        run_seen: -1_000,
        rest_ticks: 0,
        shake_pending: false,
        run_back: false,
        ear_left: false,
        shake_at: -1_000,
        stand_until: -1,
        stuck_for: 0,
        sniff_at: 30 + b.sorteio.int(60) as i64,
        sniff_until: -1,
        blink_at: 40 + b.sorteio.int(80) as i64,
        blink_until: -1,
        ear_at: 60 + b.sorteio.int(120) as i64,
        ear_until: -1,
        stand_at: 400 + b.sorteio.int(400) as i64,
        kick: None,
        kick_done_at: -1,
        flip_spun: 0.0,
        landed_at: -1,
        snore_at: 0,
    })
}

impl Tatu {
    fn dust(&self, b: &mut Base, quantos: u32) {
        b.particle(Particula::Po, self.px, self.floor + 0.12, self.pz, quantos, 0.22, 0.08, 0.22, 0.0, TERRA);
    }

    fn start(&mut self, m: Mode, t: i64) {
        self.mode = m;
        self.mode_at = t;
        self.pawing = false;
        if m != Mode::Walk {
            self.stand_until = -1;
        }
        if m == Mode::Rest {
            self.snore_at = t + DIG_TICKS + 40;
        }
    }

    fn wake(&mut self, b: &mut Base, t: i64) {
        self.start(Mode::Walk, t);
        self.shake_pending = true;
        self.dust(b, 8);
    }

    /// O chão alcançável em (x, z) a partir de `from`, subindo no máximo `climb`; NaN quando é parede ou buraco.
    fn reach(&self, m: &Mundo, x: f64, z: f64, from: f64, climb: f64) -> f64 {
        let g = m.chao(x, from + climb + 0.05, z, 6.0);
        if g.is_nan() || g > from + climb + 1e-3 { f64::NAN } else { g }
    }

    /// Anda (dx, dz), deslizando por um eixo se o caminho reto está bloqueado; devolve o quanto andou.
    fn go(&mut self, m: &Mundo, dx: f64, dz: f64) -> f64 {
        let g = self.reach(m, self.px + dx, self.pz + dz, self.floor, CLIMB);
        if !g.is_nan() {
            self.px += dx;
            self.pz += dz;
            self.floor = g;
            return dx.hypot(dz);
        }
        if dx.abs() > 1e-4 {
            let g = self.reach(m, self.px + dx, self.pz, self.floor, CLIMB);
            if !g.is_nan() {
                self.px += dx;
                self.floor = g;
                return dx.abs();
            }
        }
        if dz.abs() > 1e-4 {
            let g = self.reach(m, self.px, self.pz + dz, self.floor, CLIMB);
            if !g.is_nan() {
                self.pz += dz;
                self.floor = g;
                return dz.abs();
            }
        }
        0.0
    }

    fn spin_along(&mut self, dx: f64, dz: f64) {
        let moved = dx.hypot(dz);
        if moved < 1e-4 {
            return;
        }
        let travel = motion::yaw_to(dx, dz);
        let (eixo, sentido) = roll_axis(self.ball_yaw, travel);
        self.ball_yaw = motion::turn_towards(self.ball_yaw, eixo, 45.0);
        self.spin = motion::wrap(self.spin + sentido * spin_step(moved));
        self.heading = motion::turn_towards(self.heading, travel, 45.0);
    }

    /// A bola parada assenta no esquadro mais próximo.
    fn settle_spin(&mut self, u: f64) {
        let flat = (self.spin / 90.0).round() * 90.0;
        self.spin = motion::wrap(motion::approach(self.spin, flat, 18.0 * u));
    }

    fn walk_to(&mut self, m: &Mundo, gx: f64, gz: f64, max: f64, u: f64) -> f64 {
        let st = motion::step(gx - self.px, gz - self.pz, max * u);
        if st == [0.0, 0.0] {
            return 0.0;
        }
        let (bx, bz) = (self.px, self.pz);
        let moved = self.go(m, st[0], st[1]);
        if moved > 1e-3 {
            self.heading = motion::turn_towards(self.heading, motion::yaw_to(self.px - bx, self.pz - bz), TURN * u);
        }
        moved
    }

    fn roll_to(&mut self, m: &Mundo, gx: f64, gz: f64, max: f64, u: f64) -> f64 {
        let st = motion::step(gx - self.px, gz - self.pz, max * u);
        if st == [0.0, 0.0] {
            return 0.0;
        }
        let (bx, bz) = (self.px, self.pz);
        let moved = self.go(m, st[0], st[1]);
        if moved > 1e-3 {
            self.spin_along(self.px - bx, self.pz - bz);
        }
        moved
    }

    fn walk_goal(&self, b: &Base) -> [f64; 2] {
        [b.ax + self.ovx * LEAD, b.az + self.ovz * LEAD]
    }

    fn track_owner(&mut self, b: &Base, t: i64) {
        if let Some((lx, lz, lt)) = self.last_a.filter(|a| t > a.2 && t - a.2 <= 20) {
            let (mut vx, mut vz) = ((b.ax - lx) / (t - lt) as f64, (b.az - lz) / (t - lt) as f64);
            if vx.hypot(vz) > 0.8 {
                vx = 0.0;
                vz = 0.0;
            }
            self.ovx = self.ovx * 0.4 + vx * 0.6;
            self.ovz = self.ovz * 0.4 + vz * 0.6;
        }
        self.last_a = Some((b.ax, b.az, t));
    }

    /// O que o dono está fazendo decide o modo: agachado vira bola; correndo, rola; parado muito tempo, cava e dorme.
    fn react(&mut self, b: &mut Base, t: i64) {
        if matches!(self.mode, Mode::Kick | Mode::Flip) {
            return;
        }
        if b.sneaking {
            if self.mode != Mode::Tuck {
                self.start(Mode::Tuck, t);
            }
            return;
        }
        if self.mode == Mode::Tuck {
            self.start(Mode::Walk, t);
            return;
        }
        if b.pet_speed >= RUN_PACE {
            self.run_seen = t;
            if self.mode != Mode::Roll {
                self.start(Mode::Roll, t);
            }
            return;
        }
        if self.mode == Mode::Roll {
            if t - self.run_seen > 10 {
                self.start(Mode::Walk, t);
            }
            return;
        }
        if self.mode == Mode::Rest {
            if self.rest_ticks < REST_AFTER {
                self.wake(b, t);
            }
            return;
        }
        if self.rest_ticks >= REST_AFTER && t - self.mode_at > 40 && self.curl <= 0.0 && self.stand <= 0.0 && !self.run_back && !self.shake_pending && t - self.shake_at > SHAKE_TICKS {
            let g = self.walk_goal(b);
            if (g[0] - self.px).hypot(g[1] - self.pz) < 0.8 {
                self.start(Mode::Rest, t);
            }
        }
    }

    fn idle(&mut self, b: &mut Base, t: i64, u: f64) {
        let want = motion::wrap(motion::yaw_to(b.ox - self.px, b.oz - self.pz) - self.heading);
        if want.abs() > 70.0 {
            self.heading = motion::turn_towards(self.heading, self.heading + want, 8.0 * u);
        }
        self.head_yaw = motion::approach(self.head_yaw, want.clamp(-55.0, 55.0), 9.0 * u);
        self.head_roll = motion::approach(self.head_roll, 0.0, 3.0 * u);
        if t >= self.sniff_at {
            self.sniff_until = t + 16;
            self.sniff_at = t + 60 + b.sorteio.int(90) as i64;
        }
        self.head_pitch = if t < self.sniff_until { if (t >> 1) & 1 == 0 { -7.0 } else { 5.0 } } else { motion::approach(self.head_pitch, 3.0, 3.0 * u) };
        if t >= self.stand_at {
            self.stand_at = t + 400 + b.sorteio.int(400) as i64;
            if b.chance(0.5) {
                self.stand_until = t + STAND_TICKS;
            }
        }
    }

    fn walk_frame(&mut self, b: &mut Base, m: &Mundo, t: i64, u: f64) {
        self.curl = motion::approach(self.curl, 0.0, UNCURL_RATE * u);
        self.sink = motion::approach(self.sink, 0.0, 0.2 * u);
        self.pawing = false;
        if self.shake_pending && self.curl <= 0.0 && self.sink < 0.3 {
            self.shake_pending = false;
            self.shake_at = t;
        }
        let sh = t - self.shake_at;
        if (0..SHAKE_TICKS).contains(&sh) {
            // Sacode a terra do focinho à cauda.
            let (fade, side) = (1.0 - sh as f64 / SHAKE_TICKS as f64, if (t >> 1) & 1 == 0 { 1.0 } else { -1.0 });
            self.body_roll = 14.0 * fade * side;
            self.head_yaw = -22.0 * fade * side;
            self.head_roll = 0.0;
            self.leg_swing = motion::approach(self.leg_swing, 0.0, 20.0);
            if t & 3 == 0 {
                b.particle(Particula::Po, self.px, self.py + 0.22, self.pz, 3, 0.18, 0.06, 0.18, 0.0, TERRA);
            }
            return;
        }
        // Ainda uma bola, ou ainda saindo do buraco.
        if self.curl > 0.35 || self.sink > 0.3 {
            self.leg_swing = 0.0;
            self.body_roll = 0.0;
            return;
        }
        let goal = self.walk_goal(b);
        let d = (goal[0] - self.px).hypot(goal[1] - self.pz);
        if t < self.stand_until && d < 2.5 {
            // Em pé nas patas de trás, farejando o ar; desce se o dono se afasta.
            self.stand = motion::approach(self.stand, 1.0, 0.25 * u);
            self.leg_swing = 0.0;
            self.body_roll = 0.0;
            let olha = motion::wrap(motion::yaw_to(b.ox - self.px, b.oz - self.pz) - self.heading).clamp(-55.0, 55.0);
            self.head_yaw = motion::approach(self.head_yaw, olha, 8.0 * u);
            self.head_pitch = if (t >> 1) & 1 == 0 { -10.0 } else { -4.0 };
            return;
        }
        if d >= 2.5 {
            self.stand_until = -1;
        }
        self.stand = motion::approach(self.stand, 0.0, 0.25 * u);
        if self.stand > 0.05 {
            self.leg_swing = 0.0;
            return;
        }
        if self.run_back && d < 0.6 {
            self.run_back = false;
        }
        let max = if self.run_back { RUN_BACK } else { walk_speed(d) };
        let moved = self.walk_to(m, goal[0], goal[1], max, u);
        self.stuck_for = if moved < 1e-3 && d > 2.5 { self.stuck_for + (2.0 * u).round() as i64 } else { 0 };
        if self.stuck_for >= 40 {
            self.stuck_for = 0;
            self.dust(b, 8);
            self.recomeca(b, m);
            return;
        }
        self.gait = gait(self.gait, moved);
        if moved > 0.015 {
            // Passinhos rápidos, o focinho farejando o chão.
            let (amp, sw) = ((16.0 + moved * 70.0).min(38.0), self.gait.sin());
            self.leg_swing = amp * sw;
            self.body_roll = 2.5 * sw * amp / 38.0;
            self.head_pitch = 9.0 + 6.0 * (t as f64 * PI / 4.0).sin();
            self.head_yaw = motion::approach(self.head_yaw, 0.0, 10.0 * u);
            self.head_roll = 0.0;
        } else {
            self.leg_swing = motion::approach(self.leg_swing, 0.0, 14.0 * u);
            self.body_roll = motion::approach(self.body_roll, 0.0, 3.0 * u);
            self.idle(b, t, u);
        }
    }

    fn roll_frame(&mut self, b: &mut Base, m: &Mundo, u: f64) {
        self.curl = motion::approach(self.curl, 1.0, CURL_RATE * u);
        let goal = self.walk_goal(b);
        let d = (goal[0] - self.px).hypot(goal[1] - self.pz);
        let max = ROLL_MAX.min(0.2 + d * 0.35) * if self.curl < 0.6 { 0.4 } else { 1.0 };
        let moved = self.roll_to(m, goal[0], goal[1], max, u);
        if moved < 1e-3 {
            self.settle_spin(u);
        }
        self.stuck_for = if moved < 1e-3 && d > 2.5 { self.stuck_for + (2.0 * u).round() as i64 } else { 0 };
        if self.stuck_for >= 40 {
            self.stuck_for = 0;
            self.dust(b, 8);
            self.recomeca(b, m);
        }
    }

    /// A bola chutada: rola com atrito e quica nas paredes; quando para, espera um instante e volta correndo.
    fn kick_frame(&mut self, b: &mut Base, m: &Mundo, t: i64, u: f64) {
        self.curl = motion::approach(self.curl, 1.0, CURL_FAST * u);
        let Some(mut roll) = self.kick.take() else {
            self.start(Mode::Walk, t);
            return;
        };
        if !roll.done {
            let (floor, antes) = (self.floor, (roll.x, roll.z));
            let andou = roll.step(|x, z| self.reach(m, x, z, floor, CLIMB).is_nan(), b.ox, b.oz);
            let g = self.reach(m, roll.x, roll.z, self.floor, CLIMB);
            if !g.is_nan() {
                self.floor = g;
            }
            self.px = roll.x;
            self.pz = roll.z;
            self.spin_along(roll.x - antes.0, roll.z - antes.1);
            if !andou {
                self.kick_done_at = t;
            }
            self.kick = Some(roll);
            return;
        }
        self.settle_spin(u);
        if t - self.kick_done_at >= KICK_REST {
            b.relocate(m, self.px, self.pz);
            self.run_back = true;
            self.start(Mode::Walk, t);
        } else {
            self.kick = Some(roll);
        }
    }

    fn flip_frame(&mut self, t: i64, u: f64) {
        self.curl = motion::approach(self.curl, 1.0, CURL_FAST * u);
        let air = self.py > self.floor + 0.01 || self.vy > 0.0;
        if air && self.flip_spun < 360.0 {
            // Uma cambalhota para a frente no ar.
            let d = (FLIP_SPIN * u).min(360.0 - self.flip_spun);
            self.spin = motion::wrap(self.spin + d);
            self.flip_spun += d;
        } else if !air {
            self.settle_spin(u);
            if self.landed_at < 0 {
                self.landed_at = t;
            }
        }
        if self.landed_at >= 0 && t - self.landed_at >= 6 {
            self.start(Mode::Walk, t);
        }
    }

    fn tuck_frame(&mut self, b: &Base, m: &Mundo, u: f64) {
        self.curl = motion::approach(self.curl, 1.0, CURL_RATE * u);
        let moved = if self.curl > 0.6 { self.roll_to(m, b.ax, b.az, TUCK_MAX, u) } else { 0.0 };
        if moved < 1e-3 && self.curl >= 1.0 {
            self.settle_spin(u);
        }
    }

    fn rest_frame(&mut self, b: &mut Base, t: i64, u: f64) {
        let e = t - self.mode_at;
        self.curl = motion::approach(self.curl, 0.0, UNCURL_RATE * u);
        self.head_yaw = motion::approach(self.head_yaw, 0.0, 8.0 * u);
        self.head_roll = 0.0;
        self.leg_swing = 0.0;
        self.body_roll = motion::approach(self.body_roll, 0.0, 4.0 * u);
        if e < DIG_TICKS {
            // Cavando: as patas da frente tiram a terra, focinho para baixo.
            self.pawing = true;
            self.head_pitch = motion::approach(self.head_pitch, 26.0, 8.0 * u);
            self.body_pitch = motion::approach(self.body_pitch, 6.0, 3.0 * u);
            if t & 3 == 0 {
                let f = motion::local(self.heading, 0.0, 0.0, 0.0, 0.2);
                b.particle(Particula::Po, self.px + f[0], self.floor + 0.1, self.pz + f[2], 3, 0.1, 0.05, 0.1, 0.0, TERRA);
            }
            return;
        }
        self.pawing = false;
        self.body_pitch = motion::approach(self.body_pitch, 0.0, 2.0 * u);
        self.head_pitch = motion::approach(self.head_pitch, 0.0, 4.0 * u);
        self.sink = motion::approach(self.sink, 1.0, 0.1 * u);
        if self.sink >= 1.0 && t >= self.snore_at {
            self.snore_at = t + 160;
            b.emote("zZz", 0xA8C8FF, 40, 0.32);
        }
    }

    fn face(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        let mut shut = self.sink > 0.6 || t < self.blink_until;
        if t >= self.blink_at {
            self.blink_at = t + 60 + b.sorteio.int(100) as i64;
            self.blink_until = t + 4;
            shut = true;
        }
        if shut != self.eyes_shut {
            self.eyes_shut = shut;
            rig.visual(self.eye_l, if shut { SHUT_EYE } else { OPEN_EYE });
            rig.visual(self.eye_r, if shut { SHUT_EYE } else { OPEN_EYE });
        }
        if t >= self.ear_at {
            self.ear_at = t + 80 + b.sorteio.int(160) as i64;
            self.ear_until = t + 6;
            self.ear_left = b.chance(0.5);
        }
        let flick = t < self.ear_until;
        rig.turn(self.ear_l, 0.0, 0.0, if flick && self.ear_left { -22.0 } else { 0.0 }).turn(self.ear_r, 0.0, 0.0, if flick && !self.ear_left { 22.0 } else { 0.0 });
        let sniff = t < self.sniff_until || t < self.stand_until;
        rig.shift(self.nose, 0.0, 0.0, if sniff && (t >> 1) & 1 == 0 { 0.012 } else { 0.0 });
    }

    fn pose(&mut self, rig: &mut Rig, t: i64) {
        let blank = t < self.hide_until;
        let k = motion::smooth(self.curl);
        let s = 1.0 - 0.8 * k;
        rig.pose(self.ball_bone, self.px, self.py + BALL_UP, self.pz, self.ball_yaw, 0.0);
        let ball_out = self.curl > 0.001 && !blank;
        let grow = 0.45 + 0.55 * k;
        for &i in &self.ball_parts {
            rig.hide(i, !ball_out);
            if ball_out {
                rig.stretch(i, grow).turn(i, self.spin, 0.0, 0.0);
            }
        }
        // O corpo: some quando a bola fecha; no buraco, só a carapaça aparece.
        let body_out = self.curl < 1.0 && !blank;
        let (rest, st) = (motion::smooth(self.sink), motion::smooth(self.stand));
        let (yaw, pitch) = (self.heading, self.body_pitch - STAND_PITCH * st);
        let (mut x, mut y, mut z) = (self.px, self.py + (1.0 - s) * BALL_UP - SINK * rest, self.pz);
        if st > 0.0 {
            // Em pé nas patas de trás: gira em torno dos pés traseiros, que ficam no chão.
            let (level, tilted) = (motion::local(yaw, 0.0, 0.0, 0.0, -HIND), motion::local(yaw, pitch, 0.0, 0.0, -HIND));
            x += level[0] - tilted[0];
            y += level[1] - tilted[1];
            z += level[2] - tilted[2];
        }
        rig.pose(self.body_bone, x, y, z, yaw, pitch).roll(self.body_bone, self.body_roll * (1.0 - k)).scale(self.body_bone, s);
        let paw = if self.pawing { if (t >> 1) & 1 == 0 { 42.0 } else { -30.0 } } else { 0.0 };
        let (fold, splay, front, hind, sw) = (70.0 * k, 50.0 * rest, -25.0 * st, STAND_PITCH * st, self.leg_swing);
        rig.turn(self.legs[0], sw - fold + front + paw, 0.0, splay).turn(self.legs[1], -sw - fold + front - paw, 0.0, -splay);
        rig.turn(self.legs[2], -sw + fold + hind, 0.0, splay).turn(self.legs[3], sw + fold + hind, 0.0, -splay);
        // A cauda balança contra os quadris, passo a passo.
        rig.turn(self.tail, 55.0 * k + 30.0 * st, -0.35 * sw * (1.0 - k), 0.0);
        rig.turn(self.shell_front, 22.0 * k, 0.0, 0.0).turn(self.shell_back, -22.0 * k, 0.0, 0.0);
        let low = self.sink > 0.55;
        for &i in &self.body_parts {
            rig.hide(i, !body_out || low && (i == self.tail || self.legs.contains(&i)));
        }
        // A cabeça: no pescoço do corpo, dobrada para dentro conforme a bola fecha.
        let head_out = self.curl < 1.0 && !blank;
        let neck = rig.world(self.body_bone, 0.0, s * NECK_UP - HEAD_SINK * rest, s * NECK_FWD - 0.02 * rest);
        let hyaw = self.heading + self.head_yaw * (1.0 - k);
        let hpitch = self.head_pitch * (1.0 - k) + TUCK_PITCH * k + REST_PITCH * rest - 0.7 * STAND_PITCH * st + 0.5 * self.body_pitch;
        rig.pose(self.head_bone, neck[0], neck[1], neck[2], hyaw, hpitch).roll(self.head_bone, self.head_roll * (1.0 - k)).scale(self.head_bone, s);
        let low = self.sink > 0.75;
        for &i in &self.head_parts {
            rig.hide(i, !head_out || low && i != self.shield);
        }
    }

    /// Volta para o ponto de parada saindo de um buraco (na chegada e quando fica preso).
    fn recomeca(&mut self, b: &mut Base, m: &Mundo) {
        let f = (0..4).map(|i| m.chao(b.ax, b.ay + 1.1 - 6.0 * i as f64, b.az, 6.0)).find(|g| !g.is_nan()).filter(|f| *f <= b.ay + 1.1).unwrap_or(b.ay);
        self.px = b.ax;
        self.pz = b.az;
        self.floor = f;
        self.py = f;
        self.vy = 0.0;
        self.heading = motion::yaw_to(b.ox - self.px, b.oz - self.pz);
        self.ball_yaw = self.heading;
        self.spin = 0.0;
        self.mode = Mode::Walk;
        self.mode_at = b.age;
        self.curl = 0.0;
        self.stand = 0.0;
        self.sink = 1.0;
        self.body_pitch = 0.0;
        self.body_roll = 0.0;
        self.head_yaw = 0.0;
        self.head_pitch = 0.0;
        self.head_roll = 0.0;
        self.leg_swing = 0.0;
        self.pawing = false;
        self.kick = None;
        self.shake_pending = false;
        self.run_back = false;
        self.stand_until = -1;
        self.stuck_for = 0;
        self.hide_until = if b.age > 0 { b.age + 1 } else { -1 };
    }
}

impl Especie for Tatu {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        self.recomeca(b, m);
        self.pose(rig, b.age);
        if b.age > 0 {
            self.dust(b, 8);
        }
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let u = if self.last_frame < 0 { 1.0 } else { ((t - self.last_frame) as f64 / ATUALIZA_A_CADA as f64).clamp(1.0, 5.0) };
        self.last_frame = t;
        self.rest_ticks = if b.pet_walking || b.sneaking { 0 } else { self.rest_ticks + (ATUALIZA_A_CADA as f64 * u).round() as i64 };
        self.track_owner(b, t);
        self.react(b, t);
        if self.mode != Mode::Walk {
            self.stand = motion::approach(self.stand, 0.0, 0.34 * u);
        }
        if self.mode != Mode::Walk && self.mode != Mode::Rest {
            self.sink = motion::approach(self.sink, 0.0, 0.25 * u);
        }
        match self.mode {
            Mode::Walk => self.walk_frame(b, m, t, u),
            Mode::Roll => self.roll_frame(b, m, u),
            Mode::Kick => self.kick_frame(b, m, t, u),
            Mode::Flip => self.flip_frame(t, u),
            Mode::Tuck => self.tuck_frame(b, m, u),
            Mode::Rest => self.rest_frame(b, t, u),
        }
        let f = fall(self.py, self.vy, self.floor, self.curl > 0.5, u);
        self.py = f[0];
        self.vy = f[1];
        if self.mode == Mode::Walk {
            self.body_pitch = if self.py > self.floor + 0.01 { (-self.vy * 40.0).clamp(-15.0, 15.0) } else { motion::approach(self.body_pitch, 0.0, 4.0 * u) };
        }
        if matches!(self.mode, Mode::Walk | Mode::Rest) {
            self.ball_yaw = self.heading;
        }
        self.face(b, rig, t);
        self.pose(rig, t);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.dust(b, 10);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if matches!(self.mode, Mode::Kick | Mode::Flip) || !b.cool("tatu.pulo", JUMP_COOLDOWN) {
            return;
        }
        if self.mode == Mode::Roll {
            // Rolando: um pulinho.
            if self.py <= self.floor + 0.01 {
                self.vy = self.vy.max(JUMP_HOP);
            }
            return;
        }
        self.start(Mode::Flip, b.age);
        self.vy = self.vy.max(FLIP_VY);
        self.flip_spun = 0.0;
        self.landed_at = -1;
        self.stand = 0.0;
        self.ball_yaw = self.heading;
    }

    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        let t = b.age;
        if left {
            // "Chute a bola": rola para onde o dono olha.
            if b.cool("tatu.chute", KICK_COOLDOWN) {
                self.start(Mode::Kick, t);
                self.kick = Some(Roll::new(self.px, self.pz, b.oyaw, KICK_SPEED, MAX_ROLL));
                self.kick_done_at = -1;
                self.vy = self.vy.max(KICK_POP);
                self.ball_yaw = b.oyaw;
                self.dust(b, 6);
            }
            return;
        }
        if !b.cool("tatu.carinho", CUDDLE_COOLDOWN) {
            return;
        }
        b.emote("♥", 0xFF6B8B, 30, 0.55);
        if self.mode == Mode::Rest {
            self.wake(b, t);
        }
        if self.mode == Mode::Walk {
            self.stand_until = t + STAND_TICKS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bola_gira_com_a_distancia_e_tem_teto() {
        assert_eq!(spin_step(0.0), 0.0);
        assert!((spin_step(RADIUS) - 57.29577951308232).abs() < 1e-9);
        assert_eq!(spin_step(10.0), MAX_SPIN);
    }

    #[test]
    fn eixo_da_bola_escolhe_o_lado_mais_perto() {
        assert_eq!(roll_axis(0.0, 30.0), (30.0, 1.0));
        assert_eq!(roll_axis(0.0, 170.0), (-10.0, -1.0));
    }

    #[test]
    fn queda_quica_a_bola_e_assenta_o_bicho() {
        // No chão e parado: fica.
        assert_eq!(fall(64.0, 0.0, 64.0, false, 1.0), [64.0, 0.0, 0.0]);
        // Degrau acima: sobe com um pulinho.
        let sobe = fall(64.0, 0.0, 65.0, true, 1.0);
        assert_eq!((sobe[0], sobe[1]), (65.0, STEP_POP));
        // Caindo com força: a bola quica, o bicho não.
        let bola = fall(64.1, -0.6, 64.0, true, 1.0);
        assert!(bola[0] == 64.0 && bola[1] > 0.0 && bola[2] > 0.5);
        assert_eq!(fall(64.1, -0.6, 64.0, false, 1.0)[1], 0.0);
    }

    #[test]
    fn chute_quica_na_parede_e_para() {
        // Uma parede em x >= 2: a bola chutada para +x volta.
        let mut r = Roll::new(0.0, 0.0, -90.0, KICK_SPEED, MAX_ROLL);
        let mut voltou = false;
        for _ in 0..200 {
            if !r.step(|x, _| x >= 2.0, 0.0, 0.0) {
                break;
            }
            voltou |= r.vx < 0.0;
        }
        assert!(voltou, "a bola não quicou");
        assert!(r.done && r.x < 2.0);
        assert!(r.traveled <= MAX_ROLL + 1e-9);
    }

    #[test]
    fn passo_rapido_demais_pula_para_o_proximo() {
        assert!((gait(0.0, 0.01) - 0.13).abs() < 1e-9);
        let rapido = gait(0.2, 1.0);
        assert!((rapido - 1.5 * PI).abs() < 1e-9, "{rapido}");
    }
}
