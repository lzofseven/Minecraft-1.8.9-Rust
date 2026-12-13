//! O item poção (`ItemPotion`): efeitos, nome e dica. Os efeitos de cada dano e os modificadores de atributo saem do
//! código original (`gen_potions.rs`, gerado por `scripts/gen_potions/gen.sh`); `referencia.txt` tem o nome e a dica
//! que o jogo original mostra para cada dano (com traduções sintéticas, "[chave]"), conferidos nos testes.

use std::sync::OnceLock;

use mc_protocol::nbt::{Nbt, Slot};

use crate::gen_potions::{POTION_DAMAGES, POTION_DAMAGE_MASK, POTION_MODIFIERS, PREFIXES};
use crate::lang::{format_java, Lang};

/// `Items.potionitem`.
pub const ID: i16 = 373;

/// Um efeito do item: o `PotionEffect` de `ItemPotion.getEffects`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemEffect {
    pub id: u8,
    pub duration: i32,
    pub amplifier: i32,
}

/// `ItemStack.getMetadata`: o construtor do `ItemStack` troca dano negativo por 0.
fn metadata(s: &Slot) -> i16 {
    s.damage.max(0)
}

/// `ItemPotion.isSplash`.
pub fn is_splash(damage: i16) -> bool {
    damage as u16 & 0x4000 != 0
}

/// Posição do dano em `POTION_DAMAGES`: os bits de `POTION_DAMAGE_MASK`, do menor para o maior (os outros bits não
/// mudam nada).
fn damage_index(damage: i16) -> usize {
    let (mut index, mut k) = (0, 0);
    for bit in 0..16 {
        if POTION_DAMAGE_MASK & (1 << bit) != 0 {
            if damage as u16 & (1 << bit) != 0 {
                index |= 1 << k;
            }
            k += 1;
        }
    }
    index
}

/// `ItemPotion.getEffects(ItemStack)`: os `CustomPotionEffects` do NBT quando a lista existe (mesmo vazia), senão os
/// do dano (`PotionHelper.getPotionEffects`).
pub fn effects(s: &Slot) -> Vec<ItemEffect> {
    match s.nbt.as_ref().and_then(|n| n.get("CustomPotionEffects")) {
        Some(Nbt::List(list)) => list.iter().filter_map(custom_effect).collect(),
        _ => POTION_DAMAGES[damage_index(metadata(s))].1.iter().map(|&(id, duration, amplifier)| ItemEffect { id, duration, amplifier: amplifier as i32 }).collect(),
    }
}

/// `PotionEffect.readCustomPotionEffectFromNBT`: `Id` (byte) de uma poção registrada, `Amplifier` (byte) e `Duration`.
fn custom_effect(n: &Nbt) -> Option<ItemEffect> {
    let num = |k: &str| n.get(k).and_then(Nbt::number).unwrap_or(0);
    let id = num("Id") as i8;
    if id < 0 || super::potion(id as u8).is_none() {
        return None;
    }
    Some(ItemEffect { id: id as u8, duration: num("Duration") as i32, amplifier: num("Amplifier") as i8 as i32 })
}

/// `ItemPotion.hasEffect`: brilha quando tem algum efeito. Sem alocar: roda a cada quadro (`icon_key`).
pub fn has_effect(s: &Slot) -> bool {
    match s.nbt.as_ref().and_then(|n| n.get("CustomPotionEffects")) {
        Some(Nbt::List(list)) => list.iter().any(|e| custom_effect(e).is_some()),
        _ => !POTION_DAMAGES[damage_index(metadata(s))].1.is_empty(),
    }
}

/// `StatCollector.translateToLocal(key).trim()`.
fn tr(lang: &Lang, key: &str) -> String {
    raw(lang, key).trim().to_string()
}

/// `StatCollector.translateToLocal(key)`, sem o `trim` (a dica não apara o cabeçalho, o atributo nem o padrão).
fn raw<'a>(lang: &'a Lang, key: &'a str) -> &'a str {
    lang.get(key).unwrap_or(key)
}

/// `ItemPotion.getItemStackDisplayName`: "Garrafa d'Água" no dano 0; com efeito, "Poção de X" (com o prefixo de
/// arremesso); sem efeito, o prefixo do dano e o nome do item ("Poção Estranha"), sem o de arremesso.
pub fn display_name(s: &Slot, lang: &Lang) -> String {
    let damage = metadata(s);
    if damage == 0 {
        return tr(lang, "item.emptyPotion.name");
    }
    match effects(s).first().and_then(|e| super::potion(e.id)) {
        Some(p) => {
            let splash = if is_splash(damage) { format!("{} ", tr(lang, "potion.prefix.grenade")) } else { String::new() };
            splash + &tr(lang, &format!("{}.postfix", p.4))
        }
        None => format!("{} {}", tr(lang, PREFIXES[POTION_DAMAGES[damage_index(damage)].0 as usize]), tr(lang, "item.potion.name")),
    }
}

/// `ItemPotion.addInformation` com o separador decimal do sistema: o `DecimalFormat` do Java usa o locale de formato,
/// que o JDK no Linux tira de LC_ALL, senão LC_CTYPE, senão LANG.
pub fn tooltip(s: &Slot, lang: &Lang) -> Vec<String> {
    static COMMA: OnceLock<bool> = OnceLock::new();
    let comma = *COMMA.get_or_init(|| {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        decimal_comma(&var("LC_ALL").or_else(|| var("LC_CTYPE")).or_else(|| var("LANG")).unwrap_or_default())
    });
    tooltip_with(s, lang, comma)
}

/// Locale do sistema cujo separador decimal é a vírgula (`pt_BR.UTF-8`, `de_DE`...); os países dessas línguas que
/// usam ponto (es_MX, de_CH...) ficam com o ponto.
fn decimal_comma(locale: &str) -> bool {
    const VIRGULA: &[&str] = &["pt", "es", "fr", "de", "it", "nl", "ru", "pl", "tr", "sv", "da", "fi", "nb", "nn", "cs", "sk", "ro", "hu", "uk", "el", "id", "vi"];
    const PONTO: &[&str] = &["es_MX", "es_US", "es_PR", "es_GT", "es_HN", "es_NI", "es_PA", "es_SV", "es_DO", "de_CH", "de_LI", "fr_CH", "it_CH"];
    let base = locale.split(['.', '@']).next().unwrap_or("");
    let lingua = base.split(['_', '-']).next().unwrap_or("");
    VIRGULA.contains(&lingua) && !PONTO.contains(&base.replace('-', "_").as_str())
}

/// A dica: cada efeito (cinza, ou vermelho se for ruim) com nível e duração; "Sem Efeitos" sem nenhum; e, se algum
/// mexe em atributo, "Quando Aplicado:" com os modificadores.
fn tooltip_with(s: &Slot, lang: &Lang, comma: bool) -> Vec<String> {
    if metadata(s) == 0 {
        return Vec::new();
    }
    let list = effects(s);
    let mut lines = Vec::new();
    // (atributo, operação, valor), na ordem em que entram no HashMultimap.
    let mut mods: Vec<(&str, u8, f64)> = Vec::new();
    for e in &list {
        let Some(p) = super::potion(e.id) else { continue };
        let mut text = tr(lang, p.4);
        for &(_, attr, op, per_level) in POTION_MODIFIERS.iter().filter(|m| m.0 == e.id) {
            // `Potion.getAttributeModifierAmount`: linear no nível (conferido no gerador).
            mods.push((attr, op, per_level * (e.amplifier + 1) as f64));
        }
        if e.amplifier > 0 {
            text = format!("{text} {}", tr(lang, &format!("potion.potency.{}", e.amplifier)));
        }
        if e.duration > 20 {
            text = format!("{text} ({})", super::ticks_to_elapsed(e.duration));
        }
        lines.push(format!("{}{text}", if p.2 { "§c" } else { "§7" }));
    }
    if list.is_empty() {
        lines.push(format!("§7{}", tr(lang, "potion.empty")));
    }
    if mods.is_empty() {
        return lines;
    }
    lines.push(String::new());
    lines.push(format!("§5{}", raw(lang, "potion.effects.whenDrank")));
    // HashMultimap.entries: as chaves na ordem do HashMap do Java (balde do hash; no mesmo balde, a de entrada), e os
    // valores de cada chave juntos.
    let mut keys: Vec<&str> = Vec::new();
    for m in &mods {
        if !keys.contains(&m.0) {
            keys.push(m.0);
        }
    }
    keys.sort_by_key(|k| java_hash_bucket(k));
    for key in keys {
        for &(attr, op, amount) in mods.iter().filter(|m| m.0 == key) {
            let shown = if op == 1 || op == 2 { amount * 100.0 } else { amount };
            let name_key = format!("attribute.name.{attr}");
            let name = raw(lang, &name_key);
            let (color, kind, value) = match amount.partial_cmp(&0.0) {
                Some(std::cmp::Ordering::Greater) => ("§9", "plus", shown),
                Some(std::cmp::Ordering::Less) => ("§c", "take", -shown),
                _ => continue,
            };
            let pattern_key = format!("attribute.modifier.{kind}.{op}");
            lines.push(format!("{color}{}", format_java(raw(lang, &pattern_key), &[&decimal(value, comma), name])));
        }
    }
    lines
}

/// Balde de uma String no `HashMap` de 16 posições do Java (`hashCode` espalhado como no `HashMap.hash`). O
/// `HashMultimap.create()` do Guava 17 (o do 1.8.9) usa a capacidade padrão.
fn java_hash_bucket(s: &str) -> u32 {
    let h = s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) as u32;
    (h ^ (h >> 16)) & 15
}

/// `ItemStack.DECIMALFORMAT` (`#.###`): até 3 casas, sem zeros no fim.
fn decimal(v: f64, comma: bool) -> String {
    let mut s = format!("{v:.3}");
    while s.contains('.') && (s.ends_with('0') || s.ends_with('.')) {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    if comma { s.replace('.', ",") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn potion(damage: i16, nbt: Option<Nbt>) -> Slot {
        Slot { id: ID, count: 1, damage, nbt, raw_nbt: Vec::new() }
    }

    /// `CustomPotionEffects` a partir de "id:amplificador:duração,...".
    fn custom(spec: &str) -> Nbt {
        let list = spec
            .split(',')
            .filter(|e| !e.is_empty())
            .map(|e| {
                let f: Vec<i32> = e.split(':').map(|x| x.parse().unwrap()).collect();
                Nbt::Compound(HashMap::from([
                    ("Id".to_string(), Nbt::Byte(f[0] as i8)),
                    ("Amplifier".to_string(), Nbt::Byte(f[1] as i8)),
                    ("Duration".to_string(), Nbt::Int(f[2])),
                ]))
            })
            .collect();
        Nbt::Compound(HashMap::from([("CustomPotionEffects".to_string(), Nbt::List(list))]))
    }

    #[test]
    fn nome_e_dica_iguais_aos_do_jogo_original() {
        // Gerada pelo próprio ItemPotion com traduções sintéticas ("[chave]"; as linhas "lang" são essas traduções): os
        // 256 danos que importam e as poções com CustomPotionEffects. Confere a montagem (ordem, cores, níveis,
        // durações, números e prefixos), que não depende do idioma.
        let text = include_str!("referencia.txt");
        let lang = Lang::from_text(&text.lines().filter_map(|l| l.strip_prefix("lang ")).collect::<Vec<_>>().join("\n"));
        let mut casos: Vec<(Slot, String, Vec<String>)> = Vec::new();
        for l in text.lines() {
            if let Some(d) = l.strip_prefix("dano ") {
                casos.push((potion(d.parse().unwrap(), None), String::new(), Vec::new()));
            } else if let Some(c) = l.strip_prefix("custom ") {
                let (d, spec) = c.split_once(' ').unwrap();
                casos.push((potion(d.parse().unwrap(), Some(custom(spec))), String::new(), Vec::new()));
            } else if let Some(n) = l.strip_prefix("nome ") {
                casos.last_mut().unwrap().1 = n.to_string();
            } else if let Some(t) = l.strip_prefix("dica ") {
                casos.last_mut().unwrap().2.push(t.to_string());
            }
        }
        assert_eq!(casos.len(), 256 + 13);
        for (s, nome, dica) in &casos {
            assert_eq!(&display_name(s, &lang), nome, "nome do dano {} {:?}", s.damage, s.nbt);
            assert_eq!(&tooltip_with(s, &lang, false), dica, "dica do dano {} {:?}", s.damage, s.nbt);
        }
    }

    #[test]
    fn efeitos_do_dano_e_do_nbt() {
        // Força II arremessável: 16425 = 0x4029.
        assert_eq!(effects(&potion(16425, None)), vec![ItemEffect { id: 5, duration: 1351, amplifier: 1 }]);
        // Bits fora da máscara não mudam nada; dano negativo vira 0 (garrafa d'água).
        assert_eq!(effects(&potion(16425 | 0x1F80 & !0x7F, None)), effects(&potion(16425, None)));
        assert!(effects(&potion(-5, None)).is_empty());
        // A lista do NBT manda, mesmo vazia; Id inválido ou sem poção registrada fica de fora.
        assert!(effects(&potion(8201, Some(custom("")))).is_empty());
        assert_eq!(effects(&potion(0, Some(custom("40:0:10,0:0:10,1:2:600")))), vec![ItemEffect { id: 1, duration: 600, amplifier: 2 }]);
        // Números de outro tipo valem como no NBTPrimitive (Int no lugar de Byte).
        let n = Nbt::Compound(HashMap::from([(
            "CustomPotionEffects".to_string(),
            Nbt::List(vec![Nbt::Compound(HashMap::from([("Id".to_string(), Nbt::Int(14)), ("Duration".to_string(), Nbt::Short(40))]))]),
        )]));
        assert_eq!(effects(&potion(1, Some(n))), vec![ItemEffect { id: 14, duration: 40, amplifier: 0 }]);
    }

    #[test]
    fn brilho_so_com_efeito() {
        assert!(has_effect(&potion(8201, None)));
        assert!(!has_effect(&potion(0, None)), "garrafa d'água");
        assert!(!has_effect(&potion(16, None)), "poção estranha");
        assert!(!has_effect(&potion(8201, Some(custom("")))));
        // Garrafa d'água com efeito no NBT: brilha, e o nome continua o da garrafa.
        assert!(has_effect(&potion(0, Some(custom("12:0:3600")))));
        assert!(!has_effect(&potion(8201, Some(custom("40:0:10,0:0:10")))), "só ids inválidos: sem efeito");
        // O atalho sem alocar concorda com a lista de efeitos em todos os danos.
        for d in 0..=0x7FFF {
            assert_eq!(has_effect(&potion(d, None)), !effects(&potion(d, None)).is_empty(), "dano {d}");
        }
    }

    #[test]
    fn separador_decimal_do_sistema_e_balde_do_java() {
        assert!(decimal_comma("pt_BR.UTF-8") && decimal_comma("de_DE") && !decimal_comma("en_US.UTF-8") && !decimal_comma("C") && !decimal_comma(""));
        assert!(!decimal_comma("es_MX.UTF-8") && !decimal_comma("de_CH") && decimal_comma("es_ES.UTF-8@euro"));
        assert_eq!((decimal(0.5, true), decimal(16640.000000000002, false), decimal(20.000000298023224, false), decimal(-0.0, false)), ("0,5".into(), "16640".into(), "20".into(), "0".into()));
        assert_eq!(decimal(1.25, false), "1.25");
        // "generic.maxHealth" e "generic.movementSpeed" caem no mesmo balde; "generic.attackDamage" depois.
        assert_eq!(java_hash_bucket("generic.maxHealth"), 8);
        assert_eq!(java_hash_bucket("generic.movementSpeed"), 8);
        assert_eq!(java_hash_bucket("generic.attackDamage"), 11);
    }

    #[test]
    fn brilho_segue_o_has_effect_de_cada_item() {
        use crate::inventory::{has_effect, icon_key};
        use mc_render::items::ENCHANTED;
        let item = |id: i16, damage: i16, nbt: Option<Nbt>| Slot { id, count: 1, damage, nbt, raw_nbt: Vec::new() };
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
        let lang = Lang::from_text("potion.damageBoost=F\npotion.damageBoost.postfix=Pocao F\npotion.effects.whenDrank=Ao beber:\nattribute.modifier.plus.2=+%d%% %s\nattribute.name.generic.attackDamage=Dano");
        let forca = potion(8201, None);
        assert_eq!(crate::gui_container::item_tooltip(&forca, &lang), vec!["Pocao F", "§7F (3:00)", "", "§5Ao beber:", "§9+130% Dano"]);
        let escondida = potion(8201, Some(Nbt::Compound(HashMap::from([("HideFlags".to_string(), Nbt::Int(32))]))));
        assert_eq!(crate::gui_container::item_tooltip(&escondida, &lang), vec!["Pocao F"]);
        // Os outros itens continuam com o nome do id e do dano.
        let pedra = Slot { id: 1, count: 1, damage: 0, nbt: None, raw_nbt: Vec::new() };
        assert_eq!(lang.stack_name(&pedra), lang.item_name(1, 0));
    }
}
