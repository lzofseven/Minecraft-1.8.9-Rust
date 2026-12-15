//! Paridade com as contas do Java (tabelas geradas por scripts/paridade/Paridade.java)
//! e casos de colisão do `moveEntity`.

use super::*;
use mc_world::{ChunkData, Section};

#[allow(dead_code)]
mod paridade {
    include!("paridade.rs");
}

/// Chão de pedra com o topo em y = 64 (blocos em y = 63), 5x5 colunas.
pub(crate) fn flat_world() -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=4 {
            let mut s = Box::new(Section::empty(true));
            for z in 0..16 {
                for x in 0..16 {
                    s.blocks[Section::index(x, 15, z)] = 1 << 4;
                }
            }
            w.apply(ChunkData { x: cx, z: cz, full: true, mask: 1 << 3, sections: vec![(3, s)], biomes: None });
        }
    }
    w
}

/// Jogador parado no chão (vy de equilíbrio do chão, como no jogo).
fn on_floor(x: f64, z: f64) -> Player {
    let mut p = Player::default();
    p.set_position(DVec3::new(x, 64.0, z));
    p.on_ground = true;
    p.vel.y = (0.0 - 0.08) * 0.9800000190734863;
    p
}

fn in_air(y: f64) -> Player {
    let mut p = Player::default();
    p.set_position(DVec3::new(0.0, y, 0.0));
    p
}

/// Roda `expected.len()` ticks e compara a posição bit a bit com o Java.
fn check(name: &str, mut p: Player, keys: Keys, expected: &[[f64; 3]]) {
    let w = flat_world();
    let t = BlockTable::new();
    for (i, e) in expected.iter().enumerate() {
        p.tick(&w, &t, &keys);
        let got = [p.pos.x, p.pos.y, p.pos.z];
        assert_eq!(got, *e, "{name}: tick {i} difere do Java");
    }
}

#[test]
fn andar_igual_ao_java() {
    check("andar", on_floor(0.0, 0.0), Keys { forward: true, ..Default::default() }, &paridade::ANDAR);
    // Velocidade de cruzeiro: 0,2158 bloco/tick (4,317 m/s).
    let v = paridade::ANDAR[39][2] - paridade::ANDAR[38][2];
    assert!((v - 0.21585).abs() < 1e-4, "{v}");
}

#[test]
fn correr_igual_ao_java() {
    check("correr", on_floor(0.0, 0.0), Keys { forward: true, sprint: true, ..Default::default() }, &paridade::CORRER);
    let v = paridade::CORRER[39][2] - paridade::CORRER[38][2];
    assert!((v - 0.2806).abs() < 1e-4, "{v}");
}

#[test]
fn agachar_igual_ao_java() {
    check("agachar", on_floor(0.0, 0.0), Keys { forward: true, sneak: true, ..Default::default() }, &paridade::AGACHAR);
}

#[test]
fn balanco_agachado_so_mexe_na_distancia_andada() {
    let (w, t) = (flat_world(), BlockTable::new());
    let keys = Keys { forward: true, sneak: true, ..Default::default() };
    let (mut vanilla, mut modern) = (on_floor(0.0, 0.0), on_floor(0.0, 0.0));
    modern.sneak_bobbing = true;
    for _ in 0..20 {
        vanilla.tick(&w, &t, &keys);
        modern.tick(&w, &t, &keys);
    }
    // 1.8.9: agachado no chão o `distanceWalkedModified` não anda (sem balanço nem passos).
    assert_eq!(vanilla.distance_walked, 0.0);
    // 1.21.2: anda 0,6 por bloco percorrido; a posição é a mesma do Java nos dois.
    assert_eq!(vanilla.pos, modern.pos);
    let moved = (modern.pos.z - 0.0) as f32;
    assert!((modern.distance_walked - moved * 0.6).abs() < 1e-3, "{} {moved}", modern.distance_walked);
}

#[test]
fn pulo_igual_ao_java() {
    check("pular", on_floor(0.0, 0.0), Keys { jump: true, ..Default::default() }, &paridade::PULAR);
    let top = paridade::PULAR.iter().map(|p| p[1]).fold(0.0, f64::max) - 64.0;
    // Na 1.8 o vy abaixo de 0,005 zera: o topo é 1,249 (na 1.9+ é 1,252).
    assert!((top - 1.2491870787446828).abs() < 1e-12, "{top}");
}

#[test]
fn correr_pulando_igual_ao_java() {
    check("correr pulando", on_floor(0.0, 0.0), Keys { forward: true, sprint: true, jump: true, ..Default::default() }, &paridade::CORRER_PULANDO);
}

#[test]
fn queda_igual_ao_java() {
    check("cair", in_air(84.0), Keys::default(), &paridade::CAIR);
}

#[test]
fn voo_igual_ao_java() {
    let fly = || {
        let mut p = in_air(70.0);
        p.flying = true;
        p.allow_flying = true;
        p
    };
    check("voar", fly(), Keys { forward: true, ..Default::default() }, &paridade::VOAR);
    check("voar correndo", fly(), Keys { forward: true, sprint: true, ..Default::default() }, &paridade::VOAR_CORRENDO);
    check("voo subir", fly(), Keys { jump: true, ..Default::default() }, &paridade::VOO_SUBIR);
}

/// O bug relatado: segurar Shift voando desce e, ao tocar o chão, o voo desliga
/// e o pacote de habilidades sai no mesmo tick.
#[test]
fn shift_desce_e_desliga_o_voo() {
    let w = flat_world();
    let t = BlockTable::new();
    let mut p = in_air(66.0);
    p.flying = true;
    p.allow_flying = true;
    let keys = Keys { sneak: true, ..Default::default() };
    let mut landed_at = None;
    for (i, e) in paridade::VOO_DESCER.iter().enumerate() {
        let out = p.tick(&w, &t, &keys);
        assert_eq!([p.pos.x, p.pos.y, p.pos.z], *e, "tick {i}");
        if out.abilities {
            landed_at.get_or_insert(i);
        }
        if i == 0 {
            // C0B "começou a agachar" vai antes do movimento.
            assert_eq!(out.actions, vec![0]);
        }
    }
    let i = landed_at.expect("o voo desligou");
    assert!(!p.flying && p.on_ground, "tick {i}");
}

#[test]
fn duplo_espaco_liga_o_voo_e_corrida_dupla() {
    let w = flat_world();
    let t = BlockTable::new();
    let mut p = on_floor(0.0, 0.0);
    p.allow_flying = true;
    let none = Keys::default();
    let jump = Keys { jump: true, ..Default::default() };
    // Toque, solta, toque: dentro dos 7 ticks do `flyToggleTimer`.
    assert!(!p.tick(&w, &t, &jump).abilities);
    p.tick(&w, &t, &none);
    let out = p.tick(&w, &t, &jump);
    assert!(out.abilities && p.flying);

    // Duplo W: corre no segundo toque dentro de 7 ticks.
    let mut p = on_floor(0.0, 0.0);
    let fwd = Keys { forward: true, ..Default::default() };
    p.tick(&w, &t, &fwd);
    assert!(!p.sprinting);
    p.tick(&w, &t, &none);
    let out = p.tick(&w, &t, &fwd);
    assert!(p.sprinting && out.actions == vec![3]);
    // Soltar o W encerra a corrida.
    let out = p.tick(&w, &t, &none);
    assert!(!p.sprinting && out.actions == vec![4]);
}

#[test]
fn fome_baixa_nao_deixa_correr() {
    let w = flat_world();
    let t = BlockTable::new();
    let mut p = on_floor(0.0, 0.0);
    p.food_level = 6;
    p.tick(&w, &t, &Keys { forward: true, sprint: true, ..Default::default() });
    assert!(!p.sprinting);
}

#[test]
fn degrau_de_laje_e_parede() {
    let mut w = flat_world();
    let t = BlockTable::new();
    w.set_block(0, 64, 3, 44 << 4);
    w.set_block(3, 64, 0, 1 << 4);
    w.set_block(3, 65, 0, 1 << 4);
    let fwd = Keys { forward: true, ..Default::default() };
    let mut p = on_floor(0.5, 0.5);
    let mut top: f64 = 0.0;
    for _ in 0..40 {
        p.tick(&w, &t, &fwd);
        top = top.max(p.pos.y);
    }
    assert!(p.pos.z > 4.0 && top == 64.5, "subiu na laje: {:?}, topo {top}", p.pos);

    let mut p = on_floor(0.5, 0.5);
    p.yaw = -90.0;
    for _ in 0..40 {
        p.tick(&w, &t, &fwd);
    }
    assert!((p.pos.x - (3.0 - HALF_WIDTH)).abs() < 1e-9 && p.collided_h, "parou na parede: {:?}", p.pos);
}

#[test]
fn agachado_nao_cai_da_beirada() {
    let mut w = flat_world();
    let t = BlockTable::new();
    // Buraco de 2 blocos na frente.
    for z in 2..4 {
        for x in -2..3 {
            w.set_block(x, 63, z, 0);
        }
    }
    let mut p = on_floor(0.5, 0.5);
    for _ in 0..60 {
        p.tick(&w, &t, &Keys { forward: true, sneak: true, ..Default::default() });
    }
    assert!(p.pos.y == 64.0 && p.pos.z < 2.0 + HALF_WIDTH, "{:?}", p.pos);
}

#[test]
fn gelo_e_areia_das_almas() {
    let mut w = flat_world();
    let t = BlockTable::new();
    for z in -2..30 {
        w.set_block(0, 63, z, 79 << 4);
    }
    let fwd = Keys { forward: true, ..Default::default() };
    let mut ice = on_floor(0.5, 0.5);
    let mut stone = on_floor(5.5, 0.5);
    for _ in 0..30 {
        ice.tick(&w, &t, &fwd);
        stone.tick(&w, &t, &fwd);
    }
    // No gelo (0,98) a aceleração é menor, mas soltando a tecla ele desliza muito mais.
    let (zi, zs) = (ice.pos.z, stone.pos.z);
    for _ in 0..20 {
        ice.tick(&w, &t, &Keys::default());
        stone.tick(&w, &t, &Keys::default());
    }
    assert!(ice.pos.z - zi > 3.0 * (stone.pos.z - zs), "deslize: {} x {}", ice.pos.z - zi, stone.pos.z - zs);

    let mut w = flat_world();
    for z in -2..30 {
        w.set_block(0, 63, z, 88 << 4);
    }
    let mut sand = on_floor(0.5, 0.5);
    sand.set_position(DVec3::new(0.5, 63.875, 0.5));
    let mut stone = on_floor(5.5, 0.5);
    for _ in 0..30 {
        sand.tick(&w, &t, &fwd);
        stone.tick(&w, &t, &fwd);
    }
    assert!(sand.pos.z < stone.pos.z * 0.6, "alma mais lenta: {} x {}", sand.pos.z, stone.pos.z);
}

#[test]
fn agua_puxa_para_baixo_e_espaco_sobe() {
    let mut w = flat_world();
    let t = BlockTable::new();
    for y in 64..70 {
        for x in -3..4 {
            for z in -3..4 {
                w.set_block(x, y, z, 9 << 4);
            }
        }
    }
    let mut p = in_air(67.0);
    for _ in 0..10 {
        p.tick(&w, &t, &Keys::default());
    }
    assert!(p.in_water && p.vel.y < 0.0);
    let y = p.pos.y;
    for _ in 0..20 {
        p.tick(&w, &t, &Keys { jump: true, ..Default::default() });
    }
    assert!(p.pos.y > y, "nadou para cima: {} -> {}", y, p.pos.y);
}

#[test]
fn escada_sobe_ao_encostar() {
    let mut w = flat_world();
    let t = BlockTable::new();
    for y in 64..70 {
        w.set_block(0, y, 1, 65 << 4 | 2);
        w.set_block(0, y, 2, 1 << 4);
    }
    let mut p = on_floor(0.5, 1.5);
    for _ in 0..20 {
        p.tick(&w, &t, &Keys { forward: true, ..Default::default() });
    }
    assert!(p.pos.y > 65.0, "subiu: {:?}", p.pos);
}

#[test]
fn fov_de_corrida_e_voo() {
    let mut p = Player::default();
    assert_eq!(p.fov_modifier(), 1.0);
    p.set_sprinting(true);
    // (0,13/0,1 + 1)/2 = 1,15.
    assert!((p.fov_modifier() - 1.15).abs() < 1e-6);
    p.flying = true;
    assert!((p.fov_modifier() - 1.1 * 1.15).abs() < 1e-6);
}

/// Montado: o Shift vai no C0C (é assim que o servidor sabe que é para descer/desmontar)
/// e o C0B de agachar não sai; a posição segue o assento.
#[test]
fn montado_manda_c0c_com_shift() {
    let w = flat_world();
    let t = BlockTable::new();
    let mut p = on_floor(0.0, 0.0);
    p.riding = Some(7);
    p.mount = Some(DVec3::new(3.0, 70.0, 3.0));
    let out = p.tick(&w, &t, &Keys { sneak: true, forward: true, ..Default::default() });
    assert_eq!(out.movement, Some(MovePacket::Look));
    assert!(out.actions.is_empty());
    // moveForward depois do *0.98, com o 0.3 do agachar.
    assert_eq!(out.steer, Some((0.0, (1.0f64 * 0.3) as f32 * 0.98, false, true)));
    assert_eq!(p.pos, DVec3::new(3.0, 70.0 - 0.35, 3.0));
    // Desmontou: o próximo tick a pé manda o C0B de agachar.
    p.riding = None;
    let out = p.tick(&w, &t, &Keys { sneak: true, ..Default::default() });
    assert_eq!(out.actions, vec![0]);
}

/// Golpe correndo no meio da corrida (o `attackTargetEntityWithCurrentItem` do cliente contra um jogador, com
/// `i > 0` pela corrida): freia e desliga a corrida. Roda no `runTick`, antes do movimento do tick.
fn golpe(p: &mut Player) {
    if p.sprinting {
        p.freio_do_golpe();
    }
}

/// Corre segurando a tecla de corrida até o servidor saber (C0B de começar já mandado).
fn correndo_com_a_tecla(w: &World, t: &BlockTable, keys: &Keys) -> Player {
    let mut p = on_floor(0.0, 0.0);
    let out = p.tick(w, t, keys);
    assert!(p.sprinting && out.actions.contains(&3), "começou a correr e mandou o C0B: {:?}", out.actions);
    for _ in 0..5 {
        p.tick(w, t, keys);
    }
    p
}

#[test]
fn golpe_com_tecla_de_corrida_segurada_religa_sem_c0b_como_o_java() {
    let (w, t) = (flat_world(), BlockTable::new());
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    let mut p = correndo_com_a_tecla(&w, &t, &keys);
    golpe(&mut p);
    let out = p.tick(&w, &t, &keys);
    // EntityPlayerSP.onLivingUpdate religa na hora; o onUpdateWalkingPlayer não vê mudança e não manda nada.
    assert!(p.sprinting && out.actions.is_empty(), "{:?}", out.actions);
}

#[test]
fn golpe_sem_a_tecla_de_corrida_para_com_c0b_no_mesmo_tick() {
    let (w, t) = (flat_world(), BlockTable::new());
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    let mut p = correndo_com_a_tecla(&w, &t, &keys);
    let solta = Keys { sprint: false, ..keys };
    golpe(&mut p);
    let out = p.tick(&w, &t, &solta);
    assert!(!p.sprinting && out.actions == vec![4], "{:?}", out.actions);
    // Sem a tecla, a corrida não volta sozinha (o duplo W também não: a frente continua apertada).
    for _ in 0..5 {
        let out = p.tick(&w, &t, &solta);
        assert!(!p.sprinting && out.actions.is_empty());
    }
}

/// A corrida que o servidor conhece: os C0B do cliente e o `setSprinting(false)` que o próprio servidor faz no
/// golpe correndo que pega (`attackTargetEntityWithCurrentItem` roda lá também). É por ela que o anticheat decide
/// se o golpe freia 0,6.
fn servidor_apos(servidor: &mut bool, acoes: &[u8]) {
    for a in acoes {
        match a {
            3 => *servidor = true,
            4 => *servidor = false,
            _ => {}
        }
    }
}

/// O que quebrava (caixa-preta de 06 e 07/12): com o Toggle Sprint fazendo o papel da tecla segurada, a corrida
/// voltava no mesmo tick do golpe, sem C0B. O servidor desliga a corrida dele no golpe que pega; no golpe seguinte o
/// cliente freava 0,6 e o servidor não. Este teste prova a diferença com a tecla segurada (vanilla, igual ao Java).
#[test]
fn tecla_segurada_fica_diferente_do_servidor_depois_do_primeiro_golpe() {
    let (w, t) = (flat_world(), BlockTable::new());
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    let mut p = correndo_com_a_tecla(&w, &t, &keys);
    let mut servidor = true;
    let mut diferentes = 0;
    for tick in 0..20 {
        if tick % 2 == 0 {
            diferentes += (p.sprinting != servidor) as u32;
            if servidor {
                servidor = false;
            }
            golpe(&mut p);
        }
        let out = p.tick(&w, &t, &keys);
        servidor_apos(&mut servidor, &out.actions);
    }
    assert_eq!(diferentes, 9, "todo golpe depois do primeiro freia no cliente sem o servidor saber");
}

/// O Toggle Sprint vale como a tecla de corrida segurada: o golpe desliga a corrida e o `onLivingUpdate` do mesmo
/// tick religa, antes do `onUpdateWalkingPlayer`. Nenhum C0B sai: em todo golpe o cliente corre e o servidor também
/// conta a corrida (foi assim, com a tecla segurada, que 49 minutos de luta no Mush passaram sem puxão de KB).
#[test]
fn toggle_sprint_vale_como_a_tecla_segurada() {
    let (w, t) = (flat_world(), BlockTable::new());
    let mut p = on_floor(0.0, 0.0);
    let (mut golpes, mut pacotes) = (0, 0);
    for tick in 0..40 {
        let keys = Keys { forward: true, sprint: true, jump: tick % 9 == 0, ..Default::default() };
        let bateu = tick % 2 == 1 && tick > 2;
        if bateu {
            assert!(p.sprinting, "tick {tick}: todo golpe é correndo");
            golpes += 1;
            golpe(&mut p);
            assert!(!p.sprinting, "tick {tick}: o golpe desliga a corrida");
        }
        let out = p.tick(&w, &t, &keys);
        if tick > 2 {
            assert!(p.sprinting, "tick {tick}: a corrida religa no mesmo tick");
            pacotes += out.actions.iter().filter(|&&a| a == 3 || a == 4).count();
        }
    }
    assert_eq!(golpes, 19);
    assert_eq!(pacotes, 0, "nenhum C0B de parar ou começar depois que a corrida engata");
}

/// O uso de um item (poção, comida) no cliente 1.8.9 sem Forge: a contagem zera e passa, mas quem termina o uso é
/// o servidor, com o status 9 (`--itemInUseCount == 0 && !isRemote`). Até lá o jogador segue lento e sem correr.
#[test]
fn uso_do_item_so_termina_com_o_status_9() {
    let (w, t) = (flat_world(), BlockTable::new());
    let mut p = on_floor(0.0, 0.0);
    p.item_use = Some(ItemUse { action: UseAction::Drink, max_duration: 32, count: 32 });
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    for tick in 0..40 {
        let out = p.tick(&w, &t, &keys);
        assert!(p.is_using_item(), "tick {tick}: o cliente não termina o uso sozinho");
        assert!(!p.sprinting && !out.actions.contains(&3), "tick {tick}: usando item não corre");
    }
    assert_eq!(p.item_use.unwrap().count, -8);
    assert!(!p.item_finished);
    // O status 9: o uso termina, o jogo é avisado uma vez e a corrida engata no tick seguinte.
    p.finish_item_use();
    assert!(!p.is_using_item() && p.item_finished);
    p.item_finished = false;
    p.finish_item_use();
    assert!(!p.item_finished, "status 9 sem item em uso não termina nada");
    let out = p.tick(&w, &t, &keys);
    assert!(p.sprinting && out.actions.contains(&3));
    // O servidor reescreve o slot da mão sem o status 9 (consumo cancelado): o uso para sem terminar nada.
    p.item_use = Some(ItemUse { action: UseAction::Eat, max_duration: 32, count: -3 });
    p.clear_item_use();
    assert!(!p.is_using_item() && !p.item_finished);
}

/// A poção de Velocidade II. O S20 do fim da poção vem sem o bônus de
/// corrida (o servidor ainda não sabe da corrida) e apaga os modificadores do cliente (`removeAllModifiers`). Como
/// o uso só termina com o status 9, que chega junto desse S20, a corrida começa depois dele e o bônus entra por
/// cima: 0,1 x 1,4 x 1,3 = 0,182. Terminando o uso sozinho (Forge), a corrida vinha antes do S20 e o jogador
/// ficava em 0,14 correndo; depois do primeiro golpe o cliente voltava a 0,182 e o servidor seguia simulando 0,14.
#[test]
fn corrida_depois_da_pocao_de_velocidade_leva_o_bonus() {
    let (w, t) = (flat_world(), BlockTable::new());
    let mut p = on_floor(0.0, 0.0);
    p.item_use = Some(ItemUse { action: UseAction::Drink, max_duration: 32, count: 32 });
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    // 33 ticks: no 33º a contagem já zerou e o status 9 ainda não chegou.
    for _ in 0..33 {
        p.tick(&w, &t, &keys);
    }
    assert!(p.is_using_item() && !p.sprinting);
    // Status 9 e, logo atrás, o S20 com a Velocidade II (operação 2, +0,4) e sem a corrida.
    p.finish_item_use();
    p.speed.base = 0.10000000149011612;
    p.speed.modifiers = vec![(0x91AEAA56_376B_4498_935B_2F7F68070635, 0.4000000059604645, 2)];
    assert!((p.speed.value() - 0.14).abs() < 1e-6);
    p.tick(&w, &t, &keys);
    assert!(p.sprinting);
    assert!((p.speed.value() - 0.182).abs() < 1e-6, "velocidade {}", p.speed.value());
}

/// S12 (KB) chegado antes do tick com um golpe correndo: no Java as `scheduledTasks` do `runGameLoop` aplicam o S12
/// antes do `runTick`, e o golpe do tick multiplica o KB por 0,6 (o C0F do S32 sai antes do C02, então o servidor
/// sabe dessa ordem). Os valores são os S12 reais dos puxões de 27/11 (`kb` na caixa-preta).
#[test]
fn kb_antes_do_golpe_como_o_java() {
    let casos: [(&str, [f64; 2]); 3] = [
        ("112761", [0.57975, -0.5935]),
        ("120003", [0.4935, 0.564625]),
        ("119542", [-0.088625, -0.744625]),
    ];
    let (w, t) = (flat_world(), BlockTable::new());
    for (nome, [kx, kz]) in casos {
        let mut p = in_air(70.0);
        p.set_sprinting(true);
        let (x0, z0) = (p.pos.x, p.pos.z);
        // scheduledTasks: o S12 sobrescreve a velocidade; depois o runTick: golpe e movimento (parado no ar).
        p.vel = DVec3::new(kx, 0.4, kz);
        golpe(&mut p);
        p.tick(&w, &t, &Keys::default());
        assert!((p.pos.x - x0 - kx * 0.6).abs() < 1e-9, "{nome}: x anda {} e o Java anda {}", p.pos.x - x0, kx * 0.6);
        assert!((p.pos.z - z0 - kz * 0.6).abs() < 1e-9, "{nome}: z anda {} e o Java anda {}", p.pos.z - z0, kz * 0.6);
    }
}

#[test]
fn golpe_parado_nao_freia() {
    // Sem corrida (e sem repulsão na espada) o golpe não mexe no próprio movimento.
    let (w, t) = (flat_world(), BlockTable::new());
    let mut p = in_air(70.0);
    p.vel = DVec3::new(0.5, 0.0, 0.5);
    golpe(&mut p);
    let x0 = p.pos.x;
    p.tick(&w, &t, &Keys::default());
    assert!((p.pos.x - x0 - 0.5).abs() < 1e-9);
}

/// Cama em (1, 64, 1) com a cabeceira para o lado `f` (o pé um bloco atrás), no chão do `flat_world`.
fn bed_world(f: crate::cama::Facing) -> World {
    let mut w = flat_world();
    let (dx, dz) = f.offset();
    w.set_block(1, 64, 1, crate::cama::BED << 4 | f.meta() | 8);
    w.set_block(1 - dx, 64, 1 - dz, crate::cama::BED << 4 | f.meta());
    w
}

#[test]
fn s0a_proprio_deita_na_cama_e_nao_anda() {
    use crate::cama::Facing;
    let t = BlockTable::new();
    let w = bed_world(Facing::South);
    let mut p = on_floor(1.5, 3.5);
    p.try_sleep(&w, (1, 64, 1));
    // trySleep: cabeceira ao sul (0,9 no z), 0,6875 acima do bloco, renderOffset de 1,8 para o lado da cabeceira.
    assert_eq!(p.pos, DVec3::new(1.5, 64.6875, 1.9f32 as f64));
    assert_eq!(p.sleep.offset, [0.0, -1.8]);
    assert_eq!(p.size(), (0.2f32 as f64, 0.2f32 as f64));
    assert!((p.bb.max.x - p.bb.min.x - 0.2).abs() < 1e-6 && (p.bb.max.y - p.bb.min.y - 0.2).abs() < 1e-6);
    assert_eq!(p.eye_height(), 0.2f32 as f64);
    assert_eq!(p.vel, DVec3::ZERO);
    // isMovementBlocked: andar, pular e agachar não fazem nada (a gravidade continua e assenta na cama).
    let keys = Keys { forward: true, left: true, jump: true, sneak: true, ..Default::default() };
    for _ in 0..20 {
        p.tick(&w, &t, &keys);
    }
    assert_eq!((p.pos.x, p.pos.z), (1.5, 1.9f32 as f64));
    assert!(p.pos.y <= 64.6875 && p.pos.y >= 64.5, "{}", p.pos.y);
    assert!(!p.sneaking && !p.is_sneaking());
    assert_eq!(p.eye_height(), 0.2f32 as f64);
}

#[test]
fn s0a_proprio_sem_cama_e_acordar() {
    use crate::cama::Facing;
    let t = BlockTable::new();
    // Sem cama (Mush): o centro do bloco, sem renderOffset novo.
    let w = flat_world();
    let mut p = on_floor(0.5, 0.5);
    p.try_sleep(&w, (3, 64, 3));
    assert_eq!(p.pos, DVec3::new(3.5, 64.6875, 3.5));
    assert_eq!(p.sleep.offset, [0.0, 0.0]);
    // Animação 2 sem cama: só a caixa volta a 0,6 x 1,8 a partir do canto; o pé fica onde estava.
    p.wake_up(&w, &t);
    assert!(!p.sleep.sleeping);
    assert_eq!(p.pos, DVec3::new(3.5, 64.6875, 3.5));
    assert!((p.bb.max.x - p.bb.min.x - 0.6).abs() < 1e-6 && (p.bb.max.y - p.bb.min.y - 1.8).abs() < 1e-6);
    assert_eq!(p.eye_height(), EYE_HEIGHT as f64);
    // Com cama: de pé no lugar livre ao lado (getSafeExitLocation), 0,1 acima do chão.
    let w = bed_world(Facing::South);
    p.try_sleep(&w, (1, 64, 1));
    p.wake_up(&w, &t);
    assert!(!p.sleep.sleeping && p.size() == (0.6f32 as f64, 1.8f32 as f64));
    assert_eq!(p.pos.y, (64.0f32 + 0.1) as f64);
    assert!((p.bb.min.x - (p.pos.x - 0.3)).abs() < 1e-6, "caixa centrada: {:?}", p.bb);
    // De pé, anda de novo.
    let x0 = p.pos.x;
    for _ in 0..5 {
        p.tick(&w, &t, &Keys { left: true, ..Default::default() });
    }
    assert!(p.pos.x != x0);
}

#[test]
fn acordar_sem_cama_desloca_no_primeiro_movimento_como_o_java() {
    // setSize(0.6F, 1.8F) cresce a caixa a partir do canto mínimo da de 0,2: o centro fica 0,2 adiante em x e z, e o
    // resetPositionToBB do próximo moveEntity leva o pé até lá (o S08 do servidor acerta depois).
    let (w, t) = (flat_world(), BlockTable::new());
    let mut p = on_floor(0.5, 0.5);
    p.try_sleep(&w, (3, 64, 3));
    p.wake_up(&w, &t);
    assert_eq!((p.pos.x, p.pos.z), (3.5, 3.5));
    p.tick(&w, &t, &Keys::default());
    assert!((p.pos.x - 3.7).abs() < 1e-6 && (p.pos.z - 3.7).abs() < 1e-6, "{:?}", p.pos);
}

#[test]
fn animacao_2_acordado_nao_mexe_e_esquece_a_cama() {
    use crate::cama::Facing;
    let t = BlockTable::new();
    let w = bed_world(Facing::South);
    let mut p = on_floor(1.5, 3.5);
    p.try_sleep(&w, (1, 64, 1));
    p.wake_up(&w, &t);
    assert_eq!(p.sleep.bed, None);
    // Anda e recebe outra animação 2: fica onde está (no Java voltaria para o lado da cama).
    p.set_position(DVec3::new(0.5, 64.0, 4.5));
    p.wake_up(&w, &t);
    assert_eq!(p.pos, DVec3::new(0.5, 64.0, 4.5));
    assert!(!p.sleep.sleeping && p.size() == (0.6f32 as f64, 1.8f32 as f64));
}
