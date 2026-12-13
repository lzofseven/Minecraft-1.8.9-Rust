use super::*;
use crate::potion::Effect;

fn com_efeitos(n: u8) -> Inventory {
    let mut inv = Inventory::default();
    for id in 1..=n {
        inv.effects.add(Effect { id, amplifier: 1, duration: 1200, show_particles: true, duration_max: false });
    }
    inv.open_own();
    inv
}

#[test]
fn no_centro_com_efeitos_nao_anda() {
    // Vários tamanhos de tela em px de GUI (1920x1029 em escala 2, 1366x768 em 3, a mínima de 320x240...).
    for (w, h) in [(960.0, 514.5), (455.3, 256.0), (320.0, 240.0), (640.0, 360.0), (1920.0, 1080.0)] {
        let inv = com_efeitos(1);
        let (l, t, xs, ys) = inv.frame(w, h);
        assert_eq!((l, t), (((w as i32) - xs) / 2, ((h as i32) - ys) / 2), "tela {w}x{h}");
    }
}

#[test]
fn containers_nao_mostram_efeitos() {
    let mut inv = com_efeitos(1);
    inv.open_window(1, "minecraft:chest", "Baú".into(), 27, -1);
    assert!(!inv.effect_screen());
    let (l, t, xs, ys) = inv.frame(960.0, 514.0);
    assert_eq!((l, t), ((960 - xs) / 2, (514 - ys) / 2));
}

#[test]
fn painel_de_efeitos_fica_ao_lado_e_dentro_da_tela() {
    use crate::potion::PANEL_OFFSET;
    for n in [1, 3, 8] {
        for w in [320.0f32, 400.0, 455.0, 640.0, 960.0] {
            let inv = com_efeitos(n);
            let (l, t, xs, _) = inv.frame(w, 240.0);
            let mut ui = UiBatch::new(mc_render::ui::Font::fixed_width(6));
            inv.draw_effects(&mut ui, l, t, xs, w as i32);
            let x: Vec<f32> = ui.vertices.iter().map(|v| v.pos[0]).collect();
            assert!(!x.is_empty(), "{n} efeitos em {w}: o painel cabe ao lado");
            let min = x.iter().copied().fold(f32::INFINITY, f32::min);
            let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            // Antes, em 320 px o painel começava em 72 - 124 = -52: metade fora da tela.
            assert!(min >= 0.0, "{n} efeitos em {w}: começa em {min}, fora da tela");
            if l - PANEL_OFFSET >= 0 {
                // Cabe à esquerda: o painel completo no mesmo lugar do vanilla.
                assert_eq!(min, (l - PANEL_OFFSET) as f32, "{n} efeitos em {w}");
            } else {
                // Não cabe: a coluna compacta fica inteira antes do inventário.
                assert!(max <= l as f32, "{n} efeitos em {w}: vai até {max}, o inventário começa em {l}");
            }
        }
    }
}
