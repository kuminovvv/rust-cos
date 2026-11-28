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
| Redesigned desktop UI | PASS: installed native build launched, screenshot inspected in dark and light mode, sidebar collapsed/restored, previous test conversation intact; user design acceptance pending |

Redesign verification: cargo fmt, cargo clippy --workspace --all-targets --locked -- -D warnings, cargo test --workspace --locked (4 passed, 1 live ignored), cargo build --release --locked; installed executable hash matched release executable. The live provider test was not repeated for the UI-only changes.

Hugeicons update: PASS — cargo fmt, Clippy with warnings denied, all 5 offline tests (including all 21 SVGs rasterized with nonempty pixels), release build and installed executable hash verification. Dark and light screenshots checked; history preserved. Live provider smoke not repeated for icon-only changes.

Icon sharpness and theme fix: PASS — Clippy, 6 offline tests (including 21 SVGs at seven physical sizes and DPI size mapping), release build and installed executable hash verification. On the Windows development machine verified dark → light → dark via UI screenshots: native title bar changes color, unwanted black panel dividers are gone, icons are larger and clearer. Physical testing across multiple monitors/DPI settings remains pending; live provider smoke not repeated for this UI-only change.

Compact icon refinement: PASS — 6 offline tests, including rasterization at 14 and 16 physical pixels, Clippy, release build and matching installed executable hash. Native window visually inspected after installation, including maximized dark layout. Angular arrow assets derived from the bundled MIT originals; no Pro SVG files added. User visual acceptance and physical multi-DPI testing remain pending.

Rounded main workspace: PASS — formatting, Clippy, six offline tests, release build, matching installed executable SHA-256. Inspected installed normal-window dark and light themes and maximized dark theme. Main workspace corners, full-height sidebar, vertical rail separator and bottom composer verified visually. Existing history preserved. Live provider and physical multi-DPI tests not repeated.

Unified title bar: PASS — formatting, Clippy, six offline tests, release build, installed executable SHA-256 verification. Visually checked dark and light themes; maximize, restore, double-click maximize, title-bar drag (window origin changed), right-edge resize (1280 to 1195 points), View menu and theme action, minimize, activate, close, and relaunch verified on Windows. Windows Snap Layout hover is not implemented; other resize edges and multi-DPI scenarios were not individually tested. Live provider test not repeated.

Title-bar icon refinement: PASS — formatting, Clippy, six offline tests, release build and installed executable hash verification. Dark and light screenshots inspected at the current display scale. History icon simplified and increased from 18 to 20 points in the title bar; window controls from 14 to 16 points. Physical multi-DPI and live provider tests not repeated.

OpenAI icon migration: PASS — imported 25 public Apps SDK UI icons with MIT license from pinned upstream revision 0f00143c7a639906f1621fe58e1b6be7b5bea46d. Formatting, Clippy with warnings denied, six offline tests (all 25 SVGs at nine raster sizes), release build, installed executable hash verification, and visual inspection of both themes passed. Existing history retained. Live provider and physical multi-DPI tests not repeated.

Daily-use functionality: PASS — cargo fmt, Clippy, seven offline tests, release build, matching installed executable hash. Live integration test live_project_read_and_resume passed in 53.02 seconds: read-only marker read, same-thread context resumed, correct marker repeated, file unchanged. GUI checked existing history, light theme persisted across restart, new chat creation and rename. File dialog initially blocked UI on this machine; moved folder/file selection and export dialogs off the UI thread and rebuilt/reinstalled. Actual native folder selection and file export still need end-to-end validation; storage/export logic tested in isolation. Close-time cancellation and Markdown rendering of complex content need additional interactive testing.

Project picker/export follow-up: PASS — reproduced rustyfiles taking foreground when invoking the Windows folder picker. Replaced project and export dialogs with native egui in-app windows (no Windows shell dependency for these actions). Formatting, Clippy, seven offline tests and release build passed. Installed SHA-256 FDAAFA74E34EECBD9F5E80418B6029DE1D5DC8EB242264C6CBB15D65E0F4F7A7 matched release. GUI selected target/functional-smoke, created a chat, exported it to export-test.md and verified the file contained its title. Import still has a manual path field and optional system file picker. Rich Markdown, cancellation and full read/write lifecycle remain unverified.

Attachments v1: PASS — formatting, Clippy, nine offline tests, two separately ignored live tests, release build, matching installed SHA-256 5C03401CA9B7FD9AF7B862DD9573C161DBABD51073725E525E26666A7ABFBD8D. New unit tests cover text/binary detection and bounds, persistent snapshot independent of changes to the original, metadata in Markdown export and cascade deletion. With Codex CLI 0.155.0, GUI selected a synthetic UTF-8 text file and a blue PNG; both chips appeared. The read-only real agent request returned exactly RUST_COS_ATTACHMENT_8C2F BLUE without being given the marker or color in the prompt. Screenshot inspected; app restarted and restored the project, both attachment labels and response. Import now uses the same in-app picker; full import GUI, JPEG live test, resumed image request, image preview, restoring saved bytes via GUI, additional file formats, rich Markdown and cancellation remain unverified or unimplemented as applicable.

Model/effort controls: PASS — cargo fmt, Clippy with warnings denied, ten offline tests, release build, installed SHA-256 CB22DFDCA6521B04C281DA7FB571815D6E1F77465376FD03EFBE888E885DBE93. Generated schema using installed Codex CLI 0.155.0. Separately executed live_catalog (passed in 0.71s), received six non-hidden models with advertised efforts. Unit test checks catalog parsing, identifier validation, supported efforts, image compatibility and exact CLI arguments. GUI opened catalog, selected GPT-6-Luna/low, created synthetic read-only chat and received RUST_COS_MODEL_OK from Codex. Restart restored the chosen model/effort and response; catalog refreshed and screenshot inspected. Restored original automatic preference after test. Provider reported connection recovery before successful completion. Catalog is not an entitlement guarantee; independent server-side model metadata and explicit-override resume not verified. Streaming remains pending.

Remaining: visual design acceptance, GPUI comparison, ordinary ChatGPT integration, full feature parity, security and installer acceptance. No stage is marked accepted.
