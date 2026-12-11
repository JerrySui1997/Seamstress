# Blender Live Link

Watch Seamstress edits on a material in Blender's lighting, or follow a standalone texture in the Image Editor. Seamstress evaluates the layer stack and Blender receives updated images. The link runs on a single Windows computer with Blender 5.2.

## Install

1. Open Blender's **Edit → Preferences → Add-ons**. Choose **Install from Disk** from the add-on menu and select `seamstress_live_link.zip`.
2. Enable **Seamstress Live Link**. Expand its preferences and set **Seamstress executable** to the live-link build of `texture-workshop.exe`.
3. Open the sidebar with **N** and choose **Seamstress**. The panel appears in the 3D View, Shader Editor, and Image Editor.

To package the add-on from a checkout, run `python integrations/blender/package_addon.py outputs/seamstress_live_link.zip` with a fresh destination. Build the matching native executable using the [project build instructions](CodingGuidelines.md#verification).

## Start in Blender

- **Standalone texture.** Select an image in the Image Editor or an Image Texture node in the Shader Editor. Choose **Edit Image in Seamstress**. The add-on sends a snapshot of the current pixels, including unsaved painting. A crop in Seamstress changes the Blender output dimensions.
- **Mesh.** Select the UV-mapped object in the 3D View and choose **Edit Mesh in Seamstress**. Switch Blender to **Material Preview**. In Seamstress choose the texture set, add a Paint layer, and draw. The artist's Blender object receives the material updates through its existing UVs.

## Start in Seamstress

Open the texture or mesh project and click **Link to Blender**. In Blender, select the destination and choose **Link Selected Target** in the Seamstress sidebar. For an asset that is only in Seamstress, **Import Linked Mesh** brings a mesh with matching material slots into the scene. The invitation lasts two minutes. Click the link button again to renew it.

The add-on matches material names and binds image nodes for Principled base color, roughness, metallic, emission and tangent-space normals. Base-color alpha carries opacity. A shared or custom shader branch needs an explicit binding. Select its intended Image Texture node, choose **Link Selected Image Texture**, and pick the set and channel. This also provides access to height, occlusion and separate opacity.

## During and after editing

- While you paint or adjust a linked property, Blender receives a preview up to 256 pixels on the longest side. When the edit settles, the editor evaluates the authored dimensions. A held gesture can refine while the pen is stationary. Cancelling a gesture restores the committed material.
- The first link to an empty Paint layer can spend several seconds preparing its brush pipeline while Blender displays the initial preview. The panel reports **full** when the first settled frame arrives.
- Save the editable project in Seamstress. Save the Blender scene once the panel reports **full** to pack its completed textures into the `.blend`. Use **Disconnect** to stop following edits. Use **Reconnect** while the original session is available, or send a fresh invitation from the reopened Seamstress project.
- Under **Choose Session File…**, use the session file from the running desktop editor. Keep that file private. If the editor switches documents, choose the new target explicitly.
- The full transfer limit is 768 MiB for the combined maps of one frame. One 4K mesh texture set fits. Blender temporarily retains both the displayed and incoming textures while switching a full frame. If full detail exceeds the transfer limit, the panel reports the problem and the last usable preview remains available. Lower the texture-set dimensions to resume full-resolution updates. Complex material layers and the Blender shading mode also affect update time.
