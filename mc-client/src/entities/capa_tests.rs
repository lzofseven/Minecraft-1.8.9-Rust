//! Capa igual ao Java 1.8.9: a física real do jogador (já igual ao Java bit a bit), o `chase` do `EntityPlayer`
//! e o `cape_angles` comparados com as tabelas de `scripts/paridade/Paridade.java capa`, que soma ao movimento do
//! Java o chasingPos, o cameraYaw, o distanceWalkedModified e o `LayerCape.doRenderLayer`.

use super::*;
use crate::physics::{Keys, Player};
use mc_world::blocks::BlockTable;

#[allow(dead_code)]
mod java {
    include!("capa_paridade.rs");
}

/// Diferença máxima aceita, em graus: as contas são as mesmas em f32/f64, sobra só arredondamento.
const TOL: f32 = 1e-4;

/// Jogador parado ali há tempo (o chasingPos assentado), como o `settled` do gerador.
fn settled(pos: DVec3, on_ground: bool) -> Player {
    let mut p = Player::default();
    p.set_position(pos);
    p.prev = pos;
    p.chasing = pos;
    p.prev_chasing = pos;
    p.on_ground = on_ground;
    p.vel.y = if on_ground { (0.0 - 0.08) * 0.9800000190734863 } else { 0.0 };
    p
}

fn flying(y: f64) -> Player {
    let mut p = settled(DVec3::new(0.0, y, 0.0), false);
    p.flying = true;
    p.allow_flying = true;
    p
}

/// Roda os ticks e compara os giros da capa no tempo parcial da tabela; `tp`: o S08 no tick dado.
fn check(name: &str, mut p: Player, keys: Keys, tp: Option<(usize, DVec3)>, expected: &[[f32; 3]]) {
    let w = crate::physics::tests::flat_world();
    let t = BlockTable::new();
    for (i, e) in expected.iter().enumerate() {
        if let Some((_, pos)) = tp.filter(|(at, _)| *at == i) {
            p.teleport(pos, p.yaw, p.pitch);
        }
        p.tick(&w, &t, &keys);
        let got = cape_angles(&Cape::of(&p, java::PT));
        for k in 0..3 {
            assert!((got[k] - e[k]).abs() <= TOL, "{name}: tick {i}, giro {k}: {got:?} x Java {e:?}");
        }
    }
}

fn ground() -> Player {
    settled(DVec3::new(0.0, 64.0, 0.0), true)
}

#[test]
fn parado_e_agachado_iguais_ao_java() {
    check("parado", ground(), Keys::default(), None, &java::PARADO);
    check("agachado", ground(), Keys { sneak: true, ..Default::default() }, None, &java::AGACHADO);
    check("agachado andando", ground(), Keys { sneak: true, forward: true, ..Default::default() }, None, &java::AGACHADO_ANDANDO);
    // Em pé a capa pende 6 graus; agachado soma 25 (LayerCape).
    assert_eq!(java::PARADO[19], [6.0, -0.0, 0.0]);
    assert_eq!(java::AGACHADO[19][0], 31.0);
}

#[test]
fn andando_e_correndo_iguais_ao_java() {
    check("andar", ground(), Keys { forward: true, ..Default::default() }, None, &java::ANDAR);
    check("correr", ground(), Keys { forward: true, sprint: true, ..Default::default() }, None, &java::CORRER);
}

#[test]
fn voando_igual_ao_java() {
    let keys = Keys { forward: true, sprint: true, ..Default::default() };
    check("voar correndo", flying(70.0), keys, None, &java::VOAR_CORRENDO);
    check("voo subir", flying(70.0), Keys { jump: true, ..Default::default() }, None, &java::VOO_SUBIR);
    check("voo descer", flying(70.0), Keys { sneak: true, ..Default::default() }, None, &java::VOO_DESCER);
    // O 1.8.9 só limita o atraso vertical (-6 a 32): voando rápido para a frente a capa passa da horizontal.
    assert!(java::VOAR_CORRENDO[39][0] > 150.0);
    // Subindo, o atraso vertical fica no -6: a capa cai reta (6 - 6).
    assert_eq!(java::VOO_SUBIR[19][0], 0.0);
}

#[test]
fn caindo_teleporte_e_jogador_novo_iguais_ao_java() {
    check("cair", settled(DVec3::new(0.0, 84.0, 0.0), false), Keys::default(), None, &java::CAIR);
    check("teleporte", ground(), Keys::default(), Some((4, DVec3::new(30.0, 64.0, 4.0))), &java::TELEPORTE);
    // Jogador novo (S07/S0C): o chasingPos começa em 0.
    let mut novo = Player::default();
    novo.set_position(DVec3::new(40.0, 64.0, 70.0));
    novo.prev = novo.pos;
    novo.on_ground = true;
    novo.vel.y = (0.0 - 0.08) * 0.9800000190734863;
    check("novo", novo, Keys::default(), None, &java::NOVO);
}

/// `EntityPlayerSP.onUpdate` só roda (e o chasingPos só anda) com a coluna carregada.
#[test]
fn chasing_parado_com_a_coluna_descarregada() {
    let w = crate::physics::tests::flat_world();
    let mut p = Player::default();
    p.set_position(DVec3::new(1000.0, 64.0, 1000.0));
    p.tick(&w, &BlockTable::new(), &Keys::default());
    assert_eq!((p.chasing, p.prev_chasing), (DVec3::ZERO, DVec3::ZERO));
}

/// Os outros jogadores nascem com o chasingPos em 0 (EntityOtherPlayerMP) e pulam para a posição no primeiro tick.
#[test]
fn outro_jogador_nasce_com_chasing_zerado() {
    let e = Entity::new(7, Kind::Player { uuid: Uuid(1), name: String::new(), skin: None }, [40 * 32, 64 * 32, 70 * 32], 0.0, 0.0);
    assert_eq!((e.chasing, e.prev_chasing), (DVec3::ZERO, DVec3::ZERO));
}

/// A capa sai inteira (6 faces) e o giro de agachar aparece na geometria: a ponta de baixo vai para trás.
#[test]
fn geometria_da_capa() {
    let quads = |sneak: bool| {
        let mut geo = Geometry::default();
        let c = Cape { chase: DVec3::ZERO, body: 0.0, camera_yaw: 0.0, walked: 0.0, sneak };
        emit_cape(&mut geo, &Mat4::IDENTITY, &c, FULL_LIGHT, [1.0; 3], crate::models::WORLD_LIGHTS);
        geo
    };
    let (em_pe, agachado) = (quads(false), quads(true));
    assert_eq!(em_pe.vertices.len(), agachado.vertices.len());
    assert_eq!(cape_part().quad_count(), 6);
    let max_z = |g: &Geometry| g.vertices.iter().map(|v| v.pos[2]).fold(f32::MIN, f32::max);
    assert!(max_z(&agachado) > max_z(&em_pe) + 0.2, "{} x {}", max_z(&agachado), max_z(&em_pe));
}
