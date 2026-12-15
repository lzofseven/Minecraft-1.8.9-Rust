//! Vidro líquido para a GUI dos mods: porte do shader do Liquid Glass Studio (iyinchao/liquid-glass-studio, MIT,
//! `src/shaders-wgsl/fragment-main.wgsl` + `lib/sdf.wgsl` + `lib/color.wgsl`), a recriação do Liquid Glass do iOS 26
//! escolhida pelo Lohan. Do original vêm: o retângulo com cantos em superelipse, a refração pela borda
//! (`asin((1 - h/espessura)²)`, Snell com índice 1,4 e `-tan(θt - θi)`), a dispersão por canal (0,98 / 1 / 1,02 × 7),
//! o fresnel e o brilho (glare) em LCH dos dois lados da borda a -45° e a sombra `exp(-d/expand) × 0,6`.
//! Adaptação: o fundo é o quadro até ali (copiado só na região das formas); "nítido" é a cópia e "desfocado" o
//! Kawase duplo em 1/4, misturados por `blur` (o controle Blur do original, cujo padrão é quase nítido).

use bytemuck::{Pod, Zeroable};

/// Uma forma de vidro. A GUI grava em px lógicos; o renderer passa para px físicos (escala `k` em `lens[3]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct GlassShape {
    /// x, y, largura, altura.
    pub rect: [f32; 4],
    /// `u_tint`: rgb em 0..1 e o alfa (quanto da cor entra).
    pub tint: [f32; 4],
    /// raio dos cantos, `shapeRoundness` (expoente da superelipse), `shadowExpand`, `shadowFactor`.
    pub shape: [f32; 4],
    /// `refThickness`, deslocamento máximo da refração (`refDistance` × 1414 × dpr, em px lógicos), quanto do fundo
    /// desfocado entra (0 nítido, 1 desfocado) e `k` (px físicos por px lógico, o `dpr` do original).
    pub lens: [f32; 4],
    /// opacidade (entrada e saída das telas), brilho de toque (`isInteractive`: quanto acende, somado à cor) e o
    /// recorte vertical (y de cima e de baixo; fora dele nada aparece, como o `clip_y` da UI).
    pub extra: [f32; 4],
    /// Multiplicador do brilho da borda (fresnel e glare) das opções do RSHIFT, o teto de luma da tinta adaptativa
    /// (`GlassStyle::luma_max`; 0 = tinta fixa), o mesmo da tinta de baixo e 1 se o vidro de baixo já está desenhado
    /// embaixo (`GlassBase::drawn`).
    pub tune: [f32; 4],
    /// Tinta do vidro de baixo na mesma captura (`GlassStyle::base`; alfa 0 = nenhum), aplicada antes da tinta.
    pub base: [f32; 4],
}

/// Forma pedida pela GUI: o índice do lote da UI em que ela entra e a camada (cada camada nova copia o quadro de
/// novo, com tudo o que a GUI já desenhou por baixo).
#[derive(Clone, Copy, Debug)]
pub struct GlassItem {
    pub at: u32,
    pub layer: u32,
    pub shape: GlassShape,
}

const SHADER: &str = r#"
struct Screen { size: vec4<f32> };
@group(0) @binding(0) var<uniform> scr: Screen;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct FsIn { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FsIn {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsIn;
    o.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

// Kawase duplo (Marius Bjørge, "Bandwidth-efficient rendering"): scr.size.xy = meio texel da origem.
@fragment
fn fs_down(i: FsIn) -> @location(0) vec4<f32> {
    let h = scr.size.xy * 1.5;
    var s = textureSample(src, samp, i.uv) * 4.0;
    s += textureSample(src, samp, i.uv - h);
    s += textureSample(src, samp, i.uv + h);
    s += textureSample(src, samp, i.uv + vec2<f32>(h.x, -h.y));
    s += textureSample(src, samp, i.uv - vec2<f32>(h.x, -h.y));
    return vec4<f32>((s / 8.0).rgb, 1.0);
}

struct GlassIn {
    @location(0) rect: vec4<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) shape: vec4<f32>,
    @location(3) lens: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) tune: vec4<f32>,
    @location(6) base: vec4<f32>,
};
struct GlassOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rect: vec4<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) shape: vec4<f32>,
    @location(3) lens: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) tune: vec4<f32>,
    @location(6) base: vec4<f32>,
};

@group(0) @binding(3) var sharp: texture_2d<f32>;

@vertex
fn vs_glass(@builtin(vertex_index) vi: u32, g: GlassIn) -> GlassOut {
    // Quad da forma com a sombra em volta (3 vezes o `shadowExpand`, mais o deslocamento para baixo).
    let corner = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
    let pad = select(2.0, g.shape.z * 3.0 + 10.0 * g.lens.w, g.shape.w > 0.0);
    let c = corner[vi];
    let p = g.rect.xy - pad + c * (g.rect.zw + pad * 2.0);
    var o: GlassOut;
    o.clip = vec4<f32>(p.x / scr.size.z * 2.0 - 1.0, 1.0 - p.y / scr.size.w * 2.0, 0.0, 1.0);
    o.rect = g.rect;
    o.tint = g.tint;
    o.shape = g.shape;
    o.lens = g.lens;
    o.extra = g.extra;
    o.tune = g.tune;
    o.base = g.base;
    return o;
}

// ---- lib/math.wgsl e lib/sdf.wgsl (só o retângulo; a união com o círculo e o `smin` são da demo) ----

const PI: f32 = 3.14159265359;
const N_R: f32 = 0.98;
const N_G: f32 = 1.0;
const N_B: f32 = 1.02;

fn safeAsin(x: f32) -> f32 {
    return asin(clamp(x, -1.0, 1.0));
}

fn superellipseCornerSDF(p_in: vec2<f32>, r: f32, n: f32) -> f32 {
    let p = abs(p_in);
    let v = pow(pow(p.x, n) + pow(p.y, n), 1.0 / n);
    return v - r;
}

// roundedRectSDF em px físicos, com o centro na origem.
fn roundedRectSDF(p: vec2<f32>, size: vec2<f32>, cr: f32, n: f32) -> f32 {
    let d = abs(p) - size * 0.5;
    if (d.x > -cr && d.y > -cr) {
        let cornerCenter = sign(p) * (size * 0.5 - vec2<f32>(cr));
        return superellipseCornerSDF(p - cornerCenter, cr, n);
    }
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

// ---- lib/color.wgsl ----

const D65_WHITE: vec3<f32> = vec3<f32>(0.95045592705, 1.0, 1.08905775076);
const RGB_TO_XYZ_M_COL0: vec3<f32> = vec3<f32>(0.4124, 0.3576, 0.1805);
const RGB_TO_XYZ_M_COL1: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const RGB_TO_XYZ_M_COL2: vec3<f32> = vec3<f32>(0.0193, 0.1192, 0.9505);
const XYZ_TO_RGB_M_COL0: vec3<f32> = vec3<f32>(3.2406255, -1.537208, -0.4986286);
const XYZ_TO_RGB_M_COL1: vec3<f32> = vec3<f32>(-0.9689307, 1.8757561, 0.0415175);
const XYZ_TO_RGB_M_COL2: vec3<f32> = vec3<f32>(0.0557101, -0.2040211, 1.0569959);

fn UNCOMPAND_SRGB(a: f32) -> f32 {
    if (a > 0.04045) { return pow((a + 0.055) / 1.055, 2.4); }
    return a / 12.92;
}
fn COMPAND_RGB(a: f32) -> f32 {
    if (a <= 0.0031308) { return 12.92 * a; }
    return 1.055 * pow(a, 0.41666666666) - 0.055;
}
fn SRGB_TO_RGB(c: vec3<f32>) -> vec3<f32> { return vec3<f32>(UNCOMPAND_SRGB(c.x), UNCOMPAND_SRGB(c.y), UNCOMPAND_SRGB(c.z)); }
fn RGB_TO_SRGB(c: vec3<f32>) -> vec3<f32> { return vec3<f32>(COMPAND_RGB(c.x), COMPAND_RGB(c.y), COMPAND_RGB(c.z)); }
fn RGB_TO_XYZ(c: vec3<f32>) -> vec3<f32> { return vec3<f32>(dot(c, RGB_TO_XYZ_M_COL0), dot(c, RGB_TO_XYZ_M_COL1), dot(c, RGB_TO_XYZ_M_COL2)); }
fn XYZ_TO_RGB(c: vec3<f32>) -> vec3<f32> { return vec3<f32>(dot(c, XYZ_TO_RGB_M_COL0), dot(c, XYZ_TO_RGB_M_COL1), dot(c, XYZ_TO_RGB_M_COL2)); }
fn XYZ_TO_LAB_F(x: f32) -> f32 {
    if (x > 0.00885645167) { return pow(x, 0.333333333); }
    return 7.78703703704 * x + 0.13793103448;
}
fn SRGB_TO_LCH(srgb: vec3<f32>) -> vec3<f32> {
    let xyz = RGB_TO_XYZ(SRGB_TO_RGB(srgb));
    let s = vec3<f32>(XYZ_TO_LAB_F(xyz.x / D65_WHITE.x), XYZ_TO_LAB_F(xyz.y / D65_WHITE.y), XYZ_TO_LAB_F(xyz.z / D65_WHITE.z));
    let lab = vec3<f32>(116.0 * s.y - 16.0, 500.0 * (s.x - s.y), 200.0 * (s.y - s.z));
    return vec3<f32>(lab.x, sqrt(dot(lab.yz, lab.yz)), atan2(lab.z, lab.y) * 57.2957795131);
}
fn LAB_TO_XYZ_F(x: f32) -> f32 {
    if (x > 0.206897) { return x * x * x; }
    return 0.12841854934 * (x - 0.137931034);
}
fn LCH_TO_SRGB(lch: vec3<f32>) -> vec3<f32> {
    let lab = vec3<f32>(lch.x, lch.y * cos(lch.z * 0.01745329251), lch.y * sin(lch.z * 0.01745329251));
    let w = (lab.x + 16.0) / 116.0;
    let xyz = D65_WHITE * vec3<f32>(LAB_TO_XYZ_F(w + lab.y / 500.0), LAB_TO_XYZ_F(w), LAB_TO_XYZ_F(w - lab.z / 200.0));
    return RGB_TO_SRGB(XYZ_TO_RGB(xyz));
}

fn vec2ToAngle(v: vec2<f32>) -> f32 {
    var angle = atan2(v.y, v.x);
    if (angle < 0.0) { angle += 2.0 * PI; }
    return angle;
}

// Filtro tenda no nível 1/4 (scr.size.xy = 1 texel dele): suaviza a ampliação e completa o desfoque.
fn tent(uv: vec2<f32>) -> vec3<f32> {
    let t = scr.size.xy;
    var c = textureSampleLevel(src, samp, uv, 0.0).rgb * 4.0;
    c += textureSampleLevel(src, samp, uv + vec2<f32>(t.x, t.y), 0.0).rgb;
    c += textureSampleLevel(src, samp, uv + vec2<f32>(-t.x, t.y), 0.0).rgb;
    c += textureSampleLevel(src, samp, uv + vec2<f32>(t.x, -t.y), 0.0).rgb;
    c += textureSampleLevel(src, samp, uv + vec2<f32>(-t.x, -t.y), 0.0).rgb;
    return c / 8.0;
}

// Fundo: o nítido (a cópia) misturado com o desfocado (1/4 com o filtro tenda) por `mixRate`.
fn bg(uv: vec2<f32>, mixRate: f32) -> vec3<f32> {
    let a = textureSampleLevel(sharp, samp, uv, 0.0).rgb;
    if (mixRate <= 0.001) { return a; }
    return mix(a, tent(uv), mixRate);
}

// getTextureDispersion: cada canal com o próprio deslocamento.
fn getTextureDispersion(uv: vec2<f32>, mixRate: f32, offset: vec2<f32>, factor: f32) -> vec3<f32> {
    let r = bg(uv + offset * (1.0 - (N_R - 1.0) * factor), mixRate).r;
    let g = bg(uv + offset * (1.0 - (N_G - 1.0) * factor), mixRate).g;
    let b = bg(uv + offset * (1.0 - (N_B - 1.0) * factor), mixRate).b;
    return vec3<f32>(r, g, b);
}

// Padrões do Liquid Glass Studio (Controls.tsx): refFactor 1.4, refDispersion 7, refFresnelRange 30,
// refFresnelHardness 20%, refFresnelFactor 20%, glareRange 30, glareHardness 20%, glareFactor 90%,
// glareConvergence 50%, glareOppositeFactor 80%, glareAngle -45°, blurEdge ligado, shadowPosition (0, 10).
const REF_FACTOR: f32 = 1.4;
const REF_DISPERSION: f32 = 7.0;
const FRESNEL_RANGE: f32 = 30.0;
const FRESNEL_HARDNESS: f32 = 0.2;
const FRESNEL_FACTOR: f32 = 0.2;
const GLARE_RANGE: f32 = 30.0;
const GLARE_HARDNESS: f32 = 0.2;
const GLARE_FACTOR: f32 = 0.9;
const GLARE_CONVERGENCE: f32 = 0.5;
const GLARE_OPPOSITE: f32 = 0.8;
const GLARE_ANGLE: f32 = -0.78539816339;
// Comprimento do `getNormal` do original (gradiente × √2 × 1000 / altura da tela, ~800 px CSS): entra nas misturas.
const NORMAL_LEN: f32 = 1.77;
// A demo calibra fresnel e glare para formas de ~200 px CSS (a faixa de ~3 px é 1,5% delas); as peças da GUI têm
// 15 a 400 px lógicos, então a distância da borda conta 2,5x para a faixa ficar fina na mesma proporção.
const RIM_SCALE: f32 = 2.5;

// Tinta adaptativa (`theme::adapt_alpha`): o alfa é o da tinta ou, se o fundo for mais claro que o teto `lumaMax`,
// o que basta para a mistura com a tinta `t` chegar nele (0 = tinta fixa). Fundo escuro: o vidro de sempre. Tinta
// tão clara quanto o teto (fundo claro escolhido num HUD) não escurece nada: fica o alfa dela.
fn adaptAlpha(c: vec3<f32>, a: f32, lumaMax: f32, t: vec3<f32>) -> f32 {
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let lt = dot(t, w);
    if (lumaMax <= 0.0 || lt >= lumaMax) { return a; }
    let l = dot(c, w);
    return clamp(max(a, (l - lumaMax) / max(l - lt, 0.001)), 0.0, 1.0);
}

// O fundo como chega a esta forma: com um vidro de baixo na mesma captura (`GlassStyle::base`, o painel sob um
// cartão), a tinta dele entra antes da desta.
fn under(c: vec3<f32>, base: vec4<f32>, lumaMax: f32) -> vec3<f32> {
    if (base.a <= 0.0) { return c; }
    return mix(c, base.rgb, adaptAlpha(c, base.a * 0.8, lumaMax, base.rgb));
}

// Faixa do fresnel e do glare pela distância da borda (`d` < 0 dentro): pow(1 + d × escala + dureza, 5), 0 longe
// da borda. O original eleva a base negativa (pow indefinido no WGSL, NaN que o clamp zerava); aqui é 0 de
// propósito, e o trecho caro (as conversões LCH) só roda na faixa fina onde ele aparece.
fn rimFactor(d: f32, range: f32, hardness: f32) -> f32 {
    let b = max(1.0 + d * RIM_SCALE / 1500.0 * pow(500.0 / range, 2.0) + hardness, 0.0);
    return clamp(b * b * b * b * b, 0.0, 1.0);
}

@fragment
fn fs_glass(i: GlassOut) -> @location(0) vec4<f32> {
    let px = i.clip.xy;
    if (px.y < i.extra.z || px.y > i.extra.w) { discard; }
    let k = max(i.lens.w, 0.001);
    let center = i.rect.xy + i.rect.zw * 0.5;
    let local = px - center;
    let half = i.rect.zw * 0.5;
    let cr = min(i.shape.x, min(half.x, half.y));
    // Pílula (raio na metade do lado menor): semicírculo, como o `corner_exponent` da interface.
    let n = select(i.shape.y, 2.0, cr >= min(half.x, half.y) - 0.5 * k);
    // `merged` do original em px CSS (aqui px lógicos): negativo dentro.
    let d = roundedRectSDF(local, i.rect.zw, cr, n) / k;

    if (d > 0.0) {
        // Sombra do fragment-bg: a mesma forma 10 px abaixo, exp(-|d| / expand) × 0,6 × fator.
        if (i.shape.w <= 0.0) { discard; }
        let ds = roundedRectSDF(local - vec2<f32>(0.0, 10.0 * k), i.rect.zw, cr, n) / k;
        let a = exp(-1.0 / max(i.shape.z / k, 0.001) * abs(ds)) * 0.6 * i.shape.w * clamp(d * k, 0.0, 1.0) * i.extra.x;
        if (a < 0.003) { discard; }
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }

    let uv = px / scr.size.zw;
    let thick = max(i.lens.x / k, 0.001);
    let blur = i.lens.z;
    let tint = i.tint;
    let nmerged = -d;
    // Refração da borda.
    let x_R_ratio = 1.0 - nmerged / thick;
    let thetaI = safeAsin(pow(x_R_ratio, 2.0));
    let thetaT = safeAsin(1.0 / REF_FACTOR * sin(thetaI));
    var edgeFactor = -1.0 * tan(thetaT - thetaI);
    if (nmerged >= thick) { edgeFactor = 0.0; }

    // Borda suave (o smoothstep do original, ~1 px físico).
    let cover = clamp(0.5 - d * k, 0.0, 1.0);
    // Miolo parado de um vidro sobre outro já desenhado embaixo (cartão sobre o painel): a tinta por cima do que o
    // painel pintou, pela mistura do passe, sem ler o fundo de novo (é a mesma cor da conta inteira abaixo).
    if (edgeFactor <= 0.0 && i.tune.w > 0.0 && i.tune.y <= 0.0 && i.extra.y <= 0.0) {
        return vec4<f32>(tint.rgb, tint.a * 0.8 * cover * i.extra.x);
    }

    var outColor: vec3<f32>;
    if (edgeFactor <= 0.0) {
        outColor = under(bg(uv, blur), i.base, i.tune.z);
        outColor = mix(outColor, tint.rgb, adaptAlpha(outColor, tint.a * 0.8, i.tune.y, tint.rgb));
    } else {
        // Normal: gradiente do SDF (diferença central de 1 px), na tela (y para baixo).
        let e = 1.0;
        let gx = roundedRectSDF(local + vec2<f32>(e, 0.0), i.rect.zw, cr, n) - roundedRectSDF(local - vec2<f32>(e, 0.0), i.rect.zw, cr, n);
        let gy = roundedRectSDF(local + vec2<f32>(0.0, e), i.rect.zw, cr, n) - roundedRectSDF(local - vec2<f32>(0.0, e), i.rect.zw, cr, n);
        var g = vec2<f32>(gx, gy);
        let gl = length(g);
        g = select(vec2<f32>(0.0), g / gl, gl > 1e-6);
        // blurEdge ligado: a borda usa o mesmo fundo do centro.
        let disp = -g * edgeFactor * i.lens.y / scr.size.zw;
        let blurredPixel = under(getTextureDispersion(uv, blur, disp, REF_DISPERSION), i.base, i.tune.z);
        outColor = mix(blurredPixel, tint.rgb, adaptAlpha(blurredPixel, tint.a * 0.8, i.tune.y, tint.rgb));

        // Fresnel.
        let fresnelFactor = rimFactor(d, FRESNEL_RANGE, FRESNEL_HARDNESS);
        if (fresnelFactor > 0.0) {
            var fresnelTintLCH = SRGB_TO_LCH(mix(vec3<f32>(1.0), tint.rgb, tint.a * 0.5));
            fresnelTintLCH.x = clamp(fresnelTintLCH.x + 20.0 * fresnelFactor * FRESNEL_FACTOR, 0.0, 100.0);
            outColor = mix(outColor, LCH_TO_SRGB(fresnelTintLCH), clamp(fresnelFactor * FRESNEL_FACTOR * 0.7 * NORMAL_LEN * i.tune.x, 0.0, 1.0));
        }

        // Glare: o ângulo é o da normal com y para cima (o original trabalha nas coordenadas do GL).
        let glareGeoFactor = rimFactor(d, GLARE_RANGE, GLARE_HARDNESS);
        if (glareGeoFactor > 0.0) {
            let glareAngle = (vec2ToAngle(vec2<f32>(g.x, -g.y)) - PI / 4.0 + GLARE_ANGLE) * 2.0;
            var farside = false;
            if ((glareAngle > PI * (2.0 - 0.5) && glareAngle < PI * (4.0 - 0.5)) || glareAngle < PI * (0.0 - 0.5)) { farside = true; }
            let sideFactor = select(1.2, 1.2 * GLARE_OPPOSITE, farside);
            var glareAngleFactor = (0.5 + sin(glareAngle) * 0.5) * sideFactor * GLARE_FACTOR;
            glareAngleFactor = clamp(pow(glareAngleFactor, 0.1 + GLARE_CONVERGENCE * 2.0), 0.0, 1.0);
            var glareTintLCH = SRGB_TO_LCH(mix(blurredPixel, tint.rgb, tint.a * 0.5));
            glareTintLCH.x = clamp(glareTintLCH.x + 150.0 * glareAngleFactor * glareGeoFactor, 0.0, 120.0);
            glareTintLCH.y += 30.0 * glareAngleFactor * glareGeoFactor;
            outColor = mix(outColor, LCH_TO_SRGB(glareTintLCH), clamp(glareAngleFactor * glareGeoFactor * NORMAL_LEN * i.tune.x, 0.0, 1.5));
        }
    }
    // Toque (`isInteractive`): o vidro acende (o quanto vem pronto da GUI, `theme::GLASS_GLOW` no hover).
    outColor += vec3<f32>(i.extra.y);
    return vec4<f32>(clamp(outColor, vec3<f32>(0.0), vec3<f32>(1.0)), cover * i.extra.x);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenU {
    size: [f32; 4],
}

/// Níveis do desfoque: 0 = cópia do quadro, 1 = 1/2, 2 = 1/4. O vidro lê o 1/4 com um filtro tenda: cada passe a
/// mais custa mais pelo passe em si (~0,1 ms numa Iris Xe) que pelo trabalho, então não há subida.
const DOWN: usize = 2;

struct Level {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

pub struct GlassFx {
    format: wgpu::TextureFormat,
    copy_format: wgpu::TextureFormat,
    bgl: wgpu::BindGroupLayout,
    /// Do vidro: o mesmo do desfoque mais a cópia nítida (binding 3).
    glass_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    down: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    shapes: Option<(wgpu::Buffer, u64)>,
    /// Cópia do quadro e os níveis; refeitos quando o tamanho muda.
    levels: Vec<Level>,
    /// Um bind group por passe (origem + uniforme do meio texel) e o do vidro (nível 1).
    passes: Vec<(wgpu::BindGroup, wgpu::Buffer)>,
    glass_bg: Option<(wgpu::BindGroup, wgpu::Buffer)>,
    size: (u32, u32),
    /// Última captura que ainda está nos níveis: (região, se pode ser reaproveitada) e quantas vezes seguidas foi.
    last: Option<([u32; 4], bool)>,
    reused: u32,
}

fn uniform(device: &wgpu::Device, v: [f32; 4]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("vidro"), contents: bytemuck::bytes_of(&ScreenU { size: v }), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST })
}

impl GlassFx {
    /// `copy_format` é o formato da textura do quadro (pode ser sRGB); `format`, o da visão em que a GUI desenha.
    pub fn new(device: &wgpu::Device, copy_format: wgpu::TextureFormat, format: wgpu::TextureFormat) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vidro"),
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
        let tex_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let glass_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vidro: forma"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex_entry(3),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("vidro"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("vidro"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("vidro"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let glass_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("vidro: forma"), bind_group_layouts: &[&glass_bgl], push_constant_ranges: &[] });
        let pipe = |vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout], blend: Option<wgpu::BlendState>, layout: &wgpu::PipelineLayout| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let inst = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlassShape>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4],
        };
        Self {
            format,
            copy_format,
            down: pipe("vs_full", "fs_down", &[], None, &layout),
            glass: pipe("vs_glass", "fs_glass", &[inst], Some(wgpu::BlendState::ALPHA_BLENDING), &glass_layout),
            bgl,
            glass_bgl,
            sampler,
            shapes: None,
            levels: Vec::new(),
            passes: Vec::new(),
            glass_bg: None,
            size: (0, 0),
            last: None,
            reused: 0,
        }
    }

    fn ensure(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.size == (w, h) && !self.levels.is_empty() {
            return;
        }
        self.size = (w, h);
        self.levels.clear();
        for i in 0..=DOWN {
            let (lw, lh) = ((w >> i).max(1), (h >> i).max(1));
            // Nível 0 recebe a cópia do quadro: mesmo formato da superfície, lido pela visão sem sRGB (gama).
            let fmt = if i == 0 { self.copy_format } else { self.format };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vidro"),
                size: wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                view_formats: &[self.format],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
            self.levels.push(Level { tex, view, w: lw, h: lh });
        }
        let bind = |view: &wgpu::TextureView, u: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("vidro"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        // Descida: origem i, destino i+1. Subida: origem i+1, destino i (de 3 até 1).
        let mut passes = Vec::new();
        for i in 0..DOWN {
            let s = &self.levels[i];
            let u = uniform(device, [0.5 / s.w as f32, 0.5 / s.h as f32, 0.0, 0.0]);
            passes.push((bind(&s.view, &u), u));
        }
        self.passes = passes;
        let top = &self.levels[DOWN];
        let u = uniform(device, [1.0 / top.w as f32, 1.0 / top.h as f32, w as f32, h as f32]);
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vidro: forma"),
            layout: &self.glass_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&top.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.levels[0].view) },
            ],
        });
        self.glass_bg = Some((bg, u));
    }

    /// Copia de `frame` (o quadro até aqui) só o retângulo `region` (px físicos: x0, y0, x1, y1, já com a margem do
    /// desfoque) e desfoca só ele em cada nível. `frame` precisa de `COPY_SRC`.
    /// `reuse`: a camada só tem o mundo atrás (os HUDs); a captura do quadro anterior é reaproveitada uma vez quando
    /// cobria a mesma região (metade das cópias e desfoques, um quadro de atraso que o desfoque esconde).
    pub fn capture(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, frame: &wgpu::Texture, w: u32, h: u32, region: [u32; 4], reuse: bool) {
        let same = self.size == (w, h);
        if reuse && same && self.reused == 0 && self.last == Some((region, true)) {
            self.reused = 1;
            return;
        }
        self.reused = 0;
        self.last = Some((region, reuse));
        self.ensure(device, w, h);
        let [x0, y0, x1, y1] = [region[0].min(w), region[1].min(h), region[2].min(w), region[3].min(h)];
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let origin = wgpu::Origin3d { x: x0, y: y0, z: 0 };
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: frame, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &self.levels[0].tex, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: x1 - x0, height: y1 - y0, depth_or_array_layers: 1 },
        );
        let targets: Vec<usize> = (1..=DOWN).collect();
        for (p, &dst) in targets.iter().enumerate() {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vidro: desfoque"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.levels[dst].view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            // Só o retângulo da região neste nível (arredondado para fora).
            let l = &self.levels[dst];
            let (sx0, sy0) = ((x0 >> dst).min(l.w - 1), (y0 >> dst).min(l.h - 1));
            let (sx1, sy1) = (((x1 + (1 << dst) - 1) >> dst).min(l.w), ((y1 + (1 << dst) - 1) >> dst).min(l.h));
            pass.set_scissor_rect(sx0, sy0, (sx1 - sx0).max(1), (sy1 - sy0).max(1));
            let _ = p;
            pass.set_pipeline(&self.down);
            pass.set_bind_group(0, &self.passes[p].0, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Sobe as formas do quadro (uma vez, antes dos desenhos).
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, shapes: &[GlassShape]) {
        if shapes.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(shapes);
        let need = bytes.len() as u64;
        if self.shapes.as_ref().is_none_or(|(_, cap)| *cap < need) {
            let cap = need.next_power_of_two().max(4096);
            let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("vidro: formas"), size: cap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.shapes = Some((buf, cap));
        }
        queue.write_buffer(&self.shapes.as_ref().unwrap().0, 0, bytes);
    }

    /// Desenha as formas `range` (índices do que foi subido) num passe já aberto, com o fundo da última captura.
    pub fn draw_in(&self, pass: &mut wgpu::RenderPass, range: std::ops::Range<u32>) {
        let (Some((bg, _)), Some((buf, _))) = (&self.glass_bg, &self.shapes) else { return };
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.glass);
        pass.set_bind_group(0, bg, &[]);
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..6, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_do_vidro_compila_e_valida() {
        let m = naga::front::wgsl::parse_str(SHADER).unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&m).expect("WGSL do vidro válido");
        for entry in ["vs_full", "fs_down", "vs_glass", "fs_glass"] {
            assert!(m.entry_points.iter().any(|e| e.name == entry), "falta {entry}");
        }
    }

    #[test]
    fn instancia_casa_com_os_atributos() {
        // Um vec4 por campo, na ordem das locations 0..6 do `vertex_attr_array`.
        assert_eq!(std::mem::size_of::<GlassShape>(), 7 * 16);
    }
}
