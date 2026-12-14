// The page's only door to the PC. A call is the closed set of `WinCall`s in
// windows/app/src/bridge.rs: a string for a call with no fields, or
// { Name: { fields } }. The page never names a path or a command.
// Tests (and the design preview) can set `window.pikkoBridge` first to stand
// in for the host.
(function () {
  if (window.pikkoBridge) return;
  var next = 1;
  var waiting = {};
  var listeners = {};
  window.__pikkoReply = function (id, reply) {
    var w = waiting[id];
    delete waiting[id];
    delete listeners[id];
    if (w) w(reply);
  };
  window.__pikkoProgress = function (id, p) {
    if (listeners[id]) listeners[id](p);
  };
  window.pikkoBridge = {
    call: function (call, onProgress) {
      return new Promise(function (resolve) {
        var id = next++;
        waiting[id] = resolve;
        if (onProgress) listeners[id] = onProgress;
        window.ipc.postMessage(JSON.stringify({ id: id, call: call }));
      });
    },
  };
})();
