// Injected by Condor into every document in the content view (top frame only). It has no
// IPC: it keeps each document's scroll position and text selection in this view's session
// storage, so moving between documents and back puts you where you were. Condor also
// polls `__condor.state()` to keep them across restarts, and calls `__condor.restore()`
// with the saved values when this session has none.
(function () {
  if (window.top !== window || window.__condor) return;
  var key = "condor:" + location.pathname + location.search;  // source and rendered views apart
  // Nothing is saved until a restore has run or the reader has touched the page, so a stray
  // event during loading can't record "top of page" over the saved position.
  var armed = false, restoring = false, timer = null, wanted = null;

  function nodePath(n) {
    var p = [];
    while (n && n !== document.documentElement) {
      var parent = n.parentNode;
      if (!parent) return null;
      p.unshift(Array.prototype.indexOf.call(parent.childNodes, n));
      n = parent;
    }
    return n ? p : null;
  }
  function nodeAt(p) {
    var n = document.documentElement;
    for (var i = 0; n && i < p.length; i++) n = n.childNodes[p[i]];
    return n || null;
  }
  function selection() {
    var s = window.getSelection();
    if (!s || s.rangeCount === 0 || s.isCollapsed) return null;
    var a = nodePath(s.anchorNode), f = nodePath(s.focusNode);
    return a && f ? { a: a, ao: s.anchorOffset, f: f, fo: s.focusOffset } : null;
  }
  function state() {
    return { x: Math.round(window.scrollX), y: Math.round(window.scrollY), sel: selection() };
  }
  function save() {
    if (restoring || !armed) return;
    try { sessionStorage.setItem(key, JSON.stringify(state())); } catch (e) {}
  }
  function saveSoon() {
    if (!timer) timer = setTimeout(function () { timer = null; save(); }, 200);
  }
  var armedByUser = false;
  function userActs() { restoring = false; armed = true; armedByUser = true; }

  function apply(st) {
    if (!st) return;
    wanted = st;
    var x = st.x || 0, y = st.y || 0, n = 0;
    if (st.sel) {
      try {
        var a = nodeAt(st.sel.a), f = nodeAt(st.sel.f);
        if (a && f) window.getSelection().setBaseAndExtent(a, st.sel.ao, f, st.sel.fo);
      } catch (e) {}
    }
    if (x === 0 && y === 0) return;
    // Retry for a while: images and fonts may still be changing the page height.
    restoring = true;
    (function step() {
      if (!restoring) return;
      window.scrollTo(x, y);
      if ((Math.abs(window.scrollY - y) > 2 || Math.abs(window.scrollX - x) > 2) && n++ < 30) setTimeout(step, 100);
      else restoring = false;
    })();
  }

  window.__condor = {
    state: state,
    hasSession: function () { try { return !!sessionStorage.getItem(key); } catch (e) { return false; } },
    restore: function (st) { if (!this.hasSession()) apply(st); armed = true; },
    // For pages that build themselves after loading (the built-in Word and PDF views):
    // restore again now that the page has its full height, unless the reader has moved
    // since; then go to a bookmark that was waiting for the page.
    again: function () { if (wanted && !armedByUser) apply(wanted); tryGoto(); },
    locate: locate,
    goto: function (b) { pendingGoto = b; tryGoto(); },
  };

  // ----- Bookmarks. locate(): where the reader is, for a new bookmark; goto(): back there.
  // Pages that build themselves set __condorBusy until they call again(); pages with pages
  // of their own (the PDF view) add __condorLocate / __condorGoto.
  var pendingGoto = null;
  function tryGoto() {
    if (!pendingGoto || window.__condorBusy) return;
    var b = pendingGoto;
    pendingGoto = null;
    doGoto(b);
  }
  function viewName() {
    var q = location.search.slice(1).split("&");
    return q.indexOf("docx") >= 0 ? "web" : q.indexOf("converted") >= 0 ? "pdf" : q.indexOf("source") >= 0 ? "source" : "";
  }
  function squash(t) { return String(t || "").replace(/\s+/g, " ").trim(); }
  // Some text at the top of the view, for a bookmark made without a selection.
  function nearText() {
    var ys = [30, 70, 120, 200, 300], xs = [0.3, 0.5, 0.15, 0.7];
    for (var i = 0; i < ys.length; i++) for (var j = 0; j < xs.length; j++) {
      var r = document.caretRangeFromPoint && document.caretRangeFromPoint(innerWidth * xs[j], ys[i]);
      var n = r && r.startContainer;
      if (n && n.nodeType === 3 && !floating(n.parentElement)) {
        var t = squash(n.parentElement ? n.parentElement.innerText || n.textContent : n.textContent);
        if (t.length > 3) return t.slice(0, 200);
      }
    }
    return "";
  }
  // Inside something that floats over the document (a viewer's toolbar, its contents panel).
  function floating(el) {
    for (; el && el !== document.body; el = el.parentElement) {
      var pos = getComputedStyle(el).position;
      if (pos === "fixed" || pos === "sticky") return true;
    }
    return false;
  }
  function locate() {
    var s = window.getSelection();
    var text = s && !s.isCollapsed ? squash(String(s)) : "";
    var el = document.scrollingElement || document.documentElement;
    var top = window.scrollY;
    if (text) { try { top += s.getRangeAt(0).getBoundingClientRect().top; } catch (e) {} }
    var at = { y: Math.round(window.scrollY), top: Math.round(top), h: el.scrollHeight, sel: text ? selection() : null };
    var frac = Math.max(0, Math.min(1, top / Math.max(1, el.scrollHeight)));
    var label = Math.round(frac * 100) + "%";
    var own = window.__condorLocate && window.__condorLocate();
    if (own) {
      for (var k in own) at[k] = own[k];
      if (own.frac != null) frac = own.frac;
      if (own.label) label = own.label;
    }
    return { at: at, text: (text || nearText()).slice(0, 2000), frac: frac, label: label };
  }
  function reveal(r) {
    var box = r.getBoundingClientRect();
    if (box.top < 40 || box.bottom > innerHeight - 20) window.scrollBy(0, box.top - innerHeight / 3);
  }
  function doGoto(b) {
    restoring = false; armed = true; armedByUser = true; wanted = null;
    var at = b.at || {};
    if (window.__condorGoto && window.__condorGoto(b)) { saveSoon(); return; }
    var el = document.scrollingElement || document.documentElement;
    var s = window.getSelection();
    // The same document as when it was made: the same selection.
    if (at.sel && b.text) {
      try {
        var a = nodeAt(at.sel.a), f = nodeAt(at.sel.f);
        if (a && f) {
          s.setBaseAndExtent(a, at.sel.ao, f, at.sel.fo);
          if (squash(String(s)).slice(0, 60) === b.text.slice(0, 60)) { reveal(s.getRangeAt(0)); saveSoon(); return; }
          s.removeAllRanges();
        }
      } catch (e) {}
    }
    // Else about as far through it, and the text nearest there if it can be found.
    var y = b.view === viewName() && at.h === el.scrollHeight && at.top != null ? at.top : (b.frac || 0) * el.scrollHeight;
    if (!(at.sel && b.text && findNear(b.text.slice(0, 120), y))) window.scrollTo(0, Math.max(0, y - innerHeight / 3));
    saveSoon();
  }
  // The match of t nearest y (document px), selected (window.find steps through matches).
  function findNear(t, y) {
    if (!window.find) return false;
    var s = window.getSelection(), best = null, bd = Infinity, n = 0;
    s.removeAllRanges();
    while (n++ < 300 && window.find(t, false, false, false)) {
      var r = s.getRangeAt(0), d = Math.abs(r.getBoundingClientRect().top + window.scrollY - y);
      if (d < bd) { bd = d; best = r.cloneRange(); }
    }
    s.removeAllRanges();
    if (!best) return false;
    s.addRange(best);
    window.scrollTo(0, 0);
    reveal(best);
    return true;
  }

  function start() {
    var saved = null;
    try { saved = JSON.parse(sessionStorage.getItem(key) || "null"); } catch (e) {}
    if (saved) { apply(saved); armed = true; }
  }
  // Rendered Markdown: a contents menu (☰) built from the headings, open beside the page
  // (stays open from one document to the next). Long lists start folded to two levels; ▸
  // opens a section. Kept outside <body>, so copying the whole document leaves it out.
  function contents() {
    if (!document.body || !document.body.classList.contains("markdown-body")) return;
    var hs = Array.prototype.filter.call(document.body.querySelectorAll("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]"),
      function (h) { return h.textContent.trim(); });
    var top = 9;
    hs.forEach(function (h) { top = Math.min(top, +h.tagName[1]); });
    // At most four levels, counted from the document's top heading level.
    hs = hs.filter(function (h) { return +h.tagName[1] - top < 4; });
    if (hs.length < 3) return;
    var lv = hs.map(function (h) { return +h.tagName[1] - top; });
    var levels = Math.max.apply(null, lv) + 1;
    // How many of those levels show: chosen per document (all of them unless chosen).
    var depthKey = "condor-md-toc-depth:" + location.pathname, depth = levels;
    try { var sd = +localStorage.getItem(depthKey); if (sd >= 1 && sd <= levels) depth = sd; } catch (e) {}
    // The top level is a lone title: fold under the level below it instead.
    var tops = lv.filter(function (l) { return l === 0; }).length;
    var foldAt = (tops === 1 && hs.length > 1 ? 1 : 0);
    var fold = hs.length > 30;
    var btn = document.createElement("button");
    btn.id = "cdr-toc-btn"; btn.title = "Contents"; btn.textContent = "\u2630";
    var panel = document.createElement("nav");
    panel.id = "cdr-toc"; panel.hidden = true;
    var head = document.createElement("div");
    head.className = "toc-head";
    var ttl = document.createElement("span"); ttl.textContent = "Contents";
    var all = document.createElement("button");
    all.className = "toc-all";
    var close = document.createElement("button");
    close.textContent = "\u00d7"; close.title = "Close";
    var sp = document.createElement("span"); sp.className = "sp";
    // Long entries wrap, or stay on one line (cut short, in full on hover): per document.
    var wrapBtn = document.createElement("button");
    wrapBtn.className = "toc-wrap"; wrapBtn.textContent = "\u21b5";
    var wrapKey = "condor-md-toc-nowrap:" + location.pathname;
    function setWrap(on, keep) {
      panel.classList.toggle("nowrap", !on);
      wrapBtn.classList.toggle("on", on);
      wrapBtn.title = on ? "Long entries wrap (click: one line each)" : "One line each (click: wrap long entries)";
      if (keep) try { if (on) localStorage.removeItem(wrapKey); else localStorage.setItem(wrapKey, "1"); } catch (e) {}
    }
    wrapBtn.onclick = function () { setWrap(panel.classList.contains("nowrap"), true); };
    var depthSel = document.createElement("select");
    depthSel.className = "toc-depth"; depthSel.title = "Heading levels shown";
    for (var d = 1; d <= levels; d++) {
      var o = document.createElement("option");
      o.value = String(d); o.textContent = d === 1 ? "1 level" : d + " levels";
      depthSel.append(o);
    }
    depthSel.value = String(depth);
    depthSel.onchange = function () {
      depth = +depthSel.value;
      try { if (depth === levels) localStorage.removeItem(depthKey); else localStorage.setItem(depthKey, String(depth)); } catch (e) {}
      layout();
    };
    if (levels > 1) head.append(ttl, sp, depthSel, wrapBtn, all, close);
    else head.append(ttl, sp, wrapBtn, all, close);
    panel.append(head);
    // Each entry's parent (the nearest entry above it at a shallower level).
    var parent = [], stack = [];
    lv.forEach(function (l, i) {
      while (stack.length && lv[stack[stack.length - 1]] >= l) stack.pop();
      parent[i] = stack.length ? stack[stack.length - 1] : -1;
      stack.push(i);
    });
    // Whether an entry has entries under it at the levels shown.
    var kids = [];
    function findKids() {
      kids = hs.map(function () { return false; });
      parent.forEach(function (p, j) { if (p >= 0 && lv[j] < depth) kids[p] = true; });
    }
    findKids();
    var open = hs.map(function (h, i) { return !fold || lv[i] < foldAt; });
    // Which sections are open and how far the list is scrolled, kept per document (the
    // newest 100), so coming back to a document finds the panel as it was left.
    var stateKey = "condor-md-toc-state:" + location.pathname, kept = null;
    try { kept = JSON.parse(localStorage.getItem(stateKey) || "null"); } catch (e) {}
    if (kept && kept.open) {
      var ids = {};
      kept.open.forEach(function (id) { ids[id] = true; });
      open = hs.map(function (h) { return !!ids[h.id]; });
    }
    var keepTimer = null;
    function keep() { if (!keepTimer) keepTimer = setTimeout(keepNow, 300); }
    window.addEventListener("pagehide", function () { if (keepTimer) keepNow(); });
    function keepNow() {
        clearTimeout(keepTimer); keepTimer = null;
        try {
          var st = { open: hs.filter(function (h, i) { return open[i]; }).map(function (h) { return h.id; }),
            top: panel.hidden ? (kept && kept.top) || 0 : Math.round(panel.scrollTop) };
          localStorage.setItem(stateKey, JSON.stringify(st));
          var docs = [];
          try { docs = JSON.parse(localStorage.getItem("condor-md-toc-docs") || "[]"); } catch (e) {}
          docs = docs.filter(function (d) { return d !== location.pathname; });
          docs.push(location.pathname);
          while (docs.length > 100) localStorage.removeItem("condor-md-toc-state:" + docs.shift());
          localStorage.setItem("condor-md-toc-docs", JSON.stringify(docs));
        } catch (e) {}
    }
    panel.addEventListener("scroll", function () { if (!restoringPanel) keep(); }, { passive: true });
    var restoringPanel = false;
    var items = hs.map(function (h, i) {
      var a = document.createElement("a");
      a.className = "l" + Math.min(lv[i], 2);
      a.style.paddingLeft = 6 + 14 * lv[i] + "px";
      var tw = document.createElement("span");
      tw.className = "tw";
      tw.onclick = function (e) { if (!kids[i]) return; e.preventDefault(); e.stopPropagation(); open[i] = !open[i]; layout(); keep(); };
      var t = document.createElement("span");
      t.textContent = h.textContent.trim();
      a.append(tw, t);
      a.title = t.textContent;
      a.href = "#" + h.id;
      a.onclick = function (e) { e.preventDefault(); armed = true; h.scrollIntoView({ block: "start" }); };
      panel.append(a);
      return a;
    });
    function shown(i) {
      if (lv[i] >= depth) return false;
      for (var p = parent[i]; p >= 0; p = parent[p]) if (!open[p]) return false;
      return true;
    }
    function layout() {
      findKids();
      items.forEach(function (a, i) {
        a.hidden = !shown(i);
        a.firstChild.textContent = kids[i] ? (open[i] ? "\u25be" : "\u25b8") : "";
      });
      var anyShut = open.some(function (o, i) { return kids[i] && !o; });
      all.textContent = anyShut ? "\u229e" : "\u229f";
      all.title = anyShut ? "Open every section" : "Fold to the main sections";
      current = -1; mark();
    }
    all.onclick = function () {
      var anyShut = open.some(function (o, i) { return kids[i] && !o; });
      open = open.map(function (o, i) { return anyShut || lv[i] < foldAt; });
      layout(); keep();
    };
    var current = -1;
    function mark() {
      if (panel.hidden) return;
      var i = 0;
      hs.forEach(function (h, j) { if (h.getBoundingClientRect().top < 12) i = j; });
      while (i >= 0 && !shown(i)) i = parent[i];
      if (i < 0 || i === current) return;
      items.forEach(function (a) { a.classList.remove("cur"); });
      items[i].classList.add("cur");
      current = i;
      items[i].scrollIntoView({ block: "nearest" });
    }
    function show(on) {
      panel.hidden = !on;
      document.documentElement.classList.toggle("toc-open", on);
      btn.classList.toggle("on", on);
      try { localStorage.setItem("condor-md-toc", on ? "1" : "0"); } catch (e) {}
      if (on) {
        // Back where the list was scrolled, then (if that hides it) to the current entry.
        if (kept && kept.top) { restoringPanel = true; panel.scrollTop = kept.top; setTimeout(function () { restoringPanel = false; }, 50); }
        current = -1; mark();
      }
    }
    // Drag the panel's right edge to resize it (kept for every document).
    var grip = document.createElement("div");
    grip.className = "grip"; grip.title = "Drag to resize";
    panel.append(grip);
    function width(w) {
      w = Math.max(160, Math.min(Math.round(w), Math.round(window.innerWidth * 0.7)));
      document.documentElement.style.setProperty("--toc-w", w + "px");
      return w;
    }
    try { var sw = +localStorage.getItem("condor-md-toc-w"); if (sw) width(sw); } catch (e) {}
    grip.addEventListener("pointerdown", function (e) {
      e.preventDefault();
      grip.setPointerCapture(e.pointerId);
      var mv = function (ev) { width(ev.clientX); };
      var up = function (ev) {
        grip.removeEventListener("pointermove", mv); grip.removeEventListener("pointerup", up);
        try { localStorage.setItem("condor-md-toc-w", String(width(ev.clientX))); } catch (x) {}
      };
      grip.addEventListener("pointermove", mv); grip.addEventListener("pointerup", up);
    });
    btn.onclick = function () { show(panel.hidden); };
    close.onclick = function () { show(false); };
    window.addEventListener("scroll", mark, { passive: true });
    var nw = false;
    try { nw = localStorage.getItem(wrapKey) === "1"; } catch (e) {}
    setWrap(!nw, false);
    document.documentElement.classList.add("has-toc");
    document.documentElement.append(panel, btn);
    layout();
    var saved = null;
    try { saved = localStorage.getItem("condor-md-toc"); } catch (e) {}
    if (saved === "1") show(true);
  }

  // Rendered Markdown: links that leave Condor (web, mail) get an ↗ mark, and pointing at any
  // link shows where it goes in a box at the bottom of the view, as a browser's status bar does.
  function links() {
    if (!document.body || !document.body.classList.contains("markdown-body")) return;
    var as = document.body.querySelectorAll("a[href]");
    for (var i = 0; i < as.length; i++) {
      var u = outside(as[i]);
      if (u) as[i].classList.add("cdr-ext");
    }
    var tip = document.createElement("div");
    tip.id = "cdr-link";
    tip.hidden = true;
    document.documentElement.appendChild(tip);
    function outside(a) {
      try {
        var x = new URL(a.getAttribute("href"), location.href);
        return /^(https?|mailto):$/.test(x.protocol) && x.host !== location.host ? x.href : null;
      } catch (e) { return null; }
    }
    function where(a) {
      var u = outside(a);
      if (u) return { ext: true, text: decodeURI(u) };
      var x = new URL(a.getAttribute("href"), location.href);
      if (x.pathname === location.pathname && x.hash) return { ext: false, text: decodeURIComponent(x.hash) };
      var p = decodeURIComponent(x.pathname).replace(/^\/+/, "");
      return { ext: false, text: p + (x.hash ? decodeURIComponent(x.hash) : "") };
    }
    function over(e) {
      var a = e.target && e.target.closest ? e.target.closest("a[href]") : null;
      if (!a || !document.body.contains(a)) { tip.hidden = true; return; }
      var w;
      try { w = where(a); } catch (err) { tip.hidden = true; return; }
      tip.textContent = (w.ext ? "↗ " : "") + w.text;
      tip.className = w.ext ? "ext" : "";
      // Out of the pointer's way: the bottom right when it is near the bottom left.
      var r = a.getBoundingClientRect();
      tip.classList.toggle("right", r.bottom > window.innerHeight - 60 && r.left < window.innerWidth / 2);
      tip.hidden = false;
    }
    document.addEventListener("mouseover", over);
    document.addEventListener("focusin", over);
    document.addEventListener("mouseout", function (e) {
      if (!e.relatedTarget || !e.relatedTarget.closest || !e.relatedTarget.closest("a[href]")) tip.hidden = true;
    });
    window.addEventListener("scroll", function () { tip.hidden = true; }, { passive: true });
  }
  function begin() { try { contents(); } catch (e) {} try { links(); } catch (e) {} start(); }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", begin);
  else begin();

  // The reader taking over ends a restore in progress.
  ["wheel", "mousedown", "keydown", "touchstart"].forEach(function (t) {
    window.addEventListener(t, userActs, { capture: true, passive: true });
  });
  // Ctrl+U switches between the rendered and source views (the sidebar does the same).
  window.addEventListener("keydown", function (e) {
    if (!e.ctrlKey || e.altKey || e.shiftKey || (e.key !== "u" && e.key !== "U")) return;
    if (!/\.(md|markdown|mdown|mkd|mdx|html?|xhtml|svg)$/i.test(location.pathname)) return;
    e.preventDefault();
    var source = /(^|&)source(&|$)/.test(location.search.slice(1));
    location.href = location.pathname + (source ? "" : "?source");
  }, true);
  // Left/Right and Ctrl+PgUp/PgDn page back and forward: a page at a time in documents that
  // have pages (they set __condorPage), else a screenful (Left/Right not when the document
  // scrolls sideways).
  window.addEventListener("keydown", function (e) {
    if (e.altKey || e.metaKey || e.shiftKey) return;
    var arrow = !e.ctrlKey && (e.key === "ArrowLeft" || e.key === "ArrowRight");
    var page = e.ctrlKey && (e.key === "PageUp" || e.key === "PageDown");
    if (!arrow && !page) return;
    var t = e.target;
    if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
    var dir = e.key === "ArrowRight" || e.key === "PageDown" ? 1 : -1;
    if (window.__condorPage) { e.preventDefault(); window.__condorPage(dir); return; }
    var el = document.scrollingElement || document.documentElement;
    if (arrow && el.scrollWidth > el.clientWidth + 2) return;
    e.preventDefault();
    window.scrollBy({ top: dir * Math.max(40, window.innerHeight - 40), behavior: "instant" });
  }, true);
  // Esc returns the keyboard to the tree (Enter there comes back without reloading).
  window.addEventListener("keydown", function (e) {
    if (e.key !== "Escape" || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    fetch("/__condor/tree").catch(function () {});
  });
  window.addEventListener("scroll", saveSoon, { passive: true });
  document.addEventListener("selectionchange", saveSoon);
  window.addEventListener("pagehide", save);
})();
