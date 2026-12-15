//! Tradução do GLSL de compatibilidade dos packs (`#version 120`..`150 compatibility`) para o GLSL 450
//! estilo Vulkan que o front `glsl-in` do naga aceita (o mesmo papel do glsl-transformer do Iris):
//!
//! - uniforms soltos viram membros de um bloco std140 (grupo 0, binding 0);
//! - `uniform sampler2D x` vira `texture2D x_mcT` + `sampler x_mcS` (grupo 1) e `#define x sampler2D(..)`;
//! - `attribute`/`varying`/`in`/`out` ganham `layout(location)`; os varyings casam pelo nome entre .vsh e .fsh;
//! - os built-ins do GL fixo (gl_ModelViewMatrix, gl_Vertex, gl_FragData, ftransform, gl_Fog...) viram
//!   uniforms, atributos e saídas nossos;
//! - `texture2D`/`texture2DLod`/`shadow2D`... viram `texture`/`textureLod`;
//! - o `main` do pack vira `_mc_user_main`; o nosso corrige no fim a profundidade (GL [-1,1] → [0,1]) e
//!   inverte o Y, para os alvos ficarem com a linha 0 embaixo como no GL.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::pre;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Vertex,
    Fragment,
}

impl Stage {
    /// Binding do bloco de uniforms no grupo 0.
    pub fn block_binding(self) -> u32 {
        match self {
            Stage::Vertex => 0,
            Stage::Fragment => 1,
        }
    }

    /// Grupo das texturas: 1 no fragmento, 2 no vértice.
    pub fn texture_group(self) -> u32 {
        match self {
            Stage::Vertex => 2,
            Stage::Fragment => 1,
        }
    }
}

/// De onde vêm os atributos do vértice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum VertexIn {
    /// Quadro dos passes de tela cheia: atributos `vec4` soltos (pos, cor, uv0, uv1, normal).
    Quad,
    /// `mc_world::mesh::Vertex` do terreno com o pack ligado: `light.w` = normal octaédrica, `color.a` = id do bloco.
    Terrain,
    /// `mc_world::mesh::Vertex` das entidades/partículas (`light.w` = tinta de dano, `color.a` = alfa).
    Entity,
    /// `SkyVertex`: pos, uv e cor em float.
    Sky,
}

/// Locations dos varyings de um programa, compartilhadas entre o .vsh e o .fsh.
#[derive(Default)]
pub struct Varyings {
    map: HashMap<String, u32>,
    next: u32,
    /// O .vsh já foi traduzido: o que ele não grava não chega ao .fsh.
    vertex_done: bool,
}

impl Varyings {
    fn location(&mut self, name: &str, slots: u32) -> u32 {
        if let Some(l) = self.map.get(name) {
            return *l;
        }
        let l = self.next;
        self.next += slots;
        self.map.insert(name.to_string(), l);
        l
    }
}

#[derive(Debug, Clone)]
pub struct Sampler {
    pub name: String,
    /// Tipo GLSL original (`sampler2D`, `sampler2DShadow`, `usampler2D`, `sampler3D`...).
    pub ty: String,
    /// Bindings no grupo 1: textura e sampler.
    pub binding: u32,
}

#[derive(Debug)]
pub struct Translated {
    pub source: String,
    pub samplers: Vec<Sampler>,
    /// Atributos de vértice usados: nome → location.
    pub attributes: BTreeMap<String, u32>,
    /// Índices de `gl_FragData` (ou saídas declaradas) escritos pelo .fsh.
    pub outputs: Vec<u32>,
    /// Configuração do OptiFine achada no fonte: `DRAWBUFFERS:..`, `RENDERTARGETS:..` e as `const`
    /// (de comentários e do código), como texto (`const int colortex0Format = RGBA16F;`).
    pub config: Vec<String>,
}

// ---- léxico ------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum T {
    Id(String),
    Num(String),
    P(char),
    Ws(String),
    Dir(String),
}

impl T {
    fn text(&self) -> String {
        match self {
            T::Id(s) | T::Num(s) | T::Ws(s) | T::Dir(s) => s.clone(),
            T::P(c) => c.to_string(),
        }
    }
    fn is(&self, c: char) -> bool {
        *self == T::P(c)
    }
    fn id(&self) -> Option<&str> {
        match self {
            T::Id(s) => Some(s),
            _ => None,
        }
    }
}

fn lex(src: &str) -> Vec<T> {
    let b = src.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let c = b[i] as char;
        if c == '#' && line_start {
            let st = i;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            v.push(T::Dir(src[st..i].to_string()));
            continue;
        }
        if c.is_whitespace() {
            let st = i;
            while i < b.len() && (b[i] as char).is_whitespace() {
                if b[i] == b'\n' {
                    line_start = true;
                }
                i += 1;
            }
            v.push(T::Ws(src[st..i].to_string()));
            continue;
        }
        line_start = false;
        if c.is_ascii_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && ((b[i] as char).is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            v.push(T::Id(src[st..i].to_string()));
        } else if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit()) {
            let st = i;
            while i < b.len() {
                let ch = b[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '.' || ((ch == '+' || ch == '-') && matches!(b[i - 1], b'e' | b'E') && !src[st..i].starts_with("0x")) {
                    i += 1;
                } else {
                    break;
                }
            }
            v.push(T::Num(src[st..i].to_string()));
        } else {
            v.push(T::P(c));
            i += c.len_utf8();
        }
    }
    v
}

// ---- tabelas -----------------------------------------------------------------------------------

/// Atributos de vértice com location fixa (o resto pega a próxima livre).
const ATTRS: [(&str, &str, u32); 9] = [
    ("gl_Vertex", "vec4", 0),
    ("gl_Color", "vec4", 1),
    ("gl_MultiTexCoord0", "vec4", 2),
    ("gl_MultiTexCoord1", "vec4", 3),
    ("gl_Normal", "vec3", 4),
    ("mc_Entity", "", 5),
    ("mc_midTexCoord", "", 6),
    ("at_tangent", "", 7),
    ("gl_MultiTexCoord2", "vec4", 8),
];

/// Built-ins de matriz/estado do GL fixo que viram membros do bloco.
const BUILTIN_UNIFORMS: [(&str, &str); 9] = [
    ("gl_ModelViewMatrix", "mat4"),
    ("gl_ProjectionMatrix", "mat4"),
    ("gl_ModelViewProjectionMatrix", "mat4"),
    ("gl_ModelViewMatrixInverse", "mat4"),
    ("gl_ProjectionMatrixInverse", "mat4"),
    ("gl_NormalMatrix", "mat3"),
    ("gl_TextureMatrix", "mat4[3]"),
    ("gl_Fog", "McFog"),
    ("gl_ModelViewMatrixTranspose", "mat4"),
];

/// Palavras reservadas no GLSL 450 que os packs 120 usam como nome.
const RESERVED: [&str; 26] = [
    "sample", "filter", "input", "output", "common", "partition", "active", "resource", "half", "fixed", "long", "short",
    "superp", "union", "enum", "class", "template", "this", "goto", "inline", "public", "static", "extern", "external",
    "interface", "namespace",
];

/// Funções que existem no GLSL 450 e não no 120: um pack que as define (round, inverse...) é renomeado.
const NEW_BUILTINS: [&str; 30] = [
    "round", "roundEven", "trunc", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "isnan", "isinf", "inverse",
    "determinant", "modf", "fma", "frexp", "ldexp", "bitCount", "findLSB", "findMSB", "textureSize", "texelFetch",
    "floatBitsToInt", "floatBitsToUint", "intBitsToFloat", "uintBitsToFloat", "packUnorm2x16", "unpackUnorm2x16",
    "packHalf2x16", "unpackHalf2x16",
];

const QUALS: [&str; 14] = [
    "uniform", "attribute", "varying", "in", "out", "flat", "smooth", "noperspective", "centroid", "invariant", "const",
    "highp", "mediump", "lowp",
];

fn is_opaque(ty: &str) -> bool {
    let t = ty.trim_start_matches(['u', 'i']);
    t.starts_with("sampler") || t.starts_with("image")
}

/// `sampler2D` → (`texture2D`, `sampler`, construtor).
fn split_sampler(ty: &str) -> Result<(String, &'static str, String), String> {
    let (prefix, base) = match ty.as_bytes().first() {
        Some(b'u') => ("u", &ty[1..]),
        Some(b'i') => ("i", &ty[1..]),
        _ => ("", ty),
    };
    let shadow = base.ends_with("Shadow");
    let core = base.trim_end_matches("Shadow");
    let tex = match core {
        "sampler1D" => "texture1D",
        "sampler2D" => "texture2D",
        "sampler3D" => "texture3D",
        "samplerCube" => "textureCube",
        "sampler2DArray" => "texture2DArray",
        "sampler2DRect" => "texture2D",
        other => return Err(format!("tipo de sampler sem suporte: {other}")),
    };
    let ctor = if core == "sampler2DRect" { format!("{prefix}sampler2D") } else { format!("{prefix}{core}") };
    Ok((
        format!("{prefix}{tex}"),
        if shadow { "samplerShadow" } else { "sampler" },
        if shadow { format!("{ctor}Shadow") } else { ctor },
    ))
}

// ---- declarações globais -----------------------------------------------------------------------

struct Decl {
    storage: String,
    interp: Vec<String>,
    location: Option<u32>,
    ty: String,
    names: Vec<(String, Option<String>)>,
}

/// Lê uma declaração global (tokens sem espaço). `None` = não é uniform/attribute/varying/in/out.
fn parse_decl(toks: &[T]) -> Option<Decl> {
    let mut i = 0;
    let mut location = None;
    if toks.first()?.id() == Some("layout") {
        let close = toks.iter().position(|t| t.is(')'))?;
        for w in toks[..close].windows(3) {
            if w[0].id() == Some("location") && w[1].is('=') {
                if let T::Num(n) = &w[2] {
                    location = n.parse().ok();
                }
            }
        }
        i = close + 1;
    }
    let mut storage = None;
    let mut interp = Vec::new();
    while let Some(w) = toks.get(i).and_then(|t| t.id()) {
        if !QUALS.contains(&w) {
            break;
        }
        match w {
            "uniform" | "attribute" | "varying" | "in" | "out" => storage = Some(w.to_string()),
            "flat" | "smooth" | "noperspective" | "centroid" => interp.push(w.to_string()),
            _ => {}
        }
        i += 1;
    }
    let storage = storage?;
    let ty = toks.get(i)?.id()?.to_string();
    i += 1;
    let mut names = Vec::new();
    let rest = &toks[i..];
    let mut depth = 0;
    let mut cur: Vec<&T> = Vec::new();
    let mut parts = Vec::new();
    for t in rest {
        match t {
            T::P('(') | T::P('[') => depth += 1,
            T::P(')') | T::P(']') => depth -= 1,
            T::P(',') if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(t);
    }
    parts.push(cur);
    for p in parts {
        let name = p.first()?.id()?.to_string();
        // Inicializador (uniform com valor padrão) é descartado: o valor vem do jogo.
        let end = p.iter().position(|t| t.is('=')).unwrap_or(p.len());
        let arr = if p.get(1).is_some_and(|t| t.is('[')) {
            Some(p[2..end].iter().take_while(|t| !t.is(']')).map(|t| t.text()).collect::<String>())
        } else {
            None
        };
        names.push((name, arr));
    }
    Some(Decl { storage, interp, location, ty, names })
}

/// Fim de uma declaração/função global a partir de `i` (índice do token depois do último consumido).
fn global_end(v: &[T], i: usize) -> (usize, bool) {
    let mut depth = 0i32;
    let mut j = i;
    let mut has_brace = false;
    while j < v.len() {
        match &v[j] {
            T::P('{') => {
                depth += 1;
                has_brace = true;
            }
            T::P('}') => {
                depth -= 1;
                if depth == 0 {
                    // Função termina no `}`; struct/bloco segue até o `;`.
                    let mut k = j + 1;
                    while k < v.len() && matches!(v[k], T::Ws(_)) {
                        k += 1;
                    }
                    if k < v.len() && v[k].is(';') {
                        return (k + 1, true);
                    }
                    if v[i..j].iter().any(|t| t.id() == Some("struct")) {
                        // struct S {..} nome;
                        while k < v.len() && !v[k].is(';') {
                            k += 1;
                        }
                        return ((k + 1).min(v.len()), true);
                    }
                    return (j + 1, true);
                }
            }
            T::P(';') if depth == 0 && !has_brace => return (j + 1, false),
            T::Dir(_) if depth == 0 && j == i => return (j + 1, false),
            _ => {}
        }
        j += 1;
    }
    (v.len(), has_brace)
}

/// Acha o `)` que fecha o `(` em `open`.
fn matching_paren(v: &[T], open: usize) -> Option<usize> {
    let mut d = 0;
    for (j, t) in v.iter().enumerate().skip(open) {
        if t.is('(') {
            d += 1;
        } else if t.is(')') {
            d -= 1;
            if d == 0 {
                return Some(j);
            }
        }
    }
    None
}

fn next_solid(v: &[T], mut i: usize) -> Option<usize> {
    while i < v.len() {
        if !matches!(v[i], T::Ws(_)) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ---- tradução ----------------------------------------------------------------------------------

/// Local ou parâmetro com o nome de um sampler global (`float specular = ...` com `uniform sampler2D
/// specular`): o sampler vira um `#define`, então o local é renomeado da declaração até o fim da função.
fn shadow_sampler_locals(v: &mut [T]) {
    let next_id = |v: &[T], k: usize| (k + 1..v.len()).find(|&j| !matches!(v[j], T::Ws(_))).filter(|&j| v[j].id().is_some());
    let mut names: HashSet<String> = HashSet::new();
    for k in 0..v.len() {
        if v[k].id() == Some("uniform") {
            if let Some(t) = next_id(v, k).filter(|&t| is_opaque(v[t].id().unwrap())) {
                if let Some(n) = next_id(v, t) {
                    names.insert(v[n].id().unwrap().to_string());
                }
            }
        }
    }
    if names.is_empty() {
        return;
    }
    const TYPES: &[&str] = &[
        "float", "int", "uint", "bool", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4", "bvec2",
        "bvec3", "bvec4", "mat2", "mat3", "mat4",
    ];
    let mut depth = 0i32;
    // Começo da função atual (depois do último `;`/`}` de nível 0) e renomeações ativas nela.
    let mut active: Vec<String> = Vec::new();
    let mut prev_id: Option<String> = None;
    for k in 0..v.len() {
        match v[k].clone() {
            T::P('{') => depth += 1,
            T::P('}') => {
                depth -= 1;
                if depth == 0 {
                    active.clear();
                }
            }
            T::P(';') if depth == 0 => active.clear(),
            T::Id(id) => {
                if names.contains(&id) {
                    let declares = prev_id.as_deref().is_some_and(|p| TYPES.contains(&p)) && (depth > 0 || is_param(v, k));
                    if declares && !active.contains(&id) {
                        active.push(id.clone());
                    }
                    if active.contains(&id) {
                        v[k] = T::Id(format!("{id}_mcL"));
                    }
                }
                prev_id = Some(id);
                continue;
            }
            T::Ws(_) => continue,
            _ => {}
        }
        prev_id = None;
    }
}

/// `k` está dentro de uma lista de parâmetros (há um `(` aberto antes, no nível 0).
fn is_param(v: &[T], k: usize) -> bool {
    let mut d = 0;
    for j in (0..k).rev() {
        match v[j] {
            T::P(')') => d += 1,
            T::P('(') if d == 0 => return true,
            T::P('(') => d -= 1,
            T::P(';') | T::P('{') | T::P('}') => return false,
            _ => {}
        }
    }
    false
}

/// `src` já passou por `pre::strip_comments` e `pre::conditionals`; `defs` são os `#define` simples
/// ativos no fim (para resolver tamanhos de array e apelidos de nome).
/// `block_map`: `block.properties` já resolvido (id do bloco → valor do `mc_Entity.x`), para o terreno.
pub fn translate(src: &str, defs: &HashMap<String, String>, stage: Stage, vin: VertexIn, block_map: Option<&[f32]>, vary: &mut Varyings) -> Result<Translated, String> {
    let mut user_attr_globals: Vec<(String, String, String)> = Vec::new();
    let mut v = lex(src);
    shadow_sampler_locals(&mut v);
    let v = v;
    let resolve_len = |e: &str| -> Result<u32, String> {
        pre::eval_with(e, defs).map(|x| x as u32).map_err(|err| format!("tamanho de array {e}: {err}"))
    };
    // Apelido por #define (`#define gaux1 colortex4` + `uniform sampler2D gaux1`).
    let alias_in = |defs: &HashMap<String, String>, n: &str| -> String {
        let mut n = n.to_string();
        for _ in 0..8 {
            match defs.get(&n) {
                Some(b) if !b.is_empty() && b.chars().all(|c| c.is_alphanumeric() || c == '_') && !b.starts_with(|c: char| c.is_ascii_digit()) => n = b.clone(),
                _ => break,
            }
        }
        n
    };
    let alias = |n: &str| alias_in(defs, n);
    // `#define` vistos até o ponto da declaração: um apelido definido depois (`uniform float nightVision;` e
    // mais abaixo `#define nightVision outra`) não renomeia o uniform.
    let mut seen_defs: HashMap<String, String> = HashMap::new();

    // 1ª passada: declarações globais e funções definidas pelo pack.
    let mut remove: Vec<(usize, usize)> = Vec::new();
    let mut members: Vec<String> = Vec::new();
    let mut member_names: HashSet<String> = HashSet::new();
    let mut bool_uniforms: Vec<String> = Vec::new();
    let mut samplers: Vec<Sampler> = Vec::new();
    let mut attributes: BTreeMap<String, u32> = BTreeMap::new();
    let mut attr_decls: Vec<String> = Vec::new();
    let mut vary_decls: Vec<(String, String, u32)> = Vec::new();
    let mut user_outputs: Vec<(String, String, u32)> = Vec::new();
    let mut renamed_fns: HashSet<String> = HashSet::new();
    let mut config: Vec<String> = Vec::new();
    let mut ginits: Vec<String> = Vec::new();
    // Funções com parâmetro sampler: (nome, índices dos parâmetros sampler, faixa do corpo, params).
    let mut sampler_fns: HashMap<String, Vec<usize>> = HashMap::new();
    let mut overrides: HashMap<usize, String> = HashMap::new();
    let mut i = 0;
    while i < v.len() {
        if matches!(v[i], T::Ws(_)) {
            i += 1;
            continue;
        }
        let (end, braced) = global_end(&v, i);
        if let T::Dir(d) = &v[i] {
            let t = d.trim_start();
            if let Some(rest) = t.strip_prefix("#define") {
                let rest = rest.trim_start();
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !rest[name.len()..].starts_with('(') {
                    seen_defs.insert(name.clone(), rest[name.len()..].trim().to_string());
                }
            } else if let Some(rest) = t.strip_prefix("#undef") {
                seen_defs.remove(rest.trim());
            }
            if let Some(c) = d.trim_start().strip_prefix("#mc ") {
                config.push(c.trim().to_string());
                remove.push((i, end));
            }
            i = end;
            continue;
        }
        let solid: Vec<T> = v[i..end].iter().filter(|t| !matches!(t, T::Ws(_))).cloned().collect();
        if !braced && solid.first().and_then(|t| t.id()) == Some("const") {
            config.push(solid.iter().map(|t| t.text()).collect::<Vec<_>>().join(" "));
        }
        if braced {
            // `tipo nome(` ... `{`: função. Renomeia as que colidem com built-ins do 450.
            if let (Some(T::Id(_)), Some(T::Id(name)), Some(T::P('('))) = (solid.first(), solid.get(1), solid.get(2)) {
                if NEW_BUILTINS.contains(&name.as_str()) {
                    renamed_fns.insert(name.clone());
                }
                // Parâmetros sampler: o naga não aceita sampler combinado como parâmetro; vira textura + sampler.
                let pos: Vec<usize> = (i..end).filter(|&k| !matches!(v[k], T::Ws(_))).collect();
                let open = pos[2];
                if let Some(close) = matching_paren(&v, open) {
                    let mut params: Vec<Vec<usize>> = vec![Vec::new()];
                    for &k in pos.iter().filter(|&&k| k > open && k < close) {
                        if v[k].is(',') {
                            params.push(Vec::new());
                        } else {
                            params.last_mut().unwrap().push(k);
                        }
                    }
                    let mut idxs = Vec::new();
                    let mut pnames = Vec::new();
                    for (n, p) in params.iter().enumerate() {
                        // [in] tipo nome
                        let p: Vec<usize> = p.iter().copied().filter(|&k| !matches!(v[k].id(), Some("in" | "const" | "highp" | "mediump" | "lowp"))).collect();
                        if let [ty_k, name_k] = p[..] {
                            if let (Some(ty), Some(pn)) = (v[ty_k].id(), v[name_k].id()) {
                                if is_opaque(ty) {
                                    let (tex, samp, ctor) = split_sampler(ty)?;
                                    overrides.insert(ty_k, tex);
                                    overrides.insert(name_k, format!("{pn}_mcT, {samp} {pn}_mcS"));
                                    idxs.push(n);
                                    pnames.push((pn.to_string(), ctor));
                                }
                            }
                        }
                    }
                    if !idxs.is_empty() {
                        sampler_fns.insert(name.clone(), idxs);
                        for k in close + 1..end {
                            if let Some(id) = v[k].id() {
                                if let Some((pn, ctor)) = pnames.iter().find(|(p, _)| p == id) {
                                    overrides.insert(k, format!("{ctor}({pn}_mcT, {pn}_mcS)"));
                                }
                            }
                        }
                    }
                }
            }
            i = end;
            continue;
        }
        if solid.first().and_then(|t| t.id()) == Some("precision") {
            remove.push((i, end));
            i = end;
            continue;
        }
        // Global com valor que não é `const` (`float x = a > b ? 1.0 : c;`): o naga não aceita expressão de
        // execução fora de função. Vira declaração + função que atribui, chamada no começo do `main` (é o que o
        // GL faz antes do main).
        let first_id = solid.first().and_then(|t| t.id()).unwrap_or("");
        if !QUALS.contains(&first_id) && !matches!(first_id, "precision" | "struct" | "layout" | "") {
            let pos: Vec<usize> = (i..end).filter(|&k| !matches!(v[k], T::Ws(_))).collect();
            let mut depth = 0;
            let mut eq = None;
            let mut commas = 0;
            for &k in &pos {
                match &v[k] {
                    T::P('(') | T::P('[') => depth += 1,
                    T::P(')') | T::P(']') => depth -= 1,
                    T::P('=') if depth == 0 && eq.is_none() => eq = Some(k),
                    T::P(',') if depth == 0 => commas += 1,
                    _ => {}
                }
            }
            let semi = pos.last().copied().filter(|&k| v[k].is(';'));
            // `vec3[] x = vec3[](a, b, ...)`: o tamanho vem da contagem de elementos.
            let unsized_arr = solid.len() > 3 && solid[1].is('[') && solid[2].is(']');
            let name_tok = if unsized_arr { solid.get(3) } else { solid.get(1) };
            if let (Some(eq), Some(semi), 0, Some(name)) = (eq, semi, commas, name_tok.and_then(|t| t.id())) {
                let mut decl: String = v[i..eq].iter().map(|t| t.text()).collect::<String>();
                if unsized_arr {
                    let after: Vec<usize> = pos.iter().copied().filter(|&k| k > eq).collect();
                    // tipo [ ] ( ... )
                    if let [_, ob, cb, op, ..] = after[..] {
                        if v[ob].is('[') && v[cb].is(']') && v[op].is('(') {
                            let close = matching_paren(&v, op).ok_or_else(|| "parêntese sem par".to_string())?;
                            let mut d = 0;
                            let mut n = 1;
                            let mut empty = true;
                            for k in op + 1..close {
                                match &v[k] {
                                    T::P('(') | T::P('[') => d += 1,
                                    T::P(')') | T::P(']') => d -= 1,
                                    T::P(',') if d == 0 => n += 1,
                                    T::Ws(_) => continue,
                                    _ => {}
                                }
                                empty = false;
                            }
                            let n = if empty { 0 } else { n };
                            overrides.insert(cb, format!("{n}]"));
                            decl = format!("{} {name}[{n}]", solid[0].text());
                        }
                    }
                }
                let n = ginits.len();
                overrides.insert(i, format!("{} ; void _mc_ginit{n}() {{ {name} =", decl.trim()));
                for k in i + 1..=eq {
                    overrides.insert(k, String::new());
                }
                overrides.insert(semi, "; }".into());
                ginits.push(format!("_mc_ginit{n}();"));
                i = end;
                continue;
            }
        }
        if let Some(d) = parse_decl(&solid) {
            remove.push((i, end));
            for (raw, arr) in &d.names {
                let count = match arr {
                    Some(e) if !e.trim().is_empty() => resolve_len(e)?,
                    _ => 0,
                };
                let suffix = if count > 0 { format!("[{count}]") } else { String::new() };
                let interp = d.interp.join(" ");
                match (d.storage.as_str(), stage) {
                    ("uniform", _) => {
                        let name = alias_in(&seen_defs, raw);
                        if is_opaque(&d.ty) {
                            if samplers.iter().any(|s| s.name == name) {
                                continue;
                            }
                            samplers.push(Sampler { name, ty: d.ty.clone(), binding: samplers.len() as u32 * 2 });
                        } else if member_names.insert(name.clone()) {
                            if d.ty == "bool" {
                                members.push(format!("int {name}_mcB{suffix};"));
                                bool_uniforms.push(name);
                            } else {
                                members.push(format!("{} {name}{suffix};", d.ty));
                            }
                        }
                    }
                    ("attribute", Stage::Vertex) | ("in", Stage::Vertex) if vin != VertexIn::Quad => {
                        // Fora do quadro os atributos do pack vêm do nosso vértice: viram globais preenchidas no `main`.
                        user_attr_globals.push((d.ty.clone(), raw.clone(), suffix));
                    }
                    ("attribute", Stage::Vertex) | ("in", Stage::Vertex) => {
                        let fixed = ATTRS.iter().find(|a| a.0 == raw).map(|a| a.2);
                        let loc = d.location.or(fixed).unwrap_or(9 + attributes.len() as u32);
                        attributes.insert(raw.clone(), loc);
                        attr_decls.push(format!("layout(location = {loc}) in {} {raw}{suffix};", d.ty));
                    }
                    ("varying", _) | ("out", Stage::Vertex) | ("in", Stage::Fragment) => {
                        vary_decls.push((interp, format!("{} {raw}", d.ty), count));
                    }
                    ("out", Stage::Fragment) => {
                        let loc = d.location.unwrap_or(user_outputs.len() as u32);
                        user_outputs.push((d.ty.clone(), raw.clone(), loc));
                    }
                    (s, _) => return Err(format!("declaração {s} inesperada no estágio {stage:?}")),
                }
            }
        }
        i = end;
    }

    let declared_texture = samplers.iter().any(|s| s.name == "texture");

    // Chamadas das funções com parâmetro sampler: o argumento `x` vira `x_mcT, x_mcS`.
    if !sampler_fns.is_empty() {
        for k in 0..v.len() {
            let Some(idxs) = v[k].id().and_then(|id| sampler_fns.get(id)) else { continue };
            let Some(open) = next_solid(&v, k + 1).filter(|&o| v[o].is('(')) else { continue };
            let Some(close) = matching_paren(&v, open) else { continue };
            let mut args: Vec<Vec<usize>> = vec![Vec::new()];
            let mut depth = 0;
            for j in open + 1..close {
                match &v[j] {
                    T::P('(') | T::P('[') => depth += 1,
                    T::P(')') | T::P(']') => depth -= 1,
                    T::P(',') if depth == 0 => {
                        args.push(Vec::new());
                        continue;
                    }
                    T::Ws(_) => continue,
                    _ => {}
                }
                args.last_mut().unwrap().push(j);
            }
            // Definição: os parâmetros já foram trocados.
            if args.iter().any(|a| a.len() == 2) && idxs.iter().all(|&n| args.get(n).is_some_and(|a| overrides.contains_key(&a[0]))) {
                continue;
            }
            for &n in idxs {
                if let Some([only]) = args.get(n).map(|a| a.as_slice()) {
                    if let Some(x) = v[*only].id() {
                        let x = alias(x);
                        let x = if x == "texture" { "mc_texture".to_string() } else { x };
                        overrides.insert(*only, format!("{x}_mcT, {x}_mcS"));
                    }
                }
            }
        }
    }

    // 2ª passada: reescreve o corpo.
    let mut skip = vec![false; v.len()];
    for (a, b) in &remove {
        for s in skip.iter_mut().take(*b).skip(*a) {
            *s = true;
        }
    }
    // Texto a pôr antes/depois de um `)` (chamadas reescritas).
    let mut before_close: HashMap<usize, String> = HashMap::new();
    let mut extra_close: HashMap<usize, usize> = HashMap::new();
    let mut used: HashSet<&'static str> = HashSet::new();
    let mut frag_outputs: Vec<u32> = Vec::new();
    let mut body = String::with_capacity(src.len() + 1024);
    let mut i = 0;
    while i < v.len() {
        let t = &v[i];
        if let Some(r) = overrides.get(&i) {
            if !skip[i] {
                body.push_str(r);
            }
            i += 1;
            continue;
        }
        if skip[i] {
            // Mantém as quebras de linha, para os erros apontarem a linha certa.
            for _ in 0..t.text().matches('\n').count() {
                body.push('\n');
            }
            i += 1;
            continue;
        }
        match t {
            // `#mc` dentro de função (o `/* DRAWBUFFERS */` no `main`): só configuração.
            T::Dir(d) if d.trim_start().starts_with("#mc ") => config.push(d.trim_start()[4..].trim().to_string()),
            T::Dir(d) => body.push_str(&rewrite_directive(d, stage, &mut used, declared_texture, &renamed_fns)),
            T::Id(id) => {
                // gl_FragData[N] / gl_FragColor.
                if id == "gl_FragData" {
                    let a = next_solid(&v, i + 1);
                    let n = a.and_then(|a| next_solid(&v, a + 1));
                    let c = n.and_then(|n| next_solid(&v, n + 1));
                    if let (Some(a), Some(n), Some(c)) = (a, n, c) {
                        if let (true, T::Num(num), true) = (v[a].is('['), &v[n], v[c].is(']')) {
                            let k: u32 = num.parse().map_err(|_| format!("gl_FragData[{num}]"))?;
                            if !frag_outputs.contains(&k) {
                                frag_outputs.push(k);
                            }
                            body.push_str(&format!("_mc_FragData{k}"));
                            i = c + 1;
                            continue;
                        }
                    }
                    return Err("gl_FragData com índice não constante".into());
                }
                if id == "gl_FragColor" {
                    if !frag_outputs.contains(&0) {
                        frag_outputs.push(0);
                    }
                    body.push_str("_mc_FragData0");
                    i += 1;
                    continue;
                }
                if matches!(id.as_str(), "shadow2D" | "shadow2DLod" | "shadow2DProj" | "shadow2DProjLod") {
                    if let Some(open) = next_solid(&v, i + 1).filter(|&o| v[o].is('(')) {
                        let close = matching_paren(&v, open).ok_or("shadow2D sem )")?;
                        *extra_close.entry(close).or_default() += 1;
                        let f = match id.as_str() {
                            "shadow2D" => "texture",
                            "shadow2DLod" => "textureLod",
                            "shadow2DProj" => "textureProj",
                            _ => "textureProjLod",
                        };
                        body.push_str(&format!("vec4({f}"));
                        i += 1;
                        continue;
                    }
                }
                let open = next_solid(&v, i + 1).filter(|&n| v[n].is('('));
                // No vértice não há derivada: `texture` vira `textureLod(.., 0.0)`, como o GL faz.
                if stage == Stage::Vertex
                    && open.is_some()
                    && (matches!(id.as_str(), "texture2D" | "texture3D" | "textureCube" | "texture2DRect") || (id == "texture" && !declared_texture))
                {
                    let close = matching_paren(&v, open.unwrap()).ok_or("texture sem )")?;
                    before_close.entry(close).or_default().push_str(", 0.0");
                    body.push_str("textureLod");
                    i += 1;
                    continue;
                }
                body.push_str(&map_ident(id, stage, &mut used, declared_texture, &renamed_fns, open.is_some()));
            }
            T::P(')') => {
                if let Some(b) = before_close.get(&i) {
                    body.push_str(b);
                }
                body.push(')');
                for _ in 0..extra_close.get(&i).copied().unwrap_or(0) {
                    body.push(')');
                }
            }
            other => body.push_str(&other.text()),
        }
        i += 1;
    }

    // Cabeçalho.
    let mut h = String::from("#version 450\n");
    let block_builtins: Vec<(&str, &str)> = BUILTIN_UNIFORMS.iter().copied().filter(|(n, _)| used.contains(n)).collect();
    if used.contains("gl_Fog") {
        h.push_str("struct McFog { vec4 color; float density; float start; float end; float scale; };\n");
    }
    let mut all_members: Vec<String> = block_builtins
        .iter()
        .map(|(n, ty)| match ty.split_once('[') {
            Some((t, arr)) => format!("{t} _mc_{}[{arr};", &n[3..]),
            None => format!("{ty} _mc_{};", &n[3..]),
        })
        .collect();
    all_members.extend(members);
    let alpha_test = stage == Stage::Fragment && vin != VertexIn::Quad && frag_outputs.contains(&0);
    if alpha_test {
        all_members.push("float _mc_AlphaRef;".into());
    }
    if !all_members.is_empty() {
        // Um bloco por estágio: vértice no binding 0, fragmento no 1 (membros diferentes, offsets diferentes).
        h.push_str(&format!("layout(std140, set = 0, binding = {}) uniform McUniforms {{\n", stage.block_binding()));
        for m in &all_members {
            h.push_str("    ");
            h.push_str(m);
            h.push('\n');
        }
        h.push_str("};\n");
    }
    for b in &bool_uniforms {
        h.push_str(&format!("#define {b} ({b}_mcB != 0)\n"));
    }
    for s in &samplers {
        let (tex, samp, ctor) = split_sampler(&s.ty)?;
        let n = if s.name == "texture" { "mc_texture" } else { s.name.as_str() };
        h.push_str(&format!(
            "layout(set = {g}, binding = {}) uniform {tex} {n}_mcT;\nlayout(set = {g}, binding = {}) uniform {samp} {n}_mcS;\n#define {n} {ctor}({n}_mcT, {n}_mcS)\n",
            s.binding,
            s.binding + 1,
            g = stage.texture_group()
        ));
    }
    let mut attributes = attributes;
    let mut vprologue = String::new();
    if vin == VertexIn::Quad {
        for (gl, ty, loc) in ATTRS {
            if !ty.is_empty() && stage == Stage::Vertex && used.contains(gl) {
                attributes.insert(gl.to_string(), loc);
                h.push_str(&format!("layout(location = {loc}) in {ty} _mc_{};\n", &gl[3..]));
            }
        }
    } else if stage == Stage::Vertex {
        // Nosso vértice: 0 pos, 1 uv, 2 cor, 3 luz (céu, bloco, oclusão, extra).
        h.push_str("layout(location = 0) in vec3 _mc_a_pos;\nlayout(location = 1) in vec2 _mc_a_uv;\nlayout(location = 2) in vec4 _mc_a_color;\n");
        if vin != VertexIn::Sky {
            h.push_str("layout(location = 3) in vec4 _mc_a_light;\n");
        }
        if vin == VertexIn::Terrain {
            h.push_str(OCTA_DECODE);
            if let Some(m) = block_map {
                let vals: Vec<String> = m.iter().map(|v| format!("{v:.1}")).collect();
                h.push_str(&format!("const float _mc_blockmap[{}] = float[{}]({});\n", vals.len(), vals.len(), vals.join(", ")));
            }
        }
        let terrain = vin == VertexIn::Terrain;
        let sky = vin == VertexIn::Sky;
        for (gl, ty, _) in ATTRS {
            if ty.is_empty() || !used.contains(gl) {
                continue;
            }
            let name = format!("_mc_{}", &gl[3..]);
            let val = match gl {
                "gl_Vertex" => "vec4(_mc_a_pos, 1.0)",
                "gl_Color" if terrain => "vec4(_mc_a_color.rgb * _mc_a_light.z, 1.0)",
                "gl_Color" => "_mc_a_color",
                "gl_MultiTexCoord0" => "vec4(_mc_a_uv, 0.0, 1.0)",
                // OptiFine: luz em 0..240 (nível * 16); x = bloco, y = céu.
                "gl_MultiTexCoord1" if sky => "vec4(0.0, 240.0, 0.0, 1.0)",
                "gl_MultiTexCoord1" => "vec4(_mc_a_light.y * 240.0, _mc_a_light.x * 240.0, 0.0, 1.0)",
                "gl_Normal" if terrain => "_mc_octa(_mc_a_light.w)",
                "gl_Normal" => "vec3(0.0, 1.0, 0.0)",
                _ => "vec4(0.0, 0.0, 0.0, 1.0)",
            };
            h.push_str(&format!("{ty} {name};\n"));
            vprologue.push_str(&format!("    {name} = {val};\n"));
        }
        for (ty, raw, suffix) in &user_attr_globals {
            h.push_str(&format!("{ty} {raw}{suffix};\n"));
            if !suffix.is_empty() {
                continue;
            }
            let v4 = match raw.as_str() {
                "mc_Entity" if terrain && block_map.is_some() => "vec4(_mc_blockmap[int(_mc_a_color.a * 255.0 + 0.5)], 0.0, 0.0, 0.0)",
                "mc_Entity" if terrain => "vec4(floor(_mc_a_color.a * 255.0 + 0.5), 0.0, 0.0, 0.0)",
                "mc_Entity" => "vec4(-1.0, 0.0, 0.0, 0.0)",
                "mc_midTexCoord" => "vec4(_mc_a_uv, 0.0, 1.0)",
                "at_tangent" => "vec4(1.0, 0.0, 0.0, 1.0)",
                _ => "vec4(0.0)",
            };
            let val = match ty.as_str() {
                "float" => format!("{v4}.x"),
                "int" => format!("int({v4}.x)"),
                "vec2" | "vec3" | "ivec2" | "ivec3" | "ivec4" => format!("{ty}({v4})"),
                _ => v4.to_string(),
            };
            vprologue.push_str(&format!("    {raw} = {val};\n"));
        }
    }
    for a in &attr_decls {
        h.push_str(a);
        h.push('\n');
    }
    // Varyings do GL fixo.
    for (name, ty, count) in [("_mc_FrontColor", "vec4", 0), ("_mc_TexCoord", "vec4", 4), ("_mc_FogFragCoord", "float", 0)] {
        if used.contains(name) {
            vary_decls.push((String::new(), format!("{ty} {name}"), count));
        }
    }
    // O WGSL não tem matriz nem array entre estágios: viram vetores soltos, copiados no nosso `main`.
    let mut prologue = String::new();
    let mut epilogue = String::new();
    for (interp, decl, count) in &vary_decls {
        let (ty, name) = decl.split_once(' ').unwrap();
        // Entrada que o .vsh não grava (o GL aceita se o .fsh não usa de fato; o wgpu recusa o pipeline):
        // vira global zerada.
        if stage == Stage::Fragment && vary.vertex_done && !vary.map.contains_key(name) {
            let arr = if *count > 0 { format!("[{count}]") } else { String::new() };
            let zero = if ty.starts_with(['i', 'u']) { "0" } else { "0.0" };
            if *count > 0 || ty.starts_with('b') {
                h.push_str(&format!("{ty} {name}{arr};\n"));
            } else {
                h.push_str(&format!("{ty} {name} = {ty}({zero});\n"));
            }
            continue;
        }
        let dir = if stage == Stage::Vertex { "out" } else { "in" };
        // Inteiros entre estágios precisam de `flat`.
        let flat = if ty.starts_with(['i', 'u']) && !interp.contains("flat") { "flat " } else { "" };
        let cols = match ty {
            "mat4" | "mat4x4" => Some(("vec4", 4)),
            "mat3" | "mat3x3" => Some(("vec3", 3)),
            "mat2" | "mat2x2" => Some(("vec2", 2)),
            _ => None,
        };
        let parts: Vec<(String, &str)> = match (cols, *count) {
            (None, 0) => {
                let loc = vary.location(name, 1);
                h.push_str(&format!("layout(location = {loc}) {flat}{interp} {dir} {ty} {name};\n"));
                continue;
            }
            (Some((col, n)), 0) => (0..n).map(|k| (format!("{name}[{k}]"), col)).collect(),
            (None, n) => (0..n).map(|k| (format!("{name}[{k}]"), ty)).collect(),
            (Some(_), _) => return Err(format!("varying {name}: array de matriz sem suporte")),
        };
        let base = vary.location(name, parts.len() as u32);
        let arr = if *count > 0 { format!("[{count}]") } else { String::new() };
        h.push_str(&format!("{ty} {name}{arr};\n"));
        for (k, (expr, pty)) in parts.iter().enumerate() {
            h.push_str(&format!("layout(location = {}) {flat}{interp} {dir} {pty} {name}_mc{k};\n", base + k as u32));
            if stage == Stage::Vertex {
                epilogue.push_str(&format!("    {name}_mc{k} = {expr};\n"));
            } else {
                prologue.push_str(&format!("    {expr} = {name}_mc{k};\n"));
            }
        }
    }
    if stage == Stage::Vertex {
        vary.vertex_done = true;
    }
    let mut outputs = Vec::new();
    if stage == Stage::Fragment {
        frag_outputs.sort();
        for k in &frag_outputs {
            h.push_str(&format!("layout(location = {k}) out vec4 _mc_FragData{k};\n"));
            outputs.push(*k);
        }
        for (ty, name, loc) in &user_outputs {
            h.push_str(&format!("layout(location = {loc}) out {ty} {name};\n"));
            outputs.push(*loc);
        }
    }
    if used.contains("ftransform") {
        h.push_str("vec4 _mc_ftransform() { return _mc_ModelViewProjectionMatrix * _mc_Vertex; }\n");
    }
    if used.contains("modf") {
        for ty in ["float", "vec2", "vec3", "vec4"] {
            h.push_str(&format!("{ty} _mc_modf({ty} x, out {ty} i) {{ i = trunc(x); return x - i; }}\n"));
        }
    }
    let ginit: String = ginits.iter().map(|g| format!("    {g}\n")).collect();
    let tail = match stage {
        Stage::Vertex => format!("\nvoid main() {{\n{vprologue}{ginit}    _mc_user_main();\n{epilogue}    gl_Position.y = -gl_Position.y;\n    gl_Position.z = (gl_Position.z + gl_Position.w) * 0.5;\n}}\n"),
        // `alphaFunc(GREATER, ref)` do GL fixo, que o OptiFine mantém nos gbuffers.
        Stage::Fragment if alpha_test => format!("\nvoid main() {{\n{prologue}{ginit}    _mc_user_main();\n    if (_mc_FragData0.a <= _mc_AlphaRef) {{ discard; }}\n}}\n"),
        Stage::Fragment => format!("\nvoid main() {{\n{prologue}{ginit}    _mc_user_main();\n}}\n"),
    };
    let source = format!("{h}#line 1\n{body}{tail}");
    Ok(Translated { source, samplers, attributes, outputs, config })
}

/// Normal octaédrica em um byte (4 bits por eixo, 0..14 ↔ -1..1), gravada pelo mesher com o pack ligado.
const OCTA_DECODE: &str = "vec3 _mc_octa(float w) {\n    float b = floor(w * 255.0 + 0.5);\n    vec2 e = vec2(floor(b / 16.0), mod(b, 16.0)) / 7.0 - 1.0;\n    vec3 n = vec3(e, 1.0 - abs(e.x) - abs(e.y));\n    if (n.z < 0.0) { n.xy = (1.0 - abs(n.yx)) * vec2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0); }\n    return normalize(n);\n}\n";

/// Troca de um identificador do corpo.
fn map_ident(id: &str, stage: Stage, used: &mut HashSet<&'static str>, declared_texture: bool, renamed: &HashSet<String>, call: bool) -> String {
    let mark = |used: &mut HashSet<&'static str>, k: &'static str| {
        used.insert(k);
    };
    for (gl, _) in BUILTIN_UNIFORMS {
        if id == gl {
            mark(used, gl);
            return format!("_mc_{}", &gl[3..]);
        }
    }
    match id {
        "main" => return "_mc_user_main".into(),
        "gl_VertexID" => return "gl_VertexIndex".into(),
        "gl_InstanceID" => return "gl_InstanceIndex".into(),
        "gl_Color" if stage == Stage::Fragment => {
            mark(used, "_mc_FrontColor");
            return "_mc_FrontColor".into();
        }
        "gl_FrontColor" => {
            mark(used, "_mc_FrontColor");
            return "_mc_FrontColor".into();
        }
        "gl_TexCoord" => {
            mark(used, "_mc_TexCoord");
            return "_mc_TexCoord".into();
        }
        "gl_FogFragCoord" => {
            mark(used, "_mc_FogFragCoord");
            return "_mc_FogFragCoord".into();
        }
        // O naga não tem `modf` (parâmetro out); vai uma versão nossa.
        "modf" if call => {
            mark(used, "modf");
            return "_mc_modf".into();
        }
        "ftransform" => {
            mark(used, "ftransform");
            mark(used, "gl_ModelViewProjectionMatrix");
            mark(used, "gl_Vertex");
            return "_mc_ftransform".into();
        }
        "texture2D" | "texture3D" | "textureCube" | "texture2DRect" | "texture1D" => return "texture".into(),
        "texture2DLod" | "texture2DLodARB" | "texture3DLod" | "textureCubeLod" => return "textureLod".into(),
        "texture2DGrad" | "texture2DGradARB" => return "textureGrad".into(),
        "texture2DProj" => return "textureProj".into(),
        "texture2DProjLod" => return "textureProjLod".into(),
        "texture" if declared_texture && !call => return "mc_texture".into(),
        _ => {}
    }
    if stage == Stage::Vertex {
        for (gl, ty, _) in ATTRS {
            if id == gl && !ty.is_empty() {
                mark(used, gl);
                return format!("_mc_{}", &gl[3..]);
            }
        }
    }
    if RESERVED.contains(&id) || renamed.contains(id) {
        return format!("{id}_mc");
    }
    id.to_string()
}

/// `#define`/`#undef` também passam pelas trocas de nome (`#define diffuse gl_Color`).
fn rewrite_directive(d: &str, stage: Stage, used: &mut HashSet<&'static str>, declared_texture: bool, renamed: &HashSet<String>) -> String {
    let toks = lex(d.trim_start().trim_start_matches('#'));
    let mut out = String::from("#");
    for (k, t) in toks.iter().enumerate() {
        match t {
            T::Id(id) => {
                let call = toks[k + 1..].iter().find(|t| !matches!(t, T::Ws(_))).is_some_and(|t| t.is('('));
                // `gl_FragData[N]` dentro de macro.
                out.push_str(&map_ident(id, stage, used, declared_texture, renamed, call));
            }
            other => out.push_str(&other.text()),
        }
    }
    out
}

/// Pipeline completo de um arquivo do pack até o módulo do naga validado.
pub fn compile(
    fs: &super::pack::PackFs,
    rel: &str,
    stage: Stage,
    vin: VertexIn,
    block_map: Option<&[f32]>,
    opts: &pre::Options,
    vary: &mut Varyings,
) -> Result<(Translated, naga::Module), String> {
    let raw = pre::load(fs, rel, opts)?;
    let (active, defs) = pre::conditionals(&pre::strip_comments(&raw), &pre::optifine_defines())?;
    let tr = translate(&active, &defs, stage, vin, block_map, vary)?;
    let nstage = match stage {
        Stage::Vertex => naga::ShaderStage::Vertex,
        Stage::Fragment => naga::ShaderStage::Fragment,
    };
    let module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(nstage), &tr.source)
        .map_err(|e| format!("naga glsl:\n{}", e.emit_to_string(&tr.source)))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| {
            let mut msg = format!("validação:\n{}", e.emit_to_string(&tr.source));
            let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e.as_inner());
            while let Some(s) = src {
                msg.push_str(&format!("\n  causa: {s}"));
                src = s.source();
            }
            msg
        })?;
    Ok((tr, module))
}
