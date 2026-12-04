// What every custom dashboard section's page starts with (dashpage.rs): `window.codealong`, its one
// way to the window that shows it (src/ui/dashboards/CustomSection.tsx). The page runs in a
// sandboxed frame of its own origin, with no network and no Codealong calls; it's given its data
// and the app's colors as messages, and asks for the few things the window will do for it:
// open a link in the browser, show a PR, session or todo, or put a prompt in the quick panel for
// its user to read and send. It tells the window its height, so the frame fits what it draws.
(function () {
  var data = null;
  var listeners = [];
  var post = function (msg) {
    msg.codealong = 1;
    parent.postMessage(msg, '*');
  };
  window.codealong = {
    get data() {
      return data;
    },
    onData: function (fn) {
      listeners.push(fn);
      if (data !== null) fn(data);
    },
    open: function (url) {
      post({ ask: 'open', url: String(url) });
    },
    show: function (ref) {
      post({ ask: 'show', ref: String(ref) });
    },
    start: function (prompt) {
      post({ ask: 'start', prompt: String(prompt) });
    },
  };
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data || e.data.codealong !== 1) return;
    var m = e.data;
    if (m.theme) {
      var root = document.documentElement;
      Object.keys(m.theme).forEach(function (k) {
        root.style.setProperty(k, m.theme[k]);
      });
      root.style.colorScheme = m.scheme || '';
    }
    if ('data' in m) {
      data = m.data;
      listeners.forEach(function (fn) {
        try {
          fn(data);
        } catch (err) {
          console.error(err);
        }
      });
    }
  });
  var told = -1;
  // The page's own height, not the frame's: a document's scrollHeight is never less than the
  // frame it's in, so a page drawn shorter would never get the frame to shrink to it.
  var tell = function () {
    var h = Math.ceil(document.documentElement.getBoundingClientRect().height);
    if (h === told) return;
    told = h;
    post({ ask: 'height', height: h });
  };
  new ResizeObserver(tell).observe(document.documentElement);
  window.addEventListener('load', tell);
  post({ ask: 'ready' });
})();
