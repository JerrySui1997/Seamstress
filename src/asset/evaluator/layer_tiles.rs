//! Fenced raw paint-source tiles, independent of stack visibility and composition.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;
#[cfg(test)]
mod identity_tests;

pub const BUDGET: u64 = 1024 * 1024 * 1024;
#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub fallbacks: u64,
    pub resident_bytes: u64,
    pub peak_bytes: u64,
}
#[derive(Hash, PartialEq, Eq, Clone)]
pub(super) struct Key(pub [u8; 32], pub u32, pub [u32; 4]);
struct Entry {
    buffer: wgpu::Buffer,
    bytes: u64,
    used: u64,
}
pub(super) struct LayerTileCache {
    entries: HashMap<Key, Entry>,
    pub stats: CacheStats,
    tick: u64,
    limit: u64,
    scratch: u64,
}
impl Default for LayerTileCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            stats: CacheStats::default(),
            tick: 0,
            limit: BUDGET,
            scratch: 0,
        }
    }
}
impl LayerTileCache {
    pub(super) fn warm_lease(&mut self) -> WarmReadLease<'_> {
        WarmReadLease { cache: self }
    }
    pub fn budget(&self) -> u64 {
        self.limit
    }
    pub fn set_budget(&mut self, bytes: u64) {
        self.limit = bytes.min(BUDGET);
        self.trim(0);
    }
    pub fn begin(&mut self, scratch: u64) -> bool {
        self.scratch = 0;
        if scratch > self.limit {
            return false;
        }
        self.scratch = scratch;
        self.trim(0);
        self.measure();
        true
    }
    /// Mandatory filter work survives disabling optional cache retention. Evict
    /// retained tiles under the caller's soft limit; keep the hard material cap.
    pub(super) fn begin_required(&mut self, scratch: u64) -> bool {
        if scratch > BUDGET {
            return false;
        }
        self.scratch = scratch;
        self.trim(0);
        self.measure();
        true
    }
    fn measure(&mut self) {
        self.stats.peak_bytes = self
            .stats
            .peak_bytes
            .max(self.stats.resident_bytes + self.scratch);
    }
    fn trim(&mut self, extra: u64) {
        while self.stats.resident_bytes + self.scratch + extra > self.limit {
            let Some(key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let entry = self.entries.remove(&key).unwrap();
            self.stats.resident_bytes -= entry.bytes;
            self.stats.evictions += 1;
        }
    }
    pub fn get(&mut self, key: &Key) -> Option<wgpu::Buffer> {
        self.tick += 1;
        if let Some(entry) = self.entries.get_mut(key) {
            entry.used = self.tick;
            self.stats.hits += 1;
            Some(entry.buffer.clone())
        } else {
            self.stats.misses += 1;
            None
        }
    }
    pub fn admit(&mut self, bytes: u64) -> bool {
        if bytes + self.scratch > self.limit {
            return false;
        }
        self.trim(bytes);
        self.stats.peak_bytes = self
            .stats
            .peak_bytes
            .max(self.stats.resident_bytes + self.scratch + bytes);
        true
    }
    // Called only after the producer and every consumer submission completed.
    pub fn insert(&mut self, key: Key, buffer: wgpu::Buffer, bytes: u64) {
        self.tick += 1;
        self.stats.resident_bytes += bytes;
        self.entries.insert(
            key,
            Entry {
                buffer,
                bytes,
                used: self.tick,
            },
        );
        self.measure();
    }
}

/// Entries stay charged until the borrower has retired its queued source reads.
/// No admission, trimming or budget mutation is exposed through this lease.
pub(super) struct WarmReadLease<'a> {
    cache: &'a mut LayerTileCache,
}
impl WarmReadLease<'_> {
    pub fn contains(&self, key: &Key) -> bool {
        self.cache.entries.contains_key(key)
    }
    pub fn get(&mut self, key: &Key) -> Option<wgpu::Buffer> {
        self.cache.get(key)
    }
}

pub(super) fn identities(
    project: &AssetProject,
    set: &TextureSet,
    resolution: [u32; 2],
    ids: &[u64],
    channels: u32,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Option<[u8; 32]>>, String> {
    let channels = channels & CACHE_CHANNELS;
    let mut selected = Vec::with_capacity(ids.len());
    for id in ids {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        let layer = set
            .layers
            .iter()
            .find(|layer| layer.id == *id)
            .ok_or("Missing compiled layer")?;
        selected.push(
            (matches!(&layer.operation, MaterialOperation::Paint { base, strokes }
                if base.is_none() || !strokes.is_empty())
                && layer
                    .channels
                    .keys()
                    .any(|c| channels & (1 << *c as u32) != 0))
            .then_some(layer),
        );
    }
    // Fill-only and Normal/Height-only evaluations never touch mesh or image
    // bytes merely to construct identities for a cache they cannot consume.
    if selected.iter().all(Option::is_none) {
        return Ok(vec![None; ids.len()]);
    }
    // Direct engine callers can supply edited geometry before refreshing its
    // archive identity. Stream actual inputs once, never trust a stale label or
    // allocate a second full serialized mesh/stroke buffer.
    let mut dependencies = Sha256::new();
    digest_json(
        &mut dependencies,
        &(&*project.mesh, set.id, set.material, resolution),
        cancel,
    )?;
    let dependencies: [u8; 32] = dependencies.finalize().into();
    let mut resources = HashMap::<&str, [u8; 32]>::new();
    selected
        .into_iter()
        .map(|layer| {
            let Some(layer) = layer else { return Ok(None) };
            let mut digest = Sha256::new();
            digest.update(b"paint-source-v1-v2-cache-2");
            digest.update(dependencies);
            digest.update(layer.id.to_le_bytes());
            digest_json(&mut digest, &layer.operation, cancel)?;
            let MaterialOperation::Paint { strokes, base } = &layer.operation else {
                return Err("Compiled cache source is not a paint layer".into());
            };
            // Paint alphas and captured projector resources affect the raw source. Masks and other
            // layers' images remain composition dependencies, outside this key.
            let mut alphas = std::collections::BTreeSet::new();
            if let Some(base) = base {
                alphas.extend(base.images.values().map(String::as_str));
            }
            for stroke in strokes {
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                if let Some(alpha) = &stroke.brush.alpha {
                    alphas.insert(alpha.as_str());
                }
                if let Some(image) = stroke.protection.as_ref().and_then(|p| p.image.as_deref()) {
                    alphas.insert(image);
                }
                if let Some(projector) = &stroke.projector {
                    alphas.extend(projector.settings.resource_keys());
                }
                if let Some(capture) = stroke.sampling.as_ref().and_then(|s| s.capture.as_ref()) {
                    alphas.extend(capture.images.values().map(String::as_str));
                }
            }
            for alpha in alphas {
                let content = if let Some(content) = resources.get(alpha) {
                    *content
                } else {
                    let resource = project.resources.get(alpha).ok_or("Missing paint image")?;
                    let mut content = Sha256::new();
                    digest_bytes(&mut content, resource.bytes.as_slice(), cancel)?;
                    let content = content.finalize().into();
                    resources.insert(alpha, content);
                    content
                };
                digest_json(&mut digest, &(alpha, content), cancel)?;
            }
            Ok(Some(digest.finalize().into()))
        })
        .collect()
}

pub(super) const CACHE_CHANNELS: u32 =
    0xff & !((1 << Channel::Normal as u32) | (1 << Channel::Height as u32));
const HASH_CHUNK: usize = 64 * 1024;

/// Streams serde output directly into SHA, checking supersession at most every
/// 64KiB. `Other` is deliberate: write_all retries Interrupted indefinitely.
struct DigestWriter<'a> {
    digest: &'a mut Sha256,
    cancel: &'a dyn Fn() -> bool,
    remaining: usize,
}
impl Write for DigestWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut rest = bytes;
        while !rest.is_empty() {
            if self.remaining == 0 {
                self.flush()?;
                self.remaining = HASH_CHUNK;
            }
            let count = rest.len().min(self.remaining);
            self.digest.update(&rest[..count]);
            self.remaining -= count;
            rest = &rest[count..];
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if (self.cancel)() {
            Err(std::io::Error::other("Asset evaluation cancelled"))
        } else {
            Ok(())
        }
    }
}

fn digest_json(
    digest: &mut Sha256,
    value: &impl serde::Serialize,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut writer = DigestWriter {
        digest,
        cancel,
        remaining: 0,
    };
    serde_json::to_writer(&mut writer, value).map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())
}

fn digest_bytes(
    digest: &mut Sha256,
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut writer = DigestWriter {
        digest,
        cancel,
        remaining: 0,
    };
    writer.write_all(bytes).map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mandatory_working_memory_preserves_the_hard_cap_when_retention_is_disabled() {
        let mut cache = LayerTileCache::default();
        cache.set_budget(0);
        assert!(cache.begin_required(1024 * 1024));
        assert_eq!(cache.budget(), 0);
        assert!(!cache.admit(16));
        assert_eq!(cache.stats.resident_bytes, 0);
        assert_eq!(cache.stats.peak_bytes, 1024 * 1024);
        assert!(!cache.begin_required(BUDGET + 1));
        assert_eq!(cache.scratch, 1024 * 1024);
    }
    #[test]
    fn optional_cache_binding_rejection_retries_once_without_losing_pixels() {
        let gpu = GpuContext::headless().unwrap();
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "rejection",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [16, 8]).unwrap();
        let stroke = Stroke {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            evaluator_version: 1,
            reference_resolution: [16, 8],
            mode: PaintMode::Paint,
            brush: Brush {
                radius: 3.,
                channels: [(Channel::BaseColor, [0.8, 0.2, 0.1, 1.])].into(),
                ..Brush::default()
            },
            path: StrokePath::Uv {
                points: vec![[0.4, 0.5, 1.]],
            },
            clone_offset: [0.; 2],
        };
        project.texture_sets[0].layers.push(MaterialLayer::new(
            2,
            "cached paint",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![stroke],
            },
        ));
        let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
        let expected = evaluator
            .evaluate_set(&project, 1, [16, 8], &|| false)
            .unwrap();
        evaluator.reject_cache_binding_once = true;
        let result = Arc::new(
            evaluator
                .evaluate_resident(&project, 1, 2, &|| false)
                .unwrap(),
        );
        assert_eq!(evaluator.layer_cache_stats().fallbacks, 1);
        assert_eq!(evaluator.layer_tiles.budget(), BUDGET);
        let actual = resident::ResidentReadback::new(gpu)
            .request(result, 1, &Channel::ALL, [0, 0, 16, 8])
            .unwrap()
            .wait(std::time::Duration::from_secs(30))
            .unwrap();
        for channel in Channel::ALL {
            assert_eq!(expected.maps[&channel].data, actual.maps[&channel].data);
        }
        evaluator.reject_cache_binding_once = true;
        assert!(
            evaluator
                .evaluate_resident(&project, 2, 3, &|| true)
                .is_err()
        );
        assert_eq!(evaluator.layer_cache_stats().fallbacks, 1);
        assert!(evaluator.reject_cache_binding_once);
        project.texture_sets[0].layers[0]
            .effects
            .push(effects::LayerEffect::new(
                3,
                effects::EffectOperation::Blur {
                    radius_uv: [0.01; 2],
                },
            ));
        let expected = evaluator
            .evaluate_set(&project, 1, [16, 8], &|| false)
            .unwrap();
        let result = Arc::new(
            evaluator
                .evaluate_resident(&project, 3, 4, &|| false)
                .unwrap(),
        );
        assert_eq!(evaluator.layer_cache_stats().fallbacks, 2);
        assert_eq!(evaluator.layer_tiles.budget(), BUDGET);
        let actual = resident::ResidentReadback::new(evaluator.gpu.clone())
            .request(result, 1, &Channel::ALL, [0, 0, 16, 8])
            .unwrap()
            .wait(std::time::Duration::from_secs(30))
            .unwrap();
        for channel in Channel::ALL {
            pipeline_tests::assert_canonical_equal(
                &expected.maps[&channel].data,
                &actual.maps[&channel].data,
                "spatial cache binding fallback",
            );
        }
    }
}
