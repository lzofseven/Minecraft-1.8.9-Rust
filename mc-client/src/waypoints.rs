use glam::DVec3;
use std::collections::BTreeMap;

const OPTION: &str = "lzWaypoints";
const LIMIT: usize = 32;

#[derive(Default)]
pub struct Waypoints {
    saved: BTreeMap<String, Vec<[i32; 3]>>,
    active: usize,
}

impl Waypoints {
    pub fn from_options(options: &[(String, String)]) -> Self {
        let saved = options.iter().find(|(k, _)| k == OPTION)
            .and_then(|(_, value)| serde_json::from_str(value).ok()).unwrap_or_default();
        Self { saved, active: 0 }
    }

    pub fn press(&mut self, action: usize, world: String, position: DVec3, options: &mut Vec<(String, String)>) -> bool {
        let saved = self.saved.entry(world).or_default();
        match action {
            0 => {
                let position = position.floor().as_ivec3().to_array();
                if let Some(i) = saved.iter().position(|p| *p == position) {
                    self.active = i;
                    return false;
                }
                if saved.len() >= LIMIT {
                    return false;
                }
                self.active = saved.len();
                saved.push(position);
            }
            1 => {
                if !saved.is_empty() {
                    self.active = (self.active + 1) % saved.len();
                }
                return false;
            }
            2 if !saved.is_empty() => {
                self.active = self.active.min(saved.len() - 1);
                saved.remove(self.active);
                self.active = self.active.min(saved.len().saturating_sub(1));
            }
            _ => return false,
        }
        self.saved.retain(|_, points| !points.is_empty());
        let Ok(value) = serde_json::to_string(&self.saved) else { return false };
        options.retain(|(key, _)| key != OPTION);
        options.push((OPTION.into(), value));
        true
    }

    pub fn label(&self, world: &str, position: DVec3, yaw: f32) -> Option<String> {
        let points = self.saved.get(world)?;
        let i = self.active.min(points.len().saturating_sub(1));
        let &[x, y, z] = points.get(i)?;
        let delta = DVec3::new(x as f64 + 0.5, y as f64, z as f64 + 0.5) - position;
        let angle = ((-delta.x).atan2(delta.z).to_degrees() - yaw as f64 + 180.0).rem_euclid(360.0) - 180.0;
        let direction = if delta.x.hypot(delta.z) < 1.0 {
            if delta.y > 1.0 { "acima" } else if delta.y < -1.0 { "abaixo" } else { "aqui" }
        } else if angle.abs() <= 35.0 {
            "à frente"
        } else if angle.abs() >= 145.0 {
            "atrás"
        } else if angle > 0.0 {
            "à direita"
        } else {
            "à esquerda"
        };
        Some(format!("Marcador {}/{}  ·  {:.0} m {direction}  ·  {x}, {y}, {z}", i + 1, points.len(), delta.length()))
    }
}
