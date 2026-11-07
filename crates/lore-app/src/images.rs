use std::collections::HashMap;
use std::path::Path;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

/// Lazily decoded, downscaled textures for page and figure crops.
#[derive(Default)]
pub struct ImageCache {
    textures: HashMap<String, TextureHandle>,
}

impl ImageCache {
    pub fn get(&mut self, ctx: &Context, path: &Path, max_edge: u32) -> Option<TextureHandle> {
        let key = format!("{}::{max_edge}", path.display());
        if let Some(texture) = self.textures.get(&key) {
            return Some(texture.clone());
        }

        let image = image::open(path).ok()?;
        let thumbnail = image.thumbnail(max_edge, max_edge).to_rgba8();
        let size = [thumbnail.width() as usize, thumbnail.height() as usize];
        let pixels = thumbnail.into_raw();

        if self.textures.len() >= 240 {
            self.textures.clear();
        }

        let color = ColorImage::from_rgba_unmultiplied(size, &pixels);
        let texture = ctx.load_texture(key.clone(), color, TextureOptions::LINEAR);
        self.textures.insert(key, texture.clone());
        Some(texture)
    }
}
