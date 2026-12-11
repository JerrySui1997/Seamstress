# Asset texturing

Seamstress supports a mesh-bound material project alongside the existing
source-image workflows. The implementation checklist and remaining acceptance
gates are tracked in [AgentTexturing-progress.md](AgentTexturing-progress.md).

For synthetic stroke pressure and a workflow-by-workflow comparison with
Substance Painter, see the [agent capability gap audit](AgentTexturing-painter-gap-audit.md).
It distinguishes missing tools, partial equivalents and acceptance gaps.

## Inspect the form before placing colour

Start a mesh-painting job with a neutral material and the authored UV layout.
Orbit the focal features, reverse the light across them and identify where each
paint region stops, changes plane or passes behind another surface. Resolve those
landmarks to the mesh and UVs. For a structural edge, mask the faces on each
side and check their shared boundary in a fresh view. The native Polygon loop
selection can follow a retained quad strip around a bevel. Keep soft anatomical
transitions adjustable and check the rendered coverage before painting detail.
The [mesh texturing workflow](../skills/seamstress-texturing/references/mesh-texturing.md#study-the-form-before-painting)
gives the artist and automation steps, including soft anatomical transitions and
overlapping armour plates.

## Review named polygroups

In **3D asset**, choose **Polygroups** before painting. The view displays saved
face selections in distinct colours. Gray marks unassigned faces and magenta
marks faces claimed by more than one selection. Orbit to check that the colours
follow the intended seams, bevels and folds. The preview shows the underlying
geometry even where material opacity hides it.

Read the names beside their swatches. Use **Rename → Save** to edit a label
and **Undo** to restore it. To create a group, use a named screen selection or
ask your agent to identify a surface. In **Layer Properties**, the same
selections are available as masks when you return to **PBR material**.

### Ask Codex about a layer or polygroup

Copy the link to an existing local Codex chat with **Ctrl+Alt+L**. In the 3D
asset workspace, open **Ask Codex**, paste the link, and select **Link chat**.
The docked panel shows saved replies while you work. The connection lasts for
the current Seamstress run.

Select a layer in the stack. To focus a different region, enter
**Polygroups** and click its name. Click it again to clear that focus.
Without an explicit focus, the panel uses the selected layer's named
polygroup mask if it has one. The names above the composer show what will be
sent when you press **Send**. You can send a question with **No polygroup**.

Each question includes text about the current targets and their settings.
Apply the suggested changes yourself in the editor. If the message is queued
and needs Codex, select **Open in Codex** to continue the chat. Approvals and
live streaming appear in Codex. The linked chat uses its existing permissions.

### Split a polygroup

Choose **Split** beside a group under **3D asset → Polygroups**. With
**Draw curve**, drag from one boundary to another or draw a closed loop.
The curve snaps to nearby visible mesh edges. With **Pick edges**, click
near the middle of each edge along the cut. Use **Clear path** to start
over. Orbit to expose the path before you draw or pick it.

Name the new group and select **Split group**. Check the resulting colours
before painting. A valid cut separates one connected region into two pieces.
The larger piece keeps the original ID, name and mask bindings. Other
disconnected pieces stay with the original group. The cut uses retained
polygon sides for whole source polygons and triangle edges for a group
that includes partial polygons or uses a mesh without source polygons.
Undo restores the original membership and removes the new group together.

## Generate geometry maps from the current mesh

Use **Add Effect → Mesh maps**, then configure that selected layer in **Layer
Properties**. It owns its settings and immutable map bindings; it contributes no
beauty/PBR channel. Choose the map size and roles, adjust occlusion distance or
quality when needed, then **Generate maps**. Defaults are 1K, all four roles and 32
AO samples. A named region can restrict raster output; AO can still see other
mesh parts as occluders. Work runs in existing prepared authoring with Cancel,
revision/target checks, atomic publication and one Undo step.

The four roles are AO (1=open), signed curvature (flat 0/convex+/cavity−), object
normal (signed unit XYZ) and object position (XYZ normalized over whole-object
bounds; a degenerate axis uses 0.5). Curvature is mean curvature times the mesh
diagonal, with no clipping. These are Data values; no sRGB transform or normal-Y
export flip applies. UV/material splits share geometric curvature edges.

Choose a stored role and **Inspect map** for its covered-texel count, value range
and a bounded diagnostic thumbnail. This inspects the selected provider even
when disabled. Curvature interpolates vertex values across each face. Broad
panels with few vertices can carry positive values from adjacent bevels. Check
the range and thumbnail before setting a convex mask's onset and sensitivity.
Use AO or position where they isolate the intended structure more precisely.

**Import map** accepts canonical `.twmap` data or explicitly
encoded 8/16-bit images. Normalized normal RGB maps from [0,1] to signed XYZ;
normalized curvature uses `(2R−1) × Curvature scale`. Direct position values are
object coordinates normalized against the declared mesh bounds; normalized
position data is already [0,1]. Canonical data is already normalized and uses
scale 1. Import declares the current mesh/object context and normalizes once;
generated and imported bindings resolve identically.

Mesh-aware masks resolve the last effectively enabled provider for each required
role, respecting ancestor groups. A stale/wrong winning binding errors instead
of falling back. Reorder, enable, binding and rebake changes invalidate consumers.
Valid 1K maps remain usable at 2K output; changing preview/export size does not make
them stale. Ambiguous positive-area UV overlap or unusable UVs reject before
publication: choose a usable texture set or explicit region. No automatic unwrap
or overlap repair is performed.

Map dimensions are bounded to 2048 per axis. Generation preflights a 128 MiB retained
output cap and the existing 64 MiB transient preparation allowance. Peak diagnostics
also include current Resource payloads. Consumers load only active required
roles with a new cumulative 128 MiB typed-map admission alongside unchanged general
GPU/device limits. Requests that exceed admission reject with recovery guidance.
If generation reaches its time limit, wait for the action to finish and check
the stored bindings. When nothing committed, lower the AO sample count and
generate again. The map size and other selected roles can stay the same.
Consumer presets keep semantic settings and strip map providers/blobs; standalone
Mesh maps material-preset saves reject. Stored map operations require archive v9;
old v4–v8 eligibility remains unchanged when none of the new representations occurs.
High-to-low/cage baking, thickness and ID generation are outside this slice.

## Mix channels independently and reuse stacks

Open selected **Layer Properties → Per-channel mixing**. Choose a channel and
enable its override. Channel opacity multiplies layer opacity; choose a separate
blend or inherit. Minimum/Maximum mix lower/higher signed height values. Normal
offers Reoriented, Whiteout, Linear and Replace. Reset restores inheritance;
viewing controls never changes values. Normal undo applies to edits. The layer's
selected channels still determine which maps it contributes to.

Under **Reusable material and mask**, choose Material stack or Mask stack, name
it and **Save selected stack**. Material saves that layer and its children;
mask saves the complete mask and filters. Find/select a preset, then **Add material
stack** or **Replace selected mask**. Apply creates one undo step with independent
IDs and embedded used images. Material appends at the root; agents may choose a
Group parent. Source edits do not modify saved presets. Copy the entire data-only
managed pack for portability. Fill/image stacks work across meshes; saved
painting/selections retain source-mesh and captured texture-set bindings.
Mismatches reject safely. Inspect again after a checksum change. Packs are bounded
to 128 MiB encoded and shared preparation memory. While apply is pending, choose
**Cancel layer change** in Layer Properties and wait for worker retirement before
retrying. Cancellation preserves the document and history; an already committed
change is reverted with Undo. Image/selection actions keep their specific cancel
controls.
Per-channel/extended mixing requires v8; old content retains its prior format.
Consult the current status table for native/runtime/performance acceptance.

## Adjust a layer's mask or content

Use **Add Effect → Content filters / Mask filters**, or select a layer and open
**Layer Properties → Content effects / Mask effects → Add filter**. Choose
Levels, Curves or Brightness / contrast; content also offers Hue / saturation,
Blur, Sharpen and Warp.
Adjust the selected instance, then **Apply effect**. **Reset draft** restores the
saved values. Changing layers/documents discards unapplied values. Drawing the
inspector never applies a draft. Use the normal enable, strength, move, duplicate,
remove and Undo controls; each copy is independent.

For Curves, drag handles in the graph or select a point and enter precise values.
Add/remove points, choose smooth or straight segments, and Apply. Smooth curves
preserve knots and avoid overshoot; end values clamp. Colour adjustments use
linear values, and height remains signed metres. Hue / saturation is restricted
to base colour/emission. Tone filters do not change normal vectors or alpha.

For ordered mask inputs, add **Combine mask source**, choose an embedded image or
saved face selection and select Multiply, Add, Subtract, Minimum, Maximum,
Replace or Difference. Images use their red channel. **Invert source** reverses
only that input. The result follows the current saved selection/shared image;
it does not capture transient quick-mask settings. Reorder effects to change
their composition. **Strength** mixes each operation with its previous result.
The permanent mask's selection/image/strokes and inversion are evaluated first.

For deliberate mesh-aware wear, choose **Mask filters → Cavity dirt**, **Convex
edges**, **Facing direction** or **Position**. First add **Mesh maps** in the
destination texture set and generate or import the roles listed by the selected
mask's properties. Cavity dirt defaults to AO only; enable cavity curvature when
that input is useful. Convex edges use signed curvature, facing uses object
normals, and position uses the object's normalized bounds. Apply the mask to a
restrained Fill material using existing channel mixing, rather than replacing
the asset's colour/material identity.

Adjust the selected mask's threshold, falloff, direction or height range, then
**Apply effect**. **Breakup (optional)** starts at zero; it only reduces the
structural mask, so keep it low when small irregularity helps. Missing/stale map
bindings reject the edit with recovery guidance; generate or import current maps
and apply again. Reset draft and Undo retain their usual roles. Map providers
and consumer instances remain independently editable. Consumer presets reuse
the destination's maps; they do not carry the source mesh's geometry data or
bake implicitly. Keep 1K source maps for this workflow; output may be up to 2K
without regenerating solely to match resolution.

Mask **Blur**, **Grow mask** and **Shrink mask** apply a box average, maximum and
minimum to the preceding mask result. Horizontal/vertical radii display authoring
texels and scale with resolution. Texture edges clamp. Large chains that exceed
the GPU budget or 256 evaluated texels of combined halo per axis reject with a
recoverable error; reduce radii/active filters. Native defaults use up to four
reference texels within the normalized radius limit.

Content **Blur** blends linear colour with coverage, avoiding invisible-colour
bleed. **Sharpen** adjusts detail against a box-blurred copy; adjust radius and
amount, then Apply. **Warp** displaces the previous filter result. Choose
procedural noise (Noise repeats / Variation) or an embedded displacement image
(red/green drive U/V; .5 is neutral). Adjust horizontal/vertical texel displacement
and Strength. Images are read as data and share normal resource replacement.
These content spatial filters currently work on Fill, Paint and Projection.
Group/Adjustment spatial content is still an extension gate; their tonal effects
and mask filters work. Normal-vector filtering is unsupported.

Owned effects save in archive v7; older projects with empty stacks retain their
existing format eligibility. Check running-host command discovery and the
[current evidence table](AgentTexturing-progress.md) for actual native acceptance
and remaining Group/Adjustment, performance and artist gates.

## Update shared image resources

Use the commands only when the running host advertises them. Functional evidence
and remaining platform/scale/artist gates are tracked in AgentTexturing-progress.md.

Select a layer and open **Layer Properties → Image resources → Inspect layer
images**. Choose an image and **Where is this used?** to inspect its project-wide
effect. Pages keep large projects bounded. **Choose an embedded replacement**
offers other imported images; **Replace all recorded uses** changes projections,
masks, combine-mask sources, brush alphas and saved projector/stencil images in one undoable action.
Immutable clone/smudge/blur captures are excluded.

To follow an external image, enter a relative workspace path or **Choose source
file…**, then **Track file**. The file must match the currently embedded image.
Library imports can **Track library source** using the existing catalogue.
**Check sources** reports changed, unchanged, missing or unavailable files.
Review a changed source, then **Update all recorded uses**. If it changed again,
check it again before applying. **Stop tracking** removes only its source record.
Missing files leave embedded artwork intact. Cancel an in-flight action with
**Cancel image action**; rejection/cancellation leaves authored state unchanged.

These actions update recorded artwork, with normal Undo/Redo and save/reopen.
Next-stroke brush/projector tools remain independent; choose their new image
explicitly.

## Procedural alphas and surface particle flow

On a selected Paint layer, **Layer Properties → Procedural alpha** enables
editable Soft spot, Grain and Stripes templates. Adjust the visible controls;
select/add components to build shapes, noise, levels and combinations. Choose
the output component. Coverage multiplies an imported bitmap alpha when bound.
Disable the checkbox to return to the brush's ordinary coverage. Each saved
stroke owns its graph; later tool changes do not change earlier marks.

Enable **Particle flow** for gravity-driven surface streaks. Switch to **3D**,
choose **Brush** and **Paint/Erase**, then draw the emitter gesture. Trail radius
uses object units and controls particle marks independently of the emitter's
brush radius. Count, duration, spread, speed, forces, fade and boundary bounce
control the result; **Simulation details** holds steps and seed. Start with the
defaults. Increase steps or lower force if a step crosses too many edges. UV,
polygon, clone and sampling tools require Particle flow disabled; the inspector
explains recovery. Mesh edges stop or bounce; welded UV seams within a mesh part
transport the flow. Nonmanifold and part/material borders are boundaries.

Save either setup as a normal brush preset (version 4) and apply it independently
to another Paint layer. Prepared trajectories are embedded with settings in the
project and export through the normal material maps; reopening replays saved
dabs. These native equivalents do not load SBSAR or simulate airborne fluids.
Functional, native, visual and performance acceptance are recorded separately in
`outputs/artist-agent-procedural-particles-20261116-01/progress.md`.

## Blur, smudge and clone below

Add/select **Paint**, then choose **Blur**, **Smudge** or **Clone below** in its
Layer Properties. Choose material channels and brush pressure/footprint normally.
**Blur radius (reference px)** controls a local nine-tap weighted filter in
linear colour space; data stays linear and normals are renormalized. **Smudge
pull** moves source samples backwards along the gesture's UV arc, from no change
at 0 to its start at 1. Smudge uses an immutable beginning-of-gesture source;
it is a deterministic directional pull, without fluid feedback between dabs.
Use **Brush** for smudge; filled polygons support Blur/Clone below only.

**Clone below** copies visible composited material below the selected layer,
excluding that layer's own marks; **Source UV offset** chooses the source.
Blur/Smudge include earlier marks on the target. The snapshot closes ancestor
groups normally, including their masks, opacity and blending. The sampled result
is then painted through the destination layer's normal mask/opacity/blend; group
opacity can therefore attenuate the new mark again. Above-target layers are not
sampled. These three modes edit content: turn **Paint selected layer mask** Off.
The existing **Clone** mode continues to sample only earlier marks on its layer
and can edit masks.

Each gesture captures the selected channels at authored resolution into embedded
lossless float resources and commits capture plus stroke as one undo entry.
Later source edits, camera moves, save/reopen and export retain that capture.
Height remains metres; source normals exclude height-derived relief so copying
Normal and Height applies relief once. Source rectangles are bounded, with a
32 MiB resource limit and 64 MiB preparation budget, without downsampling.
Shorten the gesture, reduce channels/radius or use UV view if capacity is reached.
Mesh smudge restarts at UV-island boundaries; paths permit at most 4096 bends.
Cancellation, invalid input and stale revisions leave authored state unchanged.

The sampling controls are target-local next-stroke drafts. Preset/footprint changes
preserve them; project reopen restores defaults. Captured stroke settings remain
authoritative. A camera stencil may limit coverage; projected channel images
supply Paint values only, while these modes use their captured material source.

## Camera stencil and projection painting

Add/select **Paint**, then open **Layer Properties -> Stencil and projection**.
Import a stencil for coverage, or select a material channel and import its
projected image. Enable the projector, adjust horizontal/vertical placement,
width/height, mirror, rotation and repeat, then brush in **3D view**. A small
view-only overlay helps placement; its visibility/opacity never changes paint.
Stencil luminance is linear coverage multiplied by image alpha. Alpha mode uses
alpha directly. Invert and opacity affect coverage; outside a non-repeating image
stays unpainted. Existing brush pressure, footprint, reach and masks still apply.

Each committed stroke captures the mesh, camera, viewport, original embedded
images and placement. Moving the view or changing the next-stroke projector
preserves earlier marks. Stencil affects paint, erase, clone and paint-mask
coverage; projected images supply Paint channel values. Multiple images can be
bound by changing the selected material channel. Colour uses sRGB, scalar maps
remain data, normals are encoded canonical +Y tangent vectors, and height maps
use `(red - midpoint) × scale` in metres (the UI displays millimetres).

**Reset placement** keeps sources; **Clear projector** clears the draft. Turn it
Off to paint in UV/use polygons or recover after undo removes an imported source.
This is an independent next-stroke draft: brush preset changes preserve it and
project reopen resets it. Saved strokes/resources survive reopen and export.
Preview decoding is bounded and off-thread; a preview capacity error leaves the
original source intact. Rendering still requires supported GPU resource capacity.

This projects perspective image coordinates onto the surfaces reached by the
brush. Front-face/frustum clipping and existing brush reach apply. It does not
perform a separate camera occlusion/depth bake; overlapping atlas surfaces and
occlusion-sensitive artwork need deliberate part masks/reach. Physical tablet,
reference-machine performance and artist approval remain separate acceptance.

## Temporary paint protection and geometry exclusion

In a selected Paint layer's **Layer Properties → Quick mask**, choose a named
selection and/or embedded mask image, then enable **Use quick mask**. Faces and
the image multiply; image red is linear coverage: white allows marks and black
protects them. **Invert quick mask** reverses that combined coverage.
**Clear quick mask** changes future gestures; completed strokes and the layer's
permanent mask stay unchanged. Current quick masks use selections/images; there
is no separate brush canvas for painting the temporary mask itself.
Saved protection requires archive v6, so older readers reject unsupported marks.

**Geometry exclusion** independently excludes parts and/or a named face
selection. Exclusions always win over mask inversion. **Hide excluded geometry**
also removes those targets from the view, picking and screen selection, while
exports retain the complete mesh. Hiding accepts up to 4096 part IDs and 4096
face IDs; for a larger selection, hide its parts. Painting exclusions can cover
larger selections within the shared preparation budget. **Restore geometry**
clears exclusions/hiding without clearing the quick mask.

The tools are target-local drafts. Opening another project or replacing its
mesh resets them. Brush/preset changes preserve them; portable brush packs do
not store them. Finish/cancel pending input before changing protection. Each
accepted stroke stores its own mesh-bound protection, so later draft changes,
selection deletion, history and reopen preserve the accepted mark. Missing
draft inputs block new gestures; choose a valid input or clear the draft.
Protection images participate in project-wide image replacement.

Agents can send compact `protection_settings` with `paint.stroke`,
`paint.stabilized_stroke` or prepared `paint.stroke_file`; Rust captures the face
lists. Explicit strokes use evaluator 2. This does not change native drafts.
Functional/native verification and remaining gates are recorded in
[the current status](AgentTexturing-progress.md).

## Select a screen region

On the selected layer, open **Layer Properties → Mask → Select screen region**
and enable **Draw area in 3D view**. Choose Rectangle or Lasso, drag the area,
name the selection and use **Apply to mask**. This creates a saved face selection
and binds only that layer in one Undo; mask images/strokes and inversion remain.
The overlay is a draft and does not author anything until Apply.

**Polygon loop** uses one picked quad instead of an area. Click inside a source
quad, choose direction **A/B**, then **Apply to mask**. Both sides follow opposite
quad edges; boundaries and non-quads stop the loop. Non-manifold or ambiguous
edges reject the action without editing the document. Loops cross UV splits
using original position identity and remain inside their source mesh part.

New polygon OBJ imports retain source topology within a 64 MiB/one-million-face
bound and save it in archive v6. Existing triangle-only/v4 projects remain
supported; quads are not inferred from triangles. `asset.mesh.source_polygon_count`
reports retained polygons. Choose Rectangle/Lasso when topology is unavailable.
Loop preparation is cancellable and can reject requests exceeding its budget.

**Visible faces only** tests depth against other materials before restricting
selected faces to the current texture set. Disable it to select through geometry.
**Respect material opacity** evaluates exact authored opacity, ignoring samples
at or below 0.005; disable it for geometry-only selection. **Include back faces**
controls facing. A face needs a covered pixel centre; zoom closer for tiny faces.
Area boundaries select whole faces, not partial face pixels. This does not add
camera occlusion to later brush strokes.

Hidden geometry does not select or occlude other targets. **Cancel area** discards
the draft. Changing camera, hidden geometry, viewport, source revision,
layer or texture set resets it. UV view blocks painting while this tool is armed;
switch back to 3D or Cancel area. Empty/invalid areas preserve the document;
enlarge the area or adjust visibility/opacity and try again. While Apply prepares,
**Cancel preparing selection** requests cancellation; wait for worker retirement
before another edit. A result already committed can be undone. Lasso capture has a
256-point bound. CPU work and allocation limits can reject oversized requests.
Exact opacity retains authored-resolution maps inside the preparation budget;
large maps or many sets can exceed it. Turn Respect material opacity off for
geometry-only selection when that occurs. This does not change the material.
The ordinary native and shared agent workflows, recovery, cancellation and
portable export replay have functional evidence. Hardware performance and artist
acceptance remain separate open gates.

## Material and channel views

The **PBR material** view previews the complete material with lighting and its
roughness, metallic and normal response. **Show channel** inspects the selected
channel without lighting; changing channels while inspecting updates that flat
view. Return to **PBR material** to judge the complete surface. Hand-painted or
unlit authoring describes how colour is made, not the material renderer. Keep
PBR for material review unless a flat channel inspection is explicitly needed.
These viewing choices do not edit textures, history or exported maps. The
source-image Material preview uses the same distinction: **PBR material** versus
**Base colour channel**.

## Fidelity and style

All styles default to coherent, continuous pigment and material structure.
Stylized, painterly, hand-painted or unlit requests do not authorize a mesh-facet
treatment. Visible triangle/normal-band colouring is used only when explicitly
requested. Part selections and hard motif masks remain intentional tools; they
are not a reason to replace continuous form with topology-shaped colour patches.
Validate a small visual proof against the reference before scaling an approach.
Realistic PBR materials keep base colour distinct from lighting and reflections.

Integer 8/16-bit PNG inputs preserve all supported colour/alpha channel counts.
**Export** offers Standard maps, URP Lit and URP Unlit, with 8-bit or 16-bit
precision. The default remains 8-bit PNG material maps plus 16-bit height;
selecting 16-bit preserves finer authored values in every exported PNG, including
metallic/smoothness packing. Height units and +Y normal convention are unchanged.
The manifest retains version 1 and adds `bit_depth` and per-material
`map_bit_depths`. Floating-point/HDR input and EXR output remain unsupported.

Use **Export → Choose sets and maps…** for selective delivery. Check the desired
sets and output maps; enable a set's **Override size, precision or maps** to
choose its export dimensions, precision or different map list. Paste a fresh
destination folder or use Browse, then Export. Empty selections show a recovery
message and disable Export. Deselecting a set clears its overrides. The quick
Standard/URP export actions still deliver all sets and maps.

CLI/SDK use the same `asset.export` request: optional `texture_sets`, `maps`
and `set_overrides`. Keys and precedence are in [API.md](../API.md#delivery).
Only selected sets are evaluated and selected outputs encoded. Base-color alpha
still carries opacity; metallic/smoothness packing reads both source channels;
height remains 16-bit. The manifest lists actual files and precision per set.
Partial deliveries retain complete mesh geometry with no missing MTL map paths.
Unity keeps omitted-set OBJ materials and defaults for absent maps; a partial
delivery is not a complete appearance match. These options leave authored data,
history and project resolution unchanged.

### Pack channels and choose delivery formats

In **Export → Choose sets and maps…**, choose **Image format** and **UV padding**.
PNG/TIFF retain 8/16-bit data; TGA is 8-bit. JPEG is lossy and offers a quality
slider. Shared JPEG keeps alpha outputs in PNG; shared TGA/JPEG keep physical
height in PNG16. Explicit incompatible per-map overrides show a recovery message
and disable Export. TIFF gray+alpha is unsupported; choose PNG or RGBA instead.

**Output template → ORM packing** provides occlusion, roughness and metallic in
RGB alongside base color, normal and height. **Customize…** starts with standard
maps. Choose a map, edit its file/display name and type, then choose the R/G/B/A
sources, inversion or constants. **Add map**, **Duplicate** and **Remove** manage
outputs; added maps start selected. Changing a map type initializes useful source
components. **Standard maps** restores defaults. Template changes reset per-set
map lists, while preserving per-set size/precision. File-name patterns can use
`{map}`, `{set}`, `{set_id}`, `{width}` and `{height}`; folders and unsafe names
are rejected. **Output files** previews the resolved names before publication.

**Save template…** writes portable JSON data to a fresh file, and **Load template…**
validates it before replacing the export draft. These templates contain output
configuration, not authored pixels. Advanced map options hold per-map filename
overrides and engine-role bindings; normal channel packing needs no raw JSON.
Renaming an existing bound map preserves its role. New packed outputs have no
engine binding until assigned to a compatible role.

**Dilate borders** fills uncovered UV texels up to **Width (px)**, and **Fill
outside UVs** extends the closest covered texel across all uncovered space. UV
geometry determines coverage, including intentionally transparent texels. Padding
preserves aligned channels and authored pixels; an empty coverage map requires
more export resolution or Disabled padding. Inspect small islands before using
large padding widths.

**PSD map layers** creates one 8/16-bit container per set with named map layers.
The UI chooses 16-bit initially to preserve height. All layers share precision;
remove height before choosing 8-bit. This is a flattened-map container, not an
editable copy of the material stack. The bound base-color layer is visible for
the merged preview, with other maps hidden. PSD requires Standard delivery;
Unity requires individual images. Custom bound normal outputs may invert G;
the manifest records their convention and Unity converts once on import.

CLI/SDK expose the same templates, codecs and padding through `asset.export`.
Use revision-guarded `asset.export.plan` to inspect a paged plan without GPU work
or files, then reuse its options and revision for export. Portable template
save/get methods and the complete contract are in [API.md](../API.md#templates-packing-formats-and-uv-padding).
Functional native/export/transport and independent codec/padding checks are
recorded in `outputs/artist-agent-delivery-20261116-01/progress.md`. Native OS
template file dialogs, Photoshop, licensed Unity and artist approval remain open;
the independent PSD reader does not establish Photoshop acceptance.

Native and unattended editors negotiate the same material storage capacity from
the GPU, capped at 1 GiB. Image/selection data for one texture set must fit that
actual capacity; a projected image uses 16 bytes per pixel internally, regardless
of its PNG bit depth. Two 4K images need over 512 MiB including metadata. Devices
with smaller limits remain usable, but reject oversized resource sets with an
explicit capacity error. Encoded image resources remain limited to 128 MiB each.
This is a resource limit, not a rule that quantizes colours or facets brushwork.

## Native workflow

Use [Blender Live Link](BlenderLiveLink.md) to see the selected asset's material on a Blender model while painting in Seamstress.

Import a UV-ready OBJ, glTF or GLB. Each used mesh material receives a texture
set with its own layer stack. Choose a texture set, open **Add Effect**, and add
a Fill, Paint, Image projection, Adjustment or Group. Configure the selected
instance in **Layer Properties**.

Fill values, channel selection, blend and opacity belong to their layer. Paint
brush controls create recorded strokes, and a completed gesture is one undo
entry. Erase removes that layer's contribution. Clone uses a UV source offset.
Projection controls retain their embedded images and editable transform. Select
**UV placement**, **Object planar** or **Triplanar** in the selected layer's
properties. Object placement uses model metres: set Position, Tile size and
Rotation, or **Fit placement to model**. **Repeat material** controls tiling.
Use per-channel **Import** or select already embedded aligned maps; keep the
layer's contributing channels enabled. New object placement starts at the model
centre with four tiles across its longest extent. Existing UV offset/scale,
radian rotation and repeat remain explicit texture controls.

Properties retain an unapplied draft. **Apply material placement** commits it as
one layer edit; **Reset draft** restores that instance's authored settings.
With **Show placement handles** enabled, drag the white centre to move in the
view plane, or an axis square to resize that tile direction. Right-drag orbits
the view. Apply updates the evaluated material; drawing properties, handles and
camera changes never author pixels. Turn placement handles off before painting
the layer's mask. Changing document/selection resets the bound draft. Image
import embeds the resource; Apply binds it to this material. If selection or draft
changes during import, select the imported image from its channel list instead.

Use canonical +Y normal maps. Object modes reorient each signed projector chart
onto the actual smooth surface normal before blending; a neutral map preserves
the smooth normal. Alpha coverage controls the contribution of every image,
including roughness, Height and normal direction at transparent edges.
Height depth is in metres after `(red − midlevel) × depth`;
the initial depth is 0.01 m and midlevel 0.5. Use scale 1/midlevel 0 for already
metre-valued float sources. Normal export convention changes still apply once.
Object modes require project v9; omitted/default UV mode keeps older eligibility.
Inspect UV overlap first: one atlas texel cannot represent two different projected
object positions. Use usable regions or separate sets; no automatic unwrap or
overlap repair is performed. Masks
can combine a named surface selection, an image and recorded mask strokes.

Adding embedded images can invalidate every texture-set preview. On a large
project the retained snapshot and its replacement can exceed the 2 GiB resident
budget. Save the editable project, then reopen the saved archive in a fresh
editor to verify current material at the 1K asset preview limit. Preserve the
authored texture-set resolutions. The SwordGirl image-import run hit this
limit after saving. The project reopened and exported in a fresh editor with
its original set resolutions. In-place preview responsiveness remains open.

Layer Properties shows **Finishing layer change…** while a mask setting is
pending. Wait for that status to clear before making the next layer edit.

Paint Layer Properties offers **Pressure controls size** and **Pressure controls
flow**, each with a minimum and response control. The default response is linear,
with minimum zero. Disable either pressure switch to keep that property constant.
These settings configure new strokes on the selected layer; previous marks retain
their recorded brush. **Reset dynamics** restores the legacy response and clears
direction/flow/position variation, including a retained polygon draft.
**Advanced brush** offers **Follow stroke direction**, **Flow variation** and
**Position variation**, with deterministic seeds. Native UV and mesh painting use
pressure when contact input supplies it; ordinary mouse pressure stays `1.0`.
Samples retain their own pressure through deferred surface picking. Agents can
also supply exact varying pressure samples directly through the stroke contract.

Window/device delivery remains a separate acceptance gate. The locked Windows
backend cannot distinguish pen from finger or a true zero from missing pressure,
and does not retain exact coalesced pressure history. This is not physical-tablet
or palm-rejection acceptance. Missing force initially uses `1`, then retains the
contact's last pressure. A stationary pressure change is recorded but the existing
evaluator emits no additional stamp for a zero-length segment. Keep a deliberate
drag for pressure-response proofs. Leaving the canvas/surface or changing target
cancels an unfinished gesture; physical input also cancels on window focus loss.
Lift and begin again on the intended layer. Explicit API-injected gestures keep
logical capture in a background editor, retaining the same target, revision,
geometry and foreground-UI restrictions. Floating windows and controls retain
their own input.

### Convert a texture to Paint

Select an Image projection layer using **UV placement**. Apply any placement
edits, then choose **Layer Properties → Convert to Paint**. The same layer becomes
Paint and keeps its mask, effects, channels, blend and stack position. Paint or
erase the original texture on that layer. Clone samples its content and the usual
blur and smudge tools can sample the converted texture under the existing rules.

The conversion fixes placement at the displayed authored dimensions. Preview,
export and later texture set sizes resample that grid. The project keeps the
embedded source and computes the fixed pixels as needed. Updating a shared image
does not replace the starting pixels on converted layers. Use **Cancel layer
change** while conversion is pending or **Undo** to restore the Projection after
it commits. Converted layers are saved in archive version 10. Object planar and
triplanar layers are outside this conversion workflow.

### Stabilize a deliberate stroke


In a selected Paint layer's Layer Properties, choose Lazy mouse and set its
trailing distance. UV distance is in the stroke's reference texels; mesh distance
is in captured logical pixels. Each layer remembers those distances separately.
The tether shows the filtered follower. Draw deliberately and allow the mark to
finish before changing target, saving or exporting. Stop leaves the trail;
Finish at cursor adds a straight tail and may cut a corner. Reset stabilization
turns it Off and restores both distances to 16 and Stop.

Opening a project starts stabilization Off with both trailing distances at 16
and Finish at Stop. Brush size units and reach still initialize from recorded
strokes as usual. Apply an enabled preset when you want to continue with Lazy
mouse; opening the project does not change its saved marks.

UV stabilization uses Legacy footprint. Mesh stabilization supports Legacy and
all three explicit planes in Object, Viewport and Texture units. Filled polygons
require Off, and explicit mesh footprints still require Legacy for UV drawing.
Lift, change the indicated option and begin again after unfinished work retires.
An invalid projected spacing or metric leaves the document unchanged; adjust
radius/spacing/view or select Object where appropriate. Cancel pending strokes
discards unfinished work while preserving completed marks.

Previous strokes retain their captured dabs. Navigating the view or changing
opacity later does not regenerate their anchors. Save an enabled preset to carry
both trailing distances and Finish to another target. Older packs select Off
without erasing the current target's distance memories. Physical-tablet fidelity,
artist approval and reference-machine performance require separate evidence.

Surface picking finishes on a cancellable background worker. **Layer Properties**
shows **Finishing strokes…** and **Cancel pending strokes** while input is queued.
Wait for the mark to finish before changing target or saving/exporting it. Cancel
discards unfinished input and preserves earlier committed strokes. The existing
saved/exported revision never includes pending input implicitly.

For mesh painting, the same properties show **Surface reach (3D brush)** with
Advanced closed. **Limit to connected surface** protects separate components.
**Limit surface angle** and its degrees control restrict which facing surfaces
receive the stamp; turning it off permits opposite-facing surfaces. **Depth /
radius** controls reach on both sides of the stamp plane, relative to the effective
brush radius. This does not test camera visibility. **Reset surface reach** restores
the protected defaults: connected component, normal dot greater than 0.1 and depth
0.25 times radius. Increase depth deliberately when painting across nearby folds.

Reach drafts are independent for each selected Paint layer and affect future
mesh strokes, including its mask. A gesture captures brush, reach, target and
revision at its start; a conflicting document/target change cancels it. Opening
or importing another document clears tool drafts even if it reuses layer IDs.
Saved strokes retain their reach through undo/redo and reopen. Default reach uses
the legacy surface path; changed reach uses the evaluator-v2 `surface_brush` path.

Paint **Layer Properties → Alignment** offers **Legacy tangent disc**,
**Tangent plane**, **Fixed at stroke start** and **Camera-facing plane**, with
Advanced closed. Legacy is the default. Explicit plane choices configure mesh
painting and its mask, with **Size units** beside Radius:

| Units | Choose for |
| --- | --- |
| Object metres | A physical radius that stays the same across output resolutions. |
| Viewport pixels | A radius in captured logical viewport pixels, scaled at the source depth. Oblique planes still foreshorten. |
| Texture texels | Local UV density at the gesture's reference resolution, retaining stretched/sheared elliptical footprints. |

Tangent orientation follows the emitted stamp normals, Fixed keeps the first
hit's plane for that gesture, and Camera-facing captures the current camera plane.
These are plane footprints; they do not test camera visibility or wrap a brush
geodesically around a surface.

The first Legacy-to-plane switch converts the current brush with the existing
mesh-extent estimate. First choosing Viewport or Texture starts at 16 in its own
unit. Each Paint layer remembers separate Legacy, Object, Viewport and Texture
radii while the session lasts. Switching alignment keeps the current unit and
radius; returning to another unit restores its value. **Reset footprint** selects
Legacy, radius 16 and default reach, and clears all remembered explicit sizes.
The numeric fields preserve precise valid values outside the
slider's convenient range. Viewing properties never applies a clamp or authors
a change. The legacy estimate is not local UV-density sizing.

Viewport uses the camera and logical canvas captured for that gesture, not the
later export size or destination-surface depth. Texture uses the captured set
reference resolution; later export resizing preserves that world footprint.
If Texture cannot resolve a valid metric on a degenerate UV or edge-on plane,
lift, choose Object units or another plane, and draw again. Rejected source
geometry does not add a history entry. Neither unit enables camera visibility
or perspective projection.

Explicit plane mode retains its draft in UV view or **Filled UV polygon**, and
blocks drawing/apply there. Choose **Legacy tangent disc** to continue. Polygon
points remain available for recovery; ordinary polygon alpha/dynamics restrictions
still apply. New footprint/radius edits cancel unfinished drawing before applying
the draft. Camera, canvas or DPI changes also cancel pending strokes. Lift and
start again; cancelled worker opacity stays reserved until retirement. Accepted
strokes keep their captured frame, camera and logical viewport through later
navigation, undo/redo, save/reopen and export.

### Reuse a brush

**Brush preset** lives in the selected Paint layer's properties with Advanced
closed. Enter an optional name/tag search, choose **Refresh presets**, choose a preset and
click **Apply preset**. This configures the next stroke's brush and surface
reach/alignment/size units on that layer. It keeps the current painting mode, mask target and view;
previous strokes retain their captured settings. Enter a name and choose
**Save brush preset** to save the current brush, reach and optional bitmap alpha
as a portable pack. A save does not paint or change the draft.

Each Paint layer has its own session draft. Drafts reset when a document is
replaced; saved strokes and portable packs persist separately. Applying a
previously missing alpha embeds its original bytes as one undoable edit. Undo
can therefore leave the selected draft's alpha unavailable. Choose **Clear alpha**
for a round brush, or reapply the preset to restore it before drawing. A rejected
or cancelled preparation leaves the draft and document unchanged. Finish/cancel
pending strokes or picking and wait for worker retirement, then retry. Changing
selection while a native apply is preparing discards that stale request.

Use the [portable pack guide](AssetLibrary.md#portable-brush-packs) to move a pack
to another workspace. The preset list reports discovery problems; correct those
before treating an empty search as proof that no preset exists. Presets are
data-only next-stroke recipes, rather than material stacks or procedural graphs.
Legacy packs retain their original texel meaning. With stabilization Off,
explicit plane packs use version 2; enabled Lazy mouse uses version 3. A pack
stores alignment intent without an old camera/frame.
Applying a Legacy round preset is also a normal way to return to an alpha-free
brush after using a bitmap alpha. **Clear alpha** appears for unavailable alpha
recovery; it is not an always-visible clearing action for a ready bitmap.

Adjustment changes the selected colour channels in the stack below it: Exposure
is measured in stops (−1 halves linear radiance), and Saturation 0 removes colour.
Its mask and layer opacity control the adjustment strength. Inside an isolated
group it preserves the children's coverage; it does not make empty regions
opaque. Data and normal channels are unaffected. Verify the changed colour after
evaluation completes, including in the exported maps.

For a sharp filled shape, select **Filled UV polygon** in the Paint layer's
properties, click 3–256 corners on the UV canvas, and choose **Apply polygon**.
Cancel discards the draft; changing the selection or document also discards it.
The current brush color, mode, channel and mask target are captured at the first
corner. Opacity and flow set uniform coverage, with no brush alpha or feather.
Use a simple, non-crossing shape; errors leave the draft available to cancel.

Filled polygons use uniform coverage. If brush dynamics were changed, choose
**Reset dynamics** and reapply the retained draft before using a filled polygon.

The native canvas offers UV-space channel output and a shared 3D mesh viewport.
Primary dragging paints the selected Paint layer. Secondary dragging orbits,
middle dragging pans, and the wheel zooms. Layer Properties contains color
picking, picked-part selection, brush configuration and mask controls.
Native creation, independent opacity edits, duplicate/reorder/remove, UV drawing,
surface drawing, undo/redo and save/reopen were exercised in the main application on 2026-11-14.
That fixture used a 64-pixel panel. Its maps matched an unattended export exactly.
The latest optimized-build run is under
`outputs/asset-native-20261114-10-release/`.

The CLI-authored washer also reopened in the native editor with both texture
sets and 88,632 triangles. Actual Add Effect and Paint controls added a new
surface-bound stroke, and the result saved as `native-continued.twproj` under
`outputs/laundromat-native-20261114-01/`. Its screenshot shows the selected layer,
brush properties and painted point with Advanced closed.

## Reusable asset discovery

Use the [live library discovery and selection workflow](AssetLibrary.md) before
choosing brushes or source maps. It scans supported manifests under `assets/`
on each query, including existing alpha packs, and returns searchable metadata,
working-file paths and previews. New packs appear without a skill edit or central
registration. Inspect a shortlist for visual fit and try a small proof before
applying it broadly. This is read-only authoring support; native Paint still uses
embedded images through its existing **Advanced brush** selector.

## Agent workflow

Run a hardware-GPU unattended session from a workspace directory.

```powershell
texture-workshop serve --headless --workspace D:\Assets\Washer --session session.json
texture-workshop agent --session D:\Assets\Washer\session.json call capabilities.get
texture-workshop agent --session D:\Assets\Washer\session.json call asset.import --params-file import.json
```

Every mutation and export carries `expected_revision`. Texture-set and layer
targets are explicit. Read the returned IDs and revision before preparing the
next edit. `capabilities.schema` accepts a `command` name and returns its input
schema. CLI and Python SDK commands use the same session dispatcher.

`render.status` distinguishes the accepted document revision and evaluated
material revision. `asset.export` returns a job receipt. Poll `job.status` until
completion before consuming its directory. `job.cancel` requests cancellation
before publication. `transaction.apply` groups up to 64 authored edits into one
validated history entry. Jobs and file operations execute separately.

Transaction members can name creation results with `as` and use
`{"$ref":"paint.selected_layer"}` in later members. `transaction.validate`
preflights the same candidate without edits, ID reservations or evaluation.
The CLI also supports correlated JSONL `agent ... stream` and bounded
client-side `agent ... wait --job <id> --timeout-ms <ms>`. See the
[API](../API.md#atomic-agent-batches-and-preflight) for exact examples and bounds.

Supply `session_id` and `request_id` to recover a repeated request's receipt.
Retry the same parameters. A reused ID with different parameters fails. Revision
conflicts require reading and reconciling the current document. The session retains
up to 512 receipts. Recovery of an evicted receipt requires state reconciliation.

`asset.capture` publishes matched lit/unlit, part-ID, UV, depth, normal and
roughness views. `observation.json` retains cameras, lighting, revision, mesh
identity, file names and encoding metadata. `asset.pick_view` resolves pixels
using that camera. `asset.sample` reads evaluated channels. `asset.diagnostics`
reports channel ranges and a sampled UV coverage/overlap estimate.

Sampling, diagnostics and rendered picks capture immutable accepted material
bindings and return the captured revision while the owner handles other work.
Compare response revision with the intended observation before correcting.
The bounded queue accepts two reads; a queue-full error means wait for existing
reads to finish. Receipts recover the same captured response on identical retry.

## Files and channel conventions

Asset projects use portable `.twproj` archives with embedded images and mesh
resources. Legacy tile projects retain JSON saving. Windows project ownership
uses an exclusive lock handle. A second session can open read-only. Replacement
saves require the owning session and detect external file changes.
Reopening the same owned path retains the ownership handle and refreshes its save
baseline from the exact bytes decoded successfully. Failed loading preserves the
existing document and ownership state.

Source polygons or captured paint protection require manifest version 6. Otherwise,
version-2 paint/mask strokes or tracked image sources save version 5, and legacy
content saves version 4. All three versions load; opening does not upgrade the
original file. Old version-1 strokes retain their replay. Older readers reject
unsupported archive versions.

- UV coordinates have a lower-left origin. Image rows have a top-left origin.
- Geometry and height values use metres.
- Base color and emission resources use sRGB encoding, with linear-light blending.
- Roughness, metallic, height, occlusion and opacity are data channels.
- Authored normals are signed tangent directions. Evaluated/exported normal maps
  encode canonical +Y as RGB in the 0–1 range.
- Surface strokes retain mesh identity, triangle, barycentric coordinates and a
  world-space radius. UV strokes retain their reference texel resolution.

Exports contain standard PNG maps, a normalized 16-bit height map with physical
range metadata, OBJ/MTL geometry and `texture-workshop.json`. The URP packing
places metallic in red and `1 − roughness` in alpha. The optional Unity editor
importer is `integrations/unity/Editor/TextureWorkshopImporter.cs`. In Unity, use
**Assets → Seamstress → Import URP Materials** to create materials and a prefab
from the manifest. Preflight validates resources and
bindings. A late failure restores texture metadata and removes the invocation's
new output. Ten filesystem-backed contract tests and compilation against Unity
6.3 APIs passed. Actual editor validation is pending a valid Unity license.

## Single pentagonal carpet benchmark

The user clarified that the reference is one pentagonal carpet. The current
[single-surface workflow](../examples/painterly_carpet/README.md#single-pentagonal-carpet)
therefore uses one connected mesh, one UV island and one texture set. Both pigment
regions, the star and all edging are layers on the same surface. The gold field
is a masked group rather than separate geometry.

The exact project is `outputs/pentagon-carpet-20261114-01/pentagon-carpet.twproj`:
16 layers, 71 paint strokes, five boundary edges and nine 2048-square maps.
Its byte-identical native inspection copy passed layer opacity editing, SDK
undo and save/reopen. The [workflow review](PentagonCarpet-workflow-review.md)
links the project, native screenshot, structure checks and missing-feature report.

## Superseded two-surface reference exercise

The [two-surface workflow](../examples/painterly_carpet/README.md#superseded-two-surface-reference-exercise)
uses two shallow cloth meshes with independent texture sets. Original generated
painted fields supply editable image-projection inputs. Native layers author
the double border, irregular diamonds, sixteen filled polygon star facets,
color adjustments, glaze, hem and wear. The input bitmaps' individual bristles
remain raster data; the ornament and corrections remain independent paint data.

The inspected 2026-11-14 result is
`outputs/painterly-rugs-20261114-09/`: 15 enabled layers, 52 native strokes
including 16 polygons, two 1024-square authoring sets and eighteen 2048-square
export maps. Independent verification checked all embedded blob hashes and map
dimensions. The native editor reopened the portable project with no external
mesh/image files, edited layer opacity, restored it through SDK undo and
saved/reopened the continuation in `outputs/painterly-rugs-native-20261114-01/`.

The oblique and top views in `outputs/painterly-rugs-render-20261114-03/` use only
exported maps for rug color. Visual review found a convincing reference-inspired
painted rug: coherent color areas, recognizable star and worn edging. The source
reference has finer, softer scumbling and more irregular ornament. This is a
resemblance assessment, not an exact-match or artist-approval claim.

## Initial brush-only material study

The [flat carpet example](../examples/painterly_carpet/README.md#original-all-native-paint-study) exercises
agent-authored painterly color on a UV plane: muted russet and ochre grounds,
masked overlapping rug areas, broken ornament, diagonal color planes and dry
bristle coverage. Every color and motif is retained in editable fill/paint layers.
The grayscale input stamp supplies brush coverage only. Command records, matched
unlit observations, a portable project and exported maps make the result inspectable.

The accompanying native inspection helper reopens the project with an isolated
profile, selects its UV view and a layer, edits layer opacity through the native
control, restores the edit through SDK undo, and saves/reopens the continuation.
Visual similarity to the supplied painterly reference requires separate artistic
review. The example's README records current brush and material-study limits.

The 2026-11-14 inspected run under
`outputs/painterly-carpet-texturing-20261114-04/` retains 17 layers and 118 paint
strokes. Its nine maps exported at 2048 square, and independent verification
checked embedded checksums and matched camera/settings for six observation
passes. The final project passed native reopen, an opacity control edit, SDK
undo and save/reopen in `outputs/painterly-carpet-native-20261114-02/`.
Directional bristle coverage and worn ornament are visible; the current stroke
distribution and smooth circular boundary still fall short of the reference's
painted surface quality. These checks do not establish artist approval.

## Reference-scene exercise

The scripts in `examples/laundromat/` model UV-ready props, author materials
through the structured CLI, save editable archives, and render exported OBJ/PNG
assets in Blender. A generated concrete bitmap is retained with its prompt under
`examples/laundromat/resources/` and embedded in the room's projection layer.
Washer materials include independent enamel, metal, rubber, glass and wear layers.

The current inspected render and packed Blender scene are in
`outputs/laundromat-render-20261114-06/`. Editable washer and room projects are
in `outputs/laundromat-revision-20261114-01/`, alongside a 4K washer export and
2K room export. `revise_asset.py` resolved pixels from an observation through
surface picking, applied an editable enamel touch-up, compared channel samples,
and saved the revised project. Both washer texture sets exported at 4K in about
409 seconds using the debug build on the RTX 5080 machine used for this run.
The optimized repetition completed in 327.42 seconds under
`outputs/laundromat-revision-20261114-release-02/`. Fifteen exported maps were
byte-identical across builds. Three differed at 12 channel values in total, by
at most one 8-bit step. The sampled before/after correction values matched.

Blender 5.2.2 Cycles/OptiX rendered the exported geometry and maps at 1920×995
with 128 samples. The scene uses modeled approximations of the reference props.
This exercise establishes the command-to-Blender workflow. Artist approval and
the specified chest/performance acceptance remain open.

## Current bounds and open gates

[Interaction performance](AssetPerformance.md) defines numeric release gates and
the migration from synchronous tile readback to resident GPU materials. The
23-second 1K carpet toggle baseline fails acceptance. Current optimizations and
regressions do not establish the wider performance gates or hardware compatibility.

Asset dimensions support 1–8192 per axis and at most 40 million texels; a full
8192-square set exceeds that cap. Interactive previews remain capped at 1024.
Canonical/display GPU snapshots share a 2 GiB ledger; compiled input buffers use
a separate 128 MiB cache. A separate 1 GiB LRU includes raw paint-layer tiles and
composition scratch, allowing visibility recomposition to reuse paint output.
Masks/groups/opacity still compose normally; Normal/Height bypass this cache.
Changing a paint operation conservatively invalidates all its cached tiles.
Clean resident channels share immutable prior data; localized dirty channels use
fresh GPU storage. Warm composition can batch bounded tiles. Cold work and
Normal/Height retain conservative paths; these mechanisms do not establish all
interaction gates.
Explicit readback uses at most two 8 MiB batches.
These ledgers do not measure total process/adapter memory or close the performance
gates. Full-resolution export retains eight
floating-point RGBA maps for one texture set at a time, with additional encoding
buffers. These are allocation rules. Hardware performance targets remain open.

Native GPU callbacks defer when shared GPU scopes are occupied. They retain the
accepted image and retry a later frame. Dated startup/interaction measurements,
including the failing resident/cache checkpoint, are in
[AssetPerformance.md](AssetPerformance.md). Display readiness reports completion
of native preparation separately from material evaluation. Startup fixes require
fresh release-native verification. Target frame rate and stroke latency remain
unmeasured.

Surface footprints use a tangent disc with configurable component, normal-angle
and depth restrictions. They do not provide geodesic wrap or camera occlusion.
Broader folded/near-touching artwork, exact overlapping UV diagnosis and seam-aware
height derivatives need further acceptance work. Device-loss recovery,
dirty-tile reuse, Unity validation and the later-release
toolset remain open in the release checklist.
