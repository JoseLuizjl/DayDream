# DayDream

A desktop editor for realistic 3D human heads. It runs entirely on your computer: no account, no cloud service and no generative AI.

You start from one of twelve adult faces, or a blend of two, and change it by dragging the skin, moving rig handles or typing exact values. Shape, sculpting and expression are separate layers, so a smile never changes who the character is. An agent can do the same work through the built-in MCP server.

## Features

- Shape: named parameters with independent left and right values, blends of preset faces, seeded variation.
- Sculpting: grab, pinch, inflate, smooth and restore, with radius, strength, falloff and symmetry. Displacement is limited per facial region.
- Rig handles on brows, lids, cheeks, nose, mouth, jaw and chin. They reshape the face or pose an expression.
- Expression: 68 blendshapes, presets, gaze.
- Skin and eyes.
- Hair and fur: strand-based hairstyles, braids, locs, brows, lashes, beards, body hair and fur, each with its own shape, color and physics.
- Grooming brushes: comb, grow, cut, lift, smooth, part, clump, curl, frizz and thicken.
- Hair motion with collision and wind, as a preview or to settle hair into place.
- Head, head and neck, or head and shoulders, with the same customizations.
- Realistic, clay and wireframe shading; six lighting setups.
- Undo, automatic recovery, project files, PNG capture up to film quality, GLB export with morph targets.

Bodies, clothing and animation are out of scope for now.

## Building

DayDream targets Windows 11. You need Rust 1.90 or newer with the MSVC toolchain, Node.js 22 or newer, and pnpm.

```
pnpm install
pnpm tauri dev
```

`pnpm tauri build` creates an installer in `target/release/bundle`.

Checks:

```
cargo test --workspace
cargo clippy --workspace --all-targets
pnpm typecheck
pnpm lint
pnpm test
```

## Using it

| Input | Action |
| --- | --- |
| Drag, or right-drag with any tool | Orbit |
| Middle-drag | Pan |
| Wheel | Zoom |
| Ctrl + wheel, `[` and `]` | Brush radius |
| `V`, `R` | View, rig handles |
| `G`, `P`, `I`, `S`, `E` | Grab, pinch, inflate, smooth, restore |
| In the Hair panel: `C`, `G`, `X`, `L`, `S`, `P`, `K`, `U`, `Z`, `D` | Comb, grow, cut, lift, smooth, part, clump, curl, frizz, thicken |
| Shift while grooming | Reverse the brush |
| `1` to `6` | Front, three-quarter left, left, three-quarter right, right, back |
| `F`, `A` | Focus on the face, show everything |

Number fields work as sliders: drag to change, click to type, hold Shift for fine steps.

## Documentation

- [Architecture](docs/architecture.md)
- [Hair and fur](docs/hair.md)
- [Agent access over MCP](docs/mcp.md)
- [Assets and their licenses](docs/assets.md)

## License

MIT. The head model derives from Google's GNM and is covered by the Apache License 2.0; see [assets/NOTICE](assets/NOTICE).
