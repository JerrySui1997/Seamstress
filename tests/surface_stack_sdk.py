"""Transport contract for native representative-surface stack creation."""
import copy
import unittest

from reconstruction_stack_sdk import Peer


class SurfaceStackSdkTests(unittest.TestCase):
    def test_surface_creation_uses_existing_revision_guarded_stack_operation(self):
        with Peer() as peer:
            peer.client.add_surface_reconstruction()
            request = peer.requests[-1]
            self.assertEqual(request["method"], "layer.add")
            self.assertEqual(request["params"], {
                "expected_revision": 17, "name": "Reconstruction",
                "operation": {"type": "reconstruction", "settings": {"surface": {}},
                              "state": None, "sources": {"maps": {}}},
            })

    def test_custom_surface_settings_survive_without_mutating_callers_settings(self):
        settings = {"analysis": {"family": "roof"}, "surface": {
            "representative_id": 3, "prototype": {
                "control": [[0, .2, .2, 0]] * 4, "depth_gain": .7,
                "edge_width": .04, "thickness": .02,
            }}}
        original = copy.deepcopy(settings)
        with Peer() as peer:
            peer.client.add_surface_reconstruction(settings, name="Upper tiles")
            self.assertEqual(peer.requests[-1]["params"]["operation"]["settings"], original)
            self.assertEqual(settings, original)
            disabled = {"surface": None, "seed": 12}
            peer.client.add_surface_reconstruction(disabled)
            self.assertEqual(peer.requests[-1]["params"]["operation"]["settings"],
                             {"surface": {}, "seed": 12})
            self.assertEqual(disabled, {"surface": None, "seed": 12})

    def test_regular_creation_is_the_same_new_method_and_imported_maps_stay_separate(self):
        with Peer() as peer:
            peer.client.add_reconstruction({"surface": None})
            self.assertEqual(peer.requests[-1]["params"]["operation"]["settings"], {"surface": {}})
            peer.client.add_reconstruction({"imported_geometry": True})
            self.assertEqual(peer.requests[-1]["params"]["operation"]["settings"], {"imported_geometry": True})


if __name__ == "__main__":
    unittest.main()
