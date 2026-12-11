//! Isolated native geometry lab. Run with `cargo run --example surface_lab`.
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{
        PatternGraph,
        surface::{self, SurfaceProposal, SurfacePrototype, SurfaceResult},
        surface_view::{self, SurfaceView},
    },
};
#[path = "support/surface_cases.rs"]
mod surface_cases;
use surface_cases::SurfaceCase;

#[derive(Clone, Copy)]
enum Edit {
    Control(usize, usize, f32),
    Depth(f32),
    Edge(f32),
    Thickness(f32),
    FrontRise(f32),
    Reset,
}
/// All UI and smoke edits pass through the same mutation boundary.
fn apply_edit(p: &mut SurfaceProposal, automatic: &SurfaceProposal, edit: Edit) {
    match edit {
        Edit::Control(row, col, v) => p.prototype.control[row][col] = v.clamp(-0.7, 0.7),
        Edit::Depth(v) => p.prototype.depth_gain = v.clamp(0., 3.),
        Edit::Edge(v) => p.prototype.edge_width = v.clamp(0., 0.3),
        Edit::Thickness(v) => p.prototype.thickness = v.clamp(0., 0.3),
        Edit::FrontRise(v) => {
            let delta = v.clamp(-0.3, 0.3) - front_rise(&p.prototype);
            for (i, row) in p.prototype.control.iter_mut().enumerate() {
                for h in row {
                    *h = (*h + delta * (i as f32 / 3. - 0.5)).clamp(-0.7, 0.7);
                }
            }
        }
        Edit::Reset => *p = automatic.clone(),
    }
}
fn front_rise(p: &SurfacePrototype) -> f32 {
    (p.control[3].iter().sum::<f32>() - p.control[0].iter().sum::<f32>()) / 4.
}

/// Cross-section control handles edit one row of the actual 4x4 shared patch.
fn profile_editor(ui: &mut egui::Ui, p: &SurfacePrototype, row: usize) -> (Rect, Option<Edit>) {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 135.),
        Sense::click_and_drag(),
    );
    let plot = rect.shrink2(Vec2::new(13., 12.));
    let point = |x: f32, h: f32| {
        Pos2::new(
            egui::lerp(plot.x_range(), x),
            egui::lerp(plot.y_range(), (0.7 - h) / 1.4),
        )
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 5., Color32::from_gray(22));
    painter.line_segment(
        [point(0., 0.), point(1., 0.)],
        Stroke::new(1_f32, Color32::from_gray(80)),
    );
    let curve: Vec<_> = (0..=80)
        .map(|i| {
            let t = i as f32 / 80.;
            point(t, surface::evaluate_patch(p, t, row as f32 / 3.))
        })
        .collect();
    painter.add(egui::Shape::line(
        curve,
        Stroke::new(2_f32, Color32::from_rgb(83, 198, 192)),
    ));
    for c in 0..4 {
        painter.circle_filled(
            point(c as f32 / 3., p.control[row][c]),
            5.,
            Color32::from_rgb(246, 187, 99),
        );
    }
    let edit = if response.dragged() || response.clicked() {
        response.interact_pointer_pos().map(|pos| {
            let col =
                (((pos.x - plot.left()) / plot.width() * 3.).round() as i32).clamp(0, 3) as usize;
            let value = (0.7 - (pos.y - plot.top()) / plot.height() * 1.4).clamp(-0.7, 0.7);
            Edit::Control(row, col, value)
        })
    } else {
        None
    };
    (rect, edit)
}

struct Work {
    revision: u64,
    case: usize,
    graph: PatternGraph,
    automatic: SurfaceProposal,
    current: SurfaceProposal,
    view: SurfaceView,
}
struct Ready {
    revision: u64,
    case: usize,
    automatic: SurfaceResult,
    current: SurfaceResult,
    auto_clay: Pixels,
    clay: Pixels,
    millis: u128,
}
struct Worker {
    tx: mpsc::Sender<Work>,
    rx: mpsc::Receiver<Result<Ready, (u64, String)>>,
    latest: Arc<AtomicU64>,
}
impl Worker {
    fn new(ctx: egui::Context) -> Self {
        let (tx, requests) = mpsc::channel::<Work>();
        let (reply, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let current = latest.clone();
        std::thread::spawn(move || {
            let mut cache: Option<(usize, u32, SurfaceResult)> = None;
            while let Ok(mut job) = requests.recv() {
                while let Ok(newer) = requests.try_recv() {
                    job = newer;
                }
                let cancel = || current.load(Ordering::Relaxed) != job.revision;
                let start = Instant::now();
                let result = (|| {
                    if cache.as_ref().is_none_or(|(case, id, _)| {
                        *case != job.case || *id != job.automatic.representative_id
                    }) {
                        cache = Some((
                            job.case,
                            job.automatic.representative_id,
                            surface::generate(&job.graph, &job.automatic, &cancel)?,
                        ));
                    }
                    let automatic = cache.as_ref().unwrap().2.clone();
                    let edited = surface::generate(&job.graph, &job.current, &cancel)?;
                    let auto_clay = surface_view::render(
                        &automatic.height,
                        &automatic.normal,
                        &job.view,
                        480,
                        280,
                        &cancel,
                    )?;
                    let clay = surface_view::render(
                        &edited.height,
                        &edited.normal,
                        &job.view,
                        480,
                        280,
                        &cancel,
                    )?;
                    Ok(Ready {
                        revision: job.revision,
                        case: job.case,
                        automatic,
                        current: edited,
                        auto_clay,
                        clay,
                        millis: start.elapsed().as_millis(),
                    })
                })();
                if !cancel() {
                    let _ = reply.send(result.map_err(|e| (job.revision, e)));
                    ctx.request_repaint();
                }
            }
        });
        Self { tx, rx, latest }
    }
}
struct Display {
    source: egui::TextureHandle,
    height: egui::TextureHandle,
    normal: egui::TextureHandle,
    auto_clay: egui::TextureHandle,
    clay: egui::TextureHandle,
    height_min: f32,
    height_span: f32,
}
fn texture(ctx: &egui::Context, name: &str, p: &Pixels) -> egui::TextureHandle {
    // Textures are display-only. Canonical float geometry stays untouched.
    let longest = p.width.max(p.height) as f32;
    let ratio = (384. / longest).min(1.);
    let w = (p.width as f32 * ratio).round() as usize;
    let h = (p.height as f32 * ratio).round() as usize;
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let pixel = p.pixel(
                (x * p.width / w).min(p.width - 1),
                (y * p.height / h).min(p.height - 1),
            );
            for c in 0..3 {
                data.push((pixel[c.min(p.channels - 1)].clamp(0., 1.) * 255.).round() as u8);
            }
        }
    }
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgb([w, h], &data),
        egui::TextureOptions::LINEAR,
    )
}
fn height_display(p: &Pixels) -> (Pixels, f32, f32) {
    let min = p.data.iter().copied().fold(f32::INFINITY, f32::min);
    let max = p.data.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let span = (max - min).max(1e-6);
    let mut display = p.clone();
    for x in &mut display.data {
        *x = (*x - min) / span;
    }
    (display, min, span)
}
struct Smoke {
    directory: PathBuf,
    step: usize,
    requested: bool,
    frames_ready: usize,
    records: Vec<serde_json::Value>,
    started: Instant,
}
struct Lab {
    cases: Vec<SurfaceCase>,
    case: usize,
    automatic: SurfaceProposal,
    current: SurfaceProposal,
    row: usize,
    view: SurfaceView,
    worker: Worker,
    revision: u64,
    submitted: u64,
    last_submit: Instant,
    ready: Option<Ready>,
    display: Option<Display>,
    error: Option<String>,
    show_auto: bool,
    smoke: Option<Smoke>,
}
impl Lab {
    fn new(
        ctx: egui::Context,
        cases: Vec<SurfaceCase>,
        smoke: Option<PathBuf>,
    ) -> Result<Self, String> {
        let automatic = surface::propose(&cases[0].source, &cases[0].graph, None, &|| false)?;
        Ok(Self {
            cases,
            case: 0,
            current: automatic.clone(),
            automatic,
            row: 1,
            view: SurfaceView::default(),
            worker: Worker::new(ctx),
            revision: 1,
            submitted: 0,
            last_submit: Instant::now() - Duration::from_secs(1),
            ready: None,
            display: None,
            error: None,
            show_auto: true,
            smoke: smoke.map(|directory| Smoke {
                directory,
                step: 0,
                requested: false,
                frames_ready: 0,
                records: vec![],
                started: Instant::now(),
            }),
        })
    }
    fn dirty(&mut self) {
        self.revision += 1;
        self.worker.latest.store(self.revision, Ordering::Relaxed);
    }
    fn edit(&mut self, edit: Edit) {
        if self.show_auto {
            self.current = self.automatic.clone();
        }
        apply_edit(&mut self.current, &self.automatic, edit);
        self.show_auto = matches!(edit, Edit::Reset);
        self.dirty();
    }
    fn select(&mut self, case: usize, id: Option<u32>) {
        match surface::propose(
            &self.cases[case].source,
            &self.cases[case].graph,
            id,
            &|| false,
        ) {
            Ok(p) => {
                self.case = case;
                self.automatic = p.clone();
                self.current = p;
                self.ready = None;
                self.display = None;
                self.error = None;
                self.show_auto = true;
                self.dirty();
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn submit(&mut self) {
        // At most 10 requests/sec, one worker, pending requests drained to latest.
        if self.revision != self.submitted
            && self.last_submit.elapsed() >= Duration::from_millis(100)
        {
            let current = if self.show_auto {
                self.automatic.clone()
            } else {
                self.current.clone()
            };
            let work = Work {
                revision: self.revision,
                case: self.case,
                graph: self.cases[self.case].graph.clone(),
                automatic: self.automatic.clone(),
                current,
                view: self.view.clone(),
            };
            self.worker.latest.store(self.revision, Ordering::Relaxed);
            if self.worker.tx.send(work).is_err() {
                self.error = Some("Geometry worker closed".into());
            }
            self.submitted = self.revision;
            self.last_submit = Instant::now();
        }
    }
    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(result) = self.worker.rx.try_recv() {
            match result {
                Ok(ready) if ready.revision == self.revision => {
                    let (h, min, span) = height_display(&ready.current.height);
                    self.display = Some(Display {
                        source: texture(ctx, "source", &self.cases[self.case].source),
                        height: texture(ctx, "height", &h),
                        normal: texture(ctx, "normal", &ready.current.normal),
                        auto_clay: texture(ctx, "auto clay", &ready.auto_clay),
                        clay: texture(ctx, "current clay", &ready.clay),
                        height_min: min,
                        height_span: span,
                    });
                    self.ready = Some(ready);
                    self.error = None;
                }
                Err((revision, error)) if revision == self.revision => self.error = Some(error),
                _ => {}
            }
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("Representative Surface");
        ui.label("CPU geometry prototype / artistic review pending");
        ui.separator();
        let mut case = self.case;
        egui::ComboBox::from_id_salt("case")
            .selected_text(&self.cases[self.case].name)
            .show_ui(ui, |ui| {
                for (i, c) in self.cases.iter().enumerate() {
                    ui.selectable_value(&mut case, i, &c.name);
                }
            });
        if case != self.case {
            self.select(case, None);
        }
        let mut id = self.automatic.representative_id;
        egui::ComboBox::from_id_salt("representative")
            .selected_text(format!("Representative piece #{id}"))
            .show_ui(ui, |ui| {
                for p in &self.automatic.instances {
                    ui.selectable_value(
                        &mut id,
                        p.id,
                        format!("Piece #{} ({:.0}% fit)", p.id, p.confidence * 100.),
                    );
                }
            });
        if id != self.automatic.representative_id {
            self.select(self.case, Some(id));
        }
        ui.label(format!(
            "Shared by {} fitted pieces · confidence {:.0}%",
            self.automatic.instances.len(),
            self.automatic.confidence * 100.
        ));
        ui.horizontal(|ui| {
            if ui.selectable_label(self.show_auto, "Automatic").clicked() {
                self.show_auto = true;
                self.dirty();
            }
            if ui.selectable_label(!self.show_auto, "Edited").clicked() {
                self.show_auto = false;
                self.dirty();
            }
            if ui.button("Reset").clicked() {
                self.edit(Edit::Reset);
            }
        });
        ui.separator();
        ui.label("Shared control patch: height / piece width");
        let prototype = if self.show_auto {
            self.automatic.prototype.clone()
        } else {
            self.current.prototype.clone()
        };
        let mut edit = None;
        egui::Grid::new("controls")
            .spacing([3., 3.])
            .show(ui, |ui| {
                for row in 0..4 {
                    for col in 0..4 {
                        let mut v = prototype.control[row][col];
                        if ui
                            .add(
                                egui::DragValue::new(&mut v)
                                    .speed(0.003)
                                    .range(-0.7..=0.7)
                                    .fixed_decimals(3),
                            )
                            .on_hover_text(format!("Along row {row}, across column {col}"))
                            .changed()
                        {
                            edit = Some(Edit::Control(row, col, v));
                        }
                    }
                    ui.end_row();
                }
            });
        if let Some(e) = edit {
            self.edit(e);
        }
        ui.horizontal(|ui| {
            ui.label("Edit row:");
            for row in 0..4 {
                ui.selectable_value(&mut self.row, row, format!("{row}"));
            }
        });
        let (_, edit) = profile_editor(ui, &prototype, self.row);
        if let Some(e) = edit {
            self.edit(e);
        }
        ui.small("Drag gold handles. Teal: resulting bicubic section. Rows run along, columns across each piece.");
        let mut depth = prototype.depth_gain;
        let mut edge = prototype.edge_width;
        let mut thickness = prototype.thickness;
        if ui
            .add(egui::Slider::new(&mut depth, 0. ..=3.).text("Depth gain"))
            .changed()
        {
            self.edit(Edit::Depth(depth));
        }
        if ui
            .add(egui::Slider::new(&mut edge, 0. ..=0.3).text("Edge width"))
            .changed()
        {
            self.edit(Edit::Edge(edge));
        }
        if ui
            .add(egui::Slider::new(&mut thickness, 0. ..=0.3).text("Thickness"))
            .changed()
        {
            self.edit(Edit::Thickness(thickness));
        }
        let mut rise = front_rise(&prototype);
        if ui
            .add(egui::Slider::new(&mut rise, -0.3..=0.3).text("Front / +axis rise"))
            .on_hover_text(
                "Sign is an editable image-axis convention, not inferred overlap direction",
            )
            .changed()
        {
            self.edit(Edit::FrontRise(rise));
        }
        ui.separator();
        ui.label("Camera and clay illumination");
        let changed = ui
            .add(egui::Slider::new(&mut self.view.yaw, -3.14..=3.14).text("Orbit"))
            .changed()
            | ui.add(egui::Slider::new(&mut self.view.pitch, 0.15..=1.57).text("Elevation"))
                .changed()
            | ui.add(
                egui::Slider::new(&mut self.view.light_angle, -3.14..=3.14).text("Light angle"),
            )
            .changed()
            | ui.add(
                egui::Slider::new(&mut self.view.light_elevation, 0.05..=1.57).text("Light height"),
            )
            .changed();
        if changed {
            self.dirty();
        }
        ui.separator();
        for note in &self.cases[self.case].notes {
            ui.small(note);
        }
        for evidence in &self.automatic.evidence {
            ui.small(evidence);
        }
        ui.small("Shape, depth, front/back and overlap are editable priors. 2.5D cannot recover hidden undersides.");
    }
    fn inspection(&self, ui: &mut egui::Ui) {
        ui.heading(format!(
            "{} · {}",
            self.cases[self.case].name,
            if self.show_auto {
                "automatic state"
            } else {
                "edited state"
            }
        ));
        if let Some(error) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
        if let Some(display) = &self.display {
            let width = ((ui.available_width() - 16.) / 2.).min(520.);
            ui.horizontal(|ui| {
                image_panel(
                    ui,
                    "Automatic proposal · displaced neutral clay",
                    &display.auto_clay,
                    Vec2::new(width, 270.),
                );
                image_panel(
                    ui,
                    "Current state · displaced neutral clay",
                    &display.clay,
                    Vec2::new(width, 270.),
                );
            });
            let width = ((ui.available_width() - 24.) / 3.).min(350.);
            ui.horizontal(|ui| {
                image_panel(
                    ui,
                    "Original source (unchanged)",
                    &display.source,
                    Vec2::new(width, 195.),
                );
                image_panel(
                    ui,
                    &format!(
                        "Height: {:.2} + gray × {:.2} source texels",
                        display.height_min, display.height_span
                    ),
                    &display.height,
                    Vec2::new(width, 195.),
                );
                image_panel(
                    ui,
                    "Normals · +Y tangent · physical height scale",
                    &display.normal,
                    Vec2::new(width, 195.),
                );
            });
            if let Some(ready) = &self.ready {
                cross_section(
                    ui,
                    &self.automatic,
                    self.row,
                    &ready.automatic.height,
                    &ready.current.height,
                );
                ui.small(format!(
                    "{} × {} canonical texels · mesh ≤384 · clay 480 × 280 · last CPU job {} ms",
                    ready.current.height.width, ready.current.height.height, ready.millis
                ));
                for note in &ready.current.notes {
                    ui.small(note);
                }
            }
        } else {
            ui.spinner();
            ui.label("Fitting and generating geometry…");
        }
        if self.submitted != self.revision
            || self
                .ready
                .as_ref()
                .is_none_or(|r| r.revision != self.revision)
        {
            ui.label("Updating native CPU preview…");
        }
    }
    fn smoke_step(&mut self, ctx: &egui::Context) {
        let Some(mut smoke) = self.smoke.take() else {
            return;
        };
        if smoke.started.elapsed() > Duration::from_secs(180) {
            self.error = Some("Smoke exceeded 180 seconds".into());
            let _ = std::fs::write(smoke.directory.join("error.txt"), "Native smoke timed out");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let screenshot = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = screenshot.filter(|_| smoke.requested) {
            let case_name = &self.cases[self.case].name;
            let mode = if smoke.step % 2 == 0 {
                "auto"
            } else {
                "edited"
            };
            let name = format!("{}-{mode}-native.png", case_name.to_lowercase());
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let result =
                image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, bytes)
                    .ok_or("Invalid screenshot".to_string())
                    .and_then(|im| {
                        im.save(smoke.directory.join(&name))
                            .map_err(|e| e.to_string())
                    });
            if let Err(e) = result {
                self.error = Some(e);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let ready = self.ready.as_ref().unwrap();
            let mut changed = std::collections::BTreeSet::new();
            for (i, (a, b)) in ready
                .automatic
                .height
                .data
                .iter()
                .zip(&ready.current.height.data)
                .enumerate()
            {
                if (a - b).abs() > 0.001 {
                    let id = self.cases[self.case].graph.labels[i];
                    if id != 0 {
                        changed.insert(id);
                    }
                }
            }
            smoke.records.push(serde_json::json!({"case":case_name,"state":mode,"capture":name,"native_viewport_pixels":[image.width(),image.height()],"revision":ready.revision,"representative_id":self.automatic.representative_id,"changed_piece_ids":changed,"prototype":self.current.prototype,"canonical_units":"source texels","cpu_job_ms":ready.millis,"source_is_synthetic":self.cases[self.case].truth.is_some()}));
            smoke.step += 1;
            smoke.requested = false;
            smoke.frames_ready = 0;
            if smoke.step == self.cases.len() * 2 {
                let verification = serde_json::json!({"native_viewport_captures":true,"uses_common_edit_handler":true,"cases":self.cases.len(),"artistic_acceptance":false,"records":smoke.records});
                let _ = std::fs::write(
                    smoke.directory.join("verification.json"),
                    serde_json::to_vec_pretty(&verification).unwrap(),
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if smoke.step % 2 == 1 {
                for row in 0..4 {
                    for col in [1, 2] {
                        let value = self.current.prototype.control[row][col] + 0.08;
                        self.edit(Edit::Control(row, col, value));
                    }
                }
                self.edit(Edit::Depth(1.25));
                self.edit(Edit::Edge(0.06));
                self.edit(Edit::Thickness(0.035));
            } else {
                self.select(smoke.step / 2, None);
            }
        }
        if !smoke.requested
            && self
                .ready
                .as_ref()
                .is_some_and(|r| r.revision == self.revision && r.case == self.case)
        {
            smoke.frames_ready += 1;
            if smoke.frames_ready >= 3 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                smoke.requested = true;
            }
        }
        self.smoke = Some(smoke);
        ctx.request_repaint_after(Duration::from_millis(30));
    }
}
fn image_panel(ui: &mut egui::Ui, title: &str, texture: &egui::TextureHandle, size: Vec2) {
    ui.vertical(|ui| {
        ui.set_width(size.x);
        ui.small(title);
        ui.add(
            egui::Image::new(texture)
                .fit_to_exact_size(size)
                .maintain_aspect_ratio(true),
        );
    });
}
fn cross_section(
    ui: &mut egui::Ui,
    proposal: &SurfaceProposal,
    row: usize,
    automatic: &Pixels,
    current: &Pixels,
) {
    let id = proposal.representative_id;
    let Some(instance) = proposal.instances.iter().find(|p| p.id == id) else {
        return;
    };
    let sample = |p: &Pixels, i: usize| {
        let xy = instance.position(i as f32 / 128., row as f32 / 3.);
        let x = xy[0].clamp(0., (p.width - 1) as f32);
        let y = xy[1].clamp(0., (p.height - 1) as f32);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(p.width - 1);
        let y1 = (y0 + 1).min(p.height - 1);
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        (p.data[y0 * p.width + x0] * (1. - fx) + p.data[y0 * p.width + x1] * fx) * (1. - fy)
            + (p.data[y1 * p.width + x0] * (1. - fx) + p.data[y1 * p.width + x1] * fx) * fy
    };
    ui.small(format!("Actual generated section across piece #{id}, along={:.2}, width={:.1} texels · gold auto / teal current",row as f32/3.,instance.width_texels()));
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().min(1056.), 125.),
        Sense::hover(),
    );
    let plot = rect.shrink(10.);
    let lo = (0..=128)
        .flat_map(|i| [sample(automatic, i), sample(current, i)])
        .fold(0., f32::min);
    let hi = (0..=128)
        .flat_map(|i| [sample(automatic, i), sample(current, i)])
        .fold(0.001, f32::max);
    let point = |i: usize, h: f32| {
        Pos2::new(
            egui::lerp(plot.x_range(), i as f32 / 128.),
            egui::lerp(plot.y_range(), 1. - (h - lo) / (hi - lo)),
        )
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4., Color32::from_gray(22));
    for (p, color) in [
        (automatic, Color32::from_rgb(246, 187, 99)),
        (current, Color32::from_rgb(83, 198, 192)),
    ] {
        painter.add(egui::Shape::line(
            (0..=128).map(|i| point(i, sample(p, i))).collect(),
            Stroke::new(2_f32, color),
        ));
    }
    painter.text(
        plot.left_top(),
        egui::Align2::LEFT_TOP,
        format!("{hi:.2}"),
        egui::FontId::monospace(11.),
        Color32::LIGHT_GRAY,
    );
    painter.text(
        plot.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
        format!("{lo:.2}"),
        egui::FontId::monospace(11.),
        Color32::LIGHT_GRAY,
    );
}
impl eframe::App for Lab {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        egui::SidePanel::left("controls")
            .exact_width(330.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.controls(ui));
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.inspection(ui));
        });
        self.submit();
        self.smoke_step(ctx);
        if self.revision != self.submitted
            || self
                .ready
                .as_ref()
                .is_none_or(|r| r.revision != self.revision)
        {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }
}
fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let smoke = if let Some(index) = args.iter().position(|a| a == "--smoke-output") {
        let path = args.get(index + 1).ok_or_else(|| {
            eframe::Error::AppCreation("--smoke-output requires a NEW directory".into())
        })?;
        let path = PathBuf::from(path);
        std::fs::create_dir(&path).map_err(|e| {
            eframe::Error::AppCreation(format!("Smoke directory must be new: {e}").into())
        })?;
        Some(path)
    } else {
        None
    };
    let cases = surface_cases::cases().map_err(|e| eframe::Error::AppCreation(e.into()))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1500., 940.])
            .with_min_inner_size([1150., 760.]),
        ..Default::default()
    };
    eframe::run_native(
        "Representative Surface Lab",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            let app = Lab::new(cc.egui_ctx.clone(), cases, smoke)
                .map_err(|e| Box::<dyn std::error::Error + Send + Sync>::from(e))?;
            Ok(Box::new(app))
        }),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_edit_handler_changes_patch_and_reset_restores_automatic() {
        let case = surface_cases::curved_roof().unwrap();
        let automatic = surface::propose(&case.source, &case.graph, None, &|| false).unwrap();
        let mut p = automatic.clone();
        apply_edit(&mut p, &automatic, Edit::Control(1, 2, 0.45));
        assert_eq!(p.prototype.control[1][2], 0.45);
        apply_edit(&mut p, &automatic, Edit::Depth(1.7));
        assert_eq!(p.prototype.depth_gain, 1.7);
        let crown = p.prototype.control[1][2] - p.prototype.control[1][0];
        apply_edit(&mut p, &automatic, Edit::FrontRise(-0.12));
        assert!((front_rise(&p.prototype) + 0.12).abs() < 1e-5);
        assert!((p.prototype.control[1][2] - p.prototype.control[1][0] - crown).abs() < 1e-5);
        apply_edit(&mut p, &automatic, Edit::Reset);
        assert_eq!(p.prototype.control, automatic.prototype.control);
        assert_eq!(p.prototype.depth_gain, automatic.prototype.depth_gain);
    }
    #[test]
    fn egui_profile_drag_propagates_to_other_pieces_and_reset_restores_geometry() {
        let case = surface_cases::curved_roof().unwrap();
        let automatic = surface::propose(&case.source, &case.graph, Some(1), &|| false).unwrap();
        let before = surface::generate(&case.graph, &automatic, &|| false).unwrap();
        let mut edited = automatic.clone();
        let ctx = egui::Context::default();
        let mut rect = Rect::NOTHING;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360., 250.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (r, edit) = profile_editor(ui, &edited.prototype, 1);
                    rect = r;
                    if let Some(edit) = edit {
                        apply_edit(&mut edited, &automatic, edit);
                    }
                });
            });
            rect
        };
        let rect = frame(vec![]);
        let plot = rect.shrink2(Vec2::new(13., 12.));
        let start = Pos2::new(
            egui::lerp(plot.x_range(), 1. / 3.),
            egui::lerp(
                plot.y_range(),
                (0.7 - automatic.prototype.control[1][1]) / 1.4,
            ),
        );
        frame(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ]);
        frame(vec![egui::Event::PointerMoved(start - Vec2::new(0., 22.))]);
        frame(vec![egui::Event::PointerButton {
            pos: start - Vec2::new(0., 22.),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        assert!(
            edited.prototype.control[1][1] > automatic.prototype.control[1][1] + 0.1,
            "actual egui pointer drag must change the patch"
        );
        let after = surface::generate(&case.graph, &edited, &|| false).unwrap();
        let mut ids = std::collections::BTreeSet::new();
        for (i, (a, b)) in before
            .height
            .data
            .iter()
            .zip(&after.height.data)
            .enumerate()
        {
            if (a - b).abs() > 0.01 {
                ids.insert(case.graph.labels[i]);
            }
        }
        assert!(ids.contains(&1));
        assert!(
            ids.iter().filter(|id| **id > 0).count() > 1,
            "drag must propagate to a second fitted instance"
        );
        apply_edit(&mut edited, &automatic, Edit::Reset);
        assert_eq!(
            surface::generate(&case.graph, &edited, &|| false)
                .unwrap()
                .height,
            before.height
        );
    }
    #[test]
    fn scalar_edits_change_physical_height_and_source_stays_unchanged() {
        let case = surface_cases::curved_roof().unwrap();
        let original = case.source.clone();
        let automatic = surface::propose(&case.source, &case.graph, None, &|| false).unwrap();
        let mut p = automatic.clone();
        let a = surface::generate(&case.graph, &p, &|| false).unwrap();
        apply_edit(&mut p, &automatic, Edit::Depth(1.4));
        apply_edit(&mut p, &automatic, Edit::Thickness(0.08));
        apply_edit(&mut p, &automatic, Edit::Edge(0.12));
        let b = surface::generate(&case.graph, &p, &|| false).unwrap();
        assert_ne!(a.height, b.height);
        assert_ne!(a.normal, b.normal);
        assert_eq!(case.source, original);
    }
}
