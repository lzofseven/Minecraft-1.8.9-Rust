//! Efeitos de poção ativos do jogador (S1D/S1E) e o painel do inventário
//! (`InventoryEffectRenderer`). Tabela de poções gerada de `Potion.java` (`gen_hud.rs`).

use crate::gen_hud::POTIONS;

pub const SPEED: u8 = 1;
pub const SLOWNESS: u8 = 2;
pub const CONFUSION: u8 = 9;
pub const REGENERATION: u8 = 10;
pub const BLINDNESS: u8 = 15;
pub const HUNGER: u8 = 17;
pub const POISON: u8 = 19;
pub const WITHER: u8 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub id: u8,
    pub amplifier: i8,
    pub duration: i32,
    pub show_particles: bool,
    /// `S1D.func_149429_c()` (duração 32767): mostra `**:**`.
    pub duration_max: bool,
}

/// Dados de `Potion.potionTypes[id]`.
pub fn potion(id: u8) -> Option<&'static (u8, &'static str, bool, u32, &'static str, i32)> {
    POTIONS.iter().find(|p| p.0 == id)
}

/// `Potion.getStatusIconIndex` (−1 sem ícone, como poções instantâneas).
pub fn icon_index(id: u8) -> i32 {
    potion(id).map_or(-1, |p| p.5)
}

/// Pacote 0x1D: id da entidade (varint), efeito, amplificador, duração (varint), esconder partículas.
pub fn parse_add(body: &[u8]) -> mc_protocol::Result<(i32, Effect)> {
    let mut r = mc_protocol::Reader::new(body);
    let entity = r.varint()?;
    let id = r.u8()?;
    let amplifier = r.u8()? as i8;
    let duration = r.varint()?;
    let hide = r.bool()?;
    Ok((entity, Effect { id, amplifier, duration, show_particles: !hide, duration_max: duration == 32767 }))
}

/// Pacote 0x1E: id da entidade (varint), efeito.
pub fn parse_remove(body: &[u8]) -> mc_protocol::Result<(i32, u8)> {
    let mut r = mc_protocol::Reader::new(body);
    Ok((r.varint()?, r.u8()?))
}

/// `activePotionsMap` do jogador local.
#[derive(Default, Debug, Clone)]
pub struct Effects {
    list: Vec<Effect>,
}

impl Effects {
    /// `EntityLivingBase.addPotionEffect` + `PotionEffect.combine` (só quando o efeito já existe).
    pub fn add(&mut self, e: Effect) {
        if let Some(cur) = self.list.iter_mut().find(|c| c.id == e.id) {
            if e.amplifier > cur.amplifier {
                cur.amplifier = e.amplifier;
                cur.duration = e.duration;
            } else if e.amplifier == cur.amplifier && cur.duration < e.duration {
                cur.duration = e.duration;
            }
            cur.show_particles = e.show_particles;
            cur.duration_max = e.duration_max;
        } else {
            self.list.push(e);
        }
    }

    /// `removePotionEffectClient`.
    pub fn remove(&mut self, id: u8) {
        self.list.retain(|e| e.id != id);
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn has(&self, id: u8) -> bool {
        self.list.iter().any(|e| e.id == id)
    }

    pub fn get(&self, id: u8) -> Option<&Effect> {
        self.list.iter().find(|e| e.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Effect> {
        self.list.iter()
    }

    /// Na ordem do `activePotionsMap` (HashMap de ids pequenos: a dos ids).
    pub fn sorted(&self) -> Vec<&Effect> {
        let mut l: Vec<&Effect> = self.list.iter().collect();
        l.sort_by_key(|e| e.id);
        l
    }

    /// `updatePotionEffects` no cliente: a duração desce até 0 e o servidor manda remover.
    pub fn tick(&mut self) {
        for e in &mut self.list {
            if e.duration > 0 {
                e.duration -= 1;
            }
        }
    }
}

/// `StringUtils.ticksToElapsedTime`.
pub fn ticks_to_elapsed(ticks: i32) -> String {
    let mut s = ticks / 20;
    let m = s / 60;
    s %= 60;
    if s < 10 {
        format!("{m}:0{s}")
    } else {
        format!("{m}:{s}")
    }
}

/// `Potion.getDurationString`.
pub fn duration_string(e: &Effect) -> String {
    if e.duration_max {
        "**:**".to_string()
    } else {
        ticks_to_elapsed(e.duration)
    }
}

/// Uma linha do painel do `drawActivePotionEffects`.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelRow {
    pub x: i32,
    pub y: i32,
    /// Ícone 18x18 em `inventory.png` (u, v), se a poção tem ícone.
    pub icon: Option<(i32, i32)>,
    pub name_key: &'static str,
    pub level_key: Option<&'static str>,
    pub duration: String,
}

/// `InventoryEffectRenderer.guiLeft` quando há efeitos (160 + (largura - xSize - 200) / 2).
pub fn gui_left(effects: &Effects, screen_w: i32, x_size: i32) -> i32 {
    if effects.is_empty() {
        (screen_w - x_size) / 2
    } else {
        160 + (screen_w - x_size - 200) / 2
    }
}

/// Distância do painel do `drawActivePotionEffects` até o guiLeft (o painel começa em guiLeft - 124).
pub const PANEL_OFFSET: i32 = 124;
/// Largura do fundo de cada linha do painel (140x32 em `inventory.png`).
pub const PANEL_W: i32 = 140;
/// Distância vertical entre as linhas do painel completo (`drawActivePotionEffects`).
pub const PANEL_STEP: i32 = 33;
/// Largura de uma linha do painel compacto (só ícone e duração).
pub const COMPACT_W: i32 = 28;
/// Altura de uma linha do painel compacto.
pub const COMPACT_H: i32 = 30;
/// Espaço entre o inventário e um painel ao lado dele.
const GAP: i32 = 2;

/// Onde vai a lista de efeitos com o inventário no centro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Painel completo do vanilla com o x dado.
    Full(i32),
    /// Coluna compacta (ícone e duração) com o x dado.
    Compact(i32),
    /// Não cabe nada sem cobrir o inventário nem sair da tela.
    Hidden,
}

/// Com o inventário no centro o guiLeft não anda (o vanilla o empurra para a direita): o painel completo fica à
/// esquerda se couber, senão à direita; se nenhum lado tem espaço, vira uma coluna compacta; e some se nem ela
/// couber.
pub fn centered_placement(gui_left: i32, x_size: i32, screen_w: i32) -> Placement {
    let right = gui_left + x_size + GAP;
    if gui_left - PANEL_OFFSET >= 0 {
        Placement::Full(gui_left - PANEL_OFFSET)
    } else if right + PANEL_W <= screen_w {
        Placement::Full(right)
    } else if gui_left - GAP - COMPACT_W >= 0 {
        Placement::Compact(gui_left - GAP - COMPACT_W)
    } else if right + COMPACT_W <= screen_w {
        Placement::Compact(right)
    } else {
        Placement::Hidden
    }
}

/// Distância vertical entre as linhas: `drawActivePotionEffects` aperta a lista com mais de 5 efeitos.
fn row_step(n: i32, normal: i32) -> i32 {
    if n > 5 {
        (132 / (n - 1)).min(normal)
    } else {
        normal
    }
}

/// Linhas do painel (`drawActivePotionEffects`) a partir de `x`, uma a cada `normal` px (ou menos, com muitos
/// efeitos). O vanilla desenha em `x = guiLeft - PANEL_OFFSET`, de `PANEL_STEP` em `PANEL_STEP`.
pub fn panel_at(effects: &Effects, x: i32, gui_top: i32, normal: i32) -> Vec<PanelRow> {
    let i = x;
    let mut j = gui_top;
    let step = row_step(effects.list.len() as i32, normal);
    let mut rows = Vec::new();
    // activePotionsMap é um HashMap<Integer, _>: com ids pequenos a ordem é a dos ids.
    let mut list: Vec<&Effect> = effects.list.iter().collect();
    list.sort_by_key(|e| e.id);
    for e in list {
        let Some(p) = potion(e.id) else { continue };
        let icon = (p.5 >= 0).then(|| (p.5 % 8 * 18, 198 + p.5 / 8 * 18));
        let level_key = match e.amplifier {
            1 => Some("enchantment.level.2"),
            2 => Some("enchantment.level.3"),
            3 => Some("enchantment.level.4"),
            _ => None,
        };
        rows.push(PanelRow { x: i, y: j, icon, name_key: p.4, level_key, duration: duration_string(e) });
        j += step;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(id: u8, amp: i8, dur: i32) -> Effect {
        Effect { id, amplifier: amp, duration: dur, show_particles: true, duration_max: dur == 32767 }
    }

    #[test]
    fn parse_s1d_e_s1e() {
        // entidade 5, velocidade (1), amplificador 1, duração 1200 (varint 0xB0 0x09), partículas escondidas.
        let (e, fxs) = parse_add(&[5, 1, 1, 0xB0, 0x09, 1]).unwrap();
        assert_eq!(e, 5);
        assert_eq!(fxs, Effect { id: 1, amplifier: 1, duration: 1200, show_particles: false, duration_max: false });
        // 32767 = 0xFF 0xFF 0x01.
        let (_, m) = parse_add(&[5, 10, 0, 0xFF, 0xFF, 0x01, 0]).unwrap();
        assert!(m.duration_max);
        assert_eq!(parse_remove(&[5, 19]).unwrap(), (5, 19));
        assert!(parse_add(&[5, 1]).is_err());
    }

    #[test]
    fn tabela_gerada_do_java() {
        assert_eq!(potion(1).unwrap().4, "potion.moveSpeed");
        assert_eq!(icon_index(1), 0);
        assert_eq!(icon_index(10), 7);
        assert_eq!(icon_index(6), -1, "cura instantânea não tem ícone");
        assert!(potion(19).unwrap().2, "veneno é efeito ruim");
        assert_eq!(potion(20).unwrap().4, "potion.wither");
    }

    #[test]
    fn combine_e_tick() {
        let mut e = Effects::default();
        e.add(fx(1, 0, 100));
        e.add(fx(1, 0, 50)); // menor, não troca
        assert_eq!(e.get(1).unwrap().duration, 100);
        e.add(fx(1, 0, 300));
        assert_eq!(e.get(1).unwrap().duration, 300);
        e.add(fx(1, 1, 20)); // amplificador maior vence
        assert_eq!((e.get(1).unwrap().amplifier, e.get(1).unwrap().duration), (1, 20));
        e.tick();
        assert_eq!(e.get(1).unwrap().duration, 19);
        e.remove(1);
        assert!(e.is_empty());
        e.add(fx(9, 0, 1));
        e.tick();
        e.tick();
        assert_eq!(e.get(9).unwrap().duration, 0, "fica em 0 até o servidor remover");
    }

    #[test]
    fn duracao_em_texto() {
        assert_eq!(ticks_to_elapsed(1200), "1:00");
        assert_eq!(ticks_to_elapsed(1180), "0:59");
        assert_eq!(ticks_to_elapsed(20 * 125), "2:05");
        assert_eq!(duration_string(&fx(1, 0, 32767)), "**:**");
    }

    #[test]
    fn painel_do_inventario() {
        let mut e = Effects::default();
        assert_eq!(gui_left(&e, 427, 176), (427 - 176) / 2);
        e.add(fx(1, 0, 600));
        e.add(fx(10, 1, 400));
        assert_eq!(gui_left(&e, 427, 176), 160 + (427 - 176 - 200) / 2);
        let left = gui_left(&e, 427, 176);
        let rows = panel_at(&e, left - PANEL_OFFSET, 40, PANEL_STEP);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].x, rows[0].y), (left - 124, 40));
        assert_eq!(rows[1].y, 40 + 33);
        assert_eq!(rows[0].icon, Some((0, 198)));
        // Regeneração: ícone 7 -> (7*18, 198), nível II.
        assert_eq!(rows[1].icon, Some((126, 198)));
        assert_eq!(rows[1].level_key, Some("enchantment.level.2"));
        assert_eq!(rows[0].duration, "0:30");
        // Mais de 5 efeitos: espaçamento 132 / (n - 1).
        for id in [2, 3, 4, 8] {
            e.add(fx(id, 0, 100));
        }
        let rows = panel_at(&e, left - PANEL_OFFSET, 0, PANEL_STEP);
        assert_eq!(rows[1].y, 132 / 5);
    }

    #[test]
    fn painel_com_inventario_no_centro() {
        // 960 px de GUI: sobra espaço à esquerda, o painel completo fica no lugar do vanilla.
        let l = (960 - 176) / 2;
        assert_eq!(centered_placement(l, 176, 960), Placement::Full(l - 124));
        // Criativo (195) em 400 px: à esquerda não cabe, à direita também não; coluna compacta à esquerda.
        let l = (400 - 195) / 2;
        assert_eq!(centered_placement(l, 195, 400), Placement::Compact(l - 2 - COMPACT_W));
        // 320 px (a menor escala): 72 px de cada lado, compacta à esquerda.
        let l = (320 - 176) / 2;
        assert_eq!(centered_placement(l, 176, 320), Placement::Compact(l - 2 - COMPACT_W));
        // Esquerda apertada e direita larga (não acontece no centro, mas a regra cobre): painel à direita.
        assert_eq!(centered_placement(50, 176, 600), Placement::Full(50 + 176 + 2));
        // Sem espaço nenhum: não desenha.
        assert_eq!(centered_placement(10, 176, 200), Placement::Hidden);
        // O painel não passa da posição do vanilla (guiLeft - 124) para cima do inventário nem sai da tela.
        for w in [320, 400, 455, 640, 960, 1920] {
            for xs in [176, 195] {
                let l = (w - xs) / 2;
                match centered_placement(l, xs, w) {
                    Placement::Full(x) => assert!(x >= 0 && (x + PANEL_OFFSET <= l || x >= l + xs) && x + PANEL_W <= w, "{w} {xs}"),
                    Placement::Compact(x) => assert!(x >= 0 && (x + COMPACT_W <= l || x >= l + xs) && x + COMPACT_W <= w, "{w} {xs}"),
                    Placement::Hidden => {}
                }
            }
        }
    }

    #[test]
    fn painel_compacto_aperta_como_o_vanilla() {
        let mut e = Effects::default();
        e.add(fx(1, 0, 100));
        e.add(fx(2, 0, 100));
        assert_eq!(panel_at(&e, 0, 10, COMPACT_H + 1)[1].y, 10 + COMPACT_H + 1);
        for id in [3, 4, 5, 8] {
            e.add(fx(id, 0, 100));
        }
        assert_eq!(panel_at(&e, 0, 0, COMPACT_H + 1)[1].y, 132 / 5);
    }
}
