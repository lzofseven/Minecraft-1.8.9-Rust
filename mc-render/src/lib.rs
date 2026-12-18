//! Renderização com wgpu (Vulkan no Linux).

pub mod abate;
pub mod anim;
pub mod blur;
pub mod lente;
pub mod rearview;
mod arena;
mod assets;
pub mod container_tex;
pub mod cpu_tempo;
pub mod glass;
pub mod gpu_tempo;
pub mod items;
pub mod particle_pass;
pub mod resources;
pub mod shaderpack;
mod renderer;
mod sections;
mod translucent_sort;
pub mod sky;
pub mod theme;
pub mod skygeo;
pub mod ui;

pub use assets::{block_tile, build_atlas, tile_size_for, AtlasImage, MAX_TILE};
pub use resources::Jar;
pub use sections::SectionSet;
pub use particle_pass::{ParticleBatch, ParticleDraw, ParticleInstance};
pub use renderer::{aabb_visible, Camera, DrawItem, FarFrame, Frame, GuiModels, HandPass, InfoTela, LuzPontual, Renderer, Sky, Tex, DITHER};
pub use skygeo::{weather_draws, CloudFrame, SkyDraw, SkyFrame, SkyTex, SkyVertex, WeatherFrame, WeatherWorld};
