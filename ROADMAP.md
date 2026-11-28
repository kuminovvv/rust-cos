# Rust CoS — roadmap v1.0
Windows first. Native Rust UI and core, no Electron or Tauri. Original CoS is a reference; no impersonation of OpenAI or bypass of restrictions. Android/macOS/Linux are later releases. Percentages are accepted stage weights, not time spent.

| Stage | Weight | Cumulative | Acceptance gate |
|---|---:|---:|---|
| 00 Audit | 5 | 5 | pinned upstream, license, complete feature matrix, supported provider and UI spike tested |
| 01 Architecture | 5 | 10 | workspace, boundaries, persistence design, CI, tests, ADRs |
| 02 Core | 8 | 18 | lifecycle, settings, events, cancellation, logging, restart recovery |
| 03 Design | 7 | 25 | approved ChatGPT Desktop-inspired tokens, themes, typography, keyboard and DPI |
| 04 Desktop UI | 10 | 35 | real conversations/projects, composer, Markdown, code, images, attachments, settings, shortcuts |
| 05 Provider | 15 | 50 | real authorized model access, streaming, errors, limits, stop/retry, account isolation; regular ChatGPT parity must be verified separately |
| 06 History | 8 | 58 | automatic local history, offline search, imports including official export, branches, attachments, backup/restore |
| 07 Core tools | 8 | 66 | scoped files, patches, Git, terminal, test/build, process control, permissions |
| 08 Desktop tools | 8 | 74 | permission-scoped browser and OS control, screenshots, DOM, console, UI Automation |
| 09 Agents/MCP | 8 | 82 | supported MCP client/server, workers, goals, loops, compact/resume, recovery, stop, logs |
| 10 Sync | 6 | 88 | encrypted incremental self-hosted sync, offline conflicts, separate accounts, attachments, no credential sync, Obsidian export |
| 11 Security | 3 | 91 | threat model, vault, authorization boundaries, injection defenses, dependency audit |
| 12 Performance | 3 | 94 | measured startup, RAM, frame times, search at 100k messages, long-run stability |
| 13 Installer | 3 | 97 | install/uninstall, update/rollback, data preservation, clean Windows acceptance |
| 14 Acceptance | 3 | 100 | full parity review, end-to-end tests, user acceptance, v1.0.0 release |

Each stage requires implementation, automated tests, real acceptance evidence and explicit user acceptance where required. Any changed requirement is recorded in DECISIONS.md; unfulfilled features stay open. No fake progress. No uncontrolled browser automation, extracting private ChatGPT endpoints or copying session credentials. No workarounds for provider safety decisions or limits.
