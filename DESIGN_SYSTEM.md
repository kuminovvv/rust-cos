# Desktop design — iteration 1

Reference: user-provided ChatGPT/Codex Desktop screenshot (2026-11-28). No private screenshot or message content is stored in this repository.

- Three-level workspace: 48-point navigation rail, 234-point resizable project/history sidebar, adaptive conversation canvas. A 234-point inspector appears on wide windows and is toggleable. The main chat column is capped at 704 points; the composer stays at the bottom.
- Dark palette sampled from the reference: canvas #181818, sidebar #1C1C1C, selected row #2E2E2E, blue user message #173E76, composer #343434, inspector #2C2C2C. A separate light palette keeps the same layout.
- Native Windows Segoe UI, read from the installed system font; fallback to egui fonts. Hugeicons Stroke Rounded SVGs, 29-point sidebar rows, 20-point user bubbles, 22-point composer, 16-point inspector.
- Icon catalog: https://hugeicons.com/icons. Original SVGs are cached in Windows Pictures/icons and bundled in apps/desktop/assets/icons alongside their MIT license. Rasterize at the target physical pixel size, cache by icon and pixel size, align painted icons to the physical pixel grid, and avoid rescaling with linear filtering. Navigation icons are 22 points, row/source icons 20 points; icon controls are 32 points. Use dedicated high-contrast icon colors per theme. No manually drawn UI icons or network requests at runtime.
- Theme changes are applied at frame boundaries to the explicit egui theme and the native Windows title bar through SetTheme. Clear color follows the active palette; unnecessary panel separator lines are disabled, and remaining separators use the theme border token.
- Group projects by actual local workspace path; no invented project names, models or integrations. The inspector exposes actual local history, provider and the latest answer copy action. Archive conversations remain read-only.
- Keep native window decorations for resizing and window controls. The application menu is a separate row in this iteration, unlike the reference. Font choice is preliminary; not yet a completed design-system acceptance.
- Remaining: rich Markdown/code rendering, attachment actions, model controls, real MCP tool activities, full project management, design review at additional window sizes and DPI settings.
