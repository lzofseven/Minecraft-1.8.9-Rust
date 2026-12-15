//! Raposa das Nove Caudas: uma raposa espiritual cor de marfim com nove caudas e dois fogos-fátuos azuis. Trota
//! até o dono, senta quando ele para e dorme enrolada nas caudas. Pular: ela salta em arco por cima do dono;
//! agachar: as nove caudas se abrem em leque; clique: carinho (abana as caudas); clique esquerdo: ela some e
//! reaparece atrás de você.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::{PI, TAU};

const SCALE: f64 = 0.6;
const NECK_UP: f64 = 0.64 * SCALE;
const NECK_FWD: f64 = 0.36 * SCALE;
const TAIL_UP: f64 = 0.58 * SCALE;
const TAIL_BACK: f64 = -0.40 * SCALE;
const TAILS: usize = 9;
const STEP: f64 = 0.5;
const STEP_SPRINT: f64 = 0.75;
const RUN_PACE: f64 = 0.26;
const LAND_MAX: f64 = 2.6;
const LAND_MIN: f64 = 1.2;
const STRIDE: f64 = 0.55;
const LEG_SWING: f64 = 25.0;
const FULL_TROT: f64 = 0.12;
const KNEE_BEND: f64 = 38.0;
const PAW_FOLLOW: f64 = 0.4;
const PAW_FLICK: f64 = 30.0;
const HIND_THIGH: f64 = -8.0;
const HIND_SHIN: f64 = 14.0;
const SIT_AFTER: i64 = 20;
const CURL_AFTER: i64 = 240;
const SIT_PITCH: f64 = 25.0;
const SIT_DROP: f64 = 0.04;
const SIT_HIND: f64 = -75.0;
const SIT_HIND_SHIN: f64 = 25.0;
const CURL_DROP: f64 = 0.15;
const CURL_FRONT: f64 = -80.0;
const CURL_HIND: f64 = 80.0;
const WALK_SPREAD: f64 = 9.0;
const WALK_LEAN: f64 = 50.0;
const SIT_SPREAD: f64 = 14.0;
const SIT_LEAN: f64 = 82.0;
const FAN_SPREAD: f64 = 20.0;
const FAN_LEAN: f64 = 15.0;
const LEAP_SPREAD: f64 = 4.0;
const LEAP_LEAN: f64 = 80.0;
const CURL_FROM: f64 = 30.0;
const CURL_STEP: f64 = 17.0;
const CURL_LEAN: f64 = 85.0;
const CURL_TIP: f64 = 22.0;
const TIP_LAG: f64 = 1.1;
const TIP_BEND: f64 = 16.0;
const TIP_DRAG: f64 = 14.0;
const SIT_TIP_BEND: f64 = -10.0;
const FAN_TIP_BEND: f64 = 6.0;
const LEAP_TIP_BEND: f64 = 10.0;
const TIP_SPREAD: f64 = 0.25;
const TIP_EASE: f64 = 0.35;
const JUMP_COOLDOWN: i64 = 40;
const TRICK_COOLDOWN: i64 = 160;
const PET_COOLDOWN: i64 = 40;
const FAN_COOLDOWN: i64 = 20;
const LEAP_TICKS: i64 = 16;
const LEAP_HEIGHT: f64 = 2.2;
const TRICK_MOVE: i64 = 4;
const TRICK_SHOW: i64 = 6;
const TRICK_HIDE: i64 = 36;
const TRICK_BACK: i64 = 42;
const TRICK_TICKS: i64 = 44;
const TRICK_BEHIND: f64 = 0.9;
const WISP_RADIUS: f64 = 0.7;
const WISP_SPEED: f64 = 6.0;
const WISP_FAST: f64 = 24.0;
const WISP_HALO: u32 = 0x7FE8FF;
const BLINK_COOLDOWN: i64 = 50;
const BLINK_TICKS: i64 = 4;
const WISP_REST_UP: f64 = 0.14;
const WAG_TICKS: i64 = 24;
const LEGS: [&str; 4] = ["fe", "fd", "te", "td"];

/// Os giros (rx, ry) que apontam uma cauda: `fan` graus para o lado e `lean` graus deitada para trás.
fn aim(fan: f64, lean: f64) -> [f64; 2] {
    let (b, e) = (fan.to_radians(), lean.to_radians());
    let (dx, dy, dz) = (b.sin(), b.cos() * e.cos(), -b.cos() * e.sin());
    [dy.clamp(-1.0, 1.0).asin().to_degrees(), (-dx).atan2(-dz).to_degrees()]
}

/// O balanço das quatro pernas (trote: diagonais juntas).
fn gait(phase: f64, swing: f64) -> [f64; 4] {
    let a = LEG_SWING * swing * phase.sin();
    [a, -a, -a, a]
}

fn knee_bend(phase: f64, swing: f64) -> [f64; 4] {
    let c = phase.cos();
    let (a, b) = (KNEE_BEND * swing * (-c).max(0.0), KNEE_BEND * swing * c.max(0.0));
    [a, b, b, a]
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// Os giros de coxa, canela e pata de uma perna: andando, sentada (`sit`) e enrolada (`curl`).
fn leg_turns(leg: usize, swing: f64, bend: f64, sit: f64, curl: f64) -> [f64; 3] {
    let front = leg < 2;
    let thigh = swing + if front { 0.0 } else { HIND_THIGH };
    let shin = swing + bend + if front { 0.0 } else { HIND_SHIN };
    let paw = shin * PAW_FOLLOW + PAW_FLICK * bend / KNEE_BEND;
    let walk = [thigh, shin, paw];
    let sitting = if front { [SIT_PITCH, SIT_PITCH, SIT_PITCH] } else { [SIT_HIND, SIT_HIND_SHIN, SIT_PITCH] };
    let curled = if front { [CURL_FRONT, CURL_FRONT, 0.0] } else { [CURL_HIND, CURL_HIND, 0.0] };
    std::array::from_fn(|i| lerp(lerp(walk[i], sitting[i], sit), curled[i], curl))
}

fn leap_turns(leg: usize) -> [f64; 3] {
    if leg < 2 { [-50.0, -10.0, 10.0] } else { [50.0, 20.0, 0.0] }
}

/// Um ponto girado em torno de um pivô por (rx, ry), como o `turn` do esqueleto (Y depois X).
fn turn_point(point: [f64; 3], pivot: [f64; 3], rx: f64, ry: f64) -> [f64; 3] {
    let (x, y, z) = (point[0] - pivot[0], point[1] - pivot[1], point[2] - pivot[2]);
    let (s, c) = rx.to_radians().sin_cos();
    let (y1, z1) = (y * c - z * s, y * s + z * c);
    let (sb, cb) = ry.to_radians().sin_cos();
    [x * cb + z1 * sb + pivot[0], y1 + pivot[1], -x * sb + z1 * cb + pivot[2]]
}

/// O arco do salto: de um ponto a outro com `height` no meio.
fn leap(k: f64, from: [f64; 3], to: [f64; 3], height: f64) -> [f64; 3] {
    let c = k.clamp(0.0, 1.0);
    [from[0] + (to[0] - from[0]) * c, from[1] + (to[1] - from[1]) * c + height * (PI * c).sin(), from[2] + (to[2] - from[2]) * c]
}

/// Um ponto do corpo (esquerda, cima, frente) levado ao mundo com yaw, pitch, roll e escala.
fn body_point(yaw: f64, pitch: f64, roll: f64, scale: f64, left: f64, up: f64, fwd: f64) -> [f64; 3] {
    let (s, c) = roll.to_radians().sin_cos();
    let (l, u) = (left * scale, up * scale);
    motion::local(yaw, pitch, l * c - u * s, l * s + u * c, fwd * scale)
}

fn toward(value: f64, goal: f64, rate: f64) -> f64 {
    let d = goal - value;
    if d.abs() < 0.01 { goal } else { value + d * rate }
}

fn toward_angle(value: f64, goal: f64, rate: f64) -> f64 {
    let d = motion::wrap(goal - value);
    if d.abs() < 0.1 { motion::wrap(goal) } else { motion::wrap(value + d * rate) }
}

fn flicker(t: i64, i: usize, curl: f64) -> [f64; 2] {
    let (k, speed) = (1.0 - 0.3 * curl, 1.0 - 0.5 * curl);
    let t = t as f64;
    [k * (1.0 + 0.1 * (t * 0.9 * speed + i as f64).sin()), k * (1.0 + 0.18 * (t * 1.3 * speed + i as f64 * 2.0).sin())]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Trot,
    Leap,
    Trick,
}

pub struct Raposa {
    bone_body: usize,
    bone_head: usize,
    bone_tails: usize,
    wisp_bones: [usize; 2],
    wisp_parts: [usize; 2],
    thighs: [usize; 4],
    shins: [usize; 4],
    paws: [usize; 4],
    hips: [[f64; 3]; 4],
    knees: [[f64; 3]; 4],
    ankles: [[f64; 3]; 4],
    tails: [usize; TAILS],
    tips: [usize; TAILS],
    tail_root: [f64; 3],
    tip_joint: [f64; 3],
    eyes: [usize; 2],
    glints: [usize; 2],
    ears: [usize; 6],
    mode: Mode,
    since: i64,
    prev_frame: i64,
    frame: i64,
    frame_gap: i64,
    x: f64,
    y: f64,
    z: f64,
    last: [f64; 3],
    yaw: f64,
    pitch: f64,
    roll: f64,
    side: f64,
    size: f64,
    rest_ticks: i64,
    gait: f64,
    swing: f64,
    sit: f64,
    curl: f64,
    fan: f64,
    head_yaw: f64,
    head_pitch: f64,
    wisp_angle: f64,
    ear_flick: f64,
    tip_fan: [f64; TAILS],
    tip_lean: [f64; TAILS],
    blink_until: i64,
    wisp: [[f64; 3]; 2],
    placed: bool,
    hidden: bool,
    wisps_set: bool,
    arrived_at: i64,
    wag_until: i64,
    from: [f64; 3],
    to_x: f64,
    to_z: f64,
    to_side: f64,
}

pub fn novo(_b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let pivot = |p: usize| rig.model.parts[p].pivot;
    let thighs: [usize; 4] = std::array::from_fn(|k| rig.part(&format!("coxa_{}", LEGS[k])));
    let shins: [usize; 4] = std::array::from_fn(|k| rig.part(&format!("canela_{}", LEGS[k])));
    let paws: [usize; 4] = std::array::from_fn(|k| rig.part(&format!("pata_{}", LEGS[k])));
    let tails: [usize; TAILS] = std::array::from_fn(|i| rig.part(&format!("cauda{}", i + 1)));
    let tips: [usize; TAILS] = std::array::from_fn(|i| rig.part(&format!("pluma{}", i + 1)));
    Box::new(Raposa {
        bone_body: rig.bone("corpo"),
        bone_head: rig.bone("cabeca"),
        bone_tails: rig.bone("caudas"),
        wisp_bones: [rig.bone("fogo1"), rig.bone("fogo2")],
        wisp_parts: [rig.part("fogo1"), rig.part("fogo2")],
        hips: thighs.map(pivot),
        knees: shins.map(pivot),
        ankles: paws.map(pivot),
        thighs,
        shins,
        paws,
        tail_root: pivot(tails[0]),
        tip_joint: pivot(tips[0]),
        tails,
        tips,
        eyes: [rig.part("olho_e"), rig.part("olho_d")],
        glints: [rig.part("brilho_e"), rig.part("brilho_d")],
        ears: [rig.part("orelha_e"), rig.part("interior_e"), rig.part("ponta_e"), rig.part("orelha_d"), rig.part("interior_d"), rig.part("ponta_d")],
        mode: Mode::Trot,
        since: 0,
        prev_frame: -1,
        frame: -1,
        frame_gap: ATUALIZA_A_CADA,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        last: [0.0; 3],
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        side: 1.0,
        size: 1.0,
        rest_ticks: 0,
        gait: 0.0,
        swing: 0.0,
        sit: 0.0,
        curl: 0.0,
        fan: 0.0,
        head_yaw: 0.0,
        head_pitch: 0.0,
        wisp_angle: 0.0,
        ear_flick: 0.0,
        tip_fan: [f64::NAN; TAILS],
        tip_lean: [f64::NAN; TAILS],
        blink_until: -1000,
        wisp: [[0.0; 3]; 2],
        placed: false,
        hidden: false,
        wisps_set: false,
        arrived_at: 0,
        wag_until: -1000,
        from: [0.0; 3],
        to_x: 0.0,
        to_z: 0.0,
        to_side: 1.0,
    })
}

impl Raposa {
    fn puff(&self, b: &mut Base) {
        b.particle(Particula::Nuvem, self.x, self.y + 0.3, self.z, 4, 0.15, 0.15, 0.15, 0.01, 0);
        b.particle(Particula::Po, self.x, self.y + 0.3, self.z, 8, 0.25, 0.25, 0.25, 0.0, WISP_HALO);
    }

    fn show_all(&mut self, rig: &mut Rig) {
        self.hidden = false;
        for i in 0..rig.parts() {
            rig.hide(i, false);
        }
    }

    fn vanish(&mut self, b: &mut Base, rig: &mut Rig) {
        self.puff(b);
        self.hidden = true;
        for i in 0..rig.parts() {
            rig.hide(i, true);
        }
        self.wisps_set = false;
    }

    fn appear(&mut self, b: &mut Base, rig: &mut Rig) {
        self.show_all(rig);
        self.puff(b);
        self.wisps_set = false;
    }

    /// Passou pela marca `mark` (ticks desde `since`) entre a pose anterior e esta.
    fn at(&self, t: i64, mark: i64) -> bool {
        self.prev_frame - self.since < mark && t - self.since >= mark
    }

    fn settle_on_ground(&mut self, b: &Base, m: &Mundo) {
        let g = b.ground(m, self.x, self.y.max(b.ay) + 1.2, self.z, b.ay);
        self.y = if (g - self.y).abs() > 1.5 { g } else { motion::approach(self.y, g, 0.3) };
    }

    fn trot(&mut self, b: &mut Base, m: &Mundo) {
        let st = motion::step(b.ax - self.x, b.az - self.z, if b.pet_speed > RUN_PACE { STEP_SPRINT } else { STEP });
        self.x += st[0];
        self.z += st[1];
        let moved = st[0].hypot(st[1]);
        self.settle_on_ground(b, m);
        let gap = self.frame_gap as f64;
        self.yaw = if moved > 0.01 { motion::turn_towards(self.yaw, motion::yaw_to(st[0], st[1]), 16.0 * gap) } else { motion::turn_towards(self.yaw, b.ayaw, 3.0 * gap) };
        self.rest_ticks = if moved < 0.01 && !b.pet_walking { self.rest_ticks + self.frame_gap } else { 0 };
        let still = self.rest_ticks >= SIT_AFTER;
        let lying = still && self.rest_ticks >= CURL_AFTER && !b.sneaking;
        self.sit = toward(self.sit, if still { 1.0 } else { 0.0 }, 0.25);
        self.curl = toward(self.curl, if lying { 1.0 } else { 0.0 }, 0.12);
        if lying && b.chance(0.01) && b.cool("sonho", 200) {
            b.emote("zZz", 0x9DB7FF, 40, 0.55);
        }
    }

    fn start_leap(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        self.mode = Mode::Leap;
        self.since = t;
        self.from = [self.x, self.y, self.z];
        self.to_side = -self.side;
        self.to_x = self.x;
        self.to_z = self.z;
        // Por cima do dono: aterrissa do outro lado dele, se couber.
        let (dx, dz) = (b.ox - self.x, b.oz - self.z);
        let d = dx.hypot(dz);
        if d > 1e-3 {
            let r = d.clamp(LAND_MIN, LAND_MAX);
            let (lx, lz) = (b.ox + dx / d * r, b.oz + dz / d * r);
            if !b.floor_at(m, lx, lz, self.y).is_nan() {
                self.to_x = lx;
                self.to_z = lz;
            }
        }
        self.sit = 0.0;
        self.curl = 0.0;
        b.particle(Particula::Po, self.x, self.y + 0.1, self.z, 4, 0.15, 0.15, 0.15, 0.0, WISP_HALO);
    }

    fn leaping(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        let to_y = b.ground(m, self.to_x, b.ay + 1.5, self.to_z, b.ay);
        let p = leap(s as f64 / LEAP_TICKS as f64, self.from, [self.to_x, to_y, self.to_z], LEAP_HEIGHT);
        self.x = p[0];
        self.y = p[1];
        self.z = p[2];
        self.yaw = motion::turn_towards(self.yaw, motion::yaw_to(self.to_x - self.from[0], self.to_z - self.from[2]), 30.0 * self.frame_gap as f64);
        b.particle(Particula::Po, self.x, self.y + 0.25, self.z, 2, 0.08, 0.08, 0.08, 0.0, WISP_HALO);
        if s < LEAP_TICKS {
            return;
        }
        self.side = self.to_side;
        // Ela fica onde aterrissou: esse é o lugar dela agora.
        b.relocate(m, self.to_x, self.to_z);
        self.mode = Mode::Trot;
        self.since = t;
        b.particle(Particula::Po, self.x, self.y + 0.05, self.z, 5, 0.2, 0.2, 0.2, 0.0, WISP_HALO);
    }

    fn open_fan(&mut self, b: &mut Base) {
        if !b.cool("leque", FAN_COOLDOWN) {
            return;
        }
        b.emote("✿", 0x9FF5FF, 30, 0.7);
        b.particle(Particula::Po, self.x, self.y + 0.5, self.z, 6, 0.25, 0.25, 0.25, 0.0, WISP_HALO);
    }

    /// O truque: some, reaparece atrás do dono, espera um pouco e volta para o lugar dela.
    fn trick(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let s = t - self.since;
        if self.at(t, TRICK_MOVE) {
            let spot = motion::beside(b.ox, b.oz, b.oyaw, 0.0, TRICK_BEHIND);
            self.x = spot[0];
            self.z = spot[1];
            self.y = b.ground(m, self.x, b.oy + 1.5, self.z, b.oy);
            self.last = [self.x, self.y, self.z];
            self.yaw = motion::yaw_to(b.ox - self.x, b.oz - self.z);
            self.head_yaw = self.yaw;
        }
        if self.at(t, TRICK_SHOW) {
            self.appear(b, rig);
            b.emote("hehe", 0x9FF5FF, 30, 0.7);
        }
        if (TRICK_SHOW..TRICK_HIDE).contains(&s) {
            self.yaw = motion::turn_towards(self.yaw, motion::yaw_to(b.ox - self.x, b.oz - self.z), 10.0 * self.frame_gap as f64);
            self.wag_until = self.wag_until.max(b.age + 2);
        }
        if self.at(t, TRICK_HIDE) && !self.hidden {
            self.vanish(b, rig);
        }
        if self.at(t, TRICK_BACK) {
            self.x = b.ax;
            self.z = b.az;
            self.y = b.ground(m, self.x, b.ay + 1.5, self.z, b.ay);
            self.last = [self.x, self.y, self.z];
            self.yaw = b.ayaw;
            self.head_yaw = b.ayaw;
            self.appear(b, rig);
        }
        if s >= TRICK_TICKS {
            self.mode = Mode::Trot;
            self.since = t;
            if self.hidden {
                self.appear(b, rig);
            }
        }
    }

    fn pose(&mut self, b: &mut Base, rig: &mut Rig, t: i64, gap: i64) {
        let leaping = self.mode == Mode::Leap;
        let gap = gap as f64;
        let (vx, vy, vz) = ((self.x - self.last[0]) / gap, (self.y - self.last[1]) / gap, (self.z - self.last[2]) / gap);
        let speed = vx.hypot(vz);
        self.gait = (self.gait + speed * gap / STRIDE * TAU) % TAU;
        self.swing = toward(self.swing, if leaping { 0.0 } else { (speed / FULL_TROT).clamp(0.0, 1.0) }, 0.4);
        let fanning = b.sneaking && self.mode != Mode::Trick;
        self.fan = toward(self.fan, if fanning { 1.0 } else { 0.0 }, 0.3);
        let (s, c) = (self.sit * (1.0 - self.curl), self.curl);
        let want_pitch = if leaping { (motion::pitch_to(vx, vy, vz) * 0.6).clamp(-40.0, 40.0) } else { -SIT_PITCH * s };
        self.pitch = toward(self.pitch, want_pitch, 0.45);
        self.roll = toward(self.roll, if leaping { 0.0 } else { 3.0 * self.swing * self.gait.sin() }, 0.5);
        let lift = 0.025 * self.swing * self.gait.sin().abs() - SIT_DROP * s - CURL_DROP * c;
        let (x, y, z, yaw, pitch, roll, size) = (self.x, self.y, self.z, self.yaw, self.pitch, self.roll, self.size);
        rig.pose(self.bone_body, x, y + lift, z, yaw, pitch).roll(self.bone_body, roll).scale(self.bone_body, size);
        // A cabeça: sentada olha para onde o dono olha; enrolada, vira para o lado.
        let mut look = yaw;
        if self.mode == Mode::Trick {
            look = motion::yaw_to(b.ox - x, b.oz - z);
        } else if s > 0.5 {
            look = yaw + motion::wrap(b.oyaw - yaw).clamp(-45.0, 45.0);
        }
        look += 50.0 * c;
        self.head_yaw = toward_angle(self.head_yaw, yaw + motion::wrap(look - yaw).clamp(-70.0, 70.0), 0.4);
        self.head_pitch = toward(self.head_pitch, if leaping { pitch * 0.5 } else { lerp(-8.0 * s, 22.0, c) }, 0.4);
        let neck = body_point(yaw, pitch, roll, size, 0.07 * c, NECK_UP - 0.1 * c, NECK_FWD);
        rig.pose(self.bone_head, x + neck[0], y + lift + neck[1], z + neck[2], self.head_yaw, self.head_pitch).scale(self.bone_head, size);
        let shut = c > 0.6;
        if !shut && !self.hidden && b.chance(0.03) && b.cool("piscar", BLINK_COOLDOWN) {
            self.blink_until = b.age + BLINK_TICKS;
        }
        let closed = shut || b.age < self.blink_until;
        for k in 0..2 {
            rig.stretch3(self.eyes[k], 1.0, if closed { 0.15 } else { 1.0 }, 1.0);
            rig.hide(self.glints[k], self.hidden || closed);
        }
        // As nove caudas: cada uma com a base apontada e a pluma (ponta) seguindo atrasada.
        let base = body_point(yaw, pitch, roll, size, 0.0, TAIL_UP, TAIL_BACK);
        rig.pose(self.bone_tails, x + base[0], y + lift + base[1], z + base[2], yaw, pitch).roll(self.bone_tails, roll).scale(self.bone_tails, size);
        let wag = b.age < self.wag_until;
        let tf = t as f64;
        for k in 0..TAILS {
            let kf = k as f64;
            let mut spread = lerp(lerp(WALK_SPREAD, SIT_SPREAD, s), FAN_SPREAD, self.fan);
            let mut lean = lerp(lerp(WALK_LEAN, SIT_LEAN, s), FAN_LEAN + pitch, self.fan);
            let mut bend = lerp(lerp(TIP_BEND + TIP_DRAG * self.swing, SIT_TIP_BEND, s), FAN_TIP_BEND, self.fan);
            if leaping {
                spread = LEAP_SPREAD;
                lean = LEAP_LEAN;
                bend = LEAP_TIP_BEND;
            }
            let (wave, sway) = (tf * if wag { 0.9 } else { 0.18 } + kf * 0.7, tf * 0.14 + kf * 1.1);
            let mut angle = (kf - 4.0) * spread + if wag { 12.0 } else { 4.0 } * wave.sin();
            let mut lean_now = lean + 5.0 * sway.sin();
            let mut tip_angle = angle + if wag { 16.0 } else { 7.0 } * (wave - TIP_LAG).sin() + (kf - 4.0) * spread * TIP_SPREAD;
            let mut tip_lean_now = lean_now + bend + 8.0 * (sway - TIP_LAG).sin();
            if c > 0.0 {
                angle = lerp(angle, CURL_FROM + kf * CURL_STEP, c);
                lean_now = lerp(lean_now, CURL_LEAN, c);
                tip_angle = lerp(tip_angle, CURL_FROM + kf * CURL_STEP + CURL_TIP, c);
                tip_lean_now = lerp(tip_lean_now, CURL_LEAN, c);
            }
            let a = aim(angle, lean_now);
            rig.turn(self.tails[k], a[0], a[1], 0.0);
            self.tip_fan[k] = if self.tip_fan[k].is_nan() { tip_angle } else { toward(self.tip_fan[k], tip_angle, TIP_EASE) };
            self.tip_lean[k] = if self.tip_lean[k].is_nan() { tip_lean_now } else { toward(self.tip_lean[k], tip_lean_now, TIP_EASE) };
            let joint = turn_point(self.tip_joint, self.tail_root, a[0], a[1]);
            let bt = aim(self.tip_fan[k], self.tip_lean[k]);
            rig.shift(self.tips[k], joint[0] - self.tip_joint[0], joint[1] - self.tip_joint[1], joint[2] - self.tip_joint[2]).turn(self.tips[k], bt[0], bt[1], 0.0);
        }
        // As pernas: coxa, canela e pata articuladas (a canela e a pata acompanham a junta de cima).
        let (swings, bends) = (gait(self.gait, self.swing), knee_bend(self.gait, self.swing));
        let leap_k = if leaping { motion::hump((t - self.since) as f64, LEAP_TICKS as f64) } else { 0.0 };
        for k in 0..4 {
            let mut turns = leg_turns(k, swings[k], bends[k], s, c);
            if leaping {
                turns = leap_turns(k).map(|l| l * leap_k);
            }
            rig.turn(self.thighs[k], turns[0], 0.0, 0.0);
            let (knees, ankles) = (self.knees[k], self.ankles[k]);
            let knee = turn_point(knees, self.hips[k], turns[0], 0.0);
            rig.shift(self.shins[k], knee[0] - knees[0], knee[1] - knees[1], knee[2] - knees[2]).turn(self.shins[k], turns[1], 0.0, 0.0);
            let ankle = turn_point(ankles, knees, turns[1], 0.0);
            let (ay0, az0) = (ankle[1] + knee[1] - knees[1], ankle[2] + knee[2] - knees[2]);
            rig.shift(self.paws[k], 0.0, ay0 - ankles[1], az0 - ankles[2]).turn(self.paws[k], turns[2], 0.0, 0.0);
        }
        if b.chance(0.02) {
            self.ear_flick = 18.0;
        }
        self.ear_flick = toward(self.ear_flick, 0.0, 0.35);
        let ear_back = if leaping { -30.0 } else { 0.0 } + if fanning { 10.0 } else { 0.0 };
        for k in 0..self.ears.len() {
            rig.turn(self.ears[k], ear_back - if k < 3 { self.ear_flick } else { 0.0 }, 0.0, 0.0);
        }
        self.wisps(b, rig, t);
    }

    /// Os dois fogos-fátuos: giram em volta dela; enrolada, pousam ao lado e pulsam devagar.
    fn wisps(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        self.wisp_angle = motion::wrap(self.wisp_angle + if self.fan > 0.5 { WISP_FAST } else { WISP_SPEED } * self.frame_gap as f64);
        let c = self.curl;
        let tf = t as f64;
        for i in 0..2 {
            let o = motion::orbit(self.x, self.z, WISP_RADIUS, self.wisp_angle + 180.0 * i as f64);
            let (mut tx, mut ty, mut tz) = (o[0], self.y + if i == 0 { 0.62 } else { 0.38 } + 0.06 * (tf * 0.15 + i as f64 * 2.0).sin(), o[1]);
            if c > 0.0 {
                let rest = motion::beside(self.x, self.z, self.yaw, if i == 0 { 0.45 } else { -0.4 }, if i == 0 { -0.25 } else { 0.1 });
                tx = lerp(tx, rest[0], c);
                ty = lerp(ty, self.y + WISP_REST_UP, c);
                tz = lerp(tz, rest[1], c);
            }
            let w = &mut self.wisp[i];
            *w = if self.wisps_set { [lerp(w[0], tx, 0.45), lerp(w[1], ty, 0.45), lerp(w[2], tz, 0.45)] } else { [tx, ty, tz] };
            let w = *w;
            rig.pose(self.wisp_bones[i], w[0], w[1], w[2], self.wisp_angle * 0.5, 0.0).scale(self.wisp_bones[i], self.size);
            let f = flicker(t, i, c);
            rig.stretch3(self.wisp_parts[i], f[0], f[1], f[0]);
            rig.light(self.wisp_parts[i], if c > 0.5 { 8 + (7.0 * (0.5 + 0.5 * (tf * TAU / 80.0 + i as f64 * PI).sin())).round() as i32 } else { 15 });
            if self.hidden {
                continue;
            }
            if b.chance(if self.fan > 0.5 { 0.35 } else if c > 0.5 { 0.03 } else { 0.1 }) {
                let (a, r) = (b.sorteio.f() * TAU, 0.14 + b.sorteio.f() * 0.08);
                let dy = (b.sorteio.f() - 0.4) * 0.2;
                b.particle(Particula::Po, w[0] + a.cos() * r, w[1] + dy, w[2] + a.sin() * r, 1, 0.0, 0.0, 0.0, 0.0, WISP_HALO);
            }
            if b.chance(if self.fan > 0.5 { 0.12 } else { 0.03 }) {
                b.particle(Particula::Faisca, w[0], w[1] + 0.05, w[2], 1, 0.08, 0.08, 0.08, 0.004, 0);
            }
        }
        self.wisps_set = true;
    }
}

impl Especie for Raposa {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        self.x = b.ax;
        self.z = b.az;
        self.y = b.ground(m, self.x, b.ay + 1.5, self.z, b.ay);
        self.last = [self.x, self.y, self.z];
        self.yaw = b.ayaw;
        self.head_yaw = b.ayaw;
        self.pitch = 0.0;
        self.roll = 0.0;
        self.head_pitch = 0.0;
        self.mode = Mode::Trot;
        self.since = b.age;
        self.show_all(rig);
        self.sit = 0.0;
        self.curl = 0.0;
        self.fan = 0.0;
        self.swing = 0.0;
        self.wisps_set = false;
        self.tip_fan = [f64::NAN; TAILS];
        self.tip_lean = [f64::NAN; TAILS];
        // Na chegada ela cresce de pequena; reposta depois, já vem do tamanho certo.
        if self.placed {
            self.size = 1.0;
        } else {
            self.placed = true;
            self.arrived_at = b.age;
            self.size = 0.2;
        }
        let t = b.age;
        self.pose(b, rig, t, ATUALIZA_A_CADA);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.prev_frame = self.frame;
        self.frame = t;
        self.frame_gap = if self.prev_frame < 0 { ATUALIZA_A_CADA } else { (t - self.prev_frame).clamp(1, 20) };
        self.last = [self.x, self.y, self.z];
        match self.mode {
            Mode::Trot => self.trot(b, m),
            Mode::Leap => self.leaping(b, m, t),
            Mode::Trick => self.trick(b, rig, m, t),
        }
        let idade = b.age - self.arrived_at;
        self.size = if idade < 10 { 0.2 + 0.8 * motion::smooth(idade as f64 / 10.0) } else { 1.0 };
        self.pose(b, rig, t, self.frame_gap);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.puff(b);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, m: &Mundo) {
        if self.mode != Mode::Trot || self.hidden {
            return;
        }
        if b.cool("salto", JUMP_COOLDOWN) {
            let t = b.age + 1;
            self.start_leap(b, m, t);
        }
    }

    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        if down && self.mode != Mode::Trick {
            self.open_fan(b);
        }
    }

    fn on_click(&mut self, b: &mut Base, rig: &mut Rig, left: bool) {
        if self.mode == Mode::Trick || self.hidden {
            return;
        }
        if !left {
            // Carinho: abana as caudas e solta um coração.
            if b.cool("carinho", PET_COOLDOWN) {
                self.wag_until = b.age + WAG_TICKS;
                let d = motion::local(self.head_yaw, self.head_pitch, 0.0, 0.25 * self.size, 0.2 * self.size);
                b.particle(Particula::Coracao, rig.x(self.bone_head) + d[0], rig.y(self.bone_head) + d[1], rig.z(self.bone_head) + d[2], 1, 0.05, 0.05, 0.05, 0.0, 0);
            }
            return;
        }
        if self.mode == Mode::Trot && b.cool("truque", TRICK_COOLDOWN) {
            self.mode = Mode::Trick;
            self.since = b.age + 1;
            self.sit = 0.0;
            self.curl = 0.0;
            self.vanish(b, rig);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mira_da_cauda_aponta_para_tras_e_abre_para_o_lado() {
        // Sem leque e deitada 90°: reta para trás (rx 0, ry 0).
        let a = aim(0.0, 90.0);
        assert!(a[0].abs() < 1e-9 && a[1].abs() < 1e-9, "{a:?}");
        // Em pé (lean 0): aponta para cima.
        assert!((aim(0.0, 0.0)[0] - 90.0).abs() < 1e-9);
    }

    #[test]
    fn trote_move_as_diagonais_juntas() {
        let g = gait(PI / 2.0, 1.0);
        assert_eq!(g[0], g[3]);
        assert_eq!(g[1], g[2]);
        assert_eq!(g[0], -g[1]);
    }

    #[test]
    fn salto_sai_e_chega_nos_pontos_com_o_arco_no_meio() {
        let (a, b) = ([0.0, 64.0, 0.0], [4.0, 65.0, 0.0]);
        assert_eq!(leap(0.0, a, b, 2.0), a);
        let fim = leap(1.0, a, b, 2.0);
        assert!((fim[0] - 4.0).abs() < 1e-9 && (fim[1] - 65.0).abs() < 1e-9);
        assert!((leap(0.5, a, b, 2.0)[1] - 66.5).abs() < 1e-9);
    }

    #[test]
    fn ponto_gira_em_torno_do_pivo() {
        let p = turn_point([0.0, -1.0, 0.0], [0.0, 0.0, 0.0], 90.0, 0.0);
        assert!(p[1].abs() < 1e-9 && (p[2] + 1.0).abs() < 1e-9, "{p:?}");
    }
}
