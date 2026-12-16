mod json;
mod nbt;
mod preview;
mod server;
mod structure;

fn main() {
    let mut host = std::env::var("BBS_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let mut port = std::env::var("BBS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8000u16);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => {
                if let Some(v) = args.next() {
                    host = v
                } else {
                    eprintln!("--host requires an address");
                    std::process::exit(2);
                }
            }
            "--port" => {
                if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                    port = v
                } else {
                    eprintln!("--port requires an integer");
                    std::process::exit(2);
                }
            }
            "--help" | "-h" => {
                println!("BlockBenchStructure — Bedrock structure editing HTTP tool server\n\nUsage: blockbench-structure [--host 127.0.0.1] [--port 8000]\n\nEndpoints: GET /health, GET /api/tools, POST /api/call, POST /api/tools/<tool>\nTools are plain HTTP/JSON; no MCP client or API keys are used.");
                return;
            }
            other => {
                eprintln!("unknown argument: {other}; use --help");
                std::process::exit(2);
            }
        }
    }
    if let Err(error) = server::run(&host, port) {
        eprintln!("server failed: {error}");
        std::process::exit(1);
    }
}
