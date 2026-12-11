# Asset texturing fidelity and PNG16 correction

The user requires high-fidelity texturing across hand-painted and realistic styles. Visible mesh-facet colouring is permitted only when explicitly requested. SwordGirl retains its approved hand-painted direction; a separate realistic-material sample checks general capability. Optional 16-bit PNG is approved; existing 8-bit export remains compatible.

## Findings and boundaries

- The SwordGirl authoring script quantized average triangle normals into five hard colour masks. This is not a default editor transformation.
- A controlled API run on two alternate two-triangle planes and a 256-triangle plane produced identical continuous projection and native-brush colour pixels. This isolates the reported faceting from mandatory interface behaviour; complex folded/overlapping surfaces remain separate acceptance work.
- The current image decoder rejects RGB/RGBA16, PNG encoding only allows grayscale16, and asset export fixes non-height maps at 8-bit. These are actual precision restrictions to correct.
- Final review found a separate 128 MiB aggregate decoded-source ceiling which rejects one 4K RGBA32F projection. Expand capacity only within adapter-supported binding/buffer limits, capped at 1 GiB, and preserve exact image addresses above 2^24.

## Implementation

- [x] Preserve 8/16-bit integer samples and alpha for all existing channel counts; keep floating-point/HDR inputs explicitly unsupported.
- [x] Add optional `asset.export.bit_depth` (8 or 16), default 8. Height remains 16 in both modes. Preserve old Rust entry points, guarded export jobs and fresh-name publication; add per-map bit-depth metadata without changing project schemas.
- [x] Expose precision in the native Export menu and Python SDK; MCP continues to use the shared schema/dispatcher.
- [x] Make non-faceted authoring the universal default in artist guidance and the installed usage skill. Hard selections remain useful for part/material targeting; they must not imply a faceted painting style.
- [x] Negotiate shared bounded native/headless GPU image capacity and exact large-image addresses; retain explicit errors on smaller devices.

## Verification

- Watch RGB16 decode, multichannel PNG16 encode and export-schema regressions fail before implementation; verify exact 16-bit samples, low-contrast variation, alpha, normal convention and legacy 8-bit output after changes.
- Check continuous projection/paint against changed triangulation and high-depth source import through the live API. Compare hand-painted and realistic material observations separately from file/protocol checks.
- Exercise native precision selection without authored document changes; verify standard PNG output and per-map manifest precision. Run focused checks, full Rust suite, formatting, SDK/MCP coverage and a current-build native check.
- Keep original SwordGirl project and dated failed evidence. Use fresh outputs for corrected samples and report visual limitations without equating functional checks to artist approval.

## Verified handoff

Implementation and scoped verification completed. Current report:
`outputs/asset-fidelity-fix-20261114-01/verification-report.md`.
407 Rust tests, 3 SDK tests, formatting and artifact checks passed; native/headless
two-4K inputs passed. Full-project Clippy remains failing in unchanged modules.
SwordGirl v2 is an unfinished continuity/direction proof, not artist-approved
final artwork. The OS save dialog and unrestricted realistic production are not
claimed as verified.
