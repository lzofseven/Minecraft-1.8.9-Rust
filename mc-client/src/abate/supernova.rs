//! Supernova pequena: o corpo esquenta (veias de lava abrindo na skin, borda acesa), levita tremendo, colapsa num
//! ponto com riscos de luz sendo sugados, vira uma estrela branca e estoura: clarão, anel de choque no chão, casca
//! de gás de nebulosa crescendo, faíscas e uma luz forte que ilumina o terreno em volta.

use glam::Vec3;
use mc_render::abate::{AbateLote, AbateVertice, Camada, FORMA_ANEL, FORMA_BRILHO, FORMA_ESTRELA, FORMA_FAISCA, FORMA_RISCO, MODO_CASCA, MODO_ESTRELA};
use mc_render::{LuzPontual, Tex};

use super::corpo::{snorm, u8n, vert, Corpo};
use super::{h, sai, sprite, suave, Efeito, Nascer, Relogio, Vista};

/// Linha do tempo (s, vezes a duração).
const AQUECE: f32 = 1.0;
const COLAPSO: f32 = 0.35;
const ESTRELA: f32 = 0.1;
const ESTOURO: f32 = AQUECE + COLAPSO + ESTRELA;
const EXPANDE: f32 = 1.5;
const FIM: f32 = ESTOURO + EXPANDE + 0.1;
/// Levitação (blocos) e tremor (blocos) no fim do aquecimento.
const LEVITA: f32 = 0.3;
const TREMOR: f32 = 0.03;
/// Casca: raio inicial e final (blocos, vezes o tamanho), malha anéis x fatias.
const CASCA_RAIO: (f32, f32) = (0.3, 2.8);
const CASCA_ANEIS: usize = 16;
const CASCA_FATIAS: usize = 24;
/// Anel de choque no chão (raio final) e riscos sugados no colapso.
const ANEL_RAIO: f32 = 4.0;
const RISCOS: usize = 26;
const FAISCAS: usize = 60;
/// Luz pontual do estouro (raio em blocos).
const LUZ_RAIO: f32 = 12.0;
const COR_ESTRELA: [u8; 4] = [255, 236, 200, 255];

pub struct Supernova {
    corpo: Corpo,
    rel: Relogio,
    duracao: f32,
    tamanho: f32,
    semente: u64,
}

impl Supernova {
    pub fn novo(corpo: Corpo, n: &Nascer) -> Self {
        Self { corpo, rel: Relogio::novo(FIM * n.duracao, n.pino), duracao: n.duracao, tamanho: n.tamanho, semente: n.semente }
    }

    fn t(&self, x: f32) -> f32 {
        x * self.duracao
    }

    /// O núcleo: o centro do corpo, já levitando.
    fn nucleo(&self, idade: f32) -> Vec3 {
        self.corpo.centro() + Vec3::Y * LEVITA * sai((idade / self.t(AQUECE)).min(1.0))
    }

    fn casca(&self, lote: &mut AbateLote, c: Vec3, prog: f32) {
        let r = (CASCA_RAIO.0 + (CASCA_RAIO.1 - CASCA_RAIO.0) * sai(prog)) * self.tamanho;
        let semente = h(self.semente, 9);
        let inicio = lote.abrir();
        let base = lote.verts.len() as u32;
        for a in 0..=CASCA_ANEIS {
            let th = a as f32 / CASCA_ANEIS as f32 * std::f32::consts::PI;
            for f in 0..=CASCA_FATIAS {
                let ph = f as f32 / CASCA_FATIAS as f32 * std::f32::consts::TAU;
                let n = Vec3::new(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin());
                lote.verts.push(AbateVertice { pos: (c + n * r).into(), uv: [0.0; 2], normal: snorm(n), cor: [180, 120, 255, 255], luz: [255, 255, 255, 0], info: [prog, 1.0, semente, 0.0], info2: [0; 4], modo: MODO_CASCA });
            }
        }
        let linha = CASCA_FATIAS as u32 + 1;
        for a in 0..CASCA_ANEIS as u32 {
            for f in 0..CASCA_FATIAS as u32 {
                let i0 = base + a * linha + f;
                let (i1, i2, i3) = (i0 + 1, i0 + linha + 1, i0 + linha);
                lote.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
            }
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
    }
}

impl Efeito for Supernova {
    fn tick(&mut self, _solido: &dyn Fn(i32, i32, i32) -> bool) {
        self.rel.avancar();
    }

    fn acabou(&self) -> bool {
        self.rel.acabou()
    }

    fn desenhar(&self, v: &Vista, lote: &mut AbateLote) {
        let idade = self.rel.idade(v.parcial);
        let (t_aq, t_col, t_est) = (self.t(AQUECE), self.t(AQUECE + COLAPSO), self.t(ESTOURO));
        let c = self.nucleo(idade);
        // Aquecimento e colapso: o corpo encolhe para o núcleo (acelerando, como caindo).
        if idade < t_col {
            let calor = suave(0.0, t_aq, idade);
            let pulso = (idade * (6.0 + 18.0 * calor)).sin() * 0.5 + 0.5;
            let encolhe = 1.0 - suave(t_aq, t_col, idade).powi(3);
            let treme = calor * TREMOR;
            let semente = h(self.semente, 2);
            let base = self.corpo.centro();
            let k = (idade * 30.0) as u64;
            let jitter = Vec3::new(h(self.semente, k * 3) - 0.5, h(self.semente, k * 3 + 1) - 0.5, h(self.semente, k * 3 + 2) - 0.5) * 2.0 * treme;
            self.corpo.desenhar(lote, |x, n| {
                let p = Vec3::from(x.pos) - base;
                vert(x, c + jitter + p * encolhe, x.uv, n, MODO_ESTRELA, [calor, pulso * calor, semente, 0.0], [0; 4])
            });
        }
        let inicio = lote.abrir();
        // Brilho em volta do corpo quente e riscos de luz sendo sugados no colapso.
        let calor = suave(0.0, t_aq, idade);
        if idade < t_est {
            let r = (0.6 + 0.8 * calor) * self.tamanho * (1.0 - 0.5 * suave(t_aq, t_col, idade));
            sprite(lote, c, v.direita * r, v.cima * r, FORMA_BRILHO, [255, 120, 40, u8n(calor * 0.5)], 0.3, 0.0, [0; 4]);
        }
        if (t_aq * 0.7..t_col).contains(&idade) {
            for k in 0..RISCOS {
                let s = |j: u64| h(self.semente ^ 0x5A5, k as u64 * 4 + j);
                let ciclo = 0.35 * self.duracao;
                let x = ((idade - t_aq * 0.7) / ciclo + s(0)).fract();
                let dir = Vec3::new(s(1) - 0.5, s(2) - 0.5, s(3) - 0.5).normalize_or(Vec3::Y);
                let dist = (1.0 - x * x) * 2.2 * self.tamanho;
                let cabeca = c + dir * dist;
                let para_olho = (v.olho - cabeca).normalize_or(Vec3::Z);
                let lado = (-dir - para_olho * (-dir).dot(para_olho)).normalize_or(v.direita);
                let comp = 0.25 + 0.35 * x;
                sprite(lote, cabeca - lado * comp, lado * comp, para_olho.cross(lado) * 0.03, FORMA_RISCO, [255, 210, 150, u8n(x)], 1.0, 0.0, [0; 4]);
            }
        }
        // A estrela branca no lugar do corpo.
        if (t_col..t_est + 0.15).contains(&idade) {
            let x = suave(t_col, t_est, idade);
            let r = (0.15 + 0.45 * x) * self.tamanho * (1.0 + 0.15 * (idade * 80.0).sin());
            sprite(lote, c, v.direita * r * 2.2, v.cima * r * 2.2, FORMA_ESTRELA, COR_ESTRELA, 1.0, 0.0, [0; 4]);
            sprite(lote, c, v.direita * r, v.cima * r, FORMA_BRILHO, [255, 255, 255, 255], 1.0, 0.0, [0; 4]);
        }
        // O estouro.
        let e = (idade - t_est) / self.t(EXPANDE);
        if (0.0..1.0).contains(&e) {
            let clarao = 1.0 - suave(0.0, 0.18, e);
            if clarao > 0.0 {
                let r = (1.2 + 3.0 * sai(e / 0.18)) * self.tamanho;
                sprite(lote, c, v.direita * r, v.cima * r, FORMA_BRILHO, [255, 245, 225, u8n(clarao)], 1.0, 0.0, [0; 4]);
            }
            // Anel de choque deitado no chão.
            let chao = Vec3::new(c.x, self.corpo.min.y + 0.05, c.z);
            let ra = ANEL_RAIO * self.tamanho * sai(e);
            sprite(lote, chao, Vec3::X * ra, Vec3::Z * ra, FORMA_ANEL, [255, 190, 120, u8n((1.0 - e).powi(2))], 0.6, 0.0, [u8n(0.08 + 0.1 * (1.0 - e)), 0, 0, u8n(h(self.semente, 5))]);
            // E outro voltado para a câmera, mais rápido.
            let rv = ANEL_RAIO * 0.7 * self.tamanho * sai((e * 1.6).min(1.0));
            sprite(lote, c, v.direita * rv, v.cima * rv, FORMA_ANEL, [170, 210, 255, u8n((1.0 - e * 1.6).max(0.0))], 0.8, 0.0, [u8n(0.05), 0, 0, u8n(h(self.semente, 6))]);
            for k in 0..FAISCAS {
                let s = |j: u64| h(self.semente ^ 0xFA1, k as u64 * 6 + j);
                let vida = 0.4 + 0.6 * s(0);
                let x = e / vida;
                if x >= 1.0 {
                    continue;
                }
                let dir = Vec3::new(s(1) - 0.5, (s(2) - 0.3) * 0.8, s(3) - 0.5).normalize_or(Vec3::Y);
                let vel = dir * (5.0 + 7.0 * s(4)) * self.tamanho;
                let tt = x * vida * self.t(EXPANDE);
                let at = c + vel * tt * (1.0 - 0.35 * tt) - Vec3::Y * 2.5 * tt * tt;
                let para_olho = (v.olho - at).normalize_or(Vec3::Z);
                let lado = (vel - para_olho * vel.dot(para_olho)).normalize_or(v.direita);
                let comp = 0.12 + 0.14 * (1.0 - x);
                sprite(lote, at, lado * comp, para_olho.cross(lado) * comp * 0.3, FORMA_FAISCA, [255, 200, 110, u8n((1.0 - x).powi(2))], 1.0, 0.0, [0; 4]);
            }
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
        if (0.0..1.0).contains(&e) {
            self.casca(lote, c, e);
        }
    }

    fn luz(&self, v: &Vista) -> Option<LuzPontual> {
        let idade = self.rel.idade(v.parcial);
        let calor = suave(0.0, self.t(AQUECE), idade) * 0.6;
        let e = (idade - self.t(ESTOURO)) / self.t(EXPANDE);
        let estouro = if (0.0..1.0).contains(&e) { (1.0 - e).powi(2) * 3.0 } else { 0.0 };
        let forca = if e < 0.0 { calor } else { estouro };
        (forca > 0.01).then(|| LuzPontual { pos: self.nucleo(idade).into(), raio: LUZ_RAIO * self.tamanho, cor: [1.0 * forca, 0.72 * forca, 0.45 * forca] })
    }
}
