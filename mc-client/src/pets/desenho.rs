//! Geometria de uma caixa de pet: o cubo unitário do visual levado ao mundo pela matriz da peça, com a textura
//! do atlas e a luz difusa das entidades.

use super::texturas::{Atlas, Forma, Visual};
use glam::{DMat4, DVec3, Vec3};
use mc_world::mesh::{Geometry, Vertex};

/// As seis faces de uma caixa [min, max]: quatro cantos (de cima à esquerda, no sentido anti-horário visto de
/// fora), a normal e o índice do quadro (cima, baixo, norte, sul, oeste, leste).
fn faces(a: [f64; 3], b: [f64; 3]) -> [([[f64; 3]; 4], [f64; 3], usize); 6] {
    let ([x0, y0, z0], [x1, y1, z1]) = (a, b);
    [
        ([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], [0.0, 1.0, 0.0], 0),
        ([[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]], [0.0, -1.0, 0.0], 1),
        ([[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]], [0.0, 0.0, -1.0], 2),
        ([[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]], [0.0, 0.0, 1.0], 3),
        ([[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]], [-1.0, 0.0, 0.0], 4),
        ([[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]], [1.0, 0.0, 0.0], 5),
    ]
}

/// Transparência pontilhada (dithering) do pet: a cobertura de cada vértice vai no alfa da cor e o passe pontilhado
/// do render (`mc_render::DITHER`) decide, pixel a pixel da tela, quem aparece. Perto do olho o pet some aos
/// pontinhos em vez de tapar a visão.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pontilhado {
    /// O olho da câmera, no mundo.
    pub olho: Vec3,
    /// Cobertura longe da câmera (1 = inteiro).
    pub teto: f32,
}

/// A esta distância do olho (blocos) o pet já sumiu de vez; a partir de `INTEIRO_A` está com a cobertura do teto.
pub const SOME_A: f32 = 0.45;
pub const INTEIRO_A: f32 = 2.0;

impl Pontilhado {
    /// A cobertura 0..255 de um ponto do mundo: curva suave (smoothstep) entre `SOME_A` e `INTEIRO_A`.
    pub fn cobertura(&self, p: Vec3) -> u8 {
        let k = (((p - self.olho).length() - SOME_A) / (INTEIRO_A - SOME_A)).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        (k * self.teto.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

pub struct Pincel<'a> {
    pub geo: &'a mut Geometry,
    pub matriz: &'a DMat4,
    /// Tinta sRGB (1 = a cor da textura).
    pub tinta: [f32; 3],
    pub luz: [u8; 4],
    /// Quadro da animação (o fogo).
    pub quadro: u32,
    /// Transparência pontilhada; `None` = alfa 255 em todo vértice.
    pub pontilhado: Option<Pontilhado>,
}

impl Pincel<'_> {
    fn quad(&mut self, cantos: [[f64; 3]; 4], normal: [f64; 3], uv: [f32; 4], espelha: bool, sombreia: bool) {
        let n = self.matriz.transform_vector3(DVec3::from_array(normal)).normalize_or_zero().as_vec3();
        let k = if sombreia { crate::models::diffuse(n) } else { 1.0 };
        let cor = [(self.tinta[0] * k * 255.0).min(255.0) as u8, (self.tinta[1] * k * 255.0).min(255.0) as u8, (self.tinta[2] * k * 255.0).min(255.0) as u8];
        let [u0, v0, u1, v1] = if espelha { [uv[2], uv[1], uv[0], uv[3]] } else { uv };
        let uvs = [[u0, v0], [u0, v1], [u1, v1], [u1, v0]];
        let vert = |i: usize| {
            let pos = self.matriz.transform_point3(DVec3::from_array(cantos[i])).as_vec3();
            let alfa = self.pontilhado.map_or(255, |p| p.cobertura(pos));
            Vertex { pos: pos.to_array(), uv: uvs[i], color: [cor[0], cor[1], cor[2], alfa], light: self.luz }
        };
        let v = [vert(0), vert(1), vert(2), vert(3)];
        self.geo.quad_fixed(v);
    }

    fn caixa(&mut self, a: [f64; 3], b: [f64; 3], tiles: &[u16; 6]) {
        for (cantos, normal, face) in faces(a, b) {
            self.quad(cantos, normal, Atlas::uv(tiles[face]), false, true);
        }
    }

    /// Desenha um visual no cubo unitário da peça.
    pub fn visual(&mut self, v: &Visual) {
        match v.forma {
            Forma::Cubo => self.caixa([0.0; 3], [1.0; 3], &v.tiles),
            Forma::Vara => {
                let p = 1.0 / 16.0;
                self.caixa([7.0 * p, p, 7.0 * p], [9.0 * p, 1.0, 9.0 * p], &v.tiles);
                self.caixa([6.0 * p, 0.0, 6.0 * p], [10.0 * p, p, 10.0 * p], &v.tiles);
            }
            Forma::Plano => {
                // O sprite em pé no meio da caixa: a frente olha para +z e o verso mostra o mesmo desenho espelhado.
                let uv = Atlas::uv(v.tiles[0]);
                let f = faces([0.0, 0.0, 0.5], [1.0, 1.0, 0.5]);
                self.quad(f[3].0, f[3].1, uv, false, true);
                self.quad(f[2].0, f[2].1, uv, false, true);
            }
            Forma::Fogo => {
                let uv = Atlas::uv(v.tiles[0] + (self.quadro % v.quadros.max(1) as u32) as u16);
                let f = faces([0.02, 0.0, 0.02], [0.98, 1.0, 0.98]);
                for lado in &f[2..6] {
                    self.quad(lado.0, lado.1, uv, false, false);
                }
                // As duas diagonais, vistas dos dois lados.
                let d1 = [[0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
                let d2 = [[0.0, 1.0, 1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]];
                for d in [d1, d2] {
                    self.quad(d, [0.0, 1.0, 0.0], uv, false, false);
                    self.quad([d[3], d[2], d[1], d[0]], [0.0, 1.0, 0.0], uv, true, false);
                }
            }
        }
    }
}

/// A luz de um nível fixo 0..15 (céu e bloco iguais, como o brilho das display entities).
pub fn luz_fixa(nivel: i8) -> [u8; 4] {
    let l = nivel.clamp(0, 15) as u8 * 17;
    [l, l, 255, 0]
}

/// A tinta de uma peça: branca, ou puxada para a cor do contorno de brilho.
pub fn tinta(glow: Option<u32>) -> [f32; 3] {
    match glow {
        None => [1.0; 3],
        Some(c) => {
            let cor = Vec3::new((c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32) / 255.0;
            (Vec3::ONE * 0.55 + cor * 0.75).min(Vec3::splat(1.25)).to_array()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubo_gera_seis_faces_com_normais_para_fora() {
        let mut geo = Geometry::default();
        let m = DMat4::IDENTITY;
        let v = Visual { tiles: [0; 6], forma: Forma::Cubo, translucido: false, quadros: 1 };
        Pincel { geo: &mut geo, matriz: &m, tinta: [1.0; 3], luz: [255; 4], quadro: 0, pontilhado: None }.visual(&v);
        assert_eq!(geo.vertices.len(), 24);
        assert_eq!(geo.indices.len(), 36);
        // Cada face: a normal do triângulo aponta para longe do centro do cubo.
        for f in 0..6 {
            let p = |i: usize| Vec3::from_array(geo.vertices[f * 4 + i].pos);
            let n = (p(1) - p(0)).cross(p(2) - p(0));
            let centro = (p(0) + p(1) + p(2) + p(3)) / 4.0 - Vec3::splat(0.5);
            assert!(n.dot(centro) > 0.0, "face {f} virada para dentro");
        }
    }

    #[test]
    fn pontilhado_some_perto_do_olho_e_fica_inteiro_longe() {
        let p = Pontilhado { olho: Vec3::new(10.0, 64.0, -3.0), teto: 1.0 };
        let a = |d: f32| p.cobertura(p.olho + Vec3::new(0.0, 0.0, d));
        assert_eq!(a(0.0), 0);
        assert_eq!(a(SOME_A), 0);
        assert_eq!(a(INTEIRO_A), 255);
        assert_eq!(a(30.0), 255);
        // Cresce sem voltar atrás no caminho todo.
        let mut antes = 0;
        for i in 0..=100 {
            let c = a(i as f32 * 0.03);
            assert!(c >= antes, "a cobertura caiu em {}", i as f32 * 0.03);
            antes = c;
        }
        // O teto vale longe da câmera e a curva continua chegando a zero.
        let meio = Pontilhado { teto: 0.5, ..p };
        assert_eq!(meio.cobertura(p.olho + Vec3::splat(9.0)), 128);
        assert_eq!(meio.cobertura(p.olho), 0);
        // O alfa de cada vértice é a cobertura do próprio vértice: o lado do cubo perto do olho some antes.
        let (m, mut geo) = (DMat4::IDENTITY, Geometry::default());
        let v = Visual { tiles: [0; 6], forma: Forma::Cubo, translucido: false, quadros: 1 };
        let olho = Vec3::new(0.5, 0.5, -0.6);
        Pincel { geo: &mut geo, matriz: &m, tinta: [1.0; 3], luz: [255; 4], quadro: 0, pontilhado: Some(Pontilhado { olho, teto: 1.0 }) }.visual(&v);
        let alfa = |z: f32| geo.vertices.iter().filter(|x| x.pos[2] == z).map(|x| x.color[3]).max().unwrap();
        assert!(alfa(0.0) < alfa(1.0));
        assert!(geo.vertices.iter().all(|x| x.color[3] < 255));
    }

    #[test]
    fn plano_e_fogo_geram_os_quads_esperados() {
        let m = DMat4::IDENTITY;
        let mut geo = Geometry::default();
        Pincel { geo: &mut geo, matriz: &m, tinta: [1.0; 3], luz: [255; 4], quadro: 0, pontilhado: None }.visual(&Visual { tiles: [0; 6], forma: Forma::Plano, translucido: false, quadros: 1 });
        assert_eq!(geo.vertices.len(), 8);
        let mut geo = Geometry::default();
        Pincel { geo: &mut geo, matriz: &m, tinta: [1.0; 3], luz: [255; 4], quadro: 2, pontilhado: None }.visual(&Visual { tiles: [4; 6], forma: Forma::Fogo, translucido: true, quadros: 4 });
        assert_eq!(geo.vertices.len(), 32);
    }
}
