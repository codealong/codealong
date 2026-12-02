// The main window as if in full screen (glass.ts `useFullScreen`), for a screenshot of the title
// bar without the room for the window's buttons (App.css `.is-fullscreen`).
//   PREVIEW_INIT=scripts/preview/fullscreen-init.js PREVIEW_NAME=fullscreen scripts/preview.sh sessions
//   PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/fullscreen-init.js PREVIEW_NAME=fullscreen scripts/preview.sh sessions
(function () {
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'plugin:window|is_fullscreen') return Promise.resolve(true);
    return real(cmd, args, options);
  };
})();
