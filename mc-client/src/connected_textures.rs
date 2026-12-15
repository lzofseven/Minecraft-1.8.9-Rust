use mc_render::resources::Jar;
use mc_world::{blocks::BlockTable, ctm::{Rule, Tiles}, mesh::ATLAS_COLS};
use std::collections::{BTreeSet, HashMap};

pub fn load(jar: &mut Jar, table: &mut BlockTable) {
    let mut files = jar.pack_files("assets/minecraft/mcpatcher/ctm", ".properties");
    files.extend(jar.pack_files("assets/minecraft/optifine/ctm", ".properties"));
    let mut loaded = 0;
    let mut unsupported = BTreeSet::new();
    for file in files {
        let Some(data) = jar.bytes(&file) else { continue };
        let text = String::from_utf8_lossy(&data);
        let props = crate::properties::parse(&text);
        let method = props.get("method").copied().unwrap_or("ctm");
        if !matches!(method, "fixed" | "top" | "vertical" | "ctm_compact") {
            unsupported.insert(method.to_string());
            continue;
        }
        if apply(jar, table, &file, method, &props).is_some() {
            loaded += 1;
        }
    }
    if loaded != 0 {
        println!("texturas conectadas: {loaded} regras carregadas");
    }
    if !unsupported.is_empty() {
        println!("texturas conectadas: métodos ainda não suportados: {}", unsupported.into_iter().collect::<Vec<_>>().join(", "));
    }
}

fn apply(jar: &mut Jar, table: &mut BlockTable, file: &str, method: &str, p: &HashMap<&str, &str>) -> Option<()> {
    // Ignora regras com condições que ainda não são aplicadas, para manter a textura base.
    if p.keys().any(|k| !matches!(*k, "method" | "matchBlocks" | "metadata" | "faces" | "tiles" | "connect"))
        || p.get("connect").is_some_and(|connect| *connect != "block")
    {
        return None;
    }
    let blocks = values(p.get("matchBlocks")?, 255)?;
    let metadata = if let Some(meta) = p.get("metadata") {
        values(meta, 15)?.iter().fold(0, |mask, i| mask | (1 << i))
    } else {
        u16::MAX
    };
    let mut faces = 0;
    for face in p.get("faces").copied().unwrap_or("all").split_whitespace() {
        faces |= match face {
            "all" => 0x3f,
            "sides" => 0x3c,
            "down" | "bottom" => 1,
            "up" | "top" => 2,
            "north" => 4,
            "south" => 8,
            "west" => 16,
            "east" => 32,
            _ => return None,
        };
    }
    let (parent, _) = file.rsplit_once('/')?;
    let tiles = p.get("tiles")?.split_whitespace().flat_map(|tile| {
        if let Some(range) = tile.contains('-').then(|| values(tile, 255)).flatten() {
            range.into_iter().map(|n| n.to_string()).collect::<Vec<_>>()
        } else {
            vec![tile.to_string()]
        }
    }).map(|tile| format!("{parent}/{}.png", tile.trim_start_matches("./").trim_end_matches(".png")))
        .collect::<Vec<_>>();
    let expected = match method {
        "vertical" => 4,
        "ctm_compact" => 5,
        _ => 1,
    };
    if tiles.len() != expected || table.textures.len() + expected > (ATLAS_COLS * ATLAS_COLS) as usize
        || tiles.iter().any(|tile| !jar.has(tile))
    {
        return None;
    }
    let ids = tiles.iter().map(|p| table.tex(p)).collect::<Vec<_>>();
    let tiles = match method {
        "fixed" => Tiles::Fixed(ids[0]),
        "top" => Tiles::Top(ids[0]),
        "vertical" => Tiles::Vertical(ids.try_into().ok()?),
        "ctm_compact" => Tiles::Compact(ids.try_into().ok()?),
        _ => return None,
    };
    for block in blocks {
        table.ctm.add(block, Rule { metadata, faces, tiles: tiles.clone() });
    }
    Some(())
}

fn values(text: &str, max: u16) -> Option<Vec<u16>> {
    let mut out = Vec::new();
    for part in text.split_whitespace() {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last) = (first.parse::<u16>().ok()?, last.parse::<u16>().ok()?);
        if first > last || last > max {
            return None;
        }
        out.extend(first..=last);
    }
    (!out.is_empty()).then_some(out)
}
