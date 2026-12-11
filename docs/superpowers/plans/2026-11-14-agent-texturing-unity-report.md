# Unity URP importer verification — 2026-11-14

The importer is hardened and its filesystem transaction regressions pass. Actual
Unity import and engine image acceptance remain **blocked by the installed
editor's missing license entitlements**. No Unity render was produced, and no
native Unity behavior is reported as passing.

## Changes

`integrations/unity/Editor/TextureWorkshopImporter.cs` now validates the manifest
location, OBJ path, positive unique texture-set IDs, unique material bindings,
independent texture directories, map declarations, source dimensions and finite
height ranges before creating assets or changing texture settings. Every used
OBJ material must have exactly one manifest binding. Paths and existing ancestors
must remain inside Assets/export boundaries without traversing junctions or
symbolic links; texture metadata paths receive the same checks.

The importer captures original texture metadata. A late failure removes only the
fresh destination created by that invocation and restores/imports the original
metadata. Rollback errors are reported with the original error rather than
hidden. A failed prefab save returning null is an error. Successful repeats use
fresh material/prefab folders. Existing material assets are not overwritten.

The existing URP Lit/Unlit mapping is retained: base-color alpha supplies opacity,
canonical +Y normals are imported as normals without another green-channel flip,
metallic/smoothness uses red/alpha, AO is linear and emission is sRGB. Transparent
materials disable opaque shadow casting. NPOT scaling is explicitly disabled.
Optional height and metre range remain in the export; URP Lit has no equivalent
metric displacement input.

## Tests and commands actually run

All evidence is under `outputs/asset-unity-20261114-01/`, `-02/`, and `-03/`.
Package sources from the existing game project were read/copied recursively into
each isolated project; no game-project files were edited. The exact copied
package versions are in each `packages.json` (URP/Core/ShaderGraph 17.3.0).

Initial baseline setup:

```powershell
& .tools/venv/Scripts/python.exe -X utf8 tests/unity_urp_setup.py outputs/asset-unity-20261114-01
```

The filesystem-backed C# contract runner was compiled with the installed Unity
Mono compiler and executed against the original importer **before editing**.
All five initial regressions failed: duplicate binding left assets/settings,
duplicate IDs were accepted, an undeclared required normal was accepted, a missing
OBJ binding left assets/settings, and a late prefab failure left assets/settings.
Exact baseline output: `-01/contract/baseline.txt`; the original compiled runner
is preserved in `-01/contract/baseline.exe`.

The reproducible full verification command was run for `-02/`, then repeated
for `-03/` after the NPOT/shadow changes:

```powershell
./tests/unity_urp_verify.ps1 -Output outputs/asset-unity-20261114-02
./tests/unity_urp_verify.ps1 -Output outputs/asset-unity-20261114-03
```

Latest results (`-03/`):

- **9/9 contract checks passed**: duplicate bindings, duplicate IDs, undeclared
  normal, missing OBJ binding, late prefab failure with metadata restoration,
  resource traversal, manifest traversal, valid Lit and valid Unlit. The two
  valid cases also assert two distinct prefab destinations on repeat import.
- Importer compiled successfully against the actual Unity 6000.3.26f1 managed
  assemblies and netstandard2.1 references, exit 0.
- `UnityUrpValidation.cs` compiled successfully against those assemblies plus
  the existing compiled URP/Core assemblies, exit 0. This checked API signatures;
  it did not execute Unity APIs.
- Real Unity 6000.3.26f1 batchmode terminated with **exit 198**, recorded in
  `unity-exit.txt`, before importing the project or running the harness.

The helper records the exact compiler references and launch arguments in
`tests/unity_urp_verify.ps1`. The engine launch is:

```text
D:/Unity/6000.3.26f1/Editor/Unity.exe -batchmode -projectPath ./outputs/asset-unity-20261114-03/project -executeMethod UnityUrpValidation.Run -logFile ./outputs/asset-unity-20261114-03/unity.log
```

The initial non-batch editor launch used the same project and executeMethod,
omitting `-batchmode`, with its own `-01/editor-mode.log`. It also reported
missing editor entitlements and stalled. Only that helper's recorded PID was
stopped. Launches used hidden Start-Process helpers; batchmode attempts were
polled through exit.

## Evidence boundaries and remaining gate

`UnityImporterContract.cs` explicitly supplies filesystem-backed Unity test
doubles. Its red/green tests demonstrate the production importer's validation
and transaction control flow, including an injected final prefab failure. They
do **not** validate Unity asset-database rollback, real texture flags, GPU
sampling, shader appearance or host installation.

The actual editor harness uses the exported washer fixture and is ready to
check Lit/Unlit, all prefab bindings, texture flags, canonical normals, alpha,
shader properties, repeat import and a URP SingleCameraRequest render. Its late
failure check injects a real filesystem conflict at the new prefab destination.
Because execution was blocked, that native failure injection is also unverified.

Latest `unity.log` reports `Found 0 entitlement groups and 0 free entitlements`,
`com.unity.editor.headless was not found`, and `No valid Unity Editor license
found. Please activate your license.` The non-batch log similarly reports
`com.unity.editor.ui was not found`. Existing license/account settings were not
changed. A valid editor license is required to rerun the helper into a fresh
output directory and complete actual import, visual image review and opacity
acceptance. Artist approval remains separate.

## Review fix 1 — stronger verification

The native harness now checks each renderer's hierarchy and each material slot
against the original OBJ's material name and the manifest's texture-set ID. It
requires the exact new material asset path and exact map paths for that texture
set, preventing swapped bindings and cross-set maps from satisfying the test.
Every consumed Lit/Unlit map checks type, sRGB/data semantics, alpha settings,
normal conversion flags, mip/wrap/size settings and imported dimensions. AO and
emission now receive explicit color-space checks. Lit multipliers, packed
smoothness selection, emission flags, keywords, transparent blend factors/tag,
and shadow state also receive explicit assertions.

Opacity verification now compares GPU readback of the imported base map's alpha
against every alpha sample in the decoded source PNG, allowing 0.025 absolute
compression error. The transparent fixture must contain fractional alpha; its
source alpha range was checked with Pillow and is 71–255. This replaces the
earlier source-file-alpha-presence assertion. GPU alpha readback itself remains
unexecuted because of the previously documented license block.

Traversal tests now create existing external OBJ/map resources and an existing
outside-Assets manifest that refers back to valid Assets resources. They require
the specific confinement rejection and preserve external as well as local
metadata. Missing-file/model errors cannot satisfy these assertions. The native
setup also requires its external OBJ control to import successfully before
attempting traversal cases.

Commands actually run:

```powershell
./tests/unity_urp_verify.ps1 -Output outputs/asset-unity-20261114-fix1 -SkipEditor
& .tools/venv/Scripts/python.exe -X utf8 tests/unity_importer_confinement_mutation.py outputs/asset-unity-20261114-fix1
& .tools/venv/Scripts/python.exe -X utf8 -m py_compile tests/unity_urp_setup.py tests/unity_importer_confinement_mutation.py
& D:/Unity/6000.3.26f1/Editor/Data/MonoBleedingEdge/bin/mono.exe outputs/asset-unity-20261114-fix1/contract/contract.exe outputs/asset-unity-20261114-fix1/contract
```

Results: **10/10 contract checks pass**, including three existing-resource
traversal cases. The importer and stronger native harness both compile against
the installed Unity/URP APIs with exit 0. The mutation helper removes only the
confinement guard in an output copy of the production importer; **all three
traversal cases then fail because traversal is accepted**. The other seven
cases still pass. The unmodified importer was rerun afterward and all ten pass.
Evidence is in `outputs/asset-unity-20261114-fix1/contract/results.txt`,
`confinement-removed.txt`, and `results-after-mutation.txt`. No production importer
behavior changed for this review fix. `-SkipEditor` explicitly avoids another
license attempt; actual renderer bindings, GPU alpha and visual acceptance remain
pending licensed Unity execution.
