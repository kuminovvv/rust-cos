//! Synthetic stdio server for integration tests. No file or network operations.
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn main() {
    let slow = std::env::args().any(|a| a == "--slow");
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            break;
        };
        if request.get("id").is_none() {
            continue;
        }
        let result = match request["method"].as_str() {
            Some("initialize") => {
                if slow {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
                json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"rust-cos-fixture","version":"1"}})
            }
            Some("tools/list") if request["params"]["cursor"].is_null() => {
                json!({"tools":[{"name":"echo","description":"Echo a test string","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}}],"nextCursor":"second"})
            }
            Some("tools/list") => {
                json!({"tools":[{"name":"marker","description":"Return a synthetic marker","inputSchema":{"type":"object"}}]})
            }
            Some("tools/call") if request["params"]["name"] == "echo" => {
                json!({"content":[{"type":"text","text":request["params"]["arguments"]["text"]}],"isError":false})
            }
            Some("tools/call") if request["params"]["name"] == "marker" => {
                json!({"content":[{"type":"text","text":"RUST_COS_MCP_OK"}],"isError":false})
            }
            _ => {
                json!({"isError":true,"content":[{"type":"text","text":"Unsupported test operation"}]})
            }
        };
        println!(
            "{}",
            json!({"jsonrpc":"2.0","id":request["id"],"result":result})
        );
        io::stdout().flush().unwrap();
    }
}
