# Seamstress Live Link for Blender 5.2 on Windows

Install the packaged ZIP through **Edit → Preferences → Add-ons → Install from Disk** and enable **Seamstress Live Link**. Expand its preferences and select `texture-workshop.exe`. If that executable is on PATH, the add-on can find it automatically.

- From Blender's Image Editor or Shader Editor, open **Sidebar → Seamstress → Edit Image in Seamstress**. An Image Editor link follows the chosen image's shader uses. A Shader Editor link targets the active Image Texture node.
- From the 3D Viewport, select a mesh with UVs and choose **Edit Mesh in Seamstress**. Blender opens a dedicated editor with a copy of that mesh and retains the object in your scene. Select **Material Preview** or **Rendered** viewport shading to see the material update as you work.
- From an existing Seamstress editor, choose **Link to Blender**. In Blender's Seamstress sidebar choose **Link Selected Target** or **Import Linked Mesh**. **Choose Session File** also connects directly to a running editor. Invitations expire after two minutes.
- For a custom shader, select an Image Texture node and choose **Link Selected Image Texture** to assign a texture set and channel. Use this for standalone height, occlusion and opacity nodes as well. Height images carry the physical minimum and maximum as a custom property in metres.
- **Disconnect** retains the last full-detail material. Saving the blend packs the completed linked images. **Reconnect** uses the saved target bindings when the editor session and source identity match.

Each **Edit in Seamstress** opens a native editor with its own workspace under Blender's user data files (`seamstress/links`). Save your editable artwork using the native editor's project save command. The blend stores the Blender bindings and completed textures. Active brush gestures and editor session credentials are excluded from saved blend data.

## Build and verify

From the Seamstress checkout, run `python integrations/blender/package_addon.py <new-zip-path>`. The ZIP contains the three runtime modules. In an isolated Blender profile, run `blender --background --factory-startup --python-exit-code 1 --python integrations/blender/test_addon.py -- <absolute-zip> <new-evidence-directory>` to verify installation, shared memory reads, material binding and offline save/reopen. For the Blender-first native image test use `test_image_roundtrip.py` and append the absolute native executable path. Use a fresh evidence directory and set `BLENDER_USER_RESOURCES` before either command.
