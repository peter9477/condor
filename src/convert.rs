//! Office and similar documents converted to PDF with LibreOffice, when it is installed.
//!
//! Conversions run headless with profiles of Condor's own (so an open LibreOffice isn't
//! disturbed), up to three at once, and are cached by path, size and modification time. One
//! that no pane shows any more is stopped after a few seconds.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// File types LibreOffice can turn into a PDF worth reading.
pub const EXTS: &[&str] = &[
    "doc", "docx", "docm", "dot", "dotx", "odt", "rtf", "wpd", "xls", "xlsx", "xlsm", "xlsb", "xlt", "xltx", "ods", "csv",
    "ppt", "pptx", "pptm", "pps", "ppsx", "odp", "vsd", "vsdx", "vsdm", "vdx", "odg", "pub",
];
const TIMEOUT: Duration = Duration::from_secs(600);
const CACHE_FILES: usize = 300;

/// Types whose Windows previewer is often installed but shows a blank pane (Visio's, when
/// Visio itself isn't installed); "auto" uses LibreOffice for these.
pub fn previewer_unreliable(path: &str) -> bool {
    matches!(ext_of(path).as_str(), "vsd" | "vsdx" | "vsdm" | "vdx")
}

pub fn ext_of(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn convertible(path: &str) -> bool {
    EXTS.contains(&ext_of(path).as_str())
}

/// LibreOffice's soffice, if installed.
pub fn soffice() -> Option<&'static Path> {
    static S: OnceLock<Option<PathBuf>> = OnceLock::new();
    S.get_or_init(|| {
        let mut c: Vec<PathBuf> = Vec::new();
        if cfg!(windows) {
            for v in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
                if let Some(d) = std::env::var_os(v) {
                    c.push(Path::new(&d).join("LibreOffice\\program\\soffice.exe"));
                }
            }
        } else if cfg!(target_os = "macos") {
            c.push("/Applications/LibreOffice.app/Contents/MacOS/soffice".into());
        }
        if let Some(path) = std::env::var_os("PATH") {
            for d in std::env::split_paths(&path) {
                for n in ["soffice", "libreoffice", "soffice.exe"] {
                    c.push(d.join(n));
                }
            }
        }
        c.into_iter().find(|p| p.is_file())
    })
    .as_deref()
}

pub fn available() -> bool {
    soffice().is_some()
}

fn cache_dir() -> PathBuf {
    crate::platform::local_data_dir().join("converted")
}

/// Changes when conversions change (so older cached PDFs are made again): 2 keeps comments.
const CONVERSION: u32 = 2;

/// LibreOffice's PDF export for the application that opens `path`, keeping comments (as PDF
/// annotations, which Condor's PDF view lists).
fn pdf_filter(path: &str) -> String {
    let app = match ext_of(path).as_str() {
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xlt" | "xltx" | "ods" | "csv" => "calc",
        "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "odp" => "impress",
        "vsd" | "vsdx" | "vsdm" | "vdx" | "odg" | "pub" => "draw",
        _ => "writer",
    };
    format!(r#"pdf:{app}_pdf_Export:{{"ExportNotes":{{"type":"boolean","value":"true"}}}}"#)
}

/// Where the PDF of this version of `path` is (or would be) cached.
fn cache_path(path: &str) -> Option<PathBuf> {
    let m = std::fs::metadata(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    CONVERSION.hash(&mut h);
    path.hash(&mut h);
    m.len().hash(&mut h);
    m.modified().ok().hash(&mut h);
    Some(cache_dir().join(format!("{:016x}.pdf", h.finish())))
}

/// How many conversions run at once (each with a LibreOffice profile of its own, since one
/// profile can only be used by one LibreOffice at a time).
const SLOTS: usize = 3;
/// A conversion no pane has shown for this long is stopped (or never started).
const ABANDON: Duration = Duration::from_secs(8);

/// What a conversion is doing, for the "Converting..." banner.
#[derive(Clone, Default)]
pub struct Status {
    /// Waiting for a free slot (others are converting).
    pub queued: bool,
    pub secs: u64,
    /// Titles of windows LibreOffice has open (a dialog it may be waiting on).
    pub windows: Vec<String>,
}

struct Job {
    started: Instant,
    status: Status,
    cancel: bool,
}

/// Conversions in progress, by path, and when each path was last seen in a pane.
static JOBS: Mutex<Option<std::collections::HashMap<String, Job>>> = Mutex::new(None);
static WANTED: Mutex<Option<std::collections::HashMap<String, Instant>>> = Mutex::new(None);
static SLOT: [Mutex<()>; SLOTS] = [Mutex::new(()), Mutex::new(()), Mutex::new(())];

fn jobs<R>(f: impl FnOnce(&mut std::collections::HashMap<String, Job>) -> R) -> R {
    f(JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// The files the panes show now (called often): conversions of other files stop after a while.
pub fn keep<'a>(paths: impl Iterator<Item = &'a str>) {
    let now = Instant::now();
    let mut w = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    let w = w.get_or_insert_with(Default::default);
    for p in paths {
        w.insert(p.to_string(), now);
    }
    w.retain(|_, t| now.duration_since(*t) < ABANDON * 4);
}

fn abandoned(path: &str) -> bool {
    let w = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    let seen = w.as_ref().and_then(|w| w.get(path).copied());
    seen.map_or(false, |t| t.elapsed() > ABANDON) || jobs(|j| j.get(path).map_or(false, |j| j.cancel))
}

/// How the conversion of `path` is going, if one is under way.
pub fn status(path: &str) -> Option<Status> {
    jobs(|j| {
        j.get(path).map(|j| {
            let mut s = j.status.clone();
            s.secs = j.started.elapsed().as_secs();
            s
        })
    })
}

/// Stop converting `path` (the Stop button).
pub fn cancel(path: &str) {
    jobs(|j| {
        if let Some(j) = j.get_mut(path) {
            j.cancel = true;
        }
    });
}

/// LibreOffice profile `slot`, set up not to use printers: spreadsheets otherwise ask the
/// default printer for page sizes, and an unreachable one holds the conversion up with a
/// "Waiting for printer connection" box.
fn profile(slot: usize) -> PathBuf {
    let base = crate::platform::local_data_dir();
    let dir = if slot == 0 { base.join("libreoffice-profile") } else { base.join(format!("libreoffice-profile-{slot}")) };
    let user = dir.join("user");
    let xcu = user.join("registrymodifications.xcu");
    let item = r#"<item oor:path="/org.openoffice.VCL/Settings/DesktopManagement"><prop oor:name="DisablePrinting" oor:op="fuse"><value>true</value></prop></item>"#;
    let have = std::fs::read_to_string(&xcu).unwrap_or_default();
    if !have.contains("DisablePrinting") {
        let _ = std::fs::create_dir_all(&user);
        let text = match have.rfind("</oor:items>") {
            Some(i) => format!("{}{item}\n{}", &have[..i], &have[i..]),
            None => format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<oor:items xmlns:oor=\"http://openoffice.org/2001/registry\" \
                 xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n{item}\n</oor:items>\n"
            ),
        };
        let _ = std::fs::write(&xcu, text);
    }
    dir
}

/// The PDF for `path`, converting it first if needed (can take seconds; call off the UI thread).
/// Up to SLOTS run at once; one the panes no longer show is stopped.
pub fn to_pdf(path: &str) -> Result<Vec<u8>, String> {
    let out = cache_path(path).ok_or_else(|| format!("{path}: can't read it"))?;
    if let Ok(b) = std::fs::read(&out) {
        return Ok(b);
    }
    soffice().ok_or("LibreOffice isn't installed")?;
    // One conversion per file: a second request waits for the first.
    loop {
        let mine = jobs(|j| {
            if j.contains_key(path) {
                false
            } else {
                j.insert(path.to_string(), Job { started: Instant::now(), status: Status { queued: true, ..Default::default() }, cancel: false });
                true
            }
        });
        if mine {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
        if let Ok(b) = std::fs::read(&out) {
            return Ok(b);
        }
    }
    {
        // Seen now (the pane asking may not have told `keep` yet).
        let mut w = WANTED.lock().unwrap_or_else(|e| e.into_inner());
        w.get_or_insert_with(Default::default).insert(path.to_string(), Instant::now());
    }
    let r = convert_in_slot(path, &out);
    jobs(|j| j.remove(path));
    r
}

fn convert_in_slot(path: &str, out: &Path) -> Result<Vec<u8>, String> {
    let (slot, _held) = loop {
        if let Some(got) = SLOT.iter().enumerate().find_map(|(i, m)| m.try_lock().ok().map(|g| (i, g))) {
            break got;
        }
        if abandoned(path) {
            return Err("stopped".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if let Ok(b) = std::fs::read(out) {
        return Ok(b); // converted while we waited
    }
    jobs(|j| {
        if let Some(j) = j.get_mut(path) {
            j.status.queued = false;
            j.started = Instant::now();
        }
    });
    let soffice = soffice().ok_or("LibreOffice isn't installed")?;
    let base = crate::platform::local_data_dir();
    let work = base.join(format!("convert-work-{slot}"));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    // Convert a local copy: LibreOffice may leave a lock file beside the document it opens,
    // and the original may be on a slow share (one plain read beats LibreOffice's access).
    let input = work.join("in");
    std::fs::create_dir_all(&input).map_err(|e| e.to_string())?;
    let copy = input.join(Path::new(path).file_name().ok_or("no file name")?);
    std::fs::copy(path, &copy).map_err(|e| format!("couldn't read the file: {e}"))?;
    let profile = format!("file:///{}", profile(slot).to_string_lossy().replace('\\', "/").trim_start_matches('/'));
    let mut cmd = std::process::Command::new(soffice);
    cmd.arg("--headless")
        .arg("--norestore")
        .arg("--nologo")
        .arg(format!("-env:UserInstallation={profile}"))
        .arg("--convert-to")
        .arg(pdf_filter(path))
        .arg("--outdir")
        .arg(&work)
        .arg(&copy)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("couldn't start LibreOffice: {e}"))?;
    let tree = crate::platform::ProcTree::new(&child);
    let kill = |child: &mut std::process::Child| {
        if let Some(t) = &tree {
            t.kill();
        }
        let _ = child.kill();
        let _ = child.wait();
    };
    let start = Instant::now();
    let mut looked = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > TIMEOUT => {
                kill(&mut child);
                return Err("LibreOffice took too long".into());
            }
            Ok(None) if abandoned(path) => {
                kill(&mut child);
                return Err("stopped".into());
            }
            Ok(None) => {
                if looked.elapsed() > Duration::from_millis(700) {
                    looked = Instant::now();
                    if let Some(t) = &tree {
                        let w = t.window_titles();
                        jobs(|j| {
                            if let Some(j) = j.get_mut(path) {
                                j.status.windows = w;
                            }
                        });
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let pdf = std::fs::read_dir(&work)
        .ok()
        .and_then(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.extension().map_or(false, |x| x == "pdf")))
        .ok_or("LibreOffice couldn't convert it")?;
    let _ = std::fs::create_dir_all(cache_dir());
    std::fs::rename(&pdf, out).or_else(|_| std::fs::copy(&pdf, out).map(|_| ())).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&work);
    prune();
    std::fs::read(out).map_err(|e| e.to_string())
}

/// Keep the cache to the most recent conversions.
fn prune() {
    let Ok(rd) = std::fs::read_dir(cache_dir()) else { return };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() <= CACHE_FILES {
        return;
    }
    files.sort();
    for (_, p) in &files[..files.len() - CACHE_FILES] {
        let _ = std::fs::remove_file(p);
    }
}
