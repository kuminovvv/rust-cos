# Architecture (prototype)

- `apps/desktop`: native Windows application via eframe, owns UI state, receives provider events and stores visible messages.
- `crates/core`: persistence and import. SQLite transactions, foreign keys, message FTS index; current substring search is LIKE and not yet benchmarked. Provider-neutral domain models.
- `crates/core/src/provider.rs`: opt-in official Codex CLI adapter, stdin prompts, stdout JSONL events, bounded per-run work in user-selected directory; default read-only sandbox. No session tokens read or written by this app. Cancellation is preliminary and requires lifecycle tests.
- `crates/core/src/import.rs`: user-provided official ChatGPT export, visible text on current branch, account-labelled idempotent import. Never syncs or uploads archives.
- Future modules: approved regular ChatGPT integration, MCP client/server, permission registry, browser/desktop tools, agent orchestration, encrypted sync, installer.

The UI framework is not final; eframe provides the working native prototype while GPUI and UI acceptance remain open. The Codex adapter is a separate provider, not a replacement for access to ordinary ChatGPT conversations.
