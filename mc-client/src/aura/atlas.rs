//! Os sprites da Aura, desenhados por conta (nenhum arquivo de textura): um atlas de `LADO` x `LADO` células de
//! `CELULA` pixels. Cada célula guarda a forma no alfa e o miolo quente no vermelho (o `fs_particle_glow` puxa o
//! miolo para o branco); verde e azul ficam em 255. A cor vem da instância.

/// Pixels de cada célula.
pub const CELULA: usize = 32;
/// Células por lado do atlas.
pub const LADO: usize = 4;
/// Lado do atlas em pixels.
pub const TAM: usize = CELULA * LADO;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sprite {
    /// Bola de luz macia.
    Brilho,
    /// Ponto forte com halo (estrelas, faíscas, raios).
    Nucleo,
    /// Estrela de quatro pontas (o brilho que pisca).
    Estrela,
    /// Anel fino (ondas de choque, bolhas).
    Anel,
    Coracao,
    /// Língua de fogo, apontando para cima.
    Chama,
    Petala,
    Pena,
    /// Runa Algiz (ᛉ).
    RunaA,
    /// Runa Othala (ᛟ).
    RunaB,
    /// Losango facetado.
    Cristal,
    /// Nuvem de poeira.
    Fumaca,
    /// Floco de neve de seis braços.
    Floco,
    /// Nota musical (colcheia), da trilha.
    Nota,
    /// Risco deitado (faísca rápida das Explosões; o giro alinha com a velocidade na tela).
    Risco,
    /// Lóbulo de fogo turbulento (a bola de fogo das Explosões).
    Labareda,
}

pub const TODOS: [Sprite; 16] = [
    Sprite::Brilho,
    Sprite::Nucleo,
    Sprite::Estrela,
    Sprite::Anel,
    Sprite::Coracao,
    Sprite::Chama,
    Sprite::Petala,
    Sprite::Pena,
    Sprite::RunaA,
    Sprite::RunaB,
    Sprite::Cristal,
    Sprite::Fumaca,
    Sprite::Floco,
    Sprite::Nota,
    Sprite::Risco,
    Sprite::Labareda,
];
const _: () = assert!(TODOS.len() <= LADO * LADO);

impl Sprite {
    fn celula(self) -> usize {
        self as usize
    }

    /// u0, u1, v0, v1 da célula, meio pixel para dentro (o filtro linear não puxa a célula vizinha).
    pub fn uv(self) -> [f32; 4] {
        let i = self.celula();
        let (c, l) = ((i % LADO) as f32, (i / LADO) as f32);
        let (cel, tam) = (CELULA as f32, TAM as f32);
        let m = 0.5 / tam;
        [c * cel / tam + m, (c + 1.0) * cel / tam - m, l * cel / tam + m, (l + 1.0) * cel / tam - m]
    }
}

/// O atlas inteiro em RGBA (`TAM` x `TAM`). Roda uma vez, quando a primeira aura aparece.
pub fn gerar() -> Vec<u8> {
    let mut px = vec![0u8; TAM * TAM * 4];
    for s in TODOS {
        let i = s.celula();
        let (c0, l0) = ((i % LADO) * CELULA, (i / LADO) * CELULA);
        for y in 0..CELULA {
            for x in 0..CELULA {
                // Centro do pixel em -1..1; v cresce para cima (o topo da célula é o alto do sprite).
                let u = (x as f32 + 0.5) / CELULA as f32 * 2.0 - 1.0;
                let v = 1.0 - (y as f32 + 0.5) / CELULA as f32 * 2.0;
                let (a, q) = forma(s, u, v);
                // Some antes da borda da célula: o filtro linear nunca vaza para a vizinha.
                let borda = 1.0 - suave(0.8, 0.94, u.abs().max(v.abs()));
                let o = ((l0 + y) * TAM + c0 + x) * 4;
                px[o] = byte(q * borda);
                px[o + 1] = 255;
                px[o + 2] = 255;
                px[o + 3] = byte(a * borda);
            }
        }
    }
    px
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `smoothstep` (aceita `a > b`, que inverte).
fn suave(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distância do ponto ao segmento a-b.
fn seg(u: f32, v: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((u - a.0) * dx + (v - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((u - a.0 - t * dx).powi(2) + (v - a.1 - t * dy).powi(2)).sqrt()
}

/// Traço de linhas com halo: (alfa, miolo).
fn traco(d: f32) -> (f32, f32) {
    ((-(d * d) * 260.0).exp() + 0.35 * (-(d * d) * 22.0).exp(), (-(d * d) * 900.0).exp())
}

/// Ruído de valor suave e fixo (a nuvem de poeira).
fn ruido(x: f32, y: f32) -> f32 {
    let h = |i: i32, j: i32| crate::mth::hash01(i as u64 & 0xFFFF, (j as u64 & 0xFFFF) | 0x5A00_0000) as f32;
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = h(i, j) + (h(i + 1, j) - h(i, j)) * sx;
    let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * sx;
    a + (b - a) * sy
}

/// (alfa, miolo) do sprite no ponto (u, v) da célula, ambos em -1..1.
fn forma(s: Sprite, u: f32, v: f32) -> (f32, f32) {
    let r2 = u * u + v * v;
    match s {
        Sprite::Brilho => ((-r2 * 5.0).exp(), 0.8 * (-r2 * 22.0).exp()),
        Sprite::Nucleo => ((-r2 * 14.0).exp() + 0.35 * (-r2 * 3.5).exp(), (-r2 * 40.0).exp()),
        Sprite::Estrela => {
            let raio = |a: f32, b: f32| (-(a * a) * 260.0).exp() * (1.0 - b.abs()).max(0.0).powf(1.5);
            let (d1, d2) = ((u - v) * std::f32::consts::FRAC_1_SQRT_2, (u + v) * std::f32::consts::FRAC_1_SQRT_2);
            let cruz = raio(u, v) + raio(v, u);
            let diag = 0.4 * (raio(d1, d2 * 1.6) + raio(d2, d1 * 1.6));
            let halo = 0.8 * (-r2 * 12.0).exp();
            (cruz + diag + halo, (-r2 * 35.0).exp() + 0.5 * cruz)
        }
        Sprite::Anel => {
            let d = r2.sqrt() - 0.66;
            ((-d * d * 90.0).exp(), 0.8 * (-d * d * 500.0).exp())
        }
        Sprite::Coracao => {
            let (x, y) = (u * 1.3, v * 1.3 + 0.12);
            let f = (x * x + y * y - 1.0).powi(3) - x * x * y.powi(3);
            let dentro = suave(0.03, -0.05, f);
            let halo = 0.35 * (-f.max(0.0) * 25.0).exp();
            let luz = (-((x + 0.38).powi(2) + (y - 0.4).powi(2)) * 7.0).exp();
            (dentro.max(halo), dentro * (0.25 + 0.75 * luz))
        }
        Sprite::Chama => {
            // Gota: círculo embaixo, afinando até a ponta em cima, com uma leve ondulação.
            let (cy, r) = (-0.38, 0.42);
            let d = if v <= cy {
                (u * u + (v - cy).powi(2)).sqrt() - r
            } else {
                let k = ((v - cy) / 1.28).min(1.0);
                let largura = r * (1.0 - k).powf(1.35) * (1.0 + 0.12 * (v * 7.0).sin());
                (u + 0.06 * (v * 4.0).sin() * k).abs() - largura
            };
            let a = suave(0.08, -0.12, d) + 0.25 * (-(d.max(0.0)) * 12.0).exp();
            (a, (-(u * u * 12.0 + (v + 0.42).powi(2) * 4.0)).exp())
        }
        Sprite::Petala => {
            // Gota fina, mais larga em cima, com o entalhe da cerejeira na ponta e a nervura clara no meio.
            let largura = 0.42 * (1.0 - ((v - 0.2) / 1.05).powi(2)).max(0.0).sqrt() * (0.55 + 0.45 * (v + 1.0) / 2.0);
            let dentro = suave(0.05, -0.05, u.abs() - largura);
            let entalhe = suave(0.16, 0.08, (u * u + (v - 0.92).powi(2)).sqrt());
            let a = dentro * (1.0 - entalhe);
            (a, a * (0.5 * (-u * u * 120.0).exp() + 0.25 * (-(v + 0.6).powi(2) * 6.0).exp()))
        }
        Sprite::Pena => {
            let k = ((v - 0.05) / 0.92).abs();
            let largura = 0.3 * (1.0 - k * k).max(0.0).sqrt() * (1.0 - 0.25 * v);
            let d = (u + 0.04 * v).abs() - largura;
            let farpas = 0.82 + 0.18 * ((v * 18.0 + u.abs() * 10.0).sin());
            let dentro = suave(0.06, -0.06, d) * farpas;
            let haste = (-u * u * 400.0).exp() * suave(0.98, 0.9, v.abs());
            (dentro.max(haste), haste + 0.2 * dentro)
        }
        Sprite::RunaA => {
            let d = seg(u, v, (0.0, -0.8), (0.0, 0.8)).min(seg(u, v, (0.0, 0.12), (-0.52, 0.72))).min(seg(u, v, (0.0, 0.12), (0.52, 0.72)));
            traco(d)
        }
        Sprite::RunaB => {
            let (t, l, r) = ((0.0, 0.82), (-0.42, 0.28), (0.42, 0.28));
            let d = seg(u, v, t, l).min(seg(u, v, t, r)).min(seg(u, v, l, (0.5, -0.82))).min(seg(u, v, r, (-0.5, -0.82)));
            traco(d)
        }
        Sprite::Cristal => {
            let e = u.abs() / 0.42 + v.abs() / 0.92;
            let dentro = suave(1.04, 0.94, e);
            let faceta = if u < 0.0 { 0.75 } else { 0.25 } * (0.6 + 0.2 * (v + 1.0));
            let aresta = 0.6 * (-((e - 1.0).powi(2)) * 200.0).exp();
            ((dentro * 0.9).max(0.4 * (-(e - 1.0).max(0.0).powi(2) * 40.0).exp()), dentro * faceta + aresta)
        }
        Sprite::Fumaca => (((-r2 * 3.2).exp() * (0.7 + 0.45 * ruido(u * 3.0 + 7.0, v * 3.0 + 3.0))).min(1.0), 0.0),
        Sprite::Floco => {
            let mut d = f32::MAX;
            for k in 0..6 {
                let a = k as f32 * std::f32::consts::FRAC_PI_3;
                let (c, s) = (a.cos(), a.sin());
                d = d.min(seg(u, v, (0.0, 0.0), (0.85 * c, 0.85 * s)));
                for (t, l) in [(0.45, 0.24), (0.66, 0.16)] {
                    let p = (t * c, t * s);
                    for lado in [-1.0f32, 1.0] {
                        let b = a + lado * 0.85;
                        d = d.min(seg(u, v, p, (p.0 + l * b.cos(), p.1 + l * b.sin())));
                    }
                }
            }
            let (a, q) = traco(d);
            (a + 0.5 * (-r2 * 20.0).exp(), q * 0.8 + (-r2 * 40.0).exp())
        }
        Sprite::Risco => {
            // Mais grosso no meio e afinando nas pontas, com o miolo quente numa linha.
            let w = (1.0 - u.abs()).max(0.0);
            let d2 = v * v / (0.02 + 0.06 * w);
            ((-d2 * 3.0).exp() * w.powf(0.7), (-d2 * 12.0).exp() * w)
        }
        Sprite::Labareda => {
            // Duas oitavas de ruído recortam a borda e o miolo; outra semente que a da poeira.
            // Três oitavas de ruído recortam a borda e o miolo (turbulência); outra semente que a da poeira.
            let n = (ruido(u * 2.3 + 19.0, v * 2.3 + 11.0) + 0.5 * ruido(u * 5.0 + 3.0, v * 5.0 + 29.0) + 0.25 * ruido(u * 10.0 + 41.0, v * 10.0 + 7.0)) / 1.75;
            let a = ((-r2 * 2.2).exp() * (0.2 + 1.3 * n)).min(1.0);
            (a, ((-r2 * 6.0).exp() * (0.2 + 1.1 * n)).min(1.0))
        }
        Sprite::Nota => {
            // Colcheia: cabeça oval inclinada embaixo à esquerda, haste subindo do lado direito dela e a bandeira
            // descendo da ponta da haste.
            let (hx, hy) = (u + 0.2, v + 0.5);
            let (s, c) = 0.4f32.sin_cos();
            let (ex, ey) = (hx * c + hy * s, -hx * s + hy * c);
            let e = (ex / 0.3).powi(2) + (ey / 0.21).powi(2);
            let cabeca = suave(1.15, 0.85, e);
            let d = seg(u, v, (0.08, -0.42), (0.08, 0.76)).min(seg(u, v, (0.08, 0.76), (0.48, 0.4))).min(seg(u, v, (0.48, 0.4), (0.42, 0.1)));
            let haste = suave(0.08, 0.04, d);
            let halo = 0.3 * (-(d * d) * 30.0).exp() + 0.3 * (-(e - 1.0).max(0.0) * 3.0).exp();
            (cabeca.max(haste).max(halo), cabeca * (0.35 + 0.5 * (-((u + 0.32).powi(2) + (v + 0.4).powi(2)) * 30.0).exp()) + 0.4 * haste)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alfa(px: &[u8], s: Sprite, x: usize, y: usize) -> u8 {
        let i = s.celula();
        let (c0, l0) = ((i % LADO) * CELULA, (i / LADO) * CELULA);
        px[((l0 + y) * TAM + c0 + x) * 4 + 3]
    }

    /// Cada sprite tem forma (alfa alto em algum ponto), some na borda da célula e é diferente dos outros.
    #[test]
    fn sprites_tem_forma_propria_e_borda_limpa() {
        let px = gerar();
        assert_eq!(px.len(), TAM * TAM * 4);
        assert_eq!(gerar(), px, "o atlas é sempre o mesmo");
        let mut figuras = Vec::new();
        for s in TODOS {
            let mut pico = 0;
            let mut fig = Vec::new();
            for y in 0..CELULA {
                for x in 0..CELULA {
                    let a = alfa(&px, s, x, y);
                    pico = pico.max(a);
                    fig.push(a);
                    if x == 0 || y == 0 || x == CELULA - 1 || y == CELULA - 1 {
                        assert_eq!(a, 0, "{s:?}: borda da célula acesa em ({x}, {y})");
                    }
                }
            }
            assert!(pico > 200, "{s:?}: pico de alfa {pico}");
            assert!(!figuras.contains(&fig), "{s:?} igual a outro sprite");
            figuras.push(fig);
        }
    }

    #[test]
    fn uv_fica_dentro_da_celula() {
        for s in TODOS {
            let [u0, u1, v0, v1] = s.uv();
            assert!(u0 < u1 && v0 < v1 && u0 > 0.0 && v1 < 1.0, "{s:?}");
            assert!((u1 - u0 - (CELULA as f32 - 1.0) / TAM as f32).abs() < 1e-6);
        }
    }

    /// A chama aponta para cima: mais alfa na metade de baixo, a ponta fina em cima. Coração e pena também em pé.
    #[test]
    fn chama_e_pena_apontam_para_cima() {
        let px = gerar();
        let soma = |s: Sprite, ys: std::ops::Range<usize>| ys.flat_map(|y| (0..CELULA).map(move |x| (x, y))).map(|(x, y)| alfa(&px, s, x, y) as u32).sum::<u32>();
        assert!(soma(Sprite::Chama, CELULA / 2..CELULA) > 2 * soma(Sprite::Chama, 0..CELULA / 2));
        let largura = |s: Sprite, y: usize| (0..CELULA).filter(|&x| alfa(&px, s, x, y) > 128).count();
        // O coração: os lóbulos em cima são mais largos que a ponta embaixo.
        assert!(largura(Sprite::Coracao, CELULA / 3) > largura(Sprite::Coracao, CELULA * 5 / 6));
        // A pena: larga no meio, fina na ponta de cima, com a haste acesa no centro.
        assert!(largura(Sprite::Pena, CELULA / 2) > largura(Sprite::Pena, CELULA / 10));
        assert!(alfa(&px, Sprite::Pena, CELULA / 2, CELULA / 2) > 150);
    }
}
