//! Visual Basic 6 forms (.frm, and .ctl/.pag/.dob, which share the format) drawn as a page:
//! the form's window with its controls where the file puts them, then the form's code.
//!
//! An approximation, not a copy of VB's look: standard controls get a plain Windows style,
//! controls from other libraries an outlined box with their type and name. Pictures and list
//! items come from the .frx file beside the form. Pointing at a control shows its type, name
//! and main properties; clicking one with event handlers goes to them in the code below.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

/// File extensions shown this way (when the text is really a VB form).
pub fn is_form_ext(ext: &str) -> bool {
    matches!(ext, "frm" | "ctl" | "pag" | "dob" | "dsr")
}

/// True if `text` looks like a VB form file (other programs use .frm for binary files).
pub fn looks_like_form(text: &str) -> bool {
    text.lines().take(60).any(|l| {
        let l = l.trim_start();
        l.starts_with("Begin VB.") || l.starts_with("Begin {")
    }) && text.trim_start().starts_with("VERSION")
}

/// Decode a form file: UTF-8 if it is, else Windows-1252 (what VB6 wrote).
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HI: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { HI[(b - 0x80) as usize] } else { b as char }
}

/// One `Begin Type Name ... End` block. Properties inside `BeginProperty X ... EndProperty`
/// groups are kept with dotted names: `Font.Size`, `Tabs.Tab1.Caption`.
#[derive(Default, Debug)]
struct Ctl {
    kind: String,
    name: String,
    props: Vec<(String, String)>,
    kids: Vec<Ctl>,
}

impl Ctl {
    fn raw(&self, k: &str) -> Option<&str> {
        self.props.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    /// A number (twips, flags, enums), ignoring the comment VB writes after it.
    fn num(&self, k: &str) -> Option<f64> {
        self.raw(k).and_then(number)
    }
    fn num_or(&self, k: &str, d: f64) -> f64 {
        self.num(k).unwrap_or(d)
    }
    /// A quoted string property ("" escapes undone); None for .frx references.
    fn text(&self, k: &str) -> Option<String> {
        self.raw(k).and_then(string)
    }
    fn flag(&self, k: &str, d: bool) -> bool {
        self.num(k).map_or(d, |n| n != 0.0)
    }
    fn short(&self) -> &str {
        self.kind.rsplit('.').next().unwrap_or(&self.kind)
    }
    fn is(&self, short: &str) -> bool {
        self.kind.eq_ignore_ascii_case(&format!("VB.{short}"))
    }
    fn label(&self) -> String {
        match self.num("Index") {
            Some(i) => format!("{}({})", self.name, i),
            None => self.name.clone(),
        }
    }
}

fn strip_comment(v: &str) -> &str {
    let mut q = false;
    for (i, c) in v.char_indices() {
        match c {
            '"' => q = !q,
            '\'' if !q => return v[..i].trim(),
            _ => {}
        }
    }
    v.trim()
}

fn number(v: &str) -> Option<f64> {
    let v = strip_comment(v);
    if let Some(h) = v.strip_prefix("&H").or_else(|| v.strip_prefix("&h")) {
        return i64::from_str_radix(h.trim_end_matches('&'), 16).ok().map(|n| n as f64);
    }
    v.trim_end_matches(['!', '#', '&', '@']).parse().ok()
}

fn string(v: &str) -> Option<String> {
    let v = strip_comment(v);
    let inner = v.strip_prefix('"')?;
    let end = {
        // The closing quote: one not doubled.
        let b = inner.as_bytes();
        let mut i = 0;
        loop {
            if i >= b.len() { break b.len(); }
            if b[i] == b'"' {
                if b.get(i + 1) == Some(&b'"') { i += 2; continue; }
                break i;
            }
            i += 1;
        }
    };
    let rest = &inner[(end + 1).min(inner.len())..];
    if rest.trim_start().starts_with(':') {
        return None; // "file.frx":0123
    }
    Some(inner[..end].replace("\"\"", "\""))
}

/// `"name.frx":0123` → (name.frx, 0x123).
fn frx_ref(v: &str) -> Option<(String, usize)> {
    let v = strip_comment(v);
    let inner = v.strip_prefix('"')?;
    let (file, rest) = inner.split_once('"')?;
    let off = rest.trim().strip_prefix(':')?;
    Some((file.to_string(), usize::from_str_radix(off.trim(), 16).ok()?))
}

/// Parse the form part; returns the root control and the code after it.
fn parse(text: &str) -> Option<(Ctl, String)> {
    let mut stack: Vec<Ctl> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    let mut root = None;
    let mut lines = text.lines();
    for line in lines.by_ref() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Begin ") {
            let mut it = rest.split_whitespace();
            stack.push(Ctl { kind: it.next().unwrap_or("").into(), name: it.next().unwrap_or("").into(), ..Default::default() });
        } else if t == "End" {
            let c = stack.pop()?;
            groups.clear();
            match stack.last_mut() {
                Some(p) => p.kids.push(c),
                None => { root = Some(c); break; }
            }
        } else if let Some(rest) = t.strip_prefix("BeginProperty ") {
            groups.push(rest.split_whitespace().next().unwrap_or("").into());
        } else if t == "EndProperty" {
            groups.pop();
        } else if let (Some(c), Some((k, v))) = (stack.last_mut(), t.split_once('=')) {
            let k = k.trim();
            let k = if groups.is_empty() { k.to_string() } else { format!("{}.{}", groups.join("."), k) };
            c.props.push((k, v.trim().to_string()));
        }
    }
    let root = root?;
    let code: Vec<&str> = lines.skip_while(|l| l.trim().is_empty() || l.starts_with("Attribute ")).collect();
    Some((root, code.join("\n")))
}

/// Reads data from the .frx files next to the form (cached per file).
struct Frx<'a> {
    dir: Option<&'a Path>,
    files: HashMap<String, Option<Vec<u8>>>,
}

impl Frx<'_> {
    fn bytes(&mut self, name: &str) -> Option<&[u8]> {
        let dir = self.dir;
        self.files
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| {
                let dir = dir?;
                std::fs::read(dir.join(name)).ok().or_else(|| {
                    // Case differs (files copied from Windows to a case-sensitive disk).
                    std::fs::read_dir(dir).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name)).and_then(|e| std::fs::read(e.path()).ok())
                })
            })
            .as_deref()
    }

    /// A picture property as a data: URL (BMP, GIF, JPEG, ICO, CUR, PNG); None if missing or
    /// a type the page can't show (WMF/EMF).
    fn picture(&mut self, v: &str) -> Option<String> {
        let (file, off) = frx_ref(v)?;
        let b = self.bytes(&file)?;
        let at = |i: usize| -> Option<usize> { Some(u32::from_le_bytes(b.get(off + i..off + i + 4)?.try_into().ok()?) as usize) };
        let data = if b.get(off + 4..off + 8) == Some(b"lt\0\0") {
            let n = at(8)?;
            b.get(off + 12..off + 12 + n)?
        } else {
            let n = at(0)?;
            b.get(off + 4..off + 4 + n)?
        };
        let mime = match data {
            [b'B', b'M', ..] => "image/bmp",
            [b'G', b'I', b'F', ..] => "image/gif",
            [0xFF, 0xD8, ..] => "image/jpeg",
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [0, 0, 1, 0, ..] => "image/x-icon",
            [0, 0, 2, 0, ..] => "image/x-icon",
            _ => return None,
        };
        let mut data = data.to_vec();
        if mime == "image/x-icon" && data[2] == 2 {
            data[2] = 1; // a cursor's images are icon images; browsers show .ico
        }
        Some(format!("data:{mime};base64,{}", base64(&data)))
    }

    /// A List property: a 16-bit count, a 16-bit word (not needed here), then each item as a
    /// 16-bit length and its bytes.
    fn list(&mut self, v: &str) -> Vec<String> {
        let Some((file, off)) = frx_ref(v) else { return Vec::new() };
        let Some(b) = self.bytes(&file) else { return Vec::new() };
        let u16at = |i: usize| b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
        let mut out = Vec::new();
        let Some(n) = u16at(off) else { return out };
        let mut i = off + 4;
        for _ in 0..n.min(500) {
            let Some(len) = u16at(i) else { break };
            let Some(s) = b.get(i + 2..i + 2 + len) else { break };
            out.push(decode(s));
            i += 2 + len;
        }
        out
    }
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() { s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char) } else { s.push('=') }
        }
    }
    s
}

/// A VB colour: `&H00BBGGRR&`, or a system colour (`&H8000000F&`) in Windows' classic scheme.
fn color(v: f64) -> String {
    let n = v as i64 as u32;
    if n & 0x8000_0000 != 0 {
        return match n & 0xFF {
            0x00 => "#c8c8c8", 0x01 => "#3a6ea5", 0x02 => "#99b4d1", 0x03 => "#bfcddb", 0x04 => "#f0f0f0",
            0x05 => "#ffffff", 0x06 => "#646464", 0x07 => "#000000", 0x08 => "#000000", 0x09 => "#000000",
            0x0A => "#b4b4b4", 0x0B => "#f4f7fc", 0x0C => "#ababab", 0x0D => "#0078d7", 0x0E => "#ffffff",
            0x0F => "#f0f0f0", 0x10 => "#a0a0a0", 0x11 => "#6d6d6d", 0x12 => "#000000", 0x13 => "#000000",
            0x14 => "#ffffff", 0x15 => "#696969", 0x16 => "#e3e3e3", 0x17 => "#000000", 0x18 => "#ffffe1",
            _ => "#f0f0f0",
        }
        .into();
    }
    format!("#{:02x}{:02x}{:02x}", n & 0xFF, n >> 8 & 0xFF, n >> 16 & 0xFF)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A caption with its access key: `&File` → File with F underlined; `&&` is a plain &.
fn caption(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            match it.next() {
                Some('&') => out.push_str("&amp;"),
                Some(n) => { let _ = write!(out, "<u>{}</u>", esc(&n.to_string())); }
                None => {}
            }
        } else if c == '\n' {
            out.push_str("<br>");
        } else {
            out.push_str(&esc(&c.to_string()));
        }
    }
    out
}

/// Inline style for a control's own font, colours and alignment.
fn font_css(c: &Ctl) -> String {
    let mut s = String::new();
    if let Some(n) = c.text("Font.Name") {
        let n = match n.to_ascii_lowercase().as_str() {
            "ms sans serif" => "'Microsoft Sans Serif', 'MS Sans Serif', Tahoma".to_string(),
            "ms serif" => "'Times New Roman', serif".to_string(),
            _ => format!("'{}'", n.replace('\'', "")),
        };
        let _ = write!(s, "font-family:{n},sans-serif;");
    }
    if let Some(z) = c.num("Font.Size") {
        let _ = write!(s, "font-size:{z}pt;");
    }
    if let Some(w) = c.num("Font.Weight") {
        let _ = write!(s, "font-weight:{};", if w >= 600.0 { 700 } else { 400 });
    }
    if c.flag("Font.Italic", false) { s.push_str("font-style:italic;"); }
    if c.flag("Font.Underline", false) { s.push_str("text-decoration:underline;"); }
    if c.flag("Font.Strikethrough", false) { s.push_str("text-decoration:line-through;"); }
    s
}

/// Sizes in pixels per unit of a container's scale, and the scale's origin.
#[derive(Clone, Copy)]
struct Scale { fx: f64, fy: f64, x0: f64, y0: f64 }

/// The scale children of `c` are placed in, given its client area in pixels.
fn child_scale(c: &Ctl, w: f64, h: f64) -> Scale {
    let mode = c.num_or("ScaleMode", 1.0) as i64;
    let tw = |t: f64| Scale { fx: t / 15.0, fy: t / 15.0, x0: 0.0, y0: 0.0 };
    match mode {
        0 => {
            let sw = c.num("ScaleWidth").filter(|v| *v != 0.0);
            let sh = c.num("ScaleHeight").filter(|v| *v != 0.0);
            Scale {
                fx: sw.map_or(1.0 / 15.0, |sw| w / sw),
                fy: sh.map_or(1.0 / 15.0, |sh| h / sh),
                x0: c.num_or("ScaleLeft", 0.0),
                y0: c.num_or("ScaleTop", 0.0),
            }
        }
        2 => tw(20.0),
        3 => tw(15.0),
        4 => Scale { fx: 8.0, fy: 16.0, x0: 0.0, y0: 0.0 },
        5 => tw(1440.0),
        6 => tw(56.6929),
        7 => tw(566.929),
        _ => tw(1.0),
    }
}

/// Controls with no window at run time; drawn as small tiles, as the VB designer does.
fn is_invisible_kind(c: &Ctl) -> bool {
    let k = c.kind.to_ascii_lowercase();
    ["vb.timer", "mscommlib.mscomm", "mscomdlg.commondialog", "mscomctllib.imagelist", "comctllib.imagelist", "inetctlsobjects.inet", "mswinsocklib.winsock"]
        .contains(&k.as_str())
        || (c.num("Width").is_none() && c.num("Height").is_none() && !c.is("Line") && !c.is("Menu"))
}

struct Ctx<'a> {
    frx: Frx<'a>,
    /// Lowercased control name → id of its first event handler in the code.
    handlers: HashMap<String, String>,
    /// What the code sets as the form opens: one state, or one per tab of its tab strip.
    states: Vec<State>,
    /// Whether `states` are per tab.
    tabbed: bool,
}

impl Ctx<'_> {
    fn key(c: &Ctl) -> (String, String) {
        let n = c.name.to_ascii_lowercase();
        (c.num("Index").map(|i| format!("{n}({i})")).unwrap_or_else(|| n.clone()), n)
    }
    fn get<'m, T>(m: &'m HashMap<String, T>, c: &Ctl) -> Option<&'m T> {
        let (k, n) = Self::key(c);
        m.get(&k).or_else(|| m.get(&n))
    }
    fn visible(&self, c: &Ctl, n: usize) -> bool {
        Self::get(&self.states[n].vis, c).copied().unwrap_or_else(|| c.flag("Visible", true))
    }
    fn enabled(&self, c: &Ctl, n: usize) -> bool {
        Self::get(&self.states[n].en, c).copied().unwrap_or_else(|| c.flag("Enabled", true))
    }
    /// Classes for hidden / disabled: `hid` / `dis`, or per tab `h-N` / `d-N`.
    fn state_classes(&self, c: &Ctl, cls: &mut Vec<String>) {
        for n in 0..self.states.len() {
            if !self.visible(c, n) { cls.push(if self.tabbed { format!("h-{n}") } else { "hid".into() }); }
            if !self.enabled(c, n) { cls.push(if self.tabbed { format!("d-{n}") } else { "dis".into() }); }
        }
    }
    /// The caption as HTML: the code's, if it sets one; per tab, one span for each.
    fn caption_html(&self, c: &Ctl) -> String {
        let design = c.text("Caption").unwrap_or_default();
        let caps: Vec<String> = (0..self.states.len()).map(|n| Self::get(&self.states[n].cap, c).cloned().unwrap_or_else(|| design.clone())).collect();
        if caps.iter().all(|x| *x == caps[0]) {
            return caption(&caps[0]);
        }
        let mut seen: Vec<&String> = Vec::new();
        let mut out = String::new();
        for x in &caps {
            if seen.contains(&x) { continue; }
            seen.push(x);
            let tabs: Vec<String> = caps.iter().enumerate().filter(|(_, y)| *y == x).map(|(n, _)| format!("cv-{n}")).collect();
            let _ = write!(out, "<span class=\"cv {}\">{}</span>", tabs.join(" "), caption(x));
        }
        out
    }
    /// Controls (not menus) hidden as the form opens, counting each hidden subtree once.
    fn count_hidden(&self, c: &Ctl) -> usize {
        c.kids.iter().filter(|k| !k.is("Menu")).map(|k| if self.visible(k, 0) { self.count_hidden(k) } else { 1 }).sum()
    }

    /// Tooltip text for a control.
    fn tip(&self, c: &Ctl) -> String {
        let mut t = format!("{} {}", c.short(), c.label());
        for k in ["Caption", "Text", "ToolTipText", "Tag"] {
            if let Some(v) = c.text(k).filter(|v| !v.is_empty()) {
                let v: String = v.chars().take(120).collect();
                let _ = write!(t, "\n{k}: {v}");
            }
        }
        if !c.flag("Visible", true) { t.push_str("\nHidden at run time"); }
        if !c.flag("Enabled", true) { t.push_str("\nDisabled"); }
        if self.handlers.contains_key(&c.name.to_ascii_lowercase()) { t.push_str("\nClick: go to its code"); }
        t
    }

    fn link(&self, c: &Ctl) -> String {
        match self.handlers.get(&c.name.to_ascii_lowercase()) {
            Some(id) => format!("<a class=\"go\" href=\"#{id}\"></a>"),
            None => String::new(),
        }
    }

    /// The controls inside a container, graphical ones (drawn on the container) first so
    /// windowed controls are on top of them, as in VB. The file lists the topmost control
    /// first, so they are drawn in reverse.
    fn children(&mut self, c: &Ctl, sc: Scale, w: f64, h: f64, out: &mut String) {
        let graphical = |k: &Ctl| k.is("Label") || k.is("Line") || k.is("Shape") || k.is("Image");
        let mut kids: Vec<&Ctl> = c.kids.iter().rev().filter(|k| !k.is("Menu")).collect();
        // The code's ZOrder calls (as the form opens, then each tab's).
        for st in &self.states {
            for (key, front) in &st.z {
                if let Some(i) = kids.iter().position(|k| { let (a, b) = Self::key(k); a == *key || b == *key }) {
                    let k = kids.remove(i);
                    if *front { kids.push(k) } else { kids.insert(0, k) }
                }
            }
        }
        for k in kids.iter().filter(|k| graphical(k)).chain(kids.iter().filter(|k| !graphical(k))) {
            self.control(k, sc, w, h, out);
        }
    }

    fn control(&mut self, c: &Ctl, sc: Scale, pw: f64, ph: f64, out: &mut String) {
        let tip = esc(&self.tip(c));
        let mut cls = vec!["c".to_string()];
        self.state_classes(c, &mut cls);

        if c.is("Line") {
            let (x1, y1) = ((c.num_or("X1", 0.0) - sc.x0) * sc.fx, (c.num_or("Y1", 0.0) - sc.y0) * sc.fy);
            let (x2, y2) = ((c.num_or("X2", 0.0) - sc.x0) * sc.fx, (c.num_or("Y2", 0.0) - sc.y0) * sc.fy);
            let bw = c.num_or("BorderWidth", 1.0).max(1.0);
            let (l, t) = (x1.min(x2) - bw, y1.min(y2) - bw);
            let (w, h) = ((x1 - x2).abs() + 2.0 * bw, (y1 - y2).abs() + 2.0 * bw);
            let dash = match c.num_or("BorderStyle", 1.0) as i64 { 0 => return, 2 => " stroke-dasharray=\"6 3\"", 3 => " stroke-dasharray=\"1 2\"", 4 | 5 => " stroke-dasharray=\"6 2 1 2\"", _ => "" };
            let col = color(c.num_or("BorderColor", f64::from(0x8000_0008u32)));
            let _ = write!(out, "<svg class=\"{} line\" style=\"left:{l:.1}px;top:{t:.1}px;width:{w:.1}px;height:{h:.1}px\" viewBox=\"0 0 {w:.1} {h:.1}\"><title>{tip}</title><line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{col}\" stroke-width=\"{bw}\"{dash}/></svg>",
                cls.join(" "), x1 - l, y1 - t, x2 - l, y2 - t);
            return;
        }

        let (mut l, mut t) = ((c.num_or("Left", 0.0) - sc.x0) * sc.fx, (c.num_or("Top", 0.0) - sc.y0) * sc.fy);
        let (mut w, mut h) = (c.num_or("Width", 0.0) * sc.fx, c.num_or("Height", 0.0) * sc.fy);
        if is_invisible_kind(c) {
            let _ = write!(out, "<div class=\"{} tile\" style=\"left:{l:.1}px;top:{t:.1}px\" title=\"{tip}\">{}<span>{}</span></div>",
                cls.join(" "), self.link(c), esc(c.short()));
            return;
        }
        // Docked controls (status bars, toolbars, picture boxes) fill an edge of the container.
        match c.num_or("Align", 0.0) as i64 {
            1 => { l = 0.0; t = 0.0; w = pw; }
            2 => { l = 0.0; t = ph - h; w = pw; }
            3 => { l = 0.0; t = 0.0; h = ph; }
            4 => { l = pw - w; t = 0.0; h = ph; }
            _ => {}
        }
        let mut style = format!("left:{l:.1}px;top:{t:.1}px;width:{w:.1}px;height:{h:.1}px;{}", font_css(c));
        let back = c.num("BackColor").map(color);
        let fore = c.num("ForeColor").map(color);
        if let Some(f) = &fore { let _ = write!(style, "color:{f};"); }
        let opaque = c.num_or("BackStyle", 1.0) != 0.0;
        let flat = c.num_or("Appearance", 1.0) == 0.0;
        let align = match c.num_or("Alignment", 0.0) as i64 { 1 => "right", 2 => "center", _ => "left" };
        let cap = self.caption_html(c);
        let link = self.link(c);
        let short = c.short().to_string();
        let mut body = String::new();
        let mut container = false;

        if c.is("Label") {
            cls.push("label".into());
            if opaque { let _ = write!(style, "background:{};", back.clone().unwrap_or_else(|| "#f0f0f0".into())); }
            if c.num_or("BorderStyle", 0.0) == 1.0 { cls.push(if flat { "flat" } else { "sunk" }.into()); }
            let _ = write!(style, "text-align:{align};");
            body = format!("<span class=\"t\">{cap}</span>");
        } else if c.is("CommandButton") || ((c.is("CheckBox") || c.is("OptionButton")) && c.num_or("Style", 0.0) == 1.0) {
            cls.push("btn".into());
            if let Some(b) = &back { let _ = write!(style, "background:{b};"); }
            let pic = c.raw("Picture").and_then(|v| self.frx.picture(v));
            let img = pic.map(|p| format!("<img src=\"{p}\" alt=\"\">")).unwrap_or_default();
            if c.flag("Default", false) { cls.push("def".into()); }
            if c.num_or("Value", 0.0) != 0.0 && !c.is("CommandButton") { cls.push("down".into()); }
            body = format!("{img}<span class=\"t\">{cap}</span>");
        } else if c.is("CheckBox") || c.is("OptionButton") {
            cls.push("check".into());
            if let Some(b) = &back { let _ = write!(style, "background:{b};"); }
            let on = c.num_or("Value", 0.0) != 0.0;
            let mark = if c.is("CheckBox") { if on { "☑" } else { "☐" } } else if on { "◉" } else { "○" };
            let right = c.num_or("Alignment", 0.0) == 1.0;
            body = if right { format!("<span class=\"t\">{cap}</span><span class=\"box\">{mark}</span>") } else { format!("<span class=\"box\">{mark}</span><span class=\"t\">{cap}</span>") };
        } else if c.is("TextBox") {
            cls.push("edit".into());
            if c.num_or("BorderStyle", 1.0) == 0.0 { cls.push("bare".into()); } else if flat { cls.push("flat".into()); }
            let _ = write!(style, "background:{};text-align:{align};", back.clone().unwrap_or_else(|| "#ffffff".into()));
            if c.flag("MultiLine", false) { cls.push("multi".into()); }
            let txt = c.text("Text").unwrap_or_default();
            let txt = if c.text("PasswordChar").map_or(false, |p| !p.is_empty()) { "•".repeat(txt.chars().count()) } else { esc(&txt) };
            body = format!("<span class=\"t\">{txt}</span>");
        } else if c.is("ListBox") || c.is("FileListBox") || c.is("DirListBox") || c.is("DriveListBox") {
            cls.push("list".into());
            let _ = write!(style, "background:{};", back.clone().unwrap_or_else(|| "#ffffff".into()));
            let items = c.raw("List").map(|v| self.frx.list(v)).unwrap_or_default();
            let items = if items.is_empty() { vec![c.label()] } else { items };
            for i in items { let _ = write!(body, "<div>{}</div>", esc(&i)); }
        } else if c.is("ComboBox") {
            cls.push("combo".into());
            let _ = write!(style, "background:{};", back.clone().unwrap_or_else(|| "#ffffff".into()));
            let items = c.raw("List").map(|v| self.frx.list(v)).unwrap_or_default();
            let txt = c.text("Text").filter(|t| !t.is_empty()).or_else(|| items.first().cloned()).unwrap_or_default();
            body = format!("<span class=\"t\">{}</span><span class=\"arrow\">▾</span>", esc(&txt));
            if c.num_or("Style", 0.0) == 1.0 {
                cls.push("simple".into());
                body.push_str("<div class=\"items\">");
                for i in &items { let _ = write!(body, "<div>{}</div>", esc(i)); }
                body.push_str("</div>");
            }
        } else if c.is("Frame") {
            cls.push("frame".into());
            container = true;
            if let Some(b) = &back { let _ = write!(style, "background:{b};"); }
            if c.num_or("BorderStyle", 1.0) == 0.0 { cls.push("bare".into()); }
            if !cap.is_empty() { body = format!("<span class=\"cap\">{cap}</span>"); }
        } else if c.is("PictureBox") || c.is("Image") || c.is("Data") {
            container = c.is("PictureBox");
            cls.push(if c.is("Image") { "image" } else { "pic" }.into());
            let border = c.num_or("BorderStyle", if c.is("Image") { 0.0 } else { 1.0 }) != 0.0;
            if border { cls.push(if flat { "flat" } else { "sunk" }.into()); }
            if c.is("PictureBox") { let _ = write!(style, "background:{};", back.clone().unwrap_or_else(|| "#f0f0f0".into())); }
            if let Some(p) = c.raw("Picture").and_then(|v| self.frx.picture(v)) {
                let fit = if c.flag("Stretch", false) { " class=\"fit\"" } else { "" };
                body = format!("<img{fit} src=\"{p}\" alt=\"\">");
            } else if c.raw("Picture").is_some() {
                body = "<span class=\"missing\"></span>".into();
            }
            if c.is("Data") { body = format!("<span class=\"t\">◂ {cap} ▸</span>"); cls.push("btn".into()); }
        } else if c.is("Shape") {
            cls.push("shape".into());
            let kind = c.num_or("Shape", 0.0) as i64;
            if matches!(kind, 1 | 3 | 5) {
                let m = w.min(h);
                l += (w - m) / 2.0; t += (h - m) / 2.0; w = m; h = m;
                style = format!("left:{l:.1}px;top:{t:.1}px;width:{w:.1}px;height:{h:.1}px;");
            }
            let bw = c.num_or("BorderWidth", 1.0).max(1.0);
            let bs = match c.num_or("BorderStyle", 1.0) as i64 { 0 => "none", 2 => "dashed", 3 | 4 | 5 => "dotted", _ => "solid" };
            let _ = write!(style, "border:{bw}px {bs} {};", color(c.num_or("BorderColor", f64::from(0x8000_0008u32))));
            if matches!(kind, 2 | 3) { style.push_str("border-radius:50%;"); }
            if matches!(kind, 4 | 5) { style.push_str("border-radius:8px;"); }
            let fill = c.num_or("FillStyle", 1.0) as i64;
            if fill == 0 {
                let _ = write!(style, "background:{};", color(c.num_or("FillColor", 0.0)));
            } else if c.num_or("BackStyle", 0.0) != 0.0 {
                let _ = write!(style, "background:{};", back.clone().unwrap_or_else(|| "#ffffff".into()));
            }
            if fill >= 2 {
                let fc = color(c.num_or("FillColor", 0.0));
                let _ = write!(style, "background-image:repeating-linear-gradient({}deg,{fc} 0 1px,transparent 1px 6px);", match fill { 2 => 0, 3 => 90, 4 => 45, 5 => 135, _ => 45 });
            }
        } else if c.kind.eq_ignore_ascii_case("MSComctlLib.TabStrip") || c.kind.eq_ignore_ascii_case("ComctlLib.TabStrip") {
            cls.push("tabs".into());
            let n = c.num_or("Tabs.NumTabs", 0.0) as usize;
            body.push_str("<div class=\"row\">");
            for i in 1..=n.min(50) {
                let cp = c.text(&format!("Tabs.Tab{i}.Caption")).unwrap_or_default();
                if self.tabbed {
                    let _ = write!(body, "<label for=\"vbf-tab-{}\">{}</label>", i - 1, caption(&cp));
                } else {
                    let _ = write!(body, "<label{}>{}</label>", if i == 1 { " class=\"on\"" } else { "" }, caption(&cp));
                }
            }
            body.push_str("</div>");
        } else if c.kind.eq_ignore_ascii_case("MSComctlLib.StatusBar") || c.kind.eq_ignore_ascii_case("ComctlLib.StatusBar") {
            cls.push("status".into());
            let n = c.num_or("Panels.NumPanels", 1.0) as usize;
            for i in 1..=n.min(30) {
                let pw = c.num(&format!("Panels.Panel{i}.Object.Width")).or_else(|| c.num(&format!("Panels.Panel{i}.MinWidth"))).unwrap_or(1440.0) * sc.fx;
                let tx = c.text(&format!("Panels.Panel{i}.Text")).unwrap_or_default();
                let _ = write!(body, "<span style=\"width:{pw:.1}px\">{}</span>", esc(&tx));
            }
        } else {
            // Anything else: an outlined box with its type, plus a caption if it has one.
            cls.push("other".into());
            container = !c.kids.is_empty();
            if let Some(b) = &back { if opaque { let _ = write!(style, "background:{b};"); } }
            let txt = if cap.is_empty() { c.text("Text").map(|t| esc(&t)).unwrap_or_default() } else { cap };
            // The type only when there's no caption to show (small boxes can't fit both).
            if txt.is_empty() {
                let _ = write!(body, "<small>{}</small><span class=\"t\">{}</span>", esc(&short), esc(&c.label()));
            } else {
                let _ = write!(body, "<span class=\"t\">{txt}</span>");
            }
        }

        let _ = write!(out, "<div class=\"{} k-{}\" style=\"{style}\" title=\"{tip}\">{link}{body}", cls.join(" "), esc(&short.to_ascii_lowercase()));
        if container {
            // Children are placed from the client area (inside a picture box's border; from the
            // outer corner of a frame).
            let inset = if c.is("PictureBox") && c.num_or("BorderStyle", 1.0) != 0.0 { if flat { 1.0 } else { 2.0 } } else { 0.0 };
            let (cw, ch) = (w - 2.0 * inset, h - 2.0 * inset);
            let _ = write!(out, "<div class=\"client\" style=\"left:{inset}px;top:{inset}px;width:{cw:.1}px;height:{ch:.1}px\">");
            let s = child_scale(c, cw, ch);
            self.children(c, s, cw, ch, out);
            out.push_str("</div>");
        }
        out.push_str("</div>");
    }

    /// A menu and its submenus; hovering shows the submenu (CSS only).
    fn menu(&self, m: &Ctl, top: bool, out: &mut String) {
        let cap = m.text("Caption").unwrap_or_default();
        if cap == "-" {
            out.push_str("<div class=\"sep\"></div>");
            return;
        }
        let mut cls = vec!["m"];
        if !m.flag("Visible", true) { cls.push("hid"); }
        if !m.flag("Enabled", true) { cls.push("dis"); }
        let tip = esc(&self.tip(m));
        let check = if !top && m.flag("Checked", false) { "✓" } else { "" };
        let key = m.raw("Shortcut").map(shortcut).unwrap_or_default();
        let subs: Vec<&Ctl> = m.kids.iter().filter(|k| k.is("Menu")).collect();
        let more = if !top && !subs.is_empty() { "▸" } else { "" };
        let label = if top { caption(&cap) } else { format!("<span class=\"ck\">{check}</span><span class=\"t\">{}</span><span class=\"key\">{}{more}</span>", caption(&cap), esc(&key)) };
        let _ = write!(out, "<div class=\"{}\" title=\"{tip}\">{}{label}", cls.join(" "), self.link(m));
        if !subs.is_empty() {
            out.push_str("<div class=\"sub\">");
            for s in subs { self.menu(s, false, out); }
            out.push_str("</div>");
        }
        out.push_str("</div>");
    }
}

/// `^O` → Ctrl+O, `+{F1}` → Shift+F1, `{DEL}` → Del.
fn shortcut(v: &str) -> String {
    let v = strip_comment(v);
    let mut out = String::new();
    let mut s = v;
    loop {
        if let Some(r) = s.strip_prefix('^') { out.push_str("Ctrl+"); s = r; }
        else if let Some(r) = s.strip_prefix('+') { out.push_str("Shift+"); s = r; }
        else if let Some(r) = s.strip_prefix('%') { out.push_str("Alt+"); s = r; }
        else { break; }
    }
    let k = s.trim_matches(['{', '}']);
    let k = match k.to_ascii_uppercase().as_str() { "DEL" | "DELETE" => "Del".into(), "INSERT" | "INS" => "Ins".into(), "BKSP" | "BACKSPACE" => "Backspace".into(), _ => k.to_string() };
    out + &k
}

/// Procedure starts in the code: (line index, procedure name).
fn procedures(code: &str) -> Vec<(usize, String)> {
    let mut v = Vec::new();
    for (i, l) in code.lines().enumerate() {
        let mut w: Vec<&str> = l.split_whitespace().collect();
        while let Some(f) = w.first() {
            if ["public", "private", "friend", "static"].contains(&f.to_ascii_lowercase().as_str()) { w.remove(0); } else { break; }
        }
        let name = match w.first().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("sub") | Some("function") => w.get(1),
            Some("property") => w.get(2),
            _ => None,
        };
        if let Some(n) = name {
            let n = n.split('(').next().unwrap_or("");
            if !n.is_empty() { v.push((i, n.to_string())); }
        }
    }
    v
}

const KEYWORDS: &[&str] = &[
    "and", "as", "boolean", "byref", "byte", "byval", "call", "case", "const", "currency", "date", "debug", "declare", "dim", "do", "double",
    "each", "else", "elseif", "end", "enum", "erase", "error", "exit", "explicit", "false", "for", "friend", "function", "get", "global",
    "gosub", "goto", "if", "in", "integer", "is", "let", "lib", "like", "long", "loop", "me", "mod", "new", "next", "not", "nothing", "object",
    "on", "option", "optional", "or", "paramarray", "preserve", "private", "property", "public", "redim", "resume", "select", "set", "single",
    "static", "step", "stop", "string", "sub", "then", "to", "true", "type", "until", "variant", "wend", "while", "with", "withevents", "xor",
];

/// One line of VB code with comments, strings and keywords coloured.
fn code_line(l: &str, out: &mut String) {
    let b: Vec<char> = l.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '\'' || (b.len() >= i + 3 && b[i..i + 3].iter().collect::<String>().eq_ignore_ascii_case("rem") && (i == 0 || !b[i - 1].is_alphanumeric()) && b.get(i + 3).map_or(true, |c| c.is_whitespace())) {
            let _ = write!(out, "<span class=\"vc\">{}</span>", esc(&b[i..].iter().collect::<String>()));
            return;
        }
        if c == '"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != '"' { j += 1; }
            let _ = write!(out, "<span class=\"vs\">{}</span>", esc(&b[i..(j + 1).min(b.len())].iter().collect::<String>()));
            i = j + 1;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_') { j += 1; }
            let w: String = b[i..j].iter().collect();
            if KEYWORDS.contains(&w.to_ascii_lowercase().as_str()) && (i == 0 || b[i - 1] != '.') {
                let _ = write!(out, "<span class=\"vk\">{}</span>", esc(&w));
            } else {
                out.push_str(&esc(&w));
            }
            i = j;
            continue;
        }
        out.push_str(&esc(&c.to_string()));
        i += 1;
    }
}

/// What the code sets on controls: plain `X.Visible = True`, `X.Enabled = False` and
/// `X.Caption = "..."` statements. Keys are lowercase names, with `(index)` when given.
#[derive(Clone, Default, Debug)]
struct State {
    vis: HashMap<String, bool>,
    en: HashMap<String, bool>,
    cap: HashMap<String, String>,
    /// `X.ZOrder` calls, in order: (key, to the front).
    z: Vec<(String, bool)>,
}

/// A procedure's statements, as (block depth, text): continuation lines joined, `:` split,
/// single-line `If`s and `#If` lines left out. `Case` labels come at their Select's inner depth.
fn statements(code: &[&str], procs: &[(usize, String)], name: &str) -> Vec<(usize, String)> {
    let Some(&(start, _)) = procs.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) else { return Vec::new() };
    let mut lines = Vec::new();
    let mut cur = String::new();
    for l in code.iter().skip(start + 1) {
        let t = strip_comment(l);
        let low = t.to_ascii_lowercase();
        if cur.is_empty() && (low.starts_with("end sub") || low.starts_with("end function") || low.starts_with("end property")) {
            break;
        }
        if let Some(head) = t.strip_suffix(" _") {
            cur.push_str(head);
            cur.push(' ');
            continue;
        }
        cur.push_str(t);
        lines.push(std::mem::take(&mut cur));
    }
    let mut out = Vec::new();
    let mut depth = 0usize;
    for line in lines {
        let low = line.to_ascii_lowercase();
        if low.starts_with('#') { continue; }
        if low.starts_with("if ") && !low.ends_with(" then") { continue; }
        for st in split_statements(&line) {
            let l = st.to_ascii_lowercase();
            let word = l.split_whitespace().next().unwrap_or("");
            if l.starts_with("end if") || l.starts_with("end select") || l.starts_with("end with") || word == "next" || word == "loop" || word == "wend" {
                depth = depth.saturating_sub(1);
            } else if word == "else" || word == "elseif" {
            } else if word == "if" || l.starts_with("select case") {
                out.push((depth, st.to_string()));
                depth += 1;
            } else if matches!(word, "for" | "do" | "while" | "with") {
                depth += 1;
            } else if !st.is_empty() {
                out.push((depth, st.to_string()));
            }
        }
    }
    out
}

fn split_statements(line: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let (mut q, mut from) = (false, 0);
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => q = !q,
            ':' if !q => { v.push(line[from..i].trim()); from = i + 1; }
            _ => {}
        }
    }
    v.push(line[from..].trim());
    v
}

/// Apply one statement; calls to the form's own procedures are followed a few levels deep.
fn apply(st: &mut State, s: &str, code: &[&str], procs: &[(usize, String)], level: usize) {
    let s = s.trim();
    let s = if s.len() > 3 && s[..3].eq_ignore_ascii_case("me.") { &s[3..] } else { s };
    let low = s.to_ascii_lowercase();
    if let Some(i) = low.find(".zorder") {
        let (t, arg) = (&low[..i], low[i + 7..].trim().trim_matches(['(', ')']).trim());
        if !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || "_()".contains(c)) && matches!(arg, "" | "0" | "1") {
            st.z.push((t.to_string(), arg != "1"));
        }
        return;
    }
    if let Some((lhs, rhs)) = s.split_once('=') {
        let lhs = lhs.trim().to_ascii_lowercase();
        let rhs = rhs.trim();
        let target = |suffix: &str| lhs.strip_suffix(suffix).filter(|t| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || "_()".contains(c))).map(str::to_string);
        let flag = match rhs.to_ascii_lowercase().as_str() { "true" | "-1" => Some(true), "false" | "0" => Some(false), _ => None };
        if let (Some(t), Some(f)) = (target(".visible"), flag) { st.vis.insert(t, f); }
        else if let (Some(t), Some(f)) = (target(".enabled"), flag) { st.en.insert(t, f); }
        else if let Some(t) = target(".caption") {
            if rhs.ends_with('"') {
                if let Some(c) = string(rhs).filter(|c| rhs.len() == c.replace('"', "\"\"").len() + 2) { st.cap.insert(t, c); }
            }
        }
        return;
    }
    if level >= 3 { return; }
    let call = if s.len() > 5 && s[..5].eq_ignore_ascii_case("call ") { &s[5..] } else { s };
    let name = call.split(|c: char| c == '(' || c.is_whitespace()).next().unwrap_or("");
    if !name.is_empty() && procs.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
        for (d, t) in statements(code, procs, name) {
            if d == 0 { apply(st, &t, code, procs, level + 1); }
        }
    }
}

/// The states the code gives the form: after Form_Load, and for a tab strip whose Click handler
/// is a `Select Case` on the tab, one per tab. Returns (states, whether per tab).
fn code_states(root: &Ctl, code: &str, procs: &[(usize, String)]) -> (Vec<State>, bool) {
    let lines: Vec<&str> = code.lines().collect();
    let load = format!("{}_Load", if root.is("Form") || root.is("MDIForm") { "Form" } else { "UserControl" });
    let mut base = State::default();
    for (d, t) in statements(&lines, procs, &load) {
        if d == 0 { apply(&mut base, &t, &lines, procs, 0); }
    }
    fn find_tabs(c: &Ctl) -> Option<&Ctl> {
        if c.kind.to_ascii_lowercase().ends_with(".tabstrip") { return Some(c); }
        c.kids.iter().find_map(find_tabs)
    }
    let Some(ts) = find_tabs(root) else { return (vec![base], false) };
    let n = (ts.num_or("Tabs.NumTabs", 0.0) as usize).min(50);
    let caps: Vec<String> = (1..=n).map(|i| ts.text(&format!("Tabs.Tab{i}.Caption")).unwrap_or_default().replace('&', "").to_ascii_lowercase()).collect();
    let body = statements(&lines, procs, &format!("{}_Click", ts.name));
    let Some(sel) = body.iter().position(|(d, t)| *d == 0 && t.to_ascii_lowercase().starts_with("select case")) else { return (vec![base], false) };
    // Each Case: the tabs it names (None for Case Else) and its statements.
    let mut cases: Vec<(Option<Vec<usize>>, Vec<&str>)> = Vec::new();
    let before: Vec<&str> = body[..sel].iter().filter(|(d, _)| *d == 0).map(|(_, t)| t.as_str()).collect();
    for (d, t) in &body[sel + 1..] {
        if *d == 0 { break; }
        if *d != 1 { continue; }
        let low = t.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("case ") {
            let tabs = if rest.trim() == "else" { None } else {
                Some(t[5..].split(',').filter_map(|x| {
                    let x = x.trim();
                    match string(x) {
                        Some(s) => caps.iter().position(|c| *c == s.replace('&', "").to_ascii_lowercase()),
                        None => x.parse::<usize>().ok().filter(|i| (1..=n).contains(i)).map(|i| i - 1),
                    }
                }).collect())
            };
            cases.push((tabs, Vec::new()));
        } else if let Some(c) = cases.last_mut() {
            c.1.push(t.as_str());
        }
    }
    if n == 0 || !cases.iter().any(|(t, _)| t.as_ref().map_or(false, |t| !t.is_empty())) {
        return (vec![base], false);
    }
    let states = (0..n).map(|i| {
        let mut st = base.clone();
        for t in &before { apply(&mut st, t, &lines, procs, 0); }
        let case = cases.iter().find(|(t, _)| t.as_ref().map_or(false, |t| t.contains(&i))).or_else(|| cases.iter().find(|(t, _)| t.is_none()));
        if let Some((_, sts)) = case {
            for t in sts { apply(&mut st, t, &lines, procs, 0); }
        }
        st
    }).collect();
    (states, true)
}

/// The page body for a form file, or None if it isn't one.
pub fn render(text: &str, dir: Option<&Path>) -> Option<String> {
    let (root, code) = parse(text)?;
    let procs = procedures(&code);
    let mut handlers = HashMap::new();
    let mut ids = HashMap::new();
    for (n, (_, name)) in procs.iter().enumerate() {
        let id = format!("p{n}");
        ids.insert(n, id.clone());
        if let Some((ctl, _)) = name.rsplit_once('_') {
            handlers.entry(ctl.to_ascii_lowercase()).or_insert(id);
        }
    }
    let (states, tabbed) = code_states(&root, &code, &procs);
    let mut cx = Ctx { frx: Frx { dir, files: HashMap::new() }, handlers, states, tabbed };

    let w = root.num_or("ClientWidth", root.num_or("Width", 4800.0)) / 15.0;
    let h = root.num_or("ClientHeight", root.num_or("Height", 3600.0)) / 15.0;
    let mut out = String::new();
    let is_form = root.is("Form") || root.is("MDIForm");
    let border = root.num_or("BorderStyle", 2.0) as i64;
    out.push_str("<div class=\"vbf\" id=\"vbf-top\">");
    if cx.tabbed {
        // Tabs switch with radio buttons and CSS (pages have no script): a rule per tab.
        out.push_str("<style>.vbf .cv{display:none}");
        for n in 0..cx.states.len() {
            let on = format!(".vbf:has(#vbf-tab-{n}:checked)");
            let _ = write!(out, "{on} .cv-{n}{{display:inline}}{on} .h-{n}{{outline:1px dashed #c33;outline-offset:-1px}}\
                {on}:has(#vbf-hid:not(:checked)) .h-{n}{{display:none}}{on} .d-{n}{{color:#8d8d8d!important}}\
                {on} .tabs .row label[for=vbf-tab-{n}]{{background:#fff}}");
        }
        out.push_str("</style>");
        for n in 0..cx.states.len() {
            let _ = write!(out, "<input type=\"radio\" class=\"vbf-r\" name=\"vbf-tab\" id=\"vbf-tab-{n}\"{}>", if n == 0 { " checked" } else { "" });
        }
        out.push_str("<label class=\"vbf-opt\"><input type=\"checkbox\" id=\"vbf-hid\"> Show controls hidden on this tab (the tabs switch as the code does)</label>");
    } else {
        let hidden = cx.count_hidden(&root);
        if hidden > 0 {
            // Hidden controls are often parked outside the window (a debug panel off to the right).
            let sc = child_scale(&root, w, h);
            let outside = root.kids.iter().filter(|k| !k.is("Menu") && !cx.visible(k, 0)).filter(|k| {
                let (l, t) = ((k.num_or("Left", 0.0) - sc.x0) * sc.fx, (k.num_or("Top", 0.0) - sc.y0) * sc.fy);
                let (kw, kh) = (k.num_or("Width", 0.0) * sc.fx, k.num_or("Height", 0.0) * sc.fy);
                l >= w - 2.0 || t >= h - 2.0 || l + kw <= 2.0 || t + kh <= 2.0
            }).count();
            let note = match outside {
                0 => String::new(),
                n if n == hidden => if n == 1 { ", outside the window".into() } else { ", all outside the window".into() },
                n => format!(", {n} of them outside the window"),
            };
            let _ = write!(out, "<label class=\"vbf-opt\"><input type=\"checkbox\" id=\"vbf-hid\"> Show the {hidden} control{} hidden as the form opens{note}</label>", if hidden == 1 { "" } else { "s" });
        }
    }
    let _ = write!(out, "<div class=\"win{}\" style=\"width:{w:.1}px;{}\">", if is_form && border != 0 { "" } else { " plain" }, font_css(&root));
    if is_form && border != 0 {
        let icon = if root.flag("ControlBox", true) && border != 4 && border != 5 {
            root.raw("Icon").and_then(|v| cx.frx.picture(v)).map(|p| format!("<img src=\"{p}\" alt=\"\">")).unwrap_or_default()
        } else { String::new() };
        let mut btns = String::new();
        if root.flag("ControlBox", true) {
            let resizable = border == 2 || border == 5;
            let min = root.flag("MinButton", border == 2);
            let max = root.flag("MaxButton", border == 2);
            if (min || max) && border != 4 && border != 5 {
                let _ = write!(btns, "<span class=\"{}\">—</span><span class=\"{}\">☐</span>", if min { "" } else { "off" }, if max { "" } else { "off" });
            }
            let _ = resizable;
            btns.push_str("<span>✕</span>");
        }
        let _ = write!(out, "<div class=\"title{}\" title=\"{}\">{icon}<span class=\"t\">{}</span>{btns}</div>",
            if border == 4 || border == 5 { " tool" } else { "" }, esc(&cx.tip(&root)), esc(&root.text("Caption").unwrap_or_default()));
    }
    let menus: Vec<&Ctl> = root.kids.iter().filter(|k| k.is("Menu")).collect();
    if !menus.is_empty() {
        out.push_str("<div class=\"menubar\">");
        for m in &menus { cx.menu(m, true, &mut out); }
        out.push_str("</div>");
    }
    let back = root.num("BackColor").map(color).unwrap_or_else(|| "#f0f0f0".into());
    let pic = root.raw("Picture").and_then(|v| cx.frx.picture(v)).map(|p| format!("<img class=\"bg\" src=\"{p}\" alt=\"\">")).unwrap_or_default();
    let _ = write!(out, "<div class=\"client form\" style=\"width:{w:.1}px;height:{h:.1}px;background:{back}\">{pic}");
    let s = child_scale(&root, w, h);
    cx.children(&root, s, w, h, &mut out);
    out.push_str("</div></div>");
    let _ = write!(out, "<p class=\"vbf-note\">{} <b>{}</b> · {:.0} × {:.0} px · point at a control for its details; click one for its code. <code>&lt;/&gt;</code> shows the file as text.</p></div>",
        esc(root.short()), esc(&root.name), w, h);

    if !code.trim().is_empty() {
        // In-page jumps leave no Back step, so a way back to the form.
        out.push_str("<a class=\"vbf-up\" href=\"#vbf-top\">↑ Form</a><h2 class=\"vbf-code-h\">Code</h2><pre class=\"vbf-code\">");
        let starts: HashMap<usize, usize> = procs.iter().enumerate().map(|(n, (line, _))| (*line, n)).collect();
        for (i, l) in code.lines().enumerate() {
            if let Some(n) = starts.get(&i) {
                let _ = write!(out, "<span class=\"proc\" id=\"{}\"></span>", ids[n]);
            }
            code_line(l, &mut out);
            out.push('\n');
        }
        out.push_str("</pre>");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORM: &str = "VERSION 5.00\r\nBegin VB.Form frmA \r\n   Caption         =   \"A \"\"quoted\"\" form\"\r\n   ClientHeight    =   3000\r\n   ClientWidth     =   4500\r\n   BeginProperty Font \r\n      Name            =   \"MS Sans Serif\"\r\n      Size            =   8.25\r\n   EndProperty\r\n   Begin VB.CommandButton cmdOK \r\n      Caption         =   \"&OK\"\r\n      Height          =   375\r\n      Left            =   150\r\n      Top             =   300\r\n      Width           =   1500\r\n   End\r\n   Begin VB.Frame fra \r\n      Caption         =   \"Group\"\r\n      Height          =   1500\r\n      Left            =   150\r\n      Top             =   900\r\n      Width           =   3000\r\n      Begin VB.Label lbl \r\n         Caption         =   \"Hi\"\r\n         Index           =   2\r\n      End\r\n   End\r\n   Begin VB.Timer tmr \r\n      Left            =   0\r\n      Top             =   0\r\n   End\r\n   Begin VB.Menu mnuFile \r\n      Caption         =   \"&File\"\r\n      Begin VB.Menu mnuOpen \r\n         Caption         =   \"&Open...\"\r\n         Shortcut        =   ^O\r\n      End\r\n   End\r\nEnd\r\nAttribute VB_Name = \"frmA\"\r\nOption Explicit\r\n\r\nPrivate Sub cmdOK_Click()\r\n    ' close it\r\n    Unload Me\r\nEnd Sub\r\n";

    #[test]
    fn parses_and_renders() {
        assert!(looks_like_form(FORM));
        let (root, code) = parse(FORM).unwrap();
        assert_eq!(root.name, "frmA");
        assert_eq!(root.text("Caption").unwrap(), "A \"quoted\" form");
        assert_eq!(root.num("Font.Size"), Some(8.25));
        assert_eq!(root.kids.len(), 4);
        assert_eq!(root.kids[1].kids[0].label(), "lbl(2)");
        assert!(code.starts_with("Option Explicit"));
        let html = render(FORM, None).unwrap();
        assert!(html.contains("<u>O</u>K"));
        assert!(html.contains("href=\"#p0\""), "button links to its Click handler");
        assert!(html.contains("id=\"p0\""));
        assert!(html.contains("Ctrl+O"));
        assert!(html.contains("class=\"c tile\""), "timer as a tile");
        assert!(html.contains("<span class=\"vc\">' close it</span>"));
    }

    /// Writes each form listed in CONDOR_VBF_IN (one path per line) as a page to
    /// CONDOR_VBF_OUT, for looking at in a browser.
    #[test]
    #[ignore]
    fn dump_pages() {
        let list = std::fs::read_to_string(std::env::var("CONDOR_VBF_IN").unwrap()).unwrap();
        let out = std::path::PathBuf::from(std::env::var("CONDOR_VBF_OUT").unwrap());
        for (i, p) in list.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let r = crate::render::serve(&crate::paths::path_to_url_path(p.trim()), None);
            std::fs::write(out.join(format!("{i:02}.html")), r.body()).unwrap();
        }
    }

    #[test]
    fn code_sets_visibility_per_tab() {
        let f = "VERSION 5.00\r\nBegin VB.Form frmT \r\n   Begin VB.TextBox txtA \r\n      Height = 285\r\n      Width = 375\r\n   End\r\n   Begin VB.Frame fra \r\n      Caption = \"X\"\r\n      Height = 900\r\n      Width = 900\r\n   End\r\n   Begin MSComctlLib.TabStrip ts \r\n      Height = 2000\r\n      Width = 3000\r\n      BeginProperty Tabs {1} \r\n         NumTabs = 2\r\n         BeginProperty Tab1 {2} \r\n            Caption = \"One\"\r\n         EndProperty\r\n         BeginProperty Tab2 {2} \r\n            Caption = \"&Two\"\r\n         EndProperty\r\n      EndProperty\r\n   End\r\nEnd\r\nAttribute VB_Name = \"frmT\"\r\nPrivate Sub Form_Load()\r\n   txtA.Visible = False\r\n   If x Then txtA.Visible = True\r\nEnd Sub\r\nPrivate Sub ts_Click()\r\nSelect Case ts.SelectedItem\r\n  Case \"One\"\r\n    fra.Caption = \"First\"\r\n  Case \"Two\"\r\n    Me.fra.Visible = False\r\n    If y Then\r\n      txtA.Visible = True\r\n    End If\r\n    ShowA\r\nEnd Select\r\nEnd Sub\r\nPrivate Sub ShowA()\r\n  txtA.Enabled = False\r\nEnd Sub\r\n";
        let (root, code) = parse(f).unwrap();
        let (st, tabbed) = code_states(&root, &code, &procedures(&code));
        assert!(tabbed);
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].vis.get("txta"), Some(&false), "Form_Load applies; the one-line If doesn't");
        assert_eq!(st[0].cap.get("fra").map(String::as_str), Some("First"));
        assert_eq!(st[1].vis.get("fra"), Some(&false));
        assert_eq!(st[1].vis.get("txta"), Some(&false), "nested If ignored");
        assert_eq!(st[1].en.get("txta"), Some(&false), "followed the call");
        let html = render(f, None).unwrap();
        assert!(html.contains("id=\"vbf-tab-1\""));
        assert!(html.contains("h-1"));
        assert!(html.contains("cv cv-0"));
    }

    #[test]
    fn values() {
        assert_eq!(number("1  'Fixed Single"), Some(1.0));
        assert_eq!(number("&H8000000F&"), Some(f64::from(0x8000000Fu32)));
        assert_eq!(color(f64::from(0x000000FFu32)), "#ff0000");
        assert_eq!(string("\"x.frx\":0013"), None);
        assert_eq!(frx_ref("\"x.frx\":0013"), Some(("x.frx".into(), 0x13)));
        assert_eq!(string("\"it's\"  'comment"), Some("it's".into()));
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(shortcut("^{F4}"), "Ctrl+F4");
    }
}
