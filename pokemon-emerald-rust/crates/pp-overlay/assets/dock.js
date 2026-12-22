// Raon-PokePilot dock: local-only overlay controls (no network access).
// Reconstructed 2026-12-22: the original dock.js was missing from the repo,
// which blocked the pp-overlay build (include_str! in hygiene.rs).
(function () {
  "use strict";

  var dock = document.getElementById("poke-pilot-dock");
  if (!dock) return;

  var buttons = dock.querySelectorAll(".dock-btn");
  var lastToggleMs = 0;
  var TOGGLE_DEBOUNCE_MS = 350;

  function post(message) {
    try {
      if (window.chrome && window.chrome.webview && window.chrome.webview.postMessage) {
        window.chrome.webview.postMessage(message);
      }
    } catch (_err) {
      // The dock also works as a plain local page; postMessage is optional.
    }
  }

  function setArmed(btn, armed) {
    btn.setAttribute("data-state", armed ? "armed" : "idle");
    btn.setAttribute("aria-pressed", armed ? "true" : "false");
  }

  function toggle(btn) {
    var now = Date.now();
    if (now - lastToggleMs < TOGGLE_DEBOUNCE_MS) return;
    lastToggleMs = now;

    var wasArmed = btn.getAttribute("data-state") === "armed";
    for (var i = 0; i < buttons.length; i++) setArmed(buttons[i], false);
    if (!wasArmed) setArmed(btn, true);

    var badge = document.getElementById("badge-" + btn.getAttribute("data-polarity"));
    if (badge) badge.textContent = wasArmed ? "" : "1";

    post({
      type: "dock-toggle",
      polarity: btn.getAttribute("data-polarity"),
      armed: !wasArmed
    });
  }

  for (var i = 0; i < buttons.length; i++) {
    (function (btn) {
      btn.addEventListener("click", function () { toggle(btn); });
    })(buttons[i]);
  }

  document.addEventListener("keydown", function (ev) {
    if (ev.key !== "F12") return;
    ev.preventDefault();
    var visible = dock.getAttribute("data-visible") !== "false";
    dock.setAttribute("data-visible", visible ? "false" : "true");
    post({ type: "dock-blackout", visible: !visible });
  });
})();
