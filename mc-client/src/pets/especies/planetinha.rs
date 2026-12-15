//! Planetinha: um planeta de bolso com oceano, continentes com cidades, calotas, nuvens, anel e duas luas, mais um
//! satélite, que flutua a 2 blocos do chão e gira inclinado como a Terra. Pular: chuva de meteoros; agachar: anoitece
//! (o planeta escurece, as cidades acendem em onda); clique: o satélite dá uma volta e transmite; clique esquerdo: a
//! lua menor visita a sua cabeça; parado um tempo, encena um eclipse.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::PI;

/// Altura em que o planeta flutua sobre o próprio ponto (blocos).
const HOME_UP: f64 = 2.0;
/// O eixo rola 23 graus (a inclinação da Terra) e o sistema todo inclina 15 graus para a frente.
const TILT: f64 = -23.0;
const SYS_PITCH: f64 = 15.0;
/// Graus por tick: giro do planeta, das nuvens (mais devagar) e do anel no próprio plano.
const SPIN: f64 = 1.5;
const CLOUD_SPIN: f64 = 1.15;
const RING_SPIN: f64 = 0.45;
/// O anel balança: graus para cada lado e ticks de uma oscilação.
const RING_ROCK: f64 = 6.0;
const RING_ROCK_PERIOD: f64 = 140.0;
/// Flutuar: blocos para cima e para baixo, e ticks de um ciclo.
const BOB: f64 = 0.05;
const BOB_PERIOD: f64 = 80.0;
/// Seguir, por quadro: fatia do caminho até o ponto (mais quando está longe) e da virada para o yaw.
const FOLLOW: f64 = 0.3;
const CATCH_UP: f64 = 0.55;
const TURN: f64 = 0.2;
/// Ticks que leva para crescer ao chegar.
const APPEAR: f64 = 16.0;
/// Noite: o relógio corre mais rápido e o escuro entra em tantos ticks.
const NIGHT_SPEED: f64 = 2.5;
const NIGHT_FADE: f64 = 16.0;
/// Luz fixa do planeta no escuro e o nível de noite em que cada cidade acende (a onda).
const DARK_LIGHT: f64 = 4.0;
const CITY_WAVE: [f64; 3] = [0.3, 0.55, 0.8];
/// Quanto de sombra uma cidade precisa ter para acender de dia: o produto escalar da direção dela com a do sol.
const SHADE_EDGE: f64 = -0.05;
/// O cliente não repassa a hora do mundo: o sol anda por um relógio próprio, que começa ao meio-dia.
const HORA_INICIAL: i64 = 6000;

/// A órbita de uma lua: raio (blocos), graus por tick, inclinação, nó e fase inicial (graus).
struct Orbit {
    radius: f64,
    speed: f64,
    incl: f64,
    node: f64,
    phase: f64,
}
const MOON1: Orbit = Orbit { radius: 0.9, speed: 2.4, incl: -30.0, node: -25.0, phase: 40.0 };
const MOON2: Orbit = Orbit { radius: 1.3, speed: 1.5, incl: -20.0, node: 15.0, phase: 220.0 };
/// A órbita polar do satélite, por fora do anel: raio (blocos) e graus por tick.
const SAT_RADIUS: f64 = 0.55;
const SAT_SPEED: f64 = 4.0;

/// A chuva de meteoros: faíscas, ticks entre elas, ticks de cada queda e altura inicial sobre o planeta.
const METEORS: usize = 6;
const METEOR_GAP: i64 = 4;
const METEOR_FALL: f64 = 10.0;
const METEOR_HEIGHT: f64 = 1.5;
/// A lua emprestada: ticks da visita e de cada voo, círculo sobre os olhos, velocidade, arco do voo e alcance.
const VISIT: i64 = 160;
const VISIT_FLY: i64 = 16;
const VISIT_RADIUS: f64 = 0.6;
const VISIT_UP: f64 = 0.4;
const VISIT_SPEED: f64 = 9.0;
const VISIT_ARC: f64 = 0.6;
const VISIT_RANGE: f64 = 16.0;
/// O eclipse: ticks parado antes, duração, tick da totalidade, ticks para sumir se interrompido.
const ECLIPSE_IDLE: i64 = 240;
const ECLIPSE_TICKS: i64 = 150;
const TOTALITY: i64 = 75;
const ECLIPSE_FADE: i64 = 20;
const ECLIPSE_COOLDOWN: i64 = 1200;
/// O palco do eclipse a partir dos olhos do dono (esquerda, cima, frente): o planeta e o sol.
const ECLIPSE_PLANET: [f64; 3] = [0.35, -0.1, 2.0];
const ECLIPSE_SUN: [f64; 3] = [-0.55, 0.35, 3.0];
const TRANSIT_DISTANCE: f64 = 1.5;
const TRANSIT_SPEED: f64 = 3.0;
const SUN_GROW: f64 = 1.4;
const MOON_GROW: f64 = 1.0;
/// No que a lua grande vira durante o eclipse.
const SUN_LOOK: &str = "bloco:minecraft:shroomlight";
/// O clique do dono: ticks da volta rápida do satélite, da transmissão e o fim.
const LOOP: i64 = 24;
const MESSAGE_AT: i64 = 40;
const TRANSMIT_TICKS: i64 = 48;
/// Esperas, em ticks.
const METEOR_COOLDOWN: i64 = 120;
const NIGHT_COOLDOWN: i64 = 20;
const LEND_COOLDOWN: i64 = 240;
const TRANSMIT_COOLDOWN: i64 = 400;

const NONE: i64 = i64::MIN / 4;
const BRANCO: u32 = 0xF0F4FF;

/// Uma faísca da chuva: quando começa a cair, de onde e onde pousa (deslocamentos do centro do planeta).
#[derive(Clone, Copy)]
struct Meteor {
    start: i64,
    from: [f64; 3],
    to: [f64; 3],
}

pub struct Planetinha {
    planet: usize,
    clouds: usize,
    ring: usize,
    moon1: usize,
    moon2: usize,
    sat: usize,
    moon1_part: usize,
    moon2_part: usize,
    /// As caixas que giram com o planeta, as nuvens, as barras do anel, as luzes das cidades e as que escurecem.
    spinning: Vec<usize>,
    cloud_parts: Vec<usize>,
    ring_parts: Vec<usize>,
    cities: Vec<usize>,
    shaded: Vec<usize>,
    /// Para onde cada cidade aponta, no referencial do planeta (vetores unitários).
    city_normal: Vec<[f64; 3]>,
    /// O visual da lua grande (vira sol no eclipse e volta).
    moon_look: String,
    /// O osso do planeta (suaviza até o ponto) e o yaw.
    px: f64,
    py: f64,
    pz: f64,
    heading: f64,
    /// O centro visual do planeta neste quadro: as luas, o satélite e as partículas giram em volta.
    cx: f64,
    cy: f64,
    cz: f64,
    /// Relógios, em graus (em ticks o `clock`).
    spin: f64,
    cloud_spin: f64,
    ring_spin: f64,
    moon1_phase: f64,
    moon2_phase: f64,
    sat_phase: f64,
    clock: f64,
    night_level: f64,
    night: bool,
    sun_look: bool,
    /// Idades deste quadro e do anterior, para saber os momentos de uma cena que caíram entre eles.
    frame: i64,
    previous: i64,
    meteors: [Option<Meteor>; METEORS],
    hit_at: i64,
    /// A lua emprestada: se está na visita, desde quando, por quanto tempo, onde estavam os olhos e quanto já voou (0..1).
    visiting: bool,
    visit_at: i64,
    visit_ticks: i64,
    visit: [f64; 3],
    visit_weight: f64,
    /// O eclipse: quando começou, quando foi interrompido, o yaw e os olhos do dono no início e o palco.
    eclipse_at: i64,
    eclipse_stop: i64,
    eclipse_yaw: f64,
    eye: [f64; 3],
    stage: [[f64; 3]; 3],
    /// A transmissão do satélite.
    transmit_at: i64,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let cities = rig.group("cidade");
    let body = rig.group("planeta");
    let land = rig.group("terra");
    let cloud_parts = rig.group("nuvem");
    let ring_parts = rig.group("anel");
    let spinning = concat(&[&body[..], &land[..], &cities[..]]);
    let shaded = concat(&[&body[..], &land[..], &cloud_parts[..], &ring_parts[..]]);
    let city_normal = cities.iter().map(|&i| unit(rig.model.parts[i].centre)).collect();
    let moon1_part = rig.part("lua_grande");
    let moon_look = rig.visual_de(moon1_part).to_string();
    b.body_radius = 0.6;
    b.body_lift = 1.4;
    b.body_height = 1.2; // o planeta flutua 2 blocos sobre o ponto dele
    let spin = b.sorteio.f() * 360.0;
    let cloud_spin = b.sorteio.f() * 360.0;
    let sat_phase = b.sorteio.f() * 360.0;
    Box::new(Planetinha {
        planet: rig.bone("planeta"),
        clouds: rig.bone("nuvens"),
        ring: rig.bone("anel"),
        moon1: rig.bone("lua1"),
        moon2: rig.bone("lua2"),
        sat: rig.bone("satelite"),
        moon1_part,
        moon2_part: rig.part("lua_pequena"),
        spinning,
        cloud_parts,
        ring_parts,
        cities,
        shaded,
        city_normal,
        moon_look,
        px: 0.0,
        py: 0.0,
        pz: 0.0,
        heading: 0.0,
        cx: 0.0,
        cy: 0.0,
        cz: 0.0,
        spin,
        cloud_spin,
        ring_spin: 0.0,
        moon1_phase: MOON1.phase,
        moon2_phase: MOON2.phase,
        sat_phase,
        clock: 0.0,
        night_level: 0.0,
        night: false,
        sun_look: false,
        frame: NONE,
        previous: NONE,
        meteors: [None; METEORS],
        hit_at: NONE,
        visiting: false,
        visit_at: NONE,
        visit_ticks: 0,
        visit: [0.0; 3],
        visit_weight: 0.0,
        eclipse_at: NONE,
        eclipse_stop: NONE,
        eclipse_yaw: 0.0,
        eye: [0.0; 3],
        stage: [[0.0; 3]; 3],
        transmit_at: NONE,
    })
}

// ================= regras puras =================

/// Um ponto da órbita de uma lua no referencial do pet (esquerda, cima, frente): um círculo que gira como as caixas
/// do planeta (anti-horário visto de cima), inclinado em volta do eixo da frente e girado em volta do de cima pelo nó.
fn orbit_point(radius: f64, phase: f64, incl: f64, node: f64) -> [f64; 3] {
    let p = phase.to_radians();
    rot_y(rot_z([radius * p.cos(), 0.0, -radius * p.sin()], incl), node)
}

/// Um ponto da órbita polar do satélite no referencial do planeta antes do pitch: em volta do eixo inclinado, sobre os dois polos.
fn polar_point(radius: f64, phase: f64, tilt: f64) -> [f64; 3] {
    let p = phase.to_radians();
    rot_z([0.0, radius * p.cos(), radius * p.sin()], tilt)
}

/// Uma direção do referencial do planeta girada como o motor gira as caixas: em torno do eixo (Y), depois inclinada pelo roll do osso (Z).
fn on_planet(v: [f64; 3], spin: f64, tilt: f64) -> [f64; 3] {
    rot_z(rot_y(v, spin), tilt)
}

/// O deslocamento (no referencial do osso antes do roll) que leva as caixas direto para cima em `up` blocos, seja qual for o pitch e o roll.
fn lift(up: f64, pitch: f64, roll: f64) -> [f64; 3] {
    let (p, r) = (pitch.to_radians(), roll.to_radians());
    let y = up * p.cos();
    [y * r.sin(), y * r.cos(), -up * p.sin()]
}

/// Onde está o sol de um mundo àquela hora do dia, como o cliente desenha: no alto ao meio-dia (6000), a oeste no pôr do sol, sob o mundo à meia-noite.
fn sun(day_time: i64) -> [f64; 3] {
    let mut d = day_time as f64 / 24000.0 - 0.25;
    d -= d.floor();
    let eased = 0.5 - (d * PI).cos() / 2.0;
    let angle = (d * 2.0 + eased) / 3.0 * 2.0 * PI;
    [-angle.sin(), angle.cos(), 0.0]
}

/// 0 -> 1 -> 0: sobe em `in_` ticks a partir de 0, segura e cai a 0 nos últimos `out` ticks antes de `end` (0 fora).
fn envelope(ticks: f64, in_: f64, out: f64, end: f64) -> f64 {
    if ticks <= 0.0 || ticks >= end {
        return 0.0;
    }
    motion::smooth(ticks / in_).min(motion::smooth((end - ticks) / out))
}

/// A fatia do caminho que um seguidor cobre em `dt` ticks quando cobre `rate` por quadro: a mesma sensação em qualquer taxa de quadros.
fn follow(rate: f64, dt: f64) -> f64 {
    1.0 - (1.0 - rate).powf(dt / ATUALIZA_A_CADA as f64)
}

/// O palco do eclipse diante de olhos em (ex, ey, ez) olhando para `yaw`: {planeta, sol, ponto na frente do sol onde a lua o cobre}.
fn eclipse_stage(ex: f64, ey: f64, ez: f64, yaw: f64) -> [[f64; 3]; 3] {
    let p = motion::local(yaw, 0.0, ECLIPSE_PLANET[0], ECLIPSE_PLANET[1], ECLIPSE_PLANET[2]);
    let s = motion::local(yaw, 0.0, ECLIPSE_SUN[0], ECLIPSE_SUN[1], ECLIPSE_SUN[2]);
    let k = TRANSIT_DISTANCE / length(s);
    [[ex + p[0], ey + p[1], ez + p[2]], [ex + s[0], ey + s[1], ez + s[2]], [ex + s[0] * k, ey + s[1] * k, ez + s[2] * k]]
}

/// A lua pequena na órbita do eclipse em volta de `planet`: a 0 grau está em `crossing` (na frente do sol para `eye`) e cruza
/// a linha de visão de lado, cobrindo o sol por um instante.
fn transit(planet: [f64; 3], crossing: [f64; 3], eye: [f64; 3], degrees: f64) -> [f64; 3] {
    let u = minus(crossing, planet);
    let r = length(u);
    if r < 1e-6 {
        return crossing;
    }
    let u = times(u, 1.0 / r);
    let v = cross(u, minus(crossing, eye));
    let vl = length(v);
    let v = if vl < 1e-6 { [0.0, 1.0, 0.0] } else { times(v, 1.0 / vl) };
    let a = degrees.to_radians();
    let (c, s) = (a.cos() * r, a.sin() * r);
    [planet[0] + u[0] * c + v[0] * s, planet[1] + u[1] * c + v[1] * s, planet[2] + u[2] * c + v[2] * s]
}

/// Onde a lua emprestada gira sobre os olhos em (ex, ey, ez), `degrees` de volta (no sentido das órbitas), balançando um pouco.
fn visit_point(ex: f64, ey: f64, ez: f64, degrees: f64) -> [f64; 3] {
    let a = degrees.to_radians();
    [ex + a.cos() * VISIT_RADIUS, ey + VISIT_UP + 0.08 * (2.0 * a).sin(), ez - a.sin() * VISIT_RADIUS]
}

/// Um vetor girado em Y, como o rotateY do JOML gira as caixas.
fn rot_y(v: [f64; 3], degrees: f64) -> [f64; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// Um vetor girado em Z, como o rotateZ do JOML rola os ossos.
fn rot_z(v: [f64; 3], degrees: f64) -> [f64; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]]
}

fn mix(a: [f64; 3], b: [f64; 3], w: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w, a[2] + (b[2] - a[2]) * w]
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = length(v);
    if l < 1e-9 { [0.0, 1.0, 0.0] } else { times(v, 1.0 / l) }
}

fn length(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(v: [f64; 3], k: f64) -> [f64; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn concat(grupos: &[&[usize]]) -> Vec<usize> {
    grupos.iter().flat_map(|g| g.iter().copied()).collect()
}

/// A lua pequena só visita alguém a partir de casa: não enquanto já visita (uma lua emprestada por vez) nem no eclipse.
fn can_lend(visiting: bool, eclipse: bool) -> bool {
    !visiting && !eclipse
}

// ================= o pet =================

impl Planetinha {
    /// Onde o planeta flutua quando nada mais acontece: sobre o próprio ponto, HOME_UP acima do piso.
    fn home(b: &Base) -> [f64; 3] {
        [b.ax, b.ay + HOME_UP, b.az]
    }

    /// Põe todos os ossos neste momento; `dt` = ticks desde o último quadro (0 põe o planeta direto no ponto).
    fn layout(&mut self, b: &Base, rig: &mut Rig, dt: f64) {
        let age = b.age;
        let e = if self.eclipse_at == NONE { -1 } else { age - self.eclipse_at };
        let fade = if self.eclipse_stop == NONE { 1.0 } else { 1.0 - motion::smooth((age - self.eclipse_stop) as f64 / ECLIPSE_FADE as f64) };
        let ef = e as f64;
        let to_stage = if e < 0 { 0.0 } else { envelope(ef, 30.0, 30.0, ECLIPSE_TICKS as f64) * fade };
        let to_sun = if e < 0 { 0.0 } else { envelope(ef - 10.0, 25.0, 25.0, (ECLIPSE_TICKS - 20) as f64) * fade };
        let to_transit = if e < 0 { 0.0 } else { envelope(ef - 20.0, 25.0, 25.0, (ECLIPSE_TICKS - 40) as f64) * fade };
        let shadow = if e < 0 { 0.0 } else { (1.0 - (ef - TOTALITY as f64).abs() / 14.0).max(0.0) * fade };
        self.visit_weight = if self.visiting { envelope((age - self.visit_at) as f64, VISIT_FLY as f64, VISIT_FLY as f64, self.visit_ticks as f64) } else { 0.0 };

        // o planeta suaviza até o ponto: em casa ou no palco do eclipse
        let mut spot = Self::home(b);
        if to_stage > 0.0 {
            spot = mix(spot, self.stage[0], to_stage);
        }
        if dt <= 0.0 {
            self.px = spot[0];
            self.py = spot[1];
            self.pz = spot[2];
        } else {
            let (gx, gy, gz) = (spot[0] - self.px, spot[1] - self.py, spot[2] - self.pz);
            let k = follow(if gx * gx + gy * gy + gz * gz > 36.0 { CATCH_UP } else { FOLLOW }, dt);
            self.px += gx * k;
            self.py += gy * k;
            self.pz += gz * k;
        }
        let goal = if to_stage > 0.5 { self.eclipse_yaw } else { b.ayaw };
        self.heading = if dt <= 0.0 { motion::wrap(goal) } else { motion::wrap(self.heading + motion::wrap(goal - self.heading) * follow(TURN, dt)) };

        // planeta, nuvens e anel dividem o lugar do osso; o giro, a flutuação e o balanço vão nas caixas
        let grow = 0.05 + 0.95 * motion::smooth(age as f64 / APPEAR);
        let size = grow * (1.0 + 0.07 * motion::hump((age - self.hit_at) as f64, 6.0));
        let wave = BOB * (2.0 * PI * self.clock / BOB_PERIOD).sin();
        self.cx = self.px;
        self.cy = self.py + wave * size;
        self.cz = self.pz;
        let rock = TILT + RING_ROCK * (2.0 * PI * self.clock / RING_ROCK_PERIOD).sin();
        rig.pose(self.planet, self.px, self.py, self.pz, self.heading, SYS_PITCH).roll(self.planet, TILT).scale(self.planet, size);
        rig.pose(self.clouds, self.px, self.py, self.pz, self.heading, SYS_PITCH).roll(self.clouds, TILT).scale(self.clouds, size);
        rig.pose(self.ring, self.px, self.py, self.pz, self.heading, SYS_PITCH).roll(self.ring, rock).scale(self.ring, size);
        let up = lift(wave, SYS_PITCH, TILT);
        let up_ring = lift(wave, SYS_PITCH, rock);
        for &i in &self.spinning {
            rig.turn(i, 0.0, self.spin, 0.0).shift(i, up[0], up[1], up[2]);
        }
        for &i in &self.cloud_parts {
            rig.turn(i, 0.0, self.cloud_spin, 0.0).shift(i, up[0], up[1], up[2]);
        }
        for &i in &self.ring_parts {
            rig.turn(i, 0.0, self.ring_spin, 0.0).shift(i, up_ring[0], up_ring[1], up_ring[2]);
        }

        // as luas nas órbitas; o eclipse vira a grande num sol e põe a pequena na frente dele, e uma visita leva a pequena à cabeça de alguém
        let mut m1 = self.around(orbit_point(MOON1.radius * grow, self.moon1_phase, MOON1.incl, MOON1.node));
        let mut m2 = self.around(orbit_point(MOON2.radius * grow, self.moon2_phase, MOON2.incl, MOON2.node));
        if to_sun > 0.0 {
            m1 = mix(m1, self.stage[1], to_sun);
        }
        if to_transit > 0.0 {
            m2 = mix(m2, transit(self.stage[0], self.stage[2], self.eye, TRANSIT_SPEED * (e - TOTALITY) as f64), to_transit);
        }
        if self.visit_weight > 0.0 {
            m2 = mix(m2, visit_point(self.visit[0], self.visit[1], self.visit[2], VISIT_SPEED * (age - self.visit_at) as f64), self.visit_weight);
            m2[1] += VISIT_ARC * 4.0 * self.visit_weight * (1.0 - self.visit_weight);
        }
        rig.pose(self.moon1, m1[0], m1[1], m1[2], motion::yaw_to(self.cx - m1[0], self.cz - m1[2]), 0.0).scale(self.moon1, 1.0 + SUN_GROW * to_sun);
        rig.pose(self.moon2, m2[0], m2[1], m2[2], self.moon2_phase * 2.2, 0.0).scale(self.moon2, 1.0 + MOON_GROW * to_transit);
        let sun_now = to_sun > 0.5;
        if sun_now != self.sun_look {
            self.sun_look = sun_now;
            rig.visual(self.moon1_part, if sun_now { SUN_LOOK } else { self.moon_look.as_str() });
        }

        // o satélite: órbita polar, uma volta rápida no clique do dono e depois vira para ele enquanto transmite
        let tr = if self.transmit_at == NONE { -1 } else { age - self.transmit_at };
        let loop_deg = if tr < 0 { 0.0 } else { 360.0 * motion::smooth(tr as f64 / LOOP as f64) };
        let sp = polar_point(SAT_RADIUS * grow, self.sat_phase + loop_deg, TILT);
        let sd = motion::local(self.heading, SYS_PITCH, sp[0], sp[1], sp[2]);
        let (sx, sy, sz) = (self.cx + sd[0], self.cy + sd[1], self.cz + sd[2]);
        if tr >= LOOP {
            let to = b.dono.olho;
            let (dx, dy, dz) = (to[0] - sx, to[1] - sy, to[2] - sz);
            rig.pose(self.sat, sx, sy, sz, motion::yaw_to(dx, dz), motion::pitch_to(dx, dy, dz)).roll(self.sat, 0.0);
        } else {
            rig.pose(self.sat, sx, sy, sz, self.heading, SYS_PITCH).roll(self.sat, TILT);
        }

        // luz: as cidades no lado oposto ao sol (todas à noite e no eclipse), o planeta mais escuro no escuro, as luas brilhando
        let sun_dir = sun(HORA_INICIAL + age);
        for k in 0..self.cities.len() {
            let n = on_planet(self.city_normal[k], self.spin, TILT);
            let w = motion::local(self.heading, SYS_PITCH, n[0], n[1], n[2]);
            let shade = w[0] * sun_dir[0] + w[1] * sun_dir[1] + w[2] * sun_dir[2] < SHADE_EDGE;
            let on = shade || self.night_level >= CITY_WAVE[k % CITY_WAVE.len()] || shadow > 0.45;
            rig.hide(self.cities[k], !on || grow < 0.9);
        }
        let darkness = self.night_level.max(shadow);
        let level = if darkness < 0.02 { -1 } else { (15.0 - (15.0 - DARK_LIGHT) * darkness).round() as i32 };
        for &i in &self.shaded {
            rig.light(i, level);
        }
        let moon_light = if self.night_level > 0.3 { 15 } else { -1 };
        rig.light(self.moon1_part, if self.sun_look { 15 } else { moon_light });
        rig.light(self.moon2_part, moon_light);
    }

    /// Começa e termina as cenas: a lua emprestada, o eclipse e a transmissão.
    fn scenes(&mut self, b: &mut Base) {
        let age = b.age;
        if self.visiting {
            let inn = age - self.visit_at;
            self.visit = b.dono.olho;
            let (dx, dy, dz) = (self.visit[0] - self.cx, self.visit[1] - self.cy, self.visit[2] - self.cz);
            let gone = dx * dx + dy * dy + dz * dz > VISIT_RANGE * VISIT_RANGE;
            if gone && inn < self.visit_ticks - VISIT_FLY {
                self.visit_ticks = inn + VISIT_FLY; // volta de onde está agora
            }
            if inn >= self.visit_ticks {
                self.visiting = false;
                self.visit_at = NONE;
            }
        }
        if self.eclipse_at != NONE {
            if self.eclipse_stop == NONE && b.idle_ticks == 0 {
                self.eclipse_stop = age; // o dono saiu andando: o espetáculo some
            }
            if age - self.eclipse_at >= ECLIPSE_TICKS || (self.eclipse_stop != NONE && age - self.eclipse_stop >= ECLIPSE_FADE) {
                self.eclipse_at = NONE;
                self.eclipse_stop = NONE;
            }
        } else if i64::from(b.idle_ticks) >= ECLIPSE_IDLE && !self.visiting && self.transmit_at == NONE && b.cool("pet.eclipse", ECLIPSE_COOLDOWN) {
            self.start_eclipse(b);
        }
        if self.transmit_at != NONE && age - self.transmit_at >= TRANSMIT_TICKS {
            self.transmit_at = NONE;
        }
    }

    /// Partículas e emotes deste quadro.
    fn effects(&mut self, b: &mut Base, rig: &Rig) {
        let age = b.age;
        for i in 0..METEORS {
            let Some(m) = self.meteors[i] else { continue };
            let p = (age - m.start) as f64 / METEOR_FALL;
            if p < 0.0 {
                continue;
            }
            if p >= 1.0 {
                // pousa: uma rajada de faíscas e o planeta se encolhe
                b.particle(Particula::Faisca, self.cx + m.to[0], self.cy + m.to[1], self.cz + m.to[2], 4, 0.04, 0.04, 0.04, 0.05, 0);
                self.hit_at = age;
                self.meteors[i] = None;
                continue;
            }
            let q = p * p; // cai cada vez mais rápido
            let x = self.cx + m.from[0] + (m.to[0] - m.from[0]) * q;
            let y = self.cy + m.from[1] + (m.to[1] - m.from[1]) * q;
            let z = self.cz + m.from[2] + (m.to[2] - m.from[2]) * q;
            b.particle(Particula::Faisca, x, y, z, 1, 0.0, 0.0, 0.0, 0.0, 0);
            b.particle(Particula::Chama, x, y, z, 1, 0.0, 0.0, 0.0, 0.0, 0);
        }
        if self.night && self.night_level > 0.6 && b.chance(0.4) {
            // estrelas piscam em volta (nunca na cara do dono)
            let a = b.sorteio.f() * PI * 2.0;
            let r = 0.8 + b.sorteio.f() * 0.9;
            let x = self.cx + a.cos() * r;
            let y = self.cy - 0.4 + b.sorteio.f() * 1.4;
            let z = self.cz + a.sin() * r;
            let (hx, hy, hz) = (x - b.ox, y - b.oy - 1.6, z - b.oz);
            if hx * hx + hy * hy + hz * hz > 0.5 {
                b.particle(Particula::Po, x, y, z, 1, 0.0, 0.0, 0.0, 0.0, BRANCO);
            }
        }
        if self.visit_weight > 0.0 {
            b.particle(Particula::Po, rig.x(self.moon2), rig.y(self.moon2), rig.z(self.moon2), 1, 0.0, 0.0, 0.0, 0.0, BRANCO);
        }
        if self.transmit_at != NONE {
            let (sx, sy, sz) = (rig.x(self.sat), rig.y(self.sat), rig.z(self.sat));
            let tr = age - self.transmit_at;
            if (LOOP..=MESSAGE_AT).contains(&tr) {
                // o sinal viaja do satélite até o dono (para antes da cara dele)
                let to = b.dono.olho;
                let f = 0.85 * (tr - LOOP) as f64 / (MESSAGE_AT - LOOP) as f64;
                b.particle(Particula::Po, sx + (to[0] - sx) * f, sy + (to[1] - sy) * f, sz + (to[2] - sz) * f, 2, 0.03, 0.03, 0.03, 0.0, 0x9FD8FF);
            }
            if self.crossed(self.transmit_at + MESSAGE_AT) {
                b.emote("✉", 0x9FD8FF, 30, 0.6);
            }
        }
        if self.eclipse_at != NONE && self.eclipse_stop == NONE {
            let s = self.stage[1];
            if self.crossed(self.eclipse_at + TOTALITY) {
                self.corona(b, s);
            }
            if self.crossed(self.eclipse_at + TOTALITY + 9) {
                // o "anel de diamante": o sol volta
                b.particle(Particula::Faisca, s[0], s[1] + 0.12, s[2], 6, 0.03, 0.03, 0.03, 0.05, 0);
            }
        }
    }

    /// Um anel de luz em volta do sol coberto, de frente para os olhos do dono.
    fn corona(&self, b: &mut Base, s: [f64; 3]) {
        let view = unit(minus(s, self.eye));
        let across = unit([-view[2], 0.0, view[0]]);
        let upward = cross(across, view);
        for i in 0..10 {
            let a = i as f64 * PI / 5.0;
            let (c, n) = (a.cos() * 0.21, a.sin() * 0.21);
            b.particle(
                Particula::Po,
                s[0] + across[0] * c + upward[0] * n,
                s[1] + across[1] * c + upward[1] * n,
                s[2] + across[2] * c + upward[2] * n,
                1,
                0.0,
                0.0,
                0.0,
                0.0,
                BRANCO,
            );
        }
    }

    fn around(&self, local: [f64; 3]) -> [f64; 3] {
        let d = motion::local(self.heading, 0.0, local[0], local[1], local[2]);
        [self.cx + d[0], self.cy + d[1], self.cz + d[2]]
    }

    /// Um momento de uma cena caiu entre o quadro anterior e este.
    fn crossed(&self, at: i64) -> bool {
        at > self.previous && at <= self.frame
    }

    fn start_night(&mut self) {
        self.night = true;
    }

    fn end_night(&mut self) {
        self.night = false;
    }

    /// Manda a lua pequena em volta da cabeça do dono por `ticks` ticks, voos incluídos.
    fn lend(&mut self, b: &mut Base, ticks: i64) {
        self.visiting = true;
        self.visit_at = b.age;
        self.visit_ticks = ticks;
        self.visit = b.dono.olho;
        b.emote("☾", 0xE8F0FF, 30, 0.6);
    }

    /// Parado: o planeta desce diante dos olhos do dono e encena um eclipse.
    fn start_eclipse(&mut self, b: &Base) {
        self.eclipse_at = b.age;
        self.eclipse_stop = NONE;
        self.eclipse_yaw = b.oyaw;
        self.eye = b.dono.olho;
        self.stage = eclipse_stage(self.eye[0], self.eye[1], self.eye[2], self.eclipse_yaw);
    }
}

impl Especie for Planetinha {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        self.layout(b, rig, 0.0);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo, t: i64) {
        self.previous = if self.frame == NONE { t - ATUALIZA_A_CADA } else { self.frame };
        self.frame = t;
        let dt = ((t - self.previous).clamp(1, 20)) as f64;
        // a noite segue a postura do dono mesmo que um evento de agachar tenha se perdido
        if self.night && !b.sneaking {
            self.end_night();
        } else if !self.night && b.sneaking && b.sneak_held() >= 4 && b.cool("pet.noite", NIGHT_COOLDOWN) {
            self.start_night();
        }
        self.scenes(b);
        self.night_level = motion::approach(self.night_level, if self.night { 1.0 } else { 0.0 }, dt / NIGHT_FADE);
        let pace = 1.0 + NIGHT_SPEED * self.night_level;
        self.spin = (self.spin + SPIN * pace * dt) % 360.0;
        self.cloud_spin = (self.cloud_spin + CLOUD_SPIN * pace * dt) % 360.0;
        self.ring_spin = (self.ring_spin + RING_SPIN * pace * dt) % 360.0;
        self.moon1_phase = (self.moon1_phase + MOON1.speed * pace * dt) % 360.0;
        self.moon2_phase = (self.moon2_phase + MOON2.speed * pace * dt) % 360.0;
        self.sat_phase = (self.sat_phase + SAT_SPEED * pace * dt) % 360.0;
        self.clock += dt;
        self.layout(b, rig, dt);
        self.effects(b, rig);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        b.particle(Particula::Po, self.cx, self.cy, self.cz, 8, 0.2, 0.2, 0.2, 0.03, BRANCO);
    }

    /// Pular: uma chuva de meteoros, seis faíscas caindo no planeta uma depois da outra.
    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if !b.cool("pet.meteoros", METEOR_COOLDOWN) {
            return;
        }
        self.meteors = [None; METEORS];
        for i in 0..METEORS {
            let a = b.sorteio.f() * PI * 2.0;
            let r = 0.3 + b.sorteio.f() * 0.5;
            let at = unit([b.sorteio.gauss() * 0.7, 1.0, b.sorteio.gauss() * 0.7]); // pousa na metade de cima
            let start = b.age + i as i64 * METEOR_GAP + b.sorteio.int(2) as i64;
            let from = [a.sin() * r, METEOR_HEIGHT + b.sorteio.f() * 0.5, a.cos() * r];
            self.meteors[i] = Some(Meteor { start, from, to: [at[0] * 0.25, at[1] * 0.25, at[2] * 0.25] });
        }
    }

    /// Agachar: anoitece (dura enquanto o dono agacha).
    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        if down {
            if !self.night && b.cool("pet.noite", NIGHT_COOLDOWN) {
                self.start_night();
            }
        } else if self.night {
            self.end_night();
        }
    }

    /// Clique direito: o satélite transmite. Clique esquerdo: a lua pequena visita a cabeça do dono.
    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        if !left {
            if b.cool("pet.satelite", TRANSMIT_COOLDOWN) {
                self.transmit_at = b.age;
            }
        } else if can_lend(self.visiting, self.eclipse_at != NONE) && b.cool("pet.lua", LEND_COOLDOWN) {
            self.lend(b, VISIT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::modelo::Model;

    const E: f64 = 1e-9;

    /// O alcance da ponta mais distante das barras do anel a partir do eixo do planeta (blocos).
    fn ring_reach() -> f64 {
        let m = Model::parse(include_str!("../modelos/planetinha.json")).expect("modelo do planetinha");
        let mut reach: f64 = 0.0;
        for i in m.group("anel") {
            let p = &m.parts[i];
            let (s, c) = p.rot[1].to_radians().sin_cos();
            for sx in [-1.0, 1.0] {
                for sz in [-1.0, 1.0] {
                    let (lx, lz) = (sx * p.size[0] / 2.0, sz * p.size[2] / 2.0);
                    reach = reach.max((p.centre[0] + lx * c + lz * s).hypot(p.centre[2] - lx * s + lz * c));
                }
            }
        }
        reach
    }

    #[test]
    fn luas_mantem_o_raio_giram_no_sentido_do_planeta_e_ficam_fora_do_anel() {
        for o in [&MOON1, &MOON2] {
            for fase in (0..360).step_by(2) {
                let p = orbit_point(o.radius, fase as f64, o.incl, o.node);
                assert!((length(p) - o.radius).abs() < E);
            }
        }
        let (a, b) = (orbit_point(1.0, 0.0, 0.0, 0.0), orbit_point(1.0, 10.0, 0.0, 0.0));
        assert!(b[2] < a[2] - 1e-3, "anti-horário visto de cima");
        assert!(MOON1.radius > ring_reach() + 0.3);
        assert!(MOON2.radius > MOON1.radius && MOON2.speed < MOON1.speed);
    }

    #[test]
    fn satelite_passa_sobre_os_polos_inclinados_por_fora_do_anel() {
        let r = SAT_RADIUS;
        let eixo = rot_z([0.0, 1.0, 0.0], TILT);
        let polo = polar_point(r, 0.0, TILT);
        for i in 0..3 {
            assert!((polo[i] - eixo[i] * r).abs() < E);
        }
        let frente = polar_point(r, 90.0, TILT);
        assert!(frente[0].abs() < E && frente[1].abs() < E && (frente[2] - r).abs() < E);
        for fase in (0..360).step_by(30) {
            assert!((length(polar_point(r, fase as f64, TILT)) - r).abs() < E);
        }
        assert!(r > ring_reach() + 0.03);
        let parado = on_planet([0.0, 1.0, 0.0], 137.0, TILT);
        for i in 0..3 {
            assert!((parado[i] - eixo[i]).abs() < E, "o polo fica parado enquanto o planeta gira");
        }
    }

    #[test]
    fn flutuacao_vai_reto_para_cima_com_qualquer_inclinacao() {
        let up = 0.05;
        let deslocamento = lift(up, SYS_PITCH, TILT);
        let rolado = rot_z(deslocamento, TILT);
        let mundo = motion::local(77.0, SYS_PITCH, rolado[0], rolado[1], rolado[2]);
        assert!(mundo[0].abs() < 1e-12 && (mundo[1] - up).abs() < 1e-12 && mundo[2].abs() < 1e-12);
        assert!((follow(FOLLOW, ATUALIZA_A_CADA as f64) - FOLLOW).abs() < E, "um quadro normal anda a fração do quadro");
        assert!((follow(FOLLOW, ATUALIZA_A_CADA as f64 * 5.0) - (1.0 - (1.0 - FOLLOW).powi(5))).abs() < E, "quadro lento: mesma sensação");
    }

    #[test]
    fn sol_segue_o_relogio_do_dia() {
        assert!((sun(6000)[1] - 1.0).abs() < E, "meio-dia: sol no alto");
        assert!((sun(18000)[1] + 1.0).abs() < E, "meia-noite: sol embaixo do mundo");
        assert!(sun(12000)[0] < -0.9, "pôr do sol a oeste");
        assert!(sun(0)[0] > 0.9, "nasce a leste");
        for t in (0..48000).step_by(750) {
            assert!((length(sun(t)) - 1.0).abs() < E);
        }
        let (a, b) = (sun(3000), sun(27000));
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < E, "a hora do dia se repete");
        }
    }

    #[test]
    fn lua_emprestada_voa_gira_e_volta() {
        let (voo, total) = (VISIT_FLY as f64, VISIT as f64);
        assert!(VISIT >= 8 * 20, "8 s com o dono");
        assert_eq!(envelope(0.0, voo, voo, total), 0.0);
        assert!((envelope(total / 2.0, voo, voo, total) - 1.0).abs() < E);
        assert_eq!(envelope(total, voo, voo, total), 0.0);
        assert!((envelope(8.0, voo, voo, total) - envelope(8.0, voo, voo, 8.0 + voo)).abs() < E, "voltar mais cedo continua de onde está");
        for d in (0..360).step_by(15) {
            let p = visit_point(10.0, 70.0, -4.0, d as f64);
            assert!(((p[0] - 10.0).hypot(p[2] + 4.0) - VISIT_RADIUS).abs() < E);
            assert!(p[1] - 70.0 > 0.25, "por cima dos olhos, sem atravessar a cabeça");
        }
        assert!(can_lend(false, false));
        assert!(!can_lend(true, false), "uma lua emprestada por vez");
        assert!(!can_lend(false, true), "no eclipse a lua está ocupada");
    }

    #[test]
    fn no_eclipse_a_lua_pequena_cobre_o_sol_para_os_olhos_do_dono() {
        let olho = [3.0, 71.62, -2.0];
        let palco = eclipse_stage(olho[0], olho[1], olho[2], 30.0);
        let (planeta, sol, cruzamento) = (palco[0], palco[1], palco[2]);
        let (ao_sol, ao_cruzamento) = (minus(sol, olho), minus(cruzamento, olho));
        assert!((length(ao_cruzamento) - TRANSIT_DISTANCE).abs() < E);
        let cos = (ao_sol[0] * ao_cruzamento[0] + ao_sol[1] * ao_cruzamento[1] + ao_sol[2] * ao_cruzamento[2]) / length(ao_sol) / length(ao_cruzamento);
        assert!((cos - 1.0).abs() < 1e-9, "o cruzamento fica na linha dos olhos ao sol");
        assert!(planeta[1] < olho[1] && length(minus(planeta, olho)) > 1.5, "o planeta desce à frente dos olhos");
        let na_totalidade = transit(planeta, cruzamento, olho, 0.0);
        for i in 0..3 {
            assert!((na_totalidade[i] - cruzamento[i]).abs() < 1e-9, "na totalidade a lua está na frente do sol");
        }
        let raio = length(minus(cruzamento, planeta));
        for d in (-180..=180).step_by(20) {
            let p = transit(planeta, cruzamento, olho, d as f64);
            assert!((length(minus(p, planeta)) - raio).abs() < 1e-9, "a lua gira em volta do planeta");
            assert!(length(minus(p, olho)) > 1.0, "e nunca passa no rosto do dono");
        }
        let (antes, depois) = (transit(planeta, cruzamento, olho, -1.0), transit(planeta, cruzamento, olho, 1.0));
        let mov = minus(depois, antes);
        let ponto = (mov[0] * ao_cruzamento[0] + mov[1] * ao_cruzamento[1] + mov[2] * ao_cruzamento[2]) / length(mov) / length(ao_cruzamento);
        assert!(ponto.abs() < 1e-9, "cruza a linha de visão de lado");
        assert!(TOTALITY > 0 && TOTALITY < ECLIPSE_TICKS && ECLIPSE_IDLE == 12 * 20);
    }
}
