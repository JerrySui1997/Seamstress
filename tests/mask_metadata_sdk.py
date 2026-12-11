"""Compact mask metadata transport contracts; local peer only, no editor/GPU."""
import copy
import json
from pathlib import Path
import socketserver
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
from texture_workshop import WorkshopError
from reconstruction_stack_sdk import Peer


class ReplyPeer(Peer):
    def __init__(self, reply):
        super().__init__()
        peer = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                request = json.loads(self.rfile.readline())
                assert request["token"] == "test-token"
                peer.requests.append(request)
                self.wfile.write(json.dumps(reply).encode() + b"\n")

        self.server.RequestHandlerClass = Handler


class MaskMetadataSdk(unittest.TestCase):
    def test_false_null_and_omission_preserve_exact_wire_and_receipt(self):
        receipt = dict(revision=9, selected_layer=21)
        with ReplyPeer(dict(ok=True, result=receipt)) as peer:
            for changes in (dict(inverted=False), dict(selection=None), dict(image=None),
                            dict(selection=4, image="a" * 64, inverted=True)):
                original = copy.deepcopy(changes)
                result = peer.client.update_material_layer_mask(3, 21, expected_revision=8,
                    session_id="s", request_id="mask", **changes)
                self.assertEqual(result, receipt)
                self.assertEqual(peer.requests[-1]["method"], "asset.layer.mask.update")
                self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=21,
                    expected_revision=8, session_id="s", request_id="mask", **original))
                self.assertEqual(changes, original)
            peer.client.update_material_layer_mask(3, 21, expected_revision=8, selection=None, inverted=False)
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=21,
                expected_revision=8, selection=None, inverted=False))
            self.assertEqual(len(peer.requests), 5)  # No project lookup or hidden retry.

    def test_observed_revision_and_explicit_targets_are_required(self):
        with Peer() as peer:
            for operation in (
                lambda: peer.client.update_material_layer_mask(3, 21, inverted=True),
                lambda: peer.client.update_material_layer_mask(3, expected_revision=8, inverted=True),
                lambda: peer.client.update_material_layer_mask(expected_revision=8, inverted=True),
            ):
                with self.assertRaises(TypeError): operation()
            self.assertEqual(peer.requests, [])

    def test_validation_and_conflict_errors_surface_without_filtering_or_retry(self):
        # Domain validation belongs to the editor; malformed/empty changes must
        # reach it unchanged instead of a Python implementation of the schema.
        for changes in ({}, dict(strokes=[]), dict(selection=0), dict(image="A" * 64),
                        dict(inverted=None), dict(unexpected=True)):
            with self.subTest(changes=changes), ReplyPeer(dict(ok=False,
                    error="Invalid mask edit", error_code="validation_error")) as peer:
                with self.assertRaises(WorkshopError) as caught:
                    peer.client.update_material_layer_mask(3, 21, expected_revision=8, **changes)
                self.assertEqual(caught.exception.code, "validation_error")
                self.assertEqual(str(caught.exception), "Invalid mask edit")
                self.assertEqual(len(peer.requests), 1)
                self.assertEqual(peer.requests[0]["params"], dict(texture_set_id=3, layer_id=21,
                    expected_revision=8, **changes))
        with ReplyPeer(dict(ok=False, error="Revision conflict", error_code="conflict")) as peer:
            with self.assertRaises(WorkshopError) as caught:
                peer.client.update_material_layer_mask(99, 100, expected_revision=2, inverted=False)
            self.assertEqual(caught.exception.code, "conflict")
            self.assertEqual(len(peer.requests), 1)
            self.assertEqual(peer.requests[0]["params"]["expected_revision"], 2)

    def test_old_full_mask_replacement_and_preparation_methods_keep_their_wire(self):
        full = dict(selection=None, image=None, inverted=False, strokes=[dict(old="opaque")])
        original = copy.deepcopy(full)
        with Peer() as peer:
            peer.client.update_material_layer(3, 21, mask=full, expected_revision=8)
            self.assertEqual(peer.requests[-1]["method"], "asset.layer.update")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=21,
                mask=original, expected_revision=8))
            peer.client.preparation_status("prepare", session_id="s")
            self.assertEqual(peer.requests[-1]["method"], "paint.preparation.status")
            self.assertEqual(peer.requests[-1]["params"], dict(session_id="s", target_request_id="prepare"))
            peer.client.cancel_preparation("prepare", session_id="s", expected_revision=8, request_id="cancel")
            self.assertEqual(peer.requests[-1]["method"], "paint.preparation.cancel")
            self.assertEqual(peer.requests[-1]["params"], dict(session_id="s", target_request_id="prepare",
                expected_revision=8, request_id="cancel"))
        self.assertEqual(full, original)

    def test_transactions_preserve_aliases_and_metadata_nulls(self):
        commands = [dict(method="asset.layer.add", **{"as": "new"}, params=dict(texture_set_id=3,
            name="New", operation=dict(type="paint"))), dict(method="asset.layer.mask.update",
            params=dict(texture_set_id=3, layer_id={"$ref": "new.selected_layer"}, selection=None, inverted=False))]
        original = copy.deepcopy(commands)
        with Peer() as peer:
            peer.client.validate_transaction(commands, expected_revision=8, session_id="s", request_id="validate")
            peer.client.transaction(commands, expected_revision=8, session_id="s", request_id="apply")
            self.assertEqual([r["method"] for r in peer.requests], ["transaction.validate", "transaction.apply"])
            for request in peer.requests:
                self.assertEqual(request["params"]["commands"], original)
                self.assertEqual(request["params"]["expected_revision"], 8)
        self.assertEqual(commands, original)


if __name__ == "__main__": unittest.main()
