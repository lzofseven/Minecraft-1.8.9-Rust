//! As doze auras: o desenho de cada quadro (`desenhar`) e as partículas soltas de cada tick (`emitir`).
//!
//! Regra das animações: velocidade que muda com o estado entra pela fase (`Mov::fase`, que já acelera andando,
//! correndo e agachado) ou pela mistura de posições (`lerp` entre duas formas). Multiplicar a fase por um fator que
//! muda daria saltos.

use super::*;
use std::f64::consts::{PI, TAU};

/// Teto de partículas das formas de cada aura num quadro; o enxame fica com o resto de `MAX_VIVAS`.
pub(super) fn forma_max(e: Estilo) -> usize {
    match e {
        Estilo::Chama => CHAMA_LINGUAS + LUZ_FOGO + CHOQUE + JATO + COLUNA_FOGO,
        Estilo::Magico => ORBES * (2 + CAUDA_ORBE) + ONDA_ORBE,
        Estilo::Coracoes => PONTOS_CORACAO + CORACOES_POUSO,
        Estilo::AsasAnjo => 2 * PONTOS_ASA,
        Estilo::CirculoArcano => ARCO_FORA + ARCO_RUNAS + ARCO_DENTRO + 6 * ARCO_LADO + ARCO_CHOQUE,
        Estilo::Tornado => ANEIS_FUNIL * PONTOS_ANEL_FUNIL + MAIS_POR_ANEL * ANEIS_FUNIL * (ANEIS_FUNIL - 1) / 2 + FAIXAS * PONTOS_FAIXA + POEIRA_POUSO,
        Estilo::Cristais => CRISTAIS * 3 + CRISTAIS * FIO,
        Estilo::Raios => {
            DESCARGAS * (PONTOS_DESCARGA + halos(PONTOS_DESCARGA))
                + ARCOS * (PONTOS_ARCO + halos(PONTOS_ARCO))
                + RASTRO_RAIO
                + RAIO_PULO
                + halos(RAIO_PULO)
                + RAIO_POUSO
                + halos(RAIO_POUSO)
                + CHOQUE_RAIO
        }
        Estilo::Petalas => FLOR + 1 + CHOQUE,
        Estilo::Galaxia => BRACOS * (BANDA_BRACO + ESTRELAS_BRACO) + MIOLO + 1 + POEIRA,
        Estilo::Espiritos => ESPIRITOS * (2 + CAUDA_ESPIRITO),
        Estilo::Flocos => GELO * 2 + CONCHA + ONDA_GELO + ESPIRAL_GELO,
    }
}

pub(super) fn desenhar(q: &mut Quadro) {
    match q.estilo {
        Estilo::Chama => chama(q),
        Estilo::Magico => magico(q),
        Estilo::Coracoes => coracoes(q),
        Estilo::AsasAnjo => asas(q),
        Estilo::CirculoArcano => circulo(q),
        Estilo::Tornado => tornado(q),
        Estilo::Cristais => cristais(q),
        Estilo::Raios => raios(q),
        Estilo::Petalas => petalas(q),
        Estilo::Galaxia => galaxia(q),
        Estilo::Espiritos => espiritos(q),
        Estilo::Flocos => flocos(q),
    }
}

pub(super) fn emitir(e: &mut Emissor) {
    match e.estilo {
        Estilo::Chama => chama_emitir(e),
        Estilo::Magico => magico_emitir(e),
        Estilo::Coracoes => coracoes_emitir(e),
        Estilo::AsasAnjo => asas_emitir(e),
        Estilo::CirculoArcano => circulo_emitir(e),
        Estilo::Tornado => tornado_emitir(e),
        Estilo::Cristais => cristais_emitir(e),
        Estilo::Raios => raios_emitir(e),
        Estilo::Petalas => petalas_emitir(e),
        Estilo::Galaxia => galaxia_emitir(e),
        Estilo::Espiritos => espiritos_emitir(e),
        Estilo::Flocos => flocos_emitir(e),
    }
}

// --- Ajudantes ------------------------------------------------------------------------------------------------------

/// `d` blocos para trás da direção `dir` (horizontal).
fn atras(dir: [f64; 2], d: f64) -> DVec3 {
    DVec3::new(-dir[0] * d, 0.0, -dir[1] * d)
}

/// O lado direito do corpo virado para `corpo`.
fn direita(corpo: [f64; 2]) -> [f64; 2] {
    [-corpo[1], corpo[0]]
}

/// Ponto no referencial do corpo: `lado` para a direita, `cima`, `tras` para as costas.
fn no_corpo(corpo: [f64; 2], lado: f64, cima: f64, tras: f64) -> DVec3 {
    let d = direita(corpo);
    DVec3::new(d[0] * lado - corpo[0] * tras, cima, d[1] * lado - corpo[1] * tras)
}

/// Gira um deslocamento horizontal em volta do eixo vertical.
fn girar_y(v: DVec3, a: f64) -> DVec3 {
    let (s, c) = a.sin_cos();
    DVec3::new(v.x * c - v.z * s, v.y, v.x * s + v.z * c)
}

/// Ticks que dura a onda da aterrissagem (força cheia no pouso, caindo até zero).
const POUSO_ONDA: f64 = 10.0;

/// Pulso que sobe rápido e cai até `fim` ticks (0 fora disso): para ondas de choque.
fn onda(desde: f64, fim: f64) -> f64 {
    if desde >= fim {
        0.0
    } else {
        1.0 - desde / fim
    }
}

/// Partículas saindo em anel de um ponto (explosão de salto e de aterrissagem). `ajuste` completa cada uma.
#[allow(clippy::too_many_arguments)]
fn anel_solto(e: &mut Emissor, n: usize, sprite: Sprite, centro: DVec3, raio: f64, v_raio: f64, v_y: f64, vida: u16, tam: [f32; 2], cor: [f32; 3], sal: u64, ajuste: impl Fn(Faisca) -> Faisca) {
    let giro = e.h(sal) * TAU;
    for i in 0..n {
        let a = giro + i as f64 * TAU / n as f64 + 0.3 * e.h(sal + 1 + i as u64);
        let v = DVec3::new(a.cos() * v_raio, v_y * (0.8 + 0.4 * e.h(sal + 40 + i as u64)), a.sin() * v_raio);
        e.soltar(ajuste(Faisca::nova(sprite, centro + em_volta(raio, a, 0.0), v, vida, tam, cor)));
    }
}

// --- Chama: coroa de fogo nos pés -----------------------------------------------------------------------------------

const CHAMA_LINGUAS: usize = 10;
/// Halos de luz macia em volta da roda (a claridade do fogo).
const LUZ_FOGO: usize = 5;
const CHOQUE: usize = 16;
const JATO: usize = 6;
/// Espiral de fogo que sobe em volta do corpo no salto.
const COLUNA_FOGO: usize = 10;

/// Raio da roda de fogo. Agachada ela fecha até logo fora das pernas (mais perto, o corpo tapa).
fn chama_raio(m: &Mov) -> f64 {
    lerp(0.55, 0.36, m.agach) + 0.08 * m.andar
}

/// Dez línguas de fogo em roda nos pés, tremulando. Andando e correndo elas deitam para trás; agachado a roda
/// fecha, baixa e esquenta; no salto sai um jato por baixo dos pés; na aterrissagem, uma onda de fogo no chão.
fn chama(q: &mut Quadro) {
    let m = q.m;
    let p = q.paleta(0.0);
    let raio = chama_raio(&m);
    let giro = m.fase * TAU / 160.0;
    let deita = 0.3 * m.andar + 0.45 * m.correr;
    for i in 0..CHAMA_LINGUAS {
        let fi = i as f64;
        let a = giro + fi * TAU / CHAMA_LINGUAS as f64;
        let fl = 0.5 + 0.28 * (m.fase * 0.9 + fi * 2.1).sin() + 0.18 * (m.fase * 2.3 + fi * 1.3).sin();
        let h = (0.26 + 0.2 * fl) * lerp(1.0, 0.9, m.agach) * (1.0 + 0.7 * m.impulso);
        let off = em_volta(raio, a, h * 0.55) + atras(m.dir, deita * h);
        q.por(Sprite::Chama, off, h * 0.5, misturar(p.escuro, p.base, fl), 0.95, 0.45 + 0.45 * m.agach, 0.6);
    }
    for i in 0..LUZ_FOGO {
        let a = -giro + i as f64 * TAU / LUZ_FOGO as f64;
        let pulsa = 0.8 + 0.2 * (m.fase * 0.5 + i as f64 * 1.7).sin();
        q.por(Sprite::Brilho, em_volta(raio * 0.9, a, 0.28), 0.4, p.base, (0.2 + 0.15 * m.agach) * pulsa, 0.25, 0.0);
    }
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        let r = 0.5 + 0.2 * m.desde_pouso;
        for i in 0..CHOQUE {
            let a = i as f64 * TAU / CHOQUE as f64 + 0.2;
            q.por(Sprite::Chama, em_volta(r, a, 0.15), 0.16 + 0.06 * k, misturar(p.base, p.claro, k), k.sqrt(), 0.7, 0.55);
        }
    }
    if m.impulso > 0.05 {
        for j in 0..COLUNA_FOGO {
            let f = j as f64 / (COLUNA_FOGO - 1) as f64;
            let a = m.fase * TAU / 14.0 + f * TAU * 1.2;
            q.por(Sprite::Chama, em_volta(0.62, a, 0.15 + 0.8 * f), 0.16 * (1.0 - 0.4 * f), misturar(p.base, p.claro, f), m.impulso * (1.0 - 0.3 * f), 0.6, 0.55);
        }
        for j in 0..JATO {
            let fj = j as f64;
            let off = em_volta(0.03 + 0.05 * fj, q.t * 0.7 + fj * 2.3, -0.1 - 0.17 * fj);
            q.por(Sprite::Nucleo, off, 0.16 - 0.015 * fj, misturar(p.claro, p.base, fj / 6.0), m.impulso * (1.0 - fj / 7.0), 0.9, 0.25);
        }
    }
}

fn chama_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.0);
    let raio = chama_raio(&m);
    // Brasas subindo em espiral; agachado sobem devagar e giram rente ao corpo.
    for k in 0..e.qtd(1.6 * (1.0 - 0.5 * m.correr), 1) {
        let s = 10 + 5 * k as u64;
        let off = em_volta(raio * (0.6 + 0.5 * e.h(s + 1)), e.h(s) * TAU, 0.1 + 0.3 * e.h(s + 2) * (1.0 - 0.6 * m.agach));
        let sobe = (0.035 + 0.03 * e.h(s + 3)) * (1.0 - 0.75 * m.agach);
        let vida = 18 + (10.0 * e.h(s + 4)) as u16;
        let cor = misturar(p.claro, p.base, e.h(s + 1));
        e.soltar(Faisca::nova(Sprite::Nucleo, off, DVec3::new(0.0, sobe, 0.0), vida, [0.065, 0.015], cor).calor(0.85).cobre(0.1).gira((0.06 + 0.14 * m.agach) as f32).pisca(0.8));
    }
    // Línguas subindo junto do corpo.
    for k in 0..e.qtd(0.8 * (1.0 - 0.7 * m.correr) * (1.0 - 0.5 * m.agach), 2) {
        let s = 40 + 3 * k as u64;
        let vel = DVec3::new(0.0, 0.07, 0.0) + atras(m.dir, 0.025 * m.andar);
        e.soltar(Faisca::nova(Sprite::Chama, em_volta(0.28, e.h(s) * TAU, 0.12), vel, 12, [0.15, 0.03], p.base).calor(0.45).cobre(0.5).gira(0.05));
    }
    // Correndo: um rastro de fogo no chão, que fica no mundo (as partículas preenchem o caminho do tick).
    for k in 0..e.qtd(2.6 * m.correr * (1.0 - m.combo), 3) {
        let s = 60 + 5 * k as u64;
        let off = DVec3::new((e.h(s + 1) - 0.5) * 0.35, 0.1 + 0.08 * e.h(s + 2), (e.h(s + 3) - 0.5) * 0.35) - e.mov * e.h(s);
        let cor = misturar(p.base, p.escuro, e.h(s + 1));
        e.soltar(Faisca::nova(Sprite::Chama, off, DVec3::new(0.0, 0.012, 0.0), 16 + (6.0 * e.h(s + 4)) as u16, [0.18, 0.04], cor).calor(0.45).cobre(0.55).segue(0.0));
    }
    // Andando: pegadas de fogo, um pé de cada vez.
    if m.andar > 0.5 && m.correr < 0.3 && e.tick() % 6 == 0 {
        let lado = if (e.tick() / 6) % 2 == 0 { 0.15 } else { -0.15 };
        let off = no_corpo(e.corpo(), lado, 0.08, 0.0);
        e.soltar(Faisca::nova(Sprite::Chama, off, DVec3::new(0.0, 0.004, 0.0), 26, [0.12, 0.05], p.base).calor(0.4).cobre(0.5).segue(0.0));
        e.soltar(Faisca::nova(Sprite::Brilho, off - DVec3::Y * 0.04, DVec3::ZERO, 26, [0.14, 0.07], p.escuro).alfa(0.5).calor(0.1).cobre(0.2).segue(0.0));
    }
    // Correndo e pulando: um cometa de fogo do corpo inteiro.
    if m.combo > 0.25 {
        for k in 0..e.qtd(3.0 * m.combo, 4) {
            let s = 90 + 5 * k as u64;
            // Atrás do corpo, não em cima dele (em cima parece o jogador pegando fogo de verdade).
            let off = DVec3::new((e.h(s) - 0.5) * 0.3, 0.4 + 0.5 * e.h(s + 1), (e.h(s + 2) - 0.5) * 0.3) - e.mov * (1.5 + e.h(s + 3));
            let cor = misturar(p.claro, p.base, e.h(s));
            e.soltar(Faisca::nova(Sprite::Chama, off, DVec3::new(0.0, 0.01, 0.0), 16, [0.24, 0.05], cor).calor(0.6).cobre(0.5).segue(0.0));
        }
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 10, Sprite::Nucleo, DVec3::new(0.0, 0.05, 0.0), 0.2, 0.1, -0.05, 14, [0.05, 0.01], p.claro, 200, |f| f.calor(0.9).arrasto(0.9).segue(0.0));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 12, Sprite::Nucleo, DVec3::new(0.0, 0.08, 0.0), 0.3, 0.16, 0.07, 16, [0.05, 0.01], p.claro, 260, |f| f.calor(0.9).arrasto(0.92).grav(0.01).segue(0.0));
    }
}

// --- Mágico: quatro cometas em órbita (átomo) ---------------------------------------------------------------------

const CAUDA_ORBE: usize = 12;
const ORBES: usize = 4;
const ONDA_ORBE: usize = 18;
/// Ticks entre as amostras da cauda.
const PASSO_CAUDA: f64 = 0.9;
/// Ticks por volta de um orbe (giro 1x, parado).
const VOLTA_ORBE: f64 = 40.0;

/// Posição do orbe `i` `atraso` ticks atrás (relativa aos pés agora): a órbita inclinada mistura com a hélice do
/// combo; o caminho real do corpo entra pelo `rastro`.
fn orbe(q: &Quadro, i: usize, atraso: f64) -> DVec3 {
    let m = &q.m;
    let fase = q.fase_atras(atraso);
    let fi = i as f64;
    let centro_y = if q.p1 { 0.3 } else { lerp(1.05, 0.62, m.agach) + 0.35 * m.ar * (1.0 - m.agach) - 0.45 * m.pouso };
    let incl = if q.p1 { 0.0 } else { lerp(0.95, 0.25, m.correr) * (1.0 - m.agach) };
    let raio = (lerp(0.75, 0.95, m.correr) * lerp(1.0, 0.68, m.agach) + 0.55 * m.impulso + 0.8 * m.pouso) * if q.p1 { 0.8 } else { 1.0 };
    let a = fase * TAU / VOLTA_ORBE + fi * TAU / ORBES as f64;
    let plano = fi * PI / ORBES as f64 + fase * TAU / 400.0;
    // Órbita no plano horizontal, depois inclinada em volta do eixo horizontal `plano`.
    let p = DVec3::new(raio * a.cos(), 0.0, raio * a.sin());
    let (ux, uz) = (plano.cos(), plano.sin());
    let ao_longo = p.x * ux + p.z * uz;
    let fora = DVec3::new(p.x - ao_longo * ux, 0.0, p.z - ao_longo * uz);
    let (si, ci) = incl.sin_cos();
    let orbita = DVec3::new(ao_longo * ux, 0.0, ao_longo * uz) + fora * ci + DVec3::Y * (fora.length() * si * if (a - plano).sin() >= 0.0 { 1.0 } else { -1.0 });
    let orbita = orbita + DVec3::Y * centro_y;
    // Combo: os orbes em fila logo atrás do corpo, enroscados numa hélice.
    let atras_i = 1.0 + 1.2 * fi;
    let l = direita(m.dir);
    let h = fase * TAU / 18.0 + fi * TAU / ORBES as f64;
    let helice = q.rastro(atraso + atras_i) + DVec3::new(l[0] * 0.35 * h.cos(), 1.0 + 0.35 * h.sin(), l[1] * 0.35 * h.cos());
    q.rastro(atraso) + orbita.lerp(helice - q.rastro(atraso), m.combo)
}

/// Quatro orbes em órbitas inclinadas, cada um com cauda de cometa. Correndo as órbitas deitam, alargam e as caudas
/// esticam para trás (seguem o caminho); no salto elas se abrem; correndo e pulando viram uma hélice logo atrás do
/// corpo; agachado tudo fecha num anel rápido na cintura; na aterrissagem os orbes descem e um anel de luz se abre
/// no chão.
fn magico(q: &mut Quadro) {
    let m = q.m;
    let cauda = if q.intensidade() == 0 { CAUDA_ORBE - 3 } else { CAUDA_ORBE };
    for i in 0..ORBES {
        let p = q.paleta(i as f64 / ORBES as f64);
        let cabeca = orbe(q, i, 0.0);
        q.por(Sprite::Brilho, cabeca, 0.34, p.base, 0.55, 0.3, 0.35);
        q.por(Sprite::Nucleo, cabeca, 0.13, p.claro, 1.0, 1.0, 0.45);
        for k in 1..=cauda {
            let f = k as f64 / (cauda + 1) as f64;
            let pos = orbe(q, i, k as f64 * PASSO_CAUDA / (1.0 + 1.2 * m.correr));
            q.por(Sprite::Brilho, pos, 0.16 * (1.0 - 0.6 * f), misturar(p.claro, p.base, f), 0.95 * (1.0 - 0.6 * f), 0.55, 0.55);
        }
    }
    // Aterrissagem: um anel de luz que se abre rente ao chão (os orbes descem e se abrem junto).
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        let p = q.paleta(0.5);
        for i in 0..ONDA_ORBE {
            let a = i as f64 * TAU / ONDA_ORBE as f64;
            q.por(Sprite::Nucleo, em_volta(0.5 + 0.3 * m.desde_pouso, a, 0.1), 0.07, p.claro, k, 0.9, 0.4);
        }
    }
}

fn magico_emitir(e: &mut Emissor) {
    let m = e.m();
    // Estrelinhas soltas da esfera das órbitas; correndo ficam no mundo, como rastro.
    for k in 0..e.qtd(1.5, 1) {
        let s = 10 + 5 * k as u64;
        let p = e.paleta(e.h(s));
        let raio = 0.75 * lerp(1.0, 0.55, m.agach);
        let y = lerp(1.05, 0.62, m.agach) + (e.h(s + 2) - 0.5) * raio * 1.2 * (1.0 - m.agach);
        let vel = DVec3::new((e.h(s + 3) - 0.5) * 0.02, 0.006, (e.h(s + 4) - 0.5) * 0.02);
        e.soltar(Faisca::nova(Sprite::Estrela, em_volta(raio * 0.95, e.h(s + 1) * TAU, y), vel, 14, [0.06, 0.0], p.claro).calor(0.9).segue((1.0 - m.correr) as f32).pisca(1.2));
    }
    let p = e.paleta(0.0);
    if m.desde_pulo == 0.0 {
        anel_solto(e, 12, Sprite::Estrela, DVec3::new(0.0, 0.9, 0.0), 0.3, 0.08, 0.06, 14, [0.07, 0.0], p.claro, 200, |f| f.calor(1.0).arrasto(0.9));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 10, Sprite::Nucleo, DVec3::new(0.0, 0.08, 0.0), 0.3, 0.12, 0.02, 12, [0.05, 0.01], p.claro, 260, |f| f.calor(0.9).arrasto(0.9).segue(0.0));
    }
}

// --- Corações: um coração que bate nas costas ---------------------------------------------------------------------

const PONTOS_CORACAO: usize = 26;
const CORACOES_POUSO: usize = 10;

/// Escala, centro e inclinação do coração agora (sem o atraso de mola do andar, que só o desenho usa).
fn coracao_forma(m: &Mov) -> (f64, DVec3, f64, f64) {
    let ph = (m.fase / 16.0).fract();
    let batida = (-((ph - 0.05) / 0.05).powi(2)).exp() + 0.6 * (-((ph - 0.25) / 0.05).powi(2)).exp();
    let escala = 0.62 * lerp(1.0, 0.42, m.agach) * (1.0 + 0.12 * batida + 0.3 * m.impulso);
    // Salto: o coração sobe; aterrissagem: afunda com o impacto.
    let centro = DVec3::new(0.0, lerp(1.15, 0.72, m.agach) + 0.15 * m.impulso - 0.35 * m.pouso, 0.0);
    (escala, centro, 0.95 * m.correr * (1.0 - m.combo), batida)
}

/// Ponto `t` (0..2π) da curva do coração, em (x para o lado, y para cima), de -1 a 1.
fn curva_coracao(t: f64) -> (f64, f64) {
    let x = 16.0 * t.sin().powi(3) / 17.0;
    let y = (13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()) / 17.0;
    (x, y)
}

/// Contorno de um coração em pé atrás das costas, batendo em "tum-tum". Andando ele vem atrasado, como numa mola;
/// correndo deita para trás como uma capa e larga corações pelo caminho; no salto bate forte e solta corações;
/// correndo e pulando gira; agachado encolhe e desce, batendo rápido; na aterrissagem, uma roda de corações no chão.
fn coracoes(q: &mut Quadro) {
    let m = q.m;
    let (s, centro, deita, batida) = coracao_forma(&m);
    let mola = q.rastro(3.0) * m.andar * (1.0 - m.correr);
    let centro = centro + no_corpo(q.corpo, 0.0, 0.0, lerp(0.45, 0.32, m.agach)) + mola;
    let giro = m.fase * TAU / 30.0;
    let (sd, cd) = deita.sin_cos();
    for i in 0..PONTOS_CORACAO {
        let p = q.paleta(i as f64 / PONTOS_CORACAO as f64);
        let (x, y) = curva_coracao(i as f64 * TAU / PONTOS_CORACAO as f64);
        let local = no_corpo(q.corpo, x * s, y * s * cd, y * s * sd);
        let off = centro + local.lerp(girar_y(local, giro), m.combo);
        let cor = misturar(p.base, p.claro, 0.5 * batida);
        if i % 2 == 0 {
            q.por(Sprite::Coracao, off, 0.07, cor, 0.95, 0.35 + 0.4 * batida, 0.55);
        } else {
            q.por(Sprite::Brilho, off, 0.05, cor, 0.9, 0.5 + 0.4 * batida, 0.4);
        }
    }
    let p = q.paleta(0.0);
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        for i in 0..CORACOES_POUSO {
            let a = i as f64 * TAU / CORACOES_POUSO as f64;
            q.por(Sprite::Coracao, em_volta(0.35 + 0.17 * m.desde_pouso, a, 0.14), 0.1, p.claro, k, 0.5, 0.5);
        }
    }
}

fn coracoes_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.3);
    let (s, centro, _, _) = coracao_forma(&m);
    let centro = centro + no_corpo(e.corpo(), 0.0, 0.0, lerp(0.38, 0.3, m.agach));
    // Corações que sobem do contorno.
    for k in 0..e.qtd(0.35 * (1.0 - m.correr), 1) {
        let s0 = 10 + 3 * k as u64;
        let (x, y) = curva_coracao(e.h(s0) * TAU);
        let off = centro + no_corpo(e.corpo(), x * s, y * s, 0.0);
        e.soltar(Faisca::nova(Sprite::Coracao, off, DVec3::new(0.0, 0.03, 0.0), 30, [0.07, 0.03], p.claro).calor(0.4).cobre(0.5));
    }
    // Correndo: corações largados pelo caminho.
    for k in 0..e.qtd(1.6 * m.correr * (1.0 - m.combo), 2) {
        let s0 = 30 + 4 * k as u64;
        let (x, y) = curva_coracao(e.h(s0) * TAU);
        let off = centro + no_corpo(e.corpo(), x * s, y * s * 0.4, 0.0) - e.mov * e.h(s0 + 1);
        e.soltar(Faisca::nova(Sprite::Coracao, off, DVec3::new(0.0, 0.008, 0.0), 22, [0.08, 0.02], p.base).calor(0.35).cobre(0.55).segue(0.0));
    }
    // Correndo e pulando: corações atirados para trás.
    for k in 0..e.qtd(2.0 * m.combo, 3) {
        let s0 = 60 + 4 * k as u64;
        let vel = atras(m.dir, 0.06) + DVec3::new((e.h(s0) - 0.5) * 0.04, 0.03, (e.h(s0 + 1) - 0.5) * 0.04);
        e.soltar(Faisca::nova(Sprite::Coracao, centro, vel, 18, [0.09, 0.03], p.claro).calor(0.5).cobre(0.5).segue(0.0));
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 10, Sprite::Coracao, centro, 0.15, 0.06, 0.08, 20, [0.09, 0.03], p.claro, 200, |f| f.calor(0.5).cobre(0.5).grav(0.005));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 6, Sprite::Coracao, DVec3::new(0.0, 0.15, 0.0), 0.3, 0.03, 0.06, 18, [0.08, 0.03], p.claro, 260, |f| f.calor(0.5).cobre(0.5));
    }
}

// --- Asas de anjo ---------------------------------------------------------------------------------------------------

const PRIMARIAS: usize = 5;
const PONTOS_PRIMARIA: usize = 6;
const SECUNDARIAS: usize = 4;
const PONTOS_SECUNDARIA: usize = 4;
/// Pontos da borda de cima: densos, para ler como um contorno contínuo.
const OSSO: usize = 12;
/// Tamanho das asas (a envergadura cheia passava de três larguras do corpo para cada lado).
const ESCALA_ASA: f64 = 0.8;
const PONTOS_ASA: usize = PRIMARIAS * PONTOS_PRIMARIA + SECUNDARIAS * PONTOS_SECUNDARIA + OSSO;

/// Juntas da asa no plano dela (para fora, para cima, a partir do ombro), aberta e dobrada: ombro, cotovelo,
/// pulso, ponta. Aberta, a borda de cima faz um arco que sobe até o pulso e desce um pouco na ponta (o desenho
/// clássico de asa de anjo), sem passar da altura da cabeça.
const JUNTAS_ABERTA: [(f64, f64); 4] = [(0.0, 0.0), (0.32, 0.22), (0.66, 0.36), (1.05, 0.3)];
const JUNTAS_DOBRADA: [(f64, f64); 4] = [(0.0, 0.0), (0.16, -0.05), (0.22, -0.42), (0.18, -0.8)];

/// Pose das asas: batida (gira o plano da asa, radianos), varrida para trás (radianos) e o quanto está dobrada.
#[derive(Clone, Copy)]
struct PoseAsa {
    bate: f64,
    varre: f64,
    dobra: f64,
    /// Envergadura (1 = normal; a aterrissagem estica as asas).
    abre: f64,
}

fn pose_asa(m: &Mov) -> PoseAsa {
    let respira = (m.fase * TAU / 60.0).sin();
    let passo = (m.fase * TAU / 16.0).sin();
    let mut bate = 0.06 + 0.1 * respira;
    // Andando: um pouco baixas e recolhidas, batendo forte no ritmo do passo.
    bate = lerp(bate, -0.3 + 0.3 * passo, m.andar);
    bate = lerp(bate, -0.15 + 0.05 * passo, m.correr);
    let mut varre = lerp(0.2, 0.3, m.andar);
    varre = lerp(varre, 0.55, m.correr);
    // Salto: uma batida forte, de cima para baixo.
    let descida = lerp(0.75, -0.55, suave(4.0, 12.0, m.desde_pulo));
    bate = lerp(bate, descida, (m.impulso * 1.6).min(1.0));
    varre = lerp(varre, 0.2, m.impulso);
    // Correndo e pulando: planando, bem abertas.
    bate = lerp(bate, 0.0, m.combo);
    varre = lerp(varre, 0.1, m.combo);
    // Aterrissagem: abrem de uma vez e vêm para a frente, como quem freia.
    bate = lerp(bate, -0.15, m.pouso);
    varre = lerp(varre, -0.55, m.pouso);
    bate = lerp(bate, -0.3, m.agach);
    varre = lerp(varre, 1.2, m.agach);
    // Recolhidas até 70%: ainda se vê o leque das penas nas costas.
    let dobra = (0.7 * m.agach).max(0.15 * m.andar * (1.0 - m.combo)).clamp(0.0, 1.0);
    PoseAsa { bate, varre, dobra, abre: ESCALA_ASA * (1.0 + 0.7 * m.pouso) }
}

fn junta(k: usize, dobra: f64) -> (f64, f64) {
    let (a, b) = (JUNTAS_ABERTA[k], JUNTAS_DOBRADA[k]);
    (lerp(a.0, b.0, dobra), lerp(a.1, b.1, dobra))
}

/// Ponto (para fora, para cima) do plano da asa no mundo, relativo aos pés.
fn ponto_asa(altura: f64, corpo: [f64; 2], lado: f64, (o, u): (f64, f64), pose: PoseAsa) -> DVec3 {
    let (o, u) = (o * pose.abre, u * ESCALA_ASA);
    let (sb, cb) = pose.bate.sin_cos();
    let (o2, u2) = (o * cb - u * sb, o * sb + u * cb);
    let (sv, cv) = pose.varre.sin_cos();
    // A ponta curva para trás (asa em concha): vista de lado ela ainda tem largura, não vira um risco.
    no_corpo(corpo, lado * (0.1 + o2 * cv), altura * 0.75 + u2, 0.22 + o2 * sv + 0.18 * o * o + 0.35 * (-u).max(0.0))
}

/// Pena `k` (primárias primeiro, depois secundárias): raiz, ângulo no plano da asa e comprimento. As primárias
/// abrem em leque do pulso até a ponta (as de fora mais longas e mais deitadas); as secundárias descem retas do
/// braço, fechando a asa embaixo.
fn pena(k: usize, dobra: f64) -> ((f64, f64), f64, f64) {
    let lerp2 = |a: (f64, f64), b: (f64, f64), t: f64| (lerp(a.0, b.0, t), lerp(a.1, b.1, t));
    if k < PRIMARIAS {
        let f = k as f64 / (PRIMARIAS - 1) as f64;
        let raiz = lerp2(junta(2, dobra), junta(3, dobra), f);
        (raiz, lerp(lerp(-1.72, -0.62, f), -1.57, dobra), lerp(0.62 + 0.24 * f, 0.42, dobra))
    } else {
        let f = (k - PRIMARIAS) as f64 / (SECUNDARIAS - 1) as f64;
        let raiz = lerp2((0.1, 0.06), junta(2, dobra), f);
        (raiz, -1.66 + 0.06 * f, lerp(0.5 + 0.12 * f, 0.4, dobra))
    }
}

/// Um par de asas de luz nas costas: borda de cima em arco, penas longas abrindo em leque na ponta e penas retas
/// fechando embaixo. Paradas respiram devagar; andando batem no ritmo do passo; correndo varrem para trás e soltam
/// penas; no salto dão uma batida forte; correndo e pulando planam abertas com rastro de luz nas pontas; agachado
/// se fecham nas costas; na aterrissagem abrem de uma vez.
fn asas(q: &mut Quadro) {
    let m = q.m;
    let pose = pose_asa(&m);
    let altura = m.altura();
    let p = q.paleta(0.0);
    for lado in [1.0, -1.0] {
        for k in 0..PRIMARIAS + SECUNDARIAS {
            let ((ro, ru), ang, comp) = pena(k, pose.dobra);
            let (da, db) = (ang.cos(), ang.sin());
            let primaria = k < PRIMARIAS;
            let pontos = if primaria { PONTOS_PRIMARIA } else { PONTOS_SECUNDARIA };
            for j in 0..pontos {
                let f = (j + 1) as f64 / pontos as f64;
                let off = ponto_asa(altura, q.corpo, lado, (ro + da * comp * f, ru + db * comp * f), pose);
                let ponta = j + 1 == pontos;
                let sprite = if ponta { Sprite::Nucleo } else { Sprite::Brilho };
                let tam = if ponta { 0.055 } else { 0.075 - 0.008 * j as f64 };
                q.por(sprite, off, tam, misturar(p.branco, p.base, f), 0.95 - 0.1 * f, 0.4 + 0.4 * f, 0.65);
            }
        }
        // O osso da asa: a borda de cima, a parte mais clara.
        for i in 0..OSSO {
            let s = i as f64 / (OSSO - 1) as f64 * 3.0;
            let (a, b) = (junta(s.floor().min(2.0) as usize, pose.dobra), junta((s.floor() as usize + 1).min(3), pose.dobra));
            let f = s - s.floor().min(2.0);
            let off = ponto_asa(altura, q.corpo, lado, (lerp(a.0, b.0, f), lerp(a.1, b.1, f)), pose);
            q.por(Sprite::Nucleo, off, 0.06, p.branco, 1.0, 0.9, 0.5);
        }
    }
}

/// Uma pena sorteada das asas.
fn pena_sorteada(e: &Emissor, sal: u64) -> DVec3 {
    let m = e.m();
    let pose = pose_asa(&m);
    let k = (e.h(sal) * (PRIMARIAS + SECUNDARIAS) as f64) as usize % (PRIMARIAS + SECUNDARIAS);
    let lado = if e.h(sal + 1) < 0.5 { 1.0 } else { -1.0 };
    let ((ro, ru), ang, comp) = pena(k, pose.dobra);
    let s = 0.5 + 0.5 * e.h(sal + 2);
    ponto_asa(m.altura(), e.corpo(), lado, (ro + ang.cos() * comp * s, ru + ang.sin() * comp * s), pose)
}

fn asas_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.0);
    // Penas que se soltam e caem balançando; correndo, mais e para trás.
    for k in 0..e.qtd(0.1 + 0.5 * m.correr * (1.0 - m.combo), 1) {
        let s = 10 + 4 * k as u64;
        let off = pena_sorteada(e, s);
        let vel = DVec3::new((e.h(s + 3) - 0.5) * 0.01, -0.014, (e.h(s + 3) - 0.5) * 0.01);
        e.soltar(Faisca::nova(Sprite::Pena, off, vel, 20, [0.12, 0.09], p.branco).calor(0.3).cobre(0.6).segue(0.0).pisca(0.4));
    }
    // Correndo e pulando: rastro de luz nas pontas das asas.
    if m.combo > 0.25 {
        let pose = pose_asa(&m);
        for lado in [1.0, -1.0] {
            let off = ponto_asa(m.altura(), e.corpo(), lado, junta(3, pose.dobra), pose);
            for j in 0..e.qtd(0.5 * m.combo, if lado > 0.0 { 2 } else { 3 }) {
                let o = off - e.mov * (j as f64 * 0.5);
                e.soltar(Faisca::nova(Sprite::Nucleo, o, DVec3::ZERO, 10, [0.07, 0.01], p.claro).calor(0.9).cobre(0.2).segue(0.0));
            }
        }
    }
    if m.desde_pulo == 0.0 {
        for k in 0..5u64 {
            let off = pena_sorteada(e, 200 + 3 * k);
            let vel = DVec3::new((e.h(220 + k) - 0.5) * 0.08, -0.06, (e.h(230 + k) - 0.5) * 0.08);
            e.soltar(Faisca::nova(Sprite::Pena, off, vel, 24, [0.12, 0.09], p.branco).calor(0.4).cobre(0.6).arrasto(0.9).segue(0.0));
        }
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 6, Sprite::Pena, DVec3::new(0.0, 0.15, 0.0), 1.1, 0.14, 0.03, 22, [0.12, 0.09], p.branco, 260, |f| f.calor(0.4).cobre(0.6).arrasto(0.9).segue(0.0));
    }
}

// --- Círculo arcano: selo no chão ---------------------------------------------------------------------------------

/// Pontos dos anéis: o espaçamento fica menor que o sprite, e o anel lê como linha contínua.
const ARCO_FORA: usize = 36;
const ARCO_RUNAS: usize = 6;
const ARCO_DENTRO: usize = 20;
const ARCO_LADO: usize = 5;
const ARCO_CHOQUE: usize = 16;

/// Escala do selo agora.
fn selo_escala(m: &Mov) -> f64 {
    lerp(1.0, 0.55, m.agach) * lerp(1.0, 0.62, m.correr * (1.0 - m.combo)) * (1.0 + 0.35 * m.pouso) * (1.0 - 0.5 * m.impulso)
}

/// Selo mágico no chão: anel de fora, runas, anel de dentro e hexagrama girando em sentidos trocados. Andando o
/// selo vem atrasado; correndo encolhe e carimba runas no caminho; no ar o miolo sobe e vira um cilindro de luz;
/// correndo e pulando o selo fica de pé atrás de você, como um portal; agachado fecha e gira rápido, aceso; na
/// aterrissagem, uma onda de luz se abre no chão.
fn circulo(q: &mut Quadro) {
    let m = q.m;
    let s = selo_escala(&m);
    let giro = m.fase * TAU / 240.0;
    let pulso = 0.5 + 0.5 * (q.t * 0.15).sin();
    let atraso = q.rastro(5.0) * 0.65 * m.andar * (1.0 - m.correr);
    // Ponto do selo: (x, z) no plano do chão a `y` acima dele; o combo põe o plano de pé atrás do corpo.
    let portal = q.rastro(2.0) + atras(m.dir, 0.3) + DVec3::Y * 1.0;
    let l = direita(m.dir);
    let m_combo = m.combo;
    let no_selo = |x: f64, z: f64, y: f64| -> DVec3 {
        let chao = atraso + DVec3::new(x, y, z);
        let em_pe = portal + DVec3::new(l[0] * x, z, l[1] * x);
        chao.lerp(em_pe, m_combo)
    };
    let p = q.paleta(0.0);
    let miolo_y = 0.07 + 1.3 * m.ar.max(m.impulso) * (1.0 - m.combo) + 0.3 * m.agach + 0.2 * m.andar * (1.0 - m.correr);
    for i in 0..ARCO_FORA {
        let a = giro + i as f64 * TAU / ARCO_FORA as f64;
        let pc = q.paleta(i as f64 / ARCO_FORA as f64);
        q.por(Sprite::Brilho, no_selo(a.cos() * s, a.sin() * s, 0.07), 0.065, pc.base, 0.9, 0.5, 0.35);
    }
    for i in 0..ARCO_RUNAS {
        let a = -1.5 * giro + i as f64 * TAU / ARCO_RUNAS as f64;
        let sprite = if i % 2 == 0 { Sprite::RunaA } else { Sprite::RunaB };
        q.por(sprite, no_selo(a.cos() * 0.8 * s, a.sin() * 0.8 * s, 0.11), 0.11, p.claro, 0.6 + 0.4 * pulso, 0.7, 0.4);
    }
    for i in 0..ARCO_DENTRO {
        let a = -2.0 * giro + i as f64 * TAU / ARCO_DENTRO as f64;
        q.por(Sprite::Brilho, no_selo(a.cos() * 0.52 * s, a.sin() * 0.52 * s, miolo_y), 0.045, p.claro, 0.9, 0.6, 0.3);
    }
    // Hexagrama: dois triângulos inscritos no anel de dentro, um girado 60° do outro.
    let aceso = 0.5 + 0.5 * m.agach;
    for tri in 0..2 {
        for lado in 0..3 {
            let a0 = 2.0 * giro + tri as f64 * PI / 3.0 + lado as f64 * TAU / 3.0;
            let a1 = a0 + TAU / 3.0;
            for k in 0..ARCO_LADO {
                let f = k as f64 / ARCO_LADO as f64;
                let (x, z) = (lerp(a0.cos(), a1.cos(), f) * 0.52 * s, lerp(a0.sin(), a1.sin(), f) * 0.52 * s);
                q.por(Sprite::Nucleo, no_selo(x, z, miolo_y), 0.04, p.base, 0.85, aceso, 0.3);
            }
        }
    }
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        for i in 0..ARCO_CHOQUE {
            let a = i as f64 * TAU / ARCO_CHOQUE as f64;
            q.por(Sprite::Brilho, em_volta(s + 0.38 * m.desde_pouso, a, 0.08), 0.08, p.claro, k, 0.7, 0.3);
        }
    }
}

fn circulo_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.0);
    let s = selo_escala(&m);
    // Luzinhas subindo da borda; agachado sobem rápido de perto (carregando).
    for k in 0..e.qtd(0.8 * (1.0 - m.combo), 1) {
        let s0 = 10 + 3 * k as u64;
        let raio = lerp(s, 0.45, m.agach);
        let vel = DVec3::new(0.0, lerp(0.05, 0.09, m.agach), 0.0);
        e.soltar(Faisca::nova(Sprite::Nucleo, em_volta(raio, e.h(s0) * TAU, 0.1), vel, 18, [0.035, 0.01], p.claro).calor(0.9).cobre(0.1).pisca(1.0));
    }
    // Correndo: carimbos de runa no caminho.
    if m.correr > 0.4 && m.combo < 0.5 && e.tick() % 6 == 0 {
        let giro = -1.5 * m.fase * TAU / 240.0;
        for i in 0..ARCO_RUNAS {
            let a = giro + i as f64 * TAU / ARCO_RUNAS as f64;
            let sprite = if i % 2 == 0 { Sprite::RunaA } else { Sprite::RunaB };
            e.soltar(Faisca::nova(sprite, em_volta(0.8 * s, a, 0.11), DVec3::ZERO, 18, [0.11, 0.07], p.claro).calor(0.7).cobre(0.4).segue(0.0));
        }
    }
    // Correndo e pulando: faíscas saindo do portal.
    for k in 0..e.qtd(1.0 * m.combo, 3) {
        let s0 = 60 + 4 * k as u64;
        let l = direita(m.dir);
        let a = e.h(s0) * TAU;
        let off = e.rastro(2.0) + atras(m.dir, 0.3) + DVec3::new(l[0] * a.cos() * s, 1.0 + a.sin() * s, l[1] * a.cos() * s);
        e.soltar(Faisca::nova(Sprite::Estrela, off, atras(m.dir, 0.03), 12, [0.06, 0.0], p.claro).calor(1.0).segue(0.0));
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 8, Sprite::Nucleo, DVec3::new(0.0, 0.1, 0.0), 0.3, 0.0, 0.25, 10, [0.06, 0.02], p.claro, 200, |f| f.calor(1.0).arrasto(0.92));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 6, Sprite::RunaA, DVec3::new(0.0, 0.12, 0.0), 0.6, 0.12, 0.0, 14, [0.11, 0.06], p.claro, 260, |f| f.calor(0.7).cobre(0.4).arrasto(0.9).segue(0.0));
    }
}

// --- Tornado ----------------------------------------------------------------------------------------------------------

/// Anéis do funil (o de baixo com `PONTOS_ANEL_FUNIL` pontos, cada um acima com `MAIS_POR_ANEL` a mais): o
/// espaçamento fica perto do tamanho do sprite, e cada anel lê como linha.
const ANEIS_FUNIL: usize = 5;
const PONTOS_ANEL_FUNIL: usize = 10;
const MAIS_POR_ANEL: usize = 4;
const FAIXAS: usize = 2;
const PONTOS_FAIXA: usize = 8;
/// Anel de poeira da aterrissagem.
const POEIRA_POUSO: usize = 12;

/// Funil de vento: anéis empilhados que alargam até a altura dos ombros, girando cada um num ritmo, ligados por
/// duas faixas em espiral. Andando ele deita para trás, correndo deita mais e deixa poeira no caminho; no salto estica e afina, com
/// um jato por baixo; correndo e pulando vira uma broca quase deitada atrás de você; agachado achata num
/// redemoinho nos pés; na aterrissagem achata e abre, com um anel de poeira.
fn tornado(q: &mut Quadro) {
    let m = q.m;
    let alto = (lerp(1.6, 0.55, m.agach) + 1.1 * m.impulso) * (1.0 - 0.45 * m.pouso);
    // Agachado ele fecha num redemoinho estreito nos pés.
    let largo = lerp(1.0, 0.7, m.agach) * (1.0 - 0.6 * m.impulso) * (1.0 + 0.6 * m.pouso) * (1.0 + 0.35 * m.andar * (1.0 - m.correr));
    let deita = 1.0 * m.andar + 0.3 * m.correr + 0.5 * m.combo;
    let giro = m.fase * TAU / 22.0;
    let ponto = |f: f64, a: f64| -> DVec3 {
        let y = f * alto * (1.0 - 0.2 * m.combo) - 0.9 * m.ar * (1.0 - f) * (1.0 - m.combo);
        // Largo em cima (passa bem do corpo dos dois lados): a silhueta em V do funil.
        em_volta((0.16 + 1.0 * f.powf(1.4)) * largo, a, y) + atras(m.dir, deita * f * alto * 0.6)
    };
    // Anéis empilhados, cada vez mais largos e mais lentos para cima: a silhueta de funil.
    for i in 0..ANEIS_FUNIL {
        let f = (i as f64 + 0.5) / ANEIS_FUNIL as f64;
        let n = PONTOS_ANEL_FUNIL + MAIS_POR_ANEL * i;
        let p = q.paleta(f);
        let rot = giro * (1.5 - 0.2 * i as f64);
        for j in 0..n {
            let off = ponto(f, rot + j as f64 * TAU / n as f64);
            if j % 4 == 0 {
                q.por(Sprite::Nucleo, off, 0.06, p.branco, 0.95, 0.9, 0.45);
            } else {
                q.por(Sprite::Brilho, off, 0.095, misturar(p.claro, p.base, f), 0.8, 0.5, 0.5);
            }
        }
    }
    // Duas faixas em espiral ligando os anéis (o vento subindo).
    for b in 0..FAIXAS {
        let p = q.paleta(0.5 + b as f64 * 0.25);
        for j in 0..PONTOS_FAIXA {
            let f = (j as f64 + 0.5) / PONTOS_FAIXA as f64;
            let off = ponto(f, giro * 1.2 + b as f64 * PI + f * TAU * 0.9);
            q.por(Sprite::Brilho, off, 0.055, p.claro, 0.8, 0.6, 0.45);
        }
    }
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        let p = q.paleta(0.0);
        for i in 0..POEIRA_POUSO {
            let a = i as f64 * TAU / POEIRA_POUSO as f64;
            q.por(Sprite::Brilho, em_volta(0.4 + 0.2 * m.desde_pouso, a, 0.1), 0.08, p.claro, k, 0.6, 0.45);
        }
    }
}

fn tornado_emitir(e: &mut Emissor) {
    let m = e.m();
    // Detritos subindo em espiral (agachado: rentes ao chão, girando para fora).
    for k in 0..e.qtd(0.8 * (1.0 - 0.5 * m.correr), 1) {
        let s = 10 + 5 * k as u64;
        let p = e.paleta(e.h(s + 4));
        let a = e.h(s) * TAU;
        let sobe = lerp(0.07, 0.008, m.agach);
        let fora = lerp(0.012, 0.025, m.agach);
        let vel = DVec3::new(a.cos() * fora, sobe, a.sin() * fora) + atras(m.dir, 0.03 * m.andar);
        let pos = em_volta(0.2, a, 0.1 + 0.2 * e.h(s + 2));
        let f = if e.h(s + 1) < 0.3 {
            Faisca::nova(Sprite::Fumaca, pos, vel, 16, [0.05, 0.1], tom(p.base, 0.95, 0.5)).alfa(0.4).calor(0.1).cobre(0.3)
        } else {
            Faisca::nova(Sprite::Nucleo, pos, vel, 16, [0.04, 0.012], p.claro).calor(0.8)
        };
        e.soltar(f.gira(lerp(0.28, 0.35, m.agach) as f32));
    }
    let p = e.paleta(0.0);
    // Correndo: poeira que fica no caminho.
    for k in 0..e.qtd(0.6 * m.correr * (1.0 - m.combo), 2) {
        let s = 40 + 4 * k as u64;
        let off = DVec3::new((e.h(s) - 0.5) * 0.4, 0.1, (e.h(s + 1) - 0.5) * 0.4) - e.mov * e.h(s + 2);
        e.soltar(Faisca::nova(Sprite::Fumaca, off, DVec3::new(0.0, 0.01, 0.0), 14, [0.1, 0.2], tom(p.base, 0.9, 0.45)).alfa(0.45).calor(0.05).cobre(0.4).segue(0.0));
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 6, Sprite::Nucleo, DVec3::new(0.0, 0.1, 0.0), 0.25, 0.02, 0.22, 14, [0.05, 0.015], p.claro, 200, |f| f.calor(0.9).gira(0.3).arrasto(0.92));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 6, Sprite::Fumaca, DVec3::new(0.0, 0.1, 0.0), 0.3, 0.12, 0.02, 16, [0.1, 0.2], tom(p.base, 0.95, 0.5), 260, |f| f.alfa(0.55).cobre(0.4).arrasto(0.9).segue(0.0));
    }
}

// --- Cristais: constelação girando ---------------------------------------------------------------------------------

const CRISTAIS: usize = 5;
const FIO: usize = 3;

/// Centro do cristal `i`: órbita em constelação, que se mistura com a corrente atrás do corpo (correndo), a hélice
/// (combo), a coroa aberta (salto) e os espinhos no chão (agachado).
fn cristal(q: &Quadro, i: usize) -> DVec3 {
    let m = &q.m;
    let fi = i as f64;
    let a = m.fase * TAU / 130.0 + fi * TAU / CRISTAIS as f64;
    let y = 1.0 + 0.08 * (q.t * 0.1 + fi * 1.3).sin() + 0.18 * (a - m.fase * TAU / 400.0).sin();
    let mut p = em_volta(0.8, a, y) + q.rastro(2.0 + fi) * m.andar * (1.0 - m.correr);
    let l = direita(m.dir);
    let sinal = if i % 2 == 0 { 1.0 } else { -1.0 };
    let corrente = q.rastro(3.0 + 3.0 * fi) + DVec3::new(l[0] * 0.25 * sinal, 1.05 + 0.1 * (q.t * 0.2 + fi).sin(), l[1] * 0.25 * sinal);
    p = p.lerp(corrente, m.correr * (1.0 - m.combo));
    let helice = em_volta(0.65, m.fase * TAU / 22.0 + fi * TAU / CRISTAIS as f64, 0.35 + 0.28 * fi);
    p = p.lerp(helice, m.combo);
    let coroa = em_volta(1.1, a, 1.6);
    p = p.lerp(coroa, (m.impulso * 1.8).min(1.0) * (1.0 - m.combo));
    let espinho = em_volta(0.55, a * 0.3 + fi * TAU / CRISTAIS as f64, 0.2);
    p = p.lerp(espinho, m.agach);
    // Aterrissagem: os cristais batem no chão e são jogados para fora.
    let chao = DVec3::new(p.x, 0.25, p.z);
    p.lerp(chao, m.pouso) + em_volta(0.6 * m.pouso, a, 0.0)
}

/// Cinco cristais facetados em constelação (ligados por fios de luz), girando e brilhando. Andando ficam em V atrás;
/// correndo viram uma corrente que segue o caminho; no salto se abrem numa coroa; correndo e pulando giram em
/// hélice; agachado descem e viram espinhos em volta dos pés; na aterrissagem são jogados para fora e soltam lascas.
fn cristais(q: &mut Quadro) {
    let m = q.m;
    let mut centros = [DVec3::ZERO; CRISTAIS];
    for (i, c) in centros.iter_mut().enumerate() {
        *c = cristal(q, i);
    }
    for (i, &c) in centros.iter().enumerate() {
        let p = q.paleta(i as f64 / CRISTAIS as f64);
        let tam = lerp(0.17, 0.22, m.agach);
        q.por(Sprite::Brilho, c, 0.3, p.base, 0.35, 0.1, 0.15);
        q.por(Sprite::Cristal, c, tam, misturar(p.base, p.claro, 0.3), 0.95, 0.55, 0.6);
        let brilho = ((q.t * 0.3 + i as f64 * 2.2).sin().max(0.0)).powi(6);
        q.por(Sprite::Estrela, c + DVec3::new(0.03, tam * 0.5, 0.0), 0.1, p.branco, brilho, 1.0, 0.0);
    }
    // Fios da constelação, só na órbita.
    let fio = (1.0 - m.correr) * (1.0 - m.combo) * (1.0 - m.agach) * (1.0 - m.impulso);
    if fio > 0.02 {
        let p = q.paleta(0.5);
        for i in 0..CRISTAIS {
            let (a, b) = (centros[i], centros[(i + 1) % CRISTAIS]);
            for k in 1..=FIO {
                let f = k as f64 / (FIO + 1) as f64;
                q.por(Sprite::Brilho, a.lerp(b, f), 0.035, p.claro, 0.55 * fio, 0.7, 0.0);
            }
        }
    }
}

fn cristais_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.0);
    for k in 0..e.qtd(0.6, 1) {
        let s = 10 + 4 * k as u64;
        let off = em_volta(0.8, e.h(s) * TAU, 0.9 + 0.3 * e.h(s + 1));
        e.soltar(Faisca::nova(Sprite::Estrela, off, DVec3::new(0.0, 0.01, 0.0), 10, [0.05, 0.0], p.branco).calor(1.0).pisca(1.5));
    }
    // Correndo: lascas que ficam no caminho.
    for k in 0..e.qtd(2.2 * m.correr * (1.0 - m.combo), 2) {
        let s = 30 + 4 * k as u64;
        let off = DVec3::new((e.h(s) - 0.5) * 0.5, 0.8 + 0.5 * e.h(s + 1), (e.h(s + 2) - 0.5) * 0.5) - e.mov * e.h(s + 3);
        e.soltar(Faisca::nova(Sprite::Cristal, off, DVec3::new(0.0, -0.005, 0.0), 16, [0.09, 0.03], p.claro).calor(0.6).cobre(0.6).segue(0.0).roda((e.h(s + 1) - 0.5) as f32, 0.0));
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 8, Sprite::Estrela, DVec3::new(0.0, 1.0, 0.0), 0.6, 0.04, 0.1, 14, [0.07, 0.0], p.branco, 200, |f| f.calor(1.0).arrasto(0.9));
    }
    if m.desde_pouso == 0.0 {
        anel_solto(e, 12, Sprite::Cristal, DVec3::new(0.0, 0.15, 0.0), 0.4, 0.14, 0.08, 16, [0.06, 0.03], p.claro, 260, |f| f.calor(0.6).cobre(0.5).grav(0.01).arrasto(0.93).segue(0.0));
    }
}

// --- Raios: eletricidade estalando ---------------------------------------------------------------------------------

/// Descargas (raios do quadril ao chão) e pontos de cada uma.
const DESCARGAS: usize = 3;
const PONTOS_DESCARGA: usize = 12;
const ARCOS: usize = 2;
/// Pontos por arco: o espaçamento fica menor que o sprite, e o arco lê como linha (não como pó).
const PONTOS_ARCO: usize = 10;
const RASTRO_RAIO: usize = 8;
const RAIO_PULO: usize = 8;
const RAIO_POUSO: usize = 18;

/// Halos de um raio de `n` pontos (um a cada três, para o raio brilhar em volta).
const fn halos(n: usize) -> usize {
    (n + 1) / 3
}
const CHOQUE_RAIO: usize = 8;
/// Ticks entre os relâmpagos de ambiente.
const RELAMPAGO: u64 = 60;

/// Zigue-zague de `n` pontos de `a` a `b` (pontas fixas), tremendo a cada tick, com um halo a cada três pontos.
#[allow(clippy::too_many_arguments)]
fn raio(q: &mut Quadro, a: DVec3, b: DVec3, n: usize, desvio: f64, tam: f64, cor: [f32; 3], alfa: f64, sal: u64) {
    let halo = tom(cor, 0.9, 1.4);
    let tick = q.aura.tick;
    let d = (b - a).normalize_or_zero();
    let lado = if d.y.abs() > 0.9 { DVec3::X } else { d.cross(DVec3::Y).normalize_or_zero() };
    let cima = d.cross(lado);
    for k in 0..n {
        let f = k as f64 / (n - 1) as f64;
        let pontas = k == 0 || k + 1 == n;
        let j = if pontas { DVec3::ZERO } else { lado * (hash01(tick, sal + 2 * k as u64) - 0.5) * 2.0 * desvio + cima * (hash01(tick, sal + 2 * k as u64 + 1) - 0.5) * 2.0 * desvio };
        let p = a.lerp(b, f) + j;
        q.por(Sprite::Nucleo, p, tam, cor, alfa, 1.0, 0.45);
        if k % 3 == 1 {
            q.por(Sprite::Brilho, p, tam * 2.4, halo, 0.4 * alfa, 0.25, 0.25);
        }
    }
}

/// Arcos elétricos estalando entre pontos do corpo, e estática nos pés. Andando os arcos esticam para trás;
/// correndo, um raio corre pelo chão atrás de você; no salto, um raio liga o chão aos pés; correndo e pulando, os
/// arcos ligam o corpo ao caminho; agachado tudo se fecha numa bola elétrica nas pernas; na aterrissagem cai um raio
/// do céu do seu lado.
fn raios(q: &mut Quadro) {
    let m = q.m;
    let p = q.paleta(0.0);
    // Descargas: raios em zigue-zague caindo do quadril até o chão em volta do corpo, trocando de lugar a cada 3
    // ticks. Andando caem atrás; agachado ficam curtas e coladas às pernas; no salto descem até onde você saiu.
    let semente_d = q.aura.tick / 3;
    for i in 0..DESCARGAS {
        let s = 500 + 50 * i as u64;
        let a0 = hash01(semente_d, s) * TAU;
        let topo = em_volta(lerp(0.75, 0.5, m.agach), a0, lerp(1.25, 0.65, m.agach));
        let chao = em_volta(lerp(1.0, 0.55, m.agach), a0 + 0.5 * (hash01(semente_d, s + 1) - 0.5), 0.02);
        let chao = chao.lerp(q.rastro(3.0 + i as f64) + chao, 0.8 * m.andar * (1.0 - m.combo));
        let chao = chao.lerp(q.rastro(m.desde_pulo.min(12.0)) + DVec3::Y * 0.02, (m.impulso * 1.3).min(1.0) * (1.0 - m.combo));
        raio(q, topo, chao, PONTOS_DESCARGA, lerp(0.16, 0.1, m.agach), 0.07, p.claro, 1.0, 2500 + s);
    }
    let r = lerp(0.42, 0.36, m.agach);
    let (y0, y1) = (lerp(0.15, 0.05, m.agach), lerp(0.9, 0.6, m.agach));
    // Arcos curtos subindo pelas pernas; mudam de lugar a cada 2 ticks.
    let semente = q.aura.tick / 2;
    for i in 0..ARCOS {
        let s = 100 * i as u64;
        let a0 = hash01(semente, s) * TAU;
        // Arcos curtos e densos: pulam um pedaço da volta e no máximo 0,3 bloco na altura.
        let ya = lerp(y0, y1, hash01(semente, s + 1));
        let a = em_volta(r, a0, ya);
        let fim = em_volta(r, a0 + 0.7 + 0.6 * hash01(semente, s + 2), (ya + (hash01(semente, s + 3) - 0.5) * 0.9).clamp(y0, y1));
        let atrasado = q.rastro(4.0 + 2.0 * i as f64) + DVec3::Y * lerp(0.3, 1.0, hash01(semente, s + 4));
        let b = fim.lerp(atrasado, (0.55 * m.andar + 0.3 * m.correr).max(m.combo) * 0.85);
        // Salto: os arcos descem até o ponto do chão de onde você saiu (o raio que te lança).
        let b = b.lerp(q.rastro(m.desde_pulo.min(12.0)) + DVec3::Y * 0.05, (m.impulso * 1.3).min(1.0) * (1.0 - m.combo));
        raio(q, a, b, PONTOS_ARCO, lerp(0.07, 0.05, m.agach), 0.06, p.claro, 1.0, 1000 + s);
    }
    let rastro_eletrico = m.correr.max(0.45 * m.andar);
    if rastro_eletrico > 0.05 {
        for k in 0..RASTRO_RAIO {
            let f = (k + 1) as f64 / RASTRO_RAIO as f64;
            let j = (hash01(q.aura.tick, 400 + k as u64) - 0.5) * 0.25;
            let l = direita(m.dir);
            let off = q.rastro(1.5 * (k + 1) as f64) + DVec3::new(l[0] * j, 0.08 + 0.05 * hash01(q.aura.tick, 450 + k as u64), l[1] * j);
            q.por(Sprite::Nucleo, off, 0.05, p.claro, rastro_eletrico * (1.0 - 0.8 * f), 1.0, 0.45);
        }
    }
    if m.desde_pulo < 8.0 && m.impulso > 0.05 {
        let chao = q.rastro(m.desde_pulo);
        raio(q, chao, DVec3::ZERO, RAIO_PULO, 0.1, 0.055, p.claro, m.impulso, 2000);
    }
    // Raio do céu: na aterrissagem (do lado direito) e, de tempos em tempos, um relâmpago de um lado ou do outro.
    let ciclo = q.aura.tick % RELAMPAGO;
    let ambiente = if ciclo < 4 { 1.0 - ciclo as f64 / 4.0 } else { 0.0 };
    let pouso = onda(m.desde_pouso, POUSO_ONDA * 0.6);
    let k = pouso.max(ambiente);
    if k > 0.0 {
        // Cada raio com o próprio relógio: o da aterrissagem conta desde o pouso, o de ambiente desde o ciclo.
        let desde = if pouso >= ambiente { m.desde_pouso } else { ciclo as f64 + q.parcial };
        let lado = if pouso >= ambiente || (q.aura.tick / RELAMPAGO) % 2 == 0 { 1.15 } else { -1.15 };
        let alvo = no_corpo(q.corpo, lado, 0.05, 0.25);
        raio(q, alvo + DVec3::Y * 2.0, alvo, RAIO_POUSO, 0.2, 0.11, p.branco, k, 3000 + q.aura.tick / RELAMPAGO);
        for i in 0..CHOQUE_RAIO {
            let a = i as f64 * TAU / CHOQUE_RAIO as f64;
            q.por(Sprite::Brilho, alvo + em_volta(0.2 + 0.2 * desde, a, 0.0), 0.06, p.claro, k, 0.8, 0.2);
        }
    }
}

fn raios_emitir(e: &mut Emissor) {
    let m = e.m();
    let p = e.paleta(0.0);
    for k in 0..e.qtd(0.9, 1) {
        let s = 10 + 6 * k as u64;
        let r = lerp(0.62, 0.4, m.agach);
        let off = em_volta(r, e.h(s) * TAU, lerp(0.15, lerp(1.35, 0.6, m.agach), e.h(s + 1)));
        let vel = DVec3::new((e.h(s + 2) - 0.5) * 0.08, 0.02 + 0.03 * e.h(s + 3), (e.h(s + 4) - 0.5) * 0.08);
        e.soltar(Faisca::nova(Sprite::Nucleo, off, vel, 8, [0.03, 0.005], p.branco).calor(1.0).cobre(0.1).grav(0.012).segue((1.0 - m.andar) as f32));
    }
    if m.desde_pouso == 0.0 {
        let alvo = no_corpo(e.corpo(), 1.15, 0.1, 0.25);
        anel_solto(e, 8, Sprite::Nucleo, alvo, 0.1, 0.14, 0.1, 12, [0.04, 0.005], p.branco, 260, |f| f.calor(1.0).grav(0.015).arrasto(0.92).segue(0.0));
    }
    if m.desde_pulo == 0.0 {
        anel_solto(e, 6, Sprite::Nucleo, DVec3::new(0.0, 0.05, 0.0), 0.15, 0.1, 0.05, 10, [0.04, 0.005], p.branco, 200, |f| f.calor(1.0).grav(0.01).segue(0.0));
    }
}

// --- Pétalas de cerejeira ----------------------------------------------------------------------------------------------

const FLOR: usize = 5;

/// Uma flor de cinco pétalas aberta no chão e pétalas girando e caindo em volta. Andando a brisa leva as pétalas
/// para trás; correndo, viram uma corrente atrás de você; no salto sobem num chafariz; correndo e pulando giram em
/// hélice em volta do corpo; agachado a flor fecha num botão e as pétalas se juntam; na aterrissagem, um respingo.
fn petalas(q: &mut Quadro) {
    let m = q.m;
    let p = q.paleta(0.0);
    let giro = m.fase * TAU / 500.0;
    for i in 0..FLOR {
        let a = giro + i as f64 * TAU / FLOR as f64;
        let raio = lerp(0.34, 0.14, m.agach);
        let y = lerp(0.18, 0.32, m.agach);
        q.por_girado(Sprite::Petala, em_volta(raio, a, y), lerp(0.18, 0.15, m.agach), misturar(p.base, p.claro, 0.3), 0.95, 0.3, 0.6, i as f64 * TAU / FLOR as f64);
    }
    q.por(Sprite::Brilho, DVec3::Y * 0.08, 0.28, p.claro, 0.3, 0.4, 0.0);
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        for i in 0..CHOQUE {
            let a = i as f64 * TAU / CHOQUE as f64;
            q.por(Sprite::Petala, em_volta(0.6 + 0.35 * m.desde_pouso, a, 0.1), 0.1, p.claro, k, 0.3, 0.5);
        }
    }
}

fn petalas_emitir(e: &mut Emissor) {
    let m = e.m();
    let solta = |e: &mut Emissor, off: DVec3, vel: DVec3, vida: u16, segue: f64, gira: f64, sal: u64| {
        let p = e.paleta(e.h(sal));
        let cor = misturar(p.base, p.claro, e.h(sal + 1));
        let tam = (0.065 + 0.03 * e.h(sal + 2)) as f32;
        let roda = (e.h(sal + 3) * TAU) as f32;
        let vroda = ((e.h(sal + 4) - 0.5) * 0.35) as f32;
        e.soltar(Faisca::nova(Sprite::Petala, off, vel, vida, [tam, tam * 0.8], cor).calor(0.3).cobre(0.65).segue(segue as f32).gira(gira as f32).roda(roda, vroda));
    };
    // Parado: caem girando devagar em volta; andando, a brisa leva para trás; agachado, se juntam rente às pernas.
    let calmo = (1.0 - m.correr) * (1.0 - m.combo);
    for k in 0..e.qtd(1.6 * calmo, 1) {
        let s = 10 + 6 * k as u64;
        let raio = lerp(0.8 + 0.35 * e.h(s + 1), 0.45 + 0.15 * e.h(s + 1), m.agach);
        let y = lerp(1.35 + 0.4 * e.h(s + 2), 0.9, m.agach);
        let vel = DVec3::new(0.0, lerp(-0.028, -0.02, m.agach), 0.0) + atras(m.dir, 0.035 * m.andar);
        solta(e, em_volta(raio, e.h(s) * TAU, y), vel, 40, 1.0, lerp(0.03, 0.08, m.agach) * (1.0 - m.andar), s + 3);
    }
    // Correndo: corrente de pétalas saindo das costas.
    for k in 0..e.qtd(2.4 * m.correr * (1.0 - m.combo), 2) {
        let s = 40 + 6 * k as u64;
        let l = direita(m.dir);
        let off = DVec3::new(l[0] * (e.h(s) - 0.5) * 0.6, 0.8 + 0.8 * e.h(s + 1), l[1] * (e.h(s) - 0.5) * 0.6) - e.mov * e.h(s + 2);
        let vel = atras(m.dir, 0.05) + DVec3::new(0.0, (e.h(s + 3) - 0.5) * 0.03, 0.0);
        solta(e, off, vel, 26, 0.2, 0.0, s + 4);
    }
    // Correndo e pulando: hélice em volta do corpo.
    for k in 0..e.qtd(3.0 * m.combo, 3) {
        let s = 70 + 6 * k as u64;
        let a = m.fase * TAU / 15.0 + k as f64 * PI;
        solta(e, em_volta(0.55, a, 0.4 + 1.0 * e.h(s)), atras(m.dir, 0.03), 22, 0.2, 0.0, s + 1);
    }
    if m.desde_pulo == 0.0 {
        for k in 0..14u64 {
            let a = e.h(200 + k) * TAU;
            let vel = DVec3::new(a.cos() * 0.05, 0.13 + 0.06 * e.h(220 + k), a.sin() * 0.05);
            solta(e, DVec3::new(0.0, 0.1, 0.0), vel, 26, 0.0, 0.0, 240 + 3 * k);
        }
    }
    if m.desde_pouso == 0.0 {
        for k in 0..12u64 {
            let a = k as f64 * TAU / 12.0;
            let vel = DVec3::new(a.cos() * 0.14, 0.05, a.sin() * 0.14);
            solta(e, em_volta(0.45, a, 0.1), vel, 18, 0.0, 0.0, 300 + 3 * k);
        }
    }
}

// --- Galáxia ------------------------------------------------------------------------------------------------------------

/// Braços, pontos da faixa de luz de cada braço e estrelas por cima dela.
const BRACOS: usize = 3;
const BANDA_BRACO: usize = 18;
const ESTRELAS_BRACO: usize = 8;
/// Anel do miolo, em volta dos pés.
const MIOLO: usize = 8;
const POEIRA: usize = 10;

/// O disco agora: (centro, raio, inclinação em volta do eixo lateral, torção dos braços). Deitado no chão, sob os
/// pés (assim a espiral se vê de cima); correndo e pulando ele fica de pé em volta do corpo.
fn disco(m: &Mov) -> (DVec3, f64, f64, f64) {
    // Salto: a galáxia sobe junto, inclinada, e fecha um pouco; aterrissagem: explode rente ao chão.
    // Um pouco acima do chão: rente a ele, metade de cada sprite entra na grama e as estrelas somem.
    let y = lerp(0.16 + 0.55 * m.impulso, 0.9, m.combo);
    let raio = lerp(1.6, 0.7, m.agach) * (1.0 - 0.2 * m.impulso) * (1.0 + 0.9 * m.pouso);
    let mut incl = 0.25 * m.andar * (1.0 - m.correr) + 0.55 * m.impulso;
    incl = lerp(incl, PI / 2.0, m.combo);
    incl = lerp(incl, 0.0, m.agach);
    (DVec3::Y * y, raio, incl, 2.8 + 1.6 * m.correr + 2.2 * m.agach)
}

/// Ponto do disco: (x, z) no plano dele, inclinado em volta do eixo lateral do movimento.
fn no_disco(dir: [f64; 2], centro: DVec3, incl: f64, x: f64, z: f64) -> DVec3 {
    let l = direita(dir);
    let (s, c) = incl.sin_cos();
    centro + DVec3::new(l[0] * x + dir[0] * z * c, z * s, l[1] * x + dir[1] * z * c)
}

/// Uma galáxia espiral de dois braços girando sob os pés, com o miolo brilhando em volta deles (o miolo gira mais
/// rápido que a borda). Andando ela vem arrastada e inclina; correndo os braços se enrolam e as estrelas da borda
/// ficam pelo caminho; no salto ela abre; correndo e pulando fica de pé em volta do corpo; agachado vira um buraco
/// negro pequeno e rápido; na aterrissagem as estrelas explodem para fora (supernova).
fn galaxia(q: &mut Quadro) {
    let m = q.m;
    let (centro, raio, incl, torcao) = disco(&m);
    let centro = centro + q.rastro(4.0) * 0.6 * m.andar * (1.0 - m.correr);
    let rot = |f: f64| m.fase * TAU / 80.0 * (1.4 - 0.8 * f);
    let braco_em = |braco: usize, f: f64| -> DVec3 {
        let r = raio * (0.15 + 0.85 * f);
        let a = rot(f) + braco as f64 * TAU / BRACOS as f64 + torcao * f;
        no_disco(m.dir, centro, incl, r * a.cos(), r * a.sin())
    };
    for braco in 0..BRACOS {
        // O braço é uma faixa contínua de luz (do miolo claro à borda escura) com estrelas por cima.
        for j in 0..BANDA_BRACO {
            let f = (j as f64 + 0.5) / BANDA_BRACO as f64;
            let p = q.paleta(f * 0.5 + braco as f64 / BRACOS as f64);
            let cor = if f < 0.5 { misturar(p.claro, p.base, f * 2.0) } else { misturar(p.base, p.escuro, f * 2.0 - 1.0) };
            q.por(Sprite::Brilho, braco_em(braco, f), 0.22 * (1.0 - 0.4 * f), cor, 0.9, 0.45, 0.6);
        }
        for j in 0..ESTRELAS_BRACO {
            let f = (j as f64 + 0.3) / ESTRELAS_BRACO as f64;
            let p = q.paleta(f * 0.5 + braco as f64 / BRACOS as f64);
            let pisca = 0.7 + 0.3 * (q.t * 0.25 + j as f64 * 1.7 + braco as f64 * 3.0).sin();
            let sprite = if j % 2 == 0 { Sprite::Estrela } else { Sprite::Nucleo };
            let tam = if j % 2 == 0 { 0.13 } else { 0.07 };
            q.por(sprite, braco_em(braco, f), tam * (1.0 - 0.3 * f), p.branco, pisca, 1.0, 0.4);
        }
    }
    let p = q.paleta(0.0);
    for i in 0..MIOLO {
        let a = rot(0.0) * 1.5 + i as f64 * TAU / MIOLO as f64;
        let r = lerp(0.3, 0.42, m.agach);
        let off = no_disco(m.dir, centro, incl, r * a.cos(), r * a.sin());
        q.por(Sprite::Nucleo, off, 0.1, p.branco, 1.0, 1.0, 0.5);
    }
    q.por(Sprite::Brilho, centro + DVec3::Y * 0.02, 0.6, p.claro, 0.7, 0.7, 0.4);
    for i in 0..POEIRA {
        let (h1, h2) = (hash01(i as u64, 77), hash01(i as u64, 78));
        let r = raio * (0.2 + 0.8 * h1.sqrt());
        let a = rot(h1) + h2 * TAU;
        let p = q.paleta(h2);
        let pisca = 0.5 + 0.5 * (q.t * 0.4 + i as f64 * 2.3).sin();
        q.por(Sprite::Nucleo, no_disco(m.dir, centro, incl, r * a.cos(), r * a.sin()), 0.05, p.claro, 0.85 * pisca, 0.8, 0.4);
    }
}

fn galaxia_emitir(e: &mut Emissor) {
    let m = e.m();
    let (centro, raio, incl, _) = disco(&m);
    for k in 0..e.qtd(0.8, 1) {
        let s = 10 + 4 * k as u64;
        let p = e.paleta(e.h(s));
        let (r, a) = (raio * e.h(s + 1).sqrt(), e.h(s + 2) * TAU);
        let off = no_disco(m.dir, centro, incl, r * a.cos(), r * a.sin()) + DVec3::Y * 0.05;
        e.soltar(Faisca::nova(Sprite::Estrela, off, DVec3::new(0.0, 0.01, 0.0), 12, [0.06, 0.0], p.claro).calor(1.0).pisca(1.5));
    }
    // Correndo: estrelas da borda ficam pelo caminho.
    for k in 0..e.qtd(2.0 * m.correr * (1.0 - m.combo), 2) {
        let s = 30 + 4 * k as u64;
        let p = e.paleta(e.h(s));
        let a = e.h(s + 1) * TAU;
        let off = no_disco(m.dir, centro, incl, raio * a.cos(), raio * a.sin()) - e.mov * e.h(s + 2);
        e.soltar(Faisca::nova(Sprite::Nucleo, off, DVec3::ZERO, 16, [0.05, 0.01], p.claro).calor(0.9).segue(0.0).pisca(1.0));
    }
    // Agachado: estrelas caindo em espiral para o buraco negro.
    for k in 0..e.qtd(1.2 * m.agach, 3) {
        let s = 60 + 4 * k as u64;
        let p = e.paleta(e.h(s));
        let a = e.h(s + 1) * TAU;
        let off = em_volta(0.9, a, 0.1);
        let vel = DVec3::new(-a.cos() * 0.045, 0.0, -a.sin() * 0.045);
        e.soltar(Faisca::nova(Sprite::Nucleo, off, vel, 16, [0.045, 0.01], p.claro).calor(0.9).gira(0.2));
    }
    let p = e.paleta(0.0);
    if m.desde_pulo == 0.0 {
        anel_solto(e, 10, Sprite::Estrela, centro + DVec3::Y * 0.1, 0.4, 0.09, 0.03, 14, [0.07, 0.0], p.claro, 200, |f| f.calor(1.0).arrasto(0.92));
    }
}

// --- Espíritos -------------------------------------------------------------------------------------------------------------

const ESPIRITOS: usize = 3;
const CAUDA_ESPIRITO: usize = 16;

/// Cabeça do espírito `i` `atraso` ticks atrás, relativa aos pés agora. `passado(d)` dá a posição relativa dos pés e
/// a fase da animação `d` ticks atrás.
fn espirito(m: &Mov, t: f64, i: usize, atraso: f64, passado: &dyn Fn(f64) -> (DVec3, f64)) -> DVec3 {
    let fi = i as f64;
    let fase = passado(atraso).1;
    let rastro = |d: f64| passado(d).0;
    let t = t - atraso;
    let a = fase * TAU / (70.0 + 15.0 * fi) + fi * TAU / 3.0;
    let raio = lerp(0.75, 0.38, m.agach) * (1.0 - 0.5 * m.correr) + 1.1 * m.pouso;
    // Abaixo da faixa do rosto (lá a partícula encolhe e some, e o espírito piscaria ao passar na frente).
    let y = lerp(0.45 + 0.3 * fi, 0.45 + 0.1 * fi, m.agach) + 0.1 * (t * 0.08 + fi * 2.0).sin() + 0.5 * m.impulso;
    // Andando, cada um segue o caminho com um atraso diferente; correndo, mais atrás.
    let segue = (1.0 + 1.0 * fi) * m.andar + 1.0 * m.correr;
    let mut p = rastro(atraso + segue) + em_volta(raio, a, y);
    // Correndo e pulando: trançados em volta do caminho atrás.
    let h = fase * TAU / 14.0 + fi * TAU / 3.0;
    let trança = rastro(atraso + 1.0 + 1.0 * fi) + em_volta(0.6, h, 0.6 + 0.15 * fi + 0.15 * h.sin());
    p = p.lerp(trança, m.combo);
    p
}

/// Três espíritos de luz com caudas longas e onduladas, voando em volta. Andando eles seguem você em fila; correndo
/// viram cometas atrás; no salto sobem em espiral; correndo e pulando se trançam atrás de você; agachado se juntam
/// baixinho na cintura; na aterrissagem se espalham e voltam.
fn espiritos(q: &mut Quadro) {
    let m = q.m;
    let aura = q.aura;
    let parcial = q.parcial;
    let passado = |d: f64| (aura.rastro(parcial, d), if d <= 0.0 { m.fase } else { aura.fase_atras(parcial, d) });
    let apaga = lerp(1.0, 0.7, m.agach);
    for i in 0..ESPIRITOS {
        let p = q.paleta(i as f64 / ESPIRITOS as f64);
        let cabeca = espirito(&m, q.t, i, 0.0, &passado);
        q.por(Sprite::Brilho, cabeca, 0.28, p.base, 0.45 * apaga, 0.3, 0.3);
        q.por(Sprite::Nucleo, cabeca, 0.11, p.branco, apaga, 1.0, 0.45);
        // Correndo, o passo encurta: as amostras ficam juntas e a cauda lê como rastro contínuo.
        let passo = 1.0 / (1.0 + 1.5 * m.correr);
        for k in 1..=CAUDA_ESPIRITO {
            let f = k as f64 / (CAUDA_ESPIRITO + 1) as f64;
            let pos = espirito(&m, q.t, i, k as f64 * passo, &passado);
            q.por(Sprite::Brilho, pos, 0.14 * (1.0 - 0.7 * f), misturar(p.branco, p.claro, f), 0.85 * (1.0 - 0.8 * f) * apaga, 0.5, 0.3);
        }
    }
}

fn espiritos_emitir(e: &mut Emissor) {
    let m = e.m();
    for k in 0..e.qtd(1.0, 1) {
        let s = 10 + 3 * k as u64;
        let i = (e.h(s) * ESPIRITOS as f64) as usize % ESPIRITOS;
        let aura = &*e.aura;
        let off = espirito(&m, aura.tick as f64, i, 0.0, &|d| (aura.rastro(1.0, d), aura.fase_atras(1.0, d)));
        let p = e.paleta(i as f64 / ESPIRITOS as f64);
        e.soltar(Faisca::nova(Sprite::Nucleo, off, DVec3::new(0.0, -0.004, 0.0), 14, [0.035, 0.005], p.claro).calor(0.9).segue(0.0).pisca(1.0));
    }
}

// --- Flocos de neve --------------------------------------------------------------------------------------------------------

const GELO: usize = 12;
const CONCHA: usize = 10;
const ONDA_GELO: usize = 12;
const ESPIRAL_GELO: usize = 16;

/// Neve caindo em volta e um anel de gelo nos pés. Andando ficam pegadas de gelo; correndo a neve vira nevasca
/// para trás e o gelo marca o caminho; no salto, uma espiral de gelo sobe em volta do corpo e um sopro de neve
/// acompanha; correndo e pulando, um redemoinho;
/// agachado os flocos congelam numa concha girando na cintura; na aterrissagem, uma onda de gelo.
fn flocos(q: &mut Quadro) {
    let m = q.m;
    let p = q.paleta(0.0);
    // No salto o anel fecha e sobe pelas pernas; na aterrissagem abre.
    let raio = lerp(0.75, 0.5, m.agach) * (1.0 + 0.5 * m.pouso) * (1.0 - 0.4 * m.impulso);
    let sobe = 0.8 * m.impulso;
    let giro = m.fase * TAU / 600.0;
    for i in 0..GELO {
        let a = giro + i as f64 * TAU / GELO as f64;
        q.por(Sprite::Floco, em_volta(raio, a, 0.09 + sobe), 0.075, p.claro, 0.85, 0.6, 0.4);
        let pisca = 0.5 + 0.5 * (q.t * 0.35 + i as f64 * 1.9).sin();
        q.por(Sprite::Nucleo, em_volta(raio * 0.88, a + PI / GELO as f64, 0.05 + sobe), 0.025, p.branco, pisca, 1.0, 0.0);
    }
    if m.impulso > 0.03 {
        for j in 0..ESPIRAL_GELO {
            let f = j as f64 / (ESPIRAL_GELO - 1) as f64;
            let a = m.fase * TAU / 12.0 + f * TAU * 1.5;
            q.por(Sprite::Floco, em_volta(0.6, a, 0.3 + 1.6 * f), 0.08, p.claro, m.impulso * (1.0 - 0.3 * f), 0.7, 0.4);
        }
    }
    if m.agach > 0.02 {
        for i in 0..CONCHA {
            let a = -m.fase * TAU / 90.0 + i as f64 * TAU / CONCHA as f64;
            let y = 0.6 + 0.12 * (a * 2.0).sin();
            q.por(Sprite::Floco, em_volta(0.45, a, y), 0.11, p.claro, m.agach, 0.7, 0.45);
        }
    }
    let k = onda(m.desde_pouso, POUSO_ONDA);
    if k > 0.0 {
        for i in 0..ONDA_GELO {
            let a = i as f64 * TAU / ONDA_GELO as f64;
            q.por(Sprite::Floco, em_volta(0.6 + 0.3 * m.desde_pouso, a, 0.1), 0.1, p.branco, k, 0.7, 0.4);
        }
    }
}

fn flocos_emitir(e: &mut Emissor) {
    let m = e.m();
    let floco = |e: &mut Emissor, off: DVec3, vel: DVec3, vida: u16, segue: f64, gira: f64, sal: u64| {
        let p = e.paleta(e.h(sal));
        let tam = (0.045 + 0.02 * e.h(sal + 1)) as f32;
        let roda = (e.h(sal + 3) * TAU) as f32;
        let vroda = ((e.h(sal + 4) - 0.5) * 0.2) as f32;
        e.soltar(Faisca::nova(Sprite::Floco, off, vel, vida, [tam, tam * 0.7], misturar(p.claro, p.branco, e.h(sal + 2))).calor(0.5).cobre(0.5).segue(segue as f32).gira(gira as f32).roda(roda, vroda));
    };
    // Neve caindo (para no agachado e na nevasca).
    let calma = (1.0 - m.agach) * (1.0 - m.correr) * (1.0 - m.combo);
    for k in 0..e.qtd(1.4 * calma, 1) {
        let s = 10 + 5 * k as u64;
        let off = em_volta(0.68 + 0.42 * e.h(s + 1), e.h(s) * TAU, 1.45 + 0.35 * e.h(s + 2));
        floco(e, off, DVec3::new(0.0, -0.047, 0.0) + atras(m.dir, 0.02 * m.andar), 32, 1.0, 0.015, s + 3);
    }
    // Andando: pegadas de gelo.
    if m.andar > 0.5 && m.correr < 0.3 && e.tick() % 5 == 0 {
        let lado = if (e.tick() / 5) % 2 == 0 { 0.15 } else { -0.15 };
        floco(e, no_corpo(e.corpo(), lado, 0.07, 0.0), DVec3::ZERO, 30, 0.0, 0.0, 100);
    }
    // Correndo: nevasca para trás e gelo no caminho.
    for k in 0..e.qtd(2.2 * m.correr * (1.0 - m.combo), 2) {
        let s = 40 + 5 * k as u64;
        let off = em_volta(0.7, e.h(s) * TAU, 0.3 + 1.4 * e.h(s + 1)) - atras(m.dir, 0.4);
        floco(e, off, atras(m.dir, 0.2), 10, 0.6, 0.0, s + 2);
    }
    if m.correr > 0.4 && m.combo < 0.5 {
        let lado = if e.tick() % 2 == 0 { 0.18 } else { -0.18 };
        floco(e, no_corpo(e.corpo(), lado, 0.07, 0.0), DVec3::ZERO, 16, 0.0, 0.0, 120);
    }
    // Correndo e pulando: redemoinho.
    for k in 0..e.qtd(2.6 * m.combo, 3) {
        let s = 70 + 5 * k as u64;
        floco(e, em_volta(0.6, e.h(s) * TAU, 0.3 + 1.2 * e.h(s + 1)), DVec3::new(0.0, 0.01, 0.0), 16, 0.7, 0.22, s + 2);
    }
    if m.desde_pulo == 0.0 {
        for k in 0..12u64 {
            let a = e.h(200 + k) * TAU;
            floco(e, DVec3::new(0.0, 0.1, 0.0), DVec3::new(a.cos() * 0.06, 0.16, a.sin() * 0.06), 20, 1.0, 0.1, 220 + 3 * k);
        }
    }
    if m.desde_pouso == 0.0 {
        for k in 0..10u64 {
            let a = k as f64 * TAU / 10.0;
            floco(e, em_volta(0.5, a, 0.1), DVec3::new(a.cos() * 0.17, 0.08, a.sin() * 0.17), 9, 0.0, 0.0, 300 + 3 * k);
        }
    }
}
