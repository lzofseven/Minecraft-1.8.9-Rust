//! Animações de abate do LzTweaks (vidro, poeira, glitch e supernova): um passe próprio por cima do mundo, antes da
//! mão. O cliente monta as malhas do quadro (os cacos, os grãos, o corpo capturado, os brilhos) num [`AbateLote`];
//! aqui elas viram três camadas:
//!
//! 1. **sólido** (profundidade testada e gravada): o corpo e os cacos, com o `modo` de cada vértice escolhendo o
//!    sombreamento (gelo e espelho, dissolução em poeira, glitch, estrela incandescente). Os cacos leem uma cópia do
//!    quadro: o reflexo do cenário (raio refletido projetado na tela) e o que se vê através do vidro.
//! 2. **brilho** (alfa pré-multiplicado, sem gravar profundidade): sprites procedurais (brilho, anel, estrela,
//!    risco, névoa), a casca da supernova e os fantasmas RGB do glitch. Nada de atlas: as formas saem do shader.
//! 3. **tela**: a corrupção do glitch sobre a região da vítima (fatias deslocadas, RGB separado, macroblocos),
//!    lida de uma segunda cópia do quadro, já com o corpo.
//!
//! Sem `COPY_SRC` na superfície os cacos refletem uma cor de céu e a corrupção de tela não roda.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use crate::renderer::Tex;

/// Um vértice do passe (lista de triângulos indexada, como o `Geometry` do mundo).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbateVertice {
    /// Posição no mundo (mesmo espaço das entidades).
    pub pos: [f32; 3],
    /// UV na textura do desenho (a skin); nos sprites, ignorada.
    pub uv: [f32; 2],
    /// Normal da face (snorm, `w` livre).
    pub normal: [i8; 4],
    /// Cor rgba (nos sprites, a cor e o alfa do brilho).
    pub cor: [u8; 4],
    /// Céu, bloco (0..255 = 0..15), brilho do `getBrightness` (255 = 1) e 0: como `Vertex::light`.
    pub luz: [u8; 4],
    /// Parâmetros do modo (ver as constantes `MODO_*`).
    pub info: [f32; 4],
    /// Mais quatro parâmetros em 0..1 (unorm).
    pub info2: [u8; 4],
    /// Modo nos 8 bits baixos; nos sprites, a forma nos bits 8..15 (`FORMA_*`).
    pub modo: u32,
}

/// Caco de vidro (sólido). `info` = baricêntricas (xyz) e quanto a rachadura dele já aparece (w);
/// `info2` = gelo, espelho, sumiço (pontilhado) e semente. `LATERAL` nas faces da espessura.
pub const MODO_CACO: u32 = 1;
/// Corpo se desfazendo em poeira (sólido). `info` = altura relativa (0 pés, 1 cabeça), frente da dissolução,
/// cinza (0..1) e largura da brasa; `info2.x` = semente.
pub const MODO_POEIRA: u32 = 2;
/// Grão de poeira (sólido, quadrado virado para a câmera). `info` = canto (xy em -1..1), vida (0..1) e cinza;
/// a `uv` é a do ponto da skin de onde ele saiu (a mesma nos quatro cantos).
pub const MODO_GRAO: u32 = 3;
/// Corpo corrompido (sólido). `info` = tempo (s), força (0..1), semente e quanto já foi esmagado no corte final.
pub const MODO_GLITCH: u32 = 4;
/// Fantasma RGB do glitch (brilho). `info` = tempo, força, deslocamento na tela (zw, em NDC); a cor é o canal.
pub const MODO_FANTASMA: u32 = 5;
/// Corpo incandescente da supernova (sólido). `info` = calor (0..1), pulso, semente e 0.
pub const MODO_ESTRELA: u32 = 6;
/// Sprite procedural (brilho). `info` = canto (xy em -1..1), calor do miolo e cobertura do fundo;
/// `info2` = espessura (anel), alongamento, 0 e semente.
pub const MODO_SPRITE: u32 = 7;
/// Casca da supernova (brilho, esfera). `info` = progresso (0..1), intensidade, semente e 0.
pub const MODO_CASCA: u32 = 8;
/// Água: o corpo derretendo (`info` = molhado, líquido, idade, sumiço).
pub const MODO_AGUA: u32 = 9;
/// Água: a poça e a mancha molhada (`info` = espessura, raio relativo, seca, sumiço); camada de brilho.
pub const MODO_POCA: u32 = 10;
/// Água: gota esférica (`info.xy` no quadrado, `normal` = direção do movimento).
pub const MODO_GOTA: u32 = 11;
/// Ondas na água do quadro (centro xz, idade, força).
pub const MAX_ONDAS: usize = 24;

/// Bit dos cacos: a face é da espessura (a borda do vidro, que brilha).
pub const LATERAL: u32 = 1 << 16;
/// Sprites: a forma vai nos bits 8..15 do modo.
pub const FORMA_SHIFT: u32 = 8;
pub const FORMA_BRILHO: u32 = 0;
pub const FORMA_ANEL: u32 = 1;
pub const FORMA_ESTRELA: u32 = 2;
pub const FORMA_RISCO: u32 = 3;
pub const FORMA_NEVOA: u32 = 4;
pub const FORMA_FAISCA: u32 = 5;

/// Camada de um desenho.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Camada {
    Solido,
    Brilho,
}

/// Trecho de índices com a mesma textura e camada.
#[derive(Clone, Debug, PartialEq)]
pub struct AbateDesenho {
    pub tex: Tex,
    pub camada: Camada,
    pub indices: Range<u32>,
}

/// Região corrompida pelo glitch: a caixa no mundo (projetada na tela pelo renderer), a força e a semente.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AbateTela {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub forca: f32,
    pub semente: f32,
}

/// Margem (px) em volta da região do glitch projetada na tela.
pub const MARGEM_TELA: f32 = 40.0;

/// No máximo tantas regiões de corrupção por quadro (o uniforme é fixo).
pub const MAX_TELAS: usize = 8;

/// O que o cliente manda a cada quadro. Os vetores são reaproveitados entre quadros (`limpar`).
#[derive(Default, Debug)]
pub struct AbateLote {
    pub verts: Vec<AbateVertice>,
    pub indices: Vec<u32>,
    pub desenhos: Vec<AbateDesenho>,
    pub telas: Vec<AbateTela>,
    /// Tempo em segundos (anima ruídos do shader).
    pub tempo: f32,
    /// Algum desenho lê a cópia do quadro (cacos).
    pub usa_copia: bool,
    /// Ondas das poças: x, z, idade (s) e força (até [`MAX_ONDAS`]).
    pub ondas: Vec<[f32; 4]>,
}

impl AbateLote {
    pub fn limpar(&mut self) {
        self.verts.clear();
        self.indices.clear();
        self.desenhos.clear();
        self.telas.clear();
        self.ondas.clear();
        self.usa_copia = false;
    }

    pub fn vazio(&self) -> bool {
        self.desenhos.is_empty() && self.telas.is_empty()
    }

    /// Começa um trecho: os índices empurrados até o próximo `fechar` vão nele.
    pub fn abrir(&mut self) -> u32 {
        self.indices.len() as u32
    }

    /// Fecha o trecho aberto em `inicio` (vazio não entra); junta com o anterior se for da mesma textura e camada.
    pub fn fechar(&mut self, inicio: u32, tex: Tex, camada: Camada) {
        let fim = self.indices.len() as u32;
        if fim <= inicio {
            return;
        }
        if let Some(d) = self.desenhos.last_mut().filter(|d| d.tex == tex && d.camada == camada && d.indices.end == inicio) {
            d.indices.end = fim;
            return;
        }
        self.desenhos.push(AbateDesenho { tex, camada, indices: inicio..fim });
    }

    /// Triângulo com os vértices dados.
    pub fn tri(&mut self, v: [AbateVertice; 3]) {
        let b = self.verts.len() as u32;
        self.verts.extend_from_slice(&v);
        self.indices.extend_from_slice(&[b, b + 1, b + 2]);
    }

    /// Quadrilátero (0 1 2, 0 2 3).
    pub fn quad(&mut self, v: [AbateVertice; 4]) {
        let b = self.verts.len() as u32;
        self.verts.extend_from_slice(&v);
        self.indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
}

/// WGSL acrescentado ao shader do mundo (usa `Globals`, `tex`, `samp`, `light_at`, `fog_mix` e `bayer4` de lá).
pub const WGSL: &str = r#"
struct AbParams {
    // largura, altura, tempo (s), 1 = a cópia do quadro vale
    tela: vec4<f32>,
    // regiões do glitch: x0, y0, x1, y1 em px
    rets: array<vec4<f32>, 8>,
    // força, semente, 0, 0
    rets2: array<vec4<f32>, 8>,
    // ondas das poças: x, z, idade, força
    ondas: array<vec4<f32>, 24>,
    // quantas ondas valem
    n_ondas: vec4<f32>,
};
@group(1) @binding(0) var<uniform> abp: AbParams;
@group(1) @binding(1) var ab_quadro: texture_2d<f32>;
@group(1) @binding(2) var ab_samp: sampler;

struct AbIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec4<f32>,
    @location(3) cor: vec4<f32>,
    @location(4) luz: vec4<f32>,
    @location(5) info: vec4<f32>,
    @location(6) info2: vec4<f32>,
    @location(7) modo: u32,
};
struct AbOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) cor: vec4<f32>,
    @location(2) wpos: vec3<f32>,
    @location(3) normal: vec3<f32>,
    @location(4) info: vec4<f32>,
    @location(5) info2: vec4<f32>,
    @location(6) @interpolate(flat) modo: u32,
    @location(7) luz: vec3<f32>,
};

@vertex
fn vs_abate(v: AbIn) -> AbOut {
    var o: AbOut;
    o.clip = g.view_proj * vec4<f32>(v.pos, 1.0);
    let m = v.modo & 255u;
    if (m == 5u) {
        // Fantasma: o mesmo corpo deslocado na tela (NDC x w, para não depender da distância).
        o.clip = vec4<f32>(o.clip.xy + v.info.zw * o.clip.w, o.clip.zw);
    }
    o.uv = v.uv;
    o.cor = v.cor;
    o.wpos = v.pos;
    o.normal = v.normal.xyz;
    o.info = v.info;
    o.info2 = v.info2;
    o.modo = v.modo;
    // Como o `vs_main` das entidades: mapa de luz x brilho; nos sólidos, também a sombra da face (a cor).
    let base = light_at(v.luz.x * 15.0, v.luz.y * 15.0) * v.luz.z;
    o.luz = select(base, base * v.cor.rgb, m <= 4u || m == 6u || m == 9u);
    return o;
}

fn ab_hash2(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
fn ab_hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}
fn ab_ruido3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(ab_hash3(i), ab_hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x), mix(ab_hash3(i + vec3<f32>(0.0, 1.0, 0.0)), ab_hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(ab_hash3(i + vec3<f32>(0.0, 0.0, 1.0)), ab_hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x), mix(ab_hash3(i + vec3<f32>(0.0, 1.0, 1.0)), ab_hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}
fn ab_fbm3(p: vec3<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var k = 0; k < 4; k++) {
        s += a * ab_ruido3(q);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        a *= 0.5;
    }
    return s;
}
fn ab_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}
// A cópia do quadro num ponto da tela em px (fora da tela: a borda).
fn ab_quadro_px(p: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(ab_quadro, ab_samp, p / abp.tela.xy, 0.0).rgb;
}
fn ab_neblina(c: vec3<f32>, wpos: vec3<f32>) -> vec3<f32> {
    return fog_mix(c, length(wpos - g.camera.xyz), g.fog, g.fog_color.rgb);
}
fn ab_neblina_k(wpos: vec3<f32>) -> f32 {
    return fog_mix(vec3<f32>(1.0), length(wpos - g.camera.xyz), g.fog, vec3<f32>(0.0)).x;
}

// Céu falso para o reflexo que sai da tela: a cor da neblina clareando para cima.
fn ab_ceu(r: vec3<f32>) -> vec3<f32> {
    let f = g.fog_color.rgb;
    return mix(f * 0.55, min(f * 1.35 + vec3<f32>(0.08, 0.1, 0.14), vec3<f32>(1.0)), clamp(r.y * 0.5 + 0.5, 0.0, 1.0));
}

// ---- Vidro ----
fn ab_caco(i: AbOut) -> vec4<f32> {
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    let lateral = (i.modo & 65536u) != 0u;
    let gelo = i.info2.x;
    let espelho = i.info2.y;
    let sumico = i.info2.z;
    if (sumico > 0.0 && sumico >= bayer4(i.clip.xy)) {
        discard;
    }
    if (t.a < 0.1 && !lateral && espelho < 0.5) {
        discard;
    }
    let v = normalize(i.wpos - g.camera.xyz);
    var n = normalize(i.normal);
    if (dot(n, v) > 0.0) {
        n = -n;
    }
    // A pele congelada: dessatura, puxa para o azul do gelo e ganha geada (pontinhos que acendem).
    let pele = t.rgb * i.luz;
    let l = ab_luma(pele);
    let fria = mix(pele, vec3<f32>(l) * vec3<f32>(0.78, 0.93, 1.12) + vec3<f32>(0.05, 0.11, 0.18) * max(i.luz.b, 0.35), gelo);
    let grao = ab_hash3(floor(i.wpos * 48.0));
    let geada = smoothstep(0.86, 1.0, grao) * gelo * 0.55;
    var corpo = fria + vec3<f32>(0.75, 0.9, 1.0) * geada * max(i.luz.b, 0.4);

    // O espelho: o raio refletido projetado na tela (reflexo do cenário), o fundo visto através com refração,
    // fresnel e o brilho especular de um sol alto.
    let px = i.clip.xy;
    let r = reflect(v, n);
    var refl = ab_ceu(r);
    if (abp.tela.w > 0.5) {
        let alvo = g.view_proj * vec4<f32>(i.wpos + r * 3.0, 1.0);
        if (alvo.w > 0.05) {
            let ndc = alvo.xy / alvo.w;
            let q = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * abp.tela.xy;
            let dentro = 1.0 - smoothstep(0.85, 1.05, max(abs(ndc.x), abs(ndc.y)));
            refl = mix(refl, ab_quadro_px(q), dentro);
        }
    }
    var atras = refl;
    if (abp.tela.w > 0.5) {
        let desvio = n.xy * vec2<f32>(1.0, -1.0) * 14.0;
        atras = vec3<f32>(ab_quadro_px(px + desvio * 1.04).r, ab_quadro_px(px + desvio).g, ab_quadro_px(px + desvio * 0.96).b);
    }
    let cosv = clamp(dot(-v, n), 0.0, 1.0);
    let fresnel = 0.08 + 0.92 * pow(1.0 - cosv, 4.0);
    let sol = normalize(vec3<f32>(0.35, 1.0, 0.25));
    let h = normalize(sol - v);
    let spec = pow(max(dot(n, h), 0.0), 90.0) * 2.2 + pow(max(dot(n, h), 0.0), 12.0) * 0.18;
    // O vidro guarda um pouco da cor da pele (o caco é um pedaço da vítima espelhada).
    let tinta = mix(vec3<f32>(0.82, 0.93, 1.0), clamp(fria * 1.6, vec3<f32>(0.0), vec3<f32>(1.0)), 0.35);
    var vidro = mix(atras * tinta, refl, fresnel) + vec3<f32>(spec) * max(g.lightmap[255].r, 0.35);
    if (lateral) {
        vidro = mix(vidro, vec3<f32>(0.85, 0.97, 1.0), 0.55) + vec3<f32>(0.12);
    }
    var c = mix(corpo, vidro, espelho);

    // As rachaduras: as arestas do próprio caco (baricêntricas), acesas conforme a frente passou por ele.
    let b = i.info.xyz;
    let e = min(min(b.x, b.y), b.z);
    let w = max(fwidth(e) * 1.4, 0.0001);
    let linha = (1.0 - smoothstep(0.0, w, e)) * i.info.w;
    let brilho_linha = 0.5 + 0.5 * sin(abp.tela.z * 18.0 + dot(i.wpos, vec3<f32>(9.0, 13.0, 7.0)));
    c = mix(c, vec3<f32>(0.92, 0.98, 1.0) * (0.85 + 0.3 * brilho_linha), linha * (1.0 - espelho * 0.6));
    return vec4<f32>(ab_neblina(c, i.wpos), 1.0);
}

// ---- Poeira ----
// A cor de cinza de um pedaço de skin: guarda um pouco do claro e escuro dela, num cinza quente de cinzas.
fn ab_cinza(l: f32, luz: vec3<f32>) -> vec3<f32> {
    return mix(vec3<f32>(0.5, 0.48, 0.46), vec3<f32>(0.84, 0.82, 0.78), l) * max(luz.b, 0.35);
}

fn ab_poeira(i: AbOut) -> vec4<f32> {
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    if (t.a < 0.1) {
        discard;
    }
    // Cada pixel da skin (64x64) vira um grão: some inteiro quando a frente passa, com um pouco de sorte.
    let celula = floor(i.uv * 64.0);
    let sorte = ab_hash2(celula + vec2<f32>(i.info2.x * 97.0, 13.0));
    let d = i.info.x + (sorte - 0.5) * 0.22;
    let frente = i.info.y;
    if (d > frente) {
        discard;
    }
    let pele = t.rgb * i.luz;
    let l = ab_luma(pele);
    let cinza = i.info.z;
    var c = mix(pele, ab_cinza(l, i.luz), cinza);
    // Rachaduras finas de cinza escura subindo antes de soltar.
    let fissura = smoothstep(0.82, 0.95, ab_hash2(floor(i.uv * 128.0) + vec2<f32>(3.0, i.info2.x * 31.0))) * cinza * 0.35;
    c = c * (1.0 - fissura);
    // A borda que se desfaz: cinza clara e seca, quase branca na beirada (sem fogo).
    let borda = i.info.w;
    let k = 1.0 - smoothstep(0.0, borda, frente - d);
    c = mix(c, vec3<f32>(0.93, 0.91, 0.87) * max(i.luz.b, 0.5), k * 0.75);
    return vec4<f32>(ab_neblina(c, i.wpos), 1.0);
}

fn ab_grao(i: AbOut) -> vec4<f32> {
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    if (t.a < 0.1) {
        discard;
    }
    let vida = i.info.z;
    let q = i.info.xy;
    // Grão quadrado de cantos gastos, pontilhado conforme some.
    let r = max(abs(q.x), abs(q.y)) + 0.25 * min(abs(q.x), abs(q.y));
    let cobre = (1.0 - smoothstep(0.82, 1.0, r)) * (1.0 - smoothstep(0.55, 1.0, vida));
    if (cobre <= bayer4(i.clip.xy)) {
        discard;
    }
    let pele = t.rgb * i.luz;
    let l = ab_luma(pele);
    var c = mix(pele, ab_cinza(l, i.luz), i.info.w);
    // Recém-solto ainda tem a cor clara da borda; depois esmaece para a cinza.
    let novo = 1.0 - smoothstep(0.0, 0.15, vida);
    c = mix(c, vec3<f32>(0.93, 0.91, 0.87) * max(i.luz.b, 0.5), novo * 0.6);
    return vec4<f32>(ab_neblina(c, i.wpos), 1.0);
}

// ---- Glitch ----
fn ab_glitch(i: AbOut) -> vec4<f32> {
    let tempo = i.info.x;
    let forca = i.info.y;
    let semente = i.info.z;
    let passo = floor(tempo * 24.0);
    let px = i.clip.xy;
    // Fatias horizontais da tela: algumas puxam a textura de lado (a skin "escorrega").
    let fatia = floor(px.y / 5.0);
    let h = ab_hash2(vec2<f32>(fatia, passo + semente));
    var uv = i.uv;
    if (h > 1.0 - 0.3 * forca) {
        uv.x += (ab_hash2(vec2<f32>(fatia, passo * 1.7)) - 0.5) * 0.18 * forca;
    }
    let t = textureSampleLevel(tex, samp, uv, 0.0);
    if (t.a < 0.1) {
        discard;
    }
    // Macroblocos que falham: buraco, cor invertida ou canal puro.
    let bloco = floor(px / vec2<f32>(22.0, 11.0));
    let hb = ab_hash2(bloco + vec2<f32>(passo, semente * 7.0));
    if (hb > 1.0 - 0.12 * forca) {
        discard;
    }
    var c = t.rgb * i.luz;
    // Posterizado (4 níveis), como compressão estourada.
    c = floor(c * 4.0 + 0.5) / 4.0;
    if (hb > 1.0 - 0.3 * forca) {
        let qual = ab_hash2(bloco * 1.3 + vec2<f32>(passo));
        if (qual < 0.33) {
            c = vec3<f32>(1.0) - c;
        } else if (qual < 0.66) {
            c = vec3<f32>(c.r * 1.6, 0.0, c.b * 1.6);
        } else {
            c = vec3<f32>(0.0, c.g * 1.5, c.b * 1.7);
        }
    }
    // Varredura: linhas escuras alternadas e uma faixa clara correndo para baixo.
    let linha = select(1.0, 0.72, (u32(px.y) & 1u) == 1u);
    let faixa = 1.0 - smoothstep(0.0, 18.0, abs(fract(tempo * 0.9 + semente) * abp.tela.y - px.y));
    c = c * linha + vec3<f32>(0.25, 0.9, 1.0) * faixa * 0.35 * forca;
    // No corte final o corpo estoura para o branco.
    c = mix(c, vec3<f32>(1.0), i.info.w);
    return vec4<f32>(c, 1.0);
}

fn ab_fantasma(i: AbOut) -> vec4<f32> {
    let tempo = i.info.x;
    let forca = i.info.y;
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    // Rasgado: só algumas fatias do fantasma aparecem em cada passo.
    let passo = floor(tempo * 24.0);
    let fatia = floor(i.clip.y / 7.0);
    let vis = step(0.35, ab_hash2(vec2<f32>(fatia, passo)));
    let a = select(0.0, 1.0, t.a >= 0.1) * vis * forca * i.cor.a;
    if (a < 0.004) {
        discard;
    }
    let c = t.rgb * i.cor.rgb * max(i.luz, vec3<f32>(0.4)) * 0.9;
    return vec4<f32>(c * a, 0.0);
}

// ---- Supernova ----
fn ab_estrela(i: AbOut) -> vec4<f32> {
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    if (t.a < 0.1) {
        discard;
    }
    let calor = i.info.x;
    let pulso = i.info.y;
    let pele = t.rgb * i.luz;
    // Veias de lava abrindo na pele: o ruído por pixel da skin passa de um limiar que cai com o calor.
    let celula = floor(i.uv * 64.0);
    let veia = smoothstep(1.0 - calor * 0.9, 1.0 - calor * 0.9 + 0.08, ab_ruido3(vec3<f32>(celula * 0.35, i.info.z * 5.0 + abp.tela.z * 0.6)));
    // Laranja quase o aquecimento todo; o branco só no fim.
    let quente = mix(vec3<f32>(1.0, 0.35, 0.08), vec3<f32>(1.0, 0.95, 0.8), pow(calor, 5.0));
    var c = mix(pele * (1.0 - calor * 0.5), quente * (1.1 + 0.6 * pulso), max(veia, pow(calor, 4.0)));
    // A borda do corpo acende primeiro (o fresnel da silhueta).
    let v = normalize(i.wpos - g.camera.xyz);
    let borda = pow(1.0 - clamp(abs(dot(normalize(i.normal), v)), 0.0, 1.0), 2.0);
    c += vec3<f32>(1.0, 0.55, 0.2) * borda * calor * 1.2;
    return vec4<f32>(c, 1.0);
}

fn ab_sprite(i: AbOut) -> vec4<f32> {
    let q = i.info.xy;
    let forma = (i.modo >> 8u) & 255u;
    let r = length(q);
    var a = 0.0;
    var miolo = 0.0;
    if (forma == 0u) {
        a = exp(-r * r * 4.5);
        miolo = exp(-r * r * 22.0);
    } else if (forma == 1u) {
        let esp = max(i.info2.x, 0.02);
        let d = (r - 0.78) / esp;
        a = exp(-d * d) * (1.0 - smoothstep(0.96, 1.0, r));
        miolo = exp(-d * d * 6.0);
    } else if (forma == 2u) {
        let raios = exp(-abs(q.x) * 30.0) * exp(-abs(q.y) * 1.8) + exp(-abs(q.y) * 30.0) * exp(-abs(q.x) * 1.8);
        let d1 = (q.x + q.y) * 0.7071;
        let d2 = (q.x - q.y) * 0.7071;
        let diag = exp(-abs(d1) * 40.0) * exp(-abs(d2) * 3.5) + exp(-abs(d2) * 40.0) * exp(-abs(d1) * 3.5);
        a = min(exp(-r * r * 9.0) + raios * 0.9 + diag * 0.4, 1.0) * (1.0 - smoothstep(0.85, 1.0, r));
        miolo = exp(-r * r * 40.0);
    } else if (forma == 3u) {
        // Risco: x vai da cauda (-1) à cabeça (1).
        let corpo = exp(-q.y * q.y * 14.0);
        let ao_longo = smoothstep(-1.0, 0.4, q.x) * (1.0 - smoothstep(0.75, 1.0, q.x));
        a = corpo * ao_longo;
        miolo = exp(-q.y * q.y * 60.0) * smoothstep(0.2, 0.9, q.x);
    } else if (forma == 4u) {
        let s = i.info2.w * 61.0;
        let n = ab_fbm3(vec3<f32>(q * 1.6 + vec2<f32>(s, s * 0.37), abp.tela.z * 0.25 + s));
        a = smoothstep(0.32, 0.75, n) * (1.0 - smoothstep(0.35, 1.0, r));
        miolo = 0.0;
    } else {
        // Faísca: um losango fino e muito quente.
        let d = abs(q.x) * 0.35 + abs(q.y) * 1.8;
        a = 1.0 - smoothstep(0.0, 1.0, d);
        miolo = 1.0 - smoothstep(0.0, 0.5, d);
    }
    a *= i.cor.a;
    if (a < 0.003) {
        discard;
    }
    let k = ab_neblina_k(i.wpos);
    let rgb = mix(i.cor.rgb, vec3<f32>(1.0), clamp(miolo * i.info.z, 0.0, 1.0));
    return vec4<f32>(rgb * a * k, a * i.info.w * k);
}

fn ab_casca(i: AbOut) -> vec4<f32> {
    let prog = i.info.x;
    let forca = i.info.y;
    let v = normalize(i.wpos - g.camera.xyz);
    let n = normalize(i.normal);
    let borda = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.2);
    // Gás da nebulosa: ruído na direção da normal, rolando com o tempo; filamentos pelo ruído dobrado.
    let p = n * 2.6 + vec3<f32>(i.info.z * 13.0, prog * 1.5, 0.0);
    let nb = ab_fbm3(p);
    let fil = 1.0 - abs(ab_fbm3(p * 2.1 + vec3<f32>(4.0)) * 2.0 - 1.0);
    let gas = smoothstep(0.3, 0.85, nb) * 0.7 + pow(fil, 6.0) * 0.8;
    let quente = vec3<f32>(1.0, 0.92, 0.8);
    let meio = mix(vec3<f32>(0.35, 0.85, 1.0), vec3<f32>(1.0, 0.35, 0.75), nb);
    let cor = mix(quente, meio * i.cor.rgb * 1.4, smoothstep(0.0, 0.35, prog));
    let some = pow(1.0 - prog, 1.4);
    let a = clamp((borda * 1.2 + 0.08) * (0.35 + gas) * some * forca, 0.0, 1.0);
    if (a < 0.003) {
        discard;
    }
    let k = ab_neblina_k(i.wpos);
    return vec4<f32>(cor * a * k, 0.0);
}

// ---- Água ----
// Um ponto do mundo na tela (px); z < 0 = atrás da câmera.
fn ab_tela_de(p: vec3<f32>) -> vec3<f32> {
    let c = g.view_proj * vec4<f32>(p, 1.0);
    if (c.w <= 0.05) {
        return vec3<f32>(0.0, 0.0, -1.0);
    }
    let ndc = c.xy / c.w;
    return vec3<f32>(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * abp.tela.xy, 1.0 - smoothstep(0.85, 1.05, max(abs(ndc.x), abs(ndc.y))));
}
// O reflexo: o raio refletido levado `dist` blocos e projetado na tela; o que sai da tela vira céu falso.
fn ab_ceu_agua(r: vec3<f32>) -> vec3<f32> {
    let f = g.fog_color.rgb;
    let alto = f * vec3<f32>(0.55, 0.68, 0.95);
    return mix(f * 0.5, mix(f * 1.05, alto, smoothstep(0.05, 0.6, r.y)), smoothstep(-0.2, 0.02, r.y));
}
fn ab_reflexo(wpos: vec3<f32>, r: vec3<f32>, dist: f32) -> vec3<f32> {
    var c = ab_ceu_agua(r);
    if (abp.tela.w > 0.5) {
        let q = ab_tela_de(wpos + r * dist);
        if (q.z > 0.0) {
            c = mix(c, ab_quadro_px(q.xy), q.z);
        }
    }
    return c;
}
// O fundo visto através da água: o raio refratado (água 1,33) desviado `prof` blocos; dispersão leve.
fn ab_refracao(wpos: vec3<f32>, v: vec3<f32>, n: vec3<f32>, prof: f32, px: vec2<f32>) -> vec3<f32> {
    if (abp.tela.w < 0.5) {
        return g.fog_color.rgb * 0.6;
    }
    let rf = refract(v, n, 0.752);
    let q = ab_tela_de(wpos + (rf - v) * prof);
    var alvo = px;
    if (q.z > 0.0) {
        alvo = mix(px, q.xy, q.z);
    }
    let d = alvo - px;
    return vec3<f32>(ab_quadro_px(px + d * 1.03).r, ab_quadro_px(px + d).g, ab_quadro_px(px + d * 0.97).b);
}
// Fresnel de Schlick da água (F0 = 0,02).
fn ab_fresnel_agua(cosv: f32) -> f32 {
    return 0.02 + 0.98 * pow(1.0 - clamp(cosv, 0.0, 1.0), 5.0);
}
// Brilho do sol na água: núcleo fino e um halo largo, só de dia (lightmap do céu).
fn ab_sol_agua(n: vec3<f32>, v: vec3<f32>, ceu: f32) -> f32 {
    let sol = normalize(vec3<f32>(0.35, 1.0, 0.25));
    let hv = normalize(sol - v);
    let d = max(dot(n, hv), 0.0);
    return (pow(d, 900.0) * 4.0 + pow(d, 120.0) * 0.12) * max(g.lightmap[255].r, 0.3) * ceu;
}
// A altura das ondas das poças num ponto (xz): pacotes que correm em anel, somem com a idade e a distância.
fn ab_ondas_grad(p: vec2<f32>) -> vec2<f32> {
    var gr = vec2<f32>(0.0);
    let n = u32(abp.n_ondas.x);
    for (var k = 0u; k < n; k++) {
        let o = abp.ondas[k];
        let d = p - o.xy;
        let r = length(d) + 1e-4;
        let frente = 0.03 + o.z * 0.6;
        let x = r - frente;
        let env = exp(-x * x * 110.0) * exp(-o.z * 1.5) * o.w * 1.8 / (1.0 + r * 2.0);
        // Derivada de um pacote de três cristas (o anel tem largura, não é uma linha).
        gr += (d / r) * cos(x * 70.0) * env;
    }
    return gr;
}
// A superfície viva: ruído suave escorrendo (normal perturbada) com força `a`.
fn ab_ondulacao(p: vec3<f32>, a: f32) -> vec3<f32> {
    let e = 0.02;
    let h0 = ab_ruido3(p);
    return vec3<f32>(ab_ruido3(p + vec3<f32>(e, 0.0, 0.0)) - h0, ab_ruido3(p + vec3<f32>(0.0, e, 0.0)) - h0, ab_ruido3(p + vec3<f32>(0.0, 0.0, e)) - h0) / e * a;
}

fn ab_agua_corpo(i: AbOut) -> vec4<f32> {
    let molhado = i.info.x;
    let liquido = i.info.y;
    let idade = i.info.z;
    let some = i.info.w;
    if (some > 0.0 && some >= bayer4(i.clip.xy)) {
        discard;
    }
    let t = textureSampleLevel(tex, samp, i.uv, 0.0);
    if (t.a < 0.1 && liquido < 0.5) {
        discard;
    }
    let v = normalize(i.wpos - g.camera.xyz);
    var n = normalize(i.normal);
    if (dot(n, v) > 0.0) {
        n = -n;
    }
    // Água escorrendo: o ruído desce com o tempo (filetes verticais, mais finos que largos).
    let s = i.info2.x * 37.0;
    let fluxo = vec3<f32>(i.wpos.x * 9.0 + s, i.wpos.y * 3.5 + idade * 5.5, i.wpos.z * 9.0);
    n = normalize(n + ab_ondulacao(fluxo, 0.06 + 0.12 * liquido) * max(molhado, liquido));
    let px = i.clip.xy;
    let ceu = clamp(max(i.luz.r, i.luz.b) * 1.2, 0.25, 1.0);
    // A pele molhada: mais escura e saturada, com brilho especular afiado.
    let pele = t.rgb * i.luz;
    let l = ab_luma(pele);
    let molhada = mix(pele, clamp(mix(vec3<f32>(l), pele, 1.35) * 0.72, vec3<f32>(0.0), vec3<f32>(1.0)), molhado);
    let cosv = clamp(dot(-v, n), 0.0, 1.0);
    let r = reflect(v, n);
    let refl = ab_reflexo(i.wpos, r, 2.5) * max(ceu, 0.4);
    let sol = ab_sol_agua(n, v, ceu);
    // A água: o fundo refratado, um resto de cor da pele que some conforme vira líquido, fresnel e sol.
    let atras = ab_refracao(i.wpos, v, n, 0.5, px);
    let tinta = mix(clamp(t.rgb * 1.3 + vec3<f32>(0.25), vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.86, 0.95, 1.0), smoothstep(0.2, 0.9, liquido));
    let f = mix(0.06, 1.0, ab_fresnel_agua(cosv));
    // Borda da silhueta mais clara (reflexo rasante), miolo mais transparente.
    let agua = mix(atras * tinta, refl, f) + vec3<f32>(sol);
    var c = mix(molhada + vec3<f32>(sol * 0.6 * molhado) + refl * 0.12 * molhado, agua, liquido);
    return vec4<f32>(ab_neblina(c, i.wpos), 1.0);
}

fn ab_poca(i: AbOut) -> vec4<f32> {
    let espessura = i.info.x;
    let u = i.info.y;
    let seca = i.info.z;
    let some = i.info.w;
    let v = normalize(i.wpos - g.camera.xyz);
    let ceu = clamp(max(i.luz.r, i.luz.b) * 1.2, 0.25, 1.0);
    // A mancha molhada (fora da água e o que fica quando seca): escurece o chão, some na beira e no fim.
    let beira = 1.0 - smoothstep(1.0, 1.16, u);
    let mancha = 0.34 * beira * (1.0 - some);
    // A água: some na borda (menisco fino) e conforme seca.
    let agua_k = (1.0 - smoothstep(0.965, 1.0, u)) * (1.0 - smoothstep(0.45, 1.0, seca)) * (1.0 - some);
    if (agua_k < 0.004 && mancha < 0.004) {
        discard;
    }
    var n = normalize(i.normal);
    let gr = ab_ondas_grad(i.wpos.xz);
    let viva = ab_ondulacao(vec3<f32>(i.wpos.x * 5.0, abp.tela.z * 0.35, i.wpos.z * 5.0), 0.018);
    n = normalize(n + vec3<f32>(-gr.x, 0.0, -gr.y) * 0.55 + vec3<f32>(viva.x, 0.0, viva.z));
    let px = i.clip.xy;
    let cosv = clamp(dot(-v, n), 0.0, 1.0);
    let r = reflect(v, n);
    let refl = ab_reflexo(i.wpos, r, 5.0) * max(ceu, 0.35);
    // O chão visto pela lâmina: refratado pelas ondas, escurecido de molhado e levemente azulado onde é funda.
    let fundo = ab_refracao(i.wpos, v, n, 0.6, px);
    // O chão molhado embaixo: bem mais escuro, um pouco dessaturado, frio onde a lâmina é mais funda.
    let funda = clamp(espessura / 0.03, 0.0, 1.0);
    let lf = ab_luma(fundo);
    let chao = mix(fundo, vec3<f32>(lf), 0.25) * mix(vec3<f32>(0.5, 0.5, 0.52), vec3<f32>(0.4, 0.44, 0.5), funda);
    let f = ab_fresnel_agua(cosv);
    // Água parada espelha o céu mesmo vista de cima; rasante vira espelho.
    let fr = clamp(0.3 + f * 2.2, 0.0, 1.0);
    var c = mix(chao, refl, fr) + vec3<f32>(ab_sol_agua(n, v, ceu));
    // Beirada: a lâmina afina e o chão aparece (menos reflexo), com um fio claro de menisco bem fino.
    let fio = smoothstep(0.955, 0.98, u) * (1.0 - smoothstep(0.98, 1.0, u));
    c = mix(c, chao * 1.1, smoothstep(0.88, 0.99, u) * 0.5) + vec3<f32>(0.09, 0.1, 0.11) * fio * max(ceu, 0.4);
    c = ab_neblina(c, i.wpos);
    // Premultiplicado: a água cobre; a mancha só escurece o que está embaixo.
    let a = clamp(agua_k + mancha * (1.0 - agua_k), 0.0, 1.0);
    return vec4<f32>(c * agua_k, a);
}

fn ab_gota(i: AbOut) -> vec4<f32> {
    let q = i.info.xy;
    let r2 = dot(q, q);
    if (r2 > 1.0) {
        discard;
    }
    let paraolho = normalize(g.camera.xyz - i.wpos);
    var ex = normalize(i.normal);
    ex = normalize(ex - paraolho * dot(ex, paraolho));
    let ey = cross(paraolho, ex);
    let z = sqrt(1.0 - r2);
    let n = normalize(ex * q.x + ey * q.y + paraolho * z);
    let v = -paraolho;
    let ceu = clamp(max(i.luz.r, i.luz.b) * 1.2, 0.25, 1.0);
    let px = i.clip.xy;
    // A esfera é uma lente: o fundo aparece invertido e encolhido dentro dela.
    let tam = 1.0 / max(length(fwidth(q)), 1e-3);
    var atras = g.fog_color.rgb * 0.6;
    if (abp.tela.w > 0.5) {
        atras = ab_quadro_px(px - q * tam * 1.6);
    }
    let cosv = clamp(dot(-v, n), 0.0, 1.0);
    let f = ab_fresnel_agua(cosv);
    let refl = ab_reflexo(i.wpos, reflect(v, n), 2.0) * max(ceu, 0.4);
    // Borda escura (reflexão interna) e o brilho do sol.
    let borda = smoothstep(0.55, 1.0, r2);
    var c = mix(atras * vec3<f32>(0.9, 0.97, 1.0) * (1.0 - 0.45 * borda), refl, clamp(f + 0.1, 0.0, 1.0)) + vec3<f32>(ab_sol_agua(n, v, ceu) * 1.3);
    return vec4<f32>(ab_neblina(c, i.wpos), 1.0);
}

@fragment
fn fs_abate_solido(i: AbOut) -> @location(0) vec4<f32> {
    let m = i.modo & 255u;
    if (m == 1u) {
        return ab_caco(i);
    } else if (m == 2u) {
        return ab_poeira(i);
    } else if (m == 3u) {
        return ab_grao(i);
    } else if (m == 4u) {
        return ab_glitch(i);
    } else if (m == 9u) {
        return ab_agua_corpo(i);
    } else if (m == 11u) {
        return ab_gota(i);
    }
    return ab_estrela(i);
}

@fragment
fn fs_abate_brilho(i: AbOut) -> @location(0) vec4<f32> {
    let m = i.modo & 255u;
    if (m == 5u) {
        return ab_fantasma(i);
    } else if (m == 8u) {
        return ab_casca(i);
    } else if (m == 10u) {
        return ab_poca(i);
    }
    return ab_sprite(i);
}

// ---- Corrupção de tela do glitch ----
struct AbTelaOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) k: u32,
};

@vertex
fn vs_abate_tela(@builtin(vertex_index) vi: u32, @builtin(instance_index) k: u32) -> AbTelaOut {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: AbTelaOut;
    o.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.k = k;
    return o;
}

@fragment
fn fs_abate_tela(i: AbTelaOut) -> @location(0) vec4<f32> {
    let ret = abp.rets[i.k];
    let forca = abp.rets2[i.k].x;
    let semente = abp.rets2[i.k].y;
    let px = i.clip.xy;
    let passo = floor(abp.tela.z * 20.0) + semente * 13.0;
    // Peso elíptico em volta da vítima: forte no corpo, nada nas beiradas (a região nunca aparece como retângulo).
    let centro = (ret.xy + ret.zw) * 0.5;
    let meio = max((ret.zw - ret.xy) * 0.5, vec2<f32>(1.0));
    let f = forca * (1.0 - smoothstep(0.55, 1.0, length((px - centro) / meio)));
    let orig = ab_quadro_px(px);
    // Fatias de altura sorteada por passo: só as sorteadas corrompem (o resto fica intacto); parte delas desliza.
    let altura = mix(6.0, 26.0, ab_hash2(vec2<f32>(passo, 3.0)));
    let fatia = floor((px.y + ab_hash2(vec2<f32>(passo, 5.0)) * altura) / altura);
    let hf = ab_hash2(vec2<f32>(fatia, passo));
    var ativo = select(0.0, 1.0, hf > 1.0 - 0.7 * f);
    var desl = 0.0;
    if (hf > 1.0 - 0.45 * f) {
        desl = (ab_hash2(vec2<f32>(fatia * 1.9, passo + 1.0)) - 0.5) * 90.0 * f;
    }
    var q = px + vec2<f32>(desl, 0.0);
    // Macroblocos travados: o bloco inteiro lê um texel só (como um quadro-chave perdido).
    let bloco = floor(px / 16.0);
    if (ab_hash2(bloco + vec2<f32>(passo * 0.7, 9.0)) > 1.0 - 0.1 * f) {
        q = bloco * 16.0 + vec2<f32>(8.0) + vec2<f32>(desl * 0.5, 0.0);
        ativo = 1.0;
    }
    if (ativo == 0.0) {
        return vec4<f32>(orig, 1.0);
    }
    // Separação RGB na horizontal, mais forte nas fatias deslocadas.
    let sep = (3.0 + abs(desl) * 0.12) * f;
    var c = vec3<f32>(ab_quadro_px(q + vec2<f32>(sep, 0.0)).r, ab_quadro_px(q).g, ab_quadro_px(q - vec2<f32>(sep, 0.0)).b);
    // Linhas de varredura e ruído de sinal, só dentro da fatia.
    let linha = select(1.0, 1.0 - 0.22 * f, (u32(px.y) & 1u) == 1u);
    let chuvisco = (ab_hash2(px + vec2<f32>(passo * 17.0)) - 0.5) * 0.12 * f;
    c = c * linha + vec3<f32>(chuvisco);
    return vec4<f32>(mix(orig, c, clamp(f * 1.5, 0.0, 1.0)), 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    tela: [f32; 4],
    rets: [[f32; 4]; MAX_TELAS],
    rets2: [[f32; 4]; MAX_TELAS],
    ondas: [[f32; 4]; MAX_ONDAS],
    n_ondas: [f32; 4],
}

struct Alvos {
    tam: (u32, u32),
    copia: wgpu::Texture,
    bg: wgpu::BindGroup,
}

/// Os pipelines, a cópia do quadro e os buffers do passe (crescem e são reaproveitados).
pub struct AbateFx {
    solido: wgpu::RenderPipeline,
    brilho: wgpu::RenderPipeline,
    tela: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    amostra: wgpu::Sampler,
    params: wgpu::Buffer,
    formato: wgpu::TextureFormat,
    formato_copia: wgpu::TextureFormat,
    alvos: Option<Alvos>,
    vb: Option<wgpu::Buffer>,
    ib: Option<wgpu::Buffer>,
}

/// Uma região de corrupção já na tela (px) e a força.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TelaPx {
    pub ret: [f32; 4],
    pub forca: f32,
    pub semente: f32,
}

/// Projeta a caixa de uma região na tela (`w` x `h`) com uma margem. `None` = toda atrás da câmera ou fora da
/// tela; com algum canto atrás do olho, a tela toda.
pub fn projetar(vp: &glam::Mat4, t: &AbateTela, w: f32, h: f32, margem: f32) -> Option<TelaPx> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut atras = 0;
    for k in 0..8 {
        let p = glam::Vec3::new(
            if k & 1 == 0 { t.min[0] } else { t.max[0] },
            if k & 2 == 0 { t.min[1] } else { t.max[1] },
            if k & 4 == 0 { t.min[2] } else { t.max[2] },
        );
        let c = *vp * p.extend(1.0);
        if c.w <= 0.05 {
            atras += 1;
            continue;
        }
        let (sx, sy) = ((c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h);
        x0 = x0.min(sx);
        y0 = y0.min(sy);
        x1 = x1.max(sx);
        y1 = y1.max(sy);
    }
    // Caixa cortada pelo plano da câmera (vítima colada em você): sem corrupção de tela, só o corpo.
    if atras > 0 {
        return None;
    }
    let ret = [(x0 - margem).max(0.0), (y0 - margem).max(0.0), (x1 + margem).min(w), (y1 + margem).min(h)];
    (ret[2] - ret[0] >= 1.0 && ret[3] - ret[1] >= 1.0).then_some(TelaPx { ret, forca: t.forca, semente: t.semente })
}

impl AbateFx {
    /// `shader`: o do mundo com [`WGSL`] no fim; `mundo` = layout do grupo 0; `formato_copia` o da textura do quadro
    /// e `formato` o da vista em que o mundo é desenhado.
    pub fn new(device: &wgpu::Device, shader: &str, mundo: &wgpu::BindGroupLayout, formato_copia: wgpu::TextureFormat, formato: wgpu::TextureFormat, profundidade: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("abate"), source: wgpu::ShaderSource::Wgsl(shader.into()) });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("abate"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let amostra = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("abate"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("abate"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("abate"), bind_group_layouts: &[mundo, &bgl], push_constant_ranges: &[] });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Snorm8x4, 3 => Unorm8x4, 4 => Unorm8x4, 5 => Float32x4, 6 => Unorm8x4, 7 => Uint32];
        let malha = |fs: &str, grava: bool, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("abate"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_abate"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<AbateVertice>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: formato, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                // Os cacos e os sprites são vistos dos dois lados.
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: profundidade,
                    depth_write_enabled: grava,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let solido = malha("fs_abate_solido", true, None);
        let brilho = malha("fs_abate_brilho", false, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let tela = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("abate tela"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_abate_tela"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_abate_tela"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: formato, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self { solido, brilho, tela, bgl, amostra, params, formato, formato_copia, alvos: None, vb: None, ib: None }
    }

    fn garantir(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.alvos.as_ref().is_some_and(|a| a.tam == (w, h)) {
            return;
        }
        let copia = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("abate cópia"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.formato_copia,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[self.formato],
        });
        // Lida pela vista sem sRGB, como o mundo é gravado (os valores em gama).
        let vista = copia.create_view(&wgpu::TextureViewDescriptor { format: Some(self.formato), ..Default::default() });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("abate"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&vista) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.amostra) },
            ],
        });
        self.alvos = Some(Alvos { tam: (w, h), copia, bg });
    }

    /// Buffer com pelo menos `bytes` (cresce em potências de dois; nunca encolhe).
    fn caber(device: &wgpu::Device, buf: &mut Option<wgpu::Buffer>, bytes: u64, uso: wgpu::BufferUsages, nome: &str) {
        if buf.as_ref().is_some_and(|b| b.size() >= bytes) {
            return;
        }
        *buf = Some(device.create_buffer(&wgpu::BufferDescriptor { label: Some(nome), size: bytes.next_power_of_two().max(4096), usage: uso | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
    }

    /// Roda o passe sobre o quadro (`quadro` é a textura `COPY_SRC` dele, ou `None` sem cópia) desenhando em `alvo`
    /// com a profundidade do mundo. `grupo0` dá o grupo 0 (globals + textura) de cada desenho.
    #[allow(clippy::too_many_arguments)]
    pub fn desenhar<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        lote: &AbateLote,
        telas: &[TelaPx],
        quadro: Option<&wgpu::Texture>,
        alvo: &wgpu::TextureView,
        profundidade: &wgpu::TextureView,
        (w, h): (u32, u32),
        grupo0: impl Fn(Tex) -> Option<&'a wgpu::BindGroup>,
    ) {
        if lote.vazio() || w == 0 || h == 0 {
            return;
        }
        self.garantir(device, w, h);
        let mut p = Params { tela: [w as f32, h as f32, lote.tempo, quadro.is_some() as u32 as f32], rets: [[0.0; 4]; MAX_TELAS], rets2: [[0.0; 4]; MAX_TELAS], ondas: [[0.0; 4]; MAX_ONDAS], n_ondas: [0.0; 4] };
        let n_ondas = lote.ondas.len().min(MAX_ONDAS);
        p.ondas[..n_ondas].copy_from_slice(&lote.ondas[..n_ondas]);
        p.n_ondas[0] = n_ondas as f32;
        let telas = &telas[..telas.len().min(MAX_TELAS)];
        for (k, t) in telas.iter().enumerate() {
            p.rets[k] = t.ret;
            p.rets2[k] = [t.forca, t.semente, 0.0, 0.0];
        }
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let Some(alvos) = &self.alvos else { return };
        let copiar = |enc: &mut wgpu::CommandEncoder| {
            if let Some(q) = quadro {
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: q, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: &alvos.copia, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        };
        if !lote.desenhos.is_empty() && !lote.verts.is_empty() {
            let vb_bytes = std::mem::size_of_val(lote.verts.as_slice()) as u64;
            let ib_bytes = std::mem::size_of_val(lote.indices.as_slice()) as u64;
            Self::caber(device, &mut self.vb, vb_bytes, wgpu::BufferUsages::VERTEX, "abate vértices");
            Self::caber(device, &mut self.ib, ib_bytes, wgpu::BufferUsages::INDEX, "abate índices");
            let (Some(vb), Some(ib)) = (&self.vb, &self.ib) else { return };
            queue.write_buffer(vb, 0, bytemuck::cast_slice(&lote.verts));
            queue.write_buffer(ib, 0, bytemuck::cast_slice(&lote.indices));
            if lote.usa_copia {
                copiar(enc);
            }
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("abate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: alvo, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: profundidade,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(1, &alvos.bg, &[]);
            pass.set_vertex_buffer(0, vb.slice(..vb_bytes));
            pass.set_index_buffer(ib.slice(..ib_bytes), wgpu::IndexFormat::Uint32);
            // Os sólidos primeiro (gravam profundidade), os brilhos por cima.
            for camada in [Camada::Solido, Camada::Brilho] {
                pass.set_pipeline(if camada == Camada::Solido { &self.solido } else { &self.brilho });
                for d in lote.desenhos.iter().filter(|d| d.camada == camada) {
                    if let Some(bg) = grupo0(d.tex) {
                        pass.set_bind_group(0, bg, &[]);
                        pass.draw_indexed(d.indices.clone(), 0, 0..1);
                    }
                }
            }
        }
        if telas.is_empty() || quadro.is_none() {
            return;
        }
        // A corrupção lê o quadro já com o corpo: segunda cópia (os comandos rodam na ordem do encoder).
        copiar(enc);
        let Some(bg0) = grupo0(Tex::Ui) else { return };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("abate tela"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: alvo, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&self.tela);
        pass.set_bind_group(0, bg0, &[]);
        pass.set_bind_group(1, &alvos.bg, &[]);
        for (k, t) in telas.iter().enumerate() {
            let [x0, y0, x1, y1] = t.ret;
            let (x0, y0) = (x0.floor().max(0.0) as u32, y0.floor().max(0.0) as u32);
            let (x1, y1) = ((x1.ceil() as u32).min(w), (y1.ceil() as u32).min(h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.draw(0..3, k as u32..k as u32 + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertice_tem_o_tamanho_do_layout() {
        // 3 + 2 floats, 3 x 4 bytes, 4 floats, 4 bytes e o u32: 56 bytes, alinhados a 4.
        assert_eq!(std::mem::size_of::<AbateVertice>(), 56);
    }

    #[test]
    fn fechar_junta_trechos_seguidos_da_mesma_textura() {
        let mut l = AbateLote::default();
        let v = AbateVertice::default();
        let a = l.abrir();
        l.tri([v; 3]);
        l.fechar(a, Tex::Custom(1), Camada::Solido);
        let b = l.abrir();
        l.quad([v; 4]);
        l.fechar(b, Tex::Custom(1), Camada::Solido);
        let c = l.abrir();
        l.tri([v; 3]);
        l.fechar(c, Tex::Custom(1), Camada::Brilho);
        let d = l.abrir();
        l.fechar(d, Tex::Custom(2), Camada::Brilho);
        assert_eq!(l.desenhos.len(), 2);
        assert_eq!(l.desenhos[0].indices, 0..9);
        assert_eq!(l.desenhos[1].indices, 9..12);
        l.limpar();
        assert!(l.vazio() && l.verts.is_empty() && l.indices.is_empty());
    }

    #[test]
    fn projetar_regiao_na_frente_atras_e_dividida() {
        let vp = glam::Mat4::perspective_rh(70f32.to_radians(), 16.0 / 9.0, 0.05, 64.0) * glam::Mat4::look_to_rh(glam::Vec3::ZERO, glam::Vec3::NEG_Z, glam::Vec3::Y);
        let frente = AbateTela { min: [-0.5, -1.0, -5.5], max: [0.5, 1.0, -4.5], forca: 1.0, semente: 0.0 };
        let p = projetar(&vp, &frente, 1280.0, 720.0, 10.0).expect("na frente");
        assert!(p.ret[0] > 400.0 && p.ret[2] < 880.0 && p.ret[0] < 640.0 && p.ret[2] > 640.0, "{:?}", p.ret);
        let atras = AbateTela { min: [-0.5, -1.0, 4.5], max: [0.5, 1.0, 5.5], ..frente };
        assert!(projetar(&vp, &atras, 1280.0, 720.0, 10.0).is_none());
        let dividida = AbateTela { min: [-0.5, -1.0, -1.0], max: [0.5, 1.0, 1.0], ..frente };
        assert!(projetar(&vp, &dividida, 1280.0, 720.0, 10.0).is_none(), "cortada pela câmera: sem tela cheia");
    }
}
