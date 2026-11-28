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
| Native GUI launch and accessibility inspection | PASS on retry after desktop identity recovered: installed executable opened, controls accessible |
| End-to-end GUI conversation | PASS: typed synthetic prompt, clicked Send, received RUST_COS_UI_OK, status returned to ready |
| Local history after restart | PASS: closed app, confirmed window absent, relaunched; user message and assistant answer restored |
| Visual design acceptance | Pending detailed visual review |

Remaining: visual design acceptance, GPUI comparison, ordinary ChatGPT integration, full feature parity, security and installer acceptance. No stage is marked accepted.
