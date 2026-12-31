// Freezes Object.prototype before any app script runs (prototype pollution). Loaded first by
// index.html. It replaces Tauri's app-wide `freezePrototype`, which also froze it in the store
// sign-in windows and can break the store's own page (tauri.conf.json sets it to false).

Object.freeze(Object.prototype)
