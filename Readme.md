# Seamstress

Seamstress is a native Rust desktop editor for seamless texture workflows,
material reconstruction and mesh-bound asset texturing. The CLI and Python SDK control the same running editor. Built-in processing runs in Rust
without Python.

## Start here

- Run `texture-workshop agent --help` to find, explain, and call editor commands.
  The executable keeps its existing name for script compatibility.

- [Application guide](docs/TextureWorkshop.md): editing, viewing and exports.
- [Architecture](docs/Architecture.md): modules, state ownership and contracts.
- [Coding guidelines](docs/CodingGuidelines.md): change workflow, coding practices,
  verification commands and review criteria.
- [Agent instructions](AGENTS.md): essential rules for coding sessions.
- [Seamstress coding skill](skills/seamstress-coding/SKILL.md): use the current
  guides, maintain them with relevant changes and build artist-first layer flows.
- [Texturing skill](skills/seamstress-texturing/SKILL.md): author and inspect
  mesh materials, seamless tiles and reconstruction through native or agent tools.
- [Texturing maintenance skill](skills/seamstress-texturing-maintenance/SKILL.md):
  keep usage instructions and the installed skill current with feature changes.
- [API and Python SDK](API.md): live-editor automation and wire formats.
- [Asset texturing](docs/AssetTexturing.md) covers native painting, unattended
  commands, portable projects, observations and material delivery.
- [Blender Live Link](docs/BlenderLiveLink.md) shows texture and mesh material edits in Blender 5.2 on Windows.
- [Material reconstruction](docs/MaterialReconstruction.md),
  [representative surfaces](docs/SurfaceStack-integration.md), and
  [settings/recovery](docs/Settings.md).
- [Asset validation](docs/AssetValidation.md): numeric and visual quality checks.

The source is a single Cargo package using Rust edition 2024 (minimum Rust 1.88).
See the coding guidelines for environment setup and scoped verification. Dated
reports under `docs/` and generated evidence under `outputs/` record particular
runs; their results are not automatic approval of later changes.
