//! Janela, loop de jogo e ligação entre rede, mundo, física e renderização.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use glam::DVec3;
use mc_protocol::serverbound;
use mc_render::ui::{build_ui_atlas, load_unicode_page, Font, UiBatch};
use mc_render::anim::{celestial_angle, Animations, CompassWorld};
use mc_render::{build_atlas, AtlasImage, Camera, Frame, Jar, Renderer, SkyTex};
use mc_world::blocks::BlockTable;
use mc_world::visgraph::SetVisibility;
use mc_world::mesh::{mesh_section, MeshData};
use mc_world::World;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::auth::Session;
use crate::culling::{visible_sections, Occlusion, Scene};
use crate::hud::{DebugInfo, Hud};
use crate::interact::{self, Hit};
use crate::gui_container::draw_stack;
use crate::inventory::{icon_key, IconKey, Inventory, KeyEvent};
use mc_render::items::{icon_origin, ItemIcons};
use mc_render::ui::white_uv;
use mc_render::{DrawItem, Tex};
use crate::entities::Entities;
use crate::tile_entities::TileEntities;
use crate::net::{self, BoxErr, Net, NetEvent};
use crate::physics::{Keys, MovePacket, Player, UseAction};
use crate::sound::Sound;

const TICK: f64 = 0.05;
/// Servidor que esconde o ping na lista do TAB e responde ao `/ping <nick>` (parte do endereço).
const SERVIDOR_COM_PING: &str = "mush";

/// NPC do servidor na lista do TAB (UUID versão 2): não é jogador, não tem ping.
fn uuid_de_npc(u: u128) -> bool {
    (u >> 76) & 0xF == 2
}

/// De quantos em quantos ticks o resumo da caixa-preta vai para o diagnóstico de cliques (1 minuto).
const RESUMO_TICKS: u64 = 1200;
/// Código LWJGL do Enter (`Keyboard.KEY_RETURN`): com o Mush Overlay na tela, abre a busca de jogador.
const ENTER_LWJGL: i32 = 28;
/// `MINE_RS_TEST_TAB`: os bits de versão 4 e variante IETF das UUIDs dos jogadores de mentira.
const TAB_TESTE_V4: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0000;
/// Limites para preparar snapshots na thread principal e para a fila de trabalhadores.
const MESH_BATCH: usize = 8;
const MESH_BUDGET: usize = 64;
/// Ticks atrasados recuperados de uma vez (como o jogo original).
const MAX_CATCH_UP: u32 = 10;
/// Caixa-preta: raio, em blocos, das mudanças de bloco registradas em volta do jogador.
const BLOCO_PERTO: f64 = 6.0;

fn hit_strength(config: &crate::lzcfg::LzConfig) -> Option<f32> {
    config.bool("mod_hitcolor", "enabled", false)
        .then(|| config.float("mod_hitcolor", "strength", 30.0).clamp(0.0, 100.0) / 100.0)
}

pub struct Options {
    /// `None` abre o menu de servidores.
    pub server: Option<String>,
    pub name: String,
    pub session: Option<Session>,
    pub jar: PathBuf,
    /// `--test-world`: mundo plano local, sem rede.
    pub test_world: bool,
    /// Sem conta salva nem `--session`/`--offline`: abre a tela de conta primeiro.
    pub login: bool,
    /// Aviso do login que falhou ao abrir (token vencido sem renovação, por exemplo).
    pub login_error: Option<String>,
    /// Aviso que não impede de jogar (sons ou idiomas que não baixaram).
    pub notice: Option<String>,
}

/// Automação do mundo de teste (ver `test_world`).
#[derive(Default)]
struct TestOpts {
    keys: Keys,
    /// Teclas com janela de ticks (`MINE_RS_TEST_KEYS=space@60-61`): presas de `a` até antes de `b`.
    janelas: Vec<(Keys, u64, u64)>,
    swing: bool,
    use_item: bool,
    /// `MINE_RS_TEST_FOTOS=tick:nome,...` (com `MINE_RS_PRINT_DIR` e `MINE_RS_FORA_DA_TELA`): os ticks param no
    /// tick pedido, o quadro vira `<nome>.png` e o jogo segue; depois da última, fecha. Prints exatos de um estado
    /// (a aterrissagem, o meio de um salto) sem depender do relógio.
    fotos: std::collections::VecDeque<(u64, String)>,
    /// Quadros desenhados com os ticks parados (a foto espera as malhas assentarem).
    parado_ha: u32,
    /// `MINE_RS_TEST_MORTE_EM=tick`: o jogador morre nesse tick (morrer com o chat aberto, nos prints).
    morte_em: Option<u64>,
    /// `MINE_RS_TEST_EXPLOSAO=tnt@tick,fireball@tick,...`: um S27 de teste (TNT força 4, fireball 2, como no Mush)
    /// nesse tick, em `MINE_RS_TEST_EXPLOSAO_POS=x,y,z` ou 7 blocos à frente dos pés; com
    /// `MINE_RS_TEST_EXPLOSAO_CADA=n` a primeira se repete a cada `n` ticks (vídeo e medição).
    explosoes: Vec<(u64, f32)>,
    explosao_pos: Option<DVec3>,
    explosao_cada: Option<u64>,
    /// `MINE_RS_TEST_BURACO=tick`: um abate de teste nesse tick pelo mesmo caminho da rede (o seu golpe e um S19 de
    /// morte no jogador do mundo de teste mais perto, ex. o `pe` do `MINE_RS_TEST_CADAVER`); sem jogador, o buraco
    /// nasce em `MINE_RS_TEST_BURACO_POS=x,y,z` (pés) ou 6 blocos à frente. `MINE_RS_TEST_BURACO_CADA=n` repete
    /// a cada `n` ticks nesse lugar (vídeo e medição).
    buraco: Option<u64>,
    buraco_pos: Option<DVec3>,
    buraco_cada: Option<u64>,
    /// `MINE_RS_TEST_ANZOL=tick[:dono=id][:preso=id]`: o anzol lançado por um servidor de mentira.
    anzol: Option<crate::naovivas::TestHook>,
}

/// Quadros com os ticks parados antes de cada foto do `MINE_RS_TEST_FOTOS`.
const QUADROS_ANTES_DA_FOTO: u32 = 3;

/// As teclas de uma lista de nomes do `MINE_RS_TEST_KEYS`.
fn teclas_de(nomes: &[&str]) -> Keys {
    let has = |k: &str| nomes.contains(&k);
    Keys { forward: has("w"), back: has("s"), left: has("a"), right: has("d"), jump: has("space"), sneak: has("shift"), sprint: has("ctrl") }
}

impl TestOpts {
    /// As teclas presas no tick: as fixas mais as das janelas que valem agora.
    fn keys_em(&self, tick: u64) -> Keys {
        let mut k = self.keys;
        for (j, _, _) in self.janelas.iter().filter(|(_, a, b)| (*a..*b).contains(&tick)) {
            k.forward |= j.forward;
            k.back |= j.back;
            k.left |= j.left;
            k.right |= j.right;
            k.jump |= j.jump;
            k.sneak |= j.sneak;
            k.sprint |= j.sprint;
        }
        k
    }

    /// Os ticks estão parados esperando uma foto?
    fn congelado(&self, tick: u64) -> bool {
        self.fotos.front().is_some_and(|(t, _)| tick >= *t)
    }
}

type Key = (i32, i32, i32);

/// Monta o `Env` das partículas (mundo, blocos, jogador, entidades) sem pegar `self` inteiro.
macro_rules! penv {
    ($g:expr, $env:ident, $body:block) => {{
        let ent = |id: i32| {
            $g.entities.list.get(&id).map(|e| {
                let (w, h) = e.size();
                crate::particles::EntView { pos: e.pos, width: w, height: h }
            })
        };
        let $env = crate::particles::Env { world: &$g.world, table: &*$g.table, player: ($g.player.pos, $g.player.vel), entity: &ent };
        $body
    }};
}

struct MeshDone {
    key: Key,
    version: u64,
    mesh: MeshData,
}

/// Seções medidas por quadro (índices de `Prof::us`).
const SECOES: [&str; 12] = [
    "ticks", "atmosfera", "hud", "entidades", "mao", "tiles", "particulas", "gui", "visiveis", "render", "espera_gpu",
    // parte de "ticks": o `EffectRenderer.updateEffects`
    "tick_particulas",
];

/// MINE_RS_STATS=1: tempo médio por quadro de cada seção, em ms, impresso a cada segundo.
struct Prof {
    on: bool,
    since: Instant,
    quadros: u32,
    total_us: u128,
    us: [u128; SECOES.len()],
    /// Parte da seção "render": cada etapa do `Renderer::render` (`mc_render::cpu_tempo`).
    render_us: [u128; mc_render::cpu_tempo::ETAPAS.len()],
}

impl Prof {
    fn new() -> Self {
        Self { on: std::env::var_os("MINE_RS_STATS").is_some(), since: Instant::now(), quadros: 0, total_us: 0, us: [0; SECOES.len()], render_us: [0; mc_render::cpu_tempo::ETAPAS.len()] }
    }

    /// Soma as etapas do `render` lidas do renderer.
    fn add_render(&mut self, etapas: [Duration; mc_render::cpu_tempo::ETAPAS.len()]) {
        for (s, d) in self.render_us.iter_mut().zip(etapas) {
            *s += d.as_micros();
        }
    }

    /// Soma o tempo da seção `secao` desde `t`.
    fn add(&mut self, secao: usize, t: Instant) {
        if self.on {
            self.us[secao] += t.elapsed().as_micros();
        }
    }

    /// Passa `us` da seção `de` para a seção `para` (uma parte medida dentro da outra).
    fn mover(&mut self, de: usize, para: usize, us: u128) {
        if self.on {
            let us = us.min(self.us[de]);
            self.us[de] -= us;
            self.us[para] += us;
        }
    }

    /// Fecha um quadro que começou em `inicio`; a cada segundo imprime a média.
    fn fim_quadro(&mut self, inicio: Instant) {
        if !self.on {
            return;
        }
        self.quadros += 1;
        self.total_us += inicio.elapsed().as_micros();
        let t = self.since.elapsed().as_secs_f32();
        if t >= 1.0 {
            let n = self.quadros.max(1) as f32 * 1000.0;
            let mut linha = format!("[prof] {:.1} quadros/s, {:.2} ms/quadro:", self.quadros as f32 / t, self.total_us as f32 / n);
            for (nome, us) in SECOES.iter().zip(self.us) {
                linha += &format!(" {nome} {:.2}", us as f32 / n);
            }
            for (nome, us) in mc_render::cpu_tempo::ETAPAS.iter().zip(self.render_us) {
                linha += &format!(" r.{nome} {:.3}", us as f32 / n);
            }
            println!("{linha}");
            self.since = Instant::now();
            self.quadros = 0;
            self.total_us = 0;
            self.us = [0; SECOES.len()];
            self.render_us = [0; mc_render::cpu_tempo::ETAPAS.len()];
        }
    }
}

struct Game {
    server: String,
    name: String,
    session: Option<Session>,
    menu: crate::menu::Menu,
    stdin_rx: mpsc::Receiver<String>,
    /// Login Microsoft em andamento (código de dispositivo).
    login_rx: Option<mpsc::Receiver<crate::msa::Event>>,
    next_favicon: u32,
    table: Arc<BlockTable>,
    atlas: Option<(AtlasImage, Vec<u8>)>,
    jar: Jar,
    ui: UiBatch,
    hud: Hud,
    fps: u32,
    inv: Inventory,
    lang: crate::lang::Lang,
    icons: ItemIcons,
    /// Texturas animadas do atlas (`.mcmeta`), bússola e relógio.
    anim: Animations,
    /// Spawn Position (x, z): a bússola aponta para cá.
    spawn_pos: (i32, i32),
    icon_map: HashMap<IconKey, u32>,
    /// Ícones de cabeça com skin ainda baixando: regravados quando a skin chega.
    heads_pending: Vec<(IconKey, crate::tile_entities::EntityItem)>,
    /// Vagas do atlas das cabeças do tab (uma por linha, até 80) e o que cada uma tem desenhado:
    /// skin (URL ou caminho da padrão), chapéu e de cabeça para baixo.
    tab_heads: Vec<(u32, Option<(String, bool, bool)>)>,
    /// Bloco mirado.
    target: Option<Hit>,
    /// Entidade mirada: id e ponto atingido (relativo aos pés dela).
    target_entity: Option<(i32, DVec3)>,
    /// `PlayerControllerMP` + os cliques do `runTick` e as teclas de ataque, usar e escolher bloco (`KeyBinding`).
    controle: crate::controle::Controle,
    /// Botão esquerdo físico segurado, para as telas que arrastam (sliders do menu de módulos).
    gui_left_down: bool,
    /// O jogador abriu uma tela pelas teclas do runTick desde o último tick (ver `tick_cliques`).
    tela_pelo_jogador: bool,
    diag_cliques: crate::diag_cliques::DiagCliques,
    /// OptiFine (optionsof.txt) e módulos visuais do LzTweaks do jogador.
    visuals: crate::lzcfg::Visuals,
    /// Toggle Sneak, Auto Text, Zoom, Perspective e contorno do bloco (mods do lzofseven).
    lz: crate::lzmods::LzMods,
    /// HUDs de armadura e ping do LzTweaks e a fonte Inter deles.
    lz_huds: crate::lzhud::LzHuds,
    lz_font: Option<crate::lzhud::LzFont>,
    /// Estado dos módulos que os HUDs mostram (cliques, cronômetro, sessão, alcance, combo, corrida alternada).
    lz_feat: crate::lzfeatures::LzFeatures,
    /// `lz_interface`: vidro ligado e os multiplicadores (espessura, refração, desfoque, brilho).
    lz_glass: (bool, [f32; 4]),
    /// Ícone (`pack.png`) do pacote de recursos de cima no atlas: (nome do pacote, casa).
    lz_pack_icon: Option<(String, Option<u32>, u32)>,
    /// `WorldClient.getWorldBorder` (S44).
    border: crate::border::WorldBorder,
    /// Mush Overlay do LzTweaks e as fontes do `Ui` dele.
    mush: Option<crate::mush::MushOverlay>,
    /// Ping dos jogadores perguntado pelo `/ping` (servidores que mandam 0 na lista do TAB).
    ping_tab: crate::ping_tab::PingTab,
    mush_fonts: Option<crate::mush::MushFonts>,
    /// `ConfigScreen` aberta e o filtro que fica entre aberturas; a tecla `key.lztweaks.config` (RSHIFT).
    lz_menu: Option<crate::lzmenu::LzMenu>,
    lz_menu_filter: usize,
    lz_menu_section: usize,
    /// `Performance` benchmark: início, tempos de quadro e o resultado.
    bench: Option<(Instant, Vec<f32>, Instant)>,
    /// `MINE_RS_ROTA` / `MINE_RS_ROTA_POSE` no mundo de teste: trajeto fixo de benchmark (`crate::rota`).
    rota: Option<crate::rota::Rota>,
    /// Últimos ~20 s do movimento; grava sozinha quando o servidor puxa o jogador de volta (`crate::caixa_preta`).
    caixa: crate::caixa_preta::CaixaPreta,
    bench_result: String,
    lz_menu_key: i32,
    /// Última leitura da memória para o menu (uma vez por segundo).
    lz_mem_at: Option<Instant>,
    /// Mundo de teste: a pose do menu do RSHIFT a abrir quando o renderer existir.
    test_lzmenu: Option<String>,
    test_mush_busca: Option<String>,
    /// Mundo de teste: o mouse parado neste ponto da GUI (o Xvfb manda a posição do ponteiro de verdade por cima).
    test_mouse: Option<(f32, f32)>,
    /// `renderViewEntity` vinda do S43 (`None` = o próprio jogador).
    view_entity: Option<i32>,
    /// LzTweaks `inventario`.
    inv_tweaks: crate::lzcfg::InventoryTweaks,
    waypoints: crate::waypoints::Waypoints,
    closing_connections: Vec<std::thread::JoinHandle<()>>,
    /// Login de novo na conta Microsoft em andamento (tela de erro → "Entrar de novo na conta").
    relogin: Option<mpsc::Receiver<crate::sessao::Evento>>,
    /// Último valor visto de `sessao::precisa_entrar` (a tela de erro ganha o botão quando muda).
    precisa_entrar: bool,
    /// Slot e item (id, dano) do uso em andamento: trocar a mão cancela o uso (`clearItemInUse`).
    use_slot: Option<(u8, i16, i16)>,
    /// Rachaduras de outras entidades (S25): entidade -> (bloco, estágio, tick em que chegou).
    break_anims: HashMap<i32, ((i32, i32, i32), u8, u64)>,
    /// O placar mudou e os nametags precisam do `NameBoard` novo.
    board_dirty: bool,
    /// `MINE_RS_PRINT_DIR`: pasta onde o teste pede capturas da GPU.
    print_dir: Option<std::path::PathBuf>,
    /// `mod_aura`: o efeito em volta do próprio jogador; as auras novas (estado, enxame) e as clássicas (partículas
    /// do jogo). `mod_trilha`: o rastro no caminho. O atlas dos sprites de brilho (auras novas e trilha) é criado na
    /// primeira vez que um deles aparece.
    aura: crate::aura::AuraCfg,
    aura_fx: Box<crate::aura::Aura>,
    aura_classica: Box<crate::aura::classica::Classica>,
    trilha: crate::aura::trilha::TrilhaCfg,
    trilha_fx: Box<crate::aura::trilha::Trilha>,
    aura_tex: Option<u32>,
    /// `mod_pet`: o bichinho que segue o próprio jogador (só visual, só no cliente).
    pet: crate::pets::PetCfg,
    pets: Box<crate::pets::Pets>,
    /// O braço começou um golpe desde o último tick dos pets.
    pet_golpe: bool,
    /// O Spotify da Caixa de Som (thread própria, nasce no primeiro uso) e a tela de música aberta.
    spot: crate::spot::Spot,
    musica: Option<Box<crate::spot_gui::Tela>>,
    /// A vaga da capa no atlas da interface e a troca de capa já enviada.
    spot_capa: Option<(u32, u32)>,
    /// `mod_explosoes`: o efeito próprio das explosões (gatilho no S27); usa o mesmo atlas de brilho da aura.
    explosao: crate::explosao::ExplosaoCfg,
    explosao_fx: Box<crate::explosao::Explosoes>,
    /// Mod Buraco negro (LzTweaks): quem você mata vira um buraco negro.
    buraco: crate::buraco_negro::BuracoCfg,
    buraco_fx: Box<crate::buraco_negro::Buracos>,
    /// O olho da câmera no último quadro (F5 e espectador incluídos): de onde se mede se o buraco está à vista.
    buraco_olho: DVec3,
    /// Animações de abate (vidro, poeira, glitch, supernova) de quem você matou.
    abate: crate::abate::AbateCfg,
    abate_fx: Box<crate::abate::Abates>,
    /// Lote de partículas do quadro, reaproveitado (os vetores mantêm a capacidade entre quadros).
    particle_batch: mc_render::ParticleBatch,
    /// Linhas dos anzóis do quadro: o buffer volta depois do `render` e é limpo sem desalocar no próximo.
    fishing_geo: mc_world::mesh::Geometry,
    /// Hora do dia (ticks); negativa = parada pelo servidor.
    time_of_day: i64,
    /// `thePlayer.dimension`: o S07 na mesma dimensão não troca o mundo.
    dimension: i32,
    atmos: crate::atmosphere::Atmosphere,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    net: Option<Net>,
    world: World,
    player: Player,
    /// Entidades, lista de jogadores e skins.
    entities: Entities,
    /// Baús, placas, cabeças e estandartes (`tile_entities.rs`).
    tiles: TileEntities,
    keys: HashSet<KeyCode>,
    grabbed: bool,
    /// Como o mouse fica preso nesta plataforma (centro da janela e botões do dispositivo).
    captura: crate::captura::Captura,
    shift_keys: [bool; 2],
    ctrl_held: bool,
    /// O `GuiSleepMP` está aberto (é o chat do `hud` mais o botão de acordar).
    sleep_gui: bool,
    spawned: bool,
    /// GuiDownloadTerrain.progress.
    terrain_ticks: u32,
    last_update: Instant,
    tick_acc: f64,
    next_frame: Instant,
    occluded: bool,
    /// MINE_RS_STATS=1: ticks e quadros por segundo no terminal.
    stats: Option<(Instant, u32, u32)>,
    prof: Prof,
    mesh_tx: mpsc::Sender<MeshDone>,
    mesh_rx: mpsc::Receiver<MeshDone>,
    versions: HashMap<Key, u64>,
    next_mesh_version: u64,
    /// Somente as seções de blocos alterados precisam aparecer no quadro atual.
    edited_sections: HashSet<Key>,
    /// Visibilidade de cada seção com malha (`MeshData::visibility`); a BFS de `culling` lê daqui.
    vis: mc_world::Mapa<Key, SetVisibility>,
    /// Memória da BFS de visibilidade, reaproveitada a cada quadro (`culling::Bfs`).
    bfs: crate::culling::Bfs,
    /// Opção "LOD": nível da malha de cada seção (sem entrada = malha cheia) e a coluna do jogador e o estado da
    /// opção da última revisão dos níveis.
    lod_levels: HashMap<Key, u8>,
    lod_seen: Option<(bool, i32, i32)>,
    /// Opção "Distância LOD": terreno de longe guardado em disco.
    far: crate::far::Far,
    fps_frames: u32,
    fps_timer: Instant,
    /// Linha da tela no F3 (Android): taxa, imagens entregues por segundo e espera, lidas uma vez por segundo.
    linha_tela: String,
    /// Android: as linhas de diagnóstico do F3 e quando foram lidas (`android_info`, a cada 2 s com o F3 aberto).
    linhas_android: (Vec<String>, Option<Instant>),
    /// `RenderChunk.renderChunksUpdated`: malhas enviadas neste segundo e no anterior (F3).
    chunk_updates: u32,
    chunk_updates_shown: u32,
    /// Malhas sendo montadas nos trabalhadores.
    mesh_in_flight: usize,
    /// Início do quadro anterior (`FrameTimer`).
    last_frame: Instant,
    /// Dificuldade do mundo (0x01, 0x07, 0x41).
    difficulty: u8,
    /// `GameSettings.hideGUI` (F1; não vai para o options.txt).
    hide_gui: bool,
    /// `RenderManager.debugBoundingBox` (F3+B).
    debug_boxes: bool,
    /// `Display.isActive` e o `lz_desempenho` (limites de FPS do `FrameCap`).
    focused: bool,
    /// Blur do LzTweaks ativo desde (`Blur.openedAt`).
    lz_blur_at: Option<Instant>,
    /// Retrovisor: quadros contados (`every`), o jogador acompanhado e um lote de GUI vazio para o passe dele.
    rear_frame: u32,
    rear_tracked: Option<crate::entity_net::Uuid>,
    rear_ui: Option<mc_render::ui::UiBatch>,
    perf: crate::lzcfg::Perf,
    exit_reason: Option<String>,
    /// Controles de toque (Android; `MINE_RS_TOUCH=1` no PC).
    toque: crate::touch::Toque,
    /// PC de teste com toque: última posição do mouse e se o botão esquerdo (o "dedo") está apertado.
    mouse_emulado: ((f64, f64), bool),
    /// Android com mouse e uma tela aberta: o cursor que o jogo desenha (px da janela). O mouse segue capturado nos
    /// menus porque o Android não deixa o app mover o ponteiro do sistema para o centro.
    cursor_virtual: Option<(f64, f64)>,
    /// Tela da última troca de teclado automática do Android (abre uma vez por tela com campo de texto).
    teclado_auto: Option<(crate::menu::Screen, bool, bool)>,
    sound: Sound,
    particles: crate::particles::Particles,
    /// Opções já aplicadas (para notar mudanças feitas nas telas).
    applied: Option<crate::settings::Settings>,
    camera: crate::camera::CameraState,
    first_person: crate::first_person::FirstPerson,
    items: crate::first_person::ItemModels,
    test: Option<TestOpts>,
    /// Pacote de recursos baixado do servidor (topo da pilha).
    server_pack: Option<std::path::PathBuf>,
    pack_tx: mpsc::Sender<PackEvent>,
    pack_rx: mpsc::Receiver<PackEvent>,
    /// Sobe a cada saída de servidor: downloads antigos são ignorados.
    pack_gen: u32,
}

/// Andamento do download do pacote do servidor (thread de download -> jogo).
enum PackEvent {
    Progress { generation: u32, message: String, percent: i32 },
    Done { generation: u32, hash: String, result: Result<std::path::PathBuf, String> },
}

pub fn run(opts: Options) -> Result<(), BoxErr> {
    let mut jar = Jar::open(&opts.jar)?;
    crate::res::install(jar.clone());
    // options.txt e servers.dat próprios, semeados uma vez com os da instância Java (o original fica intacto).
    let dir = crate::settings::config_dir();
    if let Some(java) = mc_render::resources::minecraft_dir() {
        crate::settings::seed_copy(&java.join("options.txt"), &dir.join("options.txt"));
        crate::settings::seed_copy(&java.join("servers.dat"), &dir.join("servers.dat"));
    }
    let mut settings = crate::settings::Settings::load(&dir.join("options.txt"));
    // Pacotes de recursos do options.txt por cima do padrão, antes de ler qualquer textura.
    let chosen = crate::packs::selected(&mut settings);
    for e in jar.set_packs(&crate::packs::stack_paths(&chosen, None)) {
        eprintln!("pacote de recursos ignorado: {e}");
    }
    if !chosen.is_empty() {
        println!("pacotes de recursos: {}", chosen.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", "));
    }
    let visuals = crate::lzcfg::Visuals::load();
    let mut table = BlockTable::with_models(&mut |p| jar.bytes(p));
    if visuals.connected_textures {
        crate::connected_textures::load(&mut jar, &mut table);
    }
    table.set_fancy_leaves(visuals.fancy_leaves(settings.fancy_graphics));
    let table = Arc::new(table);
    let (atlas, missing) = build_atlas(&mut jar, &table.textures)?;
    let atlas_tile = atlas.tile;
    let (ui_rgba, font) = build_ui_atlas(&mut jar);
    if !missing.is_empty() {
        eprintln!("texturas não encontradas no jar: {}", missing.join(", "));
    }
    println!("{} texturas carregadas de {}", table.textures.len(), opts.jar.display());

    crate::lang::install(&settings.language, crate::lang::en_us_text().as_deref());
    // Android: não há LzTweaks Java para gerar o lztweaks.cfg, e sem ele todo mod fica desligado (`present()`): o menu
    // do Shift direito, o overlay do G e a HUD sumiam. Na primeira vez grava a config padrão que vai no APK.
    if cfg!(target_os = "android") {
        if let Err(e) = crate::lzcfg::LzConfig::semear_padrao() {
            eprintln!("lztweaks.cfg: não deu para gravar o padrão ({e})");
        }
    }
    // Tema único: Clássico e Grafite saíram; o cfg passa a dizer Vidro (o Mush lê o mesmo `tema`).
    if let Err(e) = crate::lzcfg::LzConfig::migrate() {
        eprintln!("lztweaks.cfg: não deu para migrar o tema ({e})");
    }
    let lzc = crate::lzcfg::LzConfig::load();
    let record_replay = lzc.bool("mod_replay", "enabled", false);
    let net = if opts.test_world { None } else { opts.server.as_ref().map(|s| net::start(s.clone(), opts.name.clone(), opts.session.clone(), record_replay)) };
    let screen = match &opts.server {
        Some(s) => crate::menu::Screen::Connecting(s.clone()),
        None if opts.login => crate::menu::Screen::Login,
        None => crate::menu::Screen::MainMenu,
    };
    let lang_code = settings.language.clone();
    let waypoints = crate::waypoints::Waypoints::from_options(&settings.extra);
    let mut menu = crate::menu::Menu::new(screen.clone(), settings, dir.join("servers.dat"));
    menu.session = opts.session.clone();
    menu.servidor = opts.server.clone().unwrap_or_default();
    // A sessão do lançador vence em 24 h: renova em segundo plano enquanto o jogo estiver aberto.
    if let Some(s) = &opts.session {
        crate::sessao::vigiar(s);
    }
    menu.sair_com_ctrl = lzc.bool(crate::menu::SAIR_CTRL_CFG.0, crate::menu::SAIR_CTRL_CFG.1, crate::menu::SAIR_CTRL_CFG.2);
    menu.show(screen);
    menu.account = if opts.login { String::new() } else { opts.session.as_ref().map_or(opts.name.clone(), |s| s.name.clone()) };
    menu.login_status = opts.login_error.iter().cloned().collect();
    if let Some(n) = opts.notice {
        menu.notice = n;
    }
    // Só para prints das telas sem entrar em servidor: MINE_RS_TELA=pausa|conectando|opcoes|video.
    match std::env::var("MINE_RS_TELA").as_deref() {
        Ok("pausa") => menu.show(crate::menu::Screen::Pause),
        Ok("conectando") => menu.show(crate::menu::Screen::Connecting(String::new())),
        // Tela de erro de join como a da sessão vencida (o botão "Entrar de novo" aparece se a renovação falhar).
        Ok("erro-sessao") => {
            menu.servidor = "mush.gay".into();
            menu.show(crate::menu::Screen::Disconnected("connect.failed".into(), "a Mojang recusou a sessão mesmo renovada (HTTP 403); clique em \"Reconectar\"".into()));
        }
        Ok("opcoes") => menu.show(crate::menu::Screen::Options),
        Ok("video") => menu.show(crate::menu::Screen::Video),
        Ok("pacotes") => {
            menu.show(crate::menu::Screen::Options);
            menu.open_packs();
        }
        _ => {}
    }
    if let Some(t) = jar.bytes("assets/minecraft/texts/splashes.txt") {
        menu.splash = crate::menu::pick_splash(&String::from_utf8_lossy(&t));
    }

    // Chat pelo terminal: cada linha digitada vai para o servidor conectado.
    let (stdin_tx, stdin_rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let msg: String = line.trim().chars().take(100).collect();
            if !msg.is_empty() && stdin_tx.send(msg).is_err() {
                break;
            }
        }
    });

    let (mesh_tx, mesh_rx) = mpsc::channel();
    let (pack_tx, pack_rx) = mpsc::channel();
    let anim = Animations::load(&mut jar, &table.textures, atlas_tile);
    let sound = Sound::start(jar.clone());
    let mut game = Game {
        server: opts.server.unwrap_or_default(),
        // Com sessão, o nome é o do perfil (o mesmo do login), não o --name.
        name: opts.session.as_ref().map_or(opts.name, |s| s.name.clone()),
        session: opts.session,
        menu,
        stdin_rx,
        login_rx: None,
        next_favicon: mc_render::ui::ITEM_SLOTS - 1,
        table,
        atlas: Some((atlas, ui_rgba)),
        jar,
        ui: UiBatch::new(font),
        hud: Hud::default(),
        fps: 0,
        inv: Inventory::default(),
        lang: crate::lang::Lang::load(&lang_code),
        icons: ItemIcons::default(),
        anim,
        spawn_pos: (0, 0),
        icon_map: HashMap::new(),
        heads_pending: Vec::new(),
        tab_heads: Vec::new(),
        target: None,
        target_entity: None,
        controle: crate::controle::Controle::default(),
        gui_left_down: false,
        tela_pelo_jogador: false,
        diag_cliques: crate::diag_cliques::DiagCliques::new(),
        print_dir: std::env::var_os("MINE_RS_PRINT_DIR").map(std::path::PathBuf::from),
        inv_tweaks: crate::lzcfg::InventoryTweaks::from(&crate::lzcfg::LzConfig::load()),
        waypoints,
        closing_connections: Vec::new(),
        relogin: None,
        precisa_entrar: false,
        visuals,
        lz: Default::default(),
        lz_huds: crate::lzhud::LzHuds::empty(),
        lz_feat: Default::default(),
        lz_glass: (true, [1.0; 4]),
        lz_pack_icon: None,
        lz_font: None,
        border: Default::default(),
        mush: None,
        ping_tab: crate::ping_tab::PingTab::default(),
        mush_fonts: None,
        lz_menu: None,
        lz_menu_filter: 0,
        lz_menu_section: 0,
        bench: None,
        rota: None,
        caixa: crate::caixa_preta::CaixaPreta::new(if crate::diag_cliques::ligado() { crate::settings::config_dir().join("caixa-preta") } else { std::path::PathBuf::new() }),
        bench_result: "Nenhuma medição ainda.".to_string(),
        lz_menu_key: 54,
        lz_mem_at: None,
        test_lzmenu: None,
        test_mush_busca: None,
        test_mouse: None,
        view_entity: None,
        break_anims: HashMap::new(),
        board_dirty: true,
        use_slot: None,
        aura: crate::aura::AuraCfg::from(&crate::lzcfg::LzConfig::load()),
        aura_fx: Default::default(),
        aura_classica: Default::default(),
        trilha: crate::aura::trilha::TrilhaCfg::from(&crate::lzcfg::LzConfig::load()),
        trilha_fx: Default::default(),
        aura_tex: None,
        pet: crate::pets::PetCfg::from(&crate::lzcfg::LzConfig::load()),
        pets: Default::default(),
        pet_golpe: false,
        spot: Default::default(),
        musica: None,
        spot_capa: None,
        explosao: crate::explosao::ExplosaoCfg::from(&crate::lzcfg::LzConfig::load()),
        explosao_fx: Default::default(),
        buraco: crate::buraco_negro::BuracoCfg::from(&crate::lzcfg::LzConfig::load()),
        buraco_fx: Default::default(),
        buraco_olho: DVec3::ZERO,
        abate: crate::abate::AbateCfg::from(&crate::lzcfg::LzConfig::load()),
        abate_fx: Default::default(),
        particle_batch: Default::default(),
        fishing_geo: Default::default(),
        time_of_day: 6000,
        dimension: 0,
        atmos: Default::default(),
        window: None,
        renderer: None,
        net,
        world: World::new(true),
        player: Player::default(),
        entities: Entities::default(),
        tiles: TileEntities::default(),
        keys: HashSet::new(),
        grabbed: false,
        captura: crate::captura::Captura::default(),
        shift_keys: [false; 2],
        ctrl_held: false,
        sleep_gui: false,
        spawned: false,
        terrain_ticks: 0,
        last_update: Instant::now(),
        tick_acc: 0.0,
        next_frame: Instant::now(),
        occluded: false,
        stats: std::env::var_os("MINE_RS_STATS").map(|_| (Instant::now(), 0, 0)),
        prof: Prof::new(),
        mesh_tx,
        mesh_rx,
        versions: HashMap::new(),
        next_mesh_version: 0,
        edited_sections: HashSet::new(),
        vis: Default::default(),
        bfs: Default::default(),
        lod_levels: HashMap::new(),
        lod_seen: None,
        far: crate::far::Far::default(),
        fps_frames: 0,
        fps_timer: Instant::now(),
        linha_tela: String::new(),
        linhas_android: (Vec::new(), None),
        chunk_updates: 0,
        chunk_updates_shown: 0,
        mesh_in_flight: 0,
        last_frame: Instant::now(),
        difficulty: 2,
        hide_gui: false,
        debug_boxes: false,
        focused: true,
        lz_blur_at: None,
        rear_frame: 0,
        rear_tracked: None,
        rear_ui: None,
        perf: Default::default(),
        exit_reason: None,
        toque: crate::touch::Toque::do_ambiente(),
        mouse_emulado: ((0.0, 0.0), false),
        cursor_virtual: None,
        teclado_auto: None,
        sound,
        particles: crate::particles::Particles::default(),
        applied: None,
        camera: Default::default(),
        first_person: Default::default(),
        items: Default::default(),
        test: None,
        server_pack: None,
        pack_tx,
        pack_rx,
        pack_gen: 0,
    };
    // Só para prints dos tile entities sem servidor: MINE_RS_MUNDO=tiles.
    if std::env::var("MINE_RS_MUNDO").as_deref() == Ok("tiles") {
        crate::tile_entities::demo(&mut game.world, &mut game.tiles, &mut game.player);
        game.spawned = true;
        game.menu.screen = crate::menu::Screen::None;
    }
    // OptiFine/LzTweaks do jogador valem para o céu, a câmera e o HUD.
    game.atmos.vis = game.visuals;
    game.hud.vis = game.visuals;
    game.camera.dynamic_fov = game.visuals.dynamic_fov;
    game.camera.hurtcam = game.visuals.hurtcam;
    game.particles.hidden = game.visuals.hidden_particles;
    game.inv.center = game.inv_tweaks.center;
    game.lz = crate::lzmods::LzMods::from(&lzc, &game.menu.settings);
    game.entities.tnt_timer = lzc.bool("mod_tnttimer", "enabled", false);
    game.entities.hit_strength = hit_strength(&lzc);
    game.entities.name_style = crate::lzcfg::NameStyle::from(&lzc, "mod_nametags");
    game.entities.own_style = crate::lzcfg::NameStyle::from(&lzc, "mod_ownnametag");
    game.entities.ping_style = crate::lzcfg::NameStyle::ping_above(&lzc);
    game.lz_huds = crate::lzhud::LzHuds::from(&lzc);
    game.hud.lz_vanilla = crate::lzcfg::VanillaHud::from(&lzc);
    game.hud.lz_titulos = crate::lzcfg::Titulos::from(&lzc);
    game.lz_perf(&lzc);
    game.apply_lz_glass(&lzc);
    let (mush_key, busca_key) = mush_keys(&game.menu.settings);
    if lzc.present() {
        game.lz_menu_key = game.menu.settings.extra.iter().find(|(k, _)| k == "key_key.lztweaks.config").and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(54);
    } else {
        game.lz_menu_key = 0;
    }
    game.mush = crate::mush::MushCfg::from(&lzc, mush_key, busca_key).map(crate::mush::MushOverlay::new);
    if game.mush.is_some() {
        game.mush_fonts = crate::mush::MushFonts::load();
    }
    let needs_font = game.lz_huds.needs_font() || game.hud.lz_scoreboard.as_ref().is_some_and(|m| !m.mc_font);
    if needs_font {
        game.lz_font = crate::lzhud::LzFont::load();
    }
    // Depois dos mods: as mensagens de teste do chat passam pelo Auto GG e pelo Ocultar nick.
    if opts.test_world {
        game.start_test_world();
    }
    // Só para prints: mundo plano local com blocos que soltam partículas, sem servidor.
    if std::env::var_os("MINE_RS_DEMO_PARTICULAS").is_some() {
        game.demo_particles_world();
    }
    // MINE_RS_DEMO=1: mundo local de demonstração, sem servidor (só para prints).
    if std::env::var_os("MINE_RS_DEMO").is_some() {
        game.world = crate::demo::world();
        game.player.pos = glam::DVec3::new(0.5, 67.0, 12.0);
        game.player.prev = game.player.pos;
        game.player.yaw = 180.0;
        game.player.pitch = 45.0;
        game.menu.screen = crate::menu::Screen::None;
        game.spawned = true;
    }
    #[cfg(not(target_os = "android"))]
    let event_loop = EventLoop::new()?;
    #[cfg(target_os = "android")]
    let event_loop = {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        let app = crate::android_app().ok_or("Android: sem a activity")?;
        EventLoop::builder().with_android_app(app).build()?
    };
    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now()));
    event_loop.run_app(&mut game)?;
    game.stop_net();
    for worker in game.closing_connections.drain(..) {
        let _ = worker.join();
    }
    game.far.save(true);
    if let Some(r) = game.exit_reason {
        let detail = crate::hud::plain(&r);
        eprintln!("vídeo: {detail}");
        let log = crate::setup::data_dir().join("mine-rs.log");
        return Err(format!(
            "Não foi possível abrir o jogo. A placa de vídeo ou o driver pode ser incompatível. Atualize o driver da placa e tente de novo.\n\nO detalhe ficou em:\n{}",
            log.display()
        )
        .into());
    }
    Ok(())
}

impl Game {
    fn start_test_world(&mut self) {
        use crate::test_world::{env, held};
        self.world = crate::test_world::build();
        self.far.set_world(Some(crate::far::world_dir(&crate::setup::data_dir(), "teste", 0, (0, 0))), None);
        // MINE_RS_TEST_HORA=<ticks>: hora fixa no mundo de teste (sombras do shaderpack com o sol inclinado).
        if let Some(h) = std::env::var("MINE_RS_TEST_HORA").ok().and_then(|v| v.parse::<i64>().ok()) {
            self.time_of_day = -h.abs().max(1);
            self.atmos.set_time(self.time_of_day);
        }
        // Id do próprio jogador no mundo de teste (o anzol de MINE_RS_TEST_OBJ aponta para ele).
        self.entities.own_id = Some(-2);
        let cols: Vec<(i32, i32)> = self.world.columns.keys().copied().collect();
        for (cx, cz) in cols {
            self.tiles.scan_column(&self.world, cx, cz);
        }
        self.spawned = true;
        self.menu.screen = crate::menu::Screen::None;
        let (yaw, pitch) = env("LOOK")
            .and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
            .unwrap_or((0.0, 10.0));
        self.player.teleport(DVec3::new(0.5, 64.0, 0.5), yaw, pitch);
        // O corpo nasce alinhado ao olhar (o `teleport` não mexe nele, como o S08): sem isso ele ficaria até 75° de
        // lado, e os prints do que vai nas costas (capa, asas da Aura) sairiam de perfil.
        self.player.render_yaw_offset = yaw;
        self.player.prev_render_yaw_offset = yaw;
        self.player.allow_flying = true;
        // MINE_RS_TEST_ALTURA=y: voando nessa altura (prints de longe).
        if let Some(y) = env("ALTURA").and_then(|v| v.parse::<f64>().ok()) {
            self.player.teleport(DVec3::new(0.5, y, 0.5), yaw, pitch);
            self.player.flying = true;
        }
        self.hud.health = 20.0;
        // MINE_RS_TEST_PARTICULAS: semente fixa para as execuções darem a mesma imagem.
        if crate::particles::Particles::test_hook().is_some() {
            self.particles = crate::particles::Particles::new(0x5eed);
        }
        // Servidor integrado: o tab desenha as cabeças.
        self.hud.tab.heads = true;
        if let Some(v) = env("TAB") {
            self.test_tab(&v);
        }
        // MINE_RS_TEST_PLACAR=1: placar lateral no estilo do Mush e a vida abaixo do nome dos "Inimigo<n>"
        // (jogadores 249 do MINE_RS_TEST_MOBS).
        if env("PLACAR").is_some() {
            let sb = &mut self.hud.scoreboard;
            sb.objectives.insert("lado".into(), "§e§lBED WARS".into());
            sb.sidebar = Some("lado".into());
            let lines = ["§703/11/26", " ", "§fNovo diamante em §a0:42", "  ", "§c§lV §fVermelho §a✔", "§9§lA §fAzul §a✔", "§a§lV §fVerde §c✘", "   ", "§ewww.mush.com.br"];
            for (i, l) in lines.iter().enumerate() {
                sb.scores.entry("lado".into()).or_default().insert(l.to_string(), (lines.len() - i) as i32);
            }
            sb.objectives.insert("vida".into(), "§c❤".into());
            sb.below_name = Some("vida".into());
            for n in 0..12 {
                sb.scores.entry("vida".into()).or_default().insert(format!("Inimigo{n}"), 20 - n as i32);
            }
            self.board_dirty = true;
        }
        // MINE_RS_TEST_MAPA=id: um 0x34 de teste com faixas de cores e dois ícones (tipo 0 e tipo 1).
        if let Some(id) = env("MAPA").and_then(|v| v.parse().ok()) {
            let data: Vec<u8> = (0..16384usize).map(|i| if (i % 128) < 8 { 0 } else { ((((i % 128) / 16 + (i / 128) / 16) % 35 + 1) * 4 + (i / 128 / 32) % 4) as u8 }).collect();
            self.entities.apply_map(crate::maps::MapPacket { id, scale: 0, icons: vec![[0, 0, 0, 0], [1, 40, -40, 4]], patch: Some((128, 128, 0, 0, data)) });
        }
        if env("FOGO").is_some() {
            self.hud.track.flags |= 1;
        }
        // Com fome (10) para dar para comer no teste.
        self.hud.food = 10;
        self.player.food_level = 10;
        self.hud.gamemode = 1;
        // MINE_RS_TEST_MORTE=pontos: jogador morto, para ver o GuiGameOver.
        if let Some(score) = env("MORTE") {
            self.player.set_health(0.0);
            self.hud.track.score = score.parse().unwrap_or(0);
            self.hud.hardcore = env("HARDCORE").is_some();
        }
        self.inv.player[36] = held();
        for (i, s) in crate::test_world::hotbar().into_iter().take(8).enumerate() {
            self.inv.player[37 + i] = Some(s);
        }
        if let Some(a) = env("ARMOR") {
            for (i, id) in a.split(',').enumerate().take(4) {
                let id: i16 = id.parse().unwrap_or(0);
                self.inv.player[5 + i] = (id > 0).then(|| mc_protocol::nbt::Slot { id, count: 1, damage: 0, nbt: None, raw_nbt: Vec::new() });
            }
        }
        if let Some(m) = env("MOBS") {
            self.entities.spawn_test_mobs(&m);
        }
        if let Some(m) = env("OBJ") {
            self.entities.spawn_test_objects(&m);
        }
        // MINE_RS_TEST_CADAVER=s,o,n,l,x,mush,morte:10,pe: jogadores deitados pelo S0A (ver `spawn_test_cadaver`).
        // MINE_RS_TEST_ABATE=vidro:1.2,poeira,...: as vítimas de MINE_RS_TEST_MOBS (ids -100, -101...) morrem com esses
        // estilos (com `:segundos`, presos nessa idade). Ver `Abates::agendar_teste`.
        if let Some(m) = env("ABATE") {
            let olho = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
            self.abate_fx.agendar_teste(&m, olho.as_vec3());
        }
        if let Some(m) = env("CADAVER") {
            self.entities.spawn_test_cadaver(&m, &mut self.world);
        }
        // MINE_RS_TEST_DEITADO=x,y,z[,s|o|n|l]: o S0A do próprio jogador no bloco (com a cama virada para o lado dado).
        if let Some(m) = env("DEITADO") {
            let v: Vec<&str> = m.split(',').map(str::trim).collect();
            let n = |i: usize| v.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let bed = (n(0), n(1), n(2));
            if let Some(f) = v.get(3).and_then(|f| crate::cama::Facing::from_letter(f)) {
                let (dx, dz) = f.offset();
                self.world.set_block(bed.0, bed.1, bed.2, crate::cama::BED << 4 | f.meta() | 8);
                self.world.set_block(bed.0 - dx, bed.1, bed.2 - dz, crate::cama::BED << 4 | f.meta());
            }
            self.own_sleep(bed);
        }
        // MINE_RS_TEST_SENTADO=npc[:yaw],marcador,voando,eu: jogadores montados em armor stands pelo 0x1B.
        if let Some(m) = env("SENTADO") {
            self.entities.spawn_test_seated(&m, &mut self.player);
        }
        // MINE_RS_TEST_LACO=bx,by,bz: nó de coleira no bloco, uma vaca presa a ele e um porco preso ao jogador.
        if let Some(m) = env("LACO") {
            self.entities.spawn_test_leash(&m);
        }
        // MINE_RS_TEST_JANELA=tipo[@tamanho[@prop=valor,...]]: abre a janela (S2D) e aplica as propriedades (S31).
        if let Some(v) = env("JANELA") {
            let mut parts = v.split('@');
            let kind = parts.next().unwrap_or("").to_string();
            let size = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            self.inv.env = self.inv_env();
            self.inv.open_window(1, &kind, kind.clone(), size, -1);
            for kv in parts.next().unwrap_or("").split(',').filter_map(|kv| kv.split_once('=')) {
                if let (Ok(p), Ok(x)) = (kv.0.parse(), kv.1.parse()) {
                    self.inv.set_property(1, p, x);
                }
            }
        }
        // MINE_RS_TEST_CAVALO=1: abre o inventário do primeiro cavalo de MINE_RS_TEST_MOBS (com 100).
        if env("CAVALO").is_some() {
            let horse = self.entities.list.iter().find(|(_, e)| e.kind == crate::entities::Kind::Mob(100)).map(|(id, _)| *id);
            if let Some(id) = horse {
                self.inv.env = self.inv_env();
                self.inv.open_window(1, "EntityHorse", "Cavalo".into(), 2, id);
            }
        }
        // MINE_RS_TEST_EFEITOS=id:amplificador,...: efeitos de poção no jogador (o painel e a posição do inventário).
        for e in env("EFEITOS").unwrap_or_default().split(',') {
            let mut p = e.split(':').map(|v| v.trim().parse::<i32>().unwrap_or(0));
            if let (Some(id), amp) = (p.next().filter(|&id| id > 0), p.next().unwrap_or(0)) {
                self.hud.effects.add(crate::potion::Effect { id: id as u8, amplifier: amp as i8, duration: 1200, show_particles: true, duration_max: false });
            }
        }
        // MINE_RS_TEST_INV=aba: abre o inventário (criativo na aba dada, ex. 5 = busca, 11 = inventário).
        if let Some(tab) = env("INV") {
            crate::gui_creative::set_selected(tab.parse().unwrap_or(0));
            self.inv.env = self.inv_env();
            self.inv.open_own();
        }
        // MINE_RS_TEST_PAUSA=pausa|pausa-ctrl|servidores: menu de pausa no mundo de teste (com o Ctrl seguro), ou a
        // lista de servidores aberta por ele.
        if let Some(tela) = env("PAUSA") {
            self.menu.show(crate::menu::Screen::Pause);
            self.ctrl_held = tela == "pausa-ctrl";
            if tela == "servidores" {
                self.menu.open(crate::menu::Screen::ServerList);
            }
        }
        // MINE_RS_TELA_ESPECIAL=placa|placa_parede|livro|livro_edit|livro_assinar|cama: abre a tela no mundo de teste.
        if let Ok(name) = std::env::var("MINE_RS_TELA_ESPECIAL") {
            let hand = 36 + self.hud.selected as usize;
            if crate::gui_special::test_hook(&mut self.inv, &name, &self.name, hand) {
                // A tela de dormir só existe deitado: o S0A no bloco do jogador (sem cama).
                let p = self.player.pos;
                self.own_sleep((crate::mth::floor(p.x), crate::mth::floor(p.y), crate::mth::floor(p.z)));
            }
        }
        if let Some(spec) = env("HUD") {
            self.hud.apply_test(&spec);
        }
        // MINE_RS_TEST_CHAT=demo|@arquivo: mensagens JSON do servidor; MINE_RS_TEST_CHAT_OPEN=texto abre o chat.
        for json in crate::test_world::chat_messages() {
            let comp = crate::chat::Component::from_json(&json);
            self.receive_chat(comp, 0);
        }
        if let Some(prefix) = env("CHAT_OPEN") {
            self.hud.open_chat(if prefix == "1" { "" } else { &prefix });
        }
        self.camera.third_person = env("VIEW").and_then(|v| v.parse().ok()).unwrap_or(0);
        self.hide_gui = env("F1").is_some();
        // MINE_RS_TEST_PERFIL=skin_url,capa_url: a entrada do próprio jogador no tab com essas texturas (como o
        // `SkinManager` faria com o perfil da sessão), para os prints da capa no mundo offline.
        if let Some((skin, cape)) = env("PERFIL").as_deref().and_then(|v| v.split_once(',')) {
            let skin = Some(crate::skins::SkinRef { url: skin.to_string(), slim: false, cape: Some(cape.to_string()) });
            let info = crate::entities::PlayerInfo { name: self.name.clone(), display_name: None, ping: 0, gamemode: 1, skin, properties: Vec::new() };
            self.entities.players.insert(crate::entity_net::Uuid(1), info);
        }
        // MINE_RS_TEST_PERSPECTIVA=yaw,pitch: a câmera do F5 solta nesses ângulos (a capa vista de lado).
        if let Some(l) = env("PERSPECTIVA").and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))) {
            self.lz.perspective = Some(l);
        }
        let keys = env("KEYS").unwrap_or_default();
        let (mut fixas, mut janelas) = (Vec::new(), Vec::new());
        for item in keys.split(',').filter(|x| !x.is_empty()) {
            match item.split_once('@') {
                None => fixas.push(item),
                Some((nome, faixa)) => match faixa.split_once('-').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))) {
                    Some((a, b)) => janelas.push((teclas_de(&[nome]), a, b)),
                    None => eprintln!("MINE_RS_TEST_KEYS: janela inválida em {item:?} (use tecla@inicio-fim)"),
                },
            }
        }
        let mut fotos: Vec<(u64, String)> = env("FOTOS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|f| f.split_once(':').and_then(|(t, n)| Some((t.trim().parse().ok()?, n.trim().to_string()))))
            .filter(|(_, n): &(u64, String)| !n.is_empty() && !n.contains(['/', '\\']))
            .collect();
        fotos.sort_by_key(|f| f.0);
        let explosoes = env("EXPLOSAO")
            .unwrap_or_default()
            .split(',')
            .filter_map(|x| {
                let (tipo, t) = x.trim().split_once('@')?;
                let forca = match tipo {
                    "tnt" => 4.0,
                    "fireball" => 2.0,
                    _ => tipo.parse().ok()?,
                };
                Some((t.trim().parse().ok()?, forca))
            })
            .collect();
        let explosao_pos = env("EXPLOSAO_POS").and_then(|v| {
            let c: Vec<f64> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            (c.len() == 3).then(|| DVec3::new(c[0], c[1], c[2]))
        });
        let explosao_cada = env("EXPLOSAO_CADA").and_then(|v| v.trim().parse().ok()).filter(|&n: &u64| n > 0);
        let buraco_pos = env("BURACO_POS").and_then(|v| {
            let c: Vec<f64> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            (c.len() == 3 && c.iter().all(|x| x.is_finite())).then(|| DVec3::new(c[0], c[1], c[2]))
        });
        self.test = Some(TestOpts {
            keys: teclas_de(&fixas),
            janelas,
            swing: env("SWING").is_some(),
            use_item: env("USE").is_some(),
            fotos: fotos.into(),
            parado_ha: 0,
            morte_em: env("MORTE_EM").and_then(|t| t.trim().parse().ok()),
            explosoes,
            explosao_pos,
            explosao_cada,
            buraco: env("BURACO").and_then(|t| t.trim().parse().ok()),
            buraco_pos,
            buraco_cada: env("BURACO_CADA").and_then(|v| v.trim().parse().ok()).filter(|&n: &u64| n > 0),
            anzol: env("ANZOL").and_then(|v| crate::naovivas::TestHook::parse(&v)),
        });
        self.rota = crate::rota::Rota::from_env();
        // MINE_RS_TEST_MOUSE=x,y: o mouse parado nesse ponto da GUI (hover nos prints).
        self.test_mouse = env("MOUSE").and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))));
        // MINE_RS_TEST_LZMENU=pose: o menu do RSHIFT aberto numa pose fixa (prints do tema; ver `LzMenu::test_pose`).
        // Abre no primeiro quadro com o renderer pronto, como o RSHIFT no jogo (os ícones sobem para a GPU).
        self.test_lzmenu = env("LZMENU");
        // MINE_RS_TEST_MUSH_BUSCA=pose;pose: a busca de jogador aberta numa pose fixa (ver `Busca::test_pose`).
        self.test_mush_busca = env("MUSH_BUSCA");
    }

    fn send(&self, p: Vec<u8>) {
        self.caixa.enviado(&p);
        self.diag_cliques.enviado(&p);
        if crate::diag_cliques::c08_de_fogo(&p) {
            self.diag_fogo_c08(&p);
        }
        if let Some(n) = &self.net {
            let _ = n.out.send(p);
        }
    }

    fn set_grab(&mut self, on: bool) {
        let Some(w) = &self.window else { return };
        // Minecraft.setIngameFocus: só com a janela ativa (Display.isActive); senão o clique captura depois.
        // Com toque não: o dedo só chega à janela ativa.
        if on && !w.has_focus() && !self.toque.ativo {
            return;
        }
        let size = w.inner_size();
        let center = winit::dpi::PhysicalPosition::new(size.width as f64 / 2.0, size.height as f64 / 2.0);
        if self.toque.ativo && !self.toque.mouse {
            // Toque: não há cursor para prender ou esconder (no PC de teste o mouse faz o papel do dedo). Solta a
            // captura que tenha sobrado do mouse (o dedo mexeu por último), senão o mouse não clica nos menus.
            if !on {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
                self.cursor_virtual = None;
                self.keys.clear();
                self.controle.teclas.soltar_tudo();
            }
        } else if on {
            self.cursor_virtual = None;
            // MouseHelper.grabMouseCursor: o cursor escondido começa no centro (e volta para lá no CursorMoved). Antes
            // de prender: com a trava de 1 px de algumas plataformas ele ficaria preso onde estava.
            if !self.grabbed {
                let size = w.inner_size();
                let _ = w.set_cursor_position(winit::dpi::PhysicalPosition::new(size.width as f64 / 2.0, size.height as f64 / 2.0));
            }
            self.captura.travado = w.set_cursor_grab(CursorGrabMode::Locked).is_ok();
            if !self.captura.travado {
                let _ = w.set_cursor_grab(CursorGrabMode::Confined);
            }
            w.set_cursor_visible(false);
            if !self.grabbed {
                // setIngameFocus: o clique que captura o mouse (ou fechar a tela) não bate (leftClickCounter 10000).
                self.controle.focou();
            }
        } else if cfg!(target_os = "android") && self.toque.ativo {
            // Android com mouse: o sistema não move o ponteiro (`set_cursor_position` não existe lá) e ele voltava
            // onde estava ao abrir o inventário. O mouse segue capturado e o jogo desenha o cursor, que nasce no
            // centro (MouseHelper.ungrabMouseCursor) e anda com o deslocamento cru (`device_event`).
            let _ = w.set_cursor_grab(CursorGrabMode::Locked);
            if self.grabbed || self.cursor_virtual.is_none() {
                self.cursor_virtual = Some((center.x, center.y));
                let s = self.gui_scale() as f64;
                self.inv.mouse = ((center.x / s) as f32, (center.y / s) as f32);
                self.menu.mouse_move(self.inv.mouse.0, self.inv.mouse.1);
            }
            self.keys.clear();
            self.controle.teclas.soltar_tudo();
        } else {
            // Solta antes de mover: com o Locked ainda valendo (Windows), o SetCursorPos fica dentro do
            // retângulo de 1 px e o cursor reaparece onde estava, não no centro.
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            // MouseHelper.ungrabMouseCursor (só ao sair do jogo, como setIngameNotInFocus): cursor no centro.
            if self.grabbed {
                let _ = w.set_cursor_position(center);
                let s = self.gui_scale() as f64;
                self.inv.mouse = ((center.x / s) as f32, (center.y / s) as f32);
                self.menu.mouse_move(self.inv.mouse.0, self.inv.mouse.1);
            }
            w.set_cursor_visible(true);
            // setIngameNotInFocus -> KeyBinding.unPressAllKeys: nada fica apertado com a tela aberta.
            self.keys.clear();
            self.controle.teclas.soltar_tudo();
        }
        if self.grabbed != on {
            self.captura.soltar_botoes();
        }
        self.grabbed = on;
    }

    fn reset_world(&mut self, dimension: i32) {
        self.world = World::new(dimension == 0);
        self.border = Default::default();
        self.view_entity = None;
        self.atmos.reset(dimension);
        self.versions.clear();
        self.edited_sections.clear();
        self.vis.clear();
        self.lod_levels.clear();
        self.lod_seen = None;
        // O terreno de longe espera o S05 (ponto de spawn) para saber qual mundo é.
        self.far.set_world(None, self.renderer.as_mut());
        self.entities.clear();
        self.tiles.clear();
        self.particles.clear();
        self.explosao_fx.limpar();
        self.buraco_fx.limpar();
        self.entities.sumidos = Default::default();
        self.entities.engolindo = Default::default();
        self.abate_fx.limpar(&mut self.entities.abate_palco);
        self.entities.abate_soltar();
        self.spawned = false;
        if let Some(r) = &mut self.renderer {
            r.clear();
        }
    }

    fn send_abilities(&self) {
        // C13PacketPlayerAbilities: invulnerável, voando, pode voar, criativo.
        let p = &self.player;
        let flags = p.invulnerable as u8 | (p.flying as u8) << 1 | (p.allow_flying as u8) << 2 | (p.creative as u8) << 3;
        self.send(serverbound::abilities(flags, p.fly_speed, p.walk_speed));
    }

    /// Processa os eventos da rede. Devolve o motivo se a conexão caiu.
    fn pump_network(&mut self) -> Option<String> {
        for _ in 0..4000 {
            let Some(net) = &self.net else { break };
            let Ok(ev) = net.events.try_recv() else { break };
            match ev {
                NetEvent::Status(s) => println!("{s}"),
                NetEvent::Encrypted(on) => self.hud.tab.heads = on,
                NetEvent::Profile { uuid } => self.entities.login = Some(uuid),
                NetEvent::Map(p) => self.entities.apply_map(p),
                NetEvent::Difficulty(d) => self.difficulty = d,
                NetEvent::ReducedDebug(on) => self.player.reduced_debug = on,
                // handleJoinGame: mundo novo sempre, jogador novo, C15 e o MC|Brand.
                NetEvent::Joined { dimension } => {
                    // handleJoinGame: um PlayerControllerMP novo.
                    self.controle.novo_controlador();
                    self.caixa.limpar();
                    self.dimension = dimension;
                    self.reset_world(dimension);
                    // WorldClient novo, Scoreboard novo (o S07 de outra dimensão passa o antigo adiante).
                    self.hud.scoreboard = crate::hud::Scoreboard { me: self.name.clone(), ..Default::default() };
                    self.board_dirty = true;
                    self.hud.on_respawn();
                    self.new_player();
                    self.download_terrain();
                    self.send_client_settings();
                    self.send(serverbound::brand("vanilla"));
                }
                // handleRespawn: só troca o mundo se a dimensão mudou (o S07 na mesma dimensão dos plugins de skin/nick
                // mantém chunks e entidades); o jogador é sempre novo, com o modo de jogo do pacote.
                NetEvent::Respawn { dimension, gamemode } => {
                    self.caixa.limpar();
                    let other = dimension != self.dimension;
                    if other {
                        self.dimension = dimension;
                        self.reset_world(dimension);
                    }
                    self.hud.on_respawn();
                    self.hud.gamemode = gamemode;
                    self.new_player();
                    if other {
                        self.download_terrain();
                    }
                }
                // handleEntityProperties no próprio jogador: base e modificadores do servidor (removeAllModifiers).
                NetEvent::SpeedAttribute { entity, base, modifiers } => {
                    if Some(entity) == self.entities.own_id {
                        let corrida = modifiers.iter().any(|m| m.0 == crate::physics::SPRINT_UUID);
                        let n = modifiers.len().min(255) as u8;
                        self.player.speed.base = base;
                        self.player.speed.modifiers = modifiers;
                        let valor = self.player.speed.value();
                        self.caixa.registrar(crate::caixa_preta::Registro::Atributo { tick: self.caixa.tick(), base, n, corrida, valor });
                    }
                }
                // handleEntityProperties no próprio jogador: o `generic.attackDamage` que o servidor mandar vale no
                // `attackTargetEntityWithCurrentItem` do cliente (com 0, o golpe não freia nem desliga a corrida).
                NetEvent::AttackDamage { entity, value } => {
                    if Some(entity) == self.entities.own_id {
                        self.player.attack_damage = value as f32;
                        self.diag_cliques.log(format!("{} {} atributo-dano | generic.attackDamage {value}", self.caixa.tick(), self.caixa.ms()));
                    }
                }
                NetEvent::Hardcore(h) => self.hud.hardcore = h,
                NetEvent::PotionEffect { entity, effect } => {
                    if Some(entity) == self.entities.own_id {
                        self.caixa.registrar(crate::caixa_preta::Registro::Efeito { tick: self.caixa.tick(), id: effect.id, amp: effect.amplifier, tirou: false });
                        self.hud.effects.add(effect);
                    }
                }
                NetEvent::RemoveEffect { entity, id } => {
                    if Some(entity) == self.entities.own_id {
                        self.caixa.registrar(crate::caixa_preta::Registro::Efeito { tick: self.caixa.tick(), id, amp: 0, tirou: true });
                        self.hud.effects.remove(id);
                    }
                }
                NetEvent::MaxHealth { entity, value } => {
                    if Some(entity) == self.entities.own_id {
                        self.hud.max_health = value;
                    }
                    self.hud.track.max_health.insert(entity, value);
                }
                NetEvent::Statistics(v) => {
                    // A descrição da dica leva a tecla do inventário (o IStatStringFormat do Minecraft.startGame).
                    let key = crate::settings::key_name(self.menu.settings.key("key.inventory"));
                    let show = self.menu.settings.show_inventory_achievement_hint;
                    if self.hud.achievements.statistics(&v, show, || crate::lang::trf("achievement.openInventory.desc", &[&key])) {
                        self.menu.settings.show_inventory_achievement_hint = false;
                        self.menu.settings.save();
                    }
                }
                NetEvent::Chunk(c) => {
                    let at = (c.x, c.z);
                    self.world.apply(c);
                    self.tiles.scan_column(&self.world, at.0, at.1);
                    self.far.column_changed(at.0, at.1);
                }
                NetEvent::Chunks(v) => {
                    for c in v {
                        let at = (c.x, c.z);
                        self.world.load(c);
                        self.tiles.scan_column(&self.world, at.0, at.1);
                        self.far.column_changed(at.0, at.1);
                    }
                }
                NetEvent::BlockChange { x, y, z, state } => {
                    self.bloco_perto((x, y, z), state, false);
                    self.set_client_block(x, y, z, state);
                }
                NetEvent::MultiBlockChange(v) => {
                    for (x, y, z, s) in v {
                        self.bloco_perto((x, y, z), s, false);
                        self.set_client_block(x, y, z, s);
                    }
                }
                // `handleUpdateSign`: a placa em edição (`setEditable(false)`) ignora o servidor.
                NetEvent::Tile(crate::tile_entities::TileEvent::Sign { pos, .. }) if self.inv.editing_sign().is_some_and(|(p, _)| p == pos) => {}
                NetEvent::Tile(t) => {
                    let mut sounds = Vec::new();
                    self.tiles.handle(t, &self.world, &mut sounds);
                    for s in sounds {
                        self.sound.play(&s.name, s.volume, s.pitch, s.pos);
                    }
                }
                NetEvent::PosLook { x, y, z, yaw, pitch, flags } => {
                    // NetHandlerPlayClient.handlePlayerPosLook: eixo absoluto zera a velocidade.
                    let antes = self.player.pos;
                    let p = &mut self.player;
                    let mut d = p.pos;
                    if flags & 1 != 0 { d.x += x } else { d.x = x; p.vel.x = 0.0 }
                    if flags & 2 != 0 { d.y += y } else { d.y = y; p.vel.y = 0.0 }
                    if flags & 4 != 0 { d.z += z } else { d.z = z; p.vel.z = 0.0 }
                    let yaw = if flags & 8 != 0 { p.yaw + yaw } else { yaw };
                    let pitch = if flags & 16 != 0 { p.pitch + pitch } else { pitch };
                    p.teleport(d, yaw, pitch);
                    // Entity.setRotation: yaw e pitch % 360 (o prevRotation fica com o valor cheio).
                    p.yaw = yaw % 360.0;
                    p.pitch = pitch % 360.0;
                    let (pos, rot, feet) = (p.pos, (p.yaw, p.pitch), p.bb.min.y);
                    self.send(serverbound::player_pos_look(pos.x, feet, pos.z, rot.0, rot.1, false));
                    self.diag_cliques.correcao(self.caixa.tick());
                    // Puxões do servidor já dentro do mundo (anticheat): a caixa-preta grava ao terceiro em 2 s, com
                    // os blocos em volta de onde o cliente estava (parede, bloco que só um dos lados tem).
                    if self.spawned {
                        self.caixa.registrar(self.blocos_em_volta(antes));
                        if let Some(arquivo) = self.caixa.correcao(antes, pos, flags) {
                            println!("caixa-preta: o servidor puxou o jogador de volta; gravado em {}", arquivo.display());
                            let aviso = crate::chat::Component::from_json(r#"{"text":"[caixa-preta] puxão do servidor gravado para análise","color":"gray"}"#);
                            self.receive_chat(aviso, 0);
                        }
                    }
                    // !doneLoadingTerrain: displayGuiScreen(null), feche o que estiver aberto.
                    if !self.spawned {
                        println!("no mundo em {:.1} {:.1} {:.1}", pos.x, pos.y, pos.z);
                        if matches!(self.menu.screen, crate::menu::Screen::Connecting(_) | crate::menu::Screen::DownloadTerrain) {
                            self.menu.screen = crate::menu::Screen::None;
                        }
                        self.inv.close_silently();
                        // Chat persistente: o chat aberto continua, com o cursor solto.
                        let chat = self.chat_swap(crate::chat_persist::Swap::TerrainReady);
                        if self.menu.screen == crate::menu::Screen::None && !chat {
                            self.set_grab(true);
                        }
                    }
                    self.spawned = true;
                }
                NetEvent::Chat { text, comp, position } => {
                    if position != 2 && !text.trim().is_empty() {
                        println!("[chat] {}", crate::hud::plain(&text));
                    }
                    if self.diag_cliques.vigiando() {
                        self.diag_cliques.chat(self.caixa.tick(), &crate::hud::plain(&text));
                    }
                    self.receive_chat(comp, position);
                }
                NetEvent::TabComplete(names) => self.hud.chat_tab_response(&mut self.ui, &names),
                NetEvent::Health { health, food, saturation } => {
                    self.caixa.registrar(crate::caixa_preta::Registro::Vida { tick: self.caixa.tick(), vida: health });
                    self.hud.set_health(health, food, saturation, self.player.has_valid_health());
                    self.player.set_health(health);
                    self.player.food_level = food as i32;
                }
                NetEvent::GameMode(m) => {
                    self.hud.gamemode = m;
                    self.player.spectator = m == 3;
                }
                NetEvent::OpenWindow { id, kind, title, size, entity } => {
                    self.server_screen_replaces_chat();
                    self.inv.open_window(id, &kind, title, size as usize, entity);
                    self.set_grab(false);
                }
                NetEvent::Container(e) => self.container_event(e),
                // handleCloseWindow -> closeScreenAndDropStack: fecha a tela aberta sem olhar o id da janela.
                NetEvent::CloseWindow(_) => {
                    let had_screen = self.inv.is_open() || self.hud.chat_open;
                    if self.inv.is_open() {
                        self.inv.close_silently();
                    }
                    let chat = self.chat_swap(crate::chat_persist::Swap::ServerClose);
                    if had_screen && self.menu.screen == crate::menu::Screen::None && !chat {
                        self.set_grab(true);
                    }
                }
                NetEvent::SetSlot { window, slot, item } => {
                    if window == 0 && slot == 36 + self.hud.selected as i16 {
                        self.diag_cliques.mao(self.caixa.tick(), item.as_ref().map(|i| (i.id, i.count)));
                        self.mao_reescrita_pelo_servidor();
                    }
                    self.inv.set_slot(window, slot, item)
                }
                NetEvent::WindowItems { window, items } => {
                    if window == 0 {
                        let mao = items.get(36 + self.hud.selected as usize).and_then(Option::as_ref);
                        self.diag_cliques.mao(self.caixa.tick(), mao.map(|i| (i.id, i.count)));
                        self.mao_reescrita_pelo_servidor();
                    }
                    self.inv.set_items(window, items)
                }
                // handleConfirmTransaction: janela 0 (inventário) ou a aberta, recusada -> C0F aceito.
                NetEvent::Transaction { window, action } => {
                    if window == 0 || window == self.inv.window_id() {
                        self.caixa.registrar(crate::caixa_preta::Registro::Transacao { tick: self.caixa.tick(), acao: action });
                        self.send(serverbound::confirm_transaction(window, action));
                    }
                }
                // handleHeldItemChange: só índices da hotbar; o sync do tick ecoa o C09 como o Java.
                NetEvent::HeldSlot(s) if s < 9 => self.hud.selected = s,
                NetEvent::HeldSlot(_) => {}
                NetEvent::Experience { bar, level } => {
                    self.hud.xp_bar = bar;
                    self.hud.xp_level = level;
                }
                // handleTitle: os tempos do pacote (0 fora do TIMES) vão junto; o CLEAR do 1.8.9 só zera os tempos;
                // o RESET mostra o título vazio pelo tempo atual e volta aos tempos padrão.
                NetEvent::Title { action, text, times } => match action {
                    0 => self.hud.display_title(Some(text), None, times.0, times.1, times.2),
                    1 => self.hud.display_title(None, Some(text), times.0, times.1, times.2),
                    2 | 3 => self.hud.display_title(None, None, times.0, times.1, times.2),
                    4 => {
                        self.hud.display_title(Some(String::new()), Some(String::new()), -1, -1, -1);
                        self.hud.title_times = (10, 70, 20);
                    }
                    _ => {}
                },
                NetEvent::TabHeader { header, footer } => {
                    self.hud.tab_header = header;
                    self.hud.tab_footer = footer;
                }
                NetEvent::Objective { name, mode, display, hearts } => {
                    // handleScoreboardObjective: addScoreObjective de um nome que já existe lança exceção e o pacote
                    // se perde; atualizar ou remover um que não existe também (getObjective nulo).
                    self.board_dirty = true;
                    let sb = &mut self.hud.scoreboard;
                    let exists = sb.objectives.contains_key(&name);
                    match mode {
                        0 | 2 if exists == (mode == 2) => {
                            if hearts {
                                sb.hearts.insert(name.clone());
                            } else {
                                sb.hearts.remove(&name);
                            }
                            sb.objectives.insert(name, display);
                        }
                        1 if exists => {
                            sb.objectives.remove(&name);
                            sb.scores.remove(&name);
                            sb.hearts.remove(&name);
                            // Scoreboard.removeObjective: sai também dos 19 espaços de exibição.
                            for slot in [&mut sb.list, &mut sb.sidebar, &mut sb.below_name].into_iter().chain(sb.team_sidebar.iter_mut()) {
                                if slot.as_ref() == Some(&name) {
                                    *slot = None;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                NetEvent::Score { player, objective, value } => {
                    self.board_dirty = true;
                    let sb = &mut self.hud.scoreboard;
                    match value {
                        // getValueFromObjective com objetivo nulo guarda o ponto fora de qualquer objetivo: nunca aparece.
                        Some(v) => {
                            if sb.objectives.contains_key(&objective) {
                                sb.scores.entry(objective).or_default().insert(player, v);
                            }
                        }
                        // Remover sem objetivo tira o jogador de todos.
                        None if objective.is_empty() => sb.scores.values_mut().for_each(|m| {
                            m.remove(&player);
                        }),
                        None => {
                            if let Some(m) = sb.scores.get_mut(&objective) {
                                m.remove(&player);
                            }
                        }
                    }
                }
                NetEvent::DisplayObjective { position, name } => {
                    // getObjective de um nome desconhecido dá nulo: o espaço fica vazio.
                    let slot = (!name.is_empty() && self.hud.scoreboard.objectives.contains_key(&name)).then_some(name);
                    match position {
                        0 => self.hud.scoreboard.list = slot,
                        1 => self.hud.scoreboard.sidebar = slot,
                        2 => self.hud.scoreboard.below_name = slot,
                        3..=18 => self.hud.scoreboard.team_sidebar[position as usize - 3] = slot,
                        _ => {}
                    }
                    self.board_dirty = true;
                }
                NetEvent::Team { name, mode, prefix, players } => {
                    // handleTeams: createTeam de um time que já existe lança exceção (o pacote inteiro se perde);
                    // os outros modos num time que não existe também não fazem nada.
                    let sb = &mut self.hud.scoreboard;
                    let exists = sb.teams.contains_key(&name);
                    match mode {
                        0 | 2 if exists == (mode == 2) => {
                            let team = sb.teams.entry(name.clone()).or_default();
                            if let Some((p, s, vis, color, friendly)) = prefix {
                                team.prefix = p;
                                team.suffix = s;
                                team.visibility = vis;
                                team.color = color;
                                team.see_friendly_invisibles = friendly & 2 != 0;
                            }
                            if mode == 0 {
                                for pl in players {
                                    sb.player_team.insert(pl, name.clone());
                                }
                            }
                        }
                        3 if exists => {
                            for pl in players {
                                sb.player_team.insert(pl, name.clone());
                            }
                        }
                        // removePlayerFromTeam: jogador em outro time (ou em nenhum) lança exceção e para o laço.
                        4 => {
                            for pl in players {
                                let team = sb.player_team.get(&pl);
                                if team.map(|t| t == &name) != Some(true) {
                                    if team.is_some() || exists {
                                        break;
                                    }
                                    continue;
                                }
                                sb.player_team.remove(&pl);
                            }
                        }
                        1 if exists => {
                            sb.teams.remove(&name);
                            sb.player_team.retain(|_, t| *t != name);
                        }
                        _ => {}
                    }
                    self.board_dirty = true;
                }
                // handleCollectItem: som do item (ou do orbe) e a entidade sai do mundo.
                NetEvent::Collect { collected, collector } => {
                    if let Some(e) = self.entities.list.get_mut(&collected).filter(|e| e.obj.pickup.is_none()) {
                        let orb = matches!(e.kind, crate::entities::Kind::Object { kind: crate::naovivas::XP_ORB, .. });
                        let mut rng = rand::thread_rng();
                        use rand::Rng;
                        let pitch = ((rng.gen::<f32>() - rng.gen::<f32>()) * 0.7 + 1.0) * 2.0;
                        self.sound.play(if orb { "random.orb" } else { "random.pop" }, 0.2, pitch, e.pos);
                        // EntityPickupFX: sai do mundo (para de andar) e voa até quem coletou por 3 ticks.
                        e.obj.pickup = Some((collector, 0));
                        e.prev = e.pos;
                    }
                }
                // World.sendBlockBreakProgress das outras entidades (RenderGlobal.damagedBlocks).
                NetEvent::BreakAnim { entity, pos, stage } => {
                    if (0..10).contains(&stage) {
                        self.break_anims.insert(entity, (pos, stage as u8, self.hud.ticks));
                    } else {
                        self.break_anims.remove(&entity);
                    }
                }
                NetEvent::ArrowHit => {
                    let at = self.eye();
                    self.sound.play("random.successful_hit", 0.18, 0.45, at);
                }
                NetEvent::Abilities { flags, fly_speed, walk_speed } => {
                    self.player.invulnerable = flags & 1 != 0;
                    self.player.flying = flags & 2 != 0;
                    self.player.allow_flying = flags & 4 != 0;
                    self.player.creative = flags & 8 != 0;
                    self.player.fly_speed = fly_speed;
                    self.player.walk_speed = walk_speed;
                }
                NetEvent::Time { time, age } => {
                    self.entities.world_age = age;
                    self.time_of_day = time;
                    self.atmos.set_time(time);
                }
                NetEvent::Weather { reason, value } => self.atmos.game_state(reason, value),
                // `handleAnimation` tipo 2: `wakeUpPlayer` (o `GuiSleepMP` fecha no próximo tick).
                NetEvent::Entity(crate::entity_net::EntityPacket::Animation { id, kind: 2 }) if Some(id) == self.entities.own_id => {
                    self.player.wake_up(&self.world, &self.table)
                }
                NetEvent::Entity(crate::entity_net::EntityPacket::Animation { id, kind }) if kind == 4 || kind == 5 => {
                    self.particles.setting = self.menu.settings.particles;
                    penv!(self, env, { self.particles.emit_at_entity(&env, id, if kind == 4 { 9 } else { 10 }) });
                }
                NetEvent::Particles(p) => {
                    self.particles.setting = self.menu.settings.particles;
                    self.particles.prepare_item_sprite(&mut self.jar, &p);
                    penv!(self, env, { self.particles.handle_particles(&env, &p) });
                }
                NetEvent::Effect { kind, pos, data } => {
                    self.particles.setting = self.menu.settings.particles;
                    penv!(self, env, { self.particles.effect(&env, kind, pos, data) });
                }
                NetEvent::Explosion(e) => {
                    let parcial = (self.tick_acc / TICK).min(1.0);
                    self.explosao_recebida(&e, parcial);
                    self.diag_cliques.explosao(self.caixa.tick(), e.pos);
                    self.player.vel += DVec3::new(e.push[0] as f64, e.push[1] as f64, e.push[2] as f64);
                    self.caixa.registrar(crate::caixa_preta::Registro::Explosao { tick: self.caixa.tick(), empurra: e.push });
                }
                NetEvent::SpawnPos { x, z } => {
                    self.spawn_pos = (x, z);
                    // Opção "Distância LOD": uma pasta por servidor, dimensão e ponto de spawn (os mundos atrás de
                    // um proxy usam o mesmo endereço e a mesma dimensão; o 1.8 não manda o nome do mundo).
                    if !self.server.is_empty() {
                        let dir = crate::far::world_dir(&crate::setup::data_dir(), &self.server, self.dimension, (x, z));
                        self.far.set_world(Some(dir), self.renderer.as_mut());
                    }
                }
                NetEvent::WorldBorder(p) => self.border.apply(&p),
                // handleCamera: só troca se a entidade existe; o próprio id volta ao jogador.
                NetEvent::Camera(id) => {
                    if Some(id) == self.entities.own_id {
                        self.view_entity = None;
                    } else if self.entities.list.contains_key(&id) {
                        self.view_entity = Some(id);
                    }
                }
                // RenderGlobal.broadcastSound: a 2 blocos do jogador, na direção da fonte.
                NetEvent::GlobalSound { kind, pos } => {
                    let me = self.player.pos;
                    let d = DVec3::new(pos.0 as f64, pos.1 as f64, pos.2 as f64) - me;
                    let len = d.length();
                    let at = if len > 0.0 { me + d / len * 2.0 } else { me };
                    if kind == 1013 {
                        self.sound.play("mob.wither.spawn", 1.0, 1.0, at);
                    } else {
                        self.sound.play("mob.enderdragon.end", 5.0, 1.0, at);
                    }
                }
                NetEvent::Entity(e) => {
                    // Vigia da fireball: a entidade que o servidor criou (ou tirou) depois do clique.
                    match &e {
                        crate::entity_net::EntityPacket::SpawnObject { id, kind, x, y, z, data, .. } => {
                            let pos = DVec3::new(*x as f64, *y as f64, *z as f64) / 32.0;
                            self.diag_cliques.entidade_nova(self.caixa.tick(), *id, *kind, *data, pos, self.entities.own_id, self.player.pos);
                        }
                        crate::entity_net::EntityPacket::Destroy(ids) => self.diag_cliques.removidas(self.caixa.tick(), ids),
                        _ => {}
                    }
                    if let crate::entity_net::EntityPacket::Velocity { id, vx, vy, vz } = e {
                        if Some(id) == self.entities.own_id {
                            let vel = DVec3::new(vx as f64, vy as f64, vz as f64) / 8000.0;
                            self.caixa.registrar(crate::caixa_preta::Registro::Knockback { tick: self.caixa.tick(), ms: self.caixa.ms(), vel });
                        }
                    }
                    // handleEntityMetadata no próprio jogador: o DataWatcher troca a flag de corrida (bit 3) sem
                    // mexer no modificador de velocidade (que vem pelo S20); o eco do servidor pode religar a corrida.
                    if let crate::entity_net::EntityPacket::Metadata { id, meta } = &e {
                        if Some(*id) == self.entities.own_id {
                            if let Some((_, crate::entity_net::MetaValue::Byte(b))) = meta.iter().find(|(k, _)| *k == 0) {
                                self.caixa.registrar(crate::caixa_preta::Registro::Flags { tick: self.caixa.tick(), flags: *b as u8 });
                                self.player.sprinting = b & 8 != 0;
                            }
                        }
                    }
                    self.hud.entity_packet(&e, self.entities.own_id);
                    // EntityLivingBase.handleStatusUpdate(2): o cliente toca o som de dano da própria entidade (além do
                    // que o servidor mandar), com o tom (rand - rand) * 0.2 + 1.
                    if let crate::entity_net::EntityPacket::Status { id, status: 2 } = &e {
                        let own = Some(*id) == self.entities.own_id;
                        let hurt = if own { Some(("game.player.hurt".to_string(), 1.0, self.player.pos)) } else { self.entities.list.get(id).and_then(|en| crate::entities::hurt_sound(en).map(|(n, v)| (n, v, en.pos))) };
                        if let Some((name, vol, at)) = hurt {
                            let pitch = (rand::random::<f32>() - rand::random::<f32>()) * 0.2 + 1.0;
                            self.sound.play(&name, vol, pitch, at);
                        }
                    }
                    // handleAnimation 2 em outro jogador: wakeUpPlayer (levanta da cama).
                    if let crate::entity_net::EntityPacket::Animation { id, kind: 2 } = e {
                        self.entities.wake(id, &self.world, &self.table);
                    }
                    let mut candidatos = self.buraco_candidatos(&e);
                    // Abate seu (morte ou sumiço de quem você acertou): antes do handle, que tira quem sumiu da lista.
                    let olho = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
                    self.abate_fx.pacote(&self.abate, &mut self.entities, &e, self.hud.ticks, olho);
                    // Uma morte, um efeito: quem a animação de abate pegou não vira buraco negro também.
                    for c in &mut candidatos {
                        if c.is_some_and(|(id, ..)| self.entities.abate_palco.envolve(id)) {
                            *c = None;
                        }
                    }
                    self.entities.handle(e, &mut self.player);
                    self.buraco_abates(candidatos, (self.tick_acc / TICK).min(1.0));
                    // handleStatusUpdate(9) -> onItemUseFinish: a comida/poção some da mão na hora, antes do S2F.
                    if std::mem::take(&mut self.player.item_finished) {
                        self.finish_item_use();
                    }
                }
                NetEvent::Sound(s) => {
                    self.diag_cliques.som(self.caixa.tick(), &s.name);
                    self.sound.play(&s.name, s.volume, s.pitch, s.pos)
                }
                NetEvent::ResourcePack { url, hash } => self.on_resource_pack(url, hash),
                NetEvent::Disconnected(r) => return Some(r),
                NetEvent::Bruto { id, chegou, corpo, tam } => {
                    let ms = self.caixa.ms_de(chegou);
                    self.caixa.recebido(id, ms, corpo, tam);
                }
            }
        }
        for (cx, cz) in self.world.removed.drain(..) {
            self.tiles.unload_column(cx, cz);
            self.vis.retain(|k, _| (k.0, k.2) != (cx, cz));
            if let Some(r) = &mut self.renderer {
                r.remove_column(cx, cz);
            }
        }
        None
    }

    /// `TextureMap.updateAnimations`: um passo das texturas animadas, no ritmo dos ticks do jogo.
    fn tick_animations(&mut self) {
        // OptiFine `TextureMap.isTerrainAnimationActive`: água, lava, fogo e portal pela própria opção, o relógio e a
        // bússola sempre, o resto pelo Terreno animado. Desligada, a textura para no quadro atual.
        let v = &self.visuals;
        let tile = |n: &str| self.table.textures.iter().position(|t| t == n).map(|i| i as u16);
        let named = [
            (tile("water_still"), v.anim_water),
            (tile("water_flow"), v.anim_water),
            (tile("lava_still"), v.anim_lava),
            (tile("lava_flow"), v.anim_lava),
            (tile("fire_layer_0"), v.anim_fire),
            (tile("fire_layer_1"), v.anim_fire),
            (tile("portal"), v.anim_portal),
            (tile("clock"), true),
            (tile("compass"), true),
        ];
        let terrain = v.anim_terrain;
        if let Some(r) = &mut self.renderer {
            self.anim.tick_blocks(|tile, levels| {
                if named.iter().find(|(t, _)| *t == Some(tile)).map_or(terrain, |(_, on)| *on) {
                    r.write_atlas_tile(tile, levels);
                }
            });
        }
        // Math.random() só é usado fora da superfície (nether e end).
        let random = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.5, |d| (d.subsec_nanos() % 1_000_000) as f64 / 1_000_000.0);
        let surface = self.world.has_sky;
        let compass_world = self.spawned.then(|| CompassWorld { spawn: self.spawn_pos, x: self.player.pos.x, z: self.player.pos.z, yaw: self.player.yaw as f64, surface });
        let celestial = self.spawned.then(|| celestial_angle(self.time_of_day.abs()));
        let mut live: Vec<(i16, Vec<u8>)> = Vec::new();
        if let Some(c) = &mut self.anim.compass {
            if let Some(f) = c.update(compass_world, random) {
                live.push((345, c.frame_rgba(f).to_vec()));
            }
        }
        if let Some(c) = &mut self.anim.clock {
            if let Some(f) = c.update(celestial, surface, random) {
                live.push((347, c.frame_rgba(f).to_vec()));
            }
        }
        for (id, rgba) in live {
            let side = ((rgba.len() / 4) as f64).sqrt() as u32;
            let Some(frame) = image::RgbaImage::from_raw(side, side, rgba) else { continue };
            // O ícone ocupa ITEM_PX lógicos no atlas da GUI: o quadro cobre a vaga inteira.
            let px = mc_render::ui::ITEM_PX;
            let icon = if side == px { frame.clone() } else { image::imageops::resize(&frame, px, px, image::imageops::FilterType::Nearest) };
            for s in self.icons.slots_of(id) {
                let (x, y) = icon_origin(s);
                if let Some(r) = &mut self.renderer {
                    r.write_ui(x, y, px, px, icon.as_raw());
                }
            }
            let img = icon;
            if let Some(r) = &mut self.renderer {
                self.items.set_live(id, frame, r);
            }
            self.icons.live.insert(id, img);
        }
    }

    /// `InventoryPlayer.getTotalArmorValue`: soma `damageReduceAmount` do capacete às botas.
    fn armor_value(&self) -> i32 {
        (5..=8)
            .filter_map(|i| self.inv.player.get(i).and_then(Option::as_ref))
            .filter_map(|s| crate::gen_hud::ARMOR.iter().find(|a| a.0 == s.id))
            .map(|a| a.2)
            .sum()
    }

    /// `Entity.doBlockCollisions` sobre `BlockPortal`: o corpo (reduzido de 0,001) toca um bloco de portal (id 90).
    fn touching_portal(&self) -> bool {
        let b = &self.player.bb;
        let (x0, x1) = (crate::mth::floor(b.min.x + 0.001), crate::mth::floor(b.max.x - 0.001));
        let (y0, y1) = (crate::mth::floor(b.min.y + 0.001), crate::mth::floor(b.max.y - 0.001));
        let (z0, z1) = (crate::mth::floor(b.min.z + 0.001), crate::mth::floor(b.max.z - 0.001));
        self.player.riding.is_none() && (x0..=x1).any(|x| (y0..=y1).any(|y| (z0..=z1).any(|z| self.world.block(x, y, z) >> 4 == 90)))
    }

    /// `setDimensionAndSpawnPlayer`/`handleRespawn`: `EntityPlayerSP` novo; a tela de morte fecha.
    /// `Minecraft.setDimensionAndSpawnPlayer`: um `EntityPlayerSP` novo (sem corrida/agachar no servidor, sem
    /// movimento, sem item em uso, sem montaria) com as capacidades do modo de jogo (`setPlayerCapabilities`).
    fn new_player(&mut self) {
        let reduced = self.player.reduced_debug;
        self.player = Player::default();
        self.entities.forget_own_rider();
        self.camera.reset_eye();
        self.player.reduced_debug = reduced;
        let gm = self.hud.gamemode;
        self.player.spectator = gm == 3;
        self.player.creative = gm == 1;
        self.player.allow_flying = gm == 1 || gm == 3;
        self.player.invulnerable = gm == 1 || gm == 3;
        self.player.flying = gm == 3;
        self.use_slot = None;
        // InventoryPlayer novo: currentItem 0 até o S09 do servidor.
        self.hud.selected = 0;
        // O EntityPlayerSP novo traz um inventoryContainer novo: o transactionID da janela 0 volta a 0.
        self.inv.pc.tx = 0;
        self.player.reset_health();
        self.menu.dead = false;
        if matches!(self.menu.screen, crate::menu::Screen::GameOver | crate::menu::Screen::GameOverConfirm) {
            self.menu.screen = crate::menu::Screen::None;
            self.set_grab(true);
        }
    }

    /// `Minecraft.runTick`: sem tela aberta e com o jogador morto, `displayGuiScreen(null)` abre o `GuiGameOver`.
    fn tick_screens(&mut self) {
        self.menu.dead = self.spawned && self.player.has_valid_health() && self.player.health <= 0.0;
        self.menu.hardcore = self.hud.hardcore;
        self.menu.score = self.hud.track.score;
        self.menu.tick();
        // GuiDownloadTerrain.updateScreen: C00PacketKeepAlive (chave 0) a cada 20 ticks.
        if self.menu.screen == crate::menu::Screen::DownloadTerrain {
            self.terrain_ticks += 1;
            if self.terrain_ticks % 20 == 0 {
                self.send(serverbound::keep_alive(0));
            }
        }
        // GuiContainer.updateScreen: morto com container aberto, closeScreen (C0D) e o GameOver abre em seguida.
        if self.menu.dead && self.inv.is_open() {
            if let Some(p) = self.inv.close() {
                self.send(p);
            }
        }
        if crate::chat_persist::game_over_due(self.menu.screen == crate::menu::Screen::None, self.inv.is_open(), self.hud.chat_open, self.menu.dead) {
            self.menu.in_game = true;
            self.menu.show(crate::menu::Screen::GameOver);
            self.set_grab(false);
        }
    }

    /// S27, a parte do mundo: as partículas (as vanilla e/ou o mod Explosões, só visuais) e os blocos atingidos, que
    /// somem no cliente como no `Explosion.doExplosionB`. O efeito lê os blocos antes de eles sumirem (detritos).
    /// `parcial`: a fração do tick em que o pacote chegou.
    fn explosao_recebida(&mut self, e: &crate::particles::ExplosionPacket, parcial: f64) {
        self.particles.setting = self.menu.settings.particles;
        if self.explosao.vanilla(e.strength) {
            penv!(self, env, { self.particles.explosion(&env, e) });
        }
        if self.explosao.aplica(e.strength) {
            let (tick, fps) = (self.hud.ticks, self.fps);
            penv!(self, env, { self.explosao_fx.disparar(&env, &self.explosao, e, tick, parcial, fps) });
        }
        for &(x, y, z) in &e.blocks {
            self.bloco_perto((x, y, z), 0, false);
            self.set_client_block(x, y, z, 0);
        }
    }

    /// Mod Buraco negro, antes de um pacote de entidade: quem nele pode morrer pelas suas mãos (vivo, com um golpe
    /// seu recente), com os pés e o tamanho de agora (o S13 tira a entidade da lista). Até 4 por pacote.
    fn buraco_candidatos(&self, e: &crate::entity_net::EntityPacket) -> [Option<(i32, DVec3, f64, f64)>; 4] {
        use crate::entities::Kind;
        use crate::entity_net::EntityPacket as P;
        let mut out = [None; 4];
        if !self.buraco.ligado {
            return out;
        }
        let tick = self.hud.ticks;
        let ids: &[i32] = match e {
            P::Status { id, status: 3 } | P::Metadata { id, .. } => std::slice::from_ref(id),
            P::Destroy(ids) => ids,
            _ => return out,
        };
        let mut n = 0;
        for &id in ids {
            if n == out.len() {
                break;
            }
            if Some(id) == self.entities.own_id || self.buraco_fx.golpes.ha(id, tick).is_none() {
                continue;
            }
            let Some(en) = self.entities.list.get(&id) else { continue };
            let tipo = matches!(en.kind, Kind::Player { .. }) || (self.buraco.mobs && matches!(en.kind, Kind::Mob(_)));
            if tipo && en.alive() {
                let (w, h) = en.size();
                out[n] = Some((id, en.pos, w as f64, h as f64));
                n += 1;
            }
        }
        out
    }

    /// Depois do pacote: quem morreu (vida zerada, status 3) ou saiu do mundo logo depois do seu golpe vira buraco.
    fn buraco_abates(&mut self, candidatos: [Option<(i32, DVec3, f64, f64)>; 4], parcial: f64) {
        let tick = self.hud.ticks;
        for (id, pes, w, h) in candidatos.into_iter().flatten() {
            let sumiu = match self.entities.list.get(&id) {
                None => true,
                Some(e) if !e.alive() => false,
                Some(_) => continue,
            };
            if self.buraco_fx.golpes.abate(id, tick, sumiu) {
                self.buraco_fx.disparar(&self.buraco, id, pes, w, h, tick, parcial);
            }
        }
        self.entities.sumidos = self.buraco_fx.sumidos();
        self.entities.engolindo = self.buraco_fx.engolindo();
    }

    /// Por tick: o buraco atrás de blocos apaga a distorção (um raio do olho ao centro) e o corpo de quem renasceu
    /// ou saiu do mundo volta a ser desenhado.
    fn buraco_tick(&mut self) {
        let list = &self.entities.list;
        self.buraco_fx.esquecer(|id| list.get(&id).is_none_or(|e| e.alive()));
        self.entities.sumidos = self.buraco_fx.sumidos();
        self.entities.engolindo = self.buraco_fx.engolindo();
        if !self.buraco_fx.ativo() {
            return;
        }
        let olho = self.buraco_olho;
        let (w, t) = (&self.world, &self.table);
        self.buraco_fx.tick(self.hud.ticks, olho, |a, b| crate::interact::tracar(w, t, a, b).acerto.is_none());
    }

    /// `MINE_RS_TEST_BURACO`: o abate de teste deste tick (ver `TestOpts::buraco`).
    fn buraco_de_teste(&mut self) {
        let Some(t) = &self.test else { return };
        let tick = self.hud.ticks;
        let Some(at) = t.buraco else { return };
        let repete = t.buraco_cada.is_some_and(|n| tick > at && (tick - at) % n == 0);
        if tick != at && !repete {
            return;
        }
        let pos_teste = t.buraco_pos;
        // O jogador do mundo de teste mais perto, vivo: o golpe e a morte pelo caminho da rede.
        let alvo = (!repete)
            .then(|| {
                self.entities
                    .list
                    .values()
                    .filter(|e| matches!(e.kind, crate::entities::Kind::Player { .. }) && e.alive() && Some(e.id) != self.entities.own_id)
                    .min_by(|a, b| (a.pos - self.player.pos).length_squared().total_cmp(&(b.pos - self.player.pos).length_squared()))
                    .map(|e| e.id)
            })
            .flatten();
        if let Some(id) = alvo {
            self.buraco_fx.golpes.golpe(id, tick);
            let e = crate::entity_net::EntityPacket::Status { id, status: 3 };
            let candidatos = self.buraco_candidatos(&e);
            self.entities.handle(e, &mut self.player);
            self.buraco_abates(candidatos, 0.0);
            return;
        }
        let pes = pos_teste.unwrap_or_else(|| {
            let f = crate::aura::frente_do_yaw(self.player.yaw);
            self.player.pos + DVec3::new(f[0], 0.0, f[1]) * 6.0
        });
        self.buraco_fx.disparar(&self.buraco, crate::buraco_negro::NINGUEM, pes, 0.6, 1.8, tick, 0.0);
    }

    /// `MINE_RS_TEST_EXPLOSAO`: o S27 de teste deste tick, como se viesse do servidor (com os blocos sólidos em volta
    /// do centro, até o raio de uma explosão vanilla pequena, para a cratera e os detritos).
    fn explosao_de_teste(&mut self) {
        let Some(t) = &self.test else { return };
        let tick = self.hud.ticks;
        let forca = t.explosoes.iter().find(|(at, _)| *at == tick).map(|e| e.1).or_else(|| {
            let (at, f) = *t.explosoes.first()?;
            t.explosao_cada.filter(|&n| tick > at && (tick - at) % n == 0).map(|_| f)
        });
        let Some(forca) = forca else { return };
        let pos = t.explosao_pos.unwrap_or_else(|| {
            let f = crate::aura::frente_do_yaw(self.player.yaw);
            self.player.pos + DVec3::new(f[0], 0.0, f[1]) * 7.0
        });
        let r = if forca >= crate::explosao::FORCA_TNT { 2 } else { 1 };
        let (cx, cy, cz) = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z.floor() as i32);
        let mut blocks = Vec::new();
        for dx in -r..=r {
            for dy in -r..=r {
                for dz in -r..=r {
                    if dx * dx + dy * dy + dz * dz <= r * r && self.world.block(cx + dx, cy + dy, cz + dz) >> 4 != 0 {
                        blocks.push((cx + dx, cy + dy, cz + dz));
                    }
                }
            }
        }
        // O teste dispara dentro do tick: o efeito começa no tick inteiro (a foto congelada nele é o instante 0).
        self.explosao_recebida(&crate::particles::ExplosionPacket { pos, strength: forca, blocks, push: [0.0; 3] }, 1.0);
    }

    fn tick(&mut self) {
        self.tick_screens();
        self.tick_sleep();
        let in_portal = self.touching_portal();
        let held = self.held().map(|s| {
            let name = match s.display_name() {
                Some(n) => format!("§o{n}"),
                None => self.lang.stack_name(&s).unwrap_or_default(),
            };
            (s, name)
        });
        self.hud.held_item_tooltips = self.menu.settings.held_item_tooltips;
        if self.hud.tick(in_portal, held) {
            self.sound.play_ui("portal.trigger", 0.25, 0.8 + (self.hud.ticks % 40) as f32 / 100.0);
        }
        self.hud.armor = self.armor_value();
        self.tick_animations();
        // Minecraft.runTick: o lastLightningBolt cai antes do updateEntities, onde um raio aceso o põe em 2.
        if self.atmos.world.lightning > 0 {
            self.atmos.world.lightning -= 1;
        }
        let mut sounds = Vec::new();
        // World.getClosestPlayer ignora espectadores.
        let ents = &self.entities;
        let mut players: Vec<DVec3> = ents
            .list
            .values()
            .filter(|e| matches!(&e.kind, crate::entities::Kind::Player { uuid, .. } if ents.players.get(uuid).is_none_or(|p| p.gamemode != 3)))
            .map(|e| e.pos)
            .collect();
        if !self.player.spectator {
            players.push(self.player.pos);
        }
        self.tiles.tick(&self.world, &players, &mut sounds);
        for s in sounds {
            self.sound.play(&s.name, s.volume, s.pitch, s.pos);
        }
        if crate::test_world::demo_particulas() && self.hud.ticks % 100 == 20 {
            self.demo_particles_burst();
        }
        self.tick_particles();
        if self.time_of_day >= 0 {
            self.time_of_day += 1;
        }
        self.atmos.set_time(self.time_of_day);
        self.lz_fixed_time();
        {
            let p = &self.player;
            self.atmos.tick(&self.world, [p.pos.x, p.pos.y, p.pos.z], self.menu.settings.render_distance);
        }
        // EntityRenderer.updateRenderer -> addRainParticles: gotas, fumaça e som da chuva.
        let feet = [self.player.pos.x, self.player.pos.y, self.player.pos.z];
        // OptiFine `ofRainSplash:false`: o `addRainParticles` inteiro fica de fora (gotas, fumaça e som).
        let rain = if self.visuals.rain_splash { self.atmos.rain_fx(&self.world, &self.table, feet, self.menu.settings.fancy_graphics, self.menu.settings.particles) } else { Vec::new() };
        if !rain.is_empty() {
            self.particles.setting = self.menu.settings.particles;
            penv!(self, env, {
                for fx in &rain {
                    match *fx {
                        crate::rain::RainFx::Particle { id, pos } => {
                            self.particles.spawn(&env, id, false, glam::DVec3::from_array(pos), glam::DVec3::ZERO, &[]);
                        }
                        crate::rain::RainFx::Sound { volume, pitch, pos } => {
                            self.sound.play(crate::rain::RAIN_SOUND, volume, pitch, glam::DVec3::from_array(pos));
                        }
                    }
                }
            });
        }
        if !self.spawned {
            return;
        }
        if self.test.as_ref().is_some_and(|t| t.morte_em == Some(self.hud.ticks)) {
            // Como um S06 com vida 0: a HUD (corações vazios) e o jogador.
            let (food, valid) = (self.player.food_level, self.player.has_valid_health());
            self.hud.set_health(0.0, food, 0.0, valid);
            self.player.set_health(0.0);
        }
        // KeyBinding.isKeyDown: com chat/inventário aberto as teclas ficam soltas.
        let mut keys = if let Some(t) = &self.test {
            t.keys_em(self.hud.ticks)
        } else if self.grabbed && !self.hud.chat_open {
            // Teclas das keybinds do options.txt (GameSettings.isKeyDown).
            let k = |desc: &str| self.bind_down(desc);
            Keys {
                forward: k("key.forward"),
                back: k("key.back"),
                left: k("key.left"),
                right: k("key.right"),
                jump: k("key.jump"),
                // Toggle Sneak do LzTweaks segura a tecla de agachar enquanto não há tela aberta.
                sneak: k("key.sneak") || self.lz.sneak,
                // O Toggle Sprint vale como a tecla segurada: depois de um golpe correndo, o `onLivingUpdate` do mesmo tick
                // religa a corrida e nenhum C0B sai, igual a segurar a tecla. Religar no fim do tick (como o `ClientHud.tick`
                // do LzTweaks em Java) mandava um "parar" a cada golpe; o golpe seguinte freava 0,6 com o servidor contando
                // o jogador parado e, junto de um KB, o Mush puxava (11 puxões em 14 casos na sessão de 07/12 à noite).
                sprint: k("key.sprint") || self.lz_feat.sprint,
            }
        } else {
            Keys::default()
        };
        // Controles de toque: o analógico e os botões valem como as teclas de andar, pular, agachar e correr.
        if self.toque.ativo && self.grabbed && !self.hud.chat_open {
            let d = self.toque.direcoes;
            keys.forward |= d.frente;
            keys.back |= d.tras;
            keys.left |= d.esquerda;
            keys.right |= d.direita;
            keys.jump |= self.toque.pulando;
            keys.sneak |= self.toque.agachado;
            keys.sprint |= self.toque.correndo || d.correr;
        }
        // Minecraft.runTick: soltar o botão direito encerra o uso do item (C07 RELEASE_USE_ITEM).
        // MINE_RS_TEST_CONQUISTA: no tick 40, com a janela já na tela (o aviso dura 3 s).
        if self.test.is_some() && self.hud.ticks == 40 {
            use crate::test_world::env;
            if let Some(v) = env("CONQUISTA") {
                let key = crate::settings::key_name(self.menu.settings.key("key.inventory"));
                let hint = || crate::lang::trf("achievement.openInventory.desc", &[&key]);
                let first: Vec<(String, i32)> = vec![("stat.leaveGame".into(), 1)];
                self.hud.achievements.statistics(&first, v == "dica", hint);
                if v != "dica" {
                    self.hud.achievements.statistics(&[(v, 1)], false, hint);
                }
            }
        }
        if let Some(t) = &self.test {
            let (swing, use_item) = (t.swing, t.use_item);
            if swing && self.hud.ticks % 10 == 0 {
                self.player.swing_item();
            }
            // Sem servidor: o fim do uso (status 9) é simulado quando a contagem acaba.
            if self.player.item_use.is_some_and(|u| u.count <= 0) {
                self.player.item_use = None;
            }
            if use_item && !self.player.is_using_item() {
                if let Some(h) = self.held() {
                    self.start_item_use(&h);
                }
            }
            self.tick_test_hook();
        }
        // O mundo de teste que simula o uso do item não tem teclas: o controle soltaria o uso a cada tick.
        if !self.test.as_ref().is_some_and(|t| t.use_item) {
            self.tick_cliques();
        }
        // mod_animacoes, relido a cada tick (o jogador é recriado no respawn): a única fonte é o `self.lz`.
        let anim = self.lz.anim;
        self.camera.legacy_sneak = anim.agachar_1_7;
        self.entities.legado = crate::models::Legado { agachar: anim.agachar_1_7, itens: anim.itens_1_7 };
        self.player.sneak_bobbing = anim.balanco_agachado;
        self.first_person.velho = crate::first_person::Velho17 { blockhit: anim.blockhit, itens: anim.itens_1_7, arco: anim.arco_1_7 };
        self.controle.soco_usando = anim.soco_usando;
        self.hud.vida_sem_piscar = anim.vida_sem_piscar;
        // EntityRenderer.updateRenderer roda antes do updateEntities.
        self.camera.tick(&self.player);
        let zoom_down = self.zoom_down();
        self.lz.zoom_tick(zoom_down);
        self.camera.portal = (self.hud.portal.prev, self.hud.portal.time);
        self.camera.confusion = self.hud.effects.has(crate::potion::CONFUSION);
        let held = self.held();
        self.first_person.update_equipped(held.as_ref(), self.hud.selected, self.lz.anim.equip_1_7);
        self.player.mount = self.player.riding.and_then(|id| self.entities.mount_point(id));
        // Os efeitos do próprio jogador (S1D/S1E) valem para a física: pulo, cegueira, braço.
        let amp = |id| self.hud.effects.get(id).map(|e| e.amplifier);
        self.player.jump_boost = amp(8);
        self.player.haste = amp(3);
        self.player.depth_strider = [self.inv.hotbar(self.hud.selected), self.inv.player.get(5).and_then(Option::as_ref), self.inv.player.get(6).and_then(Option::as_ref), self.inv.player.get(7).and_then(Option::as_ref), self.inv.player.get(8).and_then(Option::as_ref)]
            .iter()
            .flatten()
            .map(|s| s.enchantment_level(8))
            .max()
            .unwrap_or(0);
        self.player.mining_fatigue = amp(4);
        self.player.blindness = self.hud.effects.has(crate::potion::BLINDNESS);
        self.clear_changed_item_use();
        self.player.world_border = Some(self.border.bounds());
        // MushOverlay.tick e o nick real acima da cabeça (Nametags.realName).
        if let Some(mut m) = self.mush.take() {
            let sc = self.mush_scene();
            m.tick(&sc);
            let on_mush = sc.on_mush;
            drop(sc);
            let mut real = HashMap::new();
            if m.cfg.real_above && on_mush {
                for (u, p) in &self.entities.players {
                    let tex = p.properties.iter().find(|pp| pp.name == "textures").map(|pp| (pp.value.as_str(), pp.signature.as_deref()));
                    let display = p.display_name.as_deref().map(crate::chat::to_plain);
                    if let Some(r) = m.real_name(on_mush, &p.name, u.0, display.as_deref(), tex) {
                        real.insert(p.name.clone(), r);
                    }
                }
            }
            self.entities.real_names = real;
            self.mush = Some(m);
        }
        self.conferir_busca_mush();
        // Caixa-preta: o estado logo antes do movimento (depois do kb e dos golpes deste tick).
        let tick = self.caixa.novo_tick();
        self.diag_cliques.tick(tick);
        // Resumo da sessão a cada minuto de jogo: a prova de que houve luta (KB e golpes correndo) mesmo sem puxão.
        if tick % RESUMO_TICKS == 0 {
            self.diag_cliques.log(format!("{tick} {} resumo | {} dano-de-ataque {}", self.caixa.ms(), self.caixa.resumo(), self.player.attack_damage));
        }
        let (vel_antes, corre_antes) = (self.player.vel, self.player.sprinting);
        let out = self.player.tick(&self.world, &self.table, &keys);
        {
            use crate::physics::MovePacket;
            let p = &self.player;
            let pacote = match out.movement {
                Some(MovePacket::Ground) => 3,
                Some(MovePacket::Pos) => 4,
                Some(MovePacket::Look) => 5,
                Some(MovePacket::PosLook) => 6,
                None => 0,
            };
            let t = crate::caixa_preta::TickInfo {
                vel_antes,
                corre_antes,
                tecla_corrida: keys.sprint,
                pos: p.pos,
                vel: p.vel,
                chao: p.on_ground,
                corre: p.sprinting,
                agacha: p.is_sneaking(),
                yaw: p.yaw,
                pitch: p.pitch,
                frente: p.input.forward,
                lado: p.input.strafe,
                pulo: keys.jump,
                usando: p.is_using_item(),
                velocidade: p.speed.value(),
                parede: p.collided_h,
                pacote,
            };
            self.caixa.registrar(crate::caixa_preta::Registro::Tick { tick, quadro: self.caixa.quadro(), ms: self.caixa.ms(), t });
        }
        self.tick_rota();
        self.lz_tick_features();
        if let Some(msg) = self.lz.autogg_tick(Instant::now()) {
            self.send(serverbound::chat(&msg));
        }
        // World.updateEntities: as outras entidades andam depois do jogador (e depois da mira e dos cliques do
        // runTick, que usam as posições do fim do tick anterior).
        self.entities.tick_in(&self.world);
        {
            let (world, table) = (&self.world, &self.table);
            let solido = |x: i32, y: i32, z: i32| table.material_blocks_movement(world.block(x, y, z));
            self.abate_fx.tick(&mut self.entities.abate_palco, self.hud.ticks, &solido);
            self.entities.abate_soltar();
        }
        if !self.entities.died.is_empty() {
            self.particles.setting = self.menu.settings.particles;
            let died = std::mem::take(&mut self.entities.died);
            penv!(self, env, {
                for &(id, pos, w, h) in &died {
                    // Quem virou buraco negro ou animação de abate não solta o "puf": o corpo agora é o efeito.
                    if !self.entities.sumidos.contains(&Some(id)) && !self.entities.abate_palco.envolve(id) {
                        self.particles.death_poof(&env, pos, w, h);
                    }
                }
            });
            // World.updateEntities: o próprio jogador desmonta do veículo que morreu.
            if died.iter().any(|d| Some(d.0) == self.player.riding) {
                self.player.riding = None;
            }
            self.entities.died = died;
        }
        // Caixa-preta: onde o servidor diz que o último alvo está (o KB que ele levou).
        if let Some(e) = self.caixa.alvo_recente().and_then(|id| self.entities.list.get(&id)) {
            self.caixa.registrar(crate::caixa_preta::Registro::Alvo { tick, id: e.id, pos: e.server });
        }
        for e in self.entities.list.values_mut() {
            if let Some((thunder, explode)) = e.obj.thunder.take() {
                self.sound.play("ambient.weather.thunder", 10000.0, thunder, e.pos);
                self.sound.play("random.explode", 2.0, explode, e.pos);
            }
            if e.obj.flash && matches!(e.kind, crate::entities::Kind::Object { kind: crate::naovivas::LIGHTNING, .. }) {
                self.atmos.world.lightning = 2;
            }
        }
        self.entities.tick_players();
        self.entities.tick_guardians();
        self.entities.tick_wither_heads((self.player.pos, self.player.eye_height()));
        // WorldClient.tick: setTotalWorldTime(+1).
        self.entities.world_age += 1;
        let own = self.entities.own_id.filter(|_| !self.player.spectator).map(|id| (id, self.player.bb));
        self.entities.tick_objects(&self.world, &self.table, own);
        if out.abilities {
            self.send_abilities();
        }
        let own = self.entities.own_id.unwrap_or(0);
        let riding_horse = self.player.riding.is_some_and(|id| self.hud.track.is_horse_saddled(id));
        if let Some(power) = self.hud.horse_jump.tick(riding_horse, keys.jump) {
            self.send(serverbound::entity_action(own, 5, power));
        }
        for a in &out.actions {
            self.send(serverbound::entity_action(own, *a as i32, 0));
        }
        let p = &self.player;
        let (x, y, z, g) = (p.pos.x, p.bb.min.y, p.pos.z, p.on_ground);
        match out.movement {
            Some(MovePacket::PosLook) => self.send(serverbound::player_pos_look(x, y, z, p.yaw, p.pitch, g)),
            Some(MovePacket::Pos) => self.send(serverbound::player_pos(x, y, z, g)),
            Some(MovePacket::Look) => self.send(serverbound::player_look(p.yaw, p.pitch, g)),
            Some(MovePacket::Ground) => self.send(serverbound::player(g)),
            None => {}
        }
        if let Some((strafe, forward, jump, sneak)) = out.steer {
            self.send(serverbound::steer_vehicle(strafe, forward, jump, sneak));
        }
        self.sound.player_tick(&self.world, &self.player);
    }

    /// MINE_RS_DEMO_PARTICULAS=1: chão de grama, tocha, fornalha acesa, portal, mesa de encantamento
    /// e, a cada 5 s, uma amostra de cada tipo de partícula.
    fn demo_particles_world(&mut self) {
        for cx in -3..3 {
            for cz in -3..3 {
                self.world.columns.entry((cx, cz)).or_default();
            }
        }
        for x in -32..32 {
            for z in -32..32 {
                self.world.set_block(x, 62, z, 1 << 4);
                self.world.set_block(x, 63, z, 2 << 4);
            }
        }
        let put = |w: &mut World, x, y, z, st: u16| w.set_block(x, y, z, st);
        put(&mut self.world, 2, 64, 3, 50 << 4 | 5);
        put(&mut self.world, 4, 64, 3, 62 << 4 | 3);
        put(&mut self.world, 6, 64, 3, 76 << 4 | 5);
        for y in 64..67 {
            put(&mut self.world, 9, y, 3, 90 << 4 | 1);
        }
        put(&mut self.world, 12, 64, 3, 116 << 4);
        for x in 10..15 {
            put(&mut self.world, x, 64, 5, 47 << 4);
        }
        put(&mut self.world, -2, 64, 3, 110 << 4);
        self.player.pos = DVec3::new(6.5, 64.0, 11.0);
        self.player.prev = self.player.pos;
        self.player.yaw = 180.0;
        self.player.pitch = 12.0;
        self.spawned = true;
        self.menu.screen = crate::menu::Screen::None;
    }

    fn demo_particles_burst(&mut self) {
        let types = [9, 10, 13, 14, 15, 17, 23, 34, 20, 29, 30, 21, 22, 11, 12, 26, 27, 5, 4, 24, 25, 0, 32, 31];
        penv!(self, env, {
            for (i, id) in types.iter().enumerate() {
                let p = DVec3::new(-3.0 + i as f64 * 1.0, 65.0, 6.0);
                self.particles.spawn(&env, *id, true, p, DVec3::new(0.0, 0.05, 0.0), &[]);
            }
            self.particles.block_destroy(&env, (7, 64, 5), 18 << 4);
            self.particles.block_destroy(&env, (9, 64, 6), 1 << 4);
            self.particles.effect(&env, 2004, (11, 64, 7), 0);
            self.particles.effect(&env, 2001, (5, 64, 6), 17 << 12 | 3);
        });
    }

    /// `EffectRenderer.updateEffects` e as fontes de partículas do cliente (blocos, corrida, poções).
    fn tick_particles(&mut self) {
        self.particles.setting = self.menu.settings.particles;
        if let Some((n, t)) = crate::particles::Particles::test_hook() {
            if self.hud.ticks >= t {
                return;
            }
            let tick = self.hud.ticks;
            penv!(self, env, { self.particles.test_fill(&env, n, tick) });
        }
        let t = Instant::now();
        penv!(self, env, { self.particles.tick(&env) });
        self.prof.add(11, t);
        if !self.spawned {
            return;
        }
        let p = &self.player;
        let feet = (p.pos.x.floor() as i32, p.pos.y.floor() as i32, p.pos.z.floor() as i32);
        penv!(self, env, {
            // Corrida do próprio jogador e dos outros que correm (bit 3 do metadado 0).
            let water = |x: f64, y: f64, z: f64| matches!(env.world.block(x.floor() as i32, y.floor() as i32, z.floor() as i32) >> 4, 8 | 9);
            if self.player.sprinting && !water(self.player.pos.x, self.player.pos.y, self.player.pos.z) {
                self.particles.running(&env, self.player.pos, self.player.pos.y, self.player.vel, 0.6);
            }
            for (id, e) in &self.entities.list {
                if Some(*id) == self.entities.own_id {
                    continue;
                }
                let (w, h) = e.size();
                if e.is_living() {
                    self.particles.potion_swirls(&env, e.meta_int(7), e.meta_byte(8) > 0, e.invisible(), e.pos, w, h);
                }
                if e.meta_byte(0) & 8 != 0 && !water(e.pos.x, e.pos.y, e.pos.z) {
                    self.particles.running(&env, e.pos, e.pos.y, e.vel, w);
                }
            }
            self.particles.random_display_ticks(&env, feet);
            // Aura do LzTweaks: só visual, só no cliente; some invisível ou espectador.
            let invisivel = self.entities.own_id.and_then(|id| self.entities.list.get(&id)).is_some_and(|e| e.invisible());
            let mov = self.player.pos - self.player.prev;
            let cx = crate::aura::Contexto {
                tick: self.hud.ticks,
                pes: self.player.pos,
                mov,
                no_chao: self.player.on_ground,
                pulou: self.player.input.jump,
                correndo: self.player.sprinting,
                agachado: self.player.sneaking,
                oculto: invisivel || self.player.spectator,
                frente: crate::aura::frente_do_yaw(self.player.yaw),
                corpo: crate::aura::frente_do_yaw(self.player.render_yaw_offset),
            };
            self.aura_fx.tick(&self.aura, &cx);
            self.aura_classica.tick(&self.aura, &cx, self.camera.third_person == 0);
            for p in self.aura_classica.lote().iter() {
                let (id, pos, vel, ajuste) = p.particula(cx.pes, cx.mov);
                self.particles.spawn_tuned(&env, id, pos, vel, &ajuste);
            }
            self.trilha_fx.tick(&self.trilha, &cx);
            self.explosao_fx.tick(&env, self.hud.ticks);
            // Pet do LzTweaks: só visual, só no cliente; some invisível ou espectador.
            {
                use crate::pets::base::Particula as P;
                let olho = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
                let (yaw, pitch) = ((self.player.yaw as f64).to_radians(), (self.player.pitch as f64).to_radians());
                let dono = crate::pets::base::Dono {
                    pes: self.player.pos.to_array(),
                    yaw: self.player.yaw as f64,
                    olho: olho.to_array(),
                    olhar: [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()],
                    agachado: self.player.sneaking,
                    correndo: self.player.sprinting,
                    no_chao: self.player.on_ground,
                    voando: self.player.flying,
                };
                // O Spotify só é lido com a tela de música aberta ou com a Caixa de Som no mundo (para o woofer bater).
                let caixa = self.pets.id_vivo() == Some("caixa_de_som");
                self.spot.ritmo(if self.musica.is_some() {
                    crate::spot::Ritmo::Tela
                } else if caixa {
                    crate::spot::Ritmo::Fundo
                } else {
                    crate::spot::Ritmo::Parado
                });
                let sinais = crate::pets::Sinais { pulo: self.player.input.jump, golpe: std::mem::take(&mut self.pet_golpe), oculto: invisivel || self.player.spectator, musica: caixa && self.spot.tocando() };
                let mundo = crate::pets::mundo::Mundo::new(&self.world, &self.table);
                self.pets.tick(&self.pet, &mundo, self.spawned.then_some(&dono), &sinais);
                // MINE_RS_TEST_PET_CLIQUE=tick[e]: um clique no pet nesse tick (`e` no fim = esquerdo), para os prints.
                static CLIQUE_DE_TESTE: std::sync::OnceLock<Option<(u64, bool)>> = std::sync::OnceLock::new();
                let clique = *CLIQUE_DE_TESTE.get_or_init(|| {
                    let v = crate::test_world::env("PET_CLIQUE")?;
                    Some((v.trim_end_matches('e').parse().ok()?, v.ends_with('e')))
                });
                if let (Some((tick, esquerdo)), Some(raiz)) = (clique.filter(|c| c.0 == self.hud.ticks), self.pets.raiz()) {
                    self.pets.clique(olho, (raiz + DVec3::new(0.0, 0.3, 0.0) - olho).normalize(), 64.0, esquerdo);
                    let _ = tick;
                }                let particulas = &mut self.particles;
                self.pets.efeitos(|tipo, pos, vel, rgb| {
                    // A partícula da 1.8.9 mais próxima de cada pedido (ids do `EnumParticleTypes`).
                    let id = match tipo {
                        P::Nuvem => 29,
                        P::Fumaca => 11,
                        P::Chama => 26,
                        P::Faisca => 3,
                        P::Coracao => 34,
                        P::Nota => 23,
                        P::Neve => 32,
                        P::Critico => 9,
                        P::Feliz => 21,
                        P::Gota => 18,
                        P::Lava => 27,
                        P::Bruxa => 17,
                        P::Runa => 25,
                        P::Portal => 24,
                        P::Gosma => 33,
                        P::Bolha => 14,
                        P::Po => 30,
                    };
                    // O pó de redstone leva a cor no lugar da velocidade (vermelho 0 viraria o vermelho padrão).
                    let vel = if tipo == P::Po { DVec3::new(((rgb >> 16 & 255) as f64 / 255.0).max(0.001), (rgb >> 8 & 255) as f64 / 255.0, (rgb & 255) as f64 / 255.0) } else { vel };
                    particulas.spawn_type(&env, id, pos, vel);
                });
            }
        });
        self.explosao_de_teste();
        self.buraco_de_teste();
        self.buraco_tick();
    }

    /// Opção "LOD": quando o jogador muda de coluna (ou a opção muda), as seções cujo nível não serve mais
    /// voltam para a fila; a malha velha fica na tela até a nova chegar.
    fn review_lod_levels(&mut self) {
        let on = self.menu.settings.lod;
        let (pcx, pcz) = ((self.player.pos.x.floor() as i32) >> 4, (self.player.pos.z.floor() as i32) >> 4);
        if self.lod_seen == Some((on, pcx, pcz)) || (!on && self.lod_levels.is_empty()) {
            self.lod_seen = Some((on, pcx, pcz));
            return;
        }
        self.lod_seen = Some((on, pcx, pcz));
        for key in self.vis.keys() {
            let cur = self.lod_levels.get(key).copied().unwrap_or(0);
            if lod_level(on, (key.0 - pcx).abs().max((key.2 - pcz).abs()), Some(cur)) != cur {
                self.world.dirty.insert(*key);
            }
        }
    }

    /// Nível da malha para a seção que vai ser montada agora (e anota).
    fn take_lod_level(&mut self, key: Key) -> u8 {
        let on = self.menu.settings.lod;
        let (pcx, pcz) = ((self.player.pos.x.floor() as i32) >> 4, (self.player.pos.z.floor() as i32) >> 4);
        let level = lod_level(on, (key.0 - pcx).abs().max((key.2 - pcz).abs()), self.lod_levels.get(&key).copied());
        if level == 0 {
            self.lod_levels.remove(&key);
        } else {
            self.lod_levels.insert(key, level);
        }
        level
    }

    fn schedule_meshes(&mut self) {
        self.review_lod_levels();
        let feet = (
            (self.player.pos.x.floor() as i32) >> 4,
            (self.player.pos.y.floor() as i32) >> 4,
            (self.player.pos.z.floor() as i32) >> 4,
        );
        let distance = |&(x, y, z): &Key| (x - feet.0).pow(2) + (y - feet.1).pow(2) + (z - feet.2).pow(2);
        // RenderGlobal.setupTerrain ("build near"): seção com bloco trocado a até 16 blocos da seção dos pés é refeita
        // na hora (updateChunkNow), com as vizinhas que ele encosta, então o bloco colocado ou quebrado aparece no
        // mesmo quadro. Chunks recém-carregados vão pela fila.
        let near = |&(x, y, z): &Key| (x - feet.0).abs() <= 1 && (y - feet.1).abs() <= 1 && (z - feet.2).abs() <= 1;
        let nearby_edits: Vec<_> = self.edited_sections.drain().filter(|key| near(key) && self.world.dirty.contains(key)).collect();
        for key in nearby_edits {
            self.rebuild_section(key, true);
        }
        let budget = MESH_BATCH.min(MESH_BUDGET.saturating_sub(self.mesh_in_flight));
        if budget == 0 || self.world.dirty.is_empty() {
            return;
        }
        let mut keys: Vec<Key> = self.world.dirty.iter().copied().collect();
        if keys.len() > budget {
            keys.select_nth_unstable_by_key(budget, distance);
            keys.truncate(budget);
        }
        keys.sort_unstable_by_key(distance);
        for key in keys {
            self.rebuild_section(key, false);
        }
    }

    fn rebuild_section(&mut self, key: Key, immediate: bool) {
        self.world.dirty.remove(&key);
        self.vis.remove(&key);
        let Some(snapshot) = self.world.snapshot(key.0, key.1, key.2) else {
            self.versions.remove(&key);
            self.lod_levels.remove(&key);
            if let Some(r) = &mut self.renderer {
                r.remove(key);
            }
            return;
        };
        let origin = [key.0 * 16, key.1 * 16, key.2 * 16];
        let level = self.take_lod_level(key);
        if immediate {
            self.versions.remove(&key);
            let mesh = mesh_section(&snapshot, origin, &self.table);
            self.upload_mesh(key, mesh);
            return;
        }
        self.next_mesh_version += 1;
        let version = self.next_mesh_version;
        self.versions.insert(key, version);
        let (tx, table) = (self.mesh_tx.clone(), self.table.clone());
        self.mesh_in_flight += 1;
        rayon::spawn_fifo(move || {
            let mesh = if level == 0 {
                mesh_section(&snapshot, origin, &table)
            } else {
                mc_world::lod::mesh_section_lod(&snapshot, origin, &table, level)
            };
            let _ = tx.send(MeshDone { key, version, mesh });
        });
    }

    fn upload_mesh(&mut self, key: Key, mesh: MeshData) {
        self.vis.insert(key, mesh.visibility);
        if let Some(r) = &mut self.renderer {
            r.upload(key, mesh);
            self.chunk_updates += 1;
        }
    }

    fn collect_meshes(&mut self) {
        for _ in 0..MESH_BATCH {
            let Ok(d) = self.mesh_rx.try_recv() else { break };
            self.mesh_in_flight = self.mesh_in_flight.saturating_sub(1);
            if self.versions.get(&d.key) != Some(&d.version) {
                continue;
            }
            self.versions.remove(&d.key);
            if !self.world.dirty.contains(&d.key) && self.world.columns.contains_key(&(d.key.0, d.key.2)) {
                self.upload_mesh(d.key, d.mesh);
            }
        }
    }

    /// Rede, ticks e malhas. Roda a cada volta do loop, mesmo com a janela
    /// coberta ou minimizada: o servidor precisa receber os 20 pacotes de
    /// movimento por segundo ou expulsa por "lag".
    fn update(&mut self, el: &ActiveEventLoop) {
        self.closing_connections.retain(|worker| !worker.is_finished());
        self.poll_server_pack();
        // Minecraft.runGameLoop: as `scheduledTasks` (todos os pacotes que chegaram, com o C0F dos S32 e o C06 dos
        // S08) rodam antes do laço de `runTick`. Então um S12 chegado antes do tick vale para o golpe desse tick (o
        // 0,6 do attackTargetEntityWithCurrentItem multiplica o KB), e o C0F sai antes do C02, como no Java.
        if let Some(reason) = self.pump_network() {
            println!("desconectado: {}", crate::hud::plain(&reason));
            // GuiDisconnected: "Conexão perdida" em jogo, "Falha ao conectar" antes de entrar.
            let title = if self.spawned { "disconnect.lost" } else { "connect.failed" };
            self.leave(crate::menu::Screen::Disconnected(title.to_string(), reason));
        }
        while let Ok(msg) = self.stdin_rx.try_recv() {
            self.send(serverbound::chat(&msg));
        }
        self.poll_sessao();
        self.poll_login();
        if self.toque.ativo {
            self.toque_quadro(el);
        }
        let now = Instant::now();
        self.tick_acc += (now - self.last_update).as_secs_f64();
        self.last_update = now;
        let mut ran = 0;
        while self.tick_acc >= TICK && ran < MAX_CATCH_UP {
            // MINE_RS_TEST_FOTOS: parado no tick da foto até ela sair.
            if self.test.as_ref().is_some_and(|t| t.congelado(self.hud.ticks)) {
                self.tick_acc = 0.0;
                break;
            }
            self.tick();
            self.tick_acc -= TICK;
            ran += 1;
        }
        if self.tick_acc >= TICK {
            self.tick_acc %= TICK;
        }
        if let Some((_, ticks, _)) = &mut self.stats {
            *ticks += ran;
        }
        self.collect_meshes();
        self.schedule_meshes();
        let s = &self.menu.settings;
        let pc = ((self.player.pos.x.floor() as i32) >> 4, (self.player.pos.z.floor() as i32) >> 4);
        self.far.update(&self.world, &self.table, pc, s.lod_distance, s.render_distance.clamp(2, 32), self.renderer.as_mut());
    }

    /// Opção "Distância LOD": colunas carregadas no círculo da distância de renderização ficam com o terreno de
    /// perto; o resto é do terreno de longe.
    fn far_frame(&self) -> Option<mc_render::FarFrame> {
        if !self.far.active() {
            return None;
        }
        let s = &self.menu.settings;
        let rd = s.render_distance.clamp(2, 32);
        let pc = ((self.player.pos.x.floor() as i32) >> 4, (self.player.pos.z.floor() as i32) >> 4);
        let mut ff = mc_render::FarFrame::new(pc, (s.lod_distance.max(rd) * 16) as f32);
        for dz in -rd..=rd {
            for dx in -rd..=rd {
                if dx * dx + dz * dz <= rd * rd && self.world.columns.contains_key(&(pc.0 + dx, pc.1 + dz)) {
                    ff.set(pc.0 + dx, pc.1 + dz);
                }
            }
        }
        Some(ff)
    }

    fn print_stats(&mut self) {
        if let Some((since, ticks, frames)) = &mut self.stats {
            let t = since.elapsed().as_secs_f32();
            if t >= 5.0 {
                println!(
                    "[stats] {:.1} ticks/s, {:.0} quadros/s, coberta: {}, colunas: {}, seções por montar: {}, desenhadas: {}, longe: {} ({} mil quads), jogador: {:.2} {:.2} {:.2} olhando {:.1} {:.1}",
                    *ticks as f32 / t,
                    *frames as f32 / t,
                    self.occluded,
                    self.world.columns.len(),
                    self.world.dirty.len() + self.mesh_in_flight,
                    self.renderer.as_ref().map_or(0, |r| r.drawn_sections.get()),
                    self.far.tile_count(),
                    self.renderer.as_ref().map_or(0, |r| r.far_quads() / 1000),
                    self.player.pos.x,
                    self.player.pos.y,
                    self.player.pos.z,
                    self.player.yaw,
                    self.player.pitch
                );
                // MINE_RS_STATS_GPU=1: tempo de GPU por etapa nos últimos 5 s (sem mexer numa medição do benchmark ou da
                // rota). Fica de fora por padrão: os timestamps dentro dos passes custam caro na Intel e mudariam o FPS
                // medido aqui.
                let gpu_on = std::env::var_os("MINE_RS_STATS_GPU").is_some();
                if let (true, Some(r), None, None) = (gpu_on, &mut self.renderer, &self.bench, &self.rota) {
                    if let Some(g) = r.gpu_resumo().filter(|g| !g.quadros.is_empty()) {
                        let t = crate::rota::resumo(&g.quadros);
                        let mut linha = format!("[gpu] {:.2} ms/quadro (p99 {:.2}, pior {:.2}):", t.media, t.p99, t.pior);
                        for (n, ms) in g.etapas.iter().filter(|e| e.1 >= 0.005) {
                            linha += &format!(" {n} {ms:.2}");
                        }
                        println!("{linha}");
                    }
                    r.medir_gpu(false);
                    r.medir_gpu(true);
                }
                // Jogadores vistos pelo cliente (testes de nametag e de rastreio).
                for e in self.entities.list.values() {
                    if let crate::entities::Kind::Player { name, .. } = &e.kind {
                        println!("[stats] jogador {name} em {:.1} {:.1} {:.1}", e.pos.x, e.pos.y, e.pos.z);
                    }
                    if std::env::var_os("MINE_RS_STATS_ENT").is_some() {
                        println!("[stats] ent {} {:?} em {:.1} {:.1} {:.1} meta {:?}", e.id, e.kind, e.pos.x, e.pos.y, e.pos.z, e.meta);
                    }
                }
                *since = Instant::now();
                *ticks = 0;
                *frames = 0;
            }
        }
    }

    /// Só para prints do céu sem servidor: MINE_RS_CEU=hora[,chuva[,trovão[,yaw[,pitch[,y]]]]].
    fn ceu_de_teste(&mut self) {
        let Some(v) = crate::test_world::ceu_valor() else { return };
        let n: Vec<f64> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        let get = |i: usize, d: f64| n.get(i).copied().unwrap_or(d);
        self.spawned = true;
        self.menu.screen = crate::menu::Screen::None;
        self.time_of_day = get(0, 6000.0) as i64;
        self.atmos.set_time(self.time_of_day);
        self.atmos.open_sky_for_test();
        self.atmos.world.rain = get(1, 0.0) as f32;
        self.atmos.world.thunder = get(2, 0.0) as f32;
        self.player.yaw = get(3, 0.0) as f32;
        self.player.pitch = get(4, 0.0) as f32;
        self.player.pos.y = get(5, 70.0);
        self.player.prev = self.player.pos;
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        self.bench_frame();
        self.caixa.novo_quadro();
        if let Some(r) = &mut self.rota {
            r.quadro();
            if r.terminou() {
                self.fim_da_rota();
                el.exit();
                return;
            }
        }
        let t_quadro = Instant::now();
        self.ceu_de_teste();
        // Features.render (RenderTickEvent START): o horário fixo também a cada quadro.
        self.lz_fixed_time();
        if let Some((_, _, frames)) = &mut self.stats {
            *frames += 1;
        }
        // Brilho de encantamento animado (RenderItem.renderEffect usa Minecraft.getSystemTime()).
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        for (slot, img) in self.icons.animate(now_ms) {
            let (x, y) = icon_origin(slot);
            if let Some(r) = &mut self.renderer {
                r.write_ui(x, y, img.width(), img.height(), img.as_raw());
            }
        }
        // Zoom e Perspective FOV do LzTweaks mexem no FOV só deste quadro.
        let (zoom_factor, persp_fov) = self.lz.frame(Instant::now(), self.camera.fov_setting);
        self.camera.free_look = self.lz.perspective;
        let p = &self.player;
        // Parado para uma foto de teste: o quadro mostra o tick inteiro, sempre igual.
        let congelado = self.test.as_ref().is_some_and(|t| t.congelado(self.hud.ticks));
        let alpha = if congelado { 1.0 } else { (self.tick_acc / TICK).min(1.0) };
        let pos = p.prev.lerp(p.pos, alpha);
        // S43: a câmera nos olhos de outra entidade (o espectador vendo um jogador).
        let watched = self.view_entity.and_then(|id| self.entities.list.get(&id)).map(|e| {
            let mut q = Player::default();
            (q.pos, q.prev, q.yaw, q.prev_yaw, q.pitch, q.prev_pitch) = (e.pos, e.prev, e.yaw, e.prev_yaw, e.pitch, e.prev_pitch);
            q.sneaking = e.sneaking();
            let eye = if matches!(e.kind, crate::entities::Kind::Player { .. }) { q.eye_height() as f32 } else { e.eye_height() };
            (q, eye)
        });
        self.camera.eye_override = watched.as_ref().map(|w| w.1);
        self.entities.hidden_view = self.view_entity.filter(|_| watched.is_some() && self.camera.third_person == 0);
        self.entities.sumidos = self.buraco_fx.sumidos();
        self.entities.engolindo = self.buraco_fx.engolindo();
        let p = watched.as_ref().map_or(p, |w| &w.0);
        let mut view = self.camera.view(p, &self.world, &self.table, alpha as f32);
        view.fov = persp_fov.unwrap_or(view.fov / zoom_factor);
        let (look_yaw, look_pitch) = self.lz.perspective.unwrap_or((p.yaw, p.pitch));
        // Explosões do LzTweaks: o tempo do quadro e, com a opção ligada, o tremor (só a imagem gira: a mira, o
        // yaw e o movimento do jogador não mudam).
        let explosao_vista = crate::explosao::Vista { tick: self.hud.ticks, parcial: alpha, olho: view.eye };
        let buraco_vista = crate::buraco_negro::Vista { tick: self.hud.ticks, parcial: alpha, olho: view.eye };
        self.buraco_olho = view.eye;
        let abate_vista = crate::abate::Vista::da_visao(alpha as f32, view.eye.as_vec3(), &view.view, (self.hud.ticks as f64 + alpha) as f32 / crate::abate::TPS);
        if self.explosao.tremor {
            if let Some((y, p)) = self.explosao_fx.tremor(&explosao_vista) {
                let tremor = glam::Mat4::from_rotation_x(p.to_radians()) * glam::Mat4::from_rotation_y(y.to_radians());
                view.view = tremor * view.view;
                view.sky = tremor * view.sky;
            }
        }
        let cam = Camera {
            eye: view.eye.as_vec3(),
            yaw: look_yaw,
            pitch: look_pitch,
            fov_deg: view.fov,
            view_distance: self.menu.settings.render_distance.clamp(2, 32) as f32 * 16.0,
            view: Some(view.view),
            sky_view: Some(view.sky),
        };
        let t = Instant::now();
        let atm = self.atmos.frame(
            &self.world,
            &crate::atmosphere::FrameIn {
                pt: alpha as f32,
                feet: [pos.x, pos.y, pos.z],
                pos: [p.pos.x, p.pos.y, p.pos.z],
                // A altura do olho da câmera deste quadro (a suave do agachar 1.7 ou a da entidade do S43).
                eye_height: self.camera.eye_override.unwrap_or_else(|| self.camera.own_eye(p, alpha as f32)) as f64,
                yaw: p.yaw,
                pitch: p.pitch,
                render_distance: self.menu.settings.render_distance,
                lod_far: if self.far.active() { (self.menu.settings.lod_distance * 16) as f32 } else { 0.0 },
                fancy: self.menu.settings.fancy_graphics,
                clouds: self.visuals.cloud_mode(self.menu.settings.clouds),
                // Features.tick (Fullbright): gammaSetting = level enquanto ligado.
                gamma: self.lz.fullbright.unwrap_or(self.menu.settings.gamma),
                fx: Default::default(),
            },
        );
        self.prof.add(1, t);
        let sky = atm.sky;
        self.ui.clear();
        // Vidro líquido nos HUDs e menus dos mods quando a superfície aceita cópia (MINE_RS_SEM_VIDRO desliga).
        self.ui.glass_enabled = self.lz_glass.0 && self.renderer.as_ref().is_some_and(|r| r.glass_available()) && !crate::test_world::sem_vidro();
        self.ui.glass_tune = self.lz_glass.1;
        let size = self.renderer.as_ref().map_or((1280, 720), |r| r.size());
        let gui_scale = self.gui_scale();
        let new_cfg = {
            let s = &self.menu.settings;
            crate::hud::ChatCfg {
                visibility: s.chat_visibility,
                opacity: s.chat_opacity,
                scale: s.chat_scale,
                width: s.chat_width,
                height_focused: s.chat_height_focused,
                height_unfocused: s.chat_height_unfocused,
                colors: s.chat_colors,
                links: s.chat_links,
                links_prompt: s.chat_links_prompt,
            }
        };
        if new_cfg != self.hud.chat_cfg {
            // GameSettings.setOptionFloatValue/ChatColor: refreshChat refaz a quebra das linhas.
            self.hud.chat_cfg = new_cfg;
            let open = self.hud.chat_open;
            self.hud.chat.refresh(&mut self.ui, &new_cfg, open);
        }
        let t = Instant::now();
        if self.spawned {
            let debug = if self.hud.show_debug { self.debug_info() } else { DebugInfo::default() };
            if self.hud.show_tab {
                self.update_tab();
            }
            let partial = (self.tick_acc / TICK) as f32;
            let eye = self.player.pos + DVec3::new(0.0, 1.188, 0.0);
            let l = crate::entities::light_at(&self.world, eye);
            self.hud.env = crate::hud::Env {
                third_person: self.camera.third_person as u8,
                helmet_pumpkin: self.inv.player.get(5).and_then(Option::as_ref).is_some_and(|s| s.id == 86),
                eyes_in_water: crate::camera::eyes_in_water(&self.world, &self.player),
                // light_at devolve [céu, bloco, ...]; brightness_at recebe (bloco, céu).
                brightness: crate::hud_stats::brightness_at((l[1] / 17) as i32, (l[0] / 17) as i32, self.time_of_day.abs()),
                fancy: self.menu.settings.fancy_graphics,
                border_warn: self.border.warning(self.player.pos.x, self.player.pos.z),
                riding_horse: self.player.riding.is_some_and(|id| self.hud.track.is_horse_saddled(id)),
                yaw: self.player.yaw,
                pitch: self.player.pitch,
                now_ms,
                spectator: self.player.spectator,
            };
            // EntityRenderer.updateCameraAndRender: renderGameOverlay com a GUI à mostra ou uma tela aberta.
            if self.gui_visible() {
                self.hud.lz_bounds.clear();
                self.build_lz_glyphs(gui_scale);
                // GuiIngameForge.renderCrosshairs → ClientHud.crosshair (Pre CROSSHAIRS): antes do resto da HUD.
                if self.lz_crosshair_on() {
                    let on_player = self.target_entity.and_then(|(id, _)| self.entities.list.get(&id)).is_some_and(|e| matches!(e.kind, crate::entities::Kind::Player { .. }));
                    if let Some(m) = &self.lz_huds.crosshair {
                        m.draw(&mut self.ui, size.0 as f32 / gui_scale, size.1 as f32 / gui_scale, on_player);
                    }
                }
                self.hud.locked_hotbar = self.inv.locked_hotbar;
                self.hud.lz_covered = self.mush.as_ref().is_some_and(|m| m.covering());
                self.hud.menu_cover = self.lz_menu.as_ref().filter(|_| self.menu.screen == crate::menu::Screen::LzModules).and_then(|m| m.cover());
                self.hud.draw(&mut self.ui, size.0 as f32 / gui_scale, size.1 as f32 / gui_scale, partial, &debug, self.lz_font.as_ref());
                if self.lz.waypoint_keys.is_some() && !self.hud.show_debug && !self.inv.is_open() {
                    if let Some(label) = self.waypoints.label(&self.waypoint_world(), self.player.pos, look_yaw) {
                        let x = (size.0 as f32 / gui_scale - self.ui.text_width(&label)) * 0.5;
                        self.ui.text(x, 31.0, &label, 0xFFE1A0, true);
                    }
                }
            }
            if self.sleep_gui {
                // `GuiSleepMP`: o botão `multiplayer.stopSleeping` por cima do chat.
                let (w, h) = (size.0 as f32 / gui_scale, size.1 as f32 / gui_scale);
                crate::gui_special::sleep_button(w, h).draw(&mut self.ui, self.inv.mouse.0 as i32, self.inv.mouse.1 as i32);
            }
            if self.hud.chat_open {
                let ctx = crate::chat_gui::HoverCtx {
                    advanced_tooltips: self.menu.settings.advanced_item_tooltips,
                    lang: &self.lang,
                    inventory_key: crate::settings::key_name(self.menu.settings.key("key.inventory")),
                };
                self.hud.draw_chat_hover(&mut self.ui, (size.0 as f32 / gui_scale) as i32, (size.1 as f32 / gui_scale) as i32, &ctx);
            }
        }
        self.prof.add(2, t);
        // WorldClient.setWorldTime: horário negativo é o ciclo do dia parado; o mundo usa o valor absoluto.
        self.entities.world_time = self.time_of_day.abs();
        self.entities.gui_enabled = !self.hide_gui;
        self.entities.entity_shadows = self.menu.settings.entity_shadows;
        self.entities.viewer_spectator = self.player.spectator;
        self.entities.front_view = self.camera.third_person == 2;
        // Nametags.own: o próprio nome em terceira pessoa (o Perspective força a de costas).
        self.entities.own_label = (self.spawned && self.camera.third_person != 0 && !self.hide_gui && !self.player.spectator && self.hud.track.flags & 0x20 == 0)
            .then(|| (self.player.prev.lerp(self.player.pos, alpha).as_vec3(), self.name.clone(), self.player.sneaking));
        self.entities.pet_label = self.pets.emote(alpha).filter(|_| !self.hide_gui).map(|(at, texto, rgb)| (at.as_vec3(), format!("§{}{texto}", crate::pets::cor_legada(rgb))));
        let t = Instant::now();
        let visible = self.renderer.as_ref().map(|r| {
            let sc = Scene { world: &self.world, vis: &self.vis, table: &self.table, cam: &cam, planes: r.cam_planes(&cam), rear_view: self.camera.third_person == 2, spectator: self.hud.gamemode == 3 };
            visible_sections(&sc, &mut self.bfs)
        });
        self.prof.add(8, t);
        let t = Instant::now();
        let mut front = 0..0;
        let mut models = match &mut self.renderer {
            Some(r) => {
                self.entities.world_time = self.time_of_day.abs();
                let occlusion = visible.as_ref().filter(|v| !v.is_empty() && self.perf.occlusion && r.shaderpack_name().is_none() && !self.player.spectator)
                    .map(|v| Occlusion { visible: v, meshed: &self.vis, dirty: &self.world.dirty });
                self.entities.draw(&cam, alpha as f32, &self.world, r, &mut self.jar, &mut self.ui, cam.view_distance, &mut self.items, &self.table, Some(crate::entities::Anchor::of_player(&self.player)), occlusion.as_ref())
            }
            None => Vec::new(),
        };
        // Os corpos capturados neste desenho viram efeitos de abate.
        self.abate_fx.receber(&self.abate, &mut self.entities.abate_palco);
        self.prof.add(3, t);
        // RenderGlobal.renderWorldBorder: a parede vai com a mistura (770, 1) e o desvio de profundidade do TNT.
        if self.spawned {
            let p = self.player.prev.lerp(self.player.pos, alpha);
            let view = self.menu.settings.render_distance as f64 * 16.0;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            if let (Some(geo), Some(r)) = (crate::border::wall(&self.border, (p.x, p.z), view, ms), &mut self.renderer) {
                if let Some(tex) = self.entities.textures_mut().jar(r, &mut self.jar, "misc/forcefield") {
                    self.entities.additive.push(DrawItem { tex: Tex::Custom(tex), geo, translucent: true });
                }
            }
        }
        // Mão em primeira pessoa (renderHand) ou o próprio jogador na terceira pessoa.
        let t = Instant::now();
        let mut hand = None;
        if self.spawned && !self.player.spectator {
            let light = crate::entities::light_at(&self.world, self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0));
            // RenderGlobal/renderHand: dormindo, o próprio corpo é desenhado (deitado) e a mão não, também na 1ª pessoa.
            if self.camera.third_person == 0 && !self.player.sleep.sleeping {
                if let Some(r) = &mut self.renderer {
                    let session_uuid = self.session.as_ref().map(|s| s.uuid.clone());
                    let skin = self.entities.local_skin(r, &mut self.jar, &self.name, session_uuid.as_deref());
                    let (w, h) = r.size();
                    let far = self.menu.settings.render_distance.clamp(2, 32) as f32 * 16.0;
                    let proj = glam::Mat4::perspective_rh(view.hand_fov.to_radians(), w as f32 / h.max(1) as f32, 0.05, far * 2.0);
                    let parts = self.menu.settings.model_parts;
                    // renderHand: o item na mão some com o F1; os overlays (fogo) não.
                    let models = if self.hide_gui {
                        Vec::new()
                    } else {
                        let fishing = self.entities.list.values().any(|e| matches!(e.kind, crate::entities::Kind::Object { kind: crate::naovivas::FISH_HOOK, data } if Some(data) == self.entities.own_id));
                        // renderPlayerArm/renderPlayerArms: nada de braço com o jogador invisível (bit 5 do metadado 0).
                        let arms = skin.filter(|_| self.hud.track.flags & 0x20 == 0).map(|(t, s)| (t, s, parts));
                        self.first_person.build(&self.player, alpha as f32, view.hand_base, light, arms, fishing, &mut self.items, &mut self.jar, &self.table, r, self.entities.maps_textures())
                    };
                    let mut models = models;
                    if self.world_directions_on() {
                        models.push(self.world_directions_item(&view, h));
                    }
                    // renderOverlays: no cliente o `fire` é zerado, então `isBurning` é só o bit 0 do metadado.
                    let mut overlays = Vec::new();
                    if self.hud.track.flags & 1 != 0 && self.visuals.fire_overlay {
                        if let Some(geo) = crate::fx::first_person_fire(&self.table) {
                            overlays.push(mc_render::DrawItem { tex: mc_render::Tex::Blocks, geo, translucent: true });
                        }
                    }
                    hand = Some(mc_render::HandPass { proj, models, overlays });
                }
            } else {
                let start = models.len();
                models.extend(self.local_model(alpha as f32, None, light));
                front = start..models.len();
                // Render.doRenderShadowAndFire do próprio jogador (entityShadows e não invisível).
                if self.entities.entity_shadows && self.hud.track.flags & 0x20 == 0 {
                    let pos = self.player.prev.lerp(self.player.pos, alpha);
                    let d2 = (pos.as_vec3() - cam.eye).length_squared() as f64;
                    let (size, op) = crate::gen_shadows::PLAYER_SHADOW;
                    let strength = crate::fx::shadow_strength(d2, op);
                    if let Some(r) = self.renderer.as_mut().filter(|_| strength > 0.0) {
                        if let Some(tex) = self.entities.textures_mut().jar(r, &mut self.jar, "misc/shadow") {
                            let mut geo = mc_world::mesh::Geometry::default();
                            crate::fx::shadow(&mut geo, &self.world, &self.table, pos, size, strength, self.entities.world_time, light);
                            models.push(DrawItem { tex: Tex::Custom(tex), geo, translucent: true });
                        }
                    }
                }
            }
        }
        // Espectador em primeira pessoa: sem mão, mas o renderWorldDirections roda igual.
        if hand.is_none() && self.spawned && self.player.spectator && self.world_directions_on() {
            if let Some(r) = &self.renderer {
                let (w, h) = r.size();
                let far = self.menu.settings.render_distance.clamp(2, 32) as f32 * 16.0;
                let proj = glam::Mat4::perspective_rh(view.hand_fov.to_radians(), w as f32 / h.max(1) as f32, 0.05, far * 2.0);
                hand = Some(mc_render::HandPass { proj, models: vec![self.world_directions_item(&view, h)], overlays: Vec::new() });
            }
        }
        self.prof.add(4, t);
        let t = Instant::now();
        if let Some(r) = &mut self.renderer {
            let partial = (self.tick_acc / TICK) as f32;
            let occlusion = visible.as_ref().filter(|v| !v.is_empty() && self.perf.occlusion && self.perf.cull_tiles && r.shaderpack_name().is_none() && !self.player.spectator)
                .map(|v| Occlusion { visible: v, meshed: &self.vis, dirty: &self.world.dirty });
            models.extend(self.tiles.draw(&cam, partial, &self.world, r, &mut self.jar, self.entities.textures_mut(), &mut self.ui, occlusion.as_ref()));
        }
        self.prof.add(5, t);
        let t = Instant::now();
        self.particles.setting = self.menu.settings.particles;
        let mut particles = std::mem::take(&mut self.particle_batch);
        match &mut self.renderer {
            Some(r) => {
                let planes = if self.perf.cull_particles && r.shaderpack_name().is_none() {
                    crate::entities::frustum_planes(&cam, r.size())
                } else {
                    None
                };
                let jar = &mut self.jar;
                let mut load = |name: &str| jar.texture(name).map(|img| r.create_texture(img.width(), img.height(), img.as_raw()));
                let pt = match crate::particles::Particles::test_hook() {
                    Some((_, t)) if self.hud.ticks >= t => 0.5,
                    _ => alpha as f32,
                };
                penv!(self, env, { self.particles.draw_into(&mut particles, &env, &cam, pt, planes, &mut load) });
                // Aura nova e trilha do LzTweaks: o atlas dos sprites sai do código na primeira vez que uma aparece.
                if self.aura.nova().is_some() && self.aura.ligada || self.trilha.ligada {
                    use crate::aura::atlas;
                    let tex = *self.aura_tex.get_or_insert_with(|| r.create_texture_smooth(atlas::TAM as u32, atlas::TAM as u32, &atlas::gerar()));
                    let vista = crate::aura::Vista { parcial: alpha, primeira_pessoa: self.camera.third_person == 0 };
                    self.aura_fx.desenhar(&self.aura, &vista, tex, &mut particles);
                    let vista = crate::aura::trilha::Vista { parcial: alpha, olho: cam.eye.as_dvec3() };
                    self.trilha_fx.desenhar(&self.trilha, &vista, tex, &mut particles);
                }
                // Explosões do LzTweaks: o mesmo atlas de brilho.
                if self.explosao_fx.ativo() {
                    use crate::aura::atlas;
                    let tex = *self.aura_tex.get_or_insert_with(|| r.create_texture_smooth(atlas::TAM as u32, atlas::TAM as u32, &atlas::gerar()));
                    self.explosao_fx.desenhar(&explosao_vista, tex, &mut particles);
                }
                // Buraco negro: os brilhos no mesmo atlas (a distorção vai no `Frame::lentes`).
                if self.buraco_fx.ativo() {
                    use crate::aura::atlas;
                    let tex = *self.aura_tex.get_or_insert_with(|| r.create_texture_smooth(atlas::TAM as u32, atlas::TAM as u32, &atlas::gerar()));
                    self.buraco_fx.desenhar(&buraco_vista, tex, &mut particles);
                }
            }
            None => {
                particles.instances.clear();
                particles.draws.clear();
            }
        }
        self.prof.add(6, t);
        let t = Instant::now();
        // Pet do LzTweaks: a geometria do quadro, a sombra no chão e o balão de emote.
        if let Some(r) = &mut self.renderer {
            let (world, jar) = (&self.world, &mut self.jar);
            // Transparência pontilhada: a cobertura vai no alfa dos vértices e o bit `DITHER` escolhe o passe.
            let pontilhado = self.pet.pontilhado(cam.eye);
            if let Some(d) = self.pets.desenhar(alpha, self.hud.ticks, &|p| crate::entities::light_at(world, p), &mut |nome| jar.texture(nome), pontilhado) {
                let tex = self.pets.textura(r) | if pontilhado.is_some() { mc_render::DITHER } else { 0 };
                if !d.opaco.is_empty() {
                    models.push(DrawItem { tex: Tex::Custom(tex), geo: d.opaco, translucent: false });
                }
                if !d.translucido.is_empty() {
                    models.push(DrawItem { tex: Tex::Custom(tex), geo: d.translucido, translucent: true });
                }
                if let Some((pos, raio)) = self.pets.sombra(alpha).filter(|_| self.entities.entity_shadows) {
                    let d2 = (pos.as_vec3() - cam.eye).length_squared() as f64;
                    // A sombra some junto com o pet (a cobertura da raiz dele).
                    let forca = crate::fx::shadow_strength(d2, 0.7) * pontilhado.map_or(1.0, |p| p.cobertura(pos.as_vec3()) as f32 / 255.0);
                    if forca > 0.0 {
                        if let Some(tex) = self.entities.textures_mut().jar(r, &mut self.jar, "misc/shadow") {
                            let mut geo = mc_world::mesh::Geometry::default();
                            crate::fx::shadow(&mut geo, &self.world, &self.table, pos, raio, forca, self.entities.world_time, crate::entities::light_at(&self.world, pos));
                            models.push(DrawItem { tex: Tex::Custom(tex), geo, translucent: true });
                        }
                    }
                }
            }
        }
        // Features.hitboxes (RenderWorldLastEvent).
        if let Some(hb) = self.lz.hitbox {
            models.push(DrawItem { tex: Tex::Ui, geo: self.lz_hitboxes_geo(&hb, alpha as f32), translucent: true });
        }
        if self.debug_boxes {
            models.push(DrawItem { tex: Tex::Ui, geo: self.debug_boxes_geo(alpha as f32), translucent: true });
        }
        models.extend(self.guardian_beams(alpha as f32));
        let line_px = self.renderer.as_ref().map_or(0.0, |r| 2.0 * (cam.fov_deg.to_radians() as f64 / 2.0).tan() / r.size().1.max(1) as f64);
        let mut lines = std::mem::take(&mut self.fishing_geo);
        self.fishing_lines(&mut lines, alpha as f32, view.eye, line_px);
        // O buffer vai no quadro e volta depois do `render` (vazio, fica guardado aqui mesmo).
        let lines_at = if lines.is_empty() {
            self.fishing_geo = lines;
            None
        } else {
            models.push(DrawItem { tex: Tex::Ui, geo: lines, translucent: false });
            Some(models.len() - 1)
        };
        // isDrawBlockOutline: só com a GUI à mostra.
        // EntityRenderer.renderWorld: getMouseOver a cada quadro, com o olhar deste quadro.
        if self.spawned && self.grabbed {
            self.refresh_target();
        }
        // isDrawBlockOutline: o espectador não desenha o contorno (só nos baús, que não foi portado).
        if let Some(hit) = self.target.as_ref().filter(|_| !self.hide_gui && self.hud.gamemode != 3) {
            models.push(DrawItem { tex: Tex::Ui, geo: interact::outline(&self.world, &self.table, hit, white_uv(), self.lz.outline.0, self.lz.outline.1, self.lz.outline_fill), translucent: true });
        }
        // RenderGlobal.drawBlockDamageTexture da própria quebra (o sendBlockBreakProgress do PlayerControllerMP).
        if let Some((pos, stage)) = self.controle.rachadura().filter(|(p, _)| self.world.block(p.0, p.1, p.2) != 0) {
            models.push(DrawItem { tex: Tex::Blocks, geo: interact::cracks(&self.table, pos, stage as usize), translucent: true });
        }
        // RenderGlobal.drawBlockDamageTexture: as rachaduras das outras entidades (some depois de 400 ticks).
        let now = self.hud.ticks;
        self.break_anims.retain(|_, (_, _, t)| now.saturating_sub(*t) <= 400);
        for (pos, stage, _) in self.break_anims.values() {
            if self.world.block(pos.0, pos.1, pos.2) != 0 {
                models.push(DrawItem { tex: Tex::Blocks, geo: interact::cracks(&self.table, *pos, *stage as usize), translucent: true });
            }
        }
        // Nametags: o placar visto por eles muda junto com os pacotes de placar.
        if self.board_dirty {
            self.board_dirty = false;
            let sb = &self.hud.scoreboard;
            self.entities.board = crate::entities::NameBoard {
                player_team: sb.player_team.clone(),
                teams: sb.teams.iter().map(|(k, t)| (k.clone(), (t.prefix.clone(), t.suffix.clone(), t.visibility))).collect(),
                own_team: sb.player_team.get(&self.name).cloned(),
                see_invisible: sb.teams.iter().filter(|(_, t)| t.see_friendly_invisibles).map(|(k, _)| k.clone()).collect(),
                below: sb.below_name.as_ref().and_then(|o| Some((sb.objectives.get(o)?.clone(), sb.scores.get(o).cloned().unwrap_or_default()))),
            };
        }
        if let Some(m) = self.test_mouse {
            self.inv.mouse = m;
        }
        if self.renderer.is_some() {
            // MINE_RS_TEST_MUSICA=1: a tela de música da Caixa de Som aberta (com MINE_RS_TEST_SPOT, dados de mentira).
            static MUSICA_ABERTA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if self.hud.ticks >= 40 && crate::test_world::musica_ligada() && !MUSICA_ABERTA.swap(true, std::sync::atomic::Ordering::Relaxed) {
                self.abrir_musica();
            }
            // MINE_RS_TEST_SPOT_TOCAR=<uri>: com a tela de música aberta, pede essa faixa uma vez (teste do som nativo).
            static TOCOU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if self.hud.ticks >= 240 && self.musica.is_some() && !TOCOU.swap(true, std::sync::atomic::Ordering::Relaxed) {
                if let Some(uri) = crate::test_world::env("SPOT_TOCAR") {
                    self.spot.pedir(crate::spot::Pedido::Tocar(vec![uri]));
                }
            }
            if self.spawned && self.mush.is_some() {
                if let Some(poses) = self.test_mush_busca.take() {
                    self.abrir_busca_mush(KeyCode::Enter);
                    for pose in poses.split(';') {
                        if self.mush.as_mut().is_none_or(|m| m.busca_pose(pose)) {
                            self.fechar_busca_mush();
                            break;
                        }
                    }
                }
            }
            if let Some(poses) = self.test_lzmenu.take() {
                self.open_lz_menu();
                // Várias poses separadas por `;`, na ordem (`ajustes:2;of:ofSky=0;fechar`).
                for pose in poses.split(';') {
                    let Some(m) = self.lz_menu.as_mut() else { break };
                    let out = m.test_pose(pose);
                    self.lz_menu_out(out);
                }
            }
        }
        if self.spawned {
            let (w, h) = (size.0 as f32 / gui_scale, size.1 as f32 / gui_scale);
            let mut wanted: Vec<IconKey> = (0..9).filter_map(|i| self.inv.hotbar(i).map(icon_key)).collect();
            if self.lz_huds.armor.is_some() {
                wanted.extend((5..=8).filter_map(|i| self.inv.player.get(i).and_then(Option::as_ref)).map(icon_key));
            }
            // Os ícones fixos do Contador de itens e dos Recursos (`new ItemStack(...)` do `itemLines`).
            for m in &self.lz_huds.items {
                wanted.extend(m.lines(None).iter().map(|(s, _, _)| icon_key(s)));
            }
            if self.mush.is_some() {
                wanted.push(icon_key(&bed_item()));
            }
            if self.inv.is_open() {
                wanted.extend(self.inv.visible_items());
            }
            self.refresh_heads();
            for key in wanted {
                if !self.icon_map.contains_key(&key) {
                    self.ensure_icon(key);
                }
            }
            // Os itens da hotbar fazem parte da peça HOTBAR do VanillaHud.
            let vh = self.hud.lz_vanilla;
            if self.hud.gamemode != 3 && self.gui_visible() && !vh.is_some_and(|v| v.hide[0]) {
                let saved = self.ui.transform;
                self.ui.transform = vh.and_then(|v| v.transform(0, w.ceil() as i32, h.ceil() as i32)).or(saved);
                let cx = (w / 2.0).floor();
                for i in 0..9u8 {
                    if let Some(s) = self.inv.hotbar(i) {
                        draw_stack(&mut self.ui, s, cx - 90.0 + i as f32 * 20.0 + 2.0, h - 16.0 - 3.0, &self.icon_map);
                    }
                }
                self.ui.transform = saved;
            }
            // ClientHud.overlay (RenderGameOverlayEvent.Post ALL): armadura e ping do LzTweaks, fora do F3 e fora
            // da frente do Mush Overlay aberto (a tabela ficava ilegível com o texto deles por baixo).
            if self.spawned && self.gui_visible() && !self.hud.show_debug && !self.hud.lz_covered {
                self.draw_lz_huds(w, h, gui_scale);
            }
            if self.spawned && self.gui_visible() {
                self.draw_mush(w, h, gui_scale);
            }
            self.hud.draw_pending_tab(&mut self.ui);
            if self.inv.is_open() {
                self.inv.effects = self.hud.effects.clone();
                // O PotionHud só desenha fora do F3 e com a HUD visível (F1).
                self.inv.effects_in_hud = self.hud.lz_potions.is_some() && !self.hud.show_debug && self.gui_visible();
                self.inv.draw(&mut self.ui, w, h, &self.icon_map, &self.lang);
                self.drain_inv();
            }
        }
        if self.menu.screen != crate::menu::Screen::None {
            self.update_favicons();
            let (w, h) = (size.0 as f32 / gui_scale, size.1 as f32 / gui_scale);
            self.menu.in_game = self.spawned;
            if self.menu.screen == crate::menu::Screen::LzModules && self.musica.is_some() {
                self.draw_musica(w, h, gui_scale);
            } else if self.menu.screen == crate::menu::Screen::LzModules {
                self.draw_lz_menu(w, h, gui_scale);
            } else if self.menu.screen == crate::menu::Screen::MushBusca {
                // Desenhada pelo `draw_mush`, dentro do painel do overlay.
            } else {
                self.menu.ctrl = self.ctrl_down();
                self.menu.draw(&mut self.ui, w, h);
            }
            if self.menu.screen == crate::menu::Screen::DownloadTerrain && self.hud.chat_open {
                self.hud.draw_chat_over_screen(&mut self.ui, w, h);
            }
        }
        // Minecraft.runGameLoop: updateAchievementWindow depois de tudo, com o jogador no mundo.
        if self.spawned {
            if let Some(s) = self.hud.achievements.icon() {
                let key = icon_key(&s);
                if !self.icon_map.contains_key(&key) {
                    self.ensure_icon(key);
                }
            }
            let w = (size.0 as f32 / gui_scale).ceil() as i32;
            self.hud.achievements.draw(&mut self.ui, w, &self.icon_map);
        }
        // Controles de toque por cima de tudo (com F1 somem só os do jogo).
        let botoes_toque = !self.toque.mouse || self.menu.settings.touchscreen;
        if self.toque.ativo && botoes_toque && !(self.hide_gui && self.toque.modo() == Some(crate::touch::Modo::Jogo)) {
            let (w, h) = (size.0 as f32 / gui_scale, size.1 as f32 / gui_scale);
            let digitando = if self.hud.chat_open {
                self.hud.chat_screen.as_ref().map(|c| c.text().to_string())
            } else if self.menu.screen != crate::menu::Screen::None {
                self.menu.focused_text().map(str::to_string)
            } else {
                None
            };
            self.toque.desenhar(&mut self.ui, w, h, digitando.as_deref());
        }
        if let Some((cx, cy)) = self.cursor_virtual.filter(|_| self.toque.mouse && !self.grabbed) {
            desenhar_cursor(&mut self.ui, (cx as f32 / gui_scale, cy as f32 / gui_scale), size.1 as f32 / 480.0 / gui_scale);
        }
        for name in std::mem::take(&mut self.menu.sounds) {
            self.sound.play_ui(name, 0.25, 1.0);
        }
        let crosshair = self.spawned && !self.inv.is_open() && self.menu.screen == crate::menu::Screen::None && !self.hide_gui;
        let crosshair = crosshair && self.camera.third_person == 0 && !self.lz_crosshair_on() && self.show_crosshair();
        let gui_models = self.gui_models(size.0 as f32 / gui_scale, size.1 as f32 / gui_scale, &cam);
        self.prof.add(7, t);
        // eyeBrightness do OptiFine: luz de bloco e de céu no olho, 0..240.
        let eye_light = {
            let (x, y, z) = (cam.eye.x.floor() as i32, cam.eye.y.floor() as i32, cam.eye.z.floor() as i32);
            let sky_default = if self.world.has_sky { 15 } else { 0 };
            if !(0..256).contains(&y) {
                (sky_default, 0)
            } else {
                match self.world.columns.get(&(x >> 4, z >> 4)).and_then(|c| c.sections[(y >> 4) as usize].as_ref()) {
                    Some(s) => {
                        let l = s.light(mc_world::chunk::Section::index(x & 15, y & 15, z & 15)) as i32;
                        (l >> 4, l & 15)
                    }
                    None => (sky_default, 0),
                }
            }
        };
        let biome = self.world.biome_at(cam.eye.x.floor() as i32, cam.eye.z.floor() as i32);
        let (temperature, rainfall) = mc_world::gen_biomes::BIOMES.iter().find(|b| b.0 == biome).map_or((0.8, 0.4), |b| (b.2, b.3));
        let shader_in = mc_render::shaderpack::ShaderInputs {
            temperature,
            rainfall,
            eye_brightness: [eye_light.1 * 16, eye_light.0 * 16],
            eye_in_water: crate::camera::eyes_in_water(&self.world, &self.player) as i32,
            world: self.atmos.world,
            pt: alpha as f32,
            far: cam.view_distance,
            sky_color: atm.sky_color,
            screen_brightness: self.menu.settings.gamma as f32,
            held_item_id: -1,
            ..Default::default()
        };
        let blur = self.lz_blur_radius();
        let rear_view = self.rear_draw(gui_scale, size);
        let far = self.far_frame();
        let abate_luz = self.abate_fx.luz(&abate_vista);
        let abate_lote = self.abate_fx.desenhar(&abate_vista);
        // A luz do quadro é uma só: a mais forte entre a da explosão, a do buraco negro e a do abate.
        let forca = |l: &mc_render::LuzPontual| l.cor.iter().sum::<f32>();
        let luz = [self.explosao_fx.luz(&explosao_vista), self.buraco_fx.luz(&buraco_vista), abate_luz].into_iter().flatten().max_by(|a, b| forca(a).total_cmp(&forca(b)));
        let mut lentes = [mc_render::lente::Lente::default(); crate::buraco_negro::MAX_BURACOS];
        let n_lentes = self.buraco_fx.lentes(&buraco_vista, &mut lentes);
        let frame = Frame { far: far.as_ref(), rear_view, blur, shader: Some(&shader_in), cam: &cam, hand: hand.as_ref(), sky: &sky, sky_draws: atm.sky_draws.as_slice(), weather_draws: atm.weather_draws.as_slice(), late_draws: atm.late_draws.as_slice(), models: &models, additive: &self.entities.additive, overlay: &self.entities.overlay, labels: &self.entities.labels, front: front.clone(), overlay_far: self.entities.overlay_far, particles: &particles, ui: &self.ui, gui_scale, crosshair, gui_models: gui_models.as_ref(), visible: visible.as_ref(), luz, lentes: &lentes[..n_lentes], abate: abate_lote };
        let t = Instant::now();
        // MINE_RS_PRINT_DIR (testes no modo fora da tela): o arquivo "pedido" com um nome vira <nome>.png lido da GPU.
        let foto = self.test.as_ref().filter(|t| t.congelado(self.hud.ticks) && t.parado_ha >= QUADROS_ANTES_DA_FOTO).and_then(|t| t.fotos.front()).map(|f| f.1.clone());
        if let (Some(dir), Some(r)) = (&self.print_dir, &mut self.renderer) {
            if let Ok(nome) = std::fs::read_to_string(dir.join("pedido")) {
                let _ = std::fs::remove_file(dir.join("pedido"));
                r.pedido_print = Some(dir.join(format!("{}.png", nome.trim())));
            }
            if let Some(nome) = &foto {
                r.pedido_print = Some(dir.join(format!("{nome}.png")));
            }
        }
        if let Some(r) = &mut self.renderer {
            if let Err(e) = r.render(&frame) {
                self.exit_reason = Some(format!("erro de vídeo: {e}"));
                el.exit();
                return;
            }
        }
        self.particle_batch = particles;
        if let Some(i) = lines_at {
            self.fishing_geo = std::mem::take(&mut models[i].geo);
        }
        if let Some(v) = visible {
            self.bfs.reciclar(v);
        }
        if let Some(t) = &mut self.test {
            if congelado {
                t.parado_ha += 1;
            }
            if foto.is_some() {
                t.fotos.pop_front();
                t.parado_ha = 0;
                if t.fotos.is_empty() {
                    el.exit();
                }
            }
        }
        // RearView.render: o espelho para o próximo quadro, com o céu e a luz deste.
        self.render_rear_view(&sky, [atm.sky_draws.as_slice(), atm.weather_draws.as_slice(), atm.late_draws.as_slice()], gui_scale, alpha as f32);
        // As listas do céu voltam para a atmosfera: o próximo quadro reaproveita a memória delas.
        self.atmos.reciclar(atm.sky_draws, atm.weather_draws, atm.late_draws);
        // render = só o trabalho da CPU; o tempo parado esperando a GPU vai para espera_gpu.
        let espera = self.renderer.as_ref().map_or(0, |r| r.espera_gpu.as_micros());
        self.prof.add(9, t);
        self.prof.mover(9, 10, espera);
        self.load_font_pages();

        if let Some(r) = self.renderer.as_ref().filter(|_| self.prof.on) {
            self.prof.add_render(r.cpu.tirar());
        }
        self.prof.fim_quadro(t_quadro);
        self.hud.frames.add(self.last_frame.elapsed().as_nanos() as u64);
        self.last_frame = Instant::now();
        self.fps_frames += 1;
        let elapsed = self.fps_timer.elapsed().as_secs_f32();
        if elapsed >= 1.0 {
            let fps = (self.fps_frames as f32 / elapsed).round();
            self.fps = fps as u32;
            // Título: só os quadros por segundo e a memória do processo (VmRSS; no Windows, o conjunto de trabalho).
            if let Some(w) = &self.window {
                let ram = crate::debug_overlay::memory().0 / (1024 * 1024);
                w.set_title(&format!("{fps} FPS · {ram} MB RAM"));
            }
            if cfg!(target_os = "android") {
                if let Some(r) = &mut self.renderer {
                    let i = r.tirar_info_tela();
                    let ms = |d: Duration| d.as_secs_f32() * 1000.0;
                    let media = if i.apresentados > 0 { ms(i.espera_total) / i.apresentados as f32 } else { 0.0 };
                    self.linha_tela = format!(
                        "Tela {} Hz: {}/s na tela, espera {:.1} ms (máx {:.1}), {}",
                        i.hz.map_or("?".to_string(), |h| format!("{h:.0}")),
                        (i.apresentados as f32 / elapsed).round(),
                        media,
                        ms(i.espera_max),
                        if i.desacoplado { "cópia" } else { "direto" },
                    );
                }
            }
            #[cfg(target_os = "android")]
            if self.hud.show_debug && self.linhas_android.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                let janela = self.renderer.as_ref().map_or((0, 0), |r| r.size());
                self.linhas_android = (crate::android_info::pedir(janela), Some(Instant::now()));
            }
            self.fps_frames = 0;
            self.chunk_updates_shown = self.chunk_updates;
            self.chunk_updates = 0;
            self.fps_timer = Instant::now();
        }
    }
}


impl Game {
    /// Carrega no atlas as páginas unicode que o texto pediu.
    fn load_font_pages(&mut self) {
        let wanted: Vec<u8> = self.ui.font.wanted.iter().copied().collect();
        for page in wanted {
            let Some(slot) = self.ui.font.page_slot() else { break };
            let (x, y) = Font::page_origin(slot);
            match load_unicode_page(&mut self.jar, page) {
                Some(img) if img.width() == 256 && img.height() == 256 => {
                    if let Some(r) = &mut self.renderer {
                        r.write_ui(x, y, 256, 256, img.as_raw());
                    }
                    self.ui.font.page_loaded(page, slot);
                }
                _ => {
                    self.ui.font.wanted.remove(&page);
                }
            }
        }
    }
}

impl Game {
    fn eye(&self) -> DVec3 {
        self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0)
    }

    /// `EntityPlayerSP.swingItem`: anima o braço e manda o C0A.
    fn swing(&mut self) {
        self.pet_golpe = true;
        self.player.swing_item();
        self.send(serverbound::swing());
    }

    /// `ItemStack.useItemRightClick` dos itens com ação (comer, beber, defender, arco).
    fn start_item_use(&mut self, held: &mc_protocol::nbt::Slot) {
        // `ItemWritableBook.onItemRightClick` -> `displayGUIBook`: o livro e pena abre o editor no cliente.
        if held.id == crate::gui_special::WRITABLE_BOOK && !self.player.spectator {
            let slot = 36 + self.hud.selected as usize;
            self.inv.open_book(held.clone(), true, self.name.clone(), slot);
            self.set_grab(false);
            return;
        }
        let Some(&(_, action, dur, always)) = crate::item_use::ITEM_USE.iter().find(|u| u.0 == held.id) else { return };
        let p = &self.player;
        let ok = match action {
            // ItemFood: `canEat` (fome ou sempre comestível, e não invulnerável).
            UseAction::Eat => (always || p.food_level < 20) && !p.invulnerable,
            // Poção de arremesso é atirada, não bebida.
            UseAction::Drink => !(held.id == 373 && held.damage & SPLASH_POTION != 0),
            UseAction::Block => true,
            // ItemBow: criativo ou com flecha no inventário.
            UseAction::Bow => p.creative || self.inv.player.iter().flatten().any(|s| s.id == 262),
        };
        if ok {
            self.player.item_use = Some(crate::physics::ItemUse { action, max_duration: dur, count: dur });
            self.use_slot = Some((self.hud.selected, held.id, held.damage));
        }
    }

    /// S2F/S30 da janela 0 no slot da mão: o Java põe um `ItemStack` novo ali, e o `EntityPlayer.onUpdate` compara
    /// o objeto (`itemstack == itemInUse`), então o uso para mesmo que o item seja igual (`clearItemInUse`, sem
    /// pacote). É assim que o uso acaba quando o servidor cancela o consumo e só reenvia o slot, sem o status 9.
    fn mao_reescrita_pelo_servidor(&mut self) {
        self.player.clear_item_use();
        self.use_slot = None;
    }

    /// `EntityPlayer.onItemUseFinish` no cliente: comida some uma da pilha, poção vira frasco (fora do criativo).
    fn finish_item_use(&mut self) {
        self.use_slot = None;
        if self.hud.gamemode == 1 {
            return;
        }
        let slot = 36 + self.hud.selected as usize;
        let Some(Some(s)) = self.inv.player.get(slot) else { return };
        let (id, count) = (s.id, s.count);
        let Some(&(_, action, _, _)) = crate::item_use::ITEM_USE.iter().find(|u| u.0 == id) else { return };
        match action {
            // ItemPotion: a pilha de uma vira o frasco vazio (objeto novo); o leite (balde) vira balde.
            UseAction::Drink if count <= 1 => {
                let (id, damage) = if id == 335 { (325, 0) } else { (374, 0) };
                self.inv.player[slot] = Some(mc_protocol::nbt::Slot { id, count: 1, damage, nbt: None, raw_nbt: Vec::new() });
            }
            UseAction::Eat | UseAction::Drink => self.take_one_held(),
            _ => {}
        }
    }

    fn held(&self) -> Option<mc_protocol::nbt::Slot> {
        self.inv.hotbar(self.hud.selected).cloned()
    }

    /// `Minecraft.middleClickMouse` + `ForgeHooks.onPickBlock`: o item do bloco mirado (`getPickBlock`, tabela
    /// gerada do Java). Na hotbar, troca para ele; no criativo, sem ele na hotbar, vai para o primeiro slot vazio
    /// da hotbar (senão o da mão) e sai o C10. Mirar entidade (só no criativo) não foi portado.
    fn middle_click_mouse(&mut self) {
        let Some(hit) = self.target.filter(|_| self.target_entity.is_none()) else { return };
        let state = self.world.block(hit.pos.0, hit.pos.1, hit.pos.2);
        if state == 0 {
            return;
        }
        let pick = &crate::gen_pick_block::PICK_BLOCK;
        let Ok(k) = pick.binary_search_by_key(&state, |r| r.0) else { return };
        let (_, item, damage) = pick[k];
        // isItemEqual + areItemStackTagsEqual: mesmo item e dano, sem NBT.
        let same = |s: &Option<mc_protocol::nbt::Slot>| s.as_ref().is_some_and(|s| s.id == item && s.damage == damage && s.nbt.is_none());
        if let Some(x) = (0..9).find(|x| same(&self.inv.player[36 + x])) {
            self.hud.selected = x as u8;
            return;
        }
        if self.hud.gamemode != 1 {
            return;
        }
        // InventoryPlayer.getFirstEmptyStack: hotbar (36-44) e depois o resto (9-35); fora da hotbar, a mão.
        let empty = (36..45).chain(9..36).find(|&i| self.inv.player[i].is_none());
        let slot = match empty {
            Some(i) if i >= 36 => (i - 36) as u8,
            _ => self.hud.selected,
        };
        let stack = mc_protocol::nbt::Slot { id: item, count: 1, damage, nbt: None, raw_nbt: Vec::new() };
        self.inv.set_slot(0, 36 + slot as i16, Some(stack.clone()));
        self.hud.selected = slot;
        self.send(crate::container_net::creative_slot(36 + slot as i16, Some(&stack)));
    }

    /// `EntityPlayer.getBreakSpeed` / `ForgeHooks.blockStrength` do bloco para o jogador agora.
    fn relative_hardness(&self, state: u16) -> f32 {
        let held = self.held();
        let helmet_aqua = self.inv.player.get(5).and_then(|s| s.as_ref()).is_some_and(|h| h.enchantment_level(6) > 0);
        let in_water = crate::camera::eyes_in_water(&self.world, &self.player) && !helmet_aqua;
        let amp = |id| self.hud.effects.get(id).map(|e| e.amplifier);
        let mods = interact::DigMods { efficiency: held.as_ref().map_or(0, |h| h.enchantment_level(32)), haste: amp(3), fatigue: amp(4) };
        // `mod_quebrarapido`: o multiplicador entra depois do cálculo vanilla (1.0 = vanilla).
        interact::break_speed(state >> 4, held.map(|h| h.id), self.player.on_ground, in_water, mods)
    }

    /// `World.extinguishFire` (o `clickBlockCreative`): o fogo na face clicada apaga com o som 1004.
    fn extinguish_fire(&mut self, pos: (i32, i32, i32), face: u8) -> bool {
        let d = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][face.min(5) as usize];
        let f = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
        if self.world.block(f.0, f.1, f.2) >> 4 != 51 {
            return false;
        }
        self.world.set_block(f.0, f.1, f.2, 0);
        self.tiles.block_changed(f.0, f.1, f.2, 0);
        if let Some(s) = crate::sound::effect_sound(1004, f, 0, &mut rand::thread_rng()) {
            self.sound.play(&s.name, s.volume, s.pitch, s.pos);
        }
        true
    }

    /// `Minecraft.runTick`, a parte dos cliques: o [`crate::controle::Controle`] com o jogo como mundo.
    fn tick_cliques(&mut self) {
        let tela = self.tela_aberta();
        if tela {
            // displayGuiScreen(tela) -> setIngameNotInFocus -> unPressAllKeys, venha a tela de onde vier.
            self.controle.teclas.soltar_tudo();
        }
        let s = &self.menu.settings;
        self.controle.teclas.definir(s.key("key.attack"), s.key("key.use"), s.key("key.pickItem"));
        let usar = self.controle.teclas.usar;
        if usar.fila() > 0 || (usar.is_key_down() && !tela) {
            self.diag_click(if usar.fila() > 0 { "fila" } else { "segurado" }, usar.fila(), !tela && self.grabbed);
        }
        // A tela que o jogador abriu pelas teclas do runTick (inventário, chat, Esc) abre no meio do bloco de teclas:
        // este tick ainda roda com as teclas soltas (solta o item em uso e desiste da quebra). As que vêm da rede, da
        // morte ou do fim do tick (menu de módulos) já valem desde o começo.
        let tela_no_inicio = tela && !std::mem::take(&mut self.tela_pelo_jogador);
        let mut c = std::mem::take(&mut self.controle);
        c.tick(self, tela_no_inicio);
        self.controle = c;
    }

    /// Um botão do mouse sem tela aberta (`Minecraft.runTick`): `KeyBinding.setKeyBindState(botão - 100, estado)` e,
    /// no aperto, `onTick` (a fila que o `runTick` processa). Um aperto sem o foco do jogo chama o
    /// `setIngameFocus`, que põe o `leftClickCounter` em 10000: esse clique não bate (o direito usa o item na hora).
    /// `lw` é o código do LWJGL (-100 esquerdo, -99 direito, -98 meio, -97 e -96 os laterais).
    /// Clique no próprio pet (só visual, nenhum pacote): vale com a mão vazia e a mira fora de qualquer entidade,
    /// para nunca comer um golpe, um bloco ou um item no meio do jogo. A Caixa de Som abre a tela de música.
    fn clique_no_pet(&mut self, esquerdo: bool) -> bool {
        if !self.pet.clique || self.target_entity.is_some() || self.held().is_some() || self.player.spectator {
            return false;
        }
        let olho = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
        if !self.pets.clique(olho, interact::look_vector(self.player.pitch, self.player.yaw), crate::pets::ALCANCE_DO_CLIQUE, esquerdo) {
            return false;
        }
        if self.pets.id_vivo() == Some("caixa_de_som") {
            self.abrir_musica();
        }
        true
    }

    /// Abre a tela de música da Caixa de Som. Ela ocupa o lugar de tela do menu do LzTweaks (`Screen::LzModules`):
    /// com `musica` presente, é ela que desenha e recebe mouse e teclado.
    fn abrir_musica(&mut self) {
        if self.mush_fonts.is_none() {
            self.mush_fonts = crate::mush::MushFonts::load();
        }
        if self.mush_fonts.is_none() || self.lz_menu.is_some() {
            return;
        }
        self.musica = Some(Box::default());
        self.spot.ritmo(crate::spot::Ritmo::Tela);
        self.menu.show(crate::menu::Screen::LzModules);
        self.set_grab(false);
    }

    fn fechar_musica(&mut self) {
        self.musica = None;
        self.menu.screen = crate::menu::Screen::None;
        self.set_grab(true);
    }

    fn musica_sai(&mut self, sai: crate::spot_gui::Sai) {
        use crate::spot_gui::Sai;
        match sai {
            Sai::Nada => {}
            Sai::Fechar => self.fechar_musica(),
            Sai::Pedir(p) => self.spot.pedir(p),
            Sai::AbrirPlayer => {
                if let Some(url) = crate::spot::player() {
                    crate::desktop::open_url(&url);
                }
            }
        }
    }

    fn draw_musica(&mut self, w: f32, h: f32, gui_scale: f32) {
        let Some(mut tela) = self.musica.take() else { return };
        if let (Some(f), Some(r)) = (&mut self.mush_fonts, &mut self.renderer) {
            for font in [&mut f.bold, &mut f.font, &mut f.small] {
                if let Some((x, y, pw, ph, rgba)) = font.build(gui_scale.round().max(1.0) as u32, r.ui_scale(), r.ui_generation()) {
                    r.write_ui_physical(x, y, pw, ph, &rgba);
                }
            }
            // A capa da faixa vai para uma vaga de ícone do atlas da interface quando muda.
            let (rev, pixels) = self.spot.com_estado(|e| (e.capa_rev, e.capa.clone().filter(|_| self.spot_capa.map(|c| c.1) != Some(e.capa_rev))));
            if let Some(px) = pixels.filter(|p| p.len() == (crate::spot::CAPA * crate::spot::CAPA * 4) as usize) {
                let vaga = match self.spot_capa {
                    Some((vaga, _)) => vaga,
                    None => {
                        let vaga = self.next_favicon;
                        self.next_favicon -= 1;
                        vaga
                    }
                };
                let (x, y) = mc_render::items::icon_origin(vaga);
                r.write_ui(x, y, crate::spot::CAPA, crate::spot::CAPA, &px);
                self.spot_capa = Some((vaga, rev));
            }
        }
        let mut sai = crate::spot_gui::Sai::Nada;
        if let Some(fonts) = &self.mush_fonts {
            let capa = self.spot_capa.map(|(vaga, _)| {
                let (x, y) = mc_render::items::icon_origin(vaga);
                (x as f32, y as f32, crate::spot::CAPA as f32)
            });
            let (ui, mouse, no_mundo) = (&mut self.ui, self.inv.mouse, self.spawned);
            sai = self.spot.com_estado(|e| tela.draw(ui, fonts, w, h, gui_scale, mouse, e, capa, no_mundo));
        }
        self.musica = Some(tela);
        self.musica_sai(sai);
    }

    fn botao_do_jogo(&mut self, lw: i32, pressed: bool) {
        use crate::keybind::MOUSE_ESQUERDO;
        if pressed && self.grabbed && self.spawned && (lw == MOUSE_ESQUERDO || lw == MOUSE_ESQUERDO + 1) && self.clique_no_pet(lw == MOUSE_ESQUERDO) {
            return;
        }
        // Espectador: o botão do meio vai para o menu de espectador (sem o KeyBinding.onTick).
        if self.hud.gamemode == 3 && lw == MOUSE_ESQUERDO + 2 {
            self.controle.teclas.estado(lw, pressed);
        } else {
            self.controle.teclas.evento(lw, pressed);
        }
        self.diag_tecla(lw, pressed);
        if pressed && !self.grabbed {
            self.set_grab(true);
            if self.grabbed {
                self.captura.capturou_com(lw);
            }
        }
        // Os outros botões valem para as teclas da hotbar ligadas a eles.
        if pressed && self.spawned && lw != MOUSE_ESQUERDO && lw != MOUSE_ESQUERDO + 1 {
            if let Some(n) = (1..=9).position(|i| self.menu.settings.key(&format!("key.hotbar.{i}")) == lw) {
                if self.hud.gamemode != 3 {
                    self.select_slot(n as u8);
                }
            }
        }
    }

    /// `currentScreen != null`: menu, inventário/baú, chat (e a cama, que é um chat).
    fn tela_aberta(&self) -> bool {
        self.menu.screen != crate::menu::Screen::None || self.inv.is_open() || self.hud.chat_open
    }

    /// Diagnóstico do botão de ataque preso: cada aperto e soltura da tecla de ataque, com a captura e a quebra.
    fn diag_tecla(&self, codigo: i32, apertou: bool) {
        if codigo == 0 || codigo != self.controle.teclas.ataque.codigo {
            return;
        }
        self.diag_cliques.log(format!(
            "{} {} ataque-{} | capturado {} tela {} batendo {}",
            self.caixa.tick(),
            self.caixa.ms(),
            if apertou { "apertou" } else { "soltou" },
            self.grabbed as u8,
            self.tela_aberta() as u8,
            self.controle.batendo() as u8,
        ));
    }

    /// Uma linha do diagnóstico do clique direito com o estado que decide o que o clique faz.
    fn diag_click(&self, evento: &str, fila: u32, ativo: bool) {
        let usando = self.player.is_using_item();
        let c = &self.controle;
        let mira = match (self.target_entity, self.target) {
            (Some((id, _)), _) => format!("entidade {id}"),
            (None, Some(h)) => format!("bloco {:?} face {} id {}", h.pos, h.face, self.world.block(h.pos.0, h.pos.1, h.pos.2) >> 4),
            (None, None) => "nada".into(),
        };
        let item = self.held().map_or("mão vazia".to_string(), |h| format!("{}:{}x{}", h.id, h.damage, h.count));
        self.diag_cliques.log(format!(
            "{} {} {evento} | fila {fila} segurado {} usando {usando} ativo {ativo} batendo {} atraso {} pitch {:.1} mira {mira} item {item}",
            self.caixa.tick(), self.caixa.ms(), c.teclas.usar.is_key_down() as u8, c.batendo() as u8, c.atraso_direito(),
            self.player.pitch,
        ));
    }

    /// Vigia da fireball (`crate::diag_cliques`): o C08 mandado com ela, o estado do jogador, o que o servidor sabe
    /// dele (último C04/C05/C06) e as contas que o Spigot faz com esse clique: no C08 do ar, o raio só de blocos do
    /// olho do servidor (se acerta bloco, não há RIGHT_CLICK_AIR e a fireball não sai); no C08 do bloco, o alcance
    /// olho-canto (recusa > 36) e pés-centro (recusa >= 64) e os ticks desde o último S08 (checkMovement).
    fn diag_fogo_c08(&self, p: &[u8]) {
        let tick = self.caixa.tick();
        let pl = &self.player;
        let no_bloco = p.get(9).is_some_and(|&f| f != 255);
        let contagem = p.get(12).copied().unwrap_or(0);
        let hex: String = p.iter().map(|b| format!("{b:02x}")).collect();
        let (srv_pos, srv_rot) = self.diag_cliques.servidor();
        let olho_srv = srv_pos.map(|s| s + DVec3::new(0.0, pl.eye_height(), 0.0));
        let mira = match (self.target_entity, self.target) {
            (Some((id, _)), _) => {
                let e = self.entities.list.get(&id);
                let tipo = match e.map(|e| &e.kind) {
                    Some(crate::entities::Kind::Object { kind, .. }) => format!("objeto {kind}"),
                    Some(crate::entities::Kind::Mob(m)) => format!("mob {m}"),
                    Some(crate::entities::Kind::Player { .. }) => "jogador".into(),
                    None => "?".into(),
                };
                let dist = e.map_or(-1.0, |e| e.pos.distance(self.eye()));
                let idade = self.diag_cliques.idade_bola(id, tick).map_or("-".to_string(), |i| i.to_string());
                format!("entidade {id} {tipo} dist {dist:.2} idade {idade}")
            }
            (None, Some(h)) => format!("bloco {:?} face {} id {}", h.pos, h.face, self.world.block(h.pos.0, h.pos.1, h.pos.2) >> 4),
            (None, None) => "nada".into(),
        };
        let contas = match (olho_srv, srv_pos, srv_rot) {
            (Some(o), Some(s), _) if no_bloco => {
                // BlockPos.fromLong: x 26 bits, y 12, z 26.
                let v = i64::from_be_bytes(p[1..9].try_into().unwrap_or([0; 8]));
                let (bx, by, bz) = ((v >> 38) as f64, ((v << 26) >> 52) as f64, ((v << 38) >> 38) as f64);
                let canto = (o.x - bx).powi(2) + (o.y - by).powi(2) + (o.z - bz).powi(2);
                let centro = s.distance_squared(DVec3::new(bx + 0.5, by + 0.5, bz + 0.5));
                format!("olho-canto2 {canto:.2} pes-centro2 {centro:.2}")
            }
            (Some(o), _, Some((yaw, pitch))) => match interact::tracar(&self.world, &self.table, o, o + interact::look_vector(pitch, yaw) * 4.5).acerto {
                Some(h) => format!("raio-servidor bloco {:?} face {}", h.pos, h.face),
                None => "raio-servidor ar".into(),
            },
            _ => "servidor sem posição".into(),
        };
        let srv = match (srv_pos, srv_rot) {
            (Some(s), Some((yaw, pitch))) => format!("{:.4} {:.4} {:.4} yaw {yaw:.2} pitch {pitch:.2}", s.x, s.y, s.z),
            _ => "?".into(),
        };
        let s08 = self.diag_cliques.desde_s08(tick).map_or("-".to_string(), |t| t.to_string());
        self.diag_cliques.fogo_c08(
            tick,
            contagem,
            format!(
                "{tick} {} fogo-c08 | {} n {contagem} hex {hex} | pos {:.4} {:.4} {:.4} olho {:.4} yaw {:.2} pitch {:.2} corre {} agacha {} chao {} | servidor {srv} | s08 ha {s08} | mira {mira} | {contas}",
                self.caixa.ms(),
                if no_bloco { "bloco" } else { "ar" },
                pl.pos.x,
                pl.pos.y,
                pl.pos.z,
                pl.pos.y + pl.eye_height(),
                pl.yaw,
                pl.pitch,
                pl.sprinting as u8,
                pl.sneaking as u8,
                pl.on_ground as u8,
            ),
        );
    }

    /// `EntityPlayer.onUpdate`: o item em uso tem que continuar sendo o da mão; senão `clearItemInUse` (sem pacote).
    fn clear_changed_item_use(&mut self) {
        if !self.player.is_using_item() {
            return;
        }
        let now = (self.hud.selected, self.held().map(|h| (h.id, h.damage)));
        if self.use_slot.map(|(s, id, d)| (s, Some((id, d)))) != Some(now) {
            self.player.item_use = None;
            self.use_slot = None;
        }
    }

    /// `EntityPlayer.attackTargetEntityWithCurrentItem` no cliente (o `PlayerControllerMP.attackEntity` do
    /// [`crate::controle`] já mandou o C02 e só chama fora do espectador): o freio de 0,6 da corrida e as partículas.
    fn attack_target_entity_with_current_item(&mut self, id: i32) {
        use crate::entities::Kind;
        if self.buraco.ligado {
            self.buraco_fx.golpes.golpe(id, self.hud.ticks);
        }
        self.caixa.registrar(crate::caixa_preta::Registro::Ataque { tick: self.caixa.tick(), alvo: id, corria: self.player.sprinting });
        self.abate_fx.golpe(id, self.hud.ticks);
        // Features.attack (AttackEntityEvent): alcance do olho até o ponto mirado e o alvo do combo.
        if let Some(e) = self.entities.list.get(&id) {
            let eye = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
            let reach = self.target_entity.filter(|t| t.0 == id).map(|(_, at)| (e.pos + at - eye).length());
            self.lz_feat.attack(id, e.hurt_time, reach);
        }
        // Features.attack (Partículas de golpe): crits - 1 emissores de CRIT e o de CRIT_MAGIC no alvo.
        if let Some((crits, sharp)) = self.lz.particles.filter(|_| self.entities.list.contains_key(&id)) {
            self.particles.setting = self.menu.settings.particles;
            for _ in 1..crits {
                penv!(self, env, { self.particles.emit_at_entity(&env, id, 9) });
            }
            if sharp {
                penv!(self, env, { self.particles.emit_at_entity(&env, id, 10) });
            }
        }
        let Some(e) = self.entities.list.get(&id) else { return };
        let held = self.held();
        let level = |ench: i32| held.as_ref().map_or(0, |h| h.enchantment_level(ench));
        // EnchantmentHelper.getModifierForCreature: afiação sempre, julgamento em mortos-vivos, ruína em artrópodes.
        let (undead, arthropod) = match e.kind {
            Kind::Mob(51 | 54 | 57 | 64) => (true, false),
            Kind::Mob(52 | 59 | 60 | 67) => (false, true),
            _ => (false, false),
        };
        let f1 = level(16) as f32 * 1.25 + if undead { level(17) as f32 * 2.5 } else { 0.0 } + if arthropod { level(18) as f32 * 2.5 } else { 0.0 };
        // getKnockbackModifier + 1 correndo.
        let i = level(19) + self.player.sprinting as i32;
        // `if (f > 0.0F || f1 > 0.0F)`: com o dano de ataque zerado pelo servidor (S20) e sem encantamento de dano, o
        // Java pula o golpe inteiro no cliente: não freia 0,6, não desliga a corrida, sem partículas nem desgaste.
        if !golpe_tem_efeito(self.player.attack_damage, f1) {
            return;
        }
        let living = matches!(e.kind, Kind::Player { .. } | Kind::Mob(_));
        let p = &self.player;
        let crit = p.fall_distance > 0.0 && !p.on_ground && !p.on_ladder(&self.world) && !p.in_water && !p.blindness && p.riding.is_none() && living;
        // attackEntityFrom no mundo do cliente: EntityOtherPlayerMP, barco, carrinho, cristal, bola de fogo e os
        // pendurados devolvem true; os vivos (EntityLivingBase com isRemote) devolvem false.
        use crate::naovivas::{BOAT, CRYSTAL, ITEM_FRAME, LARGE_FIREBALL, LEASH_KNOT, MINECART, PAINTING};
        let hit = match e.kind {
            Kind::Player { .. } => true,
            Kind::Object { kind, .. } => matches!(kind, BOAT | MINECART | CRYSTAL | LARGE_FIREBALL | ITEM_FRAME | LEASH_KNOT | PAINTING),
            Kind::Mob(_) => false,
        };
        // hitEntity só no EntityLivingBase: dos que devolvem true no cliente, só o outro jogador.
        let living_hit = matches!(e.kind, Kind::Player { .. });
        if !hit {
            return;
        }
        if i > 0 {
            self.player.freio_do_golpe();
        }
        // onCriticalHit / onEnchantmentCritical: as partículas no alvo, como o S0B 4 e 5.
        self.particles.setting = self.menu.settings.particles;
        if crit {
            penv!(self, env, { self.particles.emit_at_entity(&env, id, 9) });
        }
        if f1 > 0.0 {
            penv!(self, env, { self.particles.emit_at_entity(&env, id, 10) });
        }
        if living_hit {
            if let Some(h) = held {
                self.wear_held(hit_wear(h.id));
            }
        }
    }

    /// `ItemStack.damageItem` na pilha da mão. É o objeto do Java (vale também para o `itemToRender`), então o S2F
    /// que o servidor manda depois com o mesmo dano não re-equipa. Não gasta no criativo nem com `Unbreakable`;
    /// cada ponto pode ser salvo pelo `Unbreaking` (`rand.nextInt(nível + 1) > 0`, sorteio do cliente como o
    /// `getRNG` do jogador); passando do máximo, a pilha acaba (`destroyCurrentEquippedItem`).
    fn wear_held(&mut self, amount: i32) {
        use rand::Rng;
        if amount <= 0 || self.hud.gamemode == 1 {
            return;
        }
        let slot = 36 + self.hud.selected as usize;
        let Some(Some(s)) = self.inv.player.get_mut(slot) else { return };
        let max = crate::containers::max_damage(s.id);
        let unbreakable = s.nbt.as_ref().and_then(|n| n.get("Unbreakable")).and_then(mc_protocol::nbt::Nbt::number).is_some_and(|v| v != 0);
        if max <= 0 || unbreakable {
            return;
        }
        let level = s.enchantment_level(UNBREAKING);
        let mut rng = rand::thread_rng();
        let saved = (0..amount).filter(|_| level > 0 && rng.gen_range(0..=level) > 0).count() as i32;
        let amount = amount - saved;
        if amount <= 0 {
            return;
        }
        let damage = s.damage as i32 + amount;
        if damage > max {
            self.inv.player[slot] = None;
        } else {
            s.damage = damage as i16;
        }
        let held = self.held();
        self.first_person.local_change(held.as_ref(), self.hud.selected);
    }

    /// `PlayerControllerMP.onPlayerDestroyBlock`: o bloco some no cliente na hora, com as partículas e o som
    /// do `playAuxSFX(2001)` (o servidor manda o 2001 para os outros, não para quem quebrou).
    fn destroy_block(&mut self, pos: (i32, i32, i32), state: u16) {
        self.particles.setting = self.menu.settings.particles;
        penv!(self, env, { self.particles.block_destroy(&env, pos, state) });
        if let Some(t) = crate::sound::block_sound(state >> 4) {
            let at = DVec3::new(pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5);
            self.sound.play(&t.break_sound(), (t.volume() + 1.0) / 2.0, t.frequency() * 0.8, at);
        }
        self.bloco_perto(pos, 0, true);
        self.world.set_block(pos.0, pos.1, pos.2, 0);
        self.tiles.block_changed(pos.0, pos.1, pos.2, 0);
        // ItemStack.onBlockDestroyed fora do criativo (o wear_held já ignora o criativo).
        if let Some(h) = self.held() {
            self.wear_held(block_wear(h.id, state >> 4));
        }
    }

    /// `ItemBlock.canPlaceBlockOnSide` + o destino do `onItemUse`, só para os blocos do caminho genérico
    /// (`getMetadata` + `getStateFromMeta`, sem `onBlockPlaced` próprio): `Ok(None)` = bloco sem previsão (o
    /// servidor decide), `Err(())` = não cabe, `Ok(Some((pos, estado)))` = cabe ali.
    #[allow(clippy::type_complexity)]
    fn item_block_target(&self, hit: interact::Hit, held: &mc_protocol::nbt::Slot) -> Result<Option<((i32, i32, i32), u16)>, ()> {
        if held.count == 0 || !(1..256).contains(&held.id) {
            return Ok(None);
        }
        let id = held.id as u16;
        let Some(meta) = place_meta(id, held.damage as u16 & 15, hit.face) else { return Ok(None) };
        // Block.isReplaceable do bloco clicado; senão vai para o lado da face.
        let clicked = self.world.block(hit.pos.0, hit.pos.1, hit.pos.2);
        if clicked >> 4 == 175 {
            return Ok(None);
        }
        let pos = if replaceable_clicked(clicked) {
            hit.pos
        } else {
            let d = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][hit.face.min(5) as usize];
            (hit.pos.0 + d.0, hit.pos.1 + d.1, hit.pos.2 + d.2)
        };
        // World.setBlockState fora de 0..256 falha; o servidor também recusa.
        if !(0..256).contains(&pos.1) {
            return Err(());
        }
        // World.canBlockBePlaced: material substituível e nenhuma entidade (preventEntitySpawning) na caixa.
        if !replaceable_material(self.world.block(pos.0, pos.1, pos.2) >> 4) {
            return Err(());
        }
        let (lo, hi) = (DVec3::new(pos.0 as f64, pos.1 as f64, pos.2 as f64), DVec3::new(pos.0 as f64 + 1.0, pos.1 as f64 + 1.0, pos.2 as f64 + 1.0));
        let hits = |min: DVec3, max: DVec3| max.x > lo.x && min.x < hi.x && max.y > lo.y && min.y < hi.y && max.z > lo.z && min.z < hi.z;
        if hits(self.player.bb.min, self.player.bb.max) {
            return Err(());
        }
        for (eid, e) in &self.entities.list {
            if Some(*eid) == self.entities.own_id || e.dead || !prevents_spawning(&e.kind) {
                continue;
            }
            let (w, h) = e.size();
            let half = w as f64 / 2.0;
            if hits(e.pos - DVec3::new(half, 0.0, half), e.pos + DVec3::new(half, h as f64, half)) {
                return Err(());
            }
        }
        Ok(Some((pos, id << 4 | meta)))
    }

    /// Troca um bloco do mundo do cliente (previsão local, S22/S23 ou explosão). As seções que mudaram ficam
    /// marcadas para a malha ser refeita no mesmo quadro quando estão perto do jogador (`schedule_meshes`).
    /// Caixa-preta: os estados de 3 x 4 x 3 blocos em volta de `pos` (um abaixo dos pés até um acima da cabeça).
    fn blocos_em_volta(&self, pos: DVec3) -> crate::caixa_preta::Registro {
        let canto = [crate::mth::floor(pos.x) - 1, crate::mth::floor(pos.y) - 1, crate::mth::floor(pos.z) - 1];
        let mut estados = [0u16; crate::caixa_preta::VOLTA];
        let mut i = 0;
        for dx in 0..3 {
            for dy in 0..4 {
                for dz in 0..3 {
                    estados[i] = self.world.block(canto[0] + dx, canto[1] + dy, canto[2] + dz);
                    i += 1;
                }
            }
        }
        crate::caixa_preta::Registro::Blocos { tick: self.caixa.tick(), canto, estados }
    }

    /// Caixa-preta: um bloco que muda a até [`BLOCO_PERTO`] blocos do jogador (previsto pelo cliente ou do servidor).
    fn bloco_perto(&self, pos: (i32, i32, i32), estado: u16, previsto: bool) {
        let c = DVec3::new(pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5);
        if self.spawned && c.distance_squared(self.player.pos) <= BLOCO_PERTO * BLOCO_PERTO {
            self.caixa.registrar(crate::caixa_preta::Registro::Bloco { tick: self.caixa.tick(), pos: [pos.0, pos.1, pos.2], estado, previsto });
        }
    }

    fn set_client_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.world.block(x, y, z) == state || !self.world.is_loaded(x, z) || !(0..256).contains(&y) {
            return;
        }
        self.world.set_block(x, y, z, state);
        self.tiles.block_changed(x, y, z, state);
        self.far.column_changed(x >> 4, z >> 4);
        // As mesmas seções que o `World::set_block` sujou: a do bloco e as vizinhas que encostam nele (faces,
        // luz suave e cantos das texturas conectadas).
        for sx in (x - 1) >> 4..=(x + 1) >> 4 {
            for sy in ((y - 1) >> 4).max(0)..=((y + 1) >> 4).min(15) {
                for sz in (z - 1) >> 4..=(z + 1) >> 4 {
                    self.edited_sections.insert((sx, sy, sz));
                }
            }
        }
    }

    /// O resto do `ItemBlock.onItemUse` no mundo do cliente: o bloco aparece na hora, o som de colocar toca e a
    /// pilha diminui (fora do criativo); o servidor confirma ou desfaz depois (S23 das duas posições do C08).
    fn apply_place(&mut self, pos: (i32, i32, i32), state: u16) {
        self.bloco_perto(pos, state, true);
        self.set_client_block(pos.0, pos.1, pos.2, state);
        if let Some(t) = crate::sound::block_sound(state >> 4) {
            let at = DVec3::new(pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5);
            self.sound.play(&t.place_sound(), (t.volume() + 1.0) / 2.0, t.frequency() * 0.8, at);
        }
        if self.hud.gamemode != 1 {
            self.take_one_held();
        }
    }

    /// `EntityRenderer.getMouseOver` linha a linha, com o olhar atual (o MouseDelayFix): o bloco pelo
    /// `rayTraceBlocks` (que devolve o MISS do último bloco vazio) e, por cima, a entidade colidível mais perto. A
    /// distância do bloco (ou do MISS) é o teto do alcance das entidades, como no Java.
    fn refresh_target(&mut self) {
        let creative = self.hud.gamemode == 1;
        // getBlockReachDistance.
        let reach = if creative { 5.0 } else { 4.5 };
        let eye = self.eye();
        let look = interact::look_vector(self.player.pitch, self.player.yaw);
        let traco = interact::tracar(&self.world, &self.table, eye, eye + look * reach);
        self.target = traco.acerto;
        // extendedReach (criativo): 6 blocos; senão o alcance do bloco, e entidade a mais de 3 vira MISS.
        let d0 = if creative { 6.0 } else { reach };
        let far_miss = !creative && d0 > 3.0;
        let sem_mira = traco.acerto.is_none() && traco.vazio.is_none();
        let d1 = traco.acerto.map(|h| h.point).or(traco.vazio).map_or(d0, |p| p.distance(eye));
        let fim = eye + look * d0;
        let mut pointed: Option<(i32, DVec3)> = None; // id e ponto atingido no mundo
        let mut d2 = d1;
        for (id, e) in &self.entities.list {
            if Some(*id) == self.entities.own_id || !e.can_be_collided(&self.entities.players) {
                continue;
            }
            // getEntityBoundingBox().expand(getCollisionBorderSize()).
            let borda = e.collision_border();
            let (w, h) = e.size();
            let half = (w / 2.0) as f64;
            let min = e.pos - DVec3::new(half + borda, borda, half + borda);
            let max = e.pos + DVec3::new(half + borda, h as f64 + borda, half + borda);
            let hit = interact::interceptar(eye, fim, min, max);
            if interact::dentro(eye, min, max) {
                if d2 >= 0.0 {
                    pointed = Some((*id, hit.map_or(eye, |(p, _)| p)));
                    d2 = 0.0;
                }
            } else if let Some((p, _)) = hit {
                let d3 = eye.distance(p);
                if d3 < d2 || d2 == 0.0 {
                    // Montaria do próprio jogador (canRiderInteract falso): só quando nada mais foi pego.
                    if self.player.riding == Some(*id) {
                        if d2 == 0.0 {
                            pointed = Some((*id, p));
                        }
                    } else {
                        pointed = Some((*id, p));
                        d2 = d3;
                    }
                }
            }
        }
        self.target_entity = None;
        if let Some((id, p)) = pointed {
            if far_miss && eye.distance(p) > 3.0 {
                // MovingObjectType.MISS: nem a entidade nem o bloco atrás.
                self.target = None;
            } else if d2 < d1 || sem_mira {
                let at = self.entities.list.get(&id).map_or(DVec3::ZERO, |e| p - e.pos);
                self.target_entity = Some((id, at));
                self.target = None;
            }
        }
    }

    /// `PlayerControllerMP.sendUseItem` (o espectador e o sync ficam no `Controle`): C08 sem posição e o
    /// `useItemRightClick`. Devolve true quando o uso mudou a pilha no cliente (o `rightClickMouse` chama então
    /// o `resetEquippedProgress2`).
    fn send_use_item(&mut self, held: &mc_protocol::nbt::Slot) -> bool {
        self.send(serverbound::block_placement(None, 255, Some(held), [0; 3]));
        self.diag_cliques.log(format!("{} {} C08-ar | item {}", self.caixa.tick(), self.caixa.ms(), held.id));
        let thrown = throw_consumes_one(held.id, held.damage, self.hud.gamemode == 1);
        if thrown {
            self.take_one_held();
        }
        // ItemFishingRod.onItemRightClick: lançar e recolher balançam o braço (`swingItem`, com o C0A) depois do C08;
        // o anzol nasce e some só pelo servidor.
        if held.id == crate::entities::FISHING_ROD {
            self.swing();
        }
        self.start_item_use(held);
        thrown
    }

    /// `--stackSize` na pilha da mão (o slot vira vazio no zero), como o objeto do Java: vale também para o
    /// `itemToRender` (`FirstPerson::local_change`).
    fn take_one_held(&mut self) {
        let slot = 36 + self.hud.selected as usize;
        if let Some(Some(s)) = self.inv.player.get_mut(slot) {
            s.count = s.count.saturating_sub(1);
            if s.count == 0 {
                self.inv.player[slot] = None;
            }
        }
        let held = self.held();
        self.first_person.local_change(held.as_ref(), self.hud.selected);
    }

    /// `isPlayerRightClickingOnEntity` + `interactWithEntitySendPacket`: true se a entidade ficou com o clique.
    fn right_click_entity(&mut self, id: i32, at: DVec3, held: Option<&mc_protocol::nbt::Slot>, sneaking: bool) -> bool {
        use crate::entities::Kind;
        use crate::naovivas::{BOAT, ITEM_FRAME, LEASH_KNOT, MINECART};
        self.send(serverbound::use_entity(id, 2, Some([at.x as f32, at.y as f32, at.z as f32])));
        let spectator = self.hud.gamemode == 3;
        let Some(e) = self.entities.list.get(&id) else { return false };
        // EntityArmorStand.interactAt: true no cliente (menos o marcador).
        if !spectator && matches!(e.kind, Kind::Object { kind: crate::entities::ARMOR_STAND, .. }) && e.meta_byte(10) & 0x10 == 0 {
            return true;
        }
        // EntityPlayer.interactWith: interactFirst da entidade ou interactWithEntity do item (só os comuns).
        let held_id = held.map_or(0, |h| h.id);
        let first = match e.kind {
            // EntityVillager: vivo, adulto, sem troca em andamento, sem agachar e sem ovo na mão.
            Kind::Mob(120) => !e.dead && !e.child() && !sneaking && held_id != 383,
            // Cavalo e porco selado montam; carrinho, barco e os pendurados ficam com o clique.
            Kind::Mob(100) => true,
            Kind::Mob(90) => e.meta_byte(16) & 1 != 0,
            Kind::Object { kind, .. } => matches!(kind, BOAT | MINECART | ITEM_FRAME | LEASH_KNOT),
            _ => false,
        };
        let item = matches!(e.kind, Kind::Mob(_))
            && match held_id {
                // Etiqueta com nome, sela no porco, tesoura e tinta na ovelha.
                421 => held.and_then(|h| h.display_name()).is_some(),
                329 => matches!(e.kind, Kind::Mob(90)),
                359 => matches!(e.kind, Kind::Mob(91 | 96)),
                351 => matches!(e.kind, Kind::Mob(91)),
                _ => false,
            };
        self.send(serverbound::use_entity(id, 0, None));
        !spectator && (first || item)
    }

    /// `PlayerControllerMP.onPlayerRightClick`: o bloco reage ou o item é usado nele (C08 com posição).
    fn on_player_right_click(&mut self, hit: interact::Hit, held: Option<&mc_protocol::nbt::Slot>, sneaking: bool) -> bool {
        // Fora da borda do mundo não usa o bloco nem coloca.
        if !self.border.contains(hit.pos.0, hit.pos.2) {
            return false;
        }
        let block = self.world.block(hit.pos.0, hit.pos.1, hit.pos.2) >> 4;
        let mut flag = false;
        let mut prediction = None;
        if self.hud.gamemode != 3 {
            if !sneaking || held.is_none() {
                flag = interactive_block(block);
            }
            if !flag {
                if let Some(h) = held.filter(|h| (1..256).contains(&h.id)) {
                    let Ok(candidate) = self.item_block_target(hit, h) else {
                        self.diag_cliques.log(format!("{} {} sem-C08-bloco | não cabe na face (canPlaceBlockOnSide)", self.caixa.tick(), self.caixa.ms()));
                        return false;
                    };
                    prediction = candidate;
                }
            }
        }
        // C08 com a posição do clique na face: (int)(hitX * 16), de 0 a 16.
        let rel = hit.point - DVec3::new(hit.pos.0 as f64, hit.pos.1 as f64, hit.pos.2 as f64);
        let cursor = [rel.x, rel.y, rel.z].map(|v| ((v as f32 * 16.0) as i32).clamp(0, 16) as u8);
        self.send(serverbound::block_placement(Some(hit.pos), hit.face, held, cursor));
        self.diag_cliques.log(format!("{} {} C08-bloco | {:?} face {} cursor {cursor:?} interativo {flag}", self.caixa.tick(), self.caixa.ms(), hit.pos, hit.face));
        if !flag && self.hud.gamemode != 3 {
            let Some(h) = held else { return false };
            flag = if h.id < 256 {
                // ItemBlock.onItemUse no cliente, online também: o bloco entra no mundo na hora e vira apoio do pé
                // e da mira do próximo clique, como no Java. Esperar o S23 (um ping) fazia o jogador afundar na
                // beira e subir depois (o "scaffold") e o fast place mirar a mesma face até a confirmação.
                // canPlayerEdit (aventura: CanPlaceOn com o bloco de apoio); colocou (previsto aqui) ou é um bloco
                // sem previsão, que o servidor decide.
                const STEP: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
                let editable = |g: &Self, pos: (i32, i32, i32)| {
                    let d = STEP[hit.face as usize % 6];
                    let under = g.world.block(pos.0 - d.0, pos.1 - d.1, pos.2 - d.2) >> 4;
                    g.hud.gamemode != 2 || crate::containers::tag_allows(h, "CanPlaceOn", under)
                };
                match prediction {
                    Some((pos, state)) if editable(self, pos) => {
                        self.apply_place(pos, state);
                        true
                    }
                    Some(_) => {
                        self.diag_cliques.log(format!("{} {} bloco-nao-cabe | previsão recusada (canPlayerEdit)", self.caixa.tick(), self.caixa.ms()));
                        false
                    }
                    None => true,
                }
            } else {
                item_uses_on_block(h.id, block, hit.face)
            };
        }
        // `if (flag || currentGameType == SPECTATOR) return true`: o espectador fica com o clique (e balança).
        flag || self.hud.gamemode == 3
    }

    /// Garante o ícone de (id, dano) no atlas da GUI.
    fn ensure_icon(&mut self, key: IconKey) {
        let mut variant = key.2;
        if let Some(item) = crate::tile_entities::entity_from_variant(key.2) {
            // Só é `builtin/entity` se o modelo do item (o do pacote de recursos, se houver) for: um pacote pode
            // trocar as cabeças por um ícone plano (`builtin/generated`), e aí vale o modelo normal.
            if self.icons.entity_display(key.0, key.1, &mut self.jar).is_some() {
                self.ensure_entity_icon(key, item);
                return;
            }
            variant &= mc_render::items::ENCHANTED;
        }
        let (slot, img) = self.icons.get(key.0, key.1, variant, &mut self.jar);
        if let (Some(s), Some(img)) = (slot, img) {
            let (x, y) = icon_origin(s);
            if let Some(r) = &mut self.renderer {
                r.write_ui(x, y, img.width(), img.height(), img.as_raw());
            }
        }
        if let Some(s) = slot {
            self.icon_map.insert(key, s);
        }
    }

    /// Ícone de item `builtin/entity` (`TileEntityItemStackRenderer`): a geometria do tile entity vista
    /// pelo `display.gui` do modelo do item, rasterizada na CPU. Devolve se a textura já é a definitiva.
    fn ensure_entity_icon(&mut self, key: IconKey, item: crate::tile_entities::EntityItem) -> bool {
        use crate::models::{Sink, FULL_LIGHT};
        let Some(gui) = self.icons.entity_display(key.0, key.1, &mut self.jar) else { return true };
        let Some((tex, done)) = crate::tile_entities::item_image(&item, self.entities.textures_mut(), &mut self.jar) else { return true };
        let lights = mc_render::items::gui_model_lights(gui).map(glam::Vec3::from);
        let mut geo = mc_world::mesh::Geometry::default();
        let mut sink = Sink { geo: &mut geo, tex: (64.0, 64.0), tint: [1.0; 3], alpha: 255, light: FULL_LIGHT, lights };
        // RenderItem.renderItem (isBuiltInRenderer): o giro de 180° em Y antes do renderByItem, como na mão e no chão.
        crate::tile_entities::emit_item(&item, &mut sink, &crate::first_person::builtin_matrix(glam::Mat4::IDENTITY));
        let img = mc_render::items::render_entity_icon(&geo, &tex, gui);
        if let Some(s) = self.icons.put(key.0, key.1, key.2) {
            let (x, y) = icon_origin(s);
            if let Some(r) = &mut self.renderer {
                r.write_ui(x, y, img.width(), img.height(), img.as_raw());
            }
            self.icon_map.insert(key, s);
        }
        if !done && !self.heads_pending.iter().any(|(k, _)| *k == key) {
            self.heads_pending.push((key, item));
        }
        done
    }

    /// `MINE_RS_TEST_TAB=n[:hearts|:integer]`: o próprio jogador e n-1 de mentira (um time com
    /// prefixo, um espectador, pings variados) e, com o sufixo, um objetivo no espaço 0.
    fn test_tab(&mut self, v: &str) {
        use crate::entities::PlayerInfo;
        use crate::entity_net::Uuid;
        let (n, kind) = v.split_once(':').map_or((v, None), |(a, b)| (a, Some(b)));
        let n: u128 = n.parse().unwrap_or(1);
        let sb = &mut self.hud.scoreboard;
        sb.teams.insert("a_vip".into(), crate::hud::Team { prefix: "§6[VIP] ".into(), suffix: String::new(), visibility: 0, color: None, see_friendly_invisibles: false });
        for i in 0..n {
            let name = if i == 0 { self.name.clone() } else { format!("Jogador{i}") };
            if i % 3 == 1 {
                sb.player_team.insert(name.clone(), "a_vip".into());
            }
            let gamemode = if i == 2 { 3 } else { 0 };
            let ping = [40, 200, 450, 800, 1500, -1][i as usize % 6];
            if let Some(k) = kind {
                sb.scores.entry("lista".into()).or_default().insert(name.clone(), (i as i32 * 7) % 21);
                if k == "hearts" {
                    sb.hearts.insert("lista".into());
                }
            }
            // O próprio jogador fica com a UUID 1 (a do `MINE_RS_TEST_PERFIL`); os de mentira com a forma de conta
            // original (versão 4): a busca do Mush oferece "Buscar pela UUID da partida".
            let uuid = if i == 0 { 1 } else { TAB_TESTE_V4 | (i * 0x1_0000_0001 + 1) };
            self.entities.players.insert(Uuid(uuid), PlayerInfo { name, display_name: None, ping, gamemode, skin: None, properties: Vec::new() });
        }
        if kind.is_some() {
            sb.objectives.insert("lista".into(), "Lista".into());
            sb.list = Some("lista".into());
        }
        self.hud.tab_header = "§bMundo de teste\n§7lista do tab".into();
        self.hud.tab_footer = "§erodapé".into();
        // Com o MINE_RS_TEST_MUSH o assunto do print é o Mush Overlay: a tab aberta ficaria por cima dele.
        self.hud.show_tab = std::env::var_os("MINE_RS_TEST_MUSH").is_none();
    }

    /// O próprio jogador como o `RenderPlayer` desenha: no mundo (terceira pessoa) ou numa tela (`gui`),
    /// com o item da mão (`getHeldItem`), a armadura e as partes da skin das opções.
    fn local_model(&mut self, partial: f32, gui: Option<&crate::entities::GuiView>, light: [u8; 4]) -> Vec<DrawItem> {
        let use_ticks = self.player.item_use.map(|u| u.max_duration - u.count);
        let fishing = self.own_fishing();
        let Some(r) = &mut self.renderer else { return Vec::new() };
        let session_uuid = self.session.as_ref().map(|s| s.uuid.clone());
        let Some(skin) = self.entities.local_skin(r, &mut self.jar, &self.name, session_uuid.as_deref()) else { return Vec::new() };
        let worn = |s: Option<&mc_protocol::nbt::Slot>| {
            s.map(|s| crate::entities::Worn {
                id: s.id,
                damage: s.damage,
                model: None,
                color: s.nbt.as_ref().and_then(|n| n.get("display")).and_then(|d| d.get("color")).and_then(|c| match c {
                    mc_protocol::nbt::Nbt::Int(c) => Some(*c as u32 & 0xFFFFFF),
                    _ => None,
                }),
                entity: crate::tile_entities::entity_item(s).map(crate::tile_entities::entity_variant),
            })
        };
        // Inventário do jogador: 5 capacete, 6 peito, 7 calça, 8 botas.
        let slot = |i: usize| self.inv.player.get(i).and_then(Option::as_ref);
        let held = worn(self.inv.hotbar(self.hud.selected)).map(|w| w.in_hand(fishing, use_ticks));
        let armor = [worn(slot(8)), worn(slot(7)), worn(slot(6)), worn(slot(5))];
        let parts = self.menu.settings.model_parts;
        // LayerCape: a parte CAPE das opções e o jogador visível.
        let cape = if parts & 1 != 0 && self.hud.track.flags & 0x20 == 0 { self.entities.local_cape(&self.name, session_uuid.as_deref()) } else { None };
        // Na tela (renderEntityWithPosYaw) o tempo parcial é 1, também para a descida do agachar 1.7.
        let drop = self.camera.sneak_drop(&self.player, if gui.is_some() { 1.0 } else { partial });
        let p = &self.player;
        let bed_turn = p.sleep.lying(p.health > 0.0).then(|| p.sleep.orientation(&self.world));
        self.entities.draw_local(p, partial, gui, skin, parts, held, armor, light, self.hud.ticks as u32, cape, &mut self.items, &self.table, r, &mut self.jar, drop, bed_turn)
    }

    /// Atende o pedido de modelo 3D da GUI (`UiBatch::gui3d`) com a projeção da tela
    /// (`GuiScreen`: `ortho(0, w, h, 0, 1000, 3000)` e `translate(0, 0, -2000)`).
    fn gui_models(&mut self, w: f32, h: f32, cam: &mc_render::Camera) -> Option<mc_render::GuiModels> {
        use mc_render::ui::Gui3d;
        match self.ui.gui3d? {
            Gui3d::Entity { at, x, y, scale, mx, my, entity } => {
                let view = crate::entities::GuiView::new(x as f32, y as f32, scale as f32, mx, my);
                // O lightmap fica no máximo (o setLightmapTextureCoords(240, 240) do GuiContainer).
                let models = if entity == -1 { self.local_model(1.0, Some(&view), crate::models::FULL_LIGHT) } else { self.gui_entity_model(entity, &view, cam) };
                let proj = glam::Mat4::orthographic_rh(0.0, w, h, 0.0, 1000.0, 3000.0) * glam::Mat4::from_translation(glam::Vec3::new(0.0, 0.0, -2000.0));
                Some(mc_render::GuiModels { at, proj, viewport: None, models })
            }
            Gui3d::Book { at, partial, .. } => {
                use glam::{Mat4, Vec3};
                let b = self.inv.ui.book.clone();
                let open = b.o_open + (b.open - b.o_open) * partial;
                // (x - truncateDoubleToInt(x)) * 1,6 - 0,3, preso em 0..1.
                let page = |o: f32| {
                    let v = b.o_flip + (b.flip - b.o_flip) * partial + o;
                    ((v - v.trunc()) * 1.6 - 0.3).clamp(0.0, 1.0)
                };
                let k = 1.0 - open;
                let m = Mat4::from_translation(Vec3::new(0.0, 3.3, -16.0))
                    * Mat4::from_scale(Vec3::splat(5.0))
                    * Mat4::from_rotation_z(std::f32::consts::PI)
                    * Mat4::from_rotation_x(20f32.to_radians())
                    * Mat4::from_translation(Vec3::new(k * 0.2, k * 0.1, k * 0.25))
                    * Mat4::from_rotation_y((-k * 90.0 - 90.0).to_radians())
                    * Mat4::from_rotation_x(std::f32::consts::PI);
                let r = self.renderer.as_mut()?;
                let tex = self.entities.textures_mut().jar(r, &mut self.jar, "entity/enchanting_table_book")?;
                let mut geo = mc_world::mesh::Geometry::default();
                // enableStandardItemLighting com a modelview zerada: as luzes ficam como no mundo.
                let mut sink = crate::models::Sink { geo: &mut geo, tex: (64.0, 32.0), tint: [1.0; 3], alpha: 255, light: crate::models::FULL_LIGHT, lights: crate::models::WORLD_LIGHTS };
                crate::enchant::emit_book(&mut sink, &m, 0.0, page(0.25), page(0.75), open);
                let proj = Mat4::from_translation(Vec3::new(-0.34, 0.23, 0.0)) * Mat4::perspective_rh(90f32.to_radians(), 1.3333334, 9.0, 80.0);
                // glViewport((sw - 320) / 2 * escala, (sh - 240) / 2 * escala, 320 * escala, 240 * escala), y de baixo.
                let (dw, dh) = r.size();
                let scale = (dw as f32 / w).round() as i32;
                let (sw, sh) = (w.ceil() as i32, h.ceil() as i32);
                let (x, y_bottom, vw, vh) = ((sw - 320) / 2 * scale, (sh - 240) / 2 * scale, 320 * scale, 240 * scale);
                let viewport = Some([x as f32, (dh as i32 - y_bottom - vh) as f32, vw as f32, vh as f32]);
                Some(mc_render::GuiModels { at, proj, viewport, models: vec![DrawItem { tex: Tex::Custom(tex), geo, translucent: false }] })
            }
        }
    }

    /// Outra entidade numa tela (o cavalo do `GuiScreenHorseInventory`).
    fn gui_entity_model(&mut self, entity: i32, view: &crate::entities::GuiView, cam: &mc_render::Camera) -> Vec<DrawItem> {
        let Some(r) = &mut self.renderer else { return Vec::new() };
        self.entities.draw_in_gui(entity, view, cam, &self.world, r, &mut self.jar, &mut self.items, &self.table)
    }

    /// `RenderGuardian`: o raio do guardião até o alvo (metadado 17), opaco e com luz cheia, girando com a idade
    /// do mundo e mudando de cor com o tempo de ataque.
    fn guardian_beams(&mut self, t: f32) -> Vec<DrawItem> {
        use crate::entities::Kind;
        use mc_world::mesh::{Geometry, Vertex};
        let td = t as f64;
        let mut beams = Vec::new();
        for e in self.entities.list.values().filter(|e| e.kind == Kind::Mob(68) && e.attack_target != 0) {
            // getTargetedEntity: só EntityLivingBase; o próprio jogador não está na lista.
            let target = if Some(e.attack_target) == self.entities.own_id {
                Some((self.player.prev.lerp(self.player.pos, td), 1.8))
            } else {
                self.entities.list.get(&e.attack_target).filter(|o| matches!(o.kind, Kind::Player { .. } | Kind::Mob(_))).map(|o| (o.prev.lerp(o.pos, td), o.size().1 as f64))
            };
            let Some((tpos, height)) = target else { continue };
            let dur = if e.meta_int(16) & 4 != 0 { 60.0 } else { 80.0 };
            let progress = (e.attack_time as f32 + t) / dur;
            let eye = e.eye_height() as f64;
            let gpos = e.prev.lerp(e.pos, td);
            let from = gpos + DVec3::new(0.0, eye, 0.0);
            let d = tpos + DVec3::new(0.0, height * 0.5, 0.0) - from;
            let len = d.length() + 1.0;
            let n = d.normalize_or_zero();
            let (a, b) = (n.y.acos() as f32, n.z.atan2(n.x) as f32);
            let m = glam::Mat4::from_translation(from.as_vec3())
                * crate::camera::rot((std::f32::consts::FRAC_PI_2 - b) * 57.295776, 0.0, 1.0, 0.0)
                * crate::camera::rot(a * 57.295776, 1.0, 0.0, 0.0);
            let time = self.entities.world_age as f32 + t;
            let scroll = time * 0.5 % 1.0;
            let spin = time as f64 * 0.05 * (1.0 - 2.5);
            let p2 = progress * progress;
            // WorldRenderer.color(int r, g, b, a) monta `a << 24 | b << 16 | g << 8 | r`: o vermelho passa de 255 no
            // fim do ataque e o excesso cai no verde.
            let packed = (64 + (p2 * 240.0) as i32) | (32 + (p2 * 192.0) as i32) << 8 | (128 - (p2 * 64.0) as i32) << 16;
            let color = [packed as u8, (packed >> 8) as u8, (packed >> 16) as u8, 255];
            let (r0, r1) = (0.2f64, 0.2 * 1.41);
            let at = |ang: f64, r: f64| (ang.cos() * r, ang.sin() * r);
            let c = |k: f64| at(spin + k, r1);
            let s = |k: f64| at(spin + k, r0);
            let (v0, v1) = (-1.0 + scroll as f64, len * (0.5 / r0) + (-1.0 + scroll as f64));
            let full = crate::models::FULL_LIGHT;
            let v = |x: f64, y: f64, z: f64, u: f64, w: f64| Vertex { pos: m.transform_point3(glam::Vec3::new(x as f32, y as f32, z as f32)).to_array(), uv: [u as f32, w as f32], color, light: full };
            let mut geo = Geometry::default();
            let (q0, q1, q2, q3) = (s(std::f64::consts::PI), s(0.0), s(std::f64::consts::FRAC_PI_2), s(4.71238898038469));
            geo.quad([v(q0.0, len, q0.1, 0.4999, v1), v(q0.0, 0.0, q0.1, 0.4999, v0), v(q1.0, 0.0, q1.1, 0.0, v0), v(q1.0, len, q1.1, 0.0, v1)]);
            geo.quad([v(q2.0, len, q2.1, 0.4999, v1), v(q2.0, 0.0, q2.1, 0.4999, v0), v(q3.0, 0.0, q3.1, 0.0, v0), v(q3.0, len, q3.1, 0.0, v1)]);
            let cap = if e.age % 2 == 0 { 0.5 } else { 0.0 };
            let (c0, c1, c2, c3) = (c(2.356194490192345), c(0.7853981633974483), c(5.497787143782138), c(3.9269908169872414));
            geo.quad([v(c0.0, len, c0.1, 0.5, cap + 0.5), v(c1.0, len, c1.1, 1.0, cap + 0.5), v(c2.0, len, c2.1, 1.0, cap), v(c3.0, len, c3.1, 0.5, cap)]);
            beams.push(geo);
        }
        let Some(r) = self.renderer.as_mut() else { return Vec::new() };
        let Some(tex) = self.entities.textures_mut().jar(r, &mut self.jar, "entity/guardian_beam") else { return Vec::new() };
        beams.into_iter().map(|geo| DrawItem { tex: Tex::Custom(tex), geo, translucent: false }).collect()
    }

    /// Um tick do servidor de mentira do `MINE_RS_TEST_ANZOL`: os pacotes entram como os da rede.
    fn tick_test_hook(&mut self) {
        let now = self.hud.ticks;
        let Some(hook) = self.test.as_ref().and_then(|t| t.anzol.as_ref()) else { return };
        let angler = if Some(hook.angler) == self.entities.own_id {
            Some((self.player.pos, self.player.eye_height(), self.player.yaw, self.player.pitch))
        } else {
            self.entities.list.get(&hook.angler).map(|a| (a.pos, a.eye_height() as f64, a.yaw, a.pitch))
        };
        let target = hook.caught_by.and_then(|id| self.entities.list.get(&id)).map(|e| e.pos);
        let Some(angler) = angler else { return };
        let Some(hook) = self.test.as_mut().and_then(|t| t.anzol.as_mut()) else { return };
        for p in hook.tick(now, angler, target) {
            self.entities.handle(p, &mut self.player);
        }
    }

    /// O próprio jogador tem anzol na água (`fishEntity`).
    fn own_fishing(&self) -> bool {
        self.entities.list.values().any(|e| matches!(e.kind, crate::entities::Kind::Object { kind: crate::naovivas::FISH_HOOK, data } if Some(data) == self.entities.own_id))
    }

    /// Linhas dos anzóis (`RenderFish`): o pescador é a entidade do campo `data` do 0x0E. O próprio
    /// jogador em primeira pessoa segura a vara na frente da câmera; os outros, na mão pelo corpo.
    fn fishing_lines(&self, geo: &mut mc_world::mesh::Geometry, t: f32, cam_eye: DVec3, px: f64) {
        use crate::entities::Kind;
        geo.vertices.clear();
        geo.indices.clear();
        let td = t as f64;
        for e in self.entities.list.values() {
            let Kind::Object { kind: crate::naovivas::FISH_HOOK, data } = e.kind else { continue };
            let hook = e.prev.lerp(e.pos, td) + DVec3::new(0.0, 0.25, 0.0);
            // (posição interpolada, pitch, yaw, corpo, balanço, altura dos olhos, agachado, é o local em 1ª pessoa)
            let angler = if Some(data) == self.entities.own_id {
                let p = &self.player;
                let lerp = |a: f32, b: f32| a + (b - a) * t;
                Some((p.prev.lerp(p.pos, td), lerp(p.prev_pitch, p.pitch), lerp(p.prev_yaw, p.yaw), lerp(p.prev_render_yaw_offset, p.render_yaw_offset), p.swing(t), p.eye_height(), p.sneaking, self.camera.third_person == 0))
            } else {
                self.entities.list.get(&data).filter(|a| matches!(a.kind, Kind::Player { .. })).map(|a| {
                    let lerp = |x: f32, y: f32| x + (y - x) * t;
                    (a.prev.lerp(a.pos, td), lerp(a.prev_pitch, a.pitch), lerp(a.prev_yaw, a.yaw), lerp(a.prev_body_yaw, a.body_yaw), a.swing_at(t), a.eye_height() as f64, a.sneaking(), false)
                })
            };
            let Some((pos, pitch, yaw, body, swing, eye, sneak, first)) = angler else { continue };
            let (rod, dy) = if first {
                let f = crate::mth::sin(swing.sqrt() * std::f32::consts::PI);
                let mut v = DVec3::new(-0.36, 0.03, 0.35);
                v = interact::rotate_pitch(v, -pitch * std::f32::consts::PI / 180.0);
                v = interact::rotate_yaw(v, -yaw * std::f32::consts::PI / 180.0);
                v = interact::rotate_yaw(v, f * 0.5);
                v = interact::rotate_pitch(v, -f * 0.7);
                (pos + v, eye)
            } else {
                let b = body * std::f32::consts::PI / 180.0;
                let (s, c) = (crate::mth::sin(b) as f64, crate::mth::cos(b) as f64);
                (DVec3::new(pos.x - c * 0.35 - s * 0.8, pos.y + eye - 0.45, pos.z - s * 0.35 + c * 0.8), if sneak { -0.1875 } else { 0.0 })
            };
            interact::fishing_line(geo, rod, hook, dy, white_uv(), cam_eye, px);
        }
    }

    /// `Features.hitboxes`: a caixa de colisão de cada jogador (ou de cada vivo) até `distance` blocos e, nos vivos,
    /// o olhar em azul com 2 blocos. O próprio jogador só fora da primeira pessoa.
    fn lz_hitboxes_geo(&self, m: &crate::lzmods::Hitbox, partial: f32) -> mc_world::mesh::Geometry {
        use crate::entities::{Kind, ARMOR_STAND};
        let mut geo = mc_world::mesh::Geometry::default();
        let view = self.player.pos;
        let lerp = |a: f32, b: f32| a + (b - a) * partial;
        let mut draw = |geo: &mut mc_world::mesh::Geometry, pos: DVec3, w: f64, h: f64, eye: f64, pitch: f32, yaw: f32| {
            let f = w / 2.0;
            interact::line_box(geo, pos - DVec3::new(f, 0.0, f), pos + DVec3::new(f, h, f), white_uv(), m.color, m.width);
            if m.look {
                let from = pos + DVec3::new(0.0, eye, 0.0);
                interact::line_w(geo, from, from + interact::look_vector(pitch, yaw) * 2.0, white_uv(), [0x3F, 0x7F, 0xFF, 0xFF], m.width);
            }
        };
        for (id, e) in &self.entities.list {
            if Some(*id) == self.entities.own_id {
                continue;
            }
            let player = matches!(e.kind, Kind::Player { .. });
            let living = player || matches!(e.kind, Kind::Mob(_) | Kind::Object { kind: ARMOR_STAND, .. });
            if !(if m.players { player } else { living }) || e.invisible() || e.pos.distance_squared(view) > m.distance * m.distance {
                continue;
            }
            let (w, h) = e.size();
            let pos = e.prev.lerp(e.pos, partial as f64);
            draw(&mut geo, pos, w as f64, h as f64, e.eye_height() as f64, lerp(e.prev_pitch, e.pitch), lerp(e.prev_head_yaw, e.head_yaw));
        }
        if self.camera.third_person != 0 {
            let p = &self.player;
            let pos = p.prev.lerp(p.pos, partial as f64);
            draw(&mut geo, pos, 0.6, 1.8, p.eye_height() as f64, p.pitch, p.yaw);
        }
        geo
    }

    /// Caixas do F3+B de cada entidade desenhada (não invisível, dentro da distância) e do próprio
    /// jogador fora da primeira pessoa.
    fn debug_boxes_geo(&self, partial: f32) -> mc_world::mesh::Geometry {
        use crate::entities::{Kind, ARMOR_STAND};
        let mut geo = mc_world::mesh::Geometry::default();
        let max = self.menu.settings.render_distance.clamp(2, 32) as f64 * 16.0;
        let eye = self.player.pos + DVec3::new(0.0, self.player.eye_height(), 0.0);
        for e in self.entities.list.values() {
            let pos = e.prev.lerp(e.pos, partial as f64);
            if e.invisible() || pos.distance(eye) > max {
                continue;
            }
            let (w, h) = e.size();
            let living = matches!(e.kind, Kind::Player { .. } | Kind::Mob(_) | Kind::Object { kind: ARMOR_STAND, .. });
            // EntityLivingBase.getLook interpola o pitch e a cabeça.
            let look = living.then(|| {
                let lerp = |a: f32, b: f32| a + (b - a) * partial;
                (e.eye_height() as f64, interact::look_vector(lerp(e.prev_pitch, e.pitch), lerp(e.prev_head_yaw, e.head_yaw)))
            });
            interact::debug_box(&mut geo, pos, w as f64, h as f64, look, white_uv());
        }
        if self.camera.third_person != 0 {
            let p = &self.player;
            interact::debug_box(&mut geo, p.pos, 0.6, 1.8, Some((p.eye_height(), interact::look_vector(p.pitch, p.yaw))), white_uv());
        }
        geo
    }

    /// `!hideGUI || currentScreen != null` (chat, inventário e menus contam como tela).
    /// `NetHandlerPlayClient.handleChat`: o `ClientChatReceivedEvent` (Auto GG e Ocultar nick do LzTweaks) e depois a
    /// barra de ação (`position` 2) ou o chat.
    fn receive_chat(&mut self, mut comp: crate::chat::Component, position: u8) {
        // A resposta de uma consulta automática do ping do TAB não vai para o chat.
        if position != 2 {
            let texto = comp.unformatted_text();
            if self.ping_tab.resposta(self.hud.ticks, &texto) {
                self.diag_cliques.log(format!("{} {} ping-tab | resposta: {texto}", self.caixa.tick(), self.caixa.ms()));
                return;
            }
        }
        self.lz.autogg_chat(&comp.unformatted_text(), position, Instant::now());
        if let Some(f) = self.lz.hide_nick(&comp.formatted_text(), &self.name) {
            comp = crate::chat::Component::text(f);
        }
        if position == 2 {
            // setRecordPlaying(getUnformattedText()): a cor só vem dos códigos § dentro do texto.
            self.hud.action_bar = Some((comp.unformatted_text(), self.hud.ticks));
        } else {
            self.hud.add_chat(&mut self.ui, &comp);
        }
    }

    /// `ClientHud.bounds` do retrovisor e o `RearView.draw` em px da janela; no editor vira alvo.
    fn rear_draw(&mut self, gui_scale: f32, (w, h): (u32, u32)) -> Option<mc_render::rearview::RearDraw> {
        let m = self.lz.rear?;
        if !self.spawned || self.hide_gui || self.hud.show_debug {
            return None;
        }
        let (sw, sh) = ((w as f32 / gui_scale).ceil() as i32, (h as f32 / gui_scale).ceil() as i32);
        let (dw, dh) = m.size();
        let (bw, bh) = ((dw * m.scale).ceil() as i32, (dh * m.scale).ceil() as i32);
        let px = if m.x < 0 { sw - bw + m.x } else { m.x };
        let py = if m.y < 0 { (sh - bh) / 2 } else { m.y };
        let (bx, by) = (px.min(sw - bw).max(0) as f32, py.min(sh - bh).max(0) as f32);
        if self.hud.editing_huds {
            self.hud.lz_bounds.push(("rearview", [bx, by, bw as f32, bh as f32], m.scale));
        }
        let k = gui_scale;
        Some(mc_render::rearview::RearDraw {
            rect: [bx * k, by * k, dw * m.scale * k, dh * m.scale * k],
            border_w: 1.5 * m.scale * k,
            radius: m.radius * m.scale * k,
            border: m.border_color,
            show_border: m.border,
            mirror: m.mirror,
        })
    }

    /// `RearView.target`: o jogador mais perto (com perfil real na tab, UUID v4, fora do espectador) até
    /// `trackDistance` na horizontal; o já acompanhado conta 25% mais perto.
    fn rear_target(&mut self, view: DVec3, m: &crate::lzmods::RearCfg, partial: f32) -> Option<DVec3> {
        if !m.track {
            self.rear_tracked = None;
            return None;
        }
        let mut best = (f64::INFINITY, None);
        for e in self.entities.list.values() {
            let crate::entities::Kind::Player { uuid, .. } = &e.kind else { continue };
            if (uuid.0 >> 76) & 0xF != 4 || self.entities.players.get(uuid).is_none_or(|p| p.gamemode == 3) {
                continue;
            }
            let (dx, dz) = (e.pos.x - view.x, e.pos.z - view.z);
            if dx * dx + dz * dz > m.track_distance * m.track_distance {
                continue;
            }
            let d = e.pos.distance_squared(view);
            if d < 1.0 {
                continue;
            }
            let score = d * if Some(*uuid) == self.rear_tracked { 0.75 } else { 1.0 };
            if score < best.0 {
                best = (score, Some((*uuid, e.prev, e.pos, e.eye_height() as f64)));
            }
        }
        self.rear_tracked = best.1.map(|b| b.0);
        best.1.map(|(_, prev, pos, eye)| (prev, pos, eye)).map(|(prev, pos, eye)| prev.lerp(pos, partial as f64) + DVec3::new(0.0, eye, 0.0))
    }

    /// `RearView.render`: o mundo de novo, do olho do jogador olhando para trás (ou para o jogador acompanhado), sem
    /// mão nem GUI, numa textura do tamanho do espelho, a cada `every` quadros.
    fn render_rear_view(&mut self, sky: &mc_render::Sky, draws: [&[mc_render::SkyDraw]; 3], gui_scale: f32, partial: f32) {
        let Some(m) = self.lz.rear else { return };
        if !self.spawned || self.hide_gui || self.renderer.is_none() {
            return;
        }
        self.rear_frame = self.rear_frame.wrapping_add(1);
        if self.rear_frame % m.every != 0 {
            return;
        }
        let p = &self.player;
        let eye = p.prev.lerp(p.pos, partial as f64) + DVec3::new(0.0, p.eye_height(), 0.0);
        let (yaw, pitch) = match self.rear_target(eye, &m, partial) {
            Some(t) => {
                let d = t - eye;
                ((-d.x).atan2(d.z).to_degrees() as f32, -(d.y.atan2((d.x * d.x + d.z * d.z).sqrt()).to_degrees()) as f32)
            }
            None => {
                let p = &self.player;
                (p.prev_yaw + (p.yaw - p.prev_yaw) * partial + 180.0, m.pitch)
            }
        };
        let cam = mc_render::Camera { eye: eye.as_vec3(), yaw, pitch, fov_deg: m.fov, view_distance: self.menu.settings.render_distance.clamp(2, 32) as f32 * 16.0, view: None, sky_view: None };
        let r = self.renderer.as_mut().unwrap();
        // O E: do F3 continua sendo o do quadro principal.
        let rendered = self.entities.rendered;
        let mut models = self.entities.draw(&cam, partial, &self.world, r, &mut self.jar, &mut self.ui, cam.view_distance, &mut self.items, &self.table, Some(crate::entities::Anchor::of_player(&self.player)), None);
        models.extend(self.tiles.draw(&cam, partial, &self.world, r, &mut self.jar, self.entities.textures_mut(), &mut self.ui, None));
        let ui = self.rear_ui.get_or_insert_with(|| mc_render::ui::UiBatch::new(mc_render::ui::Font::empty()));
        let particles = Default::default();
        let frame = Frame {
            rear_view: None,
            blur: 0.0,
            shader: None,
            cam: &cam,
            hand: None,
            sky,
            sky_draws: draws[0],
            weather_draws: draws[1],
            late_draws: draws[2],
            models: &models,
            additive: &self.entities.additive,
            overlay: &self.entities.overlay,
            labels: &self.entities.labels,
            front: 0..0,
            overlay_far: self.entities.overlay.len(),
            particles: &particles,
            ui,
            gui_scale,
            crosshair: false,
            gui_models: None,
            visible: None,
            far: None,
            luz: None,
            lentes: &[],
            abate: None,
        };
        let (tw, th) = m.texture_size(gui_scale);
        self.entities.rendered = rendered;
        if let Err(e) = r.render_mirror(&frame, tw, th) {
            eprintln!("retrovisor: {e}");
        }
    }

    /// `Blur.open` / `frame`: o raio do desfoque do mundo neste quadro (px da janela), com a entrada suave.
    fn lz_blur_radius(&mut self) -> f32 {
        use crate::lzmods::BlurScreen;
        let screen = if self.menu.screen == crate::menu::Screen::LzModules {
            Some(BlurScreen::Client(self.hud.editing_huds))
        } else if self.menu.screen == crate::menu::Screen::MushBusca {
            // A busca é o painel do overlay: o mundo atrás continua nítido.
            None
        } else if self.menu.screen == crate::menu::Screen::Pause {
            Some(BlurScreen::Pause)
        } else if self.menu.screen != crate::menu::Screen::None {
            Some(BlurScreen::Other)
        } else if self.inv.is_open() {
            Some(BlurScreen::Container)
        } else if self.hud.chat_open {
            Some(BlurScreen::Chat)
        } else {
            None
        };
        let want = self.spawned && matches!((self.lz.blur, screen), (Some(b), Some(s)) if b.wanted(s));
        match (want, self.lz_blur_at) {
            (true, None) => self.lz_blur_at = Some(Instant::now()),
            (false, Some(_)) => self.lz_blur_at = None,
            _ => {}
        }
        match (self.lz.blur, self.lz_blur_at) {
            (Some(b), Some(t)) => b.radius_at(t.elapsed().as_secs_f32() * 1000.0),
            _ => 0.0,
        }
    }

    /// `lz_desempenho`: distâncias de entidades e tile entities, hologramas, nomes e os limites de FPS.
    fn lz_perf(&mut self, lzc: &crate::lzcfg::LzConfig) {
        let p = crate::lzcfg::Perf::from(lzc);
        self.entities.perf = p;
        self.tiles.max_dist_sq = (p.tile_distance < 64).then(|| p.tile_dist_sq(4096.0));
        self.perf = p;
    }

    /// `Features.world` (Horário fixo): `setWorldTime` só no cliente.
    fn lz_fixed_time(&mut self) {
        if let Some(t) = self.lz.fixed_time().filter(|_| self.spawned) {
            self.time_of_day = t;
            self.atmos.set_time(t);
        }
    }

    /// Os eixos do F3 para a passada da mão (`h` = altura da tela em pixels).
    fn world_directions_item(&self, view: &crate::camera::View, h: u32) -> DrawItem {
        // Um pixel a 0,1 de distância na projeção da mão.
        let px = 2.0 * 0.1 * (view.hand_fov.to_radians() / 2.0).tan() / h.max(1) as f32;
        let mut geo = mc_world::mesh::Geometry::default();
        interact::world_directions(&mut geo, view.orient, px, white_uv());
        DrawItem { tex: Tex::Ui, geo, translucent: true }
    }

    /// `reducedDebugInfo` do servidor (S19 22/23) ou das opções.
    fn reduced_debug(&self) -> bool {
        self.player.reduced_debug || self.menu.settings.reduced_debug_info
    }

    /// `renderWorldDirections`: os eixos do F3 aparecem (no lugar da mira) com o F3 aberto, sem F1 e sem
    /// `reducedDebugInfo`; só em primeira pessoa, onde ficam na frente dos olhos.
    fn world_directions_on(&self) -> bool {
        self.hud.show_debug && !self.hide_gui && !self.reduced_debug() && self.camera.third_person == 0
    }

    /// `GuiIngame.showCrosshair`: com o F3 aberto (sem `reducedDebugInfo`) não há mira; no espectador, só mirando
    /// uma entidade ou um bloco cujo tile entity é um `IInventory`.
    fn show_crosshair(&self) -> bool {
        if self.hud.show_debug && !self.reduced_debug() {
            return false;
        }
        if self.hud.gamemode != 3 {
            return true;
        }
        if self.target_entity.is_some() {
            return true;
        }
        // O `objectMouseOver`: o `refresh_target` (getMouseOver) também traça blocos no espectador (alcance 4,5).
        self.target.is_some_and(|h| INVENTORY_BLOCKS.contains(&(self.world.block(h.pos.0, h.pos.1, h.pos.2) >> 4)))
    }

    /// A mira do LzTweaks substitui a vanilla neste quadro (`ClientHud.crosshair` cancela o `Pre CROSSHAIRS`).
    fn lz_crosshair_on(&self) -> bool {
        let base = self.spawned && !self.inv.is_open() && self.menu.screen == crate::menu::Screen::None;
        base && self.lz_huds.crosshair.as_ref().is_some_and(|m| m.replaces(self.camera.third_person != 0, self.hud.show_debug, self.hide_gui, self.hud.gamemode == 3))
    }

    fn gui_visible(&self) -> bool {
        !self.hide_gui || self.hud.chat_open || self.inv.is_open() || self.menu.screen != crate::menu::Screen::None
    }

    /// Combinações com F3 de `Minecraft.runTick` (sem tela aberta). F3+F não faz nada na 1.8.9
    /// (`setOptionValue` não trata RENDER_DISTANCE).
    fn f3_combo(&mut self, code: KeyCode) {
        match code {
            KeyCode::KeyD => self.hud.chat.clear(),
            KeyCode::KeyS | KeyCode::KeyT => self.reload_resources(),
            KeyCode::KeyA => self.world.mark_all_dirty(),
            KeyCode::KeyH => {
                self.menu.settings.advanced_item_tooltips ^= true;
                self.menu.settings.save();
            }
            KeyCode::KeyP => {
                self.menu.settings.pause_on_lost_focus ^= true;
                self.menu.settings.save();
            }
            KeyCode::KeyB => self.debug_boxes = !self.debug_boxes,
            _ => {}
        }
    }

    /// O que a tela F3 mostra neste quadro.
    fn debug_info(&self) -> DebugInfo {
        use mc_world::states;
        let s = &self.menu.settings;
        let p = &self.player;
        let (bx, by, bz) = (p.pos.x.floor() as i32, p.pos.y.floor() as i32, p.pos.z.floor() as i32);
        let loaded = (0..256).contains(&by) && self.world.is_loaded(bx, bz);
        let light = crate::entities::light_at(&self.world, p.pos);
        let looking_at = self.target.as_ref().map(|h| {
            let (x, y, z) = h.pos;
            let st = self.world.block(x, y, z);
            let nb = |dx: i32, dy: i32, dz: i32| self.world.block(x + dx, y + dy, z + dz);
            let bits = if states::dyn_count(st >> 4) > 1 { states::actual_bits(&*self.table, st, [x, y, z], &nb) } else { 0 };
            let variant = states::location(st >> 4, st & 15, bits).map_or(String::new(), |l| l.1);
            ((x, y, z), st, variant)
        });
        let gl = self.renderer.as_ref().map_or(Default::default(), |r| {
            let i = &r.adapter_info;
            let vendor = if i.driver.is_empty() { format!("0x{:04X}", i.vendor) } else { i.driver.clone() };
            [vendor, i.name.clone(), format!("{:?} {} {:?}{}", i.backend, i.driver_info, r.present_mode(), if r.desacoplado() { " +cópia" } else { "" }), self.linha_tela.clone()]
        });
        DebugInfo {
            fps: self.fps,
            chunk_updates: self.chunk_updates_shown,
            max_fps: s.max_fps,
            vsync: s.enable_vsync,
            fancy: s.fancy_graphics,
            clouds: s.clouds,
            vbo: s.use_vbo,
            sections_drawn: self.renderer.as_ref().map_or(0, |r| r.drawn_sections.get()),
            render_distance: s.render_distance,
            pending_compile: self.world.dirty.len() + self.mesh_in_flight,
            free_builders: rayon::current_num_threads().saturating_sub(self.mesh_in_flight),
            // O próprio jogador conta no total e, fora da primeira pessoa, entre os desenhados.
            entities_rendered: self.entities.rendered + (self.camera.third_person != 0) as usize,
            entities_total: self.entities.list.len() + 1,
            particles: self.particles.count(),
            columns: self.world.columns.len(),
            pos: [p.pos.x, p.pos.y, p.pos.z],
            yaw: p.yaw,
            pitch: p.pitch,
            loaded,
            biome: mc_world::biome::biome(self.world.biome_at(bx, bz)).name.to_string(),
            sky: light[0] / 17,
            block: light[1] / 17,
            has_sky: self.world.has_sky,
            difficulty: self.difficulty,
            world_time: self.time_of_day.abs(),
            looking_at,
            reduced: p.reduced_debug || s.reduced_debug_info,
            display: self.window.as_ref().map_or((0, 0), |w| (w.inner_size().width, w.inner_size().height)),
            gl,
            extra: if cfg!(target_os = "android") {
                let mut l = self.linhas_android.0.clone();
                if let Some(r) = &self.renderer {
                    // Sem antialiasing: as bordas dos blocos ficam serrilhadas como no 1.8.9 sem OptiFine.
                    l.push(format!("Render: sem antialiasing, mipmap {}, GUI {}x, {:?}", s.mipmap_levels, self.gui_scale(), r.formato()));
                }
                l
            } else {
                Vec::new()
            },
        }
    }

    /// Entradas do tab a partir da lista de jogadores (`getPlayerInfoMap` ordenado pelo
    /// `PlayerComparator`) e, com cabeças, a skin de cada uma das 80 primeiras no atlas.
    fn update_tab(&mut self) {
        use crate::entities::Kind;
        let sb = &self.hud.scoreboard;
        let mut entries: Vec<crate::tab_list::Entry> = self
            .entities
            .players
            .iter()
            .filter(|(uuid, p)| !p.is_npc(uuid.0))
            .map(|(uuid, p)| crate::tab_list::Entry {
                uuid: *uuid,
                profile: p.name.clone(),
                name: match &p.display_name {
                    Some(j) => crate::chat::to_legacy(j),
                    None => sb.format_name(&p.name),
                },
                team: sb.player_team.get(&p.name).cloned().unwrap_or_default(),
                // Servidor que esconde a latência (0 para todos): o que o `/ping` respondeu.
                ping: if p.ping > 0 { p.ping } else { self.ping_tab.ping(&p.name).unwrap_or(p.ping) },
                spectator: p.gamemode == 3,
                head: None,
            })
            .collect();
        entries.sort_by(crate::tab_list::compare);
        if self.hud.tab.heads {
            // getPlayerEntityByUUID: só quem está no mundo tem as partes do modelo (byte 10).
            let mut parts: HashMap<crate::entity_net::Uuid, u8> = HashMap::new();
            for e in self.entities.list.values() {
                if let Kind::Player { uuid, .. } = &e.kind {
                    parts.insert(*uuid, e.meta_byte(10) as u8);
                }
            }
            for (i, e) in entries.iter_mut().take(80).enumerate() {
                let parts = if e.profile == self.name { Some(self.menu.settings.model_parts) } else { parts.get(&e.uuid).copied() };
                // EnumPlayerModelParts: CAPE bit 0, HAT bit 6.
                let hat = parts.is_some_and(|p| p & 0x40 != 0);
                let flip = parts.is_some_and(|p| p & 0x01 != 0) && (e.profile == "Dinnerbone" || e.profile == "Grumm");
                let skin = self.entities.players.get(&e.uuid).and_then(|p| p.skin.clone());
                let textures = self.entities.textures_mut();
                // getLocationSkin: a padrão enquanto a baixada não chegou.
                let url = skin.filter(|s| textures.skin(&s.url).is_some()).map(|s| s.url);
                let source = url.clone().unwrap_or_else(|| crate::skins::default_skin(e.uuid).0.to_string());
                if self.tab_heads.len() <= i {
                    self.tab_heads.push((self.next_favicon, None));
                    self.next_favicon -= 1;
                }
                let key = Some((source.clone(), hat, flip));
                if self.tab_heads[i].1 != key {
                    let img = match &url {
                        Some(u) => textures.skin_image(u).cloned(),
                        None => textures.jar_image(&mut self.jar, &source),
                    };
                    if let (Some(img), Some(r)) = (img, &mut self.renderer) {
                        let (x, y) = icon_origin(self.tab_heads[i].0);
                        let head = crate::tab_list::head_image(&img, hat, flip);
                        r.write_ui(x, y, head.width(), head.height(), head.as_raw());
                        self.tab_heads[i].1 = key;
                    }
                }
                e.head = Some(self.tab_heads[i].0);
            }
        }
        self.hud.tab.entries = entries;
    }

    /// Regrava os ícones de cabeça cuja skin terminou de baixar (o jogo redesenha o ícone a cada quadro).
    fn refresh_heads(&mut self) {
        if self.heads_pending.is_empty() {
            return;
        }
        if let Some(r) = &mut self.renderer {
            self.entities.textures_mut().poll(r);
        }
        for (key, item) in std::mem::take(&mut self.heads_pending) {
            if !self.ensure_entity_icon(key, item.clone()) {
                // ensure_entity_icon já recolocou na fila.
            }
        }
    }

    /// Sai do servidor e mostra `screen` (lista ou motivo da desconexão).
    fn leave(&mut self, screen: crate::menu::Screen) {
        self.stop_net();
        // NetHandlerPlayClient novo a cada conexão: o playerInfoMap (lista do tab) começa vazio. O reset_world
        // só limpa as entidades do mundo (o S01/S07 da mesma conexão mantém a lista), então os nicks do servidor
        // anterior ficavam no tab do próximo.
        self.entities.new_connection();
        self.clear_server_pack();
        self.reset_world(0);
        self.far.set_world(None, self.renderer.as_mut());
        // O rascunho do Chat persistente passa para a próxima conexão (memória da sessão do jogo).
        self.hud = self.hud.for_next_connection();
        // Inventário novo a cada conexão, mas com as opções do LzTweaks: sem isso o `centralizar` voltava a
        // false e, em qualquer servidor, os efeitos de poção empurravam o inventário para a direita.
        self.inv = Inventory { center: self.inv_tweaks.center, ..Inventory::default() };
        self.target = None;
        self.target_entity = None;
        if let Some(m) = self.mush.as_mut() {
            m.fechar_busca();
        }
        self.controle.novo_controlador();
        self.set_grab(false);
        self.menu.in_game = false;
        self.menu.show(screen);
    }

    fn stop_net(&mut self) {
        if let Some(net) = self.net.take() {
            self.closing_connections.push(net.stop());
        }
    }

    /// "Entrar de novo na conta": código de dispositivo numa thread; o navegador abre e o código vai para a área de
    /// transferência. Ao terminar, o jogo volta ao servidor.
    fn start_relogin(&mut self) {
        let Some(rx) = self.session.as_ref().and_then(crate::sessao::entrar_de_novo) else { return };
        self.relogin = Some(rx);
        let aviso = "Pedindo um código à Microsoft...".to_string();
        self.menu.show(crate::menu::Screen::Relogin { aviso, codigo: String::new(), url: String::new() });
    }

    /// Login de novo em andamento e o botão "Entrar de novo" da tela de erro.
    fn poll_sessao(&mut self) {
        let precisa = crate::sessao::precisa_entrar();
        if precisa != self.precisa_entrar {
            self.precisa_entrar = precisa;
            if matches!(self.menu.screen, crate::menu::Screen::Disconnected(..)) {
                self.menu.reinit();
            }
        }
        // O vigia (ou o join) renovou: a sessão da memória acompanha o arquivo.
        if let Some(nova) = crate::sessao::renovada() {
            if self.session.as_ref().is_some_and(|s| s.uuid == nova.uuid) {
                self.menu.session = Some(nova.clone());
                self.session = Some(nova);
            }
        }
        let Some(rx) = &self.relogin else { return };
        let ev = match rx.try_recv() {
            Ok(ev) => ev,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.relogin = None;
                return;
            }
        };
        match ev {
            crate::sessao::Evento::Codigo { url, codigo, abriu, copiou } => {
                let conta = self.session.as_ref().map_or("", |s| s.name.as_str());
                let site = url.trim_start_matches("https://").trim_start_matches("www.");
                let aviso = format!(
                    "1. Abra {site}{}\n2. Entre com a conta {conta}\n3. {} o código abaixo\nO jogo volta ao servidor sozinho.",
                    if abriu { " (o navegador já abriu)" } else { " no navegador" },
                    if copiou { "Cole (Ctrl+V)" } else { "Digite" },
                );
                if matches!(self.menu.screen, crate::menu::Screen::Relogin { .. }) {
                    self.menu.show(crate::menu::Screen::Relogin { aviso, codigo, url });
                }
            }
            crate::sessao::Evento::Pronto(res) => {
                self.relogin = None;
                // Cancelado no meio: a sessão nova fica gravada, mas o jogo não sai da tela em que está.
                let ativo = matches!(self.menu.screen, crate::menu::Screen::Relogin { .. });
                match res {
                    Ok(s) => {
                        self.menu.session = Some(s.clone());
                        self.session = Some(s);
                        if ativo {
                            if self.server.is_empty() {
                                self.menu.show(crate::menu::Screen::ServerList);
                            } else {
                                self.join(self.server.clone());
                            }
                        }
                    }
                    Err(e) if ativo => self.menu.show(crate::menu::Screen::Disconnected("connect.failed".into(), e)),
                    Err(e) => eprintln!("sessão: {e}"),
                }
            }
        }
    }

    fn join(&mut self, addr: String) {
        self.leave(crate::menu::Screen::Connecting(addr.clone()));
        self.server = addr.clone();
        self.menu.servidor = addr.clone();
        self.lz_feat.connected();
        let record = crate::lzcfg::LzConfig::load().bool("mod_replay", "enabled", false);
        self.net = Some(net::start(addr, self.name.clone(), self.session.clone(), record));
    }

    /// Escala da GUI pelas opções (`ScaledResolution`).
    fn gui_scale(&self) -> f32 {
        let (w, h) = self.renderer.as_ref().map_or((1280, 720), |r| r.size());
        self.menu.settings.scale_for(w, h) as f32
    }

    /// Tamanho da tela em pixels de GUI.
    fn gui_size(&self) -> (f32, f32) {
        let (w, h) = self.renderer.as_ref().map_or((1280, 720), |r| r.size());
        let s = self.gui_scale();
        (w as f32 / s, h as f32 / s)
    }

    /// `GuiScreen.isCtrlKeyDown`: qualquer Ctrl seguro.
    fn ctrl_down(&self) -> bool {
        self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight) || self.ctrl_held
    }

    fn shift_held(&self) -> bool {
        self.shift_keys.contains(&true)
    }

    /// A keybind `desc` (`key.forward`...) está apertada? Botões do mouse usam códigos negativos.
    fn bind_down(&self, desc: &str) -> bool {
        let code = self.menu.settings.key(desc);
        match code {
            c if c < 0 => self.controle.teclas.botao(c),
            c if c > 0 => crate::settings::winit_key(c).is_some_and(|k| match k {
                // As telas limpam a fila do jogo, mas Shift pode continuar fisicamente apertado.
                KeyCode::ShiftLeft => self.shift_keys[0],
                KeyCode::ShiftRight => self.shift_keys[1],
                _ => self.keys.contains(&k),
            }),
            _ => false,
        }
    }

    /// Quem está na tab, para o Mush Overlay.
    fn mush_scene(&self) -> crate::mush::Scene<'_> {
        let no_screen = self.grabbed && !self.hud.chat_open && !self.inv.is_open() && self.menu.screen == crate::menu::Screen::None;
        let key = self.mush.as_ref().map_or(0, |m| m.cfg.key);
        mush_scene(&self.entities, &self.hud.scoreboard, &self.server, &self.name, &self.keys, key, self.spawned, no_screen, self.inv.mouse)
    }

    /// Mush Overlay: as fontes do `Ui` vão ao atlas quando a escala muda; desenhado por cima de tudo.
    fn draw_mush(&mut self, w: f32, h: f32, gui_scale: f32) {
        self.conferir_busca_mush();
        let Some(mut m) = self.mush.take() else { return };
        if let (Some(f), Some(r)) = (&mut self.mush_fonts, &mut self.renderer) {
            for font in [&mut f.bold, &mut f.font, &mut f.small] {
                if let Some((x, y, pw, ph, rgba)) = font.build(gui_scale.round().max(1.0) as u32, r.ui_scale(), r.ui_generation()) {
                    r.write_ui_physical(x, y, pw, ph, &rgba);
                }
            }
        }
        if let Some(fonts) = &self.mush_fonts {
            let bed = self.icon_map.get(&icon_key(&bed_item())).copied();
            let no_screen = self.grabbed && !self.hud.chat_open && !self.inv.is_open() && self.menu.screen == crate::menu::Screen::None;
            let sc = mush_scene(&self.entities, &self.hud.scoreboard, &self.server, &self.name, &self.keys, m.cfg.key, self.spawned, no_screen, self.inv.mouse);
            m.draw(&mut self.ui, fonts, &sc, w.ceil(), h.ceil(), |ui, x, y, size, color| {
                if let Some(slot) = bed {
                    let (sx, sy) = mc_render::items::icon_origin(slot);
                    ui.sprite_alpha(x, y, size, size, sx as f32, sy as f32, mc_render::ui::ITEM_PX as f32, mc_render::ui::ITEM_PX as f32, color);
                }
            });
        }
        self.mush = Some(m);
    }

    /// `ClientHud.tick` e `Features.tick` no fim do tick do jogador: cronômetro segurado e combo (o Toggle Sprint
    /// entra como tecla segurada, nas teclas do tick).
    fn lz_tick_features(&mut self) {
        let down = self.grabbed && crate::settings::winit_key(self.lz.stopwatch_key).is_some_and(|k| self.keys.contains(&k));
        self.lz_feat.stopwatch_held(self.lz.stopwatch_key > 0 && down);
        if self.lz.sprint_key == 0 {
            self.lz_feat.sprint = false;
        }
        // Ping do TAB onde a lista não traz a latência (Mush: 0 para todos, mas tem o `/ping nick`).
        if self.lz.ping_consulta && self.hud.show_tab && self.server.to_lowercase().contains(SERVIDOR_COM_PING) {
            let jogadores = self.entities.players.iter().filter(|(u, p)| p.ping <= 0 && !uuid_de_npc(u.0)).map(|(_, p)| p.name.as_str());
            if let Some(comando) = self.ping_tab.proxima(self.hud.ticks, jogadores) {
                self.diag_cliques.log(format!("{} {} ping-tab | enviado: {comando}", self.caixa.tick(), self.caixa.ms()));
                self.send(serverbound::chat(&comando));
            }
        }
        let target = self.lz_feat.combo_target().and_then(|id| self.entities.list.get(&id)).map(|e| e.hurt_time);
        self.lz_feat.tick_combo(target, self.player.hurt_time);
    }

    /// `ClientHud.overlay`: os HUDs do LzTweaks ligados (os glifos da Inter vão ao atlas quando a escala muda).
    /// O `pack.png` do pacote de cima numa casa do atlas, lido de novo só quando o pacote muda.
    fn load_pack_icon(&mut self) {
        let top = self.menu.settings.resource_packs.last().cloned().unwrap_or_default();
        // O atlas da GUI é refeito na recarga de recursos: a geração muda e o ícone é regravado.
        let generation = self.renderer.as_ref().map_or(0, |r| r.ui_generation());
        if self.lz_pack_icon.as_ref().is_some_and(|p| p.0 == top && p.2 == generation) {
            return;
        }
        let png = if top.is_empty() {
            self.jar.default_icon()
        } else {
            mc_render::resources::read_entry(&mc_render::resources::resourcepacks_dir().join(&top), None).and_then(|e| e.icon)
        };
        let slot = self.lz_pack_icon.as_ref().and_then(|p| p.1);
        let mut out = None;
        if let (Some(png), Some(r)) = (png, &mut self.renderer) {
            if let Ok(img) = image::load_from_memory(&png) {
                // Reduzido com filtro (o ícone fica com ~20 px na tela); a casa é reaproveitada na troca de pacote.
                let img = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Triangle);
                let slot = slot.unwrap_or_else(|| {
                    let s = self.next_favicon;
                    self.next_favicon -= 1;
                    s
                });
                let (x, y) = icon_origin(slot);
                r.write_ui(x, y, 32, 32, img.as_raw());
                out = Some(slot);
            }
        }
        self.lz_pack_icon = Some((top, out.or(slot), generation));
    }

    /// Os glifos da Inter no atlas da GUI, regravados quando a escala ou o atlas mudam.
    fn build_lz_glyphs(&mut self, gui_scale: f32) {
        if let (Some(f), Some(r)) = (&mut self.lz_font, &mut self.renderer) {
            if let Some((x, y, pw, ph, rgba)) = f.build(gui_scale.round().max(1.0) as u32, r.ui_scale(), r.ui_generation()) {
                r.write_ui_physical(x, y, pw, ph, &rgba);
            }
        }
    }

    fn draw_lz_huds(&mut self, w: f32, h: f32, gui_scale: f32) {
        if self.lz_huds.is_empty() {
            return;
        }
        self.build_lz_glyphs(gui_scale);
        let (sw, sh) = (w.ceil() as i32, h.ceil() as i32);
        let preview = self.hud.editing_huds;
        if !self.lz_huds.text.is_empty() {
            let held = self.held().map(|s| {
                // getDisplayName + "  " + durabilidade (durability(s, 0)) ou "x" + quantidade.
                let name = s.display_name().map(str::to_string).unwrap_or_else(|| self.lang.stack_name(&s).unwrap_or_default());
                let max = crate::containers::max_damage(s.id);
                let v = if crate::containers::is_damageable(&s) {
                    if max <= 0 { String::new() } else { format!("{}%", ((100.0 * (max - s.damage as i32) as f32 / max as f32) + 0.5).floor().max(0.0) as i32) }
                } else {
                    format!("x{}", s.count)
                };
                (name, v)
            });
            if self.lz_huds.text.iter().any(|t| t.id == "pack") {
                self.load_pack_icon();
            }
            let biome = if self.lz_huds.text.iter().any(|t| t.id == "coords") {
                let (bx, bz) = (self.player.pos.x.floor() as i32, self.player.pos.z.floor() as i32);
                mc_world::biome::biome(self.world.biome_at(bx, bz)).name.to_string()
            } else {
                String::new()
            };
            let p = &self.player;
            let mut d = crate::lzhud::HudData {
                preview,
                fps: self.fps,
                features: &mut self.lz_feat,
                ping: self.entities.players.values().find(|e| e.name == self.name).map(|e| e.ping),
                pos: p.pos.to_array(),
                prev: p.prev.to_array(),
                yaw: p.yaw,
                biome,
                held,
                server: (!self.server.is_empty()).then(|| self.server.clone()),
                saturation: self.hud.food_saturation,
                packs: &self.menu.settings.resource_packs,
                pack_icon: self.lz_pack_icon.as_ref().and_then(|p| p.1),
                world_time: self.time_of_day.abs(),
                sneak_toggled: self.lz.sneak,
            };
            let font = self.lz_font.as_ref();
            // Primeiro os HUDs com posição própria, depois os da âncora de baixo, que se acomodam acima do que já está
            // na tela (placar, ping, os outros dos cantos).
            for anchored in [false, true] {
                for i in 0..self.lz_huds.text.len() {
                    if crate::lzhud::anchored_bottom(&self.lz_huds.text[i].style) != anchored {
                        continue;
                    }
                    let lines = self.lz_huds.lines(i, &mut d);
                    let m = &self.lz_huds.text[i];
                    // No editor um HUD sem valor mostra o nome dele (`draw_text`). Embaixo do painel do menu não aparece,
                    // mas o lugar continua dele (nada pula ao abrir e fechar o menu).
                    let mark = self.ui.mark();
                    if let Some(b) = crate::lzhud::draw_text(&mut self.ui, font, m, &lines, preview, sw, sh, &self.hud.lz_bounds) {
                        crate::hud::hide_under(&mut self.ui, mark, self.hud.menu_cover);
                        self.hud.lz_bounds.push((m.id, b, m.style.scale));
                    }
                }
            }
        }
        let font = self.lz_font.as_ref();
        if let Some(m) = &self.lz_huds.armor {
            let a = |i: usize| self.inv.player.get(i).and_then(Option::as_ref);
            let stacks = [self.inv.hotbar(self.hud.selected), a(5), a(6), a(7), a(8)];
            let icons = &self.icon_map;
            let mark = self.ui.mark();
            let b = crate::lzhud::draw_armor(&mut self.ui, font, m, stacks, sw, sh, &self.hud.lz_bounds, |ui, s, x, y| {
                if let Some(slot) = icons.get(&icon_key(s)) {
                    ui.item_icon(*slot, x, y, 16.0);
                }
            });
            // Sem armadura o editor de HUD mostra o nome.
            let b = b.or_else(|| preview.then(|| crate::lzhud::draw_preview(&mut self.ui, font, &m.style, module_title("armor"), sw, sh, &self.hud.lz_bounds)));
            crate::hud::hide_under(&mut self.ui, mark, self.hud.menu_cover);
            if let Some(b) = b {
                self.hud.lz_bounds.push(("armor", b, m.style.scale));
            }
        }
        // `items` / `resources`: as somas do `mainInventory` (slots 9..44 da janela do jogador).
        let main = self.inv.player.get(9..45);
        for m in &self.lz_huds.items {
            let lines = m.lines(main);
            let icons = &self.icon_map;
            let mark = self.ui.mark();
            let b = crate::lzhud::draw_icons(&mut self.ui, font, &m.style, m.horizontal, &lines, sw, sh, &self.hud.lz_bounds, |ui, s, x, y| {
                if let Some(slot) = icons.get(&icon_key(s)) {
                    ui.item_icon(*slot, x, y, 16.0);
                }
            });
            let b = b.or_else(|| preview.then(|| crate::lzhud::draw_preview(&mut self.ui, font, &m.style, module_title(m.id), sw, sh, &self.hud.lz_bounds)));
            crate::hud::hide_under(&mut self.ui, mark, self.hud.menu_cover);
            if let Some(b) = b {
                self.hud.lz_bounds.push((m.id, b, m.style.scale));
            }
        }
    }

    /// Tecla do zoom do LzTweaks apertada em jogo (`Zoom.wanted`).
    fn zoom_down(&self) -> bool {
        self.grabbed
            && self.spawned
            && self.lz.zoom.as_ref().is_some_and(|z| crate::settings::winit_key(z.key).is_some_and(|k| self.keys.contains(&k)))
    }

    /// Teclas dos mods em jogo (`KeyInputEvent` / `KeyBinding.isPressed` sem tela aberta).
    fn lz_key(&mut self, c: i32) {
        if c <= 0 {
            return;
        }
        // LzTweaksMod.onTick: CONFIG.isPressed() sem tela aberta abre o ConfigScreen.
        if c == self.lz_menu_key {
            self.open_lz_menu();
            return;
        }
        if c == self.lz.item_lock_key {
            let slot = self.hud.selected as usize;
            self.inv.locked_hotbar[slot] = !self.inv.locked_hotbar[slot];
        }
        if let Some(action) = self.lz.waypoint_keys.and_then(|keys| keys.iter().position(|k| *k == c)) {
            let world = self.waypoint_world();
            if self.waypoints.press(action, world, self.player.pos, &mut self.menu.settings.extra) {
                self.menu.settings.save();
            }
        }
        if let Some(msg) = self.lz.autotext_for(c, Instant::now()) {
            self.send(serverbound::chat(&msg));
        }
        // Busca de jogador: Enter com o overlay na tela, ou a tecla dedicada (se o jogador escolheu uma).
        if c == ENTER_LWJGL && self.mush.as_ref().is_some_and(|m| m.covering()) {
            self.abrir_busca_mush(KeyCode::Enter);
            return;
        }
        if let Some(k) = self.mush.as_ref().filter(|m| m.cfg.busca_key == c).and_then(|_| crate::settings::winit_key(c)) {
            self.abrir_busca_mush(k);
            return;
        }
        if let Some(m) = self.mush.as_mut().filter(|m| m.cfg.key == c) {
            m.key_pressed();
        }
        // RearView.tick: a tecla liga e desliga o módulo (e grava no cfg).
        if c == self.lz.rear_key {
            let on = self.lz.rear.is_some();
            if crate::lzcfg::LzConfig::set_bool("mod_rearview", "enabled", !on).is_ok() {
                self.reload_lz_from(&crate::lzcfg::LzConfig::load());
            }
        }
        if c == self.lz.sneak_key {
            self.lz.sneak = !self.lz.sneak;
        }
        if c == self.lz.stopwatch_key {
            self.lz_feat.stopwatch_pressed();
        }
        if c == self.lz.sprint_key {
            self.lz_feat.sprint = !self.lz_feat.sprint;
        }
        // PerspectiveMod.onKeyPress: alterna, a câmera começa no olhar do jogador e força a visão de costas.
        if c == self.lz.perspective_key {
            if self.lz.perspective.take().is_some() {
                self.camera.third_person = self.lz.prev_view;
            } else {
                self.lz.perspective = Some((self.player.yaw, self.player.pitch));
                self.lz.prev_view = self.camera.third_person;
                self.camera.third_person = 1;
            }
        }
    }

    /// A tecla `code` é a da keybind `desc`?
    fn is_bind(&self, desc: &str, code: KeyCode) -> bool {
        let c = self.menu.settings.key(desc);
        c > 0 && crate::settings::lwjgl_code(code) == c
    }

    fn waypoint_world(&self) -> String {
        format!("{}|{}", self.server.to_ascii_lowercase(), self.dimension)
    }

    /// C15 Client Settings com idioma, distância, chat e partes da skin.
    fn send_client_settings(&self) {
        let s = &self.menu.settings;
        self.send(serverbound::client_settings_full(
            &s.language,
            s.render_distance.clamp(2, 32) as u8,
            s.chat_visibility as u8,
            s.chat_colors,
            s.model_parts,
        ));
    }

    /// Aplica o que mudou nas opções: som, vsync, tela cheia, idioma e pacote de opções.
    fn apply_settings(&mut self) {
        // Pack desligado por erro do wgpu: malhas de novo no formato normal e a opção volta a desligado.
        if self.renderer.as_mut().is_some_and(|r| std::mem::take(&mut r.shaderpack_failed)) {
            self.world.mark_all_dirty();
            self.menu.settings.shader_pack.clear();
            self.menu.settings.save();
        }
        // A cada quadro (só age depois de um `surface.configure`): o intervalo 0 do Android e a taxa da tela.
        #[cfg(target_os = "android")]
        if let Some(r) = &mut self.renderer {
            crate::android_fps::aplicar(r, self.menu.settings.enable_vsync);
        }
        if self.applied.as_ref() == Some(&self.menu.settings) {
            return;
        }
        let s = self.menu.settings.clone();
        let old = self.applied.take();
        self.sound.set_volumes(s.sound);
        // gameSettings.fovSetting e viewBobbing alimentam a câmera do EntityRenderer.
        self.camera.fov_setting = s.fov;
        self.camera.view_bobbing = s.view_bobbing;
        if let Some(r) = &mut self.renderer {
            r.set_vsync(s.enable_vsync);
        }
        if let Some(w) = &self.window {
            if old.as_ref().map(|o| o.fullscreen) != Some(s.fullscreen) && (w.fullscreen().is_some() != s.fullscreen) {
                w.set_fullscreen(if s.fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
            }
        }
        // Shaderpack trocado nas opções: o pack novo e todas as malhas de novo (o terreno muda de formato).
        if old.as_ref().is_some_and(|o| o.shader_pack != s.shader_pack) {
            if let Some(r) = &mut self.renderer {
                let path = crate::shaderpacks::path_of(&s.shader_pack);
                match r.set_shaderpack(path.as_deref(), self.atmos.world.dimension, crate::gen_block_names::BLOCK_NAMES) {
                    Ok((name, errs)) => {
                        println!("shaderpack: {}", if name.is_empty() { "desligado" } else { &name });
                        for e in errs {
                            eprintln!("shaderpack: {e}");
                        }
                    }
                    Err(e) => eprintln!("shaderpack: {e}"),
                }
            }
            self.world.mark_all_dirty();
        }
        // GameSettings.setOptionValue(GRAPHICS) -> RenderGlobal.loadRenderers: folhas novas e todas as malhas de novo.
        if old.as_ref().is_some_and(|o| o.fancy_graphics != s.fancy_graphics) {
            let mut table = (*self.table).clone();
            table.set_fancy_leaves(self.visuals.fancy_leaves(s.fancy_graphics));
            self.table = Arc::new(table);
            self.world.mark_all_dirty();
        }
        if std::mem::take(&mut self.menu.reload_cape) {
            self.entities.reload_optifine_cape(&self.name);
        }
        if self.menu.language_changed {
            self.menu.language_changed = false;
            crate::lang::install(&s.language, crate::lang::en_us_text().as_deref());
            self.lang = crate::lang::Lang::load(&s.language);
        }
        if let Some(o) = &old {
            let net_fields = |x: &crate::settings::Settings| (x.language.clone(), x.render_distance, x.chat_visibility, x.chat_colors, x.model_parts);
            if net_fields(o) != net_fields(&s) && self.spawned {
                self.send_client_settings();
            }
        }
        self.applied = Some(s);
    }

    /// O login Microsoft avisa o código e depois a conta (ou o erro).
    fn poll_login(&mut self) {
        let Some(rx) = &self.login_rx else { return };
        while let Ok(ev) = rx.try_recv() {
            match ev {
                crate::msa::Event::Code { url, code } => {
                    let _ = crate::desktop::open_url(&url);
                    let copied = crate::desktop::set(&code);
                    let mut lines = vec![format!("Abra {url}"), format!("e digite o código: {code}")];
                    if copied {
                        lines.push("O código foi copiado.".into());
                    }
                    lines.push("Esperando a aprovação...".into());
                    self.menu.login_status = lines;
                }
                crate::msa::Event::Done(Ok(acc)) => {
                    self.use_account(&acc);
                    self.login_rx = None;
                    return;
                }
                crate::msa::Event::Done(Err(e)) => {
                    self.menu.login_status = vec!["Não foi possível entrar:".to_string(), e];
                    self.login_rx = None;
                    return;
                }
            }
        }
    }

    /// A conta escolhida vale para as próximas conexões; volta ao menu principal.
    fn use_account(&mut self, acc: &crate::msa::Account) {
        self.session = acc.session();
        self.name = acc.name().to_string();
        self.menu.account = self.name.clone();
        self.menu.login_status.clear();
        self.menu.show(crate::menu::Screen::MainMenu);
    }

    /// Resultado de uma tela.
    fn menu_action(&mut self, a: Option<crate::menu::Action>, el: &ActiveEventLoop) {
        match a {
            Some(crate::menu::Action::LoginMicrosoft) => match crate::msa::client_id() {
                Some(id) => {
                    self.menu.login_status = vec!["Pedindo o código à Microsoft...".to_string()];
                    self.login_rx = Some(crate::msa::start_device_login(id));
                }
                None => {
                    self.menu.login_status = vec![
                        "Falta o Client ID do seu app Microsoft (Azure).".to_string(),
                        "Defina MINE_RS_MS_CLIENT_ID ou crie o arquivo".to_string(),
                        format!("{}", crate::settings::config_dir().join("microsoft-client-id").display()),
                    ];
                }
            },
            Some(crate::menu::Action::LoginOffline(nick)) => {
                let acc = crate::msa::Account::Offline(nick);
                let _ = acc.save();
                self.use_account(&acc);
            }
            Some(crate::menu::Action::Join(addr)) => self.join(addr),
            Some(crate::menu::Action::Resume) => {
                self.menu.screen = crate::menu::Screen::None;
                self.set_grab(true);
            }
            Some(crate::menu::Action::Disconnect) => self.leave(crate::menu::Screen::ServerList),
            Some(crate::menu::Action::Respawn) => self.send(serverbound::client_status(serverbound::STATUS_PERFORM_RESPAWN)),
            Some(crate::menu::Action::ToTitle) => self.leave(crate::menu::Screen::MainMenu),
            Some(crate::menu::Action::ReloadResources) => self.reload_resources(),
            Some(crate::menu::Action::ServerPackAnswer(url, hash, yes)) => {
                // ServerData.setResourceMode + ServerList.saveSingleServer.
                if let Some(i) = self.server_entry() {
                    self.menu.servers[i].resource_mode = if yes { 0 } else { 1 };
                    self.menu.save_servers();
                }
                self.set_grab(true);
                if yes {
                    self.accept_server_pack(url, hash);
                } else {
                    self.send_pack_status(&hash, crate::server_pack::Status::Declined);
                }
            }
            Some(crate::menu::Action::LinkAnswer(url, open, copy)) => {
                if copy {
                    crate::desktop::set(&url);
                }
                if open {
                    crate::desktop::open_url(&url);
                }
                // confirmClicked -> displayGuiScreen(GuiChat): o chat reabre com o texto inicial.
                self.hud.open_chat("");
                self.set_grab(false);
            }
            Some(crate::menu::Action::Quit) => el.exit(),
            Some(crate::menu::Action::Reconnect) => {
                if !self.server.is_empty() {
                    self.join(self.server.clone());
                }
            }
            Some(crate::menu::Action::Relogin) => self.start_relogin(),
            Some(crate::menu::Action::CancelRelogin) => {
                crate::sessao::cancelar_login();
                self.relogin = None;
            }
            None => {}
        }
    }

    /// Ícones dos servidores que chegaram pelo ping.
    fn update_favicons(&mut self) {
        // Ícones (pack.png) da tela de pacotes de recursos.
        if self.menu.packs.is_some() {
            let default_icon = self.jar.default_icon();
            let requests = self.menu.packs.as_mut().map(|p| p.take_icon_requests(default_icon.as_deref())).unwrap_or_default();
            for (id, png) in requests {
                let Ok(img) = image::load_from_memory(&png) else { continue };
                let img = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Nearest);
                let slot = self.next_favicon;
                self.next_favicon -= 1;
                let (x, y) = icon_origin(slot);
                if let Some(r) = &mut self.renderer {
                    r.write_ui(x, y, 32, 32, img.as_raw());
                    if let Some(p) = &mut self.menu.packs {
                        p.icons.insert(id, slot);
                    }
                }
            }
        }
        for (i, png) in self.menu.poll() {
            let Ok(img) = image::load_from_memory(&png) else { continue };
            let img = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Nearest);
            let slot = match self.menu.servers[i].icon_slot {
                Some(s) => s,
                None => {
                    let s = self.next_favicon;
                    self.next_favicon -= 1;
                    s
                }
            };
            let (x, y) = icon_origin(slot);
            if let Some(r) = &mut self.renderer {
                r.write_ui(x, y, 32, 32, img.as_raw());
                self.menu.servers[i].icon_slot = Some(slot);
            }
        }
        // Ícones salvos no servers.dat, uma vez.
        for i in 0..self.menu.servers.len() {
            if self.menu.servers[i].icon_slot.is_none() {
                if let Some(png) = self.menu.servers[i].icon_png.take() {
                    if let Ok(img) = image::load_from_memory(&png) {
                        let img = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Nearest);
                        let slot = self.next_favicon;
                        self.next_favicon -= 1;
                        let (x, y) = icon_origin(slot);
                        if let Some(r) = &mut self.renderer {
                            r.write_ui(x, y, 32, 32, img.as_raw());
                            self.menu.servers[i].icon_slot = Some(slot);
                        }
                    }
                }
            }
        }
    }

    /// `Minecraft.refreshResources`: relê pacotes, modelos, atlas, GUI, fonte, idiomas, sons e
    /// animações sem reiniciar o jogo, e refaz as malhas do mundo.
    fn reload_resources(&mut self) {
        let t0 = Instant::now();
        self.pets.texturas_mudaram();
        let chosen = crate::packs::selected(&mut self.menu.settings);
        let paths = crate::packs::stack_paths(&chosen, self.server_pack.as_ref());
        for e in self.jar.set_packs(&paths) {
            eprintln!("pacote de recursos ignorado: {e}");
        }
        let mut table = BlockTable::with_models(&mut |p| self.jar.bytes(p));
        if self.visuals.connected_textures {
            crate::connected_textures::load(&mut self.jar, &mut table);
        }
        table.set_fancy_leaves(self.visuals.fancy_leaves(self.menu.settings.fancy_graphics));
        let (atlas, missing) = match build_atlas(&mut self.jar, &table.textures) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("recarga de recursos: {e}");
                return;
            }
        };
        self.table = Arc::new(table);
        if !missing.is_empty() {
            eprintln!("texturas não encontradas: {}", missing.join(", "));
        }
        let (ui_rgba, font) = build_ui_atlas(&mut self.jar);
        self.anim = Animations::load(&mut self.jar, &self.table.textures, atlas.tile);
        if let Some(r) = &mut self.renderer {
            r.replace_atlases(&atlas, &ui_rgba);
            self.entities.textures_mut().reload_jar(r);
            self.atmos.custom_sky = load_sky_textures(&mut self.jar, r);
        } else {
            self.atlas = Some((atlas, ui_rgba));
        }
        self.ui = UiBatch::new(font);
        self.entities.clear_names();
        // Tudo que foi gravado no atlas da GUI se perdeu: ícones de item, favicons e ícones de pacote.
        self.icons = ItemIcons::default();
        self.icon_map.clear();
        self.heads_pending.clear();
        self.tab_heads.clear();
        self.items = Default::default();
        self.next_favicon = mc_render::ui::ITEM_SLOTS - 1;
        self.menu.reset_icons();
        crate::lang::install(&self.menu.settings.language, crate::lang::en_us_text().as_deref());
        self.lang = crate::lang::Lang::load(&self.menu.settings.language);
        self.sound.reload(&mut self.jar);
        self.world.mark_all_dirty();
        println!("recursos recarregados em {} ms ({} pacotes)", t0.elapsed().as_millis(), self.jar.pack_names().len());
    }

    /// Entrada do servidor atual na lista (o `ServerData` do Java), pelo endereço.
    fn server_entry(&self) -> Option<usize> {
        self.menu.servers.iter().position(|s| s.ip.eq_ignore_ascii_case(&self.server))
    }

    fn send_pack_status(&self, hash: &str, status: crate::server_pack::Status) {
        self.send(crate::server_pack::status_packet(hash, status));
    }

    /// `NetHandlerPlayClient.handleResourcePack`.
    fn on_resource_pack(&mut self, url: String, hash: String) {
        use crate::server_pack::Status;
        if let Some(name) = url.strip_prefix("level://") {
            // Pacote de um mundo local: `<.minecraft>/saves/<nome>` (no Windows, `%APPDATA%\.minecraft`).
            let file = local_pack_path(name).filter(|f| f.is_file());
            if let Some(file) = file {
                self.send_pack_status(&hash, Status::Accepted);
                self.server_pack = Some(file);
                self.reload_resources();
                self.send_pack_status(&hash, Status::SuccessfullyLoaded);
            } else {
                self.send_pack_status(&hash, Status::FailedDownload);
            }
            return;
        }
        // resourceMode: 0 ligado, 1 desligado, 2 perguntar (sem entrada na lista = perguntar).
        let mode = self.server_entry().map_or(2, |i| self.menu.servers[i].resource_mode);
        match mode {
            0 => self.accept_server_pack(url, hash),
            1 => self.send_pack_status(&hash, Status::Declined),
            _ => {
                self.set_grab(false);
                self.menu.show(crate::menu::Screen::ServerPack(url, hash));
            }
        }
    }

    /// Modo de jogo e nível de xp para as telas de container.
    fn inv_env(&self) -> crate::containers::Env {
        crate::containers::Env { creative: self.hud.gamemode == 1, level: self.hud.xp_level }
    }

    fn sync_inv_binds(&mut self) {
        let st = &self.menu.settings;
        let b = &mut self.inv.binds;
        for i in 0..9 {
            b.hotbar[i] = st.key(&format!("key.hotbar.{}", i + 1));
        }
        b.drop = st.key("key.drop");
        b.inventory = st.key("key.inventory");
        b.chat = st.key("key.chat");
        self.inv.env = self.inv_env();
    }

    /// Envia os pacotes das telas e devolve o mouse ao mundo quando a tela se fechou sozinha.
    fn drain_inv(&mut self) {
        self.inv.env = self.inv_env();
        for p in self.inv.take_packets() {
            self.send(p);
        }
        for name in std::mem::take(&mut self.inv.sounds) {
            self.sound.play_ui(name, 0.25, 1.0);
        }
        // A tile entity da placa muda junto com a digitação e fica com o texto final ao fechar.
        let edited = self.inv.editing_sign().map(|(p, l)| (p, l.clone())).or_else(|| self.inv.sign_done.take());
        if let Some((pos, lines)) = edited {
            if let Some(t) = self.tiles.tiles.get_mut(&pos) {
                t.text = lines;
            }
        }
        if self.inv.take_closed() {
            self.set_grab(true);
        }
    }

    fn container_event(&mut self, e: crate::container_net::ContainerEvent) {
        use crate::container_net::ContainerEvent as E;
        match e {
            E::Property { window, id, value } => self.inv.set_property(window, id, value),
            E::Trades { window, trades } => self.inv.set_trades(window, trades),
            E::SignEditor { pos } => {
                // `handleSignEditorOpen`: sem tile entity de placa no lugar, abre uma placa vazia.
                let block = (self.world.block(pos.0, pos.1, pos.2) >> 4) as u16;
                let lines = self.tiles.tiles.get(&pos).filter(|_| crate::tile_entities::is_sign(block)).map_or_else(Default::default, |t| t.text.clone());
                self.server_screen_replaces_chat();
                self.inv.open_sign(pos, block, lines);
                self.set_grab(false);
            }
            E::BookOpen => {
                // `MC|BOpen`: só abre com um livro escrito na mão.
                let slot = 36 + self.hud.selected as usize;
                if let Some(book) = self.inv.hotbar(self.hud.selected).filter(|b| b.id == crate::gui_special::WRITTEN_BOOK).cloned() {
                    self.server_screen_replaces_chat();
                    self.inv.open_book(book, false, self.name.clone(), slot);
                    self.set_grab(false);
                }
            }
            E::UseBed { entity, pos } => {
                // `handleUseBed` -> `trySleep`: o `GuiSleepMP` abre pelo laço de `tick_sleep`; outro jogador deita na
                // cama (`crate::cama`: é assim que o Murder do Mush mostra os cadáveres).
                if Some(entity) == self.entities.own_id {
                    self.own_sleep(pos);
                } else {
                    self.entities.use_bed(entity, pos, &self.world);
                }
            }
        }
    }

    /// `downloadResourcePack`: avisa o servidor, baixa (ou usa o cache) e aplica.
    fn accept_server_pack(&mut self, url: String, hash: String) {
        use crate::server_pack::Status;
        self.send_pack_status(&hash, Status::Accepted);
        // clearResourcePack: o pacote anterior sai logo.
        if self.server_pack.take().is_some() {
            self.reload_resources();
        }
        let (tx, generation) = (self.pack_tx.clone(), self.pack_gen);
        std::thread::spawn(move || {
            let mut last = (String::new(), -1);
            let result = crate::server_pack::prepare(&crate::server_pack::dir(), &url, &hash, &mut |msg, pct| {
                let message = if msg.is_empty() { last.0.clone() } else { msg.to_string() };
                if (message.clone(), pct) != last {
                    last = (message.clone(), pct);
                    let _ = tx.send(PackEvent::Progress { generation, message, percent: pct });
                }
            });
            let _ = tx.send(PackEvent::Done { generation, hash, result });
        });
    }

    /// Andamento dos downloads do pacote do servidor (`GuiScreenWorking`) e conclusão.
    fn poll_server_pack(&mut self) {
        use crate::server_pack::Status;
        while let Ok(ev) = self.pack_rx.try_recv() {
            match ev {
                PackEvent::Progress { generation, message, percent } if generation == self.pack_gen => {
                    self.menu.working = ("Downloading Resource Pack".to_string(), message, percent);
                    if self.menu.screen != crate::menu::Screen::Working {
                        self.set_grab(false);
                        self.menu.show(crate::menu::Screen::Working);
                    }
                }
                PackEvent::Done { generation, hash, result } if generation == self.pack_gen => {
                    // setDoneWorking: fecha a tela de progresso.
                    if self.menu.screen == crate::menu::Screen::Working {
                        self.menu.screen = crate::menu::Screen::None;
                        self.set_grab(true);
                    }
                    match result {
                        Ok(file) => {
                            self.server_pack = Some(file);
                            self.reload_resources();
                            self.send_pack_status(&hash, Status::SuccessfullyLoaded);
                        }
                        Err(e) => {
                            eprintln!("pacote do servidor: {e}");
                            self.send_pack_status(&hash, Status::FailedDownload);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// `clearResourcePack` ao sair do servidor.
    fn clear_server_pack(&mut self) {
        self.pack_gen = self.pack_gen.wrapping_add(1);
        if self.server_pack.take().is_some() {
            self.reload_resources();
        }
    }

    /// Abre a busca de jogador do Mush Overlay (`abriu`: a tecla que abriu, ainda apertada). O nick da mira, se é
    /// jogador da tab, já vem no campo.
    fn abrir_busca_mush(&mut self, abriu: KeyCode) {
        if self.mush_fonts.is_none() {
            self.mush_fonts = crate::mush::MushFonts::load();
        }
        if self.mush_fonts.is_none() {
            return;
        }
        let pre = self.target_entity.and_then(|(id, _)| self.entities.list.get(&id)).and_then(|e| match &e.kind {
            crate::entities::Kind::Player { uuid, .. } => self.entities.players.get(uuid),
            _ => None,
        });
        let pre = pre.map(|p| crate::mush::displayed_name(p.display_name.as_deref().map(crate::chat::to_plain).as_deref(), &p.name).to_string()).filter(|n| crate::mush::valid_name(n));
        let Some(m) = self.mush.as_mut() else { return };
        m.abrir_busca(pre.as_deref(), [crate::settings::winit_key(m.cfg.key), Some(abriu)]);
        self.menu.show(crate::menu::Screen::MushBusca);
        self.set_grab(false);
    }

    fn fechar_busca_mush(&mut self) {
        if let Some(m) = self.mush.as_mut() {
            m.fechar_busca();
        }
        if self.menu.screen == crate::menu::Screen::MushBusca {
            self.menu.screen = crate::menu::Screen::None;
            self.set_grab(true);
        }
    }

    /// A busca e a tela andam juntas: outra tela por cima (morte, desconexão) fecha a busca, e a busca fechada pelo
    /// overlay (saiu do mundo) fecha a tela.
    fn conferir_busca_mush(&mut self) {
        let aberta = self.mush.as_ref().is_some_and(|m| m.busca.is_some());
        let tela = self.menu.screen == crate::menu::Screen::MushBusca;
        if aberta != tela {
            if tela {
                self.fechar_busca_mush();
            } else if let Some(m) = self.mush.as_mut() {
                m.fechar_busca();
            }
        }
    }

    fn open_lz_menu(&mut self) {
        if self.mush_fonts.is_none() {
            self.mush_fonts = crate::mush::MushFonts::load();
        }
        if self.mush_fonts.is_none() {
            return;
        }
        for m in crate::lzmenu::MODULES {
            let key = icon_key(&mc_protocol::nbt::Slot { id: m.icon.0, count: 1, damage: m.icon.1, nbt: None, raw_nbt: Vec::new() });
            if !self.icon_map.contains_key(&key) {
                self.ensure_icon(key);
            }
        }
        self.lz_menu = Some(crate::lzmenu::LzMenu::open(self.lz_menu_filter, self.lz_menu_section));
        self.menu.show(crate::menu::Screen::LzModules);
        self.set_grab(false);
    }

    fn close_lz_menu(&mut self) {
        if let Some(mut m) = self.lz_menu.take() {
            m.close_all();
            self.lz_menu_filter = m.filter;
            self.lz_menu_section = m.section;
            self.reload_lz_from(&m.cfg);
        }
        self.hud.editing_huds = false;
        self.menu.screen = crate::menu::Screen::None;
        self.set_grab(true);
    }

    fn lz_menu_out(&mut self, out: crate::lzmenu::Out) {
        use crate::lzmenu::Out;
        match out {
            Out::Close => self.close_lz_menu(),
            Out::Config => {
                if let Some(m) = self.lz_menu.take() {
                    self.reload_lz_from(&m.cfg);
                    self.lz_menu = Some(m);
                }
            }
            Out::Game(opt, v) => {
                self.set_game_opt(opt, v);
                self.menu.settings.save();
            }
            Out::Key(desc, code) => self.set_lz_key(&desc, code),
            Out::Preset(p) => self.lz_preset(p),
            Out::Benchmark => {
                // startBenchmark + displayGuiScreen(null).
                let now = Instant::now();
                self.bench = Some((now, Vec::new(), now));
                if let Some(r) = &mut self.renderer {
                    r.medir_gpu(false);
                    r.medir_gpu(true);
                }
                self.bench_result = "Medindo... feche o menu e jogue normalmente por 15 s.".to_string();
                self.close_lz_menu();
            }
            Out::GameOptions => self.menu.open(crate::menu::Screen::Options),
            Out::Controls => self.menu.open(crate::menu::Screen::Controls),
            // O `LzMenu` já gravou e devolveu `Config`; não chega aqui.
            Out::Of(..) | Out::None => {}
        }
    }

    /// Valor de uma opção de vídeo como o `GameSettings` (`getOptionFloatValue`/`getOptionOrdinalValue`).
    fn game_opt(&self, opt: crate::lzopts::GameOpt) -> f64 {
        use crate::lzopts::GameOpt::*;
        let s = &self.menu.settings;
        let b = |v: bool| if v { 1.0 } else { 0.0 };
        match opt {
            RenderDistance => s.render_distance as f64,
            MaxFps => s.max_fps as f64,
            VSync => b(s.enable_vsync),
            Graphics => b(s.fancy_graphics),
            Ao => s.ambient_occlusion as f64,
            Clouds => s.clouds as f64,
            Particles => s.particles as f64,
            Shadows => b(s.entity_shadows),
            Mipmap => s.mipmap_levels as f64,
            Vbo => b(s.use_vbo),
            Bobbing => b(s.view_bobbing),
            HeldTooltips => b(s.held_item_tooltips),
            AdvancedTooltips => b(s.advanced_item_tooltips),
        }
    }

    fn set_game_opt(&mut self, opt: crate::lzopts::GameOpt, v: f64) {
        use crate::lzopts::GameOpt::*;
        let s = &mut self.menu.settings;
        let (i, on) = (v.round() as i32, v >= 0.5);
        match opt {
            RenderDistance => s.render_distance = i.clamp(2, 16),
            MaxFps => s.max_fps = i.clamp(10, 260),
            VSync => s.enable_vsync = on,
            Graphics => s.fancy_graphics = on,
            Ao => s.ambient_occlusion = i.clamp(0, 2),
            Clouds => s.clouds = i.clamp(0, 2),
            Particles => s.particles = i.clamp(0, 2),
            Shadows => s.entity_shadows = on,
            Mipmap => s.mipmap_levels = i.clamp(0, 4),
            Vbo => s.use_vbo = on,
            Bobbing => s.view_bobbing = on,
            HeldTooltips => s.held_item_tooltips = on,
            AdvancedTooltips => s.advanced_item_tooltips = on,
        }
    }

    /// `KeyBinding.setKeyCode` + `saveOptions`: a tecla vai para o options.txt (`key_<descrição>`).
    fn set_lz_key(&mut self, desc: &str, code: i32) {
        let k = format!("key_{desc}");
        let s = &mut self.menu.settings;
        match s.extra.iter_mut().find(|(n, _)| *n == k) {
            Some(e) => e.1 = code.to_string(),
            None => s.extra.push((k, code.to_string())),
        }
        s.save();
        if desc == "key.lztweaks.config" {
            self.lz_menu_key = code;
        }
        if let Some(m) = self.lz_menu.take() {
            self.reload_lz_from(&m.cfg);
            self.lz_menu = Some(m);
        }
    }

    /// `Performance.preset` sem a parte do OptiFine.
    fn lz_preset(&mut self, p: u8) {
        use crate::lzopts::GameOpt::*;
        let pick = |a: f64, b: f64, c: f64| match p {
            0 => a,
            1 => b,
            _ => c,
        };
        for (o, v) in [
            (RenderDistance, pick(4.0, 8.0, 12.0)),
            (MaxFps, 260.0),
            (VSync, 0.0),
            (Graphics, pick(0.0, 0.0, 1.0)),
            (Ao, pick(0.0, 1.0, 2.0)),
            (Clouds, pick(0.0, 0.0, 2.0)),
            (Particles, pick(2.0, 1.0, 0.0)),
            (Shadows, pick(0.0, 0.0, 1.0)),
            (Vbo, 1.0),
            (Mipmap, pick(0.0, 2.0, 4.0)),
        ] {
            self.set_game_opt(o, v);
        }
        self.menu.settings.save();
        if let Some(mut m) = self.lz_menu.take() {
            for k in ["limitarSemFoco", "cullingOclusao", "cullingParticulas", "semChecagemGl"] {
                m.cfg.set("lz_desempenho", k, "true");
                let _ = crate::lzcfg::LzConfig::write_prop("lz_desempenho", k, 'B', "true");
            }
            self.lz_menu = Some(m);
        }
    }

    /// `Performance.frame` / `finishBenchmark`: 15 s de tempos de quadro, com o tempo de GPU quando a placa mede.
    fn bench_frame(&mut self) {
        let Some((start, frames, last)) = &mut self.bench else { return };
        let now = Instant::now();
        frames.push(now.duration_since(*last).as_secs_f32() * 1000.0);
        *last = now;
        if now.duration_since(*start).as_secs_f32() < 15.0 {
            return;
        }
        let f = std::mem::take(frames);
        self.bench = None;
        let gpu = self.renderer.as_ref().and_then(|r| r.gpu_resumo());
        if self.stats.is_none() {
            if let Some(r) = &mut self.renderer {
                r.medir_gpu(false);
            }
        }
        if f.len() < 10 {
            self.bench_result = "Poucos quadros medidos.".to_string();
            return;
        }
        let r = crate::rota::resumo(&f);
        self.bench_result = format!("{:.0} FPS  •  quadro {:.1} ms, p99 {:.1}, pior {:.1}", 1000.0 / r.media, r.media, r.p99, r.pior);
        if let Some(g) = gpu.filter(|g| !g.quadros.is_empty()) {
            self.bench_result += &format!("  •  GPU {:.1} ms", crate::rota::resumo(&g.quadros).media);
        }
    }

    /// Um tick da rota de benchmark: a câmera vai para a pose do trajeto (sem física) e a medição liga no começo.
    fn tick_rota(&mut self) {
        let pronto = self.world.dirty.is_empty() && self.mesh_in_flight == 0;
        let Some(r) = &mut self.rota else { return };
        let (pos, yaw, pitch, ev) = r.tick(pronto);
        let p = &mut self.player;
        // Longe da posição anterior (começo, pose fixa): sem interpolar do lugar antigo.
        let pulo = (p.pos - pos).length() > 4.0;
        p.set_position(pos);
        p.vel = DVec3::ZERO;
        (p.yaw, p.pitch) = (yaw, pitch);
        if pulo {
            p.teleport(pos, yaw, pitch);
        }
        if ev == crate::rota::Evento::Comecou {
            // MINE_RS_ROTA_GPU=0: sem os timestamps, que na Intel esvaziam o pipeline a cada marca e baixam o FPS.
            let gpu = std::env::var("MINE_RS_ROTA_GPU").map_or(true, |v| v != "0");
            if let Some(rr) = &mut self.renderer {
                rr.medir_gpu(false);
                rr.medir_gpu(gpu);
            }
            println!("[rota] mundo {}; voando", if pronto { "pronto" } else { "incompleto" });
        }
    }

    /// Fim da rota: grava o relatório (JSON) e imprime o resumo.
    fn fim_da_rota(&mut self) {
        let Some(r) = &self.rota else { return };
        let gpu = self.renderer.as_ref().and_then(|rr| rr.gpu_resumo());
        let adaptador = self.renderer.as_ref().map_or(String::new(), |rr| rr.adapter_name.clone());
        let s = &self.menu.settings;
        let opcoes = serde_json::json!({
            "distancia": s.render_distance,
            "fps_max": s.max_fps,
            "graficos_fancy": s.fancy_graphics,
            "mipmap": s.mipmap_levels,
            "lod": self.far.active(),
            "fora_da_tela": std::env::var_os("MINE_RS_FORA_DA_TELA").is_some(),
        });
        let (json, linha) = r.relatorio(gpu.as_ref(), &adaptador, opcoes);
        println!("{linha}");
        if let Some(path) = &r.saida {
            if let Err(e) = std::fs::write(path, json) {
                eprintln!("rota: não gravou {}: {e}", path.display());
            }
        }
    }

    /// O que o menu do RSHIFT lê do jogo, atualizado no lugar (nada de mapa, lista ou texto novo por quadro). A
    /// memória vem do /proc uma vez por segundo.
    fn fill_lz_host(&mut self, h: &mut crate::lzmenu::Host) {
        use crate::lzopts::GameOpt::*;
        for o in [RenderDistance, MaxFps, VSync, Graphics, Ao, Clouds, Particles, Shadows, Mipmap, Vbo, Bobbing, HeldTooltips, AdvancedTooltips] {
            let v = self.game_opt(o);
            match h.game.get_mut(&o) {
                Some(x) => *x = v,
                None => {
                    h.game.insert(o, v);
                }
            }
        }
        for (k, v) in &self.menu.settings.extra {
            let (Some(k), Ok(v)) = (k.strip_prefix("key_"), v.trim().parse::<i32>()) else { continue };
            match h.keys.get_mut(k) {
                Some(x) => *x = v,
                None => {
                    h.keys.insert(k.to_string(), v);
                }
            }
        }
        h.fps = self.fps as i32;
        if h.bench != self.bench_result {
            h.bench.clone_from(&self.bench_result);
        }
        if self.lz_mem_at.is_none_or(|t| t.elapsed().as_secs_f32() >= 1.0) {
            self.lz_mem_at = Some(Instant::now());
            let rss = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 4096 / 1_048_576;
            h.mem.clear();
            let _ = std::fmt::Write::write_fmt(&mut h.mem, format_args!("{rss} MB em uso pelo jogo"));
        }
        let labels = |id: &str| match crate::lzcfg::VANILLA_TARGETS.iter().position(|t| *t == id) {
            Some(i) => crate::lzcfg::VANILLA_NAMES[i],
            None => match crate::lzcfg::TITULO_TARGETS.iter().position(|t| *t == id) {
                Some(i) => crate::lzcfg::TITULO_NAMES[i],
                None => crate::lzmenu::MODULES.iter().find(|m| m.id == id).map_or("", |m| m.title),
            },
        };
        h.huds.clear();
        let hud = &self.hud;
        h.huds.extend(hud.lz_bounds.iter().map(|(id, b, s)| crate::lzmenu::HudTarget { id, label: labels(id), b: *b, scale: *s, empty: !hud.vanilla_piece_shown(id) }));
        h.mouse_down = self.gui_left_down;
        h.in_world = self.spawned;
    }

    /// O vidro (menu e HUDs, TAB, placar) e o fundo dos nomes, na abertura e a cada mudança no menu.
    fn apply_lz_glass(&mut self, lzc: &crate::lzcfg::LzConfig) {
        self.lz_glass = glass_options(lzc);
        self.hud.sidebar_glass = lzc.bool("lz_interface", crate::lzopts::GLASS_SIDEBAR, false);
        self.hud.tab.glass = lzc.bool("lz_interface", crate::lzopts::GLASS_TAB, false);
        self.hud.tab.ping_ms = lzc.present() && lzc.bool("mod_ping", "enabled", true) && lzc.bool("mod_ping", "tab", true);
        self.entities.label_bg = crate::lzcfg::LabelBg::from(lzc);
        // "Fundo dos nomes" ligado manda no fundo de todo nome de jogador (Nametags, o próprio nick e o ping acima).
        if self.entities.label_bg.on {
            let bg = self.entities.label_bg.players;
            for st in [&mut self.entities.name_style, &mut self.entities.own_style, &mut self.entities.ping_style].into_iter().flatten() {
                st.bg = bg;
            }
        }
    }

    /// `Config.sync` depois de uma mudança no menu: tudo o que vem do lztweaks.cfg é lido de novo; o estado em
    /// uso (agachar alternado, zoom, perspectiva) continua.
    fn reload_lz_from(&mut self, lzc: &crate::lzcfg::LzConfig) {
        use crate::lzcfg::*;
        let (cat, chave, padrao) = crate::menu::SAIR_CTRL_CFG;
        if self.menu.sair_com_ctrl != lzc.bool(cat, chave, padrao) {
            self.menu.sair_com_ctrl = !self.menu.sair_com_ctrl;
            self.menu.reinit();
        }
        let ctm_before = self.visuals.connected_textures;
        let leaves_before = self.visuals.fancy_leaves(self.menu.settings.fancy_graphics);
        self.visuals = Visuals::load();
        self.atmos.vis = self.visuals;
        self.hud.vis = self.visuals;
        self.camera.dynamic_fov = self.visuals.dynamic_fov;
        self.camera.hurtcam = self.visuals.hurtcam;
        self.particles.hidden = self.visuals.hidden_particles;
        // Como o OptiFine (`refreshResources` ao mudar Texturas ligadas): as regras do CTM entram ou saem da tabela.
        if self.visuals.connected_textures != ctm_before {
            self.reload_resources();
        } else if self.visuals.fancy_leaves(self.menu.settings.fancy_graphics) != leaves_before {
            // Árvores: como a troca de Gráficos, folhas novas e todas as malhas de novo.
            let mut table = (*self.table).clone();
            table.set_fancy_leaves(self.visuals.fancy_leaves(self.menu.settings.fancy_graphics));
            self.table = Arc::new(table);
            self.world.mark_all_dirty();
        }
        self.inv_tweaks = InventoryTweaks::from(lzc);
        self.inv.center = self.inv_tweaks.center;
        self.aura = crate::aura::AuraCfg::from(lzc);
        self.trilha = crate::aura::trilha::TrilhaCfg::from(lzc);
        self.pet = crate::pets::PetCfg::from(lzc);
        self.explosao = crate::explosao::ExplosaoCfg::from(lzc);
        if !self.explosao.ligado {
            self.explosao_fx.limpar();
        }
        self.buraco = crate::buraco_negro::BuracoCfg::from(lzc);
        if !self.buraco.ligado {
            self.buraco_fx.limpar();
        }
        self.abate = crate::abate::AbateCfg::from(lzc);
        if !self.abate.ligado {
            self.abate_fx.limpar(&mut self.entities.abate_palco);
            self.entities.abate_soltar();
        }
        let mut lz = crate::lzmods::LzMods::from(lzc, &self.menu.settings);
        lz.sneak = self.lz.sneak && lz.sneak_key > 0;
        lz.perspective = self.lz.perspective.take();
        lz.prev_view = self.lz.prev_view;
        if lz.autogg.is_some() {
            (lz.gg_at, lz.gg_last) = (self.lz.gg_at, self.lz.gg_last);
        }
        self.lz = lz;
        self.entities.tnt_timer = lzc.bool("mod_tnttimer", "enabled", false);
        self.entities.hit_strength = hit_strength(lzc);
        if self.lz.item_lock_key == 0 {
            self.inv.locked_hotbar.fill(false);
        }
        self.entities.name_style = NameStyle::from(lzc, "mod_nametags");
        self.entities.own_style = NameStyle::from(lzc, "mod_ownnametag");
        self.entities.ping_style = NameStyle::ping_above(lzc);
        self.lz_huds = crate::lzhud::LzHuds::from(lzc);
        self.apply_lz_glass(lzc);
        self.hud.lz_scoreboard = ScoreboardHud::from(lzc);
        self.hud.lz_potions = PotionHud::from(lzc);
        self.hud.lz_vanilla = VanillaHud::from(lzc);
        self.hud.lz_titulos = crate::lzcfg::Titulos::from(lzc);
        self.lz_perf(lzc);
        self.hud.chat.lz = LzChat::from(lzc);
        self.hud.chat_persist.cfg = crate::chat_persist::ChatPersistCfg::from(lzc);
        let (mush_key, busca_key) = mush_keys(&self.menu.settings);
        match (crate::mush::MushCfg::from(lzc, mush_key, busca_key), self.mush.as_mut()) {
            (Some(cfg), Some(m)) => m.cfg = cfg,
            (Some(cfg), None) => self.mush = Some(crate::mush::MushOverlay::new(cfg)),
            (None, _) => self.mush = None,
        }
        let needs_font = self.lz_huds.needs_font() || self.hud.lz_scoreboard.as_ref().is_some_and(|m| !m.mc_font);
        if needs_font && self.lz_font.is_none() {
            self.lz_font = crate::lzhud::LzFont::load();
        }
        self.board_dirty = true;
    }

    /// `ClientScreen.drawScreen` dos menus do LzTweaks: as fontes do `Ui` no atlas e os ícones de item.
    fn draw_lz_menu(&mut self, w: f32, h: f32, gui_scale: f32) {
        let Some(mut menu) = self.lz_menu.take() else { return };
        if let (Some(f), Some(r)) = (&mut self.mush_fonts, &mut self.renderer) {
            for font in [&mut f.bold, &mut f.font, &mut f.small] {
                if let Some((x, y, pw, ph, rgba)) = font.build(gui_scale.round().max(1.0) as u32, r.ui_scale(), r.ui_generation()) {
                    r.write_ui_physical(x, y, pw, ph, &rgba);
                }
            }
        }
        self.fill_lz_host(menu.host_mut());
        let mut out = crate::lzmenu::Out::None;
        if let Some(fonts) = &self.mush_fonts {
            let icons = &self.icon_map;
            out = menu.draw(&mut self.ui, fonts, w, h, gui_scale, self.inv.mouse, |ui, (id, damage), x, y, size, a| {
                let key = icon_key(&mc_protocol::nbt::Slot { id, count: 1, damage, nbt: None, raw_nbt: Vec::new() });
                if let Some(slot) = icons.get(&key) {
                    let (sx, sy) = mc_render::items::icon_origin(*slot);
                    let px = mc_render::ui::ITEM_PX as f32;
                    ui.sprite_alpha(x, y, size, size, sx as f32, sy as f32, px, px, ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24 | 0xFF_FFFF);
                }
            });
        }
        self.hud.editing_huds = menu.editing_huds();
        self.lz_menu = Some(menu);
        self.lz_menu_out(out);
    }

    /// `displayGuiScreen(new GuiDownloadTerrain)`: substitui o container ou o chat aberto, sem C0D. Com o Chat
    /// persistente o chat fica aberto por cima da tela (`draw_chat_over_screen`) e com as teclas.
    fn download_terrain(&mut self) {
        self.inv.close_silently();
        self.chat_swap(crate::chat_persist::Swap::LoadTerrain);
        self.menu.show(crate::menu::Screen::DownloadTerrain);
        self.terrain_ticks = 0;
        self.set_grab(false);
    }

    /// Troca de tela do servidor com o chat talvez aberto (`Hud::chat_swap`). O `GuiSleepMP` também é um chat: se
    /// ele fechou, o `tick_sleep` o abre de novo quando não houver tela (`runTick` com o jogador dormindo).
    fn chat_swap(&mut self, t: crate::chat_persist::Swap) -> bool {
        let open = self.hud.chat_swap(t);
        if !open {
            self.sleep_gui = false;
        }
        open
    }

    /// `displayGuiScreen(GuiContainer/GuiEditSign/GuiScreenBook)` vindo do servidor: a tela nova substitui o
    /// `GuiChat` (`onGuiClosed`); o texto não enviado fica no rascunho do Chat persistente.
    fn server_screen_replaces_chat(&mut self) {
        self.chat_swap(crate::chat_persist::Swap::ServerScreen);
    }

    fn close_screen(&mut self) {
        if let Some(p) = self.inv.close() {
            self.send(p);
        }
        self.set_grab(true);
    }
}

/// Blocos que reagem ao clique direito (`Block.onBlockActivated` retorna true).
/// Metadata do bloco colocado pelo `ItemBlock.onItemUse`, só para os blocos sem `onBlockPlaced` próprio:
/// `getMetadata` devolve o dano nos `ItemMultiTexture`/`ItemCloth`/`ItemColored` e 0 no `ItemBlock` comum;
/// os troncos (`BlockLog.onBlockPlaced`) pegam o eixo da face clicada.
/// Opção "LOD": malha cheia até 8 colunas do jogador, células de 2 blocos até 16 e de 4 depois. Com o nível
/// atual (`cur`), só troca quando a distância passa uma coluna do limite (andar na borda não refaz a malha).
fn lod_level(on: bool, dist: i32, cur: Option<u8>) -> u8 {
    if !on {
        return 0;
    }
    let level = |d: i32| if d <= 8 { 0 } else if d <= 16 { 1 } else { 2 };
    match cur {
        Some(c) if (level(dist - 1)..=level(dist + 1)).contains(&c) => c,
        _ => level(dist),
    }
}

fn place_meta(id: u16, damage: u16, face: u8) -> Option<u16> {
    Some(match id {
        1 | 3 | 5 | 12 | 19 | 24 | 35 | 95 | 97 | 98 | 159 | 168 | 179 => damage,
        2 | 4 | 7 | 13..=16 | 20 | 21 | 22 | 41 | 42 | 45..=49 | 56 | 57 | 73 | 79 | 80 | 82 | 87 | 88 | 89 | 112 | 121 | 129 | 133 | 152 | 153 | 165 | 169
        | 172..=174 => 0,
        // EnumAxis: Y = 0, X = 4, Z = 8.
        17 | 162 => (damage & 3) | [0, 0, 8, 8, 4, 4][face.min(5) as usize],
        _ => return None,
    })
}

/// `Block.isReplaceable` do bloco clicado: ar, líquidos, mato, arbusto seco, fogo, cipó e neve de uma camada.
fn replaceable_clicked(state: u16) -> bool {
    match state >> 4 {
        78 => state & 15 == 0,
        id => replaceable_material(id),
    }
}

/// `Material.isReplaceable`: ar, água, lava, vine (mato, arbusto seco, cipó), fogo e camada de neve.
fn replaceable_material(id: u16) -> bool {
    matches!(id, 0 | 8..=11 | 31 | 32 | 51 | 78 | 106)
}

/// `if (f > 0.0F || f1 > 0.0F)` do `attackTargetEntityWithCurrentItem`: `f` é o `generic.attackDamage` do jogador no
/// cliente e `f1` o bônus de dano dos encantamentos do item contra o alvo.
fn golpe_tem_efeito(dano_de_ataque: f32, bonus_de_encantamento: f32) -> bool {
    dano_de_ataque > 0.0 || bonus_de_encantamento > 0.0
}

/// `Entity.preventEntitySpawning`: vivos, suporte de armadura, barco, carrinho, TNT acesa, bloco caindo e cristal.
fn prevents_spawning(kind: &crate::entities::Kind) -> bool {
    use crate::entities::Kind;
    use crate::naovivas::{BOAT, CRYSTAL, FALLING_BLOCK, MINECART, TNT};
    match kind {
        Kind::Player { .. } | Kind::Mob(_) => true,
        Kind::Object { kind, .. } => matches!(*kind, crate::entities::ARMOR_STAND | BOAT | MINECART | TNT | FALLING_BLOCK | CRYSTAL),
    }
}

/// `Block.onBlockActivated` que devolve true no cliente (o clique direito "pega" no bloco): inclui as cercas
/// (`BlockFence`: true no cliente por causa da coleira), o sensor de luz e o ovo do dragão.
fn interactive_block(id: u16) -> bool {
    matches!(
        id,
        23 | 25 | 26 | 54 | 58 | 61 | 62 | 64 | 69 | 71 | 77 | 84 | 85 | 92..=94 | 96 | 107 | 113 | 116..=118 | 122 | 130 | 137 | 138
            | 143 | 145 | 146 | 149 | 150 | 151 | 154 | 158 | 167 | 178 | 183..=197
    )
}

/// Texturas do céu do pacote atual: as `environment/*.png` (sol, lua, nuvens, céu do End, chuva e neve) e as
/// camadas do `CustomSky` (`mcpatcher/sky`). Roda na criação do renderizador e a cada troca de pacote, como o
/// `TextureManager.onResourceManagerReload` + `CustomSky.update` do Java.
fn load_sky_textures(jar: &mut Jar, r: &mut Renderer) -> crate::custom_sky::CustomSky {
    for (tex, path) in [
        (SkyTex::Sun, "environment/sun"),
        (SkyTex::Moon, "environment/moon_phases"),
        (SkyTex::Clouds, "environment/clouds"),
        (SkyTex::EndSky, "environment/end_sky"),
        (SkyTex::Rain, "environment/rain"),
        (SkyTex::Snow, "environment/snow"),
    ] {
        match jar.texture(path) {
            Some(img) => r.set_sky_texture(tex, img.width(), img.height(), img.as_raw()),
            None => eprintln!("textura {path} ausente no jar"),
        }
    }
    r.clear_custom_sky_textures();
    let (sky, images) = crate::custom_sky::CustomSky::load(jar);
    let max = r.max_texture_dim();
    for (i, img) in images.into_iter().enumerate() {
        let img = fit_texture(img, max);
        r.set_sky_texture(SkyTex::Custom(i as u8), img.width(), img.height(), img.as_raw());
    }
    sky
}

/// Reduz (mantendo a proporção) a imagem que passa do maior lado de textura da GPU.
fn fit_texture(img: image::RgbaImage, max: u32) -> image::RgbaImage {
    let side = img.width().max(img.height());
    if side <= max || max == 0 {
        return img;
    }
    let (w, h) = ((img.width() as u64 * max as u64 / side as u64).max(1) as u32, (img.height() as u64 * max as u64 / side as u64).max(1) as u32);
    eprintln!("céu do pacote: textura {}x{} reduzida para {w}x{h} (limite da GPU {max})", img.width(), img.height());
    image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
}

/// `Item.onItemRightClick` dos arremessáveis, que gasta um da pilha no próprio cliente fora do criativo
/// (`ItemSnowball`, `ItemEgg`, `ItemExpBottle`, `ItemPotion` de arremesso e `ItemEnderPearl`, que no criativo
/// nem é atirada): o `sendUseItem` devolve true e vem o `resetEquippedProgress2`. Pendente: balde, frasco,
/// barco e armadura, que dependem do mundo ou do inventário.
fn throw_consumes_one(id: i16, damage: i16, creative: bool) -> bool {
    !creative && (matches!(id, 332 | 344 | 368 | 384) || id == 373 && damage & SPLASH_POTION != 0)
}

/// Id do encantamento Inquebrável (`Enchantment.unbreaking`).
const UNBREAKING: i32 = 34;

/// Classe do item na mão para o desgaste: `ItemSword`, `ItemTool` (pá, picareta, machado) e `ItemShears`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wear {
    Sword,
    Tool,
    Shears,
}

fn wear_kind(id: i16) -> Option<Wear> {
    match id {
        267 | 268 | 272 | 276 | 283 => Some(Wear::Sword),
        256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => Some(Wear::Tool),
        359 => Some(Wear::Shears),
        _ => None,
    }
}

/// `Item.hitEntity`: espada 1, ferramenta 2, o resto (tesoura e enxada inclusive) nada.
fn hit_wear(id: i16) -> i32 {
    match wear_kind(id) {
        Some(Wear::Sword) => 1,
        Some(Wear::Tool) => 2,
        _ => 0,
    }
}

/// Blocos em que a tesoura se gasta (`ItemShears.onBlockDestroyed`): folhas, teia, mato, vinha, fio e lã.
const SHEARS_BLOCKS: [u16; 7] = [18, 161, 30, 31, 106, 132, 35];

/// `Item.onBlockDestroyed`: espada 2 e ferramenta 1 em bloco com dureza diferente de zero; tesoura 1 nos dela.
fn block_wear(id: i16, block: u16) -> i32 {
    let hard = interact::hardness(block) != 0.0;
    match wear_kind(id) {
        Some(Wear::Sword) if hard => 2,
        Some(Wear::Tool) if hard => 1,
        Some(Wear::Shears) if SHEARS_BLOCKS.contains(&block) => 1,
        _ => 0,
    }
}

/// Blocos cujo tile entity é um `IInventory` na 1.8.9: baú, baú com armadilha, fornalha (apagada e acesa),
/// ejetor, liberador, funil, suporte de poções e sinalizador.
const INVENTORY_BLOCKS: [u16; 9] = [54, 146, 61, 62, 23, 158, 154, 117, 138];

/// Bit de `ItemPotion.isSplash` no dano da poção.
const SPLASH_POTION: i16 = 0x4000;

/// `Item.onItemUse` que devolve true num bloco (o servidor também recebe o C08 posicionado e não o do ar).
/// Os condicionais seguem o bloco clicado; balde, comida, arco e espada devolvem false (vão para o C08 do ar).
fn item_uses_on_block(id: i16, block: u16, face: u8) -> bool {
    match id {
        // Placa, portas, redstone, açúcar, bolo, cama, repetidor, suporte de poções, caldeirão, vaso, cabeça,
        // comparador, bola de fogo, isqueiro, ovo de criação, moldura, pintura, suporte de armadura, fogos.
        323 | 324 | 330 | 331 | 338 | 354 | 355 | 356 | 379 | 380 | 390 | 397 | 404 | 385 | 259 | 383 | 389 | 321 | 416 | 401
        | 427..=431 => true,
        // Carrinhos só em trilho; enxada em terra/grama com a face de cima; sementes em terra arada.
        328 | 342 | 343 | 407 | 408 => matches!(block, 27 | 28 | 66 | 157),
        290..=294 => matches!(block, 2 | 3) && face == 1,
        295 | 361 | 362 | 391 | 392 => block == 60 && face == 1,
        // Olho do fim na moldura do portal; coleira na cerca.
        381 => block == 120,
        420 => matches!(block, 85 | 113 | 188..=192),
        _ => false,
    }
}

impl Game {
    /// `inventory.currentItem = slot`: o C09 sai no `syncCurrentPlayItem` do tick ou da próxima ação.
    fn select_slot(&mut self, slot: u8) {
        self.hud.selected = slot;
    }

    /// `Minecraft.runTick`: sem tela e dormindo abre o `GuiSleepMP`; ele fecha quando o jogador acorda.
    fn tick_sleep(&mut self) {
        if self.sleep_gui {
            if !self.player.sleep.sleeping {
                self.sleep_gui = false;
                self.hud.close_chat();
                self.set_grab(true);
            }
        } else if self.player.sleep.sleeping && self.spawned && !self.menu.dead && self.menu.screen == crate::menu::Screen::None && !self.inv.is_open() && !self.hud.chat_open {
            self.sleep_gui = true;
            self.hud.open_chat("");
            self.set_grab(false);
        }
    }

    /// `GuiSleepMP.wakeFromSleep`: C0B STOP_SLEEPING. Quem acorda é o servidor (animação 2); no mundo de
    /// teste, sem servidor, o próprio cliente faz esse papel.
    fn wake_from_sleep(&mut self) {
        let own = self.entities.own_id.unwrap_or(0);
        self.send(serverbound::entity_action(own, 2, 0));
        if self.test.is_some() {
            self.player.wake_up(&self.world, &self.table);
        }
    }

    /// `handleUseBed` do próprio jogador: o `trySleep` desmonta (`mountEntity(null)`) e deita na cama (ou no centro do
    /// bloco, sem cama). A tela de dormir abre pelo `tick_sleep`.
    fn own_sleep(&mut self, bed: (i32, i32, i32)) {
        if let Some(own) = self.entities.own_id {
            self.entities.mount(own, None, &mut self.player);
        }
        self.player.try_sleep(&self.world, bed);
    }

    /// `GuiSleepMP.keyTyped`: Esc acorda e Enter manda a mensagem sem fechar. Devolve se tratou a tecla.
    fn sleep_key(&mut self, code: KeyCode) -> bool {
        if !self.sleep_gui {
            return false;
        }
        match code {
            KeyCode::Escape => self.wake_from_sleep(),
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let msg = self.hud.chat_screen.as_ref().map(|c| c.input.text.trim().to_string()).unwrap_or_default();
                if !msg.is_empty() {
                    self.send_chat_line(&msg, true);
                }
                // Limpa o texto e continua com o chat aberto.
                if let Some(c) = &mut self.hud.chat_screen {
                    c.input.set_text(&mut self.ui, "");
                }
                self.hud.chat.reset_scroll();
            }
            _ => return false,
        }
        true
    }

    /// Clique do mouse no `GuiSleepMP`: só o botão `multiplayer.stopSleeping` (id 1).
    fn sleep_click(&mut self) {
        let (w, h) = self.gui_size();
        let (mx, my) = (self.inv.mouse.0 as i32, self.inv.mouse.1 as i32);
        if crate::gui_special::sleep_button(w, h).pressed(mx, my) {
            self.sound.play_ui("gui.button.press", 0.25, 1.0);
            self.wake_from_sleep();
        }
    }

    /// Tecla com o chat aberto (`GuiChat.keyTyped`).
    fn chat_key(&mut self, code: KeyCode, text: Option<&str>) {
        let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight) || self.ctrl_held;
        let shift = self.shift_held();
        let fx = self.hud.chat_key(&mut self.ui, code, text, ctrl, shift);
        self.apply_chat_effects(fx);
    }

    /// `GuiScreen.sendChatMessage(msg, addToHistory)`: histórico e C01 (no máximo 100 caracteres).
    pub fn send_chat_line(&mut self, msg: &str, add_to_history: bool) {
        self.hud.remember_sent(msg, add_to_history);
        let msg: String = msg.chars().take(100).collect();
        self.send(serverbound::chat(&msg));
    }

    /// O que a tela do chat pediu: enviar, fechar, Tab, abrir link.
    fn apply_chat_effects(&mut self, fx: Vec<crate::chat_gui::ChatEffect>) {
        use crate::chat_gui::ChatEffect;
        for e in fx {
            match e {
                ChatEffect::Send(msg, history) => self.send_chat_line(&msg, history),
                ChatEffect::Close => {
                    self.hud.close_chat();
                    // Fechado por cima do GuiDownloadTerrain (Chat persistente): o cursor só prende com o mundo.
                    if self.menu.screen == crate::menu::Screen::None {
                        self.set_grab(true);
                    }
                }
                ChatEffect::TabComplete(text) => {
                    // Mirando um bloco, vai a posição dele (`objectMouseOver`).
                    let looking = self.target.as_ref().map(|h| h.pos);
                    self.send(serverbound::tab_complete(&text, looking));
                }
                ChatEffect::OpenLink(url) => {
                    crate::desktop::open_url(&url);
                }
                ChatEffect::ConfirmLink(url) => {
                    // displayGuiScreen(GuiConfirmOpenLink): o GuiChat fecha (onGuiClosed).
                    self.hud.close_chat();
                    self.menu.in_game = true;
                    self.menu.show(crate::menu::Screen::LinkConfirm(url));
                }
            }
        }
    }

    /// Clique do botão `button` com o chat aberto.
    fn chat_click(&mut self, button: i32) {
        let shift = self.shift_held();
        let fx = self.hud.chat_click(&mut self.ui, button, shift);
        self.apply_chat_effects(fx);
    }
}

/// O jogo como mundo do [`crate::controle::Controle`]: a mira, os blocos e o item vêm do estado do cliente; os
/// efeitos são os do mundo do cliente (os pacotes do PlayerControllerMP o controle manda).
impl crate::controle::Mundo for Game {
    fn mira(&self) -> crate::controle::Mira {
        use crate::controle::Mira;
        match (self.target_entity, self.target) {
            (Some((id, _)), _) => Mira::Entidade(id),
            (None, Some(h)) => Mira::Bloco { pos: h.pos, face: h.face },
            (None, None) => Mira::Nada,
        }
    }
    fn atualizar_mira(&mut self) {
        self.refresh_target();
    }
    fn bloco(&self, pos: crate::controle::Pos) -> u16 {
        self.world.block(pos.0, pos.1, pos.2)
    }
    fn dureza(&self, estado: u16) -> f32 {
        self.relative_hardness(estado)
    }
    fn item(&self) -> Option<mc_protocol::nbt::Slot> {
        self.held()
    }
    fn slot(&self) -> u8 {
        self.hud.selected
    }
    fn modo(&self) -> u8 {
        self.hud.gamemode
    }
    fn na_borda(&self, pos: crate::controle::Pos) -> bool {
        self.border.contains(pos.0, pos.2)
    }
    fn pode_quebrar(&self, pos: crate::controle::Pos) -> bool {
        let block = self.world.block(pos.0, pos.1, pos.2) >> 4;
        self.held().is_some_and(|h| crate::containers::tag_allows(&h, "CanDestroy", block))
    }
    fn usando(&self) -> bool {
        self.player.is_using_item()
    }
    fn tela(&self) -> bool {
        self.tela_aberta()
    }
    fn foco(&self) -> bool {
        self.grabbed
    }
    fn enviar(&mut self, pacote: Vec<u8>) {
        self.send(pacote);
    }
    fn balancar(&mut self) {
        self.swing();
    }
    fn balancar_local(&mut self) {
        self.player.swing_item();
    }
    fn atacar(&mut self, id: i32) {
        self.attack_target_entity_with_current_item(id);
    }
    fn quebrar(&mut self, pos: crate::controle::Pos, estado: u16) {
        self.destroy_block(pos, estado);
    }
    fn apagar_fogo(&mut self, pos: crate::controle::Pos, face: u8) -> bool {
        self.extinguish_fire(pos, face)
    }
    fn batida(&mut self, pos: crate::controle::Pos, face: u8) {
        self.particles.setting = self.menu.settings.particles;
        penv!(self, env, { self.particles.block_hit(&env, pos, face as usize) });
    }
    fn som_quebrando(&mut self, pos: crate::controle::Pos, estado: u16) {
        if let Some(t) = crate::sound::block_sound(estado >> 4) {
            let at = DVec3::new(pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5);
            self.sound.play(&t.step_sound(), (t.volume() + 1.0) / 8.0, t.frequency() * 0.5, at);
        }
    }
    fn direito_no_bloco(&mut self, pos: crate::controle::Pos, face: u8) -> bool {
        let Some(hit) = self.target.filter(|h| h.pos == pos && h.face == face) else { return false };
        let held = self.held();
        let sneaking = self.player.sneaking;
        self.on_player_right_click(hit, held.as_ref(), sneaking)
    }
    fn direito_na_entidade(&mut self, id: i32) -> bool {
        let at = self.target_entity.filter(|t| t.0 == id).map_or(DVec3::ZERO, |t| t.1);
        let held = self.held();
        let sneaking = self.player.sneaking;
        self.right_click_entity(id, at, held.as_ref(), sneaking)
    }
    fn usar_item(&mut self, item: &mc_protocol::nbt::Slot) -> bool {
        self.send_use_item(item)
    }
    fn reequipar(&mut self) {
        self.first_person.reset_equipped();
    }
    fn meio(&mut self) {
        self.middle_click_mouse();
    }
    fn parar_de_usar(&mut self) {
        self.player.item_use = None;
        self.use_slot = None;
    }
}

impl ApplicationHandler for Game {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("mine-rs 1.8.9")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.exit_reason = Some(format!("não abri a janela: {e}"));
                el.exit();
                return;
            }
        };
        let (atlas, ui_rgba) = self.atlas.take().expect("atlas carregado");
        match pollster::block_on(Renderer::new(window.clone(), &atlas, &ui_rgba)) {
            Ok(mut r) => {
                println!("GPU: {}", r.adapter_name);
                r.cpu.ligado = self.prof.on;
                self.atmos.custom_sky = load_sky_textures(&mut self.jar, &mut r);
                // Shaderpack do OptiFine: só pela MINE_RS_SHADERPACK (testes); o botão das opções de vídeo saiu.
                let pack = std::env::var_os("MINE_RS_SHADERPACK").map(std::path::PathBuf::from);
                if let Some(p) = pack {
                    match r.set_shaderpack(Some(&p), 0, crate::gen_block_names::BLOCK_NAMES) {
                        Ok((name, errs)) => {
                            println!("shaderpack: {name}");
                            for e in errs {
                                eprintln!("shaderpack: {e}");
                            }
                        }
                        Err(e) => eprintln!("shaderpack: {e}"),
                    }
                }
                self.renderer = Some(r);
            }
            Err(e) => {
                self.exit_reason = Some(format!("falha ao iniciar a GPU: {e}"));
                el.exit();
                return;
            }
        }
        #[cfg(target_os = "linux")]
        {
            use winit::platform::x11::ActiveEventLoopExtX11;
            self.captura.x11 = el.is_x11();
        }
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.toque.ativo {
            match &event {
                WindowEvent::Touch(t) => {
                    if t.phase == winit::event::TouchPhase::Started {
                        self.toque.mouse = false;
                    }
                    self.toque_evento(el, t.id, t.phase, (t.location.x, t.location.y));
                    return;
                }
                // PC de teste (MINE_RS_TOUCH=1): o botão esquerdo é um dedo.
                WindowEvent::CursorMoved { position, .. } if self.toque.emular_mouse => {
                    self.mouse_emulado.0 = (position.x, position.y);
                    if self.mouse_emulado.1 {
                        self.toque_evento(el, 0, winit::event::TouchPhase::Moved, self.mouse_emulado.0);
                    }
                    return;
                }
                WindowEvent::MouseInput { state, button: MouseButton::Left, .. } if self.toque.emular_mouse => {
                    let apertou = *state == ElementState::Pressed;
                    self.mouse_emulado.1 = apertou;
                    let fase = if apertou { winit::event::TouchPhase::Started } else { winit::event::TouchPhase::Ended };
                    self.toque_evento(el, 0, fase, self.mouse_emulado.0);
                    return;
                }
                WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                    // Posição de verdade = o Android tirou a captura (app em segundo plano): vale o ponteiro dele.
                    if matches!(event, WindowEvent::CursorMoved { .. }) {
                        self.cursor_virtual = None;
                    }
                    self.usar_mouse();
                }
                _ => {}
            }
        }
        self.evento_janela(el, event);
    }

    fn device_event(&mut self, el: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        // PC de teste com toque: o mouse é o dedo, não gira a câmera nem clica pelo dispositivo.
        if self.toque.emular_mouse {
            return;
        }
        if let DeviceEvent::Button { button, state } = event {
            // X11 com o mouse capturado: o botão vem do dispositivo e vale no lugar do evento da janela, que some
            // quando o cursor escondido está em cima de outra janela (`crate::captura`).
            let apertou = state == ElementState::Pressed;
            let capturado = self.grabbed && !self.tela_aberta();
            if let Some(lw) = self.captura.botao_cru(button, apertou, capturado) {
                self.botao_do_jogo(lw, apertou);
            }
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if self.toque.ativo {
                self.usar_mouse();
            }
            if self.grabbed {
                self.olhar(dx, dy);
            } else if let (Some((x, y)), Some(w)) = (self.cursor_virtual, &self.window) {
                // Cursor desenhado dos menus no Android: o deslocamento cru em contagens do mouse, ampliado porque
                // a tela do celular tem muito mais pixels por polegada que um monitor.
                const GANHO: f64 = 1.5;
                let size = w.inner_size();
                let x = (x + dx * GANHO).clamp(0.0, size.width.saturating_sub(1) as f64);
                let y = (y + dy * GANHO).clamp(0.0, size.height.saturating_sub(1) as f64);
                self.cursor_virtual = Some((x, y));
                self.evento_janela(el, WindowEvent::CursorMoved { device_id: id, position: winit::dpi::PhysicalPosition::new(x, y) });
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.apply_settings();
        let t = Instant::now();
        self.update(el);
        self.prof.add(0, t);
        self.print_stats();
        let now = Instant::now();
        if now >= self.next_frame {
            if let (Some(w), false) = (&self.window, self.occluded) {
                w.request_redraw();
            }
            // limitFramerate 260 = ilimitado; vsync fica com o Fifo. getLimitFramerate: 30 (ou o fpsMenus do LzTweaks)
            // no menu sem mundo e o limite sem foco do LzTweaks (FrameCap).
            let fps = self.perf.limit_framerate(self.menu.settings.max_fps.max(0) as u32, self.spawned, self.menu.screen != crate::menu::Screen::None, self.focused);
            let frame = if fps >= 260 { Duration::ZERO } else { Duration::from_nanos(1_000_000_000 / fps.max(10) as u64) };
            self.next_frame = now + frame;
        }
        // Acorda no próximo quadro ou no próximo tick, o que vier antes.
        let next_tick = now + Duration::from_secs_f64((TICK - self.tick_acc).max(0.0));
        el.set_control_flow(ControlFlow::WaitUntil(self.next_frame.min(next_tick)));
    }
}

impl Game {
    /// Os eventos da janela de verdade (e os do toque que viram mouse).
    fn evento_janela(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::Focused(f) => {
                self.focused = f;
                if !f {
                    self.shift_keys = [false; 2];
                    // O Ctrl solto fora da janela não chega: sem isso o "Sair com Ctrl" ficaria liberado sozinho.
                    self.ctrl_held = false;
                    self.keys.remove(&KeyCode::ControlLeft);
                    self.keys.remove(&KeyCode::ControlRight);
                    self.set_grab(false);
                }
            }
            WindowEvent::Occluded(o) => self.occluded = o,
            WindowEvent::CursorMoved { position, .. } => {
                // Sem trava de verdade (X11, Windows) o cursor escondido volta ao centro antes de chegar à borda.
                if self.grabbed && !self.captura.travado {
                    if let Some(w) = &self.window {
                        let size = w.inner_size();
                        if crate::captura::fora_do_miolo((position.x, position.y), (size.width, size.height)) {
                            let _ = w.set_cursor_position(winit::dpi::PhysicalPosition::new(size.width as f64 / 2.0, size.height as f64 / 2.0));
                        }
                    }
                    return;
                }
                let s = self.gui_scale() as f64;
                self.inv.mouse = ((position.x / s) as f32, (position.y / s) as f32);
                if let Some(tela) = self.musica.as_mut() {
                    tela.arrasta(self.inv.mouse);
                }
                self.menu.mouse_move(self.inv.mouse.0, self.inv.mouse.1);
                let (pw, ph) = self.renderer.as_ref().map_or((1280, 720), |r| r.size());
                // Mouse.getX/getY do LWJGL: origem embaixo à esquerda.
                self.hud.chat_mouse = crate::hud::ChatMouse {
                    raw_x: position.x as i32,
                    raw_y: ph as i32 - 1 - position.y as i32,
                    factor: s as i32,
                    gx: self.inv.mouse.0 as i32,
                    gy: self.inv.mouse.1 as i32,
                };
                let _ = pw;
                if self.inv.is_open() {
                    let (gw, gh) = self.gui_size();
                    self.inv.moved(gw, gh);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                // ClientHud.mouse: todo clique conta para o CPS.
                if pressed {
                    match button {
                        MouseButton::Left => self.lz_feat.click(true),
                        MouseButton::Right => self.lz_feat.click(false),
                        _ => {}
                    }
                }
                // Botão esquerdo físico, para as telas que arrastam. As teclas do jogo ficam no `controle`.
                if button == MouseButton::Left {
                    self.gui_left_down = pressed;
                }
                if self.stats.is_some() {
                    println!("[debug] mouse {button:?} {state:?} capturado={} tela={}", self.grabbed, self.inv.is_open());
                }
                if self.menu.screen == crate::menu::Screen::LzModules {
                    let b = match button {
                        MouseButton::Left => 0,
                        MouseButton::Right => 1,
                        MouseButton::Middle => 2,
                        MouseButton::Back => 3,
                        MouseButton::Forward => 4,
                        _ => return,
                    };
                    if let Some(mut tela) = self.musica.take() {
                        let sai = if pressed { self.spot.com_estado(|e| tela.click(self.inv.mouse, b, e)) } else { tela.release() };
                        self.musica = Some(tela);
                        self.musica_sai(sai);
                        return;
                    }
                    if pressed {
                        let (w, h) = self.gui_size();
                        let mouse = self.inv.mouse;
                        let _ = (w, h);
                        let out = match (self.lz_menu.as_mut(), self.mush_fonts.as_ref()) {
                            (Some(m), Some(f)) => m.click(f, mouse, b),
                            _ => crate::lzmenu::Out::Close,
                        };
                        self.lz_menu_out(out);
                    } else if let Some(m) = self.lz_menu.as_mut() {
                        m.release();
                    }
                    return;
                }
                if self.menu.screen == crate::menu::Screen::MushBusca {
                    let b = match button {
                        MouseButton::Left => 0,
                        MouseButton::Right => 1,
                        MouseButton::Middle => 2,
                        _ => return,
                    };
                    let (mx, my) = self.inv.mouse;
                    if pressed && self.mush.as_mut().is_none_or(|m| m.busca_clique(mx, my, b)) {
                        self.fechar_busca_mush();
                    }
                    return;
                }
                if self.menu.screen != crate::menu::Screen::None {
                    let b = match button {
                        MouseButton::Left => 0,
                        MouseButton::Right => 1,
                        MouseButton::Middle => 2,
                        _ => return,
                    };
                    if pressed {
                        self.menu.ctrl = self.ctrl_down();
                        let a = self.menu.mouse_down(&mut self.ui, b);
                        self.menu_action(a, el);
                    } else if b == 0 {
                        self.menu.mouse_up();
                    }
                    return;
                }
                // Código LWJGL do botão (-100 + índice): os laterais são 3 (voltar) e 4 (avançar).
                let lw = match button {
                    MouseButton::Left => -100,
                    MouseButton::Right => -99,
                    MouseButton::Middle => -98,
                    MouseButton::Back => -97,
                    MouseButton::Forward => -96,
                    MouseButton::Other(n) => -100 + n as i32,
                };
                if self.inv.is_open() {
                    let b = match button {
                        MouseButton::Left => 0,
                        MouseButton::Right => 1,
                        MouseButton::Middle => 2,
                        _ => {
                            if pressed && self.inv_tweaks.mouse_hotbar {
                                self.sync_inv_binds();
                                let (gw, gh) = self.gui_size();
                                self.inv.mouse_hotbar(lw, gw, gh);
                                self.drain_inv();
                            }
                            return;
                        }
                    };
                    let shift = self.shift_held();
                    let (gw, gh) = self.gui_size();
                    if pressed {
                        self.inv.click(&mut self.ui, b, shift, gw, gh);
                    } else {
                        self.inv.release(b, shift, gw, gh);
                    }
                    self.drain_inv();
                    return;
                }
                if self.hud.chat_open {
                    if pressed {
                        let b = match button {
                            MouseButton::Left => 0,
                            MouseButton::Right => 1,
                            MouseButton::Middle => 2,
                            _ => return,
                        };
                        // GuiSleepMP é um GuiChat com o botão de levantar.
                        let (gw, gh) = self.gui_size();
                        let (mx, my) = (self.inv.mouse.0 as i32, self.inv.mouse.1 as i32);
                        if self.sleep_gui && b == 0 && crate::gui_special::sleep_button(gw, gh).pressed(mx, my) {
                            self.sleep_click();
                        } else {
                            self.chat_click(b);
                        }
                    }
                    return;
                }
                // Minecraft.runTick sem tela: KeyBinding.setKeyBindState(botão - 100, estado) e, no aperto, onTick (a fila
                // que o runTick processa). As telas retornaram acima: com tela, os eventos não mexem nas teclas, e abrir
                // a tela já soltou todas (unPressAllKeys). Um aperto sem o foco do jogo chama o setIngameFocus, que põe o
                // leftClickCounter em 10000: esse clique não bate (o direito usa o item na hora).
                // Espectador: o botão do meio vai para o menu de espectador (sem o KeyBinding.onTick).
                // Com o mouse capturado no X11 o mesmo clique já veio do dispositivo (`device_event`).
                if self.captura.botoes_do_dispositivo(self.grabbed) {
                    return;
                }
                self.botao_do_jogo(lw, pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                let step = if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
                if let (Some(tela), true) = (self.musica.as_mut(), self.menu.screen == crate::menu::Screen::LzModules) {
                    if step != 0 {
                        tela.wheel(step > 0);
                    }
                } else if self.menu.screen == crate::menu::Screen::LzModules {
                    if let (Some(m), true) = (self.lz_menu.as_mut(), step != 0) {
                        let out = m.wheel(step > 0);
                        self.lz_menu_out(out);
                    }
                } else if self.menu.screen == crate::menu::Screen::MushBusca {
                    let (mx, my) = self.inv.mouse;
                    if let (Some(m), true) = (self.mush.as_mut(), step != 0) {
                        m.busca_roda(mx, my, step);
                    }
                } else if self.menu.screen != crate::menu::Screen::None {
                    if step != 0 {
                        self.menu.wheel(step > 0);
                    }
                } else if self.inv.is_open() {
                    if step != 0 {
                        self.inv.wheel(step > 0);
                    }
                } else if self.hud.chat_open {
                    if step != 0 {
                        let shift = self.shift_held();
                        self.hud.chat_wheel(step > 0, shift);
                    }
                } else if self.grabbed && step != 0 && !self.lz.wheel(step, self.zoom_down(), self.camera.fov_setting) {
                    self.select_slot((self.hud.selected as i32 - step).rem_euclid(9) as u8);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let code = match event.physical_key {
                    PhysicalKey::Code(code) => code,
                    // Voltar do Android: o Esc do jogo (fecha a tela, abre a pausa).
                    _ if event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack) => KeyCode::Escape,
                    _ => return,
                };
                // O Android não tem a tecla sem modificadores; lá vale a tecla lógica do evento.
                #[cfg(not(target_os = "android"))]
                {
                    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
                    crate::settings::learn_key(code, &event.key_without_modifiers());
                }
                #[cfg(target_os = "android")]
                crate::settings::learn_key(code, &event.logical_key);
                self.tecla(el, code, event.state, event.text.as_deref(), event.repeat);
            }
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }

    /// Uma tecla apertada ou solta (do teclado, ou de um botão de toque).
    fn tecla(&mut self, el: &ActiveEventLoop, code: KeyCode, state: ElementState, text: Option<&str>, repeat: bool) {
        match code {
            KeyCode::ShiftLeft => self.shift_keys[0] = state == ElementState::Pressed,
            KeyCode::ShiftRight => self.shift_keys[1] = state == ElementState::Pressed,
            _ => {}
        }
        // GuiScreen.isCtrlKeyDown lê o teclado de verdade: o Ctrl apertado antes de abrir a tela também conta.
        if matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight) {
            self.ctrl_held = state == ElementState::Pressed;
        }
        if self.hud.chat_open {
            if matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight) {
                self.ctrl_held = state == ElementState::Pressed;
            }
            if state == ElementState::Pressed && !self.sleep_key(code) {
                self.chat_key(code, text);
            }
            return;
        }
        if self.menu.screen == crate::menu::Screen::LzModules && self.musica.is_some() {
            if state == ElementState::Pressed {
                let sai = self.musica.as_mut().map_or(crate::spot_gui::Sai::Fechar, |t| t.key(code, text));
                self.musica_sai(sai);
            }
            return;
        }
        if self.menu.screen == crate::menu::Screen::LzModules {
            if state == ElementState::Pressed {
                let out = self.lz_menu.as_mut().map_or(crate::lzmenu::Out::Close, |m| m.key(code, text));
                self.lz_menu_out(out);
            }
            return;
        }
        if self.menu.screen == crate::menu::Screen::MushBusca {
            let (ctrl, shift) = (self.ctrl_down(), self.shift_held());
            let fechar = match state {
                ElementState::Pressed => self.mush.as_mut().is_none_or(|m| m.busca_tecla(code, text, repeat, ctrl, shift)),
                ElementState::Released => {
                    if let Some(m) = self.mush.as_mut() {
                        m.busca_soltar(code);
                    }
                    false
                }
            };
            if fechar {
                self.fechar_busca_mush();
            }
            return;
        }
        if self.menu.screen != crate::menu::Screen::None {
            if state == ElementState::Pressed {
                let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.ctrl_held;
                let shift = self.shift_held();
                let a = self.menu.key(&mut self.ui, code, text, ctrl, shift);
                self.menu_action(a, el);
            }
            if matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight) {
                self.ctrl_held = state == ElementState::Pressed;
            }
            return;
        }
        if self.inv.is_open() {
            if state == ElementState::Pressed {
                self.sync_inv_binds();
                let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.ctrl_held;
                let (gw, gh) = self.gui_size();
                let ev = KeyEvent { code, text: text, ctrl, shift: self.shift_held(), repeat: repeat };
                self.inv.key(&mut self.ui, &ev, gw, gh);
                self.drain_inv();
            }
            if matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight) {
                self.ctrl_held = state == ElementState::Pressed;
            }
            return;
        }
        if state == ElementState::Pressed && code == KeyCode::Escape && !repeat {
            if self.spawned {
                self.menu.show(crate::menu::Screen::Pause);
                self.set_grab(false);
                self.tela_pelo_jogador = true;
            }
            return;
        }
        match state {
            ElementState::Pressed => {
                if self.keys.contains(&KeyCode::F3) && !repeat {
                    self.f3_combo(code);
                }
                if self.grabbed && self.spawned && !repeat {
                    self.lz_key(crate::settings::lwjgl_code(code));
                }
                let chat = self.is_bind("key.chat", code);
                let command = self.is_bind("key.command", code);
                if self.spawned && !repeat && (chat || command) && self.menu.settings.chat_visibility != 2 {
                    self.hud.open_chat(if command && !chat { "/" } else { "" });
                    self.set_grab(false);
                    self.tela_pelo_jogador = true;
                    return;
                } else if self.is_bind("key.inventory", code) && self.spawned && !repeat {
                    // PlayerControllerMP.isRidingHorse: montado em cavalo (com ou sem sela) manda o C0B
                    // OPEN_INVENTORY (sendHorseInventory) e o servidor abre a janela do cavalo.
                    let riding_horse = self.player.riding.is_some_and(|id| self.hud.track.is_horse(id));
                    match inventory_status(riding_horse) {
                        Some(action) => {
                            self.send(serverbound::client_status(action));
                            self.inv.env = self.inv_env();
                            self.inv.open_own();
                            self.set_grab(false);
                            self.tela_pelo_jogador = true;
                        }
                        None => self.send(serverbound::entity_action(self.entities.own_id.unwrap_or(0), 6, 0)),
                    }
                    return;
                } else if self.is_bind("key.drop", code) && self.spawned && !repeat && self.hud.gamemode != 3 {
                    // Um aperto, um item (o jogo não recebe a repetição do sistema); Ctrl solta a pilha.
                    if !self.inv.locked_hotbar[self.hud.selected as usize] {
                        let status = if self.ctrl_held { 3 } else { 4 };
                        self.send(serverbound::digging(status, (0, 0, 0), 0));
                    }
                } else if code == KeyCode::F1 && !repeat {
                    self.hide_gui = !self.hide_gui;
                } else if self.is_bind("key.togglePerspective", code) && !repeat {
                    // gameSettings.keyBindTogglePerspective: a tecla dos Controles (F5 por padrão), não o F5 fixo.
                    self.camera.cycle();
                    // Perspective Mod: a tecla do F5 desliga a câmera solta (sem voltar a visão).
                    self.lz.perspective = None;
                } else if code == KeyCode::F3 && !repeat {
                    // Minecraft.runTick (k == 61); o gráfico do profiler (Shift) não foi portado.
                    self.hud.show_debug = !self.hud.show_debug;
                    self.hud.lagometer = self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight);
                } else if self.is_bind("key.playerlist", code) {
                    if self.stats.is_some() && !self.hud.show_tab {
                        println!("[debug] tab: {} jogadores na lista: {}", self.entities.players.len(), self.entities.players.values().map(|p| p.name.as_str()).collect::<Vec<_>>().join(" "));
                    }
                    self.hud.show_tab = true;
                } else if let Some(n) = (1..=9).position(|i| self.is_bind(&format!("key.hotbar.{i}"), code)) {
                    self.select_slot(n as u8);
                } else if self.is_bind("key.fullscreen", code) && !repeat {
                    // Minecraft.toggleFullscreen também grava a opção.
                    self.menu.settings.fullscreen ^= true;
                    self.menu.settings.save();
                }
                if self.grabbed {
                    self.keys.insert(code);
                    if !repeat {
                        let c = crate::settings::lwjgl_code(code);
                        self.controle.teclas.evento(c, true);
                        self.diag_tecla(c, true);
                    }
                }
            }
            ElementState::Released => {
                if self.is_bind("key.playerlist", code) {
                    self.hud.show_tab = false;
                }
                self.keys.remove(&code);
                let c = crate::settings::lwjgl_code(code);
                // Perspective no modo segurar: soltar a tecla volta a visão de antes.
                if self.lz.perspective_hold && c == self.lz.perspective_key && self.lz.perspective.take().is_some() {
                    self.camera.third_person = self.lz.prev_view;
                }
                self.controle.teclas.evento(c, false);
                self.diag_tecla(c, false);
            }
        }
    }

    /// Android: chegou evento de um mouse de verdade. A partir daqui ele é tratado como no PC: no jogo o cursor fica
    /// preso no centro (captura do ponteiro) e só o deslocamento gira a câmera.
    fn usar_mouse(&mut self) {
        if self.toque.emular_mouse || self.toque.mouse {
            return;
        }
        self.toque.mouse = true;
        if self.grabbed {
            self.set_grab(true);
        }
    }

    /// Em que tela os toques estão agora.
    fn modo_toque(&self) -> crate::touch::Modo {
        use crate::touch::Modo;
        if self.menu.screen != crate::menu::Screen::None || !self.spawned {
            Modo::Menu { fechar: false }
        } else if self.inv.is_open() {
            Modo::Inventario
        } else if self.hud.chat_open {
            Modo::Menu { fechar: true }
        } else {
            Modo::Jogo
        }
    }

    /// Todo quadro com toque: acompanha a tela, captura o jogo sem precisar de clique, segura/solta pelo tempo e
    /// abre o teclado do Android nas telas com texto.
    fn toque_quadro(&mut self, el: &ActiveEventLoop) {
        use crate::touch::Modo;
        let modo = self.modo_toque();
        self.toque.trocar_modo(modo);
        // No PC o clique captura o mouse; no toque não há o que capturar: sem tela aberta, o jogo já recebe.
        if modo == Modo::Jogo && !self.grabbed {
            self.set_grab(true);
        }
        self.toque.tick(Instant::now());
        // Teclado do Android: abre ao entrar numa tela com campo de texto ou no chat, fecha ao voltar ao jogo.
        let com_texto = self.hud.chat_open || (self.menu.screen != crate::menu::Screen::None && self.menu.has_text_field());
        // Os campos da tela nascem no primeiro desenho dela: `com_texto` entra na chave para abrir no quadro seguinte.
        let agora = (self.menu.screen.clone(), self.hud.chat_open, com_texto);
        if self.teclado_auto.as_ref() != Some(&agora) {
            self.teclado_auto = Some(agora);
            if com_texto != self.toque.teclado {
                self.mostrar_teclado(com_texto);
            }
        }
        self.aplicar_toque(el);
    }

    fn mostrar_teclado(&mut self, sim: bool) {
        self.toque.teclado = sim;
        if let Some(w) = &self.window {
            w.set_ime_allowed(sim);
        }
    }

    /// Um dedo encostou, andou ou saiu (`pos` em pixels da janela).
    fn toque_evento(&mut self, el: &ActiveEventLoop, id: u64, fase: winit::event::TouchPhase, pos: (f64, f64)) {
        use winit::event::TouchPhase;
        let modo = self.modo_toque();
        self.toque.trocar_modo(modo);
        let s = self.gui_scale();
        let p = (pos.0 as f32 / s, pos.1 as f32 / s);
        let agora = Instant::now();
        match fase {
            TouchPhase::Started => self.toque.comecou(id, p, self.gui_size(), agora),
            TouchPhase::Moved => self.toque.moveu(id, p),
            TouchPhase::Ended | TouchPhase::Cancelled => self.toque.terminou(id, agora),
        }
        self.aplicar_toque(el);
    }

    /// Faz o que os toques pediram pelos mesmos caminhos do mouse e do teclado.
    fn aplicar_toque(&mut self, el: &ActiveEventLoop) {
        use crate::touch::{Botao, Saida};
        for saida in self.toque.drenar() {
            match saida {
                Saida::Olhar(dx, dy) => {
                    if self.grabbed {
                        self.olhar(dx as f64, dy as f64);
                    }
                }
                Saida::BotaoJogo(lw, apertou) => {
                    if self.grabbed || !apertou {
                        self.botao_do_jogo(lw, apertou);
                    }
                }
                Saida::Slot(n) => {
                    if self.spawned && self.hud.gamemode != 3 {
                        self.select_slot(n);
                    }
                }
                Saida::Teclado => {
                    let sim = !self.toque.teclado;
                    self.mostrar_teclado(sim);
                }
                Saida::Tecla(b) => {
                    let (bind, padrao) = match b {
                        Botao::Inventario => ("key.inventory", KeyCode::KeyE),
                        Botao::Chat => ("key.chat", KeyCode::KeyT),
                        Botao::Soltar => ("key.drop", KeyCode::KeyQ),
                        Botao::Camera => ("key.togglePerspective", KeyCode::F5),
                        _ => ("", KeyCode::Escape),
                    };
                    let code = if bind.is_empty() {
                        padrao
                    } else {
                        crate::settings::winit_key(self.menu.settings.key(bind)).unwrap_or(padrao)
                    };
                    self.tecla(el, code, ElementState::Pressed, None, false);
                    self.tecla(el, code, ElementState::Released, None, false);
                }
                Saida::Mouse(x, y) => {
                    let s = self.gui_scale() as f64;
                    let position = winit::dpi::PhysicalPosition::new(x as f64 * s, y as f64 * s);
                    let device_id = DeviceId::dummy();
                    self.evento_janela(el, WindowEvent::CursorMoved { device_id, position });
                }
                Saida::Clique(b, apertou) => {
                    let button = if b == 1 { MouseButton::Right } else { MouseButton::Left };
                    let state = if apertou { ElementState::Pressed } else { ElementState::Released };
                    let device_id = DeviceId::dummy();
                    self.evento_janela(el, WindowEvent::MouseInput { device_id, state, button });
                }
            }
        }
    }

    /// Gira a câmera com `(dx, dy)` do mouse (ou do dedo).
    fn olhar(&mut self, dx: f64, dy: f64) {
        // EntityRenderer.updateCameraAndRender: f = sens*0.6+0.2; f1 = f³*8; setAngles soma *0.15.
        let s = &self.menu.settings;
        // O zoom do LzTweaks baixa a sensibilidade junto com o FOV.
        let f = s.mouse_sensitivity * self.lz.sens_mul() * 0.6 + 0.2;
        let f1 = f * f * f * 8.0;
        let inv = if s.invert_mouse { -1.0 } else { 1.0 };
        // PerspectiveMod.overrideMouse: o mouse gira só a câmera, sem inverter.
        if let Some((y, p)) = &mut self.lz.perspective {
            *y += dx as f32 * f1 * 0.15;
            *p = (*p + dy as f32 * f1 * 0.15).clamp(-90.0, 90.0);
            return;
        }
        // Entity.setAngles: conta em double e anda o prevRotation junto, então a câmera interpolada já
        // mostra o giro neste quadro (sem o atraso de até um tick).
        let (f2, f3) = (dx as f32 * f1, dy as f32 * f1 * inv);
        let (yaw0, pitch0) = (self.player.yaw, self.player.pitch);
        self.player.yaw = (self.player.yaw as f64 + f2 as f64 * 0.15) as f32;
        self.player.pitch = ((self.player.pitch as f64 + f3 as f64 * 0.15) as f32).clamp(-90.0, 90.0);
        self.player.prev_pitch += self.player.pitch - pitch0;
        self.player.prev_yaw += self.player.yaw - yaw0;
    }
}

/// `Minecraft.runTick`: a tecla do inventário manda C16 OPEN_INVENTORY_ACHIEVEMENT antes do `GuiInventory`.
/// Montado num cavalo o Java manda outro pacote (`sendHorseInventory`), então aqui não há C16.
/// O que o Mush Overlay lê do jogo: a tab (com a textura assinada), o placar e o estado da tecla.
#[allow(clippy::too_many_arguments)]
fn mush_scene<'a>(ents: &'a crate::entities::Entities, board: &'a crate::hud::Scoreboard, server: &str, name: &'a str, keys: &HashSet<KeyCode>, key: i32, spawned: bool, no_screen: bool, mouse: (f32, f32)) -> crate::mush::Scene<'a> {
    let tab = ents
        .players
        .iter()
        .filter(|(u, p)| !p.is_npc(u.0))
        .map(|(u, p)| crate::mush::TabEntry {
            profile_name: &p.name,
            display: p.display_name.as_deref().map(crate::chat::to_plain),
            uuid: u.0,
            spectator: p.gamemode == 3,
            textures: p.properties.iter().find(|pp| pp.name == "textures").map(|pp| (pp.value.as_str(), pp.signature.as_deref())),
        })
        .collect();
    crate::mush::Scene {
        on_mush: server.to_lowercase().contains("mush"),
        world: spawned,
        no_screen,
        key_down: crate::settings::winit_key(key).is_some_and(|k| keys.contains(&k)),
        me: name,
        my_uuid: ents.players.iter().find(|(_, p)| p.name == name).map(|(u, _)| u.0),
        tab,
        board,
        mouse,
    }
}

/// As teclas do Mush Overlay e da busca de jogador gravadas nos Controles (a da busca começa sem tecla).
fn mush_keys(s: &crate::settings::Settings) -> (i32, i32) {
    let key = |desc: &str, padrao: i32| s.extra.iter().find(|(k, _)| k.strip_prefix("key_") == Some(desc)).and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(padrao);
    (key("key.lztweaks.mush", crate::lzopts::default_key("key.lztweaks.mush")), key("key.lztweaks.mushbusca", crate::lzopts::default_key("key.lztweaks.mushbusca")))
}

/// O item da cama (ícone do cabeçalho do Mush Overlay, `Ui.item("bed")`).
fn bed_item() -> mc_protocol::nbt::Slot {
    mc_protocol::nbt::Slot { id: 355, count: 1, damage: 0, nbt: None, raw_nbt: Vec::new() }
}

fn inventory_status(riding_horse: bool) -> Option<i32> {
    (!riding_horse).then_some(serverbound::STATUS_OPEN_INVENTORY_ACHIEVEMENT)
}

/// Arquivo de um pacote `level://<nome>`: `<.minecraft>/saves/<nome>`.
/// No Windows a pasta do launcher é `%APPDATA%\.minecraft`, sem usar `HOME`.
fn local_pack_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
        return None;
    }
    Some(mc_render::resources::minecraft_dir()?.join("saves").join(name))
}

/// Seta do cursor dos menus no Android (X contorno, O miolo), uma célula por caractere.
const CURSOR: [&str; 16] = [
    "X", "XX", "XOX", "XOOX", "XOOOX", "XOOOOX", "XOOOOOX", "XOOOOOOX", "XOOOOOOOX", "XOOOOOXXXX", "XOOXOOX", "XOX XOOX",
    "XX  XOOX", "X    XOOX", "     XOOX", "      XX",
];

fn desenhar_cursor(ui: &mut UiBatch, (x, y): (f32, f32), celula: f32) {
    for (l, linha) in CURSOR.iter().enumerate() {
        for (c, ch) in linha.bytes().enumerate() {
            let cor = match ch {
                b'X' => 0xFF00_0000,
                b'O' => 0xFFFF_FFFF,
                _ => continue,
            };
            ui.rect(x + c as f32 * celula, y + l as f32 * celula, celula, celula, cor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golpe_sem_dano_de_ataque_nem_encantamento_nao_faz_nada_no_cliente() {
        // Jogador normal: base 1,0 -> o golpe freia e desliga a corrida.
        assert!(golpe_tem_efeito(1.0, 0.0));
        // Servidor zerou o generic.attackDamage (S20): sem Afiação o Java pula o corpo do golpe.
        assert!(!golpe_tem_efeito(0.0, 0.0));
        // Com Afiação I (1,25) o golpe volta a valer mesmo com o atributo zerado.
        assert!(golpe_tem_efeito(0.0, 1.25));
    }

    #[test]
    fn open_inventory_sends_client_status_2() {
        let action = inventory_status(false).expect("C16 fora do cavalo");
        assert_eq!(serverbound::client_status(action), vec![0x16, 0x02]);
    }

    #[test]
    fn riding_a_horse_sends_no_client_status() {
        assert_eq!(inventory_status(true), None);
    }

    #[test]
    fn level_pack_nao_sai_da_pasta_de_saves() {
        assert!(local_pack_path("../x").is_none());
        assert!(local_pack_path("a/b").is_none());
        assert!(local_pack_path("a\\b").is_none());
        assert!(local_pack_path("").is_none());
        if let Some(p) = local_pack_path("mundo") {
            assert_eq!(p.file_name().unwrap(), "mundo");
            assert_eq!(p.parent().unwrap().file_name().unwrap(), "saves");
        }
    }

    #[test]
    fn textura_grande_demais_reduz_mantendo_a_proporcao() {
        let img = image::RgbaImage::new(3072, 2048);
        let small = fit_texture(img.clone(), 2048);
        assert_eq!(small.dimensions(), (2048, 1365));
        assert_eq!(fit_texture(img, 4096).dimensions(), (3072, 2048));
    }

    #[test]
    fn desgaste_do_golpe_e_do_bloco_como_o_java() {
        // hitEntity: espada 1, ferramenta 2, enxada/tesoura/bloco nada.
        assert_eq!((hit_wear(276), hit_wear(278), hit_wear(279), hit_wear(290), hit_wear(359), hit_wear(1)), (1, 2, 2, 0, 0, 0));
        // onBlockDestroyed: pedra (dureza 1,5) gasta espada 2 e picareta 1; tocha (dureza 0) não gasta.
        assert_eq!((block_wear(276, 1), block_wear(278, 1), block_wear(278, 50)), (2, 1, 0));
        // Tesoura: só folhas, teia, mato, vinha, fio e lã; na pedra, nada.
        assert_eq!((block_wear(359, 18), block_wear(359, 35), block_wear(359, 1)), (1, 1, 0));
    }

    #[test]
    fn arremessaveis_gastam_um_fora_do_criativo() {
        for id in [332, 344, 368, 384] {
            assert!(throw_consumes_one(id, 0, false), "{id}");
            assert!(!throw_consumes_one(id, 0, true), "{id} no criativo");
        }
        // Poção: só a de arremesso; a de beber é usada até o fim (onItemUseFinish).
        assert!(throw_consumes_one(373, 16421, false));
        assert!(!throw_consumes_one(373, 8197, false));
        // Espada, comida, arco e bloco não mudam a pilha no clique.
        for id in [276, 297, 261, 1] {
            assert!(!throw_consumes_one(id, 0, false), "{id}");
        }
    }
}

#[cfg(test)]
mod previsao_tests {
    use super::*;

    #[test]
    fn metadata_como_o_item_block() {
        // ItemCloth/ItemColored: o dano vira a cor; ItemBlock comum: 0.
        assert_eq!(place_meta(35, 14, 1), Some(14));
        assert_eq!(place_meta(159, 11, 1), Some(11));
        assert_eq!(place_meta(121, 5, 1), Some(0));
        // BlockLog.onBlockPlaced: eixo da face (Y 0, Z 8, X 4) com a madeira do dano.
        assert_eq!(place_meta(17, 2, 0), Some(2));
        assert_eq!(place_meta(17, 2, 3), Some(10));
        assert_eq!(place_meta(162, 1, 4), Some(5));
        // Escada, laje e tocha têm onBlockPlaced próprio: sem previsão.
        assert_eq!(place_meta(53, 0, 1), None);
        assert_eq!(place_meta(44, 0, 1), None);
        assert_eq!(place_meta(50, 0, 1), None);
    }

    #[test]
    fn substituiveis_como_o_material() {
        assert!(replaceable_clicked(31 << 4 | 1));
        assert!(replaceable_clicked(78 << 4));
        assert!(!replaceable_clicked(78 << 4 | 1), "neve com mais de uma camada não é substituída pelo clique");
        assert!(replaceable_material(78) && replaceable_material(9) && replaceable_material(0));
        assert!(!replaceable_material(1) && !replaceable_material(38));
    }
}

/// Opções do vidro líquido em `lz_interface` (Configurações › Interface do RSHIFT): ligado e as porcentagens.
/// O nome de um módulo do RSHIFT pelo id (prévia dos HUDs vazios no editor).
fn module_title(id: &str) -> &'static str {
    crate::lzmenu::MODULES.iter().find(|m| m.id == id).map_or("HUD", |m| m.title)
}

fn glass_options(c: &crate::lzcfg::LzConfig) -> (bool, [f32; 4]) {
    let pct = |k: &str| (c.int("lz_interface", k, 100).clamp(0, 200) as f32) / 100.0;
    (c.bool("lz_interface", "vidro", true), [pct("vidroEspessura"), pct("vidroRefracao"), pct("vidroDesfoque"), pct("vidroBrilho")])
}
