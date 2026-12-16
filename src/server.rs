use crate::{
    json::{self, Json},
    structure::{self, Structure},
};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
const MAX_BODY: usize = 8 * 1024 * 1024;
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
struct Project {
    structure: Structure,
    undo: Vec<Structure>,
}
struct AppState {
    root: PathBuf,
    projects: HashMap<String, Project>,
}
type Shared = Arc<Mutex<AppState>>;
type HttpError = (u16, String);
type HttpResponse = (u16, String, Vec<u8>, Vec<(String, String)>);
type HttpResult = Result<HttpResponse, HttpError>;
type ToolField = (&'static str, &'static str, bool);
type ToolDefinition = (&'static str, &'static str, &'static [ToolField]);

pub fn run(host: &str, port: u16) -> Result<(), String> {
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(root.join("data/exports"))
        .map_err(|e| format!("create exports folder: {e}"))?;
    fs::create_dir_all(root.join("data/structures"))
        .map_err(|e| format!("create structures folder: {e}"))?;
    fs::create_dir_all(root.join("data/previews"))
        .map_err(|e| format!("create preview folder: {e}"))?;
    let listener =
        TcpListener::bind((host, port)).map_err(|e| format!("bind {host}:{port}: {e}"))?;
    eprintln!("BlockBenchStructure Rust HTTP tool server listening on http://{host}:{port}");
    let shared = Arc::new(Mutex::new(AppState {
        root,
        projects: HashMap::new(),
    }));
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let state = Arc::clone(&shared);
                thread::spawn(move || {
                    let _ = handle(s, state);
                });
            }
            Err(e) => eprintln!("connection accept error: {e}"),
        }
    }
    Ok(())
}

fn handle(mut stream: TcpStream, shared: Shared) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(15)));
    let request = match read_request(&mut stream) {
        Ok(v) => v,
        Err((status, msg)) => return respond_json(&mut stream, status, &error_json(&msg)),
    };
    if request.origin.is_some() {
        return respond_json(
            &mut stream,
            403,
            &error_json("cross-origin requests are not allowed; use a local API client"),
        );
    }
    if request.method == "OPTIONS" {
        return respond(&mut stream, 204, "application/json", &[], &[]);
    }
    let path = request.path.split('?').next().unwrap_or(&request.path);
    let response = route(&request.method, path, &request.body, &shared);
    match response {
        Ok((status, typ, body, extra)) => respond(&mut stream, status, &typ, &body, &extra),
        Err((status, msg)) => respond_json(&mut stream, status, &error_json(&msg)),
    }
}
struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
    origin: Option<String>,
}
fn read_request(stream: &mut TcpStream) -> Result<Request, (u16, String)> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    let split;
    loop {
        let n = stream
            .read(&mut chunk)
            .map_err(|e| (400, format!("request read failed: {e}")))?;
        if n == 0 {
            return Err((400, "connection ended before HTTP headers".into()));
        }
        data.extend_from_slice(&chunk[..n]);
        if data.len() > MAX_BODY + 65536 {
            return Err((413, "request exceeds size limit".into()));
        }
        if let Some(p) = find_bytes(&data, b"\r\n\r\n") {
            split = p + 4;
            break;
        }
    }
    let headers = std::str::from_utf8(&data[..split])
        .map_err(|_| (400, "HTTP headers must be UTF-8/ASCII".into()))?;
    let mut lines = headers.split("\r\n");
    let first = lines
        .next()
        .ok_or((400, "missing HTTP request line".into()))?;
    let mut f = first.split_whitespace();
    let method = f
        .next()
        .ok_or((400, "missing method".into()))?
        .to_uppercase();
    let path = f.next().ok_or((400, "missing path".into()))?.to_string();
    let mut content_len = 0usize;
    let mut origin = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v
                    .trim()
                    .parse()
                    .map_err(|_| (400, "invalid Content-Length".into()))?;
            }
            if k.eq_ignore_ascii_case("origin") {
                origin = Some(v.trim().to_string());
            }
            if k.eq_ignore_ascii_case("transfer-encoding")
                && v.trim().eq_ignore_ascii_case("chunked")
            {
                return Err((
                    501,
                    "chunked requests are not supported; send Content-Length".into(),
                ));
            }
        }
    }
    if content_len > MAX_BODY {
        return Err((413, format!("request body exceeds {MAX_BODY} byte limit")));
    }
    while data.len() < split + content_len {
        let n = stream
            .read(&mut chunk)
            .map_err(|e| (400, format!("request body read failed: {e}")))?;
        if n == 0 {
            return Err((400, "request body ended early".into()));
        }
        data.extend_from_slice(&chunk[..n]);
    }
    Ok(Request {
        method,
        path,
        body: data[split..split + content_len].to_vec(),
        origin,
    })
}
fn route(method: &str, path: &str, body: &[u8], shared: &Shared) -> HttpResult {
    if method == "GET" && (path == "/" || path == "/health") {
        let mut out = Json::object();
        out.insert("status", Json::String("ready".into()));
        out.insert("service", Json::String("BlockBenchStructure".into()));
        out.insert("runtime", Json::String("Rust".into()));
        out.insert(
            "api",
            Json::String("plain HTTP JSON; no MCP client required".into()),
        );
        out.insert("tools_url", Json::String("/api/tools".into()));
        return json_response(200, out);
    }
    if method == "GET" && path == "/api/tools" {
        return json_response(200, tool_catalog());
    }
    if method == "GET" && path == "/api/structures" {
        let state = shared
            .lock()
            .map_err(|_| (500, "project state lock poisoned".into()))?;
        let values: Vec<Json> = state
            .projects
            .values()
            .map(|p| p.structure.info())
            .collect();
        return json_response(200, Json::Array(values));
    }
    if method == "GET" && path.starts_with("/files/") {
        return serve_file(path, shared);
    }
    if method == "POST" && path == "/api/call" {
        let req = parse_json(body)?;
        let name = req
            .get("name")
            .and_then(Json::as_str)
            .ok_or((400, "/api/call requires a string 'name'".into()))?;
        let args = req.get("arguments").cloned().unwrap_or(Json::object());
        let mut state = shared
            .lock()
            .map_err(|_| (500, "project state lock poisoned".into()))?;
        let result = execute(&mut state, name, &args)?;
        return json_response(200, ok_json(result));
    }
    if method == "POST" && path.starts_with("/api/tools/") {
        let name = &path[11..];
        if name.is_empty() || name.contains('/') {
            return Err((404, "unknown tool endpoint".into()));
        }
        let mut args = parse_json(body)?;
        if let Some(inner) = args.get("arguments") {
            args = inner.clone();
        }
        let mut state = shared
            .lock()
            .map_err(|_| (500, "project state lock poisoned".into()))?;
        let result = execute(&mut state, name, &args)?;
        return json_response(200, ok_json(result));
    }
    if method == "GET" && path == "/favicon.ico" {
        return Ok((204, "image/x-icon".into(), Vec::new(), vec![]));
    }
    Err((
        404,
        format!("no endpoint {method} {path}; see GET /api/tools"),
    ))
}
fn parse_json(bytes: &[u8]) -> Result<Json, (u16, String)> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| (400, "request body must be UTF-8 JSON".into()))?;
    json::parse(text).map_err(|e| (400, format!("invalid JSON: {e}")))
}
fn json_response(status: u16, value: Json) -> HttpResult {
    Ok((
        status,
        "application/json; charset=utf-8".into(),
        value.stringify().into_bytes(),
        vec![],
    ))
}
fn ok_json(result: Json) -> Json {
    let mut o = Json::object();
    o.insert("ok", Json::Bool(true));
    o.insert("result", result);
    o
}
fn error_json(msg: &str) -> Json {
    let mut o = Json::object();
    o.insert("ok", Json::Bool(false));
    o.insert("error", Json::String(msg.into()));
    o
}
fn respond_json(s: &mut TcpStream, status: u16, value: &Json) -> Result<(), String> {
    respond(
        s,
        status,
        "application/json; charset=utf-8",
        value.stringify().as_bytes(),
        &[],
    )
}
fn respond(
    s: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    extra: &[(String, String)],
) -> Result<(), String> {
    let label = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        _ => "Response",
    };
    let mut head=format!("HTTP/1.1 {status} {label}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",body.len());
    for (k, v) in extra {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    s.write_all(body).map_err(|e| e.to_string())?;
    s.flush().map_err(|e| e.to_string())?;
    Ok(())
}
fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|x| x == needle)
}

fn execute(state: &mut AppState, name: &str, args: &Json) -> Result<Json, (u16, String)> {
    match name {
        "structure_list" => {
            let mut v: Vec<Json> = state
                .projects
                .values()
                .map(|p| p.structure.info())
                .collect();
            v.sort_by_key(|x| x.get("id").and_then(Json::as_str).unwrap_or("").to_string());
            Ok(Json::Array(v))
        }
        "structure_create" => {
            let id = arg_string(args, "id")?;
            validate_id(&id)?;
            if state.projects.contains_key(&id) {
                return Err((409, format!("structure '{id}' already exists")));
            }
            let name = optional_string(args, "name").unwrap_or_else(|| id.clone());
            let size = structure::json_coord(
                args.get("size").ok_or((400, "'size' is required".into()))?,
                "size",
            )
            .map_err(bad)?;
            let s = Structure::new(id.clone(), name, size).map_err(bad)?;
            let result = s.info();
            state.projects.insert(
                id,
                Project {
                    structure: s,
                    undo: Vec::new(),
                },
            );
            Ok(result)
        }
        "structure_import" => {
            let path = arg_string(args, "path")?;
            let path = confined_existing_path(&state.root, &path)?;
            let metadata = fs::metadata(&path)
                .map_err(|e| (400, format!("could not inspect import file: {e}")))?;
            if metadata.len() > 128 * 1024 * 1024 {
                return Err((413, "import file exceeds 128 MiB limit".into()));
            }
            let data =
                fs::read(&path).map_err(|e| (400, format!("could not read import file: {e}")))?;
            let id = optional_string(args, "id").unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported")
                    .to_string()
            });
            validate_id(&id)?;
            if state.projects.contains_key(&id) {
                return Err((409, format!("structure '{id}' already exists")));
            }
            let display = optional_string(args, "name").unwrap_or_else(|| id.clone());
            let s = Structure::from_mcstructure(id.clone(), display, &data).map_err(bad)?;
            let info = s.info();
            state.projects.insert(
                id,
                Project {
                    structure: s,
                    undo: Vec::new(),
                },
            );
            Ok(info)
        }
        "structure_info" => {
            let id = arg_string(args, "id")?;
            Ok(project(state, &id)?.structure.info())
        }
        "structure_get_block" => {
            let id = arg_string(args, "id")?;
            let pos = structure::json_coord(
                args.get("position")
                    .ok_or((400, "'position' is required".into()))?,
                "position",
            )
            .map_err(bad)?;
            project(state, &id)?.structure.block_at(pos).map_err(bad)
        }
        "block_palette_search" => {
            let q = optional_string(args, "query")
                .unwrap_or_default()
                .to_lowercase();
            let common = common_blocks();
            let mut names: Vec<String> = common
                .into_iter()
                .filter(|n| n.contains(&q))
                .map(str::to_string)
                .collect();
            if let Some(id) = optional_string(args, "id") {
                for p in &project(state, &id)?.structure.palette {
                    if p.name.to_lowercase().contains(&q) && !names.contains(&p.name) {
                        names.push(p.name.clone());
                    }
                }
            }
            names.sort();
            let mut out = Json::object();
            out.insert("query", Json::String(q));
            out.insert(
                "items",
                Json::Array(names.iter().map(|n| Json::String(n.clone())).collect()),
            );
            out.insert("count", Json::Number(names.len() as f64));
            out.insert("catalog_complete", Json::Bool(false));
            out.insert("note",Json::String("Curated common Bedrock identifiers plus this structure's palette; any valid namespaced block ID can be supplied to edit tools.".into()));
            Ok(out)
        }
        "structure_set_block" => {
            let id = arg_string(args, "id")?;
            let pos = structure::json_coord(
                args.get("position")
                    .ok_or((400, "'position' is required".into()))?,
                "position",
            )
            .map_err(bad)?;
            let block = structure::parse_block(
                args.get("block")
                    .ok_or((400, "'block' is required".into()))?,
            )
            .map_err(bad)?;
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            next.set_block(pos, block).map_err(bad)?;
            let result = next.block_at(pos).map_err(bad)?;
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_fill" => {
            let id = arg_string(args, "id")?;
            let from = structure::json_coord(
                args.get("from").ok_or((400, "'from' is required".into()))?,
                "from",
            )
            .map_err(bad)?;
            let to = structure::json_coord(
                args.get("to").ok_or((400, "'to' is required".into()))?,
                "to",
            )
            .map_err(bad)?;
            let block = structure::parse_block(
                args.get("block")
                    .ok_or((400, "'block' is required".into()))?,
            )
            .map_err(bad)?;
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            let count = next.fill(from, to, block).map_err(bad)?;
            let mut result = next.info();
            result.insert("changed_cells", Json::Number(count as f64));
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_batch_edit" => {
            let id = arg_string(args, "id")?;
            let ops = args
                .get("operations")
                .and_then(Json::as_array)
                .ok_or((400, "'operations' must be an array".into()))?;
            if ops.is_empty() || ops.len() > 256 {
                return Err((422, "operations must contain 1..256 edits".into()));
            }
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            let mut spent = 0usize;
            let mut summaries = Vec::new();
            for (i, op) in ops.iter().enumerate() {
                let kind =
                    arg_string(op, "op").map_err(|e| (422, format!("operation {i}: {}", e.1)))?;
                let changed = match kind.as_str() {
                    "set_block" => {
                        let pos = structure::json_coord(
                            op.get("position")
                                .ok_or((422, format!("operation {i}: missing position")))?,
                            "position",
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        let block = structure::parse_block(
                            op.get("block")
                                .ok_or((422, format!("operation {i}: missing block")))?,
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        spent += 1;
                        if spent > 4_000_000 {
                            return Err((422, "batch exceeds 4,000,000 cell-work budget".into()));
                        }
                        next.set_block(pos, block)
                            .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        1
                    }
                    "fill" => {
                        let from = structure::json_coord(
                            op.get("from")
                                .ok_or((422, format!("operation {i}: missing from")))?,
                            "from",
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        let to = structure::json_coord(
                            op.get("to")
                                .ok_or((422, format!("operation {i}: missing to")))?,
                            "to",
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        let block = structure::parse_block(
                            op.get("block")
                                .ok_or((422, format!("operation {i}: missing block")))?,
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        let cost = (0..3)
                            .map(|axis| to[axis].saturating_sub(from[axis]).saturating_add(1))
                            .product::<usize>();
                        spent = spent.saturating_add(cost);
                        if spent > 4_000_000 {
                            return Err((422, "batch exceeds 4,000,000 cell-work budget".into()));
                        }
                        next.fill(from, to, block)
                            .map_err(|e| (422, format!("operation {i}: {e}")))?
                    }
                    "replace" => {
                        let from = arg_string(op, "from_block")
                            .map_err(|e| (422, format!("operation {i}: {}", e.1)))?;
                        let block = structure::parse_block(
                            op.get("block")
                                .ok_or((422, format!("operation {i}: missing block")))?,
                        )
                        .map_err(|e| (422, format!("operation {i}: {e}")))?;
                        spent = spent.saturating_add(next.blocks.len());
                        if spent > 4_000_000 {
                            return Err((422, "batch exceeds 4,000,000 cell-work budget".into()));
                        }
                        next.replace(&from, block)
                            .map_err(|e| (422, format!("operation {i}: {e}")))?
                    }
                    _ => {
                        return Err((
                            422,
                            format!("operation {i}: op must be set_block, fill, or replace"),
                        ))
                    }
                };
                let mut row = Json::object();
                row.insert("index", Json::Number(i as f64));
                row.insert("op", Json::String(kind));
                row.insert("changed_cells", Json::Number(changed as f64));
                summaries.push(row);
            }
            let mut result = next.info();
            result.insert("operations", Json::Array(summaries));
            result.insert("cell_work", Json::Number(spent as f64));
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_replace" => {
            let id = arg_string(args, "id")?;
            let from = arg_string(args, "from_block")?;
            let block = structure::parse_block(
                args.get("block")
                    .ok_or((400, "'block' is required".into()))?,
            )
            .map_err(bad)?;
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            let count = next.replace(&from, block).map_err(bad)?;
            let mut result = next.info();
            result.insert("replaced_cells", Json::Number(count as f64));
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_transform" => {
            let id = arg_string(args, "id")?;
            let raw_rot = args
                .get("rotation_degrees")
                .and_then(Json::as_i64)
                .ok_or((400, "'rotation_degrees' integer required".into()))?;
            if ![0, 90, 180, 270].contains(&raw_rot) {
                return Err((422, "rotation_degrees must be 0, 90, 180, or 270".into()));
            }
            let rot = raw_rot as i32;
            let mirror = optional_string(args, "mirror");
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            next.transform(rot, mirror.as_deref()).map_err(bad)?;
            let result = next.info();
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_resize" => {
            let id = arg_string(args, "id")?;
            let size = structure::json_coord(
                args.get("size").ok_or((400, "'size' is required".into()))?,
                "size",
            )
            .map_err(bad)?;
            let confirm = args
                .get("confirm_truncate")
                .and_then(Json::as_bool)
                .unwrap_or(false);
            let p = project_mut(state, &id)?;
            let mut next = p.structure.clone();
            next.resize(size, confirm).map_err(|e| (409, e))?;
            let result = next.info();
            push_undo(p);
            p.structure = next;
            Ok(result)
        }
        "structure_undo" => {
            let id = arg_string(args, "id")?;
            let p = project_mut(state, &id)?;
            let old = p
                .undo
                .pop()
                .ok_or((409, "there is no structure edit to undo".into()))?;
            p.structure = old;
            Ok(p.structure.info())
        }
        "structure_slice" => {
            let id = arg_string(args, "id")?;
            let y = args
                .get("y")
                .and_then(Json::as_i64)
                .ok_or((400, "'y' integer required".into()))?;
            if y < 0 {
                return Err((400, "'y' must be non-negative".into()));
            }
            let limit = args
                .get("limit")
                .and_then(Json::as_i64)
                .unwrap_or(10000)
                .clamp(1, 20000) as usize;
            project(state, &id)?
                .structure
                .slice(y as usize, limit)
                .map_err(bad)
        }
        "structure_preview_html" => {
            let id = arg_string(args, "id")?;
            let structure = project(state, &id)?.structure.clone();
            let stem =
                safe_stem(&optional_string(args, "file_name").unwrap_or_else(|| id.clone()))?;
            let nbt_bytes = structure.to_mcstructure().map_err(bad)?;
            let exports = state.root.join("data/exports");
            let pack_path = make_pack(&exports, &stem, &structure, false)?;
            let addon_path = match make_pack(&exports, &stem, &structure, true) {
                Ok(p) => p,
                Err(e) => {
                    let _ = fs::remove_file(&pack_path);
                    return Err(e);
                }
            };
            let pack =
                fs::read(&pack_path).map_err(|e| (500, format!("read generated mcpack: {e}")));
            let addon =
                fs::read(&addon_path).map_err(|e| (500, format!("read generated mcaddon: {e}")));
            let _ = fs::remove_file(&pack_path);
            let _ = fs::remove_file(&addon_path);
            let pack = pack?;
            let addon = addon?;
            let html =
                crate::preview::render_html(&structure, &nbt_bytes, &pack, &addon).map_err(bad)?;
            let dir = state.root.join("data/previews");
            let path = unique_path(&dir, &stem, "html");
            write_new(&path, html.as_bytes())?;
            let rel = path
                .strip_prefix(&state.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mut out = Json::object();
            out.insert("id", Json::String(id));
            out.insert("format", Json::String("standalone-html".into()));
            out.insert("path", Json::String(rel));
            out.insert("bytes", Json::Number(html.len() as f64));
            out.insert("contains_downloads", Json::Bool(true));
            out.insert(
                "download_formats",
                Json::Array(vec![
                    Json::String("mcstructure".into()),
                    Json::String("mcpack".into()),
                    Json::String("mcaddon".into()),
                ]),
            );
            out.insert("network_required", Json::Bool(false));
            Ok(out)
        }
        "structure_export" => {
            let id = arg_string(args, "id")?;
            let format = arg_string(args, "format")?;
            let s = project(state, &id)?.structure.clone();
            let exports = state.root.join("data/exports");
            let base = optional_string(args, "file_name").unwrap_or_else(|| id.clone());
            let stem = safe_stem(&base)?;
            let path = match format.as_str() {
                "mcstructure" => {
                    let bytes = s.to_mcstructure().map_err(bad)?;
                    let dest = unique_path(&exports, &stem, "mcstructure");
                    write_new(&dest, &bytes)?;
                    dest
                }
                "mcpack" => make_pack(&exports, &stem, &s, false)?,
                "mcaddon" => make_pack(&exports, &stem, &s, true)?,
                _ => {
                    return Err((
                        400,
                        "format must be 'mcstructure', 'mcpack', or 'mcaddon'".into(),
                    ))
                }
            };
            let rel = path
                .strip_prefix(&state.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mut out = Json::object();
            out.insert("id", Json::String(id));
            out.insert("format", Json::String(format));
            out.insert("path", Json::String(rel.clone()));
            out.insert(
                "download_url",
                Json::String(format!(
                    "/files/{}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )),
            );
            out.insert(
                "bytes",
                Json::Number(fs::metadata(&path).map(|m| m.len()).unwrap_or(0) as f64),
            );
            out.insert("overwrote_existing", Json::Bool(false));
            Ok(out)
        }
        "structure_export_natural_zip" => {
            let id = arg_string(args, "id")?;
            let tags = args
                .get("biome_tags")
                .and_then(Json::as_array)
                .ok_or((
                    400,
                    "'biome_tags' must be a non-empty array of biome tags; ask the user which biomes to target"
                        .into(),
                ))?;
            let tags: Vec<String> = tags
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or((400, "each biome_tags item must be a string".into()))
                })
                .collect::<Result<_, _>>()?;
            let placement = arg_string(args, "placement")?;
            let denominator = args
                .get("rarity_denominator")
                .and_then(Json::as_i64)
                .ok_or((
                400,
                "'rarity_denominator' integer required; ask the user how rare placement should be"
                    .into(),
            ))?;
            let s = project(state, &id)?.structure.clone();
            let exports = state.root.join("data/exports");
            let stem =
                safe_stem(&optional_string(args, "file_name").unwrap_or_else(|| id.clone()))?;
            let path = make_natural_spawn_zip(&exports, &stem, &s, &tags, &placement, denominator)?;
            let rel = path
                .strip_prefix(&state.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mut out = Json::object();
            out.insert("id", Json::String(id));
            out.insert("format", Json::String("zip".into()));
            out.insert("path", Json::String(rel));
            out.insert(
                "download_url",
                Json::String(format!(
                    "/files/{}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )),
            );
            out.insert(
                "bytes",
                Json::Number(fs::metadata(&path).map(|m| m.len()).unwrap_or(0) as f64),
            );
            out.insert("overwrote_existing", Json::Bool(false));
            out.insert(
                "contains_standalone_mcstructure_download",
                Json::Bool(false),
            );
            out.insert(
                "package_contents",
                Json::Array(vec![
                    Json::String("behavior-pack manifest".into()),
                    Json::String("structures/<namespace>/<name>.mcstructure".into()),
                    Json::String("features/<name>.json".into()),
                    Json::String("feature_rules/<name>.json".into()),
                    Json::String("README.txt".into()),
                ]),
            );
            Ok(out)
        }
        _ => Err((
            404,
            format!("unknown tool '{name}'; inspect GET /api/tools before calling tools"),
        )),
    }
}
fn project<'a>(state: &'a AppState, id: &str) -> Result<&'a Project, (u16, String)> {
    state.projects.get(id).ok_or((
        404,
        format!("structure '{id}' is not loaded; use structure_list or structure_import"),
    ))
}
fn project_mut<'a>(state: &'a mut AppState, id: &str) -> Result<&'a mut Project, (u16, String)> {
    state.projects.get_mut(id).ok_or((
        404,
        format!("structure '{id}' is not loaded; use structure_list or structure_import"),
    ))
}
fn push_undo(project: &mut Project) {
    const MAX_SNAPSHOT_CELLS: usize = 4_000_000;
    project.undo.push(project.structure.clone());
    while project.undo.iter().map(|s| s.blocks.len()).sum::<usize>() > MAX_SNAPSHOT_CELLS
        && project.undo.len() > 1
    {
        project.undo.remove(0);
    }
}
fn bad(e: String) -> (u16, String) {
    (422, e)
}
fn arg_string(a: &Json, key: &str) -> Result<String, (u16, String)> {
    a.get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or((400, format!("'{key}'' must be a string")))
}
fn optional_string(a: &Json, key: &str) -> Option<String> {
    a.get(key).and_then(Json::as_str).map(str::to_string)
}
fn validate_id(id: &str) -> Result<(), (u16, String)> {
    if id.is_empty()
        || id.len() > 64
        || id
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    {
        Err((
            400,
            "id must contain only ASCII letters, digits, '_' or '-' and be 1..64 characters".into(),
        ))
    } else {
        Ok(())
    }
}
fn safe_stem(s: &str) -> Result<String, (u16, String)> {
    let raw = s.trim();
    if raw.is_empty()
        || raw.len() > 96
        || raw
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
        || raw == "."
        || raw == ".."
    {
        return Err((
            400,
            "file_name must use only ASCII letters, digits, '.', '_' or '-' (1..96 chars)".into(),
        ));
    }
    Ok(raw.into())
}
fn confined_existing_path(root: &Path, input: &str) -> Result<PathBuf, (u16, String)> {
    let path = Path::new(input);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let canonical = joined
        .canonicalize()
        .map_err(|e| (400, format!("import path not found: {e}")))?;
    let root = root.canonicalize().map_err(|e| (500, e.to_string()))?;
    if !canonical.starts_with(&root) {
        return Err((
            403,
            "import is restricted to files under the project workspace".into(),
        ));
    }
    if !canonical.is_file() {
        return Err((400, "import path must be a file".into()));
    }
    Ok(canonical)
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), (u16, String)> {
    use std::fs::OpenOptions;
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| (409, format!("refusing to overwrite existing export: {e}")))?;
    f.write_all(bytes)
        .map_err(|e| (500, format!("write export: {e}")))?;
    f.sync_all()
        .map_err(|e| (500, format!("flush export: {e}")))?;
    Ok(())
}
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    loop {
        let n = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let p = dir.join(format!("{stem}-{t:x}-{n:x}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
}
fn make_pack(
    exports: &Path,
    stem: &str,
    s: &Structure,
    addon: bool,
) -> Result<PathBuf, (u16, String)> {
    let data = s.to_mcstructure().map_err(bad)?;
    let path = unique_path(exports, stem, if addon { "mcaddon" } else { "mcpack" });
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = exports.join(format!(
        ".stage-{nonce:x}-{}",
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&temp).map_err(|e| (500, format!("create staging directory: {e}")))?;
    let result = (|| {
        if addon {
            let bp = temp.join("Behavior");
            write_pack_folder(&bp, &s.name, &data)?;
            let bp_file = temp.join("behavior.mcpack");
            zip_dir(&bp, &bp_file)?;
            let output = Command::new("zip")
                .args([
                    "-q",
                    "-j",
                    path.to_str().ok_or((500, "non-UTF8 output path".into()))?,
                    bp_file
                        .to_str()
                        .ok_or((500, "non-UTF8 package path".into()))?,
                ])
                .output()
                .map_err(|e| {
                    (
                        500,
                        format!("zip is required to create .mcaddon archives: {e}"),
                    )
                })?;
            if !output.status.success() {
                return Err((
                    500,
                    format!(
                        "zip .mcaddon failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ),
                ));
            }
        } else {
            write_pack_folder(&temp.join("pack"), &s.name, &data)?;
            zip_dir(&temp.join("pack"), &path)?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&temp);
    if let Err(e) = result {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}
fn write_pack_folder(
    folder: &Path,
    name: &str,
    structure_bytes: &[u8],
) -> Result<(), (u16, String)> {
    let component = pack_structure_component(name);
    let structures = folder.join("structures/blockbenchstructure");
    fs::create_dir_all(&structures).map_err(|e| (500, e.to_string()))?;
    if !structure_bytes.is_empty() {
        let file_name = format!("{component}.mcstructure");
        fs::write(structures.join(file_name), structure_bytes)
            .map_err(|e| (500, format!("write mcstructure into pack: {e}")))?;
    }

    let mut header = Json::object();
    header.insert("name", Json::String(name.to_string()));
    header.insert(
        "description",
        Json::String("Behavior pack generated by BlockBenchStructure".into()),
    );
    header.insert("uuid", Json::String(uuid()));
    header.insert(
        "version",
        Json::Array(vec![
            Json::Number(1.0),
            Json::Number(0.0),
            Json::Number(0.0),
        ]),
    );
    header.insert(
        "min_engine_version",
        Json::Array(vec![
            Json::Number(1.0),
            Json::Number(20.0),
            Json::Number(0.0),
        ]),
    );

    let mut module = Json::object();
    module.insert("type", Json::String("data".into()));
    module.insert("uuid", Json::String(uuid()));
    module.insert(
        "version",
        Json::Array(vec![
            Json::Number(1.0),
            Json::Number(0.0),
            Json::Number(0.0),
        ]),
    );

    let mut manifest = Json::object();
    manifest.insert("format_version", Json::Number(2.0));
    manifest.insert("header", header);
    manifest.insert("modules", Json::Array(vec![module]));
    fs::write(
        folder.join("manifest.json"),
        format!("{}\n", manifest.stringify()),
    )
    .map_err(|e| (500, format!("write pack manifest: {e}")))?;
    Ok(())
}
fn zip_dir(folder: &Path, output: &Path) -> Result<(), (u16, String)> {
    let out = Command::new("zip")
        .args([
            "-q",
            "-r",
            output
                .to_str()
                .ok_or((500, "non-UTF8 output path".into()))?,
            ".",
        ])
        .current_dir(folder)
        .output()
        .map_err(|e| {
            (
                500,
                format!("zip is required to create .mcpack archives: {e}"),
            )
        })?;
    if !out.status.success() {
        return Err((
            500,
            format!("zip failed: {}", String::from_utf8_lossy(&out.stderr)),
        ));
    }
    Ok(())
}
fn uuid() -> String {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        ^ NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let a = n as u32;
    let b = (n >> 32) as u16;
    let c = (((n >> 48) as u16) & 0x0fff) | 0x4000;
    let variant = ((n.rotate_left(13) as u16) & 0x3fff) | 0x8000;
    format!(
        "{a:08x}-{b:04x}-{c:04x}-{variant:04x}-{:012x}",
        n.rotate_right(7) & 0xffffffffffff
    )
}
fn pack_structure_component(s: &str) -> String {
    let value = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    if value.is_empty() {
        "structure".into()
    } else {
        value
    }
}
fn serve_file(path: &str, shared: &Shared) -> HttpResult {
    let file_name = &path[7..];
    if file_name.is_empty()
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
    {
        return Err((400, "invalid file name".into()));
    }
    let state = shared
        .lock()
        .map_err(|_| (500, "project state lock poisoned".into()))?;
    let full = state.root.join("data/exports").join(file_name);
    let canonical = full
        .canonicalize()
        .map_err(|_| (404, "export not found".into()))?;
    if !canonical.starts_with(
        state
            .root
            .join("data/exports")
            .canonicalize()
            .unwrap_or_else(|_| state.root.join("data/exports")),
    ) {
        return Err((403, "file is outside export directory".into()));
    }
    let body = fs::read(&canonical).map_err(|e| (404, e.to_string()))?;
    let filename = canonical
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let typ = if filename.ends_with(".mcstructure") {
        "application/octet-stream"
    } else {
        "application/zip"
    };
    Ok((
        200,
        typ.into(),
        body,
        vec![(
            "Content-Disposition".into(),
            format!("attachment; filename=\"{filename}\""),
        )],
    ))
}
fn make_natural_spawn_zip(
    exports: &Path,
    stem: &str,
    s: &Structure,
    biome_tags: &[String],
    placement: &str,
    rarity_denominator: i64,
) -> Result<PathBuf, (u16, String)> {
    if biome_tags.is_empty() || biome_tags.len() > 32 {
        return Err((422, "biome_tags must contain 1..32 biome tags".into()));
    }
    let mut tags = Vec::with_capacity(biome_tags.len());
    for tag in biome_tags {
        let candidate = tag.trim().to_ascii_lowercase();
        let normalized = candidate
            .strip_prefix("minecraft:")
            .unwrap_or(&candidate)
            .to_string();
        if normalized.is_empty()
            || normalized.len() > 64
            || normalized
                .chars()
                .any(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        {
            return Err((422,format!("invalid biome tag '{tag}'; use Bedrock biome tags such as overworld, plains, forest, or desert (a minecraft: prefix is optional)")));
        }
        if !tags.contains(&normalized) {
            tags.push(normalized);
        }
    }
    if !["surface", "underground", "underwater"].contains(&placement) {
        return Err((
            422,
            "placement must be 'surface', 'underground', or 'underwater'".into(),
        ));
    }
    if !(1..=1_000_000).contains(&rarity_denominator) {
        return Err((422,"rarity_denominator must be from 1 through 1,000,000 (chance is 1 in N per scatter attempt)".into()));
    }
    let component = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let component = if component.is_empty() {
        "structure".to_string()
    } else {
        component
    };
    let path = unique_path(exports, stem, "zip");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = exports.join(format!(
        ".stage-worldgen-{nonce:x}-{}",
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&temp).map_err(|e| (500, format!("create staging directory: {e}")))?;
    let result = (|| {
        let pack = temp.join("behavior-pack");
        write_pack_folder(&pack, &s.name, &[])?;
        let structure_dir = pack.join("structures/blockbenchstructure");
        fs::create_dir_all(&structure_dir)
            .map_err(|e| (500, format!("create structures directory: {e}")))?;
        let data = s.to_mcstructure().map_err(bad)?;
        fs::write(structure_dir.join(format!("{component}.mcstructure")), data)
            .map_err(|e| (500, format!("write structure into ZIP: {e}")))?;
        let feature_dir = pack.join("features");
        let rules_dir = pack.join("feature_rules");
        fs::create_dir_all(&feature_dir)
            .map_err(|e| (500, format!("create features directory: {e}")))?;
        fs::create_dir_all(&rules_dir)
            .map_err(|e| (500, format!("create feature_rules directory: {e}")))?;
        let feature = natural_feature_json(&component, placement);
        let rules = natural_feature_rules_json(&component, &tags, placement, rarity_denominator);
        let feature_bytes = feature.stringify();
        let rules_bytes = rules.stringify();
        fs::write(feature_dir.join(format!("{component}.json")), feature_bytes)
            .map_err(|e| (500, format!("write feature JSON: {e}")))?;
        fs::write(rules_dir.join(format!("{component}.json")), rules_bytes)
            .map_err(|e| (500, format!("write feature rule JSON: {e}")))?;
        let readme = format!(
            concat!(
                "Natural-spawning Bedrock behavior pack\n\n",
                "Import instructions: zip the contents of this folder as a .mcpack, or copy this folder into the development_behavior_packs directory. Enable the behavior pack in a world and generate new chunks.\n\n",
                "Placement: {}\n",
                "Biome tags: {}\n",
                "Scatter chance: 1 in {} per feature scatter attempt. Actual frequency varies with biome coverage and Bedrock world generation.\n\n",
                "This package contains the .mcstructure as an internal pack asset; it is not provided as a separate .mcstructure download. In-game compatibility has not been verified by this generator.\n"
            ),
            placement,
            tags.join(", "),
            rarity_denominator
        );
        fs::write(pack.join("README.txt"), readme)
            .map_err(|e| (500, format!("write pack README: {e}")))?;
        zip_dir(&pack, &path)
    })();
    let _ = fs::remove_dir_all(&temp);
    if let Err(e) = result {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}
fn natural_feature_json(name: &str, placement: &str) -> Json {
    let mut feature = Json::object();
    feature.insert("format_version", Json::String("1.13.0".into()));
    let mut desc = Json::object();
    desc.insert(
        "identifier",
        Json::String(format!("blockbenchstructure:{name}_feature")),
    );
    let mut body = Json::object();
    body.insert("description", desc);
    body.insert(
        "structure_name",
        Json::String(format!("blockbenchstructure:{name}")),
    );
    body.insert("facing_direction", Json::String("random".into()));
    let mut constraints = Json::object();
    if placement == "surface" || placement == "underwater" {
        constraints.insert("grounded", Json::object());
    }
    if placement == "surface" {
        constraints.insert("unburied", Json::object());
    }
    let allowed: &[&str] = match placement {
        "surface" => &[
            "minecraft:air",
            "minecraft:grass_block",
            "minecraft:dirt",
            "minecraft:stone",
            "minecraft:sand",
            "minecraft:gravel",
        ],
        "underwater" => &[
            "minecraft:air",
            "minecraft:water",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:sand",
            "minecraft:gravel",
        ],
        _ => &[
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:deepslate",
            "minecraft:granite",
            "minecraft:andesite",
            "minecraft:diorite",
        ],
    };
    let mut intersection = Json::object();
    intersection.insert(
        "block_allowlist",
        Json::Array(allowed.iter().map(|v| Json::String((*v).into())).collect()),
    );
    constraints.insert("block_intersection", intersection);
    body.insert("constraints", constraints);
    feature.insert("minecraft:structure_template_feature", body);
    feature
}
fn natural_feature_rules_json(
    name: &str,
    tags: &[String],
    placement: &str,
    rarity_denominator: i64,
) -> Json {
    let mut rules = Json::object();
    rules.insert("format_version", Json::String("1.13.0".into()));
    let mut description = Json::object();
    description.insert(
        "identifier",
        Json::String(format!("blockbenchstructure:{name}_rule")),
    );
    description.insert(
        "places_feature",
        Json::String(format!("blockbenchstructure:{name}_feature")),
    );
    let mut biome_alternatives = Vec::new();
    for tag in tags {
        let mut test = Json::object();
        test.insert("test", Json::String("has_biome_tag".into()));
        test.insert("operator", Json::String("==".into()));
        test.insert("value", Json::String(tag.clone()));
        biome_alternatives.push(test);
    }
    let mut any = Json::object();
    any.insert("any_of", Json::Array(biome_alternatives));
    let mut conditions = Json::object();
    conditions.insert(
        "placement_pass",
        Json::String(
            if placement == "underground" {
                "underground_pass"
            } else {
                "surface_pass"
            }
            .into(),
        ),
    );
    conditions.insert("minecraft:biome_filter", Json::Array(vec![any]));
    let y = match placement {
        "underground" => "query.heightmap(variable.worldx, variable.worldz) - 16",
        "underwater" => "query.heightmap(variable.worldx, variable.worldz) - 1",
        _ => "query.heightmap(variable.worldx, variable.worldz)",
    };
    let mut distribution = Json::object();
    distribution.insert("iterations", Json::Number(1.0));
    let mut chance = Json::object();
    chance.insert("numerator", Json::Number(1.0));
    chance.insert("denominator", Json::Number(rarity_denominator as f64));
    distribution.insert("scatter_chance", chance);
    let uniform = |from: i64, to: i64| {
        let mut d = Json::object();
        d.insert("distribution", Json::String("uniform".into()));
        d.insert(
            "extent",
            Json::Array(vec![Json::Number(from as f64), Json::Number(to as f64)]),
        );
        d
    };
    distribution.insert("x", uniform(0, 16));
    distribution.insert("y", Json::String(y.into()));
    distribution.insert("z", uniform(0, 16));
    let mut description_rules = Json::object();
    description_rules.insert("description", description);
    description_rules.insert("conditions", conditions);
    description_rules.insert("distribution", distribution);
    rules.insert("minecraft:feature_rules", description_rules);
    rules
}

fn common_blocks() -> Vec<&'static str> {
    vec![
        "minecraft:air",
        "minecraft:stone",
        "minecraft:granite",
        "minecraft:diorite",
        "minecraft:andesite",
        "minecraft:deepslate",
        "minecraft:cobblestone",
        "minecraft:bedrock",
        "minecraft:dirt",
        "minecraft:coarse_dirt",
        "minecraft:grass_block",
        "minecraft:grass",
        "minecraft:sand",
        "minecraft:red_sand",
        "minecraft:gravel",
        "minecraft:oak_planks",
        "minecraft:spruce_planks",
        "minecraft:birch_planks",
        "minecraft:jungle_planks",
        "minecraft:acacia_planks",
        "minecraft:dark_oak_planks",
        "minecraft:mangrove_planks",
        "minecraft:cherry_planks",
        "minecraft:bamboo_planks",
        "minecraft:oak_log",
        "minecraft:spruce_log",
        "minecraft:birch_log",
        "minecraft:jungle_log",
        "minecraft:acacia_log",
        "minecraft:dark_oak_log",
        "minecraft:oak_leaves",
        "minecraft:glass",
        "minecraft:white_wool",
        "minecraft:orange_wool",
        "minecraft:magenta_wool",
        "minecraft:light_blue_wool",
        "minecraft:yellow_wool",
        "minecraft:lime_wool",
        "minecraft:pink_wool",
        "minecraft:gray_wool",
        "minecraft:light_gray_wool",
        "minecraft:cyan_wool",
        "minecraft:purple_wool",
        "minecraft:blue_wool",
        "minecraft:brown_wool",
        "minecraft:green_wool",
        "minecraft:red_wool",
        "minecraft:black_wool",
        "minecraft:torch",
        "minecraft:lantern",
        "minecraft:sea_lantern",
        "minecraft:glowstone",
        "minecraft:bricks",
        "minecraft:stone_bricks",
        "minecraft:quartz_block",
        "minecraft:iron_block",
        "minecraft:gold_block",
        "minecraft:diamond_block",
        "minecraft:emerald_block",
        "minecraft:water",
        "minecraft:lava",
        "minecraft:oak_stairs",
        "minecraft:stone_brick_stairs",
        "minecraft:oak_slab",
        "minecraft:oak_fence",
        "minecraft:oak_door",
        "minecraft:oak_trapdoor",
        "minecraft:chest",
        "minecraft:barrel",
        "minecraft:furnace",
        "minecraft:crafting_table",
        "minecraft:glass_pane",
        "minecraft:ladder",
        "minecraft:flower_pot",
        "minecraft:bookshelf",
        "minecraft:obsidian",
        "minecraft:packed_ice",
        "minecraft:snow_block",
        "minecraft:clay",
        "minecraft:terracotta",
        "minecraft:white_concrete",
        "minecraft:red_concrete",
        "minecraft:blue_concrete",
        "minecraft:white_concrete_powder",
        "minecraft:sea_pickle",
        "minecraft:coral_block",
        "minecraft:prismarine",
        "minecraft:amethyst_block",
        "minecraft:copper_block",
        "minecraft:trial_spawner",
        "minecraft:crafter",
    ]
}

fn field_schema(field: &str) -> Json {
    let mut out = Json::object();
    match field {
        "block" => {
            let mut text = Json::object();
            text.insert("type", Json::String("string".into()));
            let mut name = Json::object();
            name.insert("type", Json::String("string".into()));
            let mut states = Json::object();
            states.insert("type", Json::String("object".into()));
            states.insert("additionalProperties", Json::Bool(true));
            let mut props = Json::object();
            props.insert("name", name);
            props.insert("states", states);
            let mut req = Json::array();
            req.push(Json::String("name".into()));
            let mut obj = Json::object();
            obj.insert("type", Json::String("object".into()));
            obj.insert("properties", props);
            obj.insert("required", req);
            let mut variants = Json::array();
            variants.push(text);
            variants.push(obj);
            out.insert("anyOf", variants);
        }
        "size" | "position" | "from" | "to" => {
            out.insert("type", Json::String("array".into()));
            let mut item = Json::object();
            item.insert("type", Json::String("integer".into()));
            item.insert("minimum", Json::Number(0.0));
            item.insert("maximum", Json::Number(512.0));
            out.insert("items", item);
            out.insert("minItems", Json::Number(3.0));
            out.insert("maxItems", Json::Number(3.0));
        }
        "operations" => {
            out.insert("type", Json::String("array".into()));
            let mut item = Json::object();
            item.insert("type", Json::String("object".into()));
            item.insert("required", Json::Array(vec![Json::String("op".into())]));
            item.insert("additionalProperties", Json::Bool(true));
            out.insert("items", item);
            out.insert("minItems", Json::Number(1.0));
            out.insert("maxItems", Json::Number(256.0));
        }
        "biome_tags" => {
            out.insert("type", Json::String("array".into()));
            let mut item = Json::object();
            item.insert("type", Json::String("string".into()));
            out.insert("items", item);
            out.insert("minItems", Json::Number(1.0));
            out.insert("maxItems", Json::Number(32.0));
        }
        "placement" => {
            out.insert("type", Json::String("string".into()));
            out.insert(
                "enum",
                Json::Array(vec![
                    Json::String("surface".into()),
                    Json::String("underground".into()),
                    Json::String("underwater".into()),
                ]),
            );
        }
        "rarity_denominator" => {
            out.insert("type", Json::String("integer".into()));
            out.insert("minimum", Json::Number(1.0));
            out.insert("maximum", Json::Number(1000000.0));
        }
        "rotation_degrees" => {
            out.insert("type", Json::String("integer".into()));
            out.insert(
                "enum",
                Json::Array(vec![
                    Json::Number(0.0),
                    Json::Number(90.0),
                    Json::Number(180.0),
                    Json::Number(270.0),
                ]),
            );
        }
        "y" | "limit" => {
            out.insert("type", Json::String("integer".into()));
            out.insert("minimum", Json::Number(0.0));
        }
        "confirm_truncate" => {
            out.insert("type", Json::String("boolean".into()));
        }
        _ => {
            out.insert("type", Json::String("string".into()));
            if field == "format" {
                out.insert(
                    "enum",
                    Json::Array(vec![
                        Json::String("mcstructure".into()),
                        Json::String("mcpack".into()),
                        Json::String("mcaddon".into()),
                    ]),
                );
            }
        }
    }
    out
}
fn tool_catalog() -> Json {
    let defs: &[ToolDefinition] = &[
        (
            "structure_list",
            "List structures loaded in this server process.",
            &[],
        ),
        (
            "structure_create",
            "Create an empty Bedrock structure with an air palette.",
            &[
                ("id", "Stable local id; ASCII letters, digits, underscore, hyphen.", true),
                ("size", "Dimensions [x,y,z], each 1..512 and volume at most 2,000,000.", true),
                ("name", "Optional display name.", false),
            ],
        ),
        (
            "structure_import",
            "Load a .mcstructure file from inside the workspace. Absolute paths outside the workspace are refused.",
            &[
                ("path", "Workspace-relative or workspace-contained file path.", true),
                ("id", "Optional local id; defaults to file name.", false),
                ("name", "Optional display name.", false),
            ],
        ),
        (
            "structure_info",
            "Get size, palette, per-block counts and entity count.",
            &[("id", "Loaded structure id.", true)],
        ),
        (
            "structure_get_block",
            "Inspect the block state at a single zero-based coordinate.",
            &[
                ("id", "Loaded structure id.", true),
                ("position", "[x,y,z] zero-based coordinate.", true),
            ],
        ),
        (
            "block_palette_search",
            "Search a curated common Bedrock block catalog and optionally the loaded structure palette. The catalog is intentionally not claimed to be complete.",
            &[
                ("query", "Optional case-insensitive substring.", false),
                ("id", "Optional structure id to include its palette entries.", false),
            ],
        ),
        (
            "structure_set_block",
            "Set one cell. All edits have undo snapshots.",
            &[
                ("id", "Loaded structure id.", true),
                ("position", "[x,y,z] zero-based.", true),
                ("block", "Namespaced block id string or {name,states} object.", true),
            ],
        ),
        (
            "structure_fill",
            "Fill an inclusive cuboid. All coordinates must be in bounds.",
            &[
                ("id", "Loaded structure id.", true),
                ("from", "Inclusive [x,y,z] minimum corner.", true),
                ("to", "Inclusive [x,y,z] maximum corner.", true),
                ("block", "Namespaced block id string or {name,states} object.", true),
            ],
        ),
        (
            "structure_batch_edit",
            "Apply a small atomic sequence of set_block, fill, and replace operations. Any invalid operation rejects the whole batch; one undo reverses it. At most 256 operations and 4,000,000 cells of work.",
            &[
                ("id", "Loaded structure id.", true),
                ("operations", "Ordered array of edit objects. Each has op plus the fields required by that edit.", true),
            ],
        ),
        (
            "structure_replace",
            "Replace every matching block id with a new block state.",
            &[
                ("id", "Loaded structure id.", true),
                ("from_block", "Exact namespaced block id.", true),
                ("block", "Replacement block id string or {name,states} object.", true),
            ],
        ),
        (
            "structure_transform",
            "Rotate around Y (0/90/180/270 degrees), optionally mirror x or z. Block-position NBT is remapped. Structures containing entities are refused rather than moved incorrectly. Undo is available.",
            &[
                ("id", "Loaded structure id.", true),
                ("rotation_degrees", "0, 90, 180 or 270.", true),
                ("mirror", "Optional 'x' or 'z'.", false),
            ],
        ),
        (
            "structure_resize",
            "Resize, preserving the origin corner. Structures containing entities are refused. If non-air blocks, liquids, or block-position data would be discarded, first inspect the result and retry with confirm_truncate=true only after approval.",
            &[
                ("id", "Loaded structure id.", true),
                ("size", "New dimensions [x,y,z].", true),
                ("confirm_truncate", "Explicit confirmation for truncating non-air cells/liquids.", false),
            ],
        ),
        (
            "structure_undo",
            "Undo the latest edit or transform (up to 64 edits).",
            &[("id", "Loaded structure id.", true)],
        ),
        (
            "structure_slice",
            "Read one horizontal y layer; returns up to 20,000 x/z cells.",
            &[
                ("id", "Loaded structure id.", true),
                ("y", "Zero-based layer.", true),
                ("limit", "Optional 1..20,000 output cell limit.", false),
            ],
        ),
        (
            "structure_preview_html",
            "Generate a standalone HTML WebGL2 texture preview with embedded download buttons for .mcstructure, .mcpack, and .mcaddon. Uses procedural pixel textures and GPU instancing; works offline and is opened directly, not served by this HTTP port. Caps: 50,000 visible blocks, 256 used block types, and 96 MiB HTML.",
            &[
                ("id", "Loaded structure id.", true),
                ("file_name", "Optional safe file name stem.", false),
            ],
        ),
        (
            "structure_export",
            "Export non-overwriting .mcstructure, .mcpack behavior pack, or .mcaddon containing a behavior pack. Pack structures use the namespaced structures/blockbenchstructure/<name>.mcstructure path. Files stay under data/exports and can be downloaded from the returned URL.",
            &[
                ("id", "Loaded structure id.", true),
                ("format", "mcstructure, mcpack or mcaddon.", true),
                ("file_name", "Optional safe filename stem.", false),
            ],
        ),
        (
            "structure_export_natural_zip",
            "Export a ZIP containing a behavior-pack manifest, embedded .mcstructure, feature JSON, feature-rule JSON, and install notes for natural world generation. Always ask the user for biome_tags, placement, and rarity_denominator before calling; this tool has no defaults. Biome tags are bare strings such as overworld, plains, forest, or desert; a minecraft: prefix is accepted and stripped. This is a ZIP source package, not a standalone .mcstructure download or a tested in-game import.",
            &[
                ("id", "Loaded structure id.", true),
                ("biome_tags", "One or more Bedrock biome tags selected by the user (for example overworld, plains, forest, desert). Accepts bare tags or minecraft:<tag>; the pack matches any listed tag.", true),
                ("placement", "User-selected placement: surface, underground, or underwater.", true),
                ("rarity_denominator", "User-selected denominator N for a 1-in-N scatter chance (1..1,000,000); actual frequency varies.", true),
                ("file_name", "Optional safe ZIP filename stem.", false),
            ],
        ),
    ];
    let tools: Vec<Json> = defs
        .iter()
        .map(|&(name, description, fields)| {
            let mut props = Json::object();
            let mut required = Json::array();
            for &(field, desc, req) in fields {
                let mut p = field_schema(field);
                p.insert("description", Json::String(desc.into()));
                props.insert(field, p);
                if req {
                    required.push(Json::String(field.into()));
                }
            }
            let mut schema = Json::object();
            schema.insert("type", Json::String("object".into()));
            schema.insert("properties", props);
            schema.insert("required", required);
            schema.insert("additionalProperties", Json::Bool(false));
            let mut o = Json::object();
            o.insert("name", Json::String(name.into()));
            o.insert("description", Json::String(description.into()));
            o.insert("input_schema", schema);
            o
        })
        .collect();
    let mut root = Json::object();
    root.insert("tools", Json::Array(tools));
    root.insert("count", Json::Number(17.0));
    root.insert(
        "call_endpoint",
        Json::String("POST /api/call {\"name\":\"tool_name\",\"arguments\":{...}}".into()),
    );
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_stems_reject_paths() {
        assert!(safe_stem("../hi").is_err());
        assert!(safe_stem("keep_this-1").is_ok());
    }

    #[test]
    fn schema_lists_expected_tools() {
        let catalog = tool_catalog();
        assert_eq!(catalog.get("count").and_then(Json::as_i64), Some(17));
        let tools = catalog.get("tools").and_then(Json::as_array).unwrap();
        assert!(tools
            .iter()
            .any(|tool| tool.get("name").and_then(Json::as_str)
                == Some("structure_export_natural_zip")));
    }

    #[test]
    fn batch_edit_is_atomic_and_undoable() {
        let mut state = AppState {
            root: PathBuf::from("."),
            projects: HashMap::new(),
        };
        let create = json::parse(r#"{"id":"atomic","size":[2,2,2]}"#).unwrap();
        execute(&mut state, "structure_create", &create).unwrap();
        let invalid = json::parse(r#"{"id":"atomic","operations":[{"op":"fill","from":[0,0,0],"to":[1,1,1],"block":"minecraft:stone"},{"op":"set_block","position":[8,0,0],"block":"minecraft:dirt"}]}"#).unwrap();
        assert!(execute(&mut state, "structure_batch_edit", &invalid).is_err());
        assert_eq!(
            project(&state, "atomic").unwrap().structure.palette[0].name,
            "minecraft:air"
        );
        let valid = json::parse(r#"{"id":"atomic","operations":[{"op":"fill","from":[0,0,0],"to":[1,1,1],"block":"minecraft:stone"},{"op":"set_block","position":[1,1,1],"block":"minecraft:dirt"}]}"#).unwrap();
        execute(&mut state, "structure_batch_edit", &valid).unwrap();
        assert_eq!(
            project(&state, "atomic").unwrap().structure.block_name(7),
            "minecraft:dirt"
        );
        execute(
            &mut state,
            "structure_undo",
            &json::parse(r#"{"id":"atomic"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(
            project(&state, "atomic").unwrap().structure.palette[0].name,
            "minecraft:air"
        );
    }

    fn raw_http_response(request: &str) -> String {
        raw_http_response_with_root(request, PathBuf::from("."))
    }

    fn raw_http_response_with_root(request: &str, root: PathBuf) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(AppState {
            root,
            projects: HashMap::new(),
        }));
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle(stream, state).unwrap();
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).unwrap();
        server.join().unwrap();
        String::from_utf8(response).unwrap()
    }

    #[test]
    fn http_layer_handles_health_errors_limits_and_origin_guard() {
        let health = raw_http_response(
            "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(health.starts_with("HTTP/1.1 200 OK"));

        let root = std::env::temp_dir().join(format!("blockbenchstructure-http-test-{}", uuid()));
        let export_dir = root.join("data/exports");
        fs::create_dir_all(&export_dir).unwrap();
        fs::write(export_dir.join("sample.zip"), b"zip!").unwrap();
        let served = raw_http_response_with_root(
            "GET /files/sample.zip HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            root.clone(),
        );
        assert!(served.starts_with("HTTP/1.1 200 OK"));
        assert!(served.ends_with("zip!"));
        let traversal = raw_http_response_with_root(
            "GET /files/../secret HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            root.clone(),
        );
        assert!(traversal.starts_with("HTTP/1.1 400 Bad Request"));
        let _ = fs::remove_dir_all(root);

        let malformed = raw_http_response("POST /api/call HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\nConnection: close\r\n\r\n{");
        assert!(malformed.starts_with("HTTP/1.1 400 Bad Request"));

        let oversized = raw_http_response(&format!("POST /api/call HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", MAX_BODY + 1));
        assert!(oversized.starts_with("HTTP/1.1 413 Payload Too Large"));

        let chunked = raw_http_response("POST /api/call HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
        assert!(chunked.starts_with("HTTP/1.1 501 Not Implemented"));

        let cross_origin = raw_http_response("POST /api/call HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\nContent-Type: text/plain\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert!(cross_origin.starts_with("HTTP/1.1 403 Forbidden"));
        assert!(!cross_origin
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"));
    }

    #[test]
    fn pack_uuids_have_rfc4122_v4_and_variant_bits() {
        for _ in 0..32 {
            let value = uuid();
            let groups: Vec<_> = value.split('-').collect();
            assert_eq!(groups.len(), 5);
            assert_eq!(groups[2].chars().next(), Some('4'));
            assert!(matches!(
                groups[3].chars().next().unwrap(),
                '8' | '9' | 'a' | 'b'
            ));
        }
    }

    #[test]
    fn mcstructure_bytes_match_a_golden_fixture() {
        let structure = Structure::new("golden".into(), "Golden".into(), [1, 1, 1]).unwrap();
        let bytes = structure.to_mcstructure().unwrap();
        let hex = bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        const GOLDEN_HEX: &str = "0a0000030e00666f726d61745f76657273696f6e0100000009040073697a6503030000000100000001000000010000000a0900737472756374757265090d00626c6f636b5f696e64696365730b02000000010000000000000001000000ffffffff0a1300626c6f636b5f706f736974696f6e5f6461746100090800656e7469746965730a000000000a070070616c657474650a070064656661756c74090d00626c6f636b5f70616c657474650a010000000804006e616d650d006d696e6563726166743a6169720a06007374617465730003070076657273696f6e213c15010000000000";
        assert_eq!(hex, GOLDEN_HEX);
    }

    #[test]
    fn regular_pack_and_addon_use_namespaced_structure_and_no_empty_resource_pack() {
        let root = std::env::temp_dir().join(format!("blockbenchstructure-pack-test-{}", uuid()));
        fs::create_dir_all(&root).unwrap();
        let structure = Structure::new("test".into(), "Test Keep".into(), [1, 1, 1]).unwrap();
        let pack = make_pack(&root, "regular", &structure, false).unwrap();
        let listing = Command::new("unzip")
            .args(["-Z1", pack.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(String::from_utf8(listing.stdout)
            .unwrap()
            .lines()
            .any(|p| p == "structures/blockbenchstructure/test_keep.mcstructure"));

        let addon = make_pack(&root, "addon", &structure, true).unwrap();
        let listing = Command::new("unzip")
            .args(["-Z1", addon.to_str().unwrap()])
            .output()
            .unwrap();
        let listing = String::from_utf8(listing.stdout).unwrap();
        assert!(listing.lines().any(|p| p == "behavior.mcpack"));
        assert!(!listing.lines().any(|p| p == "resources.mcpack"));
        let behavior = Command::new("unzip")
            .args(["-p", addon.to_str().unwrap(), "behavior.mcpack"])
            .output()
            .unwrap();
        let behavior_path = root.join("behavior-check.mcpack");
        fs::write(&behavior_path, behavior.stdout).unwrap();
        let inner = Command::new("unzip")
            .args(["-Z1", behavior_path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(String::from_utf8(inner.stdout)
            .unwrap()
            .lines()
            .any(|p| p == "structures/blockbenchstructure/test_keep.mcstructure"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn natural_spawn_zip_contains_pack_assets_and_matching_json() {
        let root = std::env::temp_dir().join(format!("blockbenchstructure-test-{}", uuid()));
        fs::create_dir_all(&root).unwrap();
        let structure = Structure::new("test".into(), "Test Keep".into(), [1, 1, 1]).unwrap();
        let path = make_natural_spawn_zip(
            &root,
            "my_build",
            &structure,
            &["minecraft:plains".into(), "forest".into()],
            "surface",
            20,
        )
        .unwrap();
        let listing = Command::new("unzip")
            .args(["-Z1", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(listing.status.success());
        let listing = String::from_utf8(listing.stdout).unwrap();
        assert!(listing.lines().any(|p| p == "manifest.json"));
        assert!(listing
            .lines()
            .any(|p| p == "structures/blockbenchstructure/my_build.mcstructure"));
        assert!(listing.lines().any(|p| p == "features/my_build.json"));
        assert!(listing.lines().any(|p| p == "feature_rules/my_build.json"));
        assert!(!listing.lines().any(|p| p == "my_build.mcstructure"));
        let feature = Command::new("unzip")
            .args(["-p", path.to_str().unwrap(), "features/my_build.json"])
            .output()
            .unwrap();
        let feature = json::parse(std::str::from_utf8(&feature.stdout).unwrap()).unwrap();
        let feature_body = feature.get("minecraft:structure_template_feature").unwrap();
        assert_eq!(
            feature_body.get("structure_name").and_then(Json::as_str),
            Some("blockbenchstructure:my_build")
        );
        let rules = Command::new("unzip")
            .args(["-p", path.to_str().unwrap(), "feature_rules/my_build.json"])
            .output()
            .unwrap();
        let rules = json::parse(std::str::from_utf8(&rules.stdout).unwrap()).unwrap();
        let rules_body = rules.get("minecraft:feature_rules").unwrap();
        assert_eq!(
            rules_body
                .get("description")
                .unwrap()
                .get("places_feature")
                .and_then(Json::as_str),
            Some("blockbenchstructure:my_build_feature")
        );
        let biome_filters = rules_body
            .get("conditions")
            .unwrap()
            .get("minecraft:biome_filter")
            .unwrap()
            .as_array()
            .unwrap();
        let alternatives = biome_filters[0].get("any_of").unwrap().as_array().unwrap();
        assert_eq!(
            alternatives[0].get("value").and_then(Json::as_str),
            Some("plains")
        );
        assert_eq!(
            rules_body
                .get("distribution")
                .unwrap()
                .get("scatter_chance")
                .unwrap()
                .get("denominator")
                .and_then(Json::as_i64),
            Some(20)
        );
        let _ = fs::remove_dir_all(root);
    }
}
