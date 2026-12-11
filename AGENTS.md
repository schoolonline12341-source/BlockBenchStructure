# Agent rules for BlockBenchStructure

## Always deliver structure previews

Whenever an agent finishes creating, importing, or editing a Minecraft Bedrock structure for a person, it MUST generate a standalone HTML preview with `structure_preview_html` and present that HTML file to the person. Do this after the final structure edits and before claiming the structure deliverable is complete.

- The preview MUST be a local HTML file opened directly from the workspace, not an HTML page served from the HTTP port, dev server, CDN, or tunnel.
- It MUST include an interactive 3D-style block view, structure dimensions and counts, and working download buttons for `.mcstructure`, `.mcpack`, and `.mcaddon` that do not call back to a server.
- Keep the preview self-contained: embed the structure view data and download payloads; do not rely on remote scripts, textures, fonts, or network access.
- The preview tool's `path` output is a workspace-relative file path. Use the file presentation mechanism to show the HTML itself, not its API endpoint.
- If preview generation refuses due to its explicit size/render caps, tell the person why and ask for a smaller or simplified preview. Do not present a partial or placeholder page as a complete preview.
- Generated examples, structure files, preview HTML, and export archives belong under the ignored `data/` directories. Do not add a sample structure or generated binary to source control unless the person explicitly asks for it.

## Working boundaries

- Implement the engine and HTTP API in Rust. There is intentionally no graphical editor or MCP client requirement; agents call the plain HTTP tool API.
- Discover and read `GET /api/tools` before tool calls. Preserve schemas, explicit unknowns, provenance, and import data. Keep edits bounded and atomic where possible.
- Ask the person before irreversible data loss. Resizing that truncates non-air blocks, liquids, or block-position data requires explicit confirmation. Refuse operations that would silently corrupt entity metadata.
- Imports must remain inside the workspace; exports and previews must remain inside `data/`. Do not overwrite existing user files.
- After code changes, run `cargo test --offline`, `cargo build --release --offline`, and exercise health, the tool catalog, one edit/export flow, and the static HTML preview. Report which checks actually ran.
- Do not push to, merge, or otherwise modify remote GitHub unless the person explicitly requests that remote action. Keep workspace documentation and code changes on the current Arena branch.
