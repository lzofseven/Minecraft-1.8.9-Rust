//! Módulo "Explosões" do LzTweaks (`mod_explosoes`): efeito próprio para a explosão da fireball e da TNT. Só visual e
//! só no cliente: o gatilho é o S27 (posição e força), a quebra dos blocos e o empurrão continuam vindo do servidor e
//! nada vai para a rede.
//!
//! Dois estilos:
//! - Realista: clarão, bola de fogo que cresce e vira fumaça subindo, onda de choque e brilho no chão, faíscas e
//!   brasas com gravidade, detritos com a textura dos blocos atingidos e a luz piscando no terreno (`luz`).
//! - Mágico: estrela de luz, orbe, anéis de energia, selo de runas no chão, purpurina e cometas em espiral, com os
//!   sprites e o brilho das auras novas (`aura::atlas`, `particle_pass::GLOW`).
//!
//! Duas camadas, como a Aura, em vetores de tamanho fixo (nada é alocado por tick nem por quadro):
//! - formas desenhadas a cada quadro a partir da idade da explosão (clarão, lóbulos de fogo, anéis): lisas a
//!   qualquer FPS;
//! - partículas soltas simuladas por tick e interpoladas no quadro (faíscas, brasas, fumaça, poeira, detritos).
//!
//! Para não atrapalhar o PvP: perto da câmera tudo fica transparente e nada escurece o fundo (a fireball explode no
//! pé de quem pula com ela), nenhum sprite passa de um ângulo fixo da tela, e o tremor de câmera vem desligado. O
//! custo fica preso a um teto de partículas vivas por intensidade e cai sozinho quando o FPS cai (`fator_fps`).

use crate::aura::atlas::Sprite;
use crate::aura::{de_hsv, Paleta};
use crate::lzcfg::LzConfig;
use crate::mth::hash01;
use crate::particles::{atlas_uv, cor_de_bloco, icone_de_bloco, Env, ExplosionPacket};
use glam::DVec3;
use mc_render::particle_pass::{CHAO, GIRO_SHIFT, GLOW, MIRRORED};
use mc_render::{LuzPontual, ParticleBatch, ParticleDraw, ParticleInstance, Tex};

pub const CAT: &str = "mod_explosoes";

pub const ESTILOS: [&str; 2] = ["Realista", "Mágico"];
pub const DESCRICOES: [&str; 2] = [
    "Clarão, bola de fogo que vira fumaça, onda de choque, faíscas e detritos dos blocos",
    "Estrela de luz, anéis de energia, selo de runas e purpurina, como as auras",
];
pub const CORES: [&str; 6] = ["Laranja", "Azul", "Roxo", "Verde", "Arco-íris", "Cor da aura"];
pub const INTENSIDADES: [&str; 3] = ["Leve", "Média", "Exagerada"];
/// Tamanho e duração (multiplicadores) no menu.
pub const ESCALA_MIN: f64 = 0.5;
pub const ESCALA_MAX: f64 = 2.0;
pub const ESCALA_PASSO: f64 = 0.1;

/// Força a partir da qual a explosão conta como TNT (a TNT manda 4, o creeper 3); abaixo é fireball. A fireball do
/// Mush chega com 2 (conferido nos S27 crus da caixa-preta) e a do ghast com 1.
pub const FORCA_TNT: f32 = 3.0;
/// Força levada em conta no tamanho e na quantidade (a carga de um creeper energizado já é o máximo útil).
const FORCA_MIN: f32 = 0.5;
const FORCA_MAX: f32 = 8.0;
/// Força de referência (TNT): as quantidades e a duração da tabela valem para ela.
const FORCA_REF: f64 = 4.0;
/// Raio visual (blocos) = base + força x isto: TNT 2,35, fireball do Mush 1,35, ghast 0,85.
const RAIO_BASE: f64 = 0.35;
const RAIO_POR_FORCA: f64 = 0.5;
/// Detritos: maior meio lado dividido pela distância ao olho (pedaço de bloco nunca vira um quadrado na tela).
const DETRITO_ANG: f64 = 0.045;

/// Laranja, azul, roxo e verde (as quatro primeiras cores do menu).
const CORES_FIXAS: [[f32; 3]; 4] = [[1.0, 0.5, 0.12], [0.25, 0.6, 1.0], [0.68, 0.32, 1.0], [0.3, 1.0, 0.42]];
/// Multiplicador das quantidades por intensidade e o teto de partículas soltas vivas de cada uma.
const QTD: [f64; 3] = [0.5, 1.0, 1.8];
const TETOS: [usize; 3] = [200, 400, MAX_PARTS];

// --- Memória fixa ------------------------------------------------------------------------------------------------
/// Partículas soltas vivas no máximo (todas as explosões juntas).
pub const MAX_PARTS: usize = 720;
/// Explosões acompanhadas ao mesmo tempo (uma nova toma o lugar da mais velha).
pub const MAX_EVENTOS: usize = 12;
/// Formas por explosão num quadro, no máximo (clarão, lóbulos, anéis, runas).
const FORMAS_POR_EVENTO: usize = 56;
/// Sprites num quadro, no máximo: o custo de GPU fica preso a ele.
pub const MAX_DESENHO: usize = MAX_PARTS + MAX_EVENTOS * FORMAS_POR_EVENTO;

// --- Desempenho --------------------------------------------------------------------------------------------------
/// Com o FPS em `FPS_CHEIO` ou mais nasce tudo; até `FPS_MINIMO` a quantidade cai em linha até `FATOR_MIN`. O cheio
/// fica abaixo dos 60 do vsync (ligado por padrão): só corta quando o jogo cai de verdade, não por estar travado em 60.
const FPS_CHEIO: f64 = 55.0;
const FPS_MINIMO: f64 = 25.0;
const FATOR_MIN: f64 = 0.35;

// --- Visão (PvP) -------------------------------------------------------------------------------------------------
/// Distância (blocos) do olho em que um sprite grande começa a aparecer e em que aparece inteiro.
const PERTO_SOME: f64 = 1.5;
const PERTO_INTEIRO: f64 = 6.0;
/// O mesmo para os pontos de luz (faíscas, brasas, purpurina, cometas): só somem colados no olho.
const PERTO_SOME_PEQ: f64 = 0.3;
const PERTO_INTEIRO_PEQ: f64 = 1.2;
/// A fumaça só cobre (escurece) o fundo a partir desta distância; antes disso só soma luz.
const COBRE_DE: f64 = 2.5;
const COBRE_ATE: f64 = 7.0;
/// Maior meio lado de um sprite dividido pela distância ao olho (~24° de meia abertura).
const ANG_MAX: f64 = 0.45;
/// O mesmo para os pontos de luz (~17°): colados no olho continuam pontos.
const ANG_PONTO: f64 = 0.3;
/// O mesmo para os anéis: só o contorno aparece (o miolo é vazio), então passam da tela sem tapar nada.
const ANG_ANEL: f64 = 1.5;
/// Quanto os pontos de luz coloridos cobrem o fundo: só somando luz, no céu claro eles saturam em branco.
const PONTO_COBRE: f32 = 0.5;
/// Raio do contorno do sprite `Anel` em meios lados (o atlas desenha o anel a 0,66 do centro à borda).
const ANEL_RAIO: f64 = 0.66;
/// Quanto um brilho sem fumaça ainda cobre do fundo (as cores aparecem num céu claro).
const COBRE_BASE: f32 = 0.12;

// --- Luz e tremor ------------------------------------------------------------------------------------------------
/// Raio da luz no terreno em raios da explosão.
const LUZ_RAIOS: f64 = 4.5;
/// Força da luz no pico (TNT; cresce com a raiz da força).
const LUZ_PICO: f64 = 1.5;
/// Maior giro do tremor (graus) somando todas as explosões, e o de uma TNT colada no jogador.
const TREMOR_MAX: f64 = 2.0;
const TREMOR_TNT: f64 = 1.2;

/// Ticks por segundo.
const TPS: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estilo {
    Realista,
    Magico,
}

/// A cor escolhida: uma fixa (as quatro do menu ou a da aura) ou o arco-íris.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CorEsc {
    Fixa([f32; 3]),
    ArcoIris,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Fireball,
    Tnt,
}

impl Tipo {
    pub fn da_forca(forca: f32) -> Self {
        if forca >= FORCA_TNT {
            Tipo::Tnt
        } else {
            Tipo::Fireball
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExplosaoCfg {
    pub ligado: bool,
    pub estilo: Estilo,
    pub cor: CorEsc,
    /// 0 Leve, 1 Média, 2 Exagerada.
    pub intensidade: u8,
    pub tamanho: f64,
    pub duracao: f64,
    pub fireball: bool,
    pub tnt: bool,
    pub tremor: bool,
    /// Mantém as partículas vanilla de explosão junto do efeito (o padrão é trocar).
    pub manter_vanilla: bool,
}

impl Default for ExplosaoCfg {
    fn default() -> Self {
        Self {
            ligado: true,
            estilo: Estilo::Realista,
            cor: CorEsc::Fixa(CORES_FIXAS[0]),
            intensidade: 1,
            tamanho: 1.0,
            duracao: 1.0,
            fireball: true,
            tnt: true,
            tremor: false,
            manter_vanilla: false,
        }
    }
}

impl ExplosaoCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        let cor = match c.int(CAT, "cor", 0) {
            i @ 0..=3 => CorEsc::Fixa(CORES_FIXAS[i as usize]),
            4 => CorEsc::ArcoIris,
            5 => crate::aura::AuraCfg::from(c).cor_principal().map_or(CorEsc::ArcoIris, CorEsc::Fixa),
            _ => d.cor,
        };
        let escala = |k: &str, padrao: f64| Some(c.float(CAT, k, padrao as f32) as f64).filter(|v| v.is_finite()).map_or(padrao, |v| v.clamp(ESCALA_MIN, ESCALA_MAX));
        Self {
            ligado: c.bool(CAT, "enabled", d.ligado),
            estilo: if c.int(CAT, "estilo", 0) == 1 { Estilo::Magico } else { Estilo::Realista },
            cor,
            intensidade: c.int(CAT, "intensidade", d.intensidade as i32).clamp(0, INTENSIDADES.len() as i32 - 1) as u8,
            tamanho: escala("tamanho", d.tamanho),
            duracao: escala("duracao", d.duracao),
            fireball: c.bool(CAT, "fireball", d.fireball),
            tnt: c.bool(CAT, "tnt", d.tnt),
            tremor: c.bool(CAT, "tremor", d.tremor),
            manter_vanilla: c.bool(CAT, "vanilla", d.manter_vanilla),
        }
    }

    /// O efeito próprio vale para uma explosão desta força?
    pub fn aplica(&self, forca: f32) -> bool {
        self.ligado
            && forca.is_finite()
            && match Tipo::da_forca(forca) {
                Tipo::Fireball => self.fireball,
                Tipo::Tnt => self.tnt,
            }
    }

    /// As partículas vanilla de explosão nascem? Sem o efeito próprio sempre; com ele, só pedindo.
    pub fn vanilla(&self, forca: f32) -> bool {
        !self.aplica(forca) || self.manter_vanilla
    }
}

/// Quanto da quantidade nasce com este FPS (o último segundo medido; 0 = ainda sem medida).
pub fn fator_fps(fps: u32) -> f64 {
    if fps == 0 {
        return 1.0;
    }
    ((fps as f64 - FPS_MINIMO) / (FPS_CHEIO - FPS_MINIMO)).clamp(FATOR_MIN, 1.0)
}

// --- Estado ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tp {
    /// Risco rápido com gravidade, alinhado com a velocidade.
    Faisca,
    /// Ponto quente que flutua e cai devagar, piscando.
    Brasa,
    /// Nuvem que cresce e sobe.
    Fumaca,
    /// Poeira do chão, para fora.
    Poeira,
    /// Pedaço de bloco com a textura dele, quicando no chão.
    Detrito,
    /// Purpurina do Mágico: estrelinhas que piscam.
    Glitter,
    /// Cometa do Mágico: sobe em espiral em volta do centro.
    Cometa,
}

#[derive(Clone, Copy, Debug)]
struct Part {
    tp: Tp,
    pos: DVec3,
    ant: DVec3,
    vel: DVec3,
    /// Centro da espiral (cometas).
    centro: DVec3,
    idade: u16,
    vida: u16,
    /// Meio lado no começo e no fim da vida.
    tam: [f32; 2],
    cor: [f32; 3],
    cor_fim: [f32; 3],
    alfa: f32,
    calor: f32,
    cobre: f32,
    sprite: Sprite,
    rot: f32,
    vrot: f32,
    semente: u32,
    /// Detritos: UV no atlas de blocos e a luz (céu, bloco) do lugar.
    uv: [f32; 4],
    luz: [u8; 2],
}

impl Part {
    const VAZIA: Self = Self {
        tp: Tp::Brasa,
        pos: DVec3::ZERO,
        ant: DVec3::ZERO,
        vel: DVec3::ZERO,
        centro: DVec3::ZERO,
        idade: 0,
        vida: 1,
        tam: [0.0; 2],
        cor: [0.0; 3],
        cor_fim: [0.0; 3],
        alfa: 0.0,
        calor: 0.0,
        cobre: 0.0,
        sprite: Sprite::Brilho,
        rot: 0.0,
        vrot: 0.0,
        semente: 0,
        uv: [0.0; 4],
        luz: [0; 2],
    };

    /// Fração da vida já passada no quadro.
    fn k(&self, parcial: f64) -> f32 {
        ((self.idade as f64 + parcial) / self.vida as f64).clamp(0.0, 1.0) as f32
    }
}

#[derive(Clone, Copy, Debug)]
struct Evento {
    viva: bool,
    centro: DVec3,
    /// Altura do chão embaixo (topo do primeiro bloco sólido), se estiver perto.
    chao: Option<f64>,
    /// Raio visual (blocos), já com o tamanho do menu.
    raio: f64,
    forca: f32,
    estilo: Estilo,
    cor: CorEsc,
    /// Multiplicador da duração.
    dur: f64,
    intensidade: u8,
    /// Momento do disparo, em ticks com fração.
    t0: f64,
    semente: u64,
    /// Lóbulos da bola de fogo.
    lobos: u8,
}

impl Evento {
    const VAZIO: Self = Self {
        viva: false,
        centro: DVec3::ZERO,
        chao: None,
        raio: 1.0,
        forca: 1.0,
        estilo: Estilo::Realista,
        cor: CorEsc::ArcoIris,
        dur: 1.0,
        intensidade: 1,
        t0: 0.0,
        semente: 0,
        lobos: 0,
    };

    /// Idade em segundos.
    fn idade(&self, agora: f64) -> f64 {
        ((agora - self.t0) / TPS).max(0.0)
    }

    /// Até quando (segundos) as formas aparecem.
    fn fim(&self) -> f64 {
        match self.estilo {
            Estilo::Realista => 2.6 * self.dur,
            Estilo::Magico => 2.2 * self.dur,
        }
    }

    fn h(&self, i: u64) -> f64 {
        hash01(self.semente, i)
    }

    /// Os tons do elemento `k` (no arco-íris cada elemento tem um matiz, que gira com o tempo).
    fn paleta(&self, k: f64, a: f64) -> Paleta {
        paleta(self.cor, k + a * 0.09)
    }
}

fn paleta(cor: CorEsc, k: f64) -> Paleta {
    match cor {
        CorEsc::Fixa(c) => Paleta::de(c),
        // `k` em 0..1/4 (elementos do mesmo efeito) já dá uma volta inteira no círculo de cores.
        CorEsc::ArcoIris => Paleta::de(de_hsv((k * 4.0).rem_euclid(1.0) as f32, 0.85, 1.0)),
    }
}

/// O que o quadro precisa para desenhar: o tempo e o olho.
#[derive(Clone, Copy, Debug)]
pub struct Vista {
    pub tick: u64,
    pub parcial: f64,
    pub olho: DVec3,
}

impl Vista {
    fn agora(&self) -> f64 {
        self.tick as f64 + self.parcial.clamp(0.0, 1.0)
    }
}

pub struct Explosoes {
    parts: [Part; MAX_PARTS],
    n: usize,
    eventos: [Evento; MAX_EVENTOS],
    /// Quantas já nasceram (semente de cada explosão).
    disparos: u64,
    /// Próxima partícula a ser trocada quando o vetor está cheio.
    sobre: usize,
}

impl Default for Explosoes {
    fn default() -> Self {
        Self { parts: [Part::VAZIA; MAX_PARTS], n: 0, eventos: [Evento::VAZIO; MAX_EVENTOS], disparos: 0, sobre: 0 }
    }
}

/// Textura de um bloco atingido para os detritos.
#[derive(Clone, Copy)]
struct Pedra {
    icone: u16,
    cor: [f32; 3],
}

/// Detritos sem nenhum bloco destruído (base da quantidade) e a mais por bloco destruído.
const DETRITOS_SEM_BLOCO: f64 = 6.0;
const DETRITOS_POR_BLOCO: usize = 3;

/// Quantos tipos de bloco os detritos usam de uma explosão.
const PEDRAS: usize = 6;

/// Guarda a textura do bloco `st` (sem repetir e sem ar) entre as dos detritos.
fn pegar(env: &Env, pedras: &mut [Pedra; PEDRAS], np: &mut usize, st: u16) {
    if st >> 4 == 0 || *np >= PEDRAS {
        return;
    }
    let icone = icone_de_bloco(env, st);
    if !pedras[..*np].iter().any(|p| p.icone == icone) {
        pedras[*np] = Pedra { icone, cor: cor_de_bloco(env, st) };
        *np += 1;
    }
}

fn solido(env: &Env, p: DVec3) -> bool {
    let st = env.world.block(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    st >> 4 != 0 && env.table.full_cube(st)
}

/// Topo do primeiro bloco sólido até `fundo` blocos abaixo do centro.
fn procura_chao(env: &Env, c: DVec3, fundo: f64) -> Option<f64> {
    let (x, z) = (c.x.floor() as i32, c.z.floor() as i32);
    let y0 = c.y.floor() as i32;
    let ate = (c.y - fundo).floor() as i32;
    (ate..=y0).rev().find(|&y| {
        let st = env.world.block(x, y, z);
        st >> 4 != 0 && env.table.full_cube(st)
    }).map(|y| y as f64 + 1.0)
}

pub(crate) fn suave(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn misturar(a: [f32; 3], b: [f32; 3], k: f64) -> [f32; 3] {
    let k = k.clamp(0.0, 1.0) as f32;
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

pub(crate) fn vezes(c: [f32; 3], k: f64) -> [f32; 3] {
    [c[0] * k as f32, c[1] * k as f32, c[2] * k as f32]
}

/// Direção unitária uniforme a partir de dois números em 0..1; `cima` puxa para o hemisfério de cima (0 = esfera).
fn direcao(h1: f64, h2: f64, cima: f64) -> DVec3 {
    let y = (2.0 * h2 - 1.0) * (1.0 - cima) + h2 * cima;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let t = h1 * std::f64::consts::TAU;
    DVec3::new(r * t.cos(), y, r * t.sin())
}

/// Cinza da fumaça, levemente puxado para a sombra da cor.
fn cor_fumaca(p: &Paleta) -> [f32; 3] {
    misturar([0.27, 0.27, 0.27], p.escuro, 0.08)
}

impl Explosoes {
    pub fn vivas(&self) -> usize {
        self.n
    }

    pub fn ativo(&self) -> bool {
        self.n > 0 || self.eventos.iter().any(|e| e.viva)
    }

    pub fn eventos_vivos(&self) -> usize {
        self.eventos.iter().filter(|e| e.viva).count()
    }

    /// Some tudo (troca de mundo, módulo desligado).
    pub fn limpar(&mut self) {
        self.n = 0;
        for e in &mut self.eventos {
            e.viva = false;
        }
    }

    /// Uma partícula nova; com o vetor cheio toma o lugar de outra (girando, as mais antigas saem primeiro).
    fn nascer(&mut self, p: Part, teto: usize) {
        if self.n < teto.min(MAX_PARTS) {
            self.parts[self.n] = p;
            self.n += 1;
        } else if self.n > 0 {
            self.sobre = (self.sobre + 1) % self.n;
            self.parts[self.sobre] = p;
        }
    }

    /// S27 de uma explosão que o efeito próprio cobre (ver `ExplosaoCfg::aplica`), chamado antes de os blocos
    /// atingidos sumirem do mundo (a textura dos detritos vem deles). `tick` e `parcial`: o momento do disparo.
    pub fn disparar(&mut self, env: &Env, cfg: &ExplosaoCfg, e: &ExplosionPacket, tick: u64, parcial: f64, fps: u32) {
        if !cfg.aplica(e.strength) || !e.pos.is_finite() {
            return;
        }
        let forca = e.strength.clamp(FORCA_MIN, FORCA_MAX);
        self.disparos += 1;
        let semente = hash01(self.disparos, e.pos.x.to_bits() ^ e.pos.y.to_bits().rotate_left(21) ^ e.pos.z.to_bits().rotate_left(42)).to_bits();
        let raio = cfg.tamanho * (RAIO_BASE + RAIO_POR_FORCA * forca as f64);
        let intensidade = cfg.intensidade.min(2);
        let ev = Evento {
            viva: true,
            centro: e.pos,
            chao: procura_chao(env, e.pos, raio * 1.6),
            raio,
            forca,
            estilo: cfg.estilo,
            cor: cfg.cor,
            // A fireball é mais curta que a TNT (a ~2/3 com a força 2 do Mush).
            dur: cfg.duracao * (forca as f64 / FORCA_REF).sqrt().clamp(0.6, 1.2),
            intensidade,
            t0: tick as f64 + parcial.clamp(0.0, 1.0),
            semente,
            lobos: [12u8, 16, 20][intensidade as usize],
        };
        let slot = match self.eventos.iter().position(|x| !x.viva) {
            Some(i) => i,
            None => self.eventos.iter().enumerate().min_by(|a, b| a.1.t0.total_cmp(&b.1.t0)).map_or(0, |(i, _)| i),
        };
        self.eventos[slot] = ev;
        // Quantidade: intensidade x força (raiz, em relação à TNT) x FPS.
        let k = QTD[intensidade as usize] * (forca as f64 / FORCA_REF).sqrt().clamp(0.5, 1.4) * fator_fps(fps);
        let teto = TETOS[intensidade as usize];
        let qtd = |base: f64| (base * k).round() as usize;
        match cfg.estilo {
            Estilo::Realista => {
                for i in 0..qtd(70.0) {
                    self.faisca(&ev, i as u64, teto);
                }
                for i in 0..qtd(40.0) {
                    self.brasa(&ev, i as u64, teto);
                }
                for i in 0..qtd(12.0) {
                    self.fumaca(&ev, i as u64, teto);
                }
                if let Some(y) = ev.chao.filter(|y| ev.centro.y - y < ev.raio * 1.2) {
                    for i in 0..qtd(16.0) {
                        self.poeira(&ev, y, i as u64, teto);
                    }
                }
                // Detritos pelos blocos destruídos (a fireball do Mush quase não quebra nada: só um punhado do chão).
                let n = qtd(40.0).min(qtd(DETRITOS_SEM_BLOCO) + e.blocks.len() * DETRITOS_POR_BLOCO);
                self.detritos(env, &ev, e, n, teto);
            }
            Estilo::Magico => {
                for i in 0..qtd(100.0) {
                    self.glitter(&ev, i as u64, teto);
                }
                for i in 0..qtd(24.0) {
                    self.cometa(&ev, i as u64, teto);
                }
                for i in 0..qtd(30.0) {
                    self.brasa(&ev, i as u64 + 1000, teto);
                }
            }
        }
    }

    fn base(ev: &Evento, tp: Tp, pos: DVec3, vel: DVec3, vida: f64, semente: u64) -> Part {
        Part {
            tp,
            pos,
            ant: pos,
            vel,
            centro: ev.centro,
            vida: (vida * ev.dur).round().clamp(2.0, 600.0) as u16,
            // A da explosão junto: o pisca, o balanço e o giro mudam de uma explosão para outra.
            semente: (ev.semente ^ semente.wrapping_mul(0x9E37_79B9_7F4A_7C15)) as u32,
            ..Part::VAZIA
        }
    }

    fn faisca(&mut self, ev: &Evento, i: u64, teto: usize) {
        let h = |j: u64| ev.h(1000 + i * 8 + j);
        let dir = direcao(h(0), h(1), 0.45);
        let v = ev.raio.sqrt() * (0.35 + 0.55 * h(2));
        let pal = ev.paleta(h(3) * 0.3, 0.0);
        let mut p = Self::base(ev, Tp::Faisca, ev.centro + dir * ev.raio * 0.2, dir * v, 12.0 + 14.0 * h(4), i);
        p.sprite = Sprite::Risco;
        let t = (0.16 + 0.1 * h(5)) as f32 * ev.raio.sqrt() as f32;
        p.tam = [t, t * 0.5];
        (p.cor, p.cor_fim) = (pal.base, pal.escuro);
        (p.alfa, p.calor) = (1.0, 0.3);
        self.nascer(p, teto);
    }

    fn brasa(&mut self, ev: &Evento, i: u64, teto: usize) {
        let h = |j: u64| ev.h(2000 + i * 8 + j);
        let dir = direcao(h(0), h(1), 0.6);
        let v = ev.raio.sqrt() * (0.12 + 0.3 * h(2));
        let pal = ev.paleta(h(3), 0.0);
        let mut p = Self::base(ev, Tp::Brasa, ev.centro + dir * ev.raio * 0.35 * h(6), dir * v, 24.0 + 26.0 * h(4), i);
        p.sprite = Sprite::Nucleo;
        let t = (0.07 + 0.06 * h(5)) as f32;
        p.tam = [t, t * 0.4];
        (p.cor, p.cor_fim) = (pal.claro, pal.escuro);
        (p.alfa, p.calor, p.cobre) = (1.0, 0.4, PONTO_COBRE);
        self.nascer(p, teto);
    }

    fn fumaca(&mut self, ev: &Evento, i: u64, teto: usize) {
        let h = |j: u64| ev.h(3000 + i * 8 + j);
        let dir = direcao(h(0), h(1), 0.7);
        let r = ev.raio;
        let mut p = Self::base(ev, Tp::Fumaca, ev.centro + dir * r * (0.3 + 0.5 * h(2)), dir * 0.06 * r.sqrt() + DVec3::Y * (0.03 + 0.05 * h(5)), 50.0 + 34.0 * h(3), i);
        p.sprite = Sprite::Fumaca;
        let t = (r * (0.38 + 0.22 * h(4))) as f32;
        p.tam = [t, t * 1.8];
        let cinza = cor_fumaca(&ev.paleta(0.0, 0.0));
        let b = 0.8 + 0.6 * h(6);
        (p.cor, p.cor_fim) = (vezes(cinza, 1.15 * b), vezes(cinza, 0.95 * b));
        (p.alfa, p.cobre) = (0.55 + 0.15 * h(5) as f32, 0.95);
        p.rot = (h(7) * std::f64::consts::TAU) as f32;
        p.vrot = ((h(7) - 0.5) * 0.06) as f32;
        self.nascer(p, teto);
    }

    fn poeira(&mut self, ev: &Evento, chao: f64, i: u64, teto: usize) {
        let h = |j: u64| ev.h(4000 + i * 8 + j);
        let a = (i as f64 + h(0) * 0.6) / 16.0 * std::f64::consts::TAU;
        let dir = DVec3::new(a.cos(), 0.0, a.sin());
        let r = ev.raio;
        let pos = DVec3::new(ev.centro.x, chao + 0.25, ev.centro.z) + dir * r * 0.4;
        let mut p = Self::base(ev, Tp::Poeira, pos, dir * r.sqrt() * (0.28 + 0.15 * h(1)) + DVec3::Y * 0.02, 22.0 + 16.0 * h(2), i);
        p.sprite = Sprite::Fumaca;
        let t = (r * (0.3 + 0.12 * h(3))) as f32;
        p.tam = [t, t * 2.2];
        (p.cor, p.cor_fim) = ([0.5, 0.45, 0.38], [0.42, 0.39, 0.34]);
        (p.alfa, p.cobre) = (0.3, 0.75);
        p.rot = (h(4) * std::f64::consts::TAU) as f32;
        p.vrot = ((h(5) - 0.5) * 0.05) as f32;
        self.nascer(p, teto);
    }

    fn detritos(&mut self, env: &Env, ev: &Evento, e: &ExplosionPacket, n: usize, teto: usize) {
        // As texturas: os blocos atingidos (ainda no mundo) e, sem eles, os de volta do centro (o chão).
        let mut pedras = [Pedra { icone: 0, cor: [0.0; 3] }; PEDRAS];
        let mut np = 0;
        for &(x, y, z) in e.blocks.iter().take(64) {
            pegar(env, &mut pedras, &mut np, env.world.block(x, y, z));
        }
        if np == 0 {
            let (cx, cy, cz) = (ev.centro.x.floor() as i32, ev.centro.y.floor() as i32, ev.centro.z.floor() as i32);
            for dy in [-1, 0, -2, 1] {
                for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    pegar(env, &mut pedras, &mut np, env.world.block(cx + dx, cy + dy, cz + dz));
                }
            }
        }
        if np == 0 {
            return;
        }
        let (s, b) = env.combined(ev.centro.x.floor() as i32, ev.centro.y.floor() as i32, ev.centro.z.floor() as i32);
        for i in 0..n as u64 {
            let h = |j: u64| ev.h(5000 + i * 8 + j);
            let dir = direcao(h(0), h(1), 0.75);
            let v = ev.raio.sqrt() * (0.12 + 0.2 * h(2));
            let pedra = pedras[(h(3) * np as f64) as usize % np];
            let mut p = Self::base(ev, Tp::Detrito, ev.centro + dir * ev.raio * 0.3, dir * v + DVec3::Y * 0.1, 34.0 + 26.0 * h(4), i);
            let t = (0.06 + 0.07 * h(5)) as f32;
            p.tam = [t, t];
            p.uv = atlas_uv(pedra.icone, [(h(6) * 3.0).floor() as f32, (h(7) * 3.0).floor() as f32]);
            (p.cor, p.cor_fim) = (pedra.cor, pedra.cor);
            p.alfa = 1.0;
            p.luz = [(s * 17).clamp(0, 255) as u8, (b * 17).clamp(0, 255) as u8];
            self.nascer(p, teto);
        }
    }

    fn glitter(&mut self, ev: &Evento, i: u64, teto: usize) {
        let h = |j: u64| ev.h(6000 + i * 8 + j);
        let dir = direcao(h(0), h(1), 0.25);
        let v = ev.raio.sqrt() * (0.18 + 0.32 * h(2));
        let pal = ev.paleta(h(0), 0.0);
        let mut p = Self::base(ev, Tp::Glitter, ev.centro + DVec3::Y * ev.raio * 0.45 + dir * ev.raio * 0.15, dir * v, 24.0 + 36.0 * h(3), i);
        p.sprite = if h(4) < 0.35 { Sprite::Estrela } else { Sprite::Nucleo };
        let t = (0.11 + 0.1 * h(5)) as f32 * if p.sprite == Sprite::Estrela { 1.8 } else { 1.0 };
        p.tam = [t, t * 0.3];
        (p.cor, p.cor_fim) = (pal.base, pal.base);
        (p.alfa, p.calor, p.cobre) = (1.0, 0.2, PONTO_COBRE);
        p.rot = (h(6) * std::f64::consts::TAU) as f32;
        p.vrot = ((h(7) - 0.5) * 0.3) as f32;
        self.nascer(p, teto);
    }

    fn cometa(&mut self, ev: &Evento, i: u64, teto: usize) {
        let h = |j: u64| ev.h(7000 + i * 8 + j);
        let a = (i as f64 / 24.0 + h(0) * 0.05) * std::f64::consts::TAU;
        let r0 = ev.raio * (0.3 + 0.2 * h(1));
        let pos = ev.centro + DVec3::new(a.cos() * r0, (h(2) - 0.5) * ev.raio * 0.6, a.sin() * r0);
        let pal = ev.paleta(i as f64 / 24.0, 0.0);
        let mut p = Self::base(ev, Tp::Cometa, pos, DVec3::ZERO, 26.0 + 14.0 * h(3), i);
        p.sprite = Sprite::Nucleo;
        let t = (0.16 + 0.08 * h(4)) as f32 * ev.raio.sqrt() as f32;
        p.tam = [t, t * 0.4];
        (p.cor, p.cor_fim) = (pal.base, pal.base);
        (p.alfa, p.calor, p.cobre) = (1.0, 0.35, PONTO_COBRE);
        // Sentido do giro.
        p.vrot = if h(5) < 0.5 { 1.0 } else { -1.0 };
        self.nascer(p, teto);
    }

    /// Um tick: as partículas andam, as velhas e as formas que já acabaram saem.
    pub fn tick(&mut self, env: &Env, tick: u64) {
        let mut i = 0;
        while i < self.n {
            let p = &mut self.parts[i];
            p.idade += 1;
            if p.idade >= p.vida {
                self.n -= 1;
                self.parts[i] = self.parts[self.n];
                continue;
            }
            mover(p, env);
            i += 1;
        }
        let agora = tick as f64;
        for e in &mut self.eventos {
            if e.viva && e.idade(agora) > e.fim() {
                e.viva = false;
            }
        }
    }
}

fn mover(p: &mut Part, env: &Env) {
    p.ant = p.pos;
    let (semente, idade) = (p.semente as u64, p.idade as u64);
    let h = |j: u64| hash01(semente, idade * 4 + j);
    match p.tp {
        Tp::Faisca => {
            p.vel *= 0.9;
            p.vel.y -= 0.03;
        }
        Tp::Brasa => {
            p.vel *= 0.93;
            p.vel.y -= 0.008;
            p.vel += DVec3::new(h(0) - 0.5, 0.0, h(1) - 0.5) * 0.012;
        }
        Tp::Fumaca => {
            p.vel *= 0.9;
            p.vel.y += 0.005;
        }
        Tp::Poeira => {
            p.vel *= 0.85;
            p.vel.y += 0.002;
        }
        Tp::Detrito => {
            // `EntityFX.onUpdate` dos pedaços de bloco: gravidade 0,04 e arrasto 0,98.
            p.vel.y -= 0.04;
            p.vel *= 0.98;
        }
        Tp::Glitter => {
            p.vel *= 0.88;
            p.vel.y += 0.003;
        }
        Tp::Cometa => {
            // Espiral: gira em volta do centro, abre e sobe.
            let rel = p.pos - p.centro;
            let ang = 0.32 * p.vrot as f64;
            let (s, c) = ang.sin_cos();
            let novo = DVec3::new(rel.x * c - rel.z * s, rel.y, rel.x * s + rel.z * c) * DVec3::new(1.035, 1.0, 1.035);
            p.vel = novo - rel + DVec3::Y * 0.07;
        }
    }
    let novo = p.pos + p.vel;
    if matches!(p.tp, Tp::Faisca | Tp::Brasa | Tp::Detrito) && solido(env, novo) {
        // Bate no bloco: fica do lado de fora, quica e perde velocidade.
        if !solido(env, DVec3::new(novo.x, p.pos.y, novo.z)) {
            p.pos = DVec3::new(novo.x, p.pos.y, novo.z);
            p.vel = DVec3::new(p.vel.x * 0.6, -p.vel.y * 0.3, p.vel.z * 0.6);
        } else {
            p.vel = DVec3::new(-p.vel.x * 0.3, p.vel.y * 0.5, -p.vel.z * 0.3);
        }
    } else {
        p.pos = novo;
    }
    p.rot += p.vrot;
    if p.tp == Tp::Detrito {
        let (x, y, z) = (p.pos.x.floor() as i32, p.pos.y.floor() as i32, p.pos.z.floor() as i32);
        if env.world.is_loaded(x, z) {
            let (s, b) = env.combined(x, y, z);
            p.luz = [(s * 17).clamp(0, 255) as u8, (b * 17).clamp(0, 255) as u8];
        }
        p.rot += (h(2) as f32 - 0.5) * 0.2;
    }
}

// --- Desenho -----------------------------------------------------------------------------------------------------

/// Um sprite de brilho do quadro (também o do mod Buraco negro).
#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub pos: DVec3,
    pub tam: f64,
    pub cor: [f32; 3],
    pub alfa: f64,
    pub calor: f64,
    pub cobre: f64,
    pub sprite: Sprite,
    pub rot: f64,
    /// Deitado no chão (`particle_pass::CHAO`).
    pub chao: bool,
    /// Ponto de luz pequeno (faísca, brasa, purpurina, cometa): pode chegar mais perto do olho.
    pub ponto: bool,
    /// Cobre o fundo a qualquer distância (o miolo preto do Buraco negro): a regra da fumaça, que só escurece de
    /// longe, deixava o buraco cinza e apagado de perto.
    pub firme: bool,
}

impl Item {
    pub fn novo(sprite: Sprite, pos: DVec3, tam: f64, cor: [f32; 3], alfa: f64, calor: f64) -> Self {
        Self { pos, tam, cor, alfa, calor, cobre: 0.0, sprite, rot: 0.0, chao: false, ponto: false, firme: false }
    }
}

pub(crate) fn giro_byte(rot: f64) -> u32 {
    ((rot / std::f64::consts::TAU).rem_euclid(1.0) * 256.0).round() as u32 & 255
}

/// Onde o quadro junta os sprites: aplica as regras de visão e o teto (`teto` sprites contando os `n` já postos).
pub(crate) struct Saida<'a> {
    pub out: &'a mut Vec<ParticleInstance>,
    pub olho: DVec3,
    pub n: usize,
    pub teto: usize,
}

impl Saida<'_> {
    pub fn por(&mut self, it: Item) {
        if self.n >= self.teto || !(it.alfa > 0.003) || !(it.tam > 0.0) {
            return;
        }
        let d = (it.pos - self.olho).length();
        let mut tam = it.tam;
        let (mut alfa, mut cobre) = (it.alfa, it.cobre);
        if it.chao {
            // Deitado no chão: a distância é até a parte dele mais perto do olho (o contorno do anel, a borda do
            // disco), não até o centro; perto do jogador (no pé dele) some como os grandes e não escurece.
            let rel = self.olho - it.pos;
            let h = rel.x.hypot(rel.z);
            let fora = if it.sprite == Sprite::Anel { (h - tam * ANEL_RAIO).abs() } else { (h - tam).max(0.0) };
            let perto = rel.y.hypot(fora);
            let k = suave(PERTO_SOME, PERTO_INTEIRO, perto);
            alfa *= k;
            cobre *= suave(COBRE_DE, COBRE_ATE, perto);
        } else {
            let ang = match (it.ponto, it.sprite) {
                (true, _) => ANG_PONTO,
                (false, Sprite::Anel) => ANG_ANEL,
                _ => ANG_MAX,
            };
            tam = tam.min(d * ang);
            alfa *= if it.ponto { suave(PERTO_SOME_PEQ, PERTO_INTEIRO_PEQ, d) } else { suave(PERTO_SOME, PERTO_INTEIRO, d) };
            // Perto o fundo não escurece; o que só escurece (fumaça) some junto, em vez de virar luz cinza.
            let k = if it.firme { 1.0 } else { suave(COBRE_DE, COBRE_ATE, d) };
            if it.cobre > 0.5 {
                alfa *= k;
            }
            cobre *= k;
        }
        if alfa <= 0.003 {
            return;
        }
        let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        // O `fs_particle_glow` já multiplica a cobertura pelo alfa do sprite (o mesmo da cor): aqui vai só a fração.
        // Multiplicada pelo alfa de novo, a fumaça sumindo cobriria com alfa² e somaria cor com alfa: clarearia.
        let cobertura = COBRE_BASE as f64 + (1.0 - COBRE_BASE as f64) * cobre;
        self.out.push(ParticleInstance {
            pos: [it.pos.x as f32, it.pos.y as f32, it.pos.z as f32],
            size: tam as f32,
            uv: it.sprite.uv(),
            color: [c(it.cor[0]), c(it.cor[1]), c(it.cor[2]), b(alfa)],
            light: [0, 0, b(it.calor), b(cobertura)],
            flags: GLOW | if it.chao { CHAO } else { 0 } | (giro_byte(it.rot) << GIRO_SHIFT),
        });
        self.n += 1;
    }
}

impl Explosoes {
    /// Junta as explosões do quadro ao lote das partículas do jogo: os detritos (atlas de blocos) e um trecho de
    /// brilho com a textura `tex` (o atlas das auras). Chamar depois do `Particles::draw_into` (usa a câmera dele).
    pub fn desenhar(&self, vista: &Vista, tex: u32, batch: &mut ParticleBatch) {
        if !self.ativo() {
            return;
        }
        let parcial = vista.parcial.clamp(0.0, 1.0);
        let rot = batch.rot;
        // Direita e cima da tela no mundo (os vetores do `vs_particle`): as faíscas seguem a velocidade na tela.
        let direita = DVec3::new(rot[0] as f64, 0.0, rot[1] as f64);
        let cima = DVec3::new(rot[2] as f64, rot[4] as f64, rot[3] as f64);
        // Detritos: partículas comuns com a luz do mundo.
        let ini_detritos = batch.instances.len() as u32;
        for p in self.parts[..self.n].iter().filter(|p| p.tp == Tp::Detrito) {
            let k = p.k(parcial) as f64;
            let pos = p.ant.lerp(p.pos, parcial);
            let d = (pos - vista.olho).length();
            // Crescem nos primeiros ticks (no disparo não ficam empilhados no centro do clarão) e encolhem no fim.
            let tam = (p.tam[0] as f64 * suave(0.0, 0.12, k) * (1.0 - suave(0.75, 1.0, k))).min(d * DETRITO_ANG) * suave(PERTO_SOME_PEQ, PERTO_INTEIRO_PEQ, d);
            if tam <= 0.0 {
                continue;
            }
            let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            batch.instances.push(ParticleInstance {
                pos: [pos.x as f32, pos.y as f32, pos.z as f32],
                size: tam as f32,
                uv: p.uv,
                color: [c(p.cor[0]), c(p.cor[1]), c(p.cor[2]), 255],
                light: [p.luz[0], p.luz[1], 255, 0],
                flags: if p.semente & 1 == 1 { MIRRORED } else { 0 },
            });
        }
        let fim = batch.instances.len() as u32;
        if fim > ini_detritos {
            batch.draws.push(ParticleDraw { tex: Tex::Blocks, translucent: false, glow: false, range: ini_detritos..fim });
        }
        // Brilho: fumaça e poeira primeiro (escurecem o fundo), depois as formas, depois os pontos de luz.
        let ini = fim;
        let n_detritos = (fim - ini_detritos) as usize;
        let mut s = Saida { out: &mut batch.instances, olho: vista.olho, n: n_detritos, teto: MAX_DESENHO };
        for p in self.parts[..self.n].iter().filter(|p| matches!(p.tp, Tp::Fumaca | Tp::Poeira)) {
            let k = p.k(parcial) as f64;
            let alfa = p.alfa as f64 * suave(0.0, 0.12, k) * (1.0 - suave(0.45, 1.0, k));
            s.por(Item {
                cobre: p.cobre as f64,
                rot: p.rot as f64 + p.vrot as f64 * parcial,
                ..Item::novo(p.sprite, p.ant.lerp(p.pos, parcial), lerp(p.tam, k), misturar(p.cor, p.cor_fim, k), alfa, 0.0)
            });
        }
        let agora = vista.agora();
        for e in self.eventos.iter().filter(|e| e.viva) {
            match e.estilo {
                Estilo::Realista => formas_realista(e, e.idade(agora), &mut s),
                Estilo::Magico => formas_magico(e, e.idade(agora), &mut s),
            }
        }
        for p in self.parts[..self.n].iter().filter(|p| !matches!(p.tp, Tp::Fumaca | Tp::Poeira | Tp::Detrito)) {
            let k = p.k(parcial) as f64;
            let pos = p.ant.lerp(p.pos, parcial);
            let mut alfa = p.alfa as f64 * (1.0 - suave(0.6, 1.0, k));
            let mut rot = p.rot as f64 + p.vrot as f64 * parcial;
            match p.tp {
                Tp::Faisca => {
                    let v = p.pos - p.ant;
                    rot = v.dot(cima).atan2(v.dot(direita));
                }
                Tp::Brasa | Tp::Glitter => {
                    // Piscam, cada uma no seu ritmo.
                    let f = (p.idade as f64 + parcial) * (0.6 + 0.5 * hash01(p.semente as u64, 9)) + p.semente as f64;
                    alfa *= 0.6 + 0.4 * f.sin().abs();
                }
                _ => {}
            }
            s.por(Item { rot, ponto: true, cobre: p.cobre as f64, ..Item::novo(p.sprite, pos, lerp(p.tam, k), misturar(p.cor, p.cor_fim, k), alfa, p.calor as f64 * (1.0 - 0.6 * k)) });
        }
        let fim = batch.instances.len() as u32;
        if fim > ini {
            batch.draws.push(ParticleDraw { tex: Tex::Custom(tex), translucent: true, glow: true, range: ini..fim });
        }
    }

    /// O clarão mais forte do quadro iluminando o terreno.
    pub fn luz(&self, vista: &Vista) -> Option<LuzPontual> {
        let agora = vista.agora();
        let mut melhor: Option<(f64, LuzPontual)> = None;
        for e in self.eventos.iter().filter(|e| e.viva) {
            let a = e.idade(agora);
            let d = e.dur;
            let pico = LUZ_PICO * (e.forca as f64 / FORCA_REF).sqrt().clamp(0.4, 1.4) * [0.7, 1.0, 1.25][e.intensidade as usize];
            let i = match e.estilo {
                Estilo::Realista => {
                    let pisca = 0.78 + 0.22 * (a * 70.0 + e.h(1) * 9.0).sin();
                    pico * ((-a / (0.12 * d)).exp() * pisca + 0.25 * (1.0 - a / (0.9 * d)).max(0.0))
                }
                Estilo::Magico => pico * (1.0 - a / (1.0 * d)).max(0.0).powi(2) * (0.85 + 0.15 * (a * 25.0).sin()),
            };
            if i <= 0.02 || melhor.is_some_and(|m| m.0 >= i) {
                continue;
            }
            let pal = e.paleta(0.0, a);
            let c = vezes(pal.claro, i);
            melhor = Some((i, LuzPontual { pos: [e.centro.x as f32, e.centro.y as f32, e.centro.z as f32], raio: (e.raio * LUZ_RAIOS) as f32, cor: c }));
        }
        melhor.map(|m| m.1)
    }

    /// Giro da câmera (yaw, pitch em graus) pelo tremor das explosões perto; só com a opção ligada.
    pub fn tremor(&self, vista: &Vista) -> Option<(f32, f32)> {
        let agora = vista.agora();
        let (mut y, mut p) = (0.0, 0.0);
        for e in self.eventos.iter().filter(|e| e.viva) {
            let a = e.idade(agora);
            let u = a / (0.6 * e.dur);
            if u >= 1.0 {
                continue;
            }
            let dist = (e.centro - vista.olho).length() / (e.raio * 3.0);
            let amp = TREMOR_TNT * (e.forca as f64 / FORCA_REF).min(1.5) * (1.0 - u).powi(2) / (1.0 + dist * dist);
            y += amp * (a * 61.0 + e.h(2) * 7.0).sin();
            p += amp * 0.7 * (a * 47.0 + e.h(3) * 7.0).sin();
        }
        (y != 0.0 || p != 0.0).then(|| (y.clamp(-TREMOR_MAX, TREMOR_MAX) as f32, p.clamp(-TREMOR_MAX, TREMOR_MAX) as f32))
    }
}

fn lerp(t: [f32; 2], k: f64) -> f64 {
    t[0] as f64 + (t[1] - t[0]) as f64 * k
}

/// Rampa do fogo pela fração da vida do lóbulo: branco, claro, base, sombra e fumaça. `vivo`: sem a sombra (no
/// arco-íris a sombra de cada matiz misturada vira um tom sujo).
fn cor_do_fogo(p: &Paleta, u: f64, vivo: bool) -> [f32; 3] {
    let fumaca = cor_fumaca(p);
    if vivo {
        return if u < 0.04 {
            misturar(p.branco, p.claro, u / 0.04)
        } else if u < 0.2 {
            misturar(p.claro, p.base, (u - 0.04) / 0.16)
        } else {
            misturar(p.base, fumaca, (u - 0.2) / 0.22)
        };
    }
    if u < 0.04 {
        misturar(p.branco, p.claro, u / 0.04)
    } else if u < 0.13 {
        misturar(p.claro, p.base, (u - 0.04) / 0.09)
    } else if u < 0.26 {
        misturar(p.base, p.escuro, (u - 0.13) / 0.13)
    } else {
        misturar(p.escuro, fumaca, (u - 0.26) / 0.16)
    }
}

/// Clarão, bola de fogo virando fumaça, onda de choque no ar e no chão.
fn formas_realista(e: &Evento, a: f64, s: &mut Saida) {
    let (r, d, c) = (e.raio, e.dur, e.centro);
    let pal = e.paleta(0.0, a);
    // Clarão.
    let u = a / (0.16 * d);
    if u < 1.0 {
        s.por(Item::novo(Sprite::Brilho, c, r * 2.0 * (0.7 + 0.3 * u), pal.branco, (1.0 - u).powi(2), 1.0));
    }
    // Onda de choque no ar.
    let u = a / (0.3 * d);
    if u < 1.0 {
        let tam = r * (0.4 + 2.6 * (1.0 - (-a / (0.07 * d)).exp()));
        s.por(Item { rot: e.h(4) * std::f64::consts::TAU, ..Item::novo(Sprite::Anel, c, tam, pal.claro, 0.35 * (1.0 - u).powi(2), 0.3) });
    }
    // Bola de fogo: lóbulos que crescem para fora, sobem e viram fumaça.
    let vida = 2.1 * d;
    for i in 0..e.lobos as u64 {
        let h = |j: u64| e.h(100 + i * 6 + j);
        let la = a - h(3) * 0.06 * d;
        if la <= 0.0 {
            continue;
        }
        let u = la / vida;
        if u >= 1.0 {
            continue;
        }
        let dir = direcao(h(0), h(1), 0.5) * DVec3::new(1.15, 0.75, 1.15);
        let abre = 1.0 - (-la / (0.1 * d)).exp();
        let off = dir * r * (0.45 + 0.95 * h(2)) * abre + DVec3::Y * r * (1.0 + 0.8 * h(4)) * u.powf(1.2);
        let tam = r * (0.24 + 0.38 * abre + 0.42 * u) * (0.7 + 0.6 * h(4));
        // No arco-íris o matiz segue o ângulo em volta do centro: uma roda de cores contínua, não lóbulos soltos.
        let pal_i = e.paleta(dir.z.atan2(dir.x) / std::f64::consts::TAU * 0.25, a);
        // Cada lóbulo com seu brilho: a bola e a nuvem ganham volume em vez de um disco chapado.
        // Cada lóbulo esfria no seu ritmo, os de cima (h(1) alto) primeiro: a bola vira fumaça aos poucos.
        let uc = (u * (0.65 + 0.7 * h(1))).min(1.0);
        let cor = vezes(cor_do_fogo(&pal_i, uc, matches!(e.cor, CorEsc::ArcoIris)), 0.55 + 0.8 * h(5));
        // O fogo é denso (cobre um pouco o fundo, a cor aparece no céu claro) e a fumaça cobre mais.
        let calor = (1.0 - uc / 0.18).clamp(0.0, 1.0);
        let cobre = 0.6 + 0.35 * suave(0.2, 0.5, uc);
        let alfa = suave(0.0, 0.04, la) * (1.0 - suave(0.7, 1.0, u)) * (0.95 - 0.3 * suave(0.35, 0.8, u));
        let rot = h(0) * std::f64::consts::TAU + la * (h(1) - 0.5) * 1.4;
        // A labareda vira nuvem aos poucos (as duas juntas no meio da troca).
        let troca = suave(0.26, 0.42, uc);
        // O quadrado não atravessa o chão (o corte sairia numa reta dura).
        let mut pos = c + off;
        if let Some(y) = e.chao {
            pos.y = pos.y.max(y + tam * 0.8);
        }
        let base = Item { cobre, rot, ..Item::novo(Sprite::Labareda, pos, tam, cor, alfa * (1.0 - troca), calor) };
        if troca < 1.0 {
            s.por(base);
        }
        if troca > 0.0 {
            s.por(Item { sprite: Sprite::Fumaca, alfa: alfa * troca, ..base });
        }
    }
    // Miolo quente por cima dos lóbulos: a bola tem um centro mais claro até virar fumaça.
    let u = a / (0.75 * d);
    if u < 1.0 {
        let mut pos = c + DVec3::Y * r * 0.35 * (1.0 + u);
        let tam = r * 0.75 * (0.6 + 0.4 * suave(0.0, 0.1, a)) * (1.0 - 0.5 * u);
        if let Some(y) = e.chao {
            pos.y = pos.y.max(y + tam * 0.8);
        }
        let alfa = suave(0.02, 0.08, a) * (1.0 - u).powf(1.5) * 0.9;
        s.por(Item { cobre: 0.3, rot: e.h(6) * std::f64::consts::TAU + a, ..Item::novo(Sprite::Labareda, pos, tam, pal.claro, alfa, 0.6) });
    }
    // No chão: a onda de choque e o brilho do fogo, mais fracos com a explosão no alto.
    if let Some(y) = e.chao {
        let alto = ((c.y - y) / (r * 1.6)).clamp(0.0, 1.0);
        let chao = DVec3::new(c.x, y + 0.04, c.z);
        let u = a / (0.5 * d);
        if u < 1.0 {
            let tam = r * (0.6 + 3.4 * (1.0 - (-a / (0.11 * d)).exp()));
            s.por(Item { chao: true, rot: e.h(5) * std::f64::consts::TAU, ..Item::novo(Sprite::Anel, chao, tam, pal.claro, 0.75 * (1.0 - u).powf(1.5) * (1.0 - alto), 0.7) });
        }
        let u = a / (0.8 * d);
        if u < 1.0 {
            s.por(Item { chao: true, ..Item::novo(Sprite::Brilho, chao + DVec3::Y * 0.01, r * 1.4, pal.base, 0.7 * (1.0 - u).powi(2) * (1.0 - alto), 0.3) });
        }
    }
}

/// Estrela de luz, orbe, anéis de energia e o selo de runas no chão.
fn formas_magico(e: &Evento, a: f64, s: &mut Saida) {
    use std::f64::consts::TAU;
    let (r, d, c) = (e.raio, e.dur, e.centro);
    let pal = e.paleta(0.0, a);
    // Estrela do disparo, girando.
    let u = a / (0.3 * d);
    if u < 1.0 {
        let tam = r * 2.6 * (0.5 + 0.5 * suave(0.0, 0.08, a));
        s.por(Item { rot: a * 2.0 + e.h(1) * TAU, cobre: 0.2, ..Item::novo(Sprite::Estrela, c + DVec3::Y * r * 0.45, tam, pal.base, (1.0 - u).powf(1.5), 0.45) });
    }
    // Orbe pulsando que se apaga.
    let u = a / (0.9 * d);
    if u < 1.0 {
        let pulso = 1.0 + 0.15 * (a * 40.0).sin();
        let orbe = c + DVec3::Y * r * 0.45;
        s.por(Item::novo(Sprite::Brilho, orbe, r * 1.1 * pulso * (1.0 - 0.6 * u), pal.base, 0.9 * (1.0 - u).powf(1.2), 0.35));
        s.por(Item::novo(Sprite::Nucleo, orbe, r * 0.4 * pulso * (1.0 - 0.5 * u), pal.claro, (1.0 - u).powf(1.2), 0.6));
    }
    // Anéis: um deitado no chão e dois virados para a câmera, um atrás do outro (ondas).
    let piso = e.chao.filter(|y| c.y - y < r * 1.4).unwrap_or(c.y - r * 0.4);
    // No arco-íris o do chão vira três concêntricos de cores diferentes.
    let arco = matches!(e.cor, CorEsc::ArcoIris);
    let aneis = [(piso + 0.05, true), (c.y + r * 0.6, false), (c.y + r * 0.6, false)];
    let copias = if arco { 3 } else { 1 };
    for (k, (y, deitado)) in aneis.into_iter().enumerate() {
        let la = a - k as f64 * 0.07 * d;
        let u = la / (0.9 * d);
        if la <= 0.0 || u >= 1.0 {
            continue;
        }
        let tam = r * (0.3 + (1.4 + 0.5 * k as f64) * (1.0 - (-la / (0.16 * d)).exp()));
        let alfa = 0.85 * (1.0 - u).powf(1.3) * suave(0.0, 0.03, la);
        for j in 0..copias {
            let (escala, cor) = if arco { (0.86 + 0.14 * j as f64, e.paleta((k * 3 + j) as f64 / 36.0, a).base) } else { (1.0, pal.base) };
            let pos = DVec3::new(c.x, y + if deitado { 0.01 * j as f64 } else { 0.0 }, c.z);
            s.por(Item { chao: deitado, cobre: 1.0, rot: a * (1.0 + k as f64) * 0.8, ..Item::novo(Sprite::Anel, pos, tam * escala, cor, alfa, 0.0) });
        }
    }
    // Selo no chão: um anel e seis runas girando nele.
    let abre = suave(0.0, 0.25 * d, a);
    let some = 1.0 - suave(1.1 * d, 2.1 * d, a);
    let raio_selo = r * 1.5 * abre;
    if abre > 0.0 && some > 0.0 {
        let centro_selo = DVec3::new(c.x, piso + 0.06, c.z);
        // No arco-íris o anel do selo também vira três de cores diferentes.
        let n = if arco { 3 } else { 1 };
        for k in 0..n {
            let (escala, cor) = if arco { (0.88 + 0.12 * k as f64, e.paleta(k as f64 / 12.0, a).base) } else { (1.0, pal.base) };
            s.por(Item { chao: true, cobre: 1.0, rot: -a * 0.6, ..Item::novo(Sprite::Anel, centro_selo, raio_selo * escala / ANEL_RAIO, cor, 0.7 * some * abre, 0.0) });
        }
        for j in 0..6 {
            let ang = j as f64 / 6.0 * TAU + a * 0.9;
            let pos = centro_selo + DVec3::new(ang.cos(), 0.0, ang.sin()) * raio_selo;
            let sprite = if j % 2 == 0 { Sprite::RunaA } else { Sprite::RunaB };
            let cor = e.paleta(j as f64 / 6.0, a).claro;
            let cor = if matches!(e.cor, CorEsc::ArcoIris) { cor } else { pal.claro };
            s.por(Item { chao: true, rot: -ang + TAU / 4.0, ..Item::novo(sprite, pos, r * 0.3, cor, 0.95 * some * suave(0.05, 0.2, a), 0.6) });
        }
    }
}

#[cfg(test)]
mod tests;
