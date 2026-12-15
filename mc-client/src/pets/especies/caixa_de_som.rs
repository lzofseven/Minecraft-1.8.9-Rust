//! Caixa de Som: uma caixa de festa sobre rodas que rola atrás do dono. As calotas giram com a distância
//! andada e param no esquadro; com música tocando, o woofer bate e os LEDs acendem. Clicar nela abre o painel
//! de música do jogo (quem abre é o jogo: a espécie só responde com um pulinho).

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

/// Raio da roda (blocos): o quanto a calota gira por bloco andado.
const RAIO_RODA: f64 = 0.13;
/// Ticks de uma batida do woofer (120 por minuto).
const BATIDA: f64 = 10.0;
const NOTA: u32 = 0x46E6E0;

/// Uma caixa parada leva as calotas ao esquadro mais próximo (a calota é igual a cada 90°), 12° por pose.
fn settle(spin: f64) -> f64 {
    let alvo = (spin / 90.0).round() * 90.0;
    let d = alvo - spin;
    if d.abs() <= 12.0 { alvo } else { spin + d.signum() * 12.0 }
}

/// A batida do woofer (0..1) no tick `t`: um pico curto a cada `BATIDA` ticks.
fn pump(t: f64) -> f64 {
    (t * std::f64::consts::TAU / BATIDA).sin().max(0.0).powi(4)
}

pub struct CaixaDeSom {
    corpo: usize,
    rodas: Vec<usize>,
    woofer: usize,
    medio: usize,
    leds: Vec<usize>,
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    spin: f64,
    toque_at: i64,
    tocando_desde: i64,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    b.body_radius = 0.4;
    b.body_height = 1.6;
    // Os propulsores eram do voo sobre o void; no chão ficam guardados.
    for p in rig.group("propulsor") {
        rig.hide(p, true);
    }
    let leds = (0..rig.parts()).filter(|&i| rig.visual_de(i) == "f1_cyan").collect();
    Box::new(CaixaDeSom { corpo: rig.bone("corpo"), rodas: rig.group("roda"), woofer: rig.part("woofer"), medio: rig.part("medio"), leds, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, spin: 0.0, toque_at: -1_000, tocando_desde: -1 })
}

impl Especie for CaixaDeSom {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        self.x = b.ax;
        self.y = b.ay;
        self.z = b.az;
        self.yaw = b.ayaw;
        rig.pose(self.corpo, self.x, self.y, self.z, self.yaw, 0.0);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo, t: i64) {
        // Rola exatamente com a âncora (a regra de seguir já acelera, freia e contorna).
        let moved = (b.ax - self.x).hypot(b.az - self.z);
        self.x = b.ax;
        self.z = b.az;
        self.y = motion::approach(self.y, b.ay, 0.35);
        self.yaw = b.ayaw;
        if moved > 0.02 {
            self.spin += (moved / RAIO_RODA).to_degrees();
        } else {
            self.spin = settle(self.spin);
        }
        self.spin %= 360.0;
        // A música: o woofer bate, os LEDs acendem e a caixa dá um pulinho na batida.
        if b.musica && self.tocando_desde < 0 {
            self.tocando_desde = t;
        } else if !b.musica {
            self.tocando_desde = -1;
        }
        let p = if self.tocando_desde >= 0 { pump((t - self.tocando_desde) as f64) } else { 0.0 };
        let toque = 0.12 * motion::hump((t - self.toque_at) as f64, 8.0);
        rig.pose(self.corpo, self.x, self.y + 0.015 * p + toque, self.z, self.yaw, 0.0);
        for &r in &self.rodas {
            rig.turn(r, self.spin, 0.0, 0.0);
        }
        rig.stretch3(self.woofer, 1.0 + p * 0.07, 1.0 + p * 0.07, 1.0).shift(self.woofer, 0.0, 0.0, p * 0.012);
        rig.stretch3(self.medio, 1.0 + p * 0.04, 1.0 + p * 0.04, 1.0).shift(self.medio, 0.0, 0.0, p * 0.006);
        for &l in &self.leds {
            rig.light(l, if b.musica { 11 + (4.0 * p).round() as i32 } else { -1 });
        }
        if b.musica && t / ATUALIZA_A_CADA % 10 == 0 && b.chance(0.6) {
            b.particle(Particula::Nota, self.x, self.y + 1.75, self.z, 1, 0.25, 0.1, 0.25, 0.0, NOTA);
        }
    }

    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, _left: bool) {
        self.toque_at = b.age;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calota_para_no_esquadro() {
        assert_eq!(settle(85.0), 90.0);
        assert_eq!(settle(50.0), 62.0);
        assert_eq!(settle(40.0), 28.0);
        assert_eq!(settle(-3.0), 0.0);
    }

    #[test]
    fn woofer_bate_uma_vez_por_batida() {
        assert!(pump(0.0).abs() < 1e-12);
        assert!((pump(BATIDA / 4.0) - 1.0).abs() < 1e-9);
        assert!(pump(BATIDA / 2.0).abs() < 1e-9);
        // Na segunda metade do ciclo fica parado.
        assert_eq!(pump(BATIDA * 0.75), 0.0);
    }
}
