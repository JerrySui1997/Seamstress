# Mesh-bound texturing

For a live Blender view, select the UV mesh in Blender's 3D View and choose **Seamstress → Edit Mesh in Seamstress**, or click **Link to Blender** in the open Seamstress project. In Blender use Material Preview. For custom shaders, bind the intended Image Texture node to its texture set and channel. Save after the panel reports **full**. See `docs/BlenderLiveLink.md`.

Repository sources: `docs/AssetTexturing.md`, `API.md` (Asset texturing extension),
`src/app/asset_ui.rs`, `src/asset/model.rs`. Read current sources for changed
controls. `docs/AgentTexturing-progress.md` tracks available versus open features.

## Study the form before painting

Use **3D asset → Polygroups** for the initial mesh review. Save named selections
for the details you intend to texture, then inspect them from the front and
around the turn. Gray shows gaps and magenta shows shared faces. Resolve any
unintended overlaps. Use **Rename → Save** in the legend for readable labels.
The same selections can serve as layer masks after the review.

For text advice in the asset workspace, open **Ask Codex** and paste a local
Codex chat link copied with **Ctrl+Alt+L**. Select the layer in the stack and
click a named group in **Polygroups** to focus or clear it. Check the targets
above the composer before sending. The layer's named polygroup mask is the
default when no group is focused. Apply any suggested edits in the editor.

Use **Split** beside a group when a bevel, rim or fold deserves a separate
mask. Draw a boundary-to-boundary curve or closed loop, or use **Pick edges**
to mark a connected edge path. Name the new group and apply, then orbit to
check the snapped border. Existing masks follow the larger side. Undo
restores both memberships in one step.

1. Start with a neutral view of the actual mesh. On an existing project use a
   working copy or temporarily hide the colour and relief layers that obscure
   the sculpt. Preserve authored UVs and keep enough surrounding geometry
   visible to see where pieces overlap. Inspect the silhouette at normal viewing
   distance, then zoom into the features that must register precisely.
2. Orbit each focal feature from its clearest view to a three-quarter or grazing
   angle. Reverse the light at the same camera to distinguish a cast shadow from
   a crease. Follow the feature to both ends and around the turn. For lips, find
   both corners, the mouth opening, the upper lip peaks and the lower lip roll.
   For armour, follow the top face, bevel, sidewall, underside and the next plate
   at an overlap. For cloth, trace a fold from its origin along the crest and
   into the trough. Identify which edges are sharp, soft or hidden.
3. Choose the guide according to what defines the boundary. For a built rim,
   crease or overlapping plate, inspect the source polygon edges over the
   neutral surface. Find the faces on each side and follow their shared edge
   through bends, UV splits and the return side. With retained quads, use
   **Mask → Select screen region → Polygon loop**, check direction A/B, and apply
   a named selection to a temporary Fill. Inspect both ends. At a pole, triangle
   or branch, inspect the adjacent faces before extending the selection.
   Where only triangles exist, work from connected surface faces and their
   change of plane. Sparse screen picks joined by straight UV segments can cut
   across a curved rim even when every pick hits the correct part.
4. For a soft anatomical transition, use the opening, silhouette and sculpted
   roll as anchors. Keep an uncertain colour transition on its own adjustable
   layer. A topology ring can support placement but cannot determine the exact
   cosmetic lip border. In automation, use matched
   neutral lit, normal, depth, part-ID and UV views from `asset.capture` and
   `asset.pick_view` at the same camera and size. Pick on both sides of a suspected
   boundary and at endpoints and turns. Inspect the hit material, part, position,
   normal and authored UV. A change of part identifies a piece boundary. A smooth
   change of normal within a part can explain a roll, but the extent of a soft
   colour transition still needs artistic judgment. Check for seams, mirrored or
   shared UVs, and occluders before carrying a stroke across them. Use mesh maps
   below when curvature or AO can resolve a remaining question.
5. Fill each candidate surface with a different flat colour. Check the contact
   between adjacent fills against the neutral geometry in a view that was never
   used to place the guides. Sample just inside and outside the boundary at a
   bend, an end and an overlap. Check the actual evaluated colour as well as
   the picked face, especially on UV seams and narrow strips. A valid hit only
   confirms where the point landed. Toggle the fill and check ends for
   gaps, borders for spill and hidden sides for carry-through. If it fails, pick
   again from the angle that exposed the error. If the sculpt leaves the border
   ambiguous, choose a soft transition deliberately and record that choice.
   Once the test fits, hide or remove it and use the verified bounds for the
   beauty paint. Keep a matched close-up or named study layer for focal features
   so later refinements can be checked at the same angle.

## Material preview and channel inspection

The **PBR material** view previews the complete material with lighting and its
roughness, metallic and normal response. **Show channel** inspects the selected
channel without lighting; changing channels while inspecting updates that flat
view. Return to **PBR material** to judge the complete surface. Hand-painted or
unlit authoring describes how colour is made, not the material renderer. Keep
PBR for material review unless a flat channel inspection is explicitly needed.
These viewing choices do not edit textures, history or exported maps. The
source-image Material preview uses the same distinction: **PBR material** versus
**Base colour channel**.

## Convert a UV texture to Paint

Select a UV Image projection in the stack, apply any placement edits, then use
**Layer Properties → Convert to Paint**. The same layer keeps its channels, mask,
effects and mixing. Paint, erase or clone directly on its texture. Placement is
fixed at the displayed authored dimensions. **Cancel layer change** stops pending
conversion. **Undo** restores the Projection after conversion commits. Save and
reopen converted Paint in archive v10. Updating a shared source won't alter the
converted layer's fixed starting pixels.

## Temporary protection and polygon loops

Selected Paint Layer Properties provides **Quick mask**: choose a named selection
and/or embedded image, enable it, and optionally invert. Image red is linear
coverage; white permits painting and black protects. **Clear quick mask** leaves
earlier strokes and the permanent layer mask unchanged. These are selection/image
masks, without a separate temporary-mask brush canvas.

**Geometry exclusion** independently protects parts/a named selection from future
marks. Exclusions win over inversion. **Hide excluded geometry** changes display,
picking and screen selection while exports keep the complete mesh. Hide up to
4096 parts/4096 faces; hide parts for larger selections. **Restore geometry**
preserves the quick mask. Finish/cancel pending input before changing protection.
Accepted strokes retain snapshots after draft/source-selection changes or reopen.
Source polygons and recorded protection save archive v6; older readers reject it.

Under **Mask → Select screen region**, choose **Polygon loop**, click inside a
quad, choose direction A/B and Apply to mask. New polygon OBJ imports retain
bounded source-face topology; triangle-only/legacy projects use Rectangle/Lasso.
Loops cross UV splits within a source part, stop at boundaries/non-quads and
reject ambiguous/non-manifold edges atomically. Camera/visibility or revision
changes invalidate uncommitted captures. The live guide/current status owns
functional/native evidence and remaining capacity, hardware and artist gates.

## Prepare current-mesh geometry maps

Use **Add Effect → Mesh maps → Layer Properties**. Choose roles and size, then
**Generate maps**; defaults are1K/all roles/32 AO samples. AO distance is a
percentage of the whole mesh diagonal. A saved region limits raster output;
other parts can still occlude it. Cancel stays in these properties, and generation
publishes atomically with one Undo. This is a data-provider layer; it adds no
beauty/PBR colour by itself.

Roles are AO (1=open), signed curvature (flat0, convex+, cavity−), object-space
unit normal and normalized object position. Select a stored role and **Inspect
map** for coverage, ranges and a small diagnostic thumbnail, including on disabled
providers. Vertex curvature interpolates across faces, so broad bevel-adjacent
panels can stay positive. Inspect the range before choosing the convex mask's
onset and sensitivity. Use AO or position when they isolate the intended area.
**Import map** declares normalized image data, direct signed/object
values or canonical `.twmap` data. Normal RGB uses signed XYZ without a normal-Y
flip; normalized curvature has neutral0.5 and an explicit scale. Keep data out of
sRGB processing. Read exact encodings/limits in `API.md` and the live schemas.

Choose usable UVs: ambiguous overlap rejects before publication; select a usable
set/region rather than silently sharing the wrong position/normal pixels. There
is no automatic unwrap/repair. A valid1K map can guide2K output. Last effectively
enabled role-bearing provider wins; stale/wrong bindings error with no fallback.
Map generation/import are bounded and cancellable; reduce roles/resolution/AO
samples after an admission error. If generation times out, wait for retirement
and check the stored bindings. When nothing committed, reduce the AO sample
count and generate again at the same size. Reusable consumer presets omit map providers/
blobs and resolve semantic roles on the destination; a standalone Mesh maps
material preset is unsupported. These stored representations require archivev9.

## Mix channels and reuse stacks

Use selected **Layer Properties → Per-channel mixing**: choose a channel, enable
its override and adjust opacity/blend. Opacity multiplies layer opacity. Normal
offers Reoriented/Whiteout/Linear/Replace; Height Minimum/Maximum retain signed
metres. Reset restores inheritance; edits are undoable and viewing authors nothing.

Under **Reusable material and mask**, choose Material stack or Mask stack, name
it and Save selected stack. Material saves that subtree; mask saves its complete
mask/effects. Find/select, then Add material stack or Replace selected mask.
Apply is one undo step with fresh IDs and embedded used images. **Cancel layer
change** stops a pending apply; wait for worker retirement before retrying. Use
Undo if it already committed. Copy whole
data-only packs. Fill/image stacks work across meshes; recorded painting and
selections retain source-mesh/captured-set bindings. Inspect a changed checksum
or mismatched target rather than forcing it. Packs are limited to 128 MiB encoded
and shared preparation memory. Per-channel/extended mixing requires v8. Check
the current evidence table for native/runtime/artist gates.

## Adjust owned mask/content effects

In a host advertising `asset.effect.*`, use **Add Effect → Content filters / Mask
filters**, then the selected layer's **Content effects / Mask effects** properties.
Levels, Curves and Brightness / contrast work on scalar/linear colour values;
content Hue / saturation affects base colour/emission. Heights remain signed
metres; filters reject normal vectors. Content also offers Blur, Sharpen and Warp
on Fill/Paint/Projection layers; Group/Adjustment spatial content is pending.
Drag curve handles or edit points,
then **Apply effect**. Reset draft and target changes recover unapplied values.
Enable, strength, reorder, duplicate, remove and Undo affect that owned instance.

Mask **Combine mask source** reads a current saved selection or embedded image's
red channel. Choose the combination/difference mode and optional source inversion.
Order matters; Strength mixes with the prior value. It does not use transient
quick masks. Shared image replacement includes these sources. Mask Blur/Grow/
Shrink use ordered rectangular average/maximum/minimum filters; radii display
reference texels and scale with resolution. For content Warp choose procedural
noise (repeats/variation) or a red/green U/V displacement image; .5 is neutral.
Content Blur preserves colour coverage, and Sharpen retains alpha. Reduce radii/active effects if the
evaluated halo (maximum 256 texels per axis) or GPU budget is exceeded.

For restrained mesh-aware material variation, add a Fill using appropriate
channel mixing, then **Mask filters → Cavity dirt / Convex edges / Facing
direction / Position**. Add **Mesh maps** in that texture set and Generate or
Import the required roles shown in the mask's Layer Properties. Default cavity
dirt needs only AO; enabling curvature, facing or position terms requires those
maps. Adjust threshold/falloff or direction/range and **Apply effect**. Recover
missing/stale inputs by refreshing the map provider, not by replacing the mesh or
silently choosing an older map. Breakup starts at 0 and only reduces structural
coverage; use it sparingly. Preserve deliberate continuous materials and the
asset's palette. Use default 1K maps with up to 2K output; active typed inputs have
a 128 MiB budget. Consumer presets keep settings and resolve destination maps;
they do not embed source-mesh map layers or bake on apply. These masks require v9.

These stacks require archive v7; empty stacks retain older format eligibility.
Consult the current execution table for native acceptance and extension gates.

## Build an editable material

For camera stencils or perspective image painting, select Paint -> Layer Properties
-> **Stencil and projection**, import/choose a stencil and/or per-channel projected
images, enable it and paint in 3D. Adjust shift, size, mirror, rotation, repeat and
front-facing restriction there. The small overlay is view-only; each stroke keeps
the original images and captured mesh/camera/placement. Stencil luminance is linear
coverage with alpha; projected height has mm scale/midpoint controls, normals use
canonical +Y target tangents. Brush pressure, alpha, reach and masks still apply.
This supplies perspective coordinates, without a separate camera visibility bake.
Use Off/Clear to recover from a missing resource or return to UV/polygon painting.
Preset changes preserve the independent draft; reopening resets the next-stroke
draft while saved strokes keep their capture. See the live feature guide for limits.

Discover and visually select reusable inputs through `docs/AssetLibrary.md` before
authoring. Import only the selected working files into the current project; the
guide covers brush-alpha binding without replacing the user's document.

For all styles, plan coherent material regions and large forms first. A material
set or mesh part is an editing target, not a painting style. Preserve continuous
pigment, soft transitions and connected stroke flow where the reference needs
them. Per-triangle colouring, stepped normal-based colour masks and mesh-centred
patch scattering require an explicitly requested faceted treatment. Review a
face/material proof before extending a technique across an asset. In realistic
PBR work, keep illumination/reflection separate from base colour and author
roughness, metallic, normal and height deliberately.

1. Import a **UV-ready OBJ, glTF or GLB**, or open an existing asset `.twproj`.
   Automatic UV creation is not part of this workflow. Each used mesh material
   receives a texture set with an independent stack. Inspect assignments and
   choose the intended set before adding anything.
2. **Add Effect -> Fill** establishes base colour and material response. In
   **Layer Properties**, enable only the channels it should affect and set their
   values. Channels are base colour, roughness, metallic, normal, height,
   occlusion, emission and opacity. The stack evaluates bottom to top.
3. **Image projection** embeds supplied artwork/maps. In selected Layer Properties,
   choose UV placement, Object planar or Triplanar. Object Position/Tile size use
   model metres; Fit placement to model starts at its centre. Import/select aligned
   channel maps, enable contributing channels and choose Repeat material. Drag the
   white centre or axis squares to move/resize the placement draft; right-drag
   orbits. Apply material placement commits one layer edit; Reset draft restores
   authored settings. Image import embeds a resource, then Apply binds it. UV
   offset/scale/radian rotation remain texture controls. Object modes use canonical
   +Y normal maps and explicit Height depth/midlevel; default 0.01 m/0.5. Input
   alpha controls coverage in all projected channels, including Normal and Height. Inspect
   UV overlap first: shared texels cannot store different object-space results.
   New modes require v9; default UV retains prior behavior/eligibility. This places
   supplied material inputs; it does not infer a complete material from a photograph.
   If embedding maps in a large project exceeds the 2 GiB resident preview budget,
   save and reopen in a fresh editor at the 1K asset preview limit. Keep authored
   set resolutions and recheck the current material after the reopen.
4. For part-restricted wear, create the named selection first as described below.
   Add **Paint** for separate motifs, wear or corrections. Set brush channels,
   colour/values, radius, hardness, flow and opacity. Paint in UV or on the mesh;
   one completed gesture is one undo entry. **Erase** removes this layer's
   contribution. **Clone** samples this layer's pre-stroke content at a UV offset,
   not an arbitrary merged-stack heal source. Advanced brush exposes spacing,
   angle, seeded variation and an embedded alpha.
5. **Adjustment** changes the enabled colour channels below it. Exposure uses
   stops (−1 halves linear radiance); Saturation 0 removes colour. Its mask and
   opacity restrict the correction, and it preserves coverage inside groups.
   Data and normal channels remain unchanged. Wait for evaluation and inspect
   the visible/exported result rather than assuming saved parameters took effect.
   **Group** isolates child output;
   use each child's parent selector to attach it. Layer opacity, blend, enable,
   reorder, duplicate and remove remain independent of the original input.

## Choose a mesh brush plane

In the selected Paint layer's **Layer Properties → Alignment**, keep **Legacy
tangent disc** for the existing reference-texel workflow. Explicit **Tangent
plane**, **Fixed at stroke start** and **Camera-facing plane** offer **Size units**:
Object metres for physical size, Viewport pixels for captured source-depth scale,
and Texture texels for local UV density at the gesture's reference resolution.
Viewport pixels are logical input pixels; oblique planes still foreshorten.
Texture retains UV stretch/shear as an ellipse and does not mirror the alpha.
Tangent follows stamp normals; Fixed retains the first hit's plane; Camera-facing
captures the camera plane. These are planar footprints, not perspective projection,
camera visibility or geodesic wrap. Reach still limits components, angle and depth.

First switching from Legacy converts its current size using the existing mesh
extent estimate. Viewport/Texture each start at 16 on first use. Each layer
remembers Legacy/Object/Viewport/Texture radii while the session lasts; changing
alignment retains the current unit and size. **Reset footprint** selects Legacy,
16 texels and default reach, clearing all explicit size memories. Numeric fields
preserve precise valid values without inspector clamping. The legacy estimate
is not local UV density. Viewport/Texture radii must be 0.01–8192; Object supports
valid smaller positive values. If Texture rejects an edge-on or invalid UV metric,
lift, choose Object or another plane, and draw again. Rejected source geometry
adds no history. Export resizing does not replace captured size context.

Explicit mode retains its draft but blocks UV/polygon drawing/apply. Choose
**Legacy tangent disc** to recover; retained polygon points remain available.
Normal alpha/dynamics restrictions still apply. Draft edits or camera/canvas/DPI
changes cancel unfinished work; lift and restart after worker retirement.
Completed strokes retain their own frame/view through navigation and reopen.

## Stabilize a deliberate stroke

Select a Paint layer, then choose **Lazy mouse** in **Layer Properties**.
Adjust the trailing distance for the current view: reference texels in UV,
logical pixels on the mesh. Distances are remembered independently per layer.
**Stop** leaves a filtered trail; **Finish at cursor** adds a straight tail.
Watch the tether, then wait for completion or **Cancel pending strokes** before
changing target, saving or exporting. Reset stabilization restores Off/16/16/Stop.

UV drawing requires Legacy footprint; polygons require Off. For invalid projected
spacing, lift, adjust radius/spacing/view and restart after retirement. Saved dabs
stay unchanged through navigation and reopen. Reopening starts Off; apply an
enabled preset to continue with Lazy mouse. Use `docs/AssetTexturing.md` for the
complete workflow, recovery steps and supported mesh footprints.

## Save and reuse a brush

Select a Paint layer and use **Brush preset** in **Layer Properties**, with
Advanced closed. Enter an optional search, click **Refresh presets**, choose a
preset and **Apply preset**. It configures the next stroke's brush and surface
reach/alignment/size units on that layer, preserving the current painting mode,
mask target and view. Previous
strokes retain their own settings. Enter a name and **Save brush preset...** to
save the current settings and optional original bitmap alpha as a portable pack.

Drafts belong to each Paint target in the current session and reset on document
replacement; recorded strokes and saved packs persist separately. Applying a
missing alpha creates one undoable resource import. If undo removes it, the
unavailable draft blocks drawing: choose **Clear alpha** or reapply the preset.
Finish/cancel pending drawing or picking and wait for worker retirement before
applying. A selection change during native preparation discards the stale apply.
Use `docs/AssetLibrary.md` for copying whole packs between workspaces and for
discovery/storage limits. Material stacks and procedural graphs are separate
roadmap features.

Legacy packs keep version 1 and their texel meaning. Explicit mesh packs use
version 2 while stabilization is Off; enabled Lazy mouse uses version 3
with both trailing distances and Finish. These store intent without a captured
frame, camera or target. Applying old packs selects Off and preserves transient
distance/Finish memories; Reset stabilization restores Off/16/16/Stop.
To remove a ready bitmap for a polygon, apply a saved alpha-free Legacy round
preset through the normal chooser. **Clear alpha** is the unavailable-alpha
recovery action; do not wait for it while the current alpha is ready.

## Restrict the edit to a part or region

For a screen area on the selected layer, use **Layer Properties → Mask → Select
screen region → Draw area in 3D view**. Rectangle/Lasso drafts do not paint.
Apply to mask creates/binds a named whole-face selection in one Undo, preserving
other mask inputs. Visible faces only respects other-material occluders; disabling
it selects through. Respect opacity can be disabled for geometry-only selection.
Cancel area discards the draft; camera/viewport/revision/target changes reset it.
UV painting stays blocked while the tool is armed. Zoom closer for tiny faces or
enlarge an empty region. Cancel preparing selection stops unpublished Apply work;
wait for retirement before another edit. Exact authored opacity can exceed the
preparation budget on large assets; turn Respect opacity off for geometry-only
selection. Area boundaries select whole faces. See the live guide for limits.

Before adding the Wear Paint layer, select a non-Paint layer such as Fill or
Projection and turn **Paint selected layer mask** off. Click the intended mesh
part and choose **Create selection from [part]**. Then add/select the Wear Paint
layer and bind that named selection in its **Mask** dropdown before drawing.
A primary click on an active Paint layer can record a surface dot as well as pick
the part; do the selection step first to avoid an unmasked mark. Creating a
selection does not bind it automatically. For an existing Paint layer, switch
to a non-Paint layer to pick/create, then return and bind. Automation can pick
without painting through `asset.pick_view`/`asset.pick`, then create/bind the
selection. It can also name face, material and UV-island selections. Mesh identity
binds selections and surface strokes.

A mask combines selection, embedded image and recorded strokes, then optional
inversion. **Paint selected layer mask** switches stroke targeting to coverage;
turn it off before painting material channels again. Native Fill/Group properties
have mask bindings/targeting but currently lack the full Paint brush/polygon
configuration. For those detailed mask edits use supported guarded commands when
authorized, or explain the native limitation; do not invent a missing control.

For a sharp motif, select **Filled UV polygon** on a Paint layer, click 3–256
corners in UV view and **Apply polygon**. Use a simple non-crossing shape. Coverage
is uniform brush opacity × flow, with hard edges and no alpha/feather. Invalid
geometry leaves the draft available to cancel. Changing layer/set or authored
revision discards the draft. Set colour/mode/channel/mask target before the first
corner; those values are captured then. Saved vertices have no native point editor
currently. Undo/removal and a replacement stroke are available alternatives.

## Inspect and export

When the live host supports resource updates, select a layer and open **Layer
Properties → Image resources → Inspect layer images**. Choose an image and
**Where is this used?** before changing project-wide bindings. **Choose an embedded
replacement** and **Replace all recorded uses** changes saved image bindings as
one Undo. Track a matching workspace file or imported library source, then
**Check sources** and review changes before **Update all recorded uses**. A file
changed since checking must be checked again. Missing sources preserve embedded
replay; **Stop tracking** removes only metadata. **Cancel image action** cancels
in-flight preparation. Next-stroke brush/projector drafts remain separate; choose
their new image explicitly. Do not replace immutable sampling captures or claim
native acceptance from a protocol check.

Use **Export → Choose sets and maps…** for delivery configuration. Choose the
format and UV padding, then Standard maps, **ORM packing** or **Customize…**.
The map editor offers named outputs, component sources, inversion and constants;
Add/Duplicate selects the new output. File names can use `{map}`, `{set}`,
`{set_id}`, `{width}`, `{height}`; inspect **Output files** before exporting.
Save/Load template uses portable JSON data, with no pixel processing outside Rust.
Changing templates resets per-set map choices; size/precision overrides remain.
Engine-role bindings and per-output filename overrides live in Advanced map
options. Renamed standard maps retain bindings; newly packed maps start unbound.

PNG/TIFF preserve 8/16-bit data, TGA is 8-bit, and JPEG is lossy gray/RGB. Shared
JPEG keeps alpha outputs in PNG; shared TGA/JPEG keep height in PNG16. Explicit
incompatible settings disable Export with an explanation; use PNG for gray+alpha
or RGBA for TIFF. **Dilate borders** copies nearest covered UV texels up to the
chosen width; **Fill outside UVs** fills all uncovered space. Coverage comes from
geometry, including transparent texels. Padding affects exports only. Tiny UV
islands with no covered texels require higher resolution or Disabled padding.

**PSD map layers** is one named-layer map container per set, not the authored
material stack. It needs Standard delivery and one shared precision; use 16-bit
when including height. Base color is the visible merged preview; other maps
start hidden. Export individual images for Unity, whose importer follows actual
bound file names and converts a declared -Y normal only once. HDR/EXR remain open.

The **asset mesh viewport** uses secondary drag to orbit, middle drag to pan and
wheel to zoom; primary drag paints when the selected layer/tool permits. Switch
to UV/channel output to inspect placement and scalar maps. These controls differ
from the legacy tile preview; consult that workflow for its navigation.

During a layer change the 3D viewer retains its last accepted image until the
replacement is ready. A visible image can therefore still be the previous
revision while **Evaluating material** is shown. Wait for evaluation and native
display readiness before judging a correction or capturing evidence. Current
performance gates and measured limitations are in `docs/AssetPerformance.md`;
do not assume a 1K project already meets the interaction targets.

The native mesh view can briefly show **Preparing surface picking** for
transparent material while it resolves exact opacity. Wait for preparation and
current display readiness before judging a pick or recording evidence. UV/channel
presentation and color sampling also reject results after revision/selection
changes. Agent sample/pick/diagnostic responses retain their captured revision;
an older completed read is not confirmation of the current material.
Visibility edits can reuse resident paint-layer output; this is not a pass of
the published latency or total-memory gates. New paint operations still use
conservative cache invalidation. Keep waiting for the current prepared revision.

For pressure-sensitive brush settings, use the selected Paint layer's primary
**Pressure controls size/flow**, minimum and response controls. **Reset dynamics**
restores linear coupled defaults and clears variation, also recovering a retained
filled-polygon draft. Advanced brush adds direction following and seeded flow /
position variation. These settings affect new marks; recorded strokes retain
their own brush. Native UV/mesh input uses supplied contact pressure and keeps it
paired with each point through delayed picking; a mouse uses pressure `1`. For exact
pressure proofs, use the agent stroke contract or native contact injection.
Physical-tablet delivery, palm rejection and exact OS pressure history remain
unverified. The locked Windows backend conflates true zero with missing force;
missing force starts at `1` then retains the last value for that contact. Stationary
pressure changes are recorded but do not add a stamp on a zero-length segment.
Lift/restart after a cancelled stroke or target/geometry change; physical input
also cancels on window focus loss. Agent-injected native gestures use logical
capture in the background, preserving the same UI and document guards.
For delayed surface picking, wait for **Finishing strokes…** to clear before
switching target or saving/exporting the new mark. **Cancel pending strokes** in
the selected Paint properties discards unfinished input, preserving earlier
committed strokes. A save/export contains only the accepted revision.

In the same Paint properties, **Surface reach (3D brush)** works with Advanced
closed. Use **Limit to connected surface**, **Limit surface angle** and **Depth /
radius** to protect separate parts, backfaces and nearby sheets. Depth is relative
to the effective brush radius on both sides of the stamp plane; it does not test
visibility from the camera. **Reset surface reach** restores protected defaults.
These drafts belong to the selected layer and affect future mesh/mask strokes.
Changing the target or authored revision during a gesture cancels it; opening a
different document clears project-bound tool drafts. Saved strokes keep their
captured reach. This is tangent-disc painting; geodesic wrap remains unavailable.

Save a portable `.twproj` with embedded mesh/images and editable layers. Legacy
content saves archive v4; evaluator-v2 strokes/tracked sources select v5 unless
source polygons/protection require v6. All three load; older readers reject
unsupported versions. Opening alone does not rewrite a file.
**Export** offers Standard PNG maps, Unity URP Lit and Unity URP Unlit. Choose
8-bit (the compatible default) or 16-bit PNG precision; height remains 16-bit.
Integer 16-bit colour/alpha inputs can be embedded without reducing them to 8-bit.
Projection sources use 16 bytes/pixel internally. Their combined data and selections
per set must fit the actual GPU capacity (up to 1 GiB); two 4K sources need over
512 MiB. A capacity error requires fewer/smaller referenced sources or a GPU with
a larger supported binding, not a faceted painting strategy. Each encoded image
is limited to 128 MiB. Check evaluation readiness before trusting the preview.
Automation uses `asset.export` with optional `bit_depth: 8|16` and optional export
resolution. Omitting resolution preserves each set's authored size. Exports default to every texture
set, OBJ/MTL, channel PNGs and `texture-workshop.json`. Metallic is packed in red
and smoothness (`1 - roughness`) in alpha; base-colour alpha carries opacity.
Height16 is normalized with min/max metres in the manifest. The optional importer
is `integrations/unity/Editor/TextureWorkshopImporter.cs`. In Unity, open
**Assets → Seamstress → Import URP Materials**. Export success does not prove
Unity installation or licensed-editor/rendered acceptance.

For selected delivery use **Export → Choose sets and maps…**. Check sets/maps,
enable **Override size, precision or maps** on a selected set as needed, then
paste/browse a new destination folder and Export. Empty selection disables
Export with a recovery message; deselecting a set clears its overrides. Shared
API options are `texture_sets`, `maps` (keys without `.png`) and `set_overrides`
(target ID plus optional resolution, bit depth or maps). A set override wins over
shared export defaults. Height stays 16-bit, packed outputs retain source-channel
dependencies and the manifest lists only actual files. Partial exports keep the
whole mesh; Unity preserves unexported material slots and defaults for absent
maps. Export choices do not edit authored material settings or history. Check
the partial appearance deliberately; it need not match a complete export.

Inspect full-resolution exported maps for faint gradients, low-amplitude roughness
and fine normals; reduced native previews cannot prove their preservation. Check
for unintended topology-shaped colour edges in both hand-painted and realistic
fixtures. Functional/precision tests and visual style acceptance are separate.

Current bounds: 1–8192 pixels per axis and at most 40 million texels; hardware GPU
is required for asset evaluation. Typed AO, signed curvature, object-normal and
position maps, the four mesh-aware mask sources, and object-planar/triplanar
projection have dedicated workflows above; consult the current execution table
for actual runtime/native/visual acceptance. High-to-low/cage baking, thickness
and ID generation, arbitrary material graphs/anchors, UDIMs, FBX/automatic UVs
and HDRP/Built-in/Unreal presets remain deferred. Folded/near-touching surface and
overlapping-UV acceptance remain fixture-specific. Recheck limits when the app
changes.

## Local material correction

On a selected Paint layer, choose Blur, Smudge or Clone below in Layer Properties.
Use Brush for smudge, choose channels deliberately and keep Paint selected layer
mask Off. Blur radius is in reference pixels; smudge pull moves source backwards
along the gesture's UV arc. Clone below uses Source UV offset and excludes the
target's own marks. Blur/smudge include previous target marks. Groups are captured
with their current masks/opacity, then normal destination composition applies.
Each gesture embeds its source as one undoable edit; later source changes preserve
its marks. Smudge is a directional immutable-source pull, without fluid dab
feedback, and restarts at mesh UV islands. Shorten strokes/reduce channels or use
UV view if the 32 MiB source/64 MiB preparation limits are reached. Sources retain
float height and canonical normals; no automatic downsampling. See the live
`docs/AssetTexturing.md` for exact behavior and recovery.

## Procedural coverage and particle streaks

Select a Paint layer and enable **Procedural alpha** in Layer Properties. Start
with Soft spot, Grain or Stripes; adjust components and choose the output.
Coverage multiplies a bitmap alpha when bound. Each stroke captures its graph.
Save reusable setups with the ordinary brush preset controls (v4 packs).

For gravity-driven streaks, enable **Particle flow**, switch to **3D**, choose
**Brush** and **Paint/Erase**, then draw. **Trail radius (object units)** controls
particle marks independently of the emitter brush size. Count, duration, spread,
forces, fade and Stop/Bounce shape the result. Steps and seed are in Simulation
details. Mesh boundaries and part/material borders stop or bounce; welded UV
seams transport the surface flow. Disable Particle flow for UV, filled polygons,
clone or sampling modes. If edge traversal/capacity is rejected, increase steps
or reduce forces/count/input/mesh; do not blindly repeat the same action.

Undo/redo and project save/reopen preserve resolved trails; exports use the normal
aligned material maps. These are native scalar alphas and surface-bound physics,
without SBSAR/airborne fluid support. See `docs/AssetTexturing.md` and `API.md` for
exact contracts. Reference-machine performance and artist approval are separate
from functional acceptance.

Each disconnected particle emitter run needs at least one birth. If count is too
small, increase it, add intermediate surface hits or split the gesture. Inspect
`paint.strokes` with `summary_only:true` for bounded resolved-dab counts before
requesting full captures; large captures can exceed the response limit.
