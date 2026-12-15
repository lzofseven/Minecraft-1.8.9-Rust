//! Poeira: a skin acinzenta da cabeça para os pés, rachaduras finas sobem, e o corpo se desfaz em grãos (cada um
//! com a cor do pedaço da skin de onde saiu, já virando cinza) a partir de uma borda clara que desce. Uma rajada de
//! lado (vista de quem matou, a poeira varre a tela em vez de sumir para o fundo) leva os grãos com turbulência; névoa
//! de pó e flocos de cinza acompanham a frente.

use glam::Vec3;
use mc_render::abate::{AbateLote, Camada, FORMA_FAISCA, FORMA_NEVOA, MODO_GRAO, MODO_POEIRA};
use mc_render::Tex;
use mc_world::mesh::Vertex;

use super::corpo::{u8n, vert, Corpo};
use super::{dir_golpe, h, sai, sprite, suave, Efeito, Nascer, Relogio, Vista, TPS};

/// Linha do tempo (s, vezes a duração): o cinza desce, depois a frente que desfaz.
const CINZA_DURA: f32 = 0.85;
const DESFAZ: (f32, f32) = (0.55, 2.5);
/// Frentes em altura relativa (acima de 1 = sobre a cabeça, abaixo de 0 = sob os pés).
const FRENTE_TOPO: f32 = 1.15;
const FRENTE_FIM: f32 = -0.2;
const CINZA_LARGURA: f32 = 0.3;
/// Largura da borda clara que desfaz (altura relativa).
const BORDA: f32 = 0.07;
/// Vida de um grão solto (s, sorteada entre os dois).
const VIDA: (f32, f32) = (1.2, 1.9);
const FIM: f32 = 4.5;
/// Grãos por intensidade e tamanho (blocos).
const GRAOS: [usize; 3] = [1800, 3600, 6000];
const TAM_GRAO: f32 = 0.03;
/// Vento (blocos/s), quanto o grão segue o vento por tick, subida e turbulência.
const VENTO: f32 = 2.4;
const SEGUE: f32 = 0.11;
const SOBE: f32 = 0.3;
const TURBULENCIA: f32 = 1.1;
const EMPURRAO: f32 = 0.5;
/// Direção da rajada: quanto vai para longe de quem matou, para o lado (o lado é sorteado) e para cima.
const RAJADA: (f32, f32, f32) = (0.45, 0.9, 0.25);
/// Névoa de pó e fagulhas acompanhando a frente.
const NEVOAS: usize = 12;
const FLOCOS: usize = 36;

struct Grao {
    tex: u8,
    base: Vertex,
    uv: [f32; 2],
    n: Vec3,
    /// Altura relativa (com sorte) em que a frente solta o grão.
    d: f32,
    semente: f32,
    solto: Option<f32>,
    pos: Vec3,
    ant: Vec3,
    vel: Vec3,
}

pub struct Poeira {
    corpo: Corpo,
    graos: Vec<Grao>,
    rel: Relogio,
    vento: Vec3,
    duracao: f32,
    tamanho: f32,
    semente: u64,
}

impl Poeira {
    pub fn novo(corpo: Corpo, n: &Nascer) -> Self {
        let i = n.intensidade.min(2) as usize;
        let total = GRAOS[i];
        let areas: Vec<f32> = corpo.tris.iter().map(|t| t.area()).collect();
        let soma: f32 = areas.iter().sum::<f32>().max(1e-6);
        let mut graos = Vec::with_capacity(total + corpo.tris.len());
        let mut acumulado = 0.0;
        // Pontos espalhados pela área (amostragem sistemática: cada triângulo recebe a sua parte).
        for (ti, t) in corpo.tris.iter().enumerate() {
            acumulado += areas[ti] / soma * total as f32;
            while (graos.len() as f32) < acumulado {
                let k = graos.len() as u64;
                let s = |j: u64| h(n.semente ^ 0x9A0, k * 4 + j);
                let (mut a, mut b) = (s(0), s(1));
                if a + b > 1.0 {
                    a = 1.0 - a;
                    b = 1.0 - b;
                }
                let w = [1.0 - a - b, a, b];
                let p = t.p(0) * w[0] + t.p(1) * w[1] + t.p(2) * w[2];
                let uv = [0, 1].map(|c| t.v[0].uv[c] * w[0] + t.v[1].uv[c] * w[1] + t.v[2].uv[c] * w[2]);
                graos.push(Grao { tex: t.tex, base: t.v[0], uv, n: t.normal(), d: corpo.rel(p) + (s(2) - 0.5) * 0.22, semente: s(3), solto: None, pos: p, ant: p, vel: Vec3::ZERO });
            }
        }
        let longe = dir_golpe(n.matador, corpo.pes);
        let lado = longe.cross(Vec3::Y) * if h(n.semente, 0x51DE) < 0.5 { -1.0 } else { 1.0 };
        let vento = (longe * RAJADA.0 + lado * RAJADA.1 + Vec3::Y * RAJADA.2).normalize();
        Self { corpo, graos, rel: Relogio::novo(FIM * n.duracao, n.pino), vento, duracao: n.duracao, tamanho: n.tamanho, semente: n.semente }
    }

    fn t(&self, x: f32) -> f32 {
        x * self.duracao
    }

    /// A frente que desfaz (altura relativa) na idade dada.
    fn frente(&self, idade: f32) -> f32 {
        FRENTE_TOPO + (FRENTE_FIM - FRENTE_TOPO) * suave(self.t(DESFAZ.0), self.t(DESFAZ.1), idade).powf(0.85)
    }

    /// A frente do cinza: desce antes, de cima a baixo.
    fn frente_cinza(&self, idade: f32) -> f32 {
        FRENTE_TOPO + CINZA_LARGURA - (FRENTE_TOPO + 2.0 * CINZA_LARGURA - FRENTE_FIM) * (idade / self.t(CINZA_DURA)).clamp(0.0, 1.0)
    }

    fn vida(&self, g: &Grao) -> f32 {
        (VIDA.0 + (VIDA.1 - VIDA.0) * g.semente) * self.duracao.sqrt()
    }
}

impl Efeito for Poeira {
    fn tick(&mut self, solido: &dyn Fn(i32, i32, i32) -> bool) {
        if !self.rel.avancar() {
            return;
        }
        let idade = self.rel.ticks as f32 / TPS;
        let frente = self.frente(idade);
        let dt = 1.0 / TPS;
        let vento = self.vento;
        for g in &mut self.graos {
            g.ant = g.pos;
            let Some(t0) = g.solto else {
                if g.d > frente {
                    g.solto = Some(idade);
                    g.vel = g.n * EMPURRAO + Vec3::Y * SOBE;
                }
                continue;
            };
            let t = idade - t0;
            let s = g.semente * 40.0;
            let turb = Vec3::new((t * 3.1 + s).sin(), (t * 2.3 + s * 0.7).sin() * 0.6 + 0.2, (t * 2.7 + s * 1.3).cos()) * TURBULENCIA;
            let alvo = vento * VENTO * (0.6 + 0.8 * g.semente) * suave(0.0, 0.5, t) + turb;
            g.vel += (alvo - g.vel) * SEGUE;
            let np = g.pos + g.vel * dt;
            if solido(np.x.floor() as i32, np.y.floor() as i32, np.z.floor() as i32) {
                // Bateu no chão ou na parede: escorrega por cima.
                g.vel.y = g.vel.y.abs() + 0.4;
                g.vel.x *= 0.5;
                g.vel.z *= 0.5;
            } else {
                g.pos = np;
            }
        }
    }

    fn acabou(&self) -> bool {
        self.rel.acabou()
    }

    fn desenhar(&self, v: &Vista, lote: &mut AbateLote) {
        let idade = self.rel.idade(v.parcial);
        let p = self.rel.parcial(v.parcial);
        let frente = self.frente(idade);
        let fc = self.frente_cinza(idade);
        let semente = u8n(h(self.semente, 1));
        if frente > FRENTE_FIM {
            self.corpo.desenhar(lote, |x, n| {
                let pos = glam::Vec3::from(x.pos);
                let r = self.corpo.rel(pos);
                let cinza = suave(fc - CINZA_LARGURA, fc, r);
                vert(x, pos, x.uv, n, MODO_POEIRA, [r, frente, cinza, BORDA], [semente, 0, 0, 0])
            });
        }
        let tam = TAM_GRAO * self.tamanho;
        for (ti, &tex) in self.corpo.texs.iter().enumerate() {
            let inicio = lote.abrir();
            for g in self.graos.iter().filter(|g| g.tex as usize == ti) {
                let Some(t0) = g.solto else { continue };
                let vida = (idade - t0) / self.vida(g);
                if vida >= 1.0 {
                    continue;
                }
                let pos = g.ant.lerp(g.pos, p);
                let r = tam * (0.7 + 0.6 * g.semente);
                let n = (v.olho - pos).normalize_or(Vec3::Y);
                let c = |sx: f32, sy: f32| vert(&g.base, pos + v.direita * r * sx + v.cima * r * sy, g.uv, n, MODO_GRAO, [sx, sy, vida, 1.0], [0; 4]);
                lote.quad([c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)]);
            }
            lote.fechar(inicio, tex, Camada::Solido);
        }
        self.brilhos(v, idade, lote);
    }
}

impl Poeira {
    /// Névoa de pó soltando na altura da frente e flocos de cinza levados pelo vento.
    fn brilhos(&self, v: &Vista, idade: f32, lote: &mut AbateLote) {
        let (t0, t1) = (self.t(DESFAZ.0), self.t(DESFAZ.1));
        let c = self.corpo.centro();
        let alt = self.corpo.altura();
        let largura = (self.corpo.max.x - self.corpo.min.x).max(self.corpo.max.z - self.corpo.min.z) * 0.5;
        let inicio = lote.abrir();
        let solta = |k: usize, n: usize, dura: f32| -> Option<(f32, Vec3, f32)> {
            // Cada um nasce na altura em que a frente estava quando ele saiu.
            let ini = t0 + (t1 - t0) * (k as f32 + 0.5) / n as f32;
            let x = (idade - ini) / dura;
            if !(0.0..1.0).contains(&x) {
                return None;
            }
            let s = |j: u64| h(self.semente ^ 0xF0E, (k * 8) as u64 + j);
            let y = self.corpo.min.y + alt * (FRENTE_TOPO + (FRENTE_FIM - FRENTE_TOPO) * (k as f32 + 0.5) / n as f32).clamp(0.0, 1.0);
            let ang = s(0) * std::f32::consts::TAU;
            let base = Vec3::new(c.x + ang.cos() * largura * s(1), y, c.z + ang.sin() * largura * s(1));
            Some((x, base, s(2)))
        };
        {
            for k in 0..NEVOAS {
                let Some((x, base, s)) = solta(k, NEVOAS, 1.6 * self.duracao.sqrt()) else { continue };
                let at = base + self.vento * VENTO * 0.55 * x * 1.6 + Vec3::Y * 0.2 * x;
                let r = (0.35 + 0.8 * sai(x)) * self.tamanho;
                let a = sai(x * 4.0) * (1.0 - x) * 0.3;
                sprite(lote, at, v.direita * r, v.cima * r, FORMA_NEVOA, [168, 160, 150, u8n(a)], 0.0, 0.7, [0, 0, 0, u8n(s)]);
            }
            for k in 0..FLOCOS {
                let Some((x, base, s)) = solta(k, FLOCOS, 0.9) else { continue };
                let vel = (self.vento * VENTO + Vec3::Y * (1.2 + s)) * (0.8 + 0.4 * s);
                let at = base + vel * x * 0.9 - Vec3::Y * 0.3 * x * x;
                let dir = (v.olho - at).normalize_or(Vec3::Z);
                let lado = (vel - dir * vel.dot(dir)).normalize_or(v.direita);
                let comp = 0.05 + 0.04 * s;
                let a = (1.0 - x) * (1.0 - x) * 0.8;
                sprite(lote, at, lado * comp, dir.cross(lado) * comp * 0.5, FORMA_FAISCA, [214, 208, 198, u8n(a)], 0.0, 0.0, [0; 4]);
            }
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
    }
}
