//! Explicitly ignored real-window acceptance. Root serializes this test with GPU work.
use super::Workbench;
use crate::{acceptance::DeliveryGate, bridge, settings::AppPaths};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(40);

fn compiled_source_hashes() -> Value {
    use sha2::{Digest, Sha256};
    let sources: &[(&str, &[u8])] = &[
        (
            "src/app/native_barrier_tests.rs",
            include_bytes!("native_barrier_tests.rs"),
        ),
        ("src/acceptance.rs", include_bytes!("../acceptance.rs")),
        ("src/app/asset_ui.rs", include_bytes!("asset_ui.rs")),
        ("src/app/paint_pick.rs", include_bytes!("paint_pick.rs")),
        ("src/app/paint_tether.rs", include_bytes!("paint_tether.rs")),
        (
            "src/app/asset_ui/stabilized.rs",
            include_bytes!("asset_ui/stabilized.rs"),
        ),
        (
            "src/session/stabilized_paint.rs",
            include_bytes!("../session/stabilized_paint.rs"),
        ),
        (
            "src/session/preset_io.rs",
            include_bytes!("../session/preset_io.rs"),
        ),
    ];
    Value::Object(
        sources
            .iter()
            .map(|(path, bytes)| {
                (
                    (*path).to_owned(),
                    json!(format!("{:x}", Sha256::digest(bytes))),
                )
            })
            .collect(),
    )
}

struct NativeHarness {
    app: Workbench,
    phases: SyncSender<Value>,
    close: Receiver<()>,
    deadline: Instant,
    closing: Option<Instant>,
    trace_path: PathBuf,
    trace: Vec<Value>,
}
impl eframe::App for NativeHarness {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        eframe::App::raw_input_hook(&mut self.app, ctx, input);
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        eframe::App::update(&mut self.app, ctx, frame);
        let mut phase = self.app.acceptance_phase();
        let bounds = ctx.content_rect();
        phase["viewport"] = json!([bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]);
        phase["pixels_per_point"] = json!(ctx.pixels_per_point());
        phase["camera"] = self.app.asset_view_state()["view"]["camera"].clone();
        phase["rendered_revision"] = json!(self.app.session.asset_rendered_revision);
        phase["mesh_canvas"] = self
            .app
            .workspace
            .regions
            .get("asset-mesh-canvas")
            .map(|rect| json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y]))
            .unwrap_or(Value::Null);
        if self.trace.last() != Some(&phase) {
            self.trace.push(phase.clone());
        }
        let _ = self.phases.try_send(phase.clone());
        if self.close.try_recv().is_ok() || Instant::now() > self.deadline {
            if self.closing.is_none() {
                let _ = std::fs::write(
                    &self.trace_path,
                    serde_json::to_vec_pretty(&self.trace).unwrap(),
                );
            }
            self.closing.get_or_insert(Instant::now());
        }
        if let Some(start) = self.closing
            && ((!phase["in_flight"].as_bool().unwrap_or(true)
                && !phase["preset_pending"].as_bool().unwrap_or(true))
                && !phase["command_pending"].as_bool().unwrap_or(true)
                || start.elapsed() > WAIT)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

struct Controller {
    session: PathBuf,
    root: PathBuf,
    phases: Receiver<Value>,
    deadline: Instant,
    evidence: Vec<Value>,
}
impl Controller {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        if Instant::now() > self.deadline {
            return Err("Native acceptance deadline exceeded".into());
        }
        bridge::call_with_timeout(&self.session, method, params, Duration::from_secs(20))
    }
    fn edit(&self, method: &str, mut params: Value) -> Result<Value, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let project = self.call("project.get", json!({}))?;
        params["expected_revision"] = project["revision"].clone();
        // The initial legacy tile summary has no shared asset-session identity.
        // Import accepts the legacy revision guard; asset summaries then supply
        // the explicit identity required by prepared commands.
        if let Some(session_id) = project["session_id"].as_str() {
            params["session_id"] = json!(session_id);
            params["request_id"] = json!(format!(
                "native-barrier-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
        }
        self.call(method, params)
    }
    fn fresh(&self) -> Result<Value, String> {
        while self.phases.try_recv().is_ok() {}
        self.phases
            .recv_timeout(WAIT)
            .map_err(|e| format!("Owner frame unavailable: {e}"))
    }
    fn phase(&mut self, label: &str, predicate: impl Fn(&Value) -> bool) -> Result<Value, String> {
        let deadline = Instant::now() + WAIT;
        loop {
            let value = self.fresh()?;
            if predicate(&value) {
                self.evidence.push(json!({"stage":label,"phase":value}));
                return Ok(value);
            }
            if Instant::now() > deadline {
                return Err(format!("Owner phase timed out at {label}: {value}"));
            }
        }
    }
    fn view_until(&self, predicate: impl Fn(&Value) -> bool) -> Result<Value, String> {
        let deadline = Instant::now() + WAIT;
        loop {
            let value = self.call("view.get", json!({}))?;
            if predicate(&value) {
                return Ok(value);
            }
            if Instant::now() > deadline {
                return Err(format!("View readiness timed out: {value}"));
            }
            self.fresh()?;
        }
    }
    fn consumed(&self) -> Result<(), String> {
        let deadline = Instant::now() + WAIT;
        loop {
            if self.fresh()?["raw_pending"] == false {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err("Injected input was not consumed".into());
            }
        }
    }
    fn point(&self, region: &str, fraction: f64) -> Result<(f64, f64), String> {
        let deadline = Instant::now() + WAIT;
        let mut previous = Value::Null;
        loop {
            let view = self.call("view.get", json!({}))?;
            let phase = self.fresh()?;
            if let Some(r) = view["regions"][region].as_array() {
                let x = r[0].as_f64().unwrap()
                    + (r[2].as_f64().unwrap() - r[0].as_f64().unwrap()) * fraction;
                let y = (r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.;
                let bounds = phase["viewport"]
                    .as_array()
                    .ok_or("Missing viewport bounds")?;
                let property_control = (region.starts_with("asset-brush-")
                    && !region.starts_with("asset-brush-preset-option-")
                    && !region.starts_with("asset-brush-alignment-")
                    && !region.starts_with("asset-brush-size-units-")
                    && region != "asset-brush-stabilization-off"
                    && region != "asset-brush-stabilization-lazy"
                    && region != "asset-brush-tool-option")
                    || region.starts_with("asset-stack-")
                    || region == "asset-layer-cancel"
                    || matches!(region, "asset-paint-mask" | "asset-cancel-strokes");
                if property_control {
                    let clip = view["regions"]["asset-properties-viewport"]
                        .as_array()
                        .ok_or("Missing actual properties viewport")?;
                    let left = clip[0].as_f64().unwrap();
                    let top = clip[1].as_f64().unwrap();
                    let right = clip[2].as_f64().unwrap();
                    let bottom = clip[3].as_f64().unwrap();
                    if x < left || x >= right {
                        return Err(format!(
                            "Property clickpoint outside horizontal clip: {region}"
                        ));
                    }
                    if y < top || y >= bottom {
                        self.edit("input.send",json!({"events":[{"type":"move","x":(left+right)/2.,"y":(top+bottom)/2.},{"type":"scroll","delta":if y>=bottom {-240.} else {240.}}]}))?;
                        self.consumed()?;
                        previous = Value::Null;
                        if Instant::now() > deadline {
                            return Err(format!("Property scroll timed out: {region}"));
                        }
                        continue;
                    }
                }
                if x < bounds[0].as_f64().unwrap()
                    || x >= bounds[2].as_f64().unwrap()
                    || y < bounds[1].as_f64().unwrap()
                    || y >= bounds[3].as_f64().unwrap()
                {
                    return Err(format!("Clickpoint outside viewport: {region}"));
                }
                if previous == view["regions"][region] {
                    return Ok((x, y));
                } else {
                    previous = view["regions"][region].clone();
                }
            }
            if Instant::now() > deadline {
                return Err(format!("Visible stable widget unavailable: {region}"));
            }
        }
    }
    fn pointer(&self, point: (f64, f64), pressed: bool) -> Result<(), String> {
        self.edit(
            "input.send",
            json!({"events":[{"type":"move","x":point.0,"y":point.1},
            {"type":"button","x":point.0,"y":point.1,"button":"primary","pressed":pressed}]}),
        )?;
        self.consumed()
    }
    fn click(&self, region: &str) -> Result<(), String> {
        let point = self.point(region, 0.5)?;
        self.pointer(point, true)?;
        self.pointer(point, false)
    }
    fn select(&mut self, id: u64) -> Result<(), String> {
        self.click(&format!("asset-layer-{id}"))?;
        self.phase("selection", |p| p["selected"] == id)?;
        Ok(())
    }
    fn tool(&self, id: u64) -> Result<Value, String> {
        self.call("paint.tool.get", json!({"texture_set_id":1,"layer_id":id}))
    }
    fn apply(&self, id: u64, preset: &Value) -> Result<Value, String> {
        let tool = self.tool(id)?;
        self.call(
            "paint.preset.apply",
            json!({"texture_set_id":1,"layer_id":id,
            "expected_revision":tool["revision"],"expected_tool_generation":tool["tool_generation"],
            "id":preset["id"],"preset_sha256":preset["preset_sha256"]}),
        )
    }
    fn reject_busy(&mut self, label: &str, id: u64, preset: &Value) -> Result<(), String> {
        let before = self.tool(id)?;
        let phase = self.fresh()?;
        let error = self
            .apply(id, preset)
            .err()
            .ok_or_else(|| format!("{label} apply unexpectedly succeeded"))?;
        if !error.contains("Finish or cancel the current gesture")
            && !error.contains("Wait for cancelled strokes to finish")
        {
            return Err(format!("{label} rejected for unrelated reason: {error}"));
        }
        let after = self.tool(id)?;
        let after_phase = self.fresh()?;
        if before != after
            || phase["history"] != after_phase["history"]
            || phase["revision"] != after_phase["revision"]
        {
            return Err(format!("{label} rejection changed draft/document/history"));
        }
        self.evidence
            .push(json!({"stage":label,"rejected":error,"phase":after_phase}));
        Ok(())
    }
    fn idle(&mut self) -> Result<(), String> {
        self.phase("owner idle", |p| {
            p["active"] == false
                && p["pending"] == false
                && p["fifo"] == 0
                && p["in_flight"] == false
                && p["retiring"] == false
                && p["preset_pending"] == false
                && p["command_pending"] == false
        })?;
        self.view_until(|v| v["asset"]["display_ready"] == true)?;
        Ok(())
    }
    fn capture(&mut self, name: &str) -> Result<(), String> {
        let path = self.root.join(name);
        self.edit("viewport.capture", json!({"path":path}))?;
        let deadline = Instant::now() + WAIT;
        while !path.exists() {
            self.fresh()?;
            if Instant::now() > deadline {
                return Err("Screenshot deadline exceeded".into());
            }
        }
        self.evidence.push(json!({"screenshot":path}));
        Ok(())
    }
    fn strokes(&self, id: u64) -> Result<u64, String> {
        self.call(
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":id,"limit":0}),
        )?["total"]
            .as_u64()
            .ok_or("Missing stroke total".into())
    }
    fn assert_resolution_busy(&self, expected: &Value) -> Result<(), String> {
        match self.edit(
            "asset.resolution",
            json!({"texture_set_id":1,"resolution":[128,64]}),
        ) {
            Err(error) if error.to_lowercase().contains("busy") => {}
            Err(error) => return Err(format!("Expected preparation Busy, received {error}")),
            Ok(_) => return Err("Resolution changed while preparation was held or retiring".into()),
        }
        if self.call("project.get", json!({}))? != *expected {
            return Err("Busy resolution changed the document summary, IDs or resolution".into());
        }
        Ok(())
    }
    fn contact(&self, id: u64, phase: &str, point: (f64, f64), force: f64) -> Result<(), String> {
        self.edit(
            "input.send",
            json!({"events":[{"type":"contact","device_id":7,"id":id,
            "phase":phase,"x":point.0,"y":point.1,"force":force}]}),
        )?;
        self.consumed()
    }
    fn frame_lifecycle(
        &mut self,
        layer: u64,
        other_layer: u64,
        unit: &str,
        gate: &DeliveryGate,
        stabilized: bool,
    ) -> Result<(), String> {
        self.edit(
            "asset.resolution",
            json!({"texture_set_id":1,"resolution":[64,64]}),
        )?;
        self.evidence
            .push(json!({"stage":"frame unit lifecycle","units":unit}));
        self.click("asset-brush-alignment")?;
        self.click("asset-brush-alignment-camera")?;
        self.click("asset-brush-size-units")?;
        self.click(&format!("asset-brush-size-units-{unit}"))?;
        self.click("asset-brush-stabilization")?;
        self.click(if stabilized {
            "asset-brush-stabilization-lazy"
        } else {
            "asset-brush-stabilization-off"
        })?;
        self.idle()?;
        let captured = self.tool(layer)?["settings"].clone();
        if captured["alignment"]["type"] != "camera_plane" {
            return Err("Native camera-plane selection did not install the draft".into());
        }
        let view = self.call("view.get", json!({}))?;
        let camera = view["asset"]["view"]["camera"].clone();
        let canvas = view["regions"]["asset-mesh-canvas"]
            .as_array()
            .ok_or("Missing mesh canvas")?;
        let viewport = json!([
            (canvas[2].as_f64().unwrap() - canvas[0].as_f64().unwrap()).round() as u32,
            (canvas[3].as_f64().unwrap() - canvas[1].as_f64().unwrap()).round() as u32,
        ]);
        let start = self.point("asset-mesh-canvas", 0.49)?;
        let end = self.point("asset-mesh-canvas", 0.52)?;
        let initial = self.strokes(layer)?;
        let before = self.fresh()?;
        let mut hold = gate.arm();
        self.contact(100, "start", start, 0.2)?;
        self.contact(100, "end", end, 0.8)?;
        hold.wait_entered(WAIT)?;
        self.phase("frame first held with opacity", |p| {
            p["in_flight"] == true && p["opacity_bytes"].as_u64().unwrap_or(0) > 0
        })?;
        self.contact(101, "start", start, 0.3)?;
        self.contact(101, "end", end, 0.7)?;
        self.contact(102, "start", start, 0.4)?;
        self.phase("frame FIFO and ongoing continuation", |p| {
            p["fifo"] == 1 && p["pending"] == true && p["in_flight"] == true
        })?;
        hold.release();
        let deadline = Instant::now() + WAIT;
        while self.strokes(layer)? != initial + 2 {
            self.fresh()?;
            if Instant::now() > deadline {
                return Err("Frame FIFO did not commit before ongoing gesture ended".into());
            }
        }
        self.phase("frame continuation survives own commits", |p| {
            p["pending"] == true && p["fifo"] == 0
        })?;
        self.contact(102, "move", end, 0.6)?;
        self.contact(102, "end", end, 0.6)?;
        self.idle()?;
        let after = self.fresh()?;
        let authored = self.call(
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":layer,"offset":initial,"limit":3}),
        )?;
        let strokes = authored["strokes"]
            .as_array()
            .ok_or("Missing captured frame strokes")?;
        if strokes.len() != 3
            || after["history"][0].as_u64() != before["history"][0].as_u64().map(|n| n + 3)
        {
            return Err("Frame gestures did not produce one ordered history entry each".into());
        }
        for (stroke, (first, last)) in strokes.iter().zip([(0.2, 0.8), (0.3, 0.7), (0.4, 0.6)]) {
            let path = &stroke["path"];
            let footprint = if stabilized { &path["footprint"] } else { path };
            let points = path[if stabilized { "input" } else { "points" }]
                .as_array()
                .ok_or("Missing mapped pressure samples")?;
            if stroke["evaluator_version"] != 2
                || footprint["sizing"]["units"] != unit
                || stroke["reference_resolution"] != json!([64, 64])
                || path["space"]
                    != if stabilized {
                        "surface_stabilized"
                    } else {
                        "surface_brush_frame"
                    }
                || footprint["alignment"]["type"] != "camera_plane"
                || stroke["brush"] != captured["brush"]
                || stroke["path"]["view"]["camera"] != camera
                || stroke["path"]["view"]["viewport"] != viewport
                || points
                    .first()
                    .and_then(|p| p["pressure"].as_f64())
                    .is_none_or(|p| (p - first).abs() > 1e-6)
                || points
                    .last()
                    .and_then(|p| p["pressure"].as_f64())
                    .is_none_or(|p| (p - last).abs() > 1e-6)
            {
                return Err(
                    "Frame FIFO changed its captured plane/view/radius/pressure or order".into(),
                );
            }
            if stabilized
                && (path["settings"]["distance"] != captured["stabilization"]["screen_distance"]
                    || path["settings"]["finish"] != captured["stabilization"]["finish"]
                    || path["dabs"].as_array().is_none_or(|dabs| dabs.is_empty()))
            {
                return Err("Stabilized FIFO changed its filter settings or lost dabs".into());
            }
        }
        self.edit("history.undo", json!({}))?;
        if self.strokes(layer)? != initial + 2 {
            return Err("One frame Undo removed the wrong gesture count".into());
        }
        self.edit("history.redo", json!({}))?;
        if self.strokes(layer)? != initial + 3 {
            return Err("Frame Redo failed".into());
        }
        self.idle()?;
        self.capture(&format!(
            "04-{unit}-lazy-{stabilized}-frame-fifo-continuation.png"
        ))?;
        let mut changes = vec![
            "settings",
            "units",
            "camera",
            "rectangle",
            "target",
            "resolution",
        ];
        if stabilized {
            changes.push("cancel");
        }
        for change in changes {
            self.click("asset-brush-alignment")?;
            self.click("asset-brush-alignment-camera")?;
            self.click("asset-brush-size-units")?;
            self.click(&format!("asset-brush-size-units-{unit}"))?;
            self.idle()?;
            let start = self.point("asset-mesh-canvas", 0.49)?;
            let end = self.point("asset-mesh-canvas", 0.52)?;
            let count = self.strokes(layer)?;
            let before = self.fresh()?;
            let project_before = self.call("project.get", json!({}))?;
            let mut hold = gate.arm();
            self.contact(110, "start", start, 0.25)?;
            self.contact(110, "end", end, 0.75)?;
            hold.wait_entered(WAIT)?;
            self.contact(111, "start", start, 0.35)?;
            self.contact(111, "end", end, 0.65)?;
            self.phase("frame cancellation candidate FIFO", |p| {
                p["in_flight"] == true && p["fifo"] == 1
            })?;
            match change {
                "cancel" => self.click("asset-cancel-strokes")?,
                "resolution" => {
                    if stabilized {
                        self.assert_resolution_busy(&project_before)?;
                        self.click("asset-cancel-strokes")?;
                    } else {
                        self.edit(
                            "asset.resolution",
                            json!({"texture_set_id":1,"resolution":[128,64]}),
                        )?;
                    }
                }
                "units" => {
                    self.click("asset-brush-size-units")?;
                    self.click(if unit == "object" {
                        "asset-brush-size-units-viewport"
                    } else {
                        "asset-brush-size-units-object"
                    })?;
                }
                "target" => {
                    self.select(other_layer)?;
                    self.select(layer)?;
                }
                "settings" => {
                    self.click("asset-brush-alignment")?;
                    self.click("asset-brush-alignment-fixed")?;
                }
                "camera" => {
                    self.edit("input.send", json!({"events":[{"type":"move","x":start.0,"y":start.1},
                        {"type":"button","button":"secondary","pressed":true,"x":start.0,"y":start.1}]}))?;
                    self.consumed()?;
                    self.edit(
                        "input.send",
                        json!({"events":[{"type":"move","x":start.0+24.,"y":start.1+6.}]}),
                    )?;
                    self.consumed()?;
                    self.edit("input.send", json!({"events":[{"type":"button","button":"secondary","pressed":false,"x":start.0+24.,"y":start.1+6.}]}))?;
                    self.consumed()?;
                }
                _ => {
                    let current = self.fresh()?["viewport"][2].as_f64().unwrap();
                    let size = if current > 1500. {
                        [1460, 900]
                    } else {
                        [1560, 960]
                    };
                    self.edit("view.set", json!({"window_size":size}))?;
                }
            }
            self.phase(
                &format!("frame {change} cancels with lease retained"),
                |p| {
                    p["retiring"] == true
                        && p["pending"] == false
                        && p["fifo"] == 0
                        && p["opacity_bytes"].as_u64().unwrap_or(0) > 0
                },
            )?;
            if stabilized && change == "resolution" {
                self.assert_resolution_busy(&project_before)?;
                let retiring = self.fresh()?;
                if retiring["revision"] != before["revision"]
                    || retiring["history"] != before["history"]
                {
                    return Err("Busy resolution changed revision/history before retirement".into());
                }
            }
            hold.release();
            self.idle()?;
            let retired = self.phase(&format!("frame {change} owner retired"), |p| {
                p["opacity_bytes"] == 0
            })?;
            let external_edit = u64::from(change == "resolution" && !stabilized);
            if self.strokes(layer)? != count
                || before["revision"].as_u64().map(|n| n + external_edit)
                    != retired["revision"].as_u64()
                || before["history"][0].as_u64().map(|n| n + external_edit)
                    != retired["history"][0].as_u64()
                || before["history"][1] != retired["history"][1]
            {
                return Err(format!(
                    "Frame {change} cancellation authored a stale packet"
                ));
            }
            if stabilized && change == "resolution" {
                self.edit(
                    "asset.resolution",
                    json!({"texture_set_id":1,"resolution":[128,64]}),
                )?;
                self.idle()?;
                let mut expected = project_before;
                expected["revision"] = json!(before["revision"].as_u64().unwrap() + 1);
                expected["asset"]["texture_sets"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|set| set["id"] == 1)
                    .unwrap()["resolution"] = json!([128, 64]);
                if self.call("project.get", json!({}))? != expected {
                    return Err(
                        "Fresh resolution edit changed unrelated IDs or authored fields".into(),
                    );
                }
                let resized = self.fresh()?;
                if resized["history"][0].as_u64()
                    != before["history"][0].as_u64().map(|count| count + 1)
                {
                    return Err("Fresh resolution edit must create one history entry".into());
                }
            }
            let start = self.point("asset-mesh-canvas", 0.49)?;
            let end = self.point("asset-mesh-canvas", 0.52)?;
            self.contact(112, "start", start, 0.4)?;
            self.contact(112, "end", end, 0.8)?;
            self.idle()?;
            if self.strokes(layer)? != count + 1 {
                return Err(format!(
                    "Fresh frame input failed after {change} cancellation"
                ));
            }
        }
        self.capture(&format!(
            "05-{unit}-lazy-{stabilized}-frame-cancellation-recovery.png"
        ))?;
        Ok(())
    }
    fn run(
        &mut self,
        preset_gate: DeliveryGate,
        pick_gate: DeliveryGate,
        stabilized_gate: DeliveryGate,
    ) -> Result<(), String> {
        self.view_until(|v| v["gpu_available"] == true)?;
        let mesh = self.root.join("panel.obj");
        std::fs::write(&mesh,"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n").map_err(|e|e.to_string())?;
        self.edit("asset.import", json!({"path":mesh,"resolution":[64,64]}))?;
        self.edit("asset.layer.add",json!({"texture_set_id":1,"name":"Opacity","operation":{"type":"fill"},"channels":{"opacity":[0.7,0.7,0.7,0.7]}}))?;
        let a = self.edit(
            "asset.layer.add",
            json!({"texture_set_id":1,"name":"Paint A","operation":{"type":"paint"}}),
        )?["selected_layer"]
            .as_u64()
            .ok_or("Missing Paint A")?;
        let b = self.edit(
            "asset.layer.add",
            json!({"texture_set_id":1,"name":"Paint B","operation":{"type":"paint"}}),
        )?["selected_layer"]
            .as_u64()
            .ok_or("Missing Paint B")?;
        self.select(a)?;
        self.edit(
            "asset.preset.save",
            json!({"texture_set_id":1,"layer_id":a,"kind":"material","name":"Cancel stack"}),
        )?;
        self.click("asset-stack-presets")?;
        self.click("asset-stack-search")?;
        self.click("asset-stack-item-0")?;
        let before = self.call("project.get", json!({}))?;
        let before_phase = self.fresh()?;
        let mut hold = stabilized_gate.arm();
        self.click("asset-stack-apply")?;
        hold.wait_entered(WAIT)?;
        self.phase("stack apply held", |p| p["command_pending"] == true)?;
        self.capture("00-stack-cancel-available.png")?;
        self.click("asset-layer-cancel")?;
        self.phase("stack cancellation awaiting retirement", |p| {
            p["command_pending"] == true
        })?;
        if !self.call("view.get", json!({}))?["asset"]["input"]["notice"]
            .as_str()
            .unwrap_or_default()
            .contains("cancellation requested")
        {
            return Err("Native stack cancellation was not acknowledged".into());
        }
        hold.release();
        let after = self.phase("stack cancellation retired", |p| {
            p["command_pending"] == false
        })?;
        if self.call("project.get", json!({}))? != before
            || after["history"] != before_phase["history"]
        {
            return Err("Cancelled stack apply changed document or history".into());
        }
        self.click("asset-stack-apply")?;
        let applied = self.phase("stack retry committed", |p| {
            p["command_pending"] == false && p["revision"] != before_phase["revision"]
        })?;
        if applied["history"][0].as_u64() != before_phase["history"][0].as_u64().map(|n| n + 1) {
            return Err("Stack retry did not create exactly one undo step".into());
        }
        self.edit("history.undo", json!({}))?;
        self.idle()?;
        self.select(a)?;
        self.capture("00-stack-cancel-recovered.png")?;
        let mut settings = self.tool(a)?["settings"].clone();
        settings["brush"]["radius"] = json!(11.0);
        let saved = self.edit(
            "paint.preset.save",
            json!({"texture_set_id":1,"layer_id":a,"name":"Barrier preset","settings":settings}),
        )?;
        let preset = self.call("paint.preset.get", json!({"id":saved["id"]}))?;
        self.click("asset-brush-preset-refresh")?;
        self.phase("preset refresh", |p| {
            p["preset_pending"] == false && p["preset_list_count"].as_u64().unwrap_or(0) > 0
        })?;
        self.click("asset-brush-preset-choose")?;
        self.click("asset-brush-preset-option-0")?;
        self.view_until(|v| v["asset"]["preset_selected"] == saved["id"])?;
        self.idle()?;
        let before = self.tool(a)?;
        let before_phase = self.fresh()?;
        let mut hold = preset_gate.arm();
        self.click("asset-brush-preset-apply")?;
        hold.wait_entered(WAIT)?;
        self.phase("native apply held", |p| p["preset_pending"] == true)?;
        self.select(b)?;
        self.select(a)?;
        hold.release();
        let rejected = self.phase("stale native apply", |p| {
            p["preset_pending"] == false
                && p["preset_result"]["Err"]
                    .as_str()
                    .is_some_and(|s| s.contains("changed"))
        })?;
        if self.tool(a)? != before
            || rejected["history"] != before_phase["history"]
            || rejected["revision"] != before_phase["revision"]
        {
            return Err("Stale native apply changed state".into());
        }
        self.click("asset-brush-preset-apply")?;
        let retry_deadline = Instant::now() + WAIT;
        while self.tool(a)?["settings"] != settings {
            self.fresh()?;
            if Instant::now() > retry_deadline {
                return Err("Native retry did not install preset".into());
            }
        }
        self.phase("native apply recovered", |p| p["preset_pending"] == false)?;
        self.idle()?;
        self.capture("01-native-stale-recovery.png")?;

        self.click("asset-view-uv")?;
        let uv = self.point("asset-uv-canvas", 0.45)?;
        self.pointer(uv, true)?;
        self.phase("active gesture", |p| p["active"] == true)?;
        self.reject_busy("active gesture rejection", a, &preset)?;
        self.pointer(uv, false)?;
        self.idle()?;
        self.click("asset-view-mesh")?;
        self.idle()?;
        let start = self.point("asset-mesh-canvas", 0.49)?;
        let end = self.point("asset-mesh-canvas", 0.52)?;
        let initial_strokes = self.strokes(a)?;
        let mut hold = pick_gate.arm();
        self.pointer(start, true)?;
        self.pointer(end, false)?;
        hold.wait_entered(WAIT)?;
        self.phase("real in-flight opacity", |p| {
            p["in_flight"] == true && p["opacity_bytes"].as_u64().unwrap_or(0) > 0
        })?;
        self.reject_busy("in-flight rejection", a, &preset)?;
        let fifo_before = self.fresh()?["fifo"].as_u64().unwrap_or(0);
        self.pointer(start, true)?;
        self.pointer(end, false)?;
        self.phase("completed FIFO", |p| {
            p["fifo"].as_u64().unwrap_or(0) > fifo_before && p["in_flight"] == true
        })?;
        self.reject_busy("FIFO rejection", a, &preset)?;
        hold.release();
        self.idle()?;
        if self.strokes(a)? != initial_strokes + 2 {
            return Err("Held FIFO failed ordered two-stroke recovery".into());
        }
        self.capture("02-fifo-recovered.png")?;

        let mut hold = pick_gate.arm();
        self.pointer(start, true)?;
        self.pointer(end, false)?;
        hold.wait_entered(WAIT)?;
        self.phase("cancel candidate in flight", |p| {
            p["in_flight"] == true && p["opacity_bytes"].as_u64().unwrap_or(0) > 0
        })?;
        self.select(b)?;
        self.select(a)?;
        self.phase("cancelled retained owner", |p| {
            p["retiring"] == true && p["opacity_bytes"].as_u64().unwrap_or(0) > 0
        })?;
        self.reject_busy("retirement rejection", a, &preset)?;
        hold.release();
        self.phase("owner retired", |p| {
            p["in_flight"] == false && p["retiring"] == false && p["opacity_bytes"] == 0
        })?;
        self.idle()?;
        self.apply(a, &preset)?;
        self.capture("03-retirement-recovered.png")?;
        for unit in ["object", "viewport", "texture"] {
            self.frame_lifecycle(a, b, unit, &pick_gate, false)?;
        }
        for unit in ["object", "viewport", "texture"] {
            self.frame_lifecycle(a, b, unit, &stabilized_gate, true)?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "opens the real Windows WGPU Workbench; run alone in root-owned GPU slot"]
fn native_preset_delivery_and_pick_retirement_barriers() {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    let root = std::env::var_os("TW_NATIVE_BARRIER_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap().join(format!(
                "outputs/native-brush-barriers-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            ))
        });
    std::fs::create_dir_all(root.parent().unwrap()).unwrap();
    std::fs::create_dir(&root).expect("Acceptance output must be fresh");
    let root = root.canonicalize().unwrap();
    let session = root.join("session.json");
    let mut app = Workbench::demo().unwrap();
    app.configure_settings(
        AppPaths::for_roots(&root.join("profile/config"), &root.join("profile/local")),
        true,
    )
    .unwrap();
    app.start_bridge(&root, &session).unwrap();
    let preset_gate = app.session.acceptance_preset_gate.clone();
    let pick_gate = app.acceptance_pick_gate.clone();
    let stabilized_gate = app.session.acceptance_stabilized_gate.clone();
    let (phase_tx, phase_rx) = mpsc::sync_channel(32);
    let (close_tx, close_rx) = mpsc::sync_channel(1);
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let controller_root = root.clone();
    let controller = std::thread::spawn(move || {
        let mut client = Controller {
            session,
            root: controller_root.clone(),
            phases: phase_rx,
            deadline: Instant::now() + Duration::from_secs(480),
            evidence: Vec::new(),
        };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            client.run(preset_gate, pick_gate, stabilized_gate)
        }))
        .unwrap_or_else(|_| Err("Native controller panicked".into()));
        let report = json!({"result":outcome,"phases":client.evidence,"configuration":"ignored test Workbench/WGPU","compiled_source_hashes":compiled_source_hashes(),"artist_approval":"open"});
        let _ = std::fs::write(
            controller_root.join("evidence.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        );
        let _ = close_tx.send(());
        let _ = done_tx.send(outcome);
    });
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1560., 960.])
            .with_min_inner_size([1150., 760.]),
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        let defaults = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut descriptor = defaults(adapter);
            descriptor.required_limits =
                crate::gpu::material_limits(descriptor.required_limits, &adapter.limits());
            descriptor
        });
    }
    let native = eframe::run_native(
        "Seamstress acceptance",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.style_mut(|style| {
                style.spacing.item_spacing = egui::vec2(7., 6.);
                style.spacing.button_padding = egui::vec2(9., 5.);
            });
            app.initialize_wgpu(cc.wgpu_render_state.as_ref());
            Ok(Box::new(NativeHarness {
                app,
                phases: phase_tx,
                close: close_rx,
                deadline: Instant::now() + Duration::from_secs(510),
                closing: None,
                trace_path: root.join("owner-frame-trace.json"),
                trace: Vec::new(),
            }))
        }),
    );
    let outcome = done_rx
        .recv_timeout(WAIT)
        .expect("Controller must terminate after window closes");
    controller.join().expect("Controller join");
    native.unwrap();
    outcome.unwrap();
}
