bl_info = {
    "name": "Seamstress Live Link", "author": "Seamstress",
    "version": (1, 0, 0), "blender": (5, 2, 0),
    "location": "3D View, Image Editor or Shader Editor > Sidebar > Seamstress",
    "description": "Watch material and texture edits from a local Seamstress editor",
    "category": "Material",
}

import json
import os
from pathlib import Path
import shutil
import subprocess
import time
from uuid import uuid4

import bpy
from bpy.app.handlers import persistent
from bpy.props import EnumProperty, StringProperty

from . import materials
from .transport import Mapping, Request


class Runtime:
    def __init__(self):
        self.request = None
        self.mapping = None
        self.frame = None
        self.phase = "idle"
        self.status = ""
        self.unmapped = ""
        self.invitation = None
        self.invitation_time = 0
        self.scan_at = 0
        self.images = {}
        self.contents = {}
        self.visible_preview = {}
        self.changes = materials.BindingChanges()
        self.initial_binding = False
        self.resume_after_save = False
        self.sequence = 0
        self.description = {}
        self.set_choices = []
        self.session = ""
        self.link = ""
        self.scene = None
        self.object = None
        self.image = None
        self.image_node = None
        self.editor_image = False
        self.image_area = None
        self.import_geometry = False
        self.requested_document = ""
        self.resume = False
        self.asset_path = None
        self.process = None

    def close_request(self):
        if self.request:
            self.request.close()
            self.request = None

    def close_frame(self):
        if self.mapping:
            self.mapping.close()
            self.mapping = None
        self.frame = None

    def stop(self, status):
        self.close_request()
        self.close_frame()
        if self.scene and self.link:
            self.changes.restore()
            self.restore_full()
            for image in list(bpy.data.images):
                if (image.users == 0 and image.get("seamstress_quality") in {"staging", "pending_preview", "preview"}
                        and str(image.get(materials.TAG, "")).startswith(self.link + "/")):
                    bpy.data.images.remove(image)
        self.phase = "idle"
        self.initial_binding = False
        self.resume_after_save = False
        self.status = status
        self.images.clear()
        self.contents.clear()
        self.visible_preview.clear()
        self.process = None

    def restore_full(self):
        # Undo, manual datablock removal and file reopening can replace Python RNA handles.
        settled = {i[materials.TAG]: i for i in bpy.data.images if i.get("seamstress_quality") == "full"
                   and str(i.get(materials.TAG, "")).startswith(self.link + "/")}
        if settled:
            try:
                materials.show(self.scene, settled, self.image_area)
            except ReferenceError:
                pass

    def publish_images(self, images, quality):
        if quality == "full" and images:
            self.changes.discard()
            self.initial_binding = False
        staging = "staging" if quality == "full" else "pending_preview"
        for target, image in images.items():
            if image.get("seamstress_quality") != staging:
                continue  # Identical content already lives in a completed image.
            previous = self.find_image(target, quality)
            if previous:
                previous["seamstress_quality"] = staging
                previous.use_fake_user = False
            image["seamstress_quality"] = quality
            image.use_fake_user = quality == "full"
            self.images[(target, quality)] = image
            self.images[(target, staging)] = previous
        materials.show(self.scene, images, self.image_area)
        self.visible_preview = {
            target: image for target, image in images.items()
            if image.get("seamstress_quality") == "preview"
        }
        if quality == "full":
            # Keep the previous full map while preparing the next frame, then
            # release its float buffer as soon as Blender finishes switching.
            for target in images:
                entry = (target, staging)
                old = self.images.get(entry)
                if old and old.users == 0:
                    self.contents.pop(old.as_pointer(), None)
                    bpy.data.images.remove(old)
                    self.images[entry] = None

    def find_image(self, target, quality):
        entry = (target, quality)
        if entry not in self.images:
            self.images[entry] = next((i for i in bpy.data.images if i.get(materials.TAG) == target
                                       and i.get("seamstress_quality") == quality), None)
        return self.images[entry]

    def ask(self, phase, method, params):
        self.request = Request(self.session, method, params)
        self.workspace = self.request.workspace
        self.phase = phase

    def bind(self):
        desc = self.description
        self.initial_binding = True
        scene_keys = ("seamstress_binding", "seamstress_identity", "seamstress_session",
                      "seamstress_image_view", "seamstress_image_data")
        previous = {k: self.scene.get(k) for k in scene_keys}
        def restore_scene():
            for k, value in previous.items():
                if value is None:
                    self.scene.pop(k, None)
                else:
                    self.scene[k] = value
            for screen in bpy.data.screens:
                for area in screen.areas:
                    if area.type == 'IMAGE_EDITOR':
                        image = area.spaces.active.image
                        if image and str(image.get(materials.TAG, "")).startswith(self.link + "/"):
                            area.spaces.active.image = self.image
        self.changes.undos.append(restore_scene)
        if desc["kind"] == "image":
            if not self.editor_image and not self.image_node:
                raise ValueError("Open the Image Editor or select a destination Image Texture node")
            output = materials.key(self.link, 0, "base_color")
            if self.editor_image and self.image:
                for tree in materials.node_trees():
                    if tree.library:
                        continue
                    for node in tree.nodes:
                        if node.type == 'TEX_IMAGE' and node.image == self.image:
                            self.changes.tag(node, output)
            elif self.image_node:
                self.changes.tag(self.image_node, output)
            if self.editor_image:
                self.scene["seamstress_image_view"] = output
            else:
                self.scene.pop("seamstress_image_view", None)
            self.scene["seamstress_image_data"] = bool(self.image and self.image.colorspace_settings.is_data)
        else:
            problems = materials.bind_mesh(self.object, desc, self.link, self.changes, self.import_geometry)
            self.unmapped = ", ".join(dict.fromkeys(problems))
            self.scene.pop("seamstress_image_view", None)
        self.scene["seamstress_binding"] = self.link
        self.scene["seamstress_session"] = self.session
        self.scene["seamstress_identity"] = desc.get("mesh_hash") or desc.get("source_hash") or desc["document"]
        self.phase = "poll"
        self.status = f"Linked to {desc['name']}"

    def handle(self, result):
        if self.phase == "start_revision":
            self.ask("import", "asset.import", dict(path=self.asset_path, expected_revision=result["revision"]))
        elif self.phase == "import":
            self.ask("describe", "live_link.describe", {})
        elif self.phase == "describe":
            if self.requested_document and result["document"] != self.requested_document:
                raise ValueError("The Seamstress invitation expired. Send a new invitation.")
            self.description = result
            self.set_choices = [(str(row["id"]), row["name"], "") for row in result.get("sets", [])]
            identity = result.get("mesh_hash") or result.get("source_hash") or result["document"]
            if self.resume:
                if (self.scene.get("seamstress_session") != self.session or
                        self.scene.get("seamstress_identity") != identity or not self.scene.get("seamstress_binding")):
                    raise ValueError("The saved link targets a different source. Choose a target to link this document.")
                self.link = self.scene["seamstress_binding"]
                if not materials.targets(self.link) and not self.scene.get("seamstress_image_view"):
                    raise ValueError("The saved target was removed. Choose another target.")
                self.phase = "poll"
                self.status = f"Reconnected to {result['name']}"
                return
            if self.import_geometry and result["kind"] == "asset":
                self.phase = "mesh_wait"
            else:
                self.bind()
        elif self.phase == "mesh":
            if result.get("pending"):
                self.phase = "mesh_wait"
                return
            selection = bpy.context.selected_objects[:]
            mesh = Path(result["path"]).resolve(strict=True)
            if mesh.suffix.lower() != ".obj" or not mesh.is_relative_to(self.workspace):
                raise ValueError("The linked mesh is outside its Seamstress workspace")
            try:
                bpy.ops.wm.obj_import(filepath=str(mesh), use_split_objects=False,
                                      use_split_groups=False, forward_axis='NEGATIVE_Z', up_axis='Y')
                self.object = next(o for o in bpy.context.selected_objects if o.type == 'MESH')
                self.bind()
            except Exception:
                for obj in bpy.context.selected_objects:
                    if obj not in selection and obj == self.object:
                        bpy.data.objects.remove(obj, do_unlink=True)
                raise
        elif self.phase == "receive":
            if result["document"] != self.description["document"]:
                raise RuntimeError("Seamstress opened a different document. Link it to a target.")
            if result.get("error"):
                self.status = str(result["error"])
            frame = result.get("frame")
            self.phase = "poll"
            if not frame or result["sequence"] <= self.sequence:
                return
            try:
                self.mapping = Mapping(frame["mapping"], frame["byte_length"])
            except FileNotFoundError:
                return
            destinations = materials.targets(self.link)
            destinations.add(self.scene.get("seamstress_image_view"))
            pending = []
            for item in frame["maps"]:
                target = materials.key(self.link, item["set_id"], item["channel"])
                if target not in destinations:
                    continue
                if self.description["kind"] == "image" and self.scene.get("seamstress_image_data"):
                    item = dict(item, encoding=item["encoding"].replace("_srgb", "_data"))
                if item["offset"] < 0 or item["offset"] + item["length"] > frame["byte_length"]:
                    raise ValueError("Channel lies outside the shared pixel buffer")
                pending.append((target, item))
            self.frame = dict(items=iter(pending), result={}, quality=frame["quality"],
                              sequence=result["sequence"], revision=frame["revision"])
            self.phase = "apply"

    def advance(self):
        if self.request:
            ready, result = self.request.step()
            if ready:
                self.close_request()
                self.handle(result)
            return
        if self.phase == "startup":
            if self.process.poll() is not None:
                raise RuntimeError("Seamstress closed before opening the link")
            if Path(self.session).is_file():
                if self.asset_path:
                    self.ask("start_revision", "project.get", {})
                else:
                    self.ask("describe", "live_link.describe", {})
            elif time.monotonic() > self.start_deadline:
                raise TimeoutError("Seamstress did not create its session file")
        elif self.phase == "mesh_wait":
            self.ask("mesh", "live_link.mesh", dict(document=self.description["document"],
                     expected_revision=self.description["revision"]))
        elif self.phase == "poll":
            self.ask("receive", "live_link.poll",
                     dict(document=self.description["document"], after=self.sequence, wait_ms=200))
        elif self.phase == "apply":
            frame = self.frame
            # One full-resolution upload per tick, smaller preview channels share a tick.
            while True:
                entry = next(frame["items"], None)
                if entry is None:
                    self.publish_images(frame["result"], frame["quality"])
                    self.sequence = frame["sequence"]
                    self.status = f"{self.description['name']} · {frame['quality']} · revision {frame['revision']}"
                    self.close_frame()
                    self.phase = "poll"
                    break
                target, item = entry
                digest = item.get("content_hash")
                signature = (digest, item["width"], item["height"], item["encoding"],
                             tuple(item.get("height_range_metres") or ()))
                if digest:
                    candidates = ("full", "preview") if frame["quality"] == "preview" else ("full",)
                    matched = next((im for q in candidates if (im := self.find_image(target, q))
                                    and self.contents.get(im.as_pointer()) == signature), None)
                    if matched:
                        frame["result"][target] = matched
                        continue
                pixels = materials.decode(self.mapping.buffer, item)
                quality = "staging" if frame["quality"] == "full" else "pending_preview"
                image = materials.write_image(self.images, target, quality, self.description["name"], item, pixels)
                if digest:
                    self.contents[image.as_pointer()] = signature
                frame["result"][target] = image
                if item["width"] * item["height"] >= 1024**2:
                    break


runtime = Runtime()


def invitation_path():
    override = os.environ.get("SEAMSTRESS_BLENDER_INVITATION_DIR")
    if override:
        return Path(override) / "invitation.json"
    root = os.environ.get("LOCALAPPDATA")
    return Path(root) / "Seamstress/live-link/invitation.json" if root else None


def redraw():
    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type in {'IMAGE_EDITOR', 'VIEW_3D', 'NODE_EDITOR'}:
                area.tag_redraw()


def tick():
    now = time.monotonic()
    if now > runtime.scan_at:
        runtime.scan_at = now + 1
        path = invitation_path()
        if path and path.is_file():
            try:
                stamp = path.stat().st_mtime
                if stamp != runtime.invitation_time and 0 <= time.time() - stamp < 120:
                    info = json.loads(path.read_text(encoding="utf-8"))
                    if not isinstance(info["session_file"], str) or not isinstance(info["document"], str):
                        raise ValueError("Invalid invitation")
                    runtime.invitation = info
                    runtime.invitation_time = stamp
                    redraw()
            except (OSError, ValueError, KeyError):
                pass
        if runtime.invitation and time.time() - runtime.invitation_time > 120:
            runtime.invitation = None
            redraw()
    if runtime.phase == "idle":
        return 0.25
    try:
        # Do adjacent ready steps immediately (poll → send, receive → upload).
        # A pending socket read or a large upload yields to Blender's event loop.
        deadline = time.monotonic() + 0.004
        for _ in range(6):
            old_phase = runtime.phase
            runtime.advance()
            if old_phase == runtime.phase or time.monotonic() >= deadline:
                break
    except Exception as exc:
        runtime.stop(str(exc))
        redraw()
    return 0.004


def prepare(context):
    runtime.stop("")
    runtime.sequence = 0
    runtime.link = uuid4().hex
    runtime.scene = context.scene
    runtime.object = context.active_object
    runtime.image = materials.selected_image(context)
    runtime.image_node = materials.texture_node(context)
    runtime.editor_image = bool(context.area and context.area.type == 'IMAGE_EDITOR')
    runtime.image_area = context.area.as_pointer() if runtime.editor_image else None
    runtime.import_geometry = False
    runtime.requested_document = ""
    runtime.resume = False
    runtime.asset_path = None
    runtime.unmapped = ""
    runtime.description = {}
    runtime.set_choices = []


class Preferences(bpy.types.AddonPreferences):
    bl_idname = __package__
    executable: StringProperty(name="Seamstress executable", subtype='FILE_PATH')

    def draw(self, context):
        self.layout.prop(self, "executable")


class Edit(bpy.types.Operator):
    bl_idname = "seamstress.edit"
    bl_label = "Edit in Seamstress"
    kind: EnumProperty(items=[("image", "Image", ""), ("asset", "Mesh", "")])

    def execute(self, context):
        try:
            addon = context.preferences.addons.get(__package__)
            executable = (addon and addon.preferences.executable) or shutil.which("texture-workshop")
            if not executable or not Path(executable).is_file():
                raise ValueError("Choose the Seamstress executable in add-on preferences")
            prepare(context)
            root = Path(bpy.utils.user_resource('DATAFILES', path="seamstress/links", create=True)) / runtime.link
            root.mkdir()
            runtime.session = str(root / "session.json")
            args = [executable, "--workspace", str(root), "--session", runtime.session]
            if self.kind == "image":
                if not runtime.image:
                    raise ValueError("Select an image or Image Texture node")
                snapshot = root / "texture.png"
                materials.snapshot_image(runtime.image, snapshot)
                args.extend(["--image", str(snapshot)])
            else:
                obj = runtime.object
                if not obj or obj.type != 'MESH' or not obj.data.uv_layers.active:
                    raise ValueError("Select a mesh with a UV map")
                path = root / "mesh.glb"
                # glTF checks Object.select_get(), independent of context overrides.
                others = [other for other in context.selected_objects if other != obj]
                active_was_selected = obj.select_get()
                try:
                    for other in others:
                        other.select_set(False)
                    obj.select_set(True)
                    outcome = bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB',
                               use_selection=True, export_materials='VIEWPORT', export_texcoords=True)
                finally:
                    obj.select_set(active_was_selected)
                    for other in others:
                        other.select_set(True)
                if 'FINISHED' not in outcome or not path.is_file():
                    raise ValueError("Blender could not export the mesh")
                runtime.asset_path = path.name
            profile = root / "editor-profile"
            env = dict(os.environ, APPDATA=str(profile / "config"), LOCALAPPDATA=str(profile / "local"))
            invitation = invitation_path()
            if invitation:
                env["SEAMSTRESS_BLENDER_INVITATION_DIR"] = str(invitation.parent)
            runtime.process = subprocess.Popen(args, cwd=root, env=env)
            runtime.start_deadline = time.monotonic() + 45
            runtime.phase = "startup"
            runtime.status = "Opening in Seamstress…"
            return {'FINISHED'}
        except Exception as exc:
            runtime.stop(str(exc))
            self.report({'ERROR'}, str(exc))
            return {'CANCELLED'}


class Connect(bpy.types.Operator):
    bl_idname = "seamstress.connect"
    bl_label = "Connect to Seamstress"
    filepath: StringProperty(subtype='FILE_PATH', options={'SKIP_SAVE'})
    document: StringProperty(options={'HIDDEN', 'SKIP_SAVE'})
    filter_glob: StringProperty(default="*.json", options={'HIDDEN'})
    mode: EnumProperty(items=[("target", "Link Selected Target", ""),
                              ("import", "Import Linked Mesh", ""),
                              ("resume", "Reconnect Saved Target", "")], options={'SKIP_SAVE'})

    def invoke(self, context, event):
        if self.filepath:
            return self.execute(context)
        context.window_manager.fileselect_add(self)
        return {'RUNNING_MODAL'}

    def execute(self, context):
        try:
            prepare(context)
            runtime.session = str(Path(bpy.path.abspath(self.filepath)).resolve())
            runtime.import_geometry = self.mode == "import"
            runtime.resume = self.mode == "resume"
            runtime.requested_document = self.document
            runtime.ask("describe", "live_link.describe", {})
            runtime.status = "Connecting…"
        except Exception as exc:
            runtime.stop(str(exc))
            self.report({'ERROR'}, str(exc))
            return {'CANCELLED'}
        return {'FINISHED'}


class Disconnect(bpy.types.Operator):
    bl_idname = "seamstress.disconnect"
    bl_label = "Disconnect"

    def execute(self, context):
        runtime.stop("Disconnected")
        return {'FINISHED'}


def sets(self, context):
    # Blender borrows dynamic enum strings. Retain them for the duration of the link.
    return runtime.set_choices


class BindNode(bpy.types.Operator):
    bl_idname = "seamstress.bind_node"
    bl_label = "Link Selected Image Texture"
    set_id: EnumProperty(name="Texture set", items=sets)
    channel: EnumProperty(name="Channel", items=[(c, c.replace("_", " ").title(), "") for c in materials.CHANNELS])

    def invoke(self, context, event):
        return context.window_manager.invoke_props_dialog(self)

    def execute(self, context):
        node = materials.texture_node(context)
        if not node or not self.set_id or runtime.phase == 'idle':
            self.report({'ERROR'}, "Connect a mesh and select an Image Texture node")
            return {'CANCELLED'}
        runtime.changes.tag(node, materials.key(runtime.link, int(self.set_id), self.channel))
        runtime.close_request()
        runtime.close_frame()
        runtime.phase = "poll"
        runtime.sequence = 0
        return {'FINISHED'}


class LivePanel:
    bl_label = "Seamstress Live Link"
    bl_region_type = 'UI'
    bl_category = "Seamstress"

    def draw(self, context):
        layout = self.layout
        if runtime.status:
            layout.label(text=runtime.status)
        if runtime.phase != "idle":
            if runtime.unmapped:
                layout.label(text="Choose image nodes for " + runtime.unmapped, icon='INFO')
            if runtime.description.get("kind") == "asset" and materials.texture_node(context):
                layout.operator(BindNode.bl_idname)
            layout.operator(Disconnect.bl_idname)
            return
        if runtime.invitation:
            layout.label(text="Seamstress is ready to link")
            op = layout.operator(Connect.bl_idname, text="Link Selected Target")
            op.filepath, op.document = runtime.invitation["session_file"], runtime.invitation["document"]
            op = layout.operator(Connect.bl_idname, text="Import Linked Mesh")
            op.filepath, op.document = runtime.invitation["session_file"], runtime.invitation["document"]
            op.mode = "import"
        if self.bl_space_type == 'VIEW_3D':
            layout.operator(Edit.bl_idname, text="Edit Mesh in Seamstress").kind = "asset"
        else:
            layout.operator(Edit.bl_idname, text="Edit Image in Seamstress").kind = "image"
        if context.scene.get("seamstress_session"):
            op = layout.operator(Connect.bl_idname, text="Reconnect")
            op.filepath = context.scene["seamstress_session"]
            op.mode = "resume"
        layout.operator(Connect.bl_idname, text="Choose Session File…")


class ViewPanel(LivePanel, bpy.types.Panel):
    bl_idname = "VIEW3D_PT_seamstress_live_link"
    bl_space_type = 'VIEW_3D'


class ImagePanel(LivePanel, bpy.types.Panel):
    bl_idname = "IMAGE_PT_seamstress_live_link"
    bl_space_type = 'IMAGE_EDITOR'


class ShaderPanel(LivePanel, bpy.types.Panel):
    bl_idname = "NODE_PT_seamstress_live_link"
    bl_space_type = 'NODE_EDITOR'

    @classmethod
    def poll(cls, context):
        return context.space_data.tree_type == 'ShaderNodeTree'


@persistent
def before_save(_):
    if runtime.scene and runtime.link:
        if runtime.initial_binding and runtime.phase != "idle":
            # The first completed output has not arrived. Save the artist's
            # original graph and resume linking after this synchronous save.
            runtime.close_request()
            runtime.close_frame()
            runtime.changes.restore()
            runtime.resume_after_save = True
        else:
            runtime.restore_full()
    for image in bpy.data.images:
        if image.get(materials.TAG) and image.get("seamstress_quality") == "full" and image.is_dirty:
            image.pack()


@persistent
def after_save(_):
    if runtime.resume_after_save:
        runtime.resume_after_save = False
        runtime.sequence = 0
        try:
            runtime.bind()
        except Exception as exc:
            runtime.stop(str(exc))
    elif runtime.phase != "idle" and runtime.visible_preview:
        materials.show(runtime.scene, runtime.visible_preview, runtime.image_area)


@persistent
def after_undo(_):
    if runtime.phase not in {"poll", "receive", "apply"}:
        return
    # Undo/redo restores Blender datablocks. Forget both RNA handles and their
    # cached fingerprints before consuming another frame.
    runtime.close_request()
    runtime.close_frame()
    runtime.images.clear()
    runtime.contents.clear()
    runtime.visible_preview.clear()
    runtime.changes.discard()
    runtime.image_area = None
    scene = next((s for s in bpy.data.scenes if s.get("seamstress_binding") == runtime.link), None)
    if scene is None:
        runtime.scene = None
        runtime.stop("The Blender link was undone. Choose a target to link again.")
        return
    runtime.scene = scene
    runtime.sequence = 0
    runtime.phase = "poll"


@persistent
def before_load(_):
    global runtime
    runtime.stop("")
    runtime = Runtime()


classes = (Preferences, Edit, Connect, Disconnect, BindNode, ViewPanel, ImagePanel, ShaderPanel)


def register():
    for cls in classes:
        bpy.utils.register_class(cls)
    bpy.app.handlers.save_pre.append(before_save)
    bpy.app.handlers.save_post.append(after_save)
    bpy.app.handlers.save_post_fail.append(after_save)
    bpy.app.handlers.load_pre.append(before_load)
    bpy.app.handlers.undo_post.append(after_undo)
    bpy.app.handlers.redo_post.append(after_undo)
    bpy.app.timers.register(tick, persistent=True)


def unregister():
    runtime.stop("")
    if bpy.app.timers.is_registered(tick):
        bpy.app.timers.unregister(tick)
    bpy.app.handlers.load_pre.remove(before_load)
    bpy.app.handlers.save_pre.remove(before_save)
    bpy.app.handlers.save_post.remove(after_save)
    bpy.app.handlers.save_post_fail.remove(after_save)
    bpy.app.handlers.undo_post.remove(after_undo)
    bpy.app.handlers.redo_post.remove(after_undo)
    for cls in reversed(classes):
        bpy.utils.unregister_class(cls)
