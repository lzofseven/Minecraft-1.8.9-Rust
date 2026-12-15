use super::*;
/// Alocações feitas dentro de `f`, nesta linha de execução (o alocador contador único do binário de teste), para
/// provar que a aura não aloca por tick nem por quadro.
pub(super) fn alocacoes(f: impl FnOnce()) -> usize {
    crate::alloc_count::count(f).1
}

pub(super) const FRENTE: [f64; 2] = [0.0, 1.0];
const CORES_TODAS: [Cor; 3] = [Cor::DoEstilo, Cor::Fixa([0.2, 0.9, 0.4]), Cor::ArcoIris];

/// Os estados que a aura respeita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cena {
    Parado,
    Andando,
    Correndo,
    Pulando,
    CorrendoPulando,
    Agachado,
    /// Um salto só, no tick `SALTO`; as medidas olham logo depois da aterrissagem.
    Aterrissando,
}
pub(super) const CENAS: [Cena; 7] = [Cena::Parado, Cena::Andando, Cena::Correndo, Cena::Pulando, Cena::CorrendoPulando, Cena::Agachado, Cena::Aterrissando];

/// Ticks no ar de um salto parado (0,42 para cima, gravidade 0,08 e arrasto 0,98 da 1.8.9).
pub(super) const NO_AR: u64 = 12;
/// Ciclo dos saltos repetidos: sobe no tick 1 de cada 20.
pub(super) const CICLO_PULO: u64 = 20;
pub(super) const SALTO: u64 = 60;
/// A janela de medida de cada cena (estável e, nos saltos, logo depois do impulso ou do pouso).
fn janela(cena: Cena) -> std::ops::Range<u64> {
    match cena {
        Cena::Pulando | Cena::CorrendoPulando => 81..88,
        Cena::Aterrissando => SALTO + NO_AR..SALTO + NO_AR + 7,
        _ => 60..100,
    }
}

fn ligada(estilo: Estilo, intensidade: u8) -> AuraCfg {
    AuraCfg { ligada: true, escolha: Escolha::Nova(estilo), intensidade, ..AuraCfg::default() }
}

/// Altura dos pés na fase `f` de um salto (0 no chão, 1 o tick do salto, até `NO_AR`), com a física da 1.8.9.
fn altura_salto(f: u64) -> f64 {
    let (mut y, mut vy) = (0.0, 0.42);
    for _ in 0..f.min(NO_AR) {
        y += vy;
        vy = (vy - 0.08) * 0.98;
    }
    if (1..=NO_AR).contains(&f) {
        y
    } else {
        0.0
    }
}

/// Contexto do tick numa cena, andando para +Z. Nos saltos, a posição e o deslocamento seguem a trajetória real.
pub(super) fn cena_ctx(cena: Cena, tick: u64) -> Contexto {
    let anda = matches!(cena, Cena::Andando | Cena::Correndo | Cena::CorrendoPulando);
    let corre = matches!(cena, Cena::Correndo | Cena::CorrendoPulando);
    let fase = match cena {
        Cena::Pulando | Cena::CorrendoPulando => Some(tick % CICLO_PULO),
        Cena::Aterrissando => tick.checked_sub(SALTO - 1).filter(|f| *f <= NO_AR + 1),
        _ => None,
    };
    // Fase 1 = o tick do salto; no ar até a fase NO_AR; aterrissa na seguinte.
    let no_ar = fase.is_some_and(|f| (1..=NO_AR).contains(&f));
    let vel_h = if corre {
        0.28
    } else if anda {
        0.216
    } else {
        0.0
    };
    let (y, y_antes) = match fase {
        Some(f) => (altura_salto(f), altura_salto(f.checked_sub(1).unwrap_or(CICLO_PULO - 1))),
        None => (0.0, 0.0),
    };
    let vy = y - y_antes;
    let pes = DVec3::new(0.5, 64.0 + y, 0.5 + vel_h * tick as f64);
    Contexto {
        tick,
        pes,
        mov: DVec3::new(0.0, vy, vel_h),
        no_chao: !no_ar,
        pulou: fase == Some(1),
        correndo: corre,
        agachado: cena == Cena::Agachado,
        oculto: false,
        frente: FRENTE,
        corpo: FRENTE,
    }
}

/// Roda a cena até `ate` (exclusive), chamando `olhar` em cada tick de `de` em diante, com as frações `parciais`.
fn rodar(cfg: &AuraCfg, cena: Cena, p1: bool, de: u64, ate: u64, parciais: &[f64], mut olhar: impl FnMut(u64, &Aura, &Saida)) -> Aura {
    let mut a = Aura::default();
    let mut s = Saida::default();
    for t in 0..ate {
        a.tick(cfg, &cena_ctx(cena, t));
        if t >= de {
            for &parcial in parciais {
                a.figura(cfg, &Vista { parcial, primeira_pessoa: p1 }, &mut s);
                olhar(t, &a, &s);
            }
        }
    }
    a
}

/// Médias de uma cena: quantidade, centro, raio horizontal médio em volta do eixo, altura média e espalhamento
/// vertical.
#[derive(Clone, Copy, Debug, Default)]
struct Medidas {
    n: f64,
    centro: DVec3,
    raio: f64,
    altura: f64,
    espalha: f64,
}

fn medir(cfg: &AuraCfg, cena: Cena) -> Medidas {
    let j = janela(cena);
    let (mut n, mut soma, mut raio, mut quadros, mut y2) = (0.0f64, DVec3::ZERO, 0.0f64, 0.0f64, 0.0f64);
    rodar(cfg, cena, false, j.start, j.end, &[0.5], |_, _, s| {
        quadros += 1.0;
        for b in s.iter() {
            n += 1.0;
            soma += b.off;
            raio += b.off.x.hypot(b.off.z);
            y2 += b.off.y * b.off.y;
        }
    });
    let k = n.max(1.0);
    let centro = soma / k;
    Medidas { n: n / quadros, centro, raio: raio / k, altura: centro.y, espalha: (y2 / k - centro.y * centro.y).max(0.0).sqrt() }
}

/// Distância normalizada entre duas medidas: 1 = uma delas mudou o bastante para ver (0,3 bloco no centro,
/// 0,25 no raio, na altura ou no espalhamento, 25% na quantidade).
fn distancia(a: &Medidas, b: &Medidas) -> f64 {
    let dn = (a.n - b.n).abs() / (0.25 * a.n.max(b.n).max(1.0));
    let dc = (a.centro - b.centro).length() / 0.3;
    let dr = (a.raio - b.raio).abs() / 0.25;
    let dh = (a.altura - b.altura).abs() / 0.25;
    let de = (a.espalha - b.espalha).abs() / 0.25;
    dn.max(dc).max(dr).max(dh).max(de)
}

#[test]
fn desligada_nao_desenha_nada() {
    let cfg = AuraCfg::default();
    rodar(&cfg, Cena::Correndo, false, 0, 80, &[0.5], |t, a, s| {
        assert_eq!(s.len(), 0, "tick {t}");
        assert_eq!(a.vivas(), 0);
    });
    // Sem o lztweaks.cfg (ou sem a seção) o efeito fica desligado.
    assert!(!AuraCfg::from(&LzConfig::parse("")).ligada);
    assert!(!AuraCfg::from(&LzConfig::parse("mod_fps {\n B:enabled=true\n}\n")).ligada);
}

/// Invisível ou espectador: nada no quadro e o enxame se apaga na hora (não sobra nada quando volta).
#[test]
fn invisivel_ou_espectador_some() {
    for estilo in TODOS {
        let cfg = ligada(estilo, 2);
        let mut a = Aura::default();
        let mut s = Saida::default();
        for t in 0..60 {
            a.tick(&cfg, &cena_ctx(Cena::Correndo, t));
        }
        a.figura(&cfg, &Vista { parcial: 0.5, primeira_pessoa: false }, &mut s);
        assert!(s.len() > 0, "{estilo:?} correndo não desenha");
        for t in 60..70 {
            a.tick(&cfg, &Contexto { oculto: true, ..cena_ctx(Cena::Correndo, t) });
            a.figura(&cfg, &Vista { parcial: 0.5, primeira_pessoa: false }, &mut s);
            assert_eq!(s.len(), 0, "{estilo:?} oculto no tick {t}");
            assert_eq!(a.vivas(), 0, "{estilo:?} enxame vivo oculto");
        }
    }
}

/// Trocar de aura apaga o enxame da anterior.
#[test]
fn trocar_de_aura_limpa_o_enxame() {
    let mut a = Aura::default();
    for t in 0..40 {
        a.tick(&ligada(Estilo::Petalas, 2), &cena_ctx(Cena::Parado, t));
    }
    assert!(a.vivas() > 20);
    a.tick(&ligada(Estilo::Galaxia, 2), &cena_ctx(Cena::Parado, 40));
    assert!(a.enxame.iter().filter(|f| f.viva()).all(|f| f.sprite != Sprite::Petala), "sobrou pétala na galáxia");
}

#[test]
fn geracao_e_deterministica() {
    for e in TODOS {
        for cor in CORES_TODAS {
            let cfg = AuraCfg { cor, ..ligada(e, 2) };
            for cena in CENAS {
                let mut v1 = Vec::new();
                let mut v2 = Vec::new();
                rodar(&cfg, cena, false, 50, 90, &[0.0, 0.5], |_, _, s| v1.extend(s.iter().copied()));
                rodar(&cfg, cena, false, 50, 90, &[0.0, 0.5], |_, _, s| v2.extend(s.iter().copied()));
                assert!(!v1.is_empty(), "{e:?} {cena:?} vazio");
                assert_eq!(v1, v2, "{e:?} {cor:?} {cena:?}");
            }
        }
    }
}

/// O teto vale sempre: nenhum quadro passa de `MAX_VIVAS` (nem pede mais), as formas ficam no orçamento delas e o
/// enxame não recusa partícula em nenhuma intensidade (o orçamento de cada aura cabe de verdade).
#[test]
fn teto_e_orcamento() {
    let roteiro = [Cena::Parado, Cena::Andando, Cena::Correndo, Cena::Pulando, Cena::CorrendoPulando, Cena::Agachado, Cena::Aterrissando];
    for estilo in TODOS {
        for intensidade in 0..3u8 {
            for p1 in [false, true] {
                let cfg = ligada(estilo, intensidade);
                let mut a = Aura::default();
                let mut s = Saida::default();
                let mut pico = 0;
                for (i, cena) in roteiro.iter().enumerate() {
                    for t in 0..120u64 {
                        let tick = i as u64 * 120 + t;
                        // Cada cena começa do tick 0 dela (o salto único cai no meio).
                        let c = Contexto { tick, ..cena_ctx(*cena, t) };
                        let c = Contexto { pes: c.pes + DVec3::Z * tick as f64 * 0.01, ..c };
                        a.tick(&cfg, &c);
                        for parcial in [0.0, 0.5, 0.99] {
                            a.figura(&cfg, &Vista { parcial, primeira_pessoa: p1 }, &mut s);
                            assert!(s.pedidos <= MAX_VIVAS, "{estilo:?} {intensidade} {cena:?}: {} pedidas", s.pedidos);
                            assert!(s.da_forma <= estilos::forma_max(estilo), "{estilo:?} {cena:?}: forma com {}", s.da_forma);
                            pico = pico.max(s.len());
                        }
                        assert!(a.vivas() + estilos::forma_max(estilo) <= MAX_VIVAS);
                    }
                }
                // No Forte o enxame encosta no teto de propósito (e recusa o que passaria dele); no Suave e no Normal o
                // orçamento de cada aura cabe inteiro.
                if intensidade < 2 {
                    assert_eq!(a.recusadas, 0, "{estilo:?} intensidade {intensidade} p1={p1}: {} recusadas (pico {pico})", a.recusadas);
                } else if a.recusadas > 0 {
                    println!("[aura] {estilo:?} Forte p1={p1}: {} recusadas no teto", a.recusadas);
                }
            }
        }
    }
}

/// Cada estado muda a aura de forma mensurável em relação ao parado (e não só o pulo). Imprime a tabela.
#[test]
fn cada_estado_muda_a_aura() {
    for e in TODOS {
        let cfg = ligada(e, 1);
        let parado = medir(&cfg, Cena::Parado);
        assert!(parado.n >= 20.0, "{e:?} parado com só {} partículas", parado.n);
        let mut linha = format!("[aura] {e:?}: parado n={:.0} r={:.2} y={:.2}", parado.n, parado.raio, parado.altura);
        for cena in CENAS.into_iter().filter(|c| *c != Cena::Parado) {
            let m = medir(&cfg, cena);
            let d = distancia(&parado, &m);
            linha += &format!(" | {cena:?} d={d:.1}");
            assert!(d >= 1.0, "{e:?}: {cena:?} quase igual ao parado (d = {d:.2}): {parado:?} x {m:?}");
        }
        println!("{linha}");
    }
}

/// Os estados também diferem entre si (pulando, correndo+pulando, aterrissando não são o mesmo efeito).
#[test]
fn estados_diferem_entre_si() {
    for e in TODOS {
        let cfg = ligada(e, 1);
        let medidas: Vec<(Cena, Medidas)> = CENAS.iter().map(|&c| (c, medir(&cfg, c))).collect();
        for (i, (a, ma)) in medidas.iter().enumerate() {
            for (b, mb) in &medidas[i + 1..] {
                let d = distancia(ma, mb);
                assert!(d >= 0.5, "{e:?}: {a:?} e {b:?} parecidos demais (d = {d:.2}): {ma:?} x {mb:?}");
            }
        }
    }
}

/// Correndo para +Z, cada aura deixa algo para trás: o centro das partículas recua em relação ao parado.
#[test]
fn correndo_deixa_rastro() {
    for e in TODOS {
        let cfg = ligada(e, 1);
        let (p, c) = (medir(&cfg, Cena::Parado), medir(&cfg, Cena::Correndo));
        assert!(c.centro.z < p.centro.z - 0.2, "{e:?}: sem rastro (z parado {:.2}, correndo {:.2})", p.centro.z, c.centro.z);
    }
}

/// Agachado, cada aura recolhe: fica mais perto do eixo ou mais baixa.
#[test]
fn agachado_recolhe() {
    for e in TODOS {
        let cfg = ligada(e, 1);
        let (p, a) = (medir(&cfg, Cena::Parado), medir(&cfg, Cena::Agachado));
        let recolheu = a.raio < p.raio - 0.08 || a.altura < p.altura - 0.12;
        assert!(recolheu, "{e:?}: agachado não recolhe (raio {:.2} → {:.2}, altura {:.2} → {:.2})", p.raio, a.raio, p.altura, a.altura);
    }
}

/// Na aterrissagem, cada aura abre para fora (onda, anel ou explosão).
#[test]
fn aterrissagem_abre_para_fora() {
    for e in TODOS {
        let cfg = ligada(e, 1);
        let (p, a) = (medir(&cfg, Cena::Parado), medir(&cfg, Cena::Aterrissando));
        assert!(a.raio > p.raio + 0.08, "{e:?}: aterrissagem sem impacto (raio {:.2} → {:.2})", p.raio, a.raio);
    }
}

/// Primeira pessoa: nada acima da cintura nem na frente do olhar, em nenhum estado nem intensidade.
#[test]
fn primeira_pessoa_nao_tapa_a_visao() {
    for estilo in TODOS {
        for intensidade in 0..3u8 {
            for cena in CENAS {
                rodar(&ligada(estilo, intensidade), cena, true, 0, 90, &[0.0, 0.5], |t, a, s| {
                    // O quadro interpola a altura entre os dois ticks: vale a maior.
                    let alto = a.ant.altura().max(a.atual.altura()) * FRACAO_1P + 1e-9;
                    for b in s.iter() {
                        assert!(b.off.y <= alto, "{estilo:?} {cena:?} tick {t}: ponto acima da cintura {:?}", b.off);
                        let r = b.off.x.hypot(b.off.z);
                        let frente = r > 1e-9 && (b.off.x * FRENTE[0] + b.off.z * FRENTE[1]) / r > COS_FRENTE_1P;
                        assert!(!(b.off.y > CHAO_1P && frente), "{estilo:?} {cena:?}: ponto na frente do olhar {:?}", b.off);
                    }
                });
            }
        }
    }
}

/// Terceira pessoa: nada na frente do rosto nem na coluna do nome sobre a cabeça.
#[test]
fn terceira_pessoa_nao_tapa_rosto_nem_nome() {
    for estilo in TODOS {
        for cena in CENAS {
            rodar(&ligada(estilo, 2), cena, false, 0, 100, &[0.5], |t, a, s| {
                let altura = Mov::entre(&a.ant, &a.atual, 0.5).altura();
                for b in s.iter() {
                    let r = b.off.x.hypot(b.off.z);
                    let nome = b.off.y > altura + NOME_DE && r < NOME_RAIO;
                    assert!(!nome, "{estilo:?} {cena:?} tick {t}: ponto no nome {:?}", b.off);
                    // Olhando para +Z: a coluna à frente do rosto (qualquer distância) e o que encosta na cabeça.
                    let faixa = b.off.y > altura - ROSTO_ABAIXO && b.off.y < altura + ROSTO_ACIMA;
                    let coluna = b.off.z > 0.0 && b.off.x.abs() < ROSTO_LARGURA;
                    let rosto = faixa && (coluna || (r < ROSTO_RAIO && b.off.z > 0.0));
                    assert!(!rosto, "{estilo:?} {cena:?} tick {t}: ponto no rosto {:?}", b.off);
                }
            });
        }
    }
}

/// Transição suave: de parado para correndo, as formas não pulam de um quadro para o outro (o centro das formas
/// anda pouco a cada quarto de tick).
#[test]
fn mudanca_de_estado_e_suave() {
    // Os Raios ficam de fora: os arcos mudam de lugar a cada 2 ticks de propósito (é o estalo).
    for e in TODOS.into_iter().filter(|e| *e != Estilo::Raios) {
        let cfg = ligada(e, 1);
        let mut a = Aura::default();
        let mut s = Saida::default();
        let mut ultimo: Option<DVec3> = None;
        let mut z = 0.5;
        for t in 0..120u64 {
            let cena = if t < 60 { Cena::Parado } else { Cena::Correndo };
            // A posição anda de verdade (sem o salto de lugar que o `cena_ctx` faria ao trocar de cena).
            let c = cena_ctx(cena, t);
            z += c.mov.z;
            a.tick(&cfg, &Contexto { pes: DVec3::new(0.5, 64.0, z), ..c });
            for k in 0..4 {
                a.figura(&cfg, &Vista { parcial: k as f64 / 4.0, primeira_pessoa: false }, &mut s);
                let formas: Vec<DVec3> = s.iter().take(s.da_forma).map(|b| b.off).collect();
                if formas.is_empty() {
                    continue;
                }
                let c = formas.iter().copied().sum::<DVec3>() / formas.len() as f64;
                if let Some(u) = ultimo {
                    assert!((c - u).length() < 0.25, "{e:?} tick {t}.{k}: forma pulou {:.2}", (c - u).length());
                }
                ultimo = Some(c);
            }
        }
    }
}

/// Cada aura tem forma própria: a figura parada de uma não se confunde com a de outra. Vale qualquer uma das
/// assinaturas: as medidas gerais, a mistura de sprites ou o histograma do raio (anéis concentram o raio em
/// poucas faixas; espiral e nuvem espalham).
#[test]
fn cada_aura_tem_desenho_proprio() {
    const FAIXA_RAIO: f64 = 0.25;
    const FAIXAS_RAIO: usize = 7;
    let assinatura = |e: Estilo| {
        let cfg = ligada(e, 1);
        let mut sprites = [0usize; atlas::TODOS.len()];
        let mut raios = [0usize; FAIXAS_RAIO];
        rodar(&cfg, Cena::Parado, false, 60, 80, &[0.5], |_, _, s| {
            for b in s.iter() {
                sprites[atlas::TODOS.iter().position(|x| *x == b.sprite).unwrap()] += 1;
                raios[((b.off.x.hypot(b.off.z) / FAIXA_RAIO) as usize).min(FAIXAS_RAIO - 1)] += 1;
            }
        });
        let total = sprites.iter().sum::<usize>().max(1) as f64;
        (medir(&cfg, Cena::Parado), sprites.map(|n| n as f64 / total), raios.map(|n| n as f64 / total))
    };
    let todas: Vec<_> = TODOS.iter().map(|&e| (e, assinatura(e))).collect();
    let l1 = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(a, b)| (a - b).abs()).sum::<f64>();
    for (i, (a, (ma, sa, ra))) in todas.iter().enumerate() {
        for (b, (mb, sb, rb)) in &todas[i + 1..] {
            let (mistura, perfil) = (l1(sa, sb), l1(ra, rb));
            let d = distancia(ma, mb);
            assert!(d >= 1.0 || mistura >= 0.5 || perfil >= 0.5, "{a:?} e {b:?} parecidas (d {d:.2}, sprites {mistura:.2}, raio {perfil:.2})");
        }
    }
}

/// A cor vem da configuração: com a cor personalizada, os tons de todas as auras ficam no matiz dela.
#[test]
fn cor_personalizada_manda_nos_tons() {
    let verde = [0.2, 0.9, 0.4];
    let (h0, _, _) = hsv(verde);
    for e in TODOS {
        let cfg = AuraCfg { cor: Cor::Fixa(verde), ..ligada(e, 1) };
        rodar(&cfg, Cena::Correndo, false, 60, 70, &[0.5], |_, _, s| {
            for b in s.iter() {
                let (h, sat, _) = hsv(b.cor);
                if sat > 0.15 {
                    let d = (h - h0).abs().min(1.0 - (h - h0).abs());
                    assert!(d < 0.03, "{e:?}: tom fora da cor escolhida {:?}", b.cor);
                }
            }
        });
    }
    let p = Paleta::de(verde);
    assert!(hsv(p.claro).2 >= hsv(p.base).2 && hsv(p.escuro).2 < hsv(p.base).2 && hsv(p.branco).1 < hsv(p.base).1);
}

/// Teleporte (pérola, setback, respawn): nada estica até o lugar antigo; o enxame recomeça no lugar novo.
#[test]
fn teleporte_recomeca_a_aura() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        let mut a = Aura::default();
        let mut s = Saida::default();
        let mut z = 0.5;
        for t in 0..60u64 {
            let c = cena_ctx(Cena::Correndo, t);
            z += c.mov.z;
            a.tick(&cfg, &Contexto { pes: DVec3::new(0.5, 64.0, z), ..c });
        }
        // O S08 põe `prev = pos`: o deslocamento do tick sai pequeno, mas os pés estão 40 blocos adiante.
        let longe = DVec3::new(40.5, 64.0, z);
        for t in 60..64u64 {
            a.tick(&cfg, &Contexto { pes: longe, mov: DVec3::ZERO, ..cena_ctx(Cena::Parado, t) });
            for parcial in [0.0, 0.5, 1.0] {
                a.figura(&cfg, &Vista { parcial, primeira_pessoa: false }, &mut s);
                for b in s.iter() {
                    assert!(b.off.length() < 4.0, "{e:?} tick {t}: ponto a {:.1} blocos depois do teleporte", b.off.length());
                }
            }
        }
    }
}

/// Virando 180° sem mexer no olhar (A↔D, W↔S), a direção do movimento acompanha logo (não fica presa).
#[test]
fn direcao_vira_para_tras() {
    let cfg = ligada(Estilo::Chama, 1);
    let mut a = Aura::default();
    for t in 0..40u64 {
        a.tick(&cfg, &Contexto { mov: DVec3::new(0.0, 0.0, 0.216), ..cena_ctx(Cena::Parado, t) });
    }
    assert!(a.atual.dir[1] > 0.99);
    for t in 40..43u64 {
        a.tick(&cfg, &Contexto { mov: DVec3::new(0.0, 0.0, -0.216), ..cena_ctx(Cena::Parado, t) });
    }
    assert!(a.atual.dir[1] < -0.9, "direção presa: {:?}", a.atual.dir);
}

/// Knockback no chão também tira do chão subindo, mas sem a tecla de pulo não é salto (nada de explosão a cada golpe).
#[test]
fn knockback_nao_e_salto() {
    let cfg = ligada(Estilo::Chama, 1);
    let mut a = Aura::default();
    for t in 0..20u64 {
        a.tick(&cfg, &cena_ctx(Cena::Parado, t));
    }
    a.tick(&cfg, &Contexto { no_chao: false, mov: DVec3::new(0.0, 0.4, 0.0), pulou: false, ..cena_ctx(Cena::Parado, 20) });
    assert_eq!(a.atual.impulso, 0.0);
    assert!(a.atual.desde_pulo > 100.0);
}

/// Perto de uma zona livre a partícula encolhe aos poucos (some sem estalo); dentro dela não aparece.
#[test]
fn borda_das_zonas_e_suave() {
    let s = Saida::default();
    let mut ultima = 1.0;
    let mut viu_meio = false;
    // Subindo atrás da cabeça, rumo à coluna do nome.
    for i in 0..=60 {
        let y = ALTURA_EM_PE - 0.2 + i as f64 * 0.01;
        let v = s.visibilidade(DVec3::new(0.0, y, -0.3));
        assert!(v <= ultima + 1e-9, "visibilidade subiu em y {y}");
        assert!(ultima - v < 0.1, "pulo de {:.2} em y {y}", ultima - v);
        viu_meio |= v > 0.2 && v < 0.8;
        ultima = v;
    }
    assert!(viu_meio && ultima == 0.0);
}

/// O cfg antigo vira o de hoje na leitura: o menu (que lê `I:aura`) mostra a mesma aura que o jogo usa.
#[test]
fn cfg_antigo_aparece_certo_no_menu() {
    let c = LzConfig::parse("mod_aura {\n B:enabled=true\n I:estilo=4\n}\n");
    assert_eq!(c.raw(CAT, "aura"), Some("16"), "I:estilo=4 é o Anjo clássico (12 + 4)");
    assert_eq!(ESTILOS[16], "Anjo clássico");
    let c = LzConfig::parse("mod_aura {\n I:aura=9\n I:estilo=1\n}\n");
    assert_eq!(c.raw(CAT, "aura"), Some("9"), "o I:aura gravado manda");
    assert_eq!(LzConfig::parse("mod_fps {\n B:enabled=true\n}\n").raw(CAT, "aura"), None);
}

/// `D:giro=NaN` (cfg editado à mão) não envenena a animação: vale o padrão.
#[test]
fn giro_invalido_vale_o_padrao() {
    for v in ["NaN", "inf", "-inf"] {
        let c = AuraCfg::from(&LzConfig::parse(&format!("mod_aura {{\n B:enabled=true\n D:giro={v}\n}}\n")));
        assert_eq!(c.giro, AuraCfg::default().giro, "giro={v}");
    }
}

#[test]
fn salto_e_aterrissagem_acionam_pulsos() {
    let cfg = ligada(Estilo::Chama, 1);
    let mut a = Aura::default();
    for t in 0..SALTO + NO_AR + 3 {
        a.tick(&cfg, &cena_ctx(Cena::Aterrissando, t));
        if t == SALTO {
            assert_eq!(a.atual.desde_pulo, 0.0);
            assert!(a.atual.impulso > 0.99);
        }
        if t == SALTO + NO_AR {
            assert_eq!(a.atual.desde_pouso, 0.0, "aterrissou no tick {t}");
            assert!(a.atual.pouso > 0.99);
        }
    }
}

/// Cfg antigo: `I:estilo` 0..6 (a primeira versão, de 7 auras) é a clássica de mesmo número; `I:aura` 0..11 (a versão
/// das doze novas) continua a mesma nova e tem prioridade; 12..18 são as clássicas; sem nada, a Chama clássica.
#[test]
fn cfg_antigo_carrega_mapeado() {
    use classica::Estilo as C;
    let de = |txt: &str| AuraCfg::from(&LzConfig::parse(txt)).escolha;
    let antigo = |n: u8| format!("mod_aura {{\n B:enabled=true\n I:estilo={n}\n}}\n");
    for (n, e) in classica::TODOS.iter().enumerate() {
        assert_eq!(de(&antigo(n as u8)), Escolha::Classica(*e), "I:estilo={n}");
        assert_eq!(de(&format!("mod_aura {{\n B:enabled=true\n I:aura={}\n}}\n", CLASSICAS + n)), Escolha::Classica(*e));
    }
    assert_eq!(de(&antigo(9)), Escolha::Classica(C::Chama), "valor fora da lista cai na primeira clássica");
    for (n, e) in TODOS.iter().enumerate() {
        assert_eq!(de(&format!("mod_aura {{\n B:enabled=true\n I:aura={n}\n I:estilo=3\n}}\n")), Escolha::Nova(*e), "I:aura={n}");
    }
    assert_eq!(de("mod_aura {\n B:enabled=true\n}\n"), Escolha::Classica(C::Chama), "sem escolha, a Chama clássica");
    assert_eq!(de("mod_aura {\n B:enabled=true\n I:aura=-7\n}\n"), Escolha::Classica(C::Chama), "negativo cai no padrão");
    assert_eq!(de("mod_aura {\n B:enabled=true\n I:aura=19\n}\n"), Escolha::Classica(C::Chama), "além da lista cai no padrão");
    assert_eq!(AuraCfg::default().escolha.indice(), PADRAO);
    for i in 0..ESTILOS.len() {
        assert_eq!(Escolha::do_indice(i).map(Escolha::indice), Some(i), "índice {i} vai e volta");
    }
    let c = AuraCfg::from(&LzConfig::parse("mod_aura {\n B:enabled=true\n I:aura=7\n I:intensidade=9\n I:cor=1\n S:corPersonalizada=FF00FF80\n D:giro=7.0\n}\n"));
    assert_eq!(c.nova(), Some(Estilo::Raios));
    assert_eq!(c.classica(), None);
    assert_eq!(c.intensidade, 2);
    assert_eq!(c.cor, Cor::Fixa([0.0, 1.0, 128.0 / 255.0]));
    assert_eq!(c.giro, GIRO_MAX);
}

/// A instância que vai para a GPU: brilho, posição no mundo, UV do sprite e cor/alfa/calor/cobertura.
#[test]
fn instancia_de_brilho() {
    let b = Brilho { off: DVec3::new(0.1, 1.0, 0.0), tam: 0.2, cor: [1.0, 0.5, 0.0], alfa: 0.5, calor: 1.0, cobre: 0.25, sprite: Sprite::Coracao, rot: 0.0 };
    let i = b.instancia(DVec3::new(10.0, 64.0, 10.0));
    assert_eq!(i.flags, GLOW);
    assert!((i.pos[0] - 10.1).abs() < 1e-5 && i.pos[1] == 65.0 && i.pos[2] == 10.0);
    assert_eq!(i.size, 0.2);
    assert_eq!(i.uv, Sprite::Coracao.uv());
    assert_eq!(i.color, [255, 128, 0, 128]);
    // Cobertura 0,25 sobe para o piso de 35% (0,35 + 0,65 x 0,25) e cai com o alfa (0,5).
    assert_eq!(i.light, [0, 0, 255, ((COBRE_MIN + (1.0 - COBRE_MIN) * 0.25) * 0.5 * 255.0).round() as u8]);
}

/// O giro vai nos bits 8..15 do `flags`, em 256 passos por volta (o shader lê igual); dá a volta nos dois sentidos.
#[test]
fn giro_vai_no_flags() {
    let giro = |rot: f32| (Brilho { rot, ..Brilho::VAZIO }.instancia(DVec3::ZERO).flags >> GIRO_SHIFT) & 255;
    assert_eq!(giro(0.0), 0);
    assert_eq!(giro(std::f32::consts::PI), 128);
    assert_eq!(giro(std::f32::consts::FRAC_PI_2), 64);
    assert_eq!(giro(-std::f32::consts::FRAC_PI_2), 192);
    assert_eq!(giro(std::f32::consts::TAU * 3.0 + std::f32::consts::PI), 128);
    assert_eq!(Brilho { rot: 1.0, ..Brilho::VAZIO }.instancia(DVec3::ZERO).flags & GLOW, GLOW);
}

/// `desenhar` junta um trecho de brilho ao lote, depois das partículas que já estavam nele.
#[test]
fn desenhar_junta_um_trecho_de_brilho() {
    let cfg = ligada(Estilo::Chama, 1);
    let mut a = Aura::default();
    for t in 0..40 {
        a.tick(&cfg, &cena_ctx(Cena::Parado, t));
    }
    let mut batch = ParticleBatch::default();
    batch.instances.push(ParticleInstance::default());
    a.desenhar(&cfg, &Vista { parcial: 0.5, primeira_pessoa: false }, 7, &mut batch);
    assert_eq!(batch.draws.len(), 1);
    let d = &batch.draws[0];
    assert!(d.glow && d.translucent && d.tex == Tex::Custom(7));
    assert_eq!(d.range.start, 1);
    assert_eq!(d.range.end as usize, batch.instances.len());
    assert!(batch.instances[1..].iter().all(|i| i.flags == GLOW));
    // Desligada, nada entra.
    let mut vazio = ParticleBatch::default();
    a.desenhar(&AuraCfg::default(), &Vista::default(), 7, &mut vazio);
    assert!(vazio.draws.is_empty() && vazio.instances.is_empty());
}

/// Nenhuma alocação por tick nem por quadro (depois do primeiro quadro, o lote já tem a capacidade).
#[test]
fn zero_alocacao_por_tick_e_por_quadro() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        let mut a = Box::<Aura>::default();
        let mut batch = ParticleBatch::default();
        let vista = Vista { parcial: 0.5, primeira_pessoa: false };
        let quadro = |a: &Aura, batch: &mut ParticleBatch| {
            batch.instances.clear();
            batch.draws.clear();
            a.desenhar(&cfg, &vista, 1, batch);
        };
        for t in 0..60 {
            a.tick(&cfg, &cena_ctx(Cena::CorrendoPulando, t));
            quadro(&a, &mut batch);
        }
        batch.instances.reserve(MAX_VIVAS);
        let n = alocacoes(|| {
            for (i, cena) in CENAS.iter().enumerate() {
                for t in 0..40u64 {
                    let tick = 60 + i as u64 * 40 + t;
                    a.tick(&cfg, &Contexto { tick, ..cena_ctx(*cena, tick) });
                    quadro(&a, &mut batch);
                }
            }
        });
        assert_eq!(n, 0, "{e:?}: {n} alocações");
    }
}

/// Custo de CPU: tick + quadro, com o roteiro dos estados, na intensidade Forte. Imprime os números; o limite é o
/// do contrato (0,1 ms por quadro a 120 FPS, com um tick a cada 6 quadros).
#[test]
fn custo_da_aura() {
    for e in TODOS {
        let cfg = ligada(e, 2);
        let mut a = Box::<Aura>::default();
        let mut batch = ParticleBatch::default();
        let vista = Vista { parcial: 0.5, primeira_pessoa: false };
        const TICKS: u64 = 3000;
        let (mut em_tick, mut em_quadro, mut quadros, mut pico) = (0.0, 0.0, 0u32, 0usize);
        for t in 0..TICKS {
            let cena = CENAS[(t / 100) as usize % CENAS.len()];
            let c = Contexto { tick: t, ..cena_ctx(cena, t % 100 + 40) };
            let ini = std::time::Instant::now();
            a.tick(&cfg, &c);
            em_tick += ini.elapsed().as_secs_f64();
            for _ in 0..6 {
                let ini = std::time::Instant::now();
                batch.instances.clear();
                batch.draws.clear();
                a.desenhar(&cfg, &vista, 1, &mut batch);
                em_quadro += ini.elapsed().as_secs_f64();
                quadros += 1;
                pico = pico.max(batch.instances.len());
            }
        }
        let (us_tick, us_quadro) = (em_tick * 1e6 / TICKS as f64, em_quadro * 1e6 / quadros as f64);
        let medio = us_tick / 6.0 + us_quadro;
        println!("[aura] {e:?}: pico {pico} partículas, {us_tick:.2} µs/tick, {us_quadro:.2} µs/quadro, ~{medio:.2} µs/quadro a 120 FPS");
        assert!(pico <= MAX_VIVAS);
        assert!(medio < 100.0, "{e:?}: {medio:.1} µs por quadro");
    }
}
