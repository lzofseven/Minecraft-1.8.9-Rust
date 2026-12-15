//! Esqueleto de um pet (porte do `PetRig`): a pose dos ossos e das caixas do modelo.
//!
//! Ossos: cada um tem posição no mundo, yaw/pitch, um roll e uma escala. Peças: cada caixa pode ser girada,
//! deslocada, esticada ou escondida em torno do pivô. A pose é escrita a cada `ATUALIZA_A_CADA` ticks (como no
//! servidor de origem) e o quadro interpola entre a pose anterior e a atual, do jeito que o cliente interpola
//! as display entities: liso a qualquer FPS.

use super::modelo::Model;
use super::motion;
use glam::{DMat4, DVec3};

#[derive(Clone, Copy, Debug)]
pub struct Bone {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub s: [f64; 3],
}

impl Default for Bone {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, pitch: 0.0, roll: 0.0, s: [1.0; 3] }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PartPose {
    pub turn: [f64; 3],
    pub shift: [f64; 3],
    pub stretch: [f64; 3],
    pub hidden: bool,
    /// Luz fixa 0..15, ou -1 para a luz do mundo.
    pub light: i8,
    /// Contorno de brilho (RGB), desenhado como luz cheia puxada para a cor.
    pub glow: Option<u32>,
}

/// Uma caixa pronta para desenhar num quadro.
pub struct PecaNoQuadro<'a> {
    pub indice: usize,
    /// Leva o cubo unitário [0, 1]³ do visual até o mundo.
    pub matriz: DMat4,
    pub visual: &'a str,
    pub light: i8,
    pub glow: Option<u32>,
}

pub struct Rig {
    pub model: &'static Model,
    bones: Vec<Bone>,
    parts: Vec<PartPose>,
    prev_bones: Vec<Bone>,
    prev_parts: Vec<PartPose>,
    visual: Vec<String>,
    base: Vec<DMat4>,
    vanished: bool,
    prev_vanished: bool,
}

fn rot_yxz(graus: [f64; 3]) -> DMat4 {
    DMat4::from_rotation_y(graus[1].to_radians()) * DMat4::from_rotation_x(graus[0].to_radians()) * DMat4::from_rotation_z(graus[2].to_radians())
}

fn lerp(a: f64, b: f64, f: f64) -> f64 {
    a + (b - a) * f
}

fn lerp3(a: [f64; 3], b: [f64; 3], f: f64) -> [f64; 3] {
    [lerp(a[0], b[0], f), lerp(a[1], b[1], f), lerp(a[2], b[2], f)]
}

/// Ângulo interpolado pelo caminho curto.
fn lerp_ang(a: f64, b: f64, f: f64) -> f64 {
    a + motion::wrap(b - a) * f
}

fn lerp_ang3(a: [f64; 3], b: [f64; 3], f: f64) -> [f64; 3] {
    [lerp_ang(a[0], b[0], f), lerp_ang(a[1], b[1], f), lerp_ang(a[2], b[2], f)]
}

impl Rig {
    pub fn new(model: &'static Model) -> Self {
        let parts: Vec<PartPose> = model.parts.iter().map(|p| PartPose { turn: [0.0; 3], shift: [0.0; 3], stretch: [1.0; 3], hidden: false, light: p.light, glow: None }).collect();
        let bones = vec![Bone::default(); model.bones.len()];
        let base = model
            .parts
            .iter()
            .map(|p| {
                DMat4::from_translation(DVec3::from_array(p.centre))
                    * rot_yxz(p.rot)
                    * DMat4::from_translation(DVec3::new(-p.size[0] / 2.0, -p.size[1] / 2.0, -p.size[2] / 2.0))
                    * DMat4::from_scale(DVec3::from_array(p.size))
            })
            .collect();
        Self {
            model,
            prev_bones: bones.clone(),
            prev_parts: parts.clone(),
            bones,
            parts,
            visual: model.parts.iter().map(|p| p.visual.clone()).collect(),
            base,
            vanished: false,
            prev_vanished: false,
        }
    }

    // ---------------------------------------------------------------- nomes
    pub fn bone(&self, nome: &str) -> usize {
        self.model.bone(nome)
    }
    pub fn part(&self, nome: &str) -> usize {
        self.model.part(nome)
    }
    pub fn group(&self, grupo: &str) -> Vec<usize> {
        self.model.group(grupo)
    }
    pub fn bones(&self) -> usize {
        self.bones.len()
    }
    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    // ---------------------------------------------------------------- ossos
    /// Onde um osso está e para onde olha (graus; pitch positivo = para baixo, preso a [-90, 90]).
    pub fn pose(&mut self, bone: usize, x: f64, y: f64, z: f64, yaw: f64, pitch: f64) -> &mut Self {
        let b = &mut self.bones[bone];
        b.x = x;
        b.y = y;
        b.z = z;
        b.yaw = motion::wrap(yaw);
        b.pitch = pitch.clamp(-90.0, 90.0);
        self
    }
    /// Roll do osso inteiro em torno do eixo da frente (inclinar na curva), em graus.
    pub fn roll(&mut self, bone: usize, graus: f64) -> &mut Self {
        self.bones[bone].roll = graus;
        self
    }
    /// Escala o osso inteiro em torno da origem (achatar e esticar, crescer, inflar).
    pub fn scale3(&mut self, bone: usize, sx: f64, sy: f64, sz: f64) -> &mut Self {
        self.bones[bone].s = [sx, sy, sz];
        self
    }
    pub fn scale(&mut self, bone: usize, s: f64) -> &mut Self {
        self.scale3(bone, s, s, s)
    }
    pub fn x(&self, bone: usize) -> f64 {
        self.bones[bone].x
    }
    pub fn y(&self, bone: usize) -> f64 {
        self.bones[bone].y
    }
    pub fn z(&self, bone: usize) -> f64 {
        self.bones[bone].z
    }
    pub fn yaw(&self, bone: usize) -> f64 {
        self.bones[bone].yaw
    }
    pub fn pitch(&self, bone: usize) -> f64 {
        self.bones[bone].pitch
    }
    /// O ponto do mundo de um ponto local do osso (esquerda, cima, frente), pelo yaw e pitch do osso.
    pub fn world(&self, bone: usize, left: f64, up: f64, fwd: f64) -> [f64; 3] {
        let b = &self.bones[bone];
        let d = motion::local(b.yaw, b.pitch, left, up, fwd);
        [b.x + d[0], b.y + d[1], b.z + d[2]]
    }

    // ---------------------------------------------------------------- peças
    /// Gira uma caixa em torno do pivô, em graus (Y, depois X, depois Z).
    pub fn turn(&mut self, part: usize, rx: f64, ry: f64, rz: f64) -> &mut Self {
        self.parts[part].turn = [rx, ry, rz];
        self
    }
    /// Move uma caixa no referencial do osso (esquerda, cima, frente).
    pub fn shift(&mut self, part: usize, left: f64, up: f64, fwd: f64) -> &mut Self {
        self.parts[part].shift = [left, up, fwd];
        self
    }
    /// Escala uma caixa em torno do pivô.
    pub fn stretch3(&mut self, part: usize, sx: f64, sy: f64, sz: f64) -> &mut Self {
        self.parts[part].stretch = [sx, sy, sz];
        self
    }
    pub fn stretch(&mut self, part: usize, s: f64) -> &mut Self {
        self.stretch3(part, s, s, s)
    }
    pub fn hide(&mut self, part: usize, hide: bool) -> &mut Self {
        self.parts[part].hidden = hide;
        self
    }
    pub fn hidden(&self, part: usize) -> bool {
        self.parts[part].hidden
    }
    /// Esconde o pet inteiro (um pet de chão sem chão embaixo: o void) ou mostra de novo.
    pub fn vanish(&mut self, on: bool) -> &mut Self {
        self.vanished = on;
        self
    }
    pub fn vanished(&self) -> bool {
        self.vanished
    }
    /// De volta à caixa do modelo: sem giro, deslocamento ou escala, à mostra.
    pub fn reset(&mut self, part: usize) -> &mut Self {
        let p = &mut self.parts[part];
        p.turn = [0.0; 3];
        p.shift = [0.0; 3];
        p.stretch = [1.0; 3];
        p.hidden = false;
        self
    }
    /// Troca o visual de uma caixa (cores, expressões, luzes).
    pub fn visual(&mut self, part: usize, visual: &str) {
        if self.visual[part] != visual {
            self.visual[part].clear();
            self.visual[part].push_str(visual);
        }
    }
    pub fn visual_de(&self, part: usize) -> &str {
        &self.visual[part]
    }
    /// Luz fixa 0..15 de uma caixa (15 brilha no escuro), ou -1 para a luz do mundo.
    pub fn light(&mut self, part: usize, nivel: i32) {
        self.parts[part].light = nivel.clamp(-1, 15) as i8;
    }
    /// Contorno de brilho dessa cor em volta de uma caixa, ou nenhum.
    pub fn glow(&mut self, part: usize, cor: Option<u32>) {
        self.parts[part].glow = cor;
    }

    // ---------------------------------------------------------------- quadros
    /// Começo de uma atualização: a pose atual vira a anterior (de onde o quadro interpola).
    pub fn comeca_atualizacao(&mut self) {
        self.prev_bones.copy_from_slice(&self.bones);
        self.prev_parts.copy_from_slice(&self.parts);
        self.prev_vanished = self.vanished;
    }

    /// Sem interpolar a última mudança (o pet foi posto em outro lugar: nada de atravessar o mapa deslizando).
    pub fn sem_interpolar(&mut self) {
        self.comeca_atualizacao();
    }

    /// Onde a raiz está no quadro `f` (0 = pose anterior, 1 = atual).
    pub fn raiz(&self, f: f64) -> DVec3 {
        let (a, b) = (&self.prev_bones[0], &self.bones[0]);
        DVec3::new(lerp(a.x, b.x, f), lerp(a.y, b.y, f), lerp(a.z, b.z, f))
    }

    fn osso(&self, i: usize, f: f64) -> DMat4 {
        let (a, b) = (&self.prev_bones[i], &self.bones[i]);
        let mut m = DMat4::from_translation(DVec3::new(lerp(a.x, b.x, f), lerp(a.y, b.y, f), lerp(a.z, b.z, f)))
            * DMat4::from_rotation_y(-lerp_ang(a.yaw, b.yaw, f).to_radians())
            * DMat4::from_rotation_x(lerp(a.pitch, b.pitch, f).to_radians());
        let roll = lerp_ang(a.roll, b.roll, f);
        if roll != 0.0 {
            m *= DMat4::from_rotation_z(roll.to_radians());
        }
        let s = lerp3(a.s, b.s, f);
        if s != [1.0; 3] {
            m *= DMat4::from_scale(DVec3::from_array(s));
        }
        m
    }

    /// As caixas visíveis no quadro `f` (0..1 entre a pose anterior e a atual), na ordem do modelo.
    pub fn quadro(&self, f: f64, mut emite: impl FnMut(PecaNoQuadro)) {
        let f = f.clamp(0.0, 1.0);
        let some = lerp(if self.prev_vanished { 0.0 } else { 1.0 }, if self.vanished { 0.0 } else { 1.0 }, f);
        if some <= 0.0 {
            return;
        }
        let mut osso_de = usize::MAX;
        let mut osso = DMat4::IDENTITY;
        for (i, p) in self.model.parts.iter().enumerate() {
            let (a, b) = (&self.prev_parts[i], &self.parts[i]);
            // Esconder encolhe a caixa até sumir (interpolado), como a display entity.
            let mostra = some * lerp(if a.hidden { 0.0 } else { 1.0 }, if b.hidden { 0.0 } else { 1.0 }, f);
            if mostra <= 0.0 {
                continue;
            }
            if p.bone != osso_de {
                osso_de = p.bone;
                osso = self.osso(p.bone, f);
            }
            let pv = DVec3::from_array(p.pivot);
            let st = DVec3::from_array(lerp3(a.stretch, b.stretch, f)) * mostra;
            let m = osso
                * DMat4::from_translation(DVec3::from_array(lerp3(a.shift, b.shift, f)))
                * DMat4::from_translation(pv)
                * rot_yxz(lerp_ang3(a.turn, b.turn, f))
                * DMat4::from_scale(st)
                * DMat4::from_translation(-pv)
                * self.base[i];
            emite(PecaNoQuadro { indice: i, matriz: m, visual: &self.visual[i], light: b.light, glow: b.glow });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modelo() -> &'static Model {
        Box::leak(Box::new(
            Model::parse(
                r#"{"pecas": [
            {"nome": "corpo", "visual": "bloco:minecraft:white_wool", "centro": [0, 0.5, 0], "tamanho": [1, 1, 1]},
            {"nome": "asa", "osso": "asa", "visual": "bloco:minecraft:white_wool", "centro": [0.5, 0, 0], "tamanho": [1, 0.2, 0.2], "pivo": [0, 0, 0]}
        ]}"#,
            )
            .unwrap(),
        ))
    }

    fn pecas(r: &Rig, f: f64) -> Vec<(usize, DMat4)> {
        let mut v = Vec::new();
        r.quadro(f, |p| v.push((p.indice, p.matriz)));
        v
    }

    fn perto(a: DVec3, b: DVec3) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn caixa_parada_ocupa_centro_e_tamanho() {
        let mut r = Rig::new(modelo());
        r.pose(0, 10.0, 64.0, -3.0, 0.0, 0.0);
        r.sem_interpolar();
        let m = pecas(&r, 1.0)[0].1;
        assert!(perto(m.transform_point3(DVec3::ZERO), DVec3::new(9.5, 64.0, -3.5)));
        assert!(perto(m.transform_point3(DVec3::ONE), DVec3::new(10.5, 65.0, -2.5)));
    }

    #[test]
    fn yaw_do_osso_segue_o_minecraft() {
        let mut r = Rig::new(modelo());
        // Yaw 90 olha para -x: o que estava à frente (+z) vai para -x.
        r.pose(1, 0.0, 0.0, 0.0, 90.0, 0.0);
        r.sem_interpolar();
        let m = pecas(&r, 1.0)[1].1;
        let centro = m.transform_point3(DVec3::splat(0.5));
        let esperado = motion::local(90.0, 0.0, 0.5, 0.0, 0.0);
        assert!(perto(centro, DVec3::from_array(esperado)), "{centro:?}");
    }

    #[test]
    fn quadro_interpola_entre_as_poses() {
        let mut r = Rig::new(modelo());
        r.pose(0, 0.0, 0.0, 0.0, 0.0, 0.0);
        r.sem_interpolar();
        r.comeca_atualizacao();
        r.pose(0, 2.0, 0.0, 0.0, 0.0, 0.0);
        assert!(perto(r.raiz(0.5), DVec3::new(1.0, 0.0, 0.0)));
        let m = pecas(&r, 0.5)[0].1;
        assert!(perto(m.transform_point3(DVec3::splat(0.5)), DVec3::new(1.0, 0.5, 0.0)));
    }

    #[test]
    fn yaw_interpola_pelo_caminho_curto() {
        let mut r = Rig::new(modelo());
        r.pose(1, 0.0, 0.0, 0.0, 170.0, 0.0);
        r.sem_interpolar();
        r.comeca_atualizacao();
        r.pose(1, 0.0, 0.0, 0.0, -170.0, 0.0);
        let m = pecas(&r, 0.5)[1].1;
        let esperado = motion::local(180.0, 0.0, 0.5, 0.0, 0.0);
        assert!(perto(m.transform_point3(DVec3::splat(0.5)), DVec3::from_array(esperado)));
    }

    #[test]
    fn escondida_e_sumida_nao_saem() {
        let mut r = Rig::new(modelo());
        r.hide(1, true);
        r.sem_interpolar();
        assert_eq!(pecas(&r, 1.0).len(), 1);
        r.vanish(true);
        r.sem_interpolar();
        assert!(pecas(&r, 1.0).is_empty());
    }

    #[test]
    fn giro_e_no_pivo() {
        let mut r = Rig::new(modelo());
        // A asa vai de x 0 a 1 com o pivô na origem: girada 90° em Y (padrão), a ponta troca x por -z.
        r.turn(1, 0.0, 90.0, 0.0);
        r.sem_interpolar();
        let m = pecas(&r, 1.0)[1].1;
        let centro = m.transform_point3(DVec3::splat(0.5));
        assert!(perto(centro, DVec3::new(0.0, 0.0, -0.5)), "{centro:?}");
    }
}
