# Upstream parity — preliminary inventory
Reference: https://github.com/totec448-spec/chat-on-steroids/tree/8617ca557c81e71724a3f3e255420cc19e2d1f07
MIT license, third-party notices apply to reused components. No upstream source copied in initial spike.

| Upstream area | Source evidence | Rust status |
|---|---|---|
| Browser extension | extension/manifest.json, extension/content.js | unresolved; regular ChatGPT integration is not a public automation API |
| Local bridge | src/main/bridge.ts, bridge-ports.ts | planned |
| MCP tools | src/main/mcp/tools-core.ts, tools-desktop-windows.ts, server.ts | local stdio client and manual execution verified; one-shot agent broker, explicit App Server approval UI, scoped inventory and rejection tested; real authorized agent call, hosted tools, HTTP/OAuth and full parity pending |
| Sessions | src/main/session/recorder.ts, read-model.ts, bookmarks.ts, markdown-export.ts | local history, import, search, rename, Markdown export, local attachment snapshots, text/image preview and byte-exact export; bookmarks/branches pending |
| Goal/Loop | src/main/goal.ts, goal-review.ts, goal-reviewer.ts | planned |
| Compact/Resume | src/main/session/handoff.ts, continuation.ts | planned |
| Workers and task plan | README, src/main/mcp/plan-tool.ts | planned |
| Projects, model controls, permissions | README, docs/setup.md | persistent project catalog, scoped read/write toggle, dynamic Codex model catalog and reasoning controls |
| Windows desktop tools | src/main/mcp/tools-desktop-windows.ts | built-in stdio inventory, targeted capture, minimize, coordinate actions, UI Automation button/edit discovery and actions, manual executable launch verified on synthetic windows; activation request implemented but refused in test; global input, broader UI Automation patterns and agent access pending |
| Browser control | src/main/mcp/tools-browser.ts | planned |
| Notifications, skills, plugins, pets, localization | README | inventory pending |
| Local control API | docs/setup.md | planned |
| Official Codex agent provider | separate official CLI, not original CoS | live read-only project access and same-thread resume verified; real UTF-8 text and PNG attachment request passed; explicit model/effort request passed; separate App Server streaming beta implemented and installed; offline event tests and unauthenticated handshake passed; live streaming pending login |
| Ordinary ChatGPT browser provider | upstream browser companion and MCP architecture | explicitly requested; not implemented; supported integration and account eligibility unresolved; do not confuse with Codex or separate API billing |
| ChatGPT plan provider | official Sign in with ChatGPT open-source integration | separate OAuth, account catalog, text streaming and local account-bound history implemented; offline tests and installed entry point verified; live consent/inference pending |
