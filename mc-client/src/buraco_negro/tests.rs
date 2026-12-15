use super::*;

/// Pés da vítima nos testes.
const PES: DVec3 = DVec3::new(0.5, 64.0, 0.5);

fn lote() -> ParticleBatch {
    let (yaw, pitch) = (0.4f32, 0.3f32);
    ParticleBatch { rot: [yaw.cos(), yaw.sin(), -yaw.sin() * pitch.sin(), yaw.cos() * pitch.sin(), pitch.cos()], ..Default::default() }
}

/// Olho a 8 blocos, de lado.
fn vista(tick: u64, parcial: f64) -> Vista {
    Vista { tick, parcial, olho: PES + DVec3::new(-8.0, 1.6, 0.0) }
}

fn um(cfg: &BuracoCfg) -> Buracos {
    let mut b = Buracos::default();
    b.disparar(cfg, 42, PES, 0.6, 1.8, 100, 0.0);
    b
}

fn quantos(b: &Buracos, v: &Vista) -> usize {
    let mut l = lote();
    b.desenhar(v, 7, &mut l);
    l.instances.len()
}

fn duracao_ticks(cfg: &BuracoCfg) -> u64 {
    (DURACAO * cfg.duracao * TPS).ceil() as u64
}

#[test]
fn golpe_recente_e_morte_e_abate_uma_vez_so() {
    let mut g = Golpes::default();
    g.golpe(7, 100);
    assert!(!g.abate(8, 110, false), "outro jogador não é abate meu");
    assert!(g.abate(7, 100 + JANELA_ABATE, false));
    assert!(!g.abate(7, 100 + JANELA_ABATE, false), "a mesma morte não vira dois buracos");
}

#[test]
fn golpe_velho_nao_conta() {
    let mut g = Golpes::default();
    g.golpe(7, 100);
    assert!(!g.abate(7, 101 + JANELA_ABATE, false));
    // Sumir do mundo só conta com o golpe bem recente.
    g.golpe(9, 200);
    assert!(!g.abate(9, 201 + JANELA_SUMIU, true));
    g.golpe(9, 300);
    assert!(g.abate(9, 300 + JANELA_SUMIU, true));
}

#[test]
fn golpe_de_novo_renova_e_a_lista_esquece_o_mais_velho() {
    let mut g = Golpes::default();
    g.golpe(1, 0);
    g.golpe(1, 90);
    assert_eq!(g.ha(1, 150), Some(60), "o segundo golpe vale");
    for id in 2..(2 + MAX_GOLPES as i32) {
        g.golpe(id, 100 + id as u64);
    }
    assert_eq!(g.ha(1, 150), None, "o mais velho saiu");
    assert!(g.ha(2 + MAX_GOLPES as i32 - 1, 150).is_some());
    // Id de vaga vazia nunca é alvo.
    assert!(!g.abate(NINGUEM, 0, false));
}

#[test]
fn nasce_vive_e_some_no_tempo() {
    let cfg = BuracoCfg::default();
    let mut b = um(&cfg);
    assert!(b.ativo());
    assert!(!b.sumidos().contains(&Some(42)), "o corpo fica à vista enquanto a lente o engole");
    assert!(b.engolindo().contains(&Some(42)));
    let engole = 100 + (ENGOLE * TPS).ceil() as u64;
    for t in 100..engole {
        b.tick(t, vista(t, 0.0).olho, |_, _| true);
    }
    assert!(!b.sumidos().contains(&Some(42)));
    b.tick(engole, vista(engole, 0.0).olho, |_, _| true);
    assert!(b.sumidos().contains(&Some(42)), "engolido: escondido");
    assert_eq!(b.engolindo(), [None; MAX_BURACOS]);
    let fim = 100 + duracao_ticks(&cfg);
    for t in 100..=fim {
        b.tick(t, vista(t, 0.0).olho, |_, _| true);
    }
    assert!(b.ativo(), "no último tick ainda está no clarão final");
    b.tick(fim + 1, vista(fim + 1, 0.0).olho, |_, _| true);
    assert!(!b.ativo());
    assert!(b.sumidos().contains(&Some(42)), "o corpo segue escondido enquanto o morto estiver no mundo");
    b.esquecer(|id| id == 42);
    assert_eq!(b.sumidos(), [None; MAX_SUMIDOS], "saiu do mundo: esquecido");
    assert_eq!(quantos(&b, &vista(fim + 1, 0.0)), 0);
}

#[test]
fn desligado_nao_dispara_e_posicao_invalida_tambem_nao() {
    let mut b = Buracos::default();
    b.disparar(&BuracoCfg { ligado: false, ..Default::default() }, 1, PES, 0.6, 1.8, 0, 0.0);
    b.disparar(&BuracoCfg::default(), 1, DVec3::new(f64::NAN, 0.0, 0.0), 0.6, 1.8, 0, 0.0);
    assert!(!b.ativo());
}

#[test]
fn lente_cresce_fica_e_implode() {
    let cfg = BuracoCfg::default();
    let b = um(&cfg);
    let mut l = [Lente::default(); MAX_BURACOS];
    let mut raio = |t: f64| {
        let v = vista(100 + t as u64, t.fract());
        let n = b.lentes(&v, &mut l);
        if n == 0 { 0.0 } else { l[0].raio }
    };
    let d = DURACAO * TPS;
    let (inicio, meio, colapso, fim) = (raio(0.5), raio(d * 0.45), raio(d * (SOME - 0.01)), raio(d * 0.95));
    assert!(inicio < meio * 0.5, "nasce pequeno: {inicio} {meio}");
    assert!((meio - RE_JOGADOR as f32).abs() < 0.1, "raio estável: {meio}");
    assert!(colapso < meio * 0.3, "implode: {colapso}");
    assert_eq!(fim, 0.0, "no clarão final não há mais lente");
    // Giro aumenta no colapso e tem o sentido sorteado.
    let n = b.lentes(&vista(100 + (d * 0.8) as u64, 0.0), &mut l);
    assert_eq!(n, 1);
    assert!(l[0].giro.abs() as f64 > GIRO, "puxão do colapso: {}", l[0].giro);
    assert!(l[0].forca > 0.99 && l[0].sombra == SOMBRA);
}

#[test]
fn distorcao_desligada_nao_tem_lente_mas_tem_brilho() {
    let cfg = BuracoCfg { distorcao: false, ..Default::default() };
    let b = um(&cfg);
    let mut l = [Lente::default(); MAX_BURACOS];
    let v = vista(120, 0.0);
    assert_eq!(b.lentes(&v, &mut l), 0);
    assert!(quantos(&b, &v) > 20);
}

#[test]
fn atras_de_bloco_a_lente_apaga_aos_poucos_e_volta() {
    let mut b = um(&BuracoCfg::default());
    let mut l = [Lente::default(); MAX_BURACOS];
    b.tick(101, vista(101, 0.0).olho, |_, _| false);
    let n = b.lentes(&vista(110, 1.0), &mut l);
    assert!(n == 1 && l[0].forca < 0.8 && l[0].forca > 0.6, "apaga em passos: {}", l[0].forca);
    for t in 102..110 {
        b.tick(t, vista(t, 0.0).olho, |_, _| false);
    }
    assert_eq!(b.lentes(&vista(115, 0.0), &mut l), 0, "escondido de vez");
    b.tick(110, vista(110, 0.0).olho, |_, _| true);
    assert_eq!(b.lentes(&vista(115, 1.0), &mut l), 1, "volta");
}

#[test]
fn colado_no_olho_some() {
    let b = um(&BuracoCfg::default());
    let mut l = [Lente::default(); MAX_BURACOS];
    let olho = PES + DVec3::Y * 1.0;
    let v = Vista { tick: 120, parcial: 0.0, olho };
    assert_eq!(b.lentes(&v, &mut l), 0);
    assert_eq!(quantos(&b, &v), 0);
}

#[test]
fn cada_fase_desenha_e_o_teto_segura() {
    let cfg = BuracoCfg { intensidade: 2, ..Default::default() };
    let mut b = Buracos::default();
    for k in 0..MAX_BURACOS as u64 + 2 {
        b.disparar(&cfg, k as i32, PES + DVec3::X * k as f64 * 3.0, 0.6, 1.8, 100, 0.0);
    }
    assert_eq!(b.vivos(), MAX_BURACOS, "o mais velho dá lugar");
    let d = DURACAO * TPS;
    for frac in [0.02, 0.1, 0.3, 0.6, 0.8, 0.95] {
        let t = d * frac;
        let n = quantos(&b, &vista(100 + t as u64, t.fract()));
        assert!(n > 10 && n <= MAX_DESENHO, "fase {frac}: {n} sprites");
    }
}

#[test]
fn tudo_finito_e_um_draw_so() {
    let b = um(&BuracoCfg { cor: CorEsc::ArcoIris, tamanho: ESCALA_MAX, ..Default::default() });
    let mut l = lote();
    b.desenhar(&vista(115, 0.5), 9, &mut l);
    assert_eq!(l.draws.len(), 1);
    assert!(matches!(l.draws[0].tex, Tex::Custom(9)) && l.draws[0].glow && l.draws[0].translucent);
    assert!(l.instances.iter().all(|i| i.pos.iter().all(|c| c.is_finite()) && i.size.is_finite() && i.size > 0.0));
    let mut lentes = [Lente::default(); MAX_BURACOS];
    let n = b.lentes(&vista(115, 0.5), &mut lentes);
    assert!(lentes[..n].iter().all(|l| l.raio.is_finite() && l.giro.is_finite() && l.cor.iter().all(|c| c.is_finite())));
    assert!(b.luz(&vista(100, 0.0)).is_some_and(|l| l.raio > 0.0), "clarão no nascer");
}

#[test]
fn mais_alto_buraco_maior() {
    let mut a = Buracos::default();
    a.disparar(&BuracoCfg::default(), 1, PES, 0.6, 1.8, 0, 0.0);
    let mut b = Buracos::default();
    b.disparar(&BuracoCfg::default(), 1, PES, 1.4, 2.9, 0, 0.0);
    assert!(b.buracos[0].re > a.buracos[0].re * 1.3);
    assert!(b.buracos[0].centro.y > a.buracos[0].centro.y);
}

#[test]
fn limpar_esquece_tudo() {
    let mut b = um(&BuracoCfg::default());
    b.golpes.golpe(3, 100);
    b.limpar();
    assert!(!b.ativo() && b.golpes.ha(3, 100).is_none() && b.sumidos() == [None; MAX_SUMIDOS]);
}

#[test]
fn cfg_le_o_lztweaks() {
    assert_eq!(BuracoCfg::from(&LzConfig::parse("")), BuracoCfg::default());
    let txt = "mod_buraconegro {\n    B:enabled=false\n    I:cor=2\n    I:intensidade=9\n    D:tamanho=9.0\n    D:duracao=0.7\n    B:distorcao=false\n    B:mobs=true\n}\n";
    let c = BuracoCfg::from(&LzConfig::parse(txt));
    assert!(!c.ligado && !c.distorcao && c.mobs && c.intensidade == 2);
    assert_eq!(c.cor, CorEsc::Fixa(CORES_FIXAS[2]));
    assert_eq!(c.tamanho, ESCALA_MAX);
    assert!((c.duracao - 0.7).abs() < 1e-6);
    let aura = "mod_buraconegro {\n    I:cor=4\n}\nmod_aura {\n    I:cor=1\n    S:corPersonalizada=FF00FF00\n}\n";
    assert_eq!(BuracoCfg::from(&LzConfig::parse(aura)).cor, CorEsc::Fixa([0.0, 1.0, 0.0]));
}

#[test]
fn opcoes_do_menu_batem_com_o_cfg() {
    let opts = crate::lzopts::module_options("buraconegro");
    let chaves: Vec<String> = opts
        .iter()
        .filter_map(|o| match &o.src {
            crate::lzopts::Src::Cfg { cat, key, .. } if cat == CAT => Some(key.clone()),
            _ => None,
        })
        .collect();
    for k in ["cor", "intensidade", "tamanho", "duracao", "distorcao", "mobs"] {
        assert!(chaves.iter().any(|c| c == k), "falta {k} no menu: {chaves:?}");
    }
    let m = crate::lzmenu::MODULES.iter().find(|m| m.id == "buraconegro").expect("módulo no RSHIFT");
    assert_eq!((m.cat, m.cfg), ("Visual", (CAT, "enabled", true)));
}

#[test]
fn sumidos_sem_repetir_e_com_teto() {
    let cfg = BuracoCfg::default();
    let mut b = Buracos::default();
    let passa = |b: &mut Buracos, t: u64| b.tick(t + 20, PES, |_, _| true);
    b.disparar(&cfg, 5, PES, 0.6, 1.8, 0, 0.0);
    b.disparar(&cfg, 5, PES, 0.6, 1.8, 1, 0.0);
    passa(&mut b, 1);
    assert_eq!(b.sumidos().iter().filter(|s| **s == Some(5)).count(), 1);
    // Gancho de teste sem vítima não esconde ninguém.
    b.disparar(&cfg, NINGUEM, PES, 0.6, 1.8, 2, 0.0);
    passa(&mut b, 2);
    assert_eq!(b.sumidos().iter().flatten().count(), 1);
    for id in 100..100 + MAX_SUMIDOS as i32 {
        b.disparar(&cfg, id, PES, 0.6, 1.8, 3, 0.0);
        passa(&mut b, 3);
    }
    assert!(!b.sumidos().contains(&Some(5)), "o mais velho dá lugar");
}

#[test]
fn quem_volta_antes_de_ser_engolido_nao_some() {
    let cfg = BuracoCfg::default();
    let mut b = um(&cfg);
    b.esquecer(|id| id == 42);
    for t in 100..140 {
        b.tick(t, vista(t, 0.0).olho, |_, _| true);
    }
    assert_eq!(b.sumidos(), [None; MAX_SUMIDOS]);
}

/// O miolo preto cobre o fundo de perto também (a regra da fumaça, que só escurece de longe, deixava ele cinza).
#[test]
fn miolo_preto_cobre_de_perto() {
    let cfg = BuracoCfg::default();
    let b = um(&cfg);
    let mut l = lote();
    let perto = Vista { tick: 120, parcial: 0.0, olho: PES + DVec3::new(-2.0, 1.0, 0.0) };
    b.desenhar(&perto, 7, &mut l);
    assert!(l.instances.iter().any(|p| p.light[3] >= 250), "algum sprite precisa cobrir o fundo por inteiro de perto");
    // Por último: brilho somado depois apagaria o preto.
    let ult = l.instances.last().unwrap();
    assert_eq!((ult.color[0], ult.color[1], ult.color[2], ult.light[3]), (0, 0, 0, 255));
}

