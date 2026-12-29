# BlockBenchStructure

A Rust-only, local HTTP tool server for creating and editing Minecraft Bedrock `.mcstructure` files without a graphical interface or MCP client. The API is designed so an AI agent can inspect the available tool schemas, make plain HTTP/JSON calls, and export `.mcstructure`, `.mcpack`, and `.mcaddon` files, plus a configured world-generation ZIP package.

## Run

Requires Rust/Cargo plus the system `gzip` and `zip` commands (used for compressed NBT imports and pack archives). From this repository:

```sh
cargo run --release -- --host 127.0.0.1 --port 8000
```

The server has no API keys and no MCP dependency. It binds to `127.0.0.1` by default for local-only access. Use `--host 0.0.0.0` only when a trusted sandbox proxy needs to reach it. Health check: `GET /health`.

## Plain HTTP tool API

Discover each tool's description and JSON Schema before using it:

```sh
curl http://127.0.0.1:8000/api/tools
```

Call a tool using the generic endpoint:

```sh
curl -X POST http://127.0.0.1:8000/api/call \
  -H 'Content-Type: application/json' \
  -d '{"name":"structure_create","arguments":{"id":"test","size":[4,3,4]}}'
```

Tool-specific routes also work: `POST /api/tools/<tool_name>` with the tool arguments as the JSON body. The server returns JSON containing either `{ "ok": true, "result": ... }` or `{ "ok": false, "error": ... }`. Requests carrying an `Origin` header are rejected; this headless API is for local clients, not browser cross-origin access.

The current tool catalog includes structure create/import/list/info and block lookup, block palette search, set/fill/replace and atomic batch edits, transform, resize with explicit truncation confirmation, undo, layer inspection, standard export, natural-spawn ZIP export, and `structure_preview_html`. The HTML tool writes a standalone WebGL2 textured preview file (not served on this port) with a GPU-instanced block view, generated pixel textures, and embedded download buttons for all three formats. After each completed structure, agents must generate and present that file; see [AGENTS.md](AGENTS.md). Structures with entities are refused for transforms/resizing rather than silently moving entity data incorrectly; block-position metadata is preserved or remapped where supported. See [the AI replication and operation guide](docs/AI_REPLICATION_GUIDE.md) for the full API workflow, data model, safety boundaries, and detailed instructions for another AI to recreate and extend this project.

## Natural-spawn ZIP export

Use `structure_export_natural_zip` when a structure should be set up for Bedrock natural world generation. **Ask the user each time** for `biome_tags`, `placement` (`surface`, `underground`, or `underwater`), and `rarity_denominator`; all three are required and have no defaults. Biome tag values are bare strings such as `overworld`, `plains`, `forest`, and `desert`; an optional `minecraft:` prefix is stripped. They are tag filters, not a registry of validated biome IDs. `rarity_denominator: 20` means a 1-in-20 scatter chance, not a guaranteed one structure per 20 chunks. The resulting `.zip` contains a behavior-pack manifest, the `.mcstructure` as an internal asset at `structures/blockbenchstructure/<name>.mcstructure`, matching `features/<name>.json` and `feature_rules/<name>.json`, and a README. It does not return a separate `.mcstructure` file. The ZIP is a source package: import it by packaging the behavior-pack folder contents as `.mcpack`, or copy the folder to the development behavior packs directory. Generation rules and in-game behavior have not been validated against Bedrock 1.26.70.

## Files and safety

Exports are written under `data/exports/` with unique names; existing files are not overwritten. Imports are accepted only from files inside this workspace, and only the export directory is served by `/files/<filename>`. In-memory structure edits are lost if the server process stops, so export work you want to keep. The server maintains up to 64 undo points subject to a total snapshot-cell memory budget.

The HTTP service is intended for the sandbox/live-preview environment. Use the platform preview panel rather than opening the raw preview URL in a new browser tab. It is an API service, not a browser UI.
