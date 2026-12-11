"""Create a fresh isolated Unity import validation project (never edits package sources)."""
import argparse
import json
from pathlib import Path
import shutil


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = args.output.resolve()
    output.relative_to(root / "outputs")
    output.mkdir(exist_ok=False)
    project = output / "project"
    editor = project / "Assets/Editor"
    editor.mkdir(parents=True)
    packages = project / "Packages"
    packages.mkdir()
    game = Path("D:/UnityVCS/ProjectWonder/Wright Of Wonder")
    sources = {}
    for source in (game / "Library/PackageCache").iterdir():
        manifest = source / "package.json"
        if manifest.exists():
            sources[json.loads(manifest.read_text(encoding="utf-8"))["name"]] = source
    sources["com.unity.render-pipelines.core"] = game / "Packages/com.unity.render-pipelines.core"
    copied = {}

    def copy_package(name):
        if name in copied or name.startswith("com.unity.modules."):
            return
        source = sources[name]
        metadata = json.loads((source / "package.json").read_text(encoding="utf-8"))
        copied[name] = metadata["version"]
        shutil.copytree(source, packages / name)
        for dependency in metadata.get("dependencies", {}):
            copy_package(dependency)

    copy_package("com.unity.render-pipelines.universal")
    modules = {"com.unity.modules.imageconversion": "1.0.0", "com.unity.modules.physics": "1.0.0", "com.unity.modules.jsonserialize": "1.0.0", "com.unity.modules.imgui": "1.0.0", "com.unity.modules.terrain": "1.0.0", "com.unity.modules.ui": "1.0.0"}
    (packages / "manifest.json").write_text(json.dumps({"dependencies": modules}, indent=2))
    (output / "packages.json").write_text(json.dumps(copied, indent=2))
    settings = project / "ProjectSettings"
    settings.mkdir()
    (settings / "ProjectVersion.txt").write_text("m_EditorVersion: 6000.3.26f1\n")
    shutil.copy2(root / "integrations/unity/Editor/TextureWorkshopImporter.cs", editor)
    shutil.copy2(root / "tests/UnityUrpValidation.cs", editor)
    shutil.copytree(root / "outputs/laundromat-texturing-20261114-01/washer-export", project / "Assets/Washer")
    print(project)


if __name__ == "__main__":
    main()
