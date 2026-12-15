//! O mundo como os pets o veem (porte do `WolfTerrain` e das consultas do `PetBase`): onde um corpo pode ficar
//! no chão (os pets que andam) ou pairar no ar (os que voam). Só leitura; coluna não carregada conta como bloqueada.

use super::seguir::{DROP, STEP_UP};
use mc_world::blocks::BlockTable;
use mc_world::World;
use std::cell::RefCell;

pub struct Mundo<'a> {
    pub world: &'a World,
    pub table: &'a BlockTable,
    caixas: RefCell<Vec<[f64; 6]>>,
}

/// As colunas (o centro e os cantos de um corpo quadrado de meia largura `r`) que um corpo ocupa.
pub fn footprint(r: f64) -> [[f64; 2]; 5] {
    [[0.0, 0.0], [r, r], [r, -r], [-r, r], [-r, -r]]
}

fn chao_i(v: f64) -> i32 {
    v.floor() as i32
}

impl<'a> Mundo<'a> {
    pub fn new(world: &'a World, table: &'a BlockTable) -> Self {
        Self { world, table, caixas: RefCell::new(Vec::with_capacity(8)) }
    }

    pub fn carregado(&self, x: f64, z: f64) -> bool {
        self.world.is_loaded(chao_i(x), chao_i(z))
    }

    /// O topo (y absoluto) das caixas de colisão do bloco, ou `None` quando ele é passável (ar, grama alta, água).
    pub fn topo(&self, bx: i32, by: i32, bz: i32) -> Option<f64> {
        if !(0..256).contains(&by) {
            return None;
        }
        let st = self.world.block(bx, by, bz);
        if st >> 4 == 0 {
            return None;
        }
        let mut caixas = self.caixas.borrow_mut();
        caixas.clear();
        self.table.collision(st, &|dx, dy, dz| self.world.block(bx + dx, by + dy, bz + dz), &mut caixas);
        caixas.iter().map(|c| c[4]).fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.max(y)))).map(|y| by as f64 + y)
    }

    pub fn passavel(&self, bx: i32, by: i32, bz: i32) -> bool {
        self.topo(bx, by, bz).is_none()
    }

    pub fn liquido(&self, bx: i32, by: i32, bz: i32) -> bool {
        matches!(self.world.block(bx, by, bz) >> 4, 8..=11)
    }

    /// Um ponto está livre (ar, grama, água...); fora do mundo ou em coluna não carregada conta como bloqueado.
    pub fn livre(&self, x: f64, y: f64, z: f64) -> bool {
        if !self.carregado(x, z) {
            return false;
        }
        let by = chao_i(y);
        (0..256).contains(&by) && self.passavel(chao_i(x), by, chao_i(z))
    }

    /// Topo do primeiro bloco sólido em ou abaixo de `from_y` (procurando `down` blocos), ou NaN.
    pub fn chao(&self, x: f64, from_y: f64, z: f64, down: f64) -> f64 {
        if !self.carregado(x, z) {
            return f64::NAN;
        }
        let (bx, bz) = (chao_i(x), chao_i(z));
        let (top, bottom) = (chao_i(from_y), chao_i(from_y - down).max(0));
        for by in (bottom..=top).rev() {
            if let Some(max) = self.topo(bx, by, bz) {
                return if max > by as f64 { max } else { by as f64 + 1.0 };
            }
        }
        f64::NAN
    }

    /// Como `chao`, mas um líquido também conta como superfície (para quem voa).
    pub fn superficie(&self, x: f64, from_y: f64, z: f64, down: f64) -> f64 {
        if !self.carregado(x, z) {
            return f64::NAN;
        }
        let (bx, bz) = (chao_i(x), chao_i(z));
        let (top, bottom) = (chao_i(from_y), chao_i(from_y - down).max(0));
        for by in (bottom..=top).rev() {
            if self.liquido(bx, by, bz) {
                return by as f64 + 1.0;
            }
            if let Some(max) = self.topo(bx, by, bz) {
                return if max > by as f64 { max } else { by as f64 + 1.0 };
            }
        }
        f64::NAN
    }

    /// O piso onde um corpo pode ficar em (sx, sz) vindo da altura `from_y`: no máximo `STEP_UP` acima ou `DROP`
    /// abaixo, com cada coluna do corpo livre em cada um dos `levels` acima do piso; NaN quando não pode. Água ou
    /// lava sob o centro não é piso.
    pub fn stand(&self, footprint: &[[f64; 2]; 5], levels: &[f64], sx: f64, sz: f64, from_y: f64) -> f64 {
        if footprint.iter().any(|c| !self.carregado(sx + c[0], sz + c[1])) {
            return f64::NAN;
        }
        let g = self.chao(sx, from_y + 1.2, sz, DROP + 1.4);
        if g.is_nan() || g - from_y > STEP_UP || from_y - g > DROP {
            return f64::NAN;
        }
        for c in footprint {
            for (i, level) in levels.iter().enumerate() {
                let (bx, by, bz) = (chao_i(sx + c[0]), chao_i(g + level), chao_i(sz + c[1]));
                if self.topo(bx, by, bz).is_some_and(|max| max > g + 0.01) {
                    return f64::NAN;
                }
                if c[0] == 0.0 && c[1] == 0.0 && i == 0 && self.liquido(bx, by, bz) {
                    return f64::NAN;
                }
            }
        }
        g
    }

    /// O nível sobre o qual um corpo voador paira em (sx, sz): a superfície embaixo (um piso, ou a água), no máximo
    /// `step` acima de `from_y`; `fallback_y` quando não há nenhuma em `down` blocos (o void). NaN com um bloco no
    /// caminho: o corpo ocupa `height` blocos a partir de `lift` acima desse nível, em cada coluna.
    #[allow(clippy::too_many_arguments)]
    pub fn hover(&self, footprint: &[[f64; 2]; 5], lift: f64, height: f64, fallback_y: f64, step: f64, down: f64, sx: f64, sz: f64, from_y: f64) -> f64 {
        if footprint.iter().any(|c| !self.carregado(sx + c[0], sz + c[1])) {
            return f64::NAN;
        }
        let mut g = self.superficie(sx, from_y + 1.2, sz, down + 1.4);
        if g.is_nan() {
            g = fallback_y.min(from_y + step).max(from_y - down);
        } else if g - from_y > step {
            return f64::NAN;
        } else if from_y - g > down {
            g = from_y - down;
        }
        if g + lift < 0.0 || g + lift + height > 256.0 {
            return f64::NAN;
        }
        for c in footprint {
            let (bx, bz) = (chao_i(sx + c[0]), chao_i(sz + c[1]));
            for by in chao_i(g + lift)..=chao_i(g + lift + height) {
                if !self.passavel(bx, by, bz) {
                    return f64::NAN;
                }
            }
        }
        g
    }
}
