# DayDream

Tauri 2 desktop editor for 3D human heads. `docs/architecture.md` explains the structure.

## Commands

- Run: `pnpm tauri dev`
- Rust: `cargo test --workspace`, `cargo clippy --workspace --all-targets`
- Frontend: `pnpm typecheck`, `pnpm lint`, `pnpm test`
- Assets: `python build.py --only model|textures` in `tools/assets`

## Conventions

- Every edit goes through `Session` as a `Command`. Do not change the document from the interface, the shell or an MCP tool directly.
- A new capability needs both clients: a panel control and an MCP tool, or a field on an existing one.
- Core units are meters. MCP and brush settings use millimeters.
- `src/backend/types.ts` and `api.ts` mirror the Rust types by hand. Change them together.
- The web view never sees a path. Dialogs open in `src-tauri/src/files.rs`.

## Pitfalls

- The eyelid clearance rule is implemented in `evaluate.rs`, `follower.ts` and `shaders/deform.ts`. A change to one needs the others.
- `place` in `groom/carry.rs` and `poseFragment` in `shaders/hair.ts` move strands the same way. Change them together.
- `gl_VertexID` addresses the morph textures, so render vertex order in `head.dda` must match them.
- TypeScript stays on 6.0 until typescript-eslint supports 7.
- Third-party meshes and textures need a license entry in `assets/NOTICE` and `docs/assets.md` before they are added.
