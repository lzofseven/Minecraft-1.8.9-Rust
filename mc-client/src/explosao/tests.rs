use super::*;
use crate::particles::Particles;
use mc_world::blocks::BlockTable;
use mc_world::{Column, World};

/// Pedra.
const PEDRA: u16 = 1 << 4;
/// Topo do chão de pedra dos testes (blocos em y = 63, pés em 64).
const CHAO_Y: f64 = 64.0;

fn mundo() -> World {
    let mut w = World::new(true);
    for cx in -2..2 {
        for cz in -2..2 {
            w.columns.insert((cx, cz), Column::default());
        }
    }
    for x in -16..16 {
        for z in -16..16 {
            w.set_block(x, 63, z, PEDRA);
        }
    }
    w
}

fn com_env<R>(w: &World, f: impl FnOnce(&Env) -> R) -> R {
    let t = BlockTable::new();
    let none = |_: i32| None;
    f(&Env { world: w, table: &t, player: (DVec3::ZERO, DVec3::ZERO), entity: &none })
}

fn pacote(forca: f32) -> ExplosionPacket {
    ExplosionPacket { pos: DVec3::new(0.5, CHAO_Y + 0.5, 0.5), strength: forca, blocks: vec![(0, 63, 0), (1, 63, 0)], push: [0.0; 3] }
}

fn cfg(estilo: Estilo, intensidade: u8) -> ExplosaoCfg {
    ExplosaoCfg { estilo, intensidade, ..Default::default() }
}

/// Olho a 10 blocos da explosão, de lado.
fn vista(tick: u64, parcial: f64) -> Vista {
    Vista { tick, parcial, olho: DVec3::new(10.5, CHAO_Y + 1.62, 0.5) }
}

/// Lote com a câmera de frente para a explosão (`rot` do `Particles::draw_into` com yaw 90, pitch 0).
fn lote() -> ParticleBatch {
    let (yaw, pitch) = (90f32.to_radians(), 0f32);
    ParticleBatch { rot: [yaw.cos(), yaw.sin(), -yaw.sin() * pitch.sin(), yaw.cos() * pitch.sin(), pitch.cos()], ..Default::default() }
}

fn desenha(fx: &Explosoes, v: &Vista) -> ParticleBatch {
    let mut b = lote();
    fx.desenhar(v, 7, &mut b);
    b
}

#[test]
fn forca_decide_fireball_ou_tnt() {
    // A fireball do Mush chega com 2 (caixa-preta), a do ghast com 1; TNT 4 e creeper 3.
    assert_eq!(Tipo::da_forca(1.0), Tipo::Fireball);
    assert_eq!(Tipo::da_forca(2.0), Tipo::Fireball);
    assert_eq!(Tipo::da_forca(3.0), Tipo::Tnt);
    assert_eq!(Tipo::da_forca(4.0), Tipo::Tnt);
    let so_tnt = ExplosaoCfg { fireball: false, ..Default::default() };
    assert!(!so_tnt.aplica(2.0) && so_tnt.aplica(4.0));
    let so_fireball = ExplosaoCfg { tnt: false, ..Default::default() };
    assert!(so_fireball.aplica(2.0) && !so_fireball.aplica(4.0));
    // Força estragada nunca dispara.
    assert!(!ExplosaoCfg::default().aplica(f32::NAN));
}

/// O S27 de TNT faz uma explosão maior e com mais partículas que o da fireball; o tipo desligado não faz nada.
#[test]
fn s27_dispara_o_efeito_certo_pela_forca() {
    let w = mundo();
    com_env(&w, |env| {
        let mut tnt = Explosoes::default();
        tnt.disparar(env, &ExplosaoCfg::default(), &pacote(4.0), 100, 0.0, 0);
        let mut fb = Explosoes::default();
        fb.disparar(env, &ExplosaoCfg::default(), &pacote(2.0), 100, 0.0, 0);
        assert_eq!((tnt.eventos_vivos(), fb.eventos_vivos()), (1, 1));
        assert!(tnt.vivas() > fb.vivas(), "TNT {} x fireball {}", tnt.vivas(), fb.vivas());
        assert!(tnt.eventos[0].raio > fb.eventos[0].raio * 1.2);
        // A explosão está no chão: a onda de choque acha o topo da pedra.
        assert_eq!(tnt.eventos[0].chao, Some(CHAO_Y));
        // Detritos com a textura dos blocos atingidos (ainda no mundo na hora do S27).
        assert!(tnt.parts[..tnt.vivas()].iter().any(|p| p.tp == Tp::Detrito));

        let mut nada = Explosoes::default();
        nada.disparar(env, &ExplosaoCfg { tnt: false, ..Default::default() }, &pacote(4.0), 100, 0.0, 0);
        nada.disparar(env, &ExplosaoCfg { fireball: false, ..Default::default() }, &pacote(2.0), 100, 0.0, 0);
        assert!(!nada.ativo());
    });
}

/// Desligado: nada nasce e as partículas vanilla continuam (o jogo pergunta `vanilla` antes do `Particles::explosion`).
#[test]
fn desligado_fica_vanilla() {
    let off = ExplosaoCfg { ligado: false, ..Default::default() };
    for f in [1.0, 2.0, 4.0] {
        assert!(off.vanilla(f) && !off.aplica(f));
        // Ligado, o padrão é trocar as vanilla; pedindo, ficam as duas.
        assert!(!ExplosaoCfg::default().vanilla(f));
        assert!(ExplosaoCfg { manter_vanilla: true, ..Default::default() }.vanilla(f));
    }
    let w = mundo();
    com_env(&w, |env| {
        let mut fx = Explosoes::default();
        fx.disparar(env, &off, &pacote(4.0), 1, 0.0, 0);
        assert!(!fx.ativo());
        let b = desenha(&fx, &vista(2, 0.5));
        assert!(b.instances.is_empty() && b.draws.is_empty());
        assert!(fx.luz(&vista(2, 0.5)).is_none());
        // E as vanilla nascem como antes pelo caminho do jogo.
        let mut p = Particles::new(3);
        p.explosion(env, &pacote(4.0));
        assert!(p.count() > 0);
    });
}

/// Muitas TNTs seguidas no exagerado: as partículas soltas e os sprites do quadro nunca passam do teto.
#[test]
fn teto_de_particulas_e_de_sprites() {
    let w = mundo();
    com_env(&w, |env| {
        for estilo in [Estilo::Realista, Estilo::Magico] {
            for intensidade in 0..3u8 {
                let c = cfg(estilo, intensidade);
                let mut fx = Explosoes::default();
                for i in 0..40u64 {
                    fx.disparar(env, &c, &pacote(4.0), i, 0.0, 0);
                    fx.tick(env, i);
                    assert!(fx.vivas() <= TETOS[intensidade as usize], "{estilo:?} {intensidade}: {}", fx.vivas());
                    assert!(fx.eventos_vivos() <= MAX_EVENTOS);
                    let b = desenha(&fx, &vista(i, 0.5));
                    assert!(b.instances.len() <= MAX_DESENHO, "{} sprites", b.instances.len());
                }
            }
        }
    });
}

/// Mais forte = mais partículas; FPS baixo corta até o mínimo.
#[test]
fn intensidade_e_fps_mudam_a_quantidade() {
    let w = mundo();
    com_env(&w, |env| {
        let conta = |intensidade: u8, fps: u32| {
            let mut fx = Explosoes::default();
            fx.disparar(env, &cfg(Estilo::Realista, intensidade), &pacote(4.0), 0, 0.0, fps);
            fx.vivas()
        };
        assert!(conta(0, 0) < conta(1, 0) && conta(1, 0) < conta(2, 0));
        assert_eq!(conta(1, 300), conta(1, 0));
        assert!(conta(1, 20) < conta(1, 0) / 2);
        assert_eq!(fator_fps(400), 1.0);
        // Travado em 60 pelo vsync (o padrão) não é queda: nasce tudo.
        assert_eq!(fator_fps(60), 1.0);
        assert_eq!(fator_fps(20), FATOR_MIN);
        assert!((fator_fps(40) - 0.5).abs() < 1e-9);
    });
}

/// O efeito acaba sozinho: depois da duração não sobra nada vivo nem desenhado, e a luz apaga antes.
#[test]
fn termina_e_apaga_a_luz() {
    let w = mundo();
    com_env(&w, |env| {
        for estilo in [Estilo::Realista, Estilo::Magico] {
            let c = ExplosaoCfg { duracao: 2.0, ..cfg(estilo, 2) };
            let mut fx = Explosoes::default();
            fx.disparar(env, &c, &pacote(4.0), 0, 0.0, 0);
            assert!(fx.luz(&vista(0, 0.0)).is_some(), "{estilo:?}: luz no disparo");
            let mut sem_luz = None;
            for t in 1..400u64 {
                fx.tick(env, t);
                if sem_luz.is_none() && fx.luz(&vista(t, 0.0)).is_none() {
                    sem_luz = Some(t);
                }
            }
            assert!(!fx.ativo(), "{estilo:?}: {} vivas, {} formas", fx.vivas(), fx.eventos_vivos());
            assert!(desenha(&fx, &vista(400, 0.5)).instances.is_empty());
            assert!(sem_luz.is_some_and(|t| t < 60), "{estilo:?}: a luz durou até {sem_luz:?}");
        }
    });
}

/// Explosão colada no olho (fireball no pé de quem pula com ela): nada grande cobre a tela nem escurece o fundo.
#[test]
fn perto_da_camera_nao_tapa_a_visao() {
    let w = mundo();
    com_env(&w, |env| {
        for estilo in [Estilo::Realista, Estilo::Magico] {
            let mut fx = Explosoes::default();
            let e = pacote(2.0);
            fx.disparar(env, &cfg(estilo, 2), &e, 0, 0.0, 0);
            let olho = e.pos + DVec3::new(0.0, 0.6, 0.0);
            for t in 0..=12u64 {
                if t > 0 {
                    fx.tick(env, t);
                }
                let v = Vista { tick: t, parcial: 0.0, olho };
                let b = desenha(&fx, &v);
                for (i, p) in b.instances.iter().enumerate() {
                    let pos = DVec3::new(p.pos[0] as f64, p.pos[1] as f64, p.pos[2] as f64);
                    let d = (pos - olho).length();
                    let deitado = p.flags & CHAO != 0;
                    if p.flags & GLOW == 0 || deitado {
                        continue;
                    }
                    // Tamanho angular preso e, perto, quase transparente.
                    assert!(p.size as f64 <= d * ANG_MAX + 1e-4, "{estilo:?} t={t} #{i}: meio lado {} a {d:.2}", p.size);
                    if d < 1.0 {
                        // Colado no olho só um ponto de luz pequeno; nuvem, lóbulo e anel somem.
                        assert!(p.color[3] < 8 || p.size < 0.3, "{estilo:?} t={t} #{i}: alfa {} meio lado {} a {d:.2}", p.color[3], p.size);
                    }
                    if d < COBRE_DE {
                        // Só a cobertura mínima (as cores num céu claro); a fumaça não escurece.
                        assert!(p.light[3] as f32 <= COBRE_BASE * 255.0 + 1.5, "{estilo:?} t={t} #{i}: cobre {}", p.light[3]);
                    }
                }
            }
        }
    });
}

/// Nem por tick nem por quadro há alocação (com o lote já aquecido, como no jogo).
#[test]
fn sem_alocacao_por_tick_nem_por_quadro() {
    let w = mundo();
    com_env(&w, |env| {
        for estilo in [Estilo::Realista, Estilo::Magico] {
            let c = cfg(estilo, 2);
            let mut fx = Box::<Explosoes>::default();
            let mut b = lote();
            b.instances.reserve(MAX_DESENHO + 64);
            b.draws.reserve(8);
            let e = pacote(4.0);
            let disparo = crate::alloc_count::count(|| fx.disparar(env, &c, &e, 0, 0.0, 0)).1;
            assert_eq!(disparo, 0, "{estilo:?}: o disparo alocou");
            for t in 1..60u64 {
                let n = crate::alloc_count::count(|| {
                    fx.tick(env, t);
                    b.instances.clear();
                    b.draws.clear();
                    fx.desenhar(&vista(t, 0.5), 7, &mut b);
                    let _ = fx.luz(&vista(t, 0.5));
                    let _ = fx.tremor(&vista(t, 0.5));
                })
                .1;
                assert_eq!(n, 0, "{estilo:?}: tick {t} alocou {n} vezes");
            }
        }
    });
}

/// Os dois trechos: detritos no atlas de blocos (comuns) e o brilho no atlas das auras.
#[test]
fn desenho_em_dois_trechos() {
    let w = mundo();
    com_env(&w, |env| {
        let mut fx = Explosoes::default();
        fx.disparar(env, &ExplosaoCfg::default(), &pacote(4.0), 0, 0.0, 0);
        for t in 1..6 {
            fx.tick(env, t);
        }
        let b = desenha(&fx, &vista(5, 0.5));
        assert_eq!(b.draws.len(), 2);
        assert!(matches!(b.draws[0].tex, Tex::Blocks) && !b.draws[0].glow);
        assert!(matches!(b.draws[1].tex, Tex::Custom(7)) && b.draws[1].glow);
        assert_eq!(b.draws[1].range.end as usize, b.instances.len());
        // A onda de choque está deitada no chão.
        assert!(b.instances.iter().any(|p| p.flags & CHAO != 0 && (p.pos[1] as f64 - CHAO_Y).abs() < 0.1));
    });
}

/// Tremor: desligado no padrão, pequeno e só logo depois da explosão.
#[test]
fn tremor_curto_e_pequeno() {
    assert!(!ExplosaoCfg::default().tremor);
    let w = mundo();
    com_env(&w, |env| {
        let mut fx = Explosoes::default();
        fx.disparar(env, &ExplosaoCfg::default(), &pacote(4.0), 0, 0.0, 0);
        let mut mexeu = false;
        for t in 0..40u64 {
            if let Some((y, p)) = fx.tremor(&vista(t, 0.3)) {
                assert!(y.abs() as f64 <= TREMOR_MAX && p.abs() as f64 <= TREMOR_MAX);
                mexeu |= y.abs() > 0.01;
            }
        }
        assert!(mexeu);
        assert!(fx.tremor(&vista(40, 0.0)).is_none());
    });
}

#[test]
fn cfg_le_o_lztweaks() {
    let c = ExplosaoCfg::from(&LzConfig::parse(""));
    assert_eq!(c, ExplosaoCfg::default());
    let txt = "mod_explosoes {\n    B:enabled=false\n    I:estilo=1\n    I:cor=2\n    I:intensidade=2\n    D:tamanho=9.0\n    D:duracao=0.7\n    B:fireball=false\n    B:tremor=true\n    B:vanilla=true\n}\n";
    let c = ExplosaoCfg::from(&LzConfig::parse(txt));
    assert!(!c.ligado && c.estilo == Estilo::Magico && c.intensidade == 2 && !c.fireball && c.tnt && c.tremor && c.manter_vanilla);
    assert_eq!(c.cor, CorEsc::Fixa(CORES_FIXAS[2]));
    assert_eq!(c.tamanho, ESCALA_MAX);
    assert!((c.duracao - 0.7).abs() < 1e-6);
    // "Cor da aura": a personalizada da Aura; com a Aura no arco-íris, arco-íris.
    let aura = "mod_explosoes {\n    I:cor=5\n}\nmod_aura {\n    I:cor=1\n    S:corPersonalizada=FF00FF00\n}\n";
    assert_eq!(ExplosaoCfg::from(&LzConfig::parse(aura)).cor, CorEsc::Fixa([0.0, 1.0, 0.0]));
    let aura = "mod_explosoes {\n    I:cor=5\n}\nmod_aura {\n    I:cor=2\n}\n";
    assert_eq!(ExplosaoCfg::from(&LzConfig::parse(aura)).cor, CorEsc::ArcoIris);
}

/// O menu e o cfg falam a mesma língua: as opções do RSHIFT existem com os nomes que `ExplosaoCfg::from` lê.
#[test]
fn opcoes_do_menu_batem_com_o_cfg() {
    let opts = crate::lzopts::module_options("explosoes");
    let chaves: Vec<String> = opts
        .iter()
        .filter_map(|o| match &o.src {
            crate::lzopts::Src::Cfg { cat, key, .. } if cat == CAT => Some(key.clone()),
            _ => None,
        })
        .collect();
    for k in ["estilo", "cor", "intensidade", "tamanho", "duracao", "fireball", "tnt", "tremor", "vanilla"] {
        assert!(chaves.iter().any(|c| c == k), "falta {k} no menu: {chaves:?}");
    }
    let m = crate::lzmenu::MODULES.iter().find(|m| m.id == "explosoes").expect("módulo no RSHIFT");
    assert_eq!((m.cat, m.cfg), ("Visual", (CAT, "enabled", true)));
}

/// Uma explosão no pior caso (Exagerada, arco-íris) nunca pede mais formas que o orçamento de cada uma.
#[test]
fn formas_cabem_no_orcamento() {
    let w = mundo();
    com_env(&w, |env| {
        for estilo in [Estilo::Realista, Estilo::Magico] {
            let mut fx = Explosoes::default();
            fx.disparar(env, &ExplosaoCfg { cor: CorEsc::ArcoIris, ..cfg(estilo, 2) }, &pacote(8.0), 0, 0.0, 0);
            let e = fx.eventos[0];
            let mut maior = 0;
            for dt in 0..120 {
                let mut out = Vec::new();
                let mut s = Saida { out: &mut out, olho: DVec3::new(30.0, 80.0, 30.0), n: 0, teto: MAX_DESENHO };
                let a = dt as f64 / 20.0;
                match estilo {
                    Estilo::Realista => formas_realista(&e, a, &mut s),
                    Estilo::Magico => formas_magico(&e, a, &mut s),
                }
                maior = maior.max(s.n);
            }
            assert!(maior > 0 && maior <= FORMAS_POR_EVENTO, "{estilo:?}: {maior} formas");
        }
    });
}

/// Fumaça sumindo não clareia o fundo: a cobertura vai inteira (o shader já multiplica pelo alfa do sprite), então
/// com o alfa baixo ela cobre na mesma proporção em que soma cor.
#[test]
fn fumaca_sumindo_nao_clareia() {
    let w = mundo();
    com_env(&w, |env| {
        let mut fx = Explosoes::default();
        fx.disparar(env, &ExplosaoCfg::default(), &pacote(4.0), 0, 0.0, 0);
        let uv = Sprite::Fumaca.uv();
        let mut vistas = 0;
        for t in 1..70u64 {
            fx.tick(env, t);
            let b = desenha(&fx, &vista(t, 0.5));
            for p in b.instances.iter().filter(|p| p.uv == uv && p.flags & GLOW != 0 && p.color[3] < 60) {
                // Quase sumindo: a cobertura não caiu junto com o alfa (com o erro antigo ficaria abaixo dele).
                assert!(p.light[3] >= 150, "t={t}: alfa {} cobertura {}", p.color[3], p.light[3]);
                vistas += 1;
            }
        }
        assert!(vistas > 0, "nenhuma fumaça no fim da vida");
    });
}

/// Anel deitado que passa no pé do jogador (explosão grande a alguns blocos): o trecho perto do olho some e não
/// escurece, mesmo com o centro longe.
#[test]
fn anel_no_pe_do_jogador_nao_escurece() {
    let w = mundo();
    com_env(&w, |env| {
        let mut fx = Explosoes::default();
        let c = ExplosaoCfg { tamanho: ESCALA_MAX, ..cfg(Estilo::Magico, 2) };
        fx.disparar(env, &c, &pacote(4.0), 0, 0.0, 0);
        let mut de_longe = 0;
        for t in 1..40u64 {
            fx.tick(env, t);
            // De longe os anéis aparecem (o teste olha alguma coisa)...
            let longe = desenha(&fx, &Vista { tick: t, parcial: 0.0, olho: DVec3::new(40.0, CHAO_Y + 20.0, 0.5) });
            de_longe += longe.instances.iter().filter(|p| p.flags & CHAO != 0 && p.uv == Sprite::Anel.uv()).count();
            // ...e com o olho em cima do contorno o trecho perto some ou fica fraco.
            for x in [3.0, 5.0, 7.0, 9.0] {
                let olho = DVec3::new(0.5 + x, CHAO_Y + 1.62, 0.5);
                let b = desenha(&fx, &Vista { tick: t, parcial: 0.0, olho });
                for p in b.instances.iter().filter(|p| p.flags & CHAO != 0 && p.uv == Sprite::Anel.uv()) {
                    let rel = olho - DVec3::new(p.pos[0] as f64, p.pos[1] as f64, p.pos[2] as f64);
                    let contorno = rel.y.hypot((rel.x.hypot(rel.z) - p.size as f64 * ANEL_RAIO).abs());
                    if contorno < PERTO_SOME {
                        assert!(p.color[3] < 8, "t={t} x={x}: alfa {} com o contorno a {contorno:.2}", p.color[3]);
                        assert!(p.light[3] as f32 <= COBRE_BASE * 255.0 + 1.5, "t={t} x={x}: cobre {}", p.light[3]);
                    }
                }
            }
        }
        assert!(de_longe > 0, "nenhum anel deitado de longe");
    });
}
