//! Água: o corpo vira líquido da cabeça para os pés e desaba no chão. A pele primeiro fica molhada e vítrea, depois
//! vira água de verdade (refrata o que está atrás, reflete o cenário, brilho do sol) e escorre para baixo, abrindo
//! para os lados. A massa que chega ao chão enche uma poça que se espalha com mola e amortecimento, de borda
//! irregular, contida pelas paredes e pela beira do chão. Pingos soltam do corpo enquanto derrete; o impacto da massa
//! espirra gotas (lentes esféricas que invertem o fundo) que caem com gravidade e, ao bater na poça, abrem ondas que o
//! shader desenha por pixel. No fim a poça seca das bordas para dentro e fica só a mancha molhada sumindo.
//!
//! Tudo é malha e shader próprios do passe de abate ([`mc_render::abate`]): nada de partícula nem bloco de água do jogo.

use glam::{Vec2, Vec3};
use mc_render::abate::{AbateLote, AbateVertice, Camada, FORMA_ANEL, MAX_ONDAS, MODO_AGUA, MODO_GOTA, MODO_POCA};
use mc_render::Tex;
use mc_world::mesh::Vertex;

use super::corpo::{snorm, u8n, vert, Corpo, Tri};
use super::{h, sai, sprite, suave, Efeito, Nascer, Relogio, Vista, TPS};

/// Gravidade das gotas (blocos/s²; um bloco = 1 m).
const G: f32 = 9.8;
/// A massa derretida desce mais devagar que a queda livre (coesão, escorre pelo próprio corpo).
const G_CORPO: f32 = 6.5;
/// A frente que derrete desce da cabeça (início) aos pés (fim), em segundos x duração.
const DERRETE: (f32, f32) = (0.15, 1.2);
/// A pele fica molhada e vítrea tanto antes da frente chegar (s).
const MOLHA_ANTES: f32 = 0.3;
/// Quanto o líquido abre para os lados enquanto cai (blocos, no fim da queda).
const ESPALHA: f32 = 0.5;
/// Raio da poça cheia por intensidade (blocos, vezes o tamanho).
const POCA_R: [f32; 3] = [0.95, 1.15, 1.45];
/// Espessura da lâmina d'água no meio (blocos).
const LAMINA: f32 = 0.035;
/// Malha da poça: anéis e setores (a borda é recortada por setor).
const ANEIS: usize = 18;
const SETORES: usize = 72;
/// A mancha molhada passa da borda da água (fração do raio).
const MOLHADO: f32 = 1.16;
/// A poça seca (das bordas para dentro) entre esses instantes; a mancha some até o fim.
const SECA: (f32, f32) = (3.3, 5.4);
const FIM: f32 = 6.0;
/// Mola da borda (1/s²) e amortecimento (1/s): espalha rápido, passa um pouco e volta.
const MOLA: f32 = 30.0;
const FREIO: f32 = 6.5;
/// Gotas vivas no máximo, gotas do espirro do impacto e pingos por tick enquanto derrete.
const GOTAS_MAX: [usize; 3] = [160, 280, 440];
const ESPIRRO: [usize; 3] = [42, 75, 120];
const PINGOS: [usize; 3] = [2, 3, 5];
/// Ondas de uma poça (as mais novas ficam).
const ONDAS: usize = 12;
/// Onda some depois de tanto tempo (s).
const ONDA_VIDA: f32 = 2.2;
/// Lado máximo de um triângulo do corpo depois de subdividido (o derretimento dobra a malha).
const PASSO_MALHA: f32 = 0.09;
const MAX_DIVISOES: usize = 8;

struct Gota {
    pos: Vec3,
    ant: Vec3,
    vel: Vec3,
    raio: f32,
}

/// Uma onda na poça: centro (xz), idade de nascimento (s) e amplitude (inclinação).
#[derive(Clone, Copy)]
struct Onda {
    c: Vec2,
    t0: f32,
    amp: f32,
}

pub struct Agua {
    corpo: Corpo,
    /// O corpo subdividido (o que se deforma).
    tris: Vec<Tri>,
    rel: Relogio,
    semente: u64,
    duracao: f32,
    tamanho: f32,
    intensidade: usize,
    /// Centro (xz) e altura do chão onde a poça assenta; `achado` depois do primeiro tick.
    centro: Vec2,
    chao: f32,
    achado: bool,
    /// Até onde a água vai em cada setor (parede ou beira do chão).
    limite: [f32; SETORES],
    /// Forma da borda: fases dos lóbulos (sorteadas).
    fases: [f32; 5],
    raio: f32,
    raio_ant: f32,
    raio_vel: f32,
    /// Volume que já chegou ao chão (0..1) no tick.
    volume: f32,
    espirrou: bool,
    /// Idade do baque da massa no chão (o anel de espuma).
    baque: f32,
    gotas: Vec<Gota>,
    ondas: Vec<Onda>,
    /// Luz do chão (céu, bloco, brilho) para a poça e as gotas.
    luz: [u8; 3],
    /// Contador de sorteios (cada gota nova pega números novos).
    sorteios: u64,
}

impl Agua {
    pub fn novo(corpo: Corpo, n: &Nascer) -> Self {
        let tris = subdividir(&corpo.tris, PASSO_MALHA);
        let luz = corpo
            .tris
            .iter()
            .flat_map(|t| t.v.iter())
            .min_by(|a, b| a.pos[1].total_cmp(&b.pos[1]))
            .map_or([240, 0, 255], |v| [v.light[0], v.light[1], v.light[2]]);
        let fases = [0, 1, 2, 3, 4].map(|k| h(n.semente ^ 0xA6A, k) * std::f32::consts::TAU);
        let centro = Vec2::new(corpo.pes.x, corpo.pes.z);
        let chao = corpo.pes.y;
        Self {
            tris,
            rel: Relogio::novo(FIM * n.duracao, n.pino),
            semente: n.semente,
            duracao: n.duracao,
            tamanho: n.tamanho,
            intensidade: n.intensidade.min(2) as usize,
            centro,
            chao,
            achado: false,
            limite: [f32::MAX; SETORES],
            fases,
            raio: 0.0,
            raio_ant: 0.0,
            raio_vel: 0.0,
            volume: 0.0,
            espirrou: false,
            baque: -1.0,
            gotas: Vec::new(),
            ondas: Vec::new(),
            luz,
            sorteios: 0,
            corpo,
        }
    }

    fn t(&self, x: f32) -> f32 {
        x * self.duracao
    }

    fn sorte(&mut self) -> f32 {
        self.sorteios += 1;
        h(self.semente ^ 0x6074, self.sorteios)
    }

    fn raio_cheio(&self) -> f32 {
        POCA_R[self.intensidade] * self.tamanho
    }

    /// Instante em que a frente derrete a altura relativa `r` (com um ruído suave `nz` em 0..1).
    fn derrete_em(&self, r: f32, nz: f32) -> f32 {
        self.t(DERRETE.0) + (1.0 - r.clamp(0.0, 1.0)) * self.t(DERRETE.1 - DERRETE.0) + (nz - 0.5) * 0.2 * self.duracao
    }

    /// Fração do corpo (por altura) que já chegou ao chão na idade dada.
    fn volume_em(&self, idade: f32) -> f32 {
        let alt = (self.corpo.max.y - self.chao).max(0.2);
        let n = 24;
        (0..n)
            .map(|k| {
                let r = (k as f32 + 0.5) / n as f32;
                let desce = self.derrete_em(r, 0.5) + (2.0 * r * alt / G_CORPO).sqrt();
                suave(desce - 0.05, desce + 0.2, idade)
            })
            .sum::<f32>()
            / n as f32
    }

    /// Quanto a poça já secou (0..1).
    fn seca(&self, idade: f32) -> f32 {
        suave(self.t(SECA.0), self.t(SECA.1), idade)
    }

    /// Raio da borda no ângulo `a` com o raio médio `r` (lóbulos e dedos que crescem; contido pelo terreno).
    fn borda(&self, a: f32, r: f32, setor: usize) -> f32 {
        let f = &self.fases;
        let dedos = suave(0.3, 1.0, r / self.raio_cheio().max(0.01));
        let forma = 1.0 + 0.09 * (2.0 * a + f[0]).sin() + 0.06 * (3.0 * a + f[1]).sin() + 0.03 * (5.0 * a + f[2]).sin() + dedos * (0.018 * (9.0 * a + f[3]).sin() + 0.01 * (14.0 * a + f[4]).sin());
        (r * forma).min(self.limite[setor])
    }

    /// Onde fica o vértice `p` do corpo na idade dada: posição, molhado (0..1), líquido (0..1) e sumiço (0..1).
    fn deformar(&self, p: Vec3, n: Vec3, idade: f32) -> (Vec3, f32, f32, f32) {
        let s = self.semente as f32 * 0.37;
        let nz = 0.5 + 0.25 * ((p.x * 7.1 + p.z * 3.3 + s).sin() + (p.y * 5.3 - p.x * 4.1 + p.z * 2.7 + s * 1.7).sin());
        let r = self.corpo.rel(p);
        let a = idade - self.derrete_em(r, nz);
        let molhado = suave(-MOLHA_ANTES * self.duracao, 0.0, a);
        let liquido = suave(-0.05, 0.25, a);
        let altura = (p.y - self.chao).max(0.0);
        let queda = if a > 0.0 { 0.5 * G_CORPO * a * a } else { 0.0 };
        // Antes de cair, a parte já mole cede um pouco (escorre).
        let cede = liquido * 0.06 * (1.0 + nz);
        let k = ((queda + cede) / altura.max(0.02)).min(1.0);
        let y = self.chao + 0.02 + altura * (1.0 - k);
        let radial = Vec2::new(p.x - self.centro.x, p.z - self.centro.y);
        let dir = radial.try_normalize().unwrap_or_else(|| Vec2::from_angle(nz * std::f32::consts::TAU));
        let abre = ESPALHA * self.tamanho * k.powf(1.3) * (0.55 + 0.9 * nz);
        let xz = self.centro + radial * (1.0 + 0.3 * k) + dir * abre;
        // Tremor de gelatina na superfície que já é líquida e ainda não desabou.
        let tremor = (idade * 14.0 + p.y * 9.0 + nz * 6.0).sin() * 0.022 * liquido * (1.0 - k);
        let pos = Vec3::new(xz.x, y, xz.y) + n * tremor;
        let some = suave(0.82, 1.0, k);
        (pos, molhado, liquido, some)
    }

    /// Primeiro tick: acha o chão sob a vítima e até onde a água vai em cada direção.
    fn achar_chao(&mut self, solido: &dyn Fn(i32, i32, i32) -> bool) {
        self.achado = true;
        let (fx, fz) = (self.corpo.pes.x.floor() as i32, self.corpo.pes.z.floor() as i32);
        let y0 = (self.corpo.pes.y + 0.01).floor() as i32;
        if let Some(by) = (0..10).map(|d| y0 - 1 - d).find(|&by| solido(fx, by, fz)) {
            self.chao = (by + 1) as f32;
        }
        let piso = self.chao.round() as i32;
        let longe = self.raio_cheio() * MOLHADO * 1.45;
        for (j, lim) in self.limite.iter_mut().enumerate() {
            let a = j as f32 / SETORES as f32 * std::f32::consts::TAU;
            let d = Vec2::from_angle(a);
            let mut r = 0.0;
            while r < longe {
                let q = self.centro + d * (r + 0.06);
                let (x, z) = (q.x.floor() as i32, q.y.floor() as i32);
                if solido(x, piso, z) || !solido(x, piso - 1, z) {
                    break;
                }
                r += 0.06;
            }
            *lim = r.max(0.05);
        }
    }

    fn nova_gota(&mut self, pos: Vec3, vel: Vec3, raio: f32) {
        if self.gotas.len() < GOTAS_MAX[self.intensidade] {
            self.gotas.push(Gota { pos, ant: pos, vel, raio: raio * self.tamanho.sqrt() });
        }
    }

    fn nova_onda(&mut self, c: Vec2, t0: f32, amp: f32) {
        if self.ondas.len() >= ONDAS {
            self.ondas.remove(0);
        }
        self.ondas.push(Onda { c, t0, amp });
    }

    /// O raio da poça interpolado no quadro, já com a secagem.
    fn raio_quadro(&self, p: f32, idade: f32) -> f32 {
        self.raio_ant + (self.raio - self.raio_ant) * p * (1.0 - 0.6 * self.seca(idade))
    }
}

impl Efeito for Agua {
    fn tick(&mut self, solido: &dyn Fn(i32, i32, i32) -> bool) {
        if !self.achado {
            self.achar_chao(solido);
        }
        if !self.rel.avancar() {
            return;
        }
        let dt = 1.0 / TPS;
        let idade = self.rel.ticks as f32 / TPS;
        let volume = self.volume_em(idade);
        let entrou = volume - self.volume;
        self.volume = volume;
        // A borda corre atrás do volume que chegou (área ~ volume), com mola: avança, passa um pouco e assenta.
        let alvo = self.raio_cheio() * volume.sqrt() * (0.8 + 0.2 * suave(self.t(1.2), self.t(3.0), idade));
        self.raio_ant = self.raio;
        self.raio_vel += ((alvo - self.raio) * MOLA - self.raio_vel * FREIO) * dt;
        self.raio = (self.raio + self.raio_vel * dt).max(0.0);
        // A massa batendo no chão: ondas no meio e, no primeiro baque forte, o espirro.
        if entrou > 0.004 {
            let (a, d) = (self.sorte() * std::f32::consts::TAU, self.sorte() * 0.25);
            self.nova_onda(self.centro + Vec2::from_angle(a) * d, idade, (entrou * 9.0).min(0.9));
        }
        if !self.espirrou && volume > 0.28 {
            self.espirrou = true;
            self.baque = idade;
            self.nova_onda(self.centro, idade, 0.9);
            for _ in 0..ESPIRRO[self.intensidade] {
                let (a, r0, vh, vy, rg) = (self.sorte() * std::f32::consts::TAU, self.sorte(), self.sorte(), self.sorte(), self.sorte());
                let d = Vec2::from_angle(a);
                let o = self.centro + d * (0.15 + 0.25 * r0);
                let vel = Vec3::new(d.x, 0.0, d.y) * (1.0 + 2.4 * vh) * self.tamanho.sqrt() + Vec3::Y * (1.4 + 2.6 * vy * vy);
                self.nova_gota(Vec3::new(o.x, self.chao + 0.1, o.y), vel, 0.018 + 0.04 * rg * rg);
            }
        }
        // Pingos soltando do corpo na altura da frente.
        let (d0, d1) = (self.t(DERRETE.0), self.t(DERRETE.1));
        if idade > d0 && idade < d1 + 0.3 {
            let frente = 1.0 - ((idade - d0) / (d1 - d0)).clamp(0.0, 1.0);
            let y = self.corpo.min.y + self.corpo.altura() * frente;
            let meia = ((self.corpo.max.x - self.corpo.min.x).max(self.corpo.max.z - self.corpo.min.z) * 0.5).max(0.15);
            for _ in 0..PINGOS[self.intensidade] {
                let (a, r, rg, v) = (self.sorte() * std::f32::consts::TAU, self.sorte(), self.sorte(), self.sorte());
                let d = Vec2::from_angle(a);
                let o = self.centro + d * meia * (0.5 + 0.6 * r);
                let vel = Vec3::new(d.x, 0.0, d.y) * (0.3 + 0.7 * v) - Vec3::Y * 0.4;
                self.nova_gota(Vec3::new(o.x, y, o.y), vel, 0.014 + 0.022 * rg);
            }
        }
        // As gotas: gravidade, um pouco de arrasto; batendo na poça abrem onda (e, fortes, espirram de novo).
        let raio = self.raio;
        let mut pousos: Vec<(Vec3, f32, f32)> = Vec::new();
        self.gotas.retain_mut(|g| {
            g.ant = g.pos;
            g.vel.y -= G * dt;
            g.vel *= 1.0 - 0.6 * dt;
            let np = g.pos + g.vel * dt;
            let piso = solido(np.x.floor() as i32, np.y.floor() as i32, np.z.floor() as i32);
            if piso || np.y < self.chao - 6.0 {
                pousos.push((g.pos, g.vel.length(), g.raio));
                return false;
            }
            g.pos = np;
            true
        });
        for (p, v, r) in pousos {
            let c = Vec2::new(p.x, p.z);
            if c.distance(self.centro) > raio * 1.05 + 0.1 {
                continue;
            }
            self.nova_onda(c, idade, (v * r * 3.2).clamp(0.08, 0.55));
            if v > 3.2 && r > 0.03 {
                for _ in 0..2 {
                    let (a, s) = (self.sorte() * std::f32::consts::TAU, self.sorte());
                    let d = Vec2::from_angle(a);
                    self.nova_gota(Vec3::new(p.x, self.chao + 0.06, p.z), Vec3::new(d.x * 0.6, 1.2 + 0.8 * s, d.y * 0.6), r * 0.45);
                }
            }
        }
        self.ondas.retain(|o| idade - o.t0 < ONDA_VIDA);
    }

    fn acabou(&self) -> bool {
        self.rel.acabou()
    }

    fn desenhar(&self, v: &Vista, lote: &mut AbateLote) {
        let idade = self.rel.idade(v.parcial);
        let p = self.rel.parcial(v.parcial);
        lote.usa_copia = true;
        let semente = u8n(h(self.semente, 3));
        // 1. O corpo virando água (enquanto sobra algo em pé).
        if idade < self.t(DERRETE.1) + 1.2 {
            for (ti, &tex) in self.corpo.texs.iter().enumerate() {
                let inicio = lote.abrir();
                for t in self.tris.iter().filter(|t| t.tex as usize == ti) {
                    let n = t.normal();
                    let ds = [0, 1, 2].map(|k| self.deformar(t.p(k), n, idade));
                    if ds.iter().all(|d| d.3 >= 1.0) {
                        continue;
                    }
                    // Normal da face já deformada (o líquido escorrendo inclina a superfície).
                    let nd = (ds[1].0 - ds[0].0).cross(ds[2].0 - ds[0].0).normalize_or(n);
                    let vs = [0, 1, 2].map(|k| {
                        let (pos, molhado, liquido, some) = ds[k];
                        vert(&t.v[k], pos, t.v[k].uv, nd, MODO_AGUA, [molhado, liquido, idade, some], [semente, 0, 0, 0])
                    });
                    lote.tri(vs);
                }
                lote.fechar(inicio, tex, Camada::Solido);
            }
        }
        // 2. A poça.
        let r = self.raio_quadro(p, idade);
        if r > 0.02 {
            self.desenhar_poca(lote, r, idade, semente);
        }
        // 3. As gotas: lentes esticadas na direção do movimento.
        let inicio = lote.abrir();
        for g in &self.gotas {
            let pos = g.ant.lerp(g.pos, p);
            let para_olho = (v.olho - pos).normalize_or(Vec3::Z);
            let vel = g.vel - para_olho * g.vel.dot(para_olho);
            let ao_longo = vel.try_normalize().unwrap_or(v.cima);
            let lado = para_olho.cross(ao_longo).normalize_or(v.direita);
            let estica = 1.0 + (vel.length() * 0.045).min(1.6);
            let (ex, ey) = (ao_longo * g.raio * estica, lado * g.raio);
            let normal = snorm(ao_longo);
            let c = |sx: f32, sy: f32| AbateVertice {
                pos: (pos + ex * sx + ey * sy).into(),
                uv: [0.0; 2],
                normal,
                cor: [255; 4],
                luz: [self.luz[0], self.luz[1], self.luz[2], 0],
                info: [sx, sy, estica, 0.0],
                info2: [semente, 0, 0, 0],
                modo: MODO_GOTA,
            };
            lote.quad([c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)]);
        }
        lote.fechar(inicio, Tex::Ui, Camada::Solido);
        // 4. O anel de espuma do baque, deitado no chão.
        let inicio = lote.abrir();
        let baque = idade - self.baque;
        if self.espirrou && (0.0..0.7).contains(&baque) {
            let x = baque / 0.7;
            let raio = (0.25 + 0.9 * sai(x)) * self.tamanho;
            let c = Vec3::new(self.centro.x, self.chao + 0.05, self.centro.y);
            sprite(lote, c, Vec3::X * raio, Vec3::Z * raio, FORMA_ANEL, [220, 236, 245, u8n((1.0 - x) * 0.35)], 0.0, 0.0, [u8n(0.08), 0, 0, semente]);
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
        // As ondas vão para o shader da poça (idade de cada uma no quadro).
        for o in &self.ondas {
            if lote.ondas.len() < MAX_ONDAS {
                lote.ondas.push([o.c.x, o.c.y, (idade - o.t0).max(0.0), o.amp]);
            }
        }
    }
}

impl Agua {
    /// A poça: anéis do centro à borda (lâmina abaulada, menisco na beira) e um anel de chão molhado por fora.
    fn desenhar_poca(&self, lote: &mut AbateLote, r: f32, idade: f32, semente: u8) {
        let seca = self.seca(idade);
        // Fim: a mancha molhada esmaece.
        let some = suave(self.t(SECA.1) - 0.2, self.t(FIM), idade);
        let lamina = LAMINA * self.volume.max(0.15) * (1.0 - 0.85 * seca);
        let base = self.chao + 0.012;
        let luz = [self.luz[0], self.luz[1], self.luz[2], 0];
        let inicio = lote.abrir();
        let v0 = lote.verts.len() as u32;
        let vert_poca = |pos: Vec3, n: Vec3, u: f32, h: f32| AbateVertice {
            pos: pos.into(),
            uv: [0.0; 2],
            normal: snorm(n),
            cor: [255; 4],
            luz,
            info: [h, u, seca, some],
            info2: [semente, 0, 0, 0],
            modo: MODO_POCA,
        };
        // Centro.
        let c3 = Vec3::new(self.centro.x, base + lamina, self.centro.y);
        lote.verts.push(vert_poca(c3, Vec3::Y, 0.0, lamina));
        // Anéis da água (1..=ANEIS) e da mancha molhada (mais 2).
        let aneis = ANEIS + 2;
        for i in 1..=aneis {
            let u = if i <= ANEIS { i as f32 / ANEIS as f32 } else { 1.0 + (MOLHADO - 1.0) * (i - ANEIS) as f32 / 2.0 };
            for j in 0..SETORES {
                let a = j as f32 / SETORES as f32 * std::f32::consts::TAU;
                let d = Vec2::from_angle(a);
                // A mancha molhada não passa do limite do terreno; a água recua dele um pouco.
                let lim = self.limite[j];
                let re = self.borda(a, r, j).min(lim);
                let raio = (re * u).min(lim);
                // Perfil da lâmina: chata no meio, menisco arredondado na beira.
                let (hh, inclina) = if u < 1.0 {
                    let w = 1.0 - u.powi(6);
                    (lamina * w.max(0.0).sqrt(), lamina * 3.0 * u.powi(5) / w.max(0.02).sqrt() / re.max(0.05))
                } else {
                    (0.0, 0.0)
                };
                let n = (Vec3::Y + Vec3::new(d.x, 0.0, d.y) * inclina).normalize();
                let q = self.centro + d * raio;
                lote.verts.push(vert_poca(Vec3::new(q.x, base + hh, q.y), n, u, hh));
            }
        }
        // Índices: leque no centro, faixas entre anéis.
        for j in 0..SETORES as u32 {
            let k = (j + 1) % SETORES as u32;
            lote.indices.extend_from_slice(&[v0, v0 + 1 + k, v0 + 1 + j]);
        }
        for i in 0..(aneis - 1) as u32 {
            let a = v0 + 1 + i * SETORES as u32;
            let b = a + SETORES as u32;
            for j in 0..SETORES as u32 {
                let k = (j + 1) % SETORES as u32;
                lote.indices.extend_from_slice(&[a + j, a + k, b + k, a + j, b + k, b + j]);
            }
        }
        lote.fechar(inicio, Tex::Ui, Camada::Brilho);
    }
}

/// Subdivide cada triângulo até o lado ficar menor que `passo` (no máximo [`MAX_DIVISOES`] por lado).
pub(crate) fn subdividir(tris: &[Tri], passo: f32) -> Vec<Tri> {
    let mut out = Vec::with_capacity(tris.len() * 8);
    for t in tris {
        let lado = (0..3).map(|k| t.p(k).distance(t.p((k + 1) % 3))).fold(0.0, f32::max);
        let n = ((lado / passo).ceil() as usize).clamp(1, MAX_DIVISOES);
        if n == 1 {
            out.push(*t);
            continue;
        }
        let ponto = |i: usize, j: usize| -> Vertex {
            let (a, b) = (i as f32 / n as f32, j as f32 / n as f32);
            let w = [1.0 - a - b, a, b];
            let mut v = t.v[0];
            v.pos = [0, 1, 2].map(|c| t.v[0].pos[c] * w[0] + t.v[1].pos[c] * w[1] + t.v[2].pos[c] * w[2]);
            v.uv = [0, 1].map(|c| t.v[0].uv[c] * w[0] + t.v[1].uv[c] * w[1] + t.v[2].uv[c] * w[2]);
            v
        };
        for i in 0..n {
            for j in 0..(n - i) {
                out.push(Tri { v: [ponto(i, j), ponto(i + 1, j), ponto(i, j + 1)], tex: t.tex });
                if i + j + 1 < n {
                    out.push(Tri { v: [ponto(i + 1, j), ponto(i + 1, j + 1), ponto(i, j + 1)], tex: t.tex });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Tri {
        let v = |p: [f32; 3]| Vertex { pos: p, uv: [p[0], p[1]], color: [255; 4], light: [240, 0, 255, 0] };
        Tri { v: [v(a), v(b), v(c)], tex: 0 }
    }

    #[test]
    fn subdividir_mantem_a_area_e_o_lado() {
        let t = tri([0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]);
        let s = subdividir(&[t], 0.1);
        // Lado maior = hipotenusa 0,707: 8 divisões por lado, 64 triângulos.
        assert_eq!(s.len(), 64);
        let area: f32 = s.iter().map(Tri::area).sum();
        assert!((area - t.area()).abs() < 1e-5);
        assert!(s.iter().all(|x| (0..3).all(|k| x.p(k).distance(x.p((k + 1) % 3)) <= 0.1 * 1.5)));
        // Mesma orientação (a normal não vira).
        assert!(s.iter().all(|x| x.normal().dot(t.normal()) > 0.99));
    }

    #[test]
    fn subdividir_tem_teto() {
        let t = tri([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]);
        assert_eq!(subdividir(&[t], 0.1).len(), MAX_DIVISOES * MAX_DIVISOES);
    }
}
