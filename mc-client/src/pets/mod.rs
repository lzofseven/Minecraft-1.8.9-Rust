//! Módulo "Pet" do LzTweaks (`mod_pet`): um bichinho que segue o próprio jogador. Só visual e só no cliente:
//! nenhum pacote vai ao servidor e o pet não aparece para os outros jogadores.
//!
//! Os modelos (`modelos/*.json`) e as animações são os dos pets do AuratoonsMC (lá eram display entities
//! movidas pelo servidor; aqui a pose é calculada no cliente e desenhada como geometria). O pet segue "como
//! lobo" (`seguir`): fica parado onde está e só anda (ou voa) até perto do dono quando ele se afasta.

pub mod base;
pub mod desenho;
mod especies;
pub mod modelo;
pub mod motion;
pub mod mundo;
pub mod rig;
pub mod seguir;
pub mod texturas;

use crate::lzcfg::LzConfig;
use base::{Base, Dono, Efeito, ATUALIZA_A_CADA, LEASH};
use glam::DVec3;
use mc_world::mesh::Geometry;
use modelo::Model;
use mundo::Mundo;
use rig::Rig;
use std::sync::OnceLock;
use texturas::Atlas;

pub const CAT: &str = "mod_pet";

/// O que cada espécie escreve (os ganchos do `PetBase`).
pub trait Especie {
    /// Põe cada osso onde o pet começa, em volta da âncora. Chamado na chegada e quando ele se afasta demais.
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo);
    /// Uma pose, a cada `ATUALIZA_A_CADA` ticks (`t` = idade): move os ossos e anima as caixas.
    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64);
    fn on_arrive(&mut self, _b: &mut Base, _rig: &mut Rig) {}
    fn on_jump(&mut self, _b: &mut Base, _rig: &mut Rig, _m: &Mundo) {}
    fn on_sneak(&mut self, _b: &mut Base, _rig: &mut Rig, _down: bool) {}
    fn on_sprint(&mut self, _b: &mut Base, _rig: &mut Rig, _on: bool) {}
    fn on_swing(&mut self, _b: &mut Base, _rig: &mut Rig) {}
    /// O dono clicou no pet (`left`: clique esquerdo).
    fn on_click(&mut self, _b: &mut Base, _rig: &mut Rig, _left: bool) {}
}

pub struct Info {
    pub id: &'static str,
    pub nome: &'static str,
    pub descricao: &'static str,
    /// Anda no chão (só chega com o dono em cima de algo).
    pub grounded: bool,
    /// Segue como lobo (falso: preso ao dono).
    pub follows_wolf: bool,
    novo: fn(&mut Base, &mut Rig) -> Box<dyn Especie>,
}

macro_rules! modelos {
    ($($id:literal),* $(,)?) => {
        /// Os modelos embutidos: (id, JSON).
        pub const MODELOS: &[(&str, &str)] = &[$(($id, include_str!(concat!("modelos/", $id, ".json")))),*];
    };
}
modelos!(
    "dragao_celeste",
    "raposa_nove_caudas",
    "fenix_brasa",
    "planetinha",
    "geleia_prisma",
    "disco_voador",
    "agua_viva_abissal",
    "caranguejo_neon",
    "totem_espiritos",
    "pinguim_patinador",
    "baiacu_balao",
    "tatu_bola",
    "caixa_de_som",
);

/// Os pets do seletor, na ordem do menu.
pub const PETS: &[Info] = especies::TODOS;

/// O modelo de um pet (lido uma vez). Os modelos são embutidos e conferidos por teste: um erro aqui é de programação.
fn modelo_de(id: &str) -> &'static Model {
    static CACHE: OnceLock<Vec<(&'static str, Model)>> = OnceLock::new();
    let todos = CACHE.get_or_init(|| MODELOS.iter().map(|(id, json)| (*id, Model::parse(json).unwrap_or_else(|e| panic!("modelo {id}: {e}")))).collect());
    &todos.iter().find(|(i, _)| *i == id).unwrap_or_else(|| panic!("modelo de pet ausente: {id}")).1
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetCfg {
    pub ligado: bool,
    /// Índice em `PETS`.
    pub qual: usize,
    pub particulas: bool,
    /// Clicar no pet com a mão vazia faz ele reagir (a Caixa de Som abre a tela de música).
    pub clique: bool,
    pub transparencia: Transparencia,
}

impl Default for PetCfg {
    fn default() -> Self {
        Self { ligado: false, qual: 0, particulas: true, clique: true, transparencia: Transparencia::default() }
    }
}

/// Transparência pontilhada (dithering) do pet, na ordem do seletor do menu (`TRANSPARENCIAS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Transparencia {
    /// Some aos pontinhos quando chega perto da câmera, em vez de tapar a visão.
    #[default]
    Perto,
    /// Meio transparente o tempo todo (e some de vez perto da câmera).
    Sempre,
    Desligada,
}

pub const TRANSPARENCIAS: &[&str] = &["Perto da câmera", "Sempre", "Desligada"];
/// Cobertura do pet longe da câmera no modo "Sempre".
const COBERTURA_SEMPRE: f32 = 0.55;

impl Transparencia {
    fn do_indice(i: i32) -> Self {
        match i {
            1 => Self::Sempre,
            2 => Self::Desligada,
            _ => Self::Perto,
        }
    }
}

/// O código de cor do Minecraft (`§x`) mais perto de uma cor RGB (os balões de emote usam a fonte do jogo).
pub fn cor_legada(rgb: u32) -> char {
    const PALETA: [(char, u32); 16] = [
        ('0', 0x000000),
        ('1', 0x0000AA),
        ('2', 0x00AA00),
        ('3', 0x00AAAA),
        ('4', 0xAA0000),
        ('5', 0xAA00AA),
        ('6', 0xFFAA00),
        ('7', 0xAAAAAA),
        ('8', 0x555555),
        ('9', 0x5555FF),
        ('a', 0x55FF55),
        ('b', 0x55FFFF),
        ('c', 0xFF5555),
        ('d', 0xFF55FF),
        ('e', 0xFFFF55),
        ('f', 0xFFFFFF),
    ];
    let canal = |c: u32, desloca: u32| (c >> desloca & 255) as i32;
    let distancia = |a: u32, b: u32| [16, 8, 0].iter().map(|d| (canal(a, *d) - canal(b, *d)).pow(2)).sum::<i32>();
    PALETA.iter().min_by_key(|(_, cor)| distancia(*cor, rgb)).map_or('f', |(c, _)| *c)
}

/// Até onde o clique alcança o pet (blocos).
pub const ALCANCE_DO_CLIQUE: f64 = 4.5;

impl PetCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        // MINE_RS_TEST_PET=<índice>: liga o pet desse índice de `PETS` qualquer que seja a configuração (prints).
        if let Some(qual) = crate::test_world::env("PET").and_then(|v| v.parse::<usize>().ok()).filter(|q| *q < PETS.len()) {
            // MINE_RS_TEST_PET_TRANSP=<índice de TRANSPARENCIAS>: a transparência pontilhada do print.
            let transparencia = crate::test_world::env("PET_TRANSP").and_then(|v| v.parse::<i32>().ok()).map_or(d.transparencia, Transparencia::do_indice);
            return Self { ligado: true, qual, transparencia, ..d };
        }
        Self {
            ligado: c.present() && c.bool(CAT, "enabled", d.ligado),
            qual: usize::try_from(c.int(CAT, "pet", d.qual as i32)).ok().filter(|q| *q < PETS.len()).unwrap_or(d.qual),
            particulas: c.bool(CAT, "particulas", d.particulas),
            clique: c.bool(CAT, "clique", d.clique),
            transparencia: Transparencia::do_indice(c.int(CAT, "transparencia", 0)),
        }
    }

    /// O pontilhado do quadro para a câmera em `olho`; `None` com a transparência desligada.
    pub fn pontilhado(&self, olho: glam::Vec3) -> Option<desenho::Pontilhado> {
        match self.transparencia {
            Transparencia::Perto => Some(desenho::Pontilhado { olho, teto: 1.0 }),
            Transparencia::Sempre => Some(desenho::Pontilhado { olho, teto: COBERTURA_SEMPRE }),
            Transparencia::Desligada => None,
        }
    }
}

/// Nomes e descrições para o seletor do menu (na ordem de `PETS`).
pub const NOMES: &[&str] = especies::NOMES;
pub const DESCRICOES: &[&str] = especies::DESCRICOES;

/// O que o jogo informa a cada tick além do estado do dono.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sinais {
    /// A tecla de pulo está apertada.
    pub pulo: bool,
    /// O braço começou um golpe neste tick.
    pub golpe: bool,
    /// O dono está invisível ou é espectador: nada de pet.
    pub oculto: bool,
    /// Tem música tocando (a Caixa de Som bate o woofer).
    pub musica: bool,
}

struct Vivo {
    qual: usize,
    base: Base,
    rig: Rig,
    especie: Box<dyn Especie>,
}

/// Ticks até o pet (re)aparecer depois de ligado, trocado ou removido.
const ESPERA_CHEGADA: i64 = 2;
const ESPERA_VOLTA: i64 = 10;
/// O dono foi parar mais longe do pet do que isto de um tick para o outro (teleporte, outro mundo): o pet é
/// refeito no destino em vez de atravessar o mapa.
const REFAZ_ALEM_DE: f64 = 28.0;

#[derive(Default)]
pub struct Pets {
    vivo: Option<Vivo>,
    espera: i64,
    atlas: Atlas,
    tex: Option<u32>,
    tex_revisao: u32,
    antes: Option<Dono>,
    semente: u64,
}

/// O que sai para o quadro.
pub struct Desenho {
    pub opaco: Geometry,
    pub translucido: Geometry,
}

impl Pets {
    /// Um tick do jogo. `dono`: `None` fora de um mundo.
    pub fn tick(&mut self, cfg: &PetCfg, m: &Mundo, dono: Option<&Dono>, sinais: &Sinais) {
        let Some(dono) = dono.filter(|_| cfg.ligado && !sinais.oculto) else {
            self.vivo = None;
            self.antes = None;
            self.espera = ESPERA_CHEGADA;
            return;
        };
        if self.vivo.as_ref().is_some_and(|v| v.qual != cfg.qual) {
            self.vivo = None;
            self.espera = ESPERA_CHEGADA;
        }
        let antes = self.antes.replace(*dono);
        if let Some(v) = &self.vivo {
            let r = v.rig.raiz(1.0);
            let longe = (DVec3::from_array(dono.pes) - r).length() > REFAZ_ALEM_DE;
            let saltou = antes.is_some_and(|a| (DVec3::from_array(a.pes) - DVec3::from_array(dono.pes)).length() > REFAZ_ALEM_DE * 0.5);
            if longe && saltou {
                self.vivo = None;
                self.espera = ESPERA_VOLTA;
            }
        }
        let Some(v) = self.vivo.as_mut() else {
            self.espera -= 1;
            if self.espera > 0 {
                return;
            }
            let info = &PETS[cfg.qual];
            // Um pet de chão só chega com o dono em cima de algo.
            if info.grounded && (!dono.no_chao || dono.voando) {
                return;
            }
            self.semente = self.semente.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let mut base = Base::new(info.grounded, info.follows_wolf, self.semente);
            let mut rig = Rig::new(modelo_de(info.id));
            base.start_following(m, dono);
            let mut especie = (info.novo)(&mut base, &mut rig);
            especie.place(&mut base, &mut rig, m);
            rig.sem_interpolar();
            especie.on_arrive(&mut base, &mut rig);
            self.vivo = Some(Vivo { qual: cfg.qual, base, rig, especie });
            return;
        };
        let (b, rig, e) = (&mut v.base, &mut v.rig, &mut v.especie);
        b.age += 1;
        b.musica = sinais.musica;
        if b.emote.as_ref().is_some_and(|em| b.age >= em.ate) {
            b.emote = None;
        }
        // Os gestos do dono, na hora em que acontecem.
        if let Some(a) = antes {
            if a.no_chao && !dono.no_chao && sinais.pulo {
                e.on_jump(b, rig, m);
            }
            if a.agachado != dono.agachado {
                b.sneaked(dono.agachado);
                e.on_sneak(b, rig, dono.agachado);
            }
            if a.correndo != dono.correndo {
                b.sprinting = dono.correndo;
                e.on_sprint(b, rig, dono.correndo);
            }
        }
        if sinais.golpe {
            e.on_swing(b, rig);
        }
        if b.age % ATUALIZA_A_CADA != 0 {
            return;
        }
        rig.comeca_atualizacao();
        b.observe(dono);
        let sumido = b.follow(m);
        rig.vanish(sumido);
        let t = b.age;
        e.animate(b, rig, m, t);
        let r = rig.raiz(1.0);
        if (r - DVec3::new(b.ax, b.ay, b.az)).length() > LEASH {
            e.place(b, rig, m);
            rig.sem_interpolar();
        }
        if !cfg.particulas {
            b.efeitos.clear();
        }
    }

    /// O dono clicou: se o clique acertou o pet, a espécie reage. Devolve se acertou.
    pub fn clique(&mut self, olho: DVec3, olhar: DVec3, alcance: f64, left: bool) -> bool {
        let Some(v) = self.vivo.as_mut() else { return false };
        if v.rig.vanished() {
            return false;
        }
        let r = v.rig.raiz(1.0);
        // Uma esfera em volta da raiz: o bastante para "cliquei no bichinho".
        let (raio, centro) = (0.6, r + DVec3::new(0.0, 0.3, 0.0));
        let ao_centro = centro - olho;
        let ao_longo = ao_centro.dot(olhar);
        if ao_longo < 0.0 || ao_longo > alcance || (ao_centro - olhar * ao_longo).length() > raio {
            return false;
        }
        v.especie.on_click(&mut v.base, &mut v.rig, left);
        true
    }

    /// Solta as partículas pedidas desde a última leitura: `solta(tipo, posição, velocidade, rgb)` por partícula,
    /// já espalhadas como o `spawnParticle` do servidor de origem (desvio gaussiano por eixo).
    pub fn efeitos(&mut self, mut solta: impl FnMut(base::Particula, DVec3, DVec3, u32)) {
        let Some(v) = self.vivo.as_mut() else { return };
        let b = &mut v.base;
        for i in 0..b.efeitos.len() {
            let Efeito { tipo, pos, quantos, espalha, velocidade, rgb } = b.efeitos[i];
            for _ in 0..quantos.max(1) {
                let s = &mut b.sorteio;
                let p = DVec3::new(pos[0] + s.gauss() * espalha[0], pos[1] + s.gauss() * espalha[1], pos[2] + s.gauss() * espalha[2]);
                let vel = DVec3::new(s.gauss(), s.gauss(), s.gauss()) * velocidade;
                solta(tipo, p, vel, rgb);
            }
        }
        b.efeitos.clear();
    }

    fn fracao(v: &Vivo, parcial: f64) -> f64 {
        ((v.base.age % ATUALIZA_A_CADA) as f64 + parcial) / ATUALIZA_A_CADA as f64
    }

    /// Onde a raiz está no quadro e o raio da sombra do modelo (para a sombra no chão).
    pub fn sombra(&self, parcial: f64) -> Option<(DVec3, f32)> {
        let v = self.vivo.as_ref().filter(|v| !v.rig.vanished() && v.rig.model.shadow > 0.0)?;
        Some((v.rig.raiz(Self::fracao(v, parcial)), v.rig.model.shadow as f32))
    }

    /// O balão de emote no quadro: posição, texto e cor.
    pub fn emote(&self, parcial: f64) -> Option<(DVec3, &str, u32)> {
        let v = self.vivo.as_ref()?;
        let em = v.base.emote.as_ref()?;
        Some((v.rig.raiz(Self::fracao(v, parcial)) + DVec3::new(0.0, em.up, 0.0), &em.texto, em.rgb))
    }

    /// A geometria do pet no quadro. `luz`: a luz do mundo num ponto; `jar`: leitor das texturas do jogo;
    /// `pontilhado`: a transparência pontilhada (a geometria então vai com o bit `mc_render::DITHER` na textura).
    pub fn desenhar(&mut self, parcial: f64, tick: u64, luz: &dyn Fn(DVec3) -> [u8; 4], jar: texturas::Leitor, pontilhado: Option<desenho::Pontilhado>) -> Option<Desenho> {
        let v = self.vivo.as_ref()?;
        let n = v.rig.parts();
        let mut d = Desenho { opaco: Geometry::default(), translucido: Geometry::default() };
        d.opaco.vertices.reserve(n * 24);
        d.opaco.indices.reserve(n * 36);
        let atlas = &mut self.atlas;
        v.rig.quadro(Self::fracao(v, parcial), |p| {
            let visual = atlas.visual(p.visual, &mut *jar);
            let luz = if p.glow.is_some() {
                desenho::luz_fixa(15)
            } else if p.light >= 0 {
                desenho::luz_fixa(p.light)
            } else {
                luz(p.matriz.transform_point3(DVec3::splat(0.5)))
            };
            let geo = if visual.translucido { &mut d.translucido } else { &mut d.opaco };
            desenho::Pincel { geo, matriz: &p.matriz, tinta: desenho::tinta(p.glow), luz, quadro: (tick / 2) as u32, pontilhado }.visual(&visual);
        });
        Some(d)
    }

    /// A textura do atlas na GPU, criada na primeira vez e reenviada quando entra um quadro novo.
    pub fn textura(&mut self, r: &mut mc_render::Renderer) -> u32 {
        match self.tex {
            None => {
                let id = r.create_texture(texturas::TAM as u32, texturas::TAM as u32, &self.atlas.pixels);
                self.tex = Some(id);
                self.tex_revisao = self.atlas.revisao;
                id
            }
            Some(id) => {
                if self.tex_revisao != self.atlas.revisao {
                    r.update_texture(id, &self.atlas.pixels);
                    self.tex_revisao = self.atlas.revisao;
                }
                id
            }
        }
    }

    /// As texturas do jogo mudaram (outro pacote): o atlas é refeito na próxima vez que o pet aparecer.
    pub fn texturas_mudaram(&mut self) {
        self.atlas = Atlas::new();
        // Revisão diferente da enviada: a textura da GPU é reescrita no próximo quadro.
        self.tex_revisao = u32::MAX;
    }

    pub fn vivo(&self) -> bool {
        self.vivo.is_some()
    }

    /// Onde a raiz do pet está agora (o gancho de teste do clique mira nela).
    pub fn raiz(&self) -> Option<DVec3> {
        self.vivo.as_ref().map(|v| v.rig.raiz(1.0))
    }

    /// O id do pet que está no mundo agora.
    pub fn id_vivo(&self) -> Option<&'static str> {
        self.vivo.as_ref().map(|v| PETS[v.qual].id)
    }
}

#[cfg(test)]
mod tests;
