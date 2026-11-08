use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

/// Lazily decoded, downscaled textures for page and figure crops.
///
/// Failed paths are remembered so a broken figure is not decoded again on
/// every frame, and the cache evicts the oldest texture instead of clearing
/// completely when it reaches its limit.
#[derive(Default)]
pub struct ImageCache {
    textures: HashMap<String, TextureHandle>,
    missing: HashSet<String>,
    order: VecDeque<String>,
}

impl ImageCache {
    pub fn get(&mut self, ctx: &Context, path: &Path, max_edge: u32) -> Option<TextureHandle> {
        let key = format!("{}::{max_edge}", path.display());
        if let Some(texture) = self.textures.get(&key) {
            return Some(texture.clone());
        }
        if self.missing.contains(&key) {
            return None;
        }

        let image = match image::open(path) {
            Ok(image) => image,
            Err(_) => {
                self.missing.insert(key);
                return None;
            }
        };

        let thumbnail = image.thumbnail(max_edge, max_edge).to_rgba8();
        let size = [thumbnail.width() as usize, thumbnail.height() as usize];
        let pixels = thumbnail.into_raw();

        while self.textures.len() >= 240 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.textures.remove(&oldest);
        }

        let color = ColorImage::from_rgba_unmultiplied(size, &pixels);
        let texture = ctx.load_texture(key.clone(), color, TextureOptions::LINEAR);
        self.order.push_back(key.clone());
        self.textures.insert(key, texture.clone());
        Some(texture)
    }
}
