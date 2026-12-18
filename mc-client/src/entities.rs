//! Entidades do cliente: estado vindo da rede, interpolação de 3 ticks
//! (`setPositionAndRotation2`), corpo x cabeça, balanço de braços e pernas,
//! soco, lista de jogadores e montagem da geometria de cada quadro (modelos e nomes).

use std::borrow::Cow;
use std::collections::HashMap;

use glam::{DVec3, Mat4, Vec3, Vec4};
use mc_render::ui::{UiBatch, UiVertex};
use mc_render::{Camera, DrawItem, Jar, Renderer, Tex};
use mc_world::chunk::Section;
use mc_world::mesh::{Geometry, Vertex};
use mc_world::World;

use crate::entity_net::{EntityPacket, MetaValue, PlayerListAction, ProfileProperty, Slot, Uuid};
use crate::models::{living_matrix, Anim, Biped, Sink, Villager, FULL_LIGHT};
use crate::physics::Player;
use crate::skins::{default_skin, skin_from_properties, SkinRef, Textures};

/// Entrada da lista de jogadores (tab).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerInfo {
    pub name: String,
    /// Nome de exibição como componente de chat (JSON), se o servidor mandou.
    pub display_name: Option<String>,
    pub ping: i32,
    pub gamemode: i32,
    pub skin: Option<SkinRef>,
    pub properties: Vec<ProfileProperty>,
}

impl PlayerInfo {
    /// NPC do servidor na tab (hologramas e bonecos do lobby), que a tab e o overlay do Mush escondem. O Mush manda
    /// todos com o modo de jogo NOT_SET (-1), que nenhum jogador tem: conferido em 1.772 entradas gravadas (512 NPCs,
    /// todos -1; 1.260 jogadores, nenhum). UUID versão 2 é o NPC de plugins como o Citizens.
    pub fn is_npc(&self, uuid: u128) -> bool {
        self.gamemode < 0 || (uuid >> 76) & 0xF == 2
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Player { uuid: Uuid, name: String, skin: Option<SkinRef> },
    /// Id de mob do `EntityList` (50 creeper, 54 zumbi, 120 aldeão...).
    Mob(u8),
    /// Tipo de objeto do 0x0E (2 item, 78 armor stand...) e o campo extra.
    Object { kind: u8, data: i32 },
}

pub const ARMOR_STAND: u8 = 78;
pub const ITEM: u8 = 2;

/// Graus de um ângulo em byte.
pub fn angle(b: i8) -> f32 {
    b as f32 * 360.0 / 256.0
}

/// `MathHelper.wrapAngleTo180_float`.
pub fn wrap_deg(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

/// `RendererLivingEntity.interpolateRotation`.
pub fn lerp_rot(prev: f32, cur: f32, t: f32) -> f32 {
    let mut d = cur - prev;
    while d < -180.0 {
        d += 360.0;
    }
    while d >= 180.0 {
        d -= 360.0;
    }
    prev + t * d
}

/// `RendererLivingEntity.doRender` montado (`isRiding`): numa montaria viva (`EntityLivingBase`) o corpo segue o
/// `renderYawOffset` dela, com a cabeça a no máximo 85° dele (e o empurrão de 1/5 depois dos 50°). Devolve o corpo e
/// a cabeça relativa que o modelo recebe: o Java não recalcula a cabeça depois de ajustar o corpo. Sem montaria viva
/// (barco, carrinho ou a pé), o corpo e a cabeça da própria entidade.
pub fn ride_angles(head: f32, body: f32, vehicle: Option<&Entity>, t: f32) -> (f32, f32) {
    let Some(v) = vehicle.filter(|v| v.is_living()) else { return (body, head - body) };
    let seat = lerp_rot(v.prev_body_yaw, v.body_yaw, t);
    let rel = head - seat;
    let clamped = wrap_deg(rel).clamp(-85.0, 85.0);
    let mut body = head - clamped;
    if clamped * clamped > 2500.0 {
        body += clamped * 0.2;
    }
    (body, rel)
}

/// Duração do soco em ticks (`getArmSwingAnimationEnd` sem poções).
const SWING_END: i32 = 6;

/// Quem segura a coleira (`getLeashedToEntity`) como o `RenderLiving` lê: `prev`/`pos` para interpolar, os
/// ângulos, a altura dos olhos, se é um nó pendurado (`EntityHanging`) e a caixa para o frustum.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub prev: DVec3,
    pub pos: DVec3,
    pub prev_yaw: f32,
    pub yaw: f32,
    pub prev_pitch: f32,
    pub pitch: f32,
    pub eye: f64,
    pub hanging: bool,
    /// `getEntityBoundingBox` (a posição atual, não a interpolada).
    pub bb: (DVec3, DVec3),
}

impl Anchor {
    /// Uma entidade da lista como segurador: a caixa dela; o nó tem a sua (`EntityLeashKnot`).
    pub fn of(e: &Entity) -> Self {
        let (w, h) = e.size();
        let p = e.pos;
        let bb = if matches!(e.kind, Kind::Object { kind: crate::naovivas::LEASH_KNOT, .. }) {
            // EntityLeashKnot: 0,375 de lado, de y - 0,125 a y + 0,375.
            (DVec3::new(p.x - 0.1875, p.y - 0.125, p.z - 0.1875), DVec3::new(p.x + 0.1875, p.y + 0.375, p.z + 0.1875))
        } else {
            let hw = w as f64 / 2.0;
            (DVec3::new(p.x - hw, p.y, p.z - hw), DVec3::new(p.x + hw, p.y + h as f64, p.z + hw))
        };
        let eye = e.eye_height() as f64;
        let hanging = matches!(e.kind, Kind::Object { kind: crate::naovivas::LEASH_KNOT | crate::naovivas::ITEM_FRAME | crate::naovivas::PAINTING, .. });
        Self { prev: e.prev, pos: p, prev_yaw: e.prev_yaw, yaw: e.yaw, prev_pitch: e.prev_pitch, pitch: e.pitch, eye, hanging, bb }
    }

    /// O próprio jogador, fora da lista de entidades: caixa de 0,6 x 1,8.
    pub fn of_player(p: &Player) -> Self {
        let hw = 0.3;
        Self {
            prev: p.prev,
            pos: p.pos,
            prev_yaw: p.prev_yaw,
            yaw: p.yaw,
            prev_pitch: p.prev_pitch,
            pitch: p.pitch,
            eye: p.eye_height(),
            hanging: false,
            bb: (DVec3::new(p.pos.x - hw, p.pos.y, p.pos.z - hw), DVec3::new(p.pos.x + hw, p.pos.y + 1.8, p.pos.z + hw)),
        }
    }
}

/// `EntityLeashKnot(world, BlockPos)`: o nó fica no centro do bloco (+0,5). O pacote manda o bloco x32.
fn place_knot(e: &mut Entity) {
    let b = e.server.map(|v| v.div_euclid(32));
    e.pos = DVec3::new(b[0] as f64 + 0.5, b[1] as f64 + 0.5, b[2] as f64 + 0.5);
    e.prev = e.pos;
    e.obj.hanging = b;
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: i32,
    pub kind: Kind,
    pub pos: DVec3,
    pub prev: DVec3,
    /// Posição do servidor em ponto fixo (x32).
    pub server: [i32; 3],
    target: DVec3,
    target_yaw: f32,
    target_pitch: f32,
    /// Ticks restantes até chegar no alvo (3 a cada pacote).
    pub increments: u32,
    pub yaw: f32,
    pub prev_yaw: f32,
    pub pitch: f32,
    pub prev_pitch: f32,
    pub head_yaw: f32,
    pub prev_head_yaw: f32,
    pub body_yaw: f32,
    pub prev_body_yaw: f32,
    pub limb_swing: f32,
    pub limb_amount: f32,
    pub prev_limb_amount: f32,
    pub swing_progress: f32,
    pub prev_swing_progress: f32,
    swing_ticks: i32,
    swinging: bool,
    /// `EntityBodyHelper` dos mobs.
    body_counter: i32,
    body_prev_head: f32,
    pub on_ground: bool,
    /// `inWater` (calculado por `Entities::tick_in`).
    pub in_water: bool,
    pub vel: DVec3,
    pub age: u32,
    pub hurt_time: i32,
    pub death_time: i32,
    pub dead: bool,
    pub meta: HashMap<u8, MetaValue>,
    /// Mão, botas, calça, peito, capacete.
    pub equipment: [Option<Slot>; 5],
    /// `itemInUse` de outro jogador: ação (se o item tem), duração máxima e contagem (`getItemInUseCount`).
    pub item_use: Option<(Option<crate::physics::UseAction>, i32, i32)>,
    /// `EntityOtherPlayerMP.isItemInUse` e o item da mão trocado pelo 0x04 neste tick.
    pub using_item: bool,
    pub held_changed: bool,
    /// Tem um anzol na água (`fishEntity`, pelo campo `data` do 0x0E).
    pub fishing: bool,
    /// `riddenByEntity` (id de quem monta, pelo 0x1B).
    pub ridden_by: Option<i32>,
    /// `ridingEntity` (id da montaria, pelo 0x1B): a pose sentada (`isRiding`) e a posição do assento
    /// (`updateRiderPosition`). O próprio jogador fica de fora da lista e usa o `Player.riding` da física.
    pub riding: Option<i32>,
    /// `leashedToEntity` (id de quem segura, pelo 0x1B com leash = 1); `None` = sem coleira.
    pub leash_to: Option<i32>,
    /// Guardião: `field_175479_bo` (ticks do ataque) e o alvo do metadado 17 que ele acompanha.
    pub attack_time: i32,
    pub attack_target: i32,
    /// Estado por tick que o modelo lê (inchaço do creeper, asas da galinha).
    pub mob_state: crate::mobs::MobState,
    /// Estado das entidades não-vivas (item no chão, flecha...).
    pub obj: crate::naovivas::ObjState,
    /// Jogadores: `chasingPos` e `cameraYaw` (o balanço da capa).
    pub chasing: DVec3,
    pub prev_chasing: DVec3,
    pub camera_yaw: f32,
    pub prev_camera_yaw: f32,
    /// Jogadores: a cama do S0A (`sleeping`, `playerLocation`, `renderOffset`), ver `crate::cama`.
    pub sleep: crate::cama::Sleep,
    /// Jogadores: `setSize(0.2F, 0.2F)` do `trySleep` ou do `onDeath` (status 3); o `wakeUpPlayer` volta ao 0,6x1,8.
    pub small: bool,
    /// Gancho de teste (`MINE_RS_TEST_CADAVER=morte:<n>`): prende o `deathTime` em `n` para o print do tombo.
    pub death_pin: Option<i32>,
}

/// `EntityDragon`, o único com outro `onDeathUpdate`.
const DRAGON: u8 = 63;

/// `EntityPlayer.getEyeHeight`: 1,62 em pé e o desconto de 0,08 agachado.
const PLAYER_EYE_HEIGHT: f32 = 1.62;
const SNEAK_EYE_DROP: f32 = 0.08;
/// `EntityPlayer.getYOffset` (e o do esqueleto e do zumbi adulto): -0,35 abaixo do assento.
pub const PLAYER_Y_OFFSET: f64 = -0.35;

/// `EntityLivingBase.onDeathUpdate`: com `deathTime == 20` a entidade morre de vez (`setDead`, também no cliente) e
/// solta 20 partículas `EXPLOSION_NORMAL`.
pub const DEATH_REMOVE_TICK: i32 = 20;

impl Entity {
    pub fn new(id: i32, kind: Kind, server: [i32; 3], yaw: f32, pitch: f32) -> Self {
        let pos = DVec3::new(server[0] as f64, server[1] as f64, server[2] as f64) / 32.0;
        Self {
            id,
            kind,
            pos,
            prev: pos,
            server,
            target: pos,
            target_yaw: yaw,
            target_pitch: pitch,
            increments: 0,
            yaw,
            prev_yaw: yaw,
            pitch,
            prev_pitch: pitch,
            head_yaw: yaw,
            prev_head_yaw: yaw,
            body_yaw: yaw,
            prev_body_yaw: yaw,
            limb_swing: 0.0,
            limb_amount: 0.0,
            prev_limb_amount: 0.0,
            swing_progress: 0.0,
            prev_swing_progress: 0.0,
            swing_ticks: 0,
            swinging: false,
            body_counter: 0,
            body_prev_head: yaw,
            on_ground: false,
            in_water: false,
            vel: DVec3::ZERO,
            age: 0,
            hurt_time: 0,
            death_time: 0,
            dead: false,
            meta: HashMap::new(),
            equipment: Default::default(),
            item_use: None,
            using_item: false,
            held_changed: false,
            fishing: false,
            ridden_by: None,
            riding: None,
            leash_to: None,
            attack_time: 0,
            attack_target: 0,
            mob_state: Default::default(),
            obj: crate::naovivas::ObjState { hover_start: crate::naovivas::hover_for(id), ..Default::default() },
            // O EntityOtherPlayerMP nasce com o chasingPos em 0 (o handleSpawnPlayer só põe a posição): no primeiro
            // tick o `chase` pula para a posição pelo limite de 10 blocos, como no Java.
            chasing: DVec3::ZERO,
            prev_chasing: DVec3::ZERO,
            camera_yaw: 0.0,
            prev_camera_yaw: 0.0,
            sleep: Default::default(),
            small: false,
            death_pin: None,
        }
    }

    /// `EntityLivingBase.isEntityAlive`: `!isDead && getHealth() > 0` (sem o metadado 6, viva).
    pub fn alive(&self) -> bool {
        !self.dead && !matches!(self.meta.get(&6), Some(MetaValue::Float(h)) if *h <= 0.0)
    }

    /// Entidades vivas (`EntityLivingBase`) interpolam; objetos vão direto para a posição nova.
    pub fn is_living(&self) -> bool {
        match self.kind {
            Kind::Player { .. } | Kind::Mob(_) => true,
            Kind::Object { kind, .. } => kind == ARMOR_STAND,
        }
    }

    /// Barco, carrinho e anzol também interpolam a posição (`boatPosRotationIncrements`,
    /// `fishPosRotationIncrements`), como os vivos.
    pub fn interpolates(&self) -> bool {
        self.is_living() || matches!(self.kind, Kind::Object { kind: 1 | 10 | crate::naovivas::FISH_HOOK, .. })
    }

    /// `canBeCollidedWith` com o `EntitySelectors.NOT_SPECTATING` do `getMouseOver`: o que a mira pode pegar.
    /// Itens, orbes, flechas e os outros projéteis (menos a bola de fogo grande) passam direto.
    pub fn can_be_collided(&self, players: &HashMap<Uuid, PlayerInfo>) -> bool {
        use crate::naovivas::*;
        match &self.kind {
            // EntityLivingBase: !isDead; EntityPlayer espectador fica de fora.
            Kind::Player { uuid, .. } => !self.dead && players.get(uuid).is_none_or(|p| p.gamemode != 3),
            // EntityDragon: só as partes colidem.
            Kind::Mob(63) => false,
            Kind::Mob(_) => !self.dead,
            Kind::Object { kind, .. } => match *kind {
                ARMOR_STAND => !self.dead && self.meta_byte(10) & 0x10 == 0,
                BOAT | MINECART | TNT | FALLING_BLOCK => !self.dead,
                CRYSTAL | LARGE_FIREBALL | ITEM_FRAME | LEASH_KNOT | PAINTING => true,
                _ => false,
            },
        }
    }

    /// `getCollisionBorderSize`: o quanto a caixa cresce para a mira. 1,0 nos fireballs (`EntityFireball`), 0 na
    /// moldura (`EntityItemFrame`), 0,1 no resto.
    pub fn collision_border(&self) -> f64 {
        use crate::naovivas::{ITEM_FRAME, LARGE_FIREBALL, SMALL_FIREBALL, WITHER_SKULL};
        let borda: f32 = match self.kind {
            Kind::Object { kind, .. } if matches!(kind, LARGE_FIREBALL | SMALL_FIREBALL | WITHER_SKULL) => 1.0,
            Kind::Object { kind: ITEM_FRAME, .. } => 0.0,
            _ => 0.1,
        };
        borda as f64
    }

    pub fn meta_byte(&self, i: u8) -> i8 {
        match self.meta.get(&i) {
            Some(MetaValue::Byte(b)) => *b,
            _ => 0,
        }
    }

    pub fn meta_int(&self, i: u8) -> i32 {
        match self.meta.get(&i) {
            Some(MetaValue::Int(v)) => *v,
            _ => 0,
        }
    }

    pub fn meta_str(&self, i: u8) -> &str {
        match self.meta.get(&i) {
            Some(MetaValue::Str(s)) => s,
            _ => "",
        }
    }

    pub fn sneaking(&self) -> bool {
        self.meta_byte(0) & 0x02 != 0
    }

    pub fn invisible(&self) -> bool {
        self.meta_byte(0) & 0x20 != 0
    }

    /// Filhote (zumbi: metadado 12 = 1; aldeão: idade < 0).
    pub fn child(&self) -> bool {
        match self.kind {
            Kind::Mob(54 | 57) => self.meta_byte(12) == 1,
            // EntityAgeable.getGrowingAge < 0 (o byte 12 vale -1 para filhote).
            Kind::Mob(90 | 91 | 92 | 93 | 95 | 96 | 98 | 100 | 101 | 120) => self.meta_byte(12) < 0,
            Kind::Object { kind: ARMOR_STAND, .. } => self.meta_byte(10) & 0x01 != 0,
            _ => false,
        }
    }

    /// Largura e altura da caixa (`setSize` de cada classe).
    pub fn size(&self) -> (f32, f32) {
        let child = if self.child() { 0.5 } else { 1.0 };
        match self.kind {
            Kind::Player { .. } if self.small => crate::cama::SMALL_PLAYER_SIZE,
            Kind::Player { .. } => (0.6, 1.8),
            Kind::Mob(id) => match id {
                51 if self.meta_byte(13) == 1 => (0.72, 2.535),
                51 | 66 => (0.6, 1.95),
                54 | 57 => (0.6 * child, 1.95 * child),
                52 => (1.4, 0.9),
                53 => (3.6, 11.7),
                55 | 62 => {
                    let s = 0.51000005 * self.meta_byte(16).max(1) as f32;
                    (s, s)
                }
                56 => (4.0, 4.0),
                58 => (0.6, 2.9),
                59 => (0.7, 0.5),
                60 | 67 => (0.4, 0.3),
                63 => (16.0, 8.0),
                64 => (0.9, 3.5),
                65 => (0.5, 0.9),
                // EntityGuardian.setElder: 1.9975 quando o bit 4 do byte 16 está ligado.
                68 if self.meta_byte(16) & 4 != 0 => (1.9975, 1.9975),
                68 => (0.85, 0.85),
                90 => (0.9, 0.9),
                91 | 92 | 96 => (0.9, 1.3),
                93 => (0.4, 0.7),
                94 => (0.95, 0.95),
                95 => (0.6, 0.8),
                97 => (0.7, 1.9),
                98 | 101 => (0.6, 0.7),
                99 => (1.4, 2.9),
                100 => (1.4, 1.6),
                120 => (0.6 * child, 1.8 * child),
                _ => (0.6, 1.8),
            },
            Kind::Object { kind, .. } => match kind {
                ARMOR_STAND if self.meta_byte(10) & 0x10 != 0 => (0.0, 0.0),
                ARMOR_STAND => (0.5, 1.975),
                1 => (1.5, 0.6),
                10 => (0.98, 0.7),
                50 | 70 => (0.98, 0.98),
                51 => (2.0, 2.0),
                60 | crate::naovivas::XP_ORB => (0.5, 0.5),
                64 | 66 => (0.3125, 0.3125),
                crate::naovivas::PAINTING | crate::naovivas::LIGHTNING => (0.5, 0.5),
                63 => (1.0, 1.0),
                71 => (0.5, 0.5),
                // EntityHanging.setSize(0,5; 0,5).
                crate::naovivas::LEASH_KNOT => (0.5, 0.5),
                _ => (0.25, 0.25),
            },
        }
    }

    /// `getMountedYOffset`: altura do assento acima dos pés da montaria.
    pub fn mounted_y_offset(&self) -> f64 {
        match self.kind {
            Kind::Object { kind: 1, .. } => -0.3,
            Kind::Object { kind: 10, .. } => 0.0,
            Kind::Mob(52 | 59) => (self.size().1 * 0.5) as f64,
            _ => self.size().1 as f64 * 0.75,
        }
    }

    /// `getYOffset`: quanto quem monta fica abaixo (ou acima) do assento.
    pub fn y_offset(&self) -> f64 {
        match self.kind {
            Kind::Player { .. } => PLAYER_Y_OFFSET,
            Kind::Mob(51) => PLAYER_Y_OFFSET,
            Kind::Mob(54 | 57) if !self.child() => PLAYER_Y_OFFSET,
            Kind::Mob(60) => 0.2,
            _ => 0.0,
        }
    }

    pub fn eye_height(&self) -> f32 {
        match self.kind {
            // EntityPlayer.getEyeHeight: 1,62 (0,2 dormindo), menos 0,08 agachado.
            Kind::Player { .. } => {
                let f = if self.sleep.sleeping { crate::cama::SLEEP_EYE_HEIGHT } else { PLAYER_EYE_HEIGHT };
                if self.sneaking() { f - SNEAK_EYE_DROP } else { f }
            }
            // EntityTNTPrimed e EntityArrow: getEyeHeight() = 0.
            Kind::Object { kind: 50 | 60, .. } => 0.0,
            // EntityLeashKnot.getEyeHeight: -0,0625.
            Kind::Object { kind: crate::naovivas::LEASH_KNOT, .. } => -0.0625,
            _ => self.size().1 * 0.85,
        }
    }

    /// `setPositionAndRotation2(..., 3, ...)`.
    fn set_target(&mut self, pos: DVec3, yaw: f32, pitch: f32) {
        if self.interpolates() {
            self.target = pos;
            self.target_yaw = yaw;
            self.target_pitch = pitch;
            self.increments = 3;
            // EntityFishHook.setPositionAndRotation2: a física volta com a velocidade do último S12.
            if matches!(self.kind, Kind::Object { kind: crate::naovivas::FISH_HOOK, .. }) {
                self.vel = self.obj.client_vel;
                self.obj.on_entity = false;
            }
        } else {
            self.pos = pos;
            self.yaw = yaw;
            self.pitch = pitch;
        }
    }

    fn server_pos(&self) -> DVec3 {
        DVec3::new(self.server[0] as f64, self.server[1] as f64, self.server[2] as f64) / 32.0
    }

    /// `swingItem`: reinicia o soco se o anterior já passou da metade.
    pub fn swing_arm(&mut self) {
        if !self.swinging || self.swing_ticks >= SWING_END / 2 || self.swing_ticks < 0 {
            self.swing_ticks = -1;
            self.swinging = true;
        }
    }

    /// `getSwingProgress(partial)`.
    pub fn swing_at(&self, t: f32) -> f32 {
        let mut d = self.swing_progress - self.prev_swing_progress;
        if d < 0.0 {
            d += 1.0;
        }
        self.prev_swing_progress + d * t
    }

    /// Um tick do cliente (`onUpdate` de `EntityOtherPlayerMP` / `EntityLivingBase`).
    pub fn tick(&mut self) {
        self.age += 1;
        self.prev = self.pos;
        self.prev_yaw = self.yaw;
        self.prev_pitch = self.pitch;
        self.prev_body_yaw = self.body_yaw;
        self.prev_head_yaw = self.head_yaw;
        self.prev_swing_progress = self.swing_progress;
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.obj.fixed_age == Some(-1) {
            // Gancho de teste (`MINE_RS_TEST_FX=dano`): mantém a tinta de dano.
            self.hurt_time = 5;
        }
        if let Kind::Mob(id) = self.kind {
            let tick = crate::mobs::TickIn { id, eid: self.id, meta: &self.meta, on_ground: self.on_ground, in_water: self.in_water, body_yaw: self.body_yaw, yaw: self.yaw, y: self.pos.y, vel: self.vel };
            self.mob_state.tick(&tick);
        }
        if !self.is_living() {
            self.obj.lerped = self.increments > 0;
            if self.increments > 0 {
                let n = self.increments as f64;
                self.pos += (self.target - self.pos) / n;
                self.yaw += wrap_deg(self.target_yaw - self.yaw) / n as f32;
                self.pitch += (self.target_pitch - self.pitch) / n as f32;
                self.increments -= 1;
            }
            crate::naovivas::tick(self);
            return;
        }
        // onEntityUpdate: `getHealth() <= 0` roda o onDeathUpdate.
        if !self.alive() {
            self.death_time += 1;
            if let Some(pin) = self.death_pin {
                self.death_time = pin;
            } else if self.death_time == DEATH_REMOVE_TICK && self.kind != Kind::Mob(DRAGON) {
                // O EntityDragon troca o onDeathUpdate (200 ticks e o setDead só no servidor): espera o destroy.
                self.obj.expired = true;
            }
        }

        // onLivingUpdate: anda 1/n do caminho até o alvo.
        if self.increments > 0 {
            let n = self.increments as f64;
            self.pos += (self.target - self.pos) / n;
            self.yaw += wrap_deg(self.target_yaw - self.yaw) / n as f32;
            self.pitch += (self.target_pitch - self.pitch) / n as f32;
            self.increments -= 1;
        }

        // updateArmSwingProgress
        if self.swinging {
            self.swing_ticks += 1;
            if self.swing_ticks >= SWING_END {
                self.swing_ticks = 0;
                self.swinging = false;
            }
        } else {
            self.swing_ticks = 0;
        }
        self.swing_progress = self.swing_ticks as f32 / SWING_END as f32;

        let (dx, dz) = (self.pos.x - self.prev.x, self.pos.z - self.prev.z);
        let dist2 = dx * dx + dz * dz;
        match self.kind {
            Kind::Player { .. } => {
                let mut target = self.body_yaw;
                if dist2 as f32 > 0.0025000002 {
                    target = (dz.atan2(dx) as f32).to_degrees() - 90.0;
                }
                if self.swing_progress > 0.0 {
                    target = self.yaw;
                }
                self.update_body(target);
            }
            Kind::Object { .. } => {
                // Armor stand: corpo e cabeça seguem o yaw.
                self.body_yaw = self.yaw;
                self.head_yaw = self.yaw;
            }
            Kind::Mob(id) => {
                if id == 94 && self.in_water {
                    // EntitySquid.onLivingUpdate: o corpo gira para a direção do movimento.
                    let target = -(self.vel.x.atan2(self.vel.z) as f32) * 180.0 / std::f32::consts::PI;
                    self.body_yaw += (target - self.body_yaw) * 0.1;
                    self.yaw = self.body_yaw;
                }
                self.body_helper(dist2)
            }
        }

        // Balanço dos membros pela distância andada.
        self.prev_limb_amount = self.limb_amount;
        let f = ((dist2.sqrt() * 4.0) as f32).min(1.0);
        self.limb_amount += (f - self.limb_amount) * 0.4;
        self.limb_swing += self.limb_amount;

        // Mantém prev a menos de 180° do atual para a interpolação não dar a volta.
        for (cur, prev) in [
            (self.yaw, &mut self.prev_yaw),
            (self.body_yaw, &mut self.prev_body_yaw),
            (self.pitch, &mut self.prev_pitch),
            (self.head_yaw, &mut self.prev_head_yaw),
        ] {
            while cur - *prev < -180.0 {
                *prev -= 360.0;
            }
            while cur - *prev >= 180.0 {
                *prev += 360.0;
            }
        }
    }

    /// `EntityLivingBase.updateDistance`: o corpo segue o movimento, até 75° da cabeça.
    fn update_body(&mut self, target: f32) {
        self.body_yaw += wrap_deg(target - self.body_yaw) * 0.3;
        let d = wrap_deg(self.yaw - self.body_yaw).clamp(-75.0, 75.0);
        self.body_yaw = self.yaw - d;
        if d * d > 2500.0 {
            self.body_yaw += d * 0.2;
        }
    }

    /// `EntityBodyHelper.updateRenderAngles` (mobs).
    fn body_helper(&mut self, dist2: f64) {
        let bound = |a: f32, b: f32, max: f32| a - wrap_deg(a - b).clamp(-max, max);
        if dist2 > 2.500000277905201E-7 {
            self.body_yaw = self.yaw;
            self.head_yaw = bound(self.body_yaw, self.head_yaw, 75.0);
            self.body_prev_head = self.head_yaw;
            self.body_counter = 0;
        } else {
            let mut max = 75.0;
            if (self.head_yaw - self.body_prev_head).abs() > 15.0 {
                self.body_counter = 0;
                self.body_prev_head = self.head_yaw;
            } else {
                self.body_counter += 1;
                if self.body_counter > 10 {
                    max = (1.0 - (self.body_counter - 10) as f32 / 10.0).max(0.0) * 75.0;
                }
            }
            self.body_yaw = bound(self.head_yaw, self.body_yaw, max);
        }
    }

    /// Nome sobre a cabeça e alcance, pelas regras de cada renderizador.
    pub fn label(&self) -> Option<(&str, f32)> {
        let custom = self.meta_str(2);
        let always = self.meta_byte(3) != 0;
        match &self.kind {
            Kind::Player { name, .. } => {
                (!self.invisible() && !name.is_empty()).then_some((name.as_str(), if self.sneaking() { 32.0 } else { 64.0 }))
            }
            Kind::Object { kind: ARMOR_STAND, .. } => (always && !custom.is_empty()).then_some((custom, 64.0)),
            Kind::Mob(_) => (always && !custom.is_empty() && !self.invisible()).then_some((custom, 64.0)),
            Kind::Object { .. } => (always && !custom.is_empty()).then_some((custom, 64.0)),
        }
    }
}

/// `GuiInventory.drawEntityOnScreen`: a matriz da tela até o `renderEntityWithPosYaw`, os ângulos que ele
/// troca (corpo, cabeça e pitch) e as luzes do `enableStandardItemLighting` no espaço da tela.
pub struct GuiView {
    pub base: Mat4,
    pub body: f32,
    pub head: f32,
    pub pitch: f32,
    pub lights: [Vec3; 2],
}

impl GuiView {
    /// `drawEntityOnScreen(x, y, scale, mouseX, mouseY, ...)`.
    pub fn new(x: f32, y: f32, scale: f32, mx: f32, my: f32) -> Self {
        let screen = Mat4::from_translation(Vec3::new(x, y, 50.0)) * Mat4::from_scale(Vec3::new(-scale, scale, scale)) * Mat4::from_rotation_z(std::f32::consts::PI);
        // As luzes são fixadas com mais um giro de 135° em Y, desfeito logo depois.
        let at_light = screen * Mat4::from_rotation_y(135f32.to_radians());
        let lights = crate::models::WORLD_LIGHTS.map(|l| at_light.transform_vector3(l.normalize()).normalize());
        let base = screen * Mat4::from_rotation_x((-(my / 40.0).atan() * 20.0).to_radians());
        Self { base, body: (mx / 40.0).atan() * 20.0, head: (mx / 40.0).atan() * 40.0, pitch: -(my / 40.0).atan() * 20.0, lights }
    }
}

/// Entidades do mundo, lista de jogadores e texturas.
/// O que os nametags de jogador leem do placar: times (prefixo, sufixo, visibilidade), o time do próprio jogador
/// e o objetivo abaixo do nome (nome de exibição e pontos por jogador).
#[derive(Default, Clone)]
pub struct NameBoard {
    pub player_team: HashMap<String, String>,
    pub teams: HashMap<String, (String, String, u8)>,
    pub own_team: Option<String>,
    pub below: Option<(String, HashMap<String, i32>)>,
    /// Times com `seeFriendlyInvisibles` (bit 2 das opções de amizade do S3E).
    pub see_invisible: std::collections::HashSet<String>,
}

impl NameBoard {
    /// `Entity.isInvisibleToPlayer` / `EntityPlayer.isInvisibleToPlayer` com o jogador local: o espectador vê todo
    /// invisível, e um jogador invisível do mesmo time que o nosso, com `seeFriendlyInvisibles`, também aparece
    /// (é assim que muitos servidores mostram os espectadores uns para os outros).
    pub fn invisible_to_viewer(&self, e: &Entity, viewer_spectator: bool) -> bool {
        if !e.invisible() || viewer_spectator {
            return false;
        }
        let Kind::Player { name, .. } = &e.kind else { return true };
        let team = self.player_team.get(name);
        !(team.is_some() && team == self.own_team.as_ref() && team.is_some_and(|t| self.see_invisible.contains(t)))
    }
}

/// A partir de quantas entidades o tick roda em paralelo.
const PARALLEL_TICK: usize = 256;
/// Modelo, sombra e fogo das entidades puras (TNT, bloco caindo), depois do laço principal. Dividir isto entre os
/// núcleos foi medido e saiu mais lento (juntar as partes custa mais que montar), então fica em série.
#[allow(clippy::too_many_arguments)]
fn draw_pure_batch(list: &[(&Entity, Vec3, DVec3, f32, [u8; 4])], opaque: &mut HashMap<Tex, Geometry>, glow: &mut HashMap<Tex, Geometry>, partial: f32, time: i64, white: u32, world: &World, table: &mc_world::blocks::BlockTable, shadow_tex: Option<u32>, view_yaw: f32) {
    let one = |(e, p, pos, d2, light): &(&Entity, Vec3, DVec3, f32, [u8; 4]), out: &mut HashMap<Tex, Geometry>, gl: &mut HashMap<Tex, Geometry>| {
        let cx = crate::naovivas::Pure { t: partial, light: *light, time, white, world, table };
        crate::naovivas::draw_pure(e, *p, &cx, out, gl);
        if let Some(tex) = shadow_tex {
            let (size, op) = crate::fx::shadow_of(e);
            let strength = crate::fx::shadow_strength(*d2 as f64, op);
            if size > 0.0 && strength > 0.0 {
                crate::fx::shadow(out.entry(Tex::Custom(tex | crate::mobs::TRANSLUCENT)).or_default(), world, table, *pos, size, strength, time, *light);
            }
        }
        if e.meta_byte(0) & 1 != 0 {
            let (w, h) = e.size();
            crate::fx::fire(out.entry(Tex::Blocks).or_default(), table, *p, w, h, view_yaw);
        }
    };
    for item in list {
        one(item, opaque, glow);
    }
}

/// `MINE_RS_STATS=1`: onde o `Entities::draw` gasta o tempo, por etapa, impresso a cada 5 s como `[ent]` (µs por
/// quadro). Etapas: corte e luz (frustum, distância, oclusão, luz do bloco), modelo (`draw_model` e a tinta), sombra
/// (e fogo), nome (a decisão e o texto do rótulo), rótulos (a geometria de todos os nomes) e montagem (o resto).
pub struct TemposEnt {
    desde: std::time::Instant,
    quadros: u32,
    desenhadas: u64,
    etapas: [std::time::Duration; 6],
}

impl TemposEnt {
    const NOMES: [&'static str; 6] = ["corte", "modelo", "sombra", "nome", "rotulos", "montagem"];

    fn novo() -> Self {
        Self { desde: std::time::Instant::now(), quadros: 0, desenhadas: 0, etapas: Default::default() }
    }

    /// Fecha um quadro; a cada 5 s imprime a média e recomeça.
    fn quadro(&mut self, desenhadas: usize) {
        self.quadros += 1;
        self.desenhadas += desenhadas as u64;
        if self.desde.elapsed() >= std::time::Duration::from_secs(5) {
            let q = self.quadros.max(1) as f64;
            let mut linha = format!("[ent] {:.0} desenhadas/quadro; µs/quadro:", self.desenhadas as f64 / q);
            for (nome, d) in Self::NOMES.iter().zip(self.etapas) {
                linha += &format!(" {nome} {:.0}", d.as_secs_f64() * 1e6 / q);
            }
            eprintln!("{linha}");
            *self = Self::novo();
        }
    }
}

#[derive(Default)]
pub struct Entities {
    /// Placar visto pelos nametags (o game atualiza quando o placar muda).
    pub board: NameBoard,
    pub list: HashMap<i32, Entity>,
    /// Lista de jogadores (0x38), para o tab.
    pub players: HashMap<Uuid, PlayerInfo>,
    /// UUID do próprio jogador no servidor (S02 do login); `None` no mundo de teste.
    pub login: Option<Uuid>,
    /// Última entrada do tab do próprio jogador vista (o `playerInfo` que o `AbstractClientPlayer` guarda).
    own_seen: Option<(Uuid, Option<SkinRef>)>,
    /// Id do próprio jogador (Join Game).
    pub own_id: Option<i32>,
    textures: Textures,
    /// Geometria com mistura aditiva e rótulos sem profundidade do último `draw` (vão no `Frame`).
    pub additive: Vec<DrawItem>,
    pub overlay: Vec<DrawItem>,
    /// Rótulos de nome: o texto claro, com teste de profundidade, desenhado DEPOIS do `overlay` (o
    /// `renderLivingLabel` faz fundo e texto fraco sem profundidade e só então o texto claro: o fundo fica atrás).
    pub labels: Vec<DrawItem>,
    /// Quantos itens do começo de `overlay` estão atrás do próprio jogador (F5): só esses o corpo cobre.
    pub overlay_far: usize,
    /// `getTotalWorldTime` (idade do mundo pelo 0x03, +1 por tick).
    pub world_age: i64,
    /// Caixas que o anzol pode acertar neste tick (reaproveitado entre os ticks).
    hook_targets: Vec<crate::naovivas::HookTarget>,
    /// Donos dos anzóis no mundo neste tick (`tick_players`, reaproveitado entre os ticks).
    anglers: Vec<i32>,
    /// Tempo do mundo (brilho do TNT, carrinho, sombras) e a opção `entityShadows`.
    pub world_time: i64,
    pub entity_shadows: bool,
    /// O jogador local é espectador (vê invisíveis a 15% de alfa).
    pub viewer_spectator: bool,
    /// `Minecraft.isGuiEnabled` (F1 esconde os nomes de jogadores e mobs).
    pub gui_enabled: bool,
    pub tnt_timer: bool,
    pub hit_strength: Option<f32>,
    /// Entidades desenhadas no último `draw` (o `E:` do F3).
    pub rendered: usize,
    /// O perfil por etapa do `draw`, só com `MINE_RS_STATS`.
    tempos: Option<TemposEnt>,
    cache: crate::naovivas::Cache,
    /// Quadros dos nomes por texto (o layout do texto não muda enquanto o nome não muda).
    names: HashMap<String, NameQuads>,
    /// LzTweaks: estilo dos nomes dos outros jogadores e do próprio (F5/Perspective), e onde vai o próprio
    /// nome neste quadro (pés interpolados, nome, agachado).
    pub name_style: Option<crate::lzcfg::NameStyle>,
    pub own_style: Option<crate::lzcfg::NameStyle>,
    pub own_label: Option<(Vec3, String, bool)>,
    /// O balão de emote do pet do LzTweaks ("zZz", "♥"): onde fica e o texto já com a cor.
    pub pet_label: Option<(Vec3, String)>,
    /// Mush Overlay (`realAbove`): nome da conta -> nick real, acrescentado ao nome (" §7> §f" + real).
    pub real_names: HashMap<String, String>,
    /// A `renderViewEntity` em primeira pessoa (S43): não é desenhada (`renderEntities`).
    pub hidden_view: Option<i32>,
    /// Mod Buraco negro: quem virou buraco negro (o corpo, o nome e o "puf" de morte não aparecem).
    pub sumidos: [Option<i32>; crate::buraco_negro::MAX_SUMIDOS],
    /// Mod Buraco negro: quem morreu e está sendo engolido agora (ainda desenhado, mas sem o tombo nem o vermelho).
    pub engolindo: [Option<i32>; crate::buraco_negro::MAX_BURACOS],
    /// LzTweaks `lz_desempenho` (`Performance.living` / `nametag`).
    pub perf: crate::lzcfg::Perf,
    /// Visão de frente (`thirdPersonView == 2`): os nomes giram 180° a mais.
    pub front_view: bool,
    /// `mod_ping.aboveHeads`: o estilo do `mod_nametags` (mesmo desligado) para a linha do ping acima do nome.
    pub ping_style: Option<crate::lzcfg::NameStyle>,
    /// `mod_animacoes` (Old Animations): agachar 1.7 sem os 0,2 (`Anim::legacy_sneak`) e itens na mão do 1.7 (`Anim::legacy_items`).
    pub legado: crate::models::Legado,
    /// `mod_labelbg`: o fundo dos nomes no estilo do Minecraft, de jogadores e de hologramas (armor stands e outras
    /// entidades com nome).
    pub label_bg: crate::lzcfg::LabelBg,
    /// Animações de abate: quem o desenho deve capturar (e esconder) e quem fica na lista até a captura.
    pub abate_palco: crate::abate::corpo::Palco,
    /// Quem terminou a morte no último `tick_in` (id, pés, largura, altura), para as partículas do `onDeathUpdate`
    /// e para o próprio jogador desmontar. O vetor é reaproveitado entre ticks.
    pub died: Vec<(i32, DVec3, f32, f32)>,
    /// Assentos calculados no `tick_in` (passageiro, posição) antes de aplicar; reaproveitado entre ticks.
    seats: Vec<(i32, DVec3)>,
}

/// Luz do mundo num ponto, no formato do vértice. Sem coluna: luz cheia; sem seção: céu aberto.
pub fn light_at(world: &World, p: DVec3) -> [u8; 4] {
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let Some(col) = world.columns.get(&(x >> 4, z >> 4)) else { return FULL_LIGHT };
    let open = if world.has_sky { [255, 0, 255, 0] } else { FULL_LIGHT };
    if !(0..256).contains(&y) {
        return open;
    }
    match &col.sections[(y >> 4) as usize] {
        None => open,
        Some(s) => {
            let l = s.light(Section::index(x & 15, y & 15, z & 15));
            [(l >> 4) * 17, (l & 15) * 17, 255, 0]
        }
    }
}

impl Entities {
    /// `updateRiderPosition`: ponto do assento (`posY + getMountedYOffset()`) da montaria.
    pub fn mount_point(&self, id: i32) -> Option<DVec3> {
        let e = self.list.get(&id)?;
        Some(e.pos + DVec3::new(0.0, e.mounted_y_offset(), 0.0))
    }

    /// O próprio jogador visto em terceira pessoa (`RenderPlayer` com os dados do `EntityPlayerSP`) ou,
    /// com `gui`, dentro de uma tela (`GuiInventory.drawEntityOnScreen`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_local(
        &mut self,
        p: &crate::physics::Player,
        partial: f32,
        gui: Option<&GuiView>,
        skin: (u32, bool),
        parts: u8,
        held: Option<Worn>,
        armor: [Option<Worn>; 4],
        light: [u8; 4],
        tick: u32,
        cape: Option<u32>,
        items: &mut crate::first_person::ItemModels,
        table: &mc_world::blocks::BlockTable,
        r: &mut Renderer,
        jar: &mut Jar,
        sneak_drop: f32,
        // Vivo e dormindo: o `getBedOrientationInDegrees` (deitado como os outros, `cama::sleeping_matrix`).
        bed_turn: Option<f32>,
    ) -> Vec<DrawItem> {
        // renderEntityWithPosYaw(..., 1.0): na tela o tempo parcial é 1 e os ângulos são os trocados.
        let t = if gui.is_some() { 1.0 } else { partial };
        let own_body = gui.map_or_else(|| lerp_rot(p.prev_render_yaw_offset, p.render_yaw_offset, t), |g| g.body);
        let head = gui.map_or_else(|| lerp_rot(p.prev_yaw, p.yaw, t), |g| g.head);
        let pitch = gui.map_or_else(|| p.prev_pitch + (p.pitch - p.prev_pitch) * t, |g| g.pitch);
        let using = p.item_use.filter(|u| u.count > 0);
        // `isRiding`: o `Player.riding` só aponta para uma montaria que existe (o 0x1B e o Destroy cuidam disso).
        // O doRender vale também na tela do inventário, com os ângulos trocados dela.
        let vehicle = p.riding.and_then(|v| self.list.get(&v));
        let (body, head_yaw) = ride_angles(head, own_body, vehicle, t);
        let anim = Anim {
            limb_swing: p.limb_swing - p.limb_swing_amount * (1.0 - t),
            limb_amount: (p.prev_limb_swing_amount + (p.limb_swing_amount - p.prev_limb_swing_amount) * t).min(1.0),
            age: tick as f32 + t,
            head_yaw,
            riding: p.riding.is_some(),
            head_pitch: pitch,
            swing: p.swing(t),
            sneak: p.sneaking,
            legacy_sneak: self.legado.agachar,
            legacy_items: self.legado.itens,
            // RenderPlayer.setModelVisibilities: 1 segurando, 3 defendendo; arco puxado arma os braços.
            held_right: match (held.is_some(), using.map(|u| u.action)) {
                (false, _) => 0,
                (true, Some(crate::physics::UseAction::Block)) => 3,
                (true, _) => 1,
            },
            aimed_bow: using.is_some_and(|u| u.action == crate::physics::UseAction::Bow),
            ..Default::default()
        };
        let pos = p.prev.lerp(p.pos, t as f64).as_vec3();
        let mut m = Biped::player(skin.1);
        m.set_skin_parts(parts);
        m.pose(&anim);
        // RenderPlayer.doRender: o 0,125 de quem agacha não vale para o EntityPlayerSP; no agachar 1.7 ele desce
        // com o olho (`MixinPlayerRenderer_OldSneak`: y - `LegacyEyeHeight.modelOffset`).
        let drop = Vec3::new(0.0, -sneak_drop, 0.0);
        let mat = match (gui, bed_turn) {
            (Some(g), _) => g.base * living_matrix(drop, body, 0.0, 0.9375),
            (None, Some(turn)) => crate::cama::sleeping_matrix(pos + drop, &p.sleep, turn, 0.9375),
            (None, None) => living_matrix(pos + drop, body, 0.0, 0.9375),
        };
        let lights = gui.map_or(crate::models::WORLD_LIGHTS, |g| g.lights);
        let mut out: HashMap<Tex, Geometry> = HashMap::new();
        let mut sink = Sink { geo: out.entry(Tex::Custom(skin.0)).or_default(), tex: (64.0, 64.0), tint: [1.0; 3], alpha: 255, light, lights };
        m.emit(&mut sink, &mat, &anim);
        biped_layers(&m, skin.1, &anim, &mat, held, armor, light, [1.0; 3], lights, false, None, items, table, &mut self.textures, r, jar, &mut out);
        if let Some(tex) = cape {
            let mut c = Cape::of(p, t);
            // Na tela (renderEntityWithPosYaw) o corpo é o ângulo trocado da GUI.
            if let Some(g) = gui {
                c.body = g.body;
            }
            emit_cape(out.entry(Tex::Custom(tex)).or_default(), &mat, &c, light, [1.0; 3], lights);
        }
        out.into_iter().map(|(tex, geo)| DrawItem { tex, geo, translucent: false }).collect()
    }

    /// Outra entidade numa tela (`drawEntityOnScreen` com o cavalo do `GuiScreenHorseInventory`): o modelo
    /// na origem com os ângulos trocados e o tempo parcial 1, sombreado com as luzes da tela trazidas para
    /// o espaço do modelo (a transposta da parte linear) e então levado para a tela.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_in_gui(
        &mut self,
        id: i32,
        view: &GuiView,
        cam: &Camera,
        world: &World,
        r: &mut Renderer,
        jar: &mut Jar,
        items: &mut crate::first_person::ItemModels,
        table: &mc_world::blocks::BlockTable,
    ) -> Vec<DrawItem> {
        let Some(mut e) = self.list.get(&id).cloned() else { return Vec::new() };
        (e.body_yaw, e.prev_body_yaw) = (view.body, view.body);
        (e.head_yaw, e.prev_head_yaw, e.yaw) = (view.head, view.head, view.head);
        (e.pitch, e.prev_pitch) = (view.pitch, view.pitch);
        let linear = glam::Mat3::from_mat4(view.base).transpose();
        let lights = view.lights.map(|l| (linear * l).normalize());
        let white = self.textures.white(r);
        let (mut glow, mut out) = (HashMap::new(), HashMap::new());
        let legado = self.legado;
        let Self { list, players, textures, cache, world_time, .. } = self;
        let mut fx = crate::naovivas::Fx { cam, world, glow: &mut glow, time: *world_time, cache, body: true, sem_morte: false };
        let vehicle = e.riding.and_then(|v| list.get(&v));
        draw_model(&e, &mut fx, Vec3::ZERO, 1.0, FULL_LIGHT, 1.0, textures, r, jar, players, white, items, table, lights, legado, vehicle, &mut out);
        out.into_iter()
            .map(|(tex, mut geo)| {
                for v in &mut geo.vertices {
                    v.pos = view.base.transform_point3(Vec3::from(v.pos)).to_array();
                }
                match tex {
                    Tex::Custom(id) if id & crate::mobs::TRANSLUCENT != 0 => DrawItem { tex: Tex::Custom(id & !crate::mobs::TRANSLUCENT), geo, translucent: true },
                    tex => DrawItem { tex, geo, translucent: false },
                }
            })
            .collect()
    }

    /// Conexão nova (`NetHandlerPlayClient` novo): lista do tab vazia e o login e a entrada própria esquecidos.
    pub fn new_connection(&mut self) {
        self.players.clear();
        self.login = None;
        self.own_seen = None;
    }

    /// `AbstractClientPlayer.getPlayerInfo`: a entrada do tab com o UUID do login; sem login (mundo de teste), a do
    /// nome. Se ela sai da lista (plugins de tab), fica a última vista, como o `playerInfo` guardado no Java. Trocar
    /// a skin por comando (o plugin tira e põe a entrada com a textura nova) muda a skin na hora.
    fn own_entry(&mut self, name: &str) -> Option<(Uuid, Option<SkinRef>)> {
        let found = match self.login {
            Some(u) => self.players.get(&u).map(|p| (u, p.skin.clone())),
            None => self.players.iter().find(|(_, p)| p.name == name).map(|(u, p)| (*u, p.skin.clone())),
        };
        if found.is_some() {
            self.own_seen.clone_from(&found);
            return found;
        }
        self.own_seen.clone().filter(|(u, _)| self.login.is_none_or(|l| l == *u))
    }

    /// Skin (e capa) do próprio jogador como no `SkinManager.loadProfileTextures`: a textura da entrada do tab; sem
    /// textura, a do sessionserver só quando o UUID é o da própria conta (`session_uuid`). Devolve também o UUID da
    /// skin padrão (Steve ou Alex).
    fn own_skin_ref(&mut self, name: &str, session_uuid: Option<&str>) -> (Option<SkinRef>, Uuid) {
        let session = session_uuid.and_then(Uuid::parse);
        let entry = self.own_entry(name);
        let uuid = entry.as_ref().map(|e| e.0).or(self.login).or(session).unwrap_or(Uuid(0));
        let skin = match entry.and_then(|e| e.1) {
            Some(s) => Some(s),
            None if session == Some(uuid) => session_uuid.and_then(|u| self.textures.profile(u)),
            None => None,
        };
        (skin, uuid)
    }

    /// "Recarregar capa": esquece a capa OptiFine do jogador; o próximo quadro baixa de novo.
    pub fn reload_optifine_cape(&mut self, name: &str) {
        if let Some(u) = crate::skins::optifine_cape_url(name) {
            self.textures.forget(&u);
        }
    }

    /// Capa do próprio jogador (`getLocationCape`).
    pub fn local_cape(&mut self, name: &str, session_uuid: Option<&str>) -> Option<u32> {
        let mojang = self.own_skin_ref(name, session_uuid).0.and_then(|s| s.cape);
        self.textures.cape_by_name(Some(name), mojang.as_deref())
    }

    /// Skin do próprio jogador (`getLocationSkin`); enquanto a textura não chega, a padrão do UUID.
    pub fn local_skin(&mut self, r: &mut Renderer, jar: &mut Jar, name: &str, session_uuid: Option<&str>) -> Option<(u32, bool)> {
        self.textures.poll(r);
        let (skin, uuid) = self.own_skin_ref(name, session_uuid);
        if let Some(s) = skin {
            if let Some(id) = self.textures.skin(&s.url) {
                return Some((id, s.slim));
            }
        }
        let (path, slim) = default_skin(uuid);
        self.textures.jar(r, jar, path).map(|id| (id, slim))
    }
}

impl Entities {
    /// Cache de texturas (jar e skins) compartilhado com os tile entities.
    /// Esquece os nomes guardados: o layout deles depende da fonte, que muda com os pacotes de recursos.
    pub fn clear_names(&mut self) {
        self.names.clear();
    }

    pub fn textures_mut(&mut self) -> &mut Textures {
        &mut self.textures
    }

    /// Os mapas do 0x34 e as texturas juntos (mapa na mão).
    pub fn maps_textures(&mut self) -> (&mut crate::maps::Maps, &mut Textures) {
        (&mut self.cache.maps, &mut self.textures)
    }

    /// Esquece as entidades (mundo novo); a lista de jogadores continua.
    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn tick(&mut self) {
        self.list.values_mut().for_each(Entity::tick);
        self.list.retain(|_, e| !e.obj.expired);
    }

    /// 0x34: muda o `MapData` (a textura é refeita no próximo desenho).
    pub fn apply_map(&mut self, p: crate::maps::MapPacket) {
        self.cache.maps.entry(p.id).or_default().apply(&p);
    }

    /// `EntityWither.onLivingUpdate`: cada cabeça lateral com alvo (metadado 18 e 19) gira para os olhos dele, a
    /// partir do próprio ponto (`func_82214_u/v/w`), até 10° de giro e 40° de inclinação por tick (`func_82204_b`).
    /// `own` é o jogador local (pés e altura dos olhos), que não está na lista.
    pub fn tick_wither_heads(&mut self, own: (DVec3, f64)) {
        let step = |a: f32, b: f32, max: f32| a + crate::mth::wrap_degrees(b - a).clamp(-max, max);
        let ids: Vec<i32> = self.list.iter().filter(|(_, e)| e.kind == Kind::Mob(64)).map(|(id, _)| *id).collect();
        for id in ids {
            for j in 0..2 {
                let Some(w) = self.list.get(&id) else { continue };
                let target = w.meta_int(18 + j as u8);
                if target <= 0 {
                    continue;
                }
                let eye = if Some(target) == self.own_id {
                    Some(own.0 + DVec3::new(0.0, own.1, 0.0))
                } else {
                    self.list.get(&target).map(|t| t.pos + DVec3::new(0.0, t.eye_height() as f64, 0.0))
                };
                let Some(eye) = eye else { continue };
                let a = (w.body_yaw + (180 * j) as f32) / 180.0 * std::f32::consts::PI;
                let head = DVec3::new(w.pos.x + crate::mth::cos(a) as f64 * 1.3, w.pos.y + 2.2, w.pos.z + crate::mth::sin(a) as f64 * 1.3);
                let d = eye - head;
                let flat = (d.x * d.x + d.z * d.z).sqrt();
                let yaw = (d.z.atan2(d.x) * 180.0 / std::f64::consts::PI) as f32 - 90.0;
                let pitch = -(d.y.atan2(flat) * 180.0 / std::f64::consts::PI) as f32;
                let s = &mut self.list.get_mut(&id).unwrap().mob_state;
                s.wither_pitch[j] = step(s.wither_pitch[j], pitch, 40.0);
                s.wither_yaw[j] = step(s.wither_yaw[j], yaw, 10.0);
            }
        }
    }

    /// `EntityGuardian`: o alvo novo no metadado 17 zera o tempo de ataque (`func_145781_i`), que sobe até
    /// `func_175464_ck` (80, ou 60 no ancião) enquanto há alvo.
    pub fn tick_guardians(&mut self) {
        for e in self.list.values_mut() {
            if e.kind != Kind::Mob(68) {
                continue;
            }
            let target = e.meta_int(17);
            if target != e.attack_target {
                e.attack_target = target;
                e.attack_time = 0;
            }
            let dur = if e.meta_int(16) & 4 != 0 { 60 } else { 80 };
            if target != 0 && e.attack_time < dur {
                e.attack_time += 1;
            }
        }
    }

    /// `EntityPlayer.onUpdate` (contagem do `itemInUse`) e `EntityOtherPlayerMP.onLivingUpdate` (o bit 4 do
    /// metadado 0 começa e termina o uso) dos outros jogadores, e quem tem anzol na água.
    pub fn tick_players(&mut self) {
        self.anglers.clear();
        self.anglers.extend(self.list.values().filter_map(|e| match e.kind {
            Kind::Object { kind: crate::naovivas::FISH_HOOK, data } => Some(data),
            _ => None,
        }));
        let anglers = &self.anglers;
        for e in self.list.values_mut() {
            if !matches!(e.kind, Kind::Player { .. }) {
                continue;
            }
            e.fishing = anglers.contains(&e.id);
            // EntityOtherPlayerMP.onLivingUpdate: cameraYaw pela velocidade, só no chão e vivo.
            e.prev_camera_yaw = e.camera_yaw;
            let dead = !e.alive();
            let mut f = (e.vel.x * e.vel.x + e.vel.z * e.vel.z).sqrt() as f32;
            if f > 0.1 {
                f = 0.1;
            }
            if !e.on_ground || dead {
                f = 0.0;
            }
            e.camera_yaw += (f - e.camera_yaw) * 0.4;
            let pos = e.pos;
            crate::physics::chase(&mut e.prev_chasing, &mut e.chasing, pos);
            if e.item_use.is_some() {
                if e.held_changed {
                    e.item_use = None;
                } else if let Some(u) = &mut e.item_use {
                    u.2 -= 1;
                }
            }
            e.held_changed = false;
            let eating = e.meta_byte(0) & 0x10 != 0;
            match (&e.equipment[0], e.using_item, eating) {
                (Some(held), false, true) => {
                    let found = crate::item_use::ITEM_USE.iter().find(|u| u.0 == held.id);
                    let (action, dur) = found.map_or((None, 0), |u| (Some(u.1), u.2));
                    e.item_use = Some((action, dur, dur));
                    e.using_item = true;
                }
                (_, true, false) => {
                    e.item_use = None;
                    e.using_item = false;
                }
                _ => {}
            }
        }
    }

    /// `tick` com o mundo: marca `inWater` dos mobs (`Entity.handleWaterMovement`) antes do tick.
    pub fn tick_in(&mut self, w: &World) {
        // EntityPickupFX.onUpdate: 3 ticks e some.
        for e in self.list.values_mut() {
            if let Some((_, age)) = &mut e.obj.pickup {
                *age += 1;
                if *age >= 3 {
                    e.obj.expired = true;
                }
            }
        }
        self.list.retain(|_, e| !(e.obj.pickup.is_some() && e.obj.expired));
        let one = |e: &mut Entity| {
            if e.obj.pickup.is_some() {
                return;
            }
            if matches!(e.kind, Kind::Mob(_)) {
                let (width, height) = e.size();
                let (hw, p) = (width as f64 / 2.0, e.pos);
                let bb = crate::physics::Bb { min: DVec3::new(p.x - hw, p.y, p.z - hw), max: DVec3::new(p.x + hw, p.y + height as f64, p.z + hw) };
                e.in_water = crate::physics::box_in_water(w, &bb);
            }
            e.tick();
        };
        // Cada entidade só mexe em si e lê o mundo: com muitas (TNT em massa, animações de vitória) o tick é
        // dividido entre os núcleos.
        if self.list.len() >= PARALLEL_TICK {
            use rayon::prelude::*;
            self.list.par_iter_mut().for_each(|(_, e)| one(e));
        } else {
            self.list.values_mut().for_each(one);
        }
        // onDeathUpdate: quem chegou ao fim da morte neste tick sai com as partículas (o game as solta pelo `died`),
        // da posição de antes do passo da interpolação (o onDeathUpdate roda antes do onLivingUpdate).
        self.died.clear();
        self.died.extend(self.list.values().filter(|e| e.obj.expired && e.death_time == DEATH_REMOVE_TICK).map(|e| {
            let (w, h) = e.size();
            (e.id, e.prev, w, h)
        }));
        // EntityLightningBolt.setDead: o raio que acabou os clarões sai do mundo (antes ficava parado no céu).
        self.list.retain(|_, e| !e.obj.expired);
        // World.updateEntities: quem montava ou era montado pelo morto desmonta (o próprio jogador, o game).
        for i in 0..self.died.len() {
            let id = self.died[i].0;
            for e in self.list.values_mut() {
                if e.ridden_by == Some(id) {
                    e.ridden_by = None;
                }
                if e.riding == Some(id) {
                    e.riding = None;
                }
            }
        }
        self.seat_riders();
    }

    /// `World.updateEntities`: o passageiro é atualizado logo depois da montaria (`updateRidden`), e o
    /// `updateRiderPosition` dela o põe no assento (`posY + getMountedYOffset() + getYOffset()`). O servidor não manda
    /// a posição de quem está montado (`EntityTrackerEntry` só manda movimento sem `ridingEntity`): sem isto o jogador
    /// sentado num armor stand fica em pé onde nasceu. As pilhas (montaria montada em outra) vão da base para cima.
    fn seat_riders(&mut self) {
        let Self { list, seats, .. } = self;
        seats.clear();
        for base in list.values().filter(|e| e.riding.is_none() && e.ridden_by.is_some()) {
            let (mut vehicle, mut seat) = (base, base.pos);
            // Cada passo sobe um andar; o limite só protege de um ciclo que os vínculos não deixam formar.
            for _ in 0..list.len() {
                let Some(rider) = vehicle.ridden_by.and_then(|id| list.get(&id)).filter(|r| r.riding == Some(vehicle.id)) else { break };
                seat += DVec3::new(0.0, vehicle.mounted_y_offset() + rider.y_offset(), 0.0);
                seats.push((rider.id, seat));
                vehicle = rider;
            }
        }
        for &(id, p) in seats.iter() {
            if let Some(e) = list.get_mut(&id) {
                e.pos = p;
                e.vel = DVec3::ZERO;
            }
        }
    }

    /// `Entity.mountEntity` de um passageiro da lista ou do próprio jogador (`Player.riding`): sai da montaria antiga
    /// e entra na nova; `None` só desmonta. Montar em quem já está montado nele (direta ou indiretamente) não faz nada.
    pub fn mount(&mut self, rider: i32, vehicle: Option<i32>, player: &mut Player) {
        let own = Some(rider) == self.own_id;
        if vehicle.is_some_and(|v| self.rides_on(v, rider)) {
            return;
        }
        let old = if own { player.riding } else { self.list.get(&rider).and_then(|e| e.riding) };
        // Entity.mountEntity(null) de quem não é vivo (item, flecha): fica em cima da montaria
        // (`setLocationAndAngles(x, minY + height, z)`). Os vivos (o EntityLivingBase, o próprio jogador incluído) não
        // mudam de lugar no cliente: o servidor manda o S08 logo depois do S1B.
        let drop_at = old.filter(|_| vehicle.is_none()).and_then(|o| self.list.get(&o)).map(|o| o.pos + DVec3::new(0.0, o.size().1 as f64, 0.0));
        if let (Some(at), Some(e)) = (drop_at, self.list.get_mut(&rider)) {
            if !e.is_living() {
                e.pos = at;
            }
        }
        if let Some(o) = old.and_then(|o| self.list.get_mut(&o)).filter(|o| o.ridden_by == Some(rider)) {
            o.ridden_by = None;
        }
        if let Some(v) = vehicle {
            // O passageiro anterior desta montaria cai fora (o `World.updateEntities` faz isso no tick seguinte).
            let before = self.list.get_mut(&v).and_then(|v| v.ridden_by.replace(rider)).filter(|p| *p != rider);
            match before {
                Some(p) if Some(p) == self.own_id => {
                    if player.riding == Some(v) {
                        player.riding = None;
                    }
                }
                Some(p) => {
                    if let Some(e) = self.list.get_mut(&p).filter(|e| e.riding == Some(v)) {
                        e.riding = None;
                    }
                }
                None => {}
            }
        }
        if own {
            player.riding = vehicle;
        } else if let Some(e) = self.list.get_mut(&rider) {
            e.riding = vehicle;
        }
    }

    /// `handleRespawn` na mesma dimensão: o `EntityPlayerSP` velho sai do mundo (`removeEntity`), e a montaria dele
    /// fica sem passageiro.
    pub fn forget_own_rider(&mut self) {
        let Some(own) = self.own_id else { return };
        for e in self.list.values_mut().filter(|e| e.ridden_by == Some(own)) {
            e.ridden_by = None;
        }
    }

    /// `vehicle` é `rider` ou está montado nele, subindo pelos `ridingEntity`.
    fn rides_on(&self, vehicle: i32, rider: i32) -> bool {
        let mut cur = Some(vehicle);
        for _ in 0..=self.list.len() {
            match cur {
                Some(id) if id == rider => return true,
                Some(id) => cur = self.list.get(&id).and_then(|e| e.riding),
                None => return false,
            }
        }
        false
    }

    /// Tira da lista quem o S13 removeu enquanto o abate esperava a captura do corpo.
    pub fn abate_soltar(&mut self) {
        while let Some(id) = self.abate_palco.liberado() {
            self.unlink(id);
            self.list.remove(&id);
        }
    }

    /// `World.removeEntity` de quem está na lista: desmonta da montaria e derruba o passageiro.
    fn unlink(&mut self, id: i32) {
        let Some(e) = self.list.get_mut(&id) else { return };
        let (vehicle, rider) = (e.riding.take(), e.ridden_by.take());
        if let Some(v) = vehicle.and_then(|v| self.list.get_mut(&v)).filter(|v| v.ridden_by == Some(id)) {
            v.ridden_by = None;
        }
        if let Some(r) = rider.and_then(|r| self.list.get_mut(&r)).filter(|r| r.riding == Some(id)) {
            r.riding = None;
        }
    }

    /// `handleUseBed`: `getPlayer(world)` é um cast para `EntityPlayer` (outra entidade não muda nada) e `trySleep`,
    /// que desmonta (`mountEntity(null)`), põe na cama e zera o movimento.
    pub fn use_bed(&mut self, id: i32, bed: (i32, i32, i32), world: &World) {
        if !self.list.get(&id).is_some_and(|e| matches!(e.kind, Kind::Player { .. })) {
            return;
        }
        if let Some(e) = self.list.get_mut(&id) {
            let vehicle = e.riding.take();
            if let Some(v) = vehicle.and_then(|v| self.list.get_mut(&v)).filter(|v| v.ridden_by == Some(id)) {
                v.ridden_by = None;
            }
        }
        if let Some(e) = self.list.get_mut(&id) {
            e.pos = e.sleep.try_sleep(world, bed);
            e.small = true;
            e.vel = DVec3::ZERO;
        }
    }

    /// `handleAnimation` tipo 2 num jogador: `wakeUpPlayer(false, false, false)`.
    pub fn wake(&mut self, id: i32, world: &World, table: &mc_world::blocks::BlockTable) {
        if let Some(e) = self.list.get_mut(&id).filter(|e| matches!(e.kind, Kind::Player { .. })) {
            e.small = false;
            if let Some(p) = e.sleep.wake(world, table) {
                e.pos = p;
            }
        }
    }

    /// `WorldClient.addEntityToWorld`: um id repetido tira a entidade antiga do mundo (e dos vínculos de montaria).
    fn spawn(&mut self, e: Entity) {
        self.unlink(e.id);
        self.list.insert(e.id, e);
    }

    /// Gancho do mundo de teste (`MINE_RS_TEST_MOBS=id[:meta16][:idx=valor]...,id...`): põe mobs em
    /// fileiras de 6 à frente do jogador (z = 4, 7, ...), virados para ele, sem rede. `idx=valor`
    /// grava um metadado: com `.` é float, com `i` no fim é int, com `s` na frente é texto, senão byte.
    pub fn spawn_test_mobs(&mut self, spec: &str) {
        for (n, item) in spec.split(',').filter(|s| !s.is_empty()).enumerate() {
            let mut parts = item.split(':');
            let Ok(id) = parts.next().unwrap_or("").trim().parse::<u8>() else { continue };
            let (col, row) = ((n % 6) as f64, (n / 6) as f64);
            let knob = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(d);
            let (dx, dz, z0) = (knob("MINE_RS_TEST_MOBS_DX", 2.2), knob("MINE_RS_TEST_MOBS_DZ", 3.0), knob("MINE_RS_TEST_MOBS_Z", 4.0));
            let (x, z) = (0.5 + (col - 2.5) * dx, z0 + row * dz);
            let y = knob("MINE_RS_TEST_MOBS_Y", 64.0);
            let fixed = [(x * 32.0) as i32, (y * 32.0) as i32, (z * 32.0) as i32];
            // Gancho: 250 = armor stand (objeto 78), 251 = cristal do End (objeto 51).
            let kind = match id {
                250 => Kind::Object { kind: ARMOR_STAND, data: 0 },
                251 => Kind::Object { kind: 51, data: 0 },
                // 249 = outro jogador ("Inimigo<n>", skin padrão).
                249 => Kind::Player { uuid: Uuid(1000 + n as u128), name: format!("Inimigo{n}"), skin: None },
                _ => Kind::Mob(id),
            };
            let mut e = Entity::new(-100 - n as i32, kind, fixed, 180.0, 0.0);
            for p in parts {
                if let Some((k, v)) = p.split_once('=') {
                    let Ok(k) = k.trim().parse::<u8>() else { continue };
                    let v = v.trim();
                    let val = if let Some(t) = v.strip_prefix('s') {
                        MetaValue::Str(t.to_string())
                    } else if v.contains('.') {
                        MetaValue::Float(v.parse().unwrap_or(0.0))
                    } else if let Some(i) = v.strip_suffix('i') {
                        MetaValue::Int(i.parse().unwrap_or(0))
                    } else {
                        MetaValue::Byte(v.parse().unwrap_or(0))
                    };
                    e.meta.insert(k, val);
                } else if let Ok(m) = p.trim().parse::<i8>() {
                    e.meta.insert(16, MetaValue::Byte(m));
                }
            }
            // Gancho: `250=1` num golem de ferro liga a rosa (o servidor mandaria o status 11).
            if id == 99 && e.meta_byte(250) != 0 {
                e.mob_state.golem_rose = 400;
            }
            e.equipment = crate::test_world::equipment().map(|s| s.map(|s| Slot { id: s.id, count: s.count as i8, damage: s.damage, nbt: (!s.raw_nbt.is_empty()).then_some(s.raw_nbt) }));
            // MINE_RS_TEST_FX=fogo,dano,nome,invisivel,agachado: efeitos de renderizador em todos os mobs de teste.
            for fx in crate::test_world::env("FX").unwrap_or_default().split(',') {
                match fx.trim() {
                    "fogo" => e.meta.insert(0, MetaValue::Byte(e.meta_byte(0) | 1)),
                    "invisivel" => e.meta.insert(0, MetaValue::Byte(e.meta_byte(0) | 0x20)),
                    // Alguém montado (o próprio jogador de teste, id -2): rédeas do cavalo selado.
                    "montado" => {
                        e.ridden_by = Some(-2);
                        None
                    }
                    "dano" => {
                        e.obj.fixed_age = Some(-1);
                        None
                    }
                    "nome" => {
                        e.meta.insert(3, MetaValue::Byte(1));
                        e.meta.insert(2, MetaValue::Str(format!("Mob {n}")))
                    }
                    _ => None,
                };
            }
            self.spawn(e);
        }
    }

    /// Gancho de teste `MINE_RS_TEST_LACO=bx,by,bz`: um nó no bloco dado (a cerca vem de `MINE_RS_TEST_BLOCOS`),
    /// uma vaca presa ao nó e um porco preso ao próprio jogador (id -2).
    pub fn spawn_test_leash(&mut self, spec: &str) {
        let v: Vec<i32> = spec.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        let [bx, by, bz] = v[..] else { return };
        let mut knot = Entity::new(-200, Kind::Object { kind: crate::naovivas::LEASH_KNOT, data: 0 }, [bx * 32, by * 32, bz * 32], 0.0, 0.0);
        place_knot(&mut knot);
        self.spawn(knot);
        let at = |x: f64, z: f64| [(x * 32.0) as i32, by * 32, (z * 32.0) as i32];
        let mut cow = Entity::new(-201, Kind::Mob(92), at(bx as f64 + 2.5, bz as f64 + 0.5), 180.0, 0.0);
        cow.leash_to = Some(-200);
        self.spawn(cow);
        let mut pig = Entity::new(-202, Kind::Mob(90), at(-2.5, 2.5), 90.0, 0.0);
        pig.leash_to = Some(-2);
        self.spawn(pig);
    }

    /// Gancho de teste `MINE_RS_TEST_CADAVER=item,...`: jogadores numa fileira em z = 5 (3 blocos entre eles), cada um
    /// pelo mesmo caminho do S0A da rede (`use_bed`). Itens: `s`, `o`, `n`, `l` (cama sul, oeste, norte, leste no chão,
    /// cabeceira no lugar do jogador), `x` (S0A sem cama), `mush` (cama sul escondida em y = 10 e o corpo levado ao
    /// chão, como um S18 depois do S0A), `morte[:n]` (morto, com o `deathTime` preso em `n`, padrão 10) e `pe` (em pé,
    /// para comparar).
    pub fn spawn_test_cadaver(&mut self, spec: &str, world: &mut World) {
        use crate::cama::{Facing, BED};
        let items: Vec<&str> = spec.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        // Só do mundo de teste: espaçamento, fileira, chão, cama escondida, ids e UUIDs fora dos outros ganchos, de
        // frente para o jogador (yaw 180) e o deathTime preso por padrão.
        const GAP: f64 = 3.0;
        const ROW_Z: i32 = 5;
        const FLOOR_Y: i32 = 64;
        const HIDDEN_Y: i32 = 10;
        const FIRST_ID: i32 = -300;
        const FIRST_UUID: u128 = 2000;
        const FACING_PLAYER: f32 = 180.0;
        const DEATH_PIN: i32 = 10;
        let mid = (items.len() as f64 - 1.0) / 2.0;
        for (n, item) in items.iter().enumerate() {
            let bx = ((n as f64 - mid) * GAP).round() as i32;
            let id = FIRST_ID - n as i32;
            let at = |x: f64, y: f64, z: f64| [(x * 32.0) as i32, (y * 32.0) as i32, (z * 32.0) as i32];
            let kind = Kind::Player { uuid: Uuid(FIRST_UUID + n as u128), name: format!("Cadaver{n}"), skin: None };
            let mut e = Entity::new(id, kind, at(bx as f64 + 0.5, FLOOR_Y as f64, ROW_Z as f64 + 0.5), FACING_PLAYER, 0.0);
            let (name, arg) = item.split_once(':').unwrap_or((item, ""));
            if name == "morte" {
                e.dead = true;
                e.small = true;
                e.death_pin = Some(arg.parse().unwrap_or(DEATH_PIN));
            }
            self.spawn(e);
            let facing = if name == "mush" { Some(Facing::South) } else { Facing::from_letter(name) };
            let bed_y = if name == "mush" { HIDDEN_Y } else { FLOOR_Y };
            let head = (bx, bed_y, ROW_Z);
            if let Some(f) = facing {
                // BlockBed: a cabeceira (bit 8) fica um bloco para o lado do FACING a partir do pé.
                let (dx, dz) = f.offset();
                world.set_block(head.0, head.1, head.2, BED << 4 | f.meta() | 8);
                world.set_block(head.0 - dx, head.1, head.2 - dz, BED << 4 | f.meta());
            }
            if matches!(name, "s" | "o" | "n" | "l" | "x" | "mush") {
                self.use_bed(id, head, world);
            }
            if name == "mush" {
                if let Some(e) = self.list.get_mut(&id) {
                    let p = DVec3::new(bx as f64 + 0.5, FLOOR_Y as f64, ROW_Z as f64 + 0.5);
                    (e.pos, e.prev, e.target) = (p, p, p);
                }
            }
        }
    }

    /// Gancho do mundo de teste `MINE_RS_TEST_SENTADO=npc[:yaw],marcador,voando,eu`: armor stands invisíveis (como os
    /// das animações de vitória do Mush) com um jogador montado pelo 0x1B, pelo mesmo `handle` dos pacotes do
    /// servidor. `npc` num armor stand comum virado para `yaw` (180 = de frente para a câmera), `marcador` num
    /// marcador (altura 0), `voando` com o armor stand a 3 blocos do chão e `eu` monta o próprio jogador onde ele está.
    pub fn spawn_test_seated(&mut self, spec: &str, player: &mut Player) {
        // Só do mundo de teste: espaçamento, fileira, chão, altura do voo e ids e UUIDs fora dos outros ganchos.
        const GAP: f64 = 3.0;
        const ROW_Z: f64 = 5.5;
        const FLOOR_Y: f64 = 64.0;
        const FLY: f64 = 3.0;
        const FIRST_ID: i32 = -400;
        const FIRST_UUID: u128 = 3000;
        const FACING_CAMERA: f32 = 180.0;
        const INVISIBLE: i8 = 0x20;
        const MARKER: i8 = 0x10;
        let fixed = |v: f64| (v * 32.0).round() as i32;
        let byte_angle = |deg: f32| (deg / 360.0 * 256.0).round() as i32 as i8;
        let items: Vec<&str> = spec.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mid = (items.len() as f64 - 1.0) / 2.0;
        for (n, item) in items.iter().enumerate() {
            let (name, arg) = item.split_once(':').unwrap_or((item, ""));
            let yaw = byte_angle(arg.parse().unwrap_or(FACING_CAMERA));
            let bx = ((n as f64 - mid) * GAP).round() + 0.5;
            let at = match name {
                "eu" => player.pos,
                "voando" => DVec3::new(bx, FLOOR_Y + FLY, ROW_Z),
                _ => DVec3::new(bx, FLOOR_Y, ROW_Z),
            };
            let stand = FIRST_ID - 2 * n as i32;
            let (x, y, z) = (fixed(at.x), fixed(at.y), fixed(at.z));
            self.handle(EntityPacket::SpawnObject { id: stand, kind: ARMOR_STAND, x, y, z, pitch: 0, yaw, data: 0, vel: None }, player);
            let flags = if name == "marcador" { MARKER } else { 0 };
            self.handle(EntityPacket::Metadata { id: stand, meta: vec![(0, MetaValue::Byte(INVISIBLE)), (10, MetaValue::Byte(flags))] }, player);
            let rider = match name {
                "eu" => self.own_id.unwrap_or(-2),
                _ => {
                    let id = stand - 1;
                    let uuid = Uuid(FIRST_UUID + n as u128);
                    self.handle(EntityPacket::SpawnPlayer { id, uuid, x, y, z, yaw, pitch: 0, item: 0, meta: vec![] }, player);
                    id
                }
            };
            self.handle(EntityPacket::Attach { entity: rider, vehicle: stand, leash: false }, player);
        }
    }

    /// Gancho de teste `MINE_RS_TEST_OBJ` (ver `naovivas::test_entities`).
    pub fn spawn_test_objects(&mut self, spec: &str) {
        for e in crate::naovivas::test_entities(spec) {
            self.spawn(e);
        }
    }

    /// `onUpdate` das entidades não-vivas que olham o mundo (flecha cravada).
    /// `own` = id e caixa do próprio jogador (fora do espectador), que o anzol dos outros também acerta.
    pub fn tick_objects(&mut self, world: &World, table: &mc_world::blocks::BlockTable, own: Option<(i32, crate::physics::Bb)>) {
        // Alvos do anzol (só com anzol no mundo): as entidades vivas que o `canBeCollidedWith` aceita.
        self.hook_targets.clear();
        if self.list.values().any(|e| matches!(e.kind, Kind::Object { kind: crate::naovivas::FISH_HOOK, .. })) {
            let players = &self.players;
            self.hook_targets.extend(self.list.values().filter(|e| e.is_living() && e.alive() && e.can_be_collided(players)).map(|e| {
                let (w, h) = e.size();
                let hw = w as f64 / 2.0;
                crate::naovivas::HookTarget { id: e.id, min: DVec3::new(e.pos.x - hw, e.pos.y, e.pos.z - hw), max: DVec3::new(e.pos.x + hw, e.pos.y + h as f64, e.pos.z + hw) }
            }));
            self.hook_targets.extend(own.map(|(id, bb)| crate::naovivas::HookTarget { id, min: bb.min, max: bb.max }));
        }
        let targets = &self.hook_targets;
        let one = |e: &mut Entity| {
            if e.obj.pickup.is_none() {
                crate::naovivas::tick_world_alvos(e, world, table, targets);
            }
        };
        if self.list.len() >= PARALLEL_TICK {
            use rayon::prelude::*;
            self.list.par_iter_mut().for_each(|(_, e)| one(e));
        } else {
            self.list.values_mut().for_each(one);
        }
    }

    fn apply_meta(e: &mut Entity, meta: Vec<(u8, MetaValue)>) {
        // O status 3 só fez `setHealth(0)` no Java: a vida de volta pelo DataWatcher revive (o deathTime para onde está).
        if meta.iter().any(|(k, v)| *k == 6 && matches!(v, MetaValue::Float(h) if *h > 0.0)) {
            e.dead = false;
        }
        e.meta.extend(meta);
    }

    /// Aplica um pacote como o `NetHandlerPlayClient`.
    pub fn handle(&mut self, p: EntityPacket, player: &mut Player) {
        // addEntityToWorld com um id repetido: o `removeEntity` da antiga desmonta quem estava nela, o próprio
        // jogador também (o `spawn` cuida dos da lista).
        if p.spawned_id().is_some_and(|id| player.riding == Some(id)) {
            player.riding = None;
        }
        match p {
            EntityPacket::JoinGame { entity_id } => {
                self.own_id = Some(entity_id);
                self.list.clear();
            }
            EntityPacket::SpawnPlayer { id, uuid, x, y, z, yaw, pitch, item, meta } => {
                let info = self.players.get(&uuid);
                let name = info.map(|i| i.name.clone()).unwrap_or_default();
                let skin = info.and_then(|i| i.skin.clone());
                let mut e = Entity::new(id, Kind::Player { uuid, name, skin }, [x, y, z], angle(yaw), angle(pitch));
                if item != 0 {
                    e.equipment[0] = Some(Slot { id: item, count: 1, damage: 0, nbt: None });
                }
                Self::apply_meta(&mut e, meta);
                self.spawn(e);
            }
            EntityPacket::SpawnObject { id, kind, x, y, z, pitch, yaw, data, vel } => {
                // handleSpawnObject(90): só nasce com o pescador no mundo e jogador (o próprio conta); o `data` vira
                // 0 antes do `setVelocity`: o anzol começa parado e anda pelo S12 que vem logo depois.
                let hook = kind == crate::naovivas::FISH_HOOK;
                if hook && !(Some(data) == self.own_id || self.list.get(&data).is_some_and(|a| matches!(a.kind, Kind::Player { .. }))) {
                    return;
                }
                let vel = if hook { None } else { vel };
                let mut e = Entity::new(id, Kind::Object { kind, data }, [x, y, z], angle(yaw), angle(pitch));
                if kind == crate::naovivas::LEASH_KNOT {
                    place_knot(&mut e);
                }
                if kind == crate::naovivas::ITEM_FRAME {
                    // O servidor manda o bloco pendurado x32 e a direção em `data`.
                    e.obj.hanging = [x.div_euclid(32), y.div_euclid(32), z.div_euclid(32)];
                    e.obj.facing = (data & 3) as u8;
                }
                if let Some((vx, vy, vz)) = vel {
                    e.vel = DVec3::new(vx as f64, vy as f64, vz as f64) / 8000.0;
                }
                // handleSpawnObject: a bola de fogo usa a velocidade do pacote como aceleração (normalizada para
                // 0.1, `EntityFireball(world, x, y, z, ax, ay, az)`) e começa parada.
                if matches!(kind, crate::naovivas::LARGE_FIREBALL | crate::naovivas::SMALL_FIREBALL | crate::naovivas::WITHER_SKULL) {
                    let a = e.vel;
                    let len = a.length();
                    e.obj.accel = if len > 0.0 { a / len * 0.1 } else { DVec3::ZERO };
                    e.vel = DVec3::ZERO;
                }
                self.spawn(e);
            }
            EntityPacket::SpawnMob { id, kind, x, y, z, yaw, pitch, head_yaw, vel, meta } => {
                // EntityList.createEntityByID: o 30 é o EntityArmorStand (hologramas chegam assim pelo S0F).
                let kind = if kind == 30 { Kind::Object { kind: ARMOR_STAND, data: 0 } } else { Kind::Mob(kind) };
                let mut e = Entity::new(id, kind, [x, y, z], angle(yaw), angle(pitch));
                e.body_yaw = angle(head_yaw);
                e.head_yaw = e.body_yaw;
                e.prev_body_yaw = e.body_yaw;
                e.prev_head_yaw = e.body_yaw;
                e.body_prev_head = e.body_yaw;
                e.vel = DVec3::new(vel.0 as f64, vel.1 as f64, vel.2 as f64) / 8000.0;
                Self::apply_meta(&mut e, meta);
                self.spawn(e);
            }
            // NetHandlerPlayClient.handleEntityAttach com leash = 0: `mountEntity` com a montaria, ou `null` (desmonta)
            // se o id é -1 ou não existe. Passageiro desconhecido: nada muda. Vale para qualquer entidade (outros
            // jogadores, NPCs e mobs sentam), não só para o próprio jogador.
            EntityPacket::Attach { entity, vehicle, leash: false } => {
                if Some(entity) == self.own_id || self.list.contains_key(&entity) {
                    let vehicle = self.list.contains_key(&vehicle).then_some(vehicle);
                    self.mount(entity, vehicle, player);
                }
            }
            // NetHandlerPlayClient.handleEntityAttach com leash = 1: `setLeashedToEntity` com o vizinho (o próprio
            // jogador também conta, `getEntityByID`), ou `clearLeashed` se o id é -1 ou não existe. Só `EntityLiving`
            // (os mobs) recebe a coleira.
            EntityPacket::Attach { entity, vehicle, leash: true } => {
                let holder = (Some(vehicle) == self.own_id || self.list.contains_key(&vehicle)).then_some(vehicle);
                if let Some(e) = self.list.get_mut(&entity).filter(|e| matches!(e.kind, Kind::Mob(_))) {
                    e.leash_to = holder;
                }
            }
            EntityPacket::Destroy(ids) => {
                if ids.iter().any(|id| Some(*id) == player.riding) {
                    player.riding = None;
                }
                // O item coletado já saiu do mundo no S0D: a animação de coleta segue até o fim.
                for id in ids {
                    // Abate esperando a captura do corpo: sai da lista depois dela (`abate_soltar`).
                    if self.list.get(&id).is_some_and(|e| e.obj.pickup.is_none()) && !self.abate_palco.segurar(id) {
                        self.unlink(id);
                        self.list.remove(&id);
                    }
                }
            }
            EntityPacket::Move { id, dx, dy, dz, rot, on_ground } => {
                if let Some(e) = self.list.get_mut(&id) {
                    e.server[0] += dx as i32;
                    e.server[1] += dy as i32;
                    e.server[2] += dz as i32;
                    let (yaw, pitch) = rot.map_or((e.yaw, e.pitch), |(y, p)| (angle(y), angle(p)));
                    let target = e.server_pos();
                    e.set_target(target, yaw, pitch);
                    e.on_ground = on_ground;
                }
            }
            EntityPacket::Teleport { id, x, y, z, yaw, pitch, on_ground } => {
                if let Some(e) = self.list.get_mut(&id) {
                    e.server = [x, y, z];
                    let t = e.server_pos();
                    // Diferença menor que a precisão do pacote: só gira.
                    let near = (e.pos.x - t.x).abs() < 0.03125 && (e.pos.y - t.y).abs() < 0.015625 && (e.pos.z - t.z).abs() < 0.03125;
                    let target = if near { e.pos } else { t };
                    e.set_target(target, angle(yaw), angle(pitch));
                    e.on_ground = on_ground;
                }
            }
            EntityPacket::HeadLook { id, yaw } => {
                if let Some(e) = self.list.get_mut(&id) {
                    e.head_yaw = angle(yaw);
                }
            }
            EntityPacket::Metadata { id, meta } => {
                if let Some(e) = self.list.get_mut(&id) {
                    Self::apply_meta(e, meta);
                }
            }
            EntityPacket::Animation { id, kind } => {
                if let Some(e) = self.list.get_mut(&id) {
                    match kind {
                        0 => e.swing_arm(),
                        1 => e.hurt_time = 10,
                        _ => {}
                    }
                }
            }
            EntityPacket::Velocity { id, vx, vy, vz } => {
                let v = DVec3::new(vx as f64, vy as f64, vz as f64) / 8000.0;
                if Some(id) == self.own_id {
                    // Knockback no próprio jogador (`setVelocity`).
                    player.vel = v;
                } else if let Some(e) = self.list.get_mut(&id) {
                    e.vel = v;
                    e.obj.client_vel = v;
                    e.obj.on_entity = false;
                }
            }
            EntityPacket::Equipment { id, slot, item } => {
                if let Some(e) = self.list.get_mut(&id) {
                    if let Some(s) = e.equipment.get_mut(slot as usize) {
                        *s = item;
                    }
                    // O 0x04 põe outro ItemStack na mão: o `itemInUse` deixa de ser o item atual.
                    if slot == 0 {
                        e.held_changed = true;
                    }
                }
            }
            EntityPacket::Status { id, status } if Some(id) == self.own_id => match status {
                // Dano no próprio jogador (câmera de dano) e fim do uso do item (comer, beber).
                2 => player.hurt_status(),
                9 => player.finish_item_use(),
                22 => player.reduced_debug = true,
                23 => player.reduced_debug = false,
                _ => {}
            },
            EntityPacket::Status { id, status } => {
                if let Some(e) = self.list.get_mut(&id) {
                    if let Kind::Mob(id) = e.kind {
                        e.mob_state.status(id, status);
                    }
                    match status {
                        2 => {
                            e.limb_amount = 1.5;
                            e.hurt_time = 10;
                        }
                        // handleStatusUpdate(3): setHealth(0) e onDeath (o EntityPlayer.onDeath faz setSize(0.2F, 0.2F)).
                        3 => {
                            e.dead = true;
                            e.small |= matches!(e.kind, Kind::Player { .. });
                        }
                        _ => {}
                    }
                }
            }
            EntityPacket::PlayerList(actions) => {
                if std::env::var_os("MINE_RS_STATS_ENT").is_some() {
                    let names: Vec<String> = actions.iter().map(|a| match a { PlayerListAction::Add { name, .. } => format!("+{name}"), PlayerListAction::Remove { uuid } => format!("-{}", self.players.get(uuid).map_or("?", |p| p.name.as_str())), _ => String::new() }).filter(|s| !s.is_empty()).collect();
                    if !names.is_empty() { println!("[stats] s38 {}", names.join(" ")); }
                }
                actions.into_iter().for_each(|a| self.player_list(a))
            }
            EntityPacket::SpawnXpOrb { id, x, y, z, value } => {
                self.spawn(Entity::new(id, Kind::Object { kind: crate::naovivas::XP_ORB, data: value as i32 }, [x, y, z], 0.0, 0.0));
            }
            EntityPacket::SpawnPainting { id, title, pos, facing } => {
                // `new EntityPainting(world, pos, facing, title)`: a arte pelo título e a caixa pela arte.
                let idx = crate::naovivas::art_index(&title);
                let art = crate::gen_paintings::ARTS[idx];
                let hanging = [pos.0, pos.1, pos.2];
                let p = crate::naovivas::hanging_pos(hanging, facing, art.size_x as i32, art.size_y as i32);
                let fixed = [(p[0] * 32.0) as i32, (p[1] * 32.0) as i32, (p[2] * 32.0) as i32];
                let mut e = Entity::new(id, Kind::Object { kind: crate::naovivas::PAINTING, data: idx as i32 | (facing as i32 & 3) << 8 }, fixed, (facing & 3) as f32 * 90.0, 0.0);
                e.pos = DVec3::new(p[0], p[1], p[2]);
                e.prev = e.pos;
                e.obj.hanging = hanging;
                e.obj.facing = facing & 3;
                self.spawn(e);
            }
            EntityPacket::SpawnGlobal { id, kind: 1, x, y, z } => {
                self.spawn(Entity::new(id, Kind::Object { kind: crate::naovivas::LIGHTNING, data: 0 }, [x, y, z], 0.0, 0.0));
            }
            EntityPacket::SpawnGlobal { .. } => {}
        }
    }

    fn player_list(&mut self, a: PlayerListAction) {
        match a {
            PlayerListAction::Add { uuid, name, properties, gamemode, ping, display_name } => {
                let skin = skin_from_properties(&properties);
                self.players.insert(uuid, PlayerInfo { name, display_name, ping, gamemode, skin, properties });
            }
            PlayerListAction::GameMode { uuid, gamemode } => {
                if let Some(p) = self.players.get_mut(&uuid) {
                    p.gamemode = gamemode;
                }
            }
            PlayerListAction::Latency { uuid, ping } => {
                if let Some(p) = self.players.get_mut(&uuid) {
                    p.ping = ping;
                }
            }
            PlayerListAction::DisplayName { uuid, display_name } => {
                if let Some(p) = self.players.get_mut(&uuid) {
                    p.display_name = display_name;
                }
            }
            PlayerListAction::Remove { uuid } => {
                self.players.remove(&uuid);
            }
        }
    }

    /// Geometria do quadro: modelos (por textura) e nomes (translúcidos, no atlas da GUI).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        cam: &Camera,
        partial: f32,
        world: &World,
        r: &mut Renderer,
        jar: &mut Jar,
        ui: &mut UiBatch,
        max_dist: f32,
        items: &mut crate::first_person::ItemModels,
        table: &mc_world::blocks::BlockTable,
        // O próprio jogador, que não está na lista: é o segurador com id `own_id`.
        own: Option<Anchor>,
        occlusion: Option<&crate::culling::Occlusion<'_>>,
    ) -> Vec<DrawItem> {
        let legado = self.legado;
        static MEDIR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if self.tempos.is_none() && *MEDIR.get_or_init(|| std::env::var_os("MINE_RS_STATS").is_some()) {
            self.tempos = Some(TemposEnt::novo());
        }
        let Self { list, players, textures, cache, world_time, viewer_spectator, entity_shadows, rendered, gui_enabled, tnt_timer, names, own_id, board, name_style, own_style, own_label, pet_label, real_names, hidden_view, sumidos, engolindo, perf, front_view, ping_style, label_bg, tempos, abate_palco, .. } = self;
        // Fecha a etapa `i` do perfil: o tempo desde a marca anterior vai para ela. Sem o perfil, não lê o relógio.
        let mut marca = tempos.as_ref().map(|_| std::time::Instant::now());
        let mut etapa = |i: usize| {
            if let (Some(t), Some(m)) = (tempos.as_mut(), marca.as_mut()) {
                let agora = std::time::Instant::now();
                t.etapas[i] += agora - *m;
                *m = agora;
            }
        };
        let perf = *perf;
        let hit_strength = self.hit_strength.unwrap_or(0.3);
        // getDistanceSqToEntity(renderViewEntity): dos pés da entidade aos do jogador.
        let view = own.as_ref().map_or(cam.eye.as_dvec3(), |a| a.pos);
        let time = *world_time;
        let mut glow: HashMap<Tex, Geometry> = HashMap::new();
        textures.poll(r);
        let white = textures.white(r);
        let mut opaque: HashMap<Tex, Geometry> = HashMap::new();
        // (distância², texto, base, agachado, estilo: 0 vanilla, 1 nomes do LzTweaks, 2 o próprio nome).
        let mut labels: Vec<(f32, Cow<str>, Vec3, bool, u8)> = Vec::new();
        let t = partial as f64;
        *rendered = 0;
        let planes = frustum_planes(cam, r.size());
        // TNT e blocos caindo vão para `pure` e são desenhados no fim, sem passar pelo `draw_model` dos vivos.
        let shadow_tex = if *entity_shadows { textures.jar(r, jar, "misc/shadow") } else { None };
        let mut pure: Vec<(&Entity, Vec3, DVec3, f32, [u8; 4])> = Vec::new();
        for e in list.values() {
            // Quem virou buraco negro só some enquanto morto: renasceu com o mesmo id, volta já no quadro.
            if Some(e.id) == *hidden_view || (!e.alive() && sumidos.contains(&Some(e.id))) {
                continue;
            }
            // EntityPickupFX.renderParticle: do item até quem coletou (+0.5), com f² de (idade + parcial) / 3.
            let pos = match e.obj.pickup {
                Some((by, age)) => {
                    let target = match list.get(&by).filter(|_| Some(by) != *own_id) {
                        Some(c) => c.prev.lerp(c.pos, t),
                        None => own.as_ref().map_or(e.pos, |a| a.prev.lerp(a.pos, t)),
                    } + DVec3::new(0.0, 0.5, 0.0);
                    let f = ((age as f32 + partial) / 3.0).powi(2) as f64;
                    e.pos + (target - e.pos) * f
                }
                None => e.prev.lerp(e.pos, t),
            };
            let p = pos.as_vec3();
            // Virando efeito de abate: o corpo agora é o do efeito.
            if abate_palco.oculto(e.id, p) {
                continue;
            }
            let d2 = (p - cam.eye).length_squared();
            if d2 > max_dist * max_dist {
                continue;
            }
            // RenderGlobal.renderEntities: `shouldRender` ou o veículo do jogador; fora disso a entidade não é
            // desenhada (nem o nome nem a sombra).
            let carries_player = own_id.is_some() && e.ridden_by == *own_id;
            // Quem segura a coleira (`getLeashedToEntity`), se ainda está na lista ou é o próprio jogador.
            let holder = e.leash_to.and_then(|id| holder_of(list, *own_id, own, id));
            if !carries_player && !planes.as_ref().map_or(true, |pl| should_render(pl, e, list, holder.as_ref())) {
                continue;
            }
            if let Some(occ) = occlusion.filter(|_| !carries_player && holder.is_none() && d2 > 100.0) {
                use crate::naovivas::{ARROW, ITEM, ITEM_FRAME, XP_ORB};
                let eligible = match e.kind {
                    Kind::Player { .. } => perf.cull_players,
                    Kind::Mob(63 | 68) => false,
                    Kind::Mob(_) => e.label().is_none(),
                    Kind::Object { kind: ITEM | ITEM_FRAME | ARROW | XP_ORB, .. } => e.label().is_none(),
                    _ => false,
                };
                let (width, height) = e.size();
                // Deitado, o modelo sai até o renderOffset da caixa de 0,2.
                let margin = Vec3::splat(width * 0.5 + 1.0 + e.sleep.reach());
                if eligible && occ.hides(p - margin, p + margin + Vec3::Y * (height + 0.5)) {
                    continue;
                }
            }
            *rendered += 1;
            if *tnt_timer && *gui_enabled && d2 < 32.0 * 32.0 && !e.invisible()
                && matches!(e.kind, Kind::Object { kind: crate::naovivas::TNT, .. })
            {
                let ticks = crate::naovivas::tnt_fuse(e);
                let tenths = (ticks.max(0) + 1) / 2;
                let color = if ticks <= 20 { 'c' } else { 'e' };
                let text = format!("§{color}{}.{:01}s", tenths / 10, tenths % 10);
                labels.push((d2, Cow::Owned(text), p + Vec3::Y * 1.35, false, 4));
            }
            let burning = e.meta_byte(0) & 1 != 0;
            // RenderManager: entidade em chamas usa a luz máxima (15728880).
            let light = if burning { FULL_LIGHT } else { light_at(world, pos + DVec3::new(0.0, e.eye_height() as f64, 0.0)) };
            let sem_morte = !e.alive() && engolindo.contains(&Some(e.id));
            let tint = if sem_morte { None } else { crate::fx::tint_code(e, partial, hit_strength) };
            if let Kind::Object { kind, .. } = e.kind {
                if crate::naovivas::is_pure(kind) && !e.invisible() && holder.is_none() && e.label().is_none() && tint.is_none() {
                    pure.push((e, p, pos, d2, light));
                    continue;
                }
            }
            let living = matches!(e.kind, Kind::Player { .. } | Kind::Mob(_)) || matches!(e.kind, Kind::Object { kind: ARMOR_STAND, .. });
            // Performance.living (RenderLivingEvent.Pre): armor stands escondidos e vivos além da distância somem.
            let stand = matches!(e.kind, Kind::Object { kind: ARMOR_STAND, .. });
            let view_d2 = e.pos.distance_squared(view);
            if living && ((perf.hide_armor_stands && stand) || (perf.entity_distance < 128 && view_d2 > (perf.entity_distance * perf.entity_distance) as f64)) {
                continue;
            }
            // Performance.nametag (RenderLivingEvent.Specials.Pre): sem nome nos hologramas escondidos e a mais de 24 blocos.
            let name_ok = !(living && perf.hide_far_names && view_d2 > 24.0 * 24.0);
            // A tinta só precisa saber o que este desenho acrescentou: o instantâneo só é tirado quando há tinta.
            let before = tint.map(|_| crate::fx::snapshot(&opaque));
            // Invisível: sumido; quem tem `isInvisibleToPlayer` falso (nós espectadores, ou o mesmo time com
            // seeFriendlyInvisibles) vê com alfa 0,15 (`renderModel`).
            let ghost = e.invisible() && living && !board.invisible_to_viewer(e, *viewer_spectator);
            // RendererLivingEntity.doRender: invisível pula só o renderModel; as camadas (cabeça no capacete,
            // armadura, item na mão) continuam. É assim que os lobbies fazem as cabeças 3D girando (suportes de
            // armadura invisíveis com uma cabeça) e os itens flutuando.
            let layers_only = e.invisible() && !ghost && matches!(e.kind, Kind::Player { .. } | Kind::Object { kind: ARMOR_STAND, .. });
            etapa(0);
            if !e.invisible() || ghost || layers_only {
                let mut scratch: HashMap<Tex, Geometry> = HashMap::new();
                let target = if ghost { &mut scratch } else { &mut opaque };
                // `Entity.getBrightness`: luz no ponto dos olhos com o escurecimento do dia (light = [céu, bloco]).
                let brightness = crate::hud_stats::brightness_at((light[1] / 17) as i32, (light[0] / 17) as i32, time);
                // Abate: o modelo deste quadro vai para o efeito (sem tinta, sombra nem nome) e some da tela.
                if abate_palco.pedido(e.id) {
                    let mut mapa = abate_palco.mapa();
                    draw_model(e, &mut crate::naovivas::Fx { cam, world, glow: &mut glow, time, cache, body: !layers_only, sem_morte }, p, partial, light, brightness, textures, r, jar, players, white, items, table, crate::models::WORLD_LIGHTS, legado, e.riding.and_then(|v| list.get(&v)), &mut mapa);
                    abate_palco.capturar(e.id, p, mapa);
                    continue;
                }
                draw_model(e, &mut crate::naovivas::Fx { cam, world, glow: &mut glow, time, cache, body: !layers_only, sem_morte }, p, partial, light, brightness, textures, r, jar, players, white, items, table, crate::models::WORLD_LIGHTS, legado, e.riding.and_then(|v| list.get(&v)), target);
                if ghost {
                    for (tex, mut geo) in scratch {
                        geo.vertices.iter_mut().for_each(|v| v.color[3] = 38);
                        let tex = match tex {
                            Tex::Custom(id) => Tex::Custom(id | crate::mobs::TRANSLUCENT),
                            o => o,
                        };
                        let dst = opaque.entry(tex).or_default();
                        let base = dst.vertices.len() as u32;
                        dst.vertices.extend(geo.vertices);
                        dst.indices.extend(geo.indices.iter().map(|i| i + base));
                    }
                }
            }
            if let (Some((code, all)), Some(before)) = (tint, before) {
                crate::fx::apply_tint(&mut opaque, &before, code, all);
            }
            // RenderLiving.doRender: a corda sai depois do modelo e fora da tinta de dano; sai também com o bicho
            // invisível (o modelo é que some).
            if let Some(h) = holder {
                crate::naovivas::leash_rope(opaque.entry(Tex::Custom(white)).or_default(), e, &h, partial, [0.5, 0.5]);
            }
            etapa(1);
            if !e.invisible() {
                let (w, h) = e.size();
                if *entity_shadows {
                    let (size, op) = crate::fx::shadow_of(e);
                    let strength = crate::fx::shadow_strength(d2 as f64, op);
                    if size > 0.0 && strength > 0.0 {
                        if let Some(tex) = textures.jar(r, jar, "misc/shadow") {
                            let geo = opaque.entry(Tex::Custom(tex | crate::mobs::TRANSLUCENT)).or_default();
                            crate::fx::shadow(geo, world, table, pos, size, strength, time, light);
                        }
                    }
                }
                if burning {
                    crate::fx::fire(opaque.entry(Tex::Blocks).or_default(), table, p, w, h, cam.yaw);
                }
            }
            etapa(2);
            // RendererLivingEntity.canRenderName pede isGuiEnabled; o suporte de armadura tem o seu.
            let living_name = matches!(e.kind, Kind::Player { .. } | Kind::Mob(_));
            // Jogadores: RendererLivingEntity.canRenderName com o time (ALWAYS mostra até invisível) e o texto
            // getDisplayName (prefixo + nome + sufixo); RenderPlayer põe o placar abaixo do nome a menos de 10 blocos.
            // Nametags.others (LzTweaks): cancela o renderName (sem o placar abaixo do nome) e usa o shouldShow
            // dele: invisível para nós, montado por alguém ou a regra do time escondem.
            let lz_name = name_style.is_some() && matches!(e.kind, Kind::Player { .. });
            let player_label = match &e.kind {
                Kind::Player { name, .. } if !name.is_empty() => {
                    let team = board.player_team.get(name).and_then(|t| board.teams.get(t).map(|tt| (t, tt)));
                    let rule = |vis: u8, t: &String| match vis {
                        1 => false,
                        2 => board.own_team.as_ref().is_none_or(|o| o == t),
                        3 => board.own_team.as_ref().is_none_or(|o| o != t),
                        _ => true,
                    };
                    let hidden = board.invisible_to_viewer(e, *viewer_spectator);
                    let show = if lz_name {
                        *gui_enabled && !hidden && e.ridden_by.is_none() && team.is_none_or(|(t, (_, _, vis))| rule(*vis, t))
                    } else {
                        match team {
                        Some((t, (_, _, vis))) => match vis {
                            1 => false,
                            2 => board.own_team.as_ref().is_none_or(|o| o == t),
                            3 => board.own_team.as_ref().is_none_or(|o| o != t),
                            _ => true,
                        },
                        None => *gui_enabled && !hidden && e.ridden_by.is_none(),
                        }
                    };
                    let mut text = match team {
                        Some((_, (pre, suf, _))) => format!("{pre}{name}{suf}"),
                        None => name.clone(),
                    };
                    if let (true, Some(real)) = (lz_name, real_names.get(name)) {
                        text = format!("{text} §7> §f{real}");
                    }
                    Some(show.then(|| (Cow::Owned(text), if e.sneaking() { 32.0 } else { 64.0 })))
                }
                _ => None,
            };
            let label = match player_label {
                Some(l) => l,
                None => e.label().filter(|_| *gui_enabled || !living_name).map(|(t, r)| (Cow::Borrowed(t), r)),
            }
            .filter(|_| name_ok);
            if let (Some((text, range)), true) = (&label, lz_name) {
                if d2 < range * range {
                    // Nametags.draw: altura + 0.5, agachado desce 0.25.
                    let mut y = p.y + e.size().1 + 0.5 - if e.sneaking() { 0.25 } else { 0.0 };
                    // O Nametags do LzTweaks cancela o renderName inteiro e some com o placar abaixo do nome (a vida no
                    // Mush). Aqui ele volta como no RenderPlayer (a menos de 10 blocos, sem agachar), no estilo das
                    // nametags, e o nome sobe uma linha na escala delas.
                    if let (Kind::Player { name, .. }, Some((disp, scores)), false) = (&e.kind, &board.below, e.sneaking()) {
                        if d2 < 100.0 {
                            let score = scores.get(name).copied().unwrap_or(0);
                            labels.push((d2, Cow::Owned(format!("{score} {disp}")), Vec3::new(p.x, y, p.z), false, 1));
                            let st = name_style.as_ref().map_or(1.0, |s| s.scale * if s.fixed { (d2.sqrt() / 10.0).max(1.0) } else { 1.0 });
                            y += 9.0 * 1.15 * 0.026_666_668 * st;
                        }
                    }
                    labels.push((d2, text.clone(), Vec3::new(p.x, y, p.z), e.sneaking(), 1));
                    // Nametags.extras (Ping: "Mostrar o ping acima da cabeça"): a linha do ping 0,27 x tamanho acima.
                    if let (Some(ps), Kind::Player { uuid, .. }) = (ping_style.as_ref(), &e.kind) {
                        if let Some(ms) = players.get(uuid).map(|i| i.ping) {
                            let c = if ms < 60 { 'a' } else if ms < 120 { 'e' } else if ms < 200 { '6' } else { 'c' };
                            labels.push((d2, Cow::Owned(format!("§{c}{ms}ms")), Vec3::new(p.x, y + 0.27 * ps.scale, p.z), e.sneaking(), 3));
                        }
                    }
                }
            } else if let Some((text, range)) = label {
                if d2 < range * range {
                    let (_, h) = e.size();
                    let mut y = p.y + h + 0.5;
                    if e.child() {
                        y -= h / 2.0;
                    }
                    if matches!(e.kind, Kind::Player { .. }) && e.sneaking() {
                        y -= 0.125 + 0.25;
                    }
                    if let (Kind::Player { name, .. }, Some((disp, scores)), false) = (&e.kind, &board.below, e.sneaking()) {
                        if d2 < 100.0 {
                            let score = scores.get(name).copied().unwrap_or(0);
                            labels.push((d2, Cow::Owned(format!("{score} {disp}")), Vec3::new(p.x, y, p.z), false, 0));
                            y += 9.0 * 1.15 * 0.026_666_668;
                        }
                    }
                    // Estilo 0 = jogador, 5 = holograma (armor stand) ou outra entidade com nome: fundos separados.
                    let style = if matches!(e.kind, Kind::Player { .. }) { 0 } else { LABEL_HOLOGRAM };
                    labels.push((d2, text, Vec3::new(p.x, y, p.z), e.sneaking(), style));
                    // Nametags.extras (Ping: "Mostrar o ping acima da cabeça"): a linha do ping 0,27 x tamanho acima.
                    if let (Some(ps), Kind::Player { uuid, .. }) = (ping_style.as_ref(), &e.kind) {
                        if let Some(ms) = players.get(uuid).map(|i| i.ping) {
                            let c = if ms < 60 { 'a' } else if ms < 120 { 'e' } else if ms < 200 { '6' } else { 'c' };
                            labels.push((d2, Cow::Owned(format!("§{c}{ms}ms")), Vec3::new(p.x, y + 0.27 * ps.scale, p.z), e.sneaking(), 3));
                        }
                    }
                }
            }
            etapa(3);
        }
        draw_pure_batch(&pure, &mut opaque, &mut glow, partial, time, white, world, table, shadow_tex, cam.yaw);
        self.additive = glow.into_iter().map(|(tex, geo)| DrawItem { tex, geo, translucent: true }).collect();
        self.overlay.clear();
        self.labels.clear();
        self.overlay_far = 0;
        let items: Vec<DrawItem> = opaque
            .into_iter()
            .map(|(tex, geo)| match tex {
                Tex::Custom(id) if id & crate::mobs::TRANSLUCENT != 0 => DrawItem { tex: Tex::Custom(id & !crate::mobs::TRANSLUCENT), geo, translucent: true },
                // O renderer lê o bit aditivo no id e usa o pipeline `blendFunc(1, 1)`.
                Tex::Custom(id) if id & crate::mobs::ADDITIVE != 0 => DrawItem { tex, geo, translucent: true },
                _ => DrawItem { tex, geo, translucent: false },
            })
            .collect();
        etapa(5);
        // Nametags.own: o próprio nome (prefixo e sufixo do time) em terceira pessoa ou no Perspective.
        if let (Some(_), Some((at, name, sneak))) = (own_style.as_ref(), own_label.as_ref()) {
            let text = match board.player_team.get(name).and_then(|t| board.teams.get(t)) {
                Some((pre, suf, _)) => format!("{pre}{name}{suf}"),
                None => name.clone(),
            };
            let y = at.y + 1.8 + 0.5 - if *sneak { 0.25 } else { 0.0 };
            labels.push(((*at - cam.eye).length_squared(), Cow::Owned(text), Vec3::new(at.x, y, at.z), *sneak, 2));
        }
        // O balão de emote do pet: texto com profundidade, como o contador do TNT.
        if let Some((at, text)) = pet_label.as_ref() {
            labels.push(((*at - cam.eye).length_squared(), Cow::Owned(text.clone()), *at, false, 4));
        }
        if !labels.is_empty() {
            labels.sort_by(|a, b| b.0.total_cmp(&a.0));
            // renderLivingLabel: fundo e texto fraco sem profundidade (`overlay`), depois o texto branco com profundidade.
            // Agachado (RendererLivingEntity.renderName): só fundo e texto fraco, com teste de profundidade.
            let (mut near, mut through) = (Geometry::default(), Geometry::default());
            // F5: os textos sem profundidade atrás do corpo o corpo cobre (`front`); os da frente ficam por cima dele.
            let own_d2 = own_label.as_ref().map(|(at, ..)| (*at + Vec3::new(0.0, 0.9, 0.0) - cam.eye).length_squared());
            let mut through_near = Geometry::default();
            for (d2, text, at, sneak, style) in &labels {
                let st = match style {
                    1 => name_style.as_ref(),
                    2 => own_style.as_ref(),
                    3 => ping_style.as_ref(),
                    _ => None,
                };
                let bg = match *style {
                    0 => label_bg.players,
                    LABEL_HOLOGRAM => label_bg.holograms,
                    _ => st.map_or(Some(crate::lzcfg::LabelBg::VANILLA), |s| s.bg),
                };
                let q = name_quads(names, ui, text.as_ref(), *style, st, bg);
                // `fixed`: a escala cresce com a distância (a partir de 10 blocos), o tamanho na tela fica igual.
                let scale = st.map_or(1.0, |s| s.scale * if s.fixed { (d2.sqrt() / 10.0).max(1.0) } else { 1.0 });
                // RenderManager.cacheActiveRenderInfo: na visão de frente (F5 duas vezes) playerViewY += 180; o
                // Nametags.draw do próprio nome ainda inverte o playerViewX nela.
                let vy = cam.yaw + if *front_view { 180.0 } else { 0.0 };
                let vx = if *front_view && *style == 2 { -cam.pitch } else { cam.pitch };
                if *sneak {
                    name_tag(&mut near, &q.bg, *at, vy, vx, scale);
                    name_tag(&mut near, &q.dim, *at, vy, vx, scale);
                } else if *style != 4 && st.is_none_or(|s| s.through) {
                    let g = if label_behind_body(*d2, own_d2, *style) { &mut through } else { &mut through_near };
                    name_tag(g, &q.bg, *at, vy, vx, scale);
                    name_tag(g, &q.dim, *at, vy, vx, scale);
                    name_tag(&mut near, &q.bright, *at, vy, vx, scale);
                } else {
                    name_tag(&mut near, &q.bg, *at, vy, vx, scale);
                    name_tag(&mut near, &q.bright, *at, vy, vx, scale);
                }
            }
            if !through.is_empty() {
                self.overlay.push(DrawItem { tex: Tex::Ui, geo: through, translucent: true });
            }
            self.overlay_far = self.overlay.len();
            if !through_near.is_empty() {
                self.overlay.push(DrawItem { tex: Tex::Ui, geo: through_near, translucent: true });
            }
            self.labels.push(DrawItem { tex: Tex::Ui, geo: near, translucent: true });
        }
        etapa(4);
        if let Some(t) = tempos.as_mut() {
            t.quadro(*rendered);
        }
        items
    }
}

/// O segurador pelo id: o próprio jogador (fora da lista) ou uma entidade da lista (`getEntityByID`).
fn holder_of(list: &HashMap<i32, Entity>, own_id: Option<i32>, own: Option<Anchor>, id: i32) -> Option<Anchor> {
    if Some(id) == own_id {
        own
    } else {
        list.get(&id).map(Anchor::of)
    }
}

/// Planos do frustum da câmera, como `Renderer::render` (visão vezes projeção); `None` sem janela válida.
pub(crate) fn frustum_planes(cam: &Camera, (w, h): (u32, u32)) -> Option<[Vec4; 6]> {
    if h == 0 {
        return None;
    }
    let proj = Mat4::perspective_rh(cam.fov_deg.to_radians(), w as f32 / h as f32, 0.05, cam.view_distance * std::f32::consts::SQRT_2);
    let view = cam.view.unwrap_or_else(|| Mat4::look_to_rh(cam.eye, cam.forward(), Vec3::Y));
    let vp = proj * view;
    let r = [vp.row(0), vp.row(1), vp.row(2), vp.row(3)];
    let planes = [r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2], r[3] - r[2]];
    planes.iter().all(|p| p.is_finite()).then_some(planes)
}

/// `Render.shouldRender` e as variantes: `ignoreFrustumCheck` (dragão e anzol) sempre desenha; o guardião
/// também desenha quando o raio até o alvo cruza o frustum (`RenderGuardian.shouldRender`).
fn should_render(planes: &[Vec4; 6], e: &Entity, list: &HashMap<i32, Entity>, holder: Option<&Anchor>) -> bool {
    if matches!(e.kind, Kind::Mob(63) | Kind::Object { kind: crate::naovivas::FISH_HOOK, .. }) {
        return true;
    }
    if in_frustum(planes, e) {
        return true;
    }
    // RenderLiving.shouldRender: fora do frustum, um bicho preso à coleira ainda desenha quando a caixa de quem
    // segura aparece.
    if holder.is_some_and(|h| box_in(planes, h.bb.0.as_vec3(), h.bb.1.as_vec3())) {
        return true;
    }
    if e.kind != Kind::Mob(68) || e.attack_target == 0 {
        return false;
    }
    let Some(t) = list.get(&e.attack_target) else { return false };
    let a = e.pos.as_vec3() + Vec3::new(0.0, e.eye_height(), 0.0);
    let b = t.pos.as_vec3() + Vec3::new(0.0, t.size().1 * 0.5, 0.0);
    a.is_finite() && b.is_finite() && box_in(planes, a.min(b), a.max(b))
}

/// A caixa da entidade (`getEntityBoundingBox`, posição atual, não a interpolada) cruza o frustum. Ela vai
/// alargada 0,5 em X e Z, uma folga a mais que o jogo: a posição aqui é a do servidor, à frente da desenhada.
/// Caixa sem tamanho vira ±2 em volta da posição, como no `Render.shouldRender`; sem números válidos, desenha.
fn in_frustum(planes: &[Vec4; 6], e: &Entity) -> bool {
    let (w, h) = e.size();
    let c = e.pos.as_vec3();
    if !c.is_finite() || !w.is_finite() || !h.is_finite() {
        return true;
    }
    if w == 0.0 && h == 0.0 {
        return box_in(planes, c - Vec3::splat(2.0), c + Vec3::splat(2.0));
    }
    let hw = w / 2.0 + 0.5;
    box_in(planes, Vec3::new(c.x - hw, c.y, c.z - hw), Vec3::new(c.x + hw, c.y + h, c.z + hw))
}

/// `ClippingHelper.isBoxInFrustum`: algum canto da caixa fica do lado de dentro de cada plano.
pub(crate) fn box_in(planes: &[Vec4; 6], min: Vec3, max: Vec3) -> bool {
    planes.iter().all(|p| {
        let v = Vec3::new(
            if p.x >= 0.0 { max.x } else { min.x },
            if p.y >= 0.0 { max.y } else { min.y },
            if p.z >= 0.0 { max.z } else { min.z },
        );
        p.truncate().dot(v) + p.w >= 0.0
    })
}

/// Cor das caixas dos mobs ainda sem modelo próprio.
fn mob_color(id: u8) -> [f32; 3] {
    match id {
        50 => [0.35, 0.75, 0.3],
        52 | 59 => [0.25, 0.2, 0.2],
        55 => [0.45, 0.8, 0.4],
        56 => [0.95, 0.95, 0.95],
        58 => [0.1, 0.05, 0.12],
        60 | 67 => [0.55, 0.55, 0.6],
        61 | 62 => [0.95, 0.6, 0.15],
        63 | 64 => [0.15, 0.15, 0.18],
        65 => [0.3, 0.25, 0.2],
        66 => [0.35, 0.25, 0.4],
        68 => [0.4, 0.6, 0.55],
        90 => [0.95, 0.65, 0.65],
        91 => [0.9, 0.9, 0.88],
        92 | 96 => [0.4, 0.28, 0.2],
        93 => [0.97, 0.97, 0.97],
        94 => [0.2, 0.3, 0.45],
        95 => [0.85, 0.85, 0.82],
        97 => [0.95, 0.97, 1.0],
        98 => [0.9, 0.75, 0.35],
        99 => [0.75, 0.72, 0.68],
        100 => [0.55, 0.4, 0.25],
        101 => [0.65, 0.55, 0.45],
        _ => [0.7, 0.7, 0.7],
    }
}

#[allow(clippy::too_many_arguments)]
/// Peça que um biped veste ou segura: id, dano, cor do couro (`display.color`) e o arco/bloqueio.
#[derive(Clone, Copy, Debug)]
pub struct Worn {
    pub id: i16,
    pub damage: i16,
    /// Modelo trocado (`first_person::entity_override`), só no item da mão.
    pub model: Option<&'static str>,
    pub color: Option<u32>,
    /// Variante de ícone (`tile_entities::entity_variant`) se o item é `builtin/entity` (baú, cabeça, estandarte).
    pub entity: Option<u32>,
}

impl Worn {
    pub(crate) fn from_slot(s: &Slot) -> Worn {
        let tag = s.nbt.as_ref().and_then(|raw| {
            let mut r = mc_protocol::Reader::new(raw);
            mc_protocol::nbt::read_root(&mut r).ok()?
        });
        let color = tag.as_ref().and_then(|n| match n.get("display")?.get("color")? {
            mc_protocol::nbt::Nbt::Int(c) => Some(*c as u32 & 0xFFFFFF),
            _ => None,
        });
        let entity = crate::tile_entities::entity_item_of(s.id, s.damage, tag.as_ref()).map(crate::tile_entities::entity_variant);
        Worn { id: s.id, damage: s.damage, model: None, color, entity }
    }

    /// O item da mão no `LayerHeldItem`: com o anzol fora (`fishEntity`) o jogador desenha uma vara lançada no
    /// lugar do que segura (`new ItemStack(Items.fishing_rod, 0)`); senão o próprio item com o modelo trocado
    /// (`renderItemModelForEntity`). `use_ticks` são os ticks de uso do arco.
    pub fn in_hand(self, fishing: bool, use_ticks: Option<i32>) -> Worn {
        if fishing {
            return Worn { id: FISHING_ROD, damage: 0, model: crate::first_person::entity_override(FISHING_ROD, true, None), color: None, entity: None };
        }
        Worn { model: crate::first_person::entity_override(self.id, false, use_ticks), ..self }
    }
}

/// `Items.fishing_rod`.
pub const FISHING_ROD: i16 = 346;

/// `LayerCustomHead`: o capacete que não é armadura — bloco (`ItemBlock`, `TransformType.HEAD`) ou cabeça
/// (`Items.skull`, `renderSkull` virado 180°) — preso no `postRender` da cabeça do modelo.
#[allow(clippy::too_many_arguments)]
fn custom_head(
    head: &crate::models::Part,
    mat: &Mat4,
    w: Worn,
    anim: &Anim,
    villager: bool,
    light: [u8; 4],
    lights: [Vec3; 2],
    items: &mut crate::first_person::ItemModels,
    table: &mc_world::blocks::BlockTable,
    textures: &mut Textures,
    r: &mut Renderer,
    jar: &mut Jar,
    out: &mut HashMap<Tex, Geometry>,
) {
    let mut m = *mat;
    if anim.sneak && !anim.legacy_sneak {
        m *= Mat4::from_translation(Vec3::new(0.0, 0.2, 0.0));
    }
    if !villager && anim.child {
        m *= Mat4::from_scale(Vec3::splat(1.4 / 2.0)) * Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
    }
    m = head.matrix(&m);
    if villager {
        m *= Mat4::from_translation(Vec3::new(0.0, 0.1875, 0.0));
    }
    if (0..256).contains(&w.id) {
        let Some(model) = items.get(w.id, w.damage, jar, table, r) else { return };
        m *= Mat4::from_translation(Vec3::new(0.0, -0.25, 0.0)) * Mat4::from_rotation_y(std::f32::consts::PI) * Mat4::from_scale(Vec3::new(0.625, -0.625, -0.625));
        // ItemRenderer.renderItem(..., HEAD): 2x nos 3D, display.head e o 0,5 / -0,5 do RenderItem.renderItem.
        if model.gui3d {
            m *= Mat4::from_scale(Vec3::splat(2.0));
        }
        if let Some(d) = model.display_head {
            m *= d.matrix();
        }
        let m = m * Mat4::from_scale(Vec3::splat(0.5)) * Mat4::from_translation(Vec3::splat(-0.5));
        model.emit_raw(m, &lights, light, out.entry(model.tex).or_default());
    } else if w.id == 397 {
        let Some(item) = w.entity.and_then(crate::tile_entities::entity_from_variant) else { return };
        let crate::tile_entities::EntityItem::Skull { skull_type, .. } = &item else { return };
        let Some(tex) = crate::tile_entities::item_texture(&item, textures, r, jar) else { return };
        m *= Mat4::from_scale(Vec3::new(1.1875, -1.1875, -1.1875));
        if villager {
            m *= Mat4::from_translation(Vec3::new(0.0, 0.0625, 0.0));
        }
        // renderSkull(-0,5, 0, -0,5, UP, 180, ...): translate(x + 0,5, y, z + 0,5) e scale(-1, -1, 1).
        m *= Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0));
        let mut sink = Sink { geo: out.entry(Tex::Custom(tex)).or_default(), tex: (64.0, 64.0), tint: [1.0; 3], alpha: 255, light, lights };
        crate::tile_entities::SkullModel::new(matches!(skull_type, 2 | 3)).emit(&mut sink, &m, 180.0);
    }
}

/// `LayerBipedArmor` (capacete, peito, calça, botas), `LayerCustomHead` e `LayerHeldItem` sobre o modelo já posado.
/// `armor[i]`: 0 botas .. 3 capacete, como `getCurrentArmor`.
#[allow(clippy::too_many_arguments)]
pub fn biped_layers(
    model: &Biped,
    slim: bool,
    anim: &Anim,
    mat: &Mat4,
    held: Option<Worn>,
    armor: [Option<Worn>; 4],
    light: [u8; 4],
    tint: [f32; 3],
    lights: [Vec3; 2],
    villager: bool,
    repose: Option<&dyn Fn(&mut Biped)>,
    items: &mut crate::first_person::ItemModels,
    table: &mc_world::blocks::BlockTable,
    textures: &mut Textures,
    r: &mut Renderer,
    jar: &mut Jar,
    out: &mut HashMap<Tex, Geometry>,
) {
    use crate::item_use::{ARMOR, LEATHER_DEFAULT_COLOR};
    // doRenderLayer: capacete (4), peito (3), calça (2), botas (1).
    for slot in (1..=4).rev() {
        let Some(w) = armor[slot - 1] else { continue };
        let Some(&(_, material, kind)) = ARMOR.iter().find(|a| a.0 == w.id) else { continue };
        let layer = if kind == 2 { 2 } else { 1 };
        let mut m = Biped::armor(kind);
        m.pose(anim);
        // ModelArmorStandArmor: no suporte de armadura os ângulos vêm do metadado.
        if let Some(f) = repose {
            f(&mut m);
        }
        let mut draw = |path: String, color: u32| {
            let Some(tex) = textures.jar(r, jar, &path) else { return };
            let c = |sh: u32| ((color >> sh) & 0xFF) as f32 / 255.0;
            let mut sink = Sink { geo: out.entry(Tex::Custom(tex)).or_default(), tex: (64.0, 32.0), tint: [tint[0] * c(16), tint[1] * c(8), tint[2] * c(0)], alpha: 255, light, lights };
            m.emit(&mut sink, mat, anim);
        };
        if material == "leather" {
            // ItemArmor.getColor: a cor tinge a base; o overlay vai sem tinta.
            draw(format!("models/armor/{material}_layer_{layer}"), w.color.unwrap_or(LEATHER_DEFAULT_COLOR));
            draw(format!("models/armor/{material}_layer_{layer}_overlay"), 0xFFFFFF);
        } else {
            draw(format!("models/armor/{material}_layer_{layer}"), 0xFFFFFF);
        }
    }
    if let Some(w) = armor[3] {
        custom_head(&model.head, mat, w, anim, villager, light, lights, items, table, textures, r, jar, out);
    }
    let Some(w) = held else { return };
    let Some(item) = items.get_for(w.id, w.damage, w.model, jar, table, r) else { return };
    // postRenderArm: no braço fino o ponto de giro vai 1 px para fora.
    let mut arm = model.right_arm.clone();
    if slim {
        arm.pivot.x += 1.0;
    }
    let mut m = arm.matrix(mat) * Mat4::from_translation(Vec3::new(-0.0625, 0.4375, 0.0625));
    if w.id < 256 && crate::block_physics::RENDER_TYPE_2.contains(&(w.id as u16)) {
        m = m * Mat4::from_translation(Vec3::new(0.0, 0.1875, -0.3125)) * crate::camera::rot(20.0, 1.0, 0.0, 0.0) * crate::camera::rot(45.0, 0.0, 1.0, 0.0) * Mat4::from_scale(Vec3::new(-0.375, -0.375, 0.375));
    }
    if anim.sneak && !anim.legacy_sneak {
        m *= Mat4::from_translation(Vec3::new(0.0, 0.203125, 0.0));
    }
    if item.entity {
        // `renderByItem`: o tile entity do item, com a textura do NBT (estandarte, dono da cabeça).
        let Some(ent) = w.entity.and_then(crate::tile_entities::entity_from_variant) else { return };
        let Some(tex) = crate::tile_entities::item_texture(&ent, textures, r, jar) else { return };
        item.emit_entity(&ent, m, true, &lights, light, out.entry(Tex::Custom(tex)).or_default());
        return;
    }
    if anim.legacy_items && !item.gui3d {
        item.emit_raw(m * crate::first_person::terceira_17(w.id, anim.held_right == 3), &lights, light, out.entry(item.tex).or_default());
        return;
    }
    item.emit(m, true, &lights, light, out.entry(item.tex).or_default());
}

/// O que o `LayerCape` lê do jogador, já no tempo parcial.
pub struct Cape {
    /// `chasingPos - pos` interpolados (`Cape::chase`).
    pub chase: DVec3,
    /// `renderYawOffset` interpolado (`prev + (atual - prev) * partialTicks`).
    pub body: f32,
    /// `cameraYaw` interpolado.
    pub camera_yaw: f32,
    /// `distanceWalkedModified` interpolado (o `EntityOtherPlayerMP` nunca anda o seu: fica 0).
    pub walked: f32,
    /// `isSneaking()`.
    pub sneak: bool,
}

impl Cape {
    /// `LayerCape.doRenderLayer`, d0/d1/d2: `prevChasingPos + (chasingPos - prevChasingPos) * pt - (prevPos +
    /// (pos - prevPos) * pt)`, em double e nessa ordem de contas (o `lerp` do glam arredonda de outro jeito).
    pub fn chase(prev_chasing: DVec3, chasing: DVec3, prev: DVec3, pos: DVec3, partial: f32) -> DVec3 {
        let t = partial as f64;
        (prev_chasing + (chasing - prev_chasing) * t) - (prev + (pos - prev) * t)
    }

    /// A capa do próprio jogador (`EntityPlayerSP`) no tempo parcial `t`.
    pub fn of(p: &Player, t: f32) -> Self {
        Self {
            chase: Self::chase(p.prev_chasing, p.chasing, p.prev, p.pos, t),
            body: p.prev_render_yaw_offset + (p.render_yaw_offset - p.prev_render_yaw_offset) * t,
            camera_yaw: p.prev_camera_yaw + (p.camera_yaw - p.prev_camera_yaw) * t,
            walked: p.prev_distance_walked + (p.distance_walked - p.prev_distance_walked) * t,
            sneak: p.sneaking,
        }
    }
}

/// `ModelPlayer.bipedCape`: `addBox(-5, 0, -1, 10, 16, 1)` com textura de 64x32; o ponto de giro (`rotationPointY`
/// 0, ou 2 agachado pelo `setRotationAngles`) entra como translação em `emit_cape`, então a caixa é montada uma vez.
fn cape_part() -> &'static crate::models::Part {
    static PART: std::sync::OnceLock<crate::models::Part> = std::sync::OnceLock::new();
    PART.get_or_init(|| crate::models::Part::new([0.0; 3]).cube((0, 0), [-5.0, 0.0, -1.0], [10, 16, 1], 0.0, false))
}

/// `LayerCape.doRenderLayer` (1.8.9): os giros da capa em graus, na ordem em que o GL os aplica, `[x, z, y]`
/// (depois deles vem o giro fixo de 180 em Y). Transcrito do bytecode do jogo:
/// - `f = renderYawOffset`; `d3 = (double) MathHelper.sin(f * (float) Math.PI / 180)`, `d4 = (double) -MathHelper.cos(...)`
///   (seno de tabela, `crate::mth`);
/// - `f1 = clamp_float((float) d1 * 10, -6, 32)`: só o atraso vertical tem limite;
/// - `f2 = (float) (d0 * d3 + d2 * d4) * 100`, só o `if (f2 < 0) f2 = 0` (o 1.8.9 não tem teto: voando rápido a
///   capa passa da horizontal); `f3 = (float) (d0 * d4 - d2 * d3) * 100`;
/// - `f1 += MathHelper.sin(distanceWalkedModified * 6) * 32 * cameraYaw`; agachado `f1 += 25`;
/// - `rotate(6 + f2 / 2 + f1, 1, 0, 0)`, `rotate(f3 / 2, 0, 0, 1)`, `rotate(-f3 / 2, 0, 1, 0)`.
pub fn cape_angles(c: &Cape) -> [f32; 3] {
    let (d0, d1, d2) = (c.chase.x, c.chase.y, c.chase.z);
    let a = c.body * 3.1415927 / 180.0;
    let d3 = crate::mth::sin(a) as f64;
    let d4 = -crate::mth::cos(a) as f64;
    let mut f1 = (d1 as f32 * 10.0).clamp(-6.0, 32.0);
    let mut f2 = (d0 * d3 + d2 * d4) as f32 * 100.0;
    let f3 = (d0 * d4 - d2 * d3) as f32 * 100.0;
    if f2 < 0.0 {
        f2 = 0.0;
    }
    f1 += crate::mth::sin(c.walked * 6.0) * 32.0 * c.camera_yaw;
    if c.sneak {
        f1 += 25.0;
    }
    [6.0 + f2 / 2.0 + f1, f3 / 2.0, -f3 / 2.0]
}

/// `LayerCape.doRenderLayer` + `ModelPlayer.renderCape`: a capa presa às costas (`translate(0, 0, 0.125)`), girada
/// por `cape_angles` e pelos 180 em Y, com a caixa no ponto de giro do `bipedCape`.
pub fn emit_cape(geo: &mut Geometry, mat: &Mat4, c: &Cape, light: [u8; 4], tint: [f32; 3], lights: [Vec3; 2]) {
    let [x, z, y] = cape_angles(c);
    // ModelPlayer.setRotationAngles: `bipedCape.rotationPointY = 2` agachado, 0 em pé (em pixels de 1/16).
    let pivot_y = if c.sneak { 2.0 } else { 0.0 };
    let m = *mat
        * Mat4::from_translation(Vec3::new(0.0, 0.0, 0.125))
        * Mat4::from_rotation_x(x.to_radians())
        * Mat4::from_rotation_z(z.to_radians())
        * Mat4::from_rotation_y(y.to_radians())
        * Mat4::from_rotation_y(std::f32::consts::PI)
        * Mat4::from_translation(Vec3::new(0.0, pivot_y / 16.0, 0.0));
    let mut sink = Sink { geo, tex: (64.0, 32.0), tint, alpha: 255, light, lights };
    sink.part(cape_part(), &m);
}

/// Os argumentos do `setRotationAngles` e o giro do corpo (`RendererLivingEntity.doRender`) de uma entidade viva da
/// lista; `vehicle` é a montaria (`ridingEntity`), que deixa o modelo sentado (`mainModel.isRiding`).
fn living_anim(e: &Entity, t: f32, vehicle: Option<&Entity>, legado: crate::models::Legado) -> (Anim, f32) {
    let own_body = lerp_rot(e.prev_body_yaw, e.body_yaw, t);
    let head = lerp_rot(e.prev_head_yaw, e.head_yaw, t);
    let (body, head_yaw) = ride_angles(head, own_body, vehicle, t);
    let child = e.child();
    let limb_swing = e.limb_swing - e.limb_amount * (1.0 - t);
    let anim = Anim {
        limb_swing: if child { limb_swing * 3.0 } else { limb_swing },
        limb_amount: (e.prev_limb_amount + (e.limb_amount - e.prev_limb_amount) * t).min(1.0),
        age: e.age as f32 + t,
        head_yaw,
        head_pitch: e.prev_pitch + (e.pitch - e.prev_pitch) * t,
        swing: e.swing_at(t),
        sneak: e.sneaking(),
        legacy_sneak: legado.agachar,
        legacy_items: legado.itens,
        riding: vehicle.is_some(),
        held_right: e.equipment[0].is_some() as i32,
        child,
        ..Default::default()
    };
    (anim, body)
}

#[allow(clippy::too_many_arguments)]
fn draw_model(
    e: &Entity,
    fx: &mut crate::naovivas::Fx,
    pos: Vec3,
    t: f32,
    light: [u8; 4],
    brightness: f32,
    textures: &mut Textures,
    r: &mut Renderer,
    jar: &mut Jar,
    players: &HashMap<Uuid, PlayerInfo>,
    white: u32,
    items: &mut crate::first_person::ItemModels,
    table: &mc_world::blocks::BlockTable,
    lights: [Vec3; 2],
    legado: crate::models::Legado,
    // A montaria (`ridingEntity`), quando existe: pose sentada e o corpo dela.
    vehicle: Option<&Entity>,
    out: &mut HashMap<Tex, Geometry>,
) {
    let hurt = e.hurt_time > 0 || e.death_time > 0;
    // A tinta vermelha do dano é a mistura do shader (`fx::apply_tint`), não um multiplicador.
    let _ = hurt;
    let tint = [1.0; 3];
    let own_body = lerp_rot(e.prev_body_yaw, e.body_yaw, t);
    let (mut anim, body) = living_anim(e, t, vehicle, legado);
    let death = if fx.sem_morte { 0.0 } else { crate::models::death_tilt(e.death_time, t) };
    fn sink_for(out: &mut HashMap<Tex, Geometry>, tex: u32, tint: [f32; 3], light: [u8; 4], lights: [Vec3; 2]) -> Sink<'_> {
        Sink { geo: out.entry(Tex::Custom(tex)).or_default(), tex: (64.0, 64.0), tint, alpha: 255, light, lights }
    }

    match &e.kind {
        Kind::Player { uuid, skin, .. } => {
            let skin = skin.as_ref().or_else(|| players.get(uuid).and_then(|p| p.skin.as_ref()));
            let downloaded = skin.and_then(|s| textures.skin(&s.url).map(|id| (id, s.slim)));
            let (tex, slim) = match downloaded {
                Some(x) => x,
                None => {
                    let (path, slim) = default_skin(*uuid);
                    let Some(id) = textures.jar(r, jar, path) else { return };
                    (id, slim)
                }
            };
            // RenderPlayer.setModelVisibilities: defendendo (3) e arco puxado pelo `getItemInUseCount`.
            let using = e.item_use.filter(|u| u.2 > 0 && e.equipment[0].is_some());
            if let Some((Some(action), _, _)) = using {
                match action {
                    crate::physics::UseAction::Block => anim.held_right = 3,
                    crate::physics::UseAction::Bow => anim.aimed_bow = true,
                    _ => {}
                }
            }
            let mut m = crate::models::PlayerModel::take(slim);
            m.set_skin_parts(e.meta_byte(10) as u8);
            m.pose(&anim);
            if players.get(uuid).is_some_and(|p| p.gamemode == 3) {
                m.head_only();
            }
            let y = if anim.sneak { pos.y - 0.125 } else { pos.y };
            // RenderPlayer.renderLivingAt/rotateCorpse: vivo e dormindo, deitado na cama (o cadáver do Murder).
            let mat = if e.sleep.lying(e.alive()) {
                crate::cama::sleeping_matrix(Vec3::new(pos.x, y, pos.z), &e.sleep, e.sleep.orientation(fx.world), 0.9375)
            } else {
                living_matrix(Vec3::new(pos.x, y, pos.z), body, death, 0.9375)
            };
            if fx.body {
                m.emit(&mut sink_for(out, tex, tint, light, lights), &mat, &anim);
            }
            if !players.get(uuid).is_some_and(|p| p.gamemode == 3) {
                let worn = |i: usize| e.equipment[i].as_ref().map(Worn::from_slot);
                let held = worn(0).map(|w| w.in_hand(e.fishing, e.item_use.map(|u| u.1 - u.2)));
                biped_layers(&m, slim, &anim, &mat, held, [worn(1), worn(2), worn(3), worn(4)], light, tint, lights, false, None, items, table, textures, r, jar, out);
            }
            // LayerCape: com a entrada no tab, visível, com a parte CAPE ligada e a capa baixada.
            let show = players.contains_key(uuid) && !e.invisible() && e.meta_byte(10) & 1 != 0;
            let name = players.get(uuid).map(|p| p.name.as_str());
            let mojang = skin.and_then(|s| s.cape.as_deref());
            if let Some(tex) = show.then(|| textures.cape_by_name(name, mojang)).flatten() {
                let c = Cape {
                    chase: Cape::chase(e.prev_chasing, e.chasing, e.prev, e.pos, t),
                    // LayerCape interpola o renderYawOffset sem o wrap; o EntityLivingBase.onUpdate já deixa os dois a
                    // menos de 180 um do outro. É o da própria entidade, também montada.
                    body: own_body,
                    camera_yaw: e.prev_camera_yaw + (e.camera_yaw - e.prev_camera_yaw) * t,
                    walked: 0.0,
                    sneak: anim.sneak,
                };
                emit_cape(out.entry(Tex::Custom(tex)).or_default(), &mat, &c, light, tint, lights);
            }
        }
        Kind::Mob(id @ (51 | 54 | 57)) => {
            let wither = *id == 51 && e.meta_byte(13) == 1;
            let villager = *id == 54 && e.meta_byte(13) == 1;
            let path = match id {
                51 if wither => "entity/skeleton/wither_skeleton",
                51 => "entity/skeleton/skeleton",
                54 if villager => "entity/zombie/zombie_villager",
                54 => "entity/zombie/zombie",
                _ => "entity/zombie_pigman",
            };
            let Some(tex) = textures.jar(r, jar, path) else { return };
            let mut m = match id {
                51 => Biped::skeleton(),
                _ if villager => Biped::zombie_villager(),
                _ => Biped::zombie(),
            };
            anim.held_right = 0;
            // ModelSkeleton liga o arco armado para o tipo 1.
            anim.aimed_bow = wither;
            m.pose(&anim);
            if *id != 51 {
                m.zombie_arms(&anim);
            }
            let mat = living_matrix(pos, body, death, if wither { 1.2 } else { 1.0 });
            m.emit(&mut sink_for(out, tex, tint, light, lights), &mat, &anim);
            let worn = |i: usize| e.equipment[i].as_ref().map(Worn::from_slot);
            biped_layers(&m, false, &anim, &mat, worn(0), [worn(1), worn(2), worn(3), worn(4)], light, tint, lights, villager, None, items, table, textures, r, jar, out);
        }
        Kind::Mob(120) => {
            let path = match e.meta_int(16) {
                0 => "entity/villager/farmer",
                1 => "entity/villager/librarian",
                2 => "entity/villager/priest",
                3 => "entity/villager/smith",
                4 => "entity/villager/butcher",
                _ => "entity/villager/villager",
            };
            let Some(tex) = textures.jar(r, jar, path) else { return };
            let mut m = Villager::default();
            m.pose(&anim);
            let scale = if anim.child { 0.9375 * 0.5 } else { 0.9375 };
            m.emit(&mut sink_for(out, tex, tint, light, lights), &living_matrix(pos, body, death, scale));
        }
        Kind::Mob(id) => {
            let mut cx = crate::mobs::Ctx { textures, r, jar, out, light, tint, items, table, brightness, lights, body: fx.body };
            if crate::mobs::draw(e, *id, pos, t, &anim, body, death, &mut cx) {
                return;
            }
            let (w, h) = e.size();
            let c = mob_color(*id);
            let mut s = sink_for(out, white, tint, light, lights);
            s.tint = [c[0] * tint[0], c[1] * tint[1], c[2] * tint[2]];
            let mat = Mat4::from_translation(pos) * Mat4::from_rotation_y((-body).to_radians()) * Mat4::from_rotation_z(-death.to_radians());
            s.block_box(&mat, Vec3::new(-w / 2.0, 0.0, -w / 2.0), Vec3::new(w / 2.0, h, w / 2.0));
        }
        Kind::Object { kind, .. } => {
            if matches!(*kind, 78 | 51) {
                let mut cx = crate::mobs::Ctx { textures, r, jar, out, light, tint, items, table, brightness, lights, body: fx.body };
                if crate::mobs::draw_object(e, *kind, pos, t, body, &mut cx) {
                    return;
                }
            }
            let mut cx = crate::naovivas::Cx { cam: fx.cam, world: fx.world, glow: &mut *fx.glow, time: fx.time, cache: &mut *fx.cache, t, light, textures, r, jar, items, table, out };
            if crate::naovivas::draw(e, pos, &mut cx) {
                return;
            }
            let (w, h) = e.size();
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let mut s = sink_for(out, white, tint, light, lights);
            let age = e.age as f32 + t;
            let mat = if *kind == ITEM {
                // RenderEntityItem: sobe e desce e gira devagar.
                let hover = (e.id as u32).wrapping_mul(2654435761) as f32 / u32::MAX as f32 * std::f32::consts::TAU;
                let bob = (age / 10.0 + hover).sin() * 0.1 + 0.1;
                let item = match &e.meta.get(&10) {
                    Some(MetaValue::Slot(Some(s))) => s.id as u32,
                    _ => 0,
                };
                let hue = item.wrapping_mul(2654435761);
                s.tint = [0.55 + (hue & 0xFF) as f32 / 600.0, 0.55 + (hue >> 8 & 0xFF) as f32 / 600.0, 0.55 + (hue >> 16 & 0xFF) as f32 / 600.0];
                Mat4::from_translation(pos + Vec3::new(0.0, bob, 0.0)) * Mat4::from_rotation_y(age / 20.0 + hover)
            } else {
                s.tint = if *kind == ARMOR_STAND { [0.62, 0.47, 0.3] } else { [0.6, 0.6, 0.6] };
                Mat4::from_translation(pos) * Mat4::from_rotation_y((-lerp_rot(e.prev_yaw, e.yaw, t)).to_radians())
            };
            s.block_box(&mat, Vec3::new(-w / 2.0, 0.0, -w / 2.0), Vec3::new(w / 2.0, h, w / 2.0));
        }
    }
}

/// `Render.renderLivingLabel`: texto virado para a câmera, fundo preto a 25%, escala 0.016666668 * 1.6.
/// Usa a fonte do atlas da GUI: escreve no `UiBatch`, copia os quadros para o mundo e desfaz.
/// Parte do rótulo: fundo + texto fraco (0x20FFFFFF) ou só o texto branco.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NameLayer {
    Bg,
    Dim,
    Bright,
}

/// Quadros de um rótulo no espaço do texto, antes da câmera: camada fraca (fundo e texto) e camada clara.
#[derive(Clone, Default)]
pub struct NameQuads {
    bg: Vec<[UiVertex; 4]>,
    dim: Vec<[UiVertex; 4]>,
    bright: Vec<[UiVertex; 4]>,
}

/// Quadros de um nome, guardados por texto. O texto com `§k` sorteia caracteres a cada desenho (o
/// `fontRandom` avança), então esse não é guardado.
fn name_quads<'a>(names: &'a mut HashMap<String, NameQuads>, ui: &mut UiBatch, text: &str, style: u8, st: Option<&crate::lzcfg::NameStyle>, bg: Option<u32>) -> Cow<'a, NameQuads> {
    let build = |ui: &mut UiBatch| NameQuads {
        bg: name_layer(ui, text, NameLayer::Bg, st, bg),
        dim: name_layer(ui, text, NameLayer::Dim, st, bg),
        bright: name_layer(ui, text, NameLayer::Bright, st, bg),
    };
    if text.contains("§k") || text.contains("§K") {
        return Cow::Owned(build(ui));
    }
    if names.len() > 4096 {
        names.clear();
    }
    // O fundo e a sombra ficam nos quadros guardados: entram na chave para a troca no RSHIFT valer na hora. Os nomes
    // no estilo do Minecraft com o fundo dele (o caso comum) ficam só pelo texto, sem montar chave.
    let key = match st {
        _ if (style == 0 || style == LABEL_HOLOGRAM) && bg == Some(crate::lzcfg::LabelBg::VANILLA) => Cow::Borrowed(text),
        Some(s) => Cow::Owned(format!("{style}\0{bg:?}\0{}\0{text}", s.shadow)),
        None => Cow::Owned(format!("{style}\0{bg:?}\0{text}")),
    };
    if !names.contains_key(key.as_ref()) {
        let q = build(ui);
        // Glifo de página unicode ainda fora do atlas: o quadro dele não saiu; guardar perderia a letra.
        if !ui.font.wanted.is_empty() {
            return Cow::Owned(q);
        }
        names.insert(key.to_string(), q);
    }
    Cow::Borrowed(&names[key.as_ref()])
}

/// Estilo dos rótulos de hologramas (armor stands) e outras entidades com nome no visual do Minecraft (o 0 é o dos
/// jogadores): o fundo vem do `mod_labelbg.holograms`.
const LABEL_HOLOGRAM: u8 = 5;

/// Uma camada do rótulo pelo layout do `UiBatch`; o batch volta ao tamanho que tinha.
/// Com o estilo do LzTweaks: a sombra no texto claro; o fundo (ou nenhum) vem em `bg`.
fn name_layer(ui: &mut UiBatch, text: &str, layer: NameLayer, st: Option<&crate::lzcfg::NameStyle>, bg: Option<u32>) -> Vec<[UiVertex; 4]> {
    let (v0, i0) = (ui.vertices.len(), ui.indices.len());
    let half = (ui.text_width(text) as i32 / 2) as f32;
    let dy = if st.is_none() && text == "deadmau5" { -10.0 } else { 0.0 };
    match layer {
        NameLayer::Bg => {
            if let Some(bg) = bg {
                ui.rect(-half - 1.0, -1.0 + dy, 2.0 * half + 2.0, 9.0, bg);
            }
        }
        NameLayer::Dim => {
            ui.text(-half, dy, text, 0x20FFFFFF, false);
        }
        NameLayer::Bright => {
            ui.text(-half, dy, text, 0xFFFFFFFF, st.is_some_and(|s| s.shadow));
        }
    }
    let quads = ui.vertices[v0..].chunks_exact(4).map(|q| [q[0], q[1], q[2], q[3]]).collect();
    ui.vertices.truncate(v0);
    ui.indices.truncate(i0);
    quads
}

/// Põe os quadros de um rótulo no `geo`, virados para a câmera (`renderLivingLabel`).
/// `yaw`/`pitch`: `RenderManager.playerViewY` / `playerViewX` (na visão de frente o yaw ganha 180°).
pub fn name_tag(geo: &mut Geometry, quads: &[[UiVertex; 4]], at: Vec3, yaw: f32, pitch: f32, scale: f32) {
    let s = 0.016666668 * 1.6 * scale;
    let m = Mat4::from_translation(at)
        * Mat4::from_rotation_y((-yaw).to_radians())
        * Mat4::from_rotation_x(pitch.to_radians())
        * Mat4::from_scale(Vec3::new(-s, -s, s));
    for q in quads {
        let v = |i: usize| Vertex {
            pos: m.transform_point3(Vec3::new(q[i].pos[0], q[i].pos[1], 0.0)).to_array(),
            uv: q[i].uv,
            color: q[i].color,
            light: FULL_LIGHT,
        };
        geo.quad([v(0), v(1), v(2), v(3)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_entity() -> Entity {
        Entity::new(1, Kind::Player { uuid: Uuid(2), name: "Steve".into(), skin: None }, [0, 64 * 32, 0], 0.0, 0.0)
    }

    /// `EntityPlayer.isInvisibleToPlayer` / `Entity.isInvisibleToPlayer` com o jogador local.
    #[test]
    fn skin_propria_vem_da_entrada_do_uuid_do_login() {
        let skin = |url: &str| Some(crate::skins::SkinRef { url: url.into(), slim: false, cape: None });
        let info = |name: &str, s: Option<crate::skins::SkinRef>| PlayerInfo { name: name.into(), display_name: None, ping: 0, gamemode: 0, skin: s, properties: Vec::new() };
        let (eu, outro) = (Uuid(0xA), Uuid(0xB));
        let mut e = Entities::default();
        e.login = Some(eu);
        // Outra entrada com o meu nome (NPC, nick) não conta: vale a do UUID do login.
        e.players.insert(outro, info("Lohan", skin("http://textures.minecraft.net/texture/npc")));
        e.players.insert(eu, info("Apelido", skin("http://textures.minecraft.net/texture/antiga")));
        assert_eq!(e.own_skin_ref("Lohan", None).0, skin("http://textures.minecraft.net/texture/antiga"));
        // /skin: o plugin tira e põe a entrada com a textura nova; muda na hora.
        e.player_list(PlayerListAction::Remove { uuid: eu });
        e.player_list(PlayerListAction::Add { uuid: eu, name: "Apelido".into(), properties: Vec::new(), gamemode: 0, ping: 0, display_name: None });
        e.players.get_mut(&eu).unwrap().skin = skin("http://textures.minecraft.net/texture/nova");
        assert_eq!(e.own_skin_ref("Lohan", None).0, skin("http://textures.minecraft.net/texture/nova"));
        // Fora da lista (plugin de tab): fica a última vista.
        e.players.remove(&eu);
        assert_eq!(e.own_skin_ref("Lohan", None), (skin("http://textures.minecraft.net/texture/nova"), eu));
        // Entrada sem textura e UUID que não é o da conta (servidor offline): skin padrão, não a da conta.
        e.players.insert(eu, info("Apelido", None));
        assert_eq!(e.own_skin_ref("Lohan", Some("00000000000000000000000000000fff")), (None, eu));
        // Conexão nova: nada do servidor anterior.
        e.new_connection();
        assert_eq!(e.own_skin_ref("Lohan", None), (None, Uuid(0)));
    }

    #[test]
    fn invisivel_para_o_jogador_local_como_no_vanilla() {
        let mut steve = player_entity();
        let mut board = NameBoard::default();
        assert!(!board.invisible_to_viewer(&steve, false), "visível é visível");
        steve.meta.insert(0, MetaValue::Byte(0x20));
        assert!(board.invisible_to_viewer(&steve, false), "invisível sem time some");
        assert!(!board.invisible_to_viewer(&steve, true), "o espectador vê todo invisível");
        board.player_team.insert("Steve".into(), "spec".into());
        board.own_team = Some("spec".into());
        assert!(board.invisible_to_viewer(&steve, false), "mesmo time sem seeFriendlyInvisibles some");
        board.see_invisible.insert("spec".into());
        assert!(!board.invisible_to_viewer(&steve, false), "mesmo time com seeFriendlyInvisibles aparece");
        board.own_team = Some("vermelho".into());
        assert!(board.invisible_to_viewer(&steve, false), "outro time some, mesmo com o dele vendo os seus");
        board.own_team = None;
        assert!(board.invisible_to_viewer(&steve, false), "sem time próprio some");
        let mut mob = Entity::new(2, Kind::Mob(54), [0, 0, 0], 0.0, 0.0);
        mob.meta.insert(0, MetaValue::Byte(0x20));
        board.own_team = Some("spec".into());
        assert!(board.invisible_to_viewer(&mob, false), "bicho invisível só o espectador vê");
        assert!(!board.invisible_to_viewer(&mob, true));
    }

    #[test]
    fn nome_proprio_refeito_quando_o_estilo_muda() {
        let mut ui = UiBatch::new(mc_render::ui::Font::fixed_width(6));
        let mut names = HashMap::new();
        let a = crate::lzcfg::NameStyle { scale: 1.0, fixed: false, bg: Some(0x4000_0000), shadow: false, through: true };
        let b = crate::lzcfg::NameStyle { bg: Some(0xC0FF_0000), shadow: true, ..a };
        let bg = |q: &NameQuads| q.bg[0][0].color;
        let qa = name_quads(&mut names, &mut ui, "Lohan", 2, Some(&a), a.bg).into_owned();
        let qb = name_quads(&mut names, &mut ui, "Lohan", 2, Some(&b), b.bg).into_owned();
        assert_ne!(bg(&qa), bg(&qb));
        // Sombra: o texto claro ganha a cópia escura.
        assert!(qb.bright.len() > qa.bright.len());
        let none = crate::lzcfg::NameStyle { bg: None, ..a };
        assert!(name_quads(&mut names, &mut ui, "Lohan", 2, Some(&none), none.bg).bg.is_empty());
    }

    /// `mod_labelbg`: desligado é o fundo do Minecraft (0x40000000) para todos; ligado, jogadores e hologramas têm
    /// fundo e opacidade próprios, e a troca vale na hora (o cache não devolve o fundo velho).
    #[test]
    fn fundo_dos_nomes_separado_para_jogadores_e_hologramas() {
        use crate::lzcfg::{LabelBg, LzConfig};
        let mut ui = UiBatch::new(mc_render::ui::Font::fixed_width(6));
        let mut names = HashMap::new();
        let color = |q: &NameQuads| q.bg.first().map(|v| v[0].color);
        let off = LabelBg::from(&LzConfig::parse("mod_labelbg {\n B:enabled=false\n B:players=false\n}\n"));
        assert_eq!(off, LabelBg::default());
        assert_eq!(off.of(true), Some(LabelBg::VANILLA));
        assert_eq!(off.of(false), Some(LabelBg::VANILLA));
        let vanilla = name_quads(&mut names, &mut ui, "Loja", LABEL_HOLOGRAM, None, off.holograms).into_owned();
        assert_eq!(color(&vanilla), Some([0, 0, 0, 0x40]));
        let cfg = "mod_labelbg {\n B:enabled=true\n B:players=true\n I:playersOpacity=60\n B:holograms=false\n}\n";
        let on = LabelBg::from(&LzConfig::parse(cfg));
        assert!(on.on && !off.on);
        assert_eq!(on.players, Some(0x9900_0000));
        assert_eq!(on.holograms, None);
        // Mesmo texto, outro fundo: quadros novos.
        assert!(name_quads(&mut names, &mut ui, "Loja", LABEL_HOLOGRAM, None, on.holograms).bg.is_empty());
        assert_eq!(color(&name_quads(&mut names, &mut ui, "Steve", 0, None, on.players)), Some([0, 0, 0, 0x99]));
        // Opacidade 0 some com o fundo; valores fora do intervalo ficam presos em 0..100%.
        let zero = LabelBg::from(&LzConfig::parse("mod_labelbg {\n B:enabled=true\n I:playersOpacity=0\n I:hologramsOpacity=250\n}\n"));
        assert_eq!(zero.players, None);
        assert_eq!(zero.holograms, Some(0xFF00_0000));
    }

    #[test]
    fn interpolation_reaches_target_in_three_ticks() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnMob { id: 5, kind: 54, x: 0, y: 0, z: 0, yaw: 0, pitch: 0, head_yaw: 0, vel: (0, 0, 0), meta: vec![] }, &mut me);
        // Anda 3 blocos em x (96/32) e gira 90°.
        ents.handle(EntityPacket::Teleport { id: 5, x: 96, y: 0, z: 0, yaw: 64, pitch: 0, on_ground: true }, &mut me);
        let xs: Vec<f64> = (0..4)
            .map(|_| {
                ents.tick();
                ents.list[&5].pos.x
            })
            .collect();
        // 1/3 do resto, depois 1/2, depois tudo: 1, 2, 3 e para.
        assert!((xs[0] - 1.0).abs() < 1e-9 && (xs[1] - 2.0).abs() < 1e-9 && (xs[2] - 3.0).abs() < 1e-9 && xs[3] == 3.0, "{xs:?}");
        let e = &ents.list[&5];
        assert!((e.yaw - 90.0).abs() < 1e-4);
        assert_eq!(e.increments, 0);
        assert_eq!(e.prev.x, 3.0);
    }

    #[test]
    fn som_de_dano_igual_ao_java() {
        let p = player_entity();
        assert_eq!(hurt_sound(&p), Some(("game.player.hurt".to_string(), 1.0)));
        let mut slime = Entity::new(2, Kind::Mob(55), [0; 3], 0.0, 0.0);
        slime.meta.insert(16, MetaValue::Byte(4));
        assert_eq!(hurt_sound(&slime), Some(("mob.slime.big".to_string(), 1.6)));
        let mut quiet = player_entity();
        quiet.meta.insert(4, MetaValue::Byte(1));
        assert_eq!(hurt_sound(&quiet), None);
        assert_eq!(hurt_sound(&Entity::new(3, Kind::Mob(94), [0; 3], 0.0, 0.0)), None);
    }

    #[test]
    fn raio_some_no_tick_do_jogo() {
        // O jogo usa o `tick_in`: o raio que terminou os clarões (setDead) tem de sair da lista.
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnGlobal { id: 42, kind: 1, x: 0, y: 64 * 32, z: 0 }, &mut me);
        assert!(ents.list.contains_key(&42));
        let world = World::default();
        for _ in 0..60 {
            ents.tick_in(&world);
        }
        assert!(!ents.list.contains_key(&42));
    }

    /// Coluna (0, 0) carregada com chão de pedra em y = 63 e a cabeceira de uma cama em (2, 64, 2).
    fn bed_world(f: Option<crate::cama::Facing>) -> World {
        let mut w = World::new(true);
        w.load(mc_world::ChunkData { x: 0, z: 0, full: true, mask: 0, sections: Vec::new(), biomes: None });
        for x in 0..16 {
            for z in 0..16 {
                w.set_block(x, 63, z, 1 << 4);
            }
        }
        if let Some(f) = f {
            w.set_block(2, 64, 2, crate::cama::BED << 4 | f.meta() | 8);
        }
        w
    }

    #[test]
    fn s0a_deita_outro_jogador_e_animacao_2_levanta() {
        use crate::cama::Facing;
        let table = mc_world::blocks::BlockTable::new();
        for f in [Facing::South, Facing::West, Facing::North, Facing::East] {
            let w = bed_world(Some(f));
            let mut ents = Entities::default();
            let mut me = Player::default();
            ents.handle(EntityPacket::SpawnPlayer { id: 9, uuid: Uuid(3), x: 2 * 32 + 16, y: 64 * 32, z: 2 * 32 + 16, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
            ents.use_bed(9, (2, 64, 2), &w);
            let e = &ents.list[&9];
            assert!(e.sleep.lying(e.alive()), "{f:?}");
            assert_eq!(e.size(), crate::cama::SMALL_PLAYER_SIZE);
            assert_eq!(e.eye_height(), crate::cama::SLEEP_EYE_HEIGHT);
            assert_eq!(e.pos.y, 64.6875);
            assert_eq!(e.sleep.orientation(&w), f.degrees());
            // Movimento não levanta (no 1.8.9 só a animação 2 do servidor tira outro jogador da cama).
            ents.handle(EntityPacket::Move { id: 9, dx: 32, dy: 0, dz: 0, rot: None, on_ground: true }, &mut me);
            for _ in 0..5 {
                ents.tick_in(&w);
            }
            assert!(ents.list[&9].sleep.sleeping, "{f:?}");
            // S0B 2: wakeUpPlayer.
            ents.wake(9, &w, &table);
            let e = &ents.list[&9];
            assert!(!e.sleep.sleeping && !e.sleep.lying(true));
            assert_eq!(e.size(), (0.6, 1.8));
            assert_eq!(e.eye_height(), 1.62);
            assert_eq!(e.pos.y, (64.0f32 + 0.1) as f64);
        }
    }

    #[test]
    fn s0a_sem_cama_e_em_quem_nao_e_jogador() {
        let w = bed_world(None);
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnPlayer { id: 9, uuid: Uuid(3), x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        ents.use_bed(9, (2, 64, 2), &w);
        let e = &ents.list[&9];
        assert!(e.sleep.lying(true));
        assert_eq!(e.pos, DVec3::new(2.5, 64.6875, 2.5));
        assert_eq!(e.sleep.orientation(&w), 0.0);
        // Um mob com o mesmo S0A: o cast para EntityPlayer falha e nada muda.
        ents.list.insert(10, Entity::new(10, Kind::Mob(54), [0, 64 * 32, 0], 0.0, 0.0));
        ents.use_bed(10, (2, 64, 2), &w);
        assert!(!ents.list[&10].sleep.sleeping);
        assert_eq!(ents.list[&10].size(), (0.6, 1.95));
        // Id que não existe: nada.
        ents.use_bed(99, (2, 64, 2), &w);
        ents.wake(99, &w, &mc_world::blocks::BlockTable::new());
        // Quem monta desmonta (trySleep: mountEntity(null)).
        ents.list.insert(11, Entity::new(11, Kind::Mob(100), [0, 64 * 32, 0], 0.0, 0.0));
        ents.handle(EntityPacket::Attach { entity: 9, vehicle: 11, leash: false }, &mut me);
        assert_eq!((ents.list[&11].ridden_by, ents.list[&9].riding), (Some(9), Some(11)));
        ents.use_bed(9, (2, 64, 2), &w);
        assert_eq!((ents.list[&11].ridden_by, ents.list[&9].riding), (None, None));
    }

    #[test]
    fn morto_nao_deita_e_tomba_como_o_java() {
        let w = bed_world(Some(crate::cama::Facing::North));
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnPlayer { id: 9, uuid: Uuid(3), x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        ents.use_bed(9, (2, 64, 2), &w);
        // RenderPlayer: deitado só com isEntityAlive.
        ents.handle(EntityPacket::Status { id: 9, status: 3 }, &mut me);
        let e = &ents.list[&9];
        assert!(!e.alive() && !e.sleep.lying(e.alive()));
        // rotateCorpse: sqrt((deathTime + partial - 1) / 20 * 1.6), no máximo 1, vezes 90.
        use crate::models::death_tilt;
        assert_eq!(death_tilt(0, 0.5), 0.0);
        assert_eq!(death_tilt(1, 0.0), 0.0);
        assert!((death_tilt(5, 0.5) - 0.36f32.sqrt() * 90.0).abs() < 1e-4);
        assert_eq!(death_tilt(13, 0.5), 90.0);
        let mut seen = 0;
        for tick in 1..=DEATH_REMOVE_TICK {
            ents.tick_in(&w);
            if tick < DEATH_REMOVE_TICK {
                assert_eq!(ents.list[&9].death_time, tick, "tick {tick}");
                assert!(ents.died.is_empty());
            } else {
                // deathTime == 20: setDead no cliente, com as partículas.
                assert!(!ents.list.contains_key(&9));
                assert_eq!(ents.died.len(), 1);
                seen += 1;
            }
        }
        assert_eq!(seen, 1);
        ents.tick_in(&w);
        assert!(ents.died.is_empty());
        // Vida 0 pelo metadado também conta (getHealth <= 0).
        ents.handle(EntityPacket::SpawnPlayer { id: 12, uuid: Uuid(4), x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![(6, MetaValue::Float(0.0))] }, &mut me);
        for _ in 0..DEATH_REMOVE_TICK {
            ents.tick_in(&w);
        }
        assert!(!ents.list.contains_key(&12));
    }

    #[test]
    fn morte_dragao_revive_caixa_e_montaria() {
        let w = bed_world(None);
        let mut ents = Entities::default();
        let mut me = Player::default();
        // EntityDragon: outro onDeathUpdate, não some no cliente aos 20 ticks.
        ents.list.insert(1, Entity::new(1, Kind::Mob(DRAGON), [0, 64 * 32, 0], 0.0, 0.0));
        ents.handle(EntityPacket::Status { id: 1, status: 3 }, &mut me);
        // Jogador: status 3 = onDeath, setSize(0.2F, 0.2F); a vida de volta pelo metadado revive.
        ents.handle(EntityPacket::SpawnPlayer { id: 2, uuid: Uuid(5), x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        ents.handle(EntityPacket::Status { id: 2, status: 3 }, &mut me);
        assert_eq!(ents.list[&2].size(), crate::cama::SMALL_PLAYER_SIZE);
        // Um cavalo montado pelo jogador 3, que morre andando (interpolação em curso).
        ents.handle(EntityPacket::SpawnPlayer { id: 3, uuid: Uuid(6), x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        let mut horse = Entity::new(4, Kind::Mob(100), [0, 64 * 32, 0], 0.0, 0.0);
        horse.ridden_by = Some(3);
        ents.list.insert(4, horse);
        ents.handle(EntityPacket::Status { id: 3, status: 3 }, &mut me);
        for _ in 0..5 {
            ents.tick_in(&w);
        }
        ents.handle(EntityPacket::Metadata { id: 2, meta: vec![(6, MetaValue::Float(20.0))] }, &mut me);
        assert!(ents.list[&2].alive());
        let parado = ents.list[&2].death_time;
        for tick in 6..DEATH_REMOVE_TICK {
            if tick == DEATH_REMOVE_TICK - 1 {
                ents.handle(EntityPacket::Teleport { id: 3, x: 10 * 32, y: 64 * 32, z: 0, yaw: 0, pitch: 0, on_ground: true }, &mut me);
            }
            ents.tick_in(&w);
        }
        let antes = ents.list[&3].pos;
        ents.tick_in(&w);
        assert!(ents.list.contains_key(&1), "o dragão espera o destroy");
        assert!(ents.list.contains_key(&2) && ents.list[&2].death_time == parado, "revivido: o deathTime para");
        assert!(!ents.list.contains_key(&3));
        // A partícula sai da posição de antes do passo de interpolação deste tick.
        assert_eq!(ents.died.len(), 1);
        let (id, pos, w0, h0) = ents.died[0];
        assert_eq!((id, pos, (w0, h0)), (3, antes, crate::cama::SMALL_PLAYER_SIZE));
        assert_eq!(ents.list[&4].ridden_by, None);
    }

    #[test]
    fn olhos_do_jogador_como_o_java() {
        let mut e = player_entity();
        assert_eq!(e.eye_height(), 1.62);
        e.meta.insert(0, MetaValue::Byte(0x02));
        assert_eq!(e.eye_height(), 1.62 - 0.08);
        e.sleep.sleeping = true;
        assert_eq!(e.eye_height(), 0.2 - 0.08);
    }

    #[test]
    fn gatilho_de_teste_do_cadaver() {
        let mut w = bed_world(None);
        let mut ents = Entities::default();
        ents.spawn_test_cadaver("s,x,mush,morte:7,pe", &mut w);
        let by_name = |n: usize| &ents.list[&(-300 - n as i32)];
        assert!(by_name(0).sleep.lying(true) && by_name(1).sleep.lying(true) && by_name(2).sleep.lying(true));
        assert!(!by_name(4).sleep.sleeping);
        // mush: a cama escondida dá o giro; o corpo foi levado ao chão.
        assert_eq!(by_name(2).sleep.orientation(&w), 90.0);
        assert_eq!(by_name(2).pos.y, 64.0);
        for _ in 0..30 {
            ents.tick_in(&w);
        }
        assert_eq!(ents.list[&-303].death_time, 7);
    }

    #[test]
    fn relative_moves_accumulate_fixed_point() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnPlayer { id: 9, uuid: Uuid(3), x: 32, y: 0, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        for _ in 0..4 {
            ents.handle(EntityPacket::Move { id: 9, dx: 8, dy: 0, dz: -16, rot: None, on_ground: true }, &mut me);
        }
        let e = &ents.list[&9];
        assert_eq!(e.server, [64, 0, -64]);
        assert_eq!(e.target, DVec3::new(2.0, 0.0, -2.0));
        // Teleporte para menos de 1/32 de distância não mexe na posição.
        ents.handle(EntityPacket::Teleport { id: 9, x: 32, y: 0, z: 0, yaw: -64, pitch: 0, on_ground: true }, &mut me);
        let e = &ents.list[&9];
        assert_eq!(e.target, DVec3::new(1.0, 0.0, 0.0));
        assert_eq!(e.target_yaw, -90.0);
    }

    #[test]
    fn yaw_interpolates_the_short_way() {
        let mut e = player_entity();
        e.yaw = 170.0;
        e.set_target(e.pos, -170.0, 0.0);
        e.tick();
        // 20° pelo lado curto, um terço por tick.
        assert!((e.yaw - (170.0 + 20.0 / 3.0)).abs() < 1e-3, "{}", e.yaw);
        assert!((lerp_rot(170.0, -170.0, 0.5) - 180.0).abs() < 1e-4);
    }

    #[test]
    fn limb_swing_grows_with_distance() {
        let mut e = player_entity();
        for i in 1..=10 {
            e.set_target(DVec3::new(i as f64 * 0.25, 64.0, 0.0), 0.0, 0.0);
            e.increments = 1;
            e.tick();
        }
        // 0.25 bloco/tick * 4 = 1 (o máximo); aproxima 1 a 40% por tick.
        assert!(e.limb_amount > 0.99 && e.limb_amount <= 1.0, "{}", e.limb_amount);
        assert!(e.limb_swing > 5.0);
        // Andando em +X o corpo vira para -90° (yaw do jogo).
        assert!(e.body_yaw < -45.0, "{}", e.body_yaw);
        for _ in 0..30 {
            e.tick();
        }
        assert!(e.limb_amount < 0.01);
    }

    #[test]
    fn body_stays_within_75_degrees_of_yaw() {
        let mut e = player_entity();
        e.yaw = 120.0;
        e.target_yaw = 120.0;
        e.tick();
        let d = wrap_deg(e.yaw - e.body_yaw);
        assert!(d.abs() <= 75.0 + 1e-3, "{d}");
    }

    #[test]
    fn punch_lasts_six_ticks() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.list.insert(1, player_entity());
        ents.handle(EntityPacket::Animation { id: 1, kind: 0 }, &mut me);
        let mut seen = Vec::new();
        for _ in 0..7 {
            ents.tick();
            seen.push(ents.list[&1].swing_progress);
        }
        assert_eq!(seen[0], 0.0);
        assert!((seen[3] - 0.5).abs() < 1e-6);
        assert!((seen[5] - 5.0 / 6.0).abs() < 1e-6);
        assert_eq!(seen[6], 0.0);
        // Interpolação no meio do tick e na virada (volta a 0 conta como +1).
        let e = &ents.list[&1];
        assert!((e.swing_at(0.5) - (5.0 / 6.0 + 1.0 / 12.0)).abs() < 1e-6);
    }

    #[test]
    fn own_velocity_becomes_knockback() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::JoinGame { entity_id: 77 }, &mut me);
        ents.handle(EntityPacket::Velocity { id: 77, vx: 4000, vy: 3200, vz: -8000 }, &mut me);
        assert_eq!(me.vel, DVec3::new(0.5, 0.4, -1.0));
        ents.handle(EntityPacket::Velocity { id: 78, vx: 8000, vy: 0, vz: 0 }, &mut me);
        assert_eq!(me.vel, DVec3::new(0.5, 0.4, -1.0));
    }

    #[test]
    fn player_list_and_spawn_take_name() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        let u = Uuid(0xABCD);
        ents.handle(
            EntityPacket::PlayerList(vec![PlayerListAction::Add {
                uuid: u,
                name: "Fulano".into(),
                properties: vec![],
                gamemode: 0,
                ping: 50,
                display_name: None,
            }]),
            &mut me,
        );
        ents.handle(EntityPacket::PlayerList(vec![PlayerListAction::Latency { uuid: u, ping: 80 }, PlayerListAction::GameMode { uuid: u, gamemode: 2 }]), &mut me);
        assert_eq!(ents.players[&u].ping, 80);
        assert_eq!(ents.players[&u].gamemode, 2);
        ents.handle(EntityPacket::SpawnPlayer { id: 3, uuid: u, x: 0, y: 0, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, &mut me);
        assert_eq!(ents.list[&3].label(), Some(("Fulano", 64.0)));
        ents.handle(EntityPacket::Metadata { id: 3, meta: vec![(0, MetaValue::Byte(0x02))] }, &mut me);
        assert_eq!(ents.list[&3].label(), Some(("Fulano", 32.0)));
        ents.handle(EntityPacket::Metadata { id: 3, meta: vec![(0, MetaValue::Byte(0x20))] }, &mut me);
        assert_eq!(ents.list[&3].label(), None);
        ents.handle(EntityPacket::PlayerList(vec![PlayerListAction::Remove { uuid: u }]), &mut me);
        assert!(ents.players.is_empty());
        ents.handle(EntityPacket::Destroy(vec![3]), &mut me);
        assert!(ents.list.is_empty());
    }

    #[test]
    fn item_coletado_voa_tres_ticks_mesmo_com_o_destroy() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        let mut it = Entity::new(9, Kind::Object { kind: crate::naovivas::ITEM, data: 0 }, [0, 64 * 32, 0], 0.0, 0.0);
        it.obj.pickup = Some((1, 0));
        ents.list.insert(9, it);
        let w = World::new(true);
        ents.handle(EntityPacket::Destroy(vec![9]), &mut me);
        ents.tick_in(&w);
        ents.tick_in(&w);
        assert!(ents.list.contains_key(&9));
        ents.tick_in(&w);
        assert!(ents.list.is_empty());
    }

    #[test]
    fn outro_jogador_defende_e_puxa_o_arco() {
        let mut ents = Entities::default();
        let mut p = Entity::new(7, Kind::Player { uuid: Uuid(1), name: "a".into(), skin: None }, [0; 3], 0.0, 0.0);
        p.equipment[0] = Some(Slot { id: 276, count: 1, damage: 0, nbt: None });
        p.meta.insert(0, MetaValue::Byte(0x10));
        ents.list.insert(7, p);
        ents.tick_players();
        let u = ents.list[&7].item_use.unwrap();
        assert_eq!((u.0, u.1, u.2), (Some(crate::physics::UseAction::Block), 72000, 72000));
        ents.tick_players();
        assert_eq!(ents.list[&7].item_use.unwrap().2, 71999);
        // Trocar o item da mão pelo 0x04 encerra o uso até o bit 4 voltar a subir.
        ents.list.get_mut(&7).unwrap().held_changed = true;
        ents.tick_players();
        assert!(ents.list[&7].item_use.is_none());
        ents.list.get_mut(&7).unwrap().meta.insert(0, MetaValue::Byte(0));
        ents.tick_players();
        assert!(!ents.list[&7].using_item);
        // Anzol com data = 7: o jogador está pescando.
        ents.list.insert(8, Entity::new(8, Kind::Object { kind: crate::naovivas::FISH_HOOK, data: 7 }, [0; 3], 0.0, 0.0));
        ents.tick_players();
        assert!(ents.list[&7].fishing);
        assert_eq!(crate::first_person::entity_override(261, false, Some(20)), Some("bow_pulling_2"));
        assert_eq!(crate::first_person::entity_override(261, false, Some(0)), None);
        assert_eq!(crate::first_person::entity_override(346, true, None), Some("fishing_rod_cast"));
    }

    /// handleSpawnObject(90): o anzol só nasce com um jogador como pescador e sem a velocidade do pacote.
    #[test]
    fn anzol_so_nasce_com_pescador_jogador() {
        let mut ents = Entities::default();
        ents.own_id = Some(1);
        let mut me = Player::default();
        let spawn = |id: i32, data: i32| EntityPacket::SpawnObject { id, kind: crate::naovivas::FISH_HOOK, x: 0, y: 0, z: 0, pitch: 0, yaw: 0, data, vel: Some((800, 800, 800)) };
        ents.handle(spawn(10, 1), &mut me);
        assert_eq!(ents.list[&10].vel, DVec3::ZERO);
        ents.handle(spawn(11, 99), &mut me);
        ents.list.insert(5, Entity::new(5, Kind::Mob(54), [0; 3], 0.0, 0.0));
        ents.handle(spawn(12, 5), &mut me);
        assert!(!ents.list.contains_key(&11) && !ents.list.contains_key(&12));
        ents.list.insert(6, Entity::new(6, Kind::Player { uuid: Uuid(6), name: "b".into(), skin: None }, [0; 3], 0.0, 0.0));
        ents.handle(spawn(13, 6), &mut me);
        assert!(ents.list.contains_key(&13));
    }

    /// LayerHeldItem: com o anzol fora, a mão em terceira pessoa mostra a vara lançada, mesmo trocando de item.
    #[test]
    fn mao_com_anzol_fora_mostra_a_vara_lancada() {
        let espada = Worn { id: 276, damage: 0, model: None, color: None, entity: None };
        let w = espada.in_hand(true, None);
        assert_eq!((w.id, w.model), (FISHING_ROD, Some("fishing_rod_cast")));
        let w = espada.in_hand(false, None);
        assert_eq!((w.id, w.model), (276, None));
        let vara = Worn { id: FISHING_ROD, damage: 3, model: None, color: None, entity: None };
        assert_eq!(vara.in_hand(false, None).model, None);
    }

    #[test]
    fn hologram_armor_stand_shows_name() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        ents.handle(EntityPacket::SpawnObject { id: 4, kind: ARMOR_STAND, x: 0, y: 0, z: 0, pitch: 0, yaw: 0, data: 0, vel: None }, &mut me);
        ents.handle(
            EntityPacket::Metadata { id: 4, meta: vec![(0, MetaValue::Byte(0x20)), (2, MetaValue::Str("§6Loja".into())), (3, MetaValue::Byte(1))] },
            &mut me,
        );
        let e = &ents.list[&4];
        assert!(e.invisible());
        assert_eq!(e.label(), Some(("§6Loja", 64.0)));
        assert_eq!(e.size(), (0.5, 1.975));
        // Mob invisível com nome não mostra; sem a flag 3 também não.
        let mut z = Entity::new(5, Kind::Mob(54), [0; 3], 0.0, 0.0);
        z.meta.insert(2, MetaValue::Str("Zé".into()));
        assert_eq!(z.label(), None);
        z.meta.insert(3, MetaValue::Byte(1));
        assert_eq!(z.label(), Some(("Zé", 64.0)));
    }

    #[test]
    fn light_lookup() {
        let world = World::new(true);
        assert_eq!(light_at(&world, DVec3::new(0.5, 70.0, 0.5)), FULL_LIGHT);
    }

    #[test]
    fn angles_from_bytes() {
        assert_eq!(angle(64), 90.0);
        assert_eq!(angle(-128), -180.0);
        assert_eq!(wrap_deg(190.0), -170.0);
        assert_eq!(wrap_deg(-540.0), -180.0);
    }

    #[test]
    fn frustum_culls_like_should_render() {
        // Olha para +Z (yaw 0), campo de 70 graus: à frente aparece, atrás e bem de lado não.
        let cam = Camera { eye: Vec3::new(0.0, 64.0, 0.0), yaw: 0.0, pitch: 0.0, fov_deg: 70.0, view_distance: 128.0, view: None, sky_view: None };
        let planes = frustum_planes(&cam, (1280, 720)).unwrap();
        let at = |x: f64, z: f64| {
            let mut e = Entity::new(1, Kind::Mob(90), [0, 0, 0], 0.0, 0.0);
            e.pos = DVec3::new(x, 64.0, z);
            e.prev = e.pos;
            in_frustum(&planes, &e)
        };
        assert!(at(0.0, 20.0));
        assert!(!at(0.0, -20.0));
        assert!(!at(60.0, 10.0));
        // Borda horizontal (~51 graus em 16:9): a 10 blocos o canto da caixa alargada (z ate 10,95) chega a x = 13,6.
        // O centro em x = 14 so entra por causa da alargada de 0,5; em x = 15 fica de fora.
        assert!(at(14.0, 10.0));
        assert!(!at(15.0, 10.0));
        assert!(frustum_planes(&cam, (1280, 0)).is_none());
    }

    #[test]
    fn should_render_exceptions() {
        // Atrás da câmera: dragão e anzol desenham (ignoreFrustumCheck); o guardião só se o raio até o alvo aparece.
        let cam = Camera { eye: Vec3::new(0.0, 64.0, 0.0), yaw: 0.0, pitch: 0.0, fov_deg: 70.0, view_distance: 128.0, view: None, sky_view: None };
        let planes = frustum_planes(&cam, (1280, 720)).unwrap();
        let put = |id: i32, kind: Kind, x: f64, z: f64| {
            let mut e = Entity::new(id, kind, [0, 0, 0], 0.0, 0.0);
            e.pos = DVec3::new(x, 64.0, z);
            e.prev = e.pos;
            e
        };
        let mut list = HashMap::new();
        list.insert(2, put(2, Kind::Mob(90), 0.0, 20.0));
        list.insert(3, put(3, Kind::Mob(90), 0.0, -30.0));
        let back = |kind: Kind| put(1, kind, 0.0, -20.0);
        assert!(should_render(&planes, &back(Kind::Mob(63)), &list, None));
        assert!(should_render(&planes, &back(Kind::Object { kind: crate::naovivas::FISH_HOOK, data: 0 }), &list, None));
        assert!(!should_render(&planes, &back(Kind::Mob(90)), &list, None));
        let mut g = back(Kind::Mob(68));
        assert!(!should_render(&planes, &g, &list, None));
        g.attack_target = 2;
        assert!(should_render(&planes, &g, &list, None));
        g.attack_target = 3;
        assert!(!should_render(&planes, &g, &list, None));
    }

    #[test]
    fn leash_packet_binds_mob_to_holder() {
        let mut ents = Entities::default();
        let mut me = Player::default();
        // Nó (objeto 77) no bloco (1, 64, 2): centro em +0,5, olhos em -0,0625 e caixa de 0,5.
        ents.handle(EntityPacket::SpawnObject { id: 6, kind: crate::naovivas::LEASH_KNOT, x: 32, y: 64 * 32, z: 2 * 32, pitch: 0, yaw: 0, data: 0, vel: None }, &mut me);
        assert_eq!(ents.list[&6].pos, DVec3::new(1.5, 64.5, 2.5));
        assert!((ents.list[&6].eye_height() + 0.0625).abs() < 1e-6);
        assert_eq!(ents.list[&6].size(), (0.5, 0.5));
        ents.list.insert(5, Entity::new(5, Kind::Mob(92), [0; 3], 0.0, 0.0));
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: 6, leash: true }, &mut me);
        assert_eq!(ents.list[&5].leash_to, Some(6));
        // Vizinho que não existe: `clearLeashed`.
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: 99, leash: true }, &mut me);
        assert_eq!(ents.list[&5].leash_to, None);
        // O próprio jogador (fora da lista) também segura.
        ents.own_id = Some(-2);
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: -2, leash: true }, &mut me);
        assert_eq!(ents.list[&5].leash_to, Some(-2));
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: -1, leash: true }, &mut me);
        assert_eq!(ents.list[&5].leash_to, None);
        // Só EntityLiving (mob) recebe coleira: nó e jogador não.
        ents.handle(EntityPacket::Attach { entity: 6, vehicle: 5, leash: true }, &mut me);
        assert_eq!(ents.list[&6].leash_to, None);
        ents.list.insert(7, Entity::new(7, Kind::Player { uuid: Uuid(3), name: "a".into(), skin: None }, [0; 3], 0.0, 0.0));
        ents.handle(EntityPacket::Attach { entity: 7, vehicle: 6, leash: true }, &mut me);
        assert_eq!(ents.list[&7].leash_to, None);
        // Montaria (leash = false) não mexe na coleira.
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: 6, leash: true }, &mut me);
        ents.handle(EntityPacket::Attach { entity: 5, vehicle: 6, leash: false }, &mut me);
        assert_eq!(ents.list[&5].leash_to, Some(6));
        assert_eq!(ents.list[&5].ridden_by, None);
    }

    #[test]
    fn leashed_mob_is_drawn_when_its_holder_is() {
        let cam = Camera { eye: Vec3::new(0.0, 64.0, 0.0), yaw: 0.0, pitch: 0.0, fov_deg: 70.0, view_distance: 128.0, view: None, sky_view: None };
        let planes = frustum_planes(&cam, (1280, 720)).unwrap();
        // Vaca atrás da câmera: só desenha quando o nó preso a ela (à frente) aparece.
        let mut cow = Entity::new(1, Kind::Mob(92), [0; 3], 0.0, 0.0);
        cow.pos = DVec3::new(0.0, 64.0, -20.0);
        cow.prev = cow.pos;
        let knot = |z: f64| {
            let mut k = Entity::new(2, Kind::Object { kind: crate::naovivas::LEASH_KNOT, data: 0 }, [0; 3], 0.0, 0.0);
            k.pos = DVec3::new(0.5, 64.5, z);
            k.prev = k.pos;
            Anchor::of(&k)
        };
        let empty = HashMap::new();
        assert!(!in_frustum(&planes, &cow));
        assert!(should_render(&planes, &cow, &empty, Some(&knot(20.0))));
        assert!(!should_render(&planes, &cow, &empty, Some(&knot(-30.0))));
        assert!(!should_render(&planes, &cow, &empty, None));
        // À frente da câmera, a vaca desenha mesmo com quem segura fora da tela.
        cow.pos = DVec3::new(0.0, 64.0, 20.0);
        assert!(should_render(&planes, &cow, &empty, Some(&knot(-30.0))));
    }

    #[test]
    fn test_hook_leash_spawns_knot_cow_and_pig() {
        let mut ents = Entities::default();
        ents.own_id = Some(-2);
        ents.spawn_test_leash("1,64,2");
        assert_eq!(ents.list[&-200].pos, DVec3::new(1.5, 64.5, 2.5));
        assert_eq!(ents.list[&-201].leash_to, Some(-200));
        assert_eq!(ents.list[&-202].leash_to, Some(-2));
    }
}

/// `getHurtSound` e `getSoundVolume` da entidade (classes do 1.8.9); `None` para quem não tem som de dano
/// (lula, bruxa, objetos) ou está silenciosa (`Entity.isSilent`, metadado 4).
pub fn hurt_sound(e: &Entity) -> Option<(String, f32)> {
    if e.meta_byte(4) != 0 {
        return None;
    }
    let s = |n: &str, v: f32| Some((n.to_string(), v));
    match e.kind {
        Kind::Player { .. } => s("game.player.hurt", 1.0),
        Kind::Object { kind: ARMOR_STAND, .. } => s("game.neutral.hurt", 1.0),
        Kind::Object { .. } => None,
        Kind::Mob(id) => match id {
            50 => s("mob.creeper.say", 1.0),
            51 => s("mob.skeleton.hurt", 1.0),
            52 | 59 => s("mob.spider.say", 1.0),
            53 | 49 => s("game.hostile.hurt", 1.0),
            54 => s("mob.zombie.hurt", 1.0),
            55 | 62 => {
                // EntitySlime: "mob.slime." + big/small pelo tamanho, volume 0.4 x tamanho.
                let size = (e.meta_byte(16) as i32).max(1);
                s(if size > 1 { "mob.slime.big" } else { "mob.slime.small" }, 0.4 * size as f32)
            }
            56 => s("mob.ghast.scream", 10.0),
            57 => s("mob.zombiepig.zpighurt", 1.0),
            58 => s("mob.endermen.hit", 1.0),
            60 | 67 => s("mob.silverfish.hit", 1.0),
            61 => s("mob.blaze.hit", 1.0),
            63 => s("mob.enderdragon.hit", 5.0),
            64 => s("mob.wither.hurt", 1.0),
            65 => s("mob.bat.hurt", 0.1),
            66 | 94 => None,
            68 => {
                let elder = e.meta_int(16) & 4 != 0;
                s(if !e.in_water { "mob.guardian.land.hit" } else if elder { "mob.guardian.elder.hit" } else { "mob.guardian.hit" }, 1.0)
            }
            90 => s("mob.pig.say", 1.0),
            91 => s("mob.sheep.say", 1.0),
            92 | 96 => s("mob.cow.hurt", 0.4),
            93 => s("mob.chicken.hurt", 1.0),
            95 => s("mob.wolf.hurt", 0.4),
            // EntityGolem.getHurtSound devolve "none" (sem som).
            97 => None,
            98 => s("mob.cat.hitt", 0.4),
            99 => s("mob.irongolem.hit", 1.0),
            100 => {
                let t = e.meta_byte(19);
                s(match t { 3 => "mob.horse.zombie.hit", 4 => "mob.horse.skeleton.hit", 1 | 2 => "mob.horse.donkey.hit", _ => "mob.horse.hit" }, 0.8)
            }
            101 => s("mob.rabbit.hurt", 1.0),
            120 => s("mob.villager.hit", 1.0),
            _ => s("game.neutral.hurt", 1.0),
        },
    }
}

/// Rótulo sem profundidade que o corpo do próprio jogador (F5) cobre: mais longe da câmera que o corpo.
/// O próprio nome (estilo 2) fica sempre por cima; sem o jogador em terceira pessoa, nenhum é coberto.
fn label_behind_body(label_d2: f32, own_d2: Option<f32>, style: u8) -> bool {
    style != 2 && own_d2.is_some_and(|o| label_d2 > o)
}

#[cfg(test)]
mod capa_tests;

#[cfg(test)]
mod rotulo_f5_tests {

    #[test]
    fn npc_da_tab_pelo_modo_de_jogo_e_pela_uuid() {
        let info = |gamemode: i32| crate::entities::PlayerInfo { name: "140af853".into(), display_name: None, ping: 0, gamemode, skin: None, properties: Vec::new() };
        // Boneco do lobby do Mush (gravado): NOT_SET e UUID v4 com a metade de baixo zerada.
        assert!(info(-1).is_npc(0x140a_f853_0000_4000_0000_0000_0000_0000));
        // NPC com UUID v4 inteira, mas NOT_SET (os "§k..." do Mush).
        assert!(info(-1).is_npc(0x5a65_fb49_9085_48f2_910b_b5bf_c68a_138f));
        // Citizens: UUID versão 2.
        assert!(info(0).is_npc(0x1234_5678_9abc_2def_8000_0000_0000_0001));
        // Jogadores: original (v4) e pirata do Mush (v3), em qualquer modo de jogo real.
        for gm in 0..=3 {
            assert!(!info(gm).is_npc(0x31aa_3cbc_8f9e_4288_8b36_77fc_8459_7ab0));
            assert!(!info(gm).is_npc(0x85e1_42c0_c3c3_3b9d_9b48_f47f_0864_a69f));
        }
    }

    use super::label_behind_body;

    #[test]
    fn holograma_na_frente_do_corpo_fica_por_cima() {
        // Câmera a 4 blocos do corpo (d² 16): holograma a 2 blocos fica por cima, a 9 blocos o corpo cobre.
        assert!(!label_behind_body(4.0, Some(16.0), 1));
        assert!(label_behind_body(81.0, Some(16.0), 1));
        assert!(!label_behind_body(81.0, Some(16.0), 2));
        assert!(!label_behind_body(81.0, None, 1));
    }
}

/// Montaria (0x1B com leash = 0): pose sentada e assento, para qualquer jogador ou mob.
#[cfg(test)]
mod montaria_tests {
    use super::*;


    const STAND_SEAT: f64 = 1.975f32 as f64 * 0.75;

    fn stand(ents: &mut Entities, me: &mut Player, id: i32, y: i32, yaw: i8, flags: i8) {
        ents.handle(EntityPacket::SpawnObject { id, kind: ARMOR_STAND, x: 16, y, z: 16, pitch: 0, yaw, data: 0, vel: None }, me);
        ents.handle(EntityPacket::Metadata { id, meta: vec![(0, MetaValue::Byte(0x20)), (10, MetaValue::Byte(flags))] }, me);
    }

    fn npc(ents: &mut Entities, me: &mut Player, id: i32) {
        ents.handle(EntityPacket::SpawnPlayer { id, uuid: Uuid(id as u128), x: 0, y: 70 * 32, z: 0, yaw: 0, pitch: 0, item: 0, meta: vec![] }, me);
    }

    fn sit(ents: &mut Entities, me: &mut Player, rider: i32, vehicle: i32) {
        ents.handle(EntityPacket::Attach { entity: rider, vehicle, leash: false }, me);
    }

    /// A pose que o `draw_model` desenharia agora (tempo parcial 1).
    fn pose_of(ents: &Entities, id: i32) -> (Anim, f32) {
        let e = &ents.list[&id];
        living_anim(e, 1.0, e.riding.and_then(|v| ents.list.get(&v)), crate::models::Legado::default())
    }

    #[test]
    fn npc_montado_num_armor_stand_senta_no_assento() {
        // A vitória do Mush: Spawn Player + Spawn Object (armor stand invisível) + Attach Entity.
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        npc(&mut ents, &mut me, 9);
        let (before, _) = pose_of(&ents, 9);
        assert!(!before.riding);
        sit(&mut ents, &mut me, 9, 4);
        assert_eq!((ents.list[&9].riding, ents.list[&4].ridden_by), (Some(4), Some(9)));
        ents.tick_in(&w);
        // updateRiderPosition: pés da montaria + 0,75 da altura dela + getYOffset do jogador (-0,35).
        let e = &ents.list[&9];
        assert_eq!(e.pos, DVec3::new(0.5, 64.0 + STAND_SEAT + PLAYER_Y_OFFSET, 0.5));
        assert_eq!(e.prev.y, 70.0, "o passo do tick interpola do lugar antigo até o assento");
        let (anim, _) = pose_of(&ents, 9);
        assert!(anim.riding);
        // ModelBiped.setRotationAngles com isRiding: as duas pernas para a frente e abertas.
        let mut m = Biped::player(false);
        m.pose(&anim);
        assert_eq!((m.right_leg.rot.x, m.left_leg.rot.x), (-1.2566371, -1.2566371));
        assert_eq!((m.right_leg.rot.y, m.left_leg.rot.y), (0.31415927, -0.31415927));
        // Os braços vão 0,628 para a frente (mais o balanço da respiração, de no máximo 0,05).
        for arm in [m.right_arm.rot.x, m.left_arm.rot.x] {
            assert!((arm - -0.62831855).abs() <= 0.05, "{arm}");
        }
        // Parado por muitos ticks, continua sentado no mesmo lugar (o servidor não manda posição de quem monta).
        for _ in 0..40 {
            ents.tick_in(&w);
        }
        assert_eq!(ents.list[&9].pos.y, 64.0 + STAND_SEAT + PLAYER_Y_OFFSET);
        assert!(pose_of(&ents, 9).0.riding);
    }

    #[test]
    fn corpo_segue_a_montaria_viva_com_a_cabeca_ate_85_graus() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        // Armor stand virado para 90° (64 em bytes); o jogador olha para 0°.
        stand(&mut ents, &mut me, 4, 64 * 32, 64, 0);
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        ents.tick_in(&w);
        let (anim, body) = pose_of(&ents, 9);
        // f2 = 0 - 90 = -90 vai para o modelo; f3 = -85 e o corpo fica em 0 + 85 - 17 = 68.
        assert_eq!(anim.head_yaw, -90.0);
        assert!((body - 68.0).abs() < 1e-4, "{body}");
        // Dentro dos 50°: o corpo é o da montaria e a cabeça gira sozinha.
        assert_eq!(ride_angles(100.0, 0.0, Some(&ents.list[&4]), 1.0), (90.0, 10.0));
        // Sem montaria viva (barco), o corpo continua o da própria entidade, mas sentado.
        let boat = Entity::new(5, Kind::Object { kind: 1, data: 0 }, [0; 3], 45.0, 0.0);
        assert_eq!(ride_angles(10.0, 20.0, Some(&boat), 1.0), (20.0, -10.0));
        assert_eq!(ride_angles(10.0, 20.0, None, 1.0), (20.0, -10.0));
    }

    #[test]
    fn montaria_voando_leva_o_passageiro_e_pilha_sobe_no_mesmo_tick() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        // Pilha: armor stand 5 montado no 4, jogador 9 no 5 (a ordem dos ids não importa).
        stand(&mut ents, &mut me, 5, 64 * 32, 0, 0);
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 5);
        sit(&mut ents, &mut me, 5, 4);
        ents.tick_in(&w);
        assert_eq!(ents.list[&5].pos.y, 64.0 + STAND_SEAT);
        assert_eq!(ents.list[&9].pos.y, 64.0 + 2.0 * STAND_SEAT + PLAYER_Y_OFFSET);
        // O armor stand de baixo voa 3 blocos (teleporte de objeto vivo: interpola em 3 ticks); os de cima vão junto.
        ents.handle(EntityPacket::Teleport { id: 4, x: 16, y: 67 * 32, z: 16, yaw: 0, pitch: 0, on_ground: false }, &mut me);
        for _ in 0..3 {
            ents.tick_in(&w);
        }
        assert_eq!(ents.list[&4].pos.y, 67.0);
        assert_eq!(ents.list[&9].pos.y, 67.0 + 2.0 * STAND_SEAT + PLAYER_Y_OFFSET);
        assert!(pose_of(&ents, 9).0.riding && pose_of(&ents, 5).0.riding);
    }

    #[test]
    fn marcador_e_mobs_usam_os_offsets_do_java() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        // Marcador: altura 0, o assento é o próprio pé.
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0x10);
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        // Esqueleto na aranha (o jóquei): 0,9 * 0,5 - 0,35, e sentado.
        ents.handle(EntityPacket::SpawnMob { id: 20, kind: 52, x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, head_yaw: 0, vel: (0, 0, 0), meta: vec![] }, &mut me);
        ents.handle(EntityPacket::SpawnMob { id: 21, kind: 51, x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, head_yaw: 0, vel: (0, 0, 0), meta: vec![] }, &mut me);
        sit(&mut ents, &mut me, 21, 20);
        ents.tick_in(&w);
        assert_eq!(ents.list[&9].pos.y, 64.0 + PLAYER_Y_OFFSET);
        assert_eq!(ents.list[&21].pos.y, 64.0 + (0.9f32 * 0.5) as f64 + PLAYER_Y_OFFSET);
        assert!(pose_of(&ents, 21).0.riding);
        // Zumbi bebê não desce (getYOffset 0) e o silverfish sobe 0,2.
        let mut baby = Entity::new(1, Kind::Mob(54), [0; 3], 0.0, 0.0);
        baby.meta.insert(12, MetaValue::Byte(1));
        assert_eq!(baby.y_offset(), 0.0);
        assert_eq!(Entity::new(1, Kind::Mob(54), [0; 3], 0.0, 0.0).y_offset(), PLAYER_Y_OFFSET);
        assert_eq!(Entity::new(1, Kind::Mob(60), [0; 3], 0.0, 0.0).y_offset(), 0.2);
    }

    #[test]
    fn desmontar_pelo_pacote_por_id_desconhecido_e_pela_cama() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        // Vehicle -1: mountEntity(null).
        sit(&mut ents, &mut me, 9, -1);
        assert_eq!((ents.list[&9].riding, ents.list[&4].ridden_by), (None, None));
        assert!(!pose_of(&ents, 9).0.riding);
        // Montaria que o cliente não conhece também desmonta (getEntityByID devolve null).
        sit(&mut ents, &mut me, 9, 4);
        sit(&mut ents, &mut me, 9, 777);
        assert_eq!((ents.list[&9].riding, ents.list[&4].ridden_by), (None, None));
        // Passageiro desconhecido: nada muda.
        sit(&mut ents, &mut me, 9, 4);
        sit(&mut ents, &mut me, 555, 4);
        assert_eq!((ents.list[&9].riding, ents.list[&4].ridden_by), (Some(4), Some(9)));
        // S0A: trySleep desmonta antes de deitar.
        let mut loaded = World::new(true);
        loaded.load(mc_world::ChunkData { x: 0, z: 0, full: true, mask: 0, sections: Vec::new(), biomes: None });
        ents.use_bed(9, (0, 64, 0), &loaded);
        assert_eq!((ents.list[&9].riding, ents.list[&4].ridden_by), (None, None));
        ents.tick_in(&w);
        assert!(!pose_of(&ents, 9).0.riding);
    }

    #[test]
    fn trocar_de_montaria_e_ciclo() {
        let (mut ents, mut me, _) = (Entities::default(), Player::default(), World::default());
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        stand(&mut ents, &mut me, 5, 64 * 32, 0, 0);
        npc(&mut ents, &mut me, 9);
        npc(&mut ents, &mut me, 10);
        sit(&mut ents, &mut me, 9, 4);
        // Trocar: sai do 4 e entra no 5.
        sit(&mut ents, &mut me, 9, 5);
        assert_eq!((ents.list[&4].ridden_by, ents.list[&5].ridden_by, ents.list[&9].riding), (None, Some(9), Some(5)));
        // Outro passageiro no mesmo armor stand: o anterior cai fora.
        sit(&mut ents, &mut me, 10, 5);
        assert_eq!((ents.list[&5].ridden_by, ents.list[&9].riding, ents.list[&10].riding), (Some(10), None, Some(5)));
        // Ciclo: o 5 não pode montar no 10, que está montado nele.
        sit(&mut ents, &mut me, 5, 10);
        assert_eq!((ents.list[&5].riding, ents.list[&10].ridden_by), (None, None));
        // Nem em si mesmo.
        sit(&mut ents, &mut me, 4, 4);
        assert_eq!((ents.list[&4].riding, ents.list[&4].ridden_by), (None, None));
    }

    #[test]
    fn destroy_e_respawn_desfazem_o_vinculo() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        ents.handle(EntityPacket::Destroy(vec![4]), &mut me);
        assert_eq!(ents.list[&9].riding, None);
        ents.tick_in(&w);
        assert!(!pose_of(&ents, 9).0.riding);
        // Quem montava some: a montaria fica livre (o cavalo perde as rédeas).
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        sit(&mut ents, &mut me, 9, 4);
        ents.handle(EntityPacket::Destroy(vec![9]), &mut me);
        assert_eq!(ents.list[&4].ridden_by, None);
        // Id repetido num Spawn: a entidade antiga sai junto com o vínculo.
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        npc(&mut ents, &mut me, 9);
        assert_eq!((ents.list[&4].ridden_by, ents.list[&9].riding), (None, None));
    }

    #[test]
    fn proprio_jogador_senta_e_volta_em_pe() {
        let (mut ents, mut me) = (Entities::default(), Player::default());
        ents.own_id = Some(-2);
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        sit(&mut ents, &mut me, -2, 4);
        assert_eq!((me.riding, ents.list[&4].ridden_by), (Some(4), Some(-2)));
        // O assento da física (`Player.mount`): mesmo ponto dos outros passageiros.
        assert_eq!(ents.mount_point(4).unwrap().y + PLAYER_Y_OFFSET, 64.0 + STAND_SEAT + PLAYER_Y_OFFSET);
        // Outro passageiro toma o lugar: o próprio jogador desmonta.
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        assert_eq!(me.riding, None);
        sit(&mut ents, &mut me, -2, 4);
        // Montaria desconhecida: desmonta (antes ficava "montado" no nada).
        sit(&mut ents, &mut me, -2, 99);
        assert_eq!((me.riding, ents.list[&4].ridden_by), (None, None));
        sit(&mut ents, &mut me, -2, 4);
        ents.handle(EntityPacket::Destroy(vec![4]), &mut me);
        assert_eq!(me.riding, None);
    }

    #[test]
    fn respawn_do_id_da_montaria_e_do_jogador_desmontam() {
        let (mut ents, mut me) = (Entities::default(), Player::default());
        ents.own_id = Some(-2);
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        sit(&mut ents, &mut me, -2, 4);
        // Spawn Object/Mob com o id da montaria: removeEntity da antiga, o próprio jogador desmonta.
        ents.handle(EntityPacket::SpawnMob { id: 4, kind: 90, x: 0, y: 64 * 32, z: 0, yaw: 0, pitch: 0, head_yaw: 0, vel: (0, 0, 0), meta: vec![] }, &mut me);
        assert_eq!((me.riding, ents.list[&4].ridden_by), (None, None));
        // Um id qualquer não mexe na montaria.
        stand(&mut ents, &mut me, 5, 64 * 32, 0, 0);
        sit(&mut ents, &mut me, -2, 5);
        stand(&mut ents, &mut me, 6, 64 * 32, 0, 0);
        assert_eq!(me.riding, Some(5));
        // Respawn na mesma dimensão: o EntityPlayerSP velho sai, a montaria fica livre.
        ents.forget_own_rider();
        assert_eq!(ents.list[&5].ridden_by, None);
    }

    #[test]
    fn desmontar_nao_vivo_fica_em_cima_e_vivo_fica_no_lugar() {
        let (mut ents, mut me, w) = (Entities::default(), Player::default(), World::default());
        stand(&mut ents, &mut me, 4, 64 * 32, 0, 0);
        // Item num armor stand (holograma de item): Entity.mountEntity(null) o põe em cima (minY + altura).
        ents.handle(EntityPacket::SpawnObject { id: 7, kind: crate::naovivas::ITEM, x: 16, y: 64 * 32, z: 16, pitch: 0, yaw: 0, data: 1, vel: None }, &mut me);
        sit(&mut ents, &mut me, 7, 4);
        sit(&mut ents, &mut me, 7, -1);
        assert_eq!(ents.list[&7].pos.y, 64.0 + 1.975f32 as f64);
        // Jogador (EntityLivingBase): no cliente fica onde estava, o S08 do servidor vem depois.
        npc(&mut ents, &mut me, 9);
        sit(&mut ents, &mut me, 9, 4);
        ents.tick_in(&w);
        let seat = ents.list[&9].pos;
        sit(&mut ents, &mut me, 9, -1);
        assert_eq!(ents.list[&9].pos, seat);
    }

    #[test]
    fn gancho_sentado_monta_pelos_pacotes() {
        let (mut ents, mut me) = (Entities::default(), Player::default());
        ents.own_id = Some(-2);
        me.pos = DVec3::new(0.5, 64.0, 0.5);
        ents.spawn_test_seated("npc,marcador,voando:90,eu", &mut me);
        let riders: Vec<_> = ents.list.values().filter(|e| e.riding.is_some()).collect();
        assert_eq!(riders.len(), 3);
        assert!(riders.iter().all(|e| matches!(e.kind, Kind::Player { .. })));
        assert!(me.riding.is_some_and(|v| ents.list[&v].invisible()));
        assert!(ents.list.values().any(|e| e.kind == Kind::Object { kind: ARMOR_STAND, data: 0 } && e.meta_byte(10) & 0x10 != 0));
    }
}
