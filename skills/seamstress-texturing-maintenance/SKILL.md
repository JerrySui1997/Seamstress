---
name: seamstress-texturing-maintenance
description: Use when implementing, fixing, removing or reviewing a Seamstress texturing feature that affects authoring steps, controls, capabilities, automation, saved materials or export behavior. Also use for texturing-skill drift. Not for ordinary texture creation or unrelated editor changes.
---

# Seamstress Texturing Maintenance

Keep the [texturing usage skill](../seamstress-texturing/SKILL.md) accurate in the
same change as a texturing feature update. This is a development-time workflow,
not a background file watcher. `AGENTS.md` routes applicable project work here,
including when this project skill is absent from the session's skill catalog.

Use `seamstress-coding` (fallback: `skills/seamstress-coding/SKILL.md`) and the live
architecture/coding guides for implementation. This skill owns maintenance of
the usage guidance, not processing code or a second specification.

## Map the feature change to artist instructions

Inspect existing changes and affected code/tests. Resolve repository paths from
the Seamstress checkout. Compare behavior before/after: entry point, layer/set
target, controls/defaults/units, required actions, readiness, failure recovery,
compatibility, export files/conventions and supported limits. Include removals,
bug fixes that alter results and changes in supported versus unavailable tools.

Read only the affected portion of the canonical `skills/seamstress-texturing/`:

| Changed usage contract | Maintain |
| --- | --- |
| Discovery, shared workflow, new texturing mode | `SKILL.md`; description/UI metadata only if routing changes |
| Asset paint, projection, selection/mask, groups, mesh inspection or Unity delivery | `references/mesh-texturing.md` |
| Image seams, alignment, reconstruction, IDs/repairs or companion replay | `references/tiles-and-reconstruction.md` |
| CLI/SDK calls, targeting, revision/readiness or job lifecycle | `references/automation.md` |

Update the owning live feature guide and `API.md` when their contract changes.
Update architecture/coding guidance only when its rules change. Keep usage notes
focused on decisions and actionable artist steps, with paths to exact live
schemas. Do not copy the manual, raw parameter catalog or dated result counts.
Distinguish implemented behavior, current evidence and artist approval. An
implementation-only change with no affected usage guidance needs an explicit
no-impact explanation in the handoff, rather than a cosmetic skill edit.

## Validate, synchronize and hand off

- Validate modified skill frontmatter with skill-creator's `quick_validate.py`
  when available; check local links and referenced repository paths. Exercise a
  realistic affected request (how to find/use the changed control, recover from
  invalid input, or wait/export correctly). This is separate from feature tests
  and native acceptance required by `docs/CodingGuidelines.md`.
- Canonical source is **`skills/seamstress-texturing/`**. The personal installed
  copy is **`$CODEX_HOME/skills/seamstress-texturing/`**, defaulting to
  **`~/.codex/skills/seamstress-texturing/`**. Inspect it before syncing. Copy only
  the changed maintained files, including affected references and metadata;
  preserve unrelated local files/settings. Inspect divergence rather than
  overwriting unknown local modifications. Use normal filesystem permission
  handling; a blocked personal-folder write does not prevent the project update.
- Validate the installed copy and compare changed-file hashes. If that directory
  is absent, create/install it within authorization or report it absent. Do not
  claim synchronization when permissions, divergence or a different active skill
  location left it incomplete. This maintenance skill remains project-local.
- Report usage changes (or the concrete no-impact reason), canonical/installed
  paths, checks actually run and any remaining drift or verification gaps.
  Preserve dated evidence; put new generated evidence in a fresh `outputs/` run.

Do not mark a texturing feature handoff complete while silently leaving its
usage instructions stale. Do not claim hot reload or guaranteed automatic skill
selection from file validation; a running session can retain its initial catalog.
