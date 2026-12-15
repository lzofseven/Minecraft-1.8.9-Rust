//! Atmosfera do cliente: liga o mundo (biomas, hora, clima, bloco no olho) às contas de céu,
//! neblina, nuvens e mapa de luz de `mc_render::sky` (portadas de WorldProvider/World/
//! EntityRenderer da 1.8.9).

use mc_render::sky::{self, Effects, FogIn, FogMode, Medium, SkyWorld};
use glam::{Mat4, Vec3};
use mc_render::skygeo::{cloud_draws, sky_draws, weather_draws, CloudFrame, SkyFrame, SkyList, WeatherFrame, WeatherWorld};
use mc_render::Sky;
use mc_world::blocks::BlockTable;
use mc_world::chunk::Section;
use mc_world::World;

use crate::rain::{add_rain_particles, RainFx};

/// Tudo que `sky::lightmap` lê: dimensão, hora, chuva, trovão, relâmpago, cintilar, gama, visão noturna e o `pt`.
type ChaveLuz = (i32, i64, u32, u32, i32, u32, u32, Option<i32>, u32);

fn chave_luz(w: &SkyWorld, flicker: f32, gamma: f32, night_vision: Option<i32>, pt: f32) -> ChaveLuz {
    // Sem `..`: um campo novo em SkyWorld quebra a compilação e obriga a decidir se entra na chave.
    // `flat` não entra: o mapa de luz não o lê.
    let SkyWorld { dimension, time, flat: _, rain, thunder, lightning } = *w;
    // O `pt` só pesa na visão noturna que ainda pisca (<= 200 ticks); fora disso o mapa não depende dele.
    let pt = if matches!(night_vision, Some(t) if t <= 200) { pt.to_bits() } else { 0 };
    (dimension, time, rain.to_bits(), thunder.to_bits(), lightning, flicker.to_bits(), gamma.to_bits(), night_vision, pt)
}

/// Entrada de um quadro.
pub struct FrameIn {
    /// Fração do tick (partialTicks).
    pub pt: f32,
    /// Pés do jogador, já interpolados.
    pub feet: [f64; 3],
    /// Posição do tick (sem interpolar): `entity.posX/Y/Z`.
    pub pos: [f64; 3],
    pub eye_height: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub render_distance: i32,
    /// Opção "Distância LOD" ligada: fim da neblina do mundo em blocos (0 = a distância de renderização).
    pub lod_far: f32,
    pub fancy: bool,
    /// Opção de nuvens: 0 desligadas, 1 rápidas, 2 fancy.
    pub clouds: i32,
    pub gamma: f32,
    pub fx: Effects,
}

pub struct FrameOut {
    pub sky: Sky,
    pub sky_draws: SkyList,
    /// Chuva e neve (`renderRainSnow`).
    pub weather_draws: SkyList,
    pub late_draws: SkyList,
    /// `World.getSkyColor` (o `skyColor` dos shaderpacks).
    pub sky_color: [f32; 3],
}

/// O mundo carregado visto por `renderRainSnow`.
struct Ww<'a>(&'a World);

impl WeatherWorld for Ww<'_> {
    fn biome(&self, x: i32, z: i32) -> u8 {
        self.0.biome_at(x, z)
    }

    fn precipitation_height(&self, x: i32, z: i32) -> i32 {
        self.0.precipitation_height(x, z)
    }

    /// `getLightFromNeighborsFor` (sem a regra dos blocos que olham os vizinhos), luz crua do chunk.
    fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        if !(0..256).contains(&y) {
            return (if self.0.has_sky { 15 } else { 0 }, 0);
        }
        let Some(col) = self.0.columns.get(&(x >> 4, z >> 4)) else { return (0, 0) };
        match &col.sections[(y >> 4) as usize] {
            Some(s) => {
                let l = s.light(Section::index(x & 15, y & 15, z & 15));
                (l >> 4, l & 15)
            }
            None => (if self.0.has_sky { 15 } else { 0 }, 0),
        }
    }
}

/// Uniforme de névoa do renderizador (início, fim, densidade, modo). `desligada`: w = -1 desliga a nossa, mas
/// início/fim ficam valendo (o gl_Fog dos shaderpacks lê).
fn fog_uniform(m: FogMode, desligada: bool) -> [f32; 4] {
    let mut v = match m {
        FogMode::Linear { start, end } => [start, end, 0.0, 0.0],
        FogMode::Exp { density } => [0.0, 1.0, density, 1.0],
    };
    if desligada {
        v[3] = -1.0;
    }
    v
}

pub struct Atmosphere {
    /// OptiFine/LzTweaks do jogador: névoa, céu, nuvens e chuva desligados.
    pub vis: crate::lzcfg::Visuals,
    pub world: SkyWorld,
    /// Mistura de cor do céu em cache: (posição, raio, `World.biome_rev`) -> cor.
    blend: Option<((i32, i32, i32, i32, u32), i32)>,
    /// Mapa de luz do último quadro com a chave das entradas que o geraram (só muda no tick, não por quadro).
    lm: Option<(ChaveLuz, [[u8; 3]; 256])>,
    flicker: f32,
    flicker_d: f32,
    fog1: f32,
    fog2: f32,
    cloud_ticks: i32,
    /// `EntityRenderer.rendererUpdateCount`.
    renderer_ticks: i32,
    rng: u64,
    /// `EntityRenderer.rainSoundCounter`.
    rain_sound_counter: i32,
    /// Listas de desenho do céu, da chuva e das nuvens altas devolvidas pelo quadro anterior (`reciclar`).
    listas: [SkyList; 3],
    /// Céu do pacote de recursos (`CustomSky` do OptiFine), recarregado com os recursos.
    pub custom_sky: crate::custom_sky::CustomSky,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self { vis: Default::default(), world: SkyWorld { time: 6000, ..Default::default() }, blend: None, flicker: 0.0, lm: None, flicker_d: 0.0, fog1: 0.0, fog2: 0.0, cloud_ticks: 0, renderer_ticks: 0, rng: 0x2545F4914F6CDD1D, rain_sound_counter: 0, listas: Default::default(), custom_sky: Default::default() }
    }
}

impl Atmosphere {
    /// Novo mundo (entrada ou troca de dimensão).
    pub fn reset(&mut self, dimension: i32) {
        self.world = SkyWorld { dimension, time: self.world.time, ..Default::default() };
        self.blend = None;
    }

    /// Só para o modo de teste sem servidor: brilho do local já estabilizado em céu aberto.
    pub fn open_sky_for_test(&mut self) {
        self.fog1 = 1.0;
        self.fog2 = 1.0;
    }

    pub fn set_time(&mut self, time: i64) {
        self.world.time = time.abs();
    }

    /// `S2BPacketChangeGameState` (NetHandlerPlayClient.handleChangeGameState).
    pub fn game_state(&mut self, reason: u8, value: f32) {
        // ofWeather:false / mod_weather: chuva e trovão ficam em 0 (nem o céu escurece).
        if !self.vis.weather {
            self.world.rain = 0.0;
            self.world.thunder = 0.0;
            return;
        }
        match reason {
            1 => self.world.rain = 0.0,
            2 => self.world.rain = 1.0,
            7 => self.world.rain = value,
            8 => self.world.thunder = value,
            _ => {}
        }
    }

    fn random(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Um tick de `EntityRenderer.updateRenderer` (cintilar das tochas, brilho da neblina) e
    /// de `RenderGlobal.updateClouds`.
    pub fn tick(&mut self, world: &World, feet: [f64; 3], render_distance: i32) {
        let (a, b, c) = (self.random(), self.random(), self.random());
        let d = self.random();
        self.flicker_d = (self.flicker_d as f64 + (a - b) * c * d) as f32;
        self.flicker_d = (self.flicker_d as f64 * 0.9) as f32;
        self.flicker += (self.flicker_d - self.flicker) * 1.0;
        self.renderer_ticks = self.renderer_ticks.wrapping_add(1);
        self.fog2 = self.fog1;
        let (x, y, z) = (feet[0].floor() as i32, feet[1].floor() as i32, feet[2].floor() as i32);
        if crate::test_world::ceu_ligado() {
            return;
        }
        let f3 = self.world.light_table()[Self::light_at(world, x, y, z, Self::client_skylight_subtracted(&self.world)) as usize];
        let f4 = render_distance as f32 / 32.0;
        let f2 = f3 * (1.0 - f4) + f4;
        self.fog1 += (f2 - self.fog1) * 0.1;
        self.cloud_ticks += 1;
    }

    /// `EntityRenderer.addRainParticles`, logo depois do `++rendererUpdateCount` do tick.
    pub fn rain_fx(&mut self, world: &World, table: &BlockTable, feet: [f64; 3], fancy: bool, setting: i32) -> Vec<RainFx> {
        if !(self.vis.rain && self.vis.weather) {
            return Vec::new();
        }
        let tick = self.renderer_ticks;
        let strength = self.world.rain_strength();
        add_rain_particles(world, table, tick, feet, strength, fancy, setting, &mut self.rain_sound_counter)
    }

    /// `World.getLightFromNeighbors` sem a regra dos blocos que olham os vizinhos.
    /// `skylightSubtracted` do `WorldClient`: só o construtor calcula (`calculateInitialSkylight`, com o `WorldInfo`
    /// novo: hora 0, sem chuva); quem atualiza a cada tick é o `WorldServer`. No cliente ele fica o da hora 0 da
    /// dimensão (0 na superfície), então ao pôr do sol a névoa NÃO escurece pela luz do local (o OptiFine rodado
    /// mostra a névoa do pôr do sol com o brilho 1).
    fn client_skylight_subtracted(w: &SkyWorld) -> i32 {
        SkyWorld { dimension: w.dimension, flat: w.flat, ..Default::default() }.skylight_subtracted(1.0)
    }

    fn light_at(world: &World, x: i32, y: i32, z: i32, subtracted: i32) -> i32 {
        if !(0..256).contains(&y) {
            return 15;
        }
        let Some(col) = world.columns.get(&(x >> 4, z >> 4)) else { return 0 };
        match &col.sections[(y >> 4) as usize] {
            Some(s) => {
                let l = s.light(Section::index(x & 15, y & 15, z & 15)) as i32;
                let (sky, blk) = (l >> 4, l & 15);
                blk.max(if world.has_sky { sky - subtracted } else { 0 }).clamp(0, 15)
            }
            None => 15 - subtracted.min(15),
        }
    }

    /// `ActiveRenderInfo.getBlockAtEntityViewpoint`.
    fn medium_at(world: &World, p: [f64; 3]) -> Medium {
        let mat = |s: u16| match s >> 4 {
            8 | 9 => Medium::Water,
            10 | 11 => Medium::Lava,
            _ => Medium::Air,
        };
        let (x, y, z) = (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32);
        let s = world.block(x, y, z);
        let m = mat(s);
        if m != Medium::Air {
            let meta = (s & 15) as i32;
            let lh = ((if meta >= 8 { 0 } else { meta }) + 1) as f32 / 9.0 - 0.11111111;
            if p[1] >= (y + 1) as f64 - lh as f64 {
                return mat(world.block(x, y + 1, z));
            }
        }
        m
    }

    /// `sky::lightmap` só quando alguma entrada mudou: tempo, clima e cintilar andam no tick, então a maioria dos quadros reaproveita.
    fn lightmap(&mut self, gamma: f32, night_vision: Option<i32>, pt: f32) -> [[u8; 3]; 256] {
        let chave = chave_luz(&self.world, self.flicker, gamma, night_vision, pt);
        if let Some((k, lm)) = &self.lm {
            if *k == chave {
                return *lm;
            }
        }
        let lm = sky::lightmap(&self.world, self.flicker, gamma, night_vision, pt);
        self.lm = Some((chave, lm));
        lm
    }

    /// Tudo que o renderizador precisa neste quadro.
    pub fn frame(&mut self, world: &World, i: &FrameIn) -> FrameOut {
        let w = self.world;
        let pt = i.pt;
        let eye = [i.feet[0], i.feet[1] + i.eye_height, i.feet[2]];
        let angle = w.celestial_angle(pt);
        // World.getSkyColorBody: o bloco dos pés da entidade (posX, posY, posZ), não o do olho.
        let (bx, by, bz) = (i.feet[0].floor() as i32, i.feet[1].floor() as i32, i.feet[2].floor() as i32);
        let radius = sky::sky_blend_radius(i.render_distance, i.fancy);
        let key = (bx, by, bz, radius, world.biome_rev);
        let rgb = match self.blend {
            Some((k, c)) if k == key => c,
            _ => {
                let c = sky::sky_blend_color(bx, by, bz, radius, &|x, z| world.biome_at(x, z));
                self.blend = Some((key, c));
                c
            }
        };
        let sky_color = w.sky_color(angle, rgb, pt);
        let medium = Self::medium_at(world, eye);
        let far = (i.render_distance * 16) as f32;
        let fog_color = sky::update_fog_color(&FogIn {
            w: &w,
            pt,
            render_distance_chunks: i.render_distance,
            look: sky::look_vector(i.pitch, i.yaw),
            sky: sky_color,
            medium,
            fx: i.fx,
            smooth_brightness: self.fog2 + (self.fog1 - self.fog2) * pt,
            eye_y: i.feet[1],
        });
        // mod_fog: na água e na lava vale a névoa do ar; ofFogType:3 tira a névoa do ar (a cegueira continua).
        let vis = self.vis;
        let fog_medium = match medium {
            Medium::Water if !vis.water_fog => Medium::Air,
            Medium::Lava if !vis.lava_fog => Medium::Air,
            m => m,
        };
        let no_fog = !vis.fog && fog_medium == Medium::Air && i.fx.blindness.is_none();
        let (ex, ez) = (i.feet[0] as i32, i.feet[2] as i32);
        let sky = Sky {
            fog_color,
            fog_world: fog_uniform(sky::setup_fog(0, far.max(i.lod_far), &w, fog_medium, &i.fx, ex, ez), no_fog),
            // O `ofFogType:3` do OptiFine só desliga a névoa do terreno e das entidades (`RenderGlobal.renderEntities`
            // e `renderBlockLayer` chamam `disableFog` com `isFogOff`); o `renderSky` segue com o `setupFog(-1)`.
            // Sem ela o plano escuro do horizonte (`glSkyList2` na altura do horizonte) sai chapado até a borda e
            // cobre a metade de baixo do céu do pacote, em vez de sumir na cor da névoa.
            fog_sky: fog_uniform(sky::setup_fog(-1, far, &w, fog_medium, &i.fx, ex, ez), false),
            lightmap: self.lightmap(i.gamma, i.fx.night_vision, pt),
            fog_radial: vis.fog_radial,
        };

        // As listas do quadro anterior (se o jogo devolveu): mesma memória, sem alocar.
        let [mut sky_list, mut weather, mut late] = std::mem::take(&mut self.listas);
        for l in [&mut sky_list, &mut weather, &mut late] {
            l.clear();
        }
        if i.render_distance >= 4 {
            let custom = vis.custom_sky && self.custom_sky.has_layers(w.dimension);
            let layers = if custom {
                // CustomSky.renderSky: o bloco da câmera é o `getPosition` (posY + 0,5) da posição do tick.
                let spot = crate::custom_sky::Spot {
                    biome: world.biome_at(i.pos[0].floor() as i32, i.pos[2].floor() as i32),
                    y: (i.pos[1] + 0.5).floor() as i32,
                };
                let e = crate::custom_sky::Eval::new(w.dimension, w.time, angle, w.rain_strength(), w.thunder_strength(), spot);
                self.custom_sky.frame(&e, std::time::Instant::now())
            } else {
                &[]
            };
            sky_draws(&SkyFrame {
                dimension: w.dimension,
                surface: w.is_surface(),
                sky_colored: w.is_sky_colored(),
                sky_color,
                angle,
                rain: w.rain_strength(),
                star_brightness: w.star_brightness(angle),
                moon_phase: w.moon_phase(),
                sunrise: w.sunrise_colors(angle),
                eye_above_horizon: eye[1] - w.horizon(),
                render_distance: i.render_distance,
                layers,
                has_layers: custom,
                sky_on: vis.sky,
                stars_on: vis.stars,
                sun_moon_on: vis.sun_moon,
                full_sky: vis.full_sky,
            }, &mut sky_list);
            if i.clouds != 0 && vis.clouds && w.is_surface() {
                cloud_draws(&CloudFrame {
                    mode: i.clouds as u8,
                    color: w.cloud_color(angle),
                    eye_y: i.feet[1] as f32,
                    cloud_height: w.cloud_height(),
                    ticks: (self.cloud_ticks as f32 + pt) as f64,
                    x: i.feet[0],
                    z: i.feet[2],
                }, if eye[1] < 128.0 { &mut sky_list } else { &mut late });
            }
        }
        if vis.rain && vis.weather {
            weather_draws(
                &WeatherFrame { strength: w.rain_strength(), fancy: i.fancy, ticks: self.renderer_ticks, pt, pos: i.pos, feet: i.feet, lightmap: &sky.lightmap },
                &Ww(world),
                &mut weather,
            );
        }
        // `orientCamera` termina com `translate(0, -eyeHeight, 0)`: o mundo, o céu e as nuvens do Java
        // ficam com a origem nos pés e a câmera na altura dos olhos.
        let shift = Mat4::from_translation(Vec3::new(0.0, -i.eye_height as f32, 0.0));
        for d in sky_list.iter_mut().chain(late.iter_mut()).chain(weather.iter_mut()) {
            d.model = shift * d.model;
        }
        FrameOut { sky, sky_draws: sky_list, weather_draws: weather, late_draws: late, sky_color }
    }

    /// Devolve as listas do quadro (depois do render) para o próximo `frame` reaproveitar.
    pub fn reciclar(&mut self, sky_draws: SkyList, weather_draws: SkyList, late_draws: SkyList) {
        self.listas = [sky_draws, weather_draws, late_draws];
    }
}

#[cfg(test)]
mod testes_luz {
    use super::*;

    fn sorteio(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    fn f(s: &mut u64) -> f32 {
        (sorteio(s) % 10_000) as f32 / 10_000.0
    }

    /// Estado aleatório; devolve (atmosfera, gama, visão noturna, pt).
    fn estado(s: &mut u64) -> (Atmosphere, f32, Option<i32>, f32) {
        let mut a = Atmosphere::default();
        a.world.dimension = (sorteio(s) % 3) as i32 - 1;
        a.world.time = (sorteio(s) % 100_000) as i64;
        a.world.rain = f(s);
        a.world.thunder = f(s);
        a.world.lightning = (sorteio(s) % 3) as i32;
        a.flicker = f(s) * 2.0 - 1.0;
        let nv = [None, Some(0), Some(100), Some(200), Some(201), Some(500)][(sorteio(s) % 6) as usize];
        (a, f(s) * 4.0, nv, f(s))
    }

    #[test]
    fn cache_igual_ao_recalculo_em_mil_estados() {
        let mut s = 0x9E3779B97F4A7C15u64;
        for _ in 0..1500 {
            let (mut a, gama, nv, pt) = estado(&mut s);
            let esperado = sky::lightmap(&a.world, a.flicker, gama, nv, pt);
            assert_eq!(a.lightmap(gama, nv, pt), esperado, "primeira (erro de cache)");
            assert_eq!(a.lightmap(gama, nv, pt), esperado, "repetição (acerto)");
            // pt diferente: só pode reaproveitar se o mapa não depende dele.
            let pt2 = f(&mut s);
            assert_eq!(a.lightmap(gama, nv, pt2), sky::lightmap(&a.world, a.flicker, gama, nv, pt2));
            // Um campo por vez: cada um tem que invalidar o cache.
            a.world.time += 6000;
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            a.world.rain = 1.0 - a.world.rain;
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            a.world.thunder = 1.0 - a.world.thunder;
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            a.world.lightning = 2 - a.world.lightning;
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            a.world.dimension = if a.world.dimension == 1 { 0 } else { 1 };
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            a.flicker += 0.37;
            assert_eq!(a.lightmap(gama, nv, pt), sky::lightmap(&a.world, a.flicker, gama, nv, pt));
            assert_eq!(a.lightmap(gama + 0.5, nv, pt), sky::lightmap(&a.world, a.flicker, gama + 0.5, nv, pt));
            assert_eq!(a.lightmap(gama, Some(50), pt), sky::lightmap(&a.world, a.flicker, gama, Some(50), pt));
        }
    }

    #[test]
    fn pt_so_entra_na_chave_com_visao_noturna_piscando() {
        let w = SkyWorld::default();
        assert_eq!(chave_luz(&w, 0.0, 1.0, None, 0.2), chave_luz(&w, 0.0, 1.0, None, 0.8));
        assert_eq!(chave_luz(&w, 0.0, 1.0, Some(201), 0.2), chave_luz(&w, 0.0, 1.0, Some(201), 0.8));
        assert_ne!(chave_luz(&w, 0.0, 1.0, Some(200), 0.2), chave_luz(&w, 0.0, 1.0, Some(200), 0.8));
    }
}
