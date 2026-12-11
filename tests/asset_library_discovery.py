"""Behavior checks for live, manifest-based reusable asset discovery."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[1]
TOOL = REPO / "tools/asset_library.py"


class AssetLibraryDiscovery(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="asset-library-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def query(self, command="list", *args, success=True):
        result = subprocess.run([sys.executable, str(TOOL), command, "--root", str(self.root), *args],
                                capture_output=True, text=True, encoding="utf8")
        self.assertEqual(result.returncode, 0 if success else 1, result.stderr or result.stdout)
        return json.loads(result.stdout)

    def pack(self, identifier, assets):
        folder = self.root / identifier
        folder.mkdir()
        for asset in assets:
            (folder / asset["file"]).write_bytes(b"fixture; discovery must not decode pixels")
        data = dict(schema="texture-workshop-asset-library", version=1,
                    id=identifier, name=identifier.title(), assets=assets)
        (folder / "manifest.json").write_text(json.dumps(data), encoding="utf8")
        return folder, data

    def test_new_pack_appears_on_next_query_without_registration(self):
        self.pack("one", [dict(id="rake", name="Fine rake", kind="brush", file="rake.png")])
        self.assertEqual(self.query()["asset_count"], 1)
        self.pack("two", [dict(id="cloth", name="Cloth weave", kind="texture", file="cloth.png")])
        result = self.query()
        self.assertEqual({p["id"] for p in result["packs"]}, {"one", "two"})
        self.assertEqual(result["asset_count"], 2)

    def test_search_filters_kind_and_returns_importable_paths(self):
        self.pack("marks", [dict(id="rake", name="Rake", kind="brush", file="rake.png", tags=["wood", "grain"]),
                            dict(id="paper", name="Wood paper", kind="texture", file="paper.png")])
        result = self.query("search", "wood", "--kind", "brush")
        self.assertEqual(result["total"], 1)
        self.assertEqual(result["assets"][0]["id"], "marks/rake")
        self.assertTrue(Path(result["assets"][0]["file"]).is_file())

    def test_changed_and_removed_manifest_are_not_cached(self):
        folder, data = self.pack("marks", [dict(id="a", name="Broad stroke", kind="brush", file="a.png", tags=["dry"])])
        self.assertEqual(self.query("search", "dry")["total"], 1)
        data["assets"][0]["tags"] = ["soft"]
        (folder / "manifest.json").write_text(json.dumps(data))
        self.assertEqual(self.query("search", "dry")["total"], 0)
        self.assertEqual(self.query("search", "soft")["total"], 1)
        (folder / "manifest.json").rename(folder / "disabled.json")
        result = self.query()
        self.assertTrue(result["complete"])
        self.assertEqual(result["asset_count"], 0)

    def test_search_ranks_relevant_marks_and_paginates_deterministically(self):
        self.pack("marks", [dict(id="a", name="Flat", kind="brush", file="a.png", tags=["rake"]),
                            dict(id="b", name="Rake", kind="brush", file="b.png")])
        first = self.query("search", "rake", "--limit", "1")
        second = self.query("search", "rake", "--limit", "1", "--offset", "1")
        self.assertEqual(first["total"], 2)
        self.assertEqual(first["assets"][0]["id"], "marks/b")
        self.assertEqual(second["assets"][0]["id"], "marks/a")

    def test_missing_file_is_reported_and_healthy_pack_remains_available(self):
        folder, _ = self.pack("broken", [dict(id="gone", name="Missing", kind="brush", file="gone.png")])
        (folder / "gone.png").unlink()
        self.pack("healthy", [dict(id="ok", name="Good", kind="brush", file="ok.png")])
        result = self.query(success=False)
        self.assertFalse(result["complete"])
        self.assertEqual([p["id"] for p in result["packs"]], ["healthy"])
        self.assertIn("gone.png", str(result["errors"]))

    def test_outside_path_is_rejected(self):
        folder, data = self.pack("unsafe", [dict(id="bad", name="Outside", kind="brush", file="local.png")])
        (self.root / "outside.png").write_bytes(b"outside")
        data["assets"][0]["file"] = "../outside.png"
        (folder / "manifest.json").write_text(json.dumps(data))
        result = self.query(success=False)
        self.assertEqual(result["asset_count"], 0)
        self.assertTrue(result["errors"])

    def test_duplicate_pack_id_is_not_silently_merged(self):
        self.pack("one", [dict(id="a", name="A", kind="brush", file="a.png")])
        folder, data = self.pack("two", [dict(id="b", name="B", kind="brush", file="b.png")])
        data["id"] = "one"
        (folder / "manifest.json").write_text(json.dumps(data))
        result = self.query(success=False)
        self.assertEqual(result["asset_count"], 0)
        self.assertIn("Duplicate", str(result["errors"]))

    def test_existing_alpha_pack_is_discovered_without_conversion(self):
        folder = self.root / "legacy"
        folder.mkdir()
        for name in ("alpha.png", "preview.png"):
            (folder / name).write_bytes(b"fixture; discovery must not decode pixels")
        manifest = {
            "schema": "texture-workshop-alpha-library",
            "version": 1,
            "id": "legacy",
            "name": "Legacy pack",
            "brushes": [{
                "id": "rake",
                "name": "Dry rake",
                "alpha": "alpha.png",
                "preview": "preview.png",
                "working_size": [1024, 1024],
            }],
        }
        manifest_path = folder / "manifest.json"
        original = json.dumps(manifest).encode("utf8")
        manifest_path.write_bytes(original)

        result = self.query("search", "rake", "--kind", "brush")
        self.assertEqual(result["total"], 1)
        asset = result["assets"][0]
        self.assertEqual(asset["id"], "legacy/rake")
        self.assertEqual(Path(asset["file"]), folder / "alpha.png")
        self.assertEqual(Path(asset["preview"]), folder / "preview.png")
        self.assertEqual(asset["metadata"]["working_size"], [1024, 1024])
        self.assertEqual(manifest_path.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
