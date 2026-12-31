# Agent access

DayDream includes an MCP server, so an agent can edit the character that is open in the window. Both sides share the state, the validation and the undo history.

## Turning it on

Access is off by default. In the Scene panel, open "Agent access (MCP)" and enable it. "Claude Code" copies a ready-made command:

```
claude mcp add --transport http daydream http://127.0.0.1:7345/mcp --header "Authorization: Bearer <token>"
```

Other clients need the same address, the Streamable HTTP transport and the header.

## Limits

- The server binds to 127.0.0.1 only and requires the access token on every request. "New" replaces the token and cuts off current clients.
- Requests from web pages are refused, as are requests whose Host is not this computer.
- There is no tool to run programs. File tools take a name, never a path, and reach only the projects folder (`Documents\DayDream`) and its `exports` folder. Replacing a file needs `overwrite`.

The token is stored in the user's settings file in plain text. Any program running under the same Windows account can read it.

## Tools

| Tool | Purpose |
| --- | --- |
| `get_character` | Current shape, expression, sculpt, appearance, view, face measurements and recent history |
| `list_options` | Valid names and ranges |
| `create_character`, `change_face` | Start from a preset; blend or vary the base face |
| `set_geometry` | Head, neck or shoulders |
| `set_shape` | Named shape parameters |
| `move_rig_handles` | Drag handles, for shape or for expression |
| `sculpt`, `set_sculpt_layer` | Brush strokes; hide, fade or clear the layer |
| `set_expression` | Presets, single weights, gaze |
| `set_appearance` | Skin and eyes |
| `set_hairstyle`, `remove_hair` | Choose a preset for the scalp, brows, lashes, beard, body or fur; add or remove groups |
| `set_hair` | Shape, material and physics of a group |
| `groom_hair`, `settle_hair`, `reset_hair` | Brush strokes; let hair fall and keep the result; return to the preset |
| `edit_character` | Several edits as one undo step |
| `begin_group`, `end_group` | One undo step across several calls, kept or discarded |
| `undo`, `redo` | Shared history |
| `set_view`, `capture_viewport` | Camera, light, shading, hair motion preview; PNG of the result, optionally in film quality |
| `list_projects`, `save_project`, `open_project`, `export_glb` | Files |

Lengths are millimeters and angles are degrees. +x is the character's left, +y is up and +z points out of the face.

Captures are rendered by the window, so it has to be open.
