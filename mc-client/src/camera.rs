//! Câmera do `EntityRenderer`: FOV com o modificador de corrida/voo
//! (`updateFovModifierHand`), dano (`hurtCameraEffect`), balanço ao andar
//! (`setupViewBobbing`), primeira/terceira pessoa (`orientCamera`) e a projeção da mão.

use glam::{DVec3, Mat4, Vec3};
use mc_world::blocks::BlockTable;
use mc_world::World;

use crate::block_physics::{BLOCKS, MATERIALS, M_WATER};
use crate::interact;
use crate::mth;
use crate::physics::Player;

/// `GL rotate(ângulo em graus, eixo)`.
pub fn rot(deg: f32, x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_axis_angle(Vec3::new(x, y, z).normalize(), deg.to_radians())
}

/// `orientCamera` dormindo: `translate(0, 0.3F, 0)` na visão e o `f = getEyeHeight() + 1`.
const SLEEP_CAMERA_LIFT: f32 = 0.3;
const SLEEP_CAMERA_EYE: f32 = 1.0;

pub fn tr(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}

pub struct CameraState {
    /// OptiFine `ofDynamicFov` e o balanço do dano (LzTweaks/nohurtcam).
    pub dynamic_fov: bool,
    pub hurtcam: bool,
    /// Perspective Mod: yaw/pitch da câmera solta (o `orientCamera` lê estes no lugar dos do jogador).
    pub free_look: Option<(f32, f32)>,
    /// Altura dos olhos da entidade da câmera quando não é o próprio jogador (S43).
    pub eye_override: Option<f32>,
    pub fov_hand: f32,
    pub fov_hand_prev: f32,
    /// `gameSettings.thirdPersonView`: 0 primeira pessoa, 1 de costas, 2 de frente.
    pub third_person: u8,
    /// `thirdPersonDistance` (fixo em 4 na 1.8).
    pub distance: f32,
    /// `gameSettings.fovSetting` e `viewBobbing` (padrões do options.txt).
    pub fov_setting: f32,
    pub view_bobbing: bool,
    /// `rendererUpdateCount` (sobe um por tick).
    pub ticks: u32,
    /// `prevTimeInPortal`/`timeInPortal` do jogador e náusea ativa (distorção do portal e da náusea).
    pub portal: (f32, f32),
    pub confusion: bool,
    /// `mod_animacoes` agachar 1.7 (`LegacyEyeHeight` do OverflowAnimations com `longerUnsneak LONG`).
    pub legacy_sneak: bool,
    /// Altura dos olhos suavizada do tick anterior e do atual, e se a câmera era o próprio jogador.
    eye: Option<(f32, f32)>,
    eye_own: bool,
    /// Se o olho guardado era de quem dormia (trocou: o olho pula para o alvo).
    eye_sleeping: bool,
}

/// `LegacyEyeHeight.tick` com `longerUnsneak LONG`: ao levantar sobe esta fração do que falta por tick.
const UNSNEAK_RATE: f32 = 0.6;

/// Um tick do olho do agachar 1.7: desce na hora e, ao levantar, anda `UNSNEAK_RATE` do que falta.
pub fn legacy_eye_step(cur: f32, target: f32) -> f32 {
    if target > cur {
        cur + (target - cur) * UNSNEAK_RATE
    } else {
        target
    }
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            dynamic_fov: true,
            hurtcam: true,
            free_look: None,
            eye_override: None,
            fov_hand: 1.0,
            fov_hand_prev: 1.0,
            third_person: 0,
            distance: 4.0,
            fov_setting: 70.0,
            view_bobbing: true,
            ticks: 0,
            portal: (0.0, 0.0),
            confusion: false,
            legacy_sneak: false,
            eye: None,
            eye_own: true,
            eye_sleeping: false,
        }
    }
}

/// Resultado de `setupCameraTransform` para um quadro.
pub struct View {
    pub view: Mat4,
    /// Posição real da câmera (para neblina, ordenação e culling).
    pub eye: DVec3,
    pub fov: f32,
    pub hand_fov: f32,
    /// `hurtCameraEffect` + `setupViewBobbing` (a base da mão).
    pub hand_base: Mat4,
    /// Os giros do `orientCamera` (pitch e yaw + 180), sem balanço nem deslocamentos.
    pub orient: Mat4,
    /// A mesma visão com a origem no olho do jogador em vez do mundo: a do `renderSky`, que o Java desenha com a
    /// modelview inteira do `setupCameraTransform` (balanço, dano, o recuo e os giros da terceira pessoa).
    pub sky: Mat4,
}

impl CameraState {
    /// `updateFovModifierHand` (no começo do tick, antes do jogador andar).
    pub fn tick(&mut self, p: &Player) {
        self.ticks = self.ticks.wrapping_add(1);
        // LegacyEyeHeight.tick (antes do updateEquippedItem): recomeça no alvo quando a câmera muda de entidade.
        let own = self.eye_override.is_none();
        let target = p.eye_height() as f32;
        let cur = match self.eye {
            Some((_, c)) if self.eye_own == own && self.eye_sleeping == p.sleep.sleeping => c,
            _ => target,
        };
        self.eye_own = own;
        // Deitar e levantar trocam o olho na hora (o `getEyeHeight` muda junto com o `setSize`), sem a subida suave.
        self.eye_sleeping = p.sleep.sleeping;
        self.eye = Some((cur, if self.legacy_sneak { legacy_eye_step(cur, target) } else { target }));
        let f = if self.dynamic_fov { p.fov_modifier() } else { 1.0 };
        self.fov_hand_prev = self.fov_hand;
        self.fov_hand += (f - self.fov_hand) * 0.5;
        self.fov_hand = self.fov_hand.clamp(0.1, 1.5);
    }

    /// Altura dos olhos do próprio jogador neste quadro: a suavizada do agachar 1.7 (`LegacyEyeHeight.get`)
    /// ou a do `getEyeHeight`.
    pub fn own_eye(&self, p: &Player, partial: f32) -> f32 {
        match self.eye {
            Some((a, b)) if self.legacy_sneak && self.eye_sleeping == p.sleep.sleeping => a + (b - a) * partial,
            _ => p.eye_height() as f32,
        }
    }

    /// `EntityPlayerSP` novo (respawn, troca de mundo): para o `LegacyEyeHeight` é outra câmera, o olho recomeça
    /// no alvo em vez de subir devagar.
    pub fn reset_eye(&mut self) {
        self.eye = None;
    }

    /// `LegacyEyeHeight.modelOffset`: o próprio jogador (sendo a câmera) desce junto com o olho, de 0 a 0,08.
    pub fn sneak_drop(&self, p: &Player, partial: f32) -> f32 {
        // Deitado, o corpo fica na cama: o olho de 0,2 não é agachar.
        if !self.legacy_sneak || self.eye_override.is_some() || p.sleep.sleeping {
            return 0.0;
        }
        (crate::physics::EYE_HEIGHT - self.own_eye(p, partial)).clamp(0.0, crate::physics::SNEAK_EYE_DROP)
    }

    /// F5: primeira -> costas -> frente.
    pub fn cycle(&mut self) {
        self.third_person = (self.third_person + 1) % 3;
    }

    /// `hurtCameraEffect`.
    fn hurt(p: &Player, partial: f32) -> Mat4 {
        let mut f = p.hurt_time as f32 - partial;
        if f < 0.0 || p.max_hurt_time == 0 {
            return Mat4::IDENTITY;
        }
        f /= p.max_hurt_time as f32;
        f = mth::sin(f * f * f * f * mth::PI);
        let y = p.attacked_at_yaw;
        rot(-y, 0.0, 1.0, 0.0) * rot(-f * 14.0, 0.0, 0.0, 1.0) * rot(y, 0.0, 1.0, 0.0)
    }

    /// `setupViewBobbing`.
    fn bobbing(p: &Player, partial: f32) -> Mat4 {
        let f = p.distance_walked - p.prev_distance_walked;
        let f1 = -(p.distance_walked + f * partial);
        let f2 = p.prev_camera_yaw + (p.camera_yaw - p.prev_camera_yaw) * partial;
        let f3 = p.prev_camera_pitch + (p.camera_pitch - p.prev_camera_pitch) * partial;
        tr(mth::sin(f1 * mth::PI) * f2 * 0.5, -(mth::cos(f1 * mth::PI) * f2).abs(), 0.0)
            * rot(mth::sin(f1 * mth::PI) * f2 * 3.0, 0.0, 0.0, 1.0)
            * rot((mth::cos(f1 * mth::PI - 0.2) * f2).abs() * 5.0, 1.0, 0.0, 0.0)
            * rot(f3, 1.0, 0.0, 0.0)
    }

    /// Distorção do portal e da náusea (`setupCameraTransform`, depois do balanço e antes do `orientCamera`).
    pub fn warp(&self, partial: f32) -> Mat4 {
        let f1 = self.portal.0 + (self.portal.1 - self.portal.0) * partial;
        if f1 <= 0.0 {
            return Mat4::IDENTITY;
        }
        let i = if self.confusion { 7.0 } else { 20.0 };
        let mut f2 = 5.0 / (f1 * f1 + 5.0) - f1 * 0.04;
        f2 *= f2;
        let a = (self.ticks as f32 + partial) * i;
        rot(a, 0.0, 1.0, 1.0) * Mat4::from_scale(Vec3::new(1.0 / f2, 1.0, 1.0)) * rot(-a, 0.0, 1.0, 1.0)
    }

    /// `setupCameraTransform` + `orientCamera`.
    pub fn view(&self, p: &Player, w: &World, t: &BlockTable, partial: f32) -> View {
        let feet = p.prev + (p.pos - p.prev) * partial as f64;
        let eye_h = self.eye_override.unwrap_or_else(|| self.own_eye(p, partial));
        let eye = feet + DVec3::new(0.0, eye_h as f64, 0.0);
        let mut base = if self.hurtcam { Self::hurt(p, partial) } else { Mat4::IDENTITY };
        if self.view_bobbing {
            base *= Self::bobbing(p, partial);
        }
        let (look_yaw, look_pitch) = self.free_look.unwrap_or((p.yaw, p.pitch));
        let (yaw, pitch) = match self.free_look {
            Some(l) => l,
            None => (p.prev_yaw + (p.yaw - p.prev_yaw) * partial, p.prev_pitch + (p.pitch - p.prev_pitch) * partial),
        };
        let mut m = base * self.warp(partial);
        // orientCamera dormindo: no lugar da terceira pessoa, sobe 0,3 na visão e gira só para o lado da cama
        // (`getHorizontalIndex * 90` do bloco onde o jogador está); os giros do yaw/pitch logo depois se anulam com os
        // de baixo, então a visão não segue o mouse. Sem cama no bloco, fica só o deslocamento.
        let sleeping_turn = p.sleep.sleeping.then(|| {
            let at = (mth::floor(p.pos.x), mth::floor(p.pos.y), mth::floor(p.pos.z));
            crate::cama::bed_facing(w, at).map_or(0.0, |f| f.meta() as f32 * 90.0)
        });
        let orient = if let Some(turn) = sleeping_turn {
            m *= tr(0.0, SLEEP_CAMERA_LIFT, 0.0);
            rot(turn, 0.0, 1.0, 0.0)
        } else {
            self.orient_awake(&mut m, eye, (look_yaw, look_pitch), w, t);
            rot(pitch, 1.0, 0.0, 0.0) * rot(yaw + 180.0, 0.0, 1.0, 0.0)
        };
        m *= orient;
        let sky = m;
        // Dormindo, o `f` do orientCamera é a altura do olho + 1.
        let eye_drop = if sleeping_turn.is_some() { eye_h + SLEEP_CAMERA_EYE } else { eye_h };
        m *= tr(0.0, -eye_drop, 0.0);
        // O mundo é desenhado em coordenadas absolutas: desloca pelos pés interpolados.
        let view = m * Mat4::from_translation(-feet.as_vec3());
        let cam_pos = view.inverse().transform_point3(Vec3::ZERO).as_dvec3();
        let water = in_water_at(w, cam_pos);
        let mut fov = self.fov_setting * (self.fov_hand_prev + (self.fov_hand - self.fov_hand_prev) * partial);
        let mut hand_fov = 70.0;
        if water {
            fov = fov * 60.0 / 70.0;
            hand_fov = hand_fov * 60.0 / 70.0;
        }
        View { view, eye: cam_pos, fov, hand_fov, hand_base: base, orient, sky }
    }

    /// O resto do `orientCamera` acordado: a terceira pessoa (recuo com o raio contra os blocos) ou o -0,1 da primeira.
    fn orient_awake(&self, m: &mut Mat4, eye: DVec3, (look_yaw, look_pitch): (f32, f32), w: &World, t: &BlockTable) {
        if self.third_person > 0 {
            let mut d3 = self.distance as f64;
            let f1 = look_yaw;
            let mut f2 = look_pitch;
            if self.third_person == 2 {
                f2 += 180.0;
            }
            let k = mth::PI / 180.0;
            let d4 = (-mth::sin(f1 * k) * mth::cos(f2 * k)) as f64 * d3;
            let d5 = (mth::cos(f1 * k) * mth::cos(f2 * k)) as f64 * d3;
            let d6 = (-mth::sin(f2 * k)) as f64 * d3;
            for i in 0..8 {
                let f3 = ((i & 1) * 2 - 1) as f32 * 0.1;
                let f4 = ((i >> 1 & 1) * 2 - 1) as f32 * 0.1;
                let f5 = ((i >> 2 & 1) * 2 - 1) as f32 * 0.1;
                let from = eye + DVec3::new(f3 as f64, f4 as f64, f5 as f64);
                let to = DVec3::new(eye.x - d4 + f3 as f64 + f5 as f64, eye.y - d6 + f4 as f64, eye.z - d5 + f5 as f64);
                let len = (to - from).length();
                if let Some(hit) = interact::raycast(w, t, from, to - from, len) {
                    let d7 = hit.point.distance(eye);
                    if d7 < d3 {
                        d3 = d7;
                    }
                }
            }
            if self.third_person == 2 {
                *m *= rot(180.0, 0.0, 1.0, 0.0);
            }
            *m *= rot(look_pitch - f2, 1.0, 0.0, 0.0) * rot(look_yaw - f1, 0.0, 1.0, 0.0) * tr(0.0, 0.0, -d3 as f32) * rot(f1 - look_yaw, 0.0, 1.0, 0.0) * rot(f2 - look_pitch, 1.0, 0.0, 0.0);
        } else {
            *m *= tr(0.0, 0.0, -0.1);
        }
    }
}

/// `Entity.isInsideOfMaterial(Material.water)` do jogador (olhos dentro da água, com a altura da superfície).
pub fn eyes_in_water(w: &World, p: &Player) -> bool {
    let y = p.pos.y + p.eye_height();
    let (x, by, z) = (mth::floor(p.pos.x), mth::floor(y), mth::floor(p.pos.z));
    let st = w.block(x, by, z);
    let id = (st >> 4) as usize;
    if BLOCKS[id].0 != M_WATER {
        return false;
    }
    let mut level = (st & 15) as i32;
    if level >= 8 {
        level = 0;
    }
    let f = (level + 1) as f32 / 9.0 - 0.111_111_11;
    y < ((by + 1) as f32 - f) as f64
}

/// `ActiveRenderInfo.getBlockAtEntityViewpoint` == água (com a altura da superfície).
fn in_water_at(w: &World, p: DVec3) -> bool {
    let (x, y, z) = (mth::floor(p.x), mth::floor(p.y), mth::floor(p.z));
    let st = w.block(x, y, z);
    let mut id = (st >> 4) as usize;
    if MATERIALS[BLOCKS[id].0 as usize].liquid {
        let mut level = (st & 15) as i32;
        if level >= 8 {
            level = 0;
        }
        let f = (level + 1) as f32 / 9.0 - 0.11111111;
        let f1 = (y + 1) as f32 - f;
        if p.y >= f1 as f64 {
            id = (w.block(x, y + 1, z) >> 4) as usize;
        }
    }
    BLOCKS[id].0 == M_WATER
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primeira_pessoa_olha_para_o_yaw() {
        let mut p = Player::default();
        p.set_position(DVec3::new(0.0, 64.0, 0.0));
        p.prev = p.pos;
        let w = World::new(true);
        let t = BlockTable::new();
        let c = CameraState { view_bobbing: false, ..Default::default() };
        let v = c.view(&p, &w, &t, 0.0);
        // Yaw 0 olha para +Z: um ponto à frente fica em -Z da câmera.
        let ahead = v.view.transform_point3(Vec3::new(0.0, 65.62, 5.0));
        assert!(ahead.z < 0.0 && ahead.x.abs() < 1e-4 && ahead.y.abs() < 1e-3, "{ahead:?}");
        // O olho fica 0,1 atrás do ponto dos olhos (translate(0, 0, -0.1)).
        assert!((v.eye - DVec3::new(0.0, 64.0 + 1.62f32 as f64, -0.1)).length() < 1e-4, "{:?}", v.eye);
        assert_eq!(v.fov, 70.0);
    }

    /// Para onde a câmera olha, no mundo.
    fn looking(v: &View) -> Vec3 {
        v.view.inverse().transform_vector3(Vec3::new(0.0, 0.0, -1.0)).normalize()
    }

    #[test]
    fn dormindo_a_camera_deita_virada_para_o_pe_da_cama() {
        use crate::cama::{Facing, BED};
        let t = BlockTable::new();
        let mut w = World::new(true);
        w.load(mc_world::ChunkData { x: 0, z: 0, full: true, mask: 0, sections: Vec::new(), biomes: None });
        // Cabeceira para cada lado: a visão vai para o pé (o oposto), qualquer que seja o yaw/pitch do jogador.
        for (f, foot) in [(Facing::South, Vec3::NEG_Z), (Facing::West, Vec3::X), (Facing::North, Vec3::Z), (Facing::East, Vec3::NEG_X)] {
            w.set_block(2, 64, 2, BED << 4 | f.meta() | 8);
            for (yaw, pitch) in [(0.0, 0.0), (137.0, -60.0)] {
                let mut p = Player::default();
                p.try_sleep(&w, (2, 64, 2));
                p.prev = p.pos;
                (p.yaw, p.pitch, p.prev_yaw, p.prev_pitch) = (yaw, pitch, yaw, pitch);
                for third in [0, 1, 2] {
                    let c = CameraState { view_bobbing: false, third_person: third, ..Default::default() };
                    let v = c.view(&p, &w, &t, 1.0);
                    assert!((looking(&v) - foot).length() < 1e-4, "{f:?} {yaw} F5={third}: {:?}", looking(&v));
                    // translate(0, 0.3) e f = 0,2 + 1: o olho fica 0,9 acima dos pés, sem recuo de terceira pessoa.
                    assert!((v.eye - (p.pos + DVec3::new(0.0, 0.9, 0.0))).length() < 1e-4, "{:?} {:?}", v.eye, p.pos);
                }
            }
        }
        // Sem cama no bloco: só o deslocamento, olhando para o norte (-Z).
        let mut p = Player::default();
        p.try_sleep(&w, (9, 64, 9));
        p.prev = p.pos;
        let v = CameraState { view_bobbing: false, ..Default::default() }.view(&p, &w, &t, 1.0);
        assert!((looking(&v) - Vec3::NEG_Z).length() < 1e-4);
        // Acordado, volta a seguir o yaw.
        p.wake_up(&w, &t);
        p.yaw = 90.0;
        p.prev_yaw = 90.0;
        let v = CameraState { view_bobbing: false, ..Default::default() }.view(&p, &w, &t, 1.0);
        assert!((looking(&v) - Vec3::NEG_X).length() < 1e-4, "{:?}", looking(&v));
    }

    #[test]
    fn agachar_1_7_nao_afunda_quem_dorme_e_o_olho_volta_na_hora() {
        let (w, t) = (World::new(true), BlockTable::new());
        let mut p = Player::default();
        let mut c = CameraState { legacy_sneak: true, ..Default::default() };
        c.tick(&p);
        p.try_sleep(&w, (0, 64, 0));
        // Antes do tick seguinte o olho já é o de dormir, e o corpo não desce.
        assert_eq!(c.own_eye(&p, 0.5), 0.2f32);
        assert_eq!(c.sneak_drop(&p, 0.5), 0.0);
        c.tick(&p);
        assert_eq!((c.own_eye(&p, 0.0), c.own_eye(&p, 1.0)), (0.2f32, 0.2f32));
        assert_eq!(c.sneak_drop(&p, 0.5), 0.0);
        // Acorda: 1,62 na hora, antes e depois do tick, sem a subida suave do agachar 1.7.
        p.wake_up(&w, &t);
        assert_eq!(c.own_eye(&p, 0.5), 1.62);
        c.tick(&p);
        assert_eq!((c.own_eye(&p, 0.0), c.own_eye(&p, 1.0)), (1.62, 1.62));
        assert_eq!(c.sneak_drop(&p, 0.5), 0.0);
    }

    #[test]
    fn agachar_1_7_desce_na_hora_e_sobe_suave() {
        let mut p = Player::default();
        let mut c = CameraState { legacy_sneak: true, ..Default::default() };
        c.tick(&p);
        assert_eq!(c.own_eye(&p, 0.5), 1.62);
        // Agacha: o tick seguinte já vai a 1,54 (o quadro interpola de 1,62 a 1,54 nesse tick).
        p.sneaking = true;
        c.tick(&p);
        assert!((c.own_eye(&p, 0.0) - 1.62).abs() < 1e-6 && (c.own_eye(&p, 1.0) - 1.54).abs() < 1e-6);
        assert!((c.own_eye(&p, 0.5) - 1.58).abs() < 1e-6);
        c.tick(&p);
        assert!((c.own_eye(&p, 0.3) - 1.54).abs() < 1e-6);
        // Levanta: eye += (1,62 - eye) * 0,6 por tick (LegacyEyeHeight.tick com LONG).
        p.sneaking = false;
        let mut want = 1.54f32;
        for _ in 0..6 {
            c.tick(&p);
            want += (1.62 - want) * 0.6;
            assert!((c.own_eye(&p, 1.0) - want).abs() < 1e-6, "{} {want}", c.own_eye(&p, 1.0));
        }
        assert!(1.62 - c.own_eye(&p, 1.0) < 1e-3);
    }

    #[test]
    fn modelo_do_proprio_jogador_desce_com_o_olho() {
        let mut p = Player::default();
        let mut c = CameraState { legacy_sneak: true, ..Default::default() };
        c.tick(&p);
        p.sneaking = true;
        c.tick(&p);
        c.tick(&p);
        assert!((c.sneak_drop(&p, 1.0) - 0.08).abs() < 1e-6);
        p.sneaking = false;
        c.tick(&p);
        // Um tick depois de levantar: 0,08 x 0,4 = 0,032.
        assert!((c.sneak_drop(&p, 1.0) - 0.032).abs() < 1e-5, "{}", c.sneak_drop(&p, 1.0));
        // Câmera em outra entidade (S43) ou estilo 1.8: o modelo não desce e o olho é o do getEyeHeight.
        c.eye_override = Some(0.5);
        assert_eq!(c.sneak_drop(&p, 1.0), 0.0);
        let v = CameraState { legacy_sneak: false, ..Default::default() };
        p.sneaking = true;
        assert_eq!((v.sneak_drop(&p, 1.0), v.own_eye(&p, 0.5)), (0.0, 1.62 - 0.08));
    }

    #[test]
    fn olho_recomeca_ao_trocar_a_entidade_da_camera() {
        let mut p = Player::default();
        p.sneaking = true;
        let mut c = CameraState { legacy_sneak: true, eye_override: Some(1.0), ..Default::default() };
        c.tick(&p);
        c.eye_override = None;
        // Voltou para o próprio jogador agachado: começa em 1,54, sem subir/descer do valor antigo.
        c.tick(&p);
        assert!((c.own_eye(&p, 0.0) - 1.54).abs() < 1e-6);
        // Respawn em pé logo depois de morrer agachado: o olho novo já começa em 1,62.
        c.reset_eye();
        p.sneaking = false;
        c.tick(&p);
        assert_eq!((c.own_eye(&p, 0.0), c.own_eye(&p, 1.0)), (1.62, 1.62));
    }

    #[test]
    fn fov_da_corrida_suaviza_por_tick() {
        let mut p = Player::default();
        p.set_sprinting(true);
        let mut c = CameraState::default();
        c.tick(&p);
        // 1 + (1,15 - 1) * 0,5.
        assert!((c.fov_hand - 1.075).abs() < 1e-6 && c.fov_hand_prev == 1.0);
        for _ in 0..30 {
            c.tick(&p);
        }
        assert!((c.fov_hand - 1.15).abs() < 1e-5);
    }

    #[test]
    fn terceira_pessoa_afasta_quatro_blocos() {
        let mut p = Player::default();
        p.set_position(DVec3::new(0.0, 100.0, 0.0));
        p.prev = p.pos;
        let w = World::new(true);
        let t = BlockTable::new();
        let mut c = CameraState { view_bobbing: false, ..Default::default() };
        c.cycle();
        let v = c.view(&p, &w, &t, 0.0);
        let head = DVec3::new(0.0, 100.0 + 1.62f32 as f64, 0.0);
        assert!((v.eye.distance(head) - 4.0).abs() < 1e-3 && v.eye.z < 0.0, "{:?}", v.eye);
        c.cycle();
        let v = c.view(&p, &w, &t, 0.0);
        assert!((v.eye.distance(head) - 4.0).abs() < 1e-3 && v.eye.z > 0.0, "{:?}", v.eye);
    }

    #[test]
    fn visao_do_ceu_e_a_do_mundo_com_a_origem_no_olho() {
        // O céu era desenhado com uma visão própria, montada só com o yaw/pitch do jogador: na terceira pessoa de
        // frente ele ficava ao contrário e girava com o mouse. Agora um ponto do céu cai no mesmo lugar da tela pela
        // visão do mundo e pela do céu, nos três modos de câmera e olhando reto para baixo.
        let mut p = Player::default();
        p.set_position(DVec3::new(10.0, 100.0, -7.0));
        p.prev = p.pos;
        (p.yaw, p.prev_yaw, p.pitch, p.prev_pitch) = (33.0, 33.0, 90.0, 90.0);
        let (w, t) = (World::new(true), BlockTable::new());
        let mut c = CameraState { view_bobbing: false, ..Default::default() };
        for modo in 0..3 {
            let v = c.view(&p, &w, &t, 0.0);
            let olho = p.pos + DVec3::new(0.0, c.own_eye(&p, 0.0) as f64, 0.0);
            let ponto = Vec3::new(3.0, 100.0, -20.0);
            let pelo_mundo = v.view.transform_point3(olho.as_vec3() + ponto);
            let pelo_ceu = v.sky.transform_point3(ponto);
            assert!(pelo_mundo.abs_diff_eq(pelo_ceu, 1e-3), "modo {modo}: {pelo_mundo:?} e {pelo_ceu:?}");
            c.cycle();
        }
    }
}

#[cfg(test)]
mod warp_tests {
    use super::*;

    #[test]
    fn warp_do_portal_e_da_nausea() {
        let mut c = CameraState::default();
        assert_eq!(c.warp(0.5), Mat4::IDENTITY, "sem portal nem náusea não distorce");
        c.portal = (0.5, 0.5);
        c.ticks = 0;
        // Ângulo 0: só a escala 1/f2 no X, com f2 = (5/(0,25+5) - 0,02)².
        let f2 = (5.0f32 / 5.25 - 0.02).powi(2);
        let m = c.warp(0.0);
        assert!((m.x_axis.x - 1.0 / f2).abs() < 1e-5);
        assert!((m.y_axis.y - 1.0).abs() < 1e-5);
        // A náusea gira mais devagar (7 graus por tick em vez de 20).
        c.ticks = 3;
        c.confusion = true;
        assert!((c.warp(0.0) - rot(21.0, 0.0, 1.0, 1.0) * Mat4::from_scale(Vec3::new(1.0 / f2, 1.0, 1.0)) * rot(-21.0, 0.0, 1.0, 1.0)).abs_diff_eq(Mat4::ZERO, 1e-5));
    }
}
