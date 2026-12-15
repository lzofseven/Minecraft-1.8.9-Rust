//! O corpo da vítima: a captura do modelo no quadro (o [`Palco`] que o `Entities::draw` preenche) e a malha
//! congelada que os efeitos desmontam ([`Corpo`]).

use std::collections::HashMap;

use glam::Vec3;
use mc_render::abate::{AbateLote, AbateVertice, Camada};
use mc_render::Tex;
use mc_world::mesh::{Geometry, Vertex};

/// Quem virou efeito some da tela só perto de onde morreu (renasceu longe = aparece de novo).
const ESCONDE_RAIO: f32 = 3.0;
/// Ticks que um corpo já removido pelo servidor espera a captura antes de sair da lista de vez.
pub const SEGURA_TICKS: u8 = 2;
/// Bits do id de textura que só dizem o passe do mundo (translúcido, aditivo, pontilhado).
const BITS_PASSE: u32 = crate::mobs::TRANSLUCENT | crate::mobs::ADDITIVE | mc_render::DITHER;

/// O modelo de uma vítima, desenhado num mapa à parte no quadro em que o efeito nasceu.
pub struct Captura {
    pub id: i32,
    /// Pés da vítima (interpolados no quadro).
    pub pos: Vec3,
    pub geo: HashMap<Tex, Geometry>,
}

/// Ponte entre o efeito e o desenho das entidades: quem precisa ser capturado, quem está escondido e quem só
/// pode sair da lista depois da captura (sumiu no mesmo tick em que morreu).
#[derive(Default)]
pub struct Palco {
    pedidos: Vec<i32>,
    pub capturas: Vec<Captura>,
    /// Escondidos: id, onde morreu e, depois do efeito, até que tick.
    ocultos: Vec<(i32, Vec3, Option<u64>)>,
    /// Removidos pelo servidor esperando a captura: id e ticks de espera.
    segurados: Vec<(i32, u8)>,
    /// Mapas devolvidos (reaproveitados na próxima captura).
    livres: Vec<HashMap<Tex, Geometry>>,
}

impl Palco {
    pub fn pedir(&mut self, id: i32) {
        if !self.pedidos.contains(&id) {
            self.pedidos.push(id);
        }
    }

    /// O desenho de `id` deve ir para a captura neste quadro?
    pub fn pedido(&self, id: i32) -> bool {
        self.pedidos.contains(&id)
    }

    /// Um mapa vazio para a captura.
    pub fn mapa(&mut self) -> HashMap<Tex, Geometry> {
        self.livres.pop().unwrap_or_default()
    }

    /// O modelo de `id` desenhado em `geo`; ela some da tela daqui em diante (perto de `pos`).
    pub fn capturar(&mut self, id: i32, pos: Vec3, geo: HashMap<Tex, Geometry>) {
        self.pedidos.retain(|&p| p != id);
        self.ocultos.retain(|o| o.0 != id);
        self.ocultos.push((id, pos, None));
        self.capturas.push(Captura { id, pos, geo });
    }

    /// `id`, em `pos`, está virando efeito (não desenhar)?
    pub fn oculto(&self, id: i32, pos: Vec3) -> bool {
        self.ocultos.iter().any(|&(i, p, _)| i == id && p.distance_squared(pos) < ESCONDE_RAIO * ESCONDE_RAIO)
    }

    /// O efeito de `id` não nasceu (ou foi descartado): volta a aparecer já.
    pub fn soltar(&mut self, id: i32) {
        self.ocultos.retain(|o| o.0 != id);
    }

    /// O efeito de `id` acabou: o corpo continua escondido até `ate` (o jogo ainda pode estar no tombo da morte).
    pub fn encerrar(&mut self, id: i32, ate: u64) {
        self.ocultos.iter_mut().filter(|o| o.0 == id).for_each(|o| o.2 = Some(ate));
    }

    /// Um tick: some com os escondidos vencidos e envelhece os segurados.
    pub fn tick(&mut self, tick: u64) {
        self.ocultos.retain(|o| o.2.is_none_or(|ate| tick < ate));
        self.segurados.iter_mut().for_each(|s| s.1 = s.1.saturating_add(1));
    }

    /// O pedido de `id` venceu sem captura.
    pub fn esquecer(&mut self, id: i32) {
        self.pedidos.retain(|&p| p != id);
    }

    /// `id` faz parte de um abate (pedido ou escondido): sem o puf de morte do jogo.
    pub fn envolve(&self, id: i32) -> bool {
        self.pedido(id) || self.ocultos.iter().any(|o| o.0 == id)
    }

    /// O S13 chegou para `id`: com a captura pendente ela fica na lista até ser desenhada (verdadeiro).
    pub fn segurar(&mut self, id: i32) -> bool {
        let segura = self.pedido(id);
        if segura && !self.segurados.iter().any(|s| s.0 == id) {
            self.segurados.push((id, 0));
        }
        segura
    }

    /// O próximo segurado que já pode sair (capturado, com o pedido vencido ou cansado de esperar um desenho que
    /// não vem: fora da vista, longe ou atrás de você).
    pub fn liberado(&mut self) -> Option<i32> {
        let i = self.segurados.iter().position(|&(id, espera)| !self.pedidos.contains(&id) || espera >= SEGURA_TICKS)?;
        let (id, _) = self.segurados.swap_remove(i);
        self.esquecer(id);
        Some(id)
    }

    /// Devolve o mapa de uma captura já usada.
    pub fn devolver(&mut self, mut c: Captura) {
        for g in c.geo.values_mut() {
            g.vertices.clear();
            g.indices.clear();
        }
        self.livres.push(c.geo);
    }

    /// Esquece tudo; os segurados ficam para o próximo `Entities::abate_soltar` tirá-los da lista.
    pub fn limpar(&mut self) {
        self.pedidos.clear();
        self.capturas.clear();
        self.ocultos.clear();
    }
}

/// Um triângulo do modelo capturado.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub v: [Vertex; 3],
    /// Índice da textura em [`Corpo::texs`].
    pub tex: u8,
}

impl Tri {
    pub fn p(&self, i: usize) -> Vec3 {
        Vec3::from(self.v[i].pos)
    }

    pub fn normal(&self) -> Vec3 {
        (self.p(1) - self.p(0)).cross(self.p(2) - self.p(0)).normalize_or(Vec3::Y)
    }

    pub fn area(&self) -> f32 {
        (self.p(1) - self.p(0)).cross(self.p(2) - self.p(0)).length() * 0.5
    }
}

/// O modelo congelado no instante da morte: triângulos (posições no mundo), texturas e a caixa.
pub struct Corpo {
    pub tris: Vec<Tri>,
    pub texs: Vec<Tex>,
    pub min: Vec3,
    pub max: Vec3,
    /// Pés da vítima.
    pub pes: Vec3,
}

impl Corpo {
    /// A malha da captura (sem as camadas aditivas e sem a tinta de dano); `None` se não sobrou nada.
    pub fn da_captura(c: &Captura) -> Option<Self> {
        let mut tris = Vec::new();
        let mut texs: Vec<Tex> = Vec::new();
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        // Ordem fixa das texturas (o mapa não tem ordem): o sorteio dos efeitos não muda de uma vez para outra.
        let mut chaves: Vec<&Tex> = c.geo.keys().collect();
        chaves.sort_by_key(|t| match t {
            Tex::Blocks => (0, 0),
            Tex::Ui => (1, 0),
            Tex::Custom(id) => (2, *id),
        });
        for tex in chaves {
            let geo = &c.geo[tex];
            let tex = match *tex {
                Tex::Custom(id) if id & crate::mobs::ADDITIVE != 0 => continue,
                Tex::Custom(id) => Tex::Custom(id & !BITS_PASSE),
                o => o,
            };
            if texs.len() > u8::MAX as usize {
                break;
            }
            let ti = texs.iter().position(|t| *t == tex).unwrap_or_else(|| {
                texs.push(tex);
                texs.len() - 1
            }) as u8;
            for t in geo.indices.chunks_exact(3) {
                let Some(v) = t.iter().map(|&i| geo.vertices.get(i as usize).copied()).collect::<Option<Vec<_>>>() else { continue };
                let mut v = [v[0], v[1], v[2]];
                for x in &mut v {
                    // Sem a tinta de dano (bit 7 e alfa no `w`).
                    x.light[3] = 0;
                    min = min.min(Vec3::from(x.pos));
                    max = max.max(Vec3::from(x.pos));
                }
                let tri = Tri { v, tex: ti };
                if tri.area() > 1e-7 {
                    tris.push(tri);
                }
            }
        }
        (!tris.is_empty()).then(|| Self { tris, texs, min, max, pes: c.pos })
    }

    pub fn centro(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn altura(&self) -> f32 {
        (self.max.y - self.min.y).max(0.1)
    }

    /// Altura relativa de um ponto (0 nos pés, 1 no topo).
    pub fn rel(&self, p: Vec3) -> f32 {
        (p.y - self.min.y) / self.altura()
    }

    /// Desenha o corpo inteiro com `f` deslocando cada vértice e dando os parâmetros do modo.
    pub fn desenhar(&self, lote: &mut AbateLote, mut f: impl FnMut(&Vertex, Vec3) -> AbateVertice) {
        for (ti, &tex) in self.texs.iter().enumerate() {
            let inicio = lote.abrir();
            for t in self.tris.iter().filter(|t| t.tex as usize == ti) {
                let n = t.normal();
                lote.tri([f(&t.v[0], n), f(&t.v[1], n), f(&t.v[2], n)]);
            }
            lote.fechar(inicio, tex, Camada::Solido);
        }
    }
}

/// Normal em snorm8.
pub fn snorm(n: Vec3) -> [i8; 4] {
    let q = |x: f32| (x.clamp(-1.0, 1.0) * 127.0).round() as i8;
    [q(n.x), q(n.y), q(n.z), 0]
}

/// 0..1 em unorm8.
pub fn u8n(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Um vértice do passe a partir de um vértice capturado (luz e sombra da face de lá).
pub fn vert(v: &Vertex, pos: Vec3, uv: [f32; 2], n: Vec3, modo: u32, info: [f32; 4], info2: [u8; 4]) -> AbateVertice {
    AbateVertice { pos: pos.into(), uv, normal: snorm(n), cor: v.color, luz: [v.light[0], v.light[1], v.light[2], 0], info, info2, modo }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(p: [f32; 3]) -> Vertex {
        Vertex { pos: p, uv: [0.0, 0.0], color: [255; 4], light: [255, 0, 255, 0x85] }
    }

    fn captura(id: i32) -> Captura {
        let mut geo = HashMap::new();
        geo.insert(Tex::Custom(7 | crate::mobs::TRANSLUCENT), Geometry { vertices: vec![v([0.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 2.0, 0.0])], indices: vec![0, 1, 2] });
        geo.insert(Tex::Custom(9 | crate::mobs::ADDITIVE), Geometry { vertices: vec![v([0.0, 5.0, 0.0]), v([1.0, 5.0, 0.0]), v([0.0, 6.0, 0.0])], indices: vec![0, 1, 2] });
        Captura { id, pos: Vec3::ZERO, geo }
    }

    #[test]
    fn corpo_tira_camadas_aditivas_e_a_tinta() {
        let c = Corpo::da_captura(&captura(1)).unwrap();
        assert_eq!(c.texs, vec![Tex::Custom(7)]);
        assert_eq!(c.tris.len(), 1);
        assert_eq!(c.tris[0].v[0].light[3], 0);
        assert_eq!(c.max.y, 2.0);
        assert!((c.rel(Vec3::new(0.0, 1.0, 0.0)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn captura_vazia_nao_vira_corpo() {
        let c = Captura { id: 1, pos: Vec3::ZERO, geo: HashMap::new() };
        assert!(Corpo::da_captura(&c).is_none());
    }

    #[test]
    fn palco_esconde_so_perto_e_segura_o_s13_ate_a_captura() {
        let mut p = Palco::default();
        p.pedir(5);
        assert!(p.pedido(5) && p.envolve(5));
        assert!(p.segurar(5));
        assert!(!p.segurar(6));
        assert_eq!(p.liberado(), None, "ainda sem captura");
        p.capturar(5, Vec3::new(10.0, 64.0, 0.0), HashMap::new());
        assert_eq!(p.liberado(), Some(5));
        assert_eq!(p.liberado(), None);
        assert!(p.oculto(5, Vec3::new(10.5, 64.0, 0.0)));
        assert!(!p.oculto(5, Vec3::new(30.0, 64.0, 0.0)), "renasceu longe");
        p.soltar(5);
        assert!(!p.oculto(5, Vec3::new(10.0, 64.0, 0.0)));
    }
}
