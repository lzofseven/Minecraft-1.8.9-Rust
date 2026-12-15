//! Glitch: o corpo corrompe como vídeo estourado. A skin escorrega em fatias, falha em macroblocos (buraco, cor
//! invertida, canal puro) e é posterizada; cópias vermelha e ciano rasgadas tremem ao lado (separação RGB); o
//! corpo pisca entre posições; a região da tela em volta dele também corrompe. No fim, um corte seco de TV de tubo:
//! achata numa linha branca, a linha vira um ponto e some.

use glam::Vec3;
use mc_render::abate::{AbateLote, AbateTela, Camada, FORMA_BRILHO, MODO_FANTASMA, MODO_GLITCH};
use mc_render::Tex;

use super::corpo::{u8n, vert, Corpo};
use super::{h, sai, sprite, suave, Efeito, Nascer, Relogio, Vista};

/// Linha do tempo (s, vezes a duração).
const RAMPA: f32 = 0.15;
const CORTE: f32 = 1.2;
const ACHATA: f32 = 0.12;
const PONTO: f32 = 0.08;
const CLARAO: f32 = 0.06;
const FIM: f32 = CORTE + ACHATA + PONTO + CLARAO;
/// Força inicial (antes da rampa).
const FORCA_INICIAL: f32 = 0.35;
/// Piscadas: passos por segundo, chance de pular e o tamanho do pulo (blocos).
const PASSOS: f32 = 14.0;
const CHANCE_PULO: f32 = 0.38;
const PULO: (f32, f32) = (0.25, 0.7);
/// Separação RGB (fração da tela, NDC) nos dois fantasmas.
const SEPARA: (f32, f32) = (0.004, 0.018);
/// Na linha do corte: altura que sobra e quanto ela alarga.
const LINHA: f32 = 0.025;
const ALARGA: f32 = 0.35;
/// Folga da região da tela em volta do corpo (blocos).
const FOLGA_TELA: f32 = 0.35;

pub struct Glitch {
    corpo: Corpo,
    rel: Relogio,
    duracao: f32,
    semente: u64,
}

impl Glitch {
    pub fn novo(corpo: Corpo, n: &Nascer) -> Self {
        Self { corpo, rel: Relogio::novo(FIM * n.duracao, n.pino), duracao: n.duracao, semente: n.semente }
    }

    fn t(&self, x: f32) -> f32 {
        x * self.duracao
    }

    /// O pulo do passo (zero quando o corpo está no lugar).
    fn pulo(&self, passo: u64) -> Vec3 {
        let s = |j: u64| h(self.semente ^ 0x6117, passo * 4 + j);
        if passo == 0 || s(0) > CHANCE_PULO {
            return Vec3::ZERO;
        }
        let ang = s(1) * std::f32::consts::TAU;
        Vec3::new(ang.cos(), (s(2) - 0.5) * 0.3, ang.sin()) * (PULO.0 + (PULO.1 - PULO.0) * s(3))
    }
}

impl Efeito for Glitch {
    fn tick(&mut self, _solido: &dyn Fn(i32, i32, i32) -> bool) {
        self.rel.avancar();
    }

    fn acabou(&self) -> bool {
        self.rel.acabou()
    }

    fn desenhar(&self, v: &Vista, lote: &mut AbateLote) {
        let idade = self.rel.idade(v.parcial);
        let corte = self.t(CORTE);
        if idade >= self.t(FIM) {
            return;
        }
        let forca = FORCA_INICIAL + (1.0 - FORCA_INICIAL) * suave(0.0, self.t(RAMPA), idade);
        let passo = (idade * PASSOS) as u64;
        let antes = idade < corte;
        let pulo = if antes { self.pulo(passo) } else { Vec3::ZERO };
        let c = self.corpo.centro();
        // O corte: achata em y (alargando), depois a linha encolhe até um ponto.
        let a = suave(corte, corte + self.t(ACHATA), idade);
        let b = suave(corte + self.t(ACHATA), corte + self.t(ACHATA + PONTO), idade);
        let sy = 1.0 + (LINHA - 1.0) * sai(a);
        let sx = (1.0 + ALARGA * a) * (1.0 - b);
        let semente = h(self.semente, 3);
        let esmagado = a;
        if sx > 0.0 {
            self.corpo.desenhar(lote, |x, n| {
                let p = Vec3::from(x.pos) - c;
                let pos = c + pulo + Vec3::new(p.x * sx, p.y * sy, p.z * sx);
                vert(x, pos, x.uv, n, MODO_GLITCH, [idade, forca, semente, esmagado], [0; 4])
            });
        }
        if antes {
            // Fantasmas RGB: vermelho para um lado, ciano para o outro, tremendo a cada passo; às vezes um terceiro,
            // claro, fica na posição anterior (o rastro da piscada).
            let s = h(self.semente ^ 0xC0E, passo);
            let dx = (SEPARA.0 + (SEPARA.1 - SEPARA.0) * s) * forca;
            let dy = (h(self.semente ^ 0xC0F, passo) - 0.5) * dx * 0.5;
            let rastro = self.pulo(passo.saturating_sub(1));
            let mut copias = [([255u8, 40, 40, 255], dx, dy, pulo), ([40, 230, 255, 255], -dx, -dy, pulo), ([220, 220, 255, 140], 0.0, 0.0, rastro)];
            let n_copias = if rastro != pulo { 3 } else { 2 };
            for (cor, ox, oy, onde) in copias.iter_mut().take(n_copias) {
                for (ti, &tex) in self.corpo.texs.iter().enumerate() {
                    let inicio = lote.abrir();
                    for t in self.corpo.tris.iter().filter(|t| t.tex as usize == ti) {
                        let n = t.normal();
                        let f = |k: usize| {
                            let mut av = vert(&t.v[k], t.p(k) + *onde, t.v[k].uv, n, MODO_FANTASMA, [idade, forca, *ox, *oy], [0; 4]);
                            av.cor = *cor;
                            av
                        };
                        lote.tri([f(0), f(1), f(2)]);
                    }
                    lote.fechar(inicio, tex, Camada::Brilho);
                }
            }
            let folga = Vec3::splat(FOLGA_TELA);
            let (min, max) = (self.corpo.min + pulo.min(Vec3::ZERO) - folga, self.corpo.max + pulo.max(Vec3::ZERO) + folga);
            if lote.telas.len() < mc_render::abate::MAX_TELAS {
                lote.telas.push(AbateTela { min: min.into(), max: max.into(), forca, semente });
            }
        } else {
            // A linha branca do tubo e o ponto que fica por um instante.
            let inicio = lote.abrir();
            let alt = self.corpo.altura() * 0.5;
            let larg = (self.corpo.max.x - self.corpo.min.x).max(self.corpo.max.z - self.corpo.min.z) * 0.5 + 0.3;
            if b < 1.0 {
                sprite(lote, c, v.direita * larg * sx.max(0.05) * 1.6, v.cima * (alt * sy + 0.06), FORMA_BRILHO, [230, 245, 255, u8n(0.6 + 0.4 * a)], 1.0, 0.0, [0; 4]);
            }
            let clarao = suave(corte + self.t(ACHATA + PONTO) - 0.02, corte + self.t(ACHATA + PONTO), idade);
            if clarao > 0.0 {
                let r = 0.22;
                sprite(lote, c, v.direita * r, v.cima * r, FORMA_BRILHO, [255, 255, 255, 255], 1.0, 0.0, [0; 4]);
            }
            lote.fechar(inicio, Tex::Ui, Camada::Brilho);
        }
    }
}
