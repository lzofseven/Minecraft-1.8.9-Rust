//! Matemática de movimento dos pets (porte do `PetMotion` do AuratoonsMC): seguir, virar, órbitas, balanço,
//! correntes de segmentos e cordas penduradas. Tudo puro e testado.
//!
//! Ângulos em graus com as convenções do Minecraft: yaw 0 olha para +z (sul), 90 para -x (oeste); pitch positivo
//! olha para BAIXO. Um ponto local de osso é (esquerda, cima, frente), o mesmo referencial dos modelos.

/// Um ângulo em [-180, 180).
pub fn wrap(graus: f64) -> f64 {
    ((graus % 360.0) + 540.0) % 360.0 - 180.0
}

/// Vira `de` para `para` em no máximo `max` graus, pelo caminho curto; o resultado vem em [-180, 180).
pub fn turn_towards(de: f64, para: f64, max: f64) -> f64 {
    let diff = wrap(para - de);
    wrap(de + diff.clamp(-max, max))
}

/// O yaw que olha ao longo de (dx, dz).
pub fn yaw_to(dx: f64, dz: f64) -> f64 {
    (-dx).atan2(dz).to_degrees()
}

/// O pitch que olha ao longo de (dx, dy, dz): negativo olha para cima.
pub fn pitch_to(dx: f64, dy: f64, dz: f64) -> f64 {
    -dy.atan2(dx.hypot(dz)).to_degrees()
}

/// Um deslocamento local de osso (esquerda, cima, frente) levado ao mundo por um yaw e um pitch: [dx, dy, dz].
pub fn local(yaw: f64, pitch: f64, left: f64, up: f64, fwd: f64) -> [f64; 3] {
    let (sp, cp) = pitch.to_radians().sin_cos();
    let (u, f) = (up * cp - fwd * sp, up * sp + fwd * cp);
    let (s, c) = yaw.to_radians().sin_cos();
    [left * c - f * s, u, left * s + f * c]
}

/// Um ponto ao lado de alguém em (x, z) olhando para `yaw`: `left` à esquerda, `back` atrás; [x, z].
pub fn beside(x: f64, z: f64, yaw: f64, left: f64, back: f64) -> [f64; 2] {
    let w = local(yaw, 0.0, left, 0.0, -back);
    [x + w[0], z + w[2]]
}

/// Um ponto de um círculo horizontal em volta de (cx, cz): `angle` é o yaw visto do centro; [x, z].
pub fn orbit(cx: f64, cz: f64, radius: f64, angle: f64) -> [f64; 2] {
    let r = angle.to_radians();
    [cx - r.sin() * radius, cz + r.cos() * radius]
}

/// Um passo de quem segue um ponto a (dx, dz): acelera suave, nunca mais que `max`, nada dentro da zona morta.
pub fn step(dx: f64, dz: f64, max: f64) -> [f64; 2] {
    let d = dx.hypot(dz);
    if d < 0.3 {
        return [0.0, 0.0];
    }
    let go = max.min(((d - 0.2) * 0.45).max(0.06));
    [dx / d * go, dz / d * go]
}

/// `value` andando até `goal` em no máximo `step`.
pub fn approach(value: f64, goal: f64, step: f64) -> f64 {
    value + (goal - value).clamp(-step, step)
}

/// `value` andando uma fração `rate` (0..1) do caminho até `goal`.
pub fn ease(value: f64, goal: f64, rate: f64) -> f64 {
    value + (goal - value) * rate
}

/// Sobe e desce suave: `amplitude` blocos, um ciclo a cada `period` ticks.
pub fn bob(ticks: f64, amplitude: f64, period: f64) -> f64 {
    amplitude * (ticks * std::f64::consts::TAU / period).sin()
}

/// 0 a 1 e de volta a 0 em `length` ticks (um pulo, um pulso); 0 fora disso.
pub fn hump(ticks: f64, length: f64) -> f64 {
    if ticks <= 0.0 || ticks >= length {
        0.0
    } else {
        (ticks / length * std::f64::consts::PI).sin()
    }
}

/// Smoothstep de um progresso 0..1, com limites.
pub fn smooth(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Um ponto de uma corda pendurada entre A e B (`t` 0..1): a reta caída por uma parábola de `sag` blocos no meio.
pub fn sag(a: [f64; 3], b: [f64; 3], t: f64, sag: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t - sag * 4.0 * t * (1.0 - t), a[2] + (b[2] - a[2]) * t]
}

/// Segmentos que seguem o líder: corpo de serpente, tentáculo, cauda, corda. O segmento 0 é levado por `lead`;
/// cada um dos outros mantém `gap` do anterior (`rigid`: exatamente, um corpo; senão no máximo, uma corda frouxa).
#[derive(Clone, Debug)]
pub struct Chain {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub gap: f64,
    pub rigid: bool,
}

impl Chain {
    pub fn new(segments: usize, gap: f64, rigid: bool, sx: f64, sy: f64, sz: f64, yaw: f64) -> Self {
        assert!(segments >= 1, "corrente sem segmentos");
        let mut c = Self { x: vec![0.0; segments], y: vec![0.0; segments], z: vec![0.0; segments], gap, rigid };
        c.reset(sx, sy, sz, yaw);
        c
    }

    pub fn size(&self) -> usize {
        self.x.len()
    }

    /// Estende a corrente reta atrás de (sx, sy, sz), contra o `yaw`.
    pub fn reset(&mut self, sx: f64, sy: f64, sz: f64, yaw: f64) {
        let back = local(yaw, 0.0, 0.0, 0.0, -self.gap);
        for i in 0..self.x.len() {
            self.x[i] = sx + back[0] * i as f64;
            self.y[i] = sy;
            self.z[i] = sz + back[2] * i as f64;
        }
    }

    /// Move o primeiro segmento e arrasta os outros.
    pub fn lead(&mut self, hx: f64, hy: f64, hz: f64) {
        self.x[0] = hx;
        self.y[0] = hy;
        self.z[0] = hz;
        for i in 1..self.x.len() {
            self.keep(i);
        }
    }

    /// Puxa cada segmento livre `down` blocos para baixo e mantém as distâncias.
    pub fn sag(&mut self, down: f64) {
        for i in 1..self.x.len() {
            self.y[i] -= down;
            self.keep(i);
        }
    }

    fn keep(&mut self, i: usize) {
        let (dx, dy, dz) = (self.x[i] - self.x[i - 1], self.y[i] - self.y[i - 1], self.z[i] - self.z[i - 1]);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d < 1e-9 {
            self.z[i] = self.z[i - 1] - self.gap;
            return;
        }
        if !self.rigid && d <= self.gap {
            return;
        }
        let k = self.gap / d;
        self.x[i] = self.x[i - 1] + dx * k;
        self.y[i] = self.y[i - 1] + dy * k;
        self.z[i] = self.z[i - 1] + dz * k;
    }

    fn par(&self, i: usize) -> (usize, usize) {
        if i == 0 { (1, 0) } else { (i, i - 1) }
    }

    /// O yaw do segmento `i`: ele olha para o anterior (a cabeça olha para longe do segundo).
    pub fn yaw(&self, i: usize) -> f64 {
        if self.x.len() == 1 {
            return 0.0;
        }
        let (a, b) = self.par(i);
        yaw_to(self.x[b] - self.x[a], self.z[b] - self.z[a])
    }

    /// O pitch do segmento `i`, do mesmo jeito.
    pub fn pitch(&self, i: usize) -> f64 {
        if self.x.len() == 1 {
            return 0.0;
        }
        let (a, b) = self.par(i);
        pitch_to(self.x[b] - self.x[a], self.y[b] - self.y[a], self.z[b] - self.z[a])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perto(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn wrap_fica_em_menos_180_a_180() {
        assert!(perto(wrap(190.0), -170.0));
        assert!(perto(wrap(-190.0), 170.0));
        assert!(perto(wrap(180.0), -180.0));
        assert!(perto(wrap(720.0 + 15.0), 15.0));
    }

    #[test]
    fn virar_vai_pelo_caminho_curto() {
        assert!(perto(turn_towards(170.0, -170.0, 5.0), 175.0));
        assert!(perto(turn_towards(170.0, -170.0, 50.0), -170.0));
        assert!(perto(turn_towards(0.0, 90.0, 20.0), 20.0));
    }

    #[test]
    fn yaw_e_pitch_seguem_o_minecraft() {
        assert!(perto(yaw_to(0.0, 1.0), 0.0));
        assert!(perto(yaw_to(-1.0, 0.0), 90.0));
        assert!(perto(pitch_to(0.0, 1.0, 0.0), -90.0));
        assert!(perto(pitch_to(1.0, 0.0, 0.0), 0.0));
    }

    #[test]
    fn local_leva_a_frente_para_onde_o_yaw_olha() {
        let f = local(0.0, 0.0, 0.0, 0.0, 1.0);
        assert!(perto(f[0], 0.0) && perto(f[2], 1.0));
        let o = local(90.0, 0.0, 0.0, 0.0, 1.0);
        assert!(perto(o[0], -1.0) && o[2].abs() < 1e-9);
        // Pitch positivo olha para baixo: a frente desce.
        let b = local(0.0, 90.0, 0.0, 0.0, 1.0);
        assert!(perto(b[1], -1.0));
    }

    #[test]
    fn hump_e_smooth_tem_limites() {
        assert_eq!(hump(0.0, 10.0), 0.0);
        assert_eq!(hump(10.0, 10.0), 0.0);
        assert!(perto(hump(5.0, 10.0), 1.0));
        assert_eq!(smooth(-1.0), 0.0);
        assert_eq!(smooth(2.0), 1.0);
        assert!(perto(smooth(0.5), 0.5));
    }

    #[test]
    fn corrente_rigida_mantem_a_distancia() {
        let mut c = Chain::new(5, 0.5, true, 0.0, 0.0, 0.0, 0.0);
        c.lead(3.0, 1.0, 2.0);
        for i in 1..c.size() {
            let d = ((c.x[i] - c.x[i - 1]).powi(2) + (c.y[i] - c.y[i - 1]).powi(2) + (c.z[i] - c.z[i - 1]).powi(2)).sqrt();
            assert!((d - 0.5).abs() < 1e-9, "segmento {i}: {d}");
        }
    }

    #[test]
    fn corrente_frouxa_nao_estica_alem_do_vao() {
        let mut c = Chain::new(4, 0.5, false, 0.0, 0.0, 0.0, 0.0);
        c.lead(0.0, 0.0, -0.1);
        // Perto demais (0,4 de um vão de 0,5): o segundo não se mexe.
        assert!(perto(c.z[1], -0.5));
        c.lead(0.0, 0.0, 5.0);
        let d = (c.z[1] - c.z[0]).abs();
        assert!((d - 0.5).abs() < 1e-9);
    }

    #[test]
    fn corda_cai_no_meio() {
        let p = sag([0.0, 1.0, 0.0], [2.0, 1.0, 0.0], 0.5, 0.3);
        assert!(perto(p[0], 1.0) && perto(p[1], 0.7));
        let a = sag([0.0, 1.0, 0.0], [2.0, 1.0, 0.0], 0.0, 0.3);
        assert!(perto(a[1], 1.0));
    }
}
