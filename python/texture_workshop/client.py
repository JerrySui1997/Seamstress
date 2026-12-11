"""Versioned scripting client for the running native Seamstress editor."""
from pathlib import Path
import json
import socket
import ipaddress
import time
import copy
import math
from .asset import AssetCommands

class WorkshopError(RuntimeError):
    def __init__(self, message, code=None):
        super().__init__(message)
        self.code = code

class PreparedRequestTimeout(TimeoutError):
    """A local wait expired; the identified accepted operation is not cancelled."""
    def __init__(self, session_id, target_request_id, last_status):
        super().__init__("Prepared request wait timed out; accepted work may still be running")
        self.session_id = session_id
        self.target_request_id = target_request_id
        self.last_status = last_status

class Client(AssetCommands):
    def __init__(self, session_file):
        self.session_file = Path(session_file)
        self._reconstruction_jobs = {}

    def call(self, method, **parameters):
        return self._call_transport(method, parameters, 15)

    def _call_with_timeout(self, method, parameters, timeout):
        # One budget includes connection, sending and every received chunk.
        return self._call_transport(method, parameters, timeout, deadline=time.monotonic() + timeout)

    def _call_transport(self, method, parameters, timeout, *, deadline=None):
        def allowance():
            if deadline is None:
                return timeout
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Prepared transport deadline expired")
            return min(timeout, remaining)

        session = json.loads(self.session_file.read_text(encoding="utf8"))
        if session.get("api_version") != 1:
            raise WorkshopError("Unsupported editor connection API")
        address, port = session["address"].rsplit(":", 1)
        if not ipaddress.ip_address(address).is_loopback:
            raise WorkshopError("The editor must use a loopback connection")
        request = {"token": session["token"], "method": method, "params": parameters}
        payload = json.dumps(request).encode("utf8") + b"\n"
        with socket.create_connection((address, int(port)), timeout=allowance()) as stream:
            if deadline is not None:
                stream.settimeout(allowance())
            stream.sendall(payload)
            if deadline is None:
                # Preserve ordinary calls' existing socket/inactivity behavior.
                with stream.makefile("rb") as reader:
                    data = reader.readline(4_000_001)
            else:
                data = bytearray()
                while True:
                    stream.settimeout(allowance())
                    chunk = stream.recv(min(65536, 4_000_001 - len(data)))
                    allowance()  # Do not accept a response completed after expiry.
                    if not chunk:
                        break
                    newline = chunk.find(b"\n")
                    data.extend(chunk if newline < 0 else chunk[:newline + 1])
                    if len(data) > 4_000_000 or newline >= 0:
                        break
        if len(data) > 4_000_000:
            raise WorkshopError("Editor response exceeds the API limit")
        response = json.loads(data)
        if deadline is not None:
            allowance()
        if not response.get("ok"):
            raise WorkshopError(response.get("error", "Editor request failed"), response.get("error_code"))
        return response["result"]

    def wait_for_preparation(self, target_request_id, *, session_id, timeout=120,
                             poll_interval=0.05, original_method=None, original_parameters=None):
        """Await a known identity; optionally recover unknown admission with exact params.

        Local timeout never cancels accepted work. Evicted receipts require explicit
        reconciliation; this method never invents an identity or refreshes a revision.
        """
        if not math.isfinite(timeout) or timeout < 0 or not math.isfinite(poll_interval) or poll_interval < 0:
            raise ValueError("Wait timeout and poll interval must be finite and nonnegative")
        if (original_method is None) != (original_parameters is None):
            raise ValueError("Recovery needs the original method and complete original parameters")
        original = copy.deepcopy(original_parameters)
        if original is not None and (original.get("session_id") != session_id
                or original.get("request_id") != target_request_id or "expected_revision" not in original):
            raise ValueError("Recovery must preserve the original session, request identity and revision")
        deadline, last_status = time.monotonic() + timeout, None

        def rpc(method, parameters):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return False, None
            try:
                return True, self._call_with_timeout(method, parameters, min(15, remaining))
            except WorkshopError as error:
                if error.code == "timeout" or (error.code == "command_error"
                        and str(error) == "Editor did not answer in time"):
                    return False, None
                raise
            except (TimeoutError, ConnectionError):
                return False, None

        while time.monotonic() < deadline:
            answered, status = rpc("paint.preparation.status",
                dict(session_id=session_id, target_request_id=target_request_id))
            if answered:
                last_status = status
                if time.monotonic() >= deadline:
                    break
                if status.get("session_id") != session_id or status.get("target_request_id") != target_request_id:
                    raise WorkshopError("Preparation status identity does not match the request")
                state = status["state"]
                if status.get("receipt_evicted"):
                    raise WorkshopError("Preparation receipt was evicted; reconcile the authored state")
                if state == "unknown":
                    if original is None:
                        raise WorkshopError("Preparation request is unknown; recover with identical original parameters")
                    recovered, result = rpc(original_method, original)
                    if recovered:
                        if time.monotonic() >= deadline:
                            break
                        return result
                if state in ("complete", "error", "cancelled", "conflict"):
                    if not status.get("receipt_available"):
                        raise WorkshopError("Preparation terminal receipt is unavailable; reconcile the authored state")
                    if state == "complete":
                        return status["result"]
                    raise WorkshopError(status["error"], state)
                if state not in ("unknown", "preparing", "ready_to_commit", "retiring"):
                    raise WorkshopError("Unrecognized preparation state")
            remaining = deadline - time.monotonic()
            if remaining > 0:
                time.sleep(min(poll_interval, remaining))
        raise PreparedRequestTimeout(session_id, target_request_id, last_status)

    def project(self):
        return self.call("project.get")

    def _edit(self, method, **parameters):
        if "expected_revision" not in parameters:
            parameters["expected_revision"] = self.project()["revision"]
        return self.call(method, **parameters)

    def import_source(self, path):
        return self._edit("source.import", path=str(path))

    def presets(self):
        return self.call("preset.list")["presets"]

    def set_view(self, **settings):
        return self._edit("view.set", **settings)

    def view(self):
        return self.call("view.get")

    def import_preview_map(self, slot, path):
        return self._edit("material.import", slot=slot, path=str(path))

    def remove_preview_map(self, slot):
        return self._edit("material.remove", slot=slot)

    @staticmethod
    def _reconstruction_target(layer_id):
        return {} if layer_id is None else {"layer_id": layer_id}

    def add_reconstruction(self, settings=None, name="Reconstruction"):
        """Append an independent Reconstruction layer using representative surfaces."""
        settings = {} if settings is None else dict(settings)
        if not settings.get("imported_geometry") and settings.get("surface") is None:
            settings["surface"] = {}
        return self.add_layer(name, {"type": "reconstruction", "settings": settings,
                                    "state": None, "sources": {"maps": {}}})

    def add_surface_reconstruction(self, settings=None, name="Reconstruction"):
        """Compatibility alias for add_reconstruction."""
        return self.add_reconstruction(settings, name)

    def select_reconstruction(self, layer_id):
        return self._edit("reconstruction.select", layer_id=layer_id)

    def reconstruction(self, layer_id=None):
        return self.call("reconstruction.get", **self._reconstruction_target(layer_id))

    def reconstruction_status(self, layer_id=None):
        return self.call("reconstruction.status", **self._reconstruction_target(layer_id))

    def pattern_regions(self, offset=0, limit=128, layer_id=None):
        return self.call("reconstruction.regions", offset=offset, limit=limit, **self._reconstruction_target(layer_id))

    def analyze_material(self, settings=None, layer_id=None):
        parameters = self._reconstruction_target(layer_id)
        if settings is not None:
            parameters["settings"] = settings
        return self._remember_reconstruction_job(self._edit("reconstruction.analyze", **parameters))

    def generate_material(self, layer_id=None):
        return self._remember_reconstruction_job(self._edit("reconstruction.generate", **self._reconstruction_target(layer_id)))

    def _remember_reconstruction_job(self, result):
        if result.get("job_id") is not None and result.get("layer_id") is not None:
            self._reconstruction_jobs[result["job_id"]] = result["layer_id"]
            while len(self._reconstruction_jobs) > 256:
                self._reconstruction_jobs.pop(next(iter(self._reconstruction_jobs)))
        return result

    def cancel_reconstruction(self, layer_id=None):
        return self._edit("reconstruction.cancel", **self._reconstruction_target(layer_id))

    def edit_region(self, action, layer_id=None):
        return self._edit("reconstruction.edit", action=action, **self._reconstruction_target(layer_id))

    def set_reconstruction(self, settings, layer_id=None):
        return self._edit("reconstruction.settings", settings=settings, **self._reconstruction_target(layer_id))

    def repair_material(self, rect, offset, region=None, layer_id=None):
        return self._edit("reconstruction.repair", repair={"rect":rect,"offset":offset,"region":region},
                          **self._reconstruction_target(layer_id))

    def enable_reconstruction(self, enabled=True, layer_id=None):
        return self._edit("reconstruction.enable", enabled=enabled, **self._reconstruction_target(layer_id))

    def import_reconstruction_map(self, slot, path, layer_id=None):
        return self._edit("reconstruction.import", slot=slot, path=str(path), **self._reconstruction_target(layer_id))

    def remove_reconstruction_map(self, slot, layer_id=None):
        return self._edit("reconstruction.remove_map", slot=slot, **self._reconstruction_target(layer_id))

    def _material_stack_ready(self, result):
        if "stack_ready" in result:
            return bool(result["stack_ready"])
        # Older editors expose only render readiness.
        render = self.call("render.status")
        if render.get("error"):
            raise WorkshopError(render["error"])
        return bool(render.get("material_ready", render.get("ready")))

    def wait_for_material(self, timeout=120, job_id=None, layer_id=None):
        """Wait for this layer's job and the complete downstream material stack."""
        if layer_id is None and job_id is not None:
            layer_id = self._reconstruction_jobs.get(job_id)
        completed = False
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            result = self.reconstruction_status(layer_id)
            actual_layer = result.get("layer_id", layer_id)
            if layer_id is None:
                layer_id = actual_layer
            if actual_layer != layer_id:
                time.sleep(0.05)
                continue
            status = result["status"]
            actual_job = status.get("id")
            if job_id is not None and not completed and actual_job not in (None, 0, job_id):
                raise WorkshopError("Material job was superseded")
            if status["state"] == "complete" and (job_id is None or actual_job == job_id):
                completed = True
            if completed and self._material_stack_ready(result):
                return self.reconstruction(layer_id)
            if status["state"] in ("error", "cancelled", "stale"):
                raise WorkshopError(status.get("error") or status["state"])
            time.sleep(0.05)
        raise TimeoutError("Material reconstruction did not finish in time")

    def _wait_for_material_stack(self, timeout):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            result = self.reconstruction_status()
            if self._material_stack_ready(result):
                return
            render = self.call("render.status")
            if render.get("error"):
                raise WorkshopError(render["error"])
            time.sleep(0.05)
        raise TimeoutError("The final material stack did not finish in time")

    def export_material(self, path, flip_y=False, gutter=0, timeout=120):
        """Export the final evaluated material pipeline, including downstream geometry."""
        self._wait_for_material_stack(timeout)
        job = self._edit("reconstruction.export",path=str(path),flip_y=flip_y,gutter=gutter)
        return self.wait_for_job(job["job_id"], timeout)

    def send_input(self, events):
        return self._edit("input.send", events=events)

    def apply_preset(self, preset_id):
        return self._edit("preset.apply", id=preset_id)

    def add_layer(self, name, operation):
        return self._edit("layer.add", name=name, operation=operation)

    def update_layer(self, layer_id, **changes):
        return self._edit("layer.update", id=layer_id, **changes)

    def move_layer(self, layer_id, destination):
        return self._edit("layer.move", id=layer_id, destination=destination)

    def remove_layer(self, layer_id):
        return self._edit("layer.remove", id=layer_id)

    def wait_for_render(self, timeout=60):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            state = self.call("render.status")
            if state.get("error"):
                raise WorkshopError(state["error"])
            if state.get("ready"):
                return state
            time.sleep(0.05)
        raise TimeoutError("The current texture stack did not finish in time")

    def export(self, path, timeout=60, gutter=0):
        state = self.wait_for_render(timeout)
        job = self.call("render.export", expected_revision=state["revision"], path=str(path), gutter=gutter)
        return self.wait_for_job(job["job_id"], timeout)

    def wait_for_job(self, job_id, timeout=60):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            state = self.call("job.status", id=job_id)
            if state["state"] in ("error", "cancelled"):
                raise WorkshopError(state["error"])
            if state["state"] == "complete":
                return state
            time.sleep(0.05)
        raise TimeoutError("Background export did not finish in time")

    def export_recipe(self, path, timeout=60):
        state = self.wait_for_render(timeout)
        job = self.call("recipe.export", expected_revision=state["revision"], path=str(path))
        return self.wait_for_job(job["job_id"], timeout)

    def replay_companion(self, input_path, path, kind="Data", timeout=60, gutter=0):
        state = self.wait_for_render(timeout)
        job = self.call("companion.replay", expected_revision=state["revision"], input_path=str(input_path), path=str(path), kind=kind, gutter=gutter)
        return self.wait_for_job(job["job_id"], timeout)

    def save_project(self, path):
        return self._edit("project.save", path=str(path))

    def capture(self, path):
        state = self.wait_for_render()
        return self.call("viewport.capture", expected_revision=state["revision"], path=str(path))

    def open_project(self, path):
        return self._edit("project.load", path=str(path))
