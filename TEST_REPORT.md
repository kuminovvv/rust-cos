# Test report
## 2026-11-28 — Windows development machine

| Check | Result |
|---|---|
| cargo fmt --all | PASS |
| cargo clippy --workspace --all-targets --locked -- -D warnings | PASS |
| cargo test --workspace --locked | PASS: 4 tests, 1 live test ignored by default |
| cargo build --release --locked | PASS |
| codex login status | Logged in using ChatGPT |
| Direct official CLI smoke test (synthetic text, read-only) | PASS: RUST_COS_OK, exit 0. CLI itself fell back to HTTPS after WebSocket 403. |
| cargo test -p rust-cos-core --locked live_provider_smoke -- --ignored --nocapture | PASS: 1 test, 12.96s; real response through Rust adapter |
| Native GUI screenshot and interactive acceptance | BLOCKED: desktop identity could not be resolved, two launch attempts rejected; no visual inspection |

Remaining: real UI flow and restart, GPUI comparison, ordinary ChatGPT integration, full feature parity, security and installer acceptance. No stage is marked accepted.
