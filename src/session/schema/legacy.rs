//! Native editor routes outside the shared asset dispatcher.
use serde_json::{Value, json};

type InputField = (&'static str, Value, bool);
pub(super) type LegacyCommand = (&'static str, &'static str, bool, Vec<InputField>);

pub(super) fn definitions() -> &'static [LegacyCommand] {
    static COMMANDS: std::sync::OnceLock<Vec<LegacyCommand>> = std::sync::OnceLock::new();
    COMMANDS.get_or_init(build)
}

fn build() -> Vec<LegacyCommand> {
    let integer = || json!({"type":"integer","minimum":0});
    let string = || json!({"type":"string"});
    let revision = || ("expected_revision", integer(), true);
    let path = || ("path", string(), true);
    let layer = || ("id", integer(), true);
    let reconstruction_layer = || ("layer_id", json!({"type":"integer","minimum":1}), false);
    let reconstruction_slot = || {
        (
            "slot",
            json!({"type":"string","enum":["height","normal"]}),
            true,
        )
    };
    let reconstruction_settings = json!({"type":"object","properties":{
        "surface":{"type":["object","null"],"properties":{
            "representative_id":{"type":["integer","null"],"minimum":1,"description":"Structural region ID. Null selects the automatic representative."},
            "prototype":{"type":["object","null"],"required":["control","depth_gain","edge_width","thickness"],
                "description":"Start from reconstruction.get metrics.surface.automatic. Null restores the automatic patch.",
                "properties":{
                    "control":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"array","minItems":4,"maxItems":4,
                        "items":{"type":"number","minimum":-10,"maximum":10,"x-unit":"height_to_width_ratio"}}},
                    "depth_gain":{"type":"number","minimum":0,"maximum":100},
                    "edge_width":{"type":"number","minimum":0,"maximum":1,"x-unit":"piece_width_fraction"},
                    "thickness":{"type":"number","minimum":0,"maximum":10,"x-unit":"height_to_width_ratio"}
                }
            }
        }}
    }});
    let operation = json!({"type":"object","required":["type"],"properties":{
        "type":{"enum":["diagnose","crop","perspective","grid","cuts","periodic_smooth","stochastic","python_effect","reconstruction"]},
        "settings":reconstruction_settings
    }});
    vec![
        (
            "project.get",
            "Read the live editor project and revision. Source pixels are omitted.",
            true,
            vec![],
        ),
        (
            "preset.list",
            "List editable ready-to-use texture workflows.",
            true,
            vec![],
        ),
        (
            "render.status",
            "Check whether the current stack has finished evaluating.",
            true,
            vec![],
        ),
        (
            "diagnostics.get",
            "Read measurement reports; unverified joints remain explicit.",
            true,
            vec![],
        ),
        (
            "source.import",
            "Import an image inside the editor workspace; preserves source files.",
            false,
            vec![revision(), path()],
        ),
        (
            "preset.apply",
            "Replace effects with a preset while retaining the source; undoable.",
            false,
            vec![revision(), ("id", string(), true)],
        ),
        (
            "layer.add",
            "Append a typed effect. Operations: diagnose, crop, perspective, grid, cuts, periodic_smooth, stochastic, reconstruction, python_effect. Reconstruction is an independent material stack layer with its own settings, analysis and geometry sources. Python code requires explicit trust in the editor.",
            false,
            vec![
                revision(),
                ("name", string(), true),
                ("operation", operation.clone(), true),
            ],
        ),
        (
            "layer.update",
            "Update an effect atomically, using the current project revision.",
            false,
            vec![
                revision(),
                layer(),
                ("name", string(), false),
                ("enabled", json!({"type":"boolean"}), false),
                ("operation", operation, false),
            ],
        ),
        (
            "layer.remove",
            "Remove a layer; undoable in the editor.",
            false,
            vec![revision(), layer()],
        ),
        (
            "layer.move",
            "Move an effect to a zero-based bottom-to-top stack position.",
            false,
            vec![revision(), layer(), ("destination", integer(), true)],
        ),
        (
            "project.save",
            "Save the editable project to a new workspace filename.",
            false,
            vec![revision(), path()],
        ),
        (
            "project.load",
            "Open a native tile JSON project from the workspace. Python effects require re-trust.",
            false,
            vec![revision(), path()],
        ),
        (
            "live_link.describe",
            "Describe the native document and its Blender texture bindings.",
            true,
            vec![],
        ),
        (
            "live_link.poll",
            "Renew a Blender preview subscription and read the latest shared-memory frame descriptor.",
            true,
            vec![("document", string(), true), ("after", integer(), true),
                ("wait_ms",json!({"type":"integer","minimum":0,"maximum":500}),false)],
        ),
        (
            "live_link.mesh",
            "Prepare the current mesh for a linked Blender scene in a fresh workspace directory.",
            false,
            vec![("document", string(), true), revision()],
        ),
        (
            "view.get",
            "Inspect native workspace regions, preview camera, material map summaries and graphics availability.",
            true,
            vec![],
        ),
        (
            "material.import",
            "Load an explicitly final-tile-aligned map for material preview. Does not process or export the map.",
            false,
            vec![
                revision(),
                path(),
                (
                    "slot",
                    json!({"type":"string","enum":["normal","roughness","metallic","height","occlusion"]}),
                    true,
                ),
            ],
        ),
        (
            "material.remove",
            "Remove a companion map from the material preview; undoable.",
            false,
            vec![
                revision(),
                (
                    "slot",
                    json!({"type":"string","enum":["normal","roughness","metallic","height","occlusion"]}),
                    true,
                ),
            ],
        ),
        (
            "input.send",
            "Queue native egui pointer, scroll, pressure-capable contact or bounded text events. Text goes to the already focused text widget. Coordinates are logical client UI points from view.get. Contact injection tests editor routing. Available only in the native editor.",
            false,
            vec![
                revision(),
                (
                    "events",
                    json!({"type":"array","maxItems":64,"items":{
                        "type":"object",
                        "description":"Legacy move/button/scroll/contact forms retain their fields and optional modifiers. Text events accept only type and text. Contact events have stable device_id/id for start through end/cancel; force is normalized and omitted/null force is unavailable.",
                        "allOf":[{
                            "if":{"properties":{"type":{"const":"text"}},"required":["type"]},
                            "then":{"type":"object","additionalProperties":false,"required":["type","text"],"properties":{"type":{"const":"text"},"text":{"type":"string","maxLength":128,"description":"Unicode text without control characters, delivered to the already focused native text widget. Empty text does not clear existing content."}}}
                        },{
                            "if":{"properties":{"type":{"const":"contact"}},"required":["type"]},
                            "then":{"properties":{
                                "type":{"const":"contact"},
                                "device_id":{"type":"integer","minimum":0,"maximum":u64::MAX,"description":"Unsigned 64-bit contact device identifier; transient input only."},
                                "id":{"type":"integer","minimum":0,"maximum":u64::MAX,"description":"Unsigned 64-bit contact identifier, stable until end/cancel."},
                                "phase":{"type":"string","enum":["start","move","end","cancel"]},
                                "x":{"type":"number","minimum":-8192,"maximum":8192,"description":"Logical client UI points."},
                                "y":{"type":"number","minimum":-8192,"maximum":8192,"description":"Logical client UI points."},
                                "force":{"type":["number","null"],"minimum":0,"maximum":1,"description":"Normalized pressure. Explicit zero is retained; unavailable force retains the owner's latest measured pressure, initially 1."}
                            },"required":["device_id","id","phase","x","y"],"additionalProperties":true}
                        }],
                        "examples":[{"type":"move","x":20,"y":30},{"type":"button","button":"primary","pressed":true,"x":20,"y":30},{"type":"scroll","delta":-120},{"type":"contact","device_id":1,"id":7,"phase":"start","x":20,"y":30,"force":0.2}]
                    }}),
                    true,
                ),
            ],
        ),
        (
            "view.set",
            "Choose native viewport repeat, mip, grayscale, selected layer and stage output. Does not change the material stack.",
            false,
            vec![
                revision(),
                ("repeat", json!({"type":"integer","enum":[1,3,5]}), false),
                (
                    "mip",
                    json!({"type":"integer","minimum":0,"maximum":4}),
                    false,
                ),
                ("grayscale", json!({"type":"boolean"}), false),
                ("boundaries", json!({"type":"boolean"}), false),
                ("selected_layer", integer(), false),
                ("selected_output", json!({"type":"boolean"}), false),
                (
                    "mode",
                    json!({"type":"string","enum":["split","texture","material","compare"]}),
                    false,
                ),
                (
                    "target",
                    json!({"type":"string","enum":["final","original","input","layer"]}),
                    false,
                ),
                (
                    "shape",
                    json!({"type":"string","enum":["sphere","plane","cube","relief"]}),
                    false,
                ),
                ("yaw", json!({"type":"number"}), false),
                ("pitch", json!({"type":"number"}), false),
                ("distance", json!({"type":"number"}), false),
                ("tiling", json!({"type":"number"}), false),
                (
                    "lighting",
                    json!({"type":"integer","minimum":0,"maximum":2}),
                    false,
                ),
                ("light_angle", json!({"type":"number"}), false),
                ("exposure", json!({"type":"number"}), false),
                ("roughness", json!({"type":"number"}), false),
                ("metallic", json!({"type":"number"}), false),
                ("normal_strength", json!({"type":"number"}), false),
                ("height_strength", json!({"type":"number"}), false),
                ("unlit", json!({"type":"boolean"}), false),
                ("browser", json!({"type":"boolean"}), false),
                ("pixel_exact", json!({"type":"boolean"}), false),
                (
                    "category",
                    json!({"type":"integer","minimum":0,"maximum":7}),
                    false,
                ),
                (
                    "inspector",
                    json!({"type":"integer","minimum":0,"maximum":3}),
                    false,
                ),
                ("channel", json!({"type":["string","null"]}), false),
                (
                    "window_size",
                    json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}}),
                    false,
                ),
            ],
        ),
        (
            "viewport.capture",
            "Capture the actual native editor viewport to a new PNG file after the current render. Returns pending until the next frame.",
            false,
            vec![revision(), path()],
        ),
        (
            "workspace.action",
            "Run a native tile workspace action on the selected layer.",
            false,
            vec![
                revision(),
                ("action", string(), false),
                (
                    "add_effect",
                    json!({"type":"integer","minimum":0,"maximum":6}),
                    false,
                ),
            ],
        ),
        (
            "job.status",
            "Read background export completion/error and the source project revision.",
            true,
            vec![("id", integer(), true)],
        ),
        (
            "recipe.export",
            "Compile resolved cut/warp coordinates for companion maps into a JSON recipe. Returns a job id.",
            false,
            vec![revision(), path()],
        ),
        (
            "companion.replay",
            "Replay the current colour stack's resolved coordinates on an original-size companion map. Returns a job id; refuses unsupported colour-only stages.",
            false,
            vec![
                revision(),
                ("input_path", string(), true),
                path(),
                (
                    "gutter",
                    json!({"type":"integer","minimum":0,"maximum":64}),
                    false,
                ),
                (
                    "kind",
                    json!({"type":"string","enum":["Colour","Data","Normal"]}),
                    true,
                ),
            ],
        ),
        (
            "render.export",
            "Export the current completed result to a new PNG filename. Poll render.status first; this returns a job id, then poll job.status.",
            false,
            vec![
                revision(),
                path(),
                (
                    "gutter",
                    json!({"type":"integer","minimum":0,"maximum":64}),
                    false,
                ),
            ],
        ),
        (
            "reconstruction.get",
            "Inspect an independent Reconstruction layer's analysis, regions, settings and status; defaults to the active layer. Representative-surface automatic controls and evidence are in metrics.surface. Pixel arrays are omitted.",
            true,
            vec![reconstruction_layer()],
        ),
        (
            "reconstruction.status",
            "Poll a Reconstruction layer's native analysis/generation job and full-stack readiness; defaults to the active layer.",
            true,
            vec![reconstruction_layer()],
        ),
        (
            "reconstruction.regions",
            "Read a bounded page of editable pattern regions.",
            true,
            vec![
                reconstruction_layer(),
                ("offset", integer(), false),
                (
                    "limit",
                    json!({"type":"integer","minimum":1,"maximum":256}),
                    false,
                ),
            ],
        ),
        (
            "reconstruction.analyze",
            "Analyze the selected or specified Reconstruction layer's input colour into independent editable IDs and CPU relief/maps. Omit settings to preserve its current settings. Does not require models.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                ("settings", reconstruction_settings.clone(), false),
            ],
        ),
        (
            "reconstruction.generate",
            "Generate height, derived normals and geometry lines from the edited pattern graph.",
            false,
            vec![revision(), reconstruction_layer()],
        ),
        (
            "reconstruction.cancel",
            "Cancel native material work while preserving accepted authored state.",
            false,
            vec![revision(), reconstruction_layer()],
        ),
        (
            "reconstruction.edit",
            "Edit regions atomically: paint, split, merge, region metadata, group, overlap or remove_overlap.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                (
                    "action",
                    json!({"type":"object","required":["type"],"properties":{
                        "type":{"enum":["paint","split","merge","region","group","overlap","remove_overlap"]}
                    }}),
                    true,
                ),
            ],
        ),
        (
            "reconstruction.settings",
            "Update native representative reconstruction and line settings; invalid settings are rejected atomically. Set surface.prototype to a 4x4 control patch, or null for the automatic shape. New procedural authoring always uses representative surfaces; omitted/null surface settings normalize to the automatic shape. Imported geometry remains a separate advanced compatibility input.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                ("settings", reconstruction_settings, true),
            ],
        ),
        (
            "reconstruction.repair",
            "Add a bounded source-patch repair with target rect and source offset; colour and IDs stay aligned.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                ("repair", json!({"type":"object"}), true),
            ],
        ),
        (
            "reconstruction.enable",
            "Enable or bypass an independent Reconstruction stack layer, including its repaired colour and material channels.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                ("enabled", json!({"type":"boolean"}), true),
            ],
        ),
        (
            "reconstruction.select",
            "Select the Reconstruction layer used by authoring controls and untargeted reconstruction calls.",
            false,
            vec![
                revision(),
                ("layer_id", json!({"type":"integer","minimum":1}), true),
            ],
        ),
        (
            "reconstruction.import",
            "Import an input-aligned height or normal map into an independent Reconstruction layer. Defaults to the active layer; existing edited IDs are preserved.",
            false,
            vec![
                revision(),
                reconstruction_layer(),
                reconstruction_slot(),
                path(),
            ],
        ),
        (
            "reconstruction.remove_map",
            "Remove an imported height or normal source from the active or specified Reconstruction layer; undoable.",
            false,
            vec![revision(), reconstruction_layer(), reconstruction_slot()],
        ),
        (
            "reconstruction.export",
            "Export the final complete evaluated material stack to a new directory, including downstream geometry changes, height16, normals, IDs and ink. Uses the final pipeline rather than the selected authoring layer; poll full-stack readiness first.",
            false,
            vec![
                revision(),
                path(),
                ("flip_y", json!({"type":"boolean"}), false),
                (
                    "gutter",
                    json!({"type":"integer","minimum":0,"maximum":64}),
                    false,
                ),
            ],
        ),
    ]
}

pub(super) fn example(method: &str, read_only: bool) -> Option<Value> {
    let mut params = match method {
        "layer.add" => {
            json!({"name":"Reconstruction","operation":{"type":"reconstruction","settings":{},"state":null}})
        }
        "layer.update" => json!({"id":1,"enabled":false}),
        "layer.remove" => json!({"id":1}),
        "layer.move" => json!({"id":1,"destination":0}),
        "source.import" => json!({"path":"source.png"}),
        "project.save" | "project.load" => json!({"path":"tile.twproj.json"}),
        "preset.apply" => json!({"id":"painted"}),
        "material.import" => json!({"path":"normal.png","slot":"normal"}),
        "material.remove" => json!({"slot":"normal"}),
        "input.send" => json!({"events":[{"type":"move","x":20,"y":30}]}),
        "view.set" => json!({"repeat":3}),
        "viewport.capture" | "render.export" => json!({"path":"tile-review.png"}),
        "job.status" => json!({"id":1}),
        "recipe.export" => json!({"path":"recipe.json"}),
        "companion.replay" => {
            json!({"input_path":"source-normal.png","path":"tile-normal.png","kind":"Normal"})
        }
        "reconstruction.get"
        | "reconstruction.status"
        | "reconstruction.analyze"
        | "reconstruction.generate"
        | "reconstruction.cancel"
        | "reconstruction.select" => json!({"layer_id":1}),
        "reconstruction.regions" => json!({"layer_id":1,"offset":0,"limit":10}),
        "reconstruction.edit" => {
            json!({"layer_id":1,"action":{"type":"merge","ids":[2,3],"target":2}})
        }
        "reconstruction.settings" => {
            json!({"layer_id":1,"settings":crate::reconstruction::ReconstructionSettings::default()})
        }
        "reconstruction.repair" => {
            json!({"layer_id":1,"repair":{"rect":[2,2,10,10],"offset":[10,0],"region":null}})
        }
        "reconstruction.enable" => json!({"layer_id":1,"enabled":true}),
        "reconstruction.import" => json!({"layer_id":1,"slot":"height","path":"source-height.png"}),
        "reconstruction.remove_map" => json!({"layer_id":1,"slot":"height"}),
        "reconstruction.export" => json!({"path":"material-maps"}),
        "workspace.action" => json!({"action":"duplicate"}),
        "project.get" | "preset.list" | "render.status" | "diagnostics.get" | "view.get" => {
            json!({})
        }
        _ => return None,
    };
    if !read_only {
        params["expected_revision"] = json!(0);
    }
    let context = match method {
        "reconstruction.analyze" | "reconstruction.generate" | "reconstruction.edit" => {
            "Use the observed revision and layer ID. For job_id or pending_job, poll reconstruction.status for the same layer. Match status.id, check status.state, and wait for stack_ready before exporting."
        }
        _ => {
            "Use the observed revision and IDs from project.get and existing workspace input paths. Export to a fresh path and use agent wait with the export job ID."
        }
    };
    Some(json!({"name":"default","params":params,"context":context}))
}

pub(super) fn receipt(method: &str) -> Value {
    match method {
        "live_link.describe" => json!(["document","kind","name","sets","revision","source_hash","mesh_hash"]),
        "live_link.poll" => json!(["document","sequence","frame","error"]),
        "live_link.mesh" => json!(["pending","path"]),
        "project.get" => json!(["revision", "layers", "reconstruction"]),
        "render.status" => json!(["revision", "ready", "material_ready", "presentation_ready"]),
        "job.status" => json!(["id", "state", "source_revision"]),
        "diagnostics.get" => json!(["revision", "current", "reports"]),
        "preset.list" => json!(["presets"]),
        "view.get" => json!(["regions", "preview", "reconstruction"]),
        "input.send" => json!(["queued"]),
        "viewport.capture" => json!(["revision", "pending", "path"]),
        "project.save" => json!(["revision", "path"]),
        "reconstruction.status" => json!(["revision", "layer_id", "status", "stack_ready"]),
        "reconstruction.regions" => json!(["layer_id", "regions", "total"]),
        "reconstruction.get" => Value::Null,
        "reconstruction.edit" => json!(["revision", "pending_job"]),
        "reconstruction.select" => json!(["revision", "layer_id"]),
        "reconstruction.analyze" | "reconstruction.generate" => {
            json!(["revision", "job_id", "layer_id"])
        }
        "reconstruction.export" | "recipe.export" | "render.export" | "companion.replay" => {
            json!(["revision", "job_id"])
        }
        method if method.starts_with("reconstruction.") => json!(["revision"]),
        _ => json!(["revision", "selected_layer"]),
    }
}
