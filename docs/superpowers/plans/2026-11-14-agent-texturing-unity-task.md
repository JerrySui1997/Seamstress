# Unity URP delivery task

Implement and verify the first-release Unity 6.3 importer using the existing
export manifest and actual isolated editor project. Parent owns Rust export,
native/session integration and reference scene.

## Owned scope

- `integrations/unity/Editor/TextureWorkshopImporter.cs`
- New isolated validation harness under `tests/` and a report in this directory.
- Fresh generated evidence under `outputs/asset-unity-20261114-*`.

## Contracts

Validate manifest and all required maps, material IDs and OBJ bindings before
creating assets. Confine resource paths to the export folder inside project
Assets. Preserve existing assets on failure. Clean only newly created owned
output and restore touched importer settings when a late failure occurs.
Repeated successful imports create fresh material/prefab destinations.

Map base-color/opacity, +Y normals, metallic/smoothness, AO and emission to URP
Lit. Support URP Unlit. Treat color and data correctly. Verify import settings,
shader properties, actual prefab bindings, opacity and a visible engine render.
Use exported canonical normals once. Height remains an optional map with range
metadata because URP Lit has no equivalent metric displacement input.

## Local environment

- Unity `D:/Unity/6000.3.26f1/Editor/Unity.exe`.
- Existing read-only package sources in
  `D:/UnityVCS/ProjectWonder/Wright Of Wonder/Library/PackageCache`.
- URP `com.unity.render-pipelines.universal@746735fb06f2` and ShaderGraph17.3.0.
- Core17.3.0 source lives in that project's
  `Packages/com.unity.render-pipelines.core`.
- Copy needed recursive package dependencies into the isolated output project.
  Do all writes in Seamstress outputs. Do not mutate the game project.
- Python `./.tools/venv/Scripts/python.exe -X utf8`.
- Export fixture `outputs/laundromat-texturing-20261114-01/washer-export` is
  complete. Native small fixture03/04 also has maps if a tiny fixture helps.

For rendering, installed URP exposes `UniversalRenderPipelineAsset.Create`,
`UniversalRendererData`, and `UniversalRenderPipeline.SingleCameraRequest` with
a destination RenderTexture. Verify exact installed call sites as needed.

## Verification and report

Reproduce meaningful importer failure risks in the harness. Verify valid Lit
and Unlit imports, texture flags, complete bindings, rejected traversal and
duplicate IDs/bindings, and repeat import. Produce engine image evidence.
Use batchmode with an isolated project. Start-Process helpers must be hidden.
Report exact commands, results, files, and any blocked engine/license behavior.
Finish with a concise report at
`docs/superpowers/plans/2026-11-14-agent-texturing-unity-report.md`.
