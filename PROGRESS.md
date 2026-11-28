# Progress
Accepted: 0% (0/15). In development: 00 Audit; preliminary native prototype and storage spike. This is not a release.

- Repository and Windows access confirmed; Rust 1.97.1, Git 2.49.0, Codex CLI 0.155.0.
- Original reference pinned to 8617ca557c81e71724a3f3e255420cc19e2d1f07.
- Audit identified upstream browser extension + MCP connection and provider limitations.
- Prototype uses egui/eframe to test native Windows UI; GPUI selection remains open until benchmark/acceptance.
- Supported Codex CLI backend is an optional agent provider, NOT normal ChatGPT conversations; subscription allowance applies subject to account rules. Official API and custom MCP routes require additional implementation and verification.
- Windows release executable compiled successfully; Clippy passed, 4 unit tests passed, 1 separately executed live adapter smoke test passed.
- Official archive import handles visible text of current branches, deduplicated by account label and source ID.
- Desktop identity recovered. Installed native window opened, accepted a test prompt, displayed a real answer (RUST_COS_UI_OK), returned to ready state, and restored both messages after closing and relaunching. Interactive smoke test passed; visual design acceptance remains open.

- Redesigned the native workspace from the user's ChatGPT/Codex Desktop reference: navigation rail, project grouping, compact history, bounded chat column, pinned composer, light/dark palettes, vector icons and optional inspector. Installed and checked both themes and sidebar collapse/restore; existing history retained. See DESIGN_SYSTEM.md. Design acceptance remains open.

- Replaced the custom application icons with 21 Hugeicons Stroke Rounded SVG assets, cached in Pictures/icons and embedded locally in Rust. Both themes visually checked. All bundled SVGs pass the rendering test.

- Adopted 25 public OpenAI Apps SDK UI icons. User approved the icon direction.
- Daily-use functionality: persistent project catalog and preferences, native file dialogs dispatched off the UI thread, Markdown rendering, chat rename/export, in-memory per-chat drafts, shortcuts, localized agent activity, close-time cancellation.
- Real Codex integration test passed: read-only project file access, same-thread resume, correct marker returned in both turns, test file unchanged. Seven offline tests passed. Installed build verified by SHA-256; theme survived restart, new chat and rename checked in GUI.

- Reproduced the Windows folder-picker problem: the shell opened rustyfiles instead of a selection dialog. Replaced project selection and Markdown export with in-app path dialogs, directory navigation and no-overwrite export. Installed build verified; GUI selected a synthetic project, created a chat and saved its Markdown file.

- Attachments v1: shared in-app file picker for project selection, import and attachments; composer chips/removal, per-chat pending attachments in memory, SQLite schema v3 snapshots linked to user messages, UTF-8 text forwarded as JSON data and PNG/JPEG via the official CLI image flag. Nine offline tests passed. Live GUI test sent a synthetic text and PNG and returned the exact expected marker and color; both attachment labels and the response survived application restart.

- Codex model and reasoning controls: on-demand catalog via official app-server stdio model/list, supported efforts and image compatibility, automatic provider default, explicit CLI flags, saved preferences and validation after restart. Ten offline tests and the live catalog check passed; installed GUI selected GPT-6-Luna/low and a real test request succeeded. Selection and response survived restart.

- User clarified that ordinary browser ChatGPT models, through the account subscription rather than separately billed API calls, are an essential parity requirement. Reviewed official integration options and upstream architecture; requirement recorded in DECISIONS.md and FEATURE_PARITY.md. No new browser provider or runtime feature is claimed.

- Implemented an independent Sign in with ChatGPT provider using the documented open-source dynamic OAuth registration, account-specific model catalog and streamed Responses API. Windows DPAPI-protected credentials, stable host ID, registration-bound local chats, model choice, token renewal and sign-out are implemented. Fourteen offline tests, Clippy, release build and installed GUI entry point passed. User consent and live OAuth/catalog/inference acceptance remain pending. This is not browser-chat parity.

- Apple HIG-inspired design refinement: shared concentric geometry, theme-aware colors, semibold typography, deduplicated navigation, adaptive inspector separation, compact modal dialogs and exact-size composer actions. Sixteen offline tests, Clippy, release build and installed GUI checks passed; see DESIGN_SYSTEM.md and TEST_REPORT.md. Native Windows controls retained; no actual Liquid Glass.

- Attachment preview and restoration: scoped snapshot lookup, selectable text, bounded image decoding and safe export without overwriting existing files. Installed GUI opened previously saved TXT and PNG; exported TXT SHA-256 matches original. 17 offline tests passed.

- Codex Streaming Beta: separate App Server profile, account-bound SQLite schema v5 chats, actual delta event handling, cancellation request, policy and cwd verification, and account preflight preserving the draft. 19 offline tests passed; isolated unauthenticated handshake repeated successfully. Release installed and hash verified; existing history and CLI visible, new modal reports no authorization, Escape closes it. Live streaming acceptance pending explicit user login.

- Settings redesigned as four focused pages with stable sidebar navigation, separate provider actions, appearance controls, workspace permissions and import feedback. Installed and visually checked; no change to provider authorization or history schema.

- Local MCP client v1: dedicated settings page, explicit trusted executable launch, JSON-RPC handshake, paginated tool discovery, manual invocation, returned JSON, cancellation and bounded IO. Installed; 20 offline tests and separate real stdio fixture test passed; GUI added a synthetic server, fetched two tools, executed marker and removed the fixture. Agents cannot yet invoke these tools.

- Agent MCP experiment: real CLI inference discovered the selected tool but was denied by Codex approval policy; the ordinary CLI remains unchanged. Added isolated App Server broker with one-shot grant and explicit confirmation UI, tool-result notes and revoke action. 21 offline tests, real local broker scope, isolated App Server inventory and handshake passed. Installed and checked the settings page. Real authenticated approval/inference still pending.

- Native Windows tools v1: built-in MCP server for window discovery and targeted JPEG capture, dedicated Computer settings page and transient preview. 22 offline tests passed; actual synthetic Windows window captured and pixel checked, changed and closed identities rejected. Release installed and GUI discovery, selection, capture, clear and dismissal verified.

- Native Windows tools v2: separate control mode with targeted button and text-field actions, minimize, normal activation request, and manual settings controls. 22 offline tests passed; synthetic real window changed colors in response to exact button and text events; password field and unsupported target rejected. Windows refused foreground activation during smoke test. Installed and verified GUI minimize action.

- Native Windows tools v3: UI Automation button/edit inventory, invocation, value replacement, stale metadata rejection and manual executable launch. 23 offline tests passed; synthetic Windows integration confirmed both UI Automation actions and password exclusion. Installed GUI launched a separate test executable, discovered its controls and invoked its button through a new MCP session. Foreground activation remains subject to Windows restrictions.

Next: browser control; broader UI Automation patterns and agent desktop-tool access; authorized Streaming/MCP and subscription-provider smoke tests. Browser-chat parity, remote MCP, additional attachment formats, sync, rich Markdown, cancellation and architecture acceptance remain open. The accepted percentage remains 0 until all stage-00 gates and user acceptance are met.
