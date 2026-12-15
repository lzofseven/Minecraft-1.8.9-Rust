use super::*;
use crate::aura::tests::{alocacoes, cena_ctx, Cena, CENAS, NO_AR, SALTO};
use mc_render::ParticleBatch;

const CORES_TODAS: [Cor; 3] = [Cor::DoEstilo, Cor::Fixa([0.2, 0.9, 0.4]), Cor::ArcoIris];
/// Câmera longe (nada encolhe por estar perto dela).
const LONGE: DVec3 = DVec3::new(0.5, 200.0, 0.5);

fn ligada(estilo: Estilo, intensidade: u8) -> TrilhaCfg {
    TrilhaCfg { ligada: true, estilo, intensidade, ..TrilhaCfg::default() }
}

fn vista(parcial: f64) -> Vista {
    Vista { parcial, olho: LONGE }
}

/// Roda os ticks `0..ate` de um contexto e olha o quadro (com `parcial`) depois de cada tick.
fn rodar(cfg: &TrilhaCfg, ate: u64, mut cx: impl FnMut(u64) -> Contexto, parcial: f64, mut olhar: impl FnMut(u64, &Trilha, &Saida)) -> Trilha {
    let mut tr = Trilha::default();
    let mut s = Saida::default();
    for t in 0..ate {
        tr.tick(cfg, &cx(t));
        tr.figura(cfg, &vista(parcial), &mut s);
        olhar(t, &tr, &s);
    }
    tr
}

fn todas() -> impl Iterator<Item = TrilhaCfg> {
    TODOS.into_iter().flat_map(|e| (0..3u8).flat_map(move |i| CORES_TODAS.into_iter().map(move |cor| TrilhaCfg { cor, ..ligada(e, i) })))
}

#[test]
fn desligada_nao_desenha_nada() {
    for cena in CENAS {
        rodar(&TrilhaCfg::default(), 100, |t| cena_ctx(cena, t), 0.5, |t, tr, s| {
            assert_eq!((s.len(), tr.vivas()), (0, 0), "{cena:?} tick {t}");
        });
    }
    assert!(!TrilhaCfg::from(&LzConfig::parse("")).ligada);
    assert!(!TrilhaCfg::from(&LzConfig::parse("mod_aura {\n B:enabled=true\n}\n")).ligada);
}

/// Parado (e agachado parado) não sai nada; andando, corre o rastro; parando de novo, ele some com o tempo.
#[test]
fn parado_nao_deixa_rastro_e_o_rastro_some() {
    for cfg in todas() {
        for cena in [Cena::Parado, Cena::Agachado] {
            rodar(&cfg, 120, |t| cena_ctx(cena, t), 0.5, |t, tr, _| assert_eq!(tr.vivas(), 0, "{cfg:?} {cena:?} tick {t}"));
        }
        // Anda 60 ticks e para no lugar.
        let cx = |t: u64| {
            let c = cena_ctx(Cena::Andando, t.min(60));
            if t > 60 {
                Contexto { tick: t, mov: DVec3::ZERO, ..c }
            } else {
                c
            }
        };
        let mut pico = 0;
        rodar(&cfg, 400, cx, 0.5, |t, tr, s| {
            pico = pico.max(s.len());
            if t > 62 + 120 {
                assert_eq!(tr.vivas(), 0, "{cfg:?}: rastro não sumiu no tick {t}");
            }
        });
        assert!(pico > 0, "{cfg:?}: andando não deixou rastro");
    }
}

/// O rastro nasce atrás: cada partícula sai num ponto por onde os pés desenhados já passaram (no quadro do tick em
/// que ela nasce, o jogador está entre o tick anterior e o atual), andando e correndo para +Z. As pegadas têm os
/// dedos 0,1 adiante do meio do pé e as estrelas e pétalas espalham de lado.
#[test]
fn rastro_nasce_atras_dos_pes() {
    for cfg in todas() {
        for cena in [Cena::Andando, Cena::Correndo] {
            rodar(&cfg, 90, |t| cena_ctx(cena, t), 0.0, |t, tr, _| {
                let c = cena_ctx(cena, t);
                let pes_desenhados = c.pes.z - c.mov.z;
                for g in tr.gotas.iter().filter(|g| g.viva() && g.idade == 0) {
                    assert!(g.pos.z <= pes_desenhados + 0.11, "{cfg:?} {cena:?} tick {t}: {:?} à frente dos pés {pes_desenhados}", g.pos);
                }
            });
        }
    }
}

/// Teleporte (salto de posição sem o movimento correspondente, ou um tick longo demais): nada entre o lugar antigo
/// e o novo; o rastro volta a sair a partir do lugar novo.
#[test]
fn teleporte_nao_liga_o_rastro() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        // Anda em +Z até o tick 40, é teleportado 30 blocos adiante e continua andando.
        let cx = |t: u64| {
            let c = cena_ctx(Cena::Correndo, t);
            if t >= 40 {
                Contexto { pes: c.pes + DVec3::new(0.0, 0.0, 30.0), ..c }
            } else {
                c
            }
        };
        let z_antes = cena_ctx(Cena::Correndo, 39).pes.z;
        let z_depois = cena_ctx(Cena::Correndo, 40).pes.z + 30.0;
        let mut depois = 0;
        rodar(&cfg, 90, cx, 0.5, |_, tr, _| {
            for g in tr.gotas.iter().filter(|g| g.viva()) {
                assert!(g.pos.z < z_antes + 1.0 || g.pos.z > z_depois - 1.0, "{e:?}: partícula no meio do teleporte {:?}", g.pos);
                depois += (g.pos.z > z_depois - 1.0) as usize;
            }
        });
        assert!(depois > 0, "{e:?}: o rastro não voltou depois do teleporte");
        // Um tick pulado (a trilha não viu o tick do meio) também corta.
        let cfg = ligada(e, 1);
        let mut tr = Trilha::default();
        tr.tick(&cfg, &cena_ctx(Cena::Correndo, 10));
        tr.tick(&cfg, &cena_ctx(Cena::Correndo, 12));
        assert!(tr.pendente.is_none(), "{e:?}: ligou dois ticks não seguidos");
    }
}

/// Invisível ou espectador: o rastro some na hora e não volta enquanto durar.
#[test]
fn invisivel_ou_espectador_some() {
    for cfg in todas() {
        let cx = |t: u64| Contexto { oculto: (50..80).contains(&t), ..cena_ctx(Cena::Correndo, t) };
        rodar(&cfg, 100, cx, 0.5, |t, tr, s| {
            if (50..80).contains(&t) {
                assert_eq!((s.len(), tr.vivas()), (0, 0), "{cfg:?} tick {t}");
            }
            if t > 85 {
                assert!(tr.vivas() > 0, "{cfg:?}: voltou sem rastro no tick {t}");
            }
        });
    }
}

/// O teto: em todas as cenas, a qualquer velocidade (até 1 bloco por tick), nunca mais de `MAX_GOTAS` no quadro.
#[test]
fn teto_de_particulas() {
    for cfg in todas() {
        for cena in CENAS {
            rodar(&cfg, 200, |t| cena_ctx(cena, t), 0.5, |_, tr, s| assert!(s.len() <= MAX_GOTAS && tr.vivas() <= MAX_GOTAS));
        }
        let rapido = |t: u64| Contexto { pes: DVec3::new(0.5, 64.0, t as f64), mov: DVec3::new(0.0, 0.0, 1.0), ..cena_ctx(Cena::Correndo, t) };
        let mut pico = 0;
        rodar(&cfg, 200, rapido, 0.5, |_, tr, s| {
            assert!(s.len() <= MAX_GOTAS);
            pico = pico.max(tr.vivas());
        });
        assert!(pico > 20, "{cfg:?}: {pico}");
    }
}

/// Correndo no Normal, o rastro cabe no teto (nenhuma partícula viva é trocada por uma nova antes da hora).
#[test]
fn correndo_no_normal_cabe_no_teto() {
    for e in TODOS {
        for cena in [Cena::Correndo, Cena::CorrendoPulando] {
            let mut pico = 0;
            rodar(&ligada(e, 1), 300, |t| cena_ctx(cena, t), 0.5, |_, tr, _| pico = pico.max(tr.vivas()));
            assert!(pico < MAX_GOTAS, "{e:?} {cena:?}: {pico}");
        }
    }
}

#[test]
fn geracao_e_deterministica() {
    for cfg in todas() {
        for cena in CENAS {
            let mut a = Vec::new();
            rodar(&cfg, 120, |t| cena_ctx(cena, t), 0.4, |_, _, s| a.extend(s.iter().copied()));
            let mut b = Vec::new();
            rodar(&cfg, 120, |t| cena_ctx(cena, t), 0.4, |_, _, s| b.extend(s.iter().copied()));
            assert_eq!(a, b, "{cfg:?} {cena:?}");
        }
    }
}

/// Cada trilha tem o seu desenho: sprites diferentes, e alturas e durações próprias.
#[test]
fn cada_trilha_e_diferente() {
    let assinatura = |e: Estilo| {
        let mut sprites = [0usize; crate::aura::atlas::TODOS.len()];
        let (mut y, mut n) = (0.0, 0.0);
        rodar(&ligada(e, 1), 120, |t| cena_ctx(Cena::Correndo, t), 0.5, |t, _, s| {
            let pes = cena_ctx(Cena::Correndo, t).pes;
            for b in s.iter() {
                sprites[crate::aura::atlas::TODOS.iter().position(|x| *x == b.sprite).unwrap()] += 1;
                y += b.off.y - pes.y;
                n += 1.0;
            }
        });
        (sprites.map(|c| c > 0), y / n)
    };
    let todas: Vec<_> = TODOS.iter().map(|&e| (e, assinatura(e))).collect();
    for (i, (a, sa)) in todas.iter().enumerate() {
        for (b, sb) in &todas[i + 1..] {
            assert!(sa.0 != sb.0 || (sa.1 - sb.1).abs() > 0.15, "{a:?} e {b:?} iguais: {sa:?}");
        }
    }
    // As notas usam o sprite de nota; as pegadas, a chama; as pétalas, a pétala.
    assert!(assinatura(Estilo::Notas).0[Sprite::Nota as usize]);
    assert!(assinatura(Estilo::Fogo).0[Sprite::Chama as usize]);
    assert!(assinatura(Estilo::Petalas).0[Sprite::Petala as usize]);
}

#[test]
fn cfg_carrega_e_protege_valores() {
    let c = TrilhaCfg::from(&LzConfig::parse("mod_trilha {\n B:enabled=true\n I:trilha=5\n I:intensidade=9\n I:cor=1\n S:corPersonalizada=FF00FF80\n}\n"));
    assert!(c.ligada);
    assert_eq!(c.estilo, Estilo::Notas);
    assert_eq!(c.intensidade, 2);
    assert_eq!(c.cor, Cor::Fixa([0.0, 1.0, 128.0 / 255.0]));
    for v in ["-1", "6", "99", "x"] {
        let c = TrilhaCfg::from(&LzConfig::parse(&format!("mod_trilha {{\n B:enabled=true\n I:trilha={v}\n}}\n")));
        assert_eq!(c.estilo, Estilo::Fogo, "I:trilha={v}");
    }
    // A cor personalizada pinta tudo (o arco-íris e o "do estilo" variam).
    let cfg = TrilhaCfg { cor: Cor::Fixa([0.0, 1.0, 128.0 / 255.0]), ..ligada(Estilo::Estelar, 1) };
    rodar(&cfg, 80, |t| cena_ctx(Cena::Correndo, t), 0.5, |_, _, s| {
        for b in s.iter() {
            let (h, _, _) = crate::aura::hsv(b.cor);
            let (hc, _, _) = crate::aura::hsv([0.0, 1.0, 128.0 / 255.0]);
            assert!((h - hc).abs() < 0.02, "{:?}", b.cor);
        }
    });
    let mut tons = Vec::new();
    rodar(&ligada(Estilo::Estelar, 1), 80, |t| cena_ctx(Cena::Correndo, t), 0.5, |_, _, s| tons.extend(s.iter().map(|b| (b.cor[0] * 10.0) as i32)));
    tons.sort();
    tons.dedup();
    assert!(tons.len() > 4, "o rastro estelar não é arco-íris: {tons:?}");
}

/// A aterrissagem solta o anel no chão em volta dos pés (e parado no chão, antes do salto, nada).
#[test]
fn aterrissagem_solta_anel() {
    for e in TODOS {
        let mut antes = 0;
        let mut no_pouso = 0;
        rodar(&ligada(e, 1), SALTO + NO_AR + 4, |t| cena_ctx(Cena::Aterrissando, t), 0.5, |t, tr, _| {
            if t < SALTO {
                antes += tr.vivas();
            }
            if t == SALTO + NO_AR + 1 {
                no_pouso = tr.vivas();
            }
        });
        assert_eq!(antes, 0, "{e:?}");
        assert!(no_pouso >= 3, "{e:?}: {no_pouso} no pouso");
    }
}

/// Perto da câmera a partícula encolhe e some: com o olho no meio do rastro, nada a menos de `PERTO_SOME`.
#[test]
fn nada_colado_na_camera() {
    for cfg in todas() {
        let mut tr = Trilha::default();
        for t in 0..60 {
            tr.tick(&cfg, &cena_ctx(Cena::Correndo, t));
        }
        let pes = cena_ctx(Cena::Correndo, 50).pes;
        for olho in [pes + DVec3::new(0.0, 0.2, 0.0), pes + DVec3::new(0.0, 0.6, 0.0), pes + DVec3::new(0.0, 1.62, 1.5)] {
            let mut s = Saida::default();
            tr.figura(&cfg, &Vista { parcial: 0.5, olho }, &mut s);
            for b in s.iter() {
                assert!((b.off - olho).length() >= PERTO_SOME, "{cfg:?}: {:?} colado no olho {olho:?}", b.off);
            }
        }
    }
}

/// As pétalas e as faíscas pousam no chão do caminho (nunca afundam nele).
#[test]
fn petalas_e_faiscas_pousam_no_chao() {
    for e in [Estilo::Petalas, Estilo::Eletrica] {
        rodar(&ligada(e, 2), 200, |t| cena_ctx(Cena::Correndo, t), 0.5, |_, tr, _| {
            for g in tr.gotas.iter().filter(|g| g.viva()) {
                assert!(g.pos.y >= 64.0, "{e:?}: {:?} abaixo do chão", g.pos);
            }
        });
    }
    // Uma pétala que pousou fica parada.
    let mut g = Faisca::nova(Sprite::Petala, DVec3::new(0.0, 64.2, 0.0), DVec3::new(0.01, -0.05, 0.0), 80, [0.1, 0.1], [1.0; 3]).grav(0.01).piso(64.02).roda(0.0, 0.1);
    for _ in 0..30 {
        g.avancar(DVec3::ZERO, DVec3::ZERO);
    }
    let parada = g.pos;
    g.avancar(DVec3::ZERO, DVec3::ZERO);
    assert_eq!((g.pos, g.vroda), (parada, 0.0));
    assert!((g.pos.y - 64.02).abs() < 1e-12);
}

/// As pegadas alternam os pés: uma à direita, outra à esquerda do caminho.
#[test]
fn pegadas_alternam_os_pes() {
    let mut tr = Trilha::default();
    let cfg = ligada(Estilo::Fogo, 0);
    for t in 0..40 {
        tr.tick(&cfg, &cena_ctx(Cena::Andando, t));
    }
    let mut chamas: Vec<_> = tr.gotas.iter().filter(|g| g.viva() && g.sprite == Sprite::Chama).map(|g| (g.pos.z, g.pos.x - 0.5)).collect();
    chamas.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lados: Vec<bool> = chamas.chunks(3).map(|c| c.iter().map(|x| x.1).sum::<f64>() > 0.0).collect();
    assert!(lados.len() >= 4, "{chamas:?}");
    assert!(lados.windows(2).all(|w| w[0] != w[1]), "pés não alternam: {lados:?}");
}

#[test]
fn zero_alocacao_por_tick_e_por_quadro() {
    for cfg in todas().filter(|c| c.cor == Cor::DoEstilo) {
        let mut tr = Trilha::default();
        let mut s = Saida::default();
        let mut batch = ParticleBatch::default();
        // Aquece: o lote do quadro ganha a capacidade dele.
        for t in 0..100 {
            tr.tick(&cfg, &cena_ctx(Cena::Correndo, t));
            batch.instances.clear();
            batch.draws.clear();
            tr.desenhar(&cfg, &vista(0.5), 7, &mut batch);
        }
        batch.instances.reserve(MAX_GOTAS * 2);
        batch.draws.reserve(4);
        let n = alocacoes(|| {
            for t in 100..300 {
                tr.tick(&cfg, &cena_ctx(Cena::CorrendoPulando, t));
                tr.figura(&cfg, &vista(0.5), &mut s);
                batch.instances.clear();
                batch.draws.clear();
                tr.desenhar(&cfg, &vista(0.5), 7, &mut batch);
            }
        });
        assert_eq!(n, 0, "{cfg:?}: {n} alocações");
    }
}

/// O trecho de brilho que vai para a GPU: um desenho translúcido com brilho, posições no mundo.
#[test]
fn desenhar_junta_um_trecho_de_brilho() {
    let cfg = ligada(Estilo::Estelar, 1);
    let mut tr = Trilha::default();
    for t in 0..40 {
        tr.tick(&cfg, &cena_ctx(Cena::Correndo, t));
    }
    let mut batch = ParticleBatch::default();
    tr.desenhar(&cfg, &vista(0.5), 9, &mut batch);
    assert_eq!(batch.draws.len(), 1);
    let d = &batch.draws[0];
    assert!(d.glow && d.translucent && d.tex == Tex::Custom(9));
    assert_eq!(d.range.len(), batch.instances.len());
    let pes = cena_ctx(Cena::Correndo, 39).pes;
    for i in &batch.instances {
        assert!((i.pos[0] as f64 - pes.x).abs() < 1.0 && (i.pos[2] as f64) < pes.z + 0.2 && (i.pos[2] as f64) > pes.z - 12.0, "{:?}", i.pos);
    }
}

/// Custo de CPU: tick + quadro + instâncias com a trilha cheia, no Forte. O contrato é < 0,1 ms por quadro.
#[test]
fn custo_da_trilha() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        let mut tr = Trilha::default();
        let mut batch = ParticleBatch::default();
        const TICKS: u64 = 3000;
        for t in 0..200 {
            tr.tick(&cfg, &cena_ctx(Cena::Correndo, t));
        }
        let ini = std::time::Instant::now();
        for t in 200..200 + TICKS {
            tr.tick(&cfg, &cena_ctx(Cena::Correndo, t));
        }
        let por_tick = ini.elapsed().as_secs_f64() * 1e6 / TICKS as f64;
        const QUADROS: u32 = 3000;
        let ini = std::time::Instant::now();
        for q in 0..QUADROS {
            batch.instances.clear();
            batch.draws.clear();
            tr.desenhar(&cfg, &vista(q as f64 / QUADROS as f64), 7, &mut batch);
        }
        let por_quadro = ini.elapsed().as_secs_f64() * 1e6 / QUADROS as f64;
        let medio = por_tick / 6.0 + por_quadro;
        println!("[trilha] {e:?}: {} vivas, {por_tick:.2} µs/tick, {por_quadro:.2} µs/quadro, ~{medio:.2} µs/quadro a 120 FPS", tr.vivas());
        assert!(medio < 100.0, "{e:?}: {medio} µs/quadro");
    }
}
