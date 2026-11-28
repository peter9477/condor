// Links the precompiled icon resource (assets/condor.res) into Windows builds, so no
// resource compiler is needed to build; and records the build (commit count, commit, date)
// for the About box.
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let o = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/condor.res");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/index");
    println!("cargo:rerun-if-changed=.git/logs/HEAD");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        let res = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets").join("condor.res");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
    let count = git(&["rev-list", "--count", "HEAD"]).unwrap_or_default();
    let mut commit = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    if git(&["status", "--porcelain", "--untracked-files=no"]).map_or(false, |s| !s.is_empty()) {
        commit.push_str(" (modified)");
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (y, m, d) = civil(secs.div_euclid(86400));
    println!("cargo:rustc-env=CONDOR_BUILD={count}");
    println!("cargo:rustc-env=CONDOR_COMMIT={commit}");
    println!("cargo:rustc-env=CONDOR_BUILT={y:04}-{m:02}-{d:02}");
}
