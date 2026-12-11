"""Focused SDK transport contracts; uses only a local protocol peer."""
import json
from pathlib import Path
import socketserver
import sys
import tempfile
import threading
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
from texture_workshop import Client, WorkshopError


class Peer:
    def __init__(self, respond=None):
        self.requests = []
        self.respond = respond or (lambda method, params: {"revision": 17})
        peer = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                request = json.loads(self.rfile.readline())
                if request["token"] != "test-token":
                    raise AssertionError("Missing authentication")
                peer.requests.append(request)
                result = ({"revision": 17} if request["method"] == "project.get"
                          else peer.respond(request["method"], request["params"]))
                self.wfile.write(json.dumps({"ok": True, "result": result}).encode() + b"\n")

        self.server = socketserver.TCPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=lambda: self.server.serve_forever(poll_interval=.01), daemon=True)
        self.directory = tempfile.TemporaryDirectory()
        session = Path(self.directory.name) / "session.json"
        session.write_text(json.dumps({"api_version": 1, "address": "127.0.0.1:" + str(self.server.server_address[1]), "token": "test-token"}))
        self.client = Client(session)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *args):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()
        self.directory.cleanup()


class StackSdkTests(unittest.TestCase):
    def test_layer_creation_and_targeted_mutations_keep_revision_guard(self):
        with Peer() as peer:
            c = peer.client
            c.add_reconstruction({"seed": 9}, name="Second material")
            request = peer.requests[-1]
            self.assertEqual(request["method"], "layer.add")
            self.assertEqual(request["params"], {"expected_revision": 17, "name": "Second material", "operation": {
                "type": "reconstruction", "settings": {"seed": 9, "surface": {}}, "state": None, "sources": {"maps": {}}}})
            operations = [
                (lambda: c.select_reconstruction(23), "reconstruction.select"),
                (lambda: c.analyze_material(layer_id=23), "reconstruction.analyze"),
                (lambda: c.generate_material(layer_id=23), "reconstruction.generate"),
                (lambda: c.cancel_reconstruction(layer_id=23), "reconstruction.cancel"),
                (lambda: c.edit_region({"type": "merge"}, layer_id=23), "reconstruction.edit"),
                (lambda: c.set_reconstruction({"seed": 7}, layer_id=23), "reconstruction.settings"),
                (lambda: c.repair_material([0, 0, 2, 2], [1, 1], layer_id=23), "reconstruction.repair"),
                (lambda: c.enable_reconstruction(False, layer_id=23), "reconstruction.enable"),
                (lambda: c.import_reconstruction_map("height", Path("geometry.png"), layer_id=23), "reconstruction.import"),
                (lambda: c.remove_reconstruction_map("height", layer_id=23), "reconstruction.remove_map"),
            ]
            for operation, method in operations:
                operation()
                self.assertEqual(peer.requests[-1]["method"], method)
                self.assertEqual(peer.requests[-1]["params"]["layer_id"], 23)
                self.assertEqual(peer.requests[-1]["params"]["expected_revision"], 17)
                if method == "reconstruction.analyze":
                    self.assertNotIn("settings", peer.requests[-1]["params"])
            c.analyze_material({})
            self.assertEqual(peer.requests[-1]["params"]["settings"], {})
            self.assertNotIn("layer_id", peer.requests[-1]["params"])
            for operation, method in [
                (lambda: c.reconstruction(layer_id=23), "reconstruction.get"),
                (lambda: c.reconstruction_status(layer_id=23), "reconstruction.status"),
                (lambda: c.pattern_regions(offset=4, limit=8, layer_id=23), "reconstruction.regions"),
            ]:
                operation()
                self.assertEqual(peer.requests[-1]["method"], method)
                self.assertEqual(peer.requests[-1]["params"]["layer_id"], 23)
                self.assertNotIn("expected_revision", peer.requests[-1]["params"])

    def test_wait_pins_originating_layer_and_waits_for_full_stack(self):
        statuses = iter([
            {"layer_id": 23, "status": {"id": 8, "state": "complete"}, "stack_ready": False},
            {"layer_id": 23, "status": {"id": 8, "state": "complete"}, "stack_ready": True},
        ])
        def respond(method, params):
            return next(statuses) if method == "reconstruction.status" else {"layer_id": params.get("layer_id")}
        with Peer(respond) as peer:
            summary = peer.client.wait_for_material(timeout=2, job_id=8)
            self.assertEqual(summary["layer_id"], 23)
            statuses = [r for r in peer.requests if r["method"] == "reconstruction.status"]
            self.assertEqual(len(statuses), 2)
            self.assertEqual(statuses[1]["params"], {"layer_id": 23})

    def test_wait_only_reports_supersession_for_an_actual_target_node_job(self):
        statuses = iter([
            {"layer_id": 23, "status": {"id": 0, "state": "complete"}, "stack_ready": True},
            {"layer_id": 23, "status": {"id": 8, "state": "complete"}, "stack_ready": True},
        ])
        with Peer(lambda method, params: next(statuses) if method == "reconstruction.status" else {"layer_id": 23}) as peer:
            self.assertEqual(peer.client.wait_for_material(timeout=2, job_id=8, layer_id=23)["layer_id"], 23)
            self.assertEqual(sum(r["method"] == "reconstruction.status" for r in peer.requests), 2)
        with Peer(lambda method, params: {"layer_id": 23, "status": {"id": 9, "state": "running"}, "stack_ready": False}) as peer:
            with self.assertRaisesRegex(WorkshopError, "superseded"):
                peer.client.wait_for_material(timeout=2, job_id=8, layer_id=23)

    def test_export_waits_for_final_pipeline_even_when_selected_layer_is_idle(self):
        statuses = iter([
            {"layer_id": 23, "status": {"id": 0, "state": "idle"}, "stack_ready": False},
            {"layer_id": 23, "status": {"id": 0, "state": "idle"}, "stack_ready": True},
        ])
        def respond(method, params):
            if method == "reconstruction.status":
                return next(statuses)
            if method == "reconstruction.export":
                return {"job_id": 9}
            if method == "job.status":
                return {"id": 9, "state": "complete"}
            return {}
        with Peer(respond) as peer:
            result = peer.client.export_material("final-output", timeout=2)
            self.assertEqual(result["state"], "complete")
            export = next(r for r in peer.requests if r["method"] == "reconstruction.export")
            self.assertNotIn("layer_id", export["params"])
            self.assertEqual(export["params"]["expected_revision"], 17)

    def test_known_job_keeps_its_origin_after_selection_changes(self):
        def respond(method, params):
            if method == "reconstruction.analyze":
                return {"job_id": 8, "layer_id": 23}
            if method == "reconstruction.status":
                layer = params.get("layer_id", 24)
                return {"layer_id": layer, "status": {"id": 8 if layer == 23 else 99, "state": "complete"}, "stack_ready": True}
            return {"layer_id": params.get("layer_id")}
        with Peer(respond) as peer:
            job = peer.client.analyze_material(layer_id=23)
            peer.client.select_reconstruction(24)
            self.assertEqual(peer.client.wait_for_material(timeout=2, job_id=job["job_id"])["layer_id"], 23)

    def test_completed_requested_job_can_wait_through_later_stack_refresh(self):
        statuses = iter([
            {"layer_id": 23, "status": {"id": 8, "state": "complete"}, "stack_ready": False},
            {"layer_id": 23, "status": {"id": 9, "state": "complete"}, "stack_ready": True},
        ])
        with Peer(lambda method, params: next(statuses) if method == "reconstruction.status" else {"layer_id": 23}) as peer:
            self.assertEqual(peer.client.wait_for_material(timeout=2, job_id=8, layer_id=23)["layer_id"], 23)


if __name__ == "__main__":
    unittest.main()
