//! Controles dos mods do lzofseven: Toggle Sneak, Auto Text, Zoom e Perspective FOV do LzTweaks
//! (`Features`, `Zoom`, `PerspectiveFov`), o Perspective Mod 3.0 (canelex) e a cor do contorno do bloco.
//! As teclas vêm do options.txt (`key_key.lztweaks.*`, `key_Toggle Perspective`), como no jogo Java.

use std::time::Instant;

use crate::lzcfg::LzConfig;
use crate::settings::Settings;

/// `Zoom` do LzTweaks (categoria `zoom` do lztweaks.cfg).
#[derive(Debug, Clone)]
pub struct Zoom {
    pub key: i32,
    level0: f64,
    smooth: bool,
    speed: f64,
    scroll: bool,
    sensitivity: f64,
    active: bool,
    level: f64,
    progress: f64,
    last: Option<Instant>,
    /// Do último quadro: o fator do FOV e o `eased` da sensibilidade.
    factor: f64,
    eased: f64,
}

impl Zoom {
    fn from(c: &LzConfig, key: i32) -> Self {
        let level0 = (c.float("zoom", "nivel", 4.0) as f64).clamp(1.5, 30.0);
        Self {
            key,
            level0,
            smooth: c.bool("zoom", "suave", true),
            speed: (c.float("zoom", "velocidade", 8.0) as f64).clamp(1.0, 40.0),
            scroll: c.bool("zoom", "rodaAjusta", true),
            sensitivity: (c.float("zoom", "sensibilidade", 0.6) as f64).clamp(0.1, 1.0),
            active: false,
            level: level0,
            progress: 0.0,
            last: None,
            factor: 1.0,
            eased: 0.0,
        }
    }

    /// `onClientTick` (fim do tick): ao começar o zoom o nível volta ao da config.
    fn tick(&mut self, want: bool) {
        if want && !self.active {
            self.active = true;
            self.level = self.level0;
        } else if !want && self.active {
            self.active = false;
        }
    }

    /// `onRender` (START): anda a animação e devolve o fator do FOV.
    fn frame(&mut self, now: Instant) -> f64 {
        let dt = self.last.map_or(0.0, |l| now.duration_since(l).as_secs_f64().min(0.1));
        self.last = Some(now);
        let target = if self.active { 1.0 } else { 0.0 };
        if !self.smooth {
            self.progress = target;
        } else {
            self.progress += (target - self.progress) * (1.0 - (-self.speed * dt).exp());
            if (target - self.progress).abs() < 0.001 {
                self.progress = target;
            }
        }
        if self.progress <= 0.0 {
            self.factor = 1.0;
            self.eased = 0.0;
            return 1.0;
        }
        let p = self.progress;
        self.eased = p * p * (3.0 - 2.0 * p);
        self.factor = 1.0 + (self.level - 1.0) * self.eased;
        self.factor
    }
}

/// `mod_animacoes`: o estilo do OverflowAnimations (Polyfrost) que o Lohan usa no OneClient
/// (`overflowanimations-1.8.9.json`). Desligado, ou sem lztweaks.cfg, tudo segue o Java 1.8.9 puro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Animacoes {
    /// `equipAnimationVersion = V1_7`: trocar de slot re-equipa; a mesma pilha com outra quantidade ou NBT não.
    pub equip_1_7: bool,
    /// `sneakAnimation = V1_7` com `longerUnsneak = LONG`: o olho desce na hora e sobe suave; o modelo
    /// agachado perde o `translate(0, 0.2, 0)` e o próprio jogador desce junto com o olho.
    pub agachar_1_7: bool,
    /// `sneakBobbing = V1_21_2`: o balanço da câmera segue andando agachado.
    pub balanco_agachado: bool,
    /// Old Animations (1.7.10): o soco continua com a espada defendendo, comendo e no arco.
    pub blockhit: bool,
    /// Segurar o ataque usando um item balança a mão (só a animação local, sem pacote).
    pub soco_usando: bool,
    /// Itens planos na mão em 1ª e 3ª pessoa no ângulo do 1.7 (espada, ferramentas, vara) e a defesa do 1.7.
    pub itens_1_7: bool,
    /// O arco estica no eixo do item, como no 1.7.
    pub arco_1_7: bool,
    /// Corações sem piscar ao tomar dano nem ao curar.
    pub vida_sem_piscar: bool,
}

impl Animacoes {
    const MOD: &'static str = "mod_animacoes";
    /// O padrão de cada escolha é o do OneClient do Lohan.
    pub const EQUIP: [&'static str; 2] = ["1.7", "1.8"];
    pub const AGACHAR: [&'static str; 2] = ["1.7 (levantar suave)", "1.8"];

    fn from(c: &LzConfig) -> Self {
        if !(c.present() && c.bool(Self::MOD, "enabled", true)) {
            return Self::default();
        }
        Self {
            equip_1_7: c.int(Self::MOD, "equip", 0) == 0,
            agachar_1_7: c.int(Self::MOD, "agachar", 0) == 0,
            balanco_agachado: c.bool(Self::MOD, "balancoAgachado", true),
            blockhit: c.bool(Self::MOD, "blockhit", true),
            soco_usando: c.bool(Self::MOD, "socoUsando", true),
            itens_1_7: c.bool(Self::MOD, "itens17", true),
            arco_1_7: c.bool(Self::MOD, "arco17", true),
            vida_sem_piscar: c.bool(Self::MOD, "vidaSemPiscar", false),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LzMods {
    /// `mod_animacoes`.
    pub anim: Animacoes,
    /// `mod_sneak`: a tecla alterna o agachar.
    pub sneak_key: i32,
    pub sneak: bool,
    /// `mod_autotext`: (tecla, mensagem) e o intervalo mínimo em ms.
    autotext: Vec<(i32, String)>,
    autotext_cooldown: u64,
    autotext_at: Option<Instant>,
    pub zoom: Option<Zoom>,
    /// Perspective Mod: tecla (0 = mod ausente), yaw/pitch da câmera solta e a visão de antes.
    pub perspective_key: i32,
    /// Perspective Mod no modo segurar: soltar a tecla volta a câmera (`mod_perspective`/`segurar`).
    pub perspective_hold: bool,
    pub perspective: Option<(f32, f32)>,
    pub prev_view: u8,
    /// `mod_perspectivefov`: graus por passo da roda, suave, e (alvo, atual) enquanto ativo.
    persp_fov: Option<(f32, bool)>,
    persp_state: Option<(f32, f32)>,
    persp_last: Option<Instant>,
    /// Teclas do cronômetro (vale com o módulo desligado, como no `Features.tick`) e do Toggle Sprint (0 = desligado).
    pub stopwatch_key: i32,
    pub sprint_key: i32,
    /// `mod_ping.consultarServidor`: com o TAB aberto, pergunta o ping de cada jogador pelo `/ping` nos servidores
    /// que mandam 0 na lista (`crate::ping_tab`).
    pub ping_consulta: bool,
    pub item_lock_key: i32,
    pub waypoint_keys: Option<[i32; 3]>,
    /// `mod_blockoverlay`: cor RGBA e espessura da linha (o vanilla é preto 40% com 2 px).
    pub outline: ([u8; 4], f64),
    /// `mod_blockoverlay` `fill`: a cor do preenchimento (RGBA).
    pub outline_fill: Option<[u8; 4]>,
    /// `mod_particles`: (multiplicador de críticos, sempre mostrar a de afiação).
    pub particles: Option<(i32, bool)>,
    /// `mod_fullbright`: a gama enquanto ligado (`level`).
    pub fullbright: Option<f32>,
    /// `mod_time`: a hora fixa (`hour`).
    pub time_hour: Option<f64>,
    /// `mod_autogg`: (mensagem, frases em minúsculas, atraso em ms).
    pub autogg: Option<(String, Vec<String>, u64)>,
    /// `Features.ggAt` / `ggLast`.
    pub gg_at: Option<Instant>,
    pub gg_last: Option<Instant>,
    /// `mod_nickhider`: o nome que aparece no lugar do da sessão.
    pub nickhider: Option<String>,
    /// `mod_hitbox`.
    pub hitbox: Option<Hitbox>,
    /// `mod_blur`.
    pub blur: Option<BlurCfg>,
    /// `mod_rearview` e a tecla `key.lztweaks.rearview` (vale com o módulo desligado: ela liga e desliga).
    pub rear: Option<RearCfg>,
    pub rear_key: i32,
}

/// `mod_rearview` (`RearView.java`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RearCfg {
    pub fov: f32,
    pub pitch: f32,
    pub mirror: bool,
    pub track: bool,
    pub track_distance: f64,
    pub scale: f32,
    pub width: f32,
    pub ratio: f32,
    pub quality: f32,
    pub every: u32,
    pub border: bool,
    pub border_color: u32,
    pub radius: f32,
    pub x: i32,
    pub y: i32,
}

impl RearCfg {
    /// `RearView.size`: largura e altura em unidades da GUI, antes do tamanho do HUD.
    pub fn size(&self) -> (f32, f32) {
        (self.width.trunc(), (self.width.trunc() / self.ratio).round().max(20.0))
    }

    /// Tamanho da textura do espelho: `size * scale * fator da GUI * qualidade`, no mínimo 16.
    pub fn texture_size(&self, gui_scale: f32) -> (u32, u32) {
        let (w, h) = self.size();
        let q = self.quality / 100.0;
        (((w * self.scale * gui_scale * q).round() as u32).max(16), ((h * self.scale * gui_scale * q).round() as u32).max(16))
    }
}

/// `mod_blur` (`Blur.java`): intensidade (raio em pixels), transição em ms e em quais telas desfocar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurCfg {
    pub radius: f32,
    pub fade_ms: f32,
    pub inventory: bool,
    pub pause: bool,
    pub client: bool,
    pub chat: bool,
    pub other: bool,
}

/// A tela de cima, para o `Blur.wanted`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlurScreen {
    Chat,
    Container,
    Pause,
    /// As telas do Lz Client (RSHIFT); `true` no Editor de HUD, que nunca desfoca.
    Client(bool),
    Other,
}

impl BlurCfg {
    /// `Blur.wanted`.
    pub fn wanted(&self, screen: BlurScreen) -> bool {
        match screen {
            BlurScreen::Chat => self.chat,
            BlurScreen::Container => self.inventory,
            BlurScreen::Pause => self.pause,
            BlurScreen::Client(editor) => self.client && !editor,
            BlurScreen::Other => self.other,
        }
    }

    /// `Blur.frame`: o raio com a entrada `Anim.outCubic` ao longo do `fade`.
    pub fn radius_at(&self, ms_open: f32) -> f32 {
        let t = if self.fade_ms <= 0.0 { 1.0 } else { (ms_open / self.fade_ms).min(1.0) };
        self.radius * (1.0 - (1.0 - t).powi(3))
    }
}

/// `mod_hitbox` (`Features.hitboxes`): cor e espessura da linha, linha do olhar, só jogadores e distância máxima.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hitbox {
    pub color: [u8; 4],
    pub width: f64,
    pub look: bool,
    pub players: bool,
    pub distance: f64,
}

/// LWJGL de uma keybind de mod gravada no options.txt (`key_<desc>:<código>`).
fn extra_key(s: &Settings, desc: &str) -> Option<i32> {
    let k = format!("key_{desc}");
    s.extra.iter().find(|(n, _)| *n == k).and_then(|(_, v)| v.trim().parse().ok())
}

impl LzMods {
    pub fn from(c: &LzConfig, s: &Settings) -> Self {
        let on = |m: &str| c.present() && c.bool(m, "enabled", false);
        let lz_key = |n: &str| extra_key(s, &format!("key.lztweaks.{n}")).unwrap_or(0);
        let mut m = Self { outline: ([0, 0, 0, 102], 2.0), ..Default::default() };
        if on("mod_sneak") {
            m.sneak_key = lz_key("sneak");
        }
        if c.present() {
            m.stopwatch_key = lz_key("stopwatch");
        }
        if on("mod_sprint") {
            m.sprint_key = extra_key(s, "key.lztweaks.sprint").unwrap_or(47);
        }
        m.ping_consulta = c.present() && c.bool("mod_ping", "enabled", true) && c.bool("mod_ping", "consultarServidor", true);
        if on("mod_itemlock") {
            let key = "key.lztweaks.itemlock";
            m.item_lock_key = extra_key(s, key).unwrap_or_else(|| crate::lzopts::default_key(key));
        }
        if on("mod_waypoints") {
            m.waypoint_keys = Some(["waypointAdd", "waypointNext", "waypointRemove"].map(|name| {
                let key = format!("key.lztweaks.{name}");
                extra_key(s, &key).unwrap_or_else(|| crate::lzopts::default_key(&key))
            }));
        }
        if on("mod_autotext") {
            m.autotext = (0..6).map(|i| (lz_key(&format!("autotext{}", i + 1)), c.text("mod_autotext", &format!("text{i}"), "").trim().to_string())).collect();
            m.autotext_cooldown = c.float("mod_autotext", "cooldown", 1000.0).max(0.0) as u64;
        }
        if c.present() && c.bool("zoom", "ativo", true) {
            let key = extra_key(s, "key.lztweaks.zoom").unwrap_or(46);
            m.zoom = Some(Zoom::from(c, key));
        }
        // A tecla é a do Perspective Mod do Java (`key_Toggle Perspective`): sem o lztweaks.cfg só ela (Java puro). Com o
        // cfg (o APK grava o padrão na primeira abertura) vale o módulo `perspective` do menu, com F quando o options.txt
        // não tem a tecla; desligado no menu, a tecla não faz nada.
        let tecla = extra_key(s, "Toggle Perspective");
        if !c.present() {
            m.perspective_key = tecla.unwrap_or(0);
        } else if c.bool("mod_perspective", "enabled", true) {
            m.perspective_key = tecla.unwrap_or_else(|| crate::lzopts::default_key("Toggle Perspective"));
            m.perspective_hold = c.bool("mod_perspective", "segurar", false);
        }
        if on("mod_perspectivefov") {
            m.persp_fov = Some((c.float("mod_perspectivefov", "step", 5.0), c.bool("mod_perspectivefov", "smooth", true)));
        }
        if on("mod_particles") {
            m.particles = Some((c.float("mod_particles", "crits", 2.0) as i32, c.bool("mod_particles", "sharp", true)));
        }
        if on("mod_fullbright") {
            m.fullbright = Some(c.float("mod_fullbright", "level", 10.0));
        }
        if on("mod_time") {
            m.time_hour = Some(c.float("mod_time", "hour", 12.0) as f64);
        }
        if on("mod_autogg") {
            let triggers = c.text("mod_autogg", "triggers", "venceu,vencedor,vitória,fim de jogo,winner");
            let triggers = triggers.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect();
            m.autogg = Some((c.text("mod_autogg", "message", "gg").trim().to_string(), triggers, c.float("mod_autogg", "delay", 700.0).max(0.0) as u64));
        }
        if on("mod_hitbox") {
            let col = c.color("mod_hitbox", "color", 0xFFFF_FFFF);
            m.hitbox = Some(Hitbox {
                color: [(col >> 16) as u8, (col >> 8) as u8, col as u8, (col >> 24) as u8],
                width: c.float("mod_hitbox", "width", 1.5) as f64,
                look: c.bool("mod_hitbox", "look", true),
                players: c.bool("mod_hitbox", "players", true),
                distance: c.float("mod_hitbox", "distance", 32.0) as f64,
            });
        }
        if on("mod_blur") {
            let b = |k: &str, d: bool| c.bool("mod_blur", k, d);
            m.blur = Some(BlurCfg {
                radius: c.float("mod_blur", "radius", 8.0),
                fade_ms: c.float("mod_blur", "fade", 200.0),
                inventory: b("inventory", true),
                pause: b("pause", true),
                client: b("client", true),
                chat: b("chat", false),
                other: b("other", true),
            });
        }
        m.rear_key = if c.present() { extra_key(s, "key.lztweaks.rearview").unwrap_or(49) } else { 0 };
        if on("mod_rearview") {
            let f = |k: &str, d: f32| c.float("mod_rearview", k, d);
            m.rear = Some(RearCfg {
                fov: f("fov", 70.0),
                pitch: f("pitch", 0.0),
                mirror: c.bool("mod_rearview", "mirror", true),
                track: c.bool("mod_rearview", "trackPlayers", false),
                track_distance: f("trackDistance", 32.0) as f64,
                scale: f("scale", 1.0),
                width: f("width", 180.0),
                ratio: f("ratio", 3.0).max(0.1),
                quality: f("quality", 100.0),
                every: (f("every", 1.0) as u32).max(1),
                border: c.bool("mod_rearview", "border", true),
                border_color: c.color("mod_rearview", "borderColor", 0xC000_0000),
                radius: f("radius", 3.0),
                x: c.int("mod_rearview", "x", -6),
                y: c.int("mod_rearview", "y", -1),
            });
        }
        if on("mod_nickhider") {
            m.nickhider = Some(c.text("mod_nickhider", "name", "Voce"));
        }
        if on("mod_blockoverlay") {
            let col = c.color("mod_blockoverlay", "color", 0x6600_0000);
            m.outline = ([(col >> 16) as u8, (col >> 8) as u8, col as u8, (col >> 24) as u8], c.float("mod_blockoverlay", "width", 2.0) as f64);
            if c.bool("mod_blockoverlay", "fill", false) {
                let f = c.color("mod_blockoverlay", "fillColor", 0x22FF_FFFF);
                m.outline_fill = Some([(f >> 16) as u8, (f >> 8) as u8, f as u8, (f >> 24) as u8]);
            }
        }
        m.anim = Animacoes::from(c);
        m
    }

    /// Auto Text: a mensagem da tecla, respeitando o intervalo (uma por aperto).
    pub fn autotext_for(&mut self, code: i32, now: Instant) -> Option<String> {
        let msg = self.autotext.iter().find(|(k, t)| *k == code && !t.is_empty())?.1.clone();
        if self.autotext_at.is_some_and(|t| (now.duration_since(t).as_millis() as u64) < self.autotext_cooldown) {
            return None;
        }
        self.autotext_at = Some(now);
        Some(msg.chars().take(100).collect())
    }

    /// `Features.world`: `setWorldTime((long)(((h-6)*1000+24000)%24000))`.
    pub fn fixed_time(&self) -> Option<i64> {
        self.time_hour.map(|h| (((h - 6.0) * 1000.0 + 24000.0) % 24000.0) as i64)
    }

    /// `Features.chat` (Auto GG): uma mensagem do chat (não a barra de ação) com uma das frases marca o gg para
    /// daqui a `delay` ms, se nenhum está marcado e o último foi há mais de 10 s.
    pub fn autogg_chat(&mut self, plain: &str, position: u8, now: Instant) {
        let Some((_, triggers, delay)) = &self.autogg else { return };
        if position == 2 || self.gg_at.is_some() || self.gg_last.is_some_and(|t| now.duration_since(t).as_millis() <= 10_000) {
            return;
        }
        let low = plain.to_lowercase();
        if triggers.iter().any(|t| low.contains(t.as_str())) {
            self.gg_at = Some(now + std::time::Duration::from_millis(*delay));
        }
    }

    /// `Features.tick` (Auto GG): chegou a hora, devolve a mensagem a mandar (vazia não manda).
    pub fn autogg_tick(&mut self, now: Instant) -> Option<String> {
        if self.gg_at.is_none_or(|t| now < t) {
            return None;
        }
        self.gg_at = None;
        self.gg_last = Some(now);
        let msg = self.autogg.as_ref().map(|a| a.0.clone()).unwrap_or_default();
        (!msg.is_empty()).then_some(msg)
    }

    /// `Features.chat` (Ocultar nick): o texto formatado com o nome da sessão trocado, se ele aparece.
    pub fn hide_nick(&self, formatted: &str, me: &str) -> Option<String> {
        let fake = self.nickhider.as_ref()?;
        (!fake.is_empty() && !me.is_empty() && formatted.contains(me)).then(|| formatted.replace(me, fake))
    }

    pub fn zoom_tick(&mut self, want: bool) {
        if let Some(z) = &mut self.zoom {
            z.tick(want);
        }
    }

    /// Multiplicador da sensibilidade do mouse durante o zoom.
    pub fn sens_mul(&self) -> f32 {
        self.zoom.as_ref().map_or(1.0, |z| (1.0 - z.eased * (1.0 - z.sensitivity)) as f32)
    }

    /// Roda do mouse em jogo: `true` quando um mod ficou com ela (a hotbar não troca).
    /// `PerspectiveFov.scroll` (prioridade mais alta, só sem o zoom) e depois `Zoom.onMouse`.
    pub fn wheel(&mut self, step: i32, zoom_down: bool, fov_setting: f32) -> bool {
        if step == 0 {
            return false;
        }
        if let (Some((deg, _)), Some(_), false) = (self.persp_fov, self.perspective, zoom_down) {
            let (t, _) = self.persp_state.get_or_insert((fov_setting, fov_setting));
            *t = (*t + if step > 0 { -deg } else { deg }).clamp(30.0, 110.0);
            return true;
        }
        match &mut self.zoom {
            Some(z) if zoom_down && z.scroll => {
                z.level = (z.level * if step > 0 { 1.25 } else { 0.8 }).clamp(1.5, 30.0);
                true
            }
            _ => false,
        }
    }

    /// Por quadro: (fator do zoom, FOV do Perspective FOV quando ativo).
    pub fn frame(&mut self, now: Instant, fov_setting: f32) -> (f32, Option<f32>) {
        let factor = self.zoom.as_mut().map_or(1.0, |z| z.frame(now));
        let enabled = self.persp_fov.is_some() && self.perspective.is_some();
        if !enabled {
            self.persp_state = None;
            self.persp_last = None;
            return (factor as f32, None);
        }
        let (target, current) = self.persp_state.get_or_insert((fov_setting, fov_setting));
        let dt = self.persp_last.map_or(0.0, |l| now.duration_since(l).as_secs_f64().min(0.1));
        self.persp_last = Some(now);
        if self.persp_fov.is_some_and(|(_, smooth)| smooth) {
            *current += (*target - *current) * (1.0 - (-dt * 16.0).exp()) as f32;
        } else {
            *current = *target;
        }
        (factor as f32, Some((*current as f64 / factor) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(extra: &[(&str, &str)]) -> Settings {
        let mut s = Settings::default();
        s.extra = extra.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        s
    }

    #[test]
    fn animacoes_seguem_o_oneclient_por_padrao_e_desligam_para_o_vanilla() {
        let s = settings(&[]);
        // Módulo sem opções gravadas: o estilo do OverflowAnimations do Lohan.
        let on = LzMods::from(&LzConfig::parse("mod_fps {\n B:enabled=true\n}\n"), &s).anim;
        let pacote = Animacoes { equip_1_7: true, agachar_1_7: true, balanco_agachado: true, blockhit: true, soco_usando: true, itens_1_7: true, arco_1_7: true, vida_sem_piscar: false };
        assert_eq!(on, pacote);
        let off = LzMods::from(&LzConfig::parse("mod_animacoes {\n B:enabled=false\n}\n"), &s).anim;
        assert_eq!(off, Animacoes::default());
        let mixed = LzMods::from(&LzConfig::parse("mod_animacoes {\n B:enabled=true\n I:equip=1\n I:agachar=0\n B:balancoAgachado=false\n}\n"), &s).anim;
        assert_eq!(mixed, Animacoes { equip_1_7: false, balanco_agachado: false, ..pacote });
        let so_pacote = LzMods::from(&LzConfig::parse("mod_animacoes {\n B:blockhit=false\n B:socoUsando=false\n B:itens17=false\n B:arco17=false\n B:vidaSemPiscar=true\n}\n"), &s).anim;
        assert_eq!(so_pacote, Animacoes { blockhit: false, soco_usando: false, itens_1_7: false, arco_1_7: false, vida_sem_piscar: true, ..pacote });
        // Sem lztweaks.cfg nenhum mod vale: Java puro.
        assert_eq!(LzMods::from(&LzConfig::parse(""), &s).anim, Animacoes::default());
    }

    #[test]
    fn perspective_no_menu_com_f_por_padrao() {
        let nada = settings(&[]);
        let java = settings(&[("key_Toggle Perspective", "19")]);
        let cfg = |t: &str| LzConfig::parse(t);
        // Java puro: só a tecla do mod Java.
        assert_eq!(LzMods::from(&cfg(""), &nada).perspective_key, 0);
        assert_eq!(LzMods::from(&cfg(""), &java).perspective_key, 19);
        // Com o lztweaks.cfg (APK): ligado por padrão, F sem a tecla no options.txt, a do Java quando existe.
        let m = LzMods::from(&cfg("mod_fps {\n B:enabled=true\n}\n"), &nada);
        assert_eq!((m.perspective_key, m.perspective_hold), (33, false));
        assert_eq!(LzMods::from(&cfg("mod_fps {\n B:enabled=true\n}\n"), &java).perspective_key, 19);
        let m = LzMods::from(&cfg("mod_perspective {\n B:enabled=true\n B:segurar=true\n}\n"), &nada);
        assert_eq!((m.perspective_key, m.perspective_hold), (33, true));
        // Desligado no menu: nem a tecla do Java vale.
        assert_eq!(LzMods::from(&cfg("mod_perspective {\n B:enabled=false\n}\n"), &java).perspective_key, 0);
    }

    #[test]
    fn teclas_e_modulos_do_options_e_do_lztweaks() {
        let c = LzConfig::parse("mod_sneak {\n B:enabled=true\n}\nmod_autotext {\n B:enabled=true\n I:cooldown=250\n S:text0=/ping\n S:text3=/playagain\n}\nzoom {\n B:ativo=true\n D:nivel=4.0\n}\nmod_blockoverlay {\n B:enabled=true\n S:color=F0949292\n D:width=4.0\n}\nmod_perspectivefov {\n B:enabled=true\n I:step=5\n B:smooth=false\n}\n");
        let s = settings(&[("key_key.lztweaks.sneak", "27"), ("key_key.lztweaks.autotext1", "25"), ("key_key.lztweaks.autotext4", "181"), ("key_Toggle Perspective", "19")]);
        let mut m = LzMods::from(&c, &s);
        assert_eq!((m.sneak_key, m.perspective_key), (27, 19));
        assert_eq!(m.outline, ([0x94, 0x92, 0x92, 0xF0], 4.0));
        let t = Instant::now();
        assert_eq!(m.autotext_for(25, t).as_deref(), Some("/ping"));
        // Intervalo de 250 ms entre envios; tecla sem texto não manda nada.
        assert_eq!(m.autotext_for(181, t + std::time::Duration::from_millis(100)), None);
        assert_eq!(m.autotext_for(181, t + std::time::Duration::from_millis(300)).as_deref(), Some("/playagain"));
        assert_eq!(m.autotext_for(38, t + std::time::Duration::from_secs(5)), None);
        // Zoom com C (padrão do mod): sem suavizar, 4x de uma vez; a roda aumenta 1.25x.
        let z = m.zoom.as_mut().unwrap();
        assert_eq!(z.key, 46);
        z.smooth = false;
        m.zoom_tick(true);
        assert_eq!(m.frame(t, 84.0).0, 4.0);
        assert!((m.sens_mul() - 0.6).abs() < 1e-6);
        assert!(m.wheel(1, true, 84.0));
        assert_eq!(m.frame(t, 84.0).0, 5.0);
        // Perspective FOV: a roda tira 5 graus do FOV (sem zoom), dividido pelo zoom quando os dois estão ativos.
        m.zoom_tick(false);
        m.frame(t, 84.0);
        m.perspective = Some((0.0, 0.0));
        assert!(m.wheel(1, false, 84.0));
        assert_eq!(m.frame(t, 84.0), (1.0, Some(79.0)));
        assert_eq!(LzMods::from(&LzConfig::default(), &Settings::default()).outline, ([0, 0, 0, 102], 2.0));
    }

    #[test]
    fn features_do_lztweaks() {
        let c = LzConfig::parse("mod_time {\n B:enabled=true\n D:hour=3.5\n}\nmod_fullbright {\n B:enabled=true\n I:level=10\n}\nmod_particles {\n B:enabled=true\n I:crits=4\n B:sharp=false\n}\nmod_autogg {\n B:enabled=true\n S:message=gg wp\n S:triggers=Venceu, winner\n I:delay=500\n}\nmod_nickhider {\n B:enabled=true\n S:name=Voce\n}\n");
        let mut m = LzMods::from(&c, &Settings::default());
        // (3.5-6)*1000+24000 = 21500; meio-dia (12) = 6000.
        assert_eq!(m.fixed_time(), Some(21500));
        assert_eq!((m.fullbright, m.particles), (Some(10.0), Some((4, false))));
        let t = Instant::now();
        let ms = std::time::Duration::from_millis;
        m.autogg_chat("Fulano VENCEU a partida!", 2, t);
        assert!(m.gg_at.is_none());
        m.autogg_chat("Fulano VENCEU a partida!", 0, t);
        assert_eq!(m.autogg_tick(t + ms(400)), None);
        assert_eq!(m.autogg_tick(t + ms(500)).as_deref(), Some("gg wp"));
        // No máximo um a cada 10 s.
        m.autogg_chat("winner: time azul", 0, t + ms(5000));
        assert!(m.gg_at.is_none());
        m.autogg_chat("winner: time azul", 0, t + ms(10_600));
        assert!(m.gg_at.is_some());
        assert_eq!(m.hide_nick("§e<Lohan> oi Lohan§r", "Lohan").as_deref(), Some("§e<Voce> oi Voce§r"));
        assert_eq!(m.hide_nick("§eoutro§r", "Lohan"), None);
    }
}
