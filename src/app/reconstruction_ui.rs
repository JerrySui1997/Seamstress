//! Native reconstruction authoring. Thumbnail conversion runs on a cancellable worker.
use super::{
    Workbench,
    workspace::{Target, ViewMode},
};
use crate::{
    pixels::Pixels,
    presentation::DisplayImage,
    preview::{MapSlot, Shape},
    reconstruction::*,
};
use eframe::egui::{self, Color32, Pos2, Rect};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Channel {
    Colour,
    Ids,
    Confidence,
    Height,
    Normal,
    Lines,
    Ink,
    RepairMask,
    Clay,
}
impl Channel {
    pub(super) const ALL: [Self; 9] = [
        Self::Colour,
        Self::Ids,
        Self::Confidence,
        Self::Height,
        Self::Normal,
        Self::Lines,
        Self::Ink,
        Self::RepairMask,
        Self::Clay,
    ];
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Colour => "Colour",
            Self::Ids => "Piece IDs",
            Self::Confidence => "Confidence",
            Self::Height => "Height",
            Self::Normal => "Normal (+Y)",
            Self::Lines => "Lines",
            Self::Ink => "Colour + ink",
            Self::RepairMask => "Repair mask",
            Self::Clay => "Clay / relief",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Pick,
    Paint,
    Split,
    Seed,
    BoundaryGuide,
}

pub(crate) struct ReconstructionUi {
    pub(super) layer: Option<u64>,
    pub settings: ReconstructionSettings,
    pub selected_id: u32,
    pub view: Channel,
    pub(super) active: bool,
    pub(super) tool: Tool,
    pub(super) brush_radius: f32,
    pub(super) overlay: bool,
    pub(super) group_id: u32,
    pub(super) group_name: String,
    pub(super) group_modifier: RegionModifier,
    pub(super) group_base: Option<(RegionGroup, RegionModifier)>,
    pub(super) region_draft: Option<Region>,
    pub(super) merge_ids: BTreeSet<u32>,
    pub(super) repair_rect: [u32; 4],
    pub(super) repair_offset: [i32; 2],
    pub(super) repair_selected: bool,
    pub(super) overlap_upper: u32,
    pub(super) overlap_lower: u32,
    pub(super) overlap_height: f32,
    pub(super) export_flip: bool,
    pub(super) export_gutter: usize,
    pub(super) stroke: Vec<[f32; 2]>,
    pub(super) stroke_revision: u64,
    display: DisplayWorker,
    branch: Option<Arc<ReconstructionBranch>>,
    authored_branch: Option<Arc<ReconstructionBranch>>,
    authored_settings: Option<ReconstructionSettings>,
    drafts: BTreeMap<u64, (ReconstructionSettings, ReconstructionSettings)>,
    pub(super) surface_row: usize,
    pub(super) advanced_open: bool,
    pub(super) artist: super::reconstruction_artist::ArtistState,
    display_is_live: bool,
    preview: Option<(u64, Arc<ReconstructionBranch>, Arc<MaterialBundle>)>,
    bundle: Option<Arc<MaterialBundle>>,
    textures: BTreeMap<Channel, egui::TextureHandle>,
    displays: BTreeMap<Channel, Arc<DisplayImage>>,
    uploaded: u64,
    renderer_generated: bool,
}
impl Default for ReconstructionUi {
    fn default() -> Self {
        Self {
            layer: None,
            settings: Default::default(),
            selected_id: 0,
            view: Channel::Clay,
            active: true,
            tool: Tool::Pick,
            brush_radius: 5.,
            overlay: true,
            group_id: 0,
            group_name: "New group".into(),
            group_modifier: Default::default(),
            group_base: None,
            region_draft: None,
            merge_ids: Default::default(),
            repair_rect: [0, 0, 32, 32],
            repair_offset: [0, 0],
            repair_selected: false,
            overlap_upper: 0,
            overlap_lower: 0,
            overlap_height: 0.05,
            export_flip: false,
            export_gutter: 0,
            stroke: vec![],
            stroke_revision: 0,
            display: DisplayWorker::new(),
            branch: None,
            authored_branch: None,
            authored_settings: None,
            drafts: Default::default(),
            surface_row: 1,
            advanced_open: false,
            artist: Default::default(),
            display_is_live: false,
            preview: None,
            bundle: None,
            textures: Default::default(),
            displays: Default::default(),
            uploaded: 0,
            renderer_generated: false,
        }
    }
}
impl ReconstructionUi {
    pub(super) fn invalidate_display(&mut self) {
        self.display.generation.fetch_add(1, Ordering::SeqCst);
        self.branch = None;
        self.bundle = None;
        self.textures.clear();
        self.displays.clear();
        self.uploaded = 0;
    }
}

type DisplayMaps = BTreeMap<Channel, Arc<DisplayImage>>;
type DisplayRequest = (
    u64,
    Arc<ReconstructionBranch>,
    Option<Arc<MaterialBundle>>,
    usize,
);
#[derive(Default)]
struct Pending {
    request: Option<DisplayRequest>,
    shutdown: bool,
}
struct DisplayWorker {
    pending: Arc<(Mutex<Pending>, Condvar)>,
    generation: Arc<AtomicU64>,
    rx: mpsc::Receiver<(u64, Result<DisplayMaps, String>)>,
    handle: Option<thread::JoinHandle<()>>,
}
impl DisplayWorker {
    fn new() -> Self {
        let pending = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let (p, g) = (pending.clone(), generation.clone());
        let handle = thread::spawn(move || {
            loop {
                let (id, branch, bundle, limit) = {
                    let (lock, wake) = &*p;
                    let mut state = lock.lock().unwrap();
                    while state.request.is_none() && !state.shutdown {
                        state = wake.wait(state).unwrap();
                    }
                    if state.shutdown {
                        return;
                    }
                    state.request.take().unwrap()
                };
                let cancelled = || g.load(Ordering::Relaxed) != id;
                let result = prepare_displays(&branch, bundle.as_deref(), limit, &cancelled);
                if !cancelled() && tx.send((id, result)).is_err() {
                    return;
                }
            }
        });
        Self {
            pending,
            generation,
            rx,
            handle: Some(handle),
        }
    }
    fn submit(
        &self,
        branch: Arc<ReconstructionBranch>,
        bundle: Option<Arc<MaterialBundle>>,
        limit: usize,
    ) {
        let id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.pending.0.lock().unwrap().request = Some((id, branch, bundle, limit));
        self.pending.1.notify_one();
    }
}
impl Drop for DisplayWorker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.pending.0.lock().unwrap().shutdown = true;
        self.pending.1.notify_one();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn palette(id: u32) -> [u8; 3] {
    if id == 0 {
        return [24, 24, 28];
    }
    let n = id.wrapping_mul(0x9e3779b9);
    [
        64 + (n & 191) as u8,
        64 + ((n >> 8) & 191) as u8,
        64 + ((n >> 16) & 191) as u8,
    ]
}
fn graph_display(
    graph: &PatternGraph,
    confidence: bool,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<DisplayImage>, String> {
    let [w, h] = crate::preview::bounded_dimensions_with_limit(graph.width, graph.height, limit);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        cancelled_check(cancelled)?;
        for x in 0..w {
            let i = (y * graph.height / h) * graph.width + x * graph.width / w;
            let rgb = if confidence {
                let c = graph.confidence[i].clamp(0., 1.);
                [(255. * (1. - c)) as u8, (255. * c) as u8, 32]
            } else {
                palette(graph.labels[i])
            };
            rgba.extend(rgb);
            rgba.push(255);
        }
    }
    Ok(Arc::new(DisplayImage { size: [w, h], rgba }))
}
fn cancelled_check(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("Display superseded".into())
    } else {
        Ok(())
    }
}
fn raw_display_limited(
    pixels: &Pixels,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<DisplayImage>, String> {
    // Raw linear channel values and encoded normals are sampled without colour-space transforms.
    let [w, h] = crate::preview::bounded_dimensions_with_limit(pixels.width, pixels.height, limit);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        cancelled_check(cancelled)?;
        for x in 0..w {
            let p = pixels.pixel(x * pixels.width / w, y * pixels.height / h);
            for c in 0..3 {
                rgba.push(
                    (p[if pixels.channels < 3 { 0 } else { c }].clamp(0., 1.) * 255.).round() as u8,
                );
            }
            rgba.push(if matches!(pixels.channels, 2 | 4) {
                (p[pixels.channels - 1].clamp(0., 1.) * 255.).round() as u8
            } else {
                255
            });
        }
    }
    Ok(Arc::new(DisplayImage { size: [w, h], rgba }))
}
fn colour_display_limited(
    pixels: &Pixels,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<DisplayImage>, String> {
    let [w, h] = crate::preview::bounded_dimensions_with_limit(pixels.width, pixels.height, limit);
    if [w, h] == [pixels.width, pixels.height] {
        return raw_display_limited(pixels, limit, cancelled);
    }
    // Filter directly into the bounded buffer. Do not clone a native 4K float image
    // or allocate native-sized mip working storage merely to produce a thumbnail.
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        cancelled_check(cancelled)?;
        let (top, bottom) = (
            y * pixels.height / h,
            ((y + 1) * pixels.height / h).max(y * pixels.height / h + 1),
        );
        for x in 0..w {
            let (left, right) = (
                x * pixels.width / w,
                ((x + 1) * pixels.width / w).max(x * pixels.width / w + 1),
            );
            let mut sum = [0_f32; 4];
            for sy in top..bottom {
                if sy % 64 == 0 {
                    cancelled_check(cancelled)?;
                }
                for sx in left..right {
                    let p = pixels.pixel(sx, sy);
                    let alpha = if matches!(pixels.channels, 2 | 4) {
                        p[pixels.channels - 1]
                    } else {
                        1.
                    };
                    for c in 0..3 {
                        sum[c] += crate::pixels::linear(p[if pixels.channels < 3 { 0 } else { c }])
                            * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            for c in 0..3 {
                let linear = if sum[3] > 1e-8 { sum[c] / sum[3] } else { 0. };
                rgba.push((crate::pixels::srgb(linear).clamp(0., 1.) * 255.).round() as u8);
            }
            rgba.push((sum[3] / ((right - left) * (bottom - top)) as f32 * 255.).round() as u8);
        }
    }
    Ok(Arc::new(DisplayImage { size: [w, h], rgba }))
}
#[cfg(test)]
fn raw_display(pixels: &Pixels, cancelled: &dyn Fn() -> bool) -> Result<Arc<DisplayImage>, String> {
    raw_display_limited(pixels, 2048, cancelled)
}
#[cfg(test)]
fn colour_display(
    pixels: &Pixels,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<DisplayImage>, String> {
    colour_display_limited(pixels, 2048, cancelled)
}
fn prepare_displays(
    branch: &ReconstructionBranch,
    bundle: Option<&MaterialBundle>,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<DisplayMaps, String> {
    let mut maps = BTreeMap::new();
    let graph = bundle.map_or(branch.graph.as_ref(), |b| b.graph.as_ref());
    maps.insert(Channel::Ids, graph_display(graph, false, limit, cancelled)?);
    maps.insert(
        Channel::Confidence,
        graph_display(graph, true, limit, cancelled)?,
    );
    if let Some(b) = bundle {
        for (ch, p) in [(Channel::Colour, &b.colour), (Channel::Ink, &b.ink)] {
            maps.insert(ch, colour_display_limited(p, limit, cancelled)?);
        }
        for (ch, p) in [
            (Channel::Height, &b.height),
            (Channel::Normal, &b.normal),
            (Channel::Lines, &b.lines),
            (Channel::RepairMask, &b.repair_mask),
        ] {
            maps.insert(ch, raw_display_limited(p, limit, cancelled)?);
        }
    }
    Ok(maps)
}

impl Workbench {
    pub fn reconstruction_view_state(&self) -> serde_json::Value {
        json!({"artist_task":self.reconstruction_ui.artist.task.key(),"canvas_action":self.reconstruction_ui.artist.action.map(|a|a.key()),"repair_target":self.reconstruction_ui.repair_rect,"repair_offset":self.reconstruction_ui.repair_offset,"repair_target_ready":self.reconstruction_ui.artist.target_ready,"repair_source_ready":self.reconstruction_ui.artist.source_ready,"overlap_rect":self.reconstruction_ui.artist.overlap_rect,"overlap_upper":self.reconstruction_ui.overlap_upper,"overlap_lower":self.reconstruction_ui.overlap_lower,"line_settings":self.reconstruction_ui.settings.lines,"live_preview":self.surface_preview_state(),"display_is_live":self.reconstruction_ui.display_is_live && !self.reconstruction_ui.textures.is_empty(),"surface":self.surface_view_state(),"layer_id":self.reconstruction_layer,"relief_scale":self.reconstruction_ui.settings.relief_scale,"preview_active":self.reconstruction_ui.preview.is_some(),"preview_size":self.reconstruction_ui.preview.as_ref().map(|p|[p.2.colour.width,p.2.colour.height]),"selected_id":self.reconstruction_ui.selected_id,"channel":format!("{:?}",self.reconstruction_ui.view).to_lowercase(),"tool":format!("{:?}",self.reconstruction_ui.tool).to_lowercase(),"active":self.reconstruction_ui.active,"display_ready":!self.reconstruction_ui.textures.is_empty(),"display_size":self.reconstruction_ui.displays.get(&Channel::Ids).map(|i|i.size),"display_bytes":self.reconstruction_ui.displays.values().map(|i|i.rgba.len()).sum::<usize>(),"stroke_points":self.reconstruction_ui.stroke.len(),"seed_count":self.reconstruction_ui.settings.analysis.seeds.len(),"guide_count":self.reconstruction_ui.settings.analysis.guides.len()})
    }
    pub(super) fn reconstruction_generated_active(&self) -> bool {
        if !self.reconstruction_ui.active {
            return false;
        }
        if !self.reconstruction_layer_view() {
            if self.workspace.target != Target::Final {
                return false;
            }
            return self.evaluation.as_ref().is_some_and(|e| {
                e.material.is_some()
                    && e.material_layer.is_some_and(|id| {
                        self.session
                            .document
                            .layers
                            .iter()
                            .any(|l| l.id == id && l.enabled)
                            && self.session.document.reconstruction_state(id).is_some_and(
                                |branch| {
                                    crate::engine::reconstruction_binding(
                                        &self.session.document,
                                        id,
                                        &branch.settings,
                                    )
                                    .is_ok_and(|binding| binding == branch.stack_hash)
                                },
                            )
                    })
            });
        }
        self.reconstruction_status.state != "stale"
            && self
                .session
                .document
                .layers
                .iter()
                .any(|l| Some(l.id) == self.reconstruction_layer && l.enabled)
            && self
                .session
                .document
                .reconstruction
                .as_ref()
                .is_some_and(|b| b.stack_hash == self.reconstruction_binding(&b.settings))
            && (self.reconstruction_bundle.is_some() || self.reconstruction_ui.preview.is_some())
    }
    pub(super) fn reconstruction_authoring_view(&self) -> bool {
        self.workspace.inspector == 0 && self.reconstruction_layer_view()
    }
    fn reconstruction_layer_view(&self) -> bool {
        // Lighting/diagnostics inspectors change controls, not the output frame.
        self.workspace.target == Target::Layer
            && self.selected == self.reconstruction_layer
            && self.reconstruction_layer.is_some()
    }
    pub(super) fn show_reconstruction_preview(
        &mut self,
        branch: Arc<ReconstructionBranch>,
        bundle: Arc<MaterialBundle>,
    ) {
        if self.reconstruction_job_layer == self.reconstruction_layer {
            self.reconstruction_ui.preview = Some((self.reconstruction_status.id, branch, bundle));
        }
    }
    pub(super) fn sync_reconstruction_display(&mut self, ctx: &egui::Context) {
        if self
            .reconstruction_ui
            .artist
            .binding
            .is_some_and(|b| b != (self.reconstruction_layer, self.session.revision))
            || (self.reconstruction_ui.artist.action.is_some()
                && (!self.artist_canvas_ready() || !self.reconstruction_authoring_view()))
        {
            self.reconstruction_ui.artist.invalidate();
        }
        if self.reconstruction_ui.layer != self.reconstruction_layer {
            if let (Some(layer), Some(base)) = (
                self.reconstruction_ui.layer,
                self.reconstruction_ui.authored_settings.clone(),
            ) {
                self.reconstruction_ui
                    .drafts
                    .insert(layer, (base, self.reconstruction_ui.settings.clone()));
            }
            self.reconstruction_ui.layer = self.reconstruction_layer;
            self.reconstruction_ui.advanced_open = false;
            self.reconstruction_ui.artist = Default::default();
            if self.selected == self.reconstruction_layer && self.reconstruction_layer.is_some() {
                self.reconstruction_ui.view = Channel::Clay;
                self.workspace.mode = ViewMode::Split;
                self.workspace.preview.shape = Shape::Relief;
                self.workspace.preview.unlit = false;
                self.workspace.channel = None;
            }
            self.reconstruction_ui.selected_id = 0;
            self.reconstruction_ui.region_draft = None;
            self.reconstruction_ui.merge_ids.clear();
            self.reconstruction_ui.group_id = 0;
            self.reconstruction_ui.group_base = None;
            self.reconstruction_ui.group_name = "New group".into();
            self.reconstruction_ui.group_modifier = Default::default();
            self.reconstruction_ui.overlap_upper = 0;
            self.reconstruction_ui.overlap_lower = 0;
            self.reconstruction_ui.overlap_height = 0.05;
            self.reconstruction_ui.stroke.clear();
            self.reconstruction_ui.preview = None;
            self.reconstruction_ui.authored_branch = None;
            self.reconstruction_ui.authored_settings = None;
            let accepted = self
                .reconstruction_layer
                .and_then(|id| self.session.document.reconstruction_settings(id))
                .cloned();
            self.reconstruction_ui.settings = self
                .reconstruction_layer
                .and_then(|id| self.reconstruction_ui.drafts.remove(&id))
                .filter(|(base, _)| Some(base) == accepted.as_ref())
                .map(|(_, draft)| draft)
                .unwrap_or_else(|| accepted.clone().unwrap_or_default());
            self.reconstruction_ui.authored_settings = accepted;
        }
        let authored_settings = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_settings(id))
            .cloned();
        if authored_settings != self.reconstruction_ui.authored_settings {
            self.reconstruction_ui.settings = authored_settings.clone().unwrap_or_default();
            self.reconstruction_ui.authored_settings = authored_settings;
        }
        if self.reconstruction_status.state != "running"
            || self.reconstruction_job_layer != self.reconstruction_layer
            || self
                .reconstruction_ui
                .preview
                .as_ref()
                .is_some_and(|p| p.0 != self.reconstruction_status.id)
        {
            self.reconstruction_ui.preview = None;
        }
        let authored = self.session.document.reconstruction.clone();
        let authored_changed = match (&authored, &self.reconstruction_ui.authored_branch) {
            (Some(a), Some(b)) => {
                a.input_hash != b.input_hash
                    || a.settings != b.settings
                    || !Arc::ptr_eq(&a.graph, &b.graph)
                    || a.repairs != b.repairs
            }
            (None, None) => false,
            _ => true,
        };
        if authored_changed {
            self.reconcile_artist_group();
            self.reconstruction_ui.region_draft = None;
        }
        self.reconstruction_ui.authored_branch = authored;
        let authoring = self.reconstruction_layer_view();
        let live = authoring.then(|| self.surface_live_preview()).flatten();
        let branch = if let Some(preview) = &live {
            Some(preview.branch.clone())
        } else if authoring {
            self.reconstruction_ui
                .preview
                .as_ref()
                .map(|p| p.1.clone())
                .or_else(|| self.session.document.reconstruction.clone())
                .filter(|b| {
                    self.session
                        .document
                        .layers
                        .iter()
                        .any(|l| Some(l.id) == self.reconstruction_layer && l.enabled)
                        && self.reconstruction_status.state != "stale"
                        && b.stack_hash == self.reconstruction_binding(&b.settings)
                })
        } else {
            self.evaluation
                .as_ref()
                .and_then(|e| e.material_layer)
                .and_then(|id| self.session.document.reconstruction_state(id))
                .cloned()
                .filter(|_| self.reconstruction_generated_active())
        };
        let bundle = if let Some(preview) = &live {
            Some(preview.bundle.clone())
        } else if !authoring && self.workspace.target == Target::Final {
            self.evaluation.as_ref().and_then(|e| e.material.clone())
        } else if branch.is_some() {
            self.reconstruction_ui
                .preview
                .as_ref()
                .map(|p| p.2.clone())
                .or_else(|| self.reconstruction_bundle.clone())
        } else {
            None
        };
        let same_branch = match (&branch, &self.reconstruction_ui.branch) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_bundle = match (&bundle, &self.reconstruction_ui.bundle) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_branch || !same_bundle {
            self.reconstruction_ui.display_is_live = live.is_some();
            self.reconstruction_ui.textures.clear();
            self.reconstruction_ui.displays.clear();
            if self.reconstruction_status.state == "stale" {
                self.reconstruction_ui.stroke.clear();
            }
            self.reconstruction_ui.branch = branch.clone();
            self.reconstruction_ui.bundle = bundle.clone();
            if let Some(branch) = branch {
                self.reconstruction_ui.display.submit(
                    branch,
                    bundle,
                    self.settings().preview_max_side,
                );
            } else {
                self.reconstruction_ui
                    .display
                    .generation
                    .fetch_add(1, Ordering::SeqCst);
            }
        }
        while let Ok((id, result)) = self.reconstruction_ui.display.rx.try_recv() {
            if id
                != self
                    .reconstruction_ui
                    .display
                    .generation
                    .load(Ordering::SeqCst)
            {
                continue;
            }
            match result {
                Ok(maps) => {
                    for (ch, image) in &maps {
                        let options = if *ch == Channel::Ids {
                            egui::TextureOptions::NEAREST
                        } else {
                            egui::TextureOptions::LINEAR
                        };
                        self.reconstruction_ui.textures.insert(
                            *ch,
                            ctx.load_texture(
                                format!("reconstruction-{ch:?}"),
                                egui::ColorImage::from_rgba_unmultiplied(image.size, &image.rgba),
                                options,
                            ),
                        );
                    }
                    self.reconstruction_ui.displays = maps;
                    self.reconstruction_ui.uploaded = id;
                    self.reconstruction_ui.renderer_generated = false;
                }
                Err(e) => self.workspace.notice = e,
            }
        }
        let generated = self.reconstruction_generated_active()
            && self
                .reconstruction_ui
                .displays
                .contains_key(&Channel::Normal);
        if !generated && self.reconstruction_ui.renderer_generated {
            // Force imported maps to be rebound, without modifying their authored assets.
            self.workspace.map_textures.remove(&MapSlot::Normal);
            self.workspace.map_textures.remove(&MapSlot::Height);
            if let Some(renderer) = &self.material_renderer
                && let Ok(mut renderer) = renderer.lock()
            {
                // Empty imported slots also need a neutral GPU map: the map cache
                // otherwise has no asset identity to trigger a replacement upload.
                renderer.map(MapSlot::Normal, None, String::new());
                renderer.map(MapSlot::Height, None, String::new());
            }
            self.sync_material_maps(ctx);
            if let Some(e) = &self.evaluation {
                self.material_presentation.submit_with_limit(
                    e.output.clone(),
                    e.output.clone(),
                    0,
                    false,
                    self.settings().preview_max_side,
                );
            }
            self.reconstruction_ui.renderer_generated = false;
        }
        if let Some(renderer) = &self.material_renderer
            && let Ok(mut renderer) = renderer.lock()
        {
            renderer.generated_geometry = generated;
            renderer.clay = generated
                && self.reconstruction_layer_view()
                && self.reconstruction_ui.view == Channel::Clay;
            if generated {
                renderer.relief_scale = if authoring {
                    self.reconstruction_ui
                        .branch
                        .as_ref()
                        .map_or(0.02, |b| b.settings.relief_scale)
                } else {
                    self.evaluation
                        .as_ref()
                        .and_then(|e| e.material_settings.as_ref())
                        .map_or(0.02, |s| s.relief_scale)
                } * self
                    .reconstruction_ui
                    .bundle
                    .as_ref()
                    .map_or(1., |b| crate::reconstruction::export::height_encoding(b).1);
                if !self.reconstruction_ui.renderer_generated
                    || renderer.identities[0]
                        != format!("reconstruction-{}", self.reconstruction_ui.uploaded)
                {
                    if let Some(colour) = self.reconstruction_ui.displays.get(&Channel::Colour) {
                        renderer.colour(colour.clone());
                    }
                    for (slot, ch) in [
                        (MapSlot::Normal, Channel::Normal),
                        (MapSlot::Height, Channel::Height),
                    ] {
                        renderer.map(
                            slot,
                            self.reconstruction_ui.displays.get(&ch).cloned(),
                            format!("reconstruction-{}", self.reconstruction_ui.uploaded),
                        );
                    }
                    self.reconstruction_ui.renderer_generated = true;
                }
            }
        }
    }
    pub(super) fn reconstruction_texture(&self) -> Option<egui::TextureHandle> {
        if !self.reconstruction_generated_active() {
            return None;
        }
        if self.reconstruction_layer_view()
            && self.reconstruction_bundle.is_none()
            && self.reconstruction_ui.preview.is_none()
            && self
                .session
                .document
                .reconstruction
                .as_ref()
                .is_some_and(|b| !b.repairs.is_empty())
        {
            return None;
        }
        self.reconstruction_ui
            .textures
            .get(&if !self.reconstruction_layer_view()
                || self.reconstruction_ui.view == Channel::Clay
            {
                Channel::Colour
            } else {
                self.reconstruction_ui.view
            })
            .cloned()
    }
    pub(super) fn reconstruction_requires_raw_map(&self) -> bool {
        self.reconstruction_ui.active
            && self.reconstruction_layer_view()
            && !matches!(self.reconstruction_ui.view, Channel::Colour | Channel::Clay)
    }
    pub(super) fn reconstruction_properties(&mut self, ui: &mut egui::Ui) {
        if self.reconstruction_ui.advanced_open {
            self.reconstruction_artist_properties(ui);
        } else {
            self.surface_properties(ui);
        }
    }
    pub(super) fn reconstruction_result<T>(&mut self, result: Result<T, String>) {
        match result {
            Ok(_) => self.workspace.notice = "Reconstruction updated".into(),
            Err(e) => self.workspace.notice = e,
        }
    }
    pub(super) fn reconstruction_canvas(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        area: Rect,
        response: &egui::Response,
    ) {
        if matches!(self.reconstruction_ui.tool, Tool::Paint | Tool::Split)
            && self
                .session
                .document
                .reconstruction
                .as_ref()
                .is_some_and(|b| b.settings != self.reconstruction_ui.settings)
        {
            self.reconstruction_ui.stroke.clear();
            return;
        }
        if !self.reconstruction_authoring_view()
            || !self.reconstruction_ui.active
            || self.reconstruction_status.state == "stale"
            || self.reconstruction_ui.preview.is_some()
            || self.surface_live_preview().is_some()
            || (self.reconstruction_status.state == "running"
                && self.reconstruction_status.operation == "edit")
        {
            return;
        }
        let Some(branch) = self.session.document.reconstruction.clone() else {
            return;
        };
        if !self
            .session
            .document
            .layers
            .iter()
            .any(|l| Some(l.id) == self.reconstruction_layer && l.enabled)
            || branch.stack_hash != self.reconstruction_binding(&branch.settings)
            || (self.reconstruction_bundle.is_none() && !branch.repairs.is_empty())
        {
            return;
        }
        let graph = self
            .reconstruction_bundle
            .as_ref()
            .map_or(branch.graph.clone(), |b| b.graph.clone());
        if self.reconstruction_artist_canvas(ui, rect, area, response, &graph) {
            return;
        }
        self.workspace
            .regions
            .insert("reconstruction-image".into(), rect);
        self.workspace
            .regions
            .insert("reconstruction-canvas".into(), area);
        if self.reconstruction_ui.overlay
            && self.reconstruction_ui.view == Channel::Colour
            && let Some(tex) = self.reconstruction_ui.textures.get(&Channel::Ids)
        {
            ui.painter()
                .with_clip_rect(area.intersect(ui.clip_rect()))
                .image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::from_white_alpha(65),
                );
        }
        let point = response
            .interact_pointer_pos()
            .filter(|p| rect.contains(*p) && area.contains(*p))
            .map(|p| {
                [
                    ((p.x - rect.left()) / rect.width() * graph.width as f32)
                        .clamp(0., graph.width.saturating_sub(1) as f32),
                    ((p.y - rect.top()) / rect.height() * graph.height as f32)
                        .clamp(0., graph.height.saturating_sub(1) as f32),
                ]
            });
        let primary = (response.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_down()))
            || response.dragged_by(egui::PointerButton::Primary)
            || response.clicked_by(egui::PointerButton::Primary)
            || response.drag_started_by(egui::PointerButton::Primary);
        if primary && let Some(p) = point {
            if self.reconstruction_ui.tool == Tool::Pick {
                let id = graph.labels[p[1] as usize * graph.width + p[0] as usize];
                self.reconstruction_ui.selected_id = id;
                self.reconstruction_ui.region_draft = None;
            } else {
                if self.reconstruction_ui.stroke.is_empty() {
                    self.reconstruction_ui.stroke_revision = self.session.revision;
                }
                if self.reconstruction_ui.stroke.len() < 8192
                    && self
                        .reconstruction_ui
                        .stroke
                        .last()
                        .is_none_or(|last| (last[0] - p[0]).abs() + (last[1] - p[1]).abs() >= 0.5)
                {
                    self.reconstruction_ui.stroke.push(p);
                }
            }
        }
        if !self.reconstruction_ui.stroke.is_empty() {
            let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
            let points: Vec<Pos2> = self
                .reconstruction_ui
                .stroke
                .iter()
                .map(|p| {
                    Pos2::new(
                        rect.left() + p[0] / graph.width as f32 * rect.width(),
                        rect.top() + p[1] / graph.height as f32 * rect.height(),
                    )
                })
                .collect();
            for segment in points.windows(2) {
                painter.line_segment(
                    [segment[0], segment[1]],
                    egui::Stroke::new(2_f32, Color32::YELLOW),
                );
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                let points = std::mem::take(&mut self.reconstruction_ui.stroke);
                if self.session.revision != self.reconstruction_ui.stroke_revision {
                    self.workspace.notice = "Stroke discarded because the document changed".into();
                    return;
                }
                let id = self.reconstruction_ui.selected_id;
                let radius = self.reconstruction_ui.brush_radius;
                match self.reconstruction_ui.tool {
                    Tool::Paint | Tool::Split => {
                        let action = json!({"type":if self.reconstruction_ui.tool==Tool::Paint{"paint"}else{"split"},"id":id,"points":points,"radius":radius});
                        let result = self.edit_reconstruction(action);
                        self.reconstruction_result(result);
                    }
                    Tool::Seed => {
                        let p = points[0];
                        self.reconstruction_ui.settings.analysis.seeds.push(Seed {
                            x: p[0] as u32,
                            y: p[1] as u32,
                            id: if id == 0 {
                                self.reconstruction_ui
                                    .settings
                                    .analysis
                                    .seeds
                                    .iter()
                                    .map(|s| s.id.saturating_add(1))
                                    .max()
                                    .unwrap_or(graph.next_id)
                                    .max(graph.next_id)
                            } else {
                                id
                            },
                        });
                        self.workspace.notice = "Seed added. Analyse pieces to apply it.".into();
                    }
                    Tool::BoundaryGuide => {
                        if points.len() >= 2 {
                            self.reconstruction_ui
                                .settings
                                .analysis
                                .guides
                                .push(BoundaryGuide { points, radius });
                            self.workspace.notice =
                                "Boundary guide added. Analyse pieces to apply it.".into();
                        } else {
                            self.workspace.notice =
                                "Drag a boundary guide through at least two image points.".into();
                        }
                    }
                    Tool::Pick => {}
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colour_thumbnail_filters_in_linear_light_without_filtering_data_values() {
        let mut data = Vec::new();
        for _y in 0..8 {
            for x in 0..4096 {
                data.extend([if x % 2 == 0 { 0. } else { 1. }; 3]);
            }
        }
        let pixels = Pixels::new(4096, 8, 3, data).unwrap();
        let colour = colour_display(&pixels, &|| false).unwrap();
        let raw = raw_display(&pixels, &|| false).unwrap();
        assert_eq!(colour.size, [2048, 4]);
        assert_eq!(&colour.rgba[..4], &[188, 188, 188, 255]);
        assert_eq!(&raw.rgba[..4], &[0, 0, 0, 255]);
        assert!(colour_display(&pixels, &|| true).is_err());
    }
    fn small_branch(size: usize) -> (Arc<ReconstructionBranch>, Arc<MaterialBundle>) {
        let p = Pixels::new(size, size, 3, vec![0.5; size * size * 3]).unwrap();
        let settings = ReconstructionSettings::default();
        let graph = Arc::new(
            crate::reconstruction::analysis::analyze(&p, &settings.analysis, &|| false).unwrap(),
        );
        let bundle = Arc::new(
            crate::reconstruction::relief::generate(
                &p,
                &graph,
                &settings,
                &[],
                None,
                None,
                &|| false,
            )
            .unwrap(),
        );
        let branch = Arc::new(ReconstructionBranch {
            enabled: true,
            input_hash: crate::reconstruction::input_hash(&p),
            stack_hash: String::new(),
            input: crate::engine::import_source("Preview test", None, &p.png().unwrap()).unwrap(),
            graph,
            settings,
            repairs: vec![],
            bundle: None,
        });
        (branch, bundle)
    }
    #[test]
    fn final_display_uses_evaluated_material_and_authoring_uses_its_own_output_frame() {
        let mut app = Workbench::demo().unwrap();
        app.document.layers.clear();
        let ctx = egui::Context::default();
        let (mut branch, accepted) = small_branch(32);
        let id = app
            .document
            .add(
                "Authoring",
                crate::document::Operation::Reconstruction {
                    settings: branch.settings.clone(),
                    state: None,
                    sources: Default::default(),
                },
            )
            .unwrap();
        app.select_reconstruction_layer(id).unwrap();
        Arc::make_mut(&mut branch).stack_hash = app.reconstruction_binding(&branch.settings);
        app.document
            .set_reconstruction_state(id, Some(branch.clone()))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(id));
        app.reconstruction_bundle = Some(accepted.clone());
        let (_, mut final_bundle) = small_branch(16);
        let final_colour = Arc::new(Pixels::new(16, 16, 3, vec![0.2; 16 * 16 * 3]).unwrap());
        Arc::make_mut(&mut final_bundle).colour = final_colour.clone();
        app.evaluation = Some(crate::engine::Evaluation {
            source: accepted.colour.clone(),
            stages: vec![(id, accepted.colour.clone())],
            stage_metadata: vec![(id, [accepted.colour.width, accepted.colour.height])],
            output: final_colour,
            diagnostics: vec![],
            material: Some(final_bundle.clone()),
            material_layer: Some(id),
            material_settings: Some(branch.settings.clone()),
            reconstruction_issues: vec![],
        });
        // Final can include a crop and later colour filters, independently of the selected node.
        for (target, size, expected) in [
            (Target::Final, [16, 16], final_bundle),
            (Target::Layer, [32, 32], accepted),
        ] {
            app.workspace.target = target;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                app.sync_reconstruction_display(&ctx);
                if app
                    .reconstruction_ui
                    .displays
                    .get(&Channel::Colour)
                    .is_some_and(|d| d.size == size)
                {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let display = app
                .reconstruction_ui
                .displays
                .get(&Channel::Colour)
                .unwrap();
            assert_eq!(
                display.rgba,
                colour_display(&expected.colour, &|| false).unwrap().rgba
            );
            assert_eq!(app.reconstruction_authoring_view(), target == Target::Layer);
        }
        app.document.layers[0].enabled = false;
        app.sync_reconstruction_display(&ctx);
        assert!(!app.reconstruction_generated_active());
        assert!(app.reconstruction_texture().is_none());
    }
    #[test]
    fn draft_preview_is_separate_from_accepted_export_bundle_and_cancellation_restores_it() {
        let mut app = Workbench::demo().unwrap();
        let ctx = egui::Context::default();
        let (mut branch, accepted) = small_branch(32);
        let id = app
            .document
            .add(
                "Preview reconstruction",
                crate::document::Operation::Reconstruction {
                    settings: branch.settings.clone(),
                    state: None,
                    sources: Default::default(),
                },
            )
            .unwrap();
        app.select_reconstruction_layer(id).unwrap();
        let binding = app.reconstruction_binding(&branch.settings);
        Arc::make_mut(&mut branch).stack_hash = binding;
        let (_, draft) = small_branch(16);
        app.document
            .set_reconstruction_state(id, Some(branch.clone()))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(id));
        app.reconstruction_bundle = Some(accepted.clone());
        app.reconstruction_job_layer = Some(id);
        app.reconstruction_status.id = 91;
        app.reconstruction_status.state = "running".into();
        app.sync_reconstruction_display(&ctx);
        app.reconstruction_ui
            .settings
            .analysis
            .seeds
            .push(Seed { x: 2, y: 2, id: 1 });
        let revision = app.revision;
        app.show_reconstruction_preview(branch, draft);
        let start = std::time::Instant::now();
        loop {
            app.sync_reconstruction_display(&ctx);
            if app.reconstruction_view_state()["display_size"] == json!([16, 16]) {
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(app.reconstruction_view_state()["preview_active"], true);
        assert!(Arc::ptr_eq(
            app.reconstruction_bundle.as_ref().unwrap(),
            &accepted
        ));
        assert_eq!(app.reconstruction_view_state()["seed_count"], 1);
        assert_eq!(app.revision, revision);
        app.reconstruction_status.state = "cancelled".into();
        let start = std::time::Instant::now();
        loop {
            app.sync_reconstruction_display(&ctx);
            if app.reconstruction_view_state()["display_size"] == json!([32, 32]) {
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(app.reconstruction_view_state()["preview_active"], false);
        assert!(Arc::ptr_eq(
            app.reconstruction_bundle.as_ref().unwrap(),
            &accepted
        ));
        assert_eq!(app.reconstruction_view_state()["seed_count"], 1);

        // A new analysis can be running while the accepted graph still belongs
        // to the previous colour stack. Its IDs must not overlay the new input.
        app.document.layers.clear();
        app.reconstruction_status.state = "running".into();
        app.reconstruction_status.operation = "analyze".into();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(app.reconstruction_view_state()["display_ready"], false);
        assert!(app.reconstruction_texture().is_none());
        assert!(!app.reconstruction_generated_active());
    }
}
