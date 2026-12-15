//! Testes do motor com cada espécie num mundo plano: o pet chega, segue o dono e nunca produz pose inválida.

use super::*;
use mc_world::blocks::BlockTable;

fn dono_em(x: f64, z: f64) -> Dono {
    Dono { pes: [x, 64.0, z], yaw: 0.0, olho: [x, 65.62, z], olhar: [0.0, 0.0, 1.0], agachado: false, correndo: false, no_chao: true, voando: false }
}

fn ligado(qual: usize) -> PetCfg {
    PetCfg { ligado: true, qual, ..PetCfg::default() }
}

fn sem_jar(_: &str) -> Option<image::RgbaImage> {
    None
}

fn luz(_: DVec3) -> [u8; 4] {
    [255, 0, 255, 0]
}

#[test]
fn todo_pet_tem_modelo_valido() {
    for p in PETS {
        let m = modelo_de(p.id);
        assert!(!m.parts.is_empty(), "{}", p.id);
    }
    assert_eq!(NOMES.len(), PETS.len());
    assert_eq!(DESCRICOES.len(), PETS.len());
}

#[test]
fn cor_do_emote_vira_a_cor_do_jogo_mais_perto() {
    assert_eq!(cor_legada(0xFFFFFF), 'f');
    assert_eq!(cor_legada(0xFF6B8B), 'c');
    assert_eq!(cor_legada(0x9ADFFF), 'b');
    assert_eq!(cor_legada(0xFFE45C), 'e');
    assert_eq!(cor_legada(0x000000), '0');
}

#[test]
fn todo_modelo_embutido_le() {
    for (id, json) in MODELOS {
        Model::parse(json).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
}

/// Cada espécie: chega, fica perto do dono parado, segue quando ele anda e desenha geometria finita o tempo todo.
#[test]
fn cada_pet_chega_segue_e_desenha() {
    let world = crate::test_world::build();
    let table = BlockTable::new();
    let m = Mundo::new(&world, &table);
    for (qual, info) in PETS.iter().enumerate() {
        let mut pets = Pets::default();
        let cfg = ligado(qual);
        let mut sinais = Sinais::default();
        let mut x = 0.5;
        // Um truque pode esconder o pet por um instante (a raposa some e reaparece), nunca por muito tempo.
        let mut sem_geometria = 0;
        for tick in 0..600u64 {
            // Parado 200 ticks, anda 12 blocos, pula e agacha no caminho, para de novo.
            if (200..360).contains(&tick) {
                x += 0.075;
            }
            let mut d = dono_em(x, 0.5);
            d.no_chao = !(250..256).contains(&tick);
            d.agachado = (300..320).contains(&tick);
            sinais.pulo = tick == 250;
            sinais.golpe = tick == 400;
            pets.tick(&cfg, &m, Some(&d), &sinais);
            pets.efeitos(|_, p, v, _| assert!(p.is_finite() && v.is_finite(), "{}: partícula inválida no tick {tick}", info.id));
            if tick == 420 || tick == 440 {
                let olho = DVec3::new(x, 65.62, 0.5);
                let alvo = pets.vivo.as_ref().unwrap().rig.raiz(1.0) + DVec3::new(0.0, 0.3, 0.0);
                assert!(pets.clique(olho, (alvo - olho).normalize(), 50.0, tick == 440), "{}: o clique não acertou", info.id);
                assert!(!pets.clique(olho, -(alvo - olho).normalize(), 50.0, false), "{}: clique de costas acertou", info.id);
            }
            if tick < 5 {
                continue;
            }
            assert!(pets.vivo(), "{}: não chegou até o tick {tick}", info.id);
            // Com o pontilhado do olho do dono: a geometria é a mesma, só o alfa dos vértices muda.
            let pontilhado = PetCfg::default().pontilhado(glam::Vec3::new(x as f32, 65.62, 0.5));
            let d = pets.desenhar(0.5, tick, &luz, &mut sem_jar, pontilhado).unwrap();
            sem_geometria = if d.opaco.is_empty() && d.translucido.is_empty() { sem_geometria + 1 } else { 0 };
            assert!(sem_geometria <= 50, "{}: sem geometria por {sem_geometria} ticks até o tick {tick}", info.id);
            for v in d.opaco.vertices.iter().chain(&d.translucido.vertices) {
                assert!(v.pos.iter().all(|c| c.is_finite()), "{}: vértice inválido no tick {tick}", info.id);
                let longe = (DVec3::new(v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64) - DVec3::new(x, 64.0, 0.5)).length();
                assert!(longe < 30.0, "{}: vértice a {longe} blocos do dono no tick {tick}", info.id);
            }
        }
        // No fim, parado há 240 ticks: o pet está perto do dono (seguiu) e acima do chão.
        let (raiz, _) = pets.sombra(1.0).unwrap_or((pets.vivo.as_ref().unwrap().rig.raiz(1.0), 0.0));
        let dist = (raiz.x - x).hypot(raiz.z - 0.5);
        assert!(dist < 9.0, "{}: ficou a {dist} blocos do dono", info.id);
        assert!(raiz.y > 63.5, "{}: afundou no chão (y = {})", info.id, raiz.y);
    }
}

#[test]
fn desligado_oculto_ou_fora_do_mundo_nao_tem_pet() {
    let world = crate::test_world::build();
    let table = BlockTable::new();
    let m = Mundo::new(&world, &table);
    let d = dono_em(0.5, 0.5);
    let mut pets = Pets::default();
    for _ in 0..10 {
        pets.tick(&ligado(0), &m, Some(&d), &Sinais::default());
    }
    assert!(pets.vivo());
    pets.tick(&ligado(0), &m, Some(&d), &Sinais { oculto: true, ..Default::default() });
    assert!(!pets.vivo());
    for _ in 0..10 {
        pets.tick(&PetCfg::default(), &m, Some(&d), &Sinais::default());
    }
    assert!(!pets.vivo());
    for _ in 0..10 {
        pets.tick(&ligado(0), &m, None, &Sinais::default());
    }
    assert!(!pets.vivo());
}

/// A opção de transparência: perto da câmera é o padrão (inteiro de longe), "Sempre" baixa o teto e "Desligada"
/// não pontilha nada (alfa 255, sem o passe pontilhado).
#[test]
fn transparencia_pontilhada_segue_a_opcao() {
    let olho = glam::Vec3::new(0.5, 65.62, 0.5);
    let longe = olho + glam::Vec3::new(0.0, 0.0, 8.0);
    let cfg = |transparencia| PetCfg { transparencia, ..ligado(0) };
    assert_eq!(PetCfg::default().transparencia, Transparencia::Perto);
    let perto = cfg(Transparencia::Perto).pontilhado(olho).unwrap();
    assert_eq!((perto.cobertura(longe), perto.cobertura(olho)), (255, 0));
    let sempre = cfg(Transparencia::Sempre).pontilhado(olho).unwrap();
    assert!((100..200).contains(&sempre.cobertura(longe)));
    assert_eq!(sempre.cobertura(olho), 0);
    assert!(cfg(Transparencia::Desligada).pontilhado(olho).is_none());
    assert_eq!(TRANSPARENCIAS.len(), 3);
    assert_eq!([0, 1, 2, 9, -1].map(Transparencia::do_indice), [Transparencia::Perto, Transparencia::Sempre, Transparencia::Desligada, Transparencia::Perto, Transparencia::Perto]);
}

#[test]
fn teleporte_do_dono_refaz_o_pet_no_destino() {
    let world = crate::test_world::build();
    let table = BlockTable::new();
    let m = Mundo::new(&world, &table);
    let mut pets = Pets::default();
    for _ in 0..20 {
        pets.tick(&ligado(0), &m, Some(&dono_em(-20.5, 0.5)), &Sinais::default());
    }
    assert!(pets.vivo());
    // O dono some 40 blocos adiante de um tick para o outro.
    let longe = dono_em(20.5, 0.5);
    for _ in 0..30 {
        pets.tick(&ligado(0), &m, Some(&longe), &Sinais::default());
    }
    let r = pets.vivo.as_ref().expect("o pet volta no destino").rig.raiz(1.0);
    assert!((r.x - 20.5).hypot(r.z - 0.5) < 6.0, "pet em {r:?}");
}
