# Agent rules for BlockBenchStructure

## Always deliver structure previews

Whenever an agent finishes creating, importing, or editing a Minecraft Bedrock structure for a person, it MUST generate a standalone HTML preview with `structure_preview_html` and present that HTML file to the person. Do this after the final structure edits and before claiming the structure deliverable is complete.

- The preview MUST be a local HTML file opened directly from the workspace, not an HTML page served from the HTTP port, dev server, CDN, or tunnel.
- It MUST include an interactive textured 3D block view, structure dimensions and counts, and working download buttons for `.mcstructure`, `.mcpack`, and `.mcaddon` that do not call back to a server. Use a bounded GPU-instanced renderer and lightweight procedural pixel textures so the preview stays responsive without remote assets.
- Keep the preview self-contained: embed the structure view data and download payloads; do not rely on remote scripts, textures, fonts, or network access.
- The preview tool's `path` output is a workspace-relative file path. Use the file presentation mechanism to show the HTML itself, not its API endpoint. The renderer supports at most 50,000 visible blocks and 256 used block types; if a limit is exceeded, explain it and ask for a reduced preview.
- If preview generation refuses due to its explicit size/render caps, tell the person why and ask for a smaller or simplified preview. Do not present a partial or placeholder page as a complete preview.
- Generated examples, structure files, preview HTML, and export archives belong under the ignored `data/` directories. Do not add a sample structure or generated binary to source control unless the person explicitly asks for it.

## Working boundaries

- Implement the engine and HTTP API in Rust. There is intentionally no graphical editor or MCP client requirement; agents call the plain HTTP tool API.
- Discover and read `GET /api/tools` before tool calls. Preserve schemas, explicit unknowns, provenance, and import data. Keep edits bounded and atomic where possible.
- For a natural-spawning behavior-pack ZIP, ask the user for the exact `biome_tags` array, `placement` (`surface`, `underground`, or `underwater`), and integer `rarity_denominator` before every `structure_export_natural_zip` call. Never guess or silently default these values. Biome tag values are bare strings (for example `plains`, `forest`, `desert`, or `overworld`); an optional `minecraft:` prefix is accepted and removed. The ZIP contains the `.mcstructure` only as an internal pack asset and does not return a separate `.mcstructure` export. Do not claim Bedrock-version compatibility without an in-game test.
- Ask the person before irreversible data loss. Resizing that truncates non-air blocks, liquids, or block-position data requires explicit confirmation. Refuse operations that would silently corrupt entity metadata.
- Imports must remain inside the workspace; exports and previews must remain inside `data/`. Do not overwrite existing user files.
- After code changes, run `cargo test --offline`, `cargo build --release --offline`, and exercise health, the tool catalog, one edit/export flow, and the static HTML preview. Report which checks actually ran.
- Do not push to, merge, or otherwise modify remote GitHub unless the person explicitly requests that remote action. Keep workspace documentation and code changes on the current Arena branch.
