// @tauri-apps/api reads `window.__TAURI_INTERNALS__`; the mocks install it on `window`.
(globalThis as { window?: unknown }).window = globalThis;
