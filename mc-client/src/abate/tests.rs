use std::collections::HashMap;

use glam::{Mat4, Vec3};
use mc_render::Tex;
use mc_world::mesh::{Geometry, Vertex};

use super::corpo::{Captura, Corpo, Palco, SEGURA_TICKS};
use super::*;

/// Uma caixa 0,6 x 1,8 x 0,6 (como um jogador) com os pés em `pes`.
fn captura(id: i32, pes: Vec3) -> Captura {
    let (a, b) = (pes - Vec3::new(0.3, 0.0, 0.3), pes + Vec3::new(0.3, 1.8, 0.3));
    let c = |x: f32, y: f32, z: f32| Vertex { pos: [x, y, z], uv: [x.fract().abs(), y.fract().abs()], color: [255; 4], light: [240, 0, 255, 9] };
    let mut g = Geometry::default();
    let faces = [
        [c(a.x, a.y, a.z), c(b.x, a.y, a.z), c(b.x, b.y, a.z), c(a.x, b.y, a.z)],
        [c(a.x, a.y, b.z), c(a.x, b.y, b.z), c(b.x, b.y, b.z), c(b.x, a.y, b.z)],
        [c(a.x, a.y, a.z), c(a.x, b.y, a.z), c(a.x, b.y, b.z), c(a.x, a.y, b.z)],
        [c(b.x, a.y, a.z), c(b.x, a.y, b.z), c(b.x, b.y, b.z), c(b.x, b.y, a.z)],
        [c(a.x, b.y, a.z), c(b.x, b.y, a.z), c(b.x, b.y, b.z), c(a.x, b.y, b.z)],
        [c(a.x, a.y, a.z), c(a.x, a.y, b.z), c(b.x, a.y, b.z), c(b.x, a.y, a.z)],
    ];
    for f in faces {
        let base = g.vertices.len() as u32;
        g.vertices.extend_from_slice(&f);
        g.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut geo = HashMap::new();
    geo.insert(Tex::Custom(7), g);
    Captura { id, pos: pes, geo }
}

fn nascer(pino: Option<f32>) -> Nascer {
    Nascer { matador: Vec3::new(0.0, 1.6, -3.0), semente: 42, intensidade: 1, tamanho: 1.0, duracao: 1.0, pino }
}

fn vista() -> Vista {
    let olho = Vec3::new(0.0, 1.6, -4.0);
    Vista::da_visao(0.5, olho, &Mat4::look_at_rh(olho, Vec3::new(0.0, 1.0, 0.0), Vec3::Y), 1.0)
}

/// Chão sólido em y < 0.
fn chao(_x: i32, y: i32, _z: i32) -> bool {
    y < 0
}

fn lote_ok(l: &AbateLote) {
    assert_eq!(l.indices.len() % 3, 0);
    assert!(l.indices.iter().all(|&i| (i as usize) < l.verts.len()), "índice fora dos vértices");
    let total: u32 = l.desenhos.iter().map(|d| d.indices.end - d.indices.start).sum();
    assert_eq!(total as usize, l.indices.len(), "os desenhos cobrem todos os índices");
    assert!(l.verts.iter().all(|v| v.pos.iter().all(|x| x.is_finite()) && v.info.iter().all(|x| x.is_finite())), "vértice com NaN");
}

/// Roda o estilo até o fim desenhando a cada tick; devolve o maior número de vértices num quadro.
fn rodar(estilo: Estilo) -> usize {
    let corpo = Corpo::da_captura(&captura(1, Vec3::ZERO)).unwrap();
    let mut e = criar(estilo, corpo, &nascer(None));
    let mut lote = AbateLote::default();
    let mut maior = 0;
    for _ in 0..400 {
        if e.acabou() {
            return maior;
        }
        e.tick(&chao);
        lote.limpar();
        e.desenhar(&vista(), &mut lote);
        lote_ok(&lote);
        maior = maior.max(lote.verts.len());
    }
    panic!("{estilo:?} não acabou em 20 s");
}

#[test]
fn todos_os_estilos_desenham_e_acabam() {
    for estilo in Estilo::TODOS {
        assert!(rodar(estilo) > 0, "{estilo:?} não desenhou nada");
    }
}

#[test]
fn cacos_caem_e_param_no_chao() {
    let corpo = Corpo::da_captura(&captura(1, Vec3::ZERO)).unwrap();
    let mut v = vidro::Vidro::novo(corpo, &nascer(None));
    for _ in 0..50 {
        v.tick(&chao);
    }
    let mut lote = AbateLote::default();
    v.desenhar(&vista(), &mut lote);
    let ys: Vec<f32> = lote.verts.iter().map(|x| x.pos[1]).collect();
    assert!(!ys.is_empty());
    // Nenhum caco atravessa o chão e a maioria já desceu.
    assert!(ys.iter().all(|&y| y > -0.1), "caco abaixo do chão");
    let baixos = ys.iter().filter(|&&y| y < 0.3).count();
    assert!(baixos * 2 > ys.len(), "os cacos não caíram: {baixos} de {}", ys.len());
}

#[test]
fn pino_prende_a_idade() {
    let corpo = Corpo::da_captura(&captura(1, Vec3::ZERO)).unwrap();
    let mut e = criar(Estilo::Poeira, corpo, &nascer(Some(1.0)));
    for _ in 0..200 {
        e.tick(&chao);
    }
    assert!(!e.acabou());
    let r = Relogio::novo(2.0, Some(1.0));
    assert_eq!(r.pino, Some(20));
    let mut r = r;
    while r.avancar() {}
    assert_eq!(r.ticks, 20);
    assert!((r.idade(0.3) - 1.0).abs() < 1e-5, "parado: idade fixa, sem interpolar");
}

#[test]
fn relogio_interpola_e_acaba() {
    let mut r = Relogio::novo(1.0, None);
    assert!(r.avancar());
    assert!((r.idade(0.5) - 0.025).abs() < 1e-6);
    while r.avancar() && !r.acabou() {}
    assert!(r.acabou());
}

#[test]
fn golpe_so_vale_dentro_da_janela_e_uma_vez() {
    let mut g = Golpes::default();
    g.golpe(5, 100);
    assert!(!g.abate(6, 101, false), "outro alvo");
    assert!(!g.abate(5, 100 + JANELA_ABATE + 1, false), "golpe velho");
    g.golpe(5, 300);
    assert!(g.abate(5, 310, false));
    assert!(!g.abate(5, 311, false), "o golpe é consumido");
    g.golpe(5, 400);
    assert!(!g.abate(5, 400 + JANELA_SUMIU + 1, true), "sumir longe do golpe não é abate");
    assert!(g.abate(5, 400 + JANELA_SUMIU, true));
}

#[test]
fn morte_sem_golpe_ou_desligado_nao_dispara() {
    let mut a = Abates::default();
    let mut p = Palco::default();
    let cfg = AbateCfg::default();
    assert!(!a.morte(&cfg, &mut p, 9, 10, false, true, glam::DVec3::ZERO), "ninguém bateu");
    a.golpe(9, 10);
    let desligado = AbateCfg { ligado: false, ..cfg };
    assert!(!a.morte(&desligado, &mut p, 9, 11, false, true, glam::DVec3::ZERO));
    assert!(!a.morte(&cfg, &mut p, 9, 11, false, false, glam::DVec3::ZERO), "mob com a opção de mobs desligada");
    assert!(a.morte(&cfg, &mut p, 9, 11, false, true, glam::DVec3::ZERO));
    assert!(p.pedido(9));
    assert!(!a.morte(&cfg, &mut p, 9, 12, true, true, glam::DVec3::ZERO), "já pedido");
}

#[test]
fn captura_vira_efeito_e_respeita_o_teto() {
    let mut a = Abates::default();
    let mut p = Palco::default();
    let cfg = AbateCfg::default();
    for id in 0..(MAX_EFEITOS as i32 + 2) {
        a.disparar(&mut p, id, Estilo::Glitch, Vec3::ZERO, 0, None);
        p.capturar(id, Vec3::ZERO, captura(id, Vec3::ZERO).geo);
        a.receber(&cfg, &mut p);
    }
    assert_eq!(a.efeitos_vivos(), MAX_EFEITOS);
    assert!(a.desenhar(&vista()).is_some());
    a.limpar(&mut p);
    assert!(!a.ativo());
}

#[test]
fn pedido_esquecido_depois_da_validade() {
    let mut a = Abates::default();
    let mut p = Palco::default();
    a.disparar(&mut p, 3, Estilo::Vidro, Vec3::ZERO, 0, None);
    a.tick(&mut p, PEDIDO_VALIDADE + 1, &chao);
    assert!(!a.ativo());
    assert!(!p.pedido(3));
}

#[test]
fn segurado_sai_sem_desenho_e_no_limpar() {
    let mut p = Palco::default();
    p.pedir(4);
    assert!(p.segurar(4));
    assert_eq!(p.liberado(), None, "ainda esperando o desenho");
    for t in 0..u64::from(SEGURA_TICKS) {
        p.tick(t);
    }
    assert_eq!(p.liberado(), Some(4), "fora da vista: sai logo");
    assert!(!p.pedido(4));
    p.pedir(5);
    p.segurar(5);
    p.limpar();
    assert_eq!(p.liberado(), Some(5), "desligar não deixa fantasma na lista");
}

#[test]
fn corpo_segue_escondido_depois_do_efeito() {
    let mut a = Abates::default();
    let mut p = Palco::default();
    a.disparar(&mut p, 7, Estilo::Glitch, Vec3::ZERO, 0, None);
    p.capturar(7, Vec3::ZERO, captura(7, Vec3::ZERO).geo);
    a.receber(&AbateCfg::default(), &mut p);
    let mut t = 0;
    while a.ativo() {
        t += 1;
        a.tick(&mut p, t, &chao);
    }
    assert!(p.oculto(7, Vec3::ZERO), "o tombo da morte do jogo não reaparece");
    a.tick(&mut p, t + OCULTO_DEPOIS, &chao);
    assert!(!p.oculto(7, Vec3::ZERO));
}

#[test]
fn vidro_sem_orcamento_nao_perde_triangulo() {
    let corpo = Corpo::da_captura(&captura(1, Vec3::ZERO)).unwrap();
    let area: f32 = corpo.tris.iter().map(|t| t.area()).sum();
    let n = Nascer { tamanho: ESCALA_MIN as f32, intensidade: 2, ..nascer(None) };
    let v = vidro::Vidro::novo(corpo, &n);
    assert!((v.area_cacos() - area).abs() < area * 1e-3, "{} de {area}", v.area_cacos());
}

#[test]
fn spec_de_teste() {
    let s = teste_spec("vidro:1.2, poeira ,glitch:x,supernova:-1,nada");
    assert_eq!(s, vec![(Estilo::Vidro, Some(1.2)), (Estilo::Poeira, None), (Estilo::Glitch, None), (Estilo::Supernova, None)]);
}

#[test]
fn supernova_ilumina_no_estouro() {
    let corpo = Corpo::da_captura(&captura(1, Vec3::ZERO)).unwrap();
    let mut e = criar(Estilo::Supernova, corpo, &nascer(Some(1.5)));
    for _ in 0..40 {
        e.tick(&chao);
    }
    let l = e.luz(&vista()).expect("luz no estouro");
    assert!(l.cor[0] > 1.0);
}

#[test]
fn cfg_le_o_arquivo_e_limita() {
    use crate::lzcfg::LzConfig;
    assert_eq!(AbateCfg::from(&LzConfig::parse("")), AbateCfg::default());
    let txt = "mod_abates {\n    B:enabled=false\n    I:estilo=5\n    I:intensidade=9\n    D:tamanho=9.0\n    D:duracao=0.7\n    B:mobs=true\n}\n";
    let c = AbateCfg::from(&LzConfig::parse(txt));
    assert!(!c.ligado && c.estilo.is_none() && c.intensidade == 2 && c.mobs);
    assert_eq!(c.tamanho, ESCALA_MAX as f32);
    assert!((c.duracao - 0.7).abs() < 1e-6);
    let c = AbateCfg::from(&LzConfig::parse("mod_abates {\n    I:estilo=2\n}\n"));
    assert_eq!(c.estilo, Some(Estilo::Glitch));
    let c = AbateCfg::from(&LzConfig::parse("mod_abates {\n    I:estilo=4\n}\n"));
    assert_eq!(c.estilo, Some(Estilo::Agua));
}

/// O menu e o cfg falam a mesma língua: as opções do RSHIFT existem com os nomes que `AbateCfg::from` lê.
#[test]
fn opcoes_do_menu_batem_com_o_cfg() {
    let chaves: Vec<String> = crate::lzopts::module_options("abates")
        .iter()
        .filter_map(|o| match &o.src {
            crate::lzopts::Src::Cfg { cat, key, .. } if cat == CAT => Some(key.clone()),
            _ => None,
        })
        .collect();
    for k in ["estilo", "intensidade", "tamanho", "duracao", "mobs"] {
        assert!(chaves.iter().any(|c| c == k), "falta {k} no menu: {chaves:?}");
    }
    let m = crate::lzmenu::MODULES.iter().find(|m| m.id == "abates").expect("módulo no RSHIFT");
    assert_eq!((m.cat, m.cfg), ("Visual", (CAT, "enabled", true)));
    assert_eq!(ESTILOS.len(), DESCRICOES.len());
    assert_eq!(ESTILOS.len(), Estilo::TODOS.len() + 1, "o último é o Aleatório");
}
