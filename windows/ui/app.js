// The five steps. Everything shown from Windows (names, program lists) is put
// in with textContent, never as HTML. No inline script, no network.
(function () {
  "use strict";
  var bridge = window.pikkoBridge;
  var main = document.getElementById("main");
  var stepsEl = document.getElementById("steps");
  var statusEl = document.getElementById("status");

  var S = {
    step: "check",
    mode: null, // "Beside" | "Replace"
    report: null,
    backup: false, // done or skipped on purpose
    plan: null,
    picks: {},
    wifiPasswords: false,
    drives: null,
    drive: null,
    bundleDone: false,
    roomDone: false,
    image: false,
    verified: false,
    sticks: null,
    stick: null,
    typed: "",
    finished: false,
  };

  var ACTIONS = {
    SuspendBitLocker: { word: "confirm-suspend-bitlocker", label: "Pause BitLocker", what: "This pauses BitLocker on C: for the next two restarts. Your files stay encrypted and nothing is deleted." },
    DisableFastStartup: { word: "confirm-disable-fast-startup", label: "Turn off Fast Startup", what: "This turns off Fast Startup (and hibernation) so Windows shuts down fully. Nothing is deleted." },
    DisableHibernation: { word: "confirm-disable-hibernation", label: "Turn off hibernation", what: "This turns off hibernation (and Fast Startup). Nothing is deleted." },
    SafeBootOn: { word: "confirm-safe-boot-on", label: "Start Windows in Safe Mode next time", what: "Windows will start in Safe Mode on its next restart, until you turn this off again." },
    SafeBootOff: { word: "confirm-safe-boot-off", label: "Go back to normal startup", what: "Windows will start normally again." },
  };
  var FOLDERS = { Documents: "Documents", Desktop: "Desktop", Pictures: "Pictures", Music: "Music", Videos: "Videos", Downloads: "Downloads" };
  var BROWSERS = { Edge: "Microsoft Edge bookmarks", Chrome: "Google Chrome bookmarks", Firefox: "Firefox bookmarks" };
  var KIND = { builtin: "Already part of Plutos OS", flatpak: "Install", web: "Use on the web", "keep-windows": "Keep Windows beside it" };

  function el(tag, attrs) {
    var n = document.createElement(tag);
    attrs = attrs || {};
    Object.keys(attrs).forEach(function (k) {
      if (k === "text") n.textContent = attrs[k];
      else if (k === "class") n.className = attrs[k];
      else if (k.slice(0, 2) === "on") n.addEventListener(k.slice(2), attrs[k]);
      else if (attrs[k] === true) n.setAttribute(k, "");
      else if (attrs[k] !== false && attrs[k] != null) n.setAttribute(k, attrs[k]);
    });
    for (var i = 2; i < arguments.length; i++) {
      var c = arguments[i];
      if (c == null || c === false) continue;
      n.appendChild(typeof c === "string" ? document.createTextNode(c) : c);
    }
    return n;
  }
  function say(t) { statusEl.textContent = t; }
  function gb(mb) { return Math.floor(mb / 1024); }
  function sizeText(bytes) { return bytes >= 1073741824 ? (bytes / 1073741824).toFixed(1) + " GB" : Math.max(1, Math.round(bytes / 1048576)) + " MB"; }

  // A button that stays focusable but does nothing while it can't be used.
  function button(text, onclick, o) {
    o = o || {};
    var b = el("button", { type: "button", class: "btn" + (o.go ? " go" : ""), text: text });
    if (o.disabled) b.setAttribute("aria-disabled", "true");
    b.addEventListener("click", function (e) {
      if (b.getAttribute("aria-disabled") === "true") { e.preventDefault(); return; }
      onclick(e);
    });
    return b;
  }
  function setEnabled(b, on) { if (on) b.removeAttribute("aria-disabled"); else b.setAttribute("aria-disabled", "true"); }

  function order() {
    var o = ["check", "backup", "bring"];
    if (S.mode === "Beside") o.push("room");
    o.push("usb");
    return o;
  }
  var NAMES = { check: "Check your PC", backup: "Back up", bring: "What to bring", room: "Make room", usb: "Make the USB" };

  function renderSteps() {
    stepsEl.textContent = "";
    var o = order();
    var at = o.indexOf(S.step);
    o.forEach(function (s, i) {
      var li = el("li", { text: (i + 1) + ". " + NAMES[s], class: i < at ? "done" : "" });
      if (s === S.step) li.setAttribute("aria-current", "step");
      stepsEl.appendChild(li);
    });
  }

  function go(step) {
    S.step = step;
    renderSteps();
    var views = { check: viewCheck, backup: viewBackup, bring: viewBring, room: viewRoom, usb: viewUsb };
    main.textContent = "";
    views[step]();
    var h = document.getElementById("title");
    if (h) { h.setAttribute("tabindex", "-1"); h.focus(); }
    say(NAMES[step]);
  }
  function nav(back, next) {
    var n = el("div", { class: "nav" });
    if (back) n.appendChild(button("Back", function () { go(back); }));
    if (next) n.appendChild(next);
    return n;
  }
  function next(step) {
    var o = order();
    return o[o.indexOf(step) + 1];
  }
  function prev(step) {
    var o = order();
    return o[o.indexOf(step) - 1];
  }
  function head(title, lead) {
    main.appendChild(el("h1", { id: "title", text: title }));
    if (lead) main.appendChild(el("p", { class: "lead", text: lead }));
  }
  function refusal(words) { return el("div", { class: "notice", role: "alert", text: words }); }

  // ---------- 1. Check ----------
  function viewCheck() {
    head("Check your PC", "Plutos OS will be installed from a USB stick. First, a look at this PC. Nothing is changed by looking.");
    var box = el("div");
    main.appendChild(box);
    var modeBox = el("div");
    main.appendChild(modeBox);
    var cont = button("Continue", function () {
      bridge.call({ SetMode: { mode: S.mode } }).then(function () { go("backup"); });
    }, { go: true, disabled: true });
    main.appendChild(nav(null, cont));

    function blocking() {
      if (!S.report) return true;
      return S.report.checks.some(function (c) {
        // Not enough room is a problem only for installing beside Windows.
        return c.status === "Block" && !(S.mode === "Replace" && c.id === "Space");
      });
    }
    function refreshButton() { setEnabled(cont, !!S.mode && !blocking()); }

    function paint() {
      box.textContent = "";
      S.report.checks.forEach(function (c) {
        var tag = { Pass: "All good", Warn: "Worth a look", Block: "Needs fixing" }[c.status];
        var card = el("div", { class: "check " + c.status.toLowerCase() },
          el("h3", null, el("span", { class: "tag", text: tag + ": " }), c.title),
          el("p", { text: c.words }));
        if (c.steps.length) {
          var ol = el("ol");
          c.steps.forEach(function (s) { ol.appendChild(el("li", { text: s })); });
          card.appendChild(ol);
        }
        c.actions.forEach(function (id) { card.appendChild(actionButton(id)); });
        box.appendChild(card);
      });
      box.appendChild(button("Check again", load));
      refreshButton();
    }
    function actionButton(id) {
      var a = ACTIONS[id];
      var holder = el("div");
      var b = button(a.label, function () {
        holder.textContent = "";
        holder.appendChild(el("div", { class: "notice" },
          el("p", { text: a.what }),
          button("Yes, do it", function () {
            bridge.call({ RunAction: { id: id, confirm: a.word } }).then(function (r) {
              if (r.type === "ActionDone" && r.code === 0) { say("Done."); load(); }
              else { holder.textContent = ""; holder.appendChild(refusal(r.words || "That did not work. Nothing else was changed.")); }
            });
          }, { go: true }),
          button("Cancel", function () { holder.textContent = ""; holder.appendChild(b); })));
      });
      holder.appendChild(b);
      return holder;
    }
    function load() {
      box.textContent = "";
      box.appendChild(el("p", { text: "Looking at your PC…" }));
      bridge.call("PcReport").then(function (r) { S.report = r; paint(); });
    }

    modeBox.appendChild(el("h2", { text: "How do you want to install?" }));
    var group = el("div", { role: "radiogroup", "aria-label": "How do you want to install?" });
    [
      ["Beside", "Beside Windows (recommended)", "Keep Windows and your files. Windows is made smaller to give Plutos room, and you choose at start-up which one to use."],
      ["Replace", "Replace Windows", "Plutos uses the whole disk and Windows is erased. Back up everything first."],
    ].forEach(function (o) {
      var id = "mode-" + o[0];
      var r = el("input", { type: "radio", name: "mode", id: id, value: o[0], checked: S.mode === o[0] });
      r.addEventListener("change", function () { S.mode = o[0]; refreshButton(); });
      group.appendChild(el("div", { class: "row" }, r, el("label", { for: id }, el("strong", { text: o[1] }), el("br"), el("span", { class: "muted", text: o[2] }))));
    });
    modeBox.appendChild(group);
    load();
  }

  // ---------- 2. Back up ----------
  function viewBackup() {
    head("Back up your files", "We strongly recommend a back-up before anything else. Plutos copies, never moves, but a copy on the same PC is not a back-up.");
    main.appendChild(el("p", { text: "Copy what matters to an external drive or a cloud service you trust. Then tick the box below." }));
    var cont = button("Continue", function () { go(next("backup")); }, { go: true, disabled: !S.backup });
    var msg = el("div");
    var tick = el("input", { type: "checkbox", id: "backed", checked: S.backup });
    tick.addEventListener("change", function () {
      if (tick.checked) bridge.call("AckBackup").then(function () { S.backup = true; setEnabled(cont, true); });
      else { S.backup = false; setEnabled(cont, false); }
    });
    main.appendChild(el("div", { class: "row" }, tick, el("label", { for: "backed", text: "I have backed up my files." })));
    main.appendChild(el("h2", { text: "Or skip the back-up" }));
    main.appendChild(el("p", { class: "muted", text: "If you skip, you are choosing to risk your files. To skip, type: I understand" }));
    var field = el("input", { type: "text", id: "skip", autocomplete: "off", "aria-label": "Type I understand to skip the back-up" });
    var skip = button("Skip the back-up", function () {
      bridge.call({ SkipBackup: { typed: field.value } }).then(function (r) {
        msg.textContent = "";
        if (r.type === "Ok") { S.backup = true; setEnabled(cont, true); msg.appendChild(el("p", { class: "ok", text: "Skipped. Please be careful." })); }
        else msg.appendChild(refusal(r.words));
      });
    });
    main.appendChild(el("div", { class: "row" }, field, skip));
    main.appendChild(msg);
    main.appendChild(nav("check", cont));
  }

  // ---------- 3. What to bring ----------
  function viewBring() {
    head("Pick what to bring", "Choose what to copy into a bundle. Plutos copies it; Windows is not touched. Saved browser passwords are never copied.");
    var box = el("div");
    main.appendChild(box);
    var foot = el("div");
    main.appendChild(foot);
    var cont = button("Continue", function () { go(next("bring")); }, { go: true, disabled: !S.bundleDone });
    main.appendChild(nav("backup", cont));

    function row(id, text, detail, on, onchange) {
      var cb = el("input", { type: "checkbox", id: id, checked: !!on });
      cb.addEventListener("change", function () { onchange(cb.checked); });
      return el("div", { class: "row" }, cb, el("label", { for: id }, text, detail ? el("span", { class: "muted", text: " " + detail }) : null));
    }
    function paint(p) {
      box.textContent = "";
      box.appendChild(el("h2", { text: "Folders" }));
      p.folders.forEach(function (f) {
        var key = "f:" + f.kind;
        box.appendChild(row("p-" + key, FOLDERS[f.kind], "(" + f.files + " files, " + sizeText(f.bytes) + ")", S.picks[key], function (v) { S.picks[key] = v; }));
      });
      if (!p.folders.length) box.appendChild(el("p", { class: "muted", text: "No folders found." }));
      if (p.browsers.length) {
        box.appendChild(el("h2", { text: "Bookmarks" }));
        p.browsers.forEach(function (b) {
          var key = "b:" + b;
          box.appendChild(row("p-" + key, BROWSERS[b], "", S.picks[key], function (v) { S.picks[key] = v; }));
        });
      }
      box.appendChild(el("h2", { text: "Look and feel" }));
      if (p.wallpaper) box.appendChild(row("p-wall", "Desktop wallpaper", "", S.picks.wall, function (v) { S.picks.wall = v; }));
      if (p.fonts) box.appendChild(row("p-fonts", "Fonts you installed", "", S.picks.fonts, function (v) { S.picks.fonts = v; }));
      if (p.wifi.length) {
        box.appendChild(el("h2", { text: "Wi-Fi networks" }));
        var pw;
        p.wifi.forEach(function (n, i) {
          var key = "w:" + n;
          box.appendChild(row("p-w" + i, n, "", S.picks[key], function (v) { S.picks[key] = v; }));
        });
        pw = row("p-wifipw", "Include the Wi-Fi passwords", "(off by default; they will be in the bundle as readable text, so keep the drive safe)", S.wifiPasswords, function (v) { S.wifiPasswords = v; });
        box.appendChild(pw);
      }
      if (p.printers.length) {
        box.appendChild(el("h2", { text: "Printers" }));
        box.appendChild(row("p-print", "Remember my printers", "(" + p.printers.join(", ") + ")", S.picks.printers, function (v) { S.picks.printers = v; }));
      }
      box.appendChild(el("h2", { text: "Programs" }));
      box.appendChild(row("p-progs", "Bring my program list", "(so Plutos can suggest the same apps)", S.picks.programs, function (v) { S.picks.programs = v; }));
      if (p.programs.length) {
        var t = el("table", { class: "map" }, el("caption", { class: "sr", text: "Your programs and what Plutos offers" }),
          el("thead", null, el("tr", null, el("th", { scope: "col", text: "Program" }), el("th", { scope: "col", text: "On Plutos OS" }))));
        var tb = el("tbody");
        p.programs.forEach(function (g) {
          tb.appendChild(el("tr", null, el("td", { text: g.name }), el("td", { text: KIND[g.kind] + (g.target ? ": " + g.target : "") })));
        });
        t.appendChild(tb);
        box.appendChild(t);
      }
      drivePicker();
    }

    function picks() {
      var out = [];
      Object.keys(S.picks).forEach(function (k) {
        if (!S.picks[k]) return;
        if (k.indexOf("f:") === 0) out.push({ Folder: k.slice(2) });
        else if (k.indexOf("b:") === 0) out.push({ Bookmarks: k.slice(2) });
        else if (k.indexOf("w:") === 0) out.push({ Wifi: k.slice(2) });
        else if (k === "wall") out.push("Wallpaper");
        else if (k === "fonts") out.push("Fonts");
        else if (k === "printers") out.push("Printers");
        else if (k === "programs") out.push("Programs");
      });
      if (S.wifiPasswords && out.some(function (x) { return x.Wifi; })) out.push("WifiPasswords");
      return out;
    }

    function drivePicker() {
      foot.textContent = "";
      foot.appendChild(el("h2", { text: "Where to save the bundle" }));
      foot.appendChild(el("p", { class: "muted", text: "Pick a drive for the bundle. It can't go on the USB stick you will install from, because that stick is erased." + (S.mode === "Beside" ? " Because you are installing beside Windows, a folder on this PC is fine too." : "") }));
      var list = el("div", { role: "radiogroup", "aria-label": "Where to save the bundle" });
      foot.appendChild(list);
      var out = el("div");
      var save = button("Save the bundle", function () {
        var chosen = picks();
        if (!chosen.length) { S.bundleDone = true; setEnabled(cont, true); out.textContent = ""; out.appendChild(el("p", { class: "ok", text: "Nothing is ticked, so there is nothing to save." })); return; }
        if (!S.drive) { out.textContent = ""; out.appendChild(refusal("Choose a drive first.")); return; }
        out.textContent = "";
        var bar = el("progress", { max: "100", value: "0", "aria-label": "Saving the bundle" });
        out.appendChild(bar);
        bridge.call({ SetPicks: { picks: chosen } }).then(function (r) {
          if (r.type !== "Ok") { out.textContent = ""; out.appendChild(refusal(r.words)); return; }
          return bridge.call({ WriteBundle: { drive_token: S.drive } }, function (p) {
            if (p.total) bar.value = Math.min(100, Math.round(100 * p.done / p.total));
          }).then(function (w) {
            out.textContent = "";
            if (w.type === "BundleWritten") { S.bundleDone = true; setEnabled(cont, true); out.appendChild(el("p", { class: "ok", role: "status", text: w.words })); }
            else out.appendChild(refusal(w.words));
          });
        });
      }, { go: true });
      bridge.call("ListDrives").then(function (r) {
        if (r.type !== "Drives") { list.appendChild(refusal(r.words)); return; }
        if (!r.drives.length) list.appendChild(el("p", { text: "No drive was found to save to. Plug in an external drive, then go back and forward again." }));
        r.drives.forEach(function (d, i) {
          var id = "drive-" + i;
          var rb = el("input", { type: "radio", name: "drive", id: id, value: d.token });
          rb.addEventListener("change", function () { S.drive = d.token; });
          list.appendChild(el("div", { class: "row" }, rb, el("label", { for: id, text: d.label + ", about " + gb(d.free_mb) + " GB free" })));
        });
      });
      foot.appendChild(save);
      foot.appendChild(out);
    }

    box.appendChild(el("p", { text: "Looking for what you could bring…" }));
    bridge.call("CollectPlan").then(function (r) {
      if (r.type === "Plan") paint(r); else { box.textContent = ""; box.appendChild(refusal(r.words)); }
    });
  }

  // ---------- 4. Make room (beside Windows only) ----------
  function viewRoom() {
    head("Make room", "Plutos needs its own space on the disk. Windows' own tool makes C: smaller. Your files stay where they are.");
    var box = el("div");
    main.appendChild(box);
    var cont = button("Continue", function () { go("usb"); }, { go: true, disabled: !S.roomDone });
    main.appendChild(nav("bring", cont));
    box.appendChild(el("p", { text: "Asking Windows how much can be freed…" }));
    bridge.call("ShrinkPlan").then(function (r) {
      box.textContent = "";
      if (r.type !== "ShrinkInfo") { box.appendChild(refusal(r.words)); return; }
      S.plan = r;
      if (r.refusal) { notEnough(r); return; }
      var min = gb(r.min_free_mb), max = Math.max(min, gb(r.max_free_mb));
      box.appendChild(el("p", { text: "Windows says up to about " + max + " GB can be freed (" + gb(r.already_free_mb) + " GB is already free). Plutos OS needs at least " + min + " GB." }));
      var val = el("output", { id: "gbval", text: min + " GB" });
      var slider = el("input", { type: "range", id: "room", min: String(min), max: String(max), step: "1", value: String(min), "aria-valuetext": min + " GB" });
      slider.addEventListener("input", function () { val.textContent = slider.value + " GB"; slider.setAttribute("aria-valuetext", slider.value + " GB"); });
      box.appendChild(el("p", null, el("label", { for: "room", text: "How much room for Plutos OS: " }), val));
      box.appendChild(slider);
      box.appendChild(el("p", { class: "muted", text: "Back-up: " + (S.backup ? "done, or skipped on purpose." : "not done yet.") }));
      var yes = el("input", { type: "checkbox", id: "roomok" });
      box.appendChild(el("div", { class: "row" }, yes, el("label", { for: "roomok", text: "Yes, make Windows smaller by this much. I know it takes a few minutes and I should not turn the PC off." })));
      var out = el("div");
      var run = button("Make room", function () {
        if (!S.backup) { out.textContent = ""; out.appendChild(refusal("Please go back and back up your files first, or choose to skip.")); return; }
        if (!yes.checked) { out.textContent = ""; out.appendChild(refusal("Please tick the box to confirm.")); return; }
        out.textContent = "";
        out.appendChild(el("p", { text: "Making room. Please wait and do not turn the PC off…", role: "status" }));
        bridge.call({ ShrinkWindows: { mb: Number(slider.value) * 1024, confirm: r.confirm_word } }).then(function (s) {
          out.textContent = "";
          if (s.type === "Shrunk") {
            S.roomDone = s.enough;
            setEnabled(cont, s.enough);
            out.appendChild(el("p", { class: s.enough ? "ok" : "notice", role: "status", text: s.words + " Free space now: about " + gb(s.free_mb_after) + " GB." }));
            if (s.restart_into_usb) out.appendChild(el("p", { text: "Don't restart yet. Make the USB stick in the next step, then restart into the stick." }));
            else out.appendChild(replaceOffer());
          } else {
            out.appendChild(refusal(s.words));
            out.appendChild(replaceOffer());
          }
        });
      }, { go: true });
      box.appendChild(run);
      box.appendChild(out);
    });
    function replaceOffer() {
      return el("div", null, el("p", { text: "You can also choose Replace, which uses the whole disk and needs no room from Windows (back up first)." }),
        button("Choose Replace instead", function () {
          bridge.call({ SetMode: { mode: "Replace" } }).then(function () { S.mode = "Replace"; S.bundleDone = false; S.drive = null; go("bring"); });
        }));
    }
    function notEnough(r) {
      box.appendChild(el("div", { class: "notice", role: "alert", text: r.refusal }));
      if (r.offer_replace) box.appendChild(replaceOffer());
    }
  }

  // ---------- 5. Make the USB ----------
  function viewUsb() {
    head("Make the USB stick", "Plutos OS is downloaded, checked against its signature, and written to a USB stick you choose.");
    if (S.mode === "Beside" && !S.roomDone) {
      main.appendChild(el("div", { class: "notice", text: "You have not made room yet. Go back to “Make room” first, or the installer will have no space beside Windows." }));
    }
    var dl = el("div");
    var sticks = el("div");
    main.appendChild(dl);
    main.appendChild(sticks);
    main.appendChild(nav(prev("usb")));

    function paintDownload() {
      dl.textContent = "";
      dl.appendChild(el("h2", { text: "1. Download and check" }));
      if (S.verified) { dl.appendChild(el("p", { class: "ok", text: "The image is downloaded and its signature checks out." })); return; }
      dl.appendChild(el("p", { class: "muted", text: "Pressing the button downloads the latest Plutos OS image from its public release page. Nothing else is sent." }));
      var out = el("div");
      var bar = el("progress", { max: "100", value: "0", "aria-label": "Download progress" });
      var b = button("Download Plutos OS", function () {
        out.textContent = ""; out.appendChild(bar);
        bridge.call("DownloadImage", function (p) { if (p.total) bar.value = Math.min(100, Math.round(100 * p.done / p.total)); }).then(function (r) {
          if (r.type !== "Downloaded") { out.textContent = ""; out.appendChild(refusal(r.words)); return; }
          S.image = true;
          out.textContent = "";
          out.appendChild(el("p", { text: "Checking the image…", role: "status" }));
          return bridge.call("VerifyImage").then(function (v) {
            if (v.type === "Verified") { S.verified = true; paintDownload(); paintSticks(); }
            else { out.textContent = ""; out.appendChild(refusal(v.words)); }
          });
        });
      }, { go: true });
      dl.appendChild(b);
      dl.appendChild(out);
    }

    function paintSticks() {
      sticks.textContent = "";
      if (!S.verified) return;
      sticks.appendChild(el("h2", { text: "2. Pick the stick" }));
      sticks.appendChild(el("div", { class: "notice danger", role: "note", text: "Warning: everything on the stick you pick will be erased." }));
      var list = el("div", { role: "radiogroup", "aria-label": "USB sticks" });
      var typedRow = el("div");
      var out = el("div");
      var write = button("Write the stick", function () {
        var st = chosen();
        if (!st) return;
        out.textContent = "";
        var bar = el("progress", { max: "100", value: "0", "aria-label": "Writing the stick" });
        out.appendChild(bar);
        bridge.call({ WriteStick: { token: st.token, typed_name: field.value } }, function (p) { if (p.total) bar.value = Math.min(100, Math.round(100 * p.done / p.total)); }).then(function (r) {
          out.textContent = "";
          if (r.type === "StickWritten") {
            S.finished = true;
            out.appendChild(el("p", { class: "ok", role: "status", text: r.words }));
            out.appendChild(el("h2", { text: "Next" }));
            out.appendChild(el("p", { text: "Keep the stick plugged in, restart the PC, and choose the USB stick from the start-up menu (often F12, F2 or Esc)." + (S.mode === "Beside" && S.roomDone ? " The room you made is ready for Plutos OS." : "") }));
          } else out.appendChild(refusal(r.words));
        });
      }, { go: true, disabled: true });
      var field = el("input", { type: "text", id: "stickname", autocomplete: "off", "aria-describedby": "stickhelp" });
      function chosen() { return (S.sticks || []).filter(function (s) { return s.token === S.stick && s.usable; })[0]; }
      function update() { var st = chosen(); setEnabled(write, !!st && field.value === st.name && st.name.length > 0); }
      field.addEventListener("input", update);
      function paintTyped() {
        typedRow.textContent = "";
        var st = chosen();
        if (!st) return;
        typedRow.appendChild(el("p", { id: "stickhelp", text: "To be sure, type the stick's name exactly as shown: " + st.name }));
        typedRow.appendChild(el("label", { for: "stickname", class: "sr", text: "Type the stick's name" }));
        typedRow.appendChild(field);
        typedRow.appendChild(write);
        field.value = "";
        update();
      }
      function load() {
        list.textContent = "";
        bridge.call("ListSticks").then(function (r) {
          S.sticks = r.sticks || [];
          if (!S.sticks.length) list.appendChild(el("p", { text: "No USB stick was found. Plug one in (8 GB or more) and press “Look again”." }));
          S.sticks.forEach(function (s, i) {
            var id = "stick-" + i;
            var rb = el("input", { type: "radio", name: "stick", id: id, value: s.token, disabled: !s.usable });
            rb.addEventListener("change", function () { S.stick = s.token; paintTyped(); });
            list.appendChild(el("div", { class: "row" }, rb, el("label", { for: id, text: s.name + " (" + s.size_gb + " GB)" + (s.usable ? "" : ": can't be used. " + s.why_not) })));
          });
        });
      }
      sticks.appendChild(list);
      sticks.appendChild(button("Look again", load));
      sticks.appendChild(typedRow);
      sticks.appendChild(out);
      load();
    }
    paintDownload();
    paintSticks();
  }

  if (!bridge) { main.textContent = "This page needs the Plutos assistant program."; return; }
  go("check");
})();
