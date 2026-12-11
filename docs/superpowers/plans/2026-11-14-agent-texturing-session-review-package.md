# Session and archive source review package
Source-copy workspace. Full new modules and focused tests follow. No Git baseline is available.

## src/session.rs
    1 //! UI-independent authored state and revision/history ownership.
    2 use crate::{document::Document, history::History, jobs::Jobs, worker::PreviewWorker};
    3 mod commands;
    4 pub mod schema;
    5 
    6 pub struct EditorSession {
    7     pub document: Document,
    8     pub history: History,
    9     pub revision: u64,
   10     pub worker: PreviewWorker,
   11     pub jobs: Jobs,
   12     pub session_id: String,
   13     pub read_only: bool,
   14     pub gpu: Option<crate::gpu::GpuContext>,
   15     pub asset_maps: Option<std::sync::Arc<crate::asset::runtime::MaterialMaps>>,
   16     pub asset_rendered_revision: Option<u64>,
   17     pub asset_error: Option<String>,
   18     asset_worker: Option<crate::asset::runtime::AssetWorker>,
   19     pub(crate) lease: Option<crate::asset::archive::ProjectLease>,
   20     receipts: std::collections::BTreeMap<String, (String, Result<serde_json::Value, String>)>,
   21 }
   22 
   23 impl EditorSession {
   24     pub fn new(document: Document) -> Self {
   25         Self {
   26             document,
   27             history: History::default(),
   28             revision: 0,
   29             worker: PreviewWorker::new(),
   30             jobs: Jobs::default(),
   31             session_id: {
   32                 static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
   33                 let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
   34                 let time = std::time::SystemTime::now()
   35                     .duration_since(std::time::UNIX_EPOCH)
   36                     .unwrap_or_default()
   37                     .as_nanos();
   38                 format!("{}-{time:x}-{sequence:x}", std::process::id())
   39             },
   40             read_only: false,
   41             gpu: None,
   42             asset_maps: None,
   43             asset_rendered_revision: None,
   44             asset_error: None,
   45             asset_worker: None,
   46             lease: None,
   47             receipts: Default::default(),
   48         }
   49     }
   50 
   51     pub fn check_revision(&self, expected: u64) -> Result<(), String> {
   52         if expected != self.revision {
   53             return Err(format!(
   54                 "Project revision conflict: expected {expected}, current {}. Read project.get and reconcile before editing.",
   55                 self.revision
   56             ));
   57         }
   58         Ok(())
   59     }
   60 
   61     /// Run edits on an isolated candidate. A rejected edit cannot alter IDs or history.
   62     pub fn edit<T>(
   63         &mut self,
   64         expected: u64,
   65         edit: impl FnOnce(&mut Document) -> Result<T, String>,
   66     ) -> Result<T, String> {
   67         self.check_revision(expected)?;
   68         if self.read_only {
   69             return Err("Project is open read-only".into());
   70         }
   71         let mut candidate = self.document.clone();
   72         let result = edit(&mut candidate)?;
   73         candidate.validate()?;
   74         if candidate != self.document {
   75             let next = self
   76                 .revision
   77                 .checked_add(1)
   78                 .ok_or("Revision limit reached")?;
   79             let previous = std::mem::replace(&mut self.document, candidate);
   80             self.history.record(previous);
   81             self.revision = next;
   82             self.queue_asset();
   83         }
   84         Ok(result)
   85     }
   86 
   87     pub fn undo(&mut self, expected: u64) -> Result<bool, String> {
   88         self.check_revision(expected)?;
   89         if self.read_only {
   90             return Err("Project is open read-only".into());
   91         }
   92         let next = self
   93             .revision
   94             .checked_add(1)
   95             .ok_or("Revision limit reached")?;
   96         let changed = self.history.undo(&mut self.document);
   97         if changed {
   98             self.revision = next;
   99             self.queue_asset();
  100         }
  101         Ok(changed)
  102     }
  103 
  104     pub fn redo(&mut self, expected: u64) -> Result<bool, String> {
  105         self.check_revision(expected)?;
  106         if self.read_only {
  107             return Err("Project is open read-only".into());
  108         }
  109         let next = self
  110             .revision
  111             .checked_add(1)
  112             .ok_or("Revision limit reached")?;
  113         let changed = self.history.redo(&mut self.document);
  114         if changed {
  115             self.revision = next;
  116             self.queue_asset();
  117         }
  118         Ok(changed)
  119     }
  120 
  121     pub fn attach_gpu(&mut self, gpu: crate::gpu::GpuContext) {
  122         self.asset_worker = Some(crate::asset::runtime::AssetWorker::new(gpu.clone()));
  123         self.gpu = Some(gpu);
  124         self.queue_asset();
  125     }
  126 
  127     pub fn open_project(
  128         &mut self,
  129         expected: u64,
  130         path: &std::path::Path,
  131         read_only: bool,
  132     ) -> Result<(), String> {
  133         self.check_revision(expected)?;
  134         let path = path.canonicalize().map_err(|e| e.to_string())?;
  135         let reuse_lease = !read_only && self.lease.as_ref().is_some_and(|lease| lease.path == path);
  136         let lease = if read_only || reuse_lease {
  137             None
  138         } else {
  139             Some(crate::asset::archive::ProjectLease::acquire(&path)?)
  140         };
  141         let mut document = crate::asset::archive::load(&path)?;
  142         document.extensions.enabled.clear();
  143         let next = self
  144             .revision
  145             .checked_add(1)
  146             .ok_or("Revision limit reached")?;
  147         self.document = document;
  148         self.history = History::default();
  149         self.revision = next;
  150         self.read_only = read_only;
  151         if !reuse_lease {
  152             self.lease = lease;
  153         }
  154         self.queue_asset();
  155         Ok(())
  156     }
  157 
  158     fn queue_asset(&mut self) {
  159         self.asset_error = None;
  160         if let Some(worker) = &self.asset_worker {
  161             if let Some(project) = &self.document.asset {
  162                 worker.submit(project.clone(), self.revision, 1024);
  163             } else {
  164                 worker.cancel();
  165                 self.asset_maps = None;
  166                 self.asset_rendered_revision = None;
  167             }
  168         }
  169     }
  170 
  171     pub fn poll_assets(&mut self) {
  172         if let Some(result) = self.asset_worker.as_ref().and_then(|worker| worker.poll()) {
  173             if result.revision != self.revision {
  174                 return;
  175             }
  176             match result.result {
  177                 Ok(maps) => {
  178                     self.asset_maps = Some(std::sync::Arc::new(maps));
  179                     self.asset_rendered_revision = Some(result.revision);
  180                     self.asset_error = None;
  181                 }
  182                 Err(error) => self.asset_error = Some(error),
  183             }
  184         }
  185     }
  186 }

## src/session/commands.rs
    1 use super::EditorSession;
    2 use crate::{
    3     asset::{self, AssetProject, Channel, MaterialLayer, MaterialOperation, Selection, Stroke},
    4     document::Document,
    5 };
    6 use serde_json::{Value, json};
    7 use sha2::{Digest, Sha256};
    8 use std::{collections::BTreeMap, path::Path, sync::Arc};
    9 
   10 impl EditorSession {
   11     pub fn handles_asset_command(&self, method: &str) -> bool {
   12         method.starts_with("asset.")
   13             || method.starts_with("paint.")
   14             || method.starts_with("selection.")
   15             || method.starts_with("capabilities.")
   16             || (self.document.asset.is_some()
   17                 && matches!(
   18                     method,
   19                     "project.get"
   20                         | "project.save"
   21                         | "project.open"
   22                         | "history.undo"
   23                         | "history.redo"
   24                         | "transaction.apply"
   25                         | "render.status"
   26                         | "job.status"
   27                         | "job.cancel"
   28                 ))
   29     }
   30 
   31     pub fn command(&mut self, method: &str, params: Value, root: &Path) -> Result<Value, String> {
   32         let method = if method == "project.load" {
   33             "project.open"
   34         } else {
   35             method
   36         };
   37         super::schema::validate_parameters(method, &params, false)?;
   38         self.poll_assets();
   39         if params
   40             .get("session_id")
   41             .is_some_and(|id| id.as_str() != Some(&self.session_id))
   42         {
   43             return Err(
   44                 "Session identity changed; inspect the current session before editing".into(),
   45             );
   46         }
   47         let request_id = params
   48             .get("request_id")
   49             .map(|v| {
   50                 v.as_str()
   51                     .filter(|s| !s.is_empty() && s.len() <= 128)
   52                     .ok_or("request_id must be 1–128 characters")
   53             })
   54             .transpose()?;
   55         let signature = format!(
   56             "{:x}",
   57             Sha256::digest(serde_json::to_vec(&(method, &params)).map_err(|e| e.to_string())?)
   58         );
   59         if let Some(id) = request_id {
   60             if params.get("session_id").is_none() {
   61                 return Err("request_id requires session_id from project.get".into());
   62             }
   63             if let Some((previous, result)) = self.receipts.get(id) {
   64                 if previous != &signature {
   65                     return Err("request_id was already used for a different command".into());
   66                 }
   67                 return result.clone();
   68             }
   69         }
   70         let result = self.execute_command(method, &params, root);
   71         if let Some(id) = request_id {
   72             if self.receipts.len() >= 512 {
   73                 self.receipts.pop_first();
   74             }
   75             self.receipts
   76                 .insert(id.to_string(), (signature, result.clone()));
   77         }
   78         result
   79     }
   80 
   81     fn execute_command(
   82         &mut self,
   83         method: &str,
   84         params: &Value,
   85         root: &Path,
   86     ) -> Result<Value, String> {
   87         match method {
   88             "asset.sample" => {
   89                 if self.asset_rendered_revision != Some(self.revision) {
   90                     return Err("Wait for current material evaluation before sampling".into());
   91                 }
   92                 let mut value = asset::inspection::sample(
   93                     self.asset_maps
   94                         .as_deref()
   95                         .ok_or("Material maps are unavailable")?,
   96                     id(params, "texture_set_id")?,
   97                     parse(params, "uv")?,
   98                 )?;
   99                 value["revision"] = json!(self.revision);
  100                 return Ok(value);
  101             }
  102             "asset.diagnostics" => {
  103                 let maps = if self.asset_rendered_revision == Some(self.revision) {
  104                     self.asset_maps.as_deref()
  105                 } else {
  106                     None
  107                 };
  108                 return Ok(
  109                     json!({"revision":self.revision,"evaluated_revision":self.asset_rendered_revision,"diagnostics":asset::inspection::diagnostics(self.asset()?,maps)}),
  110                 );
  111             }
  112             "asset.pick_view" => {
  113                 let camera: asset::render::Camera = parse(params, "camera")?;
  114                 if self.asset_rendered_revision != Some(self.revision) {
  115                     return Err(
  116                         "Wait for current material evaluation before resolving a rendered view"
  117                             .into(),
  118                     );
  119                 }
  120                 let project = self.asset()?;
  121                 let mut settings = asset::render::ViewSettings::framed(&project.mesh);
  122                 settings.camera = camera;
  123                 let hit = asset::render::pick_surface(
  124                     project,
  125                     self.asset_maps
  126                         .as_deref()
  127                         .ok_or("Material maps are unavailable")?,
  128                     parse(params, "pixel")?,
  129                     parse(params, "size")?,
  130                     &settings,
  131                 )?;
  132                 return Ok(json!({"revision":self.revision,"hit":hit}));
  133             }
  134             "render.status" => {
  135                 return Ok(
  136                     json!({"revision":self.revision,"ready":self.asset_rendered_revision==Some(self.revision),"material_ready":self.asset_rendered_revision==Some(self.revision),"rendered_revision":self.asset_rendered_revision,"error":self.asset_error,"gpu_available":self.gpu.is_some()}),
  137                 );
  138             }
  139             "job.status" => {
  140                 return serde_json::to_value(self.jobs.status(id(params, "id")?)?)
  141                     .map_err(|e| e.to_string());
  142             }
  143             "capabilities.get" => {
  144                 return Ok(
  145                     json!({"api_version":1,"asset_texturing":1,"session_id":self.session_id,"channels":Channel::ALL,"mesh_formats":["obj","gltf","glb"],"project_format":"twproj-v4","uv_origin":"lower_left","height_units":"metres","normal_convention":"+Y","limits":{"message_bytes":4_000_000,"layers_per_set":128,"transaction_commands":64},"methods":super::schema::definitions().iter().map(|schema|schema.method).collect::<Vec<_>>(),"schema_method":"capabilities.schema","gpu":self.gpu.as_ref().map(|gpu|json!({"name":gpu.adapter_info.name,"backend":format!("{:?}",gpu.adapter_info.backend),"device_type":format!("{:?}",gpu.adapter_info.device_type),"max_texture_dimension_2d":gpu.device.limits().max_texture_dimension_2d,"max_storage_buffer_bytes":gpu.device.limits().max_storage_buffer_binding_size}))}),
  146                 );
  147             }
  148             "capabilities.schema" => {
  149                 let method = string(params, "command")?;
  150                 let schema = super::schema::definitions()
  151                     .iter()
  152                     .find(|schema| schema.method == method)
  153                     .ok_or("Unknown command schema")?;
  154                 return Ok(
  155                     json!({"method":schema.method,"description":schema.description,"read_only":schema.read_only,"input_schema":schema.input}),
  156                 );
  157             }
  158             "project.get" => return Ok(self.project_summary()),
  159             "asset.mesh" => {
  160                 let project = self.asset()?;
  161                 return Ok(
  162                     json!({"revision":self.revision,"mesh_hash":project.mesh.sha256,"name":project.mesh.name,"bounds":project.mesh.bounds(),"parts":project.mesh.parts,"materials":project.mesh.materials,"vertex_count":project.mesh.vertices.len(),"triangle_count":project.mesh.triangles.len()}),
  163                 );
  164             }
  165             "asset.pick" => {
  166                 let hit = self
  167                     .asset()?
  168                     .mesh
  169                     .raycast(parse(params, "origin")?, parse(params, "direction")?)?;
  170                 return Ok(json!({"revision":self.revision,"hit":hit}));
  171             }
  172             "asset.surface" => {
  173                 let hit = self.asset()?.mesh.surface_point(
  174                     string(params, "mesh_hash")?,
  175                     id(params, "triangle")?
  176                         .try_into()
  177                         .map_err(|_| "Triangle exceeds index range")?,
  178                     parse(params, "barycentric")?,
  179                 )?;
  180                 return Ok(json!({"revision":self.revision,"surface":hit}));
  181             }
  182             "asset.layers" => {
  183                 return Ok(
  184                     json!({"revision":self.revision,"layers":self.asset()?.texture_set(id(params,"texture_set_id")?)?.layers.iter().map(layer_summary).collect::<Vec<_>>()}),
  185                 );
  186             }
  187             "selection.list" => {
  188                 return Ok(
  189                     json!({"revision":self.revision,"selections":self.asset()?.selections.iter().map(|s|json!({"id":s.id,"name":s.name,"mesh_hash":s.mesh_hash,"triangle_count":s.triangles.len()})).collect::<Vec<_>>()}),
  190                 );
  191             }
  192             "paint.strokes" => {
  193                 let layer = self
  194                     .asset()?
  195                     .layer(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
  196                 let MaterialOperation::Paint { strokes } = &layer.operation else {
  197                     return Err("Select a paint layer".into());
  198                 };
  199                 let offset = params["offset"]
  200                     .as_u64()
  201                     .unwrap_or(0)
  202                     .min(strokes.len() as u64) as usize;
  203                 let limit = params["limit"].as_u64().unwrap_or(16).min(128) as usize;
  204                 let selected = &strokes[offset..(offset + limit).min(strokes.len())];
  205                 let value = json!({"revision":self.revision,"total":strokes.len(),"offset":offset,"strokes":selected});
  206                 if serde_json::to_vec(&value).map_err(|e| e.to_string())?.len() > 3_500_000 {
  207                     return Err(
  208                         "Stroke page exceeds transport budget; request fewer strokes".into(),
  209                     );
  210                 }
  211                 return Ok(value);
  212             }
  213             _ => {}
  214         }
  215         let expected = id(params, "expected_revision")?;
  216         self.check_revision(expected)?;
  217         if method == "project.open" {
  218             let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
  219             self.open_project(
  220                 expected,
  221                 &path,
  222                 params["read_only"].as_bool().unwrap_or(false),
  223             )?;
  224             return Ok(self.project_summary());
  225         }
  226         if method == "job.cancel" {
  227             self.jobs.cancel(id(params, "id")?)?;
  228             return Ok(json!({"revision":self.revision,"cancellation_requested":true}));
  229         }
  230         if self.read_only && !matches!(method, "asset.capture" | "asset.export") {
  231             return Err("Project is open read-only".into());
  232         }
  233         match method {
  234             "asset.capture" => {
  235                 if self.asset_rendered_revision != Some(self.revision) {
  236                     return Err("Wait for current material evaluation before capturing".into());
  237                 }
  238                 let path = crate::bridge::resolve_path(root, string(params, "path")?, false)?;
  239                 let project = self.document.asset.clone().ok_or("Import a mesh first")?;
  240                 let maps = self
  241                     .asset_maps
  242                     .clone()
  243                     .ok_or("Material maps are unavailable")?;
  244                 let gpu = self
  245                     .gpu
  246                     .clone()
  247                     .ok_or("A hardware GPU is required for capture")?;
  248                 let size = params
  249                     .get("size")
  250                     .map(|_| parse(params, "size"))
  251                     .transpose()?
  252                     .unwrap_or([1024, 1024]);
  253                 let views: Vec<asset::inspection::CaptureView> = params
  254                     .get("views")
  255                     .map(|_| parse(params, "views"))
  256                     .transpose()?
  257                     .unwrap_or_else(|| {
  258                         vec![asset::inspection::CaptureView {
  259                             name: "front".into(),
  260                             settings: asset::render::ViewSettings::framed(&project.mesh),
  261                         }]
  262                     });
  263                 asset::inspection::validate_views(size, &views)?;
  264                 let id = self.jobs.submit_controlled(
  265                     expected,
  266                     path.to_string_lossy().into(),
  267                     move |control| {
  268                         asset::inspection::capture_bundle(
  269                             project, maps, gpu, expected, &path, size, &views, &control,
  270                         )
  271                     },
  272                 )?;
  273                 Ok(json!({"revision":self.revision,"job_id":id,"state":"accepted"}))
  274             }
  275             "asset.export" => {
  276                 let path = crate::bridge::resolve_path(root, string(params, "path")?, false)?;
  277                 let preset = params["preset"]
  278                     .as_str()
  279                     .unwrap_or("unity_urp_lit")
  280                     .to_string();
  281                 if !matches!(
  282                     preset.as_str(),
  283                     "standard" | "unity_urp_lit" | "unity_urp_unlit"
  284                 ) {
  285                     return Err("Unknown material export preset".into());
  286                 }
  287                 let resolution = params
  288                     .get("resolution")
  289                     .map(|v| serde_json::from_value(v.clone()).map_err(|e| e.to_string()))
  290                     .transpose()?;
  291                 if let Some(size) = resolution {
  292                     asset::validate_resolution(size)?;
  293                 }
  294                 let project = self.document.asset.clone().ok_or("Import a mesh first")?;
  295                 let gpu = self
  296                     .gpu
  297                     .clone()
  298                     .ok_or("A hardware GPU is required for asset export")?;
  299                 let id = self.jobs.submit_controlled(
  300                     expected,
  301                     path.to_string_lossy().into(),
  302                     move |control| {
  303                         asset::export::export_project(
  304                             &project, gpu, expected, &path, resolution, &preset, &control,
  305                         )
  306                     },
  307                 )?;
  308                 Ok(json!({"revision":self.revision,"job_id":id,"state":"accepted"}))
  309             }
  310             "asset.import" => {
  311                 let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
  312                 let mesh = asset::mesh::import(root, &path)?;
  313                 let resolution = params
  314                     .get("resolution")
  315                     .map(|v| serde_json::from_value(v.clone()).map_err(|e| e.to_string()))
  316                     .transpose()?
  317                     .unwrap_or([2048, 2048]);
  318                 let project = AssetProject::new(mesh, resolution)?;
  319                 self.edit(expected, |doc| doc.set_asset(project))?;
  320                 self.lease = None;
  321                 Ok(self.project_summary())
  322             }
  323             "asset.image.import" => {
  324                 let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
  325                 if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
  326                     return Err("Image input exceeds 256 MiB".into());
  327                 }
  328                 let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
  329                 crate::pixels::Pixels::decode(&bytes)?;
  330                 let hash = format!("{:x}", Sha256::digest(&bytes));
  331                 let resource = asset::Resource {
  332                     name: path
  333                         .file_name()
  334                         .unwrap_or_default()
  335                         .to_string_lossy()
  336                         .into(),
  337                     sha256: hash.clone(),
  338                     provenance: params
  339                         .get("provenance")
  340                         .and_then(Value::as_str)
  341                         .map(str::to_string),
  342                     bytes: Arc::new(bytes),
  343                 };
  344                 self.edit(expected, |doc| {
  345                     asset_mut(doc)?
  346                         .resources
  347                         .insert(hash.clone(), Arc::new(resource));
  348                     Ok(())
  349                 })?;
  350                 Ok(json!({"revision":self.revision,"resource":hash}))
  351             }
  352             "project.save" => {
  353                 let text = string(params, "path")?;
  354                 if params["replace"] == true {
  355                     let path = crate::bridge::resolve_path(root, text, true)?;
  356                     let lease = self
  357                         .lease
  358                         .as_mut()
  359                         .filter(|l| l.path == path)
  360                         .ok_or("Replacement requires this session's owned project")?;
  361                     lease.save(&self.document)?;
  362                 } else {
  363                     let path = crate::bridge::resolve_path(root, text, false)?;
  364                     asset::archive::save_new(&path, &self.document)?;
  365                     self.lease = Some(asset::archive::ProjectLease::acquire(&path)?);
  366                 }
  367                 Ok(json!({"revision":self.revision,"saved":text}))
  368             }
  369             "history.undo" => {
  370                 self.undo(expected)?;
  371                 Ok(self.project_summary())
  372             }
  373             "history.redo" => {
  374                 self.redo(expected)?;
  375                 Ok(self.project_summary())
  376             }
  377             "transaction.apply" => {
  378                 let commands = params["commands"]
  379                     .as_array()
  380                     .filter(|v| !v.is_empty() && v.len() <= 64)
  381                     .ok_or("Transaction needs 1–64 authored commands")?;
  382                 let results = self.edit(expected, |doc| {
  383                     commands
  384                         .iter()
  385                         .map(|command| {
  386                             let method = string(command, "method")?;
  387                             super::schema::validate_parameters(method, &command["params"], true)?;
  388                             apply_authored(doc, method, &command["params"])
  389                         })
  390                         .collect::<Result<Vec<_>, _>>()
  391                 })?;
  392                 Ok(json!({"revision":self.revision,"results":results}))
  393             }
  394             "paint.stroke_file" => {
  395                 let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
  396                 if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
  397                     return Err("Stroke file exceeds 32 MiB".into());
  398                 }
  399                 let stroke: Stroke =
  400                     serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
  401                         .map_err(|e| e.to_string())?;
  402                 let mut edit = params.clone();
  403                 edit["stroke"] = serde_json::to_value(stroke).map_err(|e| e.to_string())?;
  404                 let mut result =
  405                     self.edit(expected, |doc| apply_authored(doc, "paint.stroke", &edit))?;
  406                 result["revision"] = json!(self.revision);
  407                 Ok(result)
  408             }
  409             _ => {
  410                 let mut result = self.edit(expected, |doc| apply_authored(doc, method, params))?;
  411                 result["revision"] = json!(self.revision);
  412                 Ok(result)
  413             }
  414         }
  415     }
  416 
  417     pub fn asset(&self) -> Result<&AssetProject, String> {
  418         self.document
  419             .asset
  420             .as_deref()
  421             .ok_or_else(|| "Import a UV-ready mesh to start asset texturing".into())
  422     }
  423 
  424     fn project_summary(&self) -> Value {
  425         let asset=self.document.asset.as_ref().map(|project|json!({
  426             "mesh":{"name":project.mesh.name,"sha256":project.mesh.sha256,"triangles":project.mesh.triangles.len(),"parts":project.mesh.parts,"materials":project.mesh.materials},
  427             "texture_sets":project.texture_sets.iter().map(|set|json!({"id":set.id,"name":set.name,"material":set.material,"resolution":set.resolution,"layers":set.layers.iter().map(layer_summary).collect::<Vec<_>>()})).collect::<Vec<_>>(),
  428             "resources":project.resources.values().map(|r|json!({"name":r.name,"sha256":r.sha256,"provenance":r.provenance})).collect::<Vec<_>>()
  429         }));
  430         json!({"api_version":1,"session_id":self.session_id,"revision":self.revision,"read_only":self.read_only,"name":self.document.name,"kind":if asset.is_some(){"asset"}else{"tile"},"asset":asset})
  431     }
  432 }
  433 
  434 fn layer_summary(layer: &MaterialLayer) -> Value {
  435     let mut value = serde_json::to_value(layer).unwrap_or(Value::Null);
  436     if let MaterialOperation::Paint { strokes } = &layer.operation {
  437         value["operation"] = json!({"type":"paint","stroke_count":strokes.len()});
  438     }
  439     value["mask"] = json!({"selection":layer.mask.selection,"image":layer.mask.image,"inverted":layer.mask.inverted,"stroke_count":layer.mask.strokes.len()});
  440     value
  441 }
  442 
  443 fn parse<T: serde::de::DeserializeOwned>(params: &Value, key: &str) -> Result<T, String> {
  444     serde_json::from_value(
  445         params
  446             .get(key)
  447             .ok_or_else(|| format!("Missing {key}"))?
  448             .clone(),
  449     )
  450     .map_err(|e| format!("Invalid {key}: {e}"))
  451 }
  452 fn id(params: &Value, key: &str) -> Result<u64, String> {
  453     params[key]
  454         .as_u64()
  455         .ok_or_else(|| format!("Missing unsigned integer {key}"))
  456 }
  457 fn string<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
  458     params[key]
  459         .as_str()
  460         .ok_or_else(|| format!("Missing string {key}"))
  461 }
  462 fn asset_mut(document: &mut Document) -> Result<&mut AssetProject, String> {
  463     document
  464         .asset
  465         .as_mut()
  466         .map(Arc::make_mut)
  467         .ok_or_else(|| "Import a mesh first".into())
  468 }
  469 fn allocate(document: &mut Document) -> Result<u64, String> {
  470     let id = document.next_id;
  471     document.next_id = id
  472         .checked_add(1)
  473         .filter(|v| *v < u64::MAX)
  474         .ok_or("Identity limit reached")?;
  475     Ok(id)
  476 }
  477 
  478 fn apply_authored(document: &mut Document, method: &str, params: &Value) -> Result<Value, String> {
  479     match method {
  480         "asset.layer.add" => {
  481             let set = id(params, "texture_set_id")?;
  482             let next = allocate(document)?;
  483             let mut layer =
  484                 MaterialLayer::new(next, string(params, "name")?, parse(params, "operation")?);
  485             if let Some(channels) = params.get("channels") {
  486                 layer.channels =
  487                     serde_json::from_value(channels.clone()).map_err(|e| e.to_string())?;
  488             }
  489             layer.parent = params
  490                 .get("parent")
  491                 .filter(|v| !v.is_null())
  492                 .map(|v| v.as_u64().ok_or("Invalid parent ID"))
  493                 .transpose()?;
  494             asset_mut(document)?
  495                 .texture_set_mut(set)?
  496                 .layers
  497                 .push(layer);
  498             Ok(json!({"selected_layer":next,"texture_set_id":set}))
  499         }
  500         "asset.layer.update" => {
  501             let layer = asset_mut(document)?
  502                 .layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
  503             let mut value = serde_json::to_value(&*layer).map_err(|e| e.to_string())?;
  504             for field in [
  505                 "name",
  506                 "enabled",
  507                 "parent",
  508                 "opacity",
  509                 "blend",
  510                 "channels",
  511                 "operation",
  512                 "mask",
  513             ] {
  514                 if let Some(replacement) = params.get(field) {
  515                     value[field] = replacement.clone();
  516                 }
  517             }
  518             *layer = serde_json::from_value(value).map_err(|e| e.to_string())?;
  519             Ok(json!({"selected_layer":layer.id}))
  520         }
  521         "asset.layer.remove" | "asset.layer.duplicate" => {
  522             let set = id(params, "texture_set_id")?;
  523             let target = id(params, "layer_id")?;
  524             let layers = &asset_mut(document)?.texture_set(set)?.layers;
  525             if !layers.iter().any(|l| l.id == target) {
  526                 return Err("Unknown material layer".into());
  527             }
  528             let mut descendants = std::collections::HashSet::from([target]);
  529             loop {
  530                 let previous = descendants.len();
  531                 for layer in layers {
  532                     if layer.parent.is_some_and(|p| descendants.contains(&p)) {
  533                         descendants.insert(layer.id);
  534                     }
  535                 }
  536                 if previous == descendants.len() {
  537                     break;
  538                 }
  539             }
  540             if method.ends_with("remove") {
  541                 asset_mut(document)?
  542                     .texture_set_mut(set)?
  543                     .layers
  544                     .retain(|l| !descendants.contains(&l.id));
  545                 return Ok(json!({"removed":target}));
  546             }
  547             let mut copies = layers
  548                 .iter()
  549                 .filter(|l| descendants.contains(&l.id))
  550                 .cloned()
  551                 .collect::<Vec<_>>();
  552             let mut ids = BTreeMap::new();
  553             for layer in &copies {
  554                 ids.insert(layer.id, allocate(document)?);
  555             }
  556             for layer in &mut copies {
  557                 layer.id = ids[&layer.id];
  558                 layer.parent = layer.parent.map(|p| ids.get(&p).copied().unwrap_or(p));
  559                 layer.name.push_str(" copy");
  560             }
  561             let layers = &mut asset_mut(document)?.texture_set_mut(set)?.layers;
  562             let position = layers
  563                 .iter()
  564                 .position(|l| l.id == target)
  565                 .ok_or("Missing layer")?
  566                 + 1;
  567             layers.splice(position..position, copies);
  568             Ok(json!({"selected_layer":ids[&target]}))
  569         }
  570         "asset.layer.move" => {
  571             let layers = &mut asset_mut(document)?
  572                 .texture_set_mut(id(params, "texture_set_id")?)?
  573                 .layers;
  574             let target = id(params, "layer_id")?;
  575             let from = layers
  576                 .iter()
  577                 .position(|l| l.id == target)
  578                 .ok_or("Unknown layer")?;
  579             let destination = id(params, "destination")? as usize;
  580             if destination >= layers.len() {
  581                 return Err("Layer destination is outside stack".into());
  582             }
  583             let layer = layers.remove(from);
  584             layers.insert(destination, layer);
  585             Ok(json!({"selected_layer":target}))
  586         }
  587         "asset.resolution" => {
  588             let resolution = parse(params, "resolution")?;
  589             asset::validate_resolution(resolution)?;
  590             asset_mut(document)?
  591                 .texture_set_mut(id(params, "texture_set_id")?)?
  592                 .resolution = resolution;
  593             Ok(json!({"resolution":resolution}))
  594         }
  595         "paint.stroke" => {
  596             let stroke: Stroke = parse(params, "stroke")?;
  597             let project = asset_mut(document)?;
  598             project.validate_strokes(std::slice::from_ref(&stroke))?;
  599             let layer =
  600                 project.layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
  601             let strokes = if params["mask"] == true {
  602                 &mut layer.mask.strokes
  603             } else {
  604                 let MaterialOperation::Paint { strokes } = &mut layer.operation else {
  605                     return Err("Select a Paint layer before drawing".into());
  606                 };
  607                 strokes
  608             };
  609             strokes.push(stroke);
  610             Ok(json!({"selected_layer":layer.id,"stroke_count":strokes.len()}))
  611         }
  612         "paint.remove_stroke" => {
  613             let layer = asset_mut(document)?
  614                 .layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
  615             let MaterialOperation::Paint { strokes } = &mut layer.operation else {
  616                 return Err("Select a paint layer".into());
  617             };
  618             let index = id(params, "index")? as usize;
  619             if index >= strokes.len() {
  620                 return Err("Unknown stroke index".into());
  621             }
  622             strokes.remove(index);
  623             Ok(json!({"selected_layer":layer.id}))
  624         }
  625         "selection.create" => {
  626             let next = allocate(document)?;
  627             let project = asset_mut(document)?;
  628             let mesh_hash = string(params, "mesh_hash")?.to_string();
  629             if mesh_hash != project.mesh.sha256 {
  630                 return Err("Selection mesh binding is stale".into());
  631             }
  632             let triangles = if let Some(value) = params.get("triangles") {
  633                 serde_json::from_value(value.clone()).map_err(|e| e.to_string())?
  634             } else {
  635                 let kind = string(params, "kind")?;
  636                 let targets: std::collections::BTreeSet<u64> = if params.get("targets").is_some() {
  637                     parse(params, "targets")?
  638                 } else {
  639                     [id(params, "target")?].into_iter().collect()
  640                 };
  641                 if targets.is_empty() || targets.len() > 4096 {
  642                     return Err("Select between 1 and 4096 surface targets".into());
  643                 }
  644                 let islands = if kind == "uv_island" {
  645                     Some(project.mesh.uv_islands()?)
  646                 } else {
  647                     None
  648                 };
  649                 if !matches!(kind, "part" | "material" | "uv_island") {
  650                     return Err("Selection kind must be part, material or uv_island".into());
  651                 }
  652                 let count = match kind {
  653                     "part" => project.mesh.parts.len() as u64,
  654                     "material" => project.mesh.materials.len() as u64,
  655                     _ => islands
  656                         .as_ref()
  657                         .and_then(|values| values.iter().max())
  658                         .map(|id| u64::from(*id) + 1)
  659                         .unwrap_or(0),
  660                 };
  661                 if targets.iter().any(|target| *target >= count) {
  662                     return Err("Surface selection target is outside the mesh".into());
  663                 }
  664                 project
  665                     .mesh
  666                     .triangles
  667                     .iter()
  668                     .enumerate()
  669                     .filter_map(|(i, t)| {
  670                         let value = match kind {
  671                             "part" => t.part,
  672                             "material" => t.material,
  673                             _ => islands.as_ref().map(|v| v[i]).unwrap_or(u32::MAX),
  674                         };
  675                         targets.contains(&(value as u64)).then_some(i as u32)
  676                     })
  677                     .collect()
  678             };
  679             project.selections.push(Selection {
  680                 id: next,
  681                 name: string(params, "name")?.into(),
  682                 mesh_hash,
  683                 triangles,
  684             });
  685             Ok(json!({"selection_id":next}))
  686         }
  687         "selection.remove" => {
  688             let target = id(params, "selection_id")?;
  689             let project = asset_mut(document)?;
  690             if project
  691                 .texture_sets
  692                 .iter()
  693                 .flat_map(|s| &s.layers)
  694                 .any(|l| l.mask.selection == Some(target))
  695             {
  696                 return Err("Selection is used by a layer mask; remove its binding first".into());
  697             }
  698             let index = project
  699                 .selections
  700                 .iter()
  701                 .position(|s| s.id == target)
  702                 .ok_or("Unknown selection")?;
  703             project.selections.remove(index);
  704             Ok(json!({"removed":target}))
  705         }
  706         _ => Err(format!("Unknown authored asset command {method}")),
  707     }
  708 }

## src/session/schema.rs
    1 //! Discoverable command contracts shared by CLI clients, SDKs and MCP.
    2 use serde_json::{Value, json};
    3 
    4 pub struct CommandSchema {
    5     pub method: &'static str,
    6     pub description: &'static str,
    7     pub read_only: bool,
    8     pub input: Value,
    9 }
   10 
   11 fn vector(length: usize) -> Value {
   12     json!({"type":"array","minItems":length,"maxItems":length,"items":{"type":"number"}})
   13 }
   14 fn identity() -> Value {
   15     json!({"type":"integer","minimum":1})
   16 }
   17 fn string() -> Value {
   18     json!({"type":"string"})
   19 }
   20 fn reference(name: &str) -> Value {
   21     json!({"$ref":format!("#/$defs/{name}")})
   22 }
   23 
   24 pub fn definitions() -> &'static [CommandSchema] {
   25     static SCHEMAS: std::sync::OnceLock<Vec<CommandSchema>> = std::sync::OnceLock::new();
   26     SCHEMAS.get_or_init(build_definitions)
   27 }
   28 
   29 pub fn validate_parameters(method: &str, params: &Value, transaction: bool) -> Result<(), String> {
   30     let schema = definitions()
   31         .iter()
   32         .find(|schema| schema.method == method)
   33         .ok_or_else(|| format!("Unknown asset command {method}"))?;
   34     let fields = params
   35         .as_object()
   36         .ok_or("Command parameters must be an object")?;
   37     let properties = schema.input["properties"]
   38         .as_object()
   39         .ok_or("Invalid command schema")?;
   40     for key in fields.keys() {
   41         if !properties.contains_key(key)
   42             || (transaction
   43                 && matches!(
   44                     key.as_str(),
   45                     "expected_revision" | "session_id" | "request_id"
   46                 ))
   47         {
   48             return Err(format!("Unexpected parameter '{key}' for {method}"));
   49         }
   50     }
   51     if let Some(required) = schema.input["required"].as_array() {
   52         for key in required.iter().filter_map(Value::as_str) {
   53             if !(fields.contains_key(key) || (transaction && key == "expected_revision")) {
   54                 return Err(format!("Missing {key} for {method}"));
   55             }
   56         }
   57     }
   58     Ok(())
   59 }
   60 
   61 fn build_definitions() -> Vec<CommandSchema> {
   62     let channels = crate::asset::Channel::ALL.map(|c| c.key());
   63     let resolution = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":8192}});
   64     let channel_values =
   65         json!({"type":"object","propertyNames":{"enum":channels},"additionalProperties":vector(4)});
   66     let camera = json!({
   67         "type":"object", "additionalProperties":false,
   68         "required":["eye","target","up","vertical_fov_degrees","near","far"],
   69         "properties":{
   70             "eye":vector(3),"target":vector(3),"up":vector(3),
   71             "vertical_fov_degrees":{"type":"number","minimum":1,"maximum":170},
   72             "near":{"type":"number","minimum":0.000001},
   73             "far":{"type":"number","maximum":1000000000000.0}
   74         }
   75     });
   76     let view = json!({
   77         "type":"object", "additionalProperties":false,
   78         "required":["camera","mode","light_direction","light_color","light_intensity","ambient","exposure"],
   79         "properties":{
   80             "camera":camera,
   81             "mode":{"oneOf":[
   82                 {"type":"object","required":["type"],"additionalProperties":false,"properties":{"type":{"enum":["lit","unlit","part_id","normal","depth","uv"]}}},
   83                 {"type":"object","required":["type","channel"],"additionalProperties":false,"properties":{"type":{"const":"channel"},"channel":{"enum":channels}}}
   84             ]},
   85             "light_direction":vector(3),"light_color":vector(3),
   86             "light_intensity":{"type":"number","minimum":0,"maximum":64},
   87             "ambient":{"type":"number","minimum":0,"maximum":4},
   88             "exposure":{"type":"number","minimum":-16,"maximum":16}
   89         }
   90     });
   91     let stroke = json!({
   92         "type":"object","required":["evaluator_version","reference_resolution","mode","brush","path"],
   93         "properties":{
   94             "evaluator_version":{"const":1},"reference_resolution":resolution,
   95             "mode":{"enum":["paint","erase","clone"]},"clone_offset":vector(2),
   96             "brush":{"type":"object","required":["radius","hardness","opacity","flow","spacing","angle","size_jitter","angle_jitter","seed","alpha","channels"],"properties":{
   97                 "radius":{"type":"number","minimum":0.01,"maximum":8192},
   98                 "hardness":{"type":"number","minimum":0,"maximum":1},"opacity":{"type":"number","minimum":0,"maximum":1},
   99                 "flow":{"type":"number","minimum":0,"maximum":1},"spacing":{"type":"number","minimum":0.01,"maximum":4},
  100                 "angle":{"type":"number"},"size_jitter":{"type":"number","minimum":0,"maximum":1},"angle_jitter":{"type":"number","minimum":0,"maximum":1},
  101                 "seed":{"type":"integer","minimum":0},"alpha":{"type":["string","null"]},"channels":channel_values
  102             }},
  103             "path":{"oneOf":[
  104                 {"type":"object","required":["space","points"],"properties":{"space":{"const":"uv"},"points":{"type":"array","minItems":1,"maxItems":100000,"items":vector(3)}}},
  105                 {"type":"object","required":["space","mesh_hash","points","radius_world"],"properties":{"space":{"const":"surface"},"mesh_hash":string(),"radius_world":{"type":"number","exclusiveMinimum":0},"points":{"type":"array","minItems":1,"maxItems":100000,"items":{"type":"object","required":["triangle","barycentric","pressure"],"properties":{"triangle":{"type":"integer","minimum":0},"barycentric":vector(3),"pressure":{"type":"number","minimum":0,"maximum":1}}}}}}
  106             ]}
  107         }
  108     });
  109     let operation = json!({"oneOf":[
  110         {"type":"object","required":["type"],"properties":{"type":{"enum":["fill","group"]}}},
  111         {"type":"object","required":["type"],"properties":{"type":{"const":"paint"},"strokes":{"type":"array","items":reference("stroke")}}},
  112         {"type":"object","required":["type","images","offset","scale","rotation","repeat"],"properties":{"type":{"const":"projection"},"images":{"type":"object","minProperties":1,"propertyNames":{"enum":channels},"additionalProperties":string()},"offset":vector(2),"scale":vector(2),"rotation":{"type":"number"},"repeat":{"type":"boolean"}}},
  113         {"type":"object","required":["type","exposure","saturation"],"properties":{"type":{"const":"adjustment"},"exposure":{"type":"number","minimum":-16,"maximum":16},"saturation":{"type":"number","minimum":0,"maximum":4}}}
  114     ]});
  115     let defs = json!({"stroke":stroke,"operation":operation,"channels":channel_values,"mask":{"type":"object","required":["selection","image","inverted","strokes"],"properties":{"selection":{"type":["integer","null"],"minimum":1},"image":{"type":["string","null"]},"inverted":{"type":"boolean"},"strokes":{"type":"array","items":reference("stroke")}}}});
  116     let mut commands = Vec::new();
  117     let mut add = |method, description, read_only: bool, fields: Vec<(&str, Value, bool)>| {
  118         let mut properties = serde_json::Map::new();
  119         let mut required = Vec::new();
  120         properties.insert("session_id".into(), string());
  121         properties.insert(
  122             "request_id".into(),
  123             json!({"type":"string","minLength":1,"maxLength":128}),
  124         );
  125         if !read_only {
  126             properties.insert(
  127                 "expected_revision".into(),
  128                 json!({"type":"integer","minimum":0}),
  129             );
  130             required.push("expected_revision".to_string());
  131             properties.insert("session_id".into(), string());
  132             properties.insert(
  133                 "request_id".into(),
  134                 json!({"type":"string","minLength":1,"maxLength":128}),
  135             );
  136         }
  137         for (name, schema, needed) in fields {
  138             properties.insert(name.into(), schema);
  139             if needed {
  140                 required.push(name.to_string());
  141             }
  142         }
  143         commands.push(CommandSchema{method,description,read_only,input:json!({"type":"object","properties":properties,"required":required,"additionalProperties":false,"$defs":defs})});
  144     };
  145     add(
  146         "project.get",
  147         "Inspect the current project identity, revision and editable layer summary.",
  148         true,
  149         vec![],
  150     );
  151     add(
  152         "render.status",
  153         "Inspect accepted and evaluated material revisions.",
  154         true,
  155         vec![],
  156     );
  157     add(
  158         "job.status",
  159         "Inspect a submitted capture or export job.",
  160         true,
  161         vec![("id", identity(), true)],
  162     );
  163     add(
  164         "capabilities.get",
  165         "Inspect command schemas, material channels, GPU capabilities and limits.",
  166         true,
  167         vec![],
  168     );
  169     add(
  170         "capabilities.schema",
  171         "Read the precise parameter schema for one command.",
  172         true,
  173         vec![("command", string(), true)],
  174     );
  175     add(
  176         "asset.import",
  177         "Import a UV-ready OBJ or glTF mesh and initialize texture sets.",
  178         false,
  179         vec![
  180             ("path", string(), true),
  181             ("resolution", resolution.clone(), false),
  182         ],
  183     );
  184     add(
  185         "asset.mesh",
  186         "Inspect mesh identity, parts, material assignments and bounds.",
  187         true,
  188         vec![],
  189     );
  190     add(
  191         "asset.sample",
  192         "Sample evaluated channels at a UV location.",
  193         true,
  194         vec![
  195             ("texture_set_id", identity(), true),
  196             ("uv", vector(2), true),
  197         ],
  198     );
  199     add(
  200         "asset.diagnostics",
  201         "Inspect sampled UV coverage/overlap and material channel ranges.",
  202         true,
  203         vec![],
  204     );
  205     add(
  206         "asset.pick_view",
  207         "Resolve a capture pixel through its exact camera.",
  208         true,
  209         vec![
  210             ("camera", camera, true),
  211             ("pixel", vector(2), true),
  212             ("size", resolution.clone(), true),
  213         ],
  214     );
  215     add(
  216         "asset.capture",
  217         "Publish matched mesh observation views from the current evaluated revision.",
  218         false,
  219         vec![
  220             ("path", string(), true),
  221             ("size", resolution.clone(), false),
  222             (
  223                 "views",
  224                 json!({"type":"array","minItems":1,"maxItems":16,"items":{"type":"object","required":["name","settings"],"additionalProperties":false,"properties":{"name":{"type":"string","minLength":1,"maxLength":64,"pattern":"^[A-Za-z0-9_-]+$"},"settings":view}}}),
  225                 false,
  226             ),
  227         ],
  228     );
  229     add(
  230         "asset.pick",
  231         "Resolve a world-space ray to triangle, barycentrics and UV.",
  232         true,
  233         vec![("origin", vector(3), true), ("direction", vector(3), true)],
  234     );
  235     add(
  236         "asset.surface",
  237         "Resolve a bound triangle and barycentric coordinates.",
  238         true,
  239         vec![
  240             ("mesh_hash", string(), true),
  241             ("triangle", json!({"type":"integer","minimum":0}), true),
  242             ("barycentric", vector(3), true),
  243         ],
  244     );
  245     add(
  246         "asset.image.import",
  247         "Embed a workspace image and retain supplied provenance.",
  248         false,
  249         vec![("path", string(), true), ("provenance", string(), false)],
  250     );
  251     add(
  252         "asset.layers",
  253         "Inspect one texture set's layer stack without embedded strokes.",
  254         true,
  255         vec![("texture_set_id", identity(), true)],
  256     );
  257     add(
  258         "asset.layer.add",
  259         "Add an editable material effect to a texture set.",
  260         false,
  261         vec![
  262             ("texture_set_id", identity(), true),
  263             ("name", string(), true),
  264             ("operation", reference("operation"), true),
  265             ("channels", reference("channels"), false),
  266             ("parent", json!({"type":["integer","null"]}), false),
  267         ],
  268     );
  269     add(
  270         "asset.layer.update",
  271         "Configure a selected layer atomically.",
  272         false,
  273         vec![
  274             ("texture_set_id", identity(), true),
  275             ("layer_id", identity(), true),
  276             ("name", string(), false),
  277             ("enabled", json!({"type":"boolean"}), false),
  278             (
  279                 "opacity",
  280                 json!({"type":"number","minimum":0,"maximum":1}),
  281                 false,
  282             ),
  283             (
  284                 "blend",
  285                 json!({"enum":["normal","multiply","add","screen","overlay"]}),
  286                 false,
  287             ),
  288             ("parent", json!({"type":["integer","null"]}), false),
  289             ("channels", reference("channels"), false),
  290             ("operation", reference("operation"), false),
  291             ("mask", reference("mask"), false),
  292         ],
  293     );
  294     for (method, description) in [
  295         ("asset.layer.remove", "Remove a layer and its descendants."),
  296         (
  297             "asset.layer.duplicate",
  298             "Duplicate a layer subtree with new identities.",
  299         ),
  300         (
  301             "asset.layer.move",
  302             "Move a layer to a bottom-to-top stack index.",
  303         ),
  304     ] {
  305         let mut fields = vec![
  306             ("texture_set_id", identity(), true),
  307             ("layer_id", identity(), true),
  308         ];
  309         if method == "asset.layer.move" {
  310             fields.push(("destination", json!({"type":"integer","minimum":0}), true));
  311         }
  312         add(method, description, false, fields);
  313     }
  314     add(
  315         "asset.resolution",
  316         "Change authoring resolution and replay recorded strokes.",
  317         false,
  318         vec![
  319             ("texture_set_id", identity(), true),
  320             ("resolution", resolution.clone(), true),
  321         ],
  322     );
  323     add(
  324         "paint.stroke",
  325         "Commit one UV or mesh-bound stroke as one undoable edit.",
  326         false,
  327         vec![
  328             ("texture_set_id", identity(), true),
  329             ("layer_id", identity(), true),
  330             ("stroke", reference("stroke"), true),
  331             ("mask", json!({"type":"boolean"}), false),
  332         ],
  333     );
  334     add(
  335         "paint.stroke_file",
  336         "Commit a stroke from a bounded workspace JSON file.",
  337         false,
  338         vec![
  339             ("texture_set_id", identity(), true),
  340             ("layer_id", identity(), true),
  341             ("path", string(), true),
  342             ("mask", json!({"type":"boolean"}), false),
  343         ],
  344     );
  345     add(
  346         "paint.strokes",
  347         "Read a bounded page of editable strokes.",
  348         true,
  349         vec![
  350             ("texture_set_id", identity(), true),
  351             ("layer_id", identity(), true),
  352             ("offset", json!({"type":"integer","minimum":0}), false),
  353             (
  354                 "limit",
  355                 json!({"type":"integer","minimum":0,"maximum":128}),
  356                 false,
  357             ),
  358         ],
  359     );
  360     add(
  361         "paint.remove_stroke",
  362         "Remove one recorded stroke from a paint layer.",
  363         false,
  364         vec![
  365             ("texture_set_id", identity(), true),
  366             ("layer_id", identity(), true),
  367             ("index", json!({"type":"integer","minimum":0}), true),
  368         ],
  369     );
  370     add(
  371         "selection.create",
  372         "Create a mesh-bound named face, part, assignment or UV-island selection.",
  373         false,
  374         vec![
  375             ("name", string(), true),
  376             ("mesh_hash", string(), true),
  377             (
  378                 "triangles",
  379                 json!({"type":"array","items":{"type":"integer","minimum":0}}),
  380                 false,
  381             ),
  382             (
  383                 "kind",
  384                 json!({"enum":["part","material","uv_island"]}),
  385                 false,
  386             ),
  387             ("target", json!({"type":"integer","minimum":0}), false),
  388             (
  389                 "targets",
  390                 json!({"type":"array","minItems":1,"maxItems":4096,"items":{"type":"integer","minimum":0}}),
  391                 false,
  392             ),
  393         ],
  394     );
  395     add(
  396         "selection.list",
  397         "List mesh-bound selections.",
  398         true,
  399         vec![],
  400     );
  401     add(
  402         "selection.remove",
  403         "Remove an unused selection.",
  404         false,
  405         vec![("selection_id", identity(), true)],
  406     );
  407     add(
  408         "transaction.apply",
  409         "Commit a bounded batch of authored commands as one undo entry.",
  410         false,
  411         vec![(
  412             "commands",
  413             json!({"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","required":["method","params"],"properties":{"method":string(),"params":{"type":"object"}}}}),
  414             true,
  415         )],
  416     );
  417     add("history.undo", "Undo one authored edit.", false, vec![]);
  418     add("history.redo", "Redo one authored edit.", false, vec![]);
  419     add(
  420         "project.open",
  421         "Open an editable portable project with exclusive writer ownership.",
  422         false,
  423         vec![
  424             ("path", string(), true),
  425             ("read_only", json!({"type":"boolean"}), false),
  426         ],
  427     );
  428     add(
  429         "project.save",
  430         "Save an editable archive to a fresh path or replace this session's owned project.",
  431         false,
  432         vec![
  433             ("path", string(), true),
  434             ("replace", json!({"type":"boolean"}), false),
  435         ],
  436     );
  437     add(
  438         "asset.export",
  439         "Evaluate a revision snapshot and publish textures, OBJ and an engine manifest.",
  440         false,
  441         vec![
  442             ("path", string(), true),
  443             (
  444                 "preset",
  445                 json!({"enum":["standard","unity_urp_lit","unity_urp_unlit"]}),
  446                 false,
  447             ),
  448             ("resolution", resolution, false),
  449         ],
  450     );
  451     add(
  452         "job.cancel",
  453         "Request cancellation before output publication.",
  454         false,
  455         vec![("id", identity(), true)],
  456     );
  457     commands
  458 }
  459 
  460 pub fn inspection() -> Value {
  461     Value::Object(definitions().iter().map(|schema|(schema.method.into(),json!({"description":schema.description,"read_only":schema.read_only,"input_schema":schema.input}))).collect())
  462 }

## src/asset/archive.rs
    1 //! Portable version-4 projects. ZIP entries are read by name, never extracted.
    2 use crate::document::Document;
    3 use serde::{Deserialize, Serialize};
    4 use serde_json::Value;
    5 use sha2::{Digest, Sha256};
    6 use std::{
    7     collections::BTreeMap,
    8     io::{Cursor, Read, Write},
    9     path::{Path, PathBuf},
   10     sync::Arc,
   11 };
   12 
   13 const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
   14 const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
   15 const MAX_BLOB_BYTES: u64 = 512 * 1024 * 1024;
   16 
   17 #[derive(Serialize, Deserialize)]
   18 struct Manifest {
   19     format: String,
   20     version: u32,
   21     document: Value,
   22     mesh_blob: String,
   23     resources: BTreeMap<String, String>,
   24 }
   25 
   26 fn hash(bytes: &[u8]) -> String {
   27     format!("{:x}", Sha256::digest(bytes))
   28 }
   29 
   30 pub fn encode(document: &Document) -> Result<Vec<u8>, String> {
   31     document.validate()?;
   32     let project = document
   33         .asset
   34         .as_ref()
   35         .ok_or("Choose JSON saving for a tile project")?;
   36     project.mesh.verify_identity()?;
   37     let mesh = serde_json::to_vec(project.mesh.as_ref()).map_err(|e| e.to_string())?;
   38     if mesh.len() as u64 > MAX_BLOB_BYTES {
   39         return Err("Mesh archive entry exceeds limit".into());
   40     }
   41     let mesh_hash = hash(&mesh);
   42     let mut blobs = BTreeMap::from([(mesh_hash.clone(), mesh.as_slice())]);
   43     let mut resources = BTreeMap::new();
   44     for (key, resource) in &project.resources {
   45         if resource.bytes.len() as u64 > MAX_BLOB_BYTES
   46             || key != &resource.sha256
   47             || hash(&resource.bytes) != *key
   48         {
   49             return Err("Resource checksum or size is invalid".into());
   50         }
   51         resources.insert(key.clone(), key.clone());
   52         blobs.insert(key.clone(), resource.bytes.as_slice());
   53     }
   54     let mut document = serde_json::to_value(document).map_err(|e| e.to_string())?;
   55     document["asset"]["mesh"] = Value::Null;
   56     let manifest = serde_json::to_vec(&Manifest {
   57         format: "texture-workshop".into(),
   58         version: 4,
   59         document,
   60         mesh_blob: mesh_hash,
   61         resources,
   62     })
   63     .map_err(|e| e.to_string())?;
   64     if manifest.len() as u64 > MAX_MANIFEST_BYTES {
   65         return Err("Project manifest exceeds 64 MiB".into());
   66     }
   67     let total = blobs
   68         .values()
   69         .try_fold(manifest.len() as u64, |sum, bytes| {
   70             sum.checked_add(bytes.len() as u64)
   71                 .ok_or("Archive size overflow")
   72         })?;
   73     if total > MAX_ARCHIVE_BYTES {
   74         return Err("Project exceeds 2 GiB archive budget".into());
   75     }
   76     let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
   77     let options = zip::write::SimpleFileOptions::default()
   78         .compression_method(zip::CompressionMethod::Deflated);
   79     zip.start_file("manifest.json", options)
   80         .map_err(|e| e.to_string())?;
   81     zip.write_all(&manifest).map_err(|e| e.to_string())?;
   82     for (key, bytes) in blobs {
   83         zip.start_file(format!("assets/{key}"), options)
   84             .map_err(|e| e.to_string())?;
   85         zip.write_all(bytes).map_err(|e| e.to_string())?;
   86     }
   87     Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
   88 }
   89 
   90 pub fn decode(bytes: &[u8]) -> Result<Document, String> {
   91     if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
   92         return Err("Archive exceeds 2 GiB".into());
   93     }
   94     let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
   95     if zip.len() > 4098 {
   96         return Err("Archive contains too many entries".into());
   97     }
   98     let mut total = 0u64;
   99     let mut names = std::collections::HashSet::new();
  100     for i in 0..zip.len() {
  101         let file = zip.by_index(i).map_err(|e| e.to_string())?;
  102         if !names.insert(file.name().to_string()) {
  103             return Err("Archive contains duplicate entries".into());
  104         }
  105         total = total
  106             .checked_add(file.size())
  107             .ok_or("Archive size overflow")?;
  108         if total > MAX_ARCHIVE_BYTES || file.size() > MAX_BLOB_BYTES {
  109             return Err("Expanded archive exceeds resource budget".into());
  110         }
  111         if file.name() != "manifest.json"
  112             && !file.name().strip_prefix("assets/").is_some_and(valid_hash)
  113         {
  114             return Err("Invalid archive entry name".into());
  115         }
  116     }
  117     let manifest = read_entry(&mut zip, "manifest.json", MAX_MANIFEST_BYTES)?;
  118     let mut manifest: Manifest = serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
  119     if manifest.format != "texture-workshop" || manifest.version != 4 {
  120         return Err("Unsupported asset archive format".into());
  121     }
  122     let mesh = read_blob(&mut zip, &manifest.mesh_blob)?;
  123     manifest.document["asset"]["mesh"] =
  124         serde_json::from_slice(&mesh).map_err(|e| e.to_string())?;
  125     let mut document: Document =
  126         serde_json::from_value(manifest.document).map_err(|e| e.to_string())?;
  127     let project = Arc::make_mut(
  128         document
  129             .asset
  130             .as_mut()
  131             .ok_or("Archive is missing asset content")?,
  132     );
  133     project.mesh.verify_identity()?;
  134     if manifest.resources.len() != project.resources.len() {
  135         return Err("Archive resource index does not match the project".into());
  136     }
  137     for (key, resource) in &mut project.resources {
  138         if manifest.resources.get(key) != Some(key) || resource.sha256 != *key {
  139             return Err("Invalid resource identity".into());
  140         }
  141         Arc::make_mut(resource).bytes = Arc::new(read_blob(&mut zip, key)?);
  142     }
  143     document.validate()?;
  144     Ok(document)
  145 }
  146 
  147 fn valid_hash(key: &str) -> bool {
  148     key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
  149 }
  150 fn read_blob(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, key: &str) -> Result<Vec<u8>, String> {
  151     if !valid_hash(key) {
  152         return Err("Invalid archive checksum key".into());
  153     }
  154     let bytes = read_entry(zip, &format!("assets/{key}"), MAX_BLOB_BYTES)?;
  155     if hash(&bytes) != key {
  156         return Err("Archive resource checksum mismatch".into());
  157     }
  158     Ok(bytes)
  159 }
  160 fn read_entry(
  161     zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
  162     name: &str,
  163     limit: u64,
  164 ) -> Result<Vec<u8>, String> {
  165     let entry = zip
  166         .by_name(name)
  167         .map_err(|e| format!("Missing archive entry {name}: {e}"))?;
  168     if entry.size() > limit {
  169         return Err("Archive entry exceeds decoded limit".into());
  170     }
  171     let mut bytes = Vec::new();
  172     entry
  173         .take(limit + 1)
  174         .read_to_end(&mut bytes)
  175         .map_err(|e| e.to_string())?;
  176     if bytes.len() as u64 > limit {
  177         return Err("Expanded archive entry exceeds limit".into());
  178     }
  179     Ok(bytes)
  180 }
  181 
  182 pub fn load(path: &Path) -> Result<Document, String> {
  183     if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_ARCHIVE_BYTES {
  184         return Err("Project file exceeds resource budget".into());
  185     }
  186     let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
  187     if bytes.starts_with(b"PK") {
  188         decode(&bytes)
  189     } else {
  190         Document::from_json(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
  191     }
  192 }
  193 
  194 pub fn save_new(path: &Path, document: &Document) -> Result<(), String> {
  195     let bytes = encode(document)?;
  196     write_atomic_new(path, &bytes)
  197 }
  198 
  199 pub fn publish_directory(
  200     destination: &Path,
  201     write: impl FnOnce(&Path) -> Result<(), String>,
  202 ) -> Result<(), String> {
  203     if destination.exists() {
  204         return Err("Choose a fresh output directory".into());
  205     }
  206     let parent = destination
  207         .parent()
  208         .ok_or("Output needs a parent directory")?
  209         .canonicalize()
  210         .map_err(|e| e.to_string())?;
  211     let mut random = [0u8; 8];
  212     getrandom::fill(&mut random).map_err(|e| e.to_string())?;
  213     let temporary = parent.join(format!(".tw-output-{:x}", u64::from_le_bytes(random)));
  214     std::fs::create_dir(&temporary).map_err(|e| e.to_string())?;
  215     let result = write(&temporary).and_then(|_| {
  216         if destination.exists() {
  217             return Err("Output destination was created by another writer".into());
  218         }
  219         std::fs::rename(&temporary, destination).map_err(|e| e.to_string())
  220     });
  221     if result.is_err() && temporary.parent() == Some(parent.as_path()) {
  222         let _ = std::fs::remove_dir_all(temporary);
  223     }
  224     result
  225 }
  226 
  227 pub fn write_atomic_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
  228     let mut random = [0u8; 8];
  229     getrandom::fill(&mut random).map_err(|e| e.to_string())?;
  230     let suffix = u64::from_le_bytes(random);
  231     let temporary = path.with_extension(format!("tw-saving-{suffix:x}"));
  232     // Only clean up a staging file after this invocation created it.
  233     let mut file = std::fs::OpenOptions::new()
  234         .create_new(true)
  235         .write(true)
  236         .open(&temporary)
  237         .map_err(|e| e.to_string())?;
  238     let result = (|| {
  239         file.write_all(bytes).map_err(|e| e.to_string())?;
  240         file.sync_all().map_err(|e| e.to_string())?;
  241         drop(file);
  242         // Link creation publishes the completed file atomically and refuses an
  243         // existing destination, including one created concurrently.
  244         std::fs::hard_link(&temporary, path).map_err(|e| {
  245             format!("Choose a fresh destination on a filesystem supporting atomic publication: {e}")
  246         })
  247     })();
  248     if temporary.exists() {
  249         let _ = std::fs::remove_file(temporary);
  250     }
  251     result
  252 }
  253 
  254 /// The open handle provides process-wide exclusive ownership on Windows.
  255 pub struct ProjectLease {
  256     _file: std::fs::File,
  257     pub path: PathBuf,
  258     pub saved_hash: String,
  259 }
  260 impl ProjectLease {
  261     pub fn acquire(path: &Path) -> Result<Self, String> {
  262         let path = path.canonicalize().map_err(|e| e.to_string())?;
  263         let lock = path.with_extension("twproj.lock");
  264         let mut options = std::fs::OpenOptions::new();
  265         options.create(true).read(true).write(true).truncate(false);
  266         #[cfg(windows)]
  267         {
  268             use std::os::windows::fs::OpenOptionsExt;
  269             options.share_mode(0);
  270         }
  271         let file = options
  272             .open(lock)
  273             .map_err(|e| format!("Project is already owned or cannot be locked: {e}"))?;
  274         let saved_hash = hash(&std::fs::read(&path).map_err(|e| e.to_string())?);
  275         Ok(Self {
  276             _file: file,
  277             path,
  278             saved_hash,
  279         })
  280     }
  281 
  282     pub fn save(&mut self, document: &Document) -> Result<(), String> {
  283         let bytes = encode(document)?;
  284         if hash(&std::fs::read(&self.path).map_err(|e| e.to_string())?) != self.saved_hash {
  285             return Err(
  286                 "Project changed outside this session; reopen or save to a fresh filename".into(),
  287             );
  288         }
  289         let mut random = [0u8; 8];
  290         getrandom::fill(&mut random).map_err(|e| e.to_string())?;
  291         let temporary = self
  292             .path
  293             .with_extension(format!("tw-replace-{:x}", u64::from_le_bytes(random)));
  294         write_atomic_new(&temporary, &bytes)?;
  295         if let Err(error) = std::fs::rename(&temporary, &self.path) {
  296             let _ = std::fs::remove_file(temporary);
  297             return Err(error.to_string());
  298         }
  299         self.saved_hash = hash(&bytes);
  300         Ok(())
  301     }
  302 }

## src/cli.rs
    1 //! Process entry points for attaching to an editor and hosting unattended sessions.
    2 use crate::{bridge, document::Document, gpu::GpuContext, session::EditorSession};
    3 use serde_json::{Value, json};
    4 use std::path::{Path, PathBuf};
    5 
    6 pub fn run(args: &[String]) -> Option<Result<(), String>> {
    7     match args.first().map(String::as_str) {
    8         Some("agent") => Some(client(args)),
    9         Some("serve") => Some(serve(args)),
   10         _ => None,
   11     }
   12 }
   13 
   14 fn option(args: &[String], key: &str) -> Result<Option<String>, String> {
   15     match args.iter().position(|a| a == key) {
   16         Some(index) => args
   17             .get(index + 1)
   18             .filter(|v| !v.starts_with("--"))
   19             .cloned()
   20             .map(Some)
   21             .ok_or_else(|| format!("Missing value for {key}")),
   22         None => Ok(None),
   23     }
   24 }
   25 
   26 fn client(args: &[String]) -> Result<(), String> {
   27     let session = option(args, "--session")?.ok_or("agent requires --session <file>")?;
   28     let call = args
   29         .iter()
   30         .position(|a| a == "call")
   31         .ok_or("Use agent --session <file> call <method> [--params-file <file>]")?;
   32     let method = args
   33         .get(call + 1)
   34         .filter(|v| !v.starts_with("--"))
   35         .ok_or("Missing command method")?;
   36     let params = if let Some(path) = option(args, "--params-file")? {
   37         if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 3_900_000 {
   38             return Err(
   39                 "Command parameters exceed transport limit; use an asset resource file".into(),
   40             );
   41         }
   42         serde_json::from_slice::<Value>(&std::fs::read(path).map_err(|e| e.to_string())?)
   43             .map_err(|e| e.to_string())?
   44     } else {
   45         json!({})
   46     };
   47     if !params.is_object() {
   48         return Err("Command parameters must be a JSON object".into());
   49     }
   50     match bridge::call(Path::new(&session), method, params) {
   51         Ok(result) => {
   52             println!("{}", json!({"ok":true,"result":result}));
   53             Ok(())
   54         }
   55         Err(error) => {
   56             println!(
   57                 "{}",
   58                 json!({"ok":false,"error":error,"error_code":error_code(&error)})
   59             );
   60             Err(error)
   61         }
   62     }
   63 }
   64 
   65 fn serve(args: &[String]) -> Result<(), String> {
   66     if !args.iter().any(|a| a == "--headless") {
   67         return Err("Use serve --headless to start an unattended editor".into());
   68     }
   69     let root = option(args, "--workspace")?
   70         .map(PathBuf::from)
   71         .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?)
   72         .canonicalize()
   73         .map_err(|e| e.to_string())?;
   74     let path = root
   75         .join(option(args, "--session")?.unwrap_or_else(|| "texture-workshop-session.json".into()));
   76     let parent = path
   77         .parent()
   78         .ok_or("Session path needs a directory")?
   79         .canonicalize()
   80         .map_err(|e| e.to_string())?;
   81     if !parent.starts_with(&root) {
   82         return Err("Session file must be inside the workspace".into());
   83     }
   84     let gpu = GpuContext::headless()?;
   85     let mut editor = EditorSession::new(Document::default());
   86     editor.attach_gpu(gpu);
   87     if let Some(project) = option(args, "--project")? {
   88         editor.command("project.open",json!({"expected_revision":0,"path":project,"read_only":args.iter().any(|a|a=="--read-only")}),&root)?;
   89     }
   90     let bridge = bridge::Bridge::start(&root, &path)?;
   91     eprintln!("Texture Workshop unattended session {}", path.display());
   92     loop {
   93         editor.poll_assets();
   94         match bridge
   95             .requests
   96             .recv_timeout(std::time::Duration::from_millis(20))
   97         {
   98             Ok(request) => {
   99                 if !request.is_current() {
  100                     continue;
  101                 }
  102                 if request.method == "session.close" {
  103                     let result = request.params["expected_revision"]
  104                         .as_u64()
  105                         .ok_or("Missing expected_revision".to_string())
  106                         .and_then(|revision| editor.check_revision(revision))
  107                         .map(|_| json!({"closed":true}));
  108                     let close = result.is_ok();
  109                     let _ = request.reply.send(result);
  110                     if close {
  111                         break;
  112                     }
  113                 } else {
  114                     let result = editor.command(&request.method, request.params, &root);
  115                     let _ = request.reply.send(result);
  116                 }
  117             }
  118             Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
  119             Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
  120         }
  121     }
  122     Ok(())
  123 }
  124 
  125 pub fn error_code(message: &str) -> &'static str {
  126     if message.starts_with("Project revision conflict") {
  127         "revision_conflict"
  128     } else if message.starts_with("Session identity changed") {
  129         "session_changed"
  130     } else if message.starts_with("request_id was already") {
  131         "request_id_conflict"
  132     } else if message.contains("read-only") {
  133         "read_only"
  134     } else if message.contains("stale") {
  135         "stale_binding"
  136     } else if message.contains("cancelled") {
  137         "cancelled"
  138     } else if message.contains("GPU") || message.contains("gpu") {
  139         "gpu_error"
  140     } else if message.contains("limit") || message.contains("budget") {
  141         "resource_limit"
  142     } else {
  143         "invalid_request"
  144     }
  145 }

## tests/session.rs
    1 use texture_workshop::{
    2     document::{Document, Operation},
    3     session::EditorSession,
    4 };
    5 
    6 #[test]
    7 fn session_edits_are_atomic_revision_guarded_and_undoable() {
    8     let mut session = EditorSession::new(Document::default());
    9     session
   10         .edit(0, |document| {
   11             document.add("Smoothing", Operation::PeriodicSmooth)?;
   12             Ok(())
   13         })
   14         .unwrap();
   15     assert_eq!(session.revision, 1);
   16     assert_eq!(session.document.layers.len(), 1);
   17     let before = session.document.clone();
   18     assert!(
   19         session
   20             .edit(0, |document| {
   21                 document.layers.clear();
   22                 Ok(())
   23             })
   24             .is_err()
   25     );
   26     assert_eq!(session.document, before);
   27     assert!(
   28         session
   29             .edit(1, |document| {
   30                 document.layers.clear();
   31                 Err::<(), String>("Rejected candidate".into())
   32             })
   33             .is_err()
   34     );
   35     assert_eq!(session.document, before);
   36     session.undo(1).unwrap();
   37     assert_eq!(session.revision, 2);
   38     assert!(session.document.layers.is_empty());
   39     session.redo(2).unwrap();
   40     assert_eq!(session.document, before);
   41 }
   42 
   43 #[test]
   44 fn unchanged_session_edit_has_no_history_or_revision() {
   45     let mut session = EditorSession::new(Document::default());
   46     session.edit(0, |_| Ok(())).unwrap();
   47     assert_eq!(session.revision, 0);
   48     assert_eq!(session.history.counts(), (0, 0));
   49 }
   50 
   51 #[test]
   52 fn read_only_session_rejects_direct_history_edits() {
   53     let mut session = EditorSession::new(Document::default());
   54     session
   55         .edit(0, |document| {
   56             document.add("Smooth", Operation::PeriodicSmooth)
   57         })
   58         .unwrap();
   59     session.read_only = true;
   60     assert!(session.undo(1).is_err());
   61     assert!(session.redo(1).is_err());
   62     assert_eq!(session.revision, 1);
   63     assert_eq!(session.document.layers.len(), 1);
   64 }

## tests/asset_agent.rs
    1 use serde_json::json;
    2 use texture_workshop::{
    3     asset::{AssetProject, mesh},
    4     document::Document,
    5     session::EditorSession,
    6 };
    7 
    8 fn session() -> EditorSession {
    9     let mesh = mesh::from_obj(
   10         b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
   11         "triangle",
   12     )
   13     .unwrap();
   14     let mut doc = Document::default();
   15     doc.set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
   16         .unwrap();
   17     EditorSession::new(doc)
   18 }
   19 
   20 #[test]
   21 fn asset_commands_target_the_shared_document_and_retries_do_not_duplicate_edits() {
   22     let mut session = session();
   23     let root = std::env::current_dir().unwrap();
   24     let project = session.command("project.get", json!({}), &root).unwrap();
   25     let request = json!({"expected_revision":0,"session_id":project["session_id"],"request_id":"create-red","texture_set_id":1,"name":"Red","operation":{"type":"fill"},"channels":{"base_color":[1,0,0,1]}});
   26     let first = session
   27         .command("asset.layer.add", request.clone(), &root)
   28         .unwrap();
   29     let again = session
   30         .command("asset.layer.add", request.clone(), &root)
   31         .unwrap();
   32     assert_eq!(first, again);
   33     assert_eq!(session.revision, 1);
   34     assert_eq!(
   35         session.document.asset.as_ref().unwrap().texture_sets[0]
   36             .layers
   37             .len(),
   38         1
   39     );
   40     let mut changed = request;
   41     changed["name"] = json!("Different");
   42     assert!(session.command("asset.layer.add", changed, &root).is_err());
   43     let before = session.document.clone();
   44     assert!(session.command("asset.layer.remove",json!({"expected_revision":0,"texture_set_id":1,"layer_id":first["selected_layer"]}),&root).is_err());
   45     assert_eq!(before, session.document);
   46     assert!(!project.to_string().contains("vertices"));
   47 }
   48 
   49 #[test]
   50 fn a_failed_transaction_leaves_all_layers_and_ids_unchanged() {
   51     let mut session = session();
   52     let root = std::env::current_dir().unwrap();
   53     let before = session.document.clone();
   54     let result=session.command("transaction.apply",json!({"expected_revision":0,"commands":[
   55         {"method":"asset.layer.add","params":{"texture_set_id":1,"name":"One","operation":{"type":"fill"}}},
   56         {"method":"asset.layer.remove","params":{"texture_set_id":1,"layer_id":999}}
   57     ]}),&root);
   58     assert!(result.is_err());
   59     assert_eq!(session.revision, 0);
   60     assert_eq!(session.document, before);
   61     assert_eq!(session.history.counts(), (0, 0));
   62 }
   63 
   64 #[test]
   65 fn native_legacy_mutations_cannot_mix_tile_data_into_asset_projects() {
   66     let mut app = texture_workshop::app::Workbench::demo().unwrap();
   67     app.session = session();
   68     let root = std::env::current_dir().unwrap();
   69     let before = app.document.clone();
   70     for method in [
   71         "material.remove",
   72         "project.rename",
   73         "source.import",
   74         "workspace.action",
   75     ] {
   76         let result = app.handle_agent(method, json!({"expected_revision":0,"slot":"roughness","name":"Other","path":"missing.png","action":"bypass"}), &root);
   77         assert!(
   78             result.is_err(),
   79             "{method} must use asset-specific mutation routing"
   80         );
   81         assert_eq!(app.document, before);
   82         assert_eq!(app.revision, 0);
   83     }
   84 }
   85 
   86 #[test]
   87 fn command_typos_are_rejected_before_any_authored_change() {
   88     let mut session = session();
   89     let root = std::env::current_dir().unwrap();
   90     let before = session.document.clone();
   91     let params = json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"},"opactiy":0.2});
   92     assert!(
   93         session
   94             .command("asset.layer.add", params.clone(), &root)
   95             .is_err()
   96     );
   97     let mut nested = params;
   98     nested.as_object_mut().unwrap().remove("expected_revision");
   99     assert!(session.command("transaction.apply", json!({"expected_revision":0,"commands":[{"method":"asset.layer.add","params":nested}]}), &root).is_err());
  100     assert_eq!(session.document, before);
  101     assert_eq!(session.revision, 0);
  102     assert_eq!(session.history.counts(), (0, 0));
  103 }
  104 
  105 #[test]
  106 fn removing_a_layer_requires_only_its_explicit_target() {
  107     let mut session = session();
  108     let root = std::env::current_dir().unwrap();
  109     let added = session.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}),&root).unwrap();
  110     session
  111         .command(
  112             "asset.layer.remove",
  113             json!({"expected_revision":1,"texture_set_id":1,"layer_id":added["selected_layer"]}),
  114             &root,
  115         )
  116         .unwrap();
  117     assert!(session.asset().unwrap().texture_sets[0].layers.is_empty());
  118     assert_eq!(session.revision, 2);
  119 }

## tests/asset_archive.rs
    1 use texture_workshop::{
    2     asset::{self, AssetProject},
    3     document::Document,
    4 };
    5 
    6 #[test]
    7 fn archive_roundtrip_preserves_mesh_and_rejects_overwrite() {
    8     let root = std::env::temp_dir().join(format!("tw-archive-{}", std::process::id()));
    9     std::fs::create_dir_all(&root).unwrap();
   10     let name = format!(
   11         "asset-{}.twproj",
   12         std::time::SystemTime::now()
   13             .duration_since(std::time::UNIX_EPOCH)
   14             .unwrap()
   15             .as_nanos()
   16     );
   17     let path = root.join(name);
   18     let mesh = asset::mesh::from_obj(
   19         b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
   20         "test",
   21     )
   22     .unwrap();
   23     let mut doc = Document::default();
   24     doc.set_asset(AssetProject::new(mesh, [32, 64]).unwrap())
   25         .unwrap();
   26     asset::archive::save_new(&path, &doc).unwrap();
   27     let opened = asset::archive::load(&path).unwrap();
   28     assert_eq!(opened, doc);
   29     assert!(asset::archive::save_new(&path, &doc).is_err());
   30     std::fs::remove_file(path).unwrap();
   31 }
   32 
   33 #[test]
   34 fn archive_rejects_truncated_input() {
   35     assert!(asset::archive::decode(b"PK\x03\x04bad").is_err());
   36 }
   37 
   38 #[test]
   39 fn replacement_save_recovers_from_stale_staging_and_detects_external_changes() {
   40     let unique = std::time::SystemTime::now()
   41         .duration_since(std::time::UNIX_EPOCH)
   42         .unwrap()
   43         .as_nanos();
   44     let root = std::env::temp_dir().join(format!("tw-save-recovery-{unique}"));
   45     std::fs::create_dir(&root).unwrap();
   46     let path = root.join("project.twproj");
   47     let mut document = Document::default();
   48     let mesh = asset::mesh::from_obj(
   49         b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
   50         "save recovery",
   51     )
   52     .unwrap();
   53     document
   54         .set_asset(AssetProject::new(mesh, [32, 64]).unwrap())
   55         .unwrap();
   56     asset::archive::save_new(&path, &document).unwrap();
   57     let mut lease = asset::archive::ProjectLease::acquire(&path).unwrap();
   58     let stale = path.with_extension(format!("tw-replace-{}", std::process::id()));
   59     std::fs::write(&stale, b"previous interrupted save").unwrap();
   60 
   61     document.name = "Recovered save".into();
   62     lease.save(&document).unwrap();
   63     assert_eq!(asset::archive::load(&path).unwrap(), document);
   64     assert_eq!(std::fs::read(&stale).unwrap(), b"previous interrupted save");
   65 
   66     let external_bytes = b"external writer changed this file";
   67     std::fs::write(&path, external_bytes).unwrap();
   68     document.name = "Later edit".into();
   69     assert!(
   70         lease
   71             .save(&document)
   72             .unwrap_err()
   73             .contains("changed outside")
   74     );
   75     assert_eq!(std::fs::read(&path).unwrap(), external_bytes);
   76     drop(lease);
   77     std::fs::remove_dir_all(root).unwrap();
   78 }

## tests/cli.rs
    1 use serde_json::{json,Value};
    2 use texture_workshop::{bridge,document::Document,session::EditorSession};
    3 
    4 #[test]
    5 fn commandline_client_edits_the_owning_session() {
    6     let root=std::env::temp_dir().join(format!("tw-cli-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    7     std::fs::create_dir_all(&root).unwrap();
    8     let path=root.join("session.json");
    9     let bridge=bridge::Bridge::start(&root,&path).unwrap();
   10     let caller=std::thread::spawn(move||std::process::Command::new(env!("CARGO_BIN_EXE_texture-workshop")).args(["agent","--session"]).arg(path).args(["call","project.get"]).output().unwrap());
   11     let request=bridge.requests.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
   12     let mut editor=EditorSession::new(Document::default());
   13     request.reply.send(editor.command(&request.method,request.params,&root)).unwrap();
   14     let output=caller.join().unwrap();
   15     assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
   16     let response:Value=serde_json::from_slice(&output.stdout).unwrap();
   17     assert_eq!(response["ok"],json!(true));
   18     assert_eq!(response["result"]["revision"],json!(0));
   19     assert!(!String::from_utf8_lossy(&output.stdout).contains("token"));
   20     drop(bridge);
   21     std::fs::remove_dir_all(root).unwrap();
   22 }
