"""Prove traversal regressions fail if the production confinement guard is removed."""
import argparse
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = args.evidence.resolve()
    output.relative_to(root / "outputs")
    source = (root / "integrations/unity/Editor/TextureWorkshopImporter.cs").read_text()
    guard = '''            if (!absolute.StartsWith(root, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Manifest resource escapes its export folder.");'''
    assert source.count(guard) == 1, "Locate the production confinement guard before mutating"
    mutant = output / "confinement-removed.cs"
    mutant.write_text(source.replace(guard, "// Deliberate test mutant: confinement removed."))
    mono = "D:/Unity/6000.3.26f1/Editor/Data/MonoBleedingEdge/bin/mono.exe"
    compiler = "D:/Unity/6000.3.26f1/Editor/Data/MonoBleedingEdge/lib/mono/4.5/csc.exe"
    executable = output / "contract/confinement-removed.exe"
    subprocess.run([
        mono, compiler, "-nologo", "-nowarn:0649", "-r:System.Web.Extensions.dll",
        "-out:" + str(executable), str(root / "tests/UnityImporterContract.cs"), str(mutant)
    ], check=True, cwd=root)
    result = subprocess.run([
        mono, str(executable), str(output / "contract")
    ], text=True, capture_output=True, cwd=root)
    (output / "contract/confinement-removed.txt").write_text(result.stdout + result.stderr)
    print(result.stdout)
    assert result.returncode == 1, "Mutated importer must fail the suite"
    for case in (
        "existing resource traversal rejected",
        "existing texture directory traversal rejected",
        "existing external manifest traversal rejected",
    ):
        assert "FAIL " + case in result.stdout, case + " did not detect the removed guard"
    print("PASS all three traversal regressions detect confinement removal")


if __name__ == "__main__":
    main()
