# Artist-facing reconstruction controls

User request: make Advanced understandable to a texture artist while keeping the complete workflow in each selected Reconstruction layer's properties.

Behavior: retain the everyday Material, Relief amount, Roundness and Edge softness controls. Detailed editing uses a pinned task navigator: Shape a piece, Fix piece outlines, Draw lines, Repair artwork, Export maps. Show one task at a time; explain the visible change and required action. Hide raw control points, evidence and exact placement behind optional disclosures. Guide piece and grouping use piece names. Repair and overlap areas use canvas selection. Preserve independent layers, drafts, shared Workbench transactions, undo, accepted exports and no mutation on navigation/drawing.

Modules: surface_ui (shape controls), reconstruction_ui plus a focused artist UI module (tasks and canvas authoring), workspace inspector (pinned navigation). No algorithm, project schema, SDK or MCP contract changes intended.

1. Shape: named guide piece, profile/orientation diagram, plain thickness and tilt labels, exact grid disclosure, reusable compact Apply/Revert/Reset controls. Preserve guard and interaction-only clamping.
2. Task workspace: pinned navigation, focused pieces/ink/repair/files panes, contextual views, named grouping, box selection and source patch picking. Existing validation and mutation paths own edits.
3. Native acceptance: exercise all task panes at 1280x768 logical size, profile editing, piece selection/grouping, line changes, repair target/source, overlap rejection/recovery, undo and per-layer isolation. Record captures, source preservation and accepted/draft separation.
4. Integrate and review: scoped formatting, full offline Rust suite, SDK checks, optimized build, native acceptance, independent review, updated artist guide and fresh evidence.

Verification: behavioral UI tests fail first for missing disclosures/navigation/selection; reuse domain invariants and full suite. Native capture establishes applied UI appearance, not artist approval or improved reconstruction accuracy. Existing dated output remains historical.

Ruling: implement directly in this source workspace (no .git metadata), preserve baselines for independent review; user authorized this UX change. No publish, merge or user preference changes.
