use super::*;
use crate::aura::tests::{alocacoes, cena_ctx, Cena, CENAS, FRENTE, NO_AR, SALTO};
use crate::aura::{frente_do_yaw, Escolha};
use crate::lzcfg::LzConfig;
use crate::particles::{Env, Particles};
use mc_world::blocks::BlockTable;
use mc_world::{Column, World};
use std::collections::VecDeque;

/// Os que giram em volta do corpo (espirais e órbitas).
const EM_VOLTA: [Estilo; 3] = [Estilo::Chama, Estilo::Magico, Estilo::Coracoes];
/// As formas presas ao corpo (redesenhadas em rodízio).
const FORMAS: [Estilo; 4] = [Estilo::AsasFogo, Estilo::AsasAnjo, Estilo::AsasVazio, Estilo::CirculoArcano];
const ASAS: [Estilo; 3] = [Estilo::AsasFogo, Estilo::AsasAnjo, Estilo::AsasVazio];
const CORES_TODAS: [Cor; 3] = [Cor::DoEstilo, Cor::Fixa([0.2, 0.9, 0.4]), Cor::ArcoIris];
/// Meia espessura do tronco do modelo (4 pixels): as asas ficam atrás dela.
const COSTAS: f64 = 0.125;

fn ligada(estilo: Estilo, intensidade: u8) -> AuraCfg {
    AuraCfg { ligada: true, escolha: Escolha::Classica(estilo), intensidade, ..AuraCfg::default() }
}

/// Parado, de frente para +Z, no tick dado.
fn parado(tick: u64) -> Contexto {
    Contexto { tick, ..cena_ctx(Cena::Parado, tick) }
}

/// Roda os ticks `de..ate` (contando do zero) e entrega o lote de cada tick a partir de `de`.
fn rodar(cfg: &AuraCfg, p1: bool, ate: u64, mut cx: impl FnMut(u64) -> Contexto, mut olhar: impl FnMut(u64, &Classica)) -> Classica {
    let mut a = Classica::default();
    for t in 0..ate {
        a.tick(cfg, &cx(t), p1);
        assert!(a.lote().pedidos <= MAX_POR_TICK, "{cfg:?}: {} pedidos", a.lote().pedidos);
        olhar(t, &a);
    }
    a
}

/// Os pontos de um tick com a aura vindo parada desde o tick 0 (o mesmo que a versão de 27/11 desenhava).
fn lote(cfg: &AuraCfg, c: &Contexto, p1: bool) -> Vec<Ponto> {
    let mut a = Classica::default();
    a.tick(cfg, c, p1);
    a.lote().iter().copied().collect()
}

/// Uma volta inteira do rodízio: a forma completa.
fn forma(cfg: &AuraCfg, c: &Contexto) -> Vec<Ponto> {
    let mut a = Classica::default();
    let mut v = Vec::new();
    for t in c.tick..c.tick + CICLO {
        a.tick(cfg, &Contexto { tick: t, ..*c }, false);
        v.extend(a.lote().iter().copied());
    }
    v
}

/// Todas as combinações de estilo, intensidade, cor e perspectiva.
fn combinacoes() -> impl Iterator<Item = (AuraCfg, bool)> {
    TODOS.into_iter().flat_map(|e| (0..3u8).flat_map(move |i| CORES_TODAS.into_iter().flat_map(move |cor| [false, true].into_iter().map(move |p1| (AuraCfg { cor, ..ligada(e, i) }, p1)))))
}

#[test]
fn desligada_oculta_ou_aura_nova_nao_gera_nada() {
    let nova = AuraCfg { ligada: true, escolha: Escolha::Nova(crate::aura::Estilo::Tornado), ..AuraCfg::default() };
    for cena in CENAS {
        rodar(&AuraCfg::default(), false, 80, |t| cena_ctx(cena, t), |t, a| assert_eq!(a.lote().len(), 0, "desligada {cena:?} {t}"));
        rodar(&nova, false, 80, |t| cena_ctx(cena, t), |t, a| assert_eq!(a.lote().len(), 0, "aura nova {cena:?} {t}"));
        for (cfg, p1) in combinacoes() {
            rodar(&cfg, p1, 40, |t| Contexto { oculto: true, ..cena_ctx(cena, t) }, |t, a| assert_eq!(a.lote().len(), 0, "{cfg:?} oculta {cena:?} {t}"));
        }
    }
    assert!(!AuraCfg::from(&LzConfig::parse("")).ligada);
}

/// O brilho das auras novas não desenha nada com uma clássica escolhida.
#[test]
fn classica_escolhida_desliga_o_brilho_das_novas() {
    let cfg = ligada(Estilo::Chama, 2);
    let mut a = crate::aura::Aura::default();
    let mut s = crate::aura::Saida::default();
    for t in 0..60 {
        a.tick(&cfg, &cena_ctx(Cena::Correndo, t));
        a.figura(&cfg, &crate::aura::Vista { parcial: 0.5, primeira_pessoa: false }, &mut s);
        assert_eq!(s.len(), 0);
        assert_eq!(a.vivas(), 0);
    }
}

#[test]
fn geracao_e_deterministica() {
    for (cfg, p1) in combinacoes() {
        for cena in CENAS {
            let mut v1 = Vec::new();
            rodar(&cfg, p1, 90, |t| cena_ctx(cena, t), |_, a| v1.extend(a.lote().iter().copied()));
            let mut v2 = Vec::new();
            rodar(&cfg, p1, 90, |t| cena_ctx(cena, t), |_, a| v2.extend(a.lote().iter().copied()));
            assert!(!v1.is_empty() || p1, "{cfg:?} {cena:?}");
            assert_eq!(v1, v2, "{cfg:?} {cena:?}");
        }
    }
}

/// Parado, o desenho é o da versão de 27/11: a cabeça da espiral no ângulo `t·2π/40·giro` e na altura que sobe e
/// desce em 70 ticks; as asas abertas no tick 0 e fechadas na metade da batida.
#[test]
fn parado_e_o_desenho_de_27_11() {
    for giro in [0.5, 1.0, 1.75] {
        let cfg = AuraCfg { giro, ..ligada(Estilo::Chama, 0) };
        rodar(&cfg, false, 200, parado, |t, a| {
            let p = a.lote().iter().next().unwrap().off;
            let ang = t as f64 * TAU / VOLTA * giro;
            let y = ALTURA_ANEL + (ALTURA_EM_PE - ALTURA_ANEL) * (0.5 - 0.5 * (TAU * t as f64 / SOBE_DESCE).cos());
            let esperado = DVec3::new(RAIO_ESPIRAL * ang.cos(), y, RAIO_ESPIRAL * ang.sin());
            assert!(p.distance(esperado) < 1e-9, "giro {giro} tick {t}: {p:?} != {esperado:?}");
        });
    }
    let batida = |t: u64| {
        let mut l = Lote::default();
        let cfg = ligada(Estilo::AsasFogo, 0);
        let g = Gerador { cfg: &cfg, tick: t, t: t as f64, fase: t as f64, passo: 1.0, altura: ALTURA_EM_PE, p1: false, frente: FRENTE, corpo: FRENTE, teto: 9.0, vagas: MAX_VIVAS, recusadas: 0, lote: &mut l };
        g.batida()
    };
    assert!((batida(0).0 - ABERTA.to_radians()).abs() < 1e-9 && (batida(0).1 - ERGUIDA.to_radians()).abs() < 1e-9);
    let meio = batida(BATIDA as u64 / 2);
    assert!((meio.0 - FECHADA.to_radians()).abs() < 1e-9 && (meio.1 - BAIXADA.to_radians()).abs() < 1e-9);
}

#[test]
fn espirais_giram_em_volta_do_corpo() {
    for e in EM_VOLTA {
        let cfg = ligada(e, 2);
        let mut ang = Vec::new();
        rodar(&cfg, false, 120, parado, |_, a| {
            let p = a.lote().iter().next().unwrap().off;
            ang.push(p.z.atan2(p.x));
        });
        assert!((ang[0] - ang[5]).abs() > 0.1, "{e:?} não gira");
        if e != Estilo::Magico {
            let volta = (VOLTA / cfg.giro) as usize;
            assert!((ang[10] - ang[10 + volta]).abs() < 1e-6, "{e:?}: {} {}", ang[10], ang[10 + volta]);
        }
    }
}

#[test]
fn estilos_usam_particulas_diferentes() {
    let tipos = |e| {
        let mut v = Vec::new();
        rodar(&ligada(e, 2), false, 20, parado, |_, a| v.extend(a.lote().iter().map(|p| p.tipo)));
        v
    };
    assert!(tipos(Estilo::Chama).contains(&Tipo::Chama));
    assert!(tipos(Estilo::Magico).contains(&Tipo::Faisca) && tipos(Estilo::Magico).contains(&Tipo::Runa));
    assert!(tipos(Estilo::Coracoes).contains(&Tipo::Coracao) && tipos(Estilo::Coracoes).contains(&Tipo::Po));
    assert!(tipos(Estilo::AsasFogo).iter().all(|t| *t == Tipo::Chama));
    assert!(tipos(Estilo::AsasAnjo).contains(&Tipo::Po) && tipos(Estilo::AsasAnjo).contains(&Tipo::Faisca));
}

/// O rodízio desenha a forma inteira em `CICLO` ticks: as duas asas com todas as células (e a auréola no anjo).
#[test]
fn rodizio_desenha_a_forma_inteira() {
    let n = |e| forma(&ligada(e, 0), &parado(0)).len();
    assert_eq!(n(Estilo::AsasFogo), PONTOS_ASAS);
    assert_eq!(n(Estilo::AsasVazio), PONTOS_ASAS);
    assert_eq!(n(Estilo::AsasAnjo), PONTOS_ASAS + PONTOS_AUREOLA);
    assert_eq!(n(Estilo::CirculoArcano), PONTOS_FORA + PONTOS_DENTRO + 6 * PONTOS_LADO);
    // As duas asas são espelhadas: metade dos pontos de cada lado do corpo.
    let pts = forma(&ligada(Estilo::AsasVazio, 0), &parado(0));
    let direita = pts.iter().filter(|p| p.off.x < 0.0).count();
    assert_eq!(direita * 2, pts.len());
}

/// Nas formas, nada na frente do corpo nem do rosto, para qualquer direção do corpo. As asas saem das
/// costas (atrás do centro do corpo); o círculo fica no chão; a auréola fica acima da cabeça.
#[test]
fn nada_na_frente_do_corpo_nem_do_rosto() {
    for (cfg, _) in combinacoes().filter(|(c, p1)| !p1 && FORMAS.contains(&c.classica().unwrap())) {
        let e = cfg.classica().unwrap();
        for agachado in [false, true] {
            let altura = if agachado { ALTURA_AGACHADO } else { ALTURA_EM_PE };
            for yaw in (0..360).step_by(15) {
                let corpo = frente_do_yaw(yaw as f32);
                let c = Contexto { agachado, corpo, ..parado(yaw as u64) };
                for p in forma(&cfg, &c) {
                    let adiante = p.off.x * corpo[0] + p.off.z * corpo[1];
                    let no_chao = p.off.y <= ALTURA_ANEL + 1e-9;
                    let acima_da_cabeca = p.off.y >= altura + ACIMA_AUREOLA - 1e-9;
                    if ASAS.contains(&e) && !acima_da_cabeca {
                        assert!(adiante < -COSTAS, "{cfg:?} yaw {yaw}: {:?} não está atrás das costas", p.off);
                    }
                    assert!(no_chao || acima_da_cabeca || adiante < 0.0, "{cfg:?} yaw {yaw}: {:?} na frente do corpo", p.off);
                }
            }
        }
    }
}

/// O teto de partículas vivas, em todas as cenas: cada ponto vive `vida + 1` ticks (simulado por coortes, como o
/// `tick` do EffectRenderer); somando, nunca passa de `MAX_VIVAS`, e a contagem da aura bate com a simulação.
/// Nas intensidades Suave e Normal nada é recusado (a forma e as reações cabem).
#[test]
fn limite_de_particulas_vivas() {
    for (cfg, p1) in combinacoes() {
        for cena in CENAS {
            let mut vivas: VecDeque<Vec<i32>> = VecDeque::new();
            let mut pico = 0;
            let a = rodar(&cfg, p1, 300, |t| cena_ctx(cena, t), |_, a| {
                for p in a.lote().iter() {
                    assert!(p.vida > 0 && p.vida <= VIDA_MAX, "{cfg:?}: vida {}", p.vida);
                    assert!(p.escala > 0.0 && p.off.is_finite() && p.vel.is_finite());
                }
                // Envelhece um tick (o `tick` das partículas roda antes de soltar as novas) e solta as novas.
                for coorte in vivas.iter_mut() {
                    coorte.retain_mut(|idade| {
                        *idade -= 1;
                        *idade >= 0
                    });
                }
                vivas.push_back(a.lote().iter().map(|p| p.vida).collect());
                if vivas.len() > VIDA_MAX as usize + 2 {
                    vivas.pop_front();
                }
                let agora = vivas.iter().map(Vec::len).sum::<usize>();
                assert_eq!(a.vivas(), agora, "{cfg:?} {cena:?}: contagem");
                pico = pico.max(agora);
            });
            assert!(pico <= MAX_VIVAS, "{cfg:?} p1={p1} {cena:?}: pico {pico}");
            if cfg.intensidade < 2 {
                assert_eq!(a.recusadas, 0, "{cfg:?} p1={p1} {cena:?}: {} recusadas (pico {pico})", a.recusadas);
            }
        }
    }
}

#[test]
fn primeira_pessoa_nao_tapa_a_visao() {
    for (cfg, _) in combinacoes() {
        for cena in CENAS {
            let altura = if cena == Cena::Agachado { ALTURA_AGACHADO } else { ALTURA_EM_PE };
            // Olhando para vários lados, com o corpo para outros.
            let cx = |t: u64| Contexto { frente: frente_do_yaw((t * 37 % 360) as f32), corpo: frente_do_yaw((t * 53 % 360) as f32), ..cena_ctx(cena, t) };
            rodar(&cfg, true, 120, cx, |t, a| {
                let frente = cx(t).frente;
                for p in a.lote().iter() {
                    assert!(p.off.y <= altura * FRACAO_1P + 1e-9, "{cfg:?} {cena:?}: y {}", p.off.y);
                    assert!(!na_frente(p.off, frente), "{cfg:?} {cena:?}: {:?} na frente da visão", p.off);
                    assert!(p.vel.y <= SUBIDA_LENTA, "{cfg:?} {cena:?}: sobe {}", p.vel.y);
                }
            });
        }
    }
    // O círculo arcano continua no chão em primeira pessoa (aparece olhando para baixo).
    assert!(!lote(&ligada(Estilo::CirculoArcano, 2), &parado(0), true).is_empty());
}

/// Pontos que ficam no mundo (rastro e anéis do chão) por tick, numa cena.
fn do_chao(cfg: &AuraCfg, cena: Cena, ate: u64) -> Vec<usize> {
    let mut v = Vec::new();
    rodar(cfg, false, ate, |t| cena_ctx(cena, t), |_, a| v.push(a.lote().iter().filter(|p| p.fica).count()));
    v
}

/// Parado e andando, nada fica no chão; correndo, o rastro sai todo tick (depois da suavização) e fica atrás dos pés;
/// o salto e a aterrissagem soltam o anel que abre para fora.
#[test]
fn reacoes_ao_movimento() {
    for e in TODOS {
        for i in 0..3u8 {
            let cfg = ligada(e, i);
            assert!(do_chao(&cfg, Cena::Parado, 100).iter().all(|n| *n == 0), "{e:?} parado");
            assert!(do_chao(&cfg, Cena::Andando, 100).iter().all(|n| *n == 0), "{e:?} andando");
            assert!(do_chao(&cfg, Cena::Correndo, 100)[20..].iter().all(|n| *n == RASTRO_POR_TICK[i as usize]), "{e:?} correndo");
            let pouso = do_chao(&cfg, Cena::Aterrissando, SALTO + NO_AR + 5);
            assert_eq!(pouso[SALTO as usize], PONTOS_SALTO, "{e:?} salto");
            assert_eq!(pouso[(SALTO + NO_AR) as usize], PONTOS_POUSO, "{e:?} aterrissagem");
            assert_eq!(pouso.iter().sum::<usize>(), PONTOS_SALTO + PONTOS_POUSO, "{e:?}: só os dois anéis");
        }
    }
    // O rastro fica atrás dos pés (correndo para +Z) e os anéis abrem para fora.
    let cfg = ligada(Estilo::Chama, 1);
    rodar(&cfg, false, 100, |t| cena_ctx(Cena::Correndo, t), |t, a| {
        for p in a.lote().iter().filter(|p| p.fica) {
            assert!(t >= 3 && p.off.z < 0.0 && p.off.y == ALTURA_ANEL, "tick {t}: {:?}", p.off);
        }
    });
    rodar(&cfg, false, SALTO + 2, |t| cena_ctx(Cena::Aterrissando, t), |t, a| {
        for p in a.lote().iter().filter(|p| p.fica && t == SALTO) {
            let fora = p.off.x * p.vel.x + p.off.z * p.vel.z;
            assert!(fora > 0.0, "{:?} {:?}", p.off, p.vel);
        }
    });
}

/// Andando e correndo a animação acelera, sem saltos de um tick para o outro; parada, fica no giro escolhido.
#[test]
fn andando_e_correndo_a_animacao_acelera() {
    let fase = |cena: Cena| {
        let mut v = Vec::new();
        let mut a = Classica::default();
        for t in 0..80 {
            a.tick(&ligada(Estilo::AsasAnjo, 1), &cena_ctx(cena, t), false);
            v.push(a.fase);
        }
        v
    };
    let (p, an, c) = (fase(Cena::Parado), fase(Cena::Andando), fase(Cena::Correndo));
    let passo = |v: &[f64]| v[79] - v[78];
    assert!((passo(&p) - 1.0).abs() < 1e-9);
    assert!(passo(&an) > 1.2 && passo(&c) > passo(&an) + 0.3, "{} {}", passo(&an), passo(&c));
    for w in c.windows(3) {
        assert!(((w[2] - w[1]) - (w[1] - w[0])).abs() < 0.15, "a aceleração entra suave");
    }
}

#[test]
fn cor_personalizada_pinta_tudo() {
    let cor = [0.0, 1.0, 128.0 / 255.0];
    for e in TODOS {
        let cfg = AuraCfg { cor: Cor::Fixa(cor), ..ligada(e, 2) };
        for cena in [Cena::Parado, Cena::Correndo, Cena::Aterrissando] {
            rodar(&cfg, false, 90, |t| cena_ctx(cena, t), |_, a| {
                for p in a.lote().iter().filter(|p| p.tipo == Tipo::Po || p.tipo == Tipo::Faisca) {
                    assert_eq!(p.rgb, Some(cor), "{e:?} {cena:?}");
                }
            });
        }
    }
    // Do estilo: degradê da raiz para a ponta; arco-íris: tons diferentes.
    for cor in [Cor::DoEstilo, Cor::ArcoIris] {
        let pts = forma(&AuraCfg { cor, ..ligada(Estilo::AsasVazio, 0) }, &parado(0));
        assert!(pts.windows(2).any(|w| w[0].rgb != w[1].rgb), "{cor:?}");
    }
}

#[test]
fn particula_acompanha_o_corpo_menos_a_runa_e_o_chao() {
    let pes = DVec3::new(10.0, 64.0, -3.0);
    let mov = DVec3::new(0.2, 0.0, 0.1);
    let p = Ponto { tipo: Tipo::Po, off: DVec3::new(0.5, 1.0, 0.0), vel: DVec3::new(0.0, 0.01, 0.0), rgb: None, escala: 1.0, vida: 8, fica: false };
    let (id, pos, vel, a) = p.particula(pes, mov);
    assert_eq!((id, pos, vel, a.vel_exata), (30, pes + p.off, p.vel + mov, true));
    let r = Ponto { tipo: Tipo::Runa, ..p };
    let (id, _, vel, a) = r.particula(pes, mov);
    assert_eq!((id, vel, a.vel_exata), (25, r.vel, false));
    let c = Ponto { fica: true, ..p };
    let (_, _, vel, a) = c.particula(pes, mov);
    assert_eq!((vel, a.vel_exata), (c.vel, true));
}

/// Ticks pulados (pausa, troca de mundo): a contagem das vivas não fica presa nas que já morreram.
#[test]
fn ticks_pulados_nao_prendem_a_contagem() {
    let cfg = ligada(Estilo::Chama, 2);
    let mut a = Classica::default();
    for t in 0..50 {
        a.tick(&cfg, &parado(t), false);
    }
    assert!(a.vivas() > 50);
    a.tick(&cfg, &parado(500), false);
    assert_eq!(a.vivas(), a.lote().len(), "só as deste tick");
    // O mesmo tick duas vezes não solta nada de novo.
    let antes = a.vivas();
    a.tick(&cfg, &parado(500), false);
    assert_eq!((a.lote().len(), a.vivas()), (0, antes));
}

#[test]
fn zero_alocacao_por_tick() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        let mut a = Classica::default();
        let n = alocacoes(|| {
            for cena in CENAS {
                for t in 0..120 {
                    a.tick(&cfg, &cena_ctx(cena, t + 1000 * cena as u64), false);
                }
            }
        });
        assert_eq!(n, 0, "{e:?}: {n} alocações");
    }
}

fn mundo() -> World {
    let mut w = World::new(true);
    for cx in -2..2 {
        for cz in -2..2 {
            w.columns.insert((cx, cz), Column::default());
        }
    }
    w
}

/// Um tick do jogo: o EffectRenderer anda e a aura solta o lote, como no `Game::tick_particles`.
fn tick_real(parts: &mut Particles, env: &Env, cfg: &AuraCfg, a: &mut Classica, c: &Contexto, p1: bool) {
    parts.tick(env);
    a.tick(cfg, c, p1);
    for p in a.lote().iter() {
        let (id, pos, vel, aj) = p.particula(c.pes, c.mov);
        parts.spawn_tuned(env, id, pos, vel, &aj);
    }
}

/// Com o sistema de partículas de verdade (vida, morte e fábricas do Java): o teto vale em todas as cenas, a
/// contagem da aura nunca fica abaixo das vivas de verdade, e toda forma em terceira pessoa aparece inteira.
#[test]
fn limite_com_o_sistema_de_particulas() {
    let w = mundo();
    let t = BlockTable::new();
    let none = |_: i32| None;
    for (cfg, p1) in combinacoes().filter(|(c, _)| c.cor == Cor::DoEstilo) {
        for cena in CENAS {
            let mut parts = Particles::new(7);
            let mut a = Classica::default();
            let (mut pico, mut minimo) = (0, usize::MAX);
            for tick in 0..160u64 {
                let c = cena_ctx(cena, tick);
                // A cena anda em +Z a partir de z = 0,5: o mundo de teste só cobre as colunas perto da origem.
                let c = Contexto { pes: DVec3::new(c.pes.x, 70.0 + c.pes.y - 64.0, c.pes.z.min(30.0)), ..c };
                let env = Env { world: &w, table: &t, player: (c.pes, c.mov), entity: &none };
                tick_real(&mut parts, &env, &cfg, &mut a, &c, p1);
                pico = pico.max(parts.count());
                assert!(a.vivas() >= parts.count(), "{cfg:?} {cena:?}: contagem {} < {}", a.vivas(), parts.count());
                if tick >= CICLO * 2 {
                    minimo = minimo.min(parts.count());
                }
            }
            let e = cfg.classica().unwrap();
            assert!(pico <= MAX_VIVAS, "{cfg:?} p1={p1} {cena:?}: {pico}");
            if EM_VOLTA.contains(&e) {
                assert!(pico >= 40, "{cfg:?} p1={p1} {cena:?}: só {pico}");
            } else if !p1 {
                assert!(minimo >= PONTOS_ASAS.min(PONTOS_FORA + PONTOS_DENTRO + 6 * PONTOS_LADO), "{cfg:?} {cena:?}: forma falhando ({minimo})");
            }
        }
    }
}

/// Custo de CPU por tick (gerar + soltar + o tick das partículas dela) e da montagem do quadro, correndo no Forte.
/// Imprime os números; o limite aqui é o do contrato (0,1 ms por quadro a 120 FPS).
#[test]
fn custo_da_aura_classica() {
    let w = mundo();
    let t = BlockTable::new();
    let none = |_: i32| None;
    for estilo in TODOS {
        let cfg = ligada(estilo, 2);
        let mut parts = Particles::new(3);
        let mut a = Classica::default();
        const AQUECE: u64 = 100;
        const TICKS: u64 = 3000;
        let cx = |tick: u64| {
            let c = cena_ctx(Cena::Correndo, tick % 100);
            Contexto { tick, pes: DVec3::new(0.5, 70.0, 0.5), ..c }
        };
        let env = Env { world: &w, table: &t, player: (DVec3::new(0.5, 70.0, 0.5), DVec3::ZERO), entity: &none };
        for tick in 0..AQUECE {
            tick_real(&mut parts, &env, &cfg, &mut a, &cx(tick), false);
        }
        let ini = std::time::Instant::now();
        for tick in AQUECE..AQUECE + TICKS {
            tick_real(&mut parts, &env, &cfg, &mut a, &cx(tick), false);
        }
        let por_tick = ini.elapsed().as_secs_f64() * 1e6 / TICKS as f64;
        let cam = mc_render::Camera { eye: glam::Vec3::new(0.5, 72.0, -3.0), yaw: 0.0, pitch: 20.0, fov_deg: 70.0, view_distance: 128.0, view: None, sky_view: None };
        const QUADROS: u32 = 2000;
        let vivas = parts.count();
        let mut batch = mc_render::ParticleBatch::default();
        let ini = std::time::Instant::now();
        for _ in 0..QUADROS {
            parts.draw_into(&mut batch, &env, &cam, 0.5, None, &mut |_: &str| Some(1));
        }
        let por_quadro = ini.elapsed().as_secs_f64() * 1e6 / QUADROS as f64;
        // A 120 quadros por segundo, um tick (20 por segundo) cai a cada 6 quadros.
        let medio = por_tick / 6.0 + por_quadro;
        println!("[aura clássica] {estilo:?}: {vivas} vivas, {por_tick:.2} µs/tick, {por_quadro:.2} µs/quadro de montagem, ~{medio:.2} µs/quadro a 120 FPS");
        assert!(vivas <= MAX_VIVAS && batch.instances.len() == vivas);
        assert!(medio < 100.0, "{medio} µs/quadro");
    }
}
