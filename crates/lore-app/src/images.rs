use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant, SystemTime};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

const TEXTURE_BUDGET: usize = 64 * 1024 * 1024;
const ENTRY_LIMIT: usize = 240;
#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    path: PathBuf,
    max_edge: u32,
}
type Stamp = Option<(u64, SystemTime)>;
struct Entry {
    stamp: Stamp,
    checked: Instant,
    retry_at: Instant,
    texture: Option<TextureHandle>,
    bytes: usize,
}
struct Request {
    id: u64,
    key: Key,
    stamp: Stamp,
    ctx: Context,
}
struct Decoded {
    id: u64,
    key: Key,
    stamp: Stamp,
    image: Result<ColorImage, String>,
}

/// Bounded off-thread decoding and a byte-bounded LRU texture cache. Failed
/// paths are rechecked at most once per second; changed files invalidate both
/// missing entries and textures. Reset rejects already queued old-vault images.
pub struct ImageCache {
    entries: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    bytes: usize,
    pending: HashMap<Key, u64>,
    next_id: u64,
    tx: SyncSender<Request>,
    rx: Receiver<Decoded>,
}
impl Default for ImageCache {
    fn default() -> Self {
        let (tx, requests) = mpsc::sync_channel::<Request>(4);
        let (results, rx) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode(&request.key.path, request.key.max_edge)
                }))
                .unwrap_or_else(|_| Err("image decoder panicked".into()));
                let image = if stamp(&request.key.path) != request.stamp {
                    Err("image changed during decoding".into())
                } else {
                    image
                };
                if results
                    .send(Decoded {
                        id: request.id,
                        key: request.key,
                        stamp: request.stamp,
                        image,
                    })
                    .is_err()
                {
                    break;
                }
                request.ctx.request_repaint();
            }
        });
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            pending: HashMap::new(),
            next_id: 1,
            tx,
            rx,
        }
    }
}
impl ImageCache {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.pending.clear();
        self.bytes = 0;
    }
    fn remove(&mut self, key: &Key) {
        if let Some(entry) = self.entries.remove(key) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
        self.order.retain(|old| old != key);
    }
    pub fn poll(&mut self, ctx: &Context) {
        while let Ok(decoded) = self.rx.try_recv() {
            if self.pending.get(&decoded.key) != Some(&decoded.id) {
                continue;
            }
            self.pending.remove(&decoded.key);
            self.remove(&decoded.key);
            let (texture, bytes) = match decoded.image {
                Ok(image) => {
                    let bytes = image.pixels.len() * 4;
                    (
                        Some(ctx.load_texture(
                            format!(
                                "{}::{}::{}",
                                decoded.key.path.display(),
                                decoded.key.max_edge,
                                decoded.id
                            ),
                            image,
                            TextureOptions::LINEAR,
                        )),
                        bytes,
                    )
                }
                Err(error) => {
                    tracing::warn!(path = %decoded.key.path.display(), %error, "Image preview unavailable");
                    (None, 0)
                }
            };
            while self.bytes + bytes > TEXTURE_BUDGET || self.entries.len() >= ENTRY_LIMIT {
                let Some(oldest) = self.order.front().cloned() else {
                    break;
                };
                self.remove(&oldest);
            }
            self.bytes += bytes;
            self.order.push_back(decoded.key.clone());
            self.entries.insert(
                decoded.key,
                Entry {
                    stamp: decoded.stamp,
                    checked: Instant::now(),
                    retry_at: Instant::now() + Duration::from_secs(3),
                    texture,
                    bytes,
                },
            );
        }
    }
    pub fn get(&mut self, ctx: &Context, path: &Path, max_edge: u32) -> Option<TextureHandle> {
        self.poll(ctx);
        let key = Key {
            path: path.to_path_buf(),
            max_edge: max_edge.clamp(1, 2048),
        };
        let mut refresh = false;
        if let Some(entry) = self.entries.get_mut(&key)
            && entry.checked.elapsed() >= Duration::from_secs(1)
        {
            entry.checked = Instant::now();
            refresh = stamp(path) != entry.stamp;
        }
        if refresh {
            self.remove(&key);
        }
        if let Some(entry) = self.entries.get(&key) {
            if let Some(texture) = &entry.texture {
                if self.order.back() != Some(&key) {
                    self.order.retain(|old| old != &key);
                    self.order.push_back(key.clone());
                }
                return Some(texture.clone());
            }
            // A failed decode stays in the cache so the UI can say "preview
            // unavailable" instead of requesting the same file on every
            // frame. Retry only after a short pause, or immediately when the
            // file changes.
            if Instant::now() < entry.retry_at {
                ctx.request_repaint_after(Duration::from_millis(200));
                return None;
            }
            self.remove(&key);
        }
        if !self.pending.contains_key(&key) {
            let id = self.next_id;
            self.next_id += 1;
            if self
                .tx
                .try_send(Request {
                    id,
                    key: key.clone(),
                    stamp: stamp(path),
                    ctx: ctx.clone(),
                })
                .is_ok()
            {
                self.pending.insert(key, id);
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        None
    }

    /// True when the last decode failed. Pending images are not failures.
    pub fn failed(&self, path: &Path, max_edge: u32) -> bool {
        let key = Key {
            path: path.to_path_buf(),
            max_edge: max_edge.clamp(1, 2048),
        };
        self.entries
            .get(&key)
            .is_some_and(|entry| entry.texture.is_none())
    }
}
fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| Some((metadata.len(), metadata.modified().ok()?)))
}
fn decode(path: &Path, max_edge: u32) -> Result<ColorImage, String> {
    let mut reader = image::ImageReader::open(path).map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| error.to_string())?
        .thumbnail(max_edge, max_edge)
        .to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_is_downscaled_and_failure_is_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("page.png");
        image::RgbaImage::new(64, 32).save(&path).unwrap();
        assert_eq!(decode(&path, 16).unwrap().size, [16, 8]);
        assert!(decode(&dir.path().join("missing.png"), 16).is_err());
    }
    #[test]
    fn file_stamp_changes_when_missing_image_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.png");
        assert_eq!(stamp(&path), None);
        image::RgbaImage::new(1, 1).save(&path).unwrap();
        assert!(stamp(&path).is_some());
    }
    #[test]
    fn reset_clears_pending_results_and_byte_accounting() {
        let mut cache = ImageCache::default();
        let key = Key {
            path: PathBuf::from("old"),
            max_edge: 16,
        };
        cache.pending.insert(key, 1);
        cache.bytes = 123;
        cache.clear();
        assert!(cache.pending.is_empty());
        assert_eq!(cache.bytes, 0);
    }
}
