//! Vidro: a vítima congela a partir do ponto do golpe, racha como espelho (rachaduras grossas primeiro, finas
//! depois), vira espelho e estoura em cacos com espessura que refletem e refratam o cenário, giram, quicam no chão,
//! deitam e somem pontilhados.

use glam::{Quat, Vec3};
use mc_render::abate::{AbateLote, Camada, FORMA_ESTRELA, FORMA_NEVOA, LATERAL, MODO_CACO};
use mc_render::Tex;

use super::corpo::{u8n, vert, Corpo};
use super::{dir_golpe, h, sai, sprite, suave, Efeito, Nascer, Relogio, Vista, TPS};

/// Linha do tempo (s, vezes a duração do menu).
const T_RACHA: f32 = 0.12;
const T_ESPELHO: (f32, f32) = (0.32, 0.62);
const T_TREME: f32 = 0.45;
const T_ESTOURO: f32 = 0.7;
const T_SOME: (f32, f32) = (1.9, 2.5);
const SOME_DURA: f32 = 0.35;
const FIM: f32 = 2.9;
/// Velocidades das frentes (blocos por segundo): o gelo e as rachaduras andam a partir do golpe.
const VEL_GELO: f32 = 6.5;
const VEL_RACHA: f32 = 4.5;
/// Atraso das rachaduras finas sobre as grossas.
const ATRASO_FINA: f32 = 0.14;
/// Física dos cacos (blocos/s², fração por tick).
const GRAVIDADE: f32 = 20.0;
const ARRASTO: f32 = 0.985;
const QUIQUE: f32 = 0.32;
const ATRITO: f32 = 0.55;
/// Abaixo disso (blocos/s) o caco para de quicar.
const PARA: f32 = 0.7;
/// Fração do giro que vai deitando o caco no chão a cada tick.
const DEITA: f32 = 0.35;
/// Espessura do vidro (menor que a folga de 0,5 px entre a pele e a segunda camada da skin).
const ESPESSURA: f32 = 0.022;
/// Tamanho dos cacos (área alvo, blocos²) e teto por intensidade.
const AREA_ALVO: [f32; 3] = [0.02, 0.009, 0.0045];
const MAX_CACOS: [usize; 3] = [450, 1000, 1800];
/// Divisões até a rachadura ser "grossa" (as primeiras aparecem antes).
const NIVEL_GROSSO: u8 = 2;
/// Nível das arestas do próprio modelo (as quinas das caixas): só aparecem no estouro.
const NIVEL_MODELO: u8 = 2;
/// Brilhos de reflexo que piscam nos cacos em voo e névoa fria do estouro.
const BRILHOS: usize = 28;
const NEVOAS: usize = 9;

#[derive(Clone, Copy, Debug)]
struct Ponto {
    p: Vec3,
    uv: [f32; 2],
}

struct Caco {
    tex: u8,
    /// Vértices relativos ao centro do caco, na pose de repouso.
    p: [Vec3; 3],
    uv: [[f32; 2]; 3],
    n: Vec3,
    /// Vértice de onde vem a cor da face e a luz.
    base: mc_world::mesh::Vertex,
    /// Nível de cada aresta (oposta ao vértice i): 0 grossa, 1 fina, 2 do modelo.
    nivel: [u8; 3],
    /// Distância ao ponto do golpe.
    d: f32,
    semente: f32,
    pos: Vec3,
    ant: Vec3,
    rot: Quat,
    rot_ant: Quat,
    vel: Vec3,
    giro: Vec3,
    parado: bool,
}

pub struct Vidro {
    corpo: Corpo,
    cacos: Vec<Caco>,
    rel: Relogio,
    golpe: Vec3,
    impacto: Vec3,
    duracao: f32,
    semente: u64,
    estourou: bool,
}

/// Divide um triângulo pela aresta mais longa até a área alvo (com sorte no corte, para não sair uma grade).
fn quebrar(semente: u64, pts: [Ponto; 3], alvo: f32, saida: &mut Vec<([Ponto; 3], [u8; 3])>) {
    let mut pilha = vec![(pts, [NIVEL_MODELO; 3], 0u8, 0u64)];
    while let Some((t, niv, prof, chave)) = pilha.pop() {
        let area = (t[1].p - t[0].p).cross(t[2].p - t[0].p).length() * 0.5;
        let sorte = h(semente, chave.wrapping_mul(31).wrapping_add(7));
        if area <= alvo * (0.6 + sorte * 0.8) || prof > 14 {
            saida.push((t, niv));
            continue;
        }
        // A aresta mais longa é a oposta ao vértice k.
        let comp = |i: usize| (t[(i + 1) % 3].p - t[(i + 2) % 3].p).length_squared();
        let k = (0..3).max_by(|&a, &b| comp(a).total_cmp(&comp(b))).unwrap_or(0);
        let (k1, k2) = ((k + 1) % 3, (k + 2) % 3);
        let f = 0.32 + 0.36 * h(semente, chave.wrapping_mul(17).wrapping_add(3));
        let m = Ponto { p: t[k1].p.lerp(t[k2].p, f), uv: [t[k1].uv[0] + (t[k2].uv[0] - t[k1].uv[0]) * f, t[k1].uv[1] + (t[k2].uv[1] - t[k1].uv[1]) * f] };
        let nova = if prof < NIVEL_GROSSO { 0 } else { 1 };
        let filho = |c: u64| chave.wrapping_mul(2654435761).wrapping_add(c);
        // [k, k1, m]: oposta a k = parte da aresta antiga; oposta a k1 = a nova; oposta a m = a de k-k1.
        pilha.push(([t[k], t[k1], m], [niv[k], nova, niv[k2]], prof + 1, filho(1)));
        // [k, m, k2]: oposta a k = a outra parte; oposta a m = a de k-k2; oposta a k2 = a nova.
        pilha.push(([t[k], m, t[k2]], [niv[k], niv[k1], nova], prof + 1, filho(2)));
    }
}

impl Vidro {
    /// Área somada dos cacos (teste: o estouro não pode perder pedaço do corpo).
    #[cfg(test)]
    pub fn area_cacos(&self) -> f32 {
        self.cacos.iter().map(|c| (c.p[1] - c.p[0]).cross(c.p[2] - c.p[0]).length() * 0.5).sum()
    }

    pub fn novo(corpo: Corpo, n: &Nascer) -> Self {
        let i = n.intensidade.min(2) as usize;
        let golpe = dir_golpe(n.matador, corpo.pes);
        // O golpe pega no peito, do lado de quem bateu.
        let c = corpo.centro();
        let impacto = Vec3::new(c.x, corpo.min.y + corpo.altura() * 0.62, c.z) - golpe * ((corpo.max.x - corpo.min.x).max(corpo.max.z - corpo.min.z) * 0.5);
        let area_total: f32 = corpo.tris.iter().map(|t| t.area()).sum();
        let alvo = (AREA_ALVO[i] * n.tamanho * n.tamanho).max(area_total / MAX_CACOS[i] as f32 * 0.5);
        let mut partes = Vec::new();
        let mut cacos = Vec::new();
        for (ti, t) in corpo.tris.iter().enumerate() {
            partes.clear();
            let pts = [0, 1, 2].map(|k| Ponto { p: t.p(k), uv: t.v[k].uv });
            quebrar(n.semente.wrapping_add(ti as u64 * 977), pts, alvo, &mut partes);
            // Sem orçamento para os pedaços: o triângulo sai inteiro (nada do corpo some no estouro).
            if cacos.len() + partes.len() > MAX_CACOS[i] * 2 {
                partes.clear();
                partes.push((pts, [NIVEL_MODELO; 3]));
            }
            let nrm = t.normal();
            for (pts, nivel) in &partes {
                let centro = (pts[0].p + pts[1].p + pts[2].p) / 3.0;
                let k = cacos.len() as u64;
                cacos.push(Caco {
                    tex: t.tex,
                    p: [pts[0].p - centro, pts[1].p - centro, pts[2].p - centro],
                    uv: [pts[0].uv, pts[1].uv, pts[2].uv],
                    n: nrm,
                    base: t.v[0],
                    nivel: *nivel,
                    d: centro.distance(impacto),
                    semente: h(n.semente ^ 0xCAC0, k),
                    pos: centro,
                    ant: centro,
                    rot: Quat::IDENTITY,
                    rot_ant: Quat::IDENTITY,
                    vel: Vec3::ZERO,
                    giro: Vec3::ZERO,
                    parado: false,
                });
            }
        }
        let duracao = n.duracao;
        Self { corpo, cacos, rel: Relogio::novo(FIM * duracao, n.pino), golpe, impacto, duracao, semente: n.semente, estourou: false }
    }

    fn estourar(&mut self) {
        let c = self.corpo.centro();
        let alt = self.corpo.altura();
        for (k, q) in self.cacos.iter_mut().enumerate() {
            let s = |j: u64| h(self.semente ^ 0x0E57, k as u64 * 8 + j);
            let lado = Vec3::new(q.pos.x - c.x, 0.0, q.pos.z - c.z).normalize_or(q.n);
            let rel = ((q.pos.y - self.corpo.min.y) / alt).clamp(0.0, 1.0);
            // Perto do golpe sai mais forte, para longe de quem bateu.
            let perto = (1.6 - q.d).clamp(0.3, 1.6);
            q.vel = lado * (1.0 + 2.2 * s(0)) + self.golpe * (1.2 + 2.0 * s(1)) * perto + Vec3::Y * (1.0 + 3.0 * s(2)) * (0.5 + rel) + q.n * 0.8;
            let eixo = Vec3::new(s(3) - 0.5, s(4) - 0.5, s(5) - 0.5).normalize_or(Vec3::X);
            q.giro = eixo * (6.0 + 14.0 * s(6));
        }
        self.estourou = true;
    }

    /// Fase do estouro em segundos de idade.
    fn t(&self, x: f32) -> f32 {
        x * self.duracao
    }
}

impl Efeito for Vidro {
    fn tick(&mut self, solido: &dyn Fn(i32, i32, i32) -> bool) {
        if !self.rel.avancar() {
            return;
        }
        let idade = self.rel.ticks as f32 / TPS;
        if !self.estourou {
            if idade >= self.t(T_ESTOURO) {
                self.estourar();
            } else {
                return;
            }
        }
        let dt = 1.0 / TPS;
        let bloco = |p: Vec3| solido(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        for q in &mut self.cacos {
            q.ant = q.pos;
            q.rot_ant = q.rot;
            if q.parado {
                continue;
            }
            q.vel.y -= GRAVIDADE * dt;
            q.vel *= ARRASTO;
            let mut no_chao = false;
            for eixo in [1usize, 0, 2] {
                let mut np = q.pos;
                np[eixo] += q.vel[eixo] * dt;
                if !bloco(np) {
                    q.pos = np;
                    continue;
                }
                if eixo == 1 && q.vel.y < 0.0 {
                    q.pos.y = np.y.floor() + 1.0 + ESPESSURA;
                    q.vel.y = -q.vel.y * QUIQUE;
                    q.vel.x *= ATRITO;
                    q.vel.z *= ATRITO;
                    q.giro *= 0.5;
                    no_chao = true;
                    if q.vel.y < PARA {
                        q.vel.y = 0.0;
                    }
                } else {
                    q.vel[eixo] *= -0.3;
                }
            }
            q.rot = (Quat::from_scaled_axis(q.giro * dt) * q.rot).normalize();
            if no_chao {
                // Deita no chão: puxa a normal para cima (ou para baixo, o lado que estiver mais perto).
                let nw = q.rot * q.n;
                let alvo = if nw.y >= 0.0 { Vec3::Y } else { Vec3::NEG_Y };
                q.rot = (Quat::IDENTITY.slerp(Quat::from_rotation_arc(nw, alvo), DEITA) * q.rot).normalize();
                if q.vel.length() < PARA {
                    q.parado = true;
                    q.rot = (Quat::from_rotation_arc(q.rot * q.n, alvo) * q.rot).normalize();
                }
            }
        }
    }

    fn acabou(&self) -> bool {
        self.rel.acabou()
    }

    fn desenhar(&self, v: &Vista, lote: &mut AbateLote) {
        let idade = self.rel.idade(v.parcial);
        let p = self.rel.parcial(v.parcial);
        let espelho = suave(self.t(T_ESPELHO.0), self.t(T_ESPELHO.1), idade);
        let treme = suave(self.t(T_TREME), self.t(T_ESTOURO), idade) * (1.0 - suave(self.t(T_ESTOURO), self.t(T_ESTOURO) + 0.05, idade));
        let racha_brilho = 1.0 - 0.55 * suave(self.t(T_ESTOURO), self.t(T_ESTOURO) + 0.6, idade);
        lote.usa_copia = true;
        for (ti, &tex) in self.corpo.texs.iter().enumerate() {
            let inicio = lote.abrir();
            for q in self.cacos.iter().filter(|q| q.tex as usize == ti) {
                let some_em = self.t(T_SOME.0) + (self.t(T_SOME.1) - self.t(T_SOME.0)) * q.semente;
                let sumico = suave(some_em, some_em + SOME_DURA * self.duracao, idade);
                if sumico >= 1.0 {
                    continue;
                }
                let gelo = suave(0.0, 0.12, idade - q.d / VEL_GELO);
                // Cada aresta aparece quando a frente da rachadura passa (as finas depois, as do modelo no estouro).
                let t_racha = self.t(T_RACHA) + q.d / VEL_RACHA;
                let aparece = |nivel: u8| match nivel {
                    0 => idade >= t_racha,
                    1 => idade >= t_racha + ATRASO_FINA,
                    _ => idade >= self.t(T_ESTOURO),
                };
                let escondida = q.nivel.map(|n| if aparece(n) { 0.0 } else { 1.0 });
                let bary = |k: usize| {
                    let mut b = escondida;
                    b[k] += 1.0;
                    b
                };
                let pos = q.ant.lerp(q.pos, p) + q.n * ((idade * 95.0 + q.semente * 40.0).sin() * 0.006 * treme);
                let rot = q.rot_ant.slerp(q.rot, p);
                let nw = rot * q.n;
                let frente = q.p.map(|x| pos + rot * x);
                let tras = frente.map(|x| x - nw * ESPESSURA);
                let info2 = [u8n(gelo), u8n(espelho), u8n(sumico), u8n(q.semente)];
                let vf = |k: usize, at: Vec3, n: Vec3| {
                    let b = bary(k);
                    vert(&q.base, at, q.uv[k], n, MODO_CACO, [b[0], b[1], b[2], racha_brilho], info2)
                };
                lote.tri([vf(0, frente[0], nw), vf(1, frente[1], nw), vf(2, frente[2], nw)]);
                lote.tri([vf(0, tras[0], -nw), vf(2, tras[2], -nw), vf(1, tras[1], -nw)]);
                // A espessura: três faces laterais que brilham na borda.
                let centro = (frente[0] + frente[1] + frente[2]) / 3.0;
                for a in 0..3 {
                    let b = (a + 1) % 3;
                    let meio = (frente[a] + frente[b]) * 0.5;
                    let fora = (frente[b] - frente[a]).cross(nw).normalize_or(nw);
                    let fora = if fora.dot(meio - centro) < 0.0 { -fora } else { fora };
                    let vl = |k: usize, at: Vec3| vert(&q.base, at, q.uv[k], fora, MODO_CACO | LATERAL, [1.0, 1.0, 1.0, 0.0], info2);
                    lote.quad([vl(a, frente[a]), vl(b, frente[b]), vl(b, tras[b]), vl(a, tras[a])]);
                }
            }
            lote.fechar(inicio, tex, Camada::Solido);
        }
        self.brilhos(v, idade, lote);
    }
}

impl Vidro {
    /// O clarão do estouro, a névoa fria e os reflexos piscando nos cacos em voo.
    fn brilhos(&self, v: &Vista, idade: f32, lote: &mut AbateLote) {
        let t0 = self.t(T_ESTOURO);
        let inicio = lote.abrir();
        let clarao = idade - t0;
        if (0.0..0.3).contains(&clarao) {
            let k = 1.0 - clarao / 0.3;
            let r = 0.4 + 0.7 * sai(clarao / 0.3);
            sprite(lote, self.impacto, v.direita * r, v.cima * r, FORMA_ESTRELA, [200, 235, 255, u8n(k)], 1.0, 0.0, [0; 4]);
        }
        let c = self.corpo.centro();
        for k in 0..NEVOAS {
            let s = |j: u64| h(self.semente ^ 0x4E40, k as u64 * 4 + j);
            let ini = t0 + 0.05 * s(0);
            let x = (idade - ini) / (1.1 * self.duracao);
            if !(0.0..1.0).contains(&x) {
                continue;
            }
            let ang = s(1) * std::f32::consts::TAU;
            let at = c + Vec3::new(ang.cos(), (s(2) - 0.4) * 1.4, ang.sin()) * (0.25 + 0.9 * sai(x)) + Vec3::Y * 0.35 * x;
            let r = 0.45 + 0.9 * sai(x);
            let a = (1.0 - x) * (1.0 - x) * 0.2;
            sprite(lote, at, v.direita * r, v.cima * r, FORMA_NEVOA, [215, 232, 255, u8n(a)], 0.0, 0.55, [0, 0, 0, u8n(s(3))]);
        }
        if self.estourou {
            let passo = (self.cacos.len() / BRILHOS).max(1);
            for (k, q) in self.cacos.iter().step_by(passo).take(BRILHOS).enumerate() {
                // Pisca quando a face "pega o sol" (a fase gira com o caco).
                let fase = (idade * (7.0 + 9.0 * q.semente) + k as f32 * 1.7).sin();
                let a = suave(0.82, 1.0, fase) * (1.0 - suave(self.t(T_SOME.0), self.t(T_SOME.1), idade));
                if a <= 0.0 || q.parado {
                    continue;
                }
                let r = 0.16 + 0.1 * q.semente;
                sprite(lote, q.pos, v.direita * r, v.cima * r, FORMA_ESTRELA, [235, 248, 255, u8n(a)], 1.0, 0.0, [0; 4]);
            }
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
    }
}
