# Architecture

DayDream is a Tauri 2 application. A Rust core owns the character; the interface and the MCP server are two clients of it.

```
src/ (React, Three.js)          MCP client
        |  Tauri commands           |  HTTP, 127.0.0.1, bearer token
        v                           v
src-tauri (window, files)     crates/daydream-mcp (tools)
        \                          /
         +--- crates/daydream-core +
              Session: document, undo history, view
```

## Crates and folders

| Path | Responsibility |
| --- | --- |
| `crates/daydream-core` | Model loading, document, commands, evaluation, sculpting, picking, pose solver, undo, project files, glTF export. No window or network code. |
| `crates/daydream-mcp` | MCP server and tools. Reaches the application through the `Host` trait. |
| `src-tauri` | Window, dialogs, settings, automatic recovery, and the bridge that asks the viewport for captures. |
| `src/viewport` | Renderer, shaders, camera, rig overlay, pointer tools. |
| `src/state` | Interface state and the queue that serializes calls to the core. |
| `src/panels`, `src/app`, `src/ui` | Editing panels, window layout, shared controls. |
| `tools/assets` | Python pipeline that builds `assets/character`. Only needed to change the assets. |

## Document layers

A face is the sum of independent layers, so editing one never overwrites another:

1. Identity: 126 shape components from a preset or a blend, named parameters (each with a left and a right value), and rig handle offsets.
2. Sculpt: a displacement per vertex, with a switch and a blend amount.
3. Expression: 68 blendshape weights and a gaze direction.

Appearance (skin and eyes) and hair are separate from all three. Hair is described in [hair.md](hair.md). Camera, light and shading belong to the view, which is saved with the project but is not part of the undo history.

The three geometry configurations are index ranges over one vertex set. Switching between them never touches the layers.

## Commands and undo

Every edit is a `Command`. `Session::execute` validates it completely before changing anything, applies it to a copy of the document, and records the previous document. Large arrays are shared between snapshots, so an undo step costs little memory.

A drag or an agent's group is a transaction: many updates, one undo step. While one client holds a transaction, edits from the other are refused with an explanation. A transaction an agent leaves idle for 45 seconds is closed when the person edits.

## Frame data

After each edit the core answers with a packet: a JSON snapshot followed by the rest positions and normals of the vertices that changed. The viewport uploads only those ranges.

Expression shapes live in half-float texture arrays and are summed in the vertex shader. The CPU repeats the same sum only for the vertices that carry hair roots and handles. The rule that keeps eyelids outside the eyeball exists in three places that must agree: `evaluate.rs`, `follower.ts` and `shaders/deform.ts`.

Strands of a hair group are a separate bundle, fetched again only when something that shapes them changes. Guide positions are a small packet of their own, requested after every edit and on every frame of the motion preview.

The viewport draws on demand. After the last change it refines the image for a few frames and then stops.

## Rendering

Materials are written directly in GLSL. Lights are spherical Gaussian lobes plus one shadow-casting key light. Skin adds a wider, redder lobe per color channel to approximate subsurface scattering (after Matt Pettineo's and Stephen Hill's work), two specular lobes, and tiling pore detail. Surfaces write linear color into a multisampled half-float target, squeezed into 0 to 1 so that single bright samples do not dominate the average. A last pass undoes that and applies the tone curve. Captures go through the same passes, so they match the screen.

Reduced quality lowers the resolution, shadow size and sample count, drops pore detail and draws fewer hair strands.

## Rig handles

Moving a handle in shape mode stores an offset spread over its region. In expression mode the core solves for the blendshape weights that bring the handle to the pointer, following the direct manipulation approach of Lewis and Anjyo: a regularized least-squares step, bounded to valid weights, that stays close to the current pose.

## Files

A `.daydream` project is a zip archive with a JSON document, the sculpt deltas, the hair guides and a thumbnail. Projects of format 1, whose hair was a preset name, are converted when opened. Files are replaced atomically. Unsaved work is written to the application data folder every 15 seconds and offered on the next start.
