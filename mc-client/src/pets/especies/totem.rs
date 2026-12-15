//! Totem dos Espíritos: um totem de madeira com três rostos empilhados (Sol, Lua e Trovão) de olhos acesos que fica onde
//! está e só pula atrás do dono quando ele se afasta; cada rosto gira sozinho e dá umas espiadas. Pular: a roda dos
//! espíritos (três rostos de frente = Bênção); agachar: batucada; clique direito: embaralha a ordem dos rostos; clique
//! esquerdo: o rosto de cima vira para o dono e "profetiza". Parado 10 s: os olhos apagam um a um e uma alma sobe.

use crate::pets::base::{Base, Particula, Sorteio, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

/// Os espíritos pelo índice: também a primeira pilha, de baixo para cima.
const SOL: usize = 0;
const LUA: usize = 1;
const TROVAO: usize = 2;
const FACES: usize = 3;
/// Osso e caixa de cada espírito no modelo (os olhos são <caixa>_olho_e/_d e a boca <caixa>_boca).
const BONE: [&str; FACES] = ["rosto1", "rosto2", "rosto3"];
const FACE: [&str; FACES] = ["sol", "lua", "trovao"];
const NEVER: i64 = -1_000_000;

// ---- seguir (blocos, ticks) ----
/// Só pula enquanto estiver mais longe do que isto do lugar dele (o que a regra do lobo deu).
const STOP_AT: f64 = 0.6;
/// Um pulo cobre meio bloco perto e até 3 blocos quando o dono se afasta; além de DASH some e se monta de novo.
const HOP_MIN: f64 = 0.5;
const HOP_MAX: f64 = 3.0;
const DASH: f64 = 9.0;
const HOP_TICKS: i64 = 10;
const FAST_HOP_TICKS: i64 = 8;

// ---- a pilha de rostos ----
/// Cada rosto segue a base este tanto de quadros depois por rosto abaixo dele (meio quadro = um tique).
const LAG: f64 = 0.5;
const MAX_GAP: f64 = 0.15;
/// Um rosto que perdeu o de baixo (o clique do dono) cai com isto (blocos por tick²).
const GRAVITY: f64 = 0.045;
/// Na chegada cada rosto cai de DROP blocos, ARRIVE_GAP ticks depois do de baixo.
const DROP: f64 = 0.8;
const DROP_GRAVITY: f64 = 0.065;
const ARRIVE_FIRST: i64 = 4;
const ARRIVE_GAP: i64 = 6;
/// O clique do dono: um rosto sai para o lado, sobe por cima dos outros e pousa no topo.
const SWAP_TICKS: i64 = 18;
const SWAP_OUT: f64 = 0.5;
const SWAP_OVER: f64 = 0.22;

// ---- a roda dos espíritos ----
/// Rolos: graus por tick (um pouco mais rápido a cada rosto acima), ticks para chegar nisso, ticks de freada,
/// a freada mais cedo do rolo de baixo e o intervalo por rolo.
const REEL_SPEED: f64 = 52.0;
const REEL_SPEED_STEP: f64 = 4.0;
const REEL_SPIN_UP: f64 = 6.0;
const REEL_BRAKE: f64 = 10.0;
const REEL_FIRST: f64 = 12.0;
const REEL_GAP: f64 = 9.0;
const ROLL_HOLD: i64 = 16;

// ---- a batucada: um passo a cada 4 ticks, dois compassos de 8 passos e a batida final ----
const STEP_TICKS: i64 = 4;
const FINALE: i64 = 16;
const GROOVE: [&str; FACES] = [
    "..x...x...x..xxxx", // Sol: caixa
    ".x.x.x.x.x.x.x..x", // Lua: chocalho
    "x...x.x.x...x...x", // Trovão: surdo
];

// ---- falar, dormir, esperas ----
const MOUTH: [f64; 9] = [2.2, 0.9, 1.8, 1.0, 2.4, 0.8, 1.7, 1.0, 1.0];
const SLEEP_TICKS: i64 = 200;
const TALK_TICKS: i64 = 50;
const CELEBRATE_TICKS: i64 = 40;
const ROLL_COOLDOWN: i64 = 160;
const DRUM_COOLDOWN: i64 = 90;
const PROPHECY_COOLDOWN: i64 = 100;
const SWAP_COOLDOWN: i64 = 80;
const GOLD: u32 = 0xFFD27A;
const MOSS: u32 = 0x657A55;
const SOUL: u32 = 0x7FD9E6;

/// Um rolo da roda: um ângulo a partir da frente do totem (graus, sem dobrar). Acelera por spin_up ticks, gira a
/// speed, começa a frear em brake_at e para brake ticks depois em 90 * stop graus (stop 0 = de frente).
#[derive(Clone, Copy, Debug)]
struct Reel {
    start: f64,
    dir: f64,
    speed: f64,
    spin_up: f64,
    brake: f64,
    brake_at: f64,
    stop: i32,
}

impl Reel {
    fn end(&self) -> f64 {
        self.brake_at + self.brake
    }

    fn angle(&self, t: f64) -> f64 {
        self.start + self.dir * self.travelled(t)
    }

    /// Graus andados desde o começo da roda: nunca para trás, e menos de 180 graus por quadro para o cliente girar no sentido certo.
    fn travelled(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t <= self.spin_up {
            return self.speed * t * t / (2.0 * self.spin_up);
        }
        if t <= self.brake_at {
            return self.speed * self.spin_up / 2.0 + self.speed * (t - self.spin_up);
        }
        let d = t.min(self.end()) - self.brake_at;
        self.speed * self.spin_up / 2.0 + self.speed * (self.brake_at - self.spin_up) + self.speed * d - self.speed * d * d / (2.0 * self.brake)
    }
}

/// Um rolo que começa em start, freia não antes de earliest (e menos de uma volta depois) e para no quarto stop.
fn reel(start: f64, dir: f64, speed: f64, spin_up: f64, brake: f64, earliest: f64, stop: i32) -> Reel {
    let need = modulo(dir * (90.0 * stop as f64 - start), 360.0);
    let travelled = speed * earliest - speed * spin_up / 2.0 + speed * brake / 2.0;
    Reel { start, dir, speed, spin_up, brake, brake_at: earliest + modulo(need - travelled, 360.0) / speed, stop }
}

/// Onde um rolo para: de frente metade das vezes, senão um dos outros três quartos.
fn reel_stop(s: &mut Sorteio) -> i32 {
    if s.f() < 0.5 { 0 } else { 1 + s.int(3) as i32 }
}

/// Bênção dos Espíritos: todo rolo da roda parou de frente.
fn blessed(reels: &[Option<Reel>]) -> bool {
    reels.iter().all(|r| r.is_some_and(|r| r.stop == 0))
}

/// A nova ordem quando o rosto do lugar from pula para o topo: os outros mantêm a ordem e descem um lugar.
fn leap(order: &[usize; FACES], from: usize) -> [usize; FACES] {
    let mut out = [0; FACES];
    let mut n = 0;
    for (i, &f) in order.iter().enumerate() {
        if i != from {
            out[n] = f;
            n += 1;
        }
    }
    out[n] = order[from];
    out
}

/// Se um rosto bate neste passo da batucada.
fn hits(face: usize, step: i64) -> bool {
    step >= 0 && GROOVE[face].as_bytes().get(step as usize) == Some(&b'x')
}

/// Quanto um pulo anda quando o lugar está a distance: meio bloco perto, mais longe quanto mais longe (nunca além dele).
fn hop_length(distance: f64) -> f64 {
    distance.min(HOP_MIN.max(HOP_MAX.min(0.5 + (distance - 1.2) * 0.6)))
}

/// A altura de um pulo: um pouco mais nos longos e o bastante para subir no que pousa.
fn hop_height(length: f64, rise: f64) -> f64 {
    1.2_f64.min(0.18 + 0.1 * length + rise.max(0.0) * 0.8)
}

/// Progresso do voo 0..1, h ticks depois de o pulo começar (os 2 primeiros ticks são o agachar).
fn flight(h: f64, ticks: i64) -> f64 {
    ((h - 2.0) / (ticks as f64 - 2.0)).clamp(0.0, 1.0)
}

/// A escala de altura da base h ticks depois de um pulo: agacha, estica na saída, achata na chegada, quica e assenta.
fn squash(h: f64, ticks: i64) -> f64 {
    let n = ticks as f64;
    if h < 0.0 {
        1.0
    } else if h < 2.0 {
        0.8
    } else if h < 4.0 {
        1.16
    } else if h < n - 1.0 {
        1.05
    } else if h < n + 1.0 {
        0.76
    } else if h < n + 3.0 {
        1.06
    } else {
        1.0
    }
}

/// Quanto um rosto ainda está no alto enquanto cai na chegada, tau ticks depois de aparecer.
fn drop_lift(tau: f64) -> f64 {
    if tau <= 0.0 { DROP } else { (DROP - 0.5 * DROP_GRAVITY * tau * tau).max(0.0) }
}

fn modulo(a: f64, m: f64) -> f64 {
    let r = a % m;
    if r < 0.0 { r + m } else { r }
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Sopro de partículas no formato curto do original: (quantos, espalha igual nos três eixos, velocidade).
#[allow(clippy::too_many_arguments)]
fn sopro(b: &mut Base, tipo: Particula, p: [f64; 3], quantos: u32, espalha: f64, velocidade: f64, rgb: u32) {
    b.particle(tipo, p[0], p[1], p[2], quantos, espalha, espalha, espalha, velocidade, rgb);
}

pub struct Totem {
    // modelo
    base_bone: usize,
    base_part: usize,
    crest: usize,
    wing_left: usize,
    wing_right: usize,
    rays: [usize; 2],
    bone: [usize; FACES],
    block: [usize; FACES],
    mouth: [usize; FACES],
    eyes: [[usize; 2]; FACES],
    parts_of: [Vec<usize>; FACES],
    /// Alturas da base e de um rosto, em blocos (as do próprio modelo).
    base_h: f64,
    face_h: f64,

    // onde está
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    placed: bool,
    base_turning: bool,
    last_frame: i64,
    /// order[lugar] = o rosto nesse lugar, 0 = sobre a base.
    order: [usize; FACES],
    bottom: [f64; FACES],
    fall_speed: [f64; FACES],
    face_yaw: [f64; FACES],
    face_sy: [f64; FACES],
    face_roll: [f64; FACES],
    lift: [f64; FACES],
    drum_lift: [f64; FACES],
    mouth_open: [f64; FACES],
    falling: [bool; FACES],
    arrived: [bool; FACES],
    hold_until: [i64; FACES],
    thud_at: [i64; FACES],
    hit_at: [i64; FACES],
    /// O topo da base (sem achatar) nos últimos quadros, para os rostos que a seguem atrasados.
    history: [f64; 6],
    history_at: usize,
    /// Ticks descansando no lugar (os olhos apagam depois de SLEEP_TICKS).
    rest_ticks: i64,
    stack_top: f64,
    /// arrive_at: a entrada está tocando (NEVER quando todo rosto pousou). vanish_at: escondido, monta de novo 4 ticks depois.
    arrive_at: i64,
    vanish_at: i64,
    retry_at: i64,
    kick_at: i64,

    // pulos
    hopping: bool,
    hop_at: i64,
    land_at: i64,
    hop_ticks: i64,
    from_x: f64,
    from_y: f64,
    from_z: f64,
    to_x: f64,
    to_y: f64,
    to_z: f64,
    hop_height: f64,
    hop_yaw: f64,

    // olhar em volta
    glance: [f64; FACES],
    glance_at: [i64; FACES],
    blink_at: [i64; FACES],
    blink_until: [i64; FACES],

    // a roda
    rolling: bool,
    roll_at: i64,
    roll_done_at: i64,
    celebrate_at: i64,
    reels: [Option<Reel>; FACES],
    reel_stopped: [bool; FACES],

    // a batucada
    drumming: bool,
    drum_finish: bool,
    next_step_at: i64,
    drum_step: i64,

    // o clique do dono
    leaper: Option<usize>,
    swap_side: f64,
    swap_at: i64,
    swap_order: [usize; FACES],
    swap_from_y: f64,
    swap_yaw0: f64,
    leap_x: f64,
    leap_z: f64,

    // a profecia
    talk_face: Option<usize>,
    talk_at: i64,

    // descanso
    dozing: bool,
    eyes_off: usize,
    eye_step_at: i64,
    soul_at: i64,
    ambient_at: i64,
    flutter_at: i64,
    sleep_order: [usize; 6],
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let base_part = rig.part("base");
    let mut bone = [0; FACES];
    let mut block = [0; FACES];
    let mut mouth = [0; FACES];
    let mut eyes = [[0; 2]; FACES];
    let mut parts_of: [Vec<usize>; FACES] = [Vec::new(), Vec::new(), Vec::new()];
    for f in 0..FACES {
        bone[f] = rig.bone(BONE[f]);
        block[f] = rig.part(FACE[f]);
        mouth[f] = rig.part(&format!("{}_boca", FACE[f]));
        eyes[f] = [rig.part(&format!("{}_olho_e", FACE[f])), rig.part(&format!("{}_olho_d", FACE[f]))];
        let osso = bone[f];
        parts_of[f] = (0..rig.parts()).filter(|&i| rig.model.parts[i].bone == osso).collect();
    }
    let base_h = rig.model.parts[base_part].size[1];
    let face_h = rig.model.parts[block[SOL]].size[1];
    let mut glance_at = [0; FACES];
    let mut blink_at = [0; FACES];
    for f in 0..FACES {
        glance_at[f] = 40 + b.sorteio.int(90) as i64;
        blink_at[f] = 60 + b.sorteio.int(140) as i64;
    }
    let flutter_at = 120 + b.sorteio.int(120) as i64;
    let ambient_at = 80 + b.sorteio.int(80) as i64;
    Box::new(Totem {
        base_bone: rig.bone("base"),
        base_part,
        crest: rig.part("penacho"),
        wing_left: rig.part("asa_e"),
        wing_right: rig.part("asa_d"),
        rays: [rig.part("sol_raio_a"), rig.part("sol_raio_b")],
        bone,
        block,
        mouth,
        eyes,
        parts_of,
        base_h,
        face_h,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        yaw: 0.0,
        placed: false,
        base_turning: false,
        last_frame: NEVER,
        order: [SOL, LUA, TROVAO],
        bottom: [0.0; FACES],
        fall_speed: [0.0; FACES],
        face_yaw: [0.0; FACES],
        face_sy: [1.0; FACES],
        face_roll: [0.0; FACES],
        lift: [0.0; FACES],
        drum_lift: [0.0; FACES],
        mouth_open: [1.0; FACES],
        falling: [false; FACES],
        arrived: [false; FACES],
        hold_until: [NEVER; FACES],
        thud_at: [NEVER; FACES],
        hit_at: [NEVER; FACES],
        history: [0.0; 6],
        history_at: 0,
        rest_ticks: 0,
        stack_top: 0.0,
        arrive_at: NEVER,
        vanish_at: NEVER,
        retry_at: NEVER,
        kick_at: NEVER,
        hopping: false,
        hop_at: NEVER,
        land_at: NEVER,
        hop_ticks: HOP_TICKS,
        from_x: 0.0,
        from_y: 0.0,
        from_z: 0.0,
        to_x: 0.0,
        to_y: 0.0,
        to_z: 0.0,
        hop_height: 0.0,
        hop_yaw: 0.0,
        glance: [0.0; FACES],
        glance_at,
        blink_at,
        blink_until: [NEVER; FACES],
        rolling: false,
        roll_at: NEVER,
        roll_done_at: NEVER,
        celebrate_at: NEVER,
        reels: [None; FACES],
        reel_stopped: [false; FACES],
        drumming: false,
        drum_finish: false,
        next_step_at: 0,
        drum_step: 0,
        leaper: None,
        swap_side: 1.0,
        swap_at: NEVER,
        swap_order: [SOL, LUA, TROVAO],
        swap_from_y: 0.0,
        swap_yaw0: 0.0,
        leap_x: 0.0,
        leap_z: 0.0,
        talk_face: None,
        talk_at: NEVER,
        dozing: false,
        eyes_off: 0,
        eye_step_at: NEVER,
        soul_at: NEVER,
        ambient_at,
        flutter_at,
        sleep_order: [0, 1, 2, 3, 4, 5],
    })
}

impl Totem {
    // ================= a vida =================

    /// Onde ele (re)aparece: no lugar dele, senão ao lado; None quando não há chão ali.
    fn spot(&self, b: &Base, m: &Mundo) -> Option<[f64; 3]> {
        const TRIES: [[f64; 2]; 5] = [[0.0, 0.0], [0.6, 0.0], [-0.6, 0.0], [0.0, 0.6], [0.0, -0.6]];
        for at in TRIES {
            let p = motion::beside(b.ax, b.az, b.ayaw, at[0], at[1]);
            let g = Self::landing(m, p[0], p[1], b.ay + 1.25);
            if !g.is_nan() {
                return Some([p[0], g, p[1]]);
            }
        }
        None
    }

    /// O chão onde ele pode ficar (procurando para baixo de from_y), ou NaN quando não há perto ou o totem ficaria dentro de uma parede.
    fn landing(m: &Mundo, tx: f64, tz: f64, from_y: f64) -> f64 {
        let g = m.chao(tx, from_y, tz, 6.0);
        if !g.is_nan() && m.livre(tx, g + 0.3, tz) && m.livre(tx, g + 1.2, tz) { g } else { f64::NAN }
    }

    fn arriving(&self) -> bool {
        self.arrive_at != NEVER
    }

    // ================= seguir =================

    fn follow(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        if self.hopping || self.leaper.is_some() || self.arriving() || t < self.retry_at {
            return;
        }
        if t - self.land_at < 2 {
            return; // um quadro no chão: o achatar da chegada
        }
        let (dx, dz) = (b.ax - self.x, b.az - self.z);
        let d = dx.hypot(dz);
        if d > DASH || (b.ay - self.y).abs() > 6.0 {
            self.vanish(b, rig, t);
            return;
        }
        // a regra do lobo decide quando e para onde: só pula enquanto está fora do lugar dele
        if d <= STOP_AT || d < 1e-3 {
            return;
        }
        if self.drumming {
            if d < 4.0 {
                return;
            }
            self.end_drum();
        }
        self.start_hop(b, m, t, dx, dz, d);
    }

    fn start_hop(&mut self, b: &Base, m: &Mundo, t: i64, dx: f64, dz: f64, d: f64) {
        let from = b.ay.max(self.y) + 1.25;
        let len = hop_length(d);
        let (mut tx, mut tz) = (self.x + dx / d * len, self.z + dz / d * len);
        let mut ty = Self::landing(m, tx, tz, from);
        if ty.is_nan() {
            // uma parede ou um buraco ali: um pulo mais curto direto para o lugar dele
            let (wx, wz) = (b.ax - self.x, b.az - self.z);
            let wd = wx.hypot(wz);
            if wd < 1.3 {
                self.retry_at = t + 10;
                return;
            }
            let l2 = (wd - 1.0).min(hop_length(wd));
            tx = self.x + wx / wd * l2;
            tz = self.z + wz / wd * l2;
            ty = Self::landing(m, tx, tz, from);
            if ty.is_nan() {
                self.retry_at = t + 10;
                return;
            }
        }
        self.from_x = self.x;
        self.from_y = self.y;
        self.from_z = self.z;
        self.to_x = tx;
        self.to_y = ty;
        self.to_z = tz;
        self.hop_ticks = if d > 4.0 { FAST_HOP_TICKS } else { HOP_TICKS };
        self.hop_height = hop_height((tx - self.x).hypot(tz - self.z), ty - self.y);
        self.hop_yaw = motion::yaw_to(tx - self.x, tz - self.z);
        self.hop_at = t;
        self.hopping = true;
    }

    /// Um pulo no lugar, para a bênção.
    fn jump(&mut self, t: i64, height: f64) {
        if self.hopping || self.leaper.is_some() {
            return;
        }
        self.from_x = self.x;
        self.to_x = self.x;
        self.from_y = self.y;
        self.to_y = self.y;
        self.from_z = self.z;
        self.to_z = self.z;
        self.hop_ticks = 12;
        self.hop_height = height;
        self.hop_yaw = self.yaw;
        self.hop_at = t;
        self.hopping = true;
    }

    fn hop(&mut self, b: &mut Base, t: i64) {
        if !self.hopping {
            return;
        }
        let h = (t - self.hop_at) as f64;
        let f = flight(h, self.hop_ticks);
        self.x = self.from_x + (self.to_x - self.from_x) * f;
        self.z = self.from_z + (self.to_z - self.from_z) * f;
        self.y = self.from_y + (self.to_y - self.from_y) * f + self.hop_height * 4.0 * f * (1.0 - f);
        self.yaw = motion::turn_towards(self.yaw, self.hop_yaw, 40.0);
        if h < self.hop_ticks as f64 {
            return;
        }
        self.hopping = false;
        self.land_at = t;
        self.x = self.to_x;
        self.y = self.to_y;
        self.z = self.to_z;
        b.particle(Particula::Po, self.x, self.y + 0.05, self.z, 4, 0.15, 0.02, 0.15, 0.0, MOSS);
    }

    /// Parado, a base vira devagar para o dono (a "frente" dos rostos); espera uma volta de verdade para uns passos de lado não mexerem em nada.
    fn turn_base(&mut self, b: &Base) {
        if self.hopping || (b.ox - self.x).hypot(b.oz - self.z) < 0.6 {
            return;
        }
        let want = motion::yaw_to(b.ox - self.x, b.oz - self.z);
        let off = motion::wrap(want - self.yaw).abs();
        if off > 15.0 {
            self.base_turning = true;
        }
        if !self.base_turning {
            return;
        }
        self.yaw = motion::turn_towards(self.yaw, want, 6.0);
        if off < 1.5 {
            self.base_turning = false;
        }
    }

    /// Longe demais: sobe numa nuvem de almas e volta se montando perto do dono.
    fn vanish(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if self.leaper.is_some() {
            self.finish_swap(b, false);
        }
        self.stop_everything(rig);
        self.puff(b, self.x, self.y + 0.8, self.z);
        self.vanish_at = t;
        self.arrive_at = NEVER;
        for i in 0..rig.parts() {
            rig.hide(i, true);
        }
    }

    fn stop_everything(&mut self, rig: &mut Rig) {
        self.rolling = false;
        self.roll_done_at = NEVER;
        self.reels = [None; FACES];
        if self.celebrate_at != NEVER {
            for f in 0..FACES {
                rig.glow(self.block[f], None);
            }
        }
        self.celebrate_at = NEVER;
        self.end_drum();
        self.talk_face = None;
        self.face_roll = [0.0; FACES];
    }

    /// A entrada: a base aparece e cada rosto cai do alto sobre o de baixo, girando. Termina quando todo rosto pousou.
    fn arrival(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if self.arrive_at == NEVER {
            return;
        }
        let a = t - self.arrive_at;
        if a < 0 {
            return;
        }
        if rig.hidden(self.base_part) {
            rig.hide(self.base_part, false);
        }
        let mut done = true;
        for s in 0..FACES {
            let f = self.order[s];
            let start = ARRIVE_FIRST + ARRIVE_GAP * s as i64;
            if a < start {
                self.lift[f] = DROP;
                done = false;
                continue;
            }
            if !self.arrived[f] {
                self.arrived[f] = true;
                for &i in &self.parts_of[f] {
                    if i != self.crest {
                        rig.hide(i, false);
                    }
                }
            }
            if self.lift[f] <= 0.0 {
                continue;
            }
            self.lift[f] = drop_lift((a - start) as f64);
            if self.lift[f] <= 0.0 {
                self.thud(b, f, t);
            } else {
                done = false;
            }
        }
        if done {
            self.arrive_at = NEVER;
        }
    }

    // ================= a roda dos espíritos =================

    fn start_roll(&mut self, b: &mut Base) {
        let age = b.age;
        self.rolling = true;
        self.roll_at = age + (age & 1);
        self.roll_done_at = NEVER;
        for s in 0..FACES {
            let f = self.order[s];
            let stop = reel_stop(&mut b.sorteio);
            let slot = s as f64;
            self.reels[f] = Some(reel(
                motion::wrap(self.face_yaw[f] - self.yaw),
                if f == LUA { -1.0 } else { 1.0 },
                REEL_SPEED + REEL_SPEED_STEP * slot,
                REEL_SPIN_UP,
                REEL_BRAKE,
                REEL_FIRST + REEL_GAP * slot,
                stop,
            ));
            self.reel_stopped[f] = false;
        }
        sopro(b, Particula::Runa, [self.x, self.y + 1.0, self.z], 14, 0.3, 0.7, 0);
    }

    fn roll(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if !self.rolling {
            return;
        }
        let rt = (t - self.roll_at) as f64;
        let mut spinning = false;
        for s in 0..FACES {
            let f = self.order[s];
            let Some(r) = self.reels[f] else { continue };
            if !self.reel_stopped[f] && rt >= r.end() {
                self.reel_stopped[f] = true;
                self.reel_stopped_at(b, rig, t, f, r.stop == 0);
            }
            spinning |= !self.reel_stopped[f];
        }
        if !spinning && self.roll_done_at == NEVER {
            self.roll_done_at = t;
            if blessed(&self.reels) {
                self.celebrate_at = t;
                self.jump(t, 0.45);
            }
        }
        if self.roll_done_at != NEVER && t - self.roll_done_at >= ROLL_HOLD {
            self.rolling = false;
            self.roll_done_at = NEVER;
            self.reels = [None; FACES];
        }
    }

    fn reel_stopped_at(&mut self, b: &mut Base, rig: &Rig, t: i64, f: usize, front: bool) {
        self.hit_at[f] = t;
        let p = rig.world(self.bone[f], 0.0, self.face_h * 0.55, 0.3);
        if front {
            sopro(b, Particula::Po, p, 5, 0.12, 0.02, GOLD);
        } else {
            sopro(b, Particula::Fumaca, p, 3, 0.08, 0.01, 0);
        }
    }

    /// Bênção dos Espíritos: fogos, contorno dourado, o sol girando e um pulinho feliz.
    fn celebrate(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if self.celebrate_at == NEVER {
            return;
        }
        let c = t - self.celebrate_at;
        if c == 0 {
            sopro(b, Particula::Faisca, [self.x, self.stack_top + 0.2, self.z], 26, 0.25, 0.12, 0);
            sopro(b, Particula::Po, [self.x, self.stack_top, self.z], 30, 0.35, 0.45, 0xE8D44D);
            for f in 0..FACES {
                rig.glow(self.block[f], Some(GOLD));
            }
            let up = self.emote_up();
            b.emote("✦", GOLD, 40, up);
        }
        if c == 10 {
            sopro(b, Particula::Faisca, [self.x, self.stack_top + 0.5, self.z], 14, 0.4, 0.08, 0);
        }
        if c >= CELEBRATE_TICKS {
            for f in 0..FACES {
                rig.glow(self.block[f], None);
            }
            self.celebrate_at = NEVER;
        }
    }

    // ================= a batucada =================

    fn start_drum(&mut self, b: &Base) {
        self.drumming = true;
        self.drum_finish = false;
        self.drum_step = -1;
        self.next_step_at = b.age + (b.age & 1) + 2; // um quadro de impulso antes da primeira batida
    }

    fn end_drum(&mut self) {
        self.drumming = false;
        self.drum_finish = false;
        self.drum_lift = [0.0; FACES];
    }

    fn drum(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        if !self.drumming {
            return;
        }
        if t >= self.next_step_at {
            self.drum_step = if self.drum_finish { FINALE } else { self.drum_step + 1 };
            let step = self.drum_step;
            self.beat(b, rig, t, step);
            self.next_step_at += STEP_TICKS;
            if self.drum_step >= FINALE {
                self.end_drum();
                return;
            }
        }
        let next = if self.drum_finish { FINALE } else { self.drum_step + 1 };
        let soon = self.next_step_at - t <= 2;
        for f in 0..FACES {
            self.drum_lift[f] = if soon && hits(f, next) { 0.07 } else { 0.0 };
        }
    }

    fn beat(&mut self, b: &mut Base, rig: &Rig, t: i64, step: i64) {
        let finale = step >= FINALE;
        for f in 0..FACES {
            if !hits(f, step) {
                continue;
            }
            self.hit_at[f] = t;
            let p = rig.world(self.bone[f], 0.0, self.face_h * 0.5, 0.3);
            if f == TROVAO {
                self.kick_at = t;
                for side in [-1.0, 1.0] {
                    let w = rig.world(self.bone[f], side * self.face_h * 0.9, self.face_h * 0.6, -0.05);
                    sopro(b, Particula::Faisca, w, 2, 0.05, 0.0, 0);
                }
            }
            // a cor da nota não existe na 1.8.9: sai a nota comum
            sopro(b, Particula::Nota, [p[0], p[1] + self.face_h * 0.7, p[2]], 1, 0.0, 0.0, 0);
        }
        if finale {
            sopro(b, Particula::Nota, [self.x, self.stack_top + 0.3, self.z], 6, 0.4, 1.0, 0);
            let up = self.emote_up();
            b.emote("♪", GOLD, 24, up);
        }
    }

    // ================= o clique do dono: um rosto pula por cima dos outros =================

    fn start_swap(&mut self, b: &mut Base) {
        if self.leaper.is_some() {
            return;
        }
        let from = if b.chance(0.5) { 0 } else { 1 };
        let f = self.order[from];
        self.leaper = Some(f);
        self.swap_order = leap(&self.order, from);
        self.swap_at = b.age + (b.age & 1);
        self.swap_side = if b.chance(0.5) { 1.0 } else { -1.0 };
        self.swap_from_y = self.bottom[f];
        self.swap_yaw0 = self.face_yaw[f];
        self.leap_x = self.x;
        self.leap_z = self.z;
        for s in (from + 1)..FACES {
            let g = self.order[s];
            self.falling[g] = true;
            self.fall_speed[g] = 0.0;
            self.hold_until[g] = self.swap_at + 5;
        }
    }

    fn finish_swap(&mut self, b: &mut Base, landed: bool) {
        let Some(f) = self.leaper else { return };
        self.order = self.swap_order;
        self.leaper = None;
        if landed {
            let age = b.age;
            self.thud(b, f, age);
        }
    }

    /// O caminho de quem pula: sai para um lado, sobe por cima da pilha, volta por cima e cai nela, girando uma volta.
    fn leaper_path(&mut self, t: i64) {
        let Some(f) = self.leaper else { return };
        let u = ((t - self.swap_at) as f64 / SWAP_TICKS as f64).clamp(0.0, 1.0);
        let (out, up);
        if u < 0.25 {
            out = SWAP_OUT * motion::smooth(u / 0.25);
            up = self.swap_from_y + 0.05 * motion::hump(u, 0.25);
        } else if u < 0.8 {
            out = SWAP_OUT;
            up = self.swap_from_y + (self.stack_top + SWAP_OVER - self.swap_from_y) * motion::smooth((u - 0.25) / 0.55);
        } else {
            let v = (u - 0.8) / 0.2;
            out = SWAP_OUT * (1.0 - motion::smooth(v));
            up = self.stack_top + SWAP_OVER * (v * std::f64::consts::PI / 2.0).cos();
        }
        let off = motion::local(self.yaw, 0.0, self.swap_side * out, 0.0, 0.0);
        self.leap_x = self.x + off[0];
        self.leap_z = self.z + off[2];
        self.bottom[f] = up;
        self.face_yaw[f] = self.swap_yaw0 + self.swap_side * 360.0 * motion::smooth(u);
    }

    // ================= a profecia =================

    fn prophesy(&mut self, b: &Base) {
        self.talk_face = Some(self.order[FACES - 1]);
        self.talk_at = b.age + (b.age & 1);
    }

    /// O rosto de cima vira para o dono, os olhos apagam e acendem, ele se inclina e fala.
    fn talk(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        self.mouth_open = [1.0; FACES];
        self.face_roll = [0.0; FACES];
        let Some(f) = self.talk_face else { return };
        let k = t - self.talk_at;
        if k >= TALK_TICKS {
            self.talk_face = None;
            return;
        }
        let kf = k as f64;
        self.face_roll[f] = 10.0 * motion::smooth(kf / 6.0) * (1.0 - motion::smooth((kf - 40.0) / 8.0));
        if k < 10 {
            return;
        }
        let syllable = ((k - 10) / 2) as usize;
        if syllable < MOUTH.len() {
            self.mouth_open[f] = MOUTH[syllable];
            let p = rig.world(self.bone[f], 0.0, self.face_h * 0.35, 0.3);
            if k % 4 == 2 {
                sopro(b, Particula::Runa, [p[0], p[1] + self.face_h * 0.4, p[2]], 4, 0.25, 0.5, 0);
            }
        }
    }

    // ================= descanso, olhadas, piscadas =================

    fn busy(&self) -> bool {
        self.rolling || self.drumming || self.hopping || self.leaper.is_some() || self.talk_face.is_some() || self.celebrate_at != NEVER || self.arriving()
    }

    /// Descansando 10 s: os olhos apagam um a um e uma alma sobe de vez em quando; acendem de novo um a um.
    fn rest(&mut self, b: &mut Base, t: i64) {
        self.rest_ticks = if b.pet_walking || self.hopping { 0 } else { self.rest_ticks + ATUALIZA_A_CADA };
        let sleepy = self.rest_ticks >= SLEEP_TICKS && !self.busy();
        if sleepy != self.dozing {
            self.dozing = sleepy;
            self.eye_step_at = t;
        }
        if self.dozing {
            if self.eyes_off < 6 && t >= self.eye_step_at {
                if self.eyes_off == 0 {
                    for i in (1..self.sleep_order.len()).rev() {
                        let j = b.sorteio.int(i + 1);
                        self.sleep_order.swap(i, j);
                    }
                }
                self.eyes_off += 1;
                self.eye_step_at = t + 16;
                if self.eyes_off == 6 {
                    self.soul_at = t + 20;
                }
            }
            if self.eyes_off > 0 && t >= self.soul_at {
                b.particle(Particula::Po, self.x, self.stack_top + 0.1, self.z, 1, 0.0, 0.0, 0.0, 0.045, SOUL);
                self.soul_at = t + 50 + b.sorteio.int(70) as i64;
            }
        } else if self.eyes_off > 0 && t >= self.eye_step_at {
            self.eyes_off -= 1;
            self.eye_step_at = t + 2;
        }
    }

    /// Vida pequena quando nada acontece: olhadas de lado, piscadas, um bater de asas, uma faísca de cada espírito.
    fn idle(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        for f in 0..FACES {
            if t >= self.glance_at[f] {
                self.glance[f] = if b.chance(0.45) { 0.0 } else { (if b.chance(0.5) { 1.0 } else { -1.0 }) * (25 + b.sorteio.int(40)) as f64 };
                self.glance_at[f] = t + 50 + b.sorteio.int(90) as i64;
            }
            if t >= self.blink_at[f] {
                self.blink_until[f] = t + 2;
                self.blink_at[f] = t + 80 + b.sorteio.int(140) as i64;
            }
        }
        if t >= self.flutter_at && t - self.flutter_at > 12 {
            self.flutter_at = t + 100 + b.sorteio.int(140) as i64;
        }
        if t < self.ambient_at {
            return;
        }
        self.ambient_at = t + 70 + b.sorteio.int(90) as i64;
        if self.eyes_off > 0 || self.busy() {
            return;
        }
        let f = b.sorteio.int(FACES);
        let p = rig.world(self.bone[f], 0.0, self.face_h * 0.55, 0.0);
        match f {
            SOL => sopro(b, Particula::Po, p, 3, 0.25, 0.02, GOLD),
            LUA => b.particle(Particula::Po, p[0], p[1] + self.face_h * 0.4, p[2], 1, 0.0, 0.0, 0.0, 0.02, 0xE8F0FF),
            _ => {
                let lado = if b.chance(0.5) { 1.0 } else { -1.0 };
                let w = rig.world(self.bone[f], lado * self.face_h * 0.9, self.face_h * 0.6, -0.05);
                sopro(b, Particula::Faisca, w, 3, 0.08, 0.05, 0);
            }
        }
    }

    // ================= a pose de cada quadro =================

    fn pose(&mut self, b: &mut Base, rig: &mut Rig, t: i64, dt: f64) {
        let grow = if self.arrive_at != NEVER && t - self.arrive_at < 4 { 1.12 } else { 1.0 };
        let sy = squash((t - self.hop_at) as f64, self.hop_ticks) * if t - self.kick_at < 2 { 0.88 } else { 1.0 };
        let sxz = 1.0 / sy.sqrt();
        rig.pose(self.base_bone, self.x, self.y, self.z, self.yaw, 0.0).scale3(self.base_bone, grow * sxz, grow * sy, grow * sxz);
        for f in 0..FACES {
            let mut fy = 1.0 + (sy - 1.0) * 0.3;
            let (hit, thud) = (t - self.hit_at[f], t - self.thud_at[f]);
            if hit < 2 {
                fy *= 0.86;
            } else if hit < 4 {
                fy *= 1.05;
            }
            if thud < 2 {
                fy *= 0.84;
            } else if thud < 4 {
                fy *= 1.06;
            }
            self.face_sy[f] = fy;
        }
        self.stack(b, t, dt, grow * sy);
        if self.leaper.is_some() {
            self.leaper_path(t);
        }
        self.look(b, t, dt);
        for f in 0..FACES {
            let (s, w) = (self.face_sy[f], 1.0 / self.face_sy[f].sqrt());
            let leaping = self.leaper == Some(f);
            let (px, pz) = if leaping { (self.leap_x, self.leap_z) } else { (self.x, self.z) };
            rig.pose(self.bone[f], px, self.bottom[f], pz, self.face_yaw[f], 0.0).scale3(self.bone[f], w, s, w).roll(self.bone[f], self.face_roll[f]);
        }
        self.details(rig, t);
    }

    /// Os rostos empilhados na base: cada um apoia no de baixo, um tique depois dele por rosto (pousam de baixo para cima), e sobe nas batidas.
    fn stack(&mut self, b: &mut Base, t: i64, dt: f64, base_scale_y: f64) {
        let rest = self.y + self.base_h;
        self.history_at = (self.history_at + 1) % self.history.len();
        self.history[self.history_at] = rest;
        let mut support = self.y + self.base_h * base_scale_y;
        let mut lag_below = 0.0_f64;
        let mut n = 0;
        for s in 0..FACES {
            let f = self.order[s];
            if self.leaper == Some(f) {
                continue;
            }
            n += 1;
            let lag = self.delayed(n as f64 * LAG) - rest;
            let gap = MAX_GAP.min((lag - lag_below).max(0.0));
            lag_below = lag_below.max(lag);
            let mut want = support + gap + self.lift[f] + self.drum_lift[f];
            if self.falling[f] {
                if t < self.hold_until[f] {
                    want = want.max(self.bottom[f]); // fica no ar por um instante, como nos desenhos
                } else {
                    self.fall_speed[f] += GRAVITY * dt;
                    let next = self.bottom[f] - self.fall_speed[f] * dt;
                    if next <= want {
                        self.falling[f] = false;
                        self.fall_speed[f] = 0.0;
                        self.thud(b, f, t);
                    } else {
                        want = next;
                    }
                }
            }
            self.bottom[f] = want;
            support = want + self.face_h * self.face_sy[f];
        }
        self.stack_top = support;
    }

    fn delayed(&self, frames: f64) -> f64 {
        let whole = frames as i64;
        let frac = frames - whole as f64;
        let n = self.history.len() as i64;
        let a = self.history[(self.history_at as i64 - whole).rem_euclid(n) as usize];
        let c = self.history[(self.history_at as i64 - whole - 1).rem_euclid(n) as usize];
        a + (c - a) * frac
    }

    /// Para onde cada rosto olha: quem pula e os rolos são guiados; senão o dono que clicou, a frente com uma olhada de lado.
    fn look(&mut self, b: &Base, t: i64, dt: f64) {
        let turn = dt / ATUALIZA_A_CADA as f64;
        for f in 0..FACES {
            if self.leaper == Some(f) {
                continue; // leaper_path o vira
            }
            if self.lift[f] > 0.0 {
                let slot = self.slot(f);
                self.face_yaw[f] = self.yaw + (if slot % 2 == 0 { 1.0 } else { -1.0 }) * 100.0 * self.lift[f] / DROP;
                continue;
            }
            let rolo = if self.rolling { self.reels[f] } else { None };
            if let Some(r) = rolo {
                let rt = (t - self.roll_at) as f64;
                let settle = if self.reel_stopped[f] { r.dir * 7.0 * motion::hump(rt - r.end(), 6.0) } else { 0.0 };
                self.face_yaw[f] = self.yaw + r.angle(rt) + settle;
                continue;
            }
            let (mut want, mut speed) = (self.yaw + self.glance[f], 9.0);
            if self.talk_face == Some(f) {
                want = motion::yaw_to(b.ox - self.x, b.oz - self.z);
                speed = 30.0;
            } else if self.drumming {
                want = self.yaw;
                speed = 20.0;
            } else if self.eyes_off > 0 {
                want = self.yaw;
                speed = 4.0;
            }
            self.face_yaw[f] = motion::turn_towards(self.face_yaw[f], want, speed * turn);
        }
    }

    fn slot(&self, face: usize) -> usize {
        self.order.iter().position(|&o| o == face).unwrap_or(0)
    }

    /// Olhos (acesos, apagados na profecia, fracos num rolo errado, apagados no descanso, piscando, arregalados na bênção), bocas, raios do sol, asas e penacho.
    fn details(&mut self, rig: &mut Rig, t: i64) {
        let c = if self.celebrate_at == NEVER { -1 } else { t - self.celebrate_at };
        for f in 0..FACES {
            let k = if self.talk_face == Some(f) { t - self.talk_at } else { -1 };
            let dark = (4..8).contains(&k); // a profecia: os olhos apagam (15 -> 0) e acendem de novo
            let blink = dark || (self.eyes_off == 0 && t < self.blink_until[f]);
            let wrong = self.rolling && self.reels[f].is_some_and(|r| r.stop != 0) && self.reel_stopped[f];
            let open = if blink {
                0.15
            } else if (0..30).contains(&c) {
                1.45
            } else {
                1.0
            };
            for e in 0..2 {
                let eye = self.eyes[f][e];
                let light = if dark || self.asleep(f * 2 + e) {
                    0
                } else if wrong {
                    7
                } else {
                    15
                };
                rig.light(eye, light);
                rig.stretch3(eye, 1.0, open, 1.0);
            }
            rig.stretch3(self.mouth[f], 1.0, self.mouth_open[f], 1.0);
        }
        let spin = if c >= 0 { 360.0 * motion::smooth(c as f64 / 30.0) } else { 0.0 };
        for r in self.rays {
            rig.turn(r, 0.0, 0.0, spin);
        }
        let flap = if c >= 0 {
            26.0 * (c as f64 * std::f64::consts::PI / 3.0).sin()
        } else if self.hopping {
            16.0 * ((t - self.hop_at) as f64 * 2.0 * std::f64::consts::PI / self.hop_ticks as f64).sin()
        } else if self.drumming && t - self.hit_at[TROVAO] < 4 {
            18.0
        } else if self.eyes_off >= 4 {
            -12.0
        } else if t >= self.flutter_at && t - self.flutter_at <= 12 {
            12.0 * ((t - self.flutter_at) as f64 * std::f64::consts::PI / 3.0).sin()
        } else {
            0.0
        };
        rig.turn(self.wing_left, 0.0, 0.0, flap);
        rig.turn(self.wing_right, 0.0, 0.0, -flap);
        // o penacho coroa o Trovão só enquanto nada está em cima dele (ou enquanto ele pula para o topo)
        let on_top = match self.leaper {
            Some(l) => l == TROVAO,
            None => self.order[FACES - 1] == TROVAO,
        };
        let crested = !rig.hidden(self.block[TROVAO]) && on_top;
        rig.hide(self.crest, !crested);
        let tilt = if crested && self.hopping { -10.0 * ((t - self.hop_at) as f64 * std::f64::consts::PI / self.hop_ticks as f64).sin() } else { 0.0 };
        rig.turn(self.crest, tilt, 0.0, 0.0);
    }

    fn asleep(&self, eye: usize) -> bool {
        self.sleep_order[..self.eyes_off.min(6)].contains(&eye)
    }

    fn thud(&mut self, b: &mut Base, f: usize, t: i64) {
        self.thud_at[f] = t;
        sopro(b, Particula::Nuvem, [self.x, self.bottom[f], self.z], 3, 0.15, 0.01, 0);
    }

    fn puff(&self, b: &mut Base, px: f64, py: f64, pz: f64) {
        sopro(b, Particula::Po, [px, py, pz], 6, 0.25, 0.02, SOUL);
        sopro(b, Particula::Nuvem, [px, py, pz], 6, 0.2, 0.02, 0);
    }

    /// O balão de emote logo acima do topo do totem (o balão fica no osso da base).
    fn emote_up(&self) -> f64 {
        1.4_f64.max(self.stack_top - self.y + 0.35)
    }
}

impl Especie for Totem {
    /// Perto do dono, escondido: a entrada o monta, a base primeiro e depois um rosto de cada vez caindo na pilha.
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        let spot = self.spot(b, m);
        let nowhere = spot.is_none();
        let s = spot.unwrap_or([b.ax, b.ay, b.az]);
        self.x = s[0];
        self.y = s[1];
        self.z = s[2];
        self.yaw = if (b.ox - self.x).hypot(b.oz - self.z) < 0.2 { b.oyaw } else { motion::yaw_to(b.ox - self.x, b.oz - self.z) };
        self.hopping = false;
        self.hop_at = NEVER;
        self.land_at = NEVER;
        self.retry_at = NEVER;
        self.base_turning = false;
        if self.leaper.is_some() {
            self.finish_swap(b, false);
        }
        self.stop_everything(rig);
        self.history = [self.y + self.base_h; 6];
        let mut top = self.y + self.base_h;
        for s in 0..FACES {
            let f = self.order[s];
            self.bottom[f] = top;
            top += self.face_h;
            self.falling[f] = false;
            self.fall_speed[f] = 0.0;
            self.lift[f] = DROP;
            self.drum_lift[f] = 0.0;
            self.arrived[f] = false;
            self.hold_until[f] = NEVER;
            self.face_yaw[f] = self.yaw;
        }
        self.stack_top = top;
        for i in 0..rig.parts() {
            rig.hide(i, true);
        }
        let age = b.age;
        if nowhere {
            // sem chão perto do dono (voando, caindo): espera escondido e tenta de novo em 10 ticks
            self.arrive_at = NEVER;
            self.vanish_at = age + 6;
        } else {
            self.arrive_at = age + (age & 1);
            self.vanish_at = NEVER;
            if self.placed {
                self.puff(b, self.x, self.y + 0.4, self.z);
            }
        }
        self.placed = true;
        self.pose(b, rig, age, ATUALIZA_A_CADA as f64);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let dt = if self.last_frame == NEVER { ATUALIZA_A_CADA as f64 } else { ((t - self.last_frame) as f64).clamp(1.0, 10.0) };
        self.last_frame = t;
        if self.vanish_at != NEVER {
            if t - self.vanish_at >= 4 {
                self.place(b, rig, m);
            }
            return;
        }
        self.arrival(b, rig, t);
        self.follow(b, rig, m, t);
        self.hop(b, t);
        self.turn_base(b);
        self.roll(b, rig, t);
        self.celebrate(b, rig, t);
        self.drum(b, rig, t);
        if self.leaper.is_some() && t - self.swap_at >= SWAP_TICKS {
            self.finish_swap(b, true);
        }
        self.talk(b, rig, t);
        self.rest(b, t);
        self.idle(b, rig, t);
        self.pose(b, rig, t, dt);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        if self.vanish_at != NEVER {
            return;
        }
        self.puff(b, self.x, self.y + 0.3, self.z);
    }

    /// O dono pulou: a roda dos espíritos.
    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if self.rolling || self.drumming || self.leaper.is_some() || self.arriving() || self.vanish_at != NEVER {
            return;
        }
        if dist3([self.x, self.y, self.z], [b.ax, b.ay, b.az]) > 8.0 {
            return;
        }
        if b.cool("roda", ROLL_COOLDOWN) {
            self.start_roll(b);
        }
    }

    /// Agachar toca a batucada (levantar a termina com a batida final).
    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        if down {
            if !self.drumming && !self.rolling && self.leaper.is_none() && !self.arriving() && self.vanish_at == NEVER && b.cool("batuque", DRUM_COOLDOWN) {
                self.start_drum(b);
            }
        } else if self.drumming {
            self.drum_finish = true;
        }
    }

    /// Clique direito: embaralha os rostos. Clique esquerdo: o rosto de cima vira para o dono e diz uma profecia.
    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        if self.arriving() || self.vanish_at != NEVER {
            return;
        }
        if !left {
            if self.leaper.is_none() && !self.rolling && !self.drumming && b.cool("trocar", SWAP_COOLDOWN) {
                self.start_swap(b);
            }
            return;
        }
        if b.cool("profecia", PROPHECY_COOLDOWN) {
            self.prophesy(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: f64 = 1e-6;

    #[test]
    fn cada_rolo_para_no_quarto_sorteado_sem_voltar_nem_girar_rapido_demais() {
        let mut s = Sorteio::new(7);
        for _ in 0..400 {
            let start = s.f() * 360.0 - 180.0;
            let dir = if s.f() < 0.5 { 1.0 } else { -1.0 };
            let (stop, slot) = (s.int(4) as i32, s.int(3) as f64);
            let speed = REEL_SPEED + REEL_SPEED_STEP * slot;
            let earliest = REEL_FIRST + REEL_GAP * slot;
            let r = reel(start, dir, speed, REEL_SPIN_UP, REEL_BRAKE, earliest, stop);
            assert!(r.brake_at >= earliest - E && r.brake_at < earliest + 360.0 / speed + E, "freia no máximo uma volta depois do previsto");
            assert!((r.angle(0.0) - start).abs() < E, "começa de onde o rosto estava");
            let off = modulo(r.angle(r.end()) - 90.0 * stop as f64, 360.0);
            assert!(off < 1e-6 || off > 360.0 - 1e-6, "sobrou {off} no quarto {stop}");
            assert!((r.angle(r.end()) - r.angle(r.end() + 25.0)).abs() < E, "parado, fica parado");
            let mut t = 0.0;
            while t <= r.end() + 4.0 {
                assert!(r.travelled(t + 0.5) - r.travelled(t) >= -E, "nunca gira para trás em {t}");
                assert!(r.travelled(t + 2.0) - r.travelled(t) < 180.0, "menos de meia volta por quadro em {t}");
                t += 0.5;
            }
        }
    }

    #[test]
    fn cada_rolo_para_de_frente_metade_das_vezes_e_a_bencao_e_um_em_oito() {
        let mut s = Sorteio::new(42);
        let (voltas, mut bencaos, mut frente) = (30_000, 0, 0);
        let mut quartos = [0usize; 4];
        for _ in 0..voltas {
            let mut todos = true;
            for _ in 0..FACES {
                let q = reel_stop(&mut s);
                assert!((0..=3).contains(&q), "um quarto de volta: {q}");
                quartos[q as usize] += 1;
                if q == 0 {
                    frente += 1;
                } else {
                    todos = false;
                }
            }
            if todos {
                bencaos += 1;
            }
        }
        let rolos = (voltas * FACES) as f64;
        assert!((frente as f64 / rolos - 0.5).abs() < 0.01);
        for q in 1..4 {
            assert!((quartos[q] as f64 / rolos - 1.0 / 6.0).abs() < 0.01, "quarto {q}");
        }
        assert!((bencaos as f64 / voltas as f64 - 0.125).abs() < 0.01);
        let de_frente = Some(reel(0.0, 1.0, 52.0, 6.0, 10.0, 12.0, 0));
        let de_lado = Some(reel(0.0, 1.0, 52.0, 6.0, 10.0, 12.0, 2));
        assert!(blessed(&[de_frente, de_frente, de_frente]));
        assert!(!blessed(&[de_frente, de_lado, de_frente]));
        assert!(!blessed(&[de_frente, None, de_frente]), "rolo que nem girou não abençoa");
    }

    #[test]
    fn o_clique_do_dono_manda_um_rosto_por_cima_dos_outros_ate_o_topo() {
        assert_eq!(leap(&[0, 1, 2], 0), [1, 2, 0], "o de baixo pula para o topo, os outros descem");
        assert_eq!(leap(&[0, 1, 2], 1), [0, 2, 1]);
        assert_eq!(leap(&[0, 1, 2], 2), [0, 1, 2], "o de cima pulando para cima: nada muda");
        let mut ordem = [SOL, LUA, TROVAO];
        let mut vistas = vec![ordem];
        for from in [0, 0, 1, 0, 0] {
            let quem = ordem[from];
            ordem = leap(&ordem, from);
            assert_eq!(ordem[2], quem, "quem pula termina em cima");
            let mut ordenada = ordem;
            ordenada.sort();
            assert_eq!(ordenada, [0, 1, 2], "continua com os três rostos");
            if !vistas.contains(&ordem) {
                vistas.push(ordem);
            }
        }
        assert_eq!(vistas.len(), 6, "os cliques chegam às 6 ordens");
    }

    #[test]
    fn a_batucada_tem_dois_compassos_e_a_batida_final_dos_tres() {
        for f in 0..FACES {
            assert_eq!(GROOVE[f].len() as i64, FINALE + 1, "2 compassos de 8 passos e a batida final");
            assert!(hits(f, FINALE), "todos batem juntos no fim");
            assert!(!hits(f, -1));
            assert!(!hits(f, FINALE + 1));
            assert!((0..FINALE).filter(|&s| hits(f, s)).count() >= 4, "cada rosto bate pelo menos 4 vezes");
        }
        for s in 0..=FINALE {
            assert!((0..FACES).any(|f| hits(f, s)), "ninguém fica calado no passo {s}");
        }
        assert!(hits(TROVAO, 0), "o surdo do Trovão abre o compasso");
        assert!((FINALE + 1) * STEP_TICKS <= 80, "a batucada inteira cabe em 4 s");
        assert!(DRUM_COOLDOWN >= (FINALE + 1) * STEP_TICKS, "uma batucada por vez");
    }

    #[test]
    fn pulos_de_meio_bloco_perto_e_mais_longos_quando_o_dono_se_afasta() {
        assert!((hop_length(1.0) - 0.5).abs() < E, "perto do dono: meio bloco");
        assert!((hop_length(0.3) - 0.3).abs() < E, "nunca passa do lugar");
        assert!((hop_length(20.0) - HOP_MAX).abs() < E);
        let mut d = 0.1;
        while d < 12.0 {
            assert!(hop_length(d) <= d + E, "não passa do lugar em {d}");
            assert!(hop_length(d + 0.1) >= hop_length(d) - E, "mais longe, pulo mais longo em {d}");
            d += 0.1;
        }
        assert!(flight(2.0, 10).abs() < E, "agacha 2 ticks antes de sair do chão");
        assert!((flight(6.0, 10) - 0.5).abs() < E);
        assert!((flight(10.0, 10) - 1.0).abs() < E);
        assert!(squash(0.0, 10) < 1.0 && squash(2.0, 10) > 1.0, "agacha e estica ao sair");
        assert!(squash(10.0, 10) < squash(0.0, 10), "achata mais ao cair");
        assert!(squash(12.0, 10) > 1.0, "quica");
        assert!((squash(14.0, 10) - 1.0).abs() < E && (squash(-4.0, 10) - 1.0).abs() < E);
        assert!(hop_height(0.5, 0.0) > 0.2 && hop_height(0.5, 1.0) > 0.9, "pulinho visível e sobe um degrau");
        assert!(hop_height(3.0, 3.0) <= 1.2 + E, "nunca pula alto demais");
    }

    #[test]
    fn na_chegada_cada_rosto_pousa_antes_de_o_proximo_cair() {
        assert!((drop_lift(0.0) - DROP).abs() < E);
        assert!(drop_lift(ARRIVE_GAP as f64).abs() < E, "pousa antes de o próximo começar a cair");
        let mut tau = 0.0;
        while tau < 8.0 {
            assert!(drop_lift(tau + 0.25) <= drop_lift(tau) + E, "só desce");
            tau += 0.25;
        }
        assert!(ARRIVE_FIRST + ARRIVE_GAP * 3 < 30, "montado em 1,5 s");
        assert_eq!((ROLL_COOLDOWN, PROPHECY_COOLDOWN, SWAP_COOLDOWN, SLEEP_TICKS), (160, 100, 80, 200));
    }
}
