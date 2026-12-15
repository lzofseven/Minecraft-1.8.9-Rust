//! Jogador deitado na cama (1.8.9), aplicado a QUALQUER jogador da lista, não só ao próprio.
//!
//! É assim que os servidores deitam os cadáveres (o Murder Mystery do Mush): um jogador (NPC) recebe o S0A Use Bed
//! numa cama (em geral falsa, pelo S23) e o cliente o desenha na pose de dormir. Antes o S0A de outro jogador era
//! descartado e o corpo ficava em pé, parado, com o pé no ar.
//!
//! Do código do 1.8.9 (o jar MCP com Forge e o vanilla ofuscado, `wn`):
//! - `NetHandlerPlayClient.handleUseBed`: `packet.getPlayer(world).trySleep(packet.getBedPosition())`.
//! - `EntityPlayer.trySleep` (no cliente pula as checagens do servidor): `setSize(0.2F, 0.2F)`; com o bloco carregado
//!   e uma cama nele, posição na cama com a ponta da cabeceira e `func_175139_a` (renderOffset de 1,8 para o lado da
//!   cabeceira); sem cama, o centro do bloco. Depois `sleeping = true` e `playerLocation = pos`.
//! - `getBedOrientationInDegrees`: lê a cama do mundo A CADA QUADRO (SUL 90, NORTE 270, OESTE 0, LESTE 180); sem cama,
//!   0 (Forge `isBed`; o vanilla puro faz `getValue(FACING)` sem checar e lançaria exceção).
//! - `RenderPlayer.renderLivingAt`/`rotateCorpse`, com `isEntityAlive() && isPlayerSleeping()`: soma o renderOffset à
//!   posição e gira `getBedOrientationInDegrees` em Y, `getDeathMaxRotation` (90) em Z e 270 em Y, no lugar do
//!   `180 - renderYawOffset` e da inclinação da morte.
//! - `handleAnimation` tipo 2: `wakeUpPlayer(false, false, false)`: `setSize(0.6F, 1.8F)` e, com cama no bloco, a
//!   posição de `BlockBed.getSafeExitLocation(world, pos, 0)` (ou o bloco de cima) + (0,5, 0,1, 0,5).
//!   Movimento NÃO levanta: no 1.8.9 só o servidor (pela animação 2) tira outro jogador da cama.

use glam::{DVec3, Mat4, Vec3};
use mc_world::blocks::BlockTable;
use mc_world::World;

use crate::models::{DEATH_MAX_ROTATION, MODEL_Y_OFFSET};

/// Id do bloco da cama (`Blocks.bed`).
pub const BED: u16 = 26;
/// `trySleep` e `EntityPlayer.onDeath`: `setSize(0.2F, 0.2F)` (a caixa fica assim até o `wakeUpPlayer`).
pub const SMALL_PLAYER_SIZE: (f32, f32) = (0.2, 0.2);
/// `EntityPlayer.getEyeHeight`: 0,2 dormindo (no lugar de 1,62).
pub const SLEEP_EYE_HEIGHT: f32 = 0.2;
/// `trySleep`: a altura do corpo sobre o bloco da cama (`getY() + 0.6875F`).
const BED_TOP: f32 = 0.6875;
/// `trySleep`: o centro do bloco e as pontas do lado da cabeceira (`0.5F`, `0.1F`, `0.9F`).
const CENTER: f32 = 0.5;
const NEAR: f32 = 0.1;
const FAR: f32 = 0.9;
/// `func_175139_a`: o renderOffset para o lado da cabeceira (`1.8F`).
const RENDER_OFFSET: f32 = 1.8;
/// `RenderPlayer.rotateCorpse`: o último giro em Y do jogador deitado (`270.0F`).
const SLEEP_TURN: f32 = 270.0;
/// `wakeUpPlayer`: `setPosition(x + 0.5F, y + 0.1F, z + 0.5F)`.
const WAKE_LIFT: f32 = 0.1;

/// `EnumFacing` horizontal da cama.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    South,
    West,
    North,
    East,
}

impl Facing {
    /// `BlockBed.getStateFromMeta`: `EnumFacing.getHorizontal(meta)` (`HORIZONTALS = SUL, OESTE, NORTE, LESTE`,
    /// índice `meta % 4`).
    pub fn from_meta(meta: u16) -> Self {
        match meta & 3 {
            0 => Facing::South,
            1 => Facing::West,
            2 => Facing::North,
            _ => Facing::East,
        }
    }

    /// A letra dos ganchos de teste (sul, oeste, norte, leste).
    pub fn from_letter(l: &str) -> Option<Self> {
        match l {
            "s" => Some(Facing::South),
            "o" => Some(Facing::West),
            "n" => Some(Facing::North),
            "l" => Some(Facing::East),
            _ => None,
        }
    }

    /// O inverso do `from_meta` (`getHorizontalIndex`), para montar a cama no mundo de teste.
    pub fn meta(self) -> u16 {
        match self {
            Facing::South => 0,
            Facing::West => 1,
            Facing::North => 2,
            Facing::East => 3,
        }
    }

    /// `getFrontOffsetX/Z`.
    pub fn offset(self) -> (i32, i32) {
        match self {
            Facing::South => (0, 1),
            Facing::West => (-1, 0),
            Facing::North => (0, -1),
            Facing::East => (1, 0),
        }
    }

    /// `getBedOrientationInDegrees`.
    pub fn degrees(self) -> f32 {
        match self {
            Facing::South => 90.0,
            Facing::North => 270.0,
            Facing::West => 0.0,
            Facing::East => 180.0,
        }
    }
}

/// A direção da cama no bloco, ou `None` sem cama (Forge `isBed` + `getBedDirection`).
pub fn bed_facing(world: &World, (x, y, z): (i32, i32, i32)) -> Option<Facing> {
    let st = world.block(x, y, z);
    (st >> 4 == BED).then(|| Facing::from_meta(st & 15))
}

/// `World.isBlockLoaded(pos)`: dentro de 0..256 e com a coluna carregada.
fn block_loaded(world: &World, (x, y, z): (i32, i32, i32)) -> bool {
    (0..256).contains(&y) && world.is_loaded(x, z)
}

/// Estado de dormir de um jogador (`sleeping`, `playerLocation`, `renderOffsetX/Z`). Como no Java, o
/// `playerLocation` e o renderOffset continuam depois de acordar; só o `sleeping` decide a pose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sleep {
    pub sleeping: bool,
    pub bed: Option<(i32, i32, i32)>,
    /// `renderOffsetX` e `renderOffsetZ` (o `renderOffsetY` nunca é escrito no 1.8.9).
    pub offset: [f32; 2],
}

impl Sleep {
    /// `EntityPlayer.trySleep` no cliente. Devolve a posição nova (`setPosition`, só a atual: a anterior e o alvo da
    /// interpolação ficam, como no Java).
    pub fn try_sleep(&mut self, world: &World, bed: (i32, i32, i32)) -> DVec3 {
        let (x, y, z) = (bed.0 as f32, bed.1 as f32, bed.2 as f32);
        let facing = block_loaded(world, bed).then(|| bed_facing(world, bed)).flatten();
        let (fx, fz) = match facing {
            Some(f) => {
                // func_175139_a: zera e põe o 1,8 do lado da cabeceira (sem cama ele não roda e o anterior fica).
                self.offset = match f {
                    Facing::South => [0.0, -RENDER_OFFSET],
                    Facing::North => [0.0, RENDER_OFFSET],
                    Facing::West => [RENDER_OFFSET, 0.0],
                    Facing::East => [-RENDER_OFFSET, 0.0],
                };
                match f {
                    Facing::South => (CENTER, FAR),
                    Facing::North => (CENTER, NEAR),
                    Facing::West => (NEAR, CENTER),
                    Facing::East => (FAR, CENTER),
                }
            }
            None => (CENTER, CENTER),
        };
        self.sleeping = true;
        self.bed = Some(bed);
        // A soma é em float e só depois vira double (`(float) x + f`, `f2d`).
        DVec3::new((x + fx) as f64, (y + BED_TOP) as f64, (z + fz) as f64)
    }

    /// `wakeUpPlayer(false, false, false)` pela animação 2. Devolve a posição nova quando há cama no bloco.
    /// (O Java também tira o bit de ocupada da cama no mundo do cliente; ele não muda o desenho da cama.)
    pub fn wake(&mut self, world: &World, table: &BlockTable) -> Option<DVec3> {
        self.sleeping = false;
        let bed = self.bed?;
        let facing = bed_facing(world, bed)?;
        let (x, y, z) = safe_exit(world, table, bed, facing, 0).unwrap_or((bed.0, bed.1 + 1, bed.2));
        Some(DVec3::new((x as f32 + CENTER) as f64, (y as f32 + WAKE_LIFT) as f64, (z as f32 + CENTER) as f64))
    }

    /// `isEntityAlive() && isPlayerSleeping()` do `RenderPlayer`.
    pub fn lying(&self, alive: bool) -> bool {
        alive && self.sleeping
    }

    /// `getBedOrientationInDegrees`, lido do mundo a cada quadro como no Java.
    pub fn orientation(&self, world: &World) -> f32 {
        self.bed.and_then(|b| bed_facing(world, b)).map_or(0.0, Facing::degrees)
    }

    /// O quanto o modelo deitado sai da caixa (o renderOffset), para o culling por oclusão não o esconder.
    pub fn reach(&self) -> f32 {
        if self.sleeping { self.offset[0].abs().max(self.offset[1].abs()) } else { 0.0 }
    }
}

/// `BlockBed.getSafeExitLocation(world, pos, tries)`: dois anéis 3x3 (o da cama e o de trás) procurando chão.
fn safe_exit(world: &World, table: &BlockTable, (x, y, z): (i32, i32, i32), f: Facing, mut tries: i32) -> Option<(i32, i32, i32)> {
    let (ox, oz) = f.offset();
    for l in 0..=1 {
        let (i1, j1) = (x - ox * l - 1, z - oz * l - 1);
        for i2 in i1..=i1 + 2 {
            for j2 in j1..=j1 + 2 {
                if has_room_for_player(world, table, (i2, y, j2)) {
                    if tries <= 0 {
                        return Some((i2, y, j2));
                    }
                    tries -= 1;
                }
            }
        }
    }
    None
}

/// `BlockBed.hasRoomForPlayer`: topo sólido embaixo e nada de material sólido no bloco e no de cima.
fn has_room_for_player(world: &World, table: &BlockTable, (x, y, z): (i32, i32, i32)) -> bool {
    mc_world::states::solid_top(table, world.block(x, y - 1, z))
        && !table.material_solid(world.block(x, y, z))
        && !table.material_solid(world.block(x, y + 1, z))
}

/// A matriz do `RendererLivingEntity.doRender` para o jogador deitado: `renderLivingAt` com o renderOffset, o
/// `RenderPlayer.rotateCorpse` de dormir, `scale(-1, -1, 1)`, o `preRenderCallback` e o `-1.5078125`.
pub fn sleeping_matrix(pos: Vec3, sleep: &Sleep, orientation: f32, scale: f32) -> Mat4 {
    Mat4::from_translation(pos + Vec3::new(sleep.offset[0], 0.0, sleep.offset[1]))
        * Mat4::from_rotation_y(orientation.to_radians())
        * Mat4::from_rotation_z(DEATH_MAX_ROTATION.to_radians())
        * Mat4::from_rotation_y(SLEEP_TURN.to_radians())
        * Mat4::from_scale(Vec3::new(-scale, -scale, scale))
        * Mat4::from_translation(Vec3::new(0.0, MODEL_Y_OFFSET, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mundo com uma coluna carregada em (0, 0) e a cama (pé e cabeceira) na direção dada, cabeceira em (2, 64, 2).
    fn world_with_bed(f: Option<Facing>) -> World {
        let mut w = loaded_world(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                w.set_block(x, 63, z, 1 << 4);
            }
        }
        if let Some(f) = f {
            // Cabeceira: bit 8.
            w.set_block(2, 64, 2, BED << 4 | f.meta() | 8);
        }
        w
    }

    /// Coluna carregada e vazia (como um S26 só de ar).
    fn loaded_world(cx: i32, cz: i32) -> World {
        let mut w = World::new(true);
        w.load(mc_world::ChunkData { x: cx, z: cz, full: true, mask: 0, sections: Vec::new(), biomes: None });
        w
    }

    fn table() -> BlockTable {
        BlockTable::new()
    }

    #[test]
    fn trysleep_nas_quatro_direcoes() {
        // (direção, posição esperada do trySleep, renderOffset, giro do getBedOrientationInDegrees)
        let casos = [
            (Facing::South, (2.5, 64.6875, 2.9), [0.0, -1.8], 90.0),
            (Facing::North, (2.5, 64.6875, 2.1), [0.0, 1.8], 270.0),
            (Facing::West, (2.1, 64.6875, 2.5), [1.8, 0.0], 0.0),
            (Facing::East, (2.9, 64.6875, 2.5), [-1.8, 0.0], 180.0),
        ];
        for (f, (x, y, z), off, deg) in casos {
            let w = world_with_bed(Some(f));
            let mut s = Sleep::default();
            let p = s.try_sleep(&w, (2, 64, 2));
            assert!((p - DVec3::new(x, y, z)).abs().max_element() < 1e-6, "{f:?}: {p}");
            assert_eq!(s.offset, off, "{f:?}");
            assert_eq!(s.orientation(&w), deg, "{f:?}");
            assert!(s.sleeping && s.lying(true) && !s.lying(false));
        }
    }

    #[test]
    fn metadado_ida_e_volta() {
        for f in [Facing::South, Facing::West, Facing::North, Facing::East] {
            assert_eq!(Facing::from_meta(f.meta()), f);
            // Ocupada (4) e cabeceira (8) não mudam a direção.
            assert_eq!(Facing::from_meta(f.meta() | 4 | 8), f);
        }
    }

    #[test]
    fn soma_em_float_como_o_java() {
        // (float) -5 + 0.9F = -4.1F, que em double é -4.099999904632568 (não -4.1).
        let mut w = loaded_world(-1, -1);
        w.set_block(-5, 10, -5, BED << 4 | 3 | 8);
        let mut s = Sleep::default();
        let p = s.try_sleep(&w, (-5, 10, -5));
        assert_eq!(p.x, (-5.0f32 + 0.9f32) as f64);
        assert_ne!(p.x, -4.1);
    }

    #[test]
    fn sem_cama_deita_no_centro_com_giro_zero() {
        // Bloco carregado sem cama (o padrão do Forge: centro, 0 graus, sem renderOffset novo).
        let w = world_with_bed(None);
        let mut s = Sleep::default();
        let p = s.try_sleep(&w, (2, 64, 2));
        assert_eq!(p, DVec3::new(2.5, 64.6875, 2.5));
        assert_eq!(s.offset, [0.0, 0.0]);
        assert_eq!(s.orientation(&w), 0.0);
        assert!(s.sleeping);
        // Fora do mundo carregado e fora de 0..256 também.
        let mut s = Sleep::default();
        assert_eq!(s.try_sleep(&w, (100, 64, 100)), DVec3::new(100.5, 64.6875, 100.5));
        let mut s = Sleep::default();
        assert_eq!(s.try_sleep(&w, (2, 300, 2)).y, 300.6875);
        assert!(s.sleeping);
    }

    #[test]
    fn sem_cama_guarda_o_offset_anterior() {
        // func_175139_a só roda com cama: o renderOffset de antes fica (como no Java).
        let w = world_with_bed(Some(Facing::East));
        let mut s = Sleep::default();
        s.try_sleep(&w, (2, 64, 2));
        s.try_sleep(&w, (5, 64, 5));
        assert_eq!(s.offset, [-1.8, 0.0]);
        assert_eq!(s.orientation(&w), 0.0);
    }

    #[test]
    fn orientacao_segue_o_mundo_a_cada_quadro() {
        // A cama chega depois do S0A (S23 atrasado): o giro passa a valer, a posição fica a do centro.
        let mut w = world_with_bed(None);
        let mut s = Sleep::default();
        s.try_sleep(&w, (2, 64, 2));
        assert_eq!(s.orientation(&w), 0.0);
        w.set_block(2, 64, 2, BED << 4 | 2 | 8);
        assert_eq!(s.orientation(&w), 270.0);
    }

    #[test]
    fn acordar_levanta_e_sai_da_cama() {
        let w = world_with_bed(Some(Facing::South));
        let t = table();
        let mut s = Sleep::default();
        s.try_sleep(&w, (2, 64, 2));
        let p = s.wake(&w, &t).expect("com cama sai para um lugar livre");
        assert!(!s.sleeping && !s.lying(true));
        // getSafeExitLocation: primeiro lugar livre do anel 3x3 em volta da cabeceira, de x-1/z-1 para frente.
        assert_eq!(p, DVec3::new(1.5, (64.0f32 + 0.1) as f64, 1.5));
        // Acordar de novo, ou sem nunca ter deitado, não quebra.
        let mut nunca = Sleep::default();
        assert_eq!(nunca.wake(&w, &t), None);
        assert!(!nunca.sleeping);
    }

    #[test]
    fn acordar_sem_cama_so_levanta() {
        let w = world_with_bed(None);
        let mut s = Sleep::default();
        s.try_sleep(&w, (2, 64, 2));
        assert_eq!(s.wake(&w, &table()), None);
        assert!(!s.sleeping);
    }

    #[test]
    fn matriz_deitada_como_o_gl() {
        // A sola do modelo (y = 1,5078125 no espaço do modelo, a origem do corpo em pé) fica no renderOffset; o
        // pescoço (24 px acima da sola, escala 0,9375) deita na altura da sola, para o lado da cabeceira.
        for (f, deg) in [(Facing::South, 90.0), (Facing::North, 270.0), (Facing::West, 0.0), (Facing::East, 180.0)] {
            let mut s = Sleep::default();
            let w = world_with_bed(Some(f));
            s.try_sleep(&w, (2, 64, 2));
            let m = sleeping_matrix(Vec3::ZERO, &s, deg, 0.9375);
            let pes = m.transform_point3(Vec3::new(0.0, -MODEL_Y_OFFSET, 0.0));
            assert!((pes - Vec3::new(s.offset[0], 0.0, s.offset[1])).length() < 1e-5, "{f:?}: {pes}");
            let cabeca = m.transform_point3(Vec3::new(0.0, -MODEL_Y_OFFSET - 1.5, 0.0));
            // Deitado: o pescoço fica na altura da sola, 1,5*0,9375 para o lado da cabeceira (oposto ao offset).
            assert!((cabeca.y - pes.y).abs() < 1e-5, "{f:?}: {cabeca}");
            let lado = (cabeca - pes).normalize();
            let esperado = -Vec3::new(s.offset[0], 0.0, s.offset[1]).normalize();
            assert!((lado - esperado).length() < 1e-4, "{f:?}: {lado} vs {esperado}");
            assert!(((cabeca - pes).length() - 1.5 * 0.9375).abs() < 1e-5);
        }
    }
}
