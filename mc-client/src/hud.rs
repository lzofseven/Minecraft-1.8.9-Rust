//! HUD do jogo (porte de GuiIngame, GuiNewChat, GuiChat e do placar lateral).

use std::collections::{HashMap, HashSet};

use mc_render::ui::{strip_codes, UiBatch, ICONS, PORTAL, PUMPKIN_BLUR, UNDERWATER, WIDGETS};

use crate::entity_net::EntityPacket;
use crate::gui;
use crate::hud_stats::{BossStatus, HealthBlink, HorseJump, Portal, Stats};
use crate::hud_track::Track;
use crate::potion::{self, Effects};

pub use crate::chat_gui::ChatCfg;
use crate::chat_gui::{ChatEffect, ChatScreen, HoverCtx, NewChat};

/// Posição do mouse como o chat precisa (`Mouse.getX/getY` e as coordenadas de GUI).
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatMouse {
    /// Pixels da janela com a origem embaixo à esquerda (LWJGL).
    pub raw_x: i32,
    pub raw_y: i32,
    /// Fator de escala da GUI.
    pub factor: i32,
    /// Pixels de GUI (origem em cima à esquerda).
    pub gx: i32,
    pub gy: i32,
}

#[derive(Default)]
pub struct Team {
    pub prefix: String,
    pub suffix: String,
    /// `Team.EnumVisible`: 0 always, 1 never, 2 hideForOtherTeams, 3 hideForOwnTeam.
    pub visibility: u8,
    /// `getChatFormat().getColorIndex()` quando é uma das 16 cores (RESET por padrão).
    pub color: Option<u8>,
    /// `getSeeFriendlyInvisiblesEnabled`: os jogadores do time veem os colegas invisíveis (como fantasmas).
    pub see_friendly_invisibles: bool,
}

#[derive(Default)]
pub struct Scoreboard {
    pub objectives: HashMap<String, String>,
    /// Pontos por objetivo: jogador -> pontos.
    pub scores: HashMap<String, HashMap<String, i32>>,
    pub teams: HashMap<String, Team>,
    pub player_team: HashMap<String, String>,
    pub sidebar: Option<String>,
    /// Espaço 0 (lista do tab).
    pub list: Option<String>,
    /// Espaço 2 (abaixo do nome, `RenderPlayer.renderOffsetLivingLabel`).
    pub below_name: Option<String>,
    /// Objetivos com tipo de exibição `hearts`.
    pub hearts: HashSet<String>,
    /// Espaços 3..18: placar lateral de quem está num time da cor 0..15.
    pub team_sidebar: [Option<String>; 16],
    /// O próprio nome (`thePlayer.getName()`), para o placar lateral por cor do time.
    pub me: String,
}

impl Scoreboard {
    /// `GuiIngame.renderGameOverlay`: o espaço 3 + cor do time do jogador, senão o 1.
    pub fn sidebar_objective(&self) -> Option<&String> {
        let color = self.player_team.get(&self.me).and_then(|t| self.teams.get(t)).and_then(|t| t.color);
        color.and_then(|c| self.team_sidebar[c as usize].as_ref()).or(self.sidebar.as_ref())
    }

    /// Nome com prefixo e sufixo do time (`ScorePlayerTeam.formatPlayerName`).
    pub fn format_name(&self, player: &str) -> String {
        match self.player_team.get(player).and_then(|t| self.teams.get(t)) {
            Some(t) => format!("{}{}{}", t.prefix, player, t.suffix),
            None => player.to_string(),
        }
    }
}

/// `GuiIngame.displayedTitle`, `displayedSubTitle` e `titlesTimer`.
#[derive(Default)]
pub struct Title {
    pub title: String,
    pub subtitle: String,
    pub timer: i32,
}

/// Estado mostrado pelo HUD.
pub struct Hud {
    pub ticks: u64,
    /// `GuiNewChat`.
    pub chat: NewChat,
    /// `GuiChat` aberta (`mc.currentScreen instanceof GuiChat`).
    pub chat_screen: Option<ChatScreen>,
    /// Chat persistente: rascunho e se o chat fica aberto nas trocas de mundo.
    pub chat_persist: crate::chat_persist::ChatPersist,
    /// Espelho de `chat_screen.is_some()` para quem só quer saber se o chat está aberto.
    pub chat_open: bool,
    pub chat_mouse: ChatMouse,
    pub title: Title,
    /// `titleFadeIn`, `titleDisplayTime` e `titleFadeOut` (lidos a cada quadro).
    pub title_times: (i32, i32, i32),
    pub action_bar: Option<(String, u64)>,
    pub scoreboard: Scoreboard,
    pub tab_header: String,
    pub tab_footer: String,
    pub show_tab: bool,
    pub tab: crate::tab_list::TabList,
    /// Largura da tela quando a lista do tab foi pedida neste quadro e ainda não foi desenhada.
    pub tab_pending: Option<i32>,
    pub show_debug: bool,
    /// `highlightingItemStack`, o nome dele (`getDisplayName`, itálico se é nome próprio) e
    /// `remainingHighlightTicks`; `heldItemTooltips` liga o desenho.
    highlighting: Option<mc_protocol::nbt::Slot>,
    highlight_name: String,
    remaining_highlight_ticks: i32,
    pub held_item_tooltips: bool,
    /// `GuiAchievement` e as conquistas já recebidas nesta conexão.
    pub achievements: crate::achievement_toast::Achievements,
    /// `showLagometer` (F3 com Alt) e os tempos de quadro que ele desenha.
    pub lagometer: bool,
    pub frames: crate::debug_overlay::FrameTimer,
    pub health: f32,
    pub food: i32,
    pub xp_bar: f32,
    pub xp_level: i32,
    pub selected: u8,
    pub locked_hotbar: [bool; 9],
    /// 0 sobrevivência, 1 criativo, 2 aventura, 3 espectador.
    pub gamemode: u8,
    /// Opções do chat (options.txt): visibilidade, opacidade, escala, largura e alturas (0..1).
    pub chat_cfg: ChatCfg,
    pub food_saturation: f32,
    pub hardcore: bool,
    /// `generic.maxHealth` do jogador (0x20) e `getTotalArmorValue` (calculado do inventário).
    pub max_health: f32,
    pub armor: i32,
    /// `hurtResistantTime` do jogador local (liga o pisca-pisca dos corações).
    pub hurt_resistant_time: i32,
    pub effects: Effects,
    pub track: Track,
    pub blink: HealthBlink,
    /// Old Animations: corações sem piscar nem mostrar a vida perdida (`mod_animacoes`).
    pub vida_sem_piscar: bool,
    pub boss: BossStatus,
    pub portal: Portal,
    pub horse_jump: HorseJump,
    /// Entidade em que o jogador está montado.
    pub riding: Option<i32>,
    /// Entradas de cada quadro, preenchidas pelo `game.rs`.
    pub env: Env,
    /// Brilho do vinheta (`prevVignetteBrightness`).
    pub vignette: f32,
    /// Ganchos do `--test-world`: forçam entradas que o servidor/mundo daria.
    pub force: Force,
    /// OptiFine/LzTweaks do jogador (fome, chefe, abóbora).
    pub vis: crate::lzcfg::Visuals,
    /// Scoreboard do LzTweaks (lztweaks.cfg do lzofseven); `None` desenha o vanilla.
    pub lz_scoreboard: Option<crate::lzcfg::ScoreboardHud>,
    /// `lz_interface.vidroPlacar`: o placar lateral (o do módulo e o do Minecraft) com fundo de vidro.
    pub sidebar_glass: bool,
    /// O painel do menu do RSHIFT aberto (px da GUI): o placar que o cruza não é desenhado (o lugar dele continua
    /// contando para os HUDs da âncora de baixo).
    pub menu_cover: Option<[f32; 4]>,
    /// HUD de poções do LzTweaks.
    pub lz_potions: Option<crate::lzcfg::PotionHud>,
    /// O Mush Overlay está na tela: os HUDs do LzTweaks saem da frente da tabela.
    pub lz_covered: bool,
    /// `mod_vanillahud`: peças da HUD escondidas, movidas e escaladas.
    pub lz_vanilla: Option<crate::lzcfg::VanillaHud>,
    /// `mod_titulos`: posição, tamanho, sombra e fundo do título, do subtítulo e da action bar (`None`: o Minecraft).
    pub lz_titulos: Option<crate::lzcfg::Titulos>,
    /// Caixas do placar e das poções neste quadro (id, caixa, tamanho) e se o editor de HUD está aberto.
    pub lz_bounds: Vec<(&'static str, [f32; 4], f32)>,
    pub editing_huds: bool,
}

/// Entradas forçadas pelo `MINE_RS_TEST_HUD` (só no mundo de teste).
#[derive(Clone, Debug, Default)]
pub struct Force {
    pub water: bool,
    pub pumpkin: bool,
    pub horse: bool,
}

/// O que o HUD lê do jogo a cada quadro.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// 0 primeira pessoa.
    pub third_person: u8,
    /// Capacete do jogador é uma abóbora (`Blocks.pumpkin`).
    pub helmet_pumpkin: bool,
    /// `isInsideOfMaterial(Material.water)` nos olhos.
    pub eyes_in_water: bool,
    /// `Entity.getBrightness` (0..1).
    pub brightness: f32,
    /// `Minecraft.isFancyGraphicsEnabled()`.
    pub fancy: bool,
    /// Aviso da borda do mundo para a vinheta (0 longe dela).
    pub border_warn: f32,
    /// `isRidingHorse()` (montado num cavalo selado).
    pub riding_horse: bool,
    pub yaw: f32,
    pub pitch: f32,
    /// Hora do relógio do sistema em ms (pisca-pisca dos corações).
    pub now_ms: u64,
    pub spectator: bool,
}

impl Default for Hud {
    fn default() -> Self {
        Self {
            ticks: 0,
            chat: NewChat::with_lz(if cfg!(test) { None } else { crate::lzcfg::LzChat::from(&crate::lzcfg::LzConfig::load()) }),
            chat_screen: None,
            chat_persist: crate::chat_persist::ChatPersist::new(if cfg!(test) {
                crate::chat_persist::ChatPersistCfg::default()
            } else {
                crate::chat_persist::ChatPersistCfg::from(&crate::lzcfg::LzConfig::load())
            }),
            chat_open: false,
            chat_mouse: ChatMouse::default(),
            title: Title::default(),
            title_times: (10, 70, 20),
            action_bar: None,
            scoreboard: Scoreboard::default(),
            tab_header: String::new(),
            tab_footer: String::new(),
            show_tab: false,
            tab: Default::default(),
            tab_pending: None,
            show_debug: false,
            highlighting: None,
            highlight_name: String::new(),
            remaining_highlight_ticks: 0,
            held_item_tooltips: true,
            achievements: Default::default(),
            lagometer: false,
            frames: Default::default(),
            health: 20.0,
            food: 20,
            chat_cfg: ChatCfg::default(),
            xp_bar: 0.0,
            xp_level: 0,
            selected: 0,
            locked_hotbar: [false; 9],
            gamemode: 0,
            food_saturation: 5.0,
            hardcore: false,
            max_health: 20.0,
            armor: 0,
            hurt_resistant_time: 0,
            effects: Effects::default(),
            track: Track::new(),
            blink: HealthBlink::default(),
            vida_sem_piscar: false,
            boss: BossStatus::default(),
            portal: Portal::default(),
            horse_jump: HorseJump::default(),
            riding: None,
            env: Env::default(),
            vignette: 0.0,
            force: Force::default(),
            vis: Default::default(),
            lz_scoreboard: if cfg!(test) { None } else { crate::lzcfg::ScoreboardHud::from(&crate::lzcfg::LzConfig::load()) },
            sidebar_glass: false,
            menu_cover: None,
            lz_potions: if cfg!(test) { None } else { crate::lzcfg::PotionHud::from(&crate::lzcfg::LzConfig::load()) },
            lz_covered: false,
            lz_vanilla: None,
            lz_titulos: None,
            lz_bounds: Vec::new(),
            editing_huds: false,
        }
    }
}

pub use crate::debug_overlay::DebugInfo;

impl Hud {
    /// `GuiNewChat.printChatMessage`.
    pub fn add_chat(&mut self, ui: &mut UiBatch, comp: &crate::chat::Component) {
        let open = self.chat_open;
        self.chat.print(ui, &self.chat_cfg, open, comp, self.ticks as i32);
    }

    /// `displayGuiScreen(new GuiChat(prefix))`: abre o chat com o texto inicial.
    /// Com o Chat persistente, o rascunho guardado entra no lugar do texto inicial.
    pub fn open_chat(&mut self, prefix: &str) {
        let text = self.chat_persist.opening_text(prefix);
        self.chat_screen = Some(ChatScreen::new(&text, self.chat.sent.len()));
        self.chat_open = true;
    }

    /// `GuiChat.onGuiClosed`. O texto não enviado vira o rascunho do Chat persistente.
    pub fn close_chat(&mut self) {
        if let Some(screen) = self.chat_screen.take() {
            self.chat_persist.on_close(screen.current_text(), screen.submitted());
        }
        self.chat_open = false;
        self.chat.reset_scroll();
    }

    /// Troca de tela do servidor (`Swap`) com o chat talvez aberto: fecha o chat se o 1.8.9 fecharia e o Chat
    /// persistente não o mantém. Devolve se o chat continua aberto.
    pub fn chat_swap(&mut self, t: crate::chat_persist::Swap) -> bool {
        if self.chat_open && self.chat_persist.cfg.closes_chat(t) {
            self.close_chat();
        }
        self.chat_open
    }

    /// A `Hud` nova de outra conexão (`NetHandlerPlayClient` novo): só o Chat persistente (rascunho da sessão do
    /// jogo e configuração) passa adiante.
    pub fn for_next_connection(&mut self) -> Self {
        self.close_chat();
        Self { chat_persist: std::mem::take(&mut self.chat_persist), ..Self::default() }
    }

    /// Chat mantido aberto pelo Chat persistente por cima de uma tela sem HUD (`GuiDownloadTerrain`): as linhas e
    /// o campo, como o `GuiChat` desenharia.
    pub fn draw_chat_over_screen(&mut self, ui: &mut UiBatch, w: f32, h: f32) {
        if self.chat_screen.is_none() {
            return;
        }
        self.draw_chat(ui, h);
        if let Some(screen) = &mut self.chat_screen {
            screen.draw(ui, w as i32, h as i32);
        }
    }

    /// `GuiChat.sendChatMessage(msg, addToHistory)`: guarda no histórico; o envio fica com o jogo.
    pub fn remember_sent(&mut self, msg: &str, add_to_history: bool) {
        if add_to_history {
            self.chat.add_sent(msg);
        }
    }

    /// Tecla com o chat aberto (`GuiChat.keyTyped`).
    pub fn chat_key(&mut self, ui: &mut UiBatch, code: winit::keyboard::KeyCode, text: Option<&str>, ctrl: bool, shift: bool) -> Vec<ChatEffect> {
        let Some(screen) = &mut self.chat_screen else { return Vec::new() };
        screen.key(ui, &mut self.chat, &self.chat_cfg, self.ticks as i32, code, text, ctrl, shift)
    }

    /// Roda do mouse com o chat aberto.
    pub fn chat_wheel(&mut self, up: bool, shift: bool) {
        if let Some(screen) = &self.chat_screen {
            screen.wheel(&mut self.chat, &self.chat_cfg, up, shift);
        }
    }

    /// Clique com o chat aberto (`GuiChat.mouseClicked`).
    pub fn chat_click(&mut self, ui: &mut UiBatch, button: i32, shift: bool) -> Vec<ChatEffect> {
        let m = self.chat_mouse;
        let span = self.chat.component_at(ui, &self.chat_cfg, true, m.raw_x, m.raw_y, m.factor);
        let Some(screen) = &mut self.chat_screen else { return Vec::new() };
        screen.mouse_clicked(ui, span.as_ref(), &self.chat_cfg, button, shift, m.gx, m.gy)
    }

    /// Resposta do servidor ao Tab (S3A).
    pub fn chat_tab_response(&mut self, ui: &mut UiBatch, names: &[String]) {
        if let Some(screen) = &mut self.chat_screen {
            screen.on_autocomplete_response(ui, &mut self.chat, &self.chat_cfg, self.ticks as i32, names);
        }
    }

    /// Dica do trecho sob o mouse (`GuiChat.drawScreen` -> `handleComponentHover`).
    pub fn draw_chat_hover(&mut self, ui: &mut UiBatch, w: i32, h: i32, ctx: &HoverCtx) {
        if !self.chat_open {
            return;
        }
        let m = self.chat_mouse;
        let Some(span) = self.chat.component_at(ui, &self.chat_cfg, true, m.raw_x, m.raw_y, m.factor) else { return };
        if let Some(ev) = &span.style.hover {
            if let Some(lines) = crate::chat_gui::hover_lines(ui, ev, ctx) {
                gui::tooltip(ui, &lines, m.gx, m.gy, w, h);
            }
        }
    }

    /// `GuiIngame.displayTitle`: só um dos casos vale por chamada (título, subtítulo ou os tempos).
    pub fn display_title(&mut self, title: Option<String>, subtitle: Option<String>, fade_in: i32, stay: i32, fade_out: i32) {
        let t = &mut self.title;
        if title.is_none() && subtitle.is_none() && fade_in < 0 && stay < 0 && fade_out < 0 {
            *t = Title::default();
        } else if let Some(s) = title {
            t.title = s;
            let (fi, st, fo) = self.title_times;
            t.timer = fi + st + fo;
        } else if let Some(s) = subtitle {
            t.subtitle = s;
        } else {
            let tt = &mut self.title_times;
            if fade_in >= 0 {
                tt.0 = fade_in;
            }
            if stay >= 0 {
                tt.1 = stay;
            }
            if fade_out >= 0 {
                tt.2 = fade_out;
            }
            if t.timer > 0 {
                t.timer = tt.0 + tt.1 + tt.2;
            }
        }
    }

    fn survival_like(&self) -> bool {
        self.gamemode == 0 || self.gamemode == 2
    }

    /// Editor de HUD: a peça `id` (`VANILLA_TARGETS`) aparece agora; no criativo vida, fome, armadura, ar e XP somem e a
    /// barra de chefe só existe com um chefe. Os HUDs do mod sempre aparecem (`true`).
    pub fn vanilla_piece_shown(&self, id: &str) -> bool {
        match id {
            "vhealth" | "vfood" | "varmor" | "vair" | "vxp" => self.survival_like(),
            "vboss" => !self.track.bosses.is_empty(),
            _ => true,
        }
    }

    /// `EntityPlayerSP.setPlayerSPHealth` + `FoodStats`: vida chegando do servidor (0x06).
    pub fn set_health(&mut self, health: f32, food: i32, saturation: f32, valid_before: bool) {
        if valid_before {
            let f = self.health - health;
            if f <= 0.0 {
                if f < 0.0 {
                    self.hurt_resistant_time = 10;
                }
            } else {
                self.hurt_resistant_time = 20;
            }
        }
        self.health = health;
        self.food = food;
        self.food_saturation = saturation;
    }

    /// Pacotes de entidade que o HUD acompanha (absorção, ar, vida da montaria, chefes, dano).
    pub fn entity_packet(&mut self, p: &EntityPacket, own: Option<i32>) {
        self.track.packet(p, own);
        if let EntityPacket::Status { id, status: 2 } = p {
            if Some(*id) == own {
                self.hurt_resistant_time = 20;
            }
        }
        if let EntityPacket::Attach { entity, vehicle, leash: false } = p {
            if Some(*entity) == own {
                self.riding = (*vehicle >= 0).then_some(*vehicle);
            }
        }
    }

    /// Novo `EntityPlayerSP` (entrada no mundo ou respawn): efeitos, montaria e entidades rastreadas somem.
    pub fn on_respawn(&mut self) {
        self.effects.clear();
        self.track = Track::new();
        self.riding = None;
        self.blink = HealthBlink::default();
        self.boss = BossStatus::default();
        self.portal = Portal::default();
        self.hurt_resistant_time = 0;
    }

    /// `MINE_RS_TEST_HUD=chave=valor,chave...` (mundo de teste): simula o que o servidor mandaria.
    /// Chaves: gm, health, max, absorb, food, sat, air, armor, poison, wither, regen, hunger, hardcore,
    /// hurt, water, pumpkin, portal, horse, mount=vida/max, boss=wither|dragon:vida/max, eff=id:amp:dur;...
    pub fn apply_test(&mut self, spec: &str) {
        for kv in spec.split(',').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let f = |d: f32| v.parse::<f32>().unwrap_or(d);
            let pair = |v: &str| v.split_once('/').map(|(a, b)| (a.parse::<f32>().unwrap_or(0.0), b.parse::<f32>().unwrap_or(20.0)));
            match k {
                "gm" => self.gamemode = f(0.0) as u8,
                "health" => self.health = f(20.0),
                "max" => self.max_health = f(20.0),
                "absorb" => self.track.absorption = f(0.0),
                "food" => self.food = f(20.0) as i32,
                "sat" => self.food_saturation = f(5.0),
                "air" => self.track.air = f(300.0) as i32,
                "armor" => self.armor = f(0.0) as i32,
                "hardcore" => self.hardcore = true,
                // Tela de depuração aberta (F3): eixos no lugar da mira.
                "f3" => self.show_debug = true,
                "hurt" => self.hurt_resistant_time = 20,
                "water" => self.force.water = true,
                "pumpkin" => self.force.pumpkin = true,
                "horse" => self.force.horse = true,
                "portal" => self.portal = Portal { time: f(0.8), prev: f(0.8) },
                "poison" | "wither" | "regen" | "hunger" => {
                    let id = match k {
                        "poison" => potion::POISON,
                        "wither" => potion::WITHER,
                        "regen" => potion::REGENERATION,
                        _ => potion::HUNGER,
                    };
                    self.effects.add(potion::Effect { id, amplifier: 0, duration: 1200, show_particles: true, duration_max: false });
                }
                "eff" => {
                    for e in v.split(';') {
                        let mut it = e.split(':').map(|x| x.parse::<i32>().unwrap_or(0));
                        let (id, amp, dur) = (it.next().unwrap_or(1), it.next().unwrap_or(0), it.next().unwrap_or(1200));
                        self.effects.add(potion::Effect { id: id as u8, amplifier: amp as i8, duration: dur, show_particles: true, duration_max: dur == 32767 });
                    }
                }
                "mount" => {
                    if let Some((h, m)) = pair(v) {
                        self.riding = Some(-1);
                        self.track.health.insert(-1, h);
                        self.track.max_health.insert(-1, m);
                    }
                }
                "boss" => {
                    let (kind, rest) = v.split_once(':').unwrap_or((v, "100/300"));
                    let (h, m) = pair(rest).unwrap_or((100.0, 300.0));
                    let k = if kind == "dragon" { crate::hud_track::ENDER_DRAGON } else { crate::hud_track::WITHER };
                    self.track.bosses.insert(-2, k);
                    self.track.health.insert(-2, h);
                    self.track.max_health.insert(-2, m);
                }
                _ => {}
            }
        }
    }

    /// Um tick do cliente (`GuiIngame.updateTick` + partes de `EntityLivingBase.onUpdate`).
    pub fn tick(&mut self, in_portal: bool, held: Option<(mc_protocol::nbt::Slot, String)>) -> bool {
        self.ticks += 1;
        if self.title.timer > 0 {
            self.title.timer -= 1;
            if self.title.timer <= 0 {
                self.title.title.clear();
                self.title.subtitle.clear();
            }
        }
        match held {
            None => self.remaining_highlight_ticks = 0,
            Some((s, name)) => {
                let same = self.highlighting.as_ref().is_some_and(|h| {
                    h.id == s.id && crate::containers::same_tags(&s, h) && (crate::containers::is_damageable(&s) || s.damage == h.damage)
                });
                if same {
                    if self.remaining_highlight_ticks > 0 {
                        self.remaining_highlight_ticks -= 1;
                    }
                } else {
                    self.remaining_highlight_ticks = 40;
                    self.highlight_name = name;
                }
                self.highlighting = Some(s);
            }
        }
        if self.hurt_resistant_time > 0 {
            self.hurt_resistant_time -= 1;
        }
        self.effects.tick();
        let confusion = self.effects.get(potion::CONFUSION).map_or(0, |e| e.duration);
        self.portal.tick(in_portal, confusion)
    }

    fn mount_health(&self) -> Option<crate::hud_stats::MountHealth> {
        self.riding.and_then(|id| self.track.mount(id))
    }

    /// Desenha tudo na área de GUI `w` x `h`.
    pub fn draw(&mut self, ui: &mut UiBatch, w: f32, h: f32, partial: f32, debug: &DebugInfo, lz_font: Option<&crate::lzhud::LzFont>) {
        // ScaledResolution: largura e altura são inteiras (teto).
        let (w, h) = (w.ceil(), h.ceil());
        let cx = (w / 2.0).floor();
        let (wi, hi) = (w as i32, h as i32);
        self.draw_overlays(ui, w, h, partial);
        // VanillaHud: cada peça com o deslocamento e o tamanho do mod_vanillahud (Pre/Post com push/popMatrix).
        let saved = ui.transform;
        let vh = self.lz_vanilla;
        let hidden = |i: usize| vh.is_some_and(|v| v.hide[i]);
        let piece = |ui: &mut UiBatch, i: usize| ui.transform = vh.and_then(|v| v.transform(i, wi, hi)).or(saved);
        if self.gamemode != 3 && !hidden(0) {
            piece(ui, 0);
            ui.gui(WIDGETS, cx - 91.0, h - 22.0, 0.0, 0.0, 182.0, 22.0);
            ui.gui(WIDGETS, cx - 91.0 - 1.0 + self.selected as f32 * 20.0, h - 22.0 - 1.0, 0.0, 22.0, 24.0, 22.0);
            for (i, _) in self.locked_hotbar.iter().enumerate().filter(|(_, locked)| **locked) {
                ui.rect(cx - 82.0 + i as f32 * 20.0, h - 2.0, 4.0, 1.0, 0xFFFFBE3C);
            }
        }
        if self.vis.hud_boss && !hidden(6) {
            piece(ui, 6);
            self.draw_boss(ui, wi);
        }
        ui.transform = saved;
        if self.survival_like() {
            self.draw_stats(ui, wi, hi);
        }
        if !hidden(5) {
            piece(ui, 5);
            if self.env.riding_horse {
                let (y, fill) = crate::hud_stats::jump_bar(hi, self.horse_jump.power);
                let x = cx - 91.0;
                ui.gui(ICONS, x, y as f32, 0.0, 84.0, 182.0, 5.0);
                if fill > 0 {
                    ui.gui(ICONS, x, y as f32, 0.0, 89.0, fill as f32, 5.0);
                }
            } else if self.survival_like() {
                match vh.map_or(crate::lzcfg::STAT_STYLE_VANILLA, |v| v.style[crate::hud_stats::XP]) {
                    crate::lzcfg::STAT_STYLE_VANILLA => {
                        self.draw_exp(ui, wi, hi);
                        if vh.is_some_and(|v| v.counter[crate::hud_stats::XP]) {
                            let (y, _) = crate::hud_stats::exp_bar(hi, self.xp_bar);
                            let s = format!("{}%", (self.xp_bar * 100.0).floor() as i32);
                            ui.text(cx + 91.0 + STAT_GAP, y as f32 - 2.0, &s, 0xFF80FF20, true);
                        }
                    }
                    st => self.draw_exp_styled(ui, st, wi, hi),
                }
            }
        }
        ui.transform = saved;
        // HudEditor: as peças visíveis da HUD do Minecraft também são alvos.
        if let (true, Some(v)) = (self.editing_huds, vh) {
            for i in 0..7 {
                if !v.hide[i] {
                    self.lz_bounds.push((crate::lzcfg::VANILLA_TARGETS[i], v.frame(i, wi, hi), v.off[i].2));
                }
            }
        }
        // O seletor do espectador (`GuiSpectator.renderSelectedItem`) não foi portado.
        if self.held_item_tooltips && self.gamemode != 3 {
            self.draw_selected_item(ui, wi, hi);
        }
        let mark = ui.mark();
        self.draw_scoreboard(ui, w, h, lz_font);
        crate::hud::hide_under(ui, mark, self.menu_cover);
        self.draw_action_bar(ui, cx, h, partial);
        self.draw_title(ui, cx, h, partial);
        self.draw_chat(ui, h);
        // GuiIngame.renderGameOverlay: updatePlayerList(false) com a tecla solta.
        self.tab.update(self.show_tab);
        // A lista fica para o fim da GUI (`draw_pending_tab`): por cima dos HUDs do LzTweaks e do vidro deles.
        self.tab_pending = self.show_tab.then_some(wi);
        // RenderGameOverlayEvent.Post(ALL): o HUD de poções do LzTweaks, escondido com o F3.
        if let (Some(m), false, false) = (self.lz_potions, self.show_debug, self.lz_covered) {
            self.draw_lz_potions(ui, wi, hi, &m);
        }
        if self.show_debug {
            crate::debug_overlay::draw(ui, wi, debug);
            if self.lagometer {
                crate::debug_overlay::draw_lagometer(ui, hi, &self.frames, debug.max_fps);
            }
        }
        if let Some(screen) = &mut self.chat_screen {
            screen.draw(ui, w as i32, h as i32);
        }
    }

    /// Vinheta, abóbora, portal e água (`GuiIngame.renderGameOverlay` / `ItemRenderer.renderOverlays`).
    fn draw_overlays(&mut self, ui: &mut UiBatch, w: f32, h: f32, partial: f32) {
        self.env.eyes_in_water |= self.force.water;
        self.env.helmet_pumpkin |= self.force.pumpkin;
        self.env.riding_horse |= self.force.horse;
        let env = self.env.clone();
        // OptiFine: o ofVignette decide; sem ele, os gráficos detalhados. Perto da borda do mundo a cor é (0, f, f).
        if self.vis.vignette.unwrap_or(env.fancy) {
            // renderVignette: 1 - brilho, suavizado a cada quadro.
            let target = (1.0 - env.brightness).clamp(0.0, 1.0);
            self.vignette += (target - self.vignette) * 0.01;
            let v = self.vignette;
            let rgb = if env.border_warn > 0.0 { [0.0, env.border_warn, env.border_warn] } else { [v, v, v] };
            ui.vignette(w, h, rgb);
        }
        if env.third_person == 0 && env.helmet_pumpkin && self.vis.pumpkin_overlay {
            ui.sprite_alpha(0.0, 0.0, w, h, PUMPKIN_BLUR.0 as f32, PUMPKIN_BLUR.1 as f32, 256.0, 256.0, 0xFF00_0000 | 0xFFFFFF);
        }
        if !self.effects.has(potion::CONFUSION) {
            let a = self.portal.alpha(partial);
            if a > 0.0 {
                let alpha = ((a.clamp(0.0, 1.0)) * 255.0) as u32;
                ui.sprite_alpha(0.0, 0.0, w, h, PORTAL.0 as f32, PORTAL.1 as f32, 16.0, 16.0, (alpha << 24) | 0xFFFFFF);
            }
        }
        if env.third_person == 0 && env.eyes_in_water && !env.spectator && self.vis.water_overlay {
            // renderWaterOverlayTexture: cor = brilho, alfa 0.5; tex repete 4x e desliza com a direção.
            let f = (env.brightness.clamp(0.0, 1.0) * 255.0) as u32;
            let color = (128 << 24) | (f << 16) | (f << 8) | f;
            let (ox, oy) = (-env.yaw / 64.0, env.pitch / 64.0);
            let (tw, th) = (w / 4.0, h / 4.0);
            let (sx, sy) = ((ox.rem_euclid(1.0) - 1.0) * tw, (oy.rem_euclid(1.0) - 1.0) * th);
            for i in 0..6 {
                for j in 0..6 {
                    ui.sprite_alpha(sx + i as f32 * tw, sy + j as f32 * th, tw, th, UNDERWATER.0 as f32, UNDERWATER.1 as f32, 16.0, 16.0, color);
                }
            }
        }
    }

    /// `renderBossHealth`.
    fn draw_boss(&mut self, ui: &mut UiBatch, w: i32) {
        // BossStatus.setBossStatus é chamado quando o render do chefe roda: aqui, a cada quadro para
        // os chefes rastreados (o último vence).
        let mut ids: Vec<i32> = self.track.bosses.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let kind = self.track.bosses[&id];
            let name = match self.track.names.get(&id).filter(|n| !n.is_empty()) {
                Some(n) => n.clone(),
                None => crate::lang::tr(if kind == crate::hud_track::WITHER { "entity.WitherBoss.name" } else { "entity.EnderDragon.name" }),
            };
            let health = self.track.health.get(&id).copied().unwrap_or(0.0);
            let max = self.track.max_health.get(&id).copied().unwrap_or(20.0);
            self.boss.set(name, health, max, kind == crate::hud_track::WITHER);
        }
        if let Some((x, y, fill)) = self.boss.frame(w) {
            ui.gui(ICONS, x as f32, y as f32, 0.0, 74.0, 182.0, 5.0);
            if fill > 0 {
                ui.gui(ICONS, x as f32, y as f32, 0.0, 79.0, fill as f32, 5.0);
            }
            if let Some(name) = &self.boss.name {
                let tw = ui.text_width(name);
                ui.text((w as f32 / 2.0 - tw / 2.0).floor(), (y - 10) as f32, name, 0xFFFFFF, true);
            }
        }
    }

    /// Barra de experiência e nível (`renderExpBar`).
    fn draw_exp(&mut self, ui: &mut UiBatch, w: i32, h: i32) {
        let x = (w / 2 - 91) as f32;
        let (y, fill) = crate::hud_stats::exp_bar(h, self.xp_bar);
        // xpBarCap() > 0 sempre vale para níveis normais (7 + 2*nível).
        if crate::hud_stats::xp_bar_cap(self.xp_level) > 0 {
            ui.gui(ICONS, x, y as f32, 0.0, 64.0, 182.0, 5.0);
            if fill > 0 {
                ui.gui(ICONS, x, y as f32, 0.0, 69.0, fill as f32, 5.0);
            }
        }
        if self.xp_level > 0 {
            let s = self.xp_level.to_string();
            let tw = ui.text_width(&s);
            let tx = ((w - tw as i32) / 2) as f32;
            let ty = h as f32 - 31.0 - 4.0;
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                ui.text(tx + dx, ty + dy, &s, 0x000000, false);
            }
            ui.text(tx, ty, &s, 0x80FF20, false);
        }
    }

    /// Experiência nos estilos do `mod_vanillahud`: Número (o nível e o progresso, sem barra) ou Barra (lisa, com o
    /// nível em cima).
    fn draw_exp_styled(&mut self, ui: &mut UiBatch, style: u8, w: i32, h: i32) {
        let pct = (self.xp_bar.clamp(0.0, 1.0) * 100.0).floor() as i32;
        let cx = (w / 2) as f32;
        let ty = h as f32 - 31.0 - 4.0;
        let outlined = |ui: &mut UiBatch, s: &str, x: f32, y: f32| {
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                ui.text(x + dx, y + dy, s, 0x000000, false);
            }
            ui.text(x, y, s, 0x80FF20, false);
        };
        if style == crate::lzcfg::STAT_STYLE_NUMBER {
            let s = format!("{}  •  {pct}%", self.xp_level);
            let tw = ui.text_width(&s);
            outlined(ui, &s, (cx - tw / 2.0).floor(), ty + 5.0);
            return;
        }
        let (y, _) = crate::hud_stats::exp_bar(h, self.xp_bar);
        let x = cx - 91.0;
        ui.rect(x, y as f32, 182.0, 5.0, STAT_BAR_BG);
        ui.rect(x, y as f32, (182.0 * self.xp_bar.clamp(0.0, 1.0)).round(), 5.0, STAT_COLORS[crate::hud_stats::XP]);
        if self.xp_level > 0 {
            let s = self.xp_level.to_string();
            let tw = ui.text_width(&s);
            outlined(ui, &s, (cx - tw / 2.0).floor(), ty);
        }
    }

    /// Entradas de `renderPlayerStats` a partir do estado atual.
    pub fn stats(&self, blink: bool, last_health: i32) -> Stats {
        Stats {
            health: self.health,
            max_health: self.max_health,
            absorption: self.track.absorption,
            armor: self.armor,
            food: self.food,
            prev_food: self.food,
            saturation: self.food_saturation,
            poison: self.effects.has(potion::POISON),
            wither: self.effects.has(potion::WITHER),
            regeneration: self.effects.has(potion::REGENERATION),
            hunger: self.effects.has(potion::HUNGER),
            hardcore: self.hardcore,
            in_water: self.env.eyes_in_water || self.force.water,
            air: self.track.air,
            riding: self.riding.is_some(),
            mount: self.mount_health(),
            update_counter: self.ticks as i32,
            hide_food: !self.vis.hud_food || self.lz_vanilla.is_some_and(|v| v.hide[2]),
            hide_health: self.lz_vanilla.is_some_and(|v| v.hide[1]),
            blink,
            last_health,
        }
    }

    fn draw_stats(&mut self, ui: &mut UiBatch, w: i32, h: i32) {
        use crate::hud_stats::{AIR, ARMOR, FOOD, HEALTH};
        use crate::lzcfg::STAT_STYLE_VANILLA;
        let (blink, last) = self.blink.step(self.health, self.hurt_resistant_time, self.ticks as i32, self.env.now_ms);
        let stats = self.stats(blink && !self.vida_sem_piscar, last);
        let saved = ui.transform;
        let icons = crate::hud_stats::layout(&stats, w, h);
        for i in &icons {
            let (part, mount) = crate::hud_stats::icon_part(i);
            if let Some(v) = self.lz_vanilla {
                // Escondida, ou desenhada em outro estilo logo abaixo (os corações da montaria ficam como são).
                if !mount && (v.hide[part] || v.style[part] != STAT_STYLE_VANILLA) {
                    continue;
                }
                ui.transform = v.transform(part, w, h).or(saved);
            }
            ui.gui(ICONS, i.x as f32, i.y as f32, i.u as f32, i.v as f32, 9.0, 9.0);
        }
        // mod_vanillahud: estilo Número/Barra e o contador, na linha que o Minecraft mostraria agora.
        if let Some(v) = self.lz_vanilla {
            let rows = crate::hud_stats::rows(&icons);
            for part in [HEALTH, FOOD, ARMOR, AIR] {
                let Some(row) = rows[part].filter(|_| !v.hide[part]) else { continue };
                ui.transform = v.transform(part, w, h).or(saved);
                draw_stat(ui, part, v.style[part], v.counter[part], &stats, row, w);
            }
        }
        ui.transform = saved;
    }

    /// `Scoreboard.getSortedScores` sem os "#", no máximo os 15 últimos: (jogador, pontos) em ordem crescente.
    fn sidebar_scores(&self) -> Option<(String, Vec<(String, i32)>)> {
        let sb = &self.scoreboard;
        let obj = sb.sidebar_objective()?;
        let display = sb.objectives.get(obj)?.clone();
        let mut scores: Vec<(String, i32)> = sb
            .scores
            .get(obj)
            .map(|m| m.iter().filter(|(p, _)| !p.starts_with('#')).map(|(p, v)| (p.clone(), *v)).collect())
            .unwrap_or_default();
        // Score.scoreComparator: pontos crescentes; empate pelo nome ao contrário, sem diferenciar maiúsculas.
        scores.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.to_lowercase().cmp(&a.0.to_lowercase())));
        if scores.len() > 15 {
            scores.drain(..scores.len() - 15);
        }
        Some((display, scores))
    }

    /// `ClientHud.scoreboard` + `bounds` do LzTweaks: título com faixa, linhas sem os números (por padrão), na posição
    /// e no tamanho da config, com a fonte do cliente (`font=0`) ou a do Minecraft.
    fn draw_lz_scoreboard(&mut self, ui: &mut UiBatch, w: f32, h: f32, m: &crate::lzcfg::ScoreboardHud, font: Option<&crate::lzhud::LzFont>) {
        if m.hide {
            return;
        }
        let Some((display, scores)) = self.sidebar_scores() else {
            if self.editing_huds {
                let (bw, bh) = ((20.0 * m.scale).ceil(), (12.0 * m.scale).ceil());
                let px = if m.x < 0 { w - bw + m.x as f32 } else { m.x as f32 };
                let py = if m.y < 0 { ((h - bh) / 2.0).floor() } else { m.y as f32 };
                let b = [px.min(w - bw).max(0.0), py.min(h - bh).max(0.0), bw, bh];
                ui.round_rect(b[0], b[1], bw, bh, 2.0, 0x40FF_FFFF);
                self.lz_bounds.push(("scoreboard", b, m.scale));
            }
            return;
        };
        let text = crate::lzhud::Text { font: font.filter(|_| !m.mc_font) };
        let sb = &self.scoreboard;
        // ScoreboardHud.rows: o título e as linhas de cima para baixo (maior pontuação em cima).
        let rows: Vec<(String, String)> = scores.iter().rev().map(|(p, v)| (sb.format_name(p), v.to_string())).collect();
        // Vidro: o fundo pedido vale mesmo sem o fundo comum, e o texto ganha um respiro mínimo da borda curva.
        let glass = self.sidebar_glass && ui.glass_enabled;
        let (pad, lh) = (if glass { m.padding.max(mc_render::theme::SPACE_1) } else { m.padding }, text.line_h());
        let th = if m.title { lh + 3.0 } else { 0.0 };
        let mut tw = if m.title { text.width(ui, &display) } else { 0.0 };
        for (name, pts) in &rows {
            tw = tw.max(text.width(ui, name) + if m.numbers { 8.0 + text.width(ui, pts) } else { 0.0 });
        }
        let dw = tw.ceil() + pad * 2.0;
        let dh = (th + rows.len() as f32 * lh).ceil() + pad * 2.0;
        // bounds: (int) com a escala; x/y negativos contam da direita / do centro.
        let (bw, bh) = ((dw * m.scale).ceil(), (dh * m.scale).ceil());
        let px = if m.x < 0 { w - bw + m.x as f32 } else { m.x as f32 };
        let py = if m.y < 0 { ((h - bh) / 2.0).floor() } else { m.y as f32 };
        let (x0, y0) = (px.min(w - bw).max(0.0).floor(), py.min(h - bh).max(0.0).floor());
        // A caixa reservada tem sempre o respiro do vidro: ligar o vidro do placar não mexe nos HUDs acomodados ao lado.
        let grow = ((mc_render::theme::SPACE_1 - pad).max(0.0) * m.scale).ceil();
        self.lz_bounds.push(("scoreboard", [(x0 - grow).max(0.0), (y0 - grow).max(0.0), bw + grow * 2.0, bh + grow * 2.0], m.scale));
        let saved = ui.transform;
        ui.transform = Some([m.scale, 0.0, 0.0, m.scale, x0, y0]);
        // "Placar lateral de vidro" é o fundo pedido: vale mesmo com o fundo comum desligado ou transparente (a tinta
        // adaptativa cuida do contraste).
        if glass {
            // A cor do fundo do módulo vira a tinta, com a tinta adaptativa do tema (texto legível no céu claro).
            ui.glass(0.0, 0.0, dw, dh, mc_render::theme::glass_hud(m.radius.max(mc_render::theme::RADIUS_S)));
        } else if m.background {
            ui.round_rect(0.0, 0.0, dw, dh, m.radius, m.bg);
            if th > 0.0 {
                // Faixa do título: um véu claro por cima do fundo (o `titleColor` escuro do mod deixava o título
                // apagado) e uma linha fina separando as linhas.
                let band = th + pad;
                ui.round_rect(0.0, 0.0, dw, band, m.radius, m.title_bg);
                ui.sprite_alpha(0.0, band / 2.0, dw, band / 2.0, 130.0, 258.0, 1.0, 1.0, m.title_bg);
                ui.sprite_alpha(0.0, 0.0, dw, band, 130.0, 258.0, 1.0, 1.0, 0x14FF_FFFF);
                ui.sprite_alpha(pad, band - 0.5, dw - pad * 2.0, 0.5, 130.0, 258.0, 1.0, 1.0, 0x30FF_FFFF);
            }
        }
        if m.border {
            ui.round_outline(0.0, 0.0, dw, dh, m.radius, m.border_color);
        }
        let mut y = pad;
        if th > 0.0 {
            // O título sempre com sombra: sem fundo, as cores do servidor (amarelo, laranja) somem no céu claro.
            let tw = text.width(ui, &display);
            text.draw(ui, &display, (dw - tw) / 2.0, y + 1.0, 0xFFFFFFFF, true);
            y += th;
        }
        for (name, pts) in &rows {
            text.draw(ui, name, pad, y, 0xFFFFFFFF, m.shadow);
            if m.numbers {
                let pw = text.width(ui, pts);
                text.draw(ui, pts, dw - pad - pw, y, m.number_color, m.shadow);
            }
            y += lh;
        }
        ui.transform = saved;
    }

    /// `PotionHud.render` (fonte do Minecraft). A escala diferente de 1 não é aplicada ao desenho.
    fn draw_lz_potions(&mut self, ui: &mut UiBatch, sw: i32, sh: i32, m: &crate::lzcfg::PotionHud) {
        const ROMAN: [&str; 11] = ["", "", " II", " III", " IV", " V", " VI", " VII", " VIII", " IX", " X"];
        let list: Vec<(&potion::Effect, &(u8, &str, bool, u32, &str, i32))> = self.effects.sorted().into_iter().filter_map(|e| potion::potion(e.id).map(|p| (e, p))).collect();
        if list.is_empty() {
            if self.editing_huds {
                // Prévia no editor sem efeitos: o nome do HUD apagado, numa caixa do tamanho dele.
                const NAME: &str = "Poções";
                let tw = ui.text_width(NAME);
                let (bw, bh) = (((tw + 8.0) * m.scale).ceil() as i32, (20.0 * m.scale).ceil() as i32);
                let x = if m.right { sw - m.x - bw } else { m.x };
                let b = [x.min(sw - bw).max(0) as f32, m.y.min(sh - bh).max(0) as f32, bw as f32, bh as f32];
                ui.round_rect(b[0], b[1], b[2], b[3], 2.0, 0x40FF_FFFF);
                let saved = ui.transform;
                ui.transform = Some([m.scale, 0.0, 0.0, m.scale, b[0], b[1]]);
                ui.text(4.0, 6.0, NAME, 0x99FF_FFFF, true);
                ui.transform = saved;
                self.lz_bounds.push(("potions", b, m.scale));
            }
            return;
        }
        // Amplificador fora de 0..9 vem do servidor como byte: o nível vira número.
        let name = |e: &potion::Effect, p: &(u8, &str, bool, u32, &str, i32)| {
            let level = e.amplifier as i32 + 1;
            let suffix = if (2..11).contains(&level) { ROMAN[level as usize].to_string() } else if level >= 11 { format!(" {level}") } else { String::new() };
            format!("{}{suffix}", crate::lang::tr(p.4))
        };
        let text_x = if m.icons { 20 } else { 0 };
        let mut width = 20;
        for (e, p) in &list {
            width = width.max(text_x + (ui.text_width(&name(e, p)) as i32).max(ui.text_width(&potion::duration_string(e)) as i32));
        }
        let (bw, bh) = ((width as f32 * m.scale).ceil() as i32, (list.len() as f32 * 20.0 * m.scale).ceil() as i32);
        let x = if m.right { sw - m.x - bw } else { m.x };
        let (x0, y0) = (x.min(sw - bw).max(0) as f32, m.y.min(sh - bh).max(0) as f32);
        self.lz_bounds.push(("potions", [x0, y0, bw as f32, bh as f32], m.scale));
        let mut y = 0.0;
        for (e, p) in &list {
            let ending = e.duration < 200 && !e.duration_max;
            if m.blink && ending && e.duration / 10 % 2 == 0 {
                y += 20.0;
                continue;
            }
            if m.icons && p.5 >= 0 {
                ui.gui(mc_render::ui::INVENTORY, x0, y0 + y, (p.5 % 8 * 18) as f32, (198 + p.5 / 8 * 18) as f32, 18.0, 18.0);
            }
            ui.text(x0 + text_x as f32, y0 + y + 1.0, &name(e, p), if p.2 { 0xFF6B6B } else { 0xFFFFFF }, true);
            ui.text(x0 + text_x as f32, y0 + y + 10.0, &potion::duration_string(e), if ending { 0xFF5555 } else { 0xAAAAAA }, true);
            y += 20.0;
        }
    }

    fn draw_scoreboard(&mut self, ui: &mut UiBatch, w: f32, h: f32, lz_font: Option<&crate::lzhud::LzFont>) {
        if let Some(m) = self.lz_scoreboard.clone() {
            self.draw_lz_scoreboard(ui, w, h, &m, lz_font);
            return;
        }
        let Some((display, scores)) = self.sidebar_scores() else { return };
        let sb = &self.scoreboard;
        let lines: Vec<(String, String)> = scores.iter().map(|(p, v)| (sb.format_name(p), format!("§c{v}"))).collect();

        let mut width = ui.text_width(&display);
        for (name, pts) in &lines {
            width = width.max(ui.text_width(&format!("{name}: {pts}")));
        }
        let total = lines.len() as f32 * 9.0;
        let base = (h / 2.0).floor() + (total / 3.0).floor();
        let left = w - width - 3.0;
        let right = w - 3.0 + 2.0;
        // Vidro: um painel do título à última linha no lugar das faixas pretas.
        let glass = self.sidebar_glass && ui.glass_enabled && !lines.is_empty();
        if glass {
            let top = base - lines.len() as f32 * 9.0 - 10.0;
            ui.glass(left - 3.0, top - 1.0, right - left + 4.0, base - top + 2.0, mc_render::theme::glass_hud(mc_render::theme::RADIUS_S / 2.0));
        }
        for (i, (name, pts)) in lines.iter().enumerate() {
            let y = base - (i + 1) as f32 * 9.0;
            if !glass {
                ui.rect(left - 2.0, y, right - (left - 2.0), 9.0, 0x50000000);
            }
            ui.text(left, y, name, 0xFFFFFF, false);
            let pw = ui.text_width(pts);
            ui.text(right - pw, y, pts, 0xFFFFFF, false);
            if i + 1 == lines.len() {
                if glass {
                    ui.rect(left - 2.0, y - 1.0, right - (left - 2.0), 1.0, mc_render::theme::LINE);
                } else {
                    ui.rect(left - 2.0, y - 9.0 - 1.0, right - (left - 2.0), 9.0, 0x60000000);
                    ui.rect(left - 2.0, y - 1.0, right - (left - 2.0), 1.0, 0x50000000);
                }
                let dw = ui.text_width(&display);
                ui.text(left + (width / 2.0).floor() - (dw / 2.0).floor(), y - 9.0, &display, 0xFFFFFF, false);
            }
        }
    }

    /// `GuiIngame.renderSelectedItem`.
    fn draw_selected_item(&mut self, ui: &mut UiBatch, w: i32, h: i32) {
        if self.remaining_highlight_ticks <= 0 || self.highlighting.is_none() {
            return;
        }
        let name = self.highlight_name.clone();
        let x = (w - ui.text_width(&name) as i32) / 2;
        // shouldDrawHUD: só sobrevivência e aventura têm a barra de vida em cima.
        let y = h - 59 + if self.survival_like() { 0 } else { 14 };
        let alpha = (self.remaining_highlight_ticks as f32 * 256.0 / 10.0) as u32;
        let alpha = alpha.min(255);
        if alpha > 0 {
            ui.text(x as f32, y as f32, &name, 0xFFFFFF | alpha << 24, true);
        }
    }

    fn fade_alpha(age: f32, total: f32) -> u32 {
        let a = ((total - age) * 255.0 / 20.0).clamp(0.0, 255.0) as u32;
        a.min(255)
    }

    fn draw_action_bar(&mut self, ui: &mut UiBatch, cx: f32, h: f32, partial: f32) {
        let mut texto = None;
        if let Some((text, start)) = &self.action_bar {
            let age = (self.ticks - start) as f32 + partial;
            if age > 60.0 {
                self.action_bar = None;
            } else {
                let alpha = Self::fade_alpha(age, 60.0);
                if alpha > 8 {
                    texto = Some((text.clone(), alpha));
                }
            }
        }
        // GuiIngame (e GuiIngameForge.renderRecordOverlay): `drawString(s, -getStringWidth(s) / 2, -4, cor)`, metade
        // inteira da largura e sem sombra (o `mod_titulos` muda a sombra, o lugar e o tamanho).
        if let Some((s, a)) = texto.or_else(|| self.titulo_exemplo(2)) {
            self.draw_titulo(ui, 2, &s, a, (cx * 2.0) as i32, h as i32);
        }
    }

    /// GuiIngame.renderGameOverlay: o alfa sai do titlesTimer com os tempos atuais (divisão por zero como o Java: o
    /// `as` do Rust satura igual ao `(int)` de float). 0 sem título.
    fn title_alpha(&self, partial: f32) -> u32 {
        let t = &self.title;
        if t.timer <= 0 {
            return 0;
        }
        let (fi, st, fo) = self.title_times;
        let f = t.timer as f32 - partial;
        let mut a: i32 = 255;
        if t.timer > fo + st {
            a = (((fi + st + fo) as f32 - f) * 255.0 / fi as f32) as i32;
        }
        if t.timer <= fo {
            a = (f * 255.0 / fo as f32) as i32;
        }
        a.clamp(0, 255) as u32
    }

    fn draw_title(&mut self, ui: &mut UiBatch, cx: f32, h: f32, partial: f32) {
        let a = self.title_alpha(partial);
        for i in 0..2 {
            let texto = if a > 8 { if i == 0 { self.title.title.clone() } else { self.title.subtitle.clone() } } else { String::new() };
            // GuiIngame: título 4x em `cy - 10·4`, subtítulo 2x em `cy + 5·2`, os dois com sombra.
            let peca = if texto.is_empty() { self.titulo_exemplo(i) } else { Some((texto, a)) };
            if let Some((s, a)) = peca {
                self.draw_titulo(ui, i, &s, a, (cx * 2.0) as i32, h as i32);
            }
        }
    }

    /// No Editar HUD com o `mod_titulos`, a peça `i` sem texto agora mostra um exemplo para dar o que arrastar.
    fn titulo_exemplo(&self, i: usize) -> Option<(String, u32)> {
        (self.editing_huds && self.lz_titulos.is_some_and(|t| !t.hide[i])).then(|| (crate::lzcfg::TITULO_EXEMPLOS[i].to_string(), 255))
    }

    /// A peça `i` do `mod_titulos` (título, subtítulo, action bar) com o alfa `a` na tela `w` x `h`; sem o mod, igual
    /// ao Minecraft. No Editar HUD a caixa vira alvo.
    fn draw_titulo(&mut self, ui: &mut UiBatch, i: usize, text: &str, a: u32, w: i32, h: i32) {
        let t = self.lz_titulos.unwrap_or_default();
        if t.hide[i] {
            return;
        }
        let largura = ui.string_width(text);
        let [x, y, bw, bh] = t.caixa(i, w, h, largura);
        let s = t.escala(i);
        if t.fundo[i] && !text.is_empty() {
            let p = s.clamp(1.0, 4.0) + 1.0;
            ui.rect(x - p, y - p, bw + 2.0 * p, bh + 2.0 * p, ((a * 0x60 / 255) << 24) & 0xFF00_0000);
        }
        let cor = (a << 24) | 0xFFFFFF;
        if s == 1.0 {
            ui.text(x, y, text, cor, t.sombra[i]);
        } else {
            ui.text_scaled(x, y, text, cor, t.sombra[i], s);
        }
        if self.editing_huds && self.lz_titulos.is_some() {
            self.lz_bounds.push((crate::lzcfg::TITULO_TARGETS[i], [x, y, bw, bh], t.off[i].2));
        }
    }

    /// `GuiNewChat.drawChat`.
    fn draw_chat(&mut self, ui: &mut UiBatch, h: f32) {
        self.chat.draw(ui, &self.chat_cfg, self.chat_open, self.ticks as i32, h);
    }

    /// A lista do tab pedida no `draw`, depois de todos os HUDs: numa camada de vidro nova, que nenhum vidro de
    /// HUD cobre.
    pub fn draw_pending_tab(&mut self, ui: &mut UiBatch) {
        if let Some(w) = self.tab_pending.take() {
            ui.glass_layer();
            self.draw_tab(ui, w);
        }
    }

    fn draw_tab(&mut self, ui: &mut UiBatch, screen_w: i32) {
        let sb = &self.scoreboard;
        let objective = sb.list.as_deref().filter(|o| sb.objectives.contains_key(*o)).map(|o| crate::tab_list::ListObjective { name: o, hearts: sb.hearts.contains(o) });
        self.tab.draw(ui, screen_w, sb, objective, &self.tab_header, &self.tab_footer, self.ticks);
    }

}

/// Mensagem para o terminal (sem cores).
pub fn plain(s: &str) -> String {
    strip_codes(s)
}

/// Cores das barras das estatísticas (índice = peça do `mod_vanillahud`): vida, fome, armadura, ar, experiência. São
/// as cores dos ícones do Minecraft, não da interface.
const STAT_COLORS: [u32; 6] = [0, 0xFFD8_3A3A, 0xFFC9_853F, 0xFFA9_B4BE, 0xFF3F_A2E8, 0xFF80_FF20];
/// Fundo das barras e espaço entre a linha de ícones e o contador.
const STAT_BAR_BG: u32 = 0x8000_0000;
const STAT_GAP: f32 = 2.0;
/// Absorção (o "+N" depois da vida).
const STAT_EXTRA: u32 = 0xFFFF_FF55;

/// Uma linha de estatística no estilo do `mod_vanillahud`: no do Minecraft só o contador (se ligado), no Número um
/// ícone e o valor, na Barra a barra preenchida com o valor dentro. As linhas da direita (fome, ar) crescem para a
/// esquerda, como os ícones.
fn draw_stat(ui: &mut UiBatch, part: usize, style: u8, counter: bool, s: &crate::hud_stats::Stats, row: crate::hud_stats::Row, w: i32) {
    use crate::hud_stats::{AIR, FOOD};
    use crate::lzcfg::{STAT_STYLE_BAR, STAT_STYLE_NUMBER, STAT_STYLE_VANILLA};
    let right = part == FOOD || part == AIR;
    let (v, extra) = crate::hud_stats::stat_text(part, s);
    let text = v.to_string();
    let extra = (extra > 0).then(|| format!(" +{extra}"));
    let tw = ui.text_width(&text) + extra.as_deref().map_or(0.0, |e| ui.text_width(e));
    let y = row.y as f32;
    let write = |ui: &mut UiBatch, x: f32| {
        // `text` devolve a largura: a absorção vem logo depois do valor.
        let vw = ui.text(x, y + 1.0, &text, 0xFFFF_FFFF, true);
        if let Some(e) = &extra {
            ui.text(x + vw, y + 1.0, e, STAT_EXTRA, true);
        }
    };
    match style {
        STAT_STYLE_VANILLA if counter => write(ui, if right { row.x1 as f32 + STAT_GAP } else { row.x0 as f32 - STAT_GAP - tw }),
        STAT_STYLE_NUMBER => {
            // Ícone cheio (com o contorno, na vida e na fome) e o valor ao lado.
            let (bg, full) = match part {
                1 => (Some((16.0, 0.0)), (52.0, 0.0)),
                2 => (Some((16.0, 27.0)), (52.0, 27.0)),
                3 => (None, (34.0, 9.0)),
                _ => (None, (16.0, 18.0)),
            };
            let ix = if right { row.x1 as f32 - 9.0 } else { row.x0 as f32 };
            if let Some((u, v)) = bg {
                ui.gui(ICONS, ix, y, u, v, 9.0, 9.0);
            }
            ui.gui(ICONS, ix, y, full.0, full.1, 9.0, 9.0);
            write(ui, if right { ix - STAT_GAP - tw } else { ix + 9.0 + STAT_GAP });
        }
        STAT_STYLE_BAR => {
            // A largura da linha cheia do Minecraft (10 ícones de 8 px + 1).
            let bw = 81.0;
            let bx = if right { (w / 2 + 91) as f32 - bw } else { (w / 2 - 91) as f32 };
            ui.rect(bx, y, bw, 9.0, STAT_BAR_BG);
            let fill = (bw * crate::hud_stats::stat_fraction(part, s)).round();
            ui.rect(if right { bx + bw - fill } else { bx }, y, fill, 9.0, STAT_COLORS[part]);
            write(ui, (bx + (bw - tw) / 2.0).floor());
        }
        _ => {}
    }
}

/// Desfaz o que foi desenhado desde `mark` se cruzar `cover` (o painel do menu aberto). Devolve se desfez.
pub fn hide_under(ui: &mut UiBatch, mark: mc_render::ui::UiMark, cover: Option<[f32; 4]>) -> bool {
    let Some(c) = cover else { return false };
    match ui.bbox_since(mark) {
        Some(b) if b[0] < c[0] + c[2] && c[0] < b[0] + b[2] && b[1] < c[1] + c[3] && c[1] < b[1] + b[3] => {
            ui.rollback(mark);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_render::ui::Font;

    fn x_min(ui: &UiBatch) -> f32 {
        ui.vertices.iter().map(|v| v.pos[0]).fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn titulos_sem_mod_ficam_no_lugar_do_minecraft_e_o_mod_move_escala_e_esconde() {
        let mut hud = Hud::default();
        let mut ui = UiBatch::new(Font::fixed_width(6));
        hud.title.title = "abc".into();
        hud.title.timer = 50;
        hud.title_times = (10, 70, 20);
        // "abc" = 18 px: título 4x em 100 - 9·4 = 64, linha de cima em 100 - 40 = 60.
        hud.draw_title(&mut ui, 100.0, 200.0, 0.0);
        assert_eq!(x_min(&ui), 64.0);
        let y0 = ui.vertices.iter().map(|v| v.pos[1]).fold(f32::INFINITY, f32::min);
        assert_eq!(y0, 60.0);
        // Com o mod: 10 px para a direita, 5 para cima e metade do tamanho (2x): 100 - 9·2 + 10 = 92.
        let mut t = crate::lzcfg::Titulos::default();
        t.off[0] = (10, -5, 0.5);
        hud.lz_titulos = Some(t);
        ui.clear();
        hud.draw_title(&mut ui, 100.0, 200.0, 0.0);
        assert_eq!(x_min(&ui), 92.0);
        // Escondido: nada.
        t.hide[0] = true;
        hud.lz_titulos = Some(t);
        ui.clear();
        hud.draw_title(&mut ui, 100.0, 200.0, 0.0);
        assert!(ui.vertices.is_empty());
    }

    #[test]
    fn editor_mostra_exemplo_e_caixa_das_tres_pecas_so_com_o_mod() {
        let mut hud = Hud::default();
        let mut ui = UiBatch::new(Font::fixed_width(6));
        hud.editing_huds = true;
        // Sem o mod e sem texto: nada e nenhum alvo.
        hud.draw_title(&mut ui, 100.0, 200.0, 0.0);
        hud.draw_action_bar(&mut ui, 100.0, 200.0, 0.0);
        assert!(ui.vertices.is_empty() && hud.lz_bounds.is_empty());
        hud.lz_titulos = Some(crate::lzcfg::Titulos::default());
        hud.draw_title(&mut ui, 100.0, 200.0, 0.0);
        hud.draw_action_bar(&mut ui, 100.0, 200.0, 0.0);
        let ids: Vec<_> = hud.lz_bounds.iter().map(|b| b.0).collect();
        assert_eq!(ids, crate::lzcfg::TITULO_TARGETS);
        // A caixa da action bar é a do texto de exemplo, centrada, na linha `h - 72`.
        let w = (ui.string_width(crate::lzcfg::TITULO_EXEMPLOS[2]) / 2 * 2) as f32;
        let b = hud.lz_bounds[2].1;
        assert_eq!((b[1], b[2], b[3]), (128.0, w, 8.0));
        assert!((b[0] + b[2] / 2.0 - 100.0).abs() <= 1.0);
        // A origem que o editor desconta é a da caixa sem deslocamento: deslocamento gravado 0.
        let o = crate::lzcfg::Titulos::origem(2, 200, 200, b[2]);
        assert_eq!((b[0] as i32 - o.0, b[1] as i32 - o.1), (0, 0));
    }

    #[test]
    fn fundo_e_sombra_do_mod_titulos() {
        let mut hud = Hud::default();
        let mut ui = UiBatch::new(Font::fixed_width(6));
        let mut t = crate::lzcfg::Titulos::default();
        t.sombra[2] = true;
        t.fundo[2] = true;
        hud.lz_titulos = Some(t);
        hud.action_bar = Some(("ab".into(), hud.ticks));
        hud.draw_action_bar(&mut ui, 100.0, 200.0, 0.0);
        // Fundo (preto translúcido), sombra (cinza escuro) e o branco.
        assert!(ui.vertices.iter().any(|v| v.color[..3] == [0, 0, 0] && v.color[3] > 0 && v.color[3] < 255));
        assert!(ui.vertices.iter().any(|v| v.color[..3] != [255, 255, 255] && v.color[..3] != [0, 0, 0]));
        assert!(ui.vertices.iter().any(|v| v.color[..3] == [255, 255, 255]));
    }

    #[test]
    fn barra_de_acao_centrada_com_metade_inteira_e_sem_sombra() {
        let mut hud = Hud::default();
        let mut ui = UiBatch::new(Font::fixed_width(6));
        // Negrito: 6 + 1 = 7 de largura (ímpar). O Java desenha em 100 + (-7 / 2) = 97, não em 96,5.
        hud.action_bar = Some(("\u{a7}la".into(), hud.ticks));
        hud.draw_action_bar(&mut ui, 100.0, 200.0, 0.0);
        assert!(!ui.vertices.is_empty());
        let x0 = ui.vertices.iter().map(|v| v.pos[0]).fold(f32::INFINITY, f32::min);
        assert_eq!(x0, 97.0);
        // Sem a cópia escura da sombra: só o branco do texto.
        assert!(ui.vertices.iter().all(|v| v.color[..3] == [255, 255, 255]), "{:?}", ui.vertices.iter().map(|v| v.color).collect::<Vec<_>>());
        // Some depois de 60 ticks.
        hud.ticks += 61;
        hud.draw_action_bar(&mut ui, 100.0, 200.0, 0.0);
        assert!(hud.action_bar.is_none());
    }
}
