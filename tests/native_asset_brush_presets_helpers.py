"""CPU-only native preset navigation geometry regressions."""
import unittest
import os
from pathlib import Path
import subprocess
import tempfile

from native_asset_brush_presets import scroll_for_region, withhold_preset_packs


class RegionVisibility(unittest.TestCase):
    viewport = [1400, 1000]
    properties = [1092, 70, 1392, 992]

    def check_region(self, name, rect, fraction=0.5):
        return scroll_for_region(name, rect, self.viewport, self.properties, fraction)

    def test_observed_fixed_uv_tab_never_scrolls(self):
        self.assertIsNone(self.check_region("asset-view-uv", [332.03125, 36.65625, 396.09375, 61.3125]))

    def test_uv_and_full_height_mesh_canvas_centers_are_visible(self):
        for name, rect in [("asset-uv-canvas", [258, 70.65625, 1075.96875, 888.625]),
                           ("asset-mesh-canvas", [258, 70, 1076, 1000])]:
            with self.subTest(name=name):
                self.assertIsNone(self.check_region(name, rect))

    def test_offscreen_mask_scrolls_inside_actual_properties_clip(self):
        self.assertEqual(self.check_region("asset-paint-mask", [1092, 1573, 1255, 1592]),
                         (1242, 531, -400))

    def test_property_above_clip_scrolls_downward(self):
        self.assertEqual(self.check_region("asset-brush-radius", [1092, 20, 1309, 40]),
                         (1242, 531, 400))

    def test_partially_clipped_property_uses_clickpoint(self):
        self.assertIsNone(self.check_region("asset-brush-radius", [1092, 960, 1309, 1002]))

    def test_popup_option_uses_viewport(self):
        self.assertIsNone(self.check_region("asset-brush-preset-option-0", [1092, 40, 1309, 60]))

    def test_fixed_offscreen_click_fails_without_scrolling(self):
        with self.assertRaisesRegex(ValueError, "outside viewport"):
            self.check_region("asset-view-uv", [300, -40, 400, -20])


class PackWithholding(unittest.TestCase):
    def setUp(self):
        fixtures = Path(__file__).resolve().parents[1] / "outputs/artist-agent-brush-presets-native-refresh-20261116-01/fix2/fixtures"
        fixtures.mkdir(parents=True, exist_ok=True)
        self.root = Path(tempfile.mkdtemp(prefix="owned-", dir=fixtures))
        self.managed = self.root / ".texture-workshop/brush-presets"
        self.managed.mkdir(parents=True)

    def pack(self, name="a" * 64):
        pack = self.managed / name
        pack.mkdir()
        (pack / "manifest.json").write_bytes(b"preserve manifest")
        (pack / "preset.json").write_bytes(b"preserve settings")
        return pack

    def test_normal_and_extended_spelling_move_identical_owned_pack(self):
        pack = self.pack()
        spelling = str(pack)
        extended = "\\\\?\\" + spelling if os.name == "nt" else spelling
        destinations = withhold_preset_packs(self.root, [spelling, extended])
        self.assertEqual(len(destinations), 1)
        self.assertFalse(pack.exists())
        self.assertEqual((destinations[0] / "preset.json").read_bytes(), b"preserve settings")
        self.assertEqual(destinations[0].parent, self.root / "withheld-brush-presets")

    def test_two_packs_preserve_complete_contents(self):
        first, second = self.pack(), self.pack("b" * 64)
        resources = first / "resources"
        resources.mkdir()
        (resources / "alpha.img").write_bytes(b"original encoded alpha")
        targets = withhold_preset_packs(self.root, [first, second])
        self.assertEqual((targets[0] / "resources/alpha.img").read_bytes(), b"original encoded alpha")
        self.assertFalse(first.exists())
        self.assertFalse(second.exists())

    def test_outside_target_rejected_before_any_move(self):
        pack = self.pack()
        outside = self.root / "outside"
        outside.mkdir()
        with self.assertRaises(ValueError):
            withhold_preset_packs(self.root, [pack, outside])
        self.assertTrue(pack.is_dir())
        self.assertFalse((self.root / "withheld-brush-presets").exists())

    def test_target_outside_owned_output_is_rejected(self):
        outside = Path(tempfile.mkdtemp(prefix="outside-", dir=self.root.parent))
        (outside / "sentinel").write_bytes(b"foreign")
        with self.assertRaises(ValueError):
            withhold_preset_packs(self.root, [outside])
        self.assertEqual((outside / "sentinel").read_bytes(), b"foreign")
        self.assertFalse((self.root / "withheld-brush-presets").exists())

    @unittest.skipUnless(os.name == "nt", "Windows junction fixture")
    def test_junction_alias_rejected_and_outside_preserved(self):
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "sentinel").write_bytes(b"foreign")
        alias = self.managed / ("c" * 64)
        result = subprocess.run(["cmd", "/c", "mklink", "/J", str(alias), str(outside)],
                                capture_output=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        with self.assertRaises(ValueError):
            withhold_preset_packs(self.root, [alias])
        self.assertEqual((outside / "sentinel").read_bytes(), b"foreign")
        self.assertTrue(alias.exists())

    def test_existing_withheld_directory_preserved(self):
        pack = self.pack()
        held = self.root / "withheld-brush-presets"
        held.mkdir()
        (held / "sentinel").write_bytes(b"foreign")
        with self.assertRaises(FileExistsError):
            withhold_preset_packs(self.root, [pack])
        self.assertTrue(pack.is_dir())
        self.assertEqual((held / "sentinel").read_bytes(), b"foreign")


if __name__ == "__main__":
    unittest.main()
