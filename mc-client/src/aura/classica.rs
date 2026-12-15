//! As sete auras clássicas (a primeira versão do módulo, de 27/11): espirais e órbitas em volta do corpo, asas batendo
//! nas costas e o círculo arcano no chão, feitos com as partículas da própria 1.8.9 (`flame`, `witchMagic`, `reddust`,
//! `heart`, `enchantmenttable`). O desenho parado é o mesmo daquela versão; por cima dele entram reações leves ao
//! movimento: a animação acelera andando e correndo, correndo fica um rastro curto nos pés, e o salto e a aterrissagem
//! soltam um anel no chão.
//!
//! A cada tick, `Classica::tick` monta um lote de tamanho fixo (sem alocar) que só depende do tick, do movimento e da
//! configuração; o jogo entrega cada ponto ao `Particles::spawn_tuned`. As vivas são contadas pelo tick em que cada
//! uma morre: nenhum ponto sai se passaria de `MAX_VIVAS`. As formas presas ao corpo (asas, círculo) são redesenhadas
//! em rodízio (`CICLO`): cada tick renova uma fatia dos pontos.

use super::{de_hsv, misturar, AuraCfg, Contexto, Cor, MAX_VIVAS};
use crate::mth::hash01;
use crate::particles::Ajuste;
use glam::DVec3;
use std::f64::consts::{PI, TAU};

/// Pontos por tick no máximo (o tamanho do lote): a forma (até 12) e as reações.
pub const MAX_POR_TICK: usize = 24;
/// Vida máxima de um ponto, em ticks. A partícula fica viva por `vida + 1` ticks: o `age_tick` só a mata no tick em
/// que a idade alcança a vida.
pub const VIDA_MAX: i32 = 11;
/// Ticks guardados na contagem das vivas: quem nasce agora morre no máximo `VIDA_MAX + 1` ticks depois.
const JANELA: usize = VIDA_MAX as usize + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estilo {
    Chama,
    Magico,
    Coracoes,
    AsasFogo,
    AsasAnjo,
    AsasVazio,
    CirculoArcano,
}

/// As clássicas na ordem dos valores antigos de `I:estilo` (0..6).
pub const TODOS: [Estilo; 7] = [
    Estilo::Chama,
    Estilo::Magico,
    Estilo::Coracoes,
    Estilo::AsasFogo,
    Estilo::AsasAnjo,
    Estilo::AsasVazio,
    Estilo::CirculoArcano,
];
/// Rótulos do menu (distintos das auras novas de mesmo tema).
pub const NOMES: [&str; 7] = ["Chama clássica", "Mágico clássico", "Corações clássicos", "Asas de fogo", "Anjo clássico", "Asas do vazio", "Círculo clássico"];
pub const DESCRICOES: [&str; 7] = [
    "Espiral dupla de chamas, anel em brasa nos pés e fagulhas subindo",
    "Duas órbitas de estrelas, anel nos pés e runas voando até você",
    "Dupla hélice de pó colorido, anel nos pés e corações subindo",
    "Asas de chamas batendo devagar nas costas, soltando brasas",
    "Asas brancas de pontas douradas e auréola sobre a cabeça",
    "Asas escuras que clareiam nas pontas, com estrelinhas piscando",
    "Anéis e hexagrama girando no chão, com faíscas subindo",
];
const _: () = assert!(TODOS.len() == NOMES.len() && TODOS.len() == DESCRICOES.len());

// Geometria em blocos (o corpo do jogador tem 0,6 de largura e 1,8 de altura).
const ALTURA_EM_PE: f64 = crate::physics::HEIGHT;
/// Agachado o modelo abaixa uns 0,2 bloco (a caixa do 1.8.9 não muda, mas a aura acompanha o que se vê).
const ALTURA_AGACHADO: f64 = 1.6;
const RAIO_ESPIRAL: f64 = 0.75;
const RAIO_ANEL: f64 = 0.55;
const RAIO_COROA: f64 = 0.32;
pub(super) const ALTURA_ANEL: f64 = 0.08;
const ACIMA_DA_CABECA: f64 = 0.25;
/// Em primeira pessoa nada passa desta fração da altura (a cintura), para não tapar a visão.
pub(super) const FRACAO_1P: f64 = 0.3;
/// Em primeira pessoa, pontos acima do anel dos pés dentro deste cone à frente do olhar (cosseno do meio-ângulo, ~65°)
/// não saem: o que sobra fica dos lados e atrás.
const COS_FRENTE_1P: f64 = 0.42;
/// Em terceira pessoa nenhum ponto passa desta altura acima da cabeça (as pontas das asas chegam perto).
const ALCANCE_ACIMA: f64 = 0.75;
/// Anéis do estilo Mágico: inclinação (radianos) e altura do centro (fração da altura).
const INCLINACAO_ORBITA: f64 = 0.5;
const CENTRO_ORBITA: f64 = 0.55;
/// Runas de encantamento: de onde partem (raio) e para onde voam (fração da altura; a fábrica as faz cair 1,2 bloco
/// no fim do voo, então terminam perto da cintura).
const RAIO_RUNA: f64 = 1.4;
const ALVO_RUNA: f64 = 0.85;

/// Subida bem lenta dos pontos que "ficam no lugar" (o pó e o feitiço aceleram de lado quando a altura não muda).
pub(super) const SUBIDA_LENTA: f64 = 0.01;
const SUBIDA_FAGULHA: f64 = 0.06;
const SUBIDA_CORACAO: f64 = 0.08;

// Tempo em ticks (20 por segundo).
/// Ticks por volta com giro 1x.
pub(super) const VOLTA: f64 = 40.0;
/// Ticks para a cabeça da espiral subir e descer.
const SOBE_DESCE: f64 = 70.0;
/// O anel dos pés gira para o outro lado, mais rápido.
const GIRO_ANEL: f64 = -1.5;
/// A coroa gira mais rápido que a espiral.
const GIRO_COROA: f64 = 2.0;
const PONTOS_ANEL: usize = 3;
/// Vida (ticks) do rastro das espirais/órbitas, do anel dos pés e da coroa: quanto maior, mais longo o rastro.
/// No Forte o pior estilo fica em 4x12 + 3x11 + 1x12 + 2x9 = 111 vivas, abaixo de `MAX_VIVAS`.
const VIDA_RASTRO: i32 = 11;
const VIDA_ANEL: i32 = 10;
const VIDA_COROA: i32 = 8;
const PONTOS_COROA: usize = 2;
/// Um coração a cada N ticks (Normal, Forte).
const CORACAO_A_CADA: [u64; 2] = [5, 3];

// Cores do estilo (RGB 0..1).
const COR_CHAMA: [f32; 3] = [1.0, 0.6, 0.12];
const COR_MAGICO: [f32; 3] = [0.65, 0.3, 1.0];
const COR_CORACOES: [f32; 3] = [1.0, 0.25, 0.45];
/// Quanto o segundo tom de um estilo mistura com branco.
const CLARO: f64 = 0.35;
const BRANCO: [f32; 3] = [1.0; 3];

// --- Rodízio das formas ----------------------------------------------------------------------------------------
/// Cada ponto de uma forma é redesenhado a cada `CICLO` ticks e vive `CICLO` ticks: a forma fica sempre inteira e
/// ~1/`CICLO` dos pontos se renova por tick (o pó pisca de leve, como brilho).
pub(super) const CICLO: u64 = 7;
const VIDA_FORMA: i32 = CICLO as i32;
/// Subida mínima dos pontos das formas (o pó acelera de lado quando a altura não muda entre dois ticks).
const SUBIDA_FORMA: f64 = 0.004;

// --- Asas ------------------------------------------------------------------------------------------------------
/// Desenho da asa direita vista de trás: linhas de cima para baixo, colunas da coluna vertebral para fora. A borda de
/// cima sobe até a ponta, acima da cabeça; as colunas pares são as penas e as ímpares só fecham o contorno, com a
/// borda de baixo recortada.
const ASA: [&[u8]; 9] = [
    b".......XX",
    b".....XX.X",
    b"...XX.X.X",
    b".XX.X.X..",
    b"X.X.X.XX.",
    b"X.X.X.X..",
    b"X.X.XX...",
    b"X.XXX....",
    b".XX......",
];
/// Linha do desenho que fica na altura do ombro.
const LINHA_OMBRO: usize = 4;
/// Distância entre os pontos do desenho.
const PASSO_ASA: f64 = 0.17;
/// Distância da coluna até a primeira coluna do desenho (as duas asas quase se tocam nas costas).
const RAIZ_ASA: f64 = 0.08;
/// Ombro: altura (fração da altura do corpo) e quanto atrás do centro do corpo as asas nascem.
const OMBRO: f64 = 0.78;
const ATRAS: f64 = 0.28;
/// Bater de asas, uma batida a cada `BATIDA` ticks (giro 1x): aberta, a asa fica erguida e quase de lado; fechada,
/// baixa e varrida para trás. Graus: varrida em volta do eixo vertical, erguida em volta do eixo que sai das costas.
pub(super) const ABERTA: f64 = 8.0;
pub(super) const FECHADA: f64 = 32.0;
pub(super) const ERGUIDA: f64 = 8.0;
pub(super) const BAIXADA: f64 = -12.0;
pub(super) const BATIDA: f64 = 60.0;

// --- Auréola (Asas de anjo) ------------------------------------------------------------------------------------
const RAIO_AUREOLA: f64 = 0.27;
pub(super) const PONTOS_AUREOLA: usize = 10;
pub(super) const ACIMA_AUREOLA: f64 = 0.3;

// --- Círculo arcano --------------------------------------------------------------------------------------------
const RAIO_FORA: f64 = 1.0;
pub(super) const PONTOS_FORA: usize = 24;
const RAIO_DENTRO: f64 = 0.62;
pub(super) const PONTOS_DENTRO: usize = 12;
/// Pontos por lado de cada triângulo do hexagrama (o vértice conta no lado que começa nele).
pub(super) const PONTOS_LADO: usize = 4;
/// Ticks por volta do círculo (giro 1x).
const VOLTA_CIRCULO: f64 = 120.0;

// --- Extras (brasas, estrelinhas) ------------------------------------------------------------------------------
/// Nas formas, um extra a cada N ticks (Normal, Forte); no Suave não há extras.
const EXTRA_A_CADA: [u64; 2] = [3, 1];
const VIDA_EXTRA: i32 = 10;
const SUBIDA_BRASA: f64 = 0.03;
/// Ticks para o arco-íris dar a volta.
const VOLTA_ARCO_IRIS: f64 = 200.0;

// --- Cores do estilo (RGB 0..1): da raiz para a ponta --------------------------------------------------------------
const ANJO: ([f32; 3], [f32; 3]) = ([1.0, 1.0, 1.0], [1.0, 0.85, 0.35]);
const VAZIO: ([f32; 3], [f32; 3]) = ([0.3, 0.02, 0.55], [0.95, 0.3, 1.0]);
const ARCANO: ([f32; 3], [f32; 3]) = ([0.25, 0.75, 1.0], [0.75, 0.95, 1.0]);
const AUREOLA: [f32; 3] = [1.0, 0.85, 0.3];

// --- Reações ao movimento ---------------------------------------------------------------------------------------
/// Suavização por tick de andar e correr (0..1 chega em ~0,4 s): a aceleração da animação entra sem saltos.
const SUAVIZA: f64 = 0.2;
/// Quanto a animação acelera (somado à velocidade base) andando e correndo.
const ACEL_ANDAR: f64 = 0.25;
const ACEL_CORRER: f64 = 0.5;
/// Movimento horizontal por tick abaixo do qual o jogador conta como parado.
const PARADO: f64 = 0.03;
/// Correndo (intensidade suavizada acima disto): pontos por tick do rastro nos pés (Suave, Normal, Forte), quanto
/// atrás do centro dos pés e o espalhamento de lado.
const RASTRO_POR_TICK: [usize; 3] = [1, 1, 2];
const CORRENDO: f64 = 0.5;
const RASTRO_ATRAS: f64 = 0.3;
const RASTRO_LADO: f64 = 0.25;
const VIDA_RASTRO_PES: i32 = 10;
/// Anel no chão no salto e na aterrissagem: pontos, raio de partida, velocidade para fora e vida.
const PONTOS_SALTO: usize = 8;
const RAIO_SALTO: f64 = 0.3;
const SAI_SALTO: f64 = 0.08;
const VIDA_SALTO: i32 = 8;
const PONTOS_POUSO: usize = 10;
const RAIO_POUSO: f64 = 0.35;
const SAI_POUSO: f64 = 0.11;
const VIDA_POUSO: i32 = 9;

/// Ponto acima do anel dos pés dentro do cone à frente do olhar (o que, em primeira pessoa, passaria na frente da tela).
pub(super) fn na_frente(off: DVec3, frente: [f64; 2]) -> bool {
    let r = off.x.hypot(off.z);
    off.y > ALTURA_ANEL && r > 0.0 && (off.x * frente[0] + off.z * frente[1]) / r > COS_FRENTE_1P
}

/// Matiz (0..1, dá a volta) em RGB com a saturação do arco-íris.
pub(super) fn matiz(h: f64) -> [f32; 3] {
    de_hsv(h.rem_euclid(1.0) as f32, 0.8, 1.0)
}

fn clarear(c: [f32; 3], k: f64) -> [f32; 3] {
    misturar(c, BRANCO, k)
}

/// Partícula da 1.8.9 que cada ponto usa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    /// `flame`.
    Chama,
    /// `witchMagic`: a estrelinha que pisca, tingida.
    Faisca,
    /// `reddust`: o pó colorido.
    Po,
    /// `heart`.
    Coracao,
    /// `enchantmenttable`: a runa que voa até o jogador.
    Runa,
}

impl Tipo {
    /// Id do `EnumParticleTypes`.
    pub fn id(self) -> i32 {
        match self {
            Tipo::Chama => 26,
            Tipo::Faisca => 17,
            Tipo::Po => 30,
            Tipo::Coracao => 34,
            Tipo::Runa => 25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ponto {
    pub tipo: Tipo,
    /// Posição relativa aos pés.
    pub off: DVec3,
    /// Velocidade própria (blocos por tick); na runa, o deslocamento de onde ela parte até o alvo (`off`).
    pub vel: DVec3,
    pub rgb: Option<[f32; 3]>,
    pub escala: f32,
    pub vida: i32,
    /// Fica no mundo onde nasceu (o rastro e os anéis do chão), em vez de acompanhar o corpo.
    pub fica: bool,
}

impl Ponto {
    const VAZIO: Self = Self { tipo: Tipo::Po, off: DVec3::ZERO, vel: DVec3::ZERO, rgb: None, escala: 0.0, vida: 0, fica: false };

    /// O que entregar ao `Particles::spawn_tuned`: (id, posição, velocidade, ajustes). `mov` é o deslocamento do corpo
    /// neste tick: a partícula sai com ele e acompanha o jogador andando. A runa voa até um ponto fixo (a fábrica usa a
    /// velocidade como o deslocamento), então não leva o movimento; o rastro e os anéis do chão também não.
    pub fn particula(&self, pes: DVec3, mov: DVec3) -> (i32, DVec3, DVec3, Ajuste) {
        let runa = self.tipo == Tipo::Runa;
        let vel = if runa || self.fica { self.vel } else { self.vel + mov };
        (self.tipo.id(), pes + self.off, vel, Ajuste { vida: self.vida, escala: self.escala, rgb: self.rgb, vel_exata: !runa })
    }
}

/// Os pontos de um tick, sem alocar.
pub struct Lote {
    pts: [Ponto; MAX_POR_TICK],
    n: usize,
    /// Quantos o gerador tentou pôr (os testes conferem que nunca passa da capacidade).
    pub pedidos: usize,
}

impl Default for Lote {
    fn default() -> Self {
        Self { pts: [Ponto::VAZIO; MAX_POR_TICK], n: 0, pedidos: 0 }
    }
}

impl Lote {
    pub fn iter(&self) -> impl Iterator<Item = &Ponto> {
        self.pts[..self.n].iter()
    }

    pub fn len(&self) -> usize {
        self.n
    }
}

/// O que o movimento pede neste tick, além da forma.
#[derive(Clone, Copy, Debug, Default)]
struct Reacao {
    /// Correndo, suavizado (0..1).
    correr: f64,
    /// Direção horizontal do movimento (unitária; parado, a do corpo).
    dir: [f64; 2],
    pulou: bool,
    pousou: bool,
}

/// O estado das auras clássicas: a fase da animação, o movimento suavizado, a contagem das vivas e o lote do tick.
pub struct Classica {
    lote: Lote,
    /// Fase da animação em ticks de giro 1x (avança `giro` por tick, mais rápido andando e correndo).
    fase: f64,
    /// Quanto a fase avançou neste tick (os subpassos da espiral repartem o caminho até o próximo tick).
    passo: f64,
    andar: f64,
    correr: f64,
    no_chao: bool,
    tick: u64,
    visto: bool,
    /// Partículas que morrem no começo de cada tick (índice `tick % JANELA`).
    morrem: [u16; JANELA],
    vivas: usize,
    /// Pontos que não saíram por falta de vaga no teto (os testes conferem que a forma nunca falta).
    pub recusadas: usize,
}

impl Default for Classica {
    fn default() -> Self {
        Self { lote: Lote::default(), fase: 0.0, passo: 0.0, andar: 0.0, correr: 0.0, no_chao: true, tick: 0, visto: false, morrem: [0; JANELA], vivas: 0, recusadas: 0 }
    }
}

impl Classica {
    /// Os pontos deste tick (vazio com a aura desligada, oculta ou numa aura nova).
    pub fn lote(&self) -> &Lote {
        &self.lote
    }

    /// Partículas da aura clássica ainda vivas no sistema de partículas (contadas na saída de cada uma).
    pub fn vivas(&self) -> usize {
        self.vivas
    }

    /// Avança um tick e monta o lote. Sem alocação. `primeira_pessoa` é a câmera neste tick.
    pub fn tick(&mut self, cfg: &AuraCfg, cx: &Contexto, primeira_pessoa: bool) {
        self.lote.n = 0;
        self.lote.pedidos = 0;
        if self.visto && cx.tick == self.tick {
            // O mesmo tick de novo: nada envelheceu, nada sai.
            return;
        }
        self.contar_mortes(cx.tick);
        let reacao = self.mover(cx, cfg.giro);
        let Some(estilo) = cfg.classica() else { return };
        if !cfg.ligada || cx.oculto {
            return;
        }
        let altura = if cx.agachado { ALTURA_AGACHADO } else { ALTURA_EM_PE };
        let mut g = Gerador {
            cfg,
            tick: cx.tick,
            t: cx.tick as f64,
            fase: self.fase,
            passo: self.passo,
            altura,
            p1: primeira_pessoa,
            frente: cx.frente,
            corpo: cx.corpo,
            teto: if primeira_pessoa { altura * FRACAO_1P } else { altura + ALCANCE_ACIMA },
            vagas: MAX_VIVAS.saturating_sub(self.vivas),
            recusadas: 0,
            lote: &mut self.lote,
        };
        g.forma(estilo);
        g.reagir(estilo, &reacao);
        self.recusadas += g.recusadas;
        for p in self.lote.pts[..self.lote.n].iter() {
            let i = (cx.tick + p.vida as u64 + 1) as usize % JANELA;
            self.morrem[i] += 1;
        }
        self.vivas += self.lote.n;
    }

    /// Tira da contagem as que morreram desde o último tick (no começo do tick em que a idade delas alcança a vida).
    fn contar_mortes(&mut self, tick: u64) {
        if !self.visto {
            return;
        }
        let passou = tick.wrapping_sub(self.tick);
        if passou > JANELA as u64 {
            // Um salto maior que a vida de qualquer uma (ou o relógio voltou): nada vivo sobra.
            self.morrem = [0; JANELA];
            self.vivas = 0;
            return;
        }
        for k in 1..=passou {
            let i = (self.tick + k) as usize % JANELA;
            self.vivas = self.vivas.saturating_sub(self.morrem[i] as usize);
            self.morrem[i] = 0;
        }
    }

    /// Movimento suavizado, a fase da animação e o que pede reação (salto, aterrissagem).
    fn mover(&mut self, cx: &Contexto, giro: f64) -> Reacao {
        let vh = cx.mov.x.hypot(cx.mov.z);
        let anda = vh > PARADO;
        let alvo = |c: bool| if c { 1.0 } else { 0.0 };
        if !self.visto {
            // A fase começa no tick, como na versão de 27/11 (parado, o desenho é o mesmo).
            self.fase = cx.tick as f64 * giro;
        }
        self.andar += (alvo(anda) - self.andar) * SUAVIZA;
        self.correr += (alvo(anda && cx.correndo) - self.correr) * SUAVIZA;
        self.passo = giro * (1.0 + ACEL_ANDAR * self.andar + ACEL_CORRER * self.correr);
        if self.visto {
            self.fase += self.passo;
        }
        let pulou = self.visto && self.no_chao && !cx.no_chao && cx.mov.y > 0.0 && cx.pulou;
        let pousou = self.visto && !self.no_chao && cx.no_chao;
        self.no_chao = cx.no_chao;
        self.tick = cx.tick;
        self.visto = true;
        let dir = if anda { [cx.mov.x / vh, cx.mov.z / vh] } else { cx.corpo };
        Reacao { correr: self.correr, dir, pulou, pousou }
    }
}

/// Pontos do desenho de uma asa.
const fn pontos_asa() -> usize {
    let mut n = 0;
    let mut r = 0;
    while r < ASA.len() {
        let mut c = 0;
        while c < ASA[r].len() {
            if ASA[r][c] == b'X' {
                n += 1;
            }
            c += 1;
        }
        r += 1;
    }
    n
}
pub(super) const PONTOS_ASAS: usize = 2 * pontos_asa();
const COLUNAS_ASA: usize = ASA[0].len();

pub(super) struct Gerador<'a> {
    cfg: &'a AuraCfg,
    tick: u64,
    /// O tick, para o que não depende do giro (a espiral subindo e descendo, o tom da coroa).
    t: f64,
    /// Fase da animação e quanto ela anda neste tick.
    fase: f64,
    passo: f64,
    altura: f64,
    p1: bool,
    frente: [f64; 2],
    corpo: [f64; 2],
    teto: f64,
    /// Quantas ainda cabem no teto de vivas.
    vagas: usize,
    recusadas: usize,
    lote: &'a mut Lote,
}

impl Gerador<'_> {
    fn forma(&mut self, estilo: Estilo) {
        match estilo {
            Estilo::Chama => self.chama(),
            Estilo::Magico => self.magico(),
            Estilo::Coracoes => self.coracoes(),
            Estilo::AsasFogo => self.asas_fogo(),
            Estilo::AsasAnjo => self.asas_anjo(),
            Estilo::AsasVazio => self.asas_vazio(),
            Estilo::CirculoArcano => self.circulo_arcano(),
        }
    }

    /// Pontos por cabeça de espiral em cada tick: em Normal e Forte, dois (um no meio do caminho até o próximo tick),
    /// para o rastro sair contínuo.
    fn subpassos(&self) -> usize {
        if self.cfg.intensidade == 0 {
            1
        } else {
            2
        }
    }

    /// Os extras que sobem ou ficam no alto (faíscas, corações, runas, coroa) só aparecem em terceira pessoa.
    fn extras(&self, nivel: u8) -> bool {
        !self.p1 && self.cfg.intensidade >= nivel
    }

    /// Ângulo do giro `k` (0..1) do caminho entre este tick e o próximo.
    fn angulo(&self, k: f64) -> f64 {
        (self.fase + k * self.passo) * TAU / VOLTA
    }

    /// Altura da cabeça da espiral: sobe e desce entre o anel dos pés e o alto do corpo (em primeira pessoa, a cintura).
    fn vertical(&self, t: f64) -> f64 {
        let (lo, hi) = (ALTURA_ANEL, if self.p1 { self.teto } else { self.altura });
        lo + (hi - lo) * (0.5 - 0.5 * (TAU * t / SOBE_DESCE).cos())
    }

    /// Sorteio reproduzível deste tick.
    fn h(&self, sal: u64) -> f64 {
        hash01(self.tick, sal)
    }

    /// A cor de um ponto: a do estilo, a personalizada ou o arco-íris (`fase` 0..1 escolhe o tom).
    fn cor(&self, do_estilo: [f32; 3], fase: f64) -> [f32; 3] {
        match self.cfg.cor {
            Cor::DoEstilo => do_estilo,
            Cor::Fixa(c) => c,
            Cor::ArcoIris => matiz(fase),
        }
    }

    fn por(&mut self, p: Ponto) {
        if p.off.y > self.teto || (self.p1 && na_frente(p.off, self.frente)) {
            return;
        }
        self.lote.pedidos += 1;
        if self.lote.n >= MAX_POR_TICK || self.vagas == 0 {
            self.recusadas += 1;
            return;
        }
        self.lote.pts[self.lote.n] = p;
        self.lote.n += 1;
        self.vagas -= 1;
    }

    fn em_volta(raio: f64, a: f64, y: f64) -> DVec3 {
        DVec3::new(raio * a.cos(), y, raio * a.sin())
    }

    /// Duas cabeças opostas girando e subindo/descendo em fases trocadas (uma sobe enquanto a outra desce).
    fn espiral(&mut self, tipo: Tipo, base: [f32; 3], colorida: bool, vel: DVec3, escala: f32, vida: i32) {
        let n = self.subpassos();
        for cabeca in 0..2 {
            for k in 0..n {
                let tt = self.t + k as f64 / n as f64;
                let a = self.angulo(k as f64 / n as f64) + cabeca as f64 * PI;
                let y = self.vertical(tt + cabeca as f64 * SOBE_DESCE / 2.0);
                let rgb = colorida.then(|| self.cor(base, a / TAU));
                self.por(Ponto { tipo, off: Self::em_volta(RAIO_ESPIRAL, a, y), vel, rgb, escala, vida, fica: false });
            }
        }
    }

    /// Anel nos pés, girando ao contrário.
    fn anel(&mut self, tipo: Tipo, base: [f32; 3], escala: f32, vida: i32) {
        let giro = self.angulo(0.0) * GIRO_ANEL;
        for k in 0..PONTOS_ANEL {
            let a = giro + k as f64 * TAU / PONTOS_ANEL as f64;
            let rgb = self.cor(base, a / TAU + 0.5);
            self.por(Ponto { tipo, off: Self::em_volta(RAIO_ANEL, a, ALTURA_ANEL), vel: DVec3::new(0.0, SUBIDA_LENTA, 0.0), rgb: Some(rgb), escala, vida, fica: false });
        }
    }

    /// Halo acima da cabeça (só no Forte).
    fn coroa(&mut self, tipo: Tipo, rgb: Option<[f32; 3]>, escala: f32, vida: i32) {
        let giro = self.angulo(0.0) * GIRO_COROA;
        for k in 0..PONTOS_COROA {
            let a = giro + k as f64 * TAU / PONTOS_COROA as f64;
            let off = Self::em_volta(RAIO_COROA, a, self.altura + ACIMA_DA_CABECA);
            self.por(Ponto { tipo, off, vel: DVec3::new(0.0, SUBIDA_LENTA, 0.0), rgb, escala, vida, fica: false });
        }
    }

    /// Chamas em espiral dupla, anel de pó em brasa nos pés e fagulhas subindo.
    fn chama(&mut self) {
        self.espiral(Tipo::Chama, COR_CHAMA, false, DVec3::new(0.0, SUBIDA_LENTA, 0.0), 1.3, VIDA_RASTRO);
        self.anel(Tipo::Po, COR_CHAMA, 1.1, VIDA_ANEL);
        if self.extras(1) {
            let a = self.h(1) * TAU;
            let off = Self::em_volta(0.3 + 0.3 * self.h(2), a, 0.2 + self.h(3) * self.altura * 0.6);
            self.por(Ponto { tipo: Tipo::Chama, off, vel: DVec3::new(0.0, SUBIDA_FAGULHA, 0.0), rgb: None, escala: 0.7, vida: VIDA_MAX, fica: false });
        }
        if self.extras(2) {
            self.coroa(Tipo::Chama, None, 0.9, VIDA_COROA);
        }
    }

    /// Dois anéis de estrelas inclinados (como órbitas de átomo), anel de pó nos pés e runas voando até o jogador.
    fn magico(&mut self) {
        let n = self.subpassos();
        // Em primeira pessoa os anéis ficam deitados na cintura.
        let (centro, incl) = if self.p1 { (self.teto * 0.7, 0.0) } else { (self.altura * CENTRO_ORBITA, INCLINACAO_ORBITA) };
        let (s, c) = incl.sin_cos();
        for orbita in 0..2 {
            let sentido = if orbita == 0 { 1.0 } else { -1.0 };
            for k in 0..n {
                let a = sentido * self.angulo(k as f64 / n as f64) * 1.3 + orbita as f64 * PI / 2.0;
                let (x, z) = (RAIO_ESPIRAL * a.cos(), RAIO_ESPIRAL * a.sin());
                // Uma órbita inclina em volta do eixo X, a outra em volta do Z.
                let off = if orbita == 0 { DVec3::new(x, centro + z * s, z * c) } else { DVec3::new(x * c, centro - x * s, z) };
                let base = if orbita == 0 { COR_MAGICO } else { clarear(COR_MAGICO, CLARO) };
                let rgb = self.cor(base, a / TAU + orbita as f64 * 0.5);
                self.por(Ponto { tipo: Tipo::Faisca, off, vel: DVec3::ZERO, rgb: Some(rgb), escala: 1.4, vida: VIDA_RASTRO, fica: false });
            }
        }
        self.anel(Tipo::Po, clarear(COR_MAGICO, CLARO), 1.0, VIDA_ANEL);
        if self.extras(1) {
            let a = self.h(1) * TAU;
            let alvo = DVec3::new(0.0, self.altura * ALVO_RUNA, 0.0);
            let de = Self::em_volta(RAIO_RUNA, a, -0.3 + 0.8 * self.h(2));
            let rgb = clarear(self.cor(COR_MAGICO, a / TAU), 0.5);
            self.por(Ponto { tipo: Tipo::Runa, off: alvo, vel: de, rgb: Some(rgb), escala: 1.2, vida: VIDA_MAX - 1, fica: false });
        }
        if self.extras(2) {
            let rgb = self.cor(clarear(COR_MAGICO, CLARO), self.t / VOLTA);
            self.coroa(Tipo::Faisca, Some(rgb), 1.1, VIDA_COROA);
        }
    }

    /// Dupla hélice de pó colorido, anel nos pés e corações subindo.
    fn coracoes(&mut self) {
        self.espiral(Tipo::Po, COR_CORACOES, true, DVec3::new(0.0, SUBIDA_LENTA, 0.0), 1.2, VIDA_RASTRO);
        self.anel(Tipo::Po, clarear(COR_CORACOES, CLARO), 1.1, VIDA_ANEL);
        if self.extras(1) && self.tick % CORACAO_A_CADA[self.cfg.intensidade as usize - 1] == 0 {
            // Nascem do lado do corpo, entre a cintura e o peito, e sobem até a altura da cabeça.
            let off = Self::em_volta(RAIO_ESPIRAL, self.h(1) * TAU, self.altura * (0.35 + 0.25 * self.h(2)));
            self.por(Ponto { tipo: Tipo::Coracao, off, vel: DVec3::new(0.0, SUBIDA_CORACAO, 0.0), rgb: None, escala: 0.9, vida: VIDA_MAX, fica: false });
        }
        if self.extras(2) {
            let rgb = self.cor(COR_CORACOES, self.t / VOLTA);
            self.coroa(Tipo::Po, Some(rgb), 1.1, VIDA_COROA);
        }
    }

    // --- formas presas ao corpo ---

    /// O ponto `k` de uma forma sai neste tick? (rodízio de `CICLO` ticks)
    fn na_vez(&self, k: usize) -> bool {
        k as u64 % CICLO == self.tick % CICLO
    }

    /// Extra das formas neste tick (brasa, estrelinha): só em terceira pessoa, no Normal e no Forte, na cadência da
    /// intensidade.
    fn extra_da_vez(&self) -> bool {
        !self.p1 && self.cfg.intensidade >= 1 && self.tick % EXTRA_A_CADA[self.cfg.intensidade as usize - 1] == 0
    }

    /// Cor de um ponto entre a raiz e a ponta (`k` 0..1): o degradê do estilo, a cor personalizada ou o arco-íris.
    fn degrade(&self, (raiz, ponta): ([f32; 3], [f32; 3]), k: f64) -> [f32; 3] {
        match self.cfg.cor {
            Cor::DoEstilo => misturar(raiz, ponta, k),
            Cor::Fixa(c) => c,
            Cor::ArcoIris => matiz(k * 0.7 + self.fase / VOLTA_ARCO_IRIS),
        }
    }

    fn parado(&mut self, tipo: Tipo, off: DVec3, rgb: Option<[f32; 3]>, escala: f32) {
        self.por(Ponto { tipo, off, vel: DVec3::new(0.0, SUBIDA_FORMA, 0.0), rgb, escala, vida: VIDA_FORMA, fica: false });
    }

    // --- asas ---

    /// Ângulos (radianos) da batida agora: (varrida para trás, erguida). Abre e fecha devagar.
    pub(super) fn batida(&self) -> (f64, f64) {
        let k = 0.5 - 0.5 * (TAU * self.fase / BATIDA).cos();
        let entre = |a: f64, b: f64| (a + (b - a) * k).to_radians();
        (entre(ABERTA, FECHADA), entre(ERGUIDA, BAIXADA))
    }

    /// Posição de uma célula do desenho: `lado` +1 asa direita, -1 esquerda; a asa gira em volta do ombro.
    fn celula(&self, lado: f64, linha: usize, coluna: usize, (varrida, erguida): (f64, f64)) -> DVec3 {
        let [fx, fz] = self.corpo;
        // Para o lado do corpo (perpendicular à frente) e para trás.
        let (sx, sz) = (-fz * lado, fx * lado);
        // No plano da asa: `u` para fora, `v` para cima a partir do ombro; a asa ergue girando nesse plano.
        let (u, v) = (RAIZ_ASA + coluna as f64 * PASSO_ASA, (LINHA_OMBRO as f64 - linha as f64) * PASSO_ASA);
        let (s, c) = erguida.sin_cos();
        let (u, v) = (u * c - v * s, u * s + v * c);
        let (fora, tras) = (u * varrida.cos(), ATRAS + u * varrida.sin());
        DVec3::new(sx * fora - fx * tras, self.altura * OMBRO + v, sz * fora - fz * tras)
    }

    /// Célula `k` das duas asas: (lado, linha, coluna).
    fn celula_k(k: usize) -> (f64, usize, usize) {
        let mut i = 0;
        for lado in [1.0, -1.0] {
            for (linha, l) in ASA.iter().enumerate() {
                for (coluna, c) in l.iter().enumerate() {
                    if *c == b'X' {
                        if i == k {
                            return (lado, linha, coluna);
                        }
                        i += 1;
                    }
                }
            }
        }
        unreachable!("célula {k} fora das {PONTOS_ASAS} da asa")
    }

    /// Desenha a vez das duas asas; `cor` recebe a fração raiz→ponta.
    fn asas(&mut self, tipo: Tipo, escala: f32, cor: impl Fn(&Self, f64) -> Option<[f32; 3]>) {
        let b = self.batida();
        for k in 0..PONTOS_ASAS {
            if self.na_vez(k) {
                let (lado, linha, coluna) = Self::celula_k(k);
                let rgb = cor(self, coluna as f64 / (COLUNAS_ASA - 1) as f64);
                let off = self.celula(lado, linha, coluna, b);
                self.parado(tipo, off, rgb, escala);
            }
        }
    }

    /// Uma célula sorteada das asas (onde nasce o extra).
    fn celula_sorteada(&self) -> DVec3 {
        let (lado, linha, coluna) = Self::celula_k((self.h(1) * PONTOS_ASAS as f64) as usize % PONTOS_ASAS);
        self.celula(lado, linha, coluna, self.batida())
    }

    /// Asas de chamas batendo, soltando brasas que sobem.
    fn asas_fogo(&mut self) {
        self.asas(Tipo::Chama, 1.0, |_, _| None);
        if self.extra_da_vez() {
            let off = self.celula_sorteada();
            self.por(Ponto { tipo: Tipo::Chama, off, vel: DVec3::new(0.0, SUBIDA_BRASA, 0.0), rgb: None, escala: 0.5, vida: VIDA_EXTRA, fica: false });
        }
    }

    /// Asas brancas com as pontas douradas e a auréola acima da cabeça; estrelinhas soltando das penas.
    fn asas_anjo(&mut self) {
        self.asas(Tipo::Po, 1.3, |g, k| Some(g.degrade(ANJO, k)));
        let giro = TAU * self.fase / VOLTA_CIRCULO;
        for i in 0..PONTOS_AUREOLA {
            if self.na_vez(PONTOS_ASAS + i) {
                let a = giro + i as f64 * TAU / PONTOS_AUREOLA as f64;
                let off = DVec3::new(RAIO_AUREOLA * a.cos(), self.altura + ACIMA_AUREOLA, RAIO_AUREOLA * a.sin());
                let rgb = self.degrade((AUREOLA, AUREOLA), i as f64 / PONTOS_AUREOLA as f64);
                self.parado(Tipo::Po, off, Some(rgb), 1.1);
            }
        }
        if self.extra_da_vez() {
            let off = self.celula_sorteada();
            let rgb = self.degrade(ANJO, 1.0);
            self.por(Ponto { tipo: Tipo::Faisca, off, vel: DVec3::ZERO, rgb: Some(rgb), escala: 0.9, vida: VIDA_EXTRA, fica: false });
        }
    }

    /// Asas escuras que clareiam para as pontas, com estrelinhas piscando nelas.
    fn asas_vazio(&mut self) {
        self.asas(Tipo::Po, 1.3, |g, k| Some(g.degrade(VAZIO, k)));
        if self.extra_da_vez() {
            let off = self.celula_sorteada();
            let rgb = self.degrade(VAZIO, 1.0);
            self.por(Ponto { tipo: Tipo::Faisca, off, vel: DVec3::ZERO, rgb: Some(rgb), escala: 1.0, vida: VIDA_EXTRA, fica: false });
        }
    }

    // --- círculo arcano ---

    /// Círculo mágico no chão: anel de fora girando para um lado, anel de dentro e hexagrama para o outro, e
    /// faíscas subindo baixo do anel de fora.
    fn circulo_arcano(&mut self) {
        let giro = TAU * self.fase / VOLTA_CIRCULO;
        let chao = |raio: f64, a: f64| DVec3::new(raio * a.cos(), ALTURA_ANEL, raio * a.sin());
        let mut k = 0;
        for i in 0..PONTOS_FORA {
            if self.na_vez(k) {
                let f = i as f64 / PONTOS_FORA as f64;
                let rgb = self.degrade(ARCANO, f);
                self.parado(Tipo::Po, chao(RAIO_FORA, giro + f * TAU), Some(rgb), 1.2);
            }
            k += 1;
        }
        for i in 0..PONTOS_DENTRO {
            if self.na_vez(k) {
                let f = i as f64 / PONTOS_DENTRO as f64;
                let rgb = self.degrade(ARCANO, 1.0 - f);
                self.parado(Tipo::Po, chao(RAIO_DENTRO, -giro + f * TAU), Some(rgb), 1.0);
            }
            k += 1;
        }
        // Hexagrama: dois triângulos inscritos no anel de dentro, um girado 60° do outro.
        for tri in 0..2 {
            for lado in 0..3 {
                let a0 = -giro + tri as f64 * PI / 3.0 + lado as f64 * TAU / 3.0;
                let (p0, p1) = (chao(RAIO_DENTRO, a0), chao(RAIO_DENTRO, a0 + TAU / 3.0));
                for i in 0..PONTOS_LADO {
                    if self.na_vez(k) {
                        let f = i as f64 / PONTOS_LADO as f64;
                        let rgb = self.degrade(ARCANO, 1.0);
                        self.parado(Tipo::Po, p0.lerp(p1, f), Some(rgb), 0.9);
                    }
                    k += 1;
                }
            }
        }
        if self.extra_da_vez() {
            let a = self.h(1) * TAU;
            let rgb = self.degrade(ARCANO, 1.0);
            self.por(Ponto { tipo: Tipo::Faisca, off: chao(RAIO_FORA, a), vel: DVec3::ZERO, rgb: Some(rgb), escala: 1.0, vida: VIDA_EXTRA, fica: false });
        }
    }

    // --- reações ao movimento ---

    /// A partícula do chão de cada estilo (rastro e anéis): o tipo, a cor e a escala, no tom `k` (0..1).
    fn do_chao(&self, estilo: Estilo, k: f64) -> (Tipo, Option<[f32; 3]>, f32) {
        match estilo {
            Estilo::Chama | Estilo::AsasFogo => (Tipo::Chama, None, 0.7),
            Estilo::Magico => (Tipo::Faisca, Some(self.cor(clarear(COR_MAGICO, CLARO), k)), 1.1),
            Estilo::Coracoes => (Tipo::Po, Some(self.cor(COR_CORACOES, k)), 1.0),
            Estilo::AsasAnjo => (Tipo::Po, Some(self.degrade(ANJO, 0.6 + 0.4 * k)), 1.0),
            Estilo::AsasVazio => (Tipo::Faisca, Some(self.degrade(VAZIO, 0.6 + 0.4 * k)), 1.0),
            Estilo::CirculoArcano => (Tipo::Po, Some(self.degrade(ARCANO, k)), 1.0),
        }
    }

    /// Por cima da forma, o que o movimento pede: rastro nos pés correndo e um anel que abre no chão no salto e na
    /// aterrissagem. Ficam no mundo (não acompanham o corpo) e não sobem: valem também em primeira pessoa.
    fn reagir(&mut self, estilo: Estilo, r: &Reacao) {
        if r.correr > CORRENDO {
            let [dx, dz] = r.dir;
            for i in 0..RASTRO_POR_TICK[self.cfg.intensidade as usize] {
                let lado = (self.h(0x30 + i as u64) - 0.5) * 2.0 * RASTRO_LADO;
                let atras = RASTRO_ATRAS * (0.6 + 0.8 * self.h(0x38 + i as u64));
                let off = DVec3::new(-dx * atras - dz * lado, ALTURA_ANEL, -dz * atras + dx * lado);
                let (tipo, rgb, escala) = self.do_chao(estilo, self.h(0x40 + i as u64));
                self.por(Ponto { tipo, off, vel: DVec3::new(0.0, SUBIDA_LENTA, 0.0), rgb, escala, vida: VIDA_RASTRO_PES, fica: true });
            }
        }
        if r.pulou {
            self.anel_no_chao(estilo, PONTOS_SALTO, RAIO_SALTO, SAI_SALTO, VIDA_SALTO);
        }
        if r.pousou {
            self.anel_no_chao(estilo, PONTOS_POUSO, RAIO_POUSO, SAI_POUSO, VIDA_POUSO);
        }
    }

    /// Anel no chão que abre para fora.
    fn anel_no_chao(&mut self, estilo: Estilo, n: usize, raio: f64, sai: f64, vida: i32) {
        let giro = self.h(0x50) * TAU;
        for i in 0..n {
            let f = i as f64 / n as f64;
            let a = giro + f * TAU;
            let (tipo, rgb, escala) = self.do_chao(estilo, f);
            let vel = DVec3::new(sai * a.cos(), SUBIDA_LENTA, sai * a.sin());
            self.por(Ponto { tipo, off: Self::em_volta(raio, a, ALTURA_ANEL), vel, rgb, escala, vida, fica: true });
        }
    }
}

#[cfg(test)]
mod tests;
