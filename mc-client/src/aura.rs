//! Módulo "Aura" do LzTweaks (`mod_aura`): efeito em volta do próprio jogador, no estilo das auras de premiação
//! ("Champions") dos servidores de PvP e dos cosméticos de Lunar/Badlion. Só visual e só no cliente: nenhum pacote vai
//! ao servidor e a aura não aparece nos outros jogadores.
//!
//! Dois conjuntos no mesmo seletor (`ESCOLHAS`): as sete clássicas (`classica`), feitas com as partículas da própria
//! 1.8.9, e as doze novas, de brilho próprio (o resto deste arquivo e `estilos`). O `trilha` é o rastro no caminho,
//! outra opção do menu que usa o mesmo brilho.
//!
//! Cada aura nova tem desenho e movimento próprios (`estilos`) e reage ao que o jogador faz: parado, andando,
//! correndo (rastro), pulando (impulso), correndo e pulando (combo), agachado (recolhe) e na aterrissagem
//! (impacto). As mudanças passam por intensidades suavizadas, sem saltos.
//!
//! Duas camadas, tudo em vetores de tamanho fixo (nada é alocado por tick nem por quadro):
//! - formas desenhadas a cada quadro a partir do tempo (asas, círculos, órbitas com cauda): ficam lisas a qualquer
//!   FPS e as caudas seguem o caminho real do jogador pelo histórico de posições;
//! - um enxame de partículas soltas, simulado por tick e interpolado no quadro (brasas, rastros, pétalas, flocos).
//!
//! As partículas são próprias: sprites suaves de um atlas feito no código (`atlas`), com brilho em alfa
//! pré-multiplicado (`particle_pass::GLOW`). No máximo `MAX_VIVAS` aparecem num quadro.

pub mod atlas;
pub mod classica;
mod estilos;
pub mod trilha;

pub use atlas::Sprite;

use crate::lzcfg::LzConfig;
use crate::mth::hash01;
use glam::DVec3;
use mc_render::particle_pass::{GIRO_SHIFT, GLOW};
use mc_render::{ParticleBatch, ParticleDraw, ParticleInstance, Tex};

const CAT: &str = "mod_aura";

/// Teto de partículas da aura num quadro (formas + enxame): o custo no PvP fica preso a ele.
pub const MAX_VIVAS: usize = 150;

/// Nomes das auras pelo valor gravado em `I:aura`: as doze novas (0..11) e as sete clássicas (12..18).
pub const ESTILOS: [&str; 19] = [
    "Chama",
    "Mágico",
    "Corações",
    "Asas de anjo",
    "Círculo arcano",
    "Tornado",
    "Cristais",
    "Raios",
    "Pétalas",
    "Galáxia",
    "Espíritos",
    "Flocos de neve",
    classica::NOMES[0],
    classica::NOMES[1],
    classica::NOMES[2],
    classica::NOMES[3],
    classica::NOMES[4],
    classica::NOMES[5],
    classica::NOMES[6],
];
/// O que cada aura faz, para o seletor do menu (uma linha curta).
pub const DESCRICOES: [&str; 19] = [
    "Coroa de fogo nos pés; correndo, deixa um rastro em chamas",
    "Quatro cometas em órbita, como um átomo de luz",
    "Um coração que bate nas suas costas e solta corações",
    "Asas de penas que batem, planam e se fecham",
    "Selo mágico no chão, com runas e hexagrama girando",
    "Funil de vento girando em volta do corpo",
    "Cinco cristais em constelação girando em volta",
    "Raios elétricos estalando em volta do corpo",
    "Pétalas de cerejeira girando e caindo",
    "Uma galáxia espiral girando sob os pés",
    "Três espíritos de luz que seguem você",
    "Neve caindo e um anel de gelo nos pés",
    classica::DESCRICOES[0],
    classica::DESCRICOES[1],
    classica::DESCRICOES[2],
    classica::DESCRICOES[3],
    classica::DESCRICOES[4],
    classica::DESCRICOES[5],
    classica::DESCRICOES[6],
];
/// Primeiro valor de `I:aura` das clássicas (a clássica `k` é `CLASSICAS + k`, e `I:estilo=k` antigo vira ela).
pub const CLASSICAS: usize = TODOS.len();
/// Os grupos do seletor, na ordem em que aparecem: as clássicas primeiro (o padrão é a Chama clássica).
pub const GRUPOS: [(&str, std::ops::Range<usize>); 2] = [("Clássicas", CLASSICAS..ESTILOS.len()), ("Novas", 0..CLASSICAS)];
/// A aura de quem nunca escolheu: a Chama clássica.
pub const PADRAO: usize = CLASSICAS;
pub const INTENSIDADES: [&str; 3] = ["Suave", "Normal", "Forte"];
pub const CORES: [&str; 3] = ["Do estilo", "Personalizada", "Arco-íris"];
/// Cor personalizada padrão (ARGB): violeta.
pub const COR_PERSONALIZADA_PADRAO: u32 = 0xFFB0_50FF;
/// Velocidade do giro e da animação (multiplicador) no menu.
pub const GIRO_MIN: f64 = 0.5;
pub const GIRO_MAX: f64 = 2.0;
pub const GIRO_PASSO: f64 = 0.25;

// --- Corpo (blocos) ---------------------------------------------------------------------------------------------
const ALTURA_EM_PE: f64 = crate::physics::HEIGHT;
/// Agachado o modelo abaixa uns 0,2 bloco; a altura muda suave com `Mov::agach`.
const ALTURA_AGACHADO: f64 = 1.6;
/// Em primeira pessoa nada passa desta fração da altura (a cintura), para não tapar a visão.
const FRACAO_1P: f64 = 0.3;
/// Em primeira pessoa, pontos acima do chão dentro deste cone à frente do olhar (cosseno do meio-ângulo, ~65°)
/// não aparecem: o que sobra fica dos lados e atrás.
const COS_FRENTE_1P: f64 = 0.42;
const CHAO_1P: f64 = 0.12;
/// Rosto (terceira pessoa): na faixa da cabeça, a coluna à frente da cara fica livre a qualquer distância (vista de
/// frente, uma partícula um bloco adiante ainda cobre o rosto), e também o que encosta na cabeça dos lados.
const ROSTO_ABAIXO: f64 = 0.6;
const ROSTO_ACIMA: f64 = 0.15;
/// Meia largura da coluna à frente do rosto e o raio em volta da cabeça.
const ROSTO_LARGURA: f64 = 0.55;
const ROSTO_RAIO: f64 = 0.8;
/// Nome sobre a cabeça: acima de `altura + NOME_DE`, nada até este raio (o texto passa de um bloco de largura).
const NOME_DE: f64 = 0.05;
const NOME_RAIO: f64 = 1.0;
/// Margem (blocos) em que a partícula encolhe ao chegar numa zona livre: some sem estalo de um quadro para o outro.
const MARGEM: f64 = 0.15;
/// Em primeira pessoa, nada colado no eixo do corpo (olhando para baixo, cairia no meio da tela).
const EIXO_1P: f64 = 0.3;
/// Maior meio-lado de um sprite (limita a área de tela coberta quando a câmera chega perto), e em primeira pessoa.
const TAM_MAX: f32 = 0.45;
const TAM_MAX_1P: f32 = 0.2;

// --- Tempo (ticks, 20 por segundo) -------------------------------------------------------------------------------
/// Suavização por tick das intensidades de movimento (0..1 chega em ~0,4 s).
const SUAVIZA: f64 = 0.2;
/// Queda por tick dos pulsos de salto e de aterrissagem.
const DECAI_PULSO: f64 = 0.86;
/// Quanto a animação acelera (somado à velocidade base) andando, correndo e agachado.
const ACEL_ANDAR: f64 = 0.4;
const ACEL_CORRER: f64 = 0.8;
const ACEL_AGACH: f64 = 0.9;
/// Ticks de histórico de posição (caudas e rastros seguem o caminho real).
const HIST: usize = 48;
/// Ticks para o arco-íris dar a volta.
const VOLTA_ARCO_IRIS: f64 = 200.0;
/// Movimento horizontal por tick abaixo do qual o jogador conta como parado.
const PARADO: f64 = 0.03;
/// Comprimento da média das direções abaixo do qual a curva conta como virada para trás.
const VIRADA: f64 = 0.5;
/// Salto de posição (além do próprio movimento) que conta como teleporte: a aura recomeça no lugar novo.
const TELEPORTE: f64 = 1.0;
/// Densidade do enxame por intensidade (Suave, Normal, Forte).
const DENSIDADE: [f64; 3] = [0.6, 1.0, 1.25];
/// Escala de todos os sprites (os desenhos usam tamanhos de referência; a 4 blocos, na câmera de trás, eles
/// precisam deste tanto para ler como forma e não como pó).
const ESCALA_SPRITE: f32 = 1.3;
/// Cobertura mínima do fundo: sem ela, a cor somada ao verde do chão ou ao azul do céu vira cinza e perde o matiz.
/// A cobertura também cai com o alfa: quem está sumindo vira só luz (cobrindo pouco, um rosa fraco sobre o verde
/// sairia marrom).
const COBRE_MIN: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estilo {
    Chama,
    Magico,
    Coracoes,
    AsasAnjo,
    CirculoArcano,
    Tornado,
    Cristais,
    Raios,
    Petalas,
    Galaxia,
    Espiritos,
    Flocos,
}

/// As auras novas, pelo valor de `I:aura`.
pub const TODOS: [Estilo; 12] = [
    Estilo::Chama,
    Estilo::Magico,
    Estilo::Coracoes,
    Estilo::AsasAnjo,
    Estilo::CirculoArcano,
    Estilo::Tornado,
    Estilo::Cristais,
    Estilo::Raios,
    Estilo::Petalas,
    Estilo::Galaxia,
    Estilo::Espiritos,
    Estilo::Flocos,
];
const _: () = assert!(TODOS.len() + classica::TODOS.len() == ESTILOS.len() && ESTILOS.len() == DESCRICOES.len());

/// A aura escolhida: uma das novas (brilho próprio) ou uma das clássicas (partículas do jogo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escolha {
    Nova(Estilo),
    Classica(classica::Estilo),
}

impl Escolha {
    /// A escolha do valor `i` de `I:aura` (fora da lista: nenhuma).
    pub fn do_indice(i: usize) -> Option<Self> {
        match i.checked_sub(CLASSICAS) {
            None => TODOS.get(i).copied().map(Escolha::Nova),
            Some(k) => classica::TODOS.get(k).copied().map(Escolha::Classica),
        }
    }

    /// O valor de `I:aura` desta escolha.
    pub fn indice(self) -> usize {
        match self {
            Escolha::Nova(e) => TODOS.iter().position(|x| *x == e).unwrap_or(0),
            Escolha::Classica(e) => CLASSICAS + classica::TODOS.iter().position(|x| *x == e).unwrap_or(0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cor {
    DoEstilo,
    Fixa([f32; 3]),
    ArcoIris,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuraCfg {
    pub ligada: bool,
    pub escolha: Escolha,
    /// 0 Suave, 1 Normal, 2 Forte.
    pub intensidade: u8,
    pub cor: Cor,
    /// Multiplicador da velocidade do giro.
    pub giro: f64,
}

impl Default for AuraCfg {
    fn default() -> Self {
        Self { ligada: false, escolha: Escolha::Classica(classica::Estilo::Chama), intensidade: 1, cor: Cor::DoEstilo, giro: 1.0 }
    }
}

/// `I:estilo` (0..6, da primeira versão, com as sete clássicas) vira `I:aura` na leitura do cfg, se `I:aura` ainda não
/// existe: `I:estilo=k` é a clássica `k`. O `I:aura` (0..11, gravado pela versão das doze novas) continua valendo como
/// está. Assim o menu mostra a aura que o jogo usa, e a primeira troca no menu grava o formato de hoje.
pub fn migrar_legado(c: &mut LzConfig) {
    if c.raw(CAT, "aura").is_some() {
        return;
    }
    let Some(antigo) = c.raw(CAT, "estilo").and_then(|v| v.trim().parse::<usize>().ok()) else { return };
    let estilo = classica::TODOS.get(antigo).copied().unwrap_or(classica::Estilo::Chama);
    c.set(CAT, "aura", &Escolha::Classica(estilo).indice().to_string());
}

impl AuraCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        // O `I:estilo` antigo já virou `I:aura` na leitura (`migrar_legado`).
        let escolha = usize::try_from(c.int(CAT, "aura", PADRAO as i32)).ok().and_then(Escolha::do_indice).unwrap_or(d.escolha);
        let cor = match c.int(CAT, "cor", 0) {
            1 => Cor::Fixa(rgb(c.color(CAT, "corPersonalizada", COR_PERSONALIZADA_PADRAO))),
            2 => Cor::ArcoIris,
            _ => Cor::DoEstilo,
        };
        Self {
            ligada: c.present() && c.bool(CAT, "enabled", d.ligada),
            escolha,
            intensidade: c.int(CAT, "intensidade", d.intensidade as i32).clamp(0, INTENSIDADES.len() as i32 - 1) as u8,
            cor,
            giro: Some(c.float(CAT, "giro", d.giro as f32) as f64).filter(|g| g.is_finite()).map_or(d.giro, |g| g.clamp(GIRO_MIN, GIRO_MAX)),
        }
    }

    /// A aura nova escolhida (nenhuma numa clássica).
    pub fn nova(&self) -> Option<Estilo> {
        match self.escolha {
            Escolha::Nova(e) => Some(e),
            Escolha::Classica(_) => None,
        }
    }

    /// A cor principal da aura escolhida (a opção "Cor da aura" das Explosões), mesmo com a aura desligada;
    /// `None` no arco-íris.
    pub fn cor_principal(&self) -> Option<[f32; 3]> {
        match self.cor {
            Cor::Fixa(c) => Some(c),
            Cor::ArcoIris => None,
            Cor::DoEstilo => Some(match self.escolha {
                Escolha::Nova(e) => cor_do_estilo(e),
                Escolha::Classica(c) => match c {
                    classica::Estilo::Chama | classica::Estilo::AsasFogo => cor_do_estilo(Estilo::Chama),
                    classica::Estilo::Magico => cor_do_estilo(Estilo::Magico),
                    classica::Estilo::Coracoes => cor_do_estilo(Estilo::Coracoes),
                    classica::Estilo::AsasAnjo => cor_do_estilo(Estilo::AsasAnjo),
                    classica::Estilo::AsasVazio => COR_VAZIO,
                    classica::Estilo::CirculoArcano => cor_do_estilo(Estilo::CirculoArcano),
                },
            }),
        }
    }

    /// A aura clássica escolhida (nenhuma numa nova).
    pub fn classica(&self) -> Option<classica::Estilo> {
        match self.escolha {
            Escolha::Classica(e) => Some(e),
            Escolha::Nova(_) => None,
        }
    }
}

fn rgb(argb: u32) -> [f32; 3] {
    let c = |s: u32| ((argb >> s) & 255) as f32 / 255.0;
    [c(16), c(8), c(0)]
}

// --- Cor ----------------------------------------------------------------------------------------------------------

fn misturar(a: [f32; 3], b: [f32; 3], k: f64) -> [f32; 3] {
    let k = k.clamp(0.0, 1.0) as f32;
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// RGB (0..1) para matiz, saturação e brilho.
fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if mx <= 1e-6 { 0.0 } else { d / mx }, mx)
}

pub(crate) fn de_hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let f = h6.fract();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match h6 as u32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// O mesmo matiz com brilho e saturação multiplicados (os tons de uma aura saem todos da cor escolhida).
pub fn tom(c: [f32; 3], brilho: f32, sat: f32) -> [f32; 3] {
    let (h, s, v) = hsv(c);
    // Num branco puro a saturação não tem para onde ir: o "escuro" vira cinza, e o claro continua branco.
    de_hsv(h, (s * sat).clamp(0.0, 1.0), (v * brilho).clamp(0.0, 1.0))
}

/// Tons de uma cor base: o miolo quase branco, o claro, a base e a sombra mais saturada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paleta {
    pub branco: [f32; 3],
    pub claro: [f32; 3],
    pub base: [f32; 3],
    pub escuro: [f32; 3],
}

impl Paleta {
    pub fn de(c: [f32; 3]) -> Self {
        Self { branco: tom(c, 1.5, 0.18), claro: tom(c, 1.25, 0.75), base: c, escuro: tom(c, 0.62, 1.2) }
    }
}

/// Roxo escuro das Asas do vazio (a clássica usa as partículas do portal).
const COR_VAZIO: [f32; 3] = [0.55, 0.2, 0.9];

/// Cor do estilo (a opção "Do estilo").
fn cor_do_estilo(e: Estilo) -> [f32; 3] {
    match e {
        Estilo::Chama => [1.0, 0.45, 0.08],
        Estilo::Magico => [0.62, 0.32, 1.0],
        Estilo::Coracoes => [1.0, 0.18, 0.38],
        Estilo::AsasAnjo => [1.0, 0.92, 0.7],
        Estilo::CirculoArcano => [0.25, 0.75, 1.0],
        Estilo::Tornado => [0.72, 0.84, 0.96],
        Estilo::Cristais => [0.4, 0.9, 1.0],
        Estilo::Raios => [1.0, 0.88, 0.3],
        Estilo::Petalas => [1.0, 0.72, 0.86],
        Estilo::Galaxia => [0.3, 0.45, 1.0],
        Estilo::Espiritos => [0.45, 1.0, 0.75],
        Estilo::Flocos => [0.7, 0.88, 1.0],
    }
}

/// A cor base de um elemento: a do estilo, a personalizada ou o arco-íris (`k` desloca o tom pelo elemento).
fn cor_base(cfg: &AuraCfg, estilo: Estilo, t: f64, k: f64) -> [f32; 3] {
    match cfg.cor {
        Cor::DoEstilo => cor_do_estilo(estilo),
        Cor::Fixa(c) => c,
        Cor::ArcoIris => de_hsv((t / VOLTA_ARCO_IRIS + k).rem_euclid(1.0) as f32, 0.8, 1.0),
    }
}

// --- Contexto e estado ---------------------------------------------------------------------------------------------

/// Direção horizontal para um `yaw` em graus do Minecraft (0 olha para +Z).
pub fn frente_do_yaw(yaw: f32) -> [f64; 2] {
    let r = (yaw as f64).to_radians();
    [-r.sin(), r.cos()]
}

/// O estado do jogador que a aura respeita, no tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contexto {
    pub tick: u64,
    /// Posição dos pés no mundo.
    pub pes: DVec3,
    /// Deslocamento do corpo neste tick (blocos).
    pub mov: DVec3,
    pub no_chao: bool,
    /// Tecla de pulo apertada neste tick: o impulso só conta assim (um knockback também tira do chão subindo).
    pub pulou: bool,
    /// Correndo (o sprint do jogo).
    pub correndo: bool,
    pub agachado: bool,
    /// Invisível ou espectador: a aura some.
    pub oculto: bool,
    /// Direção horizontal do olhar (x, z), unitária.
    pub frente: [f64; 2],
    /// Direção horizontal do corpo (`renderYawOffset`), unitária: as asas saem das costas.
    pub corpo: [f64; 2],
}

/// O quadro: fração do tick (0..1) e a câmera.
#[derive(Clone, Copy, Debug, Default)]
pub struct Vista {
    pub parcial: f64,
    pub primeira_pessoa: bool,
}

/// Intensidades suavizadas (0..1) e pulsos do movimento num instante; o quadro interpola dois ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mov {
    pub andar: f64,
    pub correr: f64,
    pub ar: f64,
    pub agach: f64,
    /// Correndo e no ar ao mesmo tempo.
    pub combo: f64,
    /// 1 no tick do salto e cai depois.
    pub impulso: f64,
    /// 1 no tick da aterrissagem e cai depois.
    pub pouso: f64,
    /// Ticks desde o salto e desde a aterrissagem (contam sem parar; começam longe).
    pub desde_pulo: f64,
    pub desde_pouso: f64,
    /// Fase da animação: avança `giro` por tick, mais rápido andando, correndo e agachado (sem saltos).
    pub fase: f64,
    /// Direção horizontal do movimento (unitária); parado, a última.
    pub dir: [f64; 2],
}

impl Default for Mov {
    fn default() -> Self {
        Self {
            andar: 0.0,
            correr: 0.0,
            ar: 0.0,
            agach: 0.0,
            combo: 0.0,
            impulso: 0.0,
            pouso: 0.0,
            desde_pulo: 1e3,
            desde_pouso: 1e3,
            fase: 0.0,
            dir: [0.0, 1.0],
        }
    }
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

fn unit([x, z]: [f64; 2], reserva: [f64; 2]) -> [f64; 2] {
    let n = x.hypot(z);
    if n > 1e-9 {
        [x / n, z / n]
    } else {
        reserva
    }
}

impl Mov {
    fn entre(a: &Self, b: &Self, k: f64) -> Self {
        Self {
            andar: lerp(a.andar, b.andar, k),
            correr: lerp(a.correr, b.correr, k),
            ar: lerp(a.ar, b.ar, k),
            agach: lerp(a.agach, b.agach, k),
            combo: lerp(a.combo, b.combo, k),
            impulso: lerp(a.impulso, b.impulso, k),
            pouso: lerp(a.pouso, b.pouso, k),
            // Os contadores andam um por tick: somar a fração é exato (e não mistura o antes e o depois do salto).
            desde_pulo: b.desde_pulo + k,
            desde_pouso: b.desde_pouso + k,
            fase: lerp(a.fase, b.fase, k),
            dir: unit([lerp(a.dir[0], b.dir[0], k), lerp(a.dir[1], b.dir[1], k)], b.dir),
        }
    }

    pub fn altura(&self) -> f64 {
        lerp(ALTURA_EM_PE, ALTURA_AGACHADO, self.agach)
    }
}

/// Uma partícula solta do enxame (posição no mundo).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Faisca {
    pos: DVec3,
    ant: DVec3,
    vel: DVec3,
    idade: u16,
    vida: u16,
    sprite: Sprite,
    /// Tamanho (meio lado, blocos) ao nascer e ao morrer.
    tam: [f32; 2],
    cor: [f32; 3],
    alfa: f32,
    calor: f32,
    cobre: f32,
    /// Multiplica a velocidade a cada tick.
    arrasto: f32,
    /// Tirado da velocidade vertical a cada tick.
    grav: f32,
    /// Quanto acompanha o movimento do corpo (1 = presa ao jogador, 0 = fica no mundo, como rastro).
    segue: f32,
    /// Giro em volta do eixo do jogador (radianos por tick).
    gira: f32,
    /// Piscar (radianos por tick; 0 = fixo).
    pisca: f32,
    /// Giro do sprite na tela ao nascer e por tick (radianos): pétalas e flocos rodopiando.
    roda: f32,
    vroda: f32,
    /// Altura do chão no mundo: ao chegar nela a partícula pousa e para de andar e de girar (as pétalas e as faíscas
    /// da trilha). Sem chão, -∞.
    piso: f64,
}

impl Faisca {
    const MORTA: Self = Self {
        pos: DVec3::ZERO,
        ant: DVec3::ZERO,
        vel: DVec3::ZERO,
        idade: 0,
        vida: 0,
        sprite: Sprite::Brilho,
        tam: [0.0; 2],
        cor: [1.0; 3],
        alfa: 1.0,
        calor: 0.0,
        cobre: 0.0,
        arrasto: 1.0,
        grav: 0.0,
        segue: 1.0,
        gira: 0.0,
        pisca: 0.0,
        roda: 0.0,
        vroda: 0.0,
        piso: f64::NEG_INFINITY,
    };

    /// Uma partícula nova: `off` relativo aos pés (o `Emissor` passa para o mundo), velocidade, vida em ticks,
    /// tamanho ao nascer e ao morrer. O resto vem dos métodos encadeados.
    pub(crate) fn nova(sprite: Sprite, off: DVec3, vel: DVec3, vida: u16, tam: [f32; 2], cor: [f32; 3]) -> Self {
        Self { pos: off, ant: off, vel, vida: vida.max(1), sprite, tam, cor, ..Self::MORTA }
    }
    pub(crate) fn alfa(self, alfa: f32) -> Self {
        Self { alfa, ..self }
    }
    pub(crate) fn calor(self, calor: f32) -> Self {
        Self { calor, ..self }
    }
    pub(crate) fn cobre(self, cobre: f32) -> Self {
        Self { cobre, ..self }
    }
    pub(crate) fn arrasto(self, arrasto: f32) -> Self {
        Self { arrasto, ..self }
    }
    pub(crate) fn grav(self, grav: f32) -> Self {
        Self { grav, ..self }
    }
    pub(crate) fn segue(self, segue: f32) -> Self {
        Self { segue, ..self }
    }
    pub(crate) fn gira(self, gira: f32) -> Self {
        Self { gira, ..self }
    }
    pub(crate) fn pisca(self, pisca: f32) -> Self {
        Self { pisca, ..self }
    }
    pub(crate) fn roda(self, roda: f32, vroda: f32) -> Self {
        Self { roda, vroda, ..self }
    }
    pub(crate) fn piso(self, piso: f64) -> Self {
        Self { piso, ..self }
    }

    fn viva(&self) -> bool {
        self.idade < self.vida
    }

    fn avancar(&mut self, eixo: DVec3, mov: DVec3) {
        self.ant = self.pos;
        self.idade += 1;
        if !self.viva() {
            return;
        }
        self.pos += mov * self.segue as f64;
        if self.gira != 0.0 {
            let (s, c) = (self.gira as f64).sin_cos();
            let d = self.pos - eixo;
            self.pos = eixo + DVec3::new(d.x * c - d.z * s, d.y, d.x * s + d.z * c);
        }
        self.vel.y -= self.grav as f64;
        self.vel *= self.arrasto as f64;
        self.pos += self.vel;
        if self.pos.y < self.piso {
            // Pousou: fica deitada onde caiu, com o giro de agora (o quadro segue do ângulo em que ela estava).
            self.pos.y = self.piso;
            self.vel = DVec3::ZERO;
            self.grav = 0.0;
            self.roda += self.vroda * self.idade as f32;
            self.vroda = 0.0;
        }
    }
}

/// Uma partícula do quadro, relativa aos pés interpolados.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brilho {
    pub off: DVec3,
    /// Meio lado do quadrado (blocos).
    pub tam: f32,
    pub cor: [f32; 3],
    pub alfa: f32,
    /// Quanto o miolo vai para o branco (0..1).
    pub calor: f32,
    /// Quanto cobre o fundo (0 = só soma luz).
    pub cobre: f32,
    pub sprite: Sprite,
    /// Giro no plano da tela (radianos).
    pub rot: f32,
}

impl Brilho {
    const VAZIO: Self = Self { off: DVec3::ZERO, tam: 0.0, cor: [0.0; 3], alfa: 0.0, calor: 0.0, cobre: 0.0, sprite: Sprite::Brilho, rot: 0.0 };

    fn instancia(&self, pes: DVec3) -> ParticleInstance {
        let p = pes + self.off;
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        ParticleInstance {
            pos: [p.x as f32, p.y as f32, p.z as f32],
            size: self.tam,
            uv: self.sprite.uv(),
            color: [b(self.cor[0]), b(self.cor[1]), b(self.cor[2]), b(self.alfa)],
            light: [0, 0, b(self.calor), b((COBRE_MIN + (1.0 - COBRE_MIN) * self.cobre) * self.alfa)],
            flags: GLOW | (giro_byte(self.rot) << GIRO_SHIFT),
        }
    }
}

/// Ângulo (radianos) em 256 passos por volta, como o shader lê.
fn giro_byte(rot: f32) -> u32 {
    ((rot / std::f32::consts::TAU).rem_euclid(1.0) * 256.0).round() as u32 & 255
}

/// As partículas de um quadro, sem alocar. Aplica os filtros de visão (1ª pessoa, rosto e nome).
pub struct Saida {
    itens: [Brilho; MAX_VIVAS],
    n: usize,
    /// Quantas o desenho tentou pôr (os testes conferem que nunca passa do teto).
    pub pedidos: usize,
    /// Quantas vieram das formas (o resto é do enxame).
    pub da_forma: usize,
    p1: bool,
    altura: f64,
    frente: [f64; 2],
}

impl Default for Saida {
    fn default() -> Self {
        Self { itens: [Brilho::VAZIO; MAX_VIVAS], n: 0, pedidos: 0, da_forma: 0, p1: false, altura: ALTURA_EM_PE, frente: [0.0, 1.0] }
    }
}

impl Saida {
    pub fn iter(&self) -> impl Iterator<Item = &Brilho> {
        self.itens[..self.n].iter()
    }

    pub fn len(&self) -> usize {
        self.n
    }

    /// Quanto o ponto entra numa zona livre (blocos; negativo = a que distância está dela). Em primeira pessoa:
    /// acima da cintura, colado no eixo ou no cone à frente do olhar. Em terceira: na frente do rosto (a coluna à
    /// frente da cara, ou encostado na cabeça pela frente) ou na coluna do nome.
    fn dentro(&self, off: DVec3) -> f64 {
        let r = off.x.hypot(off.z);
        let ao_longo = off.x * self.frente[0] + off.z * self.frente[1];
        if self.p1 {
            let alto = off.y - self.altura * FRACAO_1P;
            let eixo = EIXO_1P - r;
            let cos = if r > 1e-9 { ao_longo / r } else { 1.0 };
            let cone = (off.y - CHAO_1P).min((cos - COS_FRENTE_1P) * r.max(EIXO_1P));
            return alto.max(eixo).max(cone);
        }
        let de_lado = (off.x * self.frente[1] - off.z * self.frente[0]).abs();
        let faixa = (off.y - (self.altura - ROSTO_ABAIXO)).min(self.altura + ROSTO_ACIMA - off.y);
        let coluna = ao_longo.min(ROSTO_LARGURA - de_lado);
        let cabeca = (ROSTO_RAIO - r).min(ao_longo);
        let rosto = faixa.min(coluna.max(cabeca));
        let nome = (off.y - (self.altura + NOME_DE)).min(NOME_RAIO - r);
        rosto.max(nome)
    }

    /// 1 longe das zonas livres, 0 dentro delas, e encolhendo na margem.
    pub fn visibilidade(&self, off: DVec3) -> f64 {
        (-self.dentro(off) / MARGEM).clamp(0.0, 1.0)
    }

    fn por(&mut self, b: Brilho) {
        let vis = self.visibilidade(b.off);
        if b.alfa <= 0.004 || b.tam <= 0.0 || vis <= 0.0 {
            return;
        }
        let b = Brilho { tam: b.tam * vis as f32, ..b };
        // Sprite com forma (coração, pétala, floco, chama...) some encolhendo, e não translúcido: a cor dele
        // misturada ao fundo vira sujeira. Os brilhos macios continuam se apagando pelo alfa (são luz).
        let b = if b.alfa < 1.0 && !matches!(b.sprite, Sprite::Brilho | Sprite::Fumaca) {
            Brilho { tam: b.tam * (0.35 + 0.65 * b.alfa), alfa: b.alfa.sqrt(), ..b }
        } else {
            b
        };
        self.pedidos += 1;
        if self.n < MAX_VIVAS {
            let teto = if self.p1 { TAM_MAX_1P } else { TAM_MAX };
            self.itens[self.n] = Brilho { tam: (b.tam * ESCALA_SPRITE).min(teto), ..b };
            self.n += 1;
        }
    }
}

/// A aura de um jogador: estado do movimento, histórico de posições e o enxame.
pub struct Aura {
    ant: Mov,
    atual: Mov,
    tick: u64,
    visto: bool,
    no_chao: bool,
    /// Ligada e visível no último tick.
    ativa: bool,
    estilo: Estilo,
    pes_ant: DVec3,
    pes: DVec3,
    corpo_ant: [f64; 2],
    corpo: [f64; 2],
    frente: [f64; 2],
    /// Posição dos pés e fase da animação de cada tick, no índice `tick % HIST`, com o tick para conferir.
    hist: [(u64, DVec3, f64); HIST],
    enxame: [Faisca; MAX_VIVAS],
    vivas: usize,
    prox: usize,
    /// Partículas que o enxame recusou por falta de vaga (os testes conferem que o orçamento de cada aura cabe).
    pub recusadas: usize,
}

impl Default for Aura {
    fn default() -> Self {
        Self {
            ant: Mov::default(),
            atual: Mov::default(),
            tick: 0,
            visto: false,
            no_chao: true,
            ativa: false,
            estilo: Estilo::Chama,
            pes_ant: DVec3::ZERO,
            pes: DVec3::ZERO,
            corpo_ant: [0.0, 1.0],
            corpo: [0.0, 1.0],
            frente: [0.0, 1.0],
            hist: [(u64::MAX, DVec3::ZERO, 0.0); HIST],
            enxame: [Faisca::MORTA; MAX_VIVAS],
            vivas: 0,
            prox: 0,
            recusadas: 0,
        }
    }
}

impl Aura {
    /// Avança um tick: movimento, enxame e as partículas novas da aura. Sem alocação.
    pub fn tick(&mut self, cfg: &AuraCfg, cx: &Contexto) {
        self.atualizar(cx, cfg.giro);
        let nova = cfg.nova().filter(|_| cfg.ligada && !cx.oculto);
        // Trocou de aura, desligou ou sumiu: o enxame some junto (nada de sobra de outra aura).
        if nova != Some(self.estilo) {
            self.limpar();
        }
        self.ativa = nova.is_some();
        let Some(estilo) = nova else { return };
        self.estilo = estilo;
        let mut vivas = 0;
        for f in self.enxame.iter_mut().filter(|f| f.viva()) {
            f.avancar(cx.pes, cx.mov);
            vivas += f.viva() as usize;
        }
        self.vivas = vivas;
        let mut e = Emissor { cfg, estilo, aura: self, mov: cx.mov };
        estilos::emitir(&mut e);
    }

    fn limpar(&mut self) {
        for f in &mut self.enxame {
            f.idade = f.vida;
        }
        self.vivas = 0;
        self.prox = 0;
    }

    fn atualizar(&mut self, cx: &Contexto, giro: f64) {
        // Teleporte (pérola, setback, respawn) ou ticks pulados: rastros, caudas e o enxame não podem esticar até o
        // lugar antigo. Recomeça como no primeiro tick, guardando só as intensidades.
        if self.visto && (cx.tick != self.tick.wrapping_add(1) || (cx.pes - self.pes - cx.mov).length() > TELEPORTE) {
            self.limpar();
            self.hist = [(u64::MAX, DVec3::ZERO, 0.0); HIST];
            self.visto = false;
        }
        self.ant = self.atual;
        let m = &mut self.atual;
        let vh = cx.mov.x.hypot(cx.mov.z);
        let anda = vh > PARADO;
        let alvo = |c: bool| if c { 1.0 } else { 0.0 };
        m.andar = lerp(m.andar, alvo(anda), SUAVIZA);
        m.correr = lerp(m.correr, alvo(anda && cx.correndo), SUAVIZA);
        m.ar = lerp(m.ar, alvo(!cx.no_chao), SUAVIZA);
        m.agach = lerp(m.agach, alvo(cx.agachado), SUAVIZA);
        m.combo = lerp(m.combo, alvo(anda && cx.correndo && !cx.no_chao), SUAVIZA);
        m.impulso *= DECAI_PULSO;
        m.pouso *= DECAI_PULSO;
        m.desde_pulo += 1.0;
        m.desde_pouso += 1.0;
        m.fase += giro * (1.0 + ACEL_ANDAR * m.andar + ACEL_CORRER * m.correr + ACEL_AGACH * m.agach);
        if anda {
            let d = [cx.mov.x / vh, cx.mov.z / vh];
            // Suaviza a curva; numa virada quase de 180° a média some e a direção nova vale direto.
            let v = [lerp(m.dir[0], d[0], 0.35), lerp(m.dir[1], d[1], 0.35)];
            m.dir = if v[0].hypot(v[1]) < VIRADA { d } else { unit(v, d) };
        } else if !self.visto {
            m.dir = cx.corpo;
        }
        if self.visto {
            // Saltou: estava no chão e saiu do chão subindo. Aterrissou: estava no ar e voltou ao chão.
            if self.no_chao && !cx.no_chao && cx.mov.y > 0.0 && cx.pulou {
                m.impulso = 1.0;
                m.desde_pulo = 0.0;
            }
            if !self.no_chao && cx.no_chao {
                m.pouso = 1.0;
                m.desde_pouso = 0.0;
            }
        } else {
            // Primeiro tick: o "antes" fica um tick de animação atrás, para o quadro interpolar a fase andando.
            self.ant = Mov { fase: m.fase - giro, ..*m };
            self.pes_ant = cx.pes;
            self.corpo_ant = cx.corpo;
        }
        if self.visto {
            self.pes_ant = self.pes;
            self.corpo_ant = self.corpo;
        }
        self.pes = cx.pes;
        self.corpo = cx.corpo;
        self.frente = cx.frente;
        self.tick = cx.tick;
        self.hist[(cx.tick % HIST as u64) as usize] = (cx.tick, cx.pes, self.atual.fase);
        self.no_chao = cx.no_chao;
        self.visto = true;
    }

    /// Onde os pés estavam `atraso` ticks antes do instante `tick + parcial`, relativo aos pés nesse instante. Sem
    /// histórico (início, ou atraso maior que o guardado), usa o ponto mais antigo que houver.
    fn rastro(&self, parcial: f64, atraso: f64) -> DVec3 {
        self.historico(parcial, atraso).0 - self.pes_em(parcial)
    }

    /// Pés (no mundo) e fase da animação `atraso` ticks antes do quadro de fração `parcial`, interpolados entre os
    /// ticks guardados. O quadro mostra o jogador entre o tick anterior e o atual (`pes_em`), então "agora" é o
    /// instante `tick - 1 + parcial` do histórico; o emissor, no próprio tick, usa `parcial` 1. Antes do histórico
    /// começar vale o ponto de agora (as caudas nascem recolhidas na cabeça e crescem com o histórico).
    fn historico(&self, parcial: f64, atraso: f64) -> (DVec3, f64) {
        let atraso = atraso.max(0.0);
        let tq = self.tick as f64 - 1.0 + parcial - atraso.min((HIST - 2) as f64);
        let pega = |t: f64| -> Option<(DVec3, f64)> {
            if t < 0.0 {
                return None;
            }
            let t = t as u64;
            match self.hist[(t % HIST as u64) as usize] {
                (tk, p, f) if tk == t => Some((p, f)),
                _ => None,
            }
        };
        let i0 = tq.floor();
        let k = tq - i0;
        let b = if i0 + 1.0 > self.tick as f64 { Some((self.pes, self.atual.fase)) } else { pega(i0 + 1.0) };
        let (p, f) = match (pega(i0), b) {
            (Some(a), Some(b)) => (a.0.lerp(b.0, k), lerp(a.1, b.1, k)),
            (None, Some(b)) => b,
            _ => (self.pes, self.atual.fase),
        };
        // Atraso maior que o histórico guardado: a posição fica na mais antiga, a fase continua recuando.
        let alem = (atraso - (HIST - 2) as f64).max(0.0);
        (p, f - alem * (self.atual.fase - self.ant.fase))
    }

    /// Fase da animação `atraso` ticks atrás (as caudas repetem o caminho exato da cabeça).
    fn fase_atras(&self, parcial: f64, atraso: f64) -> f64 {
        self.historico(parcial, atraso).1
    }

    fn pes_em(&self, parcial: f64) -> DVec3 {
        self.pes_ant.lerp(self.pes, parcial)
    }

    fn corpo_em(&self, parcial: f64) -> [f64; 2] {
        let (a, b) = (self.corpo_ant, self.corpo);
        unit([lerp(a[0], b[0], parcial), lerp(a[1], b[1], parcial)], b)
    }

    /// Todas as partículas do quadro, relativas aos pés interpolados.
    pub fn figura(&self, cfg: &AuraCfg, vista: &Vista, out: &mut Saida) {
        out.n = 0;
        out.pedidos = 0;
        out.da_forma = 0;
        let Some(estilo) = cfg.nova().filter(|e| self.ativa && cfg.ligada && self.visto && *e == self.estilo) else { return };
        let parcial = vista.parcial.clamp(0.0, 1.0);
        let m = Mov::entre(&self.ant, &self.atual, parcial);
        out.p1 = vista.primeira_pessoa;
        out.altura = m.altura();
        out.frente = self.frente;
        let mut q = Quadro { cfg, estilo, aura: self, m, t: self.tick as f64 + parcial, parcial, corpo: self.corpo_em(parcial), p1: vista.primeira_pessoa, out };
        estilos::desenhar(&mut q);
        q.out.da_forma = q.out.pedidos;
        let pes = self.pes_em(parcial);
        for (i, f) in self.enxame.iter().enumerate() {
            if !f.viva() {
                continue;
            }
            let k = ((f.idade as f64 + parcial) / f.vida as f64) as f32;
            if k >= 1.0 {
                continue;
            }
            // Aparece rápido e some encolhendo, inteira até quase o fim: translúcida, a cor dela misturada ao fundo
            // vira sujeira (rosa fraco sobre a grama sai bege).
            let nasce = suave_f(0.0, 0.12, k);
            let encolhe = 1.0 - 0.85 * suave_f(0.5, 1.0, k);
            let apaga = 1.0 - suave_f(0.85, 1.0, k);
            let pisca = if f.pisca == 0.0 { 1.0 } else { 0.7 + 0.3 * ((q.t as f32 * f.pisca) + i as f32 * 2.399).sin() };
            let off = f.ant.lerp(f.pos, parcial) - pes;
            let tam = (f.tam[0] + (f.tam[1] - f.tam[0]) * k) * nasce.sqrt() * encolhe;
            let rot = f.roda + f.vroda * (f.idade as f32 + parcial as f32);
            q.out.por(Brilho { off, tam, cor: f.cor, alfa: f.alfa * apaga * pisca, calor: f.calor, cobre: f.cobre, sprite: f.sprite, rot });
        }
    }

    /// Junta as partículas do quadro ao lote das partículas do jogo (um trecho de brilho com a textura `tex`).
    pub fn desenhar(&self, cfg: &AuraCfg, vista: &Vista, tex: u32, batch: &mut ParticleBatch) {
        let mut s = Saida::default();
        self.figura(cfg, vista, &mut s);
        if s.n == 0 {
            return;
        }
        let pes = self.pes_em(vista.parcial.clamp(0.0, 1.0));
        let ini = batch.instances.len() as u32;
        batch.instances.extend(s.iter().map(|b| b.instancia(pes)));
        batch.draws.push(ParticleDraw { tex: Tex::Custom(tex), translucent: true, glow: true, range: ini..batch.instances.len() as u32 });
    }

    /// Partículas soltas vivas agora.
    pub fn vivas(&self) -> usize {
        self.vivas
    }
}

fn suave_f(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn suave(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// O desenho de um quadro: o movimento interpolado, o tempo contínuo e onde pôr as partículas.
pub(crate) struct Quadro<'a> {
    cfg: &'a AuraCfg,
    estilo: Estilo,
    aura: &'a Aura,
    pub m: Mov,
    /// Tempo contínuo (ticks + fração).
    pub t: f64,
    parcial: f64,
    pub corpo: [f64; 2],
    pub p1: bool,
    out: &'a mut Saida,
}

impl Quadro<'_> {
    #[allow(clippy::too_many_arguments)]
    fn por(&mut self, sprite: Sprite, off: DVec3, tam: f64, cor: [f32; 3], alfa: f64, calor: f64, cobre: f64) {
        self.por_girado(sprite, off, tam, cor, alfa, calor, cobre, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn por_girado(&mut self, sprite: Sprite, off: DVec3, tam: f64, cor: [f32; 3], alfa: f64, calor: f64, cobre: f64, rot: f64) {
        self.out.por(Brilho { off, tam: tam as f32, cor, alfa: alfa.clamp(0.0, 1.0) as f32, calor: calor as f32, cobre: cobre as f32, sprite, rot: rot as f32 });
    }

    fn rastro(&self, atraso: f64) -> DVec3 {
        self.aura.rastro(self.parcial, atraso)
    }

    fn paleta(&self, k: f64) -> Paleta {
        Paleta::de(cor_base(self.cfg, self.estilo, self.t, k))
    }

    /// Fase da animação `atraso` ticks atrás.
    fn fase_atras(&self, atraso: f64) -> f64 {
        if atraso <= 0.0 {
            self.m.fase
        } else {
            self.aura.fase_atras(self.parcial, atraso)
        }
    }

    fn intensidade(&self) -> u8 {
        self.cfg.intensidade
    }
}

/// As partículas soltas de um tick.
pub(crate) struct Emissor<'a> {
    cfg: &'a AuraCfg,
    estilo: Estilo,
    aura: &'a mut Aura,
    pub mov: DVec3,
}

impl Emissor<'_> {
    fn m(&self) -> Mov {
        self.aura.atual
    }

    fn tick(&self) -> u64 {
        self.aura.tick
    }

    fn corpo(&self) -> [f64; 2] {
        self.aura.corpo
    }

    /// Sorteio reproduzível deste tick.
    fn h(&self, sal: u64) -> f64 {
        hash01(self.aura.tick, sal)
    }

    fn paleta(&self, k: f64) -> Paleta {
        Paleta::de(cor_base(self.cfg, self.estilo, self.aura.tick as f64, k))
    }

    /// No tick o jogador está nos pés atuais: o instante do emissor é o fim do quadro (`parcial` 1).
    fn rastro(&self, atraso: f64) -> DVec3 {
        self.aura.rastro(1.0, atraso)
    }

    /// Quantas soltar neste tick para uma taxa média `taxa` (por tick, na intensidade Normal): a parte inteira e,
    /// na fração, um sorteio.
    fn qtd(&self, taxa: f64, sal: u64) -> usize {
        let t = (taxa * DENSIDADE[self.cfg.intensidade as usize]).max(0.0);
        t.floor() as usize + (self.h(0xC0 + sal) < t.fract()) as usize
    }

    /// Solta uma partícula (posição relativa aos pés). Sem vaga no orçamento do enxame, não sai.
    fn soltar(&mut self, mut f: Faisca) {
        let cap = MAX_VIVAS - estilos::forma_max(self.estilo);
        if self.aura.vivas >= cap {
            self.aura.recusadas += 1;
            return;
        }
        f.pos += self.aura.pes;
        // A que acompanha o corpo nasce já andando com ele (sem isso apareceria adiantada no primeiro quadro).
        f.ant = f.pos - self.mov * f.segue as f64;
        for _ in 0..cap {
            let i = self.aura.prox % cap;
            self.aura.prox = (i + 1) % cap;
            if !self.aura.enxame[i].viva() {
                self.aura.enxame[i] = f;
                self.aura.vivas += 1;
                return;
            }
        }
    }
}

/// Ponto num círculo horizontal.
fn em_volta(raio: f64, a: f64, y: f64) -> DVec3 {
    DVec3::new(raio * a.cos(), y, raio * a.sin())
}

#[cfg(test)]
mod tests;
