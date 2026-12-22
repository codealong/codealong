// The engine lives in Rust; this is the only place the UI talks to it. Outside Tauri (a
// browser preview of a snapshot), the board comes from ./board.json and actions do nothing.
// Organized into domain modules under ./api/ and re-exported here so existing imports keep working.

export * from './api/core';
export * from './api/board';
export * from './api/dashboards';
export * from './api/sessions';
export * from './api/side';
export * from './api/prs';
export * from './api/settings';
export * from './api/todos';
export * from './api/files';
export * from './api/devices';
export * from './api/team';
export * from './api/terminals';
export * from './api/voice';
export * from './api/windows';
