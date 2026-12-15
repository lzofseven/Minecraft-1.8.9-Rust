use super::*;
use crate::potion::Effect;

fn com_efeitos(center: bool) -> Inventory {
    let mut inv = Inventory { center, ..Inventory::default() };
    inv.effects.add(Effect { id: 1, amplifier: 1, duration: 1200, show_particles: true, duration_max: false });
    inv.open_own();
    inv
}

#[test]
fn centralizado_com_efeitos_nao_anda() {
    // Vários tamanhos de tela em px de GUI (1920x1029 em escala 2, 1366x768 em 3, a mínima de 320x240...).
    for (w, h) in [(960.0, 514.5), (455.3, 256.0), (320.0, 240.0), (640.0, 360.0), (1920.0, 1080.0)] {
        let inv = com_efeitos(true);
        let (l, t, xs, ys) = inv.frame(w, h);
        assert_eq!((l, t), (((w as i32) - xs) / 2, ((h as i32) - ys) / 2), "tela {w}x{h}");
    }
}

#[test]
fn vanilla_com_efeitos_empurra_para_a_direita() {
    let inv = com_efeitos(false);
    let (l, _, xs, _) = inv.frame(960.0, 514.0);
    assert_eq!(l, 160 + (960 - xs - 200) / 2);
    // Sem efeitos, o vanilla também fica no centro.
    let mut sem = com_efeitos(false);
    sem.effects = Default::default();
    assert_eq!(sem.frame(960.0, 514.0).0, (960 - 176) / 2);
}

#[test]
fn containers_nao_mudam_com_efeitos() {
    for center in [false, true] {
        let mut inv = com_efeitos(center);
        inv.open_window(1, "minecraft:chest", "Baú".into(), 27, -1);
        assert!(!inv.effect_screen());
        let (l, t, xs, ys) = inv.frame(960.0, 514.0);
        assert_eq!((l, t), ((960 - xs) / 2, (514 - ys) / 2));
    }
}

#[test]
fn criativo_usa_a_mesma_regra() {
    assert_eq!(com_efeitos(true).effect_left(960, 195), (960 - 195) / 2);
    assert_eq!(com_efeitos(false).effect_left(960, 195), 160 + (960 - 195 - 200) / 2);
}

#[test]
fn hotbar_lock_blocks_drop_in_player_inventory_and_chest() {
    let mut inv = Inventory::default();
    inv.locked_hotbar[0] = true;
    inv.handle_click(Some(36), 36, 0, 4);
    assert!(inv.take_packets().is_empty());
    inv.open_window(1, "minecraft:chest", "Baú".into(), 27, -1);
    let first_hotbar = inv.container().player_range().end - 9;
    inv.handle_click(Some(first_hotbar), first_hotbar as i32, 1, 4);
    assert!(inv.take_packets().is_empty());
    inv.handle_click(Some(first_hotbar + 1), first_hotbar as i32 + 1, 0, 4);
    assert_eq!(inv.take_packets().len(), 1);
}

fn item(id: i16, damage: i16, nbt: Option<Nbt>) -> Slot {
    Slot { id, count: 1, damage, nbt, raw_nbt: Vec::new() }
}

#[test]
fn brilho_segue_o_has_effect_de_cada_item() {
    use std::collections::HashMap;
    let ench_vazio = || Some(Nbt::Compound(HashMap::from([("ench".to_string(), Nbt::List(Vec::new()))])));
    // Poção com efeito brilha (Força 8201); garrafa d'água e poção estranha não.
    assert!(has_effect(&item(373, 8201, None)) && !has_effect(&item(373, 0, None)) && !has_effect(&item(373, 16, None)));
    // Maçã dourada só a encantada (dano 1); frasco de experiência, estrela do Nether e livro encantado sempre.
    assert!(has_effect(&item(322, 1, None)) && !has_effect(&item(322, 0, None)));
    assert!([384, 387, 399, 403].iter().all(|&id| has_effect(&item(id, 0, None))), "frasco, livro escrito, estrela, livro encantado");
    // Os outros: só encantados, inclusive com a lista "ench" vazia.
    assert!(!has_effect(&item(276, 0, None)) && has_effect(&item(276, 0, ench_vazio())));
    // O brilho vai na chave do ícone.
    assert_ne!(icon_key(&item(373, 8201, None)).2 & ENCHANTED, 0);
    assert_eq!(icon_key(&item(373, 0, None)).2 & ENCHANTED, 0);
}

#[test]
fn dica_da_pocao_respeita_o_hide_flags_32() {
    use std::collections::HashMap;
    let lang = crate::lang::Lang::from_text("potion.damageBoost=Strength\npotion.damageBoost.postfix=Potion of Strength\npotion.effects.whenDrank=When Applied:\nattribute.modifier.plus.2=+%d%% %s\nattribute.name.generic.attackDamage=Attack Damage");
    let forca = item(373, 8201, None);
    assert_eq!(crate::gui_container::item_tooltip(&forca, &lang), vec!["Potion of Strength", "§7Strength (3:00)", "", "§5When Applied:", "§9+130% Attack Damage"]);
    let escondida = item(373, 8201, Some(Nbt::Compound(HashMap::from([("HideFlags".to_string(), Nbt::Int(32))]))));
    assert_eq!(crate::gui_container::item_tooltip(&escondida, &lang), vec!["Potion of Strength"]);
    // Os outros itens continuam com o nome do id e do dano.
    assert_eq!(lang.stack_name(&item(1, 0, None)), lang.item_name(1, 0));
}
