//! Ordem dos quads translúcidos de cada seção (gelo, vidro colorido, água, slime), como o
//! `RenderChunk.resortTransparency` / `WorldRenderer.sortQuads` do jogo: dentro da seção, o quad mais longe do
//! olho é desenhado primeiro. Sem isso a ordem é a da montagem da malha, e com a mistura de alfa uma face de trás
//! desenhada depois cobre a da frente (o "xadrez" no gelo e no vidro).

use glam::Vec3;
use mc_world::mesh::{Geometry, Vertex};

/// Olho que andou mais que isso (ao quadrado, em blocos) desde a última ordem pede outra (`RenderGlobal`: 1 bloco).
pub const RESORT_DIST2: f32 = 1.0;

/// Seções reordenadas por quadro, as mais perto primeiro (`RenderGlobal` faz 15 por movimento).
pub const RESORT_POR_QUADRO: usize = 15;

/// Cópia na CPU da camada translúcida de uma seção, para reordenar os índices quando o olho anda.
pub struct Ordenavel {
    /// Centro de cada quad (média dos 6 índices: o centro exato num paralelogramo).
    centros: Vec<Vec3>,
    /// Índices como saíram da malha, 6 por quad.
    indices: Vec<u32>,
    /// Olho da última ordem.
    pub olho: Vec3,
}

impl Ordenavel {
    /// `None` se os índices não vierem em grupos de 6 (geometria que não é de quads: fica na ordem da malha).
    pub fn new(g: &Geometry) -> Option<Self> {
        if g.indices.is_empty() || g.indices.len() % 6 != 0 {
            return None;
        }
        let centros = g.indices.chunks_exact(6).map(|q| centro(&g.vertices, q)).collect();
        Some(Self { centros, indices: g.indices.clone(), olho: Vec3::splat(f32::NAN) })
    }

    /// Precisa de outra ordem para o olho `eye`?
    pub fn velha(&self, eye: Vec3) -> bool {
        !(self.olho.distance_squared(eye) <= RESORT_DIST2)
    }

    /// Índices de trás para a frente vistos de `eye` (no `out` do rascunho, devolvido).
    pub fn ordenar<'r>(&mut self, eye: Vec3, r: &'r mut Rascunho) -> &'r [u32] {
        self.olho = eye;
        r.dist.clear();
        r.dist.extend(self.centros.iter().map(|c| c.distance_squared(eye)));
        r.ordem.clear();
        r.ordem.extend(0..self.centros.len() as u32);
        let d = &r.dist;
        // Estável: quads à mesma distância mantêm a ordem da malha e não piscam entre uma ordem e outra.
        r.ordem.sort_by(|&a, &b| d[b as usize].total_cmp(&d[a as usize]));
        r.out.clear();
        for &q in r.ordem.iter() {
            let i = q as usize * 6;
            r.out.extend_from_slice(&self.indices[i..i + 6]);
        }
        &r.out
    }
}

/// Vetores reaproveitados entre as ordens (sem alocar por seção a cada quadro).
#[derive(Default)]
pub struct Rascunho {
    dist: Vec<f32>,
    ordem: Vec<u32>,
    out: Vec<u32>,
}

fn centro(v: &[Vertex], q: &[u32]) -> Vec3 {
    let soma = q.iter().fold(Vec3::ZERO, |s, &i| s + Vec3::from(v[i as usize].pos));
    soma / q.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_em(g: &mut Geometry, y: f32) {
        let v = |x: f32, z: f32| Vertex { pos: [x, y, z], ..bytemuck::Zeroable::zeroed() };
        g.quad_fixed([v(0.0, 0.0), v(0.0, 1.0), v(1.0, 1.0), v(1.0, 0.0)]);
    }

    #[test]
    fn longe_primeiro_e_vira_quando_o_olho_passa_para_o_outro_lado() {
        let mut g = Geometry::default();
        quad_em(&mut g, 0.0); // quad 0, embaixo
        quad_em(&mut g, 1.0); // quad 1, em cima
        let mut s = Ordenavel::new(&g).unwrap();
        let mut r = Rascunho::default();

        // Olho acima: o de baixo (quad 0, vértices 0..4) vem primeiro.
        let out = s.ordenar(Vec3::new(0.5, 5.0, 0.5), &mut r);
        assert_eq!(out, &[0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);

        // Olho abaixo: o de cima primeiro.
        let out = s.ordenar(Vec3::new(0.5, -5.0, 0.5), &mut r);
        assert_eq!(out, &[4, 5, 6, 4, 6, 7, 0, 1, 2, 0, 2, 3]);
    }

    #[test]
    fn centro_exato_com_a_diagonal_trocada() {
        let mut g = Geometry::default();
        let v = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], ..bytemuck::Zeroable::zeroed() };
        let mut a = v(0.0, 0.0);
        a.light[2] = 0; // oclusão diferente força a diagonal 1-3 em `quad`
        let mut c = v(1.0, 1.0);
        c.light[2] = 0;
        let mut b = v(0.0, 1.0);
        b.light[2] = 255;
        let mut d = v(1.0, 0.0);
        d.light[2] = 255;
        g.quad([a, b, c, d]);
        let s = Ordenavel::new(&g).unwrap();
        assert!(s.centros[0].distance(Vec3::new(0.5, 0.0, 0.5)) < 1e-6);
    }

    #[test]
    fn so_reordena_depois_de_andar_um_bloco() {
        let mut g = Geometry::default();
        quad_em(&mut g, 0.0);
        let mut s = Ordenavel::new(&g).unwrap();
        assert!(s.velha(Vec3::ZERO), "nunca ordenado");
        let mut r = Rascunho::default();
        s.ordenar(Vec3::ZERO, &mut r);
        assert!(!s.velha(Vec3::new(0.9, 0.0, 0.0)));
        assert!(s.velha(Vec3::new(1.1, 0.0, 0.0)));
    }

    #[test]
    fn indices_fora_de_grupos_de_6_ficam_de_fora() {
        let g = Geometry { vertices: vec![bytemuck::Zeroable::zeroed(); 3], indices: vec![0, 1, 2] };
        assert!(Ordenavel::new(&g).is_none());
        assert!(Ordenavel::new(&Geometry::default()).is_none());
    }
}
