//! Fênix de Brasa: uma ave de fogo que voa em oito sobre o próprio lugar (as asas batem, a cauda ondula, brasas pingam da ponta)
//! e pousa no ombro direito do dono quando ele para, onde dobra as asas, olha para onde ele olha e cochila depois de um tempo.
//! Pular: sobe em espiral e mergulha em chamas; segurar agachar por 2 s: renasce das cinzas (ovo, três rachaduras, eclosão);
//! olhar para ela e agachar: canta três notas; clique direito: carinho; clique esquerdo: pousa um instante no ombro do dono e dá uma bicadinha.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

const TAU: f64 = std::f64::consts::PI * 2.0;

// ================= o modelo (modelos/fenix_brasa.json, "escala" 0.5) =================

/// A escala do arquivo do modelo: as juntas abaixo são as unidades do modelo vezes isto.
const SCALE: f64 = 0.5;
/// O pescoço (onde o osso da cabeça gira) no referencial do corpo, e o centro do corpo acima da ponta dos pés, em blocos.
const NECK_UP: f64 = 0.12 * SCALE;
const NECK_FWD: f64 = 0.17 * SCALE;
const FEET: f64 = 0.30 * SCALE;
/// As asas dobradas ao longo das costas (pousada): giro da raiz (x, y, z), giro extra do meio e da ponta, e quanto afundam.
const FOLD_X: f64 = 78.0;
const FOLD_Y: f64 = 6.0;
const FOLD_Z: f64 = -90.0;
const FOLD_ELBOW: f64 = -10.0;
const FOLD_WRIST: f64 = -16.0;
const FOLD_TUCK: f64 = -0.025;
const GLOWING: &str = "bloco:minecraft:shroomlight";
const BURNING: &str = "bloco:minecraft:magma_block";
const EGG_GLOW: u32 = 0xFF8C1A;
const FLASH_TINT: u32 = 0xFFB347;
const ASH_GRAY: u32 = 0x4A4A4A;
const ASH_WHITE: u32 = 0xE0E0E0;
const WAX_TINT: u32 = 0xE8B04A;

// ================= voo =================

/// O oito sobre o próprio lugar: altura e distância do centro (0: bem em cima), meia largura, meia profundidade e a subida dos laços.
const EIGHT_UP: f64 = 2.35;
const EIGHT_AHEAD: f64 = 0.0;
const EIGHT_WIDTH: f64 = 1.5;
const EIGHT_DEPTH: f64 = 0.45;
const EIGHT_RISE: f64 = 0.35;
/// O passo da âncora (blocos por tick) a partir do qual ela se apressa: asas mais rápidas.
const RUN_PACE: f64 = 0.26;
const EIGHT_TICKS: i64 = 76;
/// O ombro direito onde os pés repousam (esquerda, cima do corpo: onde senta um papagaio vanilla), mais baixo agachado.
const SHOULDER_SIDE: f64 = -0.38;
const SHOULDER_UP: f64 = 1.45;
const SNEAK_DROP: f64 = 0.3;
/// O máximo que o cliente deixa a cabeça girar longe do corpo antes de o corpo acompanhar (graus).
const BODY_TURN: f64 = 50.0;
/// Ticks com o dono parado até pousar, pousada até cochilar, duração do pouso e da chegada.
const LAND_AFTER: i64 = 20;
const DOZE_AFTER: i64 = 300;
const LAND_TICKS: i64 = 18;
const ARRIVE_TICKS: i64 = 10;
/// O topo da espiral do pulo acima do lugar dela (mais baixo sob um teto).
const STUNT_UP: f64 = 4.6;
/// O caminho até o ombro: distância entre as amostras, altura do arco do pouso e folga em volta do poleiro (blocos).
const ROUTE_STEP: f64 = 0.3;
const LAND_ARC: f64 = 0.5;
const PERCH_CLEAR: f64 = 0.35;
/// O dono conta como inquieto (a ave sai do ombro) a partir deste passo, em blocos por tick.
const STIR_PACE: f64 = 0.03;

// ================= reações =================

const JUMP_COOLDOWN: i64 = 100;
const REBIRTH_COOLDOWN: i64 = 600;
const SONG_COOLDOWN: i64 = 120;
const VISIT_COOLDOWN: i64 = 200;
/// Ticks de agachar que começam o renascimento.
const REBIRTH_HOLD: i64 = 40;
/// O pulo: subida em espiral, uma parada no alto, o mergulho, a volta (ticks desde o começo).
const CLIMB_END: i64 = 20;
const APEX_END: i64 = 24;
const DIVE_END: i64 = 34;
const STUNT_TICKS: i64 = 46;
/// O renascimento: pega fogo, vira cinza, ovo (com rachaduras), eclosão, renasce maior, assenta (ticks desde o começo).
const IGNITE_END: i64 = 14;
const ASH_END: i64 = 28;
const HATCH_AT: i64 = 56;
const REBORN_END: i64 = 68;
const REBIRTH_TICKS: i64 = 76;
const CRACKS: [i64; 3] = [36, 44, 52];
/// Quanto maior ela sai do ovo.
const REBORN_SIZE: f64 = 1.45;
/// O canto: três notas com este intervalo de ticks, de uma nota-base da escala (0..24) e destes degraus.
const NOTE_GAP: i64 = 4;
const SONGS: [[i32; 3]; 3] = [[0, 2, 4], [0, 4, 7], [0, 2, 7]];
/// Olhar a até este ângulo dela (mais o tamanho aparente) e agachar faz ela cantar.
const SONG_ANGLE: f64 = 15.0;
/// A visita ao ombro do dono (clique esquerdo): voo até lá, a estadia e as duas bicadas.
const VISIT_ARRIVE: i64 = 12;
const VISIT_TICKS: i64 = 72;
const PECK_AT: i64 = 30;

// ================= ajudas puras =================

/// O oito (uma lemniscata de Gerono) numa fase em radianos: {esquerda, cima, frente} a partir do centro. Cruza o centro em 0 e pi e chega
/// aos lados, no alto, em pi/2 (esquerda) e 3pi/2 (direita): o laço da esquerda vira à esquerda, o da direita à direita.
fn eight(phase: f64, width: f64, depth: f64, rise: f64) -> [f64; 3] {
    let s = phase.sin();
    [width * s, rise * s * s, depth * (2.0 * phase).sin()]
}

/// Um ponto do referencial de um osso (esquerda, cima, frente) no mundo, do jeito que o Rig desenha o osso com esse yaw, pitch, roll e escala: {dx, dy, dz}.
fn body_point(yaw: f64, pitch: f64, roll: f64, scale: f64, left: f64, up: f64, fwd: f64) -> [f64; 3] {
    let r = roll.to_radians();
    let (s, c) = r.sin_cos();
    let l = left * scale;
    let u = up * scale;
    motion::local(yaw, pitch, l * c - u * s, l * s + u * c, fwd * scale)
}

/// RY(y) RX(x) RZ(z) em graus, por linhas: o giro que o Rig dá a uma caixa (Y, depois X, depois Z).
fn rotation(y: f64, x: f64, z: f64) -> [f64; 9] {
    let (a, b, c) = (y.to_radians(), x.to_radians(), z.to_radians());
    let (sa, ca) = a.sin_cos();
    let (sb, cb) = b.sin_cos();
    let (sc, cc) = c.sin_cos();
    [
        ca * cc + sa * sb * sc, -ca * sc + sa * sb * cc, sa * cb,
        cb * sc, cb * cc, -sb,
        -sa * cc + ca * sb * sc, sa * sc + ca * sb * cc, ca * cb,
    ]
}

/// Uma asa feita de segmentos, como giros e deslocamentos para o Rig (lado esquerdo; a direita espelha: giros y e z e o deslocamento
/// para a esquerda trocam de sinal). A raiz gira por RY(sy) RX(fx) RZ(rz) em torno do pivô 0 e cada segmento seguinte soma RZ(extra) em
/// torno do próprio pivô, carregado pelos anteriores: as juntas ficam unidas enquanto as pontas atrasam a batida.
/// Devolve {rx, ry, rz, esquerda, cima, frente} por segmento, para turn e shift do Rig.
fn wing_chain(pivots: &[[f64; 3]; 3], fx: f64, sy: f64, rz: f64, extra: &[f64]) -> [[f64; 6]; 3] {
    let mut out = [[0.0; 6]; 3];
    let mut m = rotation(sy, fx, rz);
    let (mut jx, mut jy, mut jz, mut total) = (pivots[0][0], pivots[0][1], pivots[0][2], rz);
    out[0] = [fx, sy, rz, 0.0, 0.0, 0.0];
    for k in 1..3 {
        let dx = pivots[k][0] - pivots[k - 1][0];
        let dy = pivots[k][1] - pivots[k - 1][1];
        let dz = pivots[k][2] - pivots[k - 1][2];
        jx += m[0] * dx + m[1] * dy + m[2] * dz;
        jy += m[3] * dx + m[4] * dy + m[5] * dz;
        jz += m[6] * dx + m[7] * dy + m[8] * dz;
        let e = if k - 1 < extra.len() { extra[k - 1] } else { 0.0 };
        total += e;
        let (se, ce) = e.to_radians().sin_cos();
        m = [
            m[0] * ce + m[1] * se, -m[0] * se + m[1] * ce, m[2],
            m[3] * ce + m[4] * se, -m[3] * se + m[4] * ce, m[5],
            m[6] * ce + m[7] * se, -m[6] * se + m[7] * ce, m[8],
        ];
        out[k] = [fx, sy, total, jx - pivots[k][0], jy - pivots[k][1], jz - pivots[k][2]];
    }
    out
}

/// O tamanho da ave no tick r do renascimento: inteira enquanto pega fogo, encolhendo até nada ao queimar, nada enquanto é ovo,
/// maior ao sair, depois de volta ao tamanho.
fn rebirth_size(r: i64) -> f64 {
    if r < IGNITE_END {
        return 1.0;
    }
    if r < ASH_END {
        return 1.0 - motion::smooth((r - IGNITE_END) as f64 / (ASH_END - IGNITE_END) as f64);
    }
    if r < HATCH_AT {
        return 0.0;
    }
    if r < HATCH_AT + 6 {
        return REBORN_SIZE * motion::smooth((r - HATCH_AT) as f64 / 6.0);
    }
    if r < REBORN_END {
        return REBORN_SIZE;
    }
    if r < REBIRTH_TICKS {
        return REBORN_SIZE + (1.0 - REBORN_SIZE) * motion::smooth((r - REBORN_END) as f64 / (REBIRTH_TICKS - REBORN_END) as f64);
    }
    1.0
}

/// A escala do ovo no tick r: aparece das cinzas, incha pouco antes da eclosão e some a partir dela.
fn egg_size(r: i64) -> f64 {
    if r < ASH_END || r >= HATCH_AT {
        return 0.0;
    }
    if r < ASH_END + 6 {
        return motion::smooth((r - ASH_END) as f64 / 6.0);
    }
    if r >= HATCH_AT - 4 {
        return 1.0 + 0.2 * motion::smooth((r - (HATCH_AT - 4)) as f64 / 4.0);
    }
    1.0
}

/// O balanço do ovo (graus de roll) no tick r: um tremor curto logo depois de cada rachadura.
fn egg_wobble(r: i64) -> f64 {
    for c in CRACKS {
        let k = r - c;
        if (0..6).contains(&k) {
            let k = k as f64;
            return 18.0 * (k / 6.0 * TAU).sin() * (1.0 - k / 6.0);
        }
    }
    0.0
}

/// Um quadro do yaw com que o cliente desenha o corpo de um jogador (LivingEntity vanilla): vira 30% por tick para onde ele anda (de frente
/// quando recua) ou, enquanto ele golpeia, para a cabeça, e nunca deixa a cabeça girar mais que BODY_TURN graus longe dele.
/// dx e dz: quanto ele andou nesses ticks.
fn body_yaw(body: f64, head: f64, dx: f64, dz: f64, swinging: bool, ticks: i64) -> f64 {
    let n = ticks.max(1);
    let mut goal = body;
    if dx.hypot(dz) / n as f64 > 0.05 {
        goal = motion::yaw_to(dx, dz);
        if motion::wrap(head - goal).abs() > 95.0 {
            goal += 180.0;
        }
    }
    if swinging {
        goal = head;
    }
    let mut out = body + motion::wrap(goal - body) * (1.0 - 0.7f64.powf(n as f64));
    let off = motion::wrap(head - out);
    if off > BODY_TURN {
        out += off - BODY_TURN;
    } else if off < -BODY_TURN {
        out += off + BODY_TURN;
    }
    motion::wrap(out)
}

/// Onde o corpo da ave fica no ombro direito de quem está em (x, y, z) com o corpo olhando para body (os pés no ombro): {x, y, z, yaw}.
fn shoulder(x: f64, y: f64, z: f64, body: f64, sneaking: bool) -> [f64; 4] {
    let d = motion::local(body, 0.0, SHOULDER_SIDE, SHOULDER_UP - if sneaking { SNEAK_DROP } else { 0.0 }, 0.0);
    [x + d[0], y + d[1] + FEET, z + d[2], motion::wrap(body)]
}

/// value levado a uma fração rate do caminho até goal, assentando nele quando perto (uma pose parada não manda nada).
fn toward(value: f64, goal: f64, rate: f64) -> f64 {
    let d = goal - value;
    if d.abs() < 0.05 { goal } else { value + d * rate }
}

fn toward_angle(value: f64, goal: f64, rate: f64) -> f64 {
    let d = motion::wrap(goal - value);
    if d.abs() < 0.1 { motion::wrap(goal) } else { motion::wrap(value + d * rate) }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// Se uma ave indo de from a to do jeito que move_to a desenha (suavizada, em arco de altura arc) fica ao ar livre:
/// todo ponto amostrado a cada step blocos está livre de blocos. Pura (o mundo entra como open).
fn route_open(open: &dyn Fn(f64, f64, f64) -> bool, from: [f64; 3], to: [f64; 3], arc: f64, step: f64) -> bool {
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let n = (((len + 2.0 * arc) / step).ceil() as i64).max(2);
    for i in 0..=n {
        let k = i as f64 / n as f64;
        let e = motion::smooth(k);
        if !open(from[0] + dx * e, from[1] + dy * e + arc * (std::f64::consts::PI * k).sin(), from[2] + dz * e) {
            return false;
        }
    }
    true
}

/// O poleiro em (x, y, z) tem lugar para a ave: os pés, o corpo e as costas livres de blocos.
fn perch_open(open: &dyn Fn(f64, f64, f64) -> bool, x: f64, y: f64, z: f64) -> bool {
    open(x, y - FEET + 0.05, z) && open(x, y, z) && open(x, y + PERCH_CLEAR, z)
}

// ================= estado =================

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fly,
    Land,
    Perch,
    Stunt,
    Rebirth,
    Visit,
}

pub struct Fenix {
    bone_body: usize,
    bone_head: usize,
    bone_egg: usize,
    part_body: usize,
    part_chest: usize,
    part_head: usize,
    part_egg: usize,
    leg_parts: [usize; 2],
    /// Asa esquerda e direita, cada uma do ombro até a ponta.
    wing_parts: [[usize; 3]; 2],
    /// Penas central, esquerda e direita, e as pontas brilhantes (cada ponta usa o pivô da pena e gira com ela).
    tail_parts: [usize; 3],
    tip_parts: [usize; 3],
    /// Uma faixa preta pela cabeça: as duas pontas são os olhos.
    part_eyes: usize,
    crest_parts: [usize; 2],
    /// A luz de fábrica do peito (restaurada ao acordar).
    chest_light: i32,
    /// Os pivôs dos segmentos da asa esquerda (a direita espelha).
    wing_pivots: [[f64; 3]; 3],
    /// A base da pena central e o centro da ponta dela, no referencial do corpo (de onde as brasas pingam).
    tail_base: [f64; 3],
    tail_end: [f64; 3],

    mode: Mode,
    /// Quando o modo começou; o quadro anterior e este (idades).
    since: i64,
    prev_frame: i64,
    frame: i64,
    /// O centro do corpo agora e um quadro atrás, giro e escala, e o giro da cabeça.
    x: f64,
    y: f64,
    z: f64,
    last_x: f64,
    last_y: f64,
    last_z: f64,
    yaw: f64,
    pitch: f64,
    roll: f64,
    size: f64,
    head_yaw: f64,
    head_pitch: f64,
    /// O yaw sobre o qual o oito é traçado (acompanha o do dono aos poucos), a fase do oito e da batida (radianos).
    frame_yaw: f64,
    phase: f64,
    flap: f64,
    /// As poses das peças, suavizadas em direção ao que o modo pede a cada quadro.
    beat: f64,
    fold: f64,
    sweep: f64,
    dihedral: f64,
    leg_angle: f64,
    tail_lift: f64,
    tail_fan: f64,
    tail_wave: f64,
    crest_tilt: f64,
    /// Um movimento de um ponto ao do modo: de onde, quando, por quanto tempo e quão alto faz arco.
    from_x: f64,
    from_y: f64,
    from_z: f64,
    arc: f64,
    blend_at: i64,
    blend_ticks: i64,
    /// O que o modo pede neste quadro (NaN: automático, pelo voo).
    goal_yaw: f64,
    goal_pitch: f64,
    goal_head_yaw: f64,
    goal_head_pitch: f64,
    goal_beat: f64,
    goal_rate: f64,
    goal_fold: f64,
    goal_sweep: f64,
    goal_dihedral: f64,
    goal_legs: f64,
    goal_tail_lift: f64,
    goal_tail_fan: f64,
    goal_tail_wave: f64,
    goal_crest: f64,
    banking: bool,
    placed: bool,
    dozing: bool,
    ablaze: bool,
    arrived_at: i64,
    perched_at: i64,
    woke_at: i64,
    flutter_at: i64,
    song_at: i64,
    room_at: i64,
    swing_until: i64,
    reborn_at: i64,
    /// Ticks que ela está descansando (sem seguir): pousa depois de um segundo.
    rest_ticks: i64,
    /// Pousada (ou pousando) no ombro do dono em vez de no chão do próprio lugar.
    on_shoulder: bool,
    /// O yaw com que os clientes desenham o dono, e onde ele estava um quadro antes.
    owner_body: f64,
    last_ox: f64,
    last_oz: f64,
    song_note: usize,
    song_base: i32,
    song_steps: [i32; 3],
    /// Altura livre acima dos pés do dono (renovada a cada segundo).
    room: f64,
    stunt_from: f64,
    stunt_base: f64,
    pyre_x: f64,
    pyre_y: f64,
    pyre_z: f64,
    egg_y: f64,
    egg_yaw: f64,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    b.body_radius = 0.8;
    b.body_lift = 1.6;
    b.body_height = 1.5; // o espaço de que o oito precisa sobre o lugar dela
    let part_egg = rig.part("ovo");
    rig.hide(part_egg, true);
    let wing_parts = [
        [rig.part("asa_ombro_e"), rig.part("asa_meio_e"), rig.part("asa_ponta_e")],
        [rig.part("asa_ombro_d"), rig.part("asa_meio_d"), rig.part("asa_ponta_d")],
    ];
    let tail_parts = [rig.part("cauda_c"), rig.part("cauda_e"), rig.part("cauda_d")];
    let tip_parts = [rig.part("chama_c"), rig.part("chama_e"), rig.part("chama_d")];
    let part_chest = rig.part("peito");
    let model = rig.model;
    let wing_pivots = [
        model.parts[wing_parts[0][0]].pivot,
        model.parts[wing_parts[0][1]].pivot,
        model.parts[wing_parts[0][2]].pivot,
    ];
    Box::new(Fenix {
        bone_body: rig.bone("corpo"),
        bone_head: rig.bone("cabeca"),
        bone_egg: rig.bone("ovo"),
        part_body: rig.part("corpo"),
        part_chest,
        part_head: rig.part("cabeca"),
        part_egg,
        leg_parts: [rig.part("perna_e"), rig.part("perna_d")],
        wing_parts,
        tail_parts,
        tip_parts,
        part_eyes: rig.part("olhos"),
        crest_parts: [rig.part("crista"), rig.part("crista2")],
        chest_light: model.parts[part_chest].light as i32,
        wing_pivots,
        tail_base: model.parts[tail_parts[0]].pivot,
        tail_end: model.parts[tip_parts[0]].centre,
        mode: Mode::Fly,
        since: 0,
        prev_frame: -1,
        frame: -1,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        last_x: 0.0,
        last_y: 0.0,
        last_z: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        size: 1.0,
        head_yaw: 0.0,
        head_pitch: 0.0,
        frame_yaw: 0.0,
        phase: 0.0,
        flap: 0.0,
        beat: 0.0,
        fold: 0.0,
        sweep: 0.0,
        dihedral: 6.0,
        leg_angle: 75.0,
        tail_lift: 0.0,
        tail_fan: 8.0,
        tail_wave: 0.0,
        crest_tilt: 0.0,
        from_x: 0.0,
        from_y: 0.0,
        from_z: 0.0,
        arc: 0.0,
        blend_at: 0,
        blend_ticks: 0,
        goal_yaw: f64::NAN,
        goal_pitch: f64::NAN,
        goal_head_yaw: f64::NAN,
        goal_head_pitch: f64::NAN,
        goal_beat: 0.0,
        goal_rate: 0.0,
        goal_fold: 0.0,
        goal_sweep: 0.0,
        goal_dihedral: 0.0,
        goal_legs: 0.0,
        goal_tail_lift: 0.0,
        goal_tail_fan: 0.0,
        goal_tail_wave: 0.0,
        goal_crest: 0.0,
        banking: true,
        placed: false,
        dozing: false,
        ablaze: false,
        arrived_at: 0,
        perched_at: 0,
        woke_at: 0,
        flutter_at: -1000,
        song_at: -1000,
        room_at: -1000,
        swing_until: 0,
        reborn_at: -1_000_000,
        rest_ticks: 0,
        on_shoulder: false,
        owner_body: f64::NAN,
        last_ox: 0.0,
        last_oz: 0.0,
        song_note: 3,
        song_base: 0,
        song_steps: SONGS[0],
        room: 6.0,
        stunt_from: 0.0,
        stunt_base: 0.0,
        pyre_x: 0.0,
        pyre_y: 0.0,
        pyre_z: 0.0,
        egg_y: 0.0,
        egg_yaw: 0.0,
    })
}

impl Fenix {
    // ================= vida =================

    fn busy(&self) -> bool {
        matches!(self.mode, Mode::Stunt | Mode::Rebirth | Mode::Visit)
    }

    /// O que um quadro pede quando o modo não diz mais nada: voando, asas batendo, pernas recolhidas, a cauda ondulando.
    fn defaults(&mut self) {
        self.goal_yaw = f64::NAN;
        self.goal_pitch = f64::NAN;
        self.goal_head_yaw = f64::NAN;
        self.goal_head_pitch = f64::NAN;
        self.goal_beat = 42.0;
        self.goal_rate = TAU / 12.0;
        self.goal_fold = 0.0;
        self.goal_sweep = 4.0;
        self.goal_dihedral = 6.0;
        self.goal_legs = 75.0;
        self.goal_tail_lift = 2.0;
        self.goal_tail_fan = 8.0;
        self.goal_tail_wave = 5.0;
        self.goal_crest = -12.0;
        self.banking = true;
    }

    /// Decola (ou volta ao oito depois de uma reação). Saindo do ombro, confere se o caminho até o oito sobre o lugar dela está livre de
    /// blocos; quando não está, ela aparece no oito em vez de atravessar uma parede.
    fn start_fly(&mut self, b: &mut Base, m: &Mundo, t: i64, ticks: i64) {
        let from_shoulder = self.shoulder_now();
        self.on_shoulder = false;
        self.mode = Mode::Fly;
        self.since = t;
        self.blend(t, ticks, 0.25);
        if from_shoulder {
            let p = self.eight_point(b);
            let livre = |x: f64, y: f64, z: f64| m.livre(x, y, z);
            if !route_open(&livre, [self.x, self.y, self.z], p, 0.25, ROUTE_STEP) {
                self.blend_ticks = 0;
                b.particle(Particula::Chama, self.x, self.y, self.z, 6, 0.12, 0.12, 0.12, 0.02, 0);
            }
        }
    }

    /// No ombro do dono (pousando ali ou pousada).
    fn shoulder_now(&self) -> bool {
        self.on_shoulder && matches!(self.mode, Mode::Land | Mode::Perch)
    }

    /// O dono está inquieto: andando, correndo, pulando, caindo ou voando (a ave sai do ombro), ou ela precisa segui-lo de novo.
    fn owner_stirs(&self, b: &Base) -> bool {
        b.pet_walking || b.owner_speed > STIR_PACE || b.sprinting || !b.on_ground || b.dono.voando
    }

    /// O dono está parado e no chão, então a ave pode pousar (no ombro, ou no chão quando o ombro está fora de alcance).
    fn owner_settled(&self, b: &Base) -> bool {
        b.idle_ticks as i64 >= LAND_AFTER && b.on_ground && !b.dono.voando
    }

    /// Ela precisa se apressar para alcançar o dono.
    fn hurrying(&self, b: &Base) -> bool {
        b.pet_speed >= RUN_PACE
    }

    /// O oito, batendo no cruzamento e planando nos laços; pousa depois de um segundo descansando.
    fn fly(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let p = self.eight_point(b);
        self.move_to(t, p[0], p[1], p[2]);
        let glide = motion::smooth((self.phase.sin().abs() - 0.72) / 0.25);
        let hurry = self.hurrying(b);
        self.goal_beat = if hurry { 50.0 } else { 44.0 - 34.0 * glide };
        self.goal_dihedral = 6.0 + 10.0 * glide;
        self.goal_rate = TAU / if hurry { 9.0 } else { 12.0 };
        if b.chance(0.22) {
            self.ember(b);
        }
        if self.rest_ticks >= LAND_AFTER && self.owner_settled(b) && !self.blending(t) {
            self.start_land(b, m, t);
        }
    }

    fn eight_point(&self, b: &Base) -> [f64; 3] {
        let e = eight(self.phase, EIGHT_WIDTH, EIGHT_DEPTH, EIGHT_RISE);
        let up = self.flight_up();
        let d = motion::local(self.frame_yaw, 0.0, e[0], up + e[1], EIGHT_AHEAD + e[2]);
        [b.ax + d[0], b.ay + d[1], b.az + d[2]]
    }

    /// Onde ela pousa: o ombro direito do dono, ou (fora de alcance) o chão do próprio lugar, os pés no piso, virada para onde olha; {x, y, z, yaw}.
    fn perch_spot(&self, b: &Base) -> [f64; 4] {
        if self.on_shoulder {
            shoulder(b.ox, b.oy, b.oz, self.owner_body, b.sneaking)
        } else {
            [b.ax, b.ay + FEET, b.az, motion::wrap(b.ayaw)]
        }
    }

    /// O ombro do dono é alcançável de onde a ave está: o poleiro tem lugar e o caminho todo está livre de blocos.
    fn shoulder_reachable(&self, b: &Base, m: &Mundo) -> bool {
        let s = shoulder(b.ox, b.oy, b.oz, self.owner_body, b.sneaking);
        let livre = |x: f64, y: f64, z: f64| m.livre(x, y, z);
        perch_open(&livre, s[0], s[1], s[2]) && route_open(&livre, [self.x, self.y, self.z], [s[0], s[1], s[2]], LAND_ARC, ROUTE_STEP)
    }

    /// A altura do oito: 2,35 blocos, mais baixo sob um teto (nunca abaixo do topo da cabeça do dono).
    fn flight_up(&self) -> f64 {
        (EIGHT_UP.min(self.room - 0.7)).max(1.95)
    }

    fn measure_room(&mut self, b: &Base, m: &Mundo, t: i64) {
        if t - self.room_at < 20 {
            return;
        }
        self.room_at = t;
        self.room = 6.0;
        let mut up = 2.0;
        while up <= 5.5 {
            if !m.livre(b.ax, b.ay + up, b.az) {
                self.room = up;
                break;
            }
            up += 0.5;
        }
    }

    fn start_land(&mut self, b: &Base, m: &Mundo, t: i64) {
        self.on_shoulder = self.shoulder_reachable(b, m);
        self.mode = Mode::Land;
        self.since = t;
        let (ticks, arc) = if self.on_shoulder { (LAND_TICKS + 4, LAND_ARC) } else { (LAND_TICKS, 0.5) };
        self.blend(t, ticks, arc);
    }

    /// Descendo no ombro do dono (no chão do lugar dela quando está fora de alcance): abre as asas à frente no fim (corpo em pé, pés para fora);
    /// o dono inquieto, ou ela ter de segui-lo de novo, a manda de volta ao oito.
    fn land(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        if b.pet_walking || (self.on_shoulder && self.owner_stirs(b)) {
            self.start_fly(b, m, t, 12);
            self.fly(b, m, t);
            return;
        }
        let s = self.perch_spot(b);
        self.move_to(t, s[0], s[1], s[2]);
        let k = t - self.since;
        let extra = if self.on_shoulder { 4 } else { 0 };
        let flare = k >= LAND_TICKS + extra - 8;
        self.goal_beat = if flare { 55.0 } else { 40.0 };
        self.goal_rate = TAU / if flare { 10.0 } else { 12.0 };
        if flare {
            self.goal_sweep = -16.0;
            self.goal_pitch = -38.0;
            self.goal_legs = -20.0;
            self.goal_tail_fan = 22.0;
            self.goal_tail_lift = 14.0;
            self.goal_yaw = s[3];
            self.banking = false;
        }
        if k >= LAND_TICKS + extra {
            self.mode = Mode::Perch;
            self.since = t;
            self.perched_at = t;
        }
    }

    /// No ombro (ou no chão): asas dobradas, olhando para onde o dono olha, uma arrumada de vez em quando; cochila depois de um tempo.
    /// Sai quando o dono se mexe.
    fn perch(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        if b.pet_walking || (self.on_shoulder && self.owner_stirs(b)) {
            self.wake(b, rig);
            self.start_fly(b, m, t, 14);
            self.fly(b, m, t);
            return;
        }
        let s = self.perch_spot(b);
        self.blend_ticks = 0;
        self.x = s[0];
        self.y = s[1];
        self.z = s[2];
        self.goal_yaw = s[3];
        self.goal_pitch = -8.0;
        self.banking = false;
        let flutter = b.age - self.flutter_at < 10;
        self.goal_fold = if flutter { 0.45 } else { 1.0 };
        self.goal_beat = if flutter { 30.0 } else { 0.0 };
        self.goal_rate = TAU / 6.0;
        self.goal_legs = 0.0;
        self.goal_tail_lift = if self.dozing { -38.0 } else { -30.0 };
        self.goal_tail_fan = 2.0;
        self.goal_tail_wave = 0.0;
        self.goal_crest = if self.dozing { -24.0 } else { -8.0 };
        if !self.dozing && t - self.perched_at.max(self.woke_at) >= DOZE_AFTER {
            self.doze(b, rig);
        }
        if self.dozing {
            self.goal_head_yaw = self.yaw;
            self.goal_head_pitch = 40.0;
            let breath = 0.5 + 0.5 * (b.age as f64 * TAU / 60.0).sin();
            rig.light(self.part_chest, 8 + (7.0 * breath).round() as i32);
            if b.cool("zzz", 90) {
                b.emote("zZz", 0x9DB7FF, 40, 0.5);
            }
            return;
        }
        let look = b.dono.olhar;
        let owner_pitch = motion::pitch_to(look[0], look[1], look[2]);
        self.goal_head_yaw = self.yaw + clamp(motion::wrap(b.oyaw - self.yaw), -80.0, 80.0);
        self.goal_head_pitch = clamp(owner_pitch * 0.8, -40.0, 45.0);
        if b.chance(0.03) {
            self.ember(b);
        }
        if b.chance(0.02) && b.cool("arrumar", 160) {
            self.flutter_at = b.age;
        }
    }

    fn doze(&mut self, b: &mut Base, rig: &mut Rig) {
        self.dozing = true;
        rig.stretch3(self.part_eyes, 1.0, 0.2, 1.0);
        b.emote("zZz", 0x9DB7FF, 40, 0.5);
    }

    fn wake(&mut self, b: &Base, rig: &mut Rig) {
        if !self.dozing {
            return;
        }
        self.dozing = false;
        self.woke_at = b.age;
        rig.stretch(self.part_eyes, 1.0);
        rig.light(self.part_chest, self.chest_light);
    }

    fn start_stunt(&mut self, b: &Base, rig: &mut Rig, t: i64) {
        self.wake(b, rig);
        self.mode = Mode::Stunt;
        self.since = t;
        self.blend(t, 6, 0.0);
        let c = self.stunt_centre(b);
        self.stunt_from = motion::yaw_to(self.x - c[0], self.z - c[1]);
        self.stunt_base = self.y - b.ay;
    }

    /// O eixo da espiral: um bloco em direção ao dono a partir do lugar dela; {x, z}.
    fn stunt_centre(&self, b: &Base) -> [f64; 2] {
        let d = motion::local(self.frame_yaw, 0.0, 0.0, 0.0, 1.0);
        [b.ax + d[0], b.az + d[2]]
    }

    fn apex(&self, b: &Base, top: f64) -> [f64; 3] {
        let d = motion::local(self.frame_yaw, 0.0, 0.0, top, 1.3);
        [b.ax + d[0], b.ay + d[1], b.az + d[2]]
    }

    /// O fundo do mergulho, em direção ao dono e além dele, erguido para fora de qualquer bloco.
    fn low(&self, b: &Base, m: &Mundo) -> [f64; 3] {
        let d = motion::local(self.frame_yaw, 0.0, 0.0, 0.9, 3.0);
        let (lx, mut ly, lz) = (b.ax + d[0], b.ay + d[1], b.az + d[2]);
        let mut i = 0;
        while i < 4 && !m.livre(lx, ly, lz) {
            ly += 0.5;
            i += 1;
        }
        [lx, ly, lz]
    }

    /// O pulo: uma espiral subindo, uma parada no alto, um mergulho em chamas à frente do dono e uma volta ao oito.
    fn stunt(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        let top = STUNT_UP.min(self.room - 0.7).max(2.4);
        if s < CLIMB_END {
            let k = s as f64 / CLIMB_END as f64;
            let c = self.stunt_centre(b);
            let o = motion::orbit(c[0], c[1], 0.85, self.stunt_from + 400.0 * k);
            self.move_to(t, o[0], b.ay + self.stunt_base + (top - self.stunt_base) * motion::smooth(k), o[1]);
            self.goal_beat = 52.0;
            self.goal_rate = TAU / 7.0;
            self.goal_tail_fan = 16.0;
            if b.chance(0.4) {
                self.ember(b);
            }
        } else if s < APEX_END {
            if self.at(t, CLIMB_END) {
                self.blend(t, APEX_END - CLIMB_END, 0.15);
            }
            let a = self.apex(b, top);
            self.move_to(t, a[0], a[1], a[2]);
            self.goal_yaw = self.frame_yaw;
            self.goal_pitch = 50.0;
            self.goal_beat = 12.0;
            self.goal_dihedral = 18.0;
            self.goal_tail_fan = 20.0;
            self.banking = false;
        } else if s < DIVE_END {
            let k = (s - APEX_END) as f64 / (DIVE_END - APEX_END) as f64;
            let kk = k * k;
            let a = self.apex(b, top);
            let l = self.low(b, m);
            self.blend_ticks = 0;
            self.x = a[0] + (l[0] - a[0]) * kk;
            self.y = a[1] + (l[1] - a[1]) * kk;
            self.z = a[2] + (l[2] - a[2]) * kk;
            self.goal_yaw = motion::yaw_to(l[0] - a[0], l[2] - a[2]);
            self.goal_pitch = clamp(motion::pitch_to(l[0] - a[0], l[1] - a[1], l[2] - a[2]), 20.0, 80.0);
            self.goal_beat = 0.0;
            self.goal_sweep = 58.0;
            self.goal_dihedral = 4.0;
            self.goal_fold = 0.12;
            self.goal_legs = 85.0;
            self.goal_tail_fan = 0.0;
            self.goal_tail_lift = 8.0;
            self.goal_crest = -30.0;
            self.banking = false;
            b.particle(Particula::Chama, self.x, self.y, self.z, 3, 0.06, 0.06, 0.06, 0.01, 0);
            if self.at(t, APEX_END + 2) || self.at(t, APEX_END + 6) {
                b.particle(Particula::Lava, self.x, self.y, self.z, 1, 0.05, 0.05, 0.05, 0.0, 0);
            }
            b.particle(Particula::Chama, self.x, self.y, self.z, 2, 0.1, 0.1, 0.1, 0.01, 0);
        } else if s < STUNT_TICKS {
            if self.at(t, DIVE_END) {
                self.blend(t, STUNT_TICKS - DIVE_END, 0.9);
                b.particle(Particula::Chama, self.x, self.y, self.z, 10, 0.2, 0.2, 0.2, 0.05, 0);
                b.particle(Particula::Lava, self.x, self.y, self.z, 2, 0.1, 0.1, 0.1, 0.0, 0);
            }
            let p = self.eight_point(b);
            self.move_to(t, p[0], p[1], p[2]);
            self.goal_beat = 55.0;
            self.goal_rate = TAU / 9.0;
            self.goal_tail_fan = 18.0;
            self.goal_tail_lift = 10.0;
        } else {
            self.mode = Mode::Fly;
            self.since = t;
            self.fly(b, m, t);
        }
    }

    fn start_rebirth(&mut self, b: &Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.wake(b, rig);
        let from_shoulder = self.shoulder_now(); // ela queima diante do dono, não no próprio lugar
        self.on_shoulder = false;
        self.mode = Mode::Rebirth;
        self.since = t;
        self.reborn_at = t;
        self.blend(t, 10, 0.2);
        let mut p = if from_shoulder { b.owner_point(0.0, 1.3, 1.7) } else { b.anchor_point(0.0, 1.3, 0.0) };
        if !m.livre(p[0], p[1], p[2]) {
            p = if from_shoulder { b.owner_point(0.0, 1.3, 0.8) } else { b.anchor_point(0.0, 1.3, 0.0) };
        }
        if !m.livre(p[0], p[1], p[2]) {
            p = [self.x, self.y, self.z];
        }
        self.pyre_x = p[0];
        self.pyre_y = p[1];
        self.pyre_z = p[2];
        let g = m.chao(self.pyre_x, self.pyre_y, self.pyre_z, 6.0);
        self.egg_y = if g.is_nan() || self.pyre_y - g > 2.2 { self.pyre_y - 0.9 } else { g };
        self.egg_yaw = motion::yaw_to(b.ox - self.pyre_x, b.oz - self.pyre_z);
    }

    /// O renascimento: pega fogo, queima até virar cinza, um ovo brilha onde as cinzas caem e racha três vezes, e a fênix sai maior.
    fn rebirth(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let r = t - self.since;
        if r >= REBIRTH_TICKS {
            self.restore_looks(rig);
            rig.glow(self.part_egg, None);
            rig.hide(self.part_egg, true);
            self.start_fly(b, m, t, 14);
            self.fly(b, m, t);
            return;
        }
        self.size = rebirth_size(r);
        let egg = egg_size(r);
        rig.hide(self.part_egg, egg <= 0.0);
        rig.pose(self.bone_egg, self.pyre_x, self.egg_y, self.pyre_z, self.egg_yaw, 0.0).roll(self.bone_egg, egg_wobble(r)).scale(self.bone_egg, egg.max(0.01));
        let face = motion::yaw_to(b.ox - self.x, b.oz - self.z);
        self.banking = false;
        if r < IGNITE_END {
            self.move_to(t, self.pyre_x, self.pyre_y, self.pyre_z);
            self.goal_yaw = face;
            self.goal_pitch = -42.0;
            self.goal_head_pitch = -32.0;
            self.goal_beat = 55.0;
            self.goal_rate = TAU / 12.0;
            self.goal_tail_fan = 26.0;
            self.goal_tail_lift = 10.0;
            self.goal_crest = 18.0;
            self.goal_legs = 40.0;
            if self.at(t, 4) {
                self.ignite(rig, false);
            }
            if self.at(t, 8) {
                self.ignite(rig, true);
            }
            b.particle(Particula::Chama, self.x, self.y, self.z, (2 + r / 4) as u32, 0.14, 0.14, 0.14, 0.015, 0);
            if self.at(t, 6) || self.at(t, 10) {
                b.particle(Particula::Lava, self.x, self.y, self.z, 1, 0.1, 0.1, 0.1, 0.0, 0);
            }
        } else if r < ASH_END {
            let k = (r - IGNITE_END) as f64 / (ASH_END - IGNITE_END) as f64;
            self.move_to(t, self.pyre_x, self.pyre_y - 0.25 * k, self.pyre_z);
            self.goal_yaw = face;
            self.goal_pitch = -30.0;
            self.goal_head_pitch = 10.0;
            self.goal_beat = 20.0 * (1.0 - k);
            self.goal_fold = 0.6 * k;
            self.goal_tail_fan = 10.0;
            self.goal_tail_lift = -10.0;
            self.goal_legs = 40.0;
            b.particle(Particula::Chama, self.x, self.y, self.z, 4, 0.12, 0.12, 0.12, 0.02, 0);
            b.particle(Particula::Po, self.x, self.y, self.z, 5, 0.2, 0.2, 0.2, 0.0, ASH_GRAY);
            b.particle(Particula::Po, self.x, self.y, self.z, 4, 0.25, 0.25, 0.25, 0.0, ASH_WHITE);
            b.particle(Particula::Fumaca, self.x, self.y + 0.1, self.z, 1, 0.05, 0.05, 0.05, 0.01, 0);
        } else if r < HATCH_AT {
            self.blend_ticks = 0; // as cinzas: as caixas da ave esperam, encolhidas a nada, onde ela queimou
            self.goal_yaw = face;
            self.goal_beat = 0.0;
            self.goal_fold = 1.0;
            self.goal_legs = 0.0;
            let ey = self.egg_y + 0.12;
            if self.at(t, ASH_END) {
                rig.glow(self.part_egg, Some(EGG_GLOW));
                b.particle(Particula::Chama, self.pyre_x, ey, self.pyre_z, 12, 0.15, 0.15, 0.15, 0.03, 0);
            }
            if b.chance(0.6) {
                let a = r as f64 * 0.7;
                b.particle(Particula::Chama, self.pyre_x + a.cos() * 0.22, self.egg_y + 0.03, self.pyre_z + a.sin() * 0.22, 1, 0.01, 0.01, 0.01, 0.005, 0);
            }
            for i in 0..CRACKS.len() {
                if self.at(t, CRACKS[i]) {
                    self.crack(b, i);
                }
            }
        } else {
            if self.at(t, HATCH_AT) {
                self.hatch(b, rig);
            }
            let k = ((r - HATCH_AT) as f64 / 8.0).min(1.0);
            self.move_to(t, self.pyre_x, lerp(self.egg_y + 0.25, self.pyre_y + 0.45, motion::smooth(k)), self.pyre_z);
            self.goal_yaw = face;
            self.goal_beat = 60.0;
            self.goal_rate = TAU / 10.0;
            self.goal_tail_fan = 26.0;
            self.goal_tail_lift = 12.0;
            self.goal_crest = 22.0;
            self.goal_legs = 60.0;
            if r < REBORN_END {
                self.goal_pitch = -40.0;
                self.goal_head_pitch = -38.0;
            }
            b.particle(Particula::Chama, self.x, self.y - 0.1, self.z, 2, 0.1, 0.1, 0.1, 0.02, 0);
        }
    }

    /// Pega fogo: as asas brilham, depois o corpo e a cabeça viram magma em brasa; toda caixa acende.
    fn ignite(&mut self, rig: &mut Rig, whole: bool) {
        self.ablaze = true;
        for wing in self.wing_parts {
            rig.visual(wing[0], GLOWING);
            rig.visual(wing[1], GLOWING);
        }
        if whole {
            rig.visual(self.part_body, BURNING);
            rig.visual(self.part_head, BURNING);
        }
        for i in 0..rig.parts() {
            rig.light(i, 15);
        }
    }

    /// O visual e as luzes do próprio modelo de novo (depois do fogo, ou quando o pet é posto de volta).
    fn restore_looks(&mut self, rig: &mut Rig) {
        if !self.ablaze {
            return;
        }
        self.ablaze = false;
        let model = rig.model;
        for i in 0..rig.parts() {
            let p = &model.parts[i];
            rig.visual(i, &p.visual);
            rig.light(i, p.light as i32);
        }
    }

    fn crack(&mut self, b: &mut Base, i: usize) {
        let ey = self.egg_y + 0.15;
        b.particle(Particula::Chama, self.pyre_x, ey + 0.1, self.pyre_z, (4 + 2 * i) as u32, 0.1, 0.1, 0.1, 0.02, 0);
        b.particle(Particula::Lava, self.pyre_x, ey + 0.15, self.pyre_z, 1, 0.05, 0.05, 0.05, 0.0, 0);
        b.particle(Particula::Po, self.pyre_x, ey + 0.1, self.pyre_z, (3 + i) as u32, 0.12, 0.12, 0.12, 0.1, WAX_TINT);
    }

    /// O ovo estoura: a fênix volta (o visual dela restaurado antes de crescer), chamas, lava e faíscas (tudo partículas).
    fn hatch(&mut self, b: &mut Base, rig: &mut Rig) {
        self.restore_looks(rig);
        rig.glow(self.part_egg, None);
        let ey = self.egg_y + 0.2;
        b.particle(Particula::Chama, self.pyre_x, ey, self.pyre_z, 26, 0.22, 0.22, 0.22, 0.09, 0);
        b.particle(Particula::Lava, self.pyre_x, ey, self.pyre_z, 6, 0.2, 0.2, 0.2, 0.0, 0);
        b.particle(Particula::Po, self.pyre_x, ey + 0.2, self.pyre_z, 18, 0.45, 0.45, 0.45, 0.3, WAX_TINT);
        b.particle(Particula::Po, self.pyre_x, ey + 0.3, self.pyre_z, 1, 0.0, 0.0, 0.0, 0.0, FLASH_TINT);
        b.particle(Particula::Faisca, self.pyre_x, ey + 0.2, self.pyre_z, 10, 0.1, 0.12, 0.1, 0.0, 0);
    }

    fn sing(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        self.wake(b, rig);
        self.song_at = t;
        self.song_note = 0;
        self.song_base = 8 + b.sorteio.int(6) as i32;
        self.song_steps = SONGS[b.sorteio.int(SONGS.len())];
    }

    /// Três notas de flauta subindo a escala, uma a cada NOTE_GAP ticks (uma por quadro quando o servidor está lento, nunca pulada), a cabeça
    /// erguida; uma partícula de nota sobre a cabeça.
    fn song(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        let s = t - self.song_at;
        if s < 0 || (self.song_note >= 3 && s > NOTE_GAP * 3 + 2) {
            return;
        }
        if self.mode != Mode::Rebirth && self.mode != Mode::Stunt {
            self.goal_head_pitch = -28.0;
            self.goal_crest = 20.0;
        }
        if self.song_note < 3 && s >= self.song_note as i64 * NOTE_GAP {
            // a nota (song_base + degrau) só mudaria o som, que não existe aqui: fica o gesto e a partícula
            self.song_note += 1;
            let h = rig.world(self.bone_head, 0.0, 0.16, 0.06);
            b.particle(Particula::Nota, h[0], h[1] + 0.12, h[2], 1, 0.0, 0.0, 0.0, 1.0, 0);
        }
    }

    fn start_visit(&mut self, b: &Base, rig: &mut Rig, t: i64) {
        self.wake(b, rig);
        self.mode = Mode::Visit;
        self.since = t;
        self.blend(t, VISIT_ARRIVE, 0.35);
    }

    /// No ombro do dono por um instante: pousa, olha para ele, duas bicadinhas e um coração, depois volta ao oito.
    fn visit(&mut self, b: &mut Base, rig: &Rig, m: &Mundo, t: i64) {
        let v = t - self.since;
        if v >= VISIT_TICKS {
            self.start_fly(b, m, t, 16);
            self.fly(b, m, t);
            return;
        }
        let s = shoulder(b.ox, b.oy, b.oz, self.owner_body, b.sneaking);
        self.move_to(t, s[0], s[1], s[2]);
        if v < VISIT_ARRIVE {
            self.goal_beat = 46.0;
            self.goal_rate = TAU / 10.0;
            if v >= VISIT_ARRIVE - 5 {
                self.goal_sweep = -14.0;
                self.goal_pitch = -30.0;
                self.goal_legs = -15.0;
                self.goal_tail_fan = 18.0;
                self.goal_yaw = s[3];
                self.banking = false;
            }
            return;
        }
        self.goal_yaw = s[3];
        self.goal_pitch = -8.0;
        self.banking = false;
        self.goal_fold = 1.0;
        self.goal_beat = 0.0;
        self.goal_legs = 0.0;
        self.goal_tail_lift = -28.0;
        self.goal_tail_fan = 2.0;
        self.goal_tail_wave = 0.0;
        let eye = b.dono.olho;
        let dx = eye[0] - rig.x(self.bone_head);
        let dy = eye[1] - rig.y(self.bone_head);
        let dz = eye[2] - rig.z(self.bone_head);
        let peck = (PECK_AT..PECK_AT + 4).contains(&v) || (PECK_AT + 6..PECK_AT + 10).contains(&v);
        self.goal_head_yaw = self.yaw + clamp(motion::wrap(motion::yaw_to(dx, dz) - self.yaw), -100.0, 100.0);
        self.goal_head_pitch = clamp(motion::pitch_to(dx, dy, dz), -30.0, 30.0) + if peck { 32.0 } else { 0.0 };
        if self.at(t, PECK_AT + 2) {
            b.emote("♥", 0xFF5F6D, 30, 0.5);
        }
    }

    // ================= desenho =================

    fn blend(&mut self, t: i64, ticks: i64, arc_height: f64) {
        self.from_x = self.x;
        self.from_y = self.y;
        self.from_z = self.z;
        self.blend_at = t;
        self.blend_ticks = ticks;
        self.arc = arc_height;
    }

    fn blending(&self, t: i64) -> bool {
        self.blend_ticks > 0 && t - self.blend_at < self.blend_ticks
    }

    /// Põe o corpo no ponto do modo, suavizando de onde o último movimento começou enquanto a mistura dura (em arco de altura arc).
    fn move_to(&mut self, t: i64, tx: f64, ty: f64, tz: f64) {
        if !self.blending(t) {
            self.x = tx;
            self.y = ty;
            self.z = tz;
            return;
        }
        let k = ((t - self.blend_at) as f64 / self.blend_ticks as f64).max(0.0);
        let s = motion::smooth(k);
        self.x = self.from_x + (tx - self.from_x) * s;
        self.y = self.from_y + (ty - self.from_y) * s + self.arc * (std::f64::consts::PI * k).sin();
        self.z = self.from_z + (tz - self.from_z) * s;
    }

    /// Este quadro cruzou mark ticks do modo (uma vez só, qualquer que seja a taxa de quadros).
    fn at(&self, t: i64, mark: i64) -> bool {
        self.prev_frame - self.since < mark && t - self.since >= mark
    }

    /// Uma chamazinha pingando da ponta brilhante da pena central (com a cauda erguida ou caída).
    fn ember(&self, b: &mut Base) {
        let a = self.tail_lift.to_radians();
        let (s, c) = a.sin_cos();
        let dy = self.tail_end[1] - self.tail_base[1];
        let dz = self.tail_end[2] - self.tail_base[2];
        let p = body_point(self.yaw, self.pitch, self.roll, self.size, 0.0, self.tail_base[1] + dy * c - dz * s, self.tail_base[2] + dy * s + dz * c);
        b.particle(Particula::Chama, self.x + p[0], self.y + p[1], self.z + p[2], 1, 0.03, 0.03, 0.03, 0.004, 0);
    }

    /// Escreve o quadro no rig: o corpo gira com o voo (inclinando nas curvas), a cabeça no pescoço, depois asas, cauda, pernas e crista.
    fn pose(&mut self, rig: &mut Rig, t: i64, gap: i64) {
        let g = gap as f64;
        let vx = (self.x - self.last_x) / g;
        let vy = (self.y - self.last_y) / g;
        let vz = (self.z - self.last_z) / g;
        let flat = vx.hypot(vz);
        let before = self.yaw;
        let want = if !self.goal_yaw.is_nan() {
            self.goal_yaw
        } else if flat > 0.02 {
            motion::yaw_to(vx, vz)
        } else {
            self.yaw
        };
        self.yaw = motion::turn_towards(self.yaw, want, 24.0 * g);
        let turning = motion::wrap(self.yaw - before) / g;
        self.roll = toward(self.roll, if self.banking { clamp(turning * 3.2, -50.0, 50.0) } else { 0.0 }, 0.45);
        let climb = if flat + vy.abs() > 0.03 { clamp(motion::pitch_to(vx, vy, vz) * 0.7, -45.0, 70.0) } else { -18.0 };
        self.pitch = toward(self.pitch, if !self.goal_pitch.is_nan() { self.goal_pitch } else { climb }, 0.35);
        let hy = if !self.goal_head_yaw.is_nan() { self.goal_head_yaw } else { self.yaw + clamp(turning * 2.0, -35.0, 35.0) };
        self.head_yaw = toward_angle(self.head_yaw, hy, 0.55);
        self.head_pitch = toward(self.head_pitch, if !self.goal_head_pitch.is_nan() { self.goal_head_pitch } else { self.pitch * 0.5 }, 0.5);

        rig.pose(self.bone_body, self.x, self.y, self.z, self.yaw, self.pitch).roll(self.bone_body, self.roll).scale(self.bone_body, self.size);
        let neck = body_point(self.yaw, self.pitch, self.roll, self.size, 0.0, NECK_UP, NECK_FWD);
        rig.pose(self.bone_head, self.x + neck[0], self.y + neck[1], self.z + neck[2], self.head_yaw, self.head_pitch).scale(self.bone_head, self.size);

        self.beat = toward(self.beat, self.goal_beat, 0.35);
        self.fold = toward(self.fold, self.goal_fold, 0.28);
        self.sweep = toward(self.sweep, self.goal_sweep, 0.35);
        self.dihedral = toward(self.dihedral, self.goal_dihedral, 0.35);
        if self.beat > 0.5 {
            self.flap = (self.flap + self.goal_rate * g) % TAU;
        }
        self.wings(rig);
        self.tail_lift = toward(self.tail_lift, self.goal_tail_lift, 0.3);
        self.tail_fan = toward(self.tail_fan, self.goal_tail_fan, 0.3);
        self.tail_wave = toward(self.tail_wave, self.goal_tail_wave, 0.3);
        let twist = clamp(-self.roll * 0.3, -12.0, 12.0);
        for k in 0..self.tail_parts.len() {
            let wave = if self.tail_wave == 0.0 { 0.0 } else { self.tail_wave * (t as f64 * 0.24 - k as f64 * 0.8).sin() };
            let fan = if k == 1 { -self.tail_fan } else if k == 2 { self.tail_fan } else { 0.0 };
            rig.turn(self.tail_parts[k], self.tail_lift + wave, fan + twist, 0.0).turn(self.tip_parts[k], self.tail_lift + wave, fan + twist, 0.0);
        }
        self.leg_angle = toward(self.leg_angle, self.goal_legs, 0.4);
        for leg in self.leg_parts {
            rig.turn(leg, self.leg_angle, 0.0, 0.0);
        }
        self.crest_tilt = toward(self.crest_tilt, self.goal_crest, 0.4);
        rig.turn(self.crest_parts[0], self.crest_tilt, 0.0, 0.0).turn(self.crest_parts[1], self.crest_tilt * 1.3, 0.0, 0.0);
        if self.mode != Mode::Rebirth {
            // o ovo escondido fica perto da ave, para nunca ficar num chunk que descarrega
            let dx = rig.x(self.bone_egg) - self.x;
            let dy = rig.y(self.bone_egg) - self.y;
            let dz = rig.z(self.bone_egg) - self.z;
            if dx * dx + dy * dy + dz * dz > 9.0 {
                rig.pose(self.bone_egg, self.x, self.y, self.z, 0.0, 0.0);
            }
        }
    }

    /// As duas asas como correntes: abertas e batendo (os segmentos de fora atrasam a batida), varridas, ou dobradas nas costas, misturadas por fold.
    fn wings(&self, rig: &mut Rig) {
        let f = motion::smooth(self.fold);
        let s1 = self.beat * self.flap.sin();
        let s2 = 0.4 * self.beat * (self.flap - 0.9).sin();
        let s3 = 0.5 * self.beat * (self.flap - 1.8).sin();
        let chain = wing_chain(
            &self.wing_pivots,
            FOLD_X * f,
            lerp(self.sweep, FOLD_Y, f),
            lerp(self.dihedral + s1, FOLD_Z, f),
            &[lerp(s2, FOLD_ELBOW, f), lerp(s3, FOLD_WRIST, f)],
        );
        let tuck = FOLD_TUCK * f;
        for side in 0..2 {
            let m = if side == 0 { 1.0 } else { -1.0 };
            for k in 0..chain.len() {
                let c = chain[k];
                let part = self.wing_parts[side][k];
                rig.turn(part, c[0], m * c[1], m * c[2]).shift(part, m * c[3], c[4] + tuck, c[5]);
            }
        }
    }
}

impl Especie for Fenix {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        let p = b.anchor_point(0.0, 2.6, 0.0);
        self.x = p[0];
        self.y = p[1];
        self.z = p[2];
        self.last_x = p[0];
        self.last_y = p[1];
        self.last_z = p[2];
        self.yaw = b.ayaw;
        self.head_yaw = b.ayaw;
        self.frame_yaw = b.ayaw;
        self.owner_body = b.oyaw;
        self.last_ox = b.ox;
        self.last_oz = b.oz;
        self.on_shoulder = false;
        self.pitch = 0.0;
        self.roll = 0.0;
        self.head_pitch = 0.0;
        self.restore_looks(rig);
        self.wake(b, rig);
        rig.glow(self.part_egg, None);
        rig.hide(self.part_egg, true);
        self.mode = Mode::Fly;
        self.since = b.age;
        self.blend(b.age, 16, 0.0);
        if !self.placed {
            self.placed = true;
            self.arrived_at = b.age;
            self.size = 0.2;
        } else {
            self.size = 1.0;
        }
        rig.pose(self.bone_egg, self.x, self.y, self.z, 0.0, 0.0).roll(self.bone_egg, 0.0).scale(self.bone_egg, 1.0);
        self.defaults();
        self.pose(rig, b.age, ATUALIZA_A_CADA);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.prev_frame = self.frame;
        self.frame = t;
        let gap = if self.prev_frame < 0 { ATUALIZA_A_CADA } else { (t - self.prev_frame).min(20).max(1) };
        self.last_x = self.x;
        self.last_y = self.y;
        self.last_z = self.z;
        self.owner_body = if self.owner_body.is_nan() {
            b.oyaw
        } else {
            body_yaw(self.owner_body, b.oyaw, b.ox - self.last_ox, b.oz - self.last_oz, b.age < self.swing_until, gap)
        };
        self.last_ox = b.ox;
        self.last_oz = b.oz;
        self.rest_ticks = if b.pet_walking { 0 } else { self.rest_ticks + gap };
        self.defaults();
        self.measure_room(b, m, t);
        let off = motion::wrap(b.ayaw - self.frame_yaw).abs();
        self.frame_yaw = motion::turn_towards(self.frame_yaw, b.ayaw, (4.0 * gap as f64).max(off * 0.2));
        let pace = if self.hurrying(b) { 1.3 } else { 1.0 };
        self.phase = (self.phase + TAU / EIGHT_TICKS as f64 * gap as f64 * pace) % TAU;
        if matches!(self.mode, Mode::Fly | Mode::Land | Mode::Perch) && b.sneaking {
            // um agachar que começou com o pet aqui (não um segurado desde que ele chegou) e depois do último renascimento (segurar não repete)
            let held = b.sneak_held();
            if held >= REBIRTH_HOLD && held <= b.age && held < b.age - self.reborn_at && b.cool("renascer", REBIRTH_COOLDOWN) {
                self.start_rebirth(b, rig, m, t);
            }
        }
        match self.mode {
            Mode::Fly => self.fly(b, m, t),
            Mode::Land => self.land(b, m, t),
            Mode::Perch => self.perch(b, rig, m, t),
            Mode::Stunt => self.stunt(b, m, t),
            Mode::Rebirth => self.rebirth(b, rig, m, t),
            Mode::Visit => self.visit(b, rig, m, t),
        }
        self.song(b, rig, t);
        if self.mode != Mode::Rebirth {
            let since_arrival = b.age - self.arrived_at;
            self.size = if since_arrival < ARRIVE_TICKS { 0.2 + 0.8 * motion::smooth(since_arrival as f64 / ARRIVE_TICKS as f64) } else { 1.0 };
        }
        self.pose(rig, t, gap);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        b.particle(Particula::Chama, self.x, self.y, self.z, 14, 0.18, 0.18, 0.18, 0.03, 0);
        b.particle(Particula::Chama, self.x, self.y, self.z, 8, 0.25, 0.25, 0.25, 0.02, 0);
    }

    fn on_jump(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        if self.busy() {
            return;
        }
        if b.cool("pulo", JUMP_COOLDOWN) {
            self.start_stunt(b, rig, b.age + 1);
        } else if self.mode == Mode::Perch {
            self.flutter_at = b.age;
        }
    }

    fn on_sneak(&mut self, b: &mut Base, rig: &mut Rig, down: bool) {
        if !down {
            return;
        }
        self.wake(b, rig);
        if self.busy() {
            return;
        }
        let h = rig.world(self.bone_head, 0.0, 0.08, 0.05);
        let eye = b.dono.olho;
        let (dx, dy, dz) = (h[0] - eye[0], h[1] - eye[1], h[2] - eye[2]);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let allowed = SONG_ANGLE + (0.2f64).atan2(d.max(0.2)).to_degrees();
        if b.owner_looks_at(h[0], h[1], h[2], allowed) && b.cool("canto", SONG_COOLDOWN) {
            let agora = b.age + 1;
            self.sing(b, rig, agora);
        }
    }

    /// Um golpe vira o corpo do dono para a cabeça em todos os clientes (o ombro em que ela senta vira junto).
    fn on_swing(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.swing_until = b.age + 6;
    }

    fn on_click(&mut self, b: &mut Base, rig: &mut Rig, left: bool) {
        if !left {
            if b.cool("carinho", 30) {
                b.emote("♥", 0xFF5F6D, 30, 0.5);
            }
            return;
        }
        // o clique esquerdo repete a visita ao ombro de outro jogador, agora no ombro do dono
        if self.busy() || !b.cool("visita", VISIT_COOLDOWN) {
            return;
        }
        self.start_visit(b, rig, b.age + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oito_cruza_o_centro_e_os_lacos_sao_espelhos() {
        let (w, d, r) = (EIGHT_WIDTH, EIGHT_DEPTH, EIGHT_RISE);
        let perto = |a: [f64; 3], e: [f64; 3]| a.iter().zip(e).all(|(x, y)| (x - y).abs() < 1e-9);
        assert!(perto(eight(0.0, w, d, r), [0.0, 0.0, 0.0]));
        assert!(perto(eight(std::f64::consts::PI, w, d, r), [0.0, 0.0, 0.0]));
        assert!(perto(eight(std::f64::consts::FRAC_PI_2, w, d, r), [w, r, 0.0]));
        assert!(perto(eight(3.0 * std::f64::consts::FRAC_PI_2, w, d, r), [-w, r, 0.0]));
        for i in 0..64 {
            let fase = i as f64 * std::f64::consts::PI / 32.0;
            let a = eight(fase, w, d, r);
            let e = eight(fase + std::f64::consts::PI, w, d, r);
            assert!((a[0] + e[0]).abs() < 1e-9 && (a[1] - e[1]).abs() < 1e-9 && (a[2] - e[2]).abs() < 1e-9);
            assert!(a[1] >= 0.0 && a[1] <= r + 1e-9 && a[0].abs() <= w + 1e-9 && a[2].abs() <= d + 1e-9);
        }
        assert!(perto(eight(0.7, w, d, r), eight(0.7 + TAU, w, d, r)));
    }

    #[test]
    fn rotacao_e_a_do_rig_e_ponto_do_corpo_sem_roll_e_o_local() {
        let id = rotation(0.0, 0.0, 0.0);
        assert!((0..9).all(|i| (id[i] - if i % 4 == 0 { 1.0 } else { 0.0 }).abs() < 1e-12));
        // Yaw 90 leva a frente (+z) para +x na matriz (o Rig aplica o sinal do yaw no osso).
        let r = rotation(90.0, 0.0, 0.0);
        assert!((r[2] - 1.0).abs() < 1e-12 && r[8].abs() < 1e-12);
        let a = body_point(33.0, -12.0, 0.0, 1.0, 0.1, 0.2, 0.3);
        let e = motion::local(33.0, -12.0, 0.1, 0.2, 0.3);
        assert!((0..3).all(|i| (a[i] - e[i]).abs() < 1e-12));
        let dobro = body_point(0.0, 0.0, 0.0, 2.0, 0.1, 0.2, 0.3);
        assert!((dobro[1] - 0.4).abs() < 1e-12);
    }

    #[test]
    fn segmentos_da_asa_ficam_unidos_e_as_pontas_somam_os_giros() {
        let pivos = [[0.17, 0.11, 0.04], [0.41, 0.11, 0.02], [0.62, 0.11, -0.01]];
        let aplica = |pivo: &[f64; 3], c: &[f64; 6], p: [f64; 3]| {
            let m = rotation(c[1], c[0], c[2]);
            let q = [p[0] - pivo[0], p[1] - pivo[1], p[2] - pivo[2]];
            [
                c[3] + pivo[0] + m[0] * q[0] + m[1] * q[1] + m[2] * q[2],
                c[4] + pivo[1] + m[3] * q[0] + m[4] * q[1] + m[5] * q[2],
                c[5] + pivo[2] + m[6] * q[0] + m[7] * q[1] + m[8] * q[2],
            ]
        };
        let poses = [[0.0, 4.0, 6.0, 0.0, 0.0], [0.0, 4.0, 50.0, 17.6, 22.0], [12.0, 58.0, 4.0, 0.0, 0.0], [FOLD_X, FOLD_Y, FOLD_Z, FOLD_ELBOW, FOLD_WRIST]];
        for p in poses {
            let c = wing_chain(&pivos, p[0], p[1], p[2], &[p[3], p[4]]);
            assert_eq!(c[0], [p[0], p[1], p[2], 0.0, 0.0, 0.0]);
            assert!((c[1][2] - (p[2] + p[3])).abs() < 1e-12 && (c[2][2] - (p[2] + p[3] + p[4])).abs() < 1e-12);
            for k in 1..3 {
                let pelo_pai = aplica(&pivos[k - 1], &c[k - 1], pivos[k]);
                let pelo_proprio = aplica(&pivos[k], &c[k], pivos[k]);
                assert!((0..3).all(|i| (pelo_pai[i] - pelo_proprio[i]).abs() < 1e-9), "junta {k}");
            }
        }
    }

    #[test]
    fn renascimento_queima_vira_ovo_e_sai_maior() {
        assert_eq!(rebirth_size(0), 1.0);
        assert_eq!(rebirth_size(IGNITE_END - 1), 1.0);
        assert_eq!(rebirth_size(ASH_END), 0.0);
        let mut maior: f64 = 0.0;
        for r in 0..=REBIRTH_TICKS {
            let (ave, ovo) = (rebirth_size(r), egg_size(r));
            assert_eq!(ave.min(ovo), 0.0, "ave e ovo juntos no tick {r}");
            assert_eq!(ovo > 0.0, r > ASH_END && r < HATCH_AT, "tick {r}");
            assert!((rebirth_size(r + 1) - ave).abs() <= 0.36, "salto no tick {r}");
            maior = maior.max(ave);
        }
        assert_eq!(maior, REBORN_SIZE);
        assert_eq!(rebirth_size(REBIRTH_TICKS), 1.0);
        assert_eq!(egg_size(HATCH_AT), 0.0);
        for c in CRACKS {
            assert!(c > ASH_END + 6 && c < HATCH_AT && egg_size(c) >= 1.0);
            assert!(egg_wobble(c + 1).abs() > 1.0);
        }
        assert_eq!(egg_wobble(ASH_END), 0.0);
        assert_eq!(egg_wobble(CRACKS[0] + 6), 0.0);
    }

    #[test]
    fn corpo_do_dono_segue_o_cliente_e_o_ombro_fica_a_direita() {
        assert_eq!(body_yaw(0.0, 30.0, 0.0, 0.0, false, 2), 0.0, "virar pouco a cabeça não vira o corpo");
        assert!((body_yaw(0.0, 80.0, 0.0, 0.0, false, 2) - (80.0 - BODY_TURN)).abs() < 1e-9);
        assert!((body_yaw(170.0, -100.0, 0.0, 0.0, false, 2) - (-150.0)).abs() < 1e-9, "passa pelo ±180 pelo caminho curto");
        assert!((body_yaw(40.0, 0.0, 0.0, 0.0, true, 2) - 40.0 * 0.49).abs() < 1e-9, "um golpe vira o corpo para a cabeça");
        assert_eq!(body_yaw(0.0, 0.0, 0.01, 0.01, false, 2), 0.0, "um passinho de nada não conta");
        let sul = shoulder(0.0, 64.0, 0.0, 0.0, false);
        assert!((sul[0] - SHOULDER_SIDE).abs() < 1e-9 && (sul[1] - (64.0 + SHOULDER_UP + FEET)).abs() < 1e-9);
        assert!((shoulder(0.0, 64.0, 0.0, 0.0, true)[1] - (sul[1] - SNEAK_DROP)).abs() < 1e-9, "agachado o ombro desce");
        assert!((toward(10.0, 10.04, 0.3) - 10.04).abs() < 1e-12 && (toward(0.0, 10.0, 0.5) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn caminho_ate_o_ombro_recusa_qualquer_bloco() {
        let ar = |_: f64, _: f64, _: f64| true;
        assert!(route_open(&ar, [0.0, 66.0, 0.0], [3.0, 65.5, 0.0], LAND_ARC, ROUTE_STEP));
        let parede = |x: f64, _: f64, _: f64| !(x > 1.4 && x < 1.6);
        assert!(!route_open(&parede, [0.0, 66.0, 0.0], [3.0, 65.5, 0.0], LAND_ARC, ROUTE_STEP));
        let teto = |_: f64, y: f64, _: f64| y < 66.3;
        assert!(!route_open(&teto, [0.0, 66.0, 0.0], [0.0, 66.0, 3.0], LAND_ARC, ROUTE_STEP), "o arco também é conferido");
        assert!(route_open(&teto, [0.0, 66.0, 0.0], [0.0, 66.0, 3.0], 0.0, ROUTE_STEP), "sem arco a reta passaria");
        assert!(!route_open(&|_, _, _| false, [1.0, 65.0, 1.0], [1.0, 65.0, 1.0], LAND_ARC, ROUTE_STEP));
        let s = shoulder(0.0, 64.0, 0.0, 0.0, false);
        assert!(perch_open(&ar, s[0], s[1], s[2]));
        assert!(!perch_open(&|_, y, _| y < s[1] + PERCH_CLEAR - 0.01, s[0], s[1], s[2]), "teto colado na cabeça: não cabe");
    }
}
