// The built-in Word view: renders the .docx (fetched raw from Condor) with docx-preview,
// and scales its pages down to fit a narrow pane.
// docx-preview only starts a page at explicit breaks; this flows each page's overflow onto
// new pages (same header and footer), splitting long tables between rows, then numbers them.
function paginate(root) {
  const px = (v) => parseFloat(v) || 0;
  for (let i = 0; i < 500; i++) {
    const pages = [...root.querySelectorAll("section.docx")];
    let moved = false;
    for (const page of pages) {
      const art = page.querySelector(":scope > article");
      if (!art) continue;
      const cs = getComputedStyle(page);
      const limit = page.getBoundingClientRect().top + px(cs.minHeight) - px(cs.paddingBottom) + 1;
      const kids = [...art.children];
      let cut = kids.findIndex((k) => k.getBoundingClientRect().bottom > limit);
      if (cut < 0) continue;
      let carry = null;
      const k = kids[cut];
      // A table that overflows: its rows that fit stay, the rest continue on the next page.
      if (k.tagName === "TABLE") {
        const rows = [...k.querySelectorAll(":scope > tbody > tr, :scope > tr")];
        const r = rows.findIndex((row) => row.getBoundingClientRect().bottom > limit);
        if (r > 0) {
          carry = k.cloneNode(false);
          for (const c of k.children) if (c.tagName !== "TBODY" && c.tagName !== "TR") carry.append(c.cloneNode(true));
          const body = rows[0].parentElement.tagName === "TBODY" ? document.createElement("tbody") : carry;
          if (body !== carry) carry.append(body);
          for (const row of rows.slice(r)) body.append(row);
          cut++;
        }
      }
      // Headings and titles go with what follows them (as Word keeps them).
      if (!carry) {
        // (A short line just before table-of-contents entries is their title.)
        const heading = (e) => e && e.tagName === "P" && (/\bdocx_(heading\d|title|subtitle|tocheading)\b/i.test(e.className) ||
          (e.textContent.trim().length < 60 && !/\bdocx_toc\d\b/.test(e.className) &&
           /\bdocx_toc\d\b/.test((e.nextElementSibling || {}).className || "")));
        let c = cut;
        while (c > 1 && heading(kids[c - 1])) c--;
        if (c > 0 && c < cut) cut = c;
      }
      // A single block taller than a page stays where it is.
      if (cut === 0 && !carry) cut = 1;
      const rest = kids.slice(cut);
      if (!rest.length && !carry) continue;
      const next = page.cloneNode(false);
      for (const c of page.children) next.append(c === art ? document.createElement("article") : c.cloneNode(true));
      const nart = next.querySelector(":scope > article");
      if (carry) nart.append(carry);
      for (const r of rest) nart.append(r);
      page.after(next);
      moved = true;
      break;
    }
    if (!moved) break;
  }
  // Drop pages left with nothing on them; then number the pages.
  for (const page of root.querySelectorAll("section.docx")) {
    const art = page.querySelector(":scope > article");
    if (art && !art.textContent.trim() && !art.querySelector("img, svg, table")) page.remove();
  }
  // Page-number fields (marked by pageFields below) get this page's number, or the count.
  const all = [...root.querySelectorAll("section.docx")];
  all.forEach((page, i) => {
    const w = document.createTreeWalker(page, NodeFilter.SHOW_TEXT);
    for (let t; (t = w.nextNode());) {
      if (t.data.includes("\uE000")) t.data = t.data.replace(/\uE000P/g, String(i + 1)).replace(/\uE000[NS]/g, String(all.length));
    }
  });
}

// docx-preview drops simple fields and shows a complex field's saved result (the number the
// page had when Word last saved it, on every page). Mark PAGE, NUMPAGES and SECTIONPAGES fields
// with a private-use character and a letter, for paginate to fill in, in the field's own format.
function pageFields(xml) {
  const KIND = {PAGE: "P", NUMPAGES: "N", SECTIONPAGES: "S"};
  const kind = (instr) => KIND[((/^\s*([A-Z]+)/.exec(instr || "") || [])[1] || "")];
  const rPr = (x) => (/<w:rPr>[\s\S]*?<\/w:rPr>/.exec(x) || [""])[0];
  const run = (k, x) => "<w:r>" + rPr(x) + "<w:t>\uE000" + k + "</w:t></w:r>";
  xml = xml.replace(/<w:fldSimple\b([^>]*?)(?:\/>|>([\s\S]*?)<\/w:fldSimple>)/g, (whole, attrs, inner) => {
    const k = kind((/\bw:instr="([^"]*)"/.exec(attrs) || [])[1]);
    return k ? run(k, inner || "") : whole;
  });
  return xml.replace(/<w:r\b[^>]*>(?:(?!<\/w:r>)[\s\S])*?<w:fldChar\b[^>]*w:fldCharType="begin"[\s\S]*?<w:fldChar\b[^>]*w:fldCharType="end"[^>]*\/>[\s\S]*?<\/w:r>/g, (whole) => {
    if (whole.split('w:fldCharType="begin"').length !== 2) return whole; // nested fields: leave
    const instr = [...whole.matchAll(/<w:instrText\b[^>]*>([^<]*)<\/w:instrText>/g)].map((m) => m[1]).join("");
    const k = kind(instr);
    if (!k) return whole;
    const result = whole.split('w:fldCharType="separate"')[1] || "";
    const shown = /<w:r\b[^>]*>(?:(?!<\/w:r>)[\s\S])*?<w:t\b/.exec(result);
    return run(k, shown ? shown[0] : whole);
  });
}

// Table rows deleted with tracked changes: dropped, and a table left with no rows with them.
// Their comment marks go in an empty deleted paragraph after the table, which deletedParagraphs
// then moves to the next paragraph.
function deletedRows(xml) {
  const MARKS = /<w:commentRange(?:Start|End)\b[^>]*\/>|<w:commentReference\b[^>]*\/>/g;
  return xml.replace(/<w:tbl>[\s\S]*?<\/w:tbl>/g, (tbl) => {
    if (tbl.indexOf("<w:tbl>", 1) >= 0) return tbl; // a table inside a table: leave
    let marks = "", kept = 0;
    const out = tbl.replace(/<w:tr\b[^>]*>[\s\S]*?<\/w:tr>/g, (tr) => {
      const pr = /^<w:tr\b[^>]*>\s*(?:<w:tblPrEx>[\s\S]*?<\/w:tblPrEx>\s*)?<w:trPr>((?:(?!<\/w:trPr>)[\s\S])*)<\/w:trPr>/.exec(tr);
      if (!pr || !/<w:del\b/.test(pr[1])) { kept++; return tr; }
      marks += (tr.match(MARKS) || []).map((m) => m.startsWith("<w:commentReference") ? "<w:r>" + m + "</w:r>" : m).join("");
      return "";
    });
    if (out === tbl) return tbl;
    const carry = marks ? "<w:p><w:pPr><w:rPr><w:del w:id=\"0\"/></w:rPr></w:pPr>" + marks + "</w:p>" : "";
    return (kept ? out : "") + carry;
  });
}

// A paragraph deleted with tracked changes (its mark deleted, and nothing left that isn't) is
// left by docx-preview as an empty line, or an empty numbered heading. Drop it, as Word does
// when it hides the markup; its comment marks go to the start of the next paragraph.
function deletedParagraphs(xml) {
  let pending = "";
  return xml.replace(/<w:p\b[^>]*>[\s\S]*?<\/w:p>/g, (p) => {
    if (p.includes("<w:txbxContent")) return p;
    const ppr = /<w:pPr>[\s\S]*?<\/w:pPr>/.exec(p);
    const gone = ppr && /<w:rPr>[\s\S]*?<w:del\b/.test(ppr[0]) &&
      !/<w:(t|drawing|pict|object|tab|br)\b/.test(p.slice(ppr.index + ppr[0].length).replace(/<w:del\b(?:[^>]*[^\/>])?>[\s\S]*?<\/w:del>/g, ""));
    if (gone) {
      pending += (p.match(/<w:commentRange(?:Start|End)\b[^>]*\/>|<w:commentReference\b[^>]*\/>/g) || [])
        .map((m) => m.startsWith("<w:commentReference") ? "<w:r>" + m + "</w:r>" : m).join("");
      return "";
    }
    if (!pending) return p;
    const at = ppr ? ppr.index + ppr[0].length : p.indexOf(">") + 1;
    const out = p.slice(0, at) + pending + p.slice(at);
    pending = "";
    return out;
  });
}

// Tracked deletions aren't shown, and docx-preview drops everything in them, including the
// marks where a comment starts or ends and its reference. Keep those marks, just after the deletion.
function commentsOutOfDeletions(xml) {
  xml = deletedParagraphs(deletedRows(xml));
  return xml.replace(/<w:del\b(?:[^>]*[^\/>])?>([\s\S]*?)<\/w:del>/g, (whole, inner) => {
    const marks = inner.match(/<w:commentRange(?:Start|End)\b[^>]*\/>|<w:commentReference\b[^>]*\/>/g);
    return marks ? whole + marks.map((m) => m.startsWith("<w:commentReference") ? "<w:r>" + m + "</w:r>" : m).join("") : whole;
  });
}

// Comments: docx-preview (renderComments) puts each one's author, date and text in a pop-over
// after its reference mark, and HTML comments where its range starts and ends. Before paginating
// (and caching), keep the comments' data in a hidden #cm-data, mark the text each covers
// (span.cm-hl, data-c: the ids of the comments over it), and leave span.cm-at where the reference was.
function gatherComments(root) {
  const data = document.createElement("div");
  data.id = "cm-data";
  data.hidden = true;
  // A comment whose end mark is missing covers only the paragraph (or cell) it starts in.
  const ends = new Set();
  const pre = document.createTreeWalker(root, NodeFilter.SHOW_COMMENT);
  for (let n, m; (n = pre.nextNode());) if ((m = /^end of comment #(\S+)$/.exec(n.data))) ends.add(m[1]);
  const refs = [], wraps = [], open = new Map();
  const w = document.createTreeWalker(root, NodeFilter.SHOW_COMMENT | NodeFilter.SHOW_TEXT);
  for (let n; (n = w.nextNode());) {
    if (n.nodeType === Node.TEXT_NODE) {
      if (!open.size || !n.data.trim() || n.parentElement.closest(".docx-comment-popover")) continue;
      for (const [id, blk] of open) if (blk !== undefined && !(blk && blk.contains(n))) open.delete(id);
      if (open.size) wraps.push([n, [...open.keys()].join(" ")]);
      continue;
    }
    let m;
    if ((m = /^start of comment #(\S+)$/.exec(n.data))) open.set(m[1], ends.has(m[1]) ? undefined : n.parentElement && n.parentElement.closest("p, td"));
    else if ((m = /^end of comment #(\S+)$/.exec(n.data))) open.delete(m[1]);
    else if ((m = /^comment #(\S+) by ([\s\S]*) on (\S*)$/.exec(n.data))) refs.push({n, id: m[1], author: m[2], date: m[3]});
  }
  for (const [t, ids] of wraps) {
    const s = document.createElement("span");
    s.className = "cm-hl";
    s.dataset.c = ids;
    t.replaceWith(s);
    s.append(t);
  }
  for (const r of refs) {
    const mark = r.n.nextSibling, pop = mark && mark.nextSibling;
    const at = document.createElement("span");
    at.className = "cm-at";
    at.dataset.c = r.id;
    r.n.replaceWith(at);
    const d = document.createElement("div");
    d.dataset.c = r.id;
    d.dataset.author = r.author;
    const dt = /^(\d{4}-\d\d-\d\d)T(\d\d:\d\d)/.exec(r.date);
    d.dataset.date = dt ? dt[1] + " " + dt[2] : "";
    if (pop && pop.classList && pop.classList.contains("docx-comment-popover")) {
      d.textContent = [...pop.children].slice(2).map((e) => e.textContent).join("\n").trim();
      pop.remove();
    }
    if (mark && mark.classList && mark.classList.contains("docx-comment-ref")) mark.remove();
    data.append(d);
  }
  if (refs.length) root.append(data);
}

// The contents menu, in a panel that stays open beside the pages and marks the current
// section: the document's own table of contents (its entries link to the sections), else its
// headings (Heading 1-9), numbered as the document numbers them.
function fromToc(root) {
  const out = [];
  for (const p of root.querySelectorAll("article p[class*='docx_toc']")) {
    const level = +(p.className.match(/\bdocx_toc(\d)\b/) || [])[1];
    const a = p.querySelector("a[href^='#']");
    const target = a && document.getElementById(decodeURIComponent(a.getAttribute("href").slice(1)));
    const e = target && (target.closest("p") || target);
    if (!level || !e) continue;
    const first = (a.firstElementChild || {}).textContent || "";
    const num = /^\d+(\.\d+)*\.?$/.test(first.trim()) ? first.trim().replace(/\.$/, "") : "";
    let text = e.textContent.replace(/\s+/g, " ").trim();
    if (num && text.startsWith(num + " ")) text = text.slice(num.length + 1);
    if (text) out.push({e, level, text, num, fixed: true});
  }
  return out;
}
function contents(root) {
  let hs = fromToc(root);
  if (hs.length < 2) hs = [...root.querySelectorAll("article p[class*='docx_heading']")]
    .map((e) => ({e, level: +(e.className.match(/\bdocx_heading(\d)\b/) || [])[1], text: e.textContent.replace(/\s+/g, " ").trim()}))
    .filter((h) => h.level && h.text);
  if (hs.length < 2) return;
  const counts = [];
  for (const h of hs) {
    if (h.fixed || !/\bdocx-num-/.test(h.e.className)) continue;
    counts.length = h.level;
    for (let i = 0; i < h.level - 1; i++) counts[i] = counts[i] || 0;
    counts[h.level - 1] = (counts[h.level - 1] || 0) + 1;
    h.num = counts.slice(0, h.level).join(".");
  }
  const top = Math.min(...hs.map((h) => h.level));
  const btn = document.createElement("button");
  btn.id = "toc-btn";
  btn.title = "Contents";
  btn.textContent = "\u2630";
  const panel = document.createElement("nav");
  panel.id = "toc";
  panel.hidden = true;
  const head = document.createElement("div");
  head.className = "toc-head";
  head.textContent = "Contents";
  const close = document.createElement("button");
  close.textContent = "\u00d7";
  close.title = "Close";
  head.append(close);
  panel.append(head);
  const items = hs.map((h) => {
    const a = document.createElement("a");
    a.style.paddingLeft = 10 + 14 * (h.level - top) + "px";
    a.className = "l" + (h.level - top);
    if (h.num) {
      const n = document.createElement("span");
      n.className = "num";
      n.textContent = h.num;
      a.append(n);
    }
    a.append(h.text);
    a.onclick = (e) => { e.preventDefault(); h.e.scrollIntoView({block: "start"}); };
    panel.append(a);
    return a;
  });
  const show = (on) => {
    panel.hidden = !on;
    document.body.classList.toggle("toc-open", on);
    btn.classList.toggle("on", on);
    try { localStorage.setItem("condor-docx-toc", on ? "1" : "0"); } catch (e) {}
    if (on) mark();
    dispatchEvent(new Event("resize"));
  };
  let current = -1;
  const mark = () => {
    if (panel.hidden) return;
    let i = 0;
    hs.forEach((h, j) => { if (h.e.getBoundingClientRect().top < 12) i = j; });
    if (i === current) return;
    if (current >= 0) items[current].classList.remove("cur");
    items[i].classList.add("cur");
    current = i;
    items[i].scrollIntoView({block: "nearest"});
  };
  btn.onclick = () => show(panel.hidden);
  close.onclick = () => show(false);
  addEventListener("scroll", mark, {passive: true});
  document.body.append(panel, btn);
  let saved = null;
  try { saved = localStorage.getItem("condor-docx-toc"); } catch (e) {}
  if (saved === "1") show(true);
}

// The bar (top right): the page in view of the page count, and the comments' button. The list
// of comments (by page) opens on the right; hovering over commented text shows its comments,
// and a click in the list goes to the text and pins them until a click elsewhere or Esc.
function bar(root, pages) {
  const b = document.createElement("div");
  b.id = "bar";
  const pg = document.createElement("span");
  pg.className = "pg";
  pg.title = "Page";
  b.append(pg);
  document.body.append(b);
  const showPage = () => {
    let n = 1;
    pages.forEach((p, i) => { if (p.getBoundingClientRect().top < innerHeight / 3) n = i + 1; });
    pg.textContent = n + " / " + pages.length;
  };
  showPage();
  addEventListener("scroll", showPage, {passive: true});
  addEventListener("resize", showPage);

  const data = root.querySelector("#cm-data");
  if (!data) return;
  const spans = {};
  for (const e of root.querySelectorAll(".cm-hl, .cm-at")) {
    for (const id of e.dataset.c.split(" ")) (spans[id] = spans[id] || []).push(e);
  }
  const byId = {};
  const all = [...data.children].map((d) => {
    const id = d.dataset.c, els = (spans[id] || []).filter((e) => e.classList.contains("cm-hl"));
    const at = els[0] || (spans[id] || [])[0];
    const page = at ? pages.indexOf(at.closest("section.docx")) + 1 : 0;
    return byId[id] = {id, author: d.dataset.author, date: d.dataset.date, text: d.textContent, els, at, page,
      quote: els.map((e, i) => (i && e.closest("p, td") !== els[i - 1].closest("p, td") ? " " : "") + e.textContent)
        .join("").replace(/\s+/g, " ").trim(), replies: []};
  });
  // Word keeps a reply as a comment over the same text, just after the one it answers.
  const list = [];
  for (const c of all) {
    const prev = list[list.length - 1];
    if (prev && c.els.length && c.els.length === prev.els.length && c.els.every((e, i) => e === prev.els[i])) prev.replies.push(c);
    else list.push(c);
  }
  const line = (c, el) => {
    const head = document.createElement("div");
    head.className = "cm-head";
    head.textContent = [c.author, c.date].filter(Boolean).join(" \u00b7 ");
    el.append(head);
    if (c.quote && !c.reply) {
      const q = document.createElement("div");
      q.className = "cm-quote";
      q.textContent = "\u201c" + c.quote + "\u201d";
      el.append(q);
    }
    if (c.text) {
      const t = document.createElement("div");
      t.className = "cm-text";
      t.textContent = c.text;
      el.append(t);
    }
    for (const r of c.replies) {
      const d = document.createElement("div");
      d.className = "cm-reply";
      line({...r, reply: true}, d);
      el.append(d);
    }
  };
  const pop = document.createElement("div");
  pop.id = "note-pop";
  pop.hidden = true;
  document.body.append(pop);
  let popFor = null, pinned = false;
  const showNote = (cs, near, pin) => {
    popFor = near;
    pinned = !!pin;
    pop.replaceChildren();
    cs.forEach((c, i) => {
      const d = document.createElement("div");
      if (i) d.className = "cm-next";
      line(c, d);
      pop.append(d);
    });
    pop.hidden = false;
    const r = near.getBoundingClientRect(), w = pop.offsetWidth, h = pop.offsetHeight;
    let y = r.bottom + 6;
    if (y + h > innerHeight - 8) y = r.top - h - 6;
    pop.style.left = Math.max(8, Math.min(r.left, innerWidth - w - 8)) + "px";
    pop.style.top = Math.max(8, y) + "px";
  };
  const hideNote = () => { pop.hidden = true; popFor = null; pinned = false; };
  addEventListener("mouseover", (e) => {
    if (pinned || pop.contains(e.target)) return;
    const hl = e.target.closest && e.target.closest(".cm-hl");
    if (!hl) { if (popFor) hideNote(); return; }
    if (hl === popFor) return;
    const cs = list.filter((c) => c.els.includes(hl));
    if (cs.length) showNote(cs, hl, false); else hideNote();
  }, {passive: true});
  addEventListener("mousedown", (e) => { if (pinned && !pop.contains(e.target) && !(e.target.closest && e.target.closest("#cmts"))) hideNote(); });
  addEventListener("scroll", () => { if (!pop.hidden && !pinned) hideNote(); }, {passive: true});
  addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !pop.hidden) { e.preventDefault(); e.stopPropagation(); hideNote(); }
  }, true);

  const go = (c) => {
    if (!c.at) return;
    c.at.scrollIntoView({block: "center", behavior: "instant"});
    for (const e of c.els) {
      e.classList.remove("cm-flash");
      void e.offsetWidth;
      e.classList.add("cm-flash");
    }
    requestAnimationFrame(() => showNote([c], c.els[0] || c.at, true));
  };
  const btn = document.createElement("button");
  btn.className = "cm";
  btn.title = "Comments";
  btn.textContent = "\u{1F5E8} " + all.length;
  b.append(btn);
  const panel = document.createElement("nav");
  panel.id = "cmts";
  panel.hidden = true;
  const head = document.createElement("div");
  head.className = "toc-head";
  head.textContent = "Comments";
  const close = document.createElement("button");
  close.textContent = "\u00d7";
  close.title = "Close";
  head.append(close);
  panel.append(head);
  let last = -1;
  for (const c of list) {
    if (c.page !== last) {
      last = c.page;
      const h = document.createElement("div");
      h.className = "cm-page";
      h.textContent = c.page ? "Page " + c.page : "";
      panel.append(h);
    }
    const a = document.createElement("a");
    line(c, a);
    a.onclick = () => go(c);
    panel.append(a);
  }
  document.body.append(panel);
  const show = (on) => {
    panel.hidden = !on;
    document.body.classList.toggle("cmts-open", on);
    btn.classList.toggle("on", on);
    try { localStorage.setItem("condor-docx-cmts", on ? "1" : "0"); } catch (e) {}
    dispatchEvent(new Event("resize"));
  };
  btn.onclick = () => show(panel.hidden);
  close.onclick = () => show(false);
  let saved = null;
  try { saved = localStorage.getItem("condor-docx-cmts"); } catch (e) {}
  if (saved === "1") show(true);
}

// Embedded objects (Visio drawings, charts from other programs...) and old-style VML pictures
// carry a preview picture (<v:imagedata>) that docx-preview doesn't draw. Rewrite each as an
// ordinary inline picture of that preview, at the size the document gives it.
function vmlToPictures(xml) {
  const EMU = {pt: 12700, in: 914400, cm: 360000, mm: 36000, px: 9525};
  const len = (style, prop) => {
    const m = new RegExp("(?:^|;)\\s*" + prop + "\\s*:\\s*([\\d.]+)\\s*(pt|in|cm|mm|px)?", "i").exec(style || "");
    return m ? Math.round(parseFloat(m[1]) * EMU[(m[2] || "px").toLowerCase()]) : 0;
  };
  let n = 0;
  return xml.replace(/<w:(object|pict)\b[\s\S]*?<\/w:\1>/g, (whole, kind) => {
    if (kind === "pict" && /<v:textbox\b/.test(whole)) return whole;
    const img = /<v:imagedata\b[^>]*\br:id="([^"]+)"/.exec(whole);
    const shape = /<v:shape\b[^>]*\bstyle="([^"]*)"/.exec(whole);
    if (!img || !shape) return whole;
    const cx = len(shape[1], "width"), cy = len(shape[1], "height");
    if (!cx || !cy) return whole;
    n++;
    return '<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="' + cx + '" cy="' + cy + '"/>' +
      '<wp:docPr id="' + (90000 + n) + '" name="Object ' + n + '"/>' +
      '<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">' +
      '<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name="Object ' + n + '"/><pic:cNvPicPr/></pic:nvPicPr>' +
      '<pic:blipFill><a:blip r:embed="' + img[1] + '"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>' +
      '<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="' + cx + '" cy="' + cy + '"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>' +
      '</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>';
  });
}

// Render the document (fetched raw from Condor) into `out`, paginate it, and offer Condor the
// result to cache.
async function render(out) {
  const r = await fetch(location.pathname + "?raw");
  if (!r.ok) throw new Error(r.status + " " + r.statusText);
  let data = await r.arrayBuffer();
  // Windows metafile pictures (EMF/WMF), which browsers can't show, are swapped for PNGs
  // that Condor draws from them.
  const zip = await JSZip.loadAsync(data);
  let changed = false;
  for (const name of Object.keys(zip.files).filter((n) => /^word\/(document|header\d*|footer\d*)\.xml$/.test(n))) {
    const xml = await zip.file(name).async("string");
    if (!/<w:(object|pict|fldSimple|instrText|del)\b/.test(xml)) continue;
    const fixed = commentsOutOfDeletions(pageFields(vmlToPictures(xml)));
    if (fixed !== xml) { zip.file(name, fixed); changed = true; }
  }
  const metas = Object.keys(zip.files).filter((n) => /\.(emf|wmf)$/i.test(n));
  if (metas.length || changed) {
    await Promise.all(metas.map(async (n) => {
      const m = await fetch(location.pathname + "?media=" + encodeURIComponent(n));
      if (m.ok) zip.file(n, await m.arrayBuffer());
    }));
    data = await zip.generateAsync({type: "uint8array"});
  }
  await docx.renderAsync(data, out, null, {
    className: "docx", inWrapper: true, breakPages: true, ignoreLastRenderedPageBreak: true,
    experimental: true, renderAltChunks: false, useBase64URL: true, renderComments: true,
  });
  gatherComments(out);
  paginate(out);
  if (window.DOCX_SIG) {
    fetch(location.pathname + "?docxcache=" + encodeURIComponent(window.DOCX_SIG), {method: "POST", body: out.innerHTML}).catch(() => {});
  }
}

// Building: ui/content.js holds a bookmark's goto until again() below.
window.__condorBusy = true;
(async () => {
  const out = document.getElementById("doc");
  // Zoom: fitting the width (at most 100%) times the reader's zoom, or the whole page in view
  // ("fit page", a setting kept for every document). − / + in the bar, Ctrl+wheel, Ctrl+= / Ctrl+-,
  // Ctrl+0 (or a click on the percentage) to fit the width again.
  const zoomKey = "condor:docxzoom:" + location.pathname;
  let zoom = 1, fitPage = false, scale = 0, natW = 0, widthFit = 1, label = null, pageBtn = null;
  try { zoom = +sessionStorage.getItem(zoomKey) || 1; } catch (e) {}
  try { fitPage = localStorage.getItem("condor-fit-page") === "1"; } catch (e) {}
  const fit = () => {
    const w = out.querySelector(".docx-wrapper");
    const pages = w ? [...w.querySelectorAll("section.docx")] : [];
    if (!pages.length) return;
    // Each page's size at 100% (measured each time: pictures and fonts that arrive late grow a page).
    const wz = +w.style.zoom || 1;
    for (const p of pages) {
      const r = p.getBoundingClientRect(), z = wz * (+p.style.zoom || 1);
      p._w = r.width / z + 32;
      p._h = r.height / z + 32;
    }
    natW = Math.max(...pages.map((p) => p._w));
    // Keep the place: the page at the top of the window, and how far into it.
    let at = 0, f = 0;
    if (scale) {
      pages.forEach((p, i) => { if (p.getBoundingClientRect().top <= 1) at = i; });
      const r = pages[at].getBoundingClientRect();
      f = r.height ? Math.max(0, -r.top) / r.height : 0;
    }
    const toc = document.getElementById("toc");
    const cm = document.getElementById("cmts");
    const room = document.documentElement.clientWidth - (toc && !toc.hidden ? toc.offsetWidth : 0) - (cm && !cm.hidden ? cm.offsetWidth : 0);
    widthFit = Math.min(1, room / natW);
    const had = scale;
    if (fitPage) {
      // Each page sized to show the whole of it (a page that grew past its paper shrinks more).
      w.style.zoom = "1";
      for (const p of pages) p.style.zoom = String(Math.min(4, room / p._w, innerHeight / p._h));
      scale = +pages[at].style.zoom;
    } else {
      for (const p of pages) p.style.zoom = "";
      scale = widthFit * zoom;
      w.style.zoom = String(scale);
    }
    if (had) {
      const r = pages[at].getBoundingClientRect();
      scrollBy({top: r.top + f * r.height - (f ? 0 : 8 * scale), behavior: "instant"});
    }
    if (label) label.textContent = Math.round(scale * 100) + "%";
    if (pageBtn) pageBtn.classList.toggle("on", fitPage);
  };
  // With each page fitted, the percentage is the one of the page in view.
  addEventListener("scroll", () => {
    if (!fitPage || !label) return;
    const pages = [...out.querySelectorAll("section.docx")];
    let at = 0;
    pages.forEach((p, i) => { if (p.getBoundingClientRect().top < innerHeight / 3) at = i; });
    if (pages[at]) label.textContent = Math.round(+pages[at].style.zoom * 100) + "%";
  }, {passive: true});
  const setZoom = (z, page = false) => {
    fitPage = page;
    zoom = Math.max(0.2, Math.min(8, z));
    if (Math.abs(zoom - 1) < 0.02) zoom = 1;
    try { sessionStorage.setItem(zoomKey, String(zoom)); localStorage.setItem("condor-fit-page", fitPage ? "1" : "0"); } catch (e) {}
    fit();
  };
  const current = () => (scale && widthFit ? scale / widthFit : zoom); // the zoom now, relative to the width
  const zoomControls = () => {
    const b = document.getElementById("bar");
    if (!b) return;
    const mk = (text, title, f) => {
      const x = document.createElement("button");
      x.textContent = text;
      x.title = title;
      x.onclick = f;
      return x;
    };
    label = mk("", "Fit the width (Ctrl+0)", () => setZoom(1));
    pageBtn = mk("\u25AF", "Fit the whole page", () => setZoom(zoom, !fitPage));
    pageBtn.className = "fitpage";
    b.querySelector(".pg").after(mk("\u2212", "Zoom out (Ctrl+-)", () => setZoom(current() / 1.2)), label,
      mk("+", "Zoom in (Ctrl+=)", () => setZoom(current() * 1.2)), pageBtn);
  };
  addEventListener("wheel", (e) => {
    if (!e.ctrlKey || !scale) return;
    e.preventDefault();
    setZoom(current() * (e.deltaY < 0 ? 1.1 : 1 / 1.1));
  }, {passive: false});
  addEventListener("keydown", (e) => {
    if (!e.ctrlKey || e.altKey || e.metaKey || !scale) return;
    if (e.key === "=" || e.key === "+") setZoom(current() * 1.2);
    else if (e.key === "-") setZoom(current() / 1.2);
    else if (e.key === "0") setZoom(1);
    else return;
    e.preventDefault();
  }, true);
  try {
    // Condor serves the finished pages when it has them cached; otherwise render them, then
    // hand them to Condor to cache (images inline, so the copy stands alone).
    if (!window.DOCX_CACHED) await render(out);
    contents(out);
    bar(out, [...out.querySelectorAll("section.docx")]);
    zoomControls();
    fit();
    addEventListener("resize", fit);
    // Fit again once late pictures and fonts are in.
    let again = 0;
    const refit = () => { cancelAnimationFrame(again); again = requestAnimationFrame(fit); };
    out.addEventListener("load", (e) => { if (e.target.tagName === "IMG" || e.target.tagName === "image") refit(); }, true);
    if (document.fonts) document.fonts.ready.then(refit);
    window.__condorBusy = false;
    if (window.__condor) window.__condor.again();
    // Remember the page in view, so the PDF view (LibreOffice's pages match ours) can open there.
    const pages = [...out.querySelectorAll("section.docx")];
    const key = "condor:page:" + location.pathname;
    let last = 0;
    const note = () => {
      let n = 1;
      pages.forEach((p, i) => { if (p.getBoundingClientRect().top < innerHeight / 3) n = i + 1; });
      if (n !== last) { last = n; try { sessionStorage.setItem(key, String(n)); } catch (e) {} }
    };
    addEventListener("scroll", note, {passive: true});
    // Left/Right (handled in Condor's content.js): to the next page's top, or back to this
    // page's top, then the one before.
    window.__condorPage = (dir) => {
      // A page shown from its top sits 8 px down (a margin).
      const tops = pages.map((p) => p.getBoundingClientRect().top - 8);
      let i = 0;
      tops.forEach((t, j) => { if (t <= 2) i = j; });
      let to = dir > 0 ? i + 1 : (tops[i] < -2 ? i : i - 1);
      to = Math.max(0, Math.min(pages.length - 1, to));
      scrollBy({top: tops[to], behavior: "instant"});
    };
  } catch (e) {
    window.__condorBusy = false;
    out.innerHTML = "";
    const d = document.createElement("div");
    d.className = "msg";
    const h = document.createElement("h2");
    h.textContent = "Can't show this document here";
    const p = document.createElement("p");
    p.textContent = (e && e.message ? e.message + ". " : "") + "Try PDF or Windows in the bar above.";
    d.append(h, p);
    out.append(d);
  }
})();
