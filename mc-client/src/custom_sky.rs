//! Céu do pacote de recursos: o `CustomSky`/`CustomSkyLayer` do OptiFine 1.8.9 HD U M5 (formato do Better Skies
//! do MCPatcher). Cada `mcpatcher/sky/world<N>/sky<i>.properties` (i = 1, 2, ... até o primeiro que faltar) é
//! uma camada desenhada depois do domo, com brilho pelo horário (`startFadeIn`...`endFadeOut`), pelo clima e,
//! opcionalmente, pelo bioma e altura da câmera. O M5 só procura em `mcpatcher/` (a pasta `optifine/` é das
//! versões novas do OptiFine).

use std::collections::HashMap;
use std::time::Instant;

use glam::{Mat4, Vec3};
use image::RgbaImage;
use mc_render::resources::Jar;
use mc_render::skygeo::{SkyBlend, SkyLayer};

/// `new CustomSkyLayer[10][0]`: mundos 0 a 9 (o índice é o id da dimensão).
const WORLDS: usize = 10;
/// `for (int i = 1; i < 1000; ++i)`.
const MAX_LAYER: u32 = 1000;
const DAY: i32 = 24000;
/// `CustomSkyLayer.DEFAULT_AXIS` (já no espaço do `rotate`, o eixo sul da documentação).
const DEFAULT_AXIS: Vec3 = Vec3::X;
/// Brilho abaixo disto não desenha (`brightness < 1.0E-4F`).
const MIN_BRIGHTNESS: f32 = 1.0e-4;

/// `RangeListInt`: faixas `a-b` ou números soltos, separados por espaço ou vírgula.
#[derive(Clone, Debug, PartialEq)]
struct Ranges(Vec<(i32, i32)>);

impl Ranges {
    /// `ConnectedParser.parseRangeListInt`: uma parte inválida anula a lista inteira.
    fn parse(s: Option<&str>) -> Option<Self> {
        let parts: Vec<&str> = s?.split([' ', ',']).filter(|p| !p.is_empty()).collect();
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            let num = |t: &str| t.trim().parse::<i32>().ok().filter(|v| *v >= 0);
            let r = if p.contains('-') {
                let t: Vec<&str> = p.split('-').filter(|t| !t.is_empty()).collect();
                match t.as_slice() {
                    // `RangeInt`: guarda o menor e o maior, em qualquer ordem.
                    [a, b] => {
                        let (a, b) = (num(a)?, num(b)?);
                        (a.min(b), a.max(b))
                    }
                    _ => return None,
                }
            } else {
                let v = num(p)?;
                (v, v)
            };
            out.push(r);
        }
        Some(Self(out))
    }

    fn contains(&self, v: i32) -> bool {
        self.0.iter().any(|&(a, b)| v >= a && v <= b)
    }
}

/// `SmoothFloat`: aproxima o valor com o tempo de transição (em segundos), pelo relógio real.
#[derive(Clone, Copy, Debug)]
struct Smooth {
    last: f32,
    at: Instant,
}

impl Smooth {
    /// `SmoothFloat.getSmoothValue(valPrev, value, timeDeltaSec, timeFadeSec)`.
    fn step(prev: f32, value: f32, dt: f32, fade: f32) -> f32 {
        if dt <= 0.0 {
            return prev;
        }
        let delta = value - prev;
        if fade > 0.0 && dt < fade && delta.abs() > 1.0e-6 {
            let updates = fade / dt;
            let k = 4.61 - 1.0 / (0.13 + updates / 10.0);
            prev + delta * (dt / fade * k).clamp(0.0, 1.0)
        } else {
            value
        }
    }

    fn get(&mut self, value: f32, fade: f32, now: Instant) -> f32 {
        // Segundos com fração: truncar em ms a cada quadro perderia tempo (o Java guarda o ms absoluto).
        let dt = now.saturating_duration_since(self.at).as_secs_f32();
        self.last = Self::step(self.last, value, dt, fade);
        self.at = now;
        self.last
    }
}

/// Uma camada válida (`CustomSkyLayer` depois do `isValid`).
#[derive(Clone, Debug)]
struct Layer {
    tex: u8,
    start_fade_in: i32,
    end_fade_in: i32,
    start_fade_out: i32,
    end_fade_out: i32,
    blend: SkyBlend,
    replace: bool,
    rotate: bool,
    speed: f32,
    axis: Vec3,
    days: Option<Ranges>,
    days_loop: i32,
    /// Limpo, chuva, trovão.
    weather: [bool; 3],
    biomes: Option<Vec<u8>>,
    heights: Option<Ranges>,
    transition: f32,
    smooth: Option<Smooth>,
}

/// `normalizeTime`.
fn norm(t: i32) -> i32 {
    t.rem_euclid(DAY)
}

/// `timeBetween`: intervalo fechado, dando a volta na meia-noite do jogo.
fn between(t: i32, start: i32, end: i32) -> bool {
    if start <= end {
        t >= start && t <= end
    } else {
        t >= start || t <= end
    }
}

/// `parseTime`: `hh:mm` -> ticks do dia (6:00 = 0); -1 se inválido.
fn parse_time(s: Option<&str>) -> i32 {
    let Some(s) = s else { return -1 };
    let t: Vec<&str> = s.split(':').filter(|t| !t.is_empty()).collect();
    let [h, m] = t.as_slice() else { return -1 };
    let (Ok(h), Ok(m)) = (h.trim().parse::<i32>(), m.trim().parse::<i32>()) else { return -1 };
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return -1;
    }
    let h = (h - 6).rem_euclid(24);
    h * 1000 + (m as f64 / 60.0 * 1000.0) as i32
}

/// `Blender.parseBlend`: (mistura, `replace`); o padrão e o desconhecido são `add`.
fn parse_blend(s: Option<&str>) -> (SkyBlend, bool) {
    match s.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("alpha") => (SkyBlend::Alpha, false),
        Some("subtract") => (SkyBlend::Subtract, false),
        Some("multiply") => (SkyBlend::Multiply, false),
        Some("dodge") => (SkyBlend::Dodge, false),
        Some("burn") => (SkyBlend::Burn, false),
        Some("screen") => (SkyBlend::Screen, false),
        Some("overlay") => (SkyBlend::Overlay, false),
        Some("replace") => (SkyBlend::Opaque, true),
        _ => (SkyBlend::Additive, false),
    }
}

fn parse_bool(s: Option<&str>, def: bool) -> bool {
    match s.map(str::to_lowercase).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => def,
    }
}

fn parse_float(s: Option<&str>, def: f32) -> f32 {
    s.and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(def)
}

/// `parseAxis`: três números de -1 a 1, não todos zero; vira `(z, y, -x)` para o `rotate`.
fn parse_axis(s: Option<&str>) -> Vec3 {
    let Some(s) = s else { return DEFAULT_AXIS };
    let t: Vec<&str> = s.split(' ').filter(|t| !t.is_empty()).collect();
    let [x, y, z] = t.as_slice() else { return DEFAULT_AXIS };
    let f = |v: &str| v.trim().parse::<f32>().ok().filter(|v| (-1.0..=1.0).contains(v));
    let (Some(x), Some(y), Some(z)) = (f(x), f(y), f(z)) else { return DEFAULT_AXIS };
    if x * x + y * y + z * z < 1.0e-5 {
        return DEFAULT_AXIS;
    }
    Vec3::new(z, y, -x)
}

/// `ConnectedParser.parseBiomes`: nomes do `BiomeGenBase` sem espaços (sem diferença de maiúsculas), `nether`
/// para o Hell, e `!` no começo inverte a lista. Nome desconhecido fica de fora.
fn parse_biomes(s: Option<&str>) -> Option<Vec<u8>> {
    let s = s?.trim();
    let (neg, s) = match s.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let all = mc_world::gen_biomes::BIOMES;
    let find = |name: &str| -> Option<u8> {
        let name = name.to_lowercase();
        if name == "nether" {
            return Some(8);
        }
        all.iter().find(|b| b.1.replace(' ', "").to_lowercase() == name).map(|b| b.0)
    };
    let list: Vec<u8> = s.split(' ').filter(|t| !t.is_empty()).filter_map(|t| {
        let b = find(t);
        if b.is_none() {
            eprintln!("céu do pacote: bioma desconhecido: {t}");
        }
        b
    }).collect();
    Some(if neg { all.iter().map(|b| b.0).filter(|id| !list.contains(id)).collect() } else { list })
}

/// `TextureUtils.fixResourcePath` + `ResourceLocation`: caminho do arquivo no pacote (`assets/<ns>/<path>`).
fn resolve_source(source: &str, base: &str) -> String {
    let path = if let Some(p) = source.strip_prefix("assets/minecraft/") {
        p.to_string()
    } else if let Some(p) = source.strip_prefix("./") {
        format!("{}/{p}", base.trim_end_matches('/'))
    } else {
        let s = source.strip_prefix("/~").map_or(source.to_string(), |p| format!("~{p}"));
        if let Some(p) = s.strip_prefix("~/") {
            format!("mcpatcher/{p}")
        } else if let Some(p) = s.strip_prefix('/') {
            format!("mcpatcher/{p}")
        } else {
            s
        }
    };
    match path.split_once(':') {
        Some((ns, p)) => format!("assets/{ns}/{p}"),
        None => format!("assets/minecraft/{path}"),
    }
}

impl Layer {
    /// `new CustomSkyLayer(props, defSource)` + `isValid`. Devolve a camada e o arquivo da textura.
    fn parse(p: &HashMap<&str, &str>, def_source: &str, props_path: &str) -> Result<(Self, String), String> {
        let get = |k: &str| p.get(k).copied();
        let source = get("source").unwrap_or(def_source);
        let base = props_path.rsplit_once('/').map_or("", |(b, _)| b);
        let (blend, replace) = parse_blend(get("blend"));
        let weather: Vec<String> = get("weather").unwrap_or("clear").split(' ').filter(|t| !t.is_empty()).map(str::to_string).collect();
        let mut l = Self {
            tex: 0,
            start_fade_in: parse_time(get("startFadeIn")),
            end_fade_in: parse_time(get("endFadeIn")),
            start_fade_out: parse_time(get("startFadeOut")),
            end_fade_out: parse_time(get("endFadeOut")),
            blend,
            replace,
            rotate: parse_bool(get("rotate"), true),
            speed: parse_float(get("speed"), 1.0),
            axis: parse_axis(get("axis")),
            days: Ranges::parse(get("days")),
            days_loop: get("daysLoop").and_then(|s| s.trim().parse::<i32>().ok()).filter(|v| *v >= 0).unwrap_or(8),
            weather: ["clear", "rain", "thunder"].map(|w| weather.iter().any(|t| t == w)),
            biomes: parse_biomes(get("biomes")),
            heights: Ranges::parse(get("heights")),
            transition: parse_float(get("transition"), 1.0),
            smooth: None,
        };
        if l.start_fade_in < 0 || l.end_fade_in < 0 || l.end_fade_out < 0 {
            return Err("horários inválidos: startFadeIn, endFadeIn e endFadeOut são obrigatórios".into());
        }
        let fade_in = norm(l.end_fade_in - l.start_fade_in);
        if l.start_fade_out < 0 {
            l.start_fade_out = norm(l.end_fade_out - fade_in);
            if between(l.start_fade_out, l.start_fade_in, l.end_fade_in) {
                l.start_fade_out = l.end_fade_in;
            }
        }
        let sum = fade_in + norm(l.start_fade_out - l.end_fade_in) + norm(l.end_fade_out - l.start_fade_out) + norm(l.start_fade_in - l.end_fade_out);
        if sum != DAY {
            return Err(format!("fadeIn/fadeOut não somam 24h: {sum}"));
        }
        if l.speed < 0.0 {
            return Err(format!("speed inválido: {}", l.speed));
        }
        if l.days_loop <= 0 {
            return Err(format!("daysLoop inválido: {}", l.days_loop));
        }
        Ok((l, resolve_source(source, base)))
    }

    /// `isActive` (sem o reinício da transição, que é do `CustomSky`).
    fn active(&self, time: i64, time_of_day: i32) -> bool {
        if between(time_of_day, self.end_fade_out, self.start_fade_in) {
            return false;
        }
        if let Some(days) = &self.days {
            let lp = (DAY as i64) * self.days_loop as i64;
            let shift = (time - self.start_fade_in as i64).rem_euclid(lp);
            let day = (shift / DAY as i64) as i32 % self.days_loop;
            if !days.contains(day) {
                return false;
            }
        }
        true
    }

    /// `getFadeBrightness`.
    fn fade(&self, t: i32) -> f32 {
        if between(t, self.start_fade_in, self.end_fade_in) {
            norm(t - self.start_fade_in) as f32 / norm(self.end_fade_in - self.start_fade_in) as f32
        } else if between(t, self.end_fade_in, self.start_fade_out) {
            1.0
        } else if between(t, self.start_fade_out, self.end_fade_out) {
            1.0 - norm(t - self.start_fade_out) as f32 / norm(self.end_fade_out - self.start_fade_out) as f32
        } else {
            0.0
        }
    }

    /// `getWeatherBrightness` (`thunder` já dividido pela chuva, como o `CustomSky.renderSky`).
    fn weather(&self, rain: f32, thunder: f32) -> f32 {
        let parts = [1.0 - rain, rain - thunder, thunder];
        (0..3).filter(|&i| self.weather[i]).map(|i| parts[i]).sum::<f32>().clamp(0.0, 1.0)
    }

    /// `getPositionBrightness`: 1 sem `biomes`/`heights`; senão 0 ou 1, suavizado pela `transition`.
    fn position(&mut self, at: &Spot, now: Instant) -> f32 {
        if self.biomes.is_none() && self.heights.is_none() {
            return 1.0;
        }
        let ok = self.biomes.as_ref().is_none_or(|b| b.contains(&at.biome)) && self.heights.as_ref().is_none_or(|h| h.contains(at.y));
        let raw = if ok { 1.0 } else { 0.0 };
        let fade = self.transition;
        self.smooth.get_or_insert(Smooth { last: raw, at: now }).get(raw, fade, now)
    }

    /// `render`: o brilho final e a rotação, ou `None` quando nem desenha.
    fn evaluate(&mut self, e: &Eval, now: Instant) -> Option<SkyLayer> {
        let brightness = (self.position(&e.spot, now) * self.weather(e.rain, e.thunder) * self.fade(e.time_of_day)).clamp(0.0, 1.0);
        if brightness < MIN_BRIGHTNESS {
            return None;
        }
        let rotation = if self.rotate {
            let mut day_start = 0.0f32;
            if self.speed != self.speed.round() {
                let world_day = (e.time + 18000) / DAY as i64;
                let per_day = (self.speed % 1.0) as f64;
                day_start = (world_day as f64 * per_day % 1.0) as f32;
            }
            // glRotatef normaliza o eixo.
            Mat4::from_axis_angle(self.axis.normalize(), (360.0 * (day_start + e.angle * self.speed)).to_radians())
        } else {
            Mat4::IDENTITY
        };
        Some(SkyLayer { tex: self.tex, blend: self.blend, replace: self.replace, brightness, rotation })
    }
}

/// Bloco da câmera (`renderViewEntity.getPosition()`): o bioma da coluna e a altura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub biome: u8,
    pub y: i32,
}

/// O que o `CustomSky.renderSky` lê do mundo neste quadro.
pub struct Eval {
    pub dimension: i32,
    /// `getWorldTime`.
    pub time: i64,
    pub time_of_day: i32,
    /// `getCelestialAngle(partialTicks)`.
    pub angle: f32,
    pub rain: f32,
    /// `getThunderStrength / getRainStrength` (o bruto quando chove).
    pub thunder: f32,
    pub spot: Spot,
}

impl Eval {
    pub fn new(dimension: i32, time: i64, angle: f32, rain: f32, thunder_strength: f32, spot: Spot) -> Self {
        let thunder = if rain > 0.0 { thunder_strength / rain } else { thunder_strength };
        Self { dimension, time, time_of_day: (time % DAY as i64) as i32, angle, rain, thunder, spot }
    }
}

/// As camadas de cada mundo e as do quadro atual (memória reaproveitada, sem alocar por quadro).
#[derive(Default)]
pub struct CustomSky {
    worlds: Vec<Vec<Layer>>,
    out: Vec<SkyLayer>,
    /// Dimensão do último quadro: ao mudar, as transições recomeçam (`isActive` com outro `World`).
    last_dimension: Option<i32>,
}

impl CustomSky {
    /// `CustomSky.readCustomSkies`. Devolve também as texturas na ordem dos índices (`SkyTex::Custom`); a mesma
    /// imagem usada por várias camadas é carregada uma vez.
    pub fn load(jar: &mut Jar) -> (Self, Vec<RgbaImage>) {
        let mut sky = Self::default();
        let mut textures: Vec<RgbaImage> = Vec::new();
        let mut by_path: HashMap<String, u8> = HashMap::new();
        let mut last_world = None;
        let mut worlds: Vec<Vec<Layer>> = vec![Vec::new(); WORLDS];
        for (w, layers) in worlds.iter_mut().enumerate() {
            let prefix = format!("mcpatcher/sky/world{w}/sky");
            for i in 1..MAX_LAYER {
                let path = format!("{prefix}{i}.properties");
                let Some(data) = jar.bytes(&format!("assets/minecraft/{path}")) else { break };
                let text = String::from_utf8_lossy(&data);
                let props = crate::properties::parse(&text);
                let (mut layer, file) = match Layer::parse(&props, &format!("{prefix}{i}.png"), &path) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("céu do pacote: {path}: {e}");
                        continue;
                    }
                };
                let tex = match by_path.get(&file) {
                    Some(&t) => t,
                    None => {
                        let Some(img) = jar.png(&file) else {
                            eprintln!("céu do pacote: textura não encontrada: {file}");
                            continue;
                        };
                        let Ok(t) = u8::try_from(textures.len()) else {
                            eprintln!("céu do pacote: texturas demais, {file} ignorada");
                            continue;
                        };
                        textures.push(img);
                        by_path.insert(file, t);
                        t
                    }
                };
                layer.tex = tex;
                layers.push(layer);
            }
            if !layers.is_empty() {
                last_world = Some(w);
            }
        }
        if let Some(last) = last_world {
            worlds.truncate(last + 1);
            sky.worlds = worlds;
            let n: usize = sky.worlds.iter().map(Vec::len).sum();
            println!("céu do pacote: {n} camadas, {} texturas", textures.len());
        }
        (sky, textures)
    }

    /// `CustomSky.hasSkyLayers`.
    pub fn has_layers(&self, dimension: i32) -> bool {
        usize::try_from(dimension).ok().and_then(|d| self.worlds.get(d)).is_some_and(|l| !l.is_empty())
    }

    /// `CustomSky.renderSky`: as camadas ativas deste quadro, em ordem.
    pub fn frame(&mut self, e: &Eval, now: Instant) -> &[SkyLayer] {
        self.out.clear();
        if self.last_dimension != Some(e.dimension) {
            self.last_dimension = Some(e.dimension);
            self.worlds.iter_mut().flatten().for_each(|l| l.smooth = None);
        }
        let Some(layers) = usize::try_from(e.dimension).ok().and_then(|d| self.worlds.get_mut(d)) else { return &self.out };
        for l in layers.iter_mut() {
            if !l.active(e.time, e.time_of_day) {
                continue;
            }
            if let Some(s) = l.evaluate(e, now) {
                self.out.push(s);
            }
        }
        &self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sky2.properties` do FruitFul 32x (o céu de dia, com a textura `sky1.png`).
    const FRUITFUL_DIA: &str = "startFadeIn=5:30\nendFadeIn=6:00\nstartFadeOut=17:50\nendFadeOut=18:40\nblend=replace\nrotate=true\naxis=0.0 -0.2 0.0\nsource=./sky1.png\n";
    const PATH: &str = "mcpatcher/sky/world0/sky2.properties";

    fn layer(text: &str) -> Layer {
        let p = crate::properties::parse(text);
        Layer::parse(&p, "mcpatcher/sky/world0/sky2.png", PATH).unwrap().0
    }

    fn eval(time: i64, rain: f32, thunder: f32) -> Eval {
        Eval::new(0, time, 0.25, rain, thunder, Spot { biome: 1, y: 70 })
    }

    #[test]
    fn horario_vira_tick_do_dia_como_o_parse_time() {
        assert_eq!(parse_time(Some("6:00")), 0);
        assert_eq!(parse_time(Some("12:00")), 6000);
        assert_eq!(parse_time(Some("0:00")), 18000);
        // 4:50 -> (4 - 6 + 24) * 1000 + 50/60 * 1000 = 22833 (truncado).
        assert_eq!(parse_time(Some("4:50")), 22833);
        assert_eq!(parse_time(Some("5:25")), 23416);
        for bad in ["24:00", "5:60", "5", "a:b", "-1:00"] {
            assert_eq!(parse_time(Some(bad)), -1, "{bad}");
        }
        assert_eq!(parse_time(None), -1);
    }

    #[test]
    fn camada_do_fruitful_le_e_valida() {
        let (l, file) = Layer::parse(&crate::properties::parse(FRUITFUL_DIA), "x", PATH).unwrap();
        assert_eq!(file, "assets/minecraft/mcpatcher/sky/world0/sky1.png");
        assert_eq!((l.start_fade_in, l.end_fade_in, l.start_fade_out, l.end_fade_out), (23500, 0, 11833, 12666));
        assert_eq!((l.blend, l.replace, l.rotate), (SkyBlend::Opaque, true, true));
        // axis=0.0 -0.2 0.0 -> (z, y, -x).
        assert_eq!(l.axis, Vec3::new(0.0, -0.2, 0.0));
        assert_eq!(l.weather, [true, false, false]);
    }

    #[test]
    fn brilho_pelo_horario_como_o_get_fade_brightness() {
        let l = layer(FRUITFUL_DIA);
        // Meio-dia: 1; no meio do fade in (5:45 = 23750): 0,5; no meio do fade out; de noite: inativa.
        assert_eq!(l.fade(6000), 1.0);
        assert!((l.fade(23750) - 0.5).abs() < 1e-6);
        let mid = (11833 + 12666) / 2;
        assert!((l.fade(mid) - (1.0 - (mid - 11833) as f32 / 833.0)).abs() < 1e-6);
        assert!(l.active(6000, 6000));
        assert!(!l.active(18000, 18000));
        // Os extremos do intervalo apagado também contam como apagados (timeBetween é fechado).
        assert!(!l.active(12666, 12666) && !l.active(23500, 23500));
    }

    #[test]
    fn start_fade_out_ausente_sai_dos_outros_tres() {
        // A documentação: o startFadeOut é determinado pelo fade in de mesma duração antes do endFadeOut.
        let l = layer("startFadeIn=5:00\nendFadeIn=6:00\nendFadeOut=19:00\n");
        assert_eq!(l.start_fade_out, norm(13000 - 1000));
        // Horários fora de ordem não somam 24h: camada recusada.
        let p = crate::properties::parse("startFadeIn=6:00\nendFadeIn=5:00\nstartFadeOut=7:00\nendFadeOut=8:00\n");
        assert!(Layer::parse(&p, "x", PATH).is_err());
        assert!(Layer::parse(&crate::properties::parse("endFadeIn=6:00\nendFadeOut=8:00\n"), "x", PATH).is_err());
    }

    #[test]
    fn clima_como_o_get_weather_brightness() {
        let clear = layer(FRUITFUL_DIA);
        assert_eq!(clear.weather(0.0, 0.0), 1.0);
        assert!((clear.weather(0.75, 0.0) - 0.25).abs() < 1e-6);
        let rain = layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\nweather=rain thunder\n");
        assert_eq!(rain.weather(1.0, 1.0), 1.0);
        assert_eq!(rain.weather(0.0, 0.0), 0.0);
        // Chovendo forte: o brilho do dia limpo some e a camada aparece inteira.
        let mut l = layer(FRUITFUL_DIA);
        assert!(l.evaluate(&eval(6000, 1.0, 0.0), Instant::now()).is_none());
        // `thunder` do mundo vem multiplicado pela chuva; o Eval desfaz como o CustomSky.
        assert_eq!(Eval::new(0, 0, 0.0, 0.5, 0.25, Spot { biome: 0, y: 0 }).thunder, 0.5);
    }

    #[test]
    fn rotacao_pelo_angulo_e_pelo_eixo() {
        let mut l = layer(FRUITFUL_DIA);
        let s = l.evaluate(&eval(6000, 0.0, 0.0), Instant::now()).unwrap();
        // rotate(360 * 0,25, eixo (0, -0,2, 0) normalizado): 90° em volta de -Y.
        let want = Mat4::from_axis_angle(Vec3::NEG_Y, std::f32::consts::FRAC_PI_2);
        assert!(s.rotation.abs_diff_eq(want, 1e-5));
        assert_eq!((s.brightness, s.replace, s.tex), (1.0, true, 0));
        // rotate=false: identidade; speed fracionário soma a fração dos dias passados.
        let mut fixed = layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\nrotate=false\n");
        assert_eq!(fixed.evaluate(&eval(6000, 0.0, 0.0), Instant::now()).unwrap().rotation, Mat4::IDENTITY);
        let mut half = layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\nspeed=0.5\naxis=0 0 1\n");
        // Dia 1 ((30000 + 18000) / 24000 = 2): 2 * 0,5 = 1 -> fração 0; ângulo 0,25 x 0,5 = 0,125 volta.
        let r = half.evaluate(&Eval::new(0, 30000, 0.25, 0.0, 0.0, Spot { biome: 1, y: 70 }), Instant::now()).unwrap().rotation;
        assert!(r.abs_diff_eq(Mat4::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), 45f32.to_radians()), 1e-5));
    }

    #[test]
    fn eixo_invalido_volta_ao_padrao() {
        assert_eq!(parse_axis(None), DEFAULT_AXIS);
        assert_eq!(parse_axis(Some("0 0 0")), DEFAULT_AXIS);
        assert_eq!(parse_axis(Some("2 0 0")), DEFAULT_AXIS);
        assert_eq!(parse_axis(Some("0 1")), DEFAULT_AXIS);
        assert_eq!(parse_axis(Some("1 0 0")), Vec3::new(0.0, 0.0, -1.0));
    }

    #[test]
    fn caminho_da_textura_como_o_fix_resource_path() {
        let b = "mcpatcher/sky/world0";
        assert_eq!(resolve_source("./sky1.png", b), "assets/minecraft/mcpatcher/sky/world0/sky1.png");
        assert_eq!(resolve_source("~/sky/x.png", b), "assets/minecraft/mcpatcher/sky/x.png");
        assert_eq!(resolve_source("/~/sky/x.png", b), "assets/minecraft/mcpatcher/sky/x.png");
        assert_eq!(resolve_source("/sky/x.png", b), "assets/minecraft/mcpatcher/sky/x.png");
        assert_eq!(resolve_source("assets/minecraft/textures/a.png", b), "assets/minecraft/textures/a.png");
        assert_eq!(resolve_source("textures/a.png", b), "assets/minecraft/textures/a.png");
        assert_eq!(resolve_source("outro:sky/a.png", b), "assets/outro/sky/a.png");
    }

    #[test]
    fn faixas_e_biomas_como_o_connected_parser() {
        let r = Ranges::parse(Some("1-3 5,7-9")).unwrap();
        assert!(r.contains(2) && r.contains(5) && r.contains(9) && !r.contains(4) && !r.contains(10));
        // Uma parte inválida anula a lista toda (sem restrição).
        assert_eq!(Ranges::parse(Some("1-3 x")), None);
        assert_eq!(Ranges::parse(Some("1-2-3")), None);
        assert!(Ranges::parse(Some("100-50")).unwrap().contains(70));
        assert_eq!(parse_biomes(Some("Plains extremehills nether nada")), Some(vec![1, 3, 8]));
        let neg = parse_biomes(Some("!plains")).unwrap();
        assert!(!neg.contains(&1) && neg.contains(&0) && neg.len() == mc_world::gen_biomes::BIOMES.len() - 1);
    }

    #[test]
    fn dias_do_ciclo() {
        // days=0 com daysLoop=2: o dia conta a partir do startFadeIn (23500): o meio-dia 6000 ainda é o dia 1
        // do ciclo (6000 - 23500 < 0 soma 48000), o 30000 é o dia 0, o 54000 o 1 e o 78000 o 0 de novo.
        let l = layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\ndays=0\ndaysLoop=2\n");
        assert!(!l.active(6000, 6000));
        assert!(l.active(30000, 6000));
        assert!(!l.active(54000, 6000));
        assert!(l.active(78000, 6000));
        assert!(Layer::parse(&crate::properties::parse("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\ndaysLoop=0\n"), "x", PATH).is_err());
        // Negativo é "número inválido" no ConnectedParser.parseInt: vale o padrão 8.
        assert_eq!(layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\ndaysLoop=-3\n").days_loop, 8);
    }

    #[test]
    fn transicao_de_posicao_suaviza_com_o_tempo() {
        let mut l = layer("startFadeIn=5:30\nendFadeIn=6:00\nendFadeOut=18:40\nheights=0-64\ntransition=1\n");
        let t0 = Instant::now();
        let low = Spot { biome: 1, y: 40 };
        let high = Spot { biome: 1, y: 100 };
        assert_eq!(l.position(&low, t0), 1.0);
        // Sobe para fora da faixa: cai aos poucos (0,1 s de um fade de 1 s), não de uma vez.
        let v = l.position(&high, t0 + std::time::Duration::from_millis(100));
        assert!(v > 0.0 && v < 1.0, "{v}");
        let mut prev = v;
        for i in 2..12 {
            let v = l.position(&high, t0 + std::time::Duration::from_millis(100 * i));
            assert!(v <= prev);
            prev = v;
        }
        assert!(prev < 0.05, "{prev}");
        // Fórmula do SmoothFloat: dt >= fade pula direto para o valor.
        assert_eq!(Smooth::step(0.0, 1.0, 2.0, 1.0), 1.0);
        assert_eq!(Smooth::step(0.3, 1.0, 0.0, 1.0), 0.3);
    }

    /// As quatro camadas do FruitFul 32x (`sky1..4.properties`).
    fn fruitful() -> CustomSky {
        let rest = "blend=replace\nrotate=true\naxis=0.0 -0.2 0.0\n";
        let times = [("4:50", "5:05", "5:25", "5:40"), ("5:30", "6:00", "17:50", "18:40"), ("18:00", "18:15", "18:55", "19:10"), ("19:05", "19:20", "4:45", "5:00")];
        let layers = times.iter().map(|t| layer(&format!("startFadeIn={}\nendFadeIn={}\nstartFadeOut={}\nendFadeOut={}\n{rest}", t.0, t.1, t.2, t.3))).collect();
        CustomSky { worlds: vec![layers], ..Default::default() }
    }

    #[test]
    fn fruitful_tem_uma_camada_por_hora_e_duas_nas_viradas() {
        let mut sky = fruitful();
        let now = Instant::now();
        let mut n = |t: i64| sky.frame(&eval(t, 0.0, 0.0), now).len();
        // Meio-dia, meia-noite, e as viradas (5:35 = 23583: sky1 saindo e sky2 entrando; 18:05 = 12083).
        assert_eq!((n(6000), n(18000), n(23583), n(12083)), (1, 1, 2, 2));
    }

    /// Um quadro inteiro da atmosfera ao meio-dia com a config do Lohan (`ofFogType:3`, `ofSky:true`,
    /// `ofStars:false`, `ofSunMoon:false`, `ofCustomSky:true`), distância 10, pés na altura `y`.
    /// Com o Céu completo desligado: o céu igual ao OptiFine 1.8.9 (o que os testes abaixo conferem).
    fn quadro_do_lohan(y: f64, camadas: CustomSky) -> crate::atmosphere::FrameOut {
        quadro(y, camadas, false, None)
    }

    /// `quadro_do_lohan` com o Céu completo (`full_sky`) e a hora (`None` = a do `Atmosphere` novo).
    fn quadro(y: f64, camadas: CustomSky, full_sky: bool, hora: Option<i64>) -> crate::atmosphere::FrameOut {
        use crate::atmosphere::{Atmosphere, FrameIn};
        let mut a = Atmosphere::default();
        if let Some(t) = hora {
            a.set_time(t);
        }
        a.custom_sky = camadas;
        a.vis = crate::lzcfg::Visuals { fog: false, stars: false, sun_moon: false, full_sky, ..Default::default() };
        let world = mc_world::World::new(true);
        let feet = [0.5, y, 0.5];
        let i = FrameIn { pt: 0.0, feet, pos: feet, eye_height: 1.62, yaw: 0.0, pitch: 0.0, render_distance: 10, lod_far: 0.0, fancy: true, clouds: 0, gamma: 0.0, fx: Default::default() };
        a.frame(&world, &i)
    }

    /// Quanto da cor própria sobra num ponto do céu à distância `dist` (o `fog_mix` linear do shader do céu):
    /// 0 = só a cor da névoa.
    fn sobra_da_cor(fog: [f32; 4], dist: f32) -> f32 {
        assert!(fog[3] >= 0.0 && fog[3] < 0.5, "névoa do céu desligada ou exponencial: {fog:?}");
        ((fog[1] - dist) / (fog[1] - fog[0])).clamp(0.0, 1.0)
    }

    /// O plano escuro do horizonte (`glSkyList2` com `translate(0, -(d0 - 16), 0)`): o último desenho do céu.
    /// Devolve a altura dele e a distância da borda à frente do olhar (z = borda da grade, yaw 0), que é a mesma na névoa
    /// radial e na do plano do olho (o olho fica na origem do modelo).
    fn plano_escuro(out: &crate::atmosphere::FrameOut) -> (f32, f32) {
        let d = out.sky_draws.as_slice().last().expect("sem desenhos do céu");
        assert!(d.fog, "o plano escuro do horizonte tem névoa no RenderGlobal");
        let y = d.model.transform_point3(glam::Vec3::new(0.0, -16.0, 0.0)).y;
        (y, d.model.transform_point3(glam::Vec3::new(0.0, -16.0, mc_render::skygeo::sky_grid_half(10) as f32)).length())
    }

    #[test]
    fn nevoa_desligada_nao_tira_a_nevoa_do_ceu_no_alto() {
        // y = 93: olho 31,6 acima do horizonte (63). O plano escuro fica abaixo e some na névoa antes da borda.
        let out = quadro_do_lohan(93.0, fruitful());
        assert_eq!(out.sky.fog_world[3], -1.0, "o terreno continua sem névoa (ofFogType:3)");
        let fog = out.sky.fog_sky;
        assert_eq!((fog[0], fog[1]), (0.0, 160.0), "setupFog(-1): início 0, fim farPlaneDistance");
        let (y, borda) = plano_escuro(&out);
        assert!(y < 0.0, "plano escuro abaixo do olho: {y}");
        assert_eq!(sobra_da_cor(fog, borda), 0.0, "na borda (perto do horizonte) o plano é só névoa");
        assert!(sobra_da_cor(fog, -y) > 0.5, "logo abaixo do jogador o plano escuro aparece");
        // Acima do horizonte nada mudou: a camada do pacote vem sem névoa (o OptiFine desliga antes do CustomSky).
        let camadas: Vec<_> = out.sky_draws.as_slice().iter().filter(|d| matches!(d.tex, mc_render::skygeo::SkyTex::Custom(_))).collect();
        assert_eq!(camadas.len(), 1);
        assert!(!camadas[0].fog);
        // Sem o vazio preto: o olho está acima do horizonte.
        assert_eq!(out.sky_draws.as_slice().iter().filter(|d| d.fog).count(), 2, "domo de cima e plano escuro");
    }

    /// Triângulos de `d` (já com o `model`, olho na origem) de frente e de costas para o olho, na convenção do
    /// `GL_CULL_FACE` (frente anti-horária). Com `cull` os de costas não aparecem.
    fn frente_e_costas(d: &mc_render::skygeo::SkyDraw) -> (usize, usize) {
        let mut n = (0, 0);
        for t in d.verts.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| d.model.transform_point3(glam::Vec3::from(t[i].pos)));
            let normal = (b - a).cross(c - a);
            if normal.dot(-a) > 0.0 {
                n.0 += 1;
            } else {
                n.1 += 1;
            }
        }
        n
    }

    /// O que o olho vê de um quadro: os desenhos do céu (todos com cull, como o `renderSky`), o plano escuro e as
    /// camadas do pacote.
    fn conferir_cull(out: &crate::atmosphere::FrameOut) {
        let draws = out.sky_draws.as_slice();
        assert!(draws.iter().all(|d| d.cull), "o renderSky roda com GL_CULL_FACE ligado");
        // As faces das camadas do pacote são vistas de dentro: nenhuma some com o cull, em altura nenhuma.
        for d in draws.iter().filter(|d| matches!(d.tex, mc_render::skygeo::SkyTex::Custom(_))) {
            assert_eq!(frente_e_costas(d), (12, 0), "camada do pacote com face de costas");
        }
        // O domo de cima (o primeiro desenho) também é sempre de frente.
        assert_eq!(frente_e_costas(&draws[0]).1, 0);
    }

    #[test]
    fn plano_escuro_acima_do_horizonte_aparece_de_frente() {
        // Olho em 93 + 1,62 e logo acima do horizonte (63 + 1,62): o plano fica abaixo do olho, virado para ele.
        for y in [93.0, 63.0] {
            let out = quadro_do_lohan(y, fruitful());
            conferir_cull(&out);
            // ofFogType:3 não é a névoa fancy: distância no plano do olho (o degradê reto do OptiFine).
            assert!(!out.sky.fog_radial);
            let plano = out.sky_draws.as_slice().last().unwrap();
            assert_eq!(frente_e_costas(plano).1, 0, "y={y}: o plano escuro aparece embaixo do horizonte");
        }
    }

    #[test]
    fn abaixo_do_horizonte_o_plano_escuro_fica_de_costas_e_some() {
        // Olho abaixo de 63 (lobby do Mush em 53, e 20): o `translate(0, -(d0 - 16), 0)` leva o plano escuro para
        // ACIMA do olho. Ele é virado para cima (normal +y), então o olho vê as costas e o cull do Java o tira:
        // no OptiFine 1.8.9 (rodado de verdade) o céu do pacote aparece inteiro acima do horizonte. Sem o cull ele
        // cobria o alto do céu com o degradê da névoa.
        for y in [53.0 - 1.62, 20.0, 5.0] {
            let out = quadro_do_lohan(y, fruitful());
            conferir_cull(&out);
            let draws = out.sky_draws.as_slice();
            let (alt, _) = plano_escuro(&out);
            assert!(alt > 0.0, "y={y}: plano escuro acima do olho ({alt})");
            assert_eq!(frente_e_costas(draws.last().unwrap()).0, 0, "y={y}: o plano escuro tem de ficar todo de costas");
            // O vazio preto (plano em +12, abaixo do olho) continua de frente: embaixo do horizonte é preto.
            let vazio = &draws[draws.len() - 3];
            assert!(vazio.fog && vazio.verts.iter().all(|v| v.color == [0.0, 0.0, 0.0, 1.0]));
            assert_eq!(frente_e_costas(vazio).1, 0, "y={y}: o vazio preto fica de frente");
            // E a névoa do céu continua ligada (o OptiFine só tira a do terreno com ofFogType:3).
            assert!(out.sky.fog_sky[3] >= 0.0);
        }
    }

    /// Alturas dos pés da matriz de prints (olho 1,62 acima): de bem acima do horizonte (63) até perto da bedrock.
    const ALTURAS: [f64; 6] = [140.0 - 1.62, 93.0 - 1.62, 63.0 - 1.62, 53.0 - 1.62, 20.0 - 1.62, 5.0 - 1.62];
    /// Meio-dia (6000) e pôr do sol (12750 = 18:45, sky2 saindo e sky3 inteira).
    const HORAS: [i64; 2] = [6000, 12750];

    #[test]
    fn ceu_completo_tira_o_plano_escuro_e_a_caixa_preta_com_camadas() {
        for y in ALTURAS {
            for t in HORAS {
                let out = quadro(y, fruitful(), true, Some(t));
                conferir_cull(&out);
                let draws = out.sky_draws.as_slice();
                // Só o domo de cima tem névoa: nem o plano escuro do horizonte nem o vazio preto.
                assert_eq!(draws.iter().filter(|d| d.fog).count(), 1, "y={y} t={t}: sobrou plano com névoa");
                assert!(draws[0].fog && matches!(draws[0].tex, mc_render::skygeo::SkyTex::White));
                assert!(!draws.iter().any(|d| d.verts.iter().any(|v| v.color == [0.0, 0.0, 0.0, 1.0])), "y={y} t={t}: desenho preto");
                // Com sol, lua e estrelas desligados, o último desenho é uma camada do pacote: nada a cobre embaixo.
                assert!(matches!(draws.last().unwrap().tex, mc_render::skygeo::SkyTex::Custom(_)), "y={y} t={t}");
                // E a caixa da camada é inteira (6 faces, 12 triângulos de frente), também as de baixo.
                let camadas: Vec<_> = draws.iter().filter(|d| matches!(d.tex, mc_render::skygeo::SkyTex::Custom(_))).collect();
                assert!(!camadas.is_empty(), "y={y} t={t}: sem camada ativa");
                for c in &camadas {
                    assert_eq!(frente_e_costas(c), (12, 0));
                    let embaixo = |t: &[mc_render::skygeo::SkyVertex]| t.iter().all(|v| c.model.transform_point3(glam::Vec3::from(v.pos)).y < -99.0);
                    assert_eq!(c.verts.chunks(3).filter(|t| embaixo(t)).count(), 2, "y={y} t={t}: a face de baixo (2 triângulos) da caixa");
                }
            }
        }
    }

    #[test]
    fn ceu_completo_sem_camadas_e_desligado_sao_o_ceu_de_antes() {
        // Sem camadas do pacote (ou com o Céu personalizado desligado) a opção não muda nada.
        for y in ALTURAS {
            for t in HORAS {
                let (com, sem) = (quadro(y, CustomSky::default(), true, Some(t)), quadro(y, CustomSky::default(), false, Some(t)));
                assert_eq!(format!("{:?}", com.sky_draws.as_slice()), format!("{:?}", sem.sky_draws.as_slice()), "y={y} t={t}");
                // Pacote só com camada de dia, à meia-noite (nenhuma ativa): o plano escuro e o vazio continuam.
                let so_dia = || CustomSky { worlds: vec![vec![layer(FRUITFUL_DIA)]], ..Default::default() };
                let (com, sem) = (quadro(y, so_dia(), true, Some(18000)), quadro(y, so_dia(), false, Some(18000)));
                assert_eq!(format!("{:?}", com.sky_draws.as_slice()), format!("{:?}", sem.sky_draws.as_slice()), "y={y}: sem camada ativa");
                assert!(com.sky_draws.as_slice().last().unwrap().fog, "y={y}: o plano escuro é o último");
                // Desligada com o FruitFul: o OptiFine (o plano escuro continua o último desenho, e o vazio abaixo de 63).
                let of = quadro(y, fruitful(), false, Some(t));
                let n_fog = of.sky_draws.as_slice().iter().filter(|d| d.fog).count();
                assert_eq!(n_fog, if y + 1.62 < 63.0 { 4 } else { 2 }, "y={y} t={t}");
                // Ligada com o FruitFul = desligada sem os desenhos depois das camadas (o vazio e o plano escuro).
                let full = quadro(y, fruitful(), true, Some(t));
                let (a, b) = (full.sky_draws.as_slice(), of.sky_draws.as_slice());
                assert_eq!(format!("{a:?}"), format!("{:?}", &b[..a.len()]), "y={y} t={t}: o resto do céu é o mesmo");
                assert!(b[a.len()..].iter().all(|d| d.fog && matches!(d.tex, mc_render::skygeo::SkyTex::White)));
                assert_eq!(full.sky.fog_sky, of.sky.fog_sky);
            }
        }
    }

    #[test]
    fn nevoa_do_por_do_sol_nao_escurece_pela_luz_do_local() {
        // O skylightSubtracted do WorldClient é o da criação do mundo (hora 0): ao pôr do sol (18:45 = 12750, que no
        // servidor subtrai 5) a névoa com céu aberto continua com brilho 1, como no OptiFine rodado.
        use crate::atmosphere::{Atmosphere, FrameIn};
        let mut world = mc_world::World::new(true);
        world.load(mc_world::ChunkData { x: 0, z: 0, full: true, mask: 0, sections: Vec::new(), biomes: None });
        let feet = [0.5, 93.0, 0.5];
        let i = FrameIn { pt: 0.0, feet, pos: feet, eye_height: 1.62, yaw: 0.0, pitch: 0.0, render_distance: 10, lod_far: 0.0, fancy: true, clouds: 0, gamma: 0.0, fx: Default::default() };
        let nova = || {
            let mut a = Atmosphere::default();
            a.set_time(12750);
            a
        };
        let mut a = nova();
        for _ in 0..200 {
            a.tick(&world, feet, 10);
        }
        let mut aberto = nova();
        aberto.open_sky_for_test();
        let (c, e) = (a.frame(&world, &i).sky.fog_color, aberto.frame(&world, &i).sky.fog_color);
        for k in 0..3 {
            assert!((c[k] - e[k]).abs() < 1e-3, "{c:?} != {e:?}");
        }
        // E no subsolo (luz do céu 0 numa seção) ela escurece, como no Java.
        let mut fundo = mc_world::World::new(true);
        let s = Box::new(mc_world::chunk::Section::empty(false));
        fundo.load(mc_world::ChunkData { x: 0, z: 0, full: true, mask: 1 << 5, sections: vec![(5, s)], biomes: None });
        let mut b = nova();
        for _ in 0..200 {
            b.tick(&fundo, feet, 10);
        }
        assert!(b.frame(&fundo, &i).sky.fog_color[2] < e[2] * 0.6);
    }

    #[test]
    fn sem_camadas_o_ceu_vanilla_tambem_tem_nevoa_e_o_mesmo_desenho() {
        let sem = quadro_do_lohan(93.0, CustomSky::default());
        assert!(sem.sky_draws.as_slice().iter().all(|d| !matches!(d.tex, mc_render::skygeo::SkyTex::Custom(_))));
        assert!(sem.sky.fog_sky[3] >= 0.0);
        assert_eq!(sem.sky_draws.as_slice().iter().filter(|d| d.fog).count(), 2);
        // A névoa do céu não depende das camadas nem do `ofFogType`: igual à de quem joga com névoa.
        let com = quadro_do_lohan(93.0, fruitful());
        assert_eq!(sem.sky.fog_sky, com.sky.fog_sky);
    }

    /// Custo por quadro do céu do pacote na CPU, com a config do Lohan (`ofSky:true`, sem estrelas, sol e lua): `cargo test --release -p mc-client custo_por_quadro -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn custo_por_quadro_do_ceu_do_pacote() {
        use mc_render::skygeo::{sky_draws, SkyFrame, SkyList};
        let mut sky = fruitful();
        let mut list = SkyList::default();
        let now = Instant::now();
        // `MINE_RS_CEU_COMPLETO=1` mede com o Céu completo; olho abaixo do horizonte (o vazio preto entra).
        let full_sky = std::env::var_os("MINE_RS_CEU_COMPLETO").is_some();
        let quadro = |sky: &mut CustomSky, list: &mut SkyList, t: i64| {
            let layers = sky.frame(&eval(t, 0.0, 0.0), now);
            list.clear();
            let f = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.25, rain: 0.0, star_brightness: 0.0, moon_phase: 0, sunrise: None, eye_above_horizon: -10.0, render_distance: 10, layers, has_layers: true, sky_on: true, stars_on: false, sun_moon_on: false, full_sky };
            sky_draws(&f, list);
            list.as_slice().len()
        };
        // Aquece e guarda onde a memória ficou: depois disso nenhum quadro pode alocar.
        for t in (0..24000).step_by(100) {
            quadro(&mut sky, &mut list, t);
        }
        quadro(&mut sky, &mut list, 23583);
        let caps: Vec<(usize, usize)> = list.as_slice().iter().map(|d| (d.verts.as_ptr() as usize, d.verts.capacity())).collect();
        let out_ptr = sky.out.as_ptr();
        let n = 200_000u32;
        let t0 = Instant::now();
        let mut soma = 0usize;
        for i in 0..n {
            soma += quadro(&mut sky, &mut list, 23583 + (i % 2) as i64);
        }
        let ns = t0.elapsed().as_nanos() as f64 / n as f64;
        assert!(soma > 0);
        assert_eq!(sky.out.as_ptr(), out_ptr, "as camadas do quadro realocaram");
        let depois: Vec<(usize, usize)> = list.as_slice().iter().map(|d| (d.verts.as_ptr() as usize, d.verts.capacity())).collect();
        assert_eq!(depois, caps, "os vértices do céu realocaram");
        let v: usize = list.as_slice().iter().map(|d| d.verts.len()).sum();
        println!("céu do pacote (2 camadas, pior caso do FruitFul, céu completo={full_sky}): {ns:.0} ns por quadro na CPU, {} desenhos, {v} vértices", list.as_slice().len());
    }

    #[test]
    fn quadro_reaproveita_a_memoria_e_respeita_a_dimensao() {
        let mut sky = CustomSky { worlds: vec![vec![layer(FRUITFUL_DIA)]], ..Default::default() };
        assert!(sky.has_layers(0) && !sky.has_layers(-1) && !sky.has_layers(1));
        let now = Instant::now();
        let ptr = {
            let a = sky.frame(&eval(6000, 0.0, 0.0), now);
            assert_eq!(a.len(), 1);
            a.as_ptr()
        };
        assert_eq!(sky.frame(&eval(6000, 0.0, 0.0), now).as_ptr(), ptr);
        assert!(sky.frame(&eval(18000, 0.0, 0.0), now).is_empty());
        assert!(sky.frame(&Eval::new(-1, 6000, 0.25, 0.0, 0.0, Spot { biome: 8, y: 70 }), now).is_empty());
    }
}
