//! Configuração do LzTweaks (`<.minecraft>/config/lztweaks.cfg`, formato `Configuration` do Forge):
//! o mine-rs segue as mesmas escolhas do cliente Java do jogador. Sem o arquivo, valem os padrões do mod.

use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default, Debug, Clone)]
pub struct LzConfig {
    /// categoria -> chave -> valor como está no arquivo. Aninhado para a consulta por `&str` não montar texto (o menu
    /// do RSHIFT consulta dezenas de vezes por quadro).
    values: HashMap<String, HashMap<String, String>>,
}

impl LzConfig {
    /// `MINE_RS_LZTWEAKS`, senão o da pasta do mine-rs, senão o da instância Java (`<.minecraft>/config`).
    pub fn path() -> PathBuf {
        if let Some(p) = std::env::var_os("MINE_RS_LZTWEAKS") {
            return PathBuf::from(p);
        }
        let own = crate::settings::config_dir().join("lztweaks.cfg");
        let java = mc_render::resources::minecraft_dir().map(|d| d.join("config/lztweaks.cfg"));
        match java {
            Some(j) if !own.exists() && j.exists() => j,
            _ => own,
        }
    }

    /// Grava `assets/lztweaks-padrao.cfg` em [`LzConfig::path`] quando ainda não há arquivo (nunca sobrescreve).
    pub fn semear_padrao() -> std::io::Result<()> {
        let path = Self::path();
        if path.exists() {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::write_text(&path, include_str!("../assets/lztweaks-padrao.cfg"))
    }

    /// Lê o arquivo de [`LzConfig::path`].
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    /// `Property.set(boolean)` + `Configuration.save`: troca só a linha `B:chave=` da categoria (cria a linha
    /// ou a categoria se faltarem) e grava o arquivo inteiro de uma vez.
    pub fn set_bool(cat: &str, key: &str, value: bool) -> std::io::Result<()> {
        Self::write_prop(cat, key, 'B', &value.to_string())
    }

    /// `Property.set` + `Configuration.save` de qualquer tipo: a linha existente mantém o prefixo dela; uma
    /// linha nova leva `ty` (B, I, D ou S).
    pub fn write_prop(cat: &str, key: &str, ty: char, value: &str) -> std::io::Result<()> {
        let path = Self::path();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        Self::write_text(&path, &set_prop_text(&text, cat, key, ty, value))
    }

    fn write_text(path: &std::path::Path, text: &str) -> std::io::Result<()> {
        let tmp = path.with_extension("cfg.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    /// Migração do tema único: os temas Clássico (0) e Grafite (1) saíram, então `lz_interface.tema` vira Vidro (2).
    /// A linha fica gravada (não some): o overlay do Mush lê `tema` com 0 de padrão. Sem arquivo não cria nada; com o
    /// tema já em Vidro não regrava. Devolve se mudou o arquivo.
    pub fn migrate() -> std::io::Result<bool> {
        Self::migrate_at(&Self::path())
    }

    /// `migrate` num arquivo dado.
    fn migrate_at(path: &std::path::Path) -> std::io::Result<bool> {
        let Ok(text) = std::fs::read_to_string(path) else { return Ok(false) };
        match migrate_text(&text) {
            Some(new) => Self::write_text(path, &new).map(|_| true),
            None => Ok(false),
        }
    }

    /// `ProfileScreen` "Carregar": cada propriedade do arquivo atual que existe no perfil recebe o valor dele.
    pub fn load_profile(stored: &std::path::Path) -> std::io::Result<()> {
        let from = Self::parse(&std::fs::read_to_string(stored)?);
        let path = Self::path();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        Self::write_text(&path, &merge_text(&text, &from))
    }

    /// Valor em memória (o `Property.set` antes do `save`).
    pub fn set(&mut self, cat: &str, key: &str, value: &str) {
        match self.values.get_mut(cat) {
            Some(m) => match m.get_mut(key) {
                Some(v) => {
                    v.clear();
                    v.push_str(value);
                }
                None => {
                    m.insert(key.to_string(), value.to_string());
                }
            },
            None => {
                self.values.entry(cat.to_string()).or_default().insert(key.to_string(), value.to_string());
            }
        }
    }

    fn get(&self, cat: &str, key: &str) -> Option<&String> {
        self.values.get(cat)?.get(key)
    }

    pub fn raw(&self, cat: &str, key: &str) -> Option<&str> {
        self.get(cat, key).map(String::as_str)
    }

    /// `Configuration.load`: "nome {" abre a categoria, "T:chave=valor" é uma propriedade, "#" é comentário.
    pub fn parse(text: &str) -> Self {
        let mut values = HashMap::new();
        let mut stack: Vec<String> = Vec::new();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some(name) = l.strip_suffix('{') {
                stack.push(name.trim().trim_matches('"').to_string());
            } else if l == "}" {
                stack.pop();
            } else if let Some((key, value)) = l.split_once('=') {
                // "B:chave": o tipo vem antes dos dois pontos.
                let key = key.split_once(':').map_or(key, |(_, k)| k).trim().trim_matches('"');
                values.entry(stack.join(".")).or_insert_with(HashMap::new).insert(key.to_string(), value.trim().to_string());
            }
        }
        let mut c = Self { values };
        // Chaves antigas viram as de hoje na leitura: o jogo e o menu leem a mesma chave.
        crate::aura::migrar_legado(&mut c);
        c
    }

    pub fn bool(&self, cat: &str, key: &str, default: bool) -> bool {
        self.get(cat, key).map_or(default, |v| v == "true")
    }

    pub fn int(&self, cat: &str, key: &str, default: i32) -> i32 {
        self.get(cat, key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    pub fn float(&self, cat: &str, key: &str, default: f32) -> f32 {
        self.get(cat, key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    /// `Ui.parseColor`: hexadecimal ARGB; com até 6 dígitos o alfa é 0xFF.
    pub fn color(&self, cat: &str, key: &str, default: u32) -> u32 {
        let Some(s) = self.get(cat, key) else { return default };
        let s = s.trim().trim_start_matches('#');
        match u64::from_str_radix(s, 16) {
            Ok(v) if s.len() <= 6 => 0xFF00_0000 | v as u32,
            Ok(v) => v as u32,
            Err(_) => default,
        }
    }

    pub fn text(&self, cat: &str, key: &str, default: &str) -> String {
        self.get(cat, key).cloned().unwrap_or_else(|| default.to_string())
    }

    /// Existe um lztweaks.cfg (o jogador usa o LzTweaks).
    pub fn present(&self) -> bool {
        !self.values.is_empty()
    }
}

#[cfg(test)]
fn set_bool_text(text: &str, cat: &str, key: &str, value: bool) -> String {
    set_prop_text(text, cat, key, 'B', &value.to_string())
}

/// O texto com as propriedades que `from` também tem trocadas pelo valor dele (categorias aninhadas com ".").
fn merge_text(text: &str, from: &LzConfig) -> String {
    let mut stack: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            out.push(line.to_string());
            continue;
        }
        if let Some(name) = l.strip_suffix('{') {
            stack.push(name.trim().trim_matches('"').to_string());
        } else if l == "}" {
            stack.pop();
        } else if let Some((k, _)) = l.split_once('=') {
            let key = k.split_once(':').map_or(k, |(_, k)| k).trim().trim_matches('"');
            if let Some(v) = from.raw(&stack.join("."), key) {
                let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                out.push(format!("{indent}{}={v}", k.trim()));
                continue;
            }
        }
        out.push(line.to_string());
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// O tema único da interface (`lz_interface.tema`): 2 = Vidro.
pub const THEME_GLASS: &str = "2";

/// O texto do cfg migrado para o tema único, ou `None` se já está (ou se o texto não é um cfg).
fn migrate_text(text: &str) -> Option<String> {
    let c = LzConfig::parse(text);
    if !c.present() || c.raw("lz_interface", "tema") == Some(THEME_GLASS) {
        return None;
    }
    Some(set_prop_text(text, "lz_interface", "tema", 'I', THEME_GLASS))
}

/// O texto do cfg com `T:key=value` na categoria `cat` (de primeiro nível).
fn set_prop_text(text: &str, cat: &str, key: &str, ty: char, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let (mut depth, mut in_cat, mut close) = (0i32, false, None);
    let mut found = None;
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim();
        if l.starts_with('#') || l.is_empty() {
            continue;
        }
        if let Some(name) = l.strip_suffix('{') {
            depth += 1;
            if depth == 1 && name.trim().trim_matches('"') == cat {
                in_cat = true;
            }
        } else if l == "}" {
            if depth == 1 && in_cat {
                close = Some(i);
                in_cat = false;
            }
            depth -= 1;
        } else if in_cat && depth == 1 {
            if let Some((k, _)) = l.split_once('=') {
                if k.split_once(':').map_or(k, |(_, k)| k).trim().trim_matches('"') == key {
                    found = Some(i);
                }
            }
        }
    }
    let prop = format!("{ty}:{key}={value}");
    if let Some(i) = found {
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let head = lines[i].trim().split_once('=').map_or(String::new(), |(k, _)| k.trim().to_string());
        lines[i] = if head.contains(':') { format!("{indent}{head}={value}") } else { format!("{indent}{prop}") };
    } else if let Some(i) = close {
        lines.insert(i, format!("    {prop}"));
    } else {
        lines.extend([String::new(), format!("{cat} {{"), format!("    {prop}"), "}".to_string()]);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// O que o OptiFine (`optionsof.txt`) e os módulos visuais do LzTweaks do jogador desligam no que aparece.
/// `Default` = o jogo vanilla, tudo ligado.
#[derive(Debug, Clone, Copy)]
pub struct Visuals {
    /// Névoa de distância (`ofFogType:3` desliga; `mod_fog.distance` também).
    pub fog: bool,
    /// Névoa fancy do OptiFine (`ofFogType:2`): distância radial (`NV_EYE_RADIAL`); nas outras, a do plano do olho.
    pub fog_radial: bool,
    /// Névoa dentro da água e da lava (`mod_fog.water` / `.lava` desligam).
    pub water_fog: bool,
    pub lava_fog: bool,
    /// Domo do céu, estrelas, sol e lua (`ofSky`, `ofStars`, `ofSunMoon`).
    pub sky: bool,
    pub stars: bool,
    pub sun_moon: bool,
    /// Céu do pacote de recursos (`ofCustomSky`, `CustomSky` do OptiFine).
    pub custom_sky: bool,
    /// `ofClouds:3` desliga as nuvens.
    pub clouds: bool,
    /// `ofClouds` 1 (rápidas) e 2 (bonitas) mandam no modo das nuvens; 0 segue o `renderClouds` do Minecraft.
    pub clouds_of: u8,
    /// `ofTrees` 1 (rápidas), 2 (bonitas) e 4 (inteligentes: bonitas sem as faces entre folhas) mandam nas
    /// folhas; 0 segue os gráficos.
    pub trees_of: u8,
    /// `ofRain:3` não desenha a chuva (nem as gotas e o som).
    pub rain: bool,
    /// Chuva e trovão no mundo (`ofWeather:false`, `mod_weather` deixam em 0: o céu não escurece).
    pub weather: bool,
    /// `ofDynamicFov:false`: o FOV não muda com corrida, velocidade e arco.
    pub dynamic_fov: bool,
    /// Animação das texturas de água, lava e fogo (`ofAnimatedWater/Lava:2`, `ofAnimatedFire:false`).
    pub anim_water: bool,
    pub anim_lava: bool,
    pub anim_fire: bool,
    /// `TextureMap.isTerrainAnimationActive`: o portal (`ofAnimatedPortal`) e as outras texturas animadas de bloco
    /// (`ofAnimatedTerrain`; o relógio e a bússola sempre andam).
    pub anim_portal: bool,
    pub anim_terrain: bool,
    /// `ofRainSplash:false`: sem o `addRainParticles` (gotas, fumaça na lava e o som da chuva).
    pub rain_splash: bool,
    /// `ofConnectedTextures:3` desliga as texturas ligadas (CTM) do pacote.
    pub connected_textures: bool,
    /// Bit `id` ligado = o `RenderGlobal.spawnEntityFX` do OptiFine não cria a partícula `id` (ver `PARTICLE_OPTS`).
    pub hidden_particles: u64,
    /// Balanço da câmera ao tomar dano (`mod_hurtcam` / nohurtcam desligam).
    pub hurtcam: bool,
    /// `mod_overlays`: fogo em primeira pessoa e a abóbora na tela.
    pub fire_overlay: bool,
    pub pumpkin_overlay: bool,
    /// `mod_overlays` `water`: a textura de água na tela (`RenderBlockOverlayEvent` WATER).
    pub water_overlay: bool,
    /// `mod_vanillahud`: a fome e a barra do chefe (as flags do mod são "esconder").
    pub hud_food: bool,
    pub hud_boss: bool,
    /// `ofVignette` (Config.isVignetteEnabled): `None` segue os gráficos detalhados, 1 desliga, 2 liga.
    pub vignette: Option<bool>,
    /// "Céu completo" (`lz_interface.ceuCompleto`, padrão ligado; só o cliente Rust lê): com camadas de céu do
    /// pacote, a caixa delas também abaixo do horizonte, sem o plano escuro nem a caixa preta do vazio.
    pub full_sky: bool,
}

/// `lz_desempenho` (`Settings.sync`) que o jogo usa: distâncias, hologramas, nomes distantes e os limites de FPS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Perf {
    /// `distanciaEntidades` (8..128; 128 = sem limite).
    pub entity_distance: i32,
    pub hide_armor_stands: bool,
    /// `ocultarNomesDistantes`: nomes de vivos a mais de 24 blocos somem.
    pub hide_far_names: bool,
    /// `distanciaTileEntities` (8..64; 64 = a do Minecraft).
    pub tile_distance: i32,
    pub occlusion: bool,
    pub cull_tiles: bool,
    pub cull_players: bool,
    pub cull_particles: bool,
    /// `FrameCap.menu`: limite no menu sem mundo (o vanilla é 30).
    pub menu_fps: u32,
    /// `FrameCap.unfocusedLimit`: limite com a janela sem foco (0 = desligado).
    pub unfocused_fps: u32,
}

impl Default for Perf {
    fn default() -> Self {
        Self {
            entity_distance: 128, hide_armor_stands: false, hide_far_names: false, tile_distance: 64,
            occlusion: true, cull_tiles: false, cull_players: false, cull_particles: true,
            menu_fps: 30, unfocused_fps: 0,
        }
    }
}

impl Perf {
    pub fn from(c: &LzConfig) -> Self {
        if !c.present() {
            return Self::default();
        }
        let p = "lz_desempenho";
        Self {
            entity_distance: c.int(p, "distanciaEntidades", 128).clamp(8, 128),
            hide_armor_stands: c.bool(p, "ocultarArmorStands", false),
            hide_far_names: c.bool(p, "ocultarNomesDistantes", false),
            tile_distance: c.int(p, "distanciaTileEntities", 64).clamp(8, 64),
            occlusion: c.bool(p, "cullingOclusao", true),
            cull_tiles: c.bool(p, "cullingTiles", false),
            cull_players: c.bool(p, "cullingJogadores", false),
            cull_particles: c.bool(p, "cullingParticulas", true),
            menu_fps: c.int(p, "fpsMenus", 144).clamp(30, 260) as u32,
            unfocused_fps: if c.bool(p, "limitarSemFoco", true) { c.int(p, "fpsSemFoco", 30).clamp(5, 120) as u32 } else { 0 },
        }
    }

    /// `Culling.tileDistance`: o quadrado da distância de desenho das tile entities.
    pub fn tile_dist_sq(&self, vanilla: f32) -> f32 {
        if self.tile_distance < 64 { vanilla.min((self.tile_distance * self.tile_distance) as f32) } else { vanilla }
    }

    /// `Minecraft.getLimitFramerate` com o `FrameCap`: 30 (ou `fpsMenus`) no menu sem mundo e o limite sem foco.
    pub fn limit_framerate(&self, max_fps: u32, in_world: bool, screen_open: bool, focused: bool) -> u32 {
        let l = if !in_world && screen_open { self.menu_fps } else { max_fps };
        if self.unfocused_fps > 0 && !focused { l.min(self.unfocused_fps) } else { l }
    }
}

/// `VanillaHud.IDS` / `NAMES`: as peças da HUD do Minecraft que o `mod_vanillahud` esconde, move e escala.
/// A peça da experiência e a barra dentro dela (deslocamento e altura, sem o número do nível em cima).
const XP_PIECE: usize = 5;
const XP_BAR: (i32, i32) = (6, 5);

pub const VANILLA_IDS: [&str; 7] = ["hotbar", "health", "food", "armor", "air", "xp", "boss"];
pub const VANILLA_NAMES: [&str; 7] = ["Hotbar", "Vida", "Fome", "Armadura", "Ar", "Experiência", "Barra de chefe"];
/// Ids das peças no Editor de HUD (`"v" + IDS[i]`).
pub const VANILLA_TARGETS: [&str; 7] = ["vhotbar", "vhealth", "vfood", "varmor", "vair", "vxp", "vboss"];

/// `mod_vanillahud` (`VanillaHud`): o que esconder e o deslocamento (`<id>X/Y`) e o tamanho (`<id>Scale`) de cada peça.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VanillaHud {
    pub hide: [bool; 7],
    pub off: [(i32, i32, f32); 7],
    /// `<id>Style` das peças de estatística: [`STAT_STYLE_VANILLA`], [`STAT_STYLE_NUMBER`] ou [`STAT_STYLE_BAR`].
    pub style: [u8; 7],
    /// `<id>Counter`: o número ao lado dos ícones no estilo do Minecraft.
    pub counter: [bool; 7],
}

/// Estilos das peças de estatística (vida, fome, armadura, ar, experiência) no `mod_vanillahud`: os ícones do
/// Minecraft, um ícone com o número, ou uma barra preenchida com o número dentro.
pub const STAT_STYLE_VANILLA: u8 = 0;
pub const STAT_STYLE_NUMBER: u8 = 1;
pub const STAT_STYLE_BAR: u8 = 2;
/// Nomes dos estilos na tela do módulo, na ordem dos valores.
pub const STAT_STYLES: [&str; 3] = ["Minecraft", "Número", "Barra"];
/// As peças que têm estilo e contador (índices de `VANILLA_IDS`).
pub const STAT_PIECES: [usize; 5] = [1, 2, 3, 4, 5];

impl VanillaHud {
    pub fn from(c: &LzConfig) -> Option<Self> {
        let m = "mod_vanillahud";
        if !(c.present() && c.bool(m, "enabled", true)) {
            return None;
        }
        Some(Self {
            hide: VANILLA_IDS.map(|id| c.bool(m, id, false)),
            off: VANILLA_IDS.map(|id| (c.int(m, &format!("{id}X"), 0), c.int(m, &format!("{id}Y"), 0), c.float(m, &format!("{id}Scale"), 1.0))),
            style: VANILLA_IDS.map(|id| c.int(m, &format!("{id}Style"), 0).clamp(0, STAT_STYLE_BAR as i32) as u8),
            counter: VANILLA_IDS.map(|id| c.bool(m, &format!("{id}Counter"), false)),
        })
    }

    /// `VanillaHud.base`: posição e tamanho originais da peça `i` (px da GUI, largura e altura inteiras).
    pub fn base(i: usize, w: i32, h: i32) -> [i32; 4] {
        let c = w / 2;
        match i {
            0 => [c - 91, h - 22, 182, 22],
            1 => [c - 91, h - 39, 81, 9],
            2 => [c + 10, h - 39, 81, 9],
            3 => [c - 91, h - 49, 81, 9],
            4 => [c + 10, h - 49, 81, 9],
            5 => [c - 91, h - 35, 182, 11],
            _ => [c - 91, 2, 182, 17],
        }
    }

    /// `VanillaHud.bounds`: onde a peça fica na tela.
    pub fn bounds(&self, i: usize, w: i32, h: i32) -> [f32; 4] {
        let b = Self::base(i, w, h);
        let (dx, dy, s) = self.off[i];
        [(b[0] + dx) as f32, (b[1] + dy) as f32, (b[2] as f32 * s).round(), (b[3] as f32 * s).round()]
    }

    /// O que o editor de HUD enquadra da peça: a da experiência é só a barra (o número do nível fica no vão entre os
    /// corações e a fome; a caixa inteira cobriria a fileira dos corações e roubaria o clique dela).
    pub fn frame(&self, i: usize, w: i32, h: i32) -> [f32; 4] {
        let b = self.bounds(i, w, h);
        if i != XP_PIECE {
            return b;
        }
        let s = self.off[i].2;
        [b[0], b[1] + (XP_BAR.0 as f32 * s).round(), b[2], (XP_BAR.1 as f32 * s).round()]
    }

    /// A origem que o editor desconta da posição da moldura (`frame`) para gravar o deslocamento (`<id>X/Y`).
    pub fn frame_origin(&self, i: usize, w: i32, h: i32) -> (i32, i32) {
        let b = Self::base(i, w, h);
        let dy = if i == XP_PIECE { (XP_BAR.0 as f32 * self.off[i].2).round() as i32 } else { 0 };
        (b[0], b[1] + dy)
    }

    /// `VanillaHud.pre`: translate(b+d) · scale(s) · translate(-b); `None` quando a peça não mudou.
    pub fn transform(&self, i: usize, w: i32, h: i32) -> Option<[f32; 6]> {
        let (dx, dy, s) = self.off[i];
        if dx == 0 && dy == 0 && s == 1.0 {
            return None;
        }
        let b = Self::base(i, w, h);
        let (bx, by) = (b[0] as f32, b[1] as f32);
        Some([s, 0.0, 0.0, s, bx + dx as f32 - s * bx, by + dy as f32 - s * by])
    }
}

/// `mod_titulos`: o título, o subtítulo e a action bar do `GuiIngame`, cada um movido (`<id>X/Y`, deslocamento a
/// partir do lugar original), com tamanho (`<id>Scale`, multiplica a escala do Minecraft), escondido (`<id>`), com ou
/// sem sombra (`<id>Sombra`) e com um fundo escuro opcional (`<id>Fundo`).
pub const TITULO_IDS: [&str; 3] = ["title", "subtitle", "actionbar"];
pub const TITULO_NAMES: [&str; 3] = ["Título", "Subtítulo", "Action bar"];
/// Ids das peças no Editor de HUD.
pub const TITULO_TARGETS: [&str; 3] = ["ttitle", "tsubtitle", "tactionbar"];
/// O que o Editar HUD mostra no lugar de cada peça quando o servidor não mandou nada.
pub const TITULO_EXEMPLOS: [&str; 3] = ["Título", "Subtítulo", "Mensagem da action bar"];
/// A sombra do Minecraft: título e subtítulo com, action bar sem.
pub const TITULO_SOMBRA: [bool; 3] = [true, true, false];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Titulos {
    pub hide: [bool; 3],
    pub off: [(i32, i32, f32); 3],
    pub sombra: [bool; 3],
    pub fundo: [bool; 3],
}

impl Default for Titulos {
    /// Igual ao Minecraft (o mod desligado).
    fn default() -> Self {
        Self { hide: [false; 3], off: [(0, 0, 1.0); 3], sombra: TITULO_SOMBRA, fundo: [false; 3] }
    }
}

impl Titulos {
    /// A escala do Minecraft de cada peça: título 4x, subtítulo 2x, action bar 1x.
    pub const ESCALA: [f32; 3] = [4.0, 2.0, 1.0];

    pub fn from(c: &LzConfig) -> Option<Self> {
        let m = "mod_titulos";
        if !(c.present() && c.bool(m, "enabled", true)) {
            return None;
        }
        let mut t = Self::default();
        for (i, id) in TITULO_IDS.iter().enumerate() {
            t.hide[i] = c.bool(m, id, false);
            let s = c.float(m, &format!("{id}Scale"), 1.0);
            let s = if s.is_finite() { s.clamp(0.25, 5.0) } else { 1.0 };
            t.off[i] = (c.int(m, &format!("{id}X"), 0).clamp(-4000, 4000), c.int(m, &format!("{id}Y"), 0).clamp(-4000, 4000), s);
            t.sombra[i] = c.bool(m, &format!("{id}Sombra"), TITULO_SOMBRA[i]);
            t.fundo[i] = c.bool(m, &format!("{id}Fundo"), false);
        }
        Some(t)
    }

    /// A escala final da peça `i` (a do Minecraft vezes o tamanho escolhido).
    pub fn escala(&self, i: usize) -> f32 {
        Self::ESCALA[i] * self.off[i].2
    }

    /// `GuiIngame.renderGameOverlay`: a linha de cima de cada texto na tela de altura `h` (título `cy - 10·4`, subtítulo
    /// `cy + 5·2`, action bar `h - 68 - 4`), com `cy` a metade da altura arredondada para baixo.
    fn base_y(i: usize, h: i32) -> i32 {
        let cy = h / 2;
        match i {
            0 => cy - 40,
            1 => cy + 10,
            _ => h - 72,
        }
    }

    /// Onde o texto da peça `i` fica na tela `w` x `h`: centrado como no Minecraft (`-(largura / 2) · escala`, a metade
    /// inteira) e deslocado. `largura` é a do texto na fonte, sem escala. A altura é a da linha (8 px vezes a escala).
    pub fn caixa(&self, i: usize, w: i32, h: i32, largura: i32) -> [f32; 4] {
        let s = self.escala(i);
        let meia = (largura / 2) as f32 * s;
        let (ox, oy) = Self::origem(i, w, h, meia * 2.0);
        let (dx, dy, _) = self.off[i];
        [(ox + dx) as f32, (oy + dy) as f32, meia * 2.0, 8.0 * s]
    }

    /// O canto de cima à esquerda da peça sem deslocamento, para uma caixa de largura `larg` (já com a escala): o que o
    /// editor desconta da posição para gravar `<id>X/Y`.
    pub fn origem(i: usize, w: i32, h: i32, larg: f32) -> (i32, i32) {
        ((w / 2) - (larg / 2.0).ceil() as i32, Self::base_y(i, h))
    }
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            fog: true,
            fog_radial: false,
            water_fog: true,
            lava_fog: true,
            sky: true,
            stars: true,
            sun_moon: true,
            custom_sky: true,
            clouds: true,
            clouds_of: 0,
            trees_of: 0,
            rain: true,
            weather: true,
            dynamic_fov: true,
            anim_water: true,
            anim_lava: true,
            anim_fire: true,
            anim_portal: true,
            anim_terrain: true,
            rain_splash: true,
            connected_textures: true,
            hidden_particles: 0,
            hurtcam: true,
            fire_overlay: true,
            pumpkin_overlay: true,
            water_overlay: true,
            hud_food: true,
            hud_boss: true,
            vignette: None,
            full_sky: true,
        }
    }
}

/// `RenderGlobal.spawnEntityFX` do OptiFine HD_U_M5: cada opção de partícula e os `EnumParticleTypes` que ela corta.
/// (`ofFireworkParticles` fica de fora: o client não cria `FIREWORKS_SPARK`.)
pub const PARTICLE_OPTS: [(&str, &[u8]); 9] = [
    ("ofAnimatedExplosion", &[0, 1, 2]),
    ("ofWaterParticles", &[7]),
    ("ofVoidParticles", &[8]),
    ("ofAnimatedSmoke", &[11, 12]),
    ("ofPotionParticles", &[13, 14, 15, 16, 17]),
    ("ofPortalParticles", &[24]),
    ("ofAnimatedFlame", &[26]),
    ("ofAnimatedRedstone", &[30]),
    ("ofDrippingWaterLava", &[18, 19]),
];

impl Visuals {
    /// `renderClouds` em uso: o do OptiFine quando ele escolhe (rápidas/bonitas), senão o do Minecraft.
    pub fn cloud_mode(&self, vanilla: i32) -> i32 {
        if self.clouds_of != 0 { self.clouds_of as i32 } else { vanilla }
    }

    /// Folhas (`Config.isTreesFancy` e `isTreesSmart`): as do OptiFine quando ele escolhe, senão os gráficos.
    pub fn fancy_leaves(&self, fancy_graphics: bool) -> mc_world::blocks::Folhas {
        use mc_world::blocks::Folhas;
        match (self.trees_of, fancy_graphics) {
            (1, _) | (0, false) => Folhas::Rapidas,
            (4, _) => Folhas::Inteligentes,
            _ => Folhas::Bonitas,
        }
    }

    /// Do optionsof.txt (pasta do mine-rs, senão a da instância Java) e do lztweaks.cfg.
    pub fn load() -> Self {
        // O mesmo arquivo que o menu grava (`optionsof::path`).
        let of = std::fs::read_to_string(crate::optionsof::path()).unwrap_or_default();
        let nohurtcam = mc_render::resources::minecraft_dir()
            .and_then(|m| std::fs::read_dir(m.join("mods/1.8.9")).ok())
            .is_some_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().contains("nohurtcam")));
        Self::from(&LzConfig::load(), &of, nohurtcam)
    }

    pub fn from(lz: &LzConfig, optionsof: &str, nohurtcam_mod: bool) -> Self {
        let of: HashMap<&str, &str> = optionsof.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim(), v.trim())).collect();
        let is = |k: &str, v: &str| of.get(k) == Some(&v);
        let module = |m: &str| lz.present() && lz.bool(m, "enabled", false);
        let fog_mod = module("mod_fog");
        let overlays = module("mod_overlays");
        let vhud = module("mod_vanillahud");
        Self {
            fog: !is("ofFogType", "3") && !(fog_mod && lz.bool("mod_fog", "distance", false)),
            fog_radial: is("ofFogType", "2"),
            water_fog: !(fog_mod && lz.bool("mod_fog", "water", true)),
            lava_fog: !(fog_mod && lz.bool("mod_fog", "lava", true)),
            sky: !is("ofSky", "false"),
            stars: !is("ofStars", "false"),
            sun_moon: !is("ofSunMoon", "false"),
            custom_sky: !is("ofCustomSky", "false"),
            clouds: !is("ofClouds", "3"),
            clouds_of: match of.get("ofClouds").copied() {
                Some("1") => 1,
                Some("2") => 2,
                _ => 0,
            },
            trees_of: match of.get("ofTrees").copied() {
                Some("1") => 1,
                Some("2") => 2,
                Some("4") => 4,
                _ => 0,
            },
            rain: !is("ofRain", "3"),
            weather: !is("ofWeather", "false") && !module("mod_weather"),
            dynamic_fov: !is("ofDynamicFov", "false"),
            anim_water: !is("ofAnimatedWater", "2"),
            anim_lava: !is("ofAnimatedLava", "2"),
            anim_fire: !is("ofAnimatedFire", "false"),
            anim_portal: !is("ofAnimatedPortal", "false"),
            anim_terrain: !is("ofAnimatedTerrain", "false"),
            rain_splash: !is("ofRainSplash", "false"),
            connected_textures: !is("ofConnectedTextures", "3"),
            hidden_particles: PARTICLE_OPTS.iter().filter(|(k, _)| is(k, "false")).flat_map(|(_, ids)| ids.iter()).fold(0u64, |m, &id| m | 1 << id),
            hurtcam: !module("mod_hurtcam") && !nohurtcam_mod,
            fire_overlay: !(overlays && lz.bool("mod_overlays", "fire", true)),
            pumpkin_overlay: !(overlays && lz.bool("mod_overlays", "pumpkin", true)),
            water_overlay: !(overlays && lz.bool("mod_overlays", "water", false)),
            hud_food: !(vhud && lz.bool("mod_vanillahud", "food", false)),
            hud_boss: !(vhud && lz.bool("mod_vanillahud", "boss", false)),
            vignette: match of.get("ofVignette").copied() {
                Some("1") => Some(false),
                Some("2") => Some(true),
                _ => None,
            },
            full_sky: lz.bool(crate::lzopts::FULL_SKY_CAT, crate::lzopts::FULL_SKY_KEY, true),
        }
    }
}

/// `Nametags.draw` do LzTweaks (`mod_nametags` para os outros, `mod_ownnametag` para o próprio nome).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NameStyle {
    pub scale: f32,
    /// Mesmo tamanho na tela a qualquer distância.
    pub fixed: bool,
    pub bg: Option<u32>,
    pub shadow: bool,
    /// Visível através de blocos (desligado quando agachado).
    pub through: bool,
}

impl NameStyle {
    /// `Nametags.extras`: com `mod_ping.aboveHeads` (e o Ping ligado) a linha do ping usa o estilo do `mod_nametags`,
    /// mesmo com o módulo Nametags desligado.
    pub fn ping_above(c: &LzConfig) -> Option<Self> {
        (c.present() && c.bool("mod_ping", "enabled", true) && c.bool("mod_ping", "aboveHeads", false)).then(|| Self::read(c, "mod_nametags"))
    }

    pub fn from(c: &LzConfig, module: &str) -> Option<Self> {
        (c.present() && c.bool(module, "enabled", false)).then(|| Self::read(c, module))
    }

    fn read(c: &LzConfig, module: &str) -> Self {
        Self {
            scale: c.float(module, "scale", 1.0),
            fixed: c.bool(module, "fixed", false),
            bg: c.bool(module, "background", true).then(|| c.color(module, "bgColor", 0x4000_0000)),
            shadow: c.bool(module, "shadow", false),
            through: c.bool(module, "through", true),
        }
    }
}

/// Fundo preto dos nomes (`renderLivingLabel`, 0x40000000), separado para jogadores e para hologramas e outras
/// entidades (`mod_labelbg`). Desligado é o do Minecraft; `None` = sem fundo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelBg {
    /// `mod_labelbg.enabled`: ligado, o fundo dos jogadores vale também sobre o dos módulos Nametags e Meu nick.
    pub on: bool,
    pub players: Option<u32>,
    pub holograms: Option<u32>,
}

impl LabelBg {
    /// O fundo do `renderLivingLabel` do Minecraft.
    pub const VANILLA: u32 = 0x4000_0000;

    pub fn from(c: &LzConfig) -> Self {
        if !c.bool("mod_labelbg", "enabled", false) {
            return Self::default();
        }
        let bg = |show: &str, opacity: &str| {
            let a = (c.float("mod_labelbg", opacity, crate::lzopts::LABEL_BG_OPACITY as f32).clamp(0.0, 100.0) / 100.0 * 255.0).round() as u32;
            (c.bool("mod_labelbg", show, true) && a > 0).then_some(a << 24)
        };
        Self { on: true, players: bg("players", "playersOpacity"), holograms: bg("holograms", "hologramsOpacity") }
    }

    /// O fundo de um rótulo: de jogador (`player`) ou de outra entidade.
    pub fn of(&self, player: bool) -> Option<u32> {
        if player { self.players } else { self.holograms }
    }
}

impl Default for LabelBg {
    fn default() -> Self {
        Self { on: false, players: Some(Self::VANILLA), holograms: Some(Self::VANILLA) }
    }
}

/// `InventoryTweaks` do LzTweaks (categoria `inventario`).
#[derive(Debug, Clone, Copy, Default)]
pub struct InventoryTweaks {
    /// `mouseNaHotbar`: botões do mouse ligados a slots da hotbar funcionam dentro do inventário.
    pub mouse_hotbar: bool,
    /// `centralizar`: o inventário fica no centro mesmo com efeitos de poção (o painel vai para o lado ou para o
    /// HUD). Ligado por padrão, inclusive sem lztweaks.cfg; só o `B:centralizar=false` volta ao vanilla.
    pub center: bool,
}

impl InventoryTweaks {
    pub fn from(c: &LzConfig) -> Self {
        Self { mouse_hotbar: c.present() && c.bool("inventario", "mouseNaHotbar", true), center: c.bool("inventario", "centralizar", true) }
    }
}

/// `CustomChat` do LzTweaks (categoria `chat`). O horário (`horario`) não foi portado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LzChat {
    pub smooth: bool,
    pub smooth_ms: u32,
    pub background: bool,
    /// `corFundo` (RRGGBB) e `opacidadeFundo`.
    pub bg_color: u32,
    pub bg_opacity: f64,
    pub shadow: bool,
    /// `agruparRepetidas`: a mesma mensagem vira uma linha com (xN).
    pub compact: bool,
    pub never_fade: bool,
    pub fade_seconds: i32,
    /// `horario` / `corHorario`: "[HH:mm] " antes de cada mensagem, no código de cor dado.
    pub timestamps: Option<char>,
}

impl LzChat {
    pub fn from(c: &LzConfig) -> Option<Self> {
        (c.present() && c.bool("chat", "ativo", true)).then(|| Self {
            smooth: c.bool("chat", "suave", true),
            smooth_ms: c.int("chat", "duracaoAnimacaoMs", 180).clamp(30, 1000) as u32,
            background: c.bool("chat", "fundo", true),
            // Config.hex: RRGGBB, inválido vira preto.
            bg_color: u32::from_str_radix(c.text("chat", "corFundo", "000000").trim().trim_start_matches('#'), 16).map_or(0, |v| v & 0xFF_FFFF),
            bg_opacity: (c.float("chat", "opacidadeFundo", 0.5) as f64).clamp(0.0, 1.0),
            shadow: c.bool("chat", "sombraTexto", true),
            compact: c.bool("chat", "agruparRepetidas", true),
            never_fade: c.bool("chat", "nuncaSumir", false),
            fade_seconds: c.int("chat", "segundosVisivel", 10).clamp(1, 120),
            timestamps: c.bool("chat", "horario", false).then(|| c.text("chat", "corHorario", "7").trim().chars().next().unwrap_or('7')),
        })
    }
}

/// `PotionHud` do LzTweaks (categoria `pocoes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PotionHud {
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    pub icons: bool,
    pub right: bool,
    pub blink: bool,
}

impl PotionHud {
    pub fn from(c: &LzConfig) -> Option<Self> {
        (c.present() && c.bool("pocoes", "mostrar", true)).then(|| Self {
            x: c.int("pocoes", "x", 4).clamp(0, 4000),
            y: c.int("pocoes", "y", 40).clamp(0, 4000),
            scale: c.float("pocoes", "escala", 1.0).clamp(0.5, 3.0),
            icons: c.bool("pocoes", "icones", true),
            right: c.bool("pocoes", "ladoDireito", false),
            blink: c.bool("pocoes", "piscarNoFim", true),
        })
    }
}

/// Módulo "scoreboard" do LzTweaks (`ClientModules` + `ClientHud.scoreboard`), com os padrões do mod.
#[derive(Debug, Clone)]
pub struct ScoreboardHud {
    pub hide: bool,
    pub title: bool,
    pub numbers: bool,
    pub number_color: u32,
    pub background: bool,
    pub bg: u32,
    pub title_bg: u32,
    pub border: bool,
    pub border_color: u32,
    pub padding: f32,
    /// Arredondamento do fundo (`radius`).
    pub radius: f32,
    pub shadow: bool,
    pub scale: f32,
    /// `font`: 1 = a do Minecraft (padrão do placar), 0 = a do cliente.
    pub mc_font: bool,
    /// Negativo: a partir da borda direita (x) ou centralizado na vertical (y), como `ClientHud.bounds`.
    pub x: i32,
    pub y: i32,
}

impl ScoreboardHud {
    /// `None` sem lztweaks.cfg ou com o módulo desligado: fica o `GuiIngame.renderScoreboard` vanilla.
    pub fn from(c: &LzConfig) -> Option<Self> {
        const M: &str = "mod_scoreboard";
        if !c.present() || !c.bool(M, "enabled", true) {
            return None;
        }
        Some(Self {
            hide: c.bool(M, "hide", false),
            title: c.bool(M, "title", true),
            numbers: c.bool(M, "numbers", false),
            number_color: c.color(M, "numberColor", 0xFFFF5555),
            background: c.bool(M, "background", true),
            bg: c.color(M, "bgColor", 0x50000000),
            title_bg: c.color(M, "titleColor", 0x60000000),
            border: c.bool(M, "border", false),
            border_color: c.color(M, "borderColor", 0x40FFFFFF),
            radius: c.float(M, "radius", 0.0),
            padding: c.int(M, "padding", 2) as f32,
            shadow: c.bool(M, "shadow", false),
            scale: c.float(M, "scale", 1.0),
            mc_font: c.int(M, "font", 1) == 1,
            x: c.int(M, "x", -2),
            y: c.int(M, "y", -1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_categorias_e_tipos_do_forge() {
        let c = LzConfig::parse(
            "# comentario\ncolocar_blocos {\n    # texto\n    B:colocarBatendo=false\n    I:delayTicks=2\n    B:semDelay=true\n}\nmod_scoreboard {\n    S:bgColor=50000000\n}\n",
        );
        assert!(!c.bool("colocar_blocos", "colocarBatendo", true));
        assert_eq!(c.int("colocar_blocos", "delayTicks", 0), 2);
        let s = ScoreboardHud::from(&c).unwrap();
        assert_eq!(s.bg, 0x50000000);
        assert!(!s.numbers && s.title);
        assert!(ScoreboardHud::from(&LzConfig::default()).is_none(), "sem lztweaks.cfg fica o vanilla");
        assert_eq!(LzConfig::parse("a {\n S:c=FF5555\n}").color("a", "c", 0), 0xFFFF5555);
        // O optionsof.txt e os módulos do jogador: névoa, céu, chuva, FOV e HUD desligados.
        let lz = LzConfig::parse("mod_fog {\n B:enabled=true\n B:water=true\n B:lava=true\n}\nmod_vanillahud {\n B:enabled=true\n B:food=true\n B:boss=true\n}\nmod_hurtcam {\n B:enabled=true\n}\n");
        let v = Visuals::from(&lz, "ofFogType:3\nofSky:false\nofRain:3\nofDynamicFov:false\nofAnimatedWater:2\n", false);
        assert!(v.custom_sky, "ofCustomSky ausente: ligado, como o OptiFine");
        assert!(!Visuals::from(&lz, "ofCustomSky:false\n", false).custom_sky);
        // Só a névoa fancy (ofFogType:2) mede a distância radial; rápida, desligada e ausente usam o plano do olho.
        assert!(Visuals::from(&lz, "ofFogType:2\n", false).fog_radial);
        assert!(!v.fog_radial && !Visuals::from(&lz, "ofFogType:1\n", false).fog_radial && !Visuals::default().fog_radial);
        assert!(!v.fog && !v.water_fog && !v.lava_fog && !v.sky && !v.rain && !v.dynamic_fov && !v.anim_water && !v.hud_food && !v.hud_boss && !v.hurtcam);
        assert!(v.stars && v.clouds && v.anim_lava && v.fire_overlay);
        // Inventário centralizado por padrão, mesmo sem o arquivo; o jogador ainda pode desligar.
        assert!(InventoryTweaks::from(&LzConfig::default()).center);
        assert!(!InventoryTweaks::from(&LzConfig::parse("inventario {\n B:centralizar=false\n}\n")).center);
        let d = Visuals::from(&LzConfig::default(), "", false);
        assert!(d.fog && d.sky && d.rain && d.weather && d.dynamic_fov && d.hurtcam && d.hud_food);
        assert!(d.anim_portal && d.anim_terrain && d.rain_splash && d.connected_textures && d.hidden_particles == 0 && d.clouds_of == 0);
    }

    #[test]
    fn titulos_padrao_igual_ao_minecraft_e_cfg_ruim_contido() {
        // O cfg padrão (e o arquivo sem a seção) dão o Minecraft; desligado, `None`.
        let padrao = LzConfig::parse(include_str!("../assets/lztweaks-padrao.cfg"));
        assert_eq!(Titulos::from(&padrao), Some(Titulos::default()));
        assert_eq!(Titulos::from(&LzConfig::parse("mod_fps {\n    B:enabled=true\n}\n")), Some(Titulos::default()));
        assert_eq!(Titulos::from(&LzConfig::parse("mod_titulos {\n    B:enabled=false\n}\n")), None);
        let t = Titulos::from(&LzConfig::parse(
            "mod_titulos {\n    D:titleScale=NaN\n    D:subtitleScale=99\n    I:actionbarX=999999\n    B:actionbarSombra=true\n    B:subtitle=true\n}\n",
        ))
        .unwrap();
        assert_eq!((t.off[0].2, t.off[1].2, t.off[2].0), (1.0, 5.0, 4000));
        assert!(t.sombra[2] && t.hide[1] && !t.hide[0]);
        // Caixa e origem: com deslocamento zero a caixa começa na origem; a largura ímpar perde meio pixel como no Java.
        let d = Titulos::default();
        assert_eq!(d.caixa(2, 200, 200, 7), [97.0, 128.0, 6.0, 8.0]);
        assert_eq!(d.caixa(0, 200, 200, 18), [64.0, 60.0, 72.0, 32.0]);
        assert_eq!(Titulos::origem(1, 200, 201, 30.0), (85, 110));
    }

    /// As opções novas do menu de vídeo: cada chave do OptiFine muda o campo certo do `Visuals`.
    #[test]
    fn opcoes_do_optifine_no_visuals() {
        let lz = LzConfig::default();
        let v = |t: &str| Visuals::from(&lz, t, false);
        assert_eq!((v("ofClouds:1").clouds_of, v("ofClouds:2").clouds_of, v("ofClouds:0").clouds_of, v("ofClouds:x").clouds_of), (1, 2, 0, 0));
        assert!(!v("ofClouds:3").clouds && v("ofClouds:3").clouds_of == 0);
        assert_eq!(v("ofClouds:1").cloud_mode(2), 1);
        assert_eq!(v("ofClouds:0").cloud_mode(2), 2, "Padrão segue o renderClouds");
        {
            use mc_world::blocks::Folhas::*;
            assert_eq!(
                (v("ofTrees:1").fancy_leaves(true), v("ofTrees:2").fancy_leaves(false), v("ofTrees:0").fancy_leaves(true), v("ofTrees:0").fancy_leaves(false)),
                (Rapidas, Bonitas, Bonitas, Rapidas)
            );
            assert_eq!((v("ofTrees:4").fancy_leaves(false), v("ofTrees:4").fancy_leaves(true), v("ofTrees:3").fancy_leaves(true)), (Inteligentes, Inteligentes, Bonitas));
        }
        assert!(!v("ofAnimatedPortal:false").anim_portal && !v("ofAnimatedTerrain:false").anim_terrain);
        assert!(!v("ofRainSplash:false").rain_splash);
        assert!(!v("ofConnectedTextures:3").connected_textures && v("ofConnectedTextures:1").connected_textures);
        assert_eq!(v("ofAnimatedExplosion:false").hidden_particles, 0b111);
        assert_eq!(v("ofPotionParticles:false\nofPortalParticles:false").hidden_particles, (0b11111 << 13) | 1 << 24);
        assert_eq!(v("ofAnimatedFlame:true\nofAnimatedRedstone:false").hidden_particles, 1 << 30);
        // O optionsof.txt do Lohan (29/11): todas as partículas extras desligadas.
        let all = "ofAnimatedExplosion:false\nofAnimatedFlame:false\nofAnimatedSmoke:false\nofVoidParticles:false\nofWaterParticles:false\nofPortalParticles:false\nofPotionParticles:false\nofDrippingWaterLava:false\nofAnimatedRedstone:false\n";
        let m = v(all).hidden_particles;
        for id in [0, 1, 2, 7, 8, 11, 12, 13, 14, 15, 16, 17, 18, 19, 24, 26, 30] {
            assert!(m & 1 << id != 0, "{id}");
        }
        for id in [3, 4, 5, 9, 10, 36, 37, 38, 39] {
            assert!(m & 1 << id == 0, "{id} não é filtrada pelo OptiFine");
        }
    }

    #[test]
    fn categoria_nova_vai_para_o_fim_do_arquivo() {
        let base = "mod_sprint {\n    B:enabled=false\n}\n\n\nmod_zoom {\n    B:enabled=false\n}\n";
        // Categoria acrescentada no fim, como o menu (`set_prop_text`) cria quando falta.
        let ligado = set_prop_text(base, "mod_teste", "enabled", 'B', "true");
        assert!(ligado.ends_with("\nmod_teste {\n    B:enabled=true\n}\n"), "{ligado}");
        assert!(LzConfig::parse(&ligado).bool("mod_teste", "enabled", false));
        assert!(!LzConfig::parse(&set_prop_text(&ligado, "mod_teste", "enabled", 'B', "false")).bool("mod_teste", "enabled", true));
    }
}

#[cfg(test)]
mod set_bool_tests {
    #[test]
    fn troca_a_linha_cria_e_mantem_o_resto() {
        let t = "# c\nmod_fps {\n    B:enabled=true\n    D:scale=1.0\n}\n\nzoom {\n    B:ativo=false\n}\n";
        let o = super::set_bool_text(t, "mod_fps", "enabled", false);
        assert_eq!(o, t.replace("B:enabled=true", "B:enabled=false"));
        let o = super::set_bool_text(t, "zoom", "suave", true);
        assert!(o.contains("    B:ativo=false\n    B:suave=true\n}"));
        let o = super::set_bool_text(t, "mod_cps", "enabled", true);
        assert!(o.ends_with("mod_cps {\n    B:enabled=true\n}\n"));
        assert!(super::LzConfig::parse(&o).bool("mod_cps", "enabled", false));
        let o = super::set_prop_text(t, "mod_fps", "scale", 'D', "1.5");
        assert!(o.contains("    D:scale=1.5\n"));
        let from = super::LzConfig::parse("zoom {\n B:ativo=true\n}\nmod_fps {\n D:scale=2.0\n}\n");
        let o = super::merge_text(t, &from);
        assert!(o.contains("    B:ativo=true") && o.contains("    D:scale=2.0") && o.contains("B:enabled=true"));
    }

    #[test]
    fn desempenho() {
        let p = super::Perf::from(&super::LzConfig::parse("lz_desempenho {\n I:distanciaEntidades=4\n I:distanciaTileEntities=16\n I:fpsMenus=60\n B:limitarSemFoco=true\n I:fpsSemFoco=20\n}\n"));
        assert_eq!((p.entity_distance, p.tile_distance, p.menu_fps, p.unfocused_fps), (8, 16, 60, 20));
        assert_eq!(p.tile_dist_sq(4096.0), 256.0);
        assert_eq!(p.limit_framerate(260, false, true, true), 60);
        assert_eq!(p.limit_framerate(260, true, true, true), 260);
        assert_eq!(p.limit_framerate(260, true, false, false), 20);
        let v = super::Perf::default();
        assert_eq!((v.limit_framerate(120, false, true, false), v.tile_dist_sq(4096.0)), (30, 4096.0));
    }

    #[test]
    fn hud_do_minecraft() {
        let c = super::LzConfig::parse("mod_vanillahud {
 B:enabled=true
 B:xp=true
 I:hotbarX=10
 I:hotbarY=-30
 D:hotbarScale=1.5
}
");
        let v = super::VanillaHud::from(&c).unwrap();
        assert_eq!((v.hide[5], v.hide[0]), (true, false));
        // 640x360: hotbar em (229, 338, 182, 22); deslocada (10, -30) e 1.5x.
        assert_eq!(super::VanillaHud::base(0, 640, 360), [229, 338, 182, 22]);
        assert_eq!(v.bounds(0, 640, 360), [239.0, 308.0, 273.0, 33.0]);
        let t = v.transform(0, 640, 360).unwrap();
        // O canto de cima da peça vai para a posição nova.
        assert_eq!((t[0] * 229.0 + t[4], t[3] * 338.0 + t[5]), (239.0, 308.0));
        assert_eq!(v.transform(1, 640, 360), None);
        assert!(super::VanillaHud::from(&super::LzConfig::parse("mod_vanillahud {
 B:enabled=false
}
")).is_none());
    }
}

#[cfg(test)]
mod tema_unico_tests {
    use super::*;

    const CFG: &str = "lz_interface {\n    B:animacoes=true\n    I:tema=1\n    B:vidro=true\n}\n\nmod_crosshair {\n    I:style=2\n}\n\nmod_direction {\n    I:style=1\n}\n";

    #[test]
    fn tema_classico_ou_grafite_vira_vidro() {
        for t in ["0", "1", "7", "abc"] {
            let text = CFG.replace("I:tema=1", &format!("I:tema={t}"));
            let out = migrate_text(&text).expect("migra");
            let c = LzConfig::parse(&out);
            assert_eq!(c.raw("lz_interface", "tema"), Some(THEME_GLASS), "tema={t}");
            // O resto fica como estava, inclusive o `style` da mira e da direção (não é o tema).
            assert_eq!(c.raw("mod_crosshair", "style"), Some("2"));
            assert_eq!(c.raw("mod_direction", "style"), Some("1"));
            assert_eq!(c.raw("lz_interface", "vidro"), Some("true"));
            assert_eq!(out.lines().count(), text.lines().count());
            // Idempotente: migrado não muda de novo.
            assert_eq!(migrate_text(&out), None);
        }
    }

    #[test]
    fn tema_sem_linha_ganha_a_linha_e_cfg_vazio_fica_quieto() {
        let sem = "lz_interface {\n    B:vidro=false\n}\n";
        let out = migrate_text(sem).unwrap();
        // Gravado explícito: o overlay do Mush lê `tema` com 0 (Clássico) de padrão.
        assert!(out.contains("I:tema=2"), "{out}");
        assert_eq!(LzConfig::parse(&out).raw("lz_interface", "vidro"), Some("false"));
        let sem_categoria = "mod_fps {\n    B:enabled=true\n}\n";
        assert_eq!(LzConfig::parse(&migrate_text(sem_categoria).unwrap()).raw("lz_interface", "tema"), Some("2"));
        assert_eq!(migrate_text(""), None);
        assert_eq!(migrate_text("# só comentário\n"), None);
        assert_eq!(migrate_text(&CFG.replace("I:tema=1", "I:tema=2")), None);
    }

    #[test]
    fn migracao_no_arquivo_grava_uma_vez() {
        let dir = std::env::temp_dir().join(format!("lz-migra-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lztweaks.cfg");
        std::fs::write(&path, CFG).unwrap();
        assert!(LzConfig::migrate_at(&path).unwrap(), "migra na primeira");
        assert_eq!(LzConfig::parse(&std::fs::read_to_string(&path).unwrap()).raw("lz_interface", "tema"), Some("2"));
        assert!(!dir.join("lztweaks.cfg.tmp").exists());
        assert!(!LzConfig::migrate_at(&path).unwrap(), "não regrava migrado");
        // Sem arquivo (jogador sem LzTweaks): nada é criado.
        let nenhum = dir.join("nao-existe.cfg");
        assert!(!LzConfig::migrate_at(&nenhum).unwrap());
        assert!(!nenhum.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn consulta_sem_alocar() {
        let c = LzConfig::parse(CFG);
        let ((), n) = crate::alloc_count::count(|| {
            for _ in 0..100 {
                std::hint::black_box(c.bool("lz_interface", "vidro", false));
                std::hint::black_box(c.int("mod_crosshair", "style", 0));
                std::hint::black_box(c.raw("nada", "nada"));
            }
        });
        assert_eq!(n, 0);
        let mut c = c;
        c.set("lz_interface", "tema", "2");
        c.set("novo", "chave", "x");
        assert_eq!(c.raw("lz_interface", "tema"), Some("2"));
        assert_eq!(c.raw("novo", "chave"), Some("x"));
    }

    /// No editor a XP é só a barra: não cobre a fileira dos corações (vida) e a origem acompanha a moldura, então o
    /// deslocamento gravado é o mesmo da peça inteira.
    #[test]
    fn moldura_da_xp_nao_cobre_a_vida() {
        let c = LzConfig::parse("mod_vanillahud {\n B:enabled=true\n I:xpY=-3\n D:xpScale=2.0\n}\n");
        let v = VanillaHud::from(&c).unwrap();
        let (w, h) = (427, 240);
        let (xp, vida) = (v.frame(XP_PIECE, w, h), v.frame(1, w, h));
        assert!(xp[1] >= vida[1] + vida[3] || vida[1] >= xp[1] + xp[3], "xp {xp:?} cobre a vida {vida:?}");
        let (ox, oy) = v.frame_origin(XP_PIECE, w, h);
        assert_eq!((xp[0] as i32 - ox, xp[1] as i32 - oy), (v.off[XP_PIECE].0, v.off[XP_PIECE].1));
        // As outras peças: a moldura é a caixa de sempre.
        assert_eq!(v.frame(0, w, h), v.bounds(0, w, h));
    }

    /// Estilo e contador por peça: padrão é o Minecraft; valores fora do intervalo ficam presos.
    #[test]
    fn estilo_e_contador_das_pecas() {
        let c = LzConfig::parse("mod_vanillahud {\n B:enabled=true\n I:healthStyle=1\n I:foodStyle=9\n B:armorCounter=true\n}\n");
        let v = VanillaHud::from(&c).unwrap();
        assert_eq!(v.style[1], STAT_STYLE_NUMBER);
        assert_eq!(v.style[2], STAT_STYLE_BAR, "preso no último estilo");
        assert_eq!(v.style[3], STAT_STYLE_VANILLA);
        assert!(v.counter[3] && !v.counter[1]);
        assert_eq!(STAT_STYLES.len(), STAT_STYLE_BAR as usize + 1);
        assert!(STAT_PIECES.iter().all(|&i| VANILLA_IDS[i] != "hotbar" && VANILLA_IDS[i] != "boss"));
    }
}
