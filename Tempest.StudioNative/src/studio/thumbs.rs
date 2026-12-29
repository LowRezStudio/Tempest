//! Small pictures for the lists: an item's icon, a champion's portrait, a
//! texture or the picture a movie draws. A view asks for the ones it shows
//! (`Studio::thumb`) while it is drawn; they are read in batches, the last
//! asked first, and kept while the game folder is open.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Context, Image, ImageFormat};
use serde_json::{json, Value as J};

use super::{Place, Studio};

/// Pictures read in one call.
const BATCH: usize = 24;

/// A picture, and the texture it is in.
#[derive(Clone)]
pub struct Thumb {
    pub image: Arc<Image>,
    pub package: String,
    pub index: usize,
}

#[derive(Default)]
pub struct Thumbs {
    have: HashMap<String, Thumb>,
    asked: HashSet<String>,
    queue: Vec<String>,
    running: bool,
    /// The edit count they were read at.
    edits: usize,
}

/// `item:12`, `bot:7`, `object:avatars/x.swf`: the item, champion or object of the key.
fn params(keys: &[String]) -> J {
    let ids = |kind: &str| -> Vec<u64> { keys.iter().filter_map(|k| k.strip_prefix(kind)?.parse().ok()).collect() };
    let objects: Vec<&str> = keys.iter().filter_map(|k| k.strip_prefix("object:")).collect();
    json!({ "items": ids("item:"), "bots": ids("bot:"), "objects": objects, "maxSize": 128 })
}

impl Studio {
    /// The picture of `key`, once it is read (`None` until then, or when there is none).
    pub(super) fn thumb(&mut self, key: &str, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        if self.thumbs.asked.insert(key.to_string()) {
            self.thumbs.queue.push(key.to_string());
            self.read_thumbs(cx);
        }
        self.thumbs.have.get(key).map(|t| t.image.clone())
    }

    /// Where the picture of `key` is kept, to open and replace it.
    pub(super) fn thumb_place(&self, key: &str) -> Option<Place> {
        self.thumbs.have.get(key).map(|t| Place::package(t.package.clone(), Some(t.index)))
    }

    /// Something was edited since the pictures were read: read them again as they are shown.
    pub(super) fn sync_thumbs(&mut self) {
        let edits = crate::backend::EDITS.load(std::sync::atomic::Ordering::SeqCst);
        if self.thumbs.edits != edits {
            self.thumbs.edits = edits;
            self.thumbs.asked.clear();
            self.thumbs.queue.clear();
        }
    }

    fn read_thumbs(&mut self, cx: &mut Context<Self>) {
        if self.thumbs.running {
            return;
        }
        self.thumbs.running = true;
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| loop {
            // The frame asking is drawn first: its pictures go in one call.
            cx.background_executor().timer(std::time::Duration::from_millis(15)).await;
            let Ok((dir, keys)) = this.update(cx, |this, _| {
                let from = this.thumbs.queue.len().saturating_sub(BATCH);
                let keys = this.thumbs.queue.split_off(from);
                this.thumbs.running = !keys.is_empty();
                (this.dir.clone(), keys)
            }) else {
                return;
            };
            if keys.is_empty() {
                return;
            }
            let r = backend.call("mcts.thumbs", params(&keys)).await;
            let alive = this.update(cx, |this, cx| {
                let Ok(r) = r else { return };
                if this.dir != dir {
                    return;
                }
                for k in keys {
                    let t = &r.json[k.strip_prefix("item:").or_else(|| k.strip_prefix("object:")).unwrap_or(&k)];
                    match r.bin(&t["png"]) {
                        Some(png) => {
                            let thumb = Thumb { image: Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())), package: t["path"].as_str().unwrap_or_default().to_string(), index: t["index"].as_u64().unwrap_or(0) as usize };
                            this.thumbs.have.insert(k, thumb);
                        }
                        None => {
                            this.thumbs.have.remove(&k);
                        }
                    }
                }
                cx.notify();
            });
            if alive.is_err() {
                return;
            }
        })
        .detach();
    }
}
