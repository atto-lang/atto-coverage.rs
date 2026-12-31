//! `atto coverage run-native DB MAP ARTIFACT [--link FILE]... [--net-host DIR]`
//!
//! Links one ahead-of-time compiled guest with a small C host (or, for
//! atto-source.net, publishes it with NativeAOT), runs it once and records its
//! counters. Nothing is recorded when the artifact is not the
//! one the map describes, linking fails, the guest runs out of time or output,
//! or it ends without writing its receipt.
use crate::exec::{bounded_read, hex, read_limit, ExecOutcome, PrivateDir};
use crate::{Map, Result, Run};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const HOST: &str = include_str!("../runner/native-host.c");
const MAX_ARTIFACT: usize = 128 * 1024 * 1024;
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
const LINK_DEADLINE: Duration = Duration::from_secs(60);
/// NativeAOT compiles the .NET runtime code the guest uses as well.
const PUBLISH_DEADLINE: Duration = Duration::from_secs(600);
/// macOS can take many seconds to check a program before its first run.
const RUN_DEADLINE: Duration = Duration::from_secs(60);

struct Finished {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn finish(mut command: Command, limit: Duration, what: &str) -> Result<Finished> {
    struct Reap(Child);
    impl Drop for Reap {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let deadline = Instant::now() + limit;
    let mut child = Reap(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| format!("cannot start {what}: {e}"))?);
    let read = |pipe: Box<dyn Read + Send>| std::thread::spawn(move || bounded_read(pipe, MAX_OUTPUT));
    let stdout = read(Box::new(child.0.stdout.take().ok_or("missing stdout")?));
    let stderr = read(Box::new(child.0.stderr.take().ok_or("missing stderr")?));
    // The pipes stay open as long as anything holds them, so wait for the
    // readers under the same deadline as the process.
    loop {
        let exited = child.0.try_wait()?;
        if let (Some(status), true, true) = (exited, stdout.is_finished(), stderr.is_finished()) {
            let take = |t: std::thread::JoinHandle<std::io::Result<Vec<u8>>>| -> Result<Vec<u8>> {
                Ok(t.join().map_err(|_| "output reader failed")?.map_err(|_| format!("{what} exceeded its output budget"))?)
            };
            return Ok(Finished { status, stdout: take(stdout)?, stderr: take(stderr)? });
        }
        if Instant::now() >= deadline {
            return Err(format!("{what} deadline exceeded; no evidence recorded").into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct Receipt {
    signal: u64,
    entry_status: i64,
    entry_result: i64,
    counters: Vec<u64>,
}

fn receipt(bytes: &[u8], sites: usize) -> Result<Receipt> {
    let words = bytes.strip_prefix(b"ATTOCOV1").filter(|rest| rest.len() == 8 * (4 + sites))
        .ok_or("native receipt is damaged or has the wrong counter count")?;
    let mut words = words.chunks_exact(8).map(|w| u64::from_ne_bytes(w.try_into().expect("eight bytes")));
    let mut next = || words.next().ok_or("short native receipt");
    let (signal, entry_status, entry_result, count) = (next()?, next()? as i64, next()? as i64, next()?);
    if count != sites as u64 {
        return Err("native receipt has the wrong counter count".into());
    }
    Ok(Receipt { signal, entry_status, entry_result, counters: words.collect() })
}

fn fatal_signal(status: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    return std::os::unix::process::ExitStatusExt::signal(status);
    #[cfg(not(unix))]
    return None;
}

/// What turns an artifact into a program.
pub struct Tools<'a> {
    /// C compiler for LLVM IR and Cranelift objects.
    pub cc: &'a str,
    /// Extra files for that compiler.
    pub link: &'a [PathBuf],
    /// `host/Atto.CoverageNativeHost` in a checkout of atto-source.net.
    pub net_host: Option<&'a Path>,
}

/// How the C host starts a guest.
#[derive(Clone, Copy, PartialEq)]
enum Entry {
    /// The guest has its own `main`, whose exit code is the result.
    Main,
    /// These report a status and a result separately.
    Scalar,
    Nominal,
    Net,
}

fn link(tools: &Tools, dir: &Path, guest: &Path, entry: Entry, sites: usize) -> Result<(Command, PathBuf)> {
    let (host, program) = (dir.join("host.c"), dir.join("guest"));
    std::fs::write(&host, HOST)?;
    let mut linker = Command::new(tools.cc);
    linker.arg("-O1").arg(format!("-DATTO_COVERAGE_SITES={sites}"));
    match entry {
        Entry::Scalar => { linker.arg("-DATTO_COVERAGE_SCALAR_ENTRY"); }
        Entry::Nominal => { linker.arg("-DATTO_COVERAGE_NOMINAL_ENTRY"); }
        Entry::Main | Entry::Net => {}
    }
    linker.arg(&host).arg(guest).args(tools.link).arg("-o").arg(&program).arg("-pthread").arg("-lm");
    Ok((linker, program))
}

fn publish(tools: &Tools, dir: &Path, guest: &Path) -> Result<(Command, PathBuf)> {
    let host = tools.net_host.ok_or("a map from atto-source.net needs --net-host DIR, its host/Atto.CoverageNativeHost")?;
    let project = std::fs::canonicalize(host)?.join("Atto.CoverageNativeHost.csproj");
    let os = match std::env::consts::OS { "macos" => "osx", "windows" => "win", other => other };
    let arch = match std::env::consts::ARCH { "aarch64" => "arm64", "x86_64" => "x64", other => other };
    let out = dir.join("out");
    let mut dotnet = Command::new("dotnet");
    // dotnet looks for the checkout's SDK version (global.json) from here.
    dotnet.current_dir(host).arg("publish").arg(&project).args(["-c", "Release", "-r"]).arg(format!("{os}-{arch}"))
        .arg("-p:PublishAot=true").arg(format!("-p:GeneratedAssembly={}", guest.display()))
        // Build files stay in the private folder, and no build server outlives the publish.
        .arg("--artifacts-path").arg(dir.join("build")).arg("--disable-build-servers")
        .arg("-o").arg(&out).args(["-v", "quiet", "--nologo"]);
    Ok((dotnet, out.join(format!("atto-coverage-guest{}", std::env::consts::EXE_SUFFIX))))
}

pub fn execute(map: &Map, artifact: &Path, test_id: &str, tools: &Tools) -> Result<ExecOutcome> {
    if !crate::valid_id(test_id) || test_id.len() > 472 {
        return Err("invalid or oversized test ID".into());
    }
    map.validate()?;
    let (name, entry) = match map.build.backend.as_str() {
        "atto-source.llvm" => ("guest.ll", Entry::Main),
        "atto-source.cranelift" if map.build.target.ends_with("-nominal-object") => ("guest.o", Entry::Nominal),
        "atto-source.cranelift" => ("guest.o", Entry::Scalar),
        "atto-source.net" => ("OresGenerated.dll", Entry::Net),
        other => return Err(format!("run-native does not support maps from {other}").into()),
    };
    let bytes = read_limit(artifact, MAX_ARTIFACT)?;
    let got = hex(&bytes);
    if got != map.build.artifact_sha256 {
        return Err(format!("artifact mismatch: map describes {} but {} is {got}", map.build.artifact_sha256, artifact.display()).into());
    }
    let map_id = map.id()?;
    let dir = PrivateDir::create("atto-coverage-native")?;
    let dir = dir.path();
    let (guest, out) = (dir.join(name), dir.join("receipt"));
    std::fs::write(&guest, &bytes)?;
    let net = entry == Entry::Net;
    let has_status = entry != Entry::Main;
    let ((linker, program), limit, what) = if net {
        (publish(tools, dir, &guest)?, PUBLISH_DEADLINE, "dotnet publish")
    } else {
        (link(tools, dir, &guest, entry, map.sites.len())?, LINK_DEADLINE, "the linker")
    };
    let linked = finish(linker, limit, what)?;
    if !linked.status.success() {
        // dotnet reports its errors on standard output.
        let why = if net { &linked.stdout } else { &linked.stderr };
        let why: String = String::from_utf8_lossy(why).chars().take(2000).collect();
        return Err(format!("cannot link the guest; no evidence recorded:\n{why}").into());
    }
    let mut run = Command::new(&program);
    run.current_dir(dir).env("ATTO_COVERAGE_RECEIPT", &out).env("ATTO_COVERAGE_SITES", map.sites.len().to_string());
    let done = finish(run, RUN_DEADLINE, "the guest")?;
    // The host fills the file only when the guest ends.
    let raw = read_limit(&out, 8 * (5 + map.sites.len())).unwrap_or_default();
    if raw.is_empty() {
        return Err(format!("the guest left no receipt ({}); no evidence recorded", done.status).into());
    }
    let got = receipt(&raw, map.sites.len())?;
    // The receipt is written just before the process ends: both must agree.
    if fatal_signal(&done.status).unwrap_or(0) as u64 != got.signal {
        return Err(format!("the guest ended with {} after writing its receipt; no evidence recorded", done.status).into());
    }
    if net && done.status.code().map(i64::from) != Some(got.entry_status) {
        return Err(format!("the guest ended with {} but its receipt says {}; no evidence recorded", done.status, got.entry_status).into());
    }
    let trap = if got.signal != 0 { Some(format!("signal {}", got.signal)) }
        else if has_status && got.entry_status != 0 { Some(format!("guest status {}", got.entry_status)) }
        else { None };
    let ret = match (&trap, has_status) {
        (Some(_), _) => None,
        (None, true) => Some(got.entry_result.to_string()),
        (None, false) => done.status.code().map(|code| code.to_string()),
    };
    // Racing threads may pass the limit slightly; it still means saturated.
    let saturated = got.counters.iter().any(|c| *c >= u32::MAX as u64);
    let hits = got.counters.iter().map(|c| (*c).min(u32::MAX as u64) as u32).collect();
    let run = Run::observed(map_id, test_id, hits, trap.is_none(), saturated);
    Ok(ExecOutcome { run, stdout: String::from_utf8_lossy(&done.stdout).into_owned(), ret, trap })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(count: u64, counters: &[u64]) -> Vec<u8> {
        let mut bytes = b"ATTOCOV1".to_vec();
        for word in [0, 0, 7, count].iter().chain(counters) {
            bytes.extend(word.to_ne_bytes());
        }
        bytes
    }

    #[test]
    fn receipts_must_match_the_map_exactly() {
        assert_eq!(receipt(&raw(2, &[3, 4]), 2).unwrap().counters, [3, 4]);
        assert!(receipt(&raw(2, &[3, 4]), 3).is_err());
        assert!(receipt(&raw(3, &[3, 4]), 2).is_err());
        assert!(receipt(&raw(2, &[3, 4])[..40], 2).is_err());
        assert!(receipt(b"", 0).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn stuck_and_noisy_guests_are_stopped() {
        let sh = |script: &str| { let mut c = Command::new("/bin/sh"); c.arg("-c").arg(script); c };
        let start = Instant::now();
        let e = finish(sh("sleep 30"), Duration::from_millis(200), "the guest").err().unwrap();
        assert!(e.to_string().contains("deadline"), "{e}");
        let e = finish(sh("cat /dev/zero"), Duration::from_secs(10), "the guest").err().unwrap();
        assert!(e.to_string().contains("output budget"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(12));
        let ok = finish(sh("echo out; echo err >&2; exit 3"), Duration::from_secs(10), "the guest").unwrap();
        assert_eq!((ok.status.code(), ok.stdout.as_slice(), ok.stderr.as_slice()), (Some(3), b"out\n".as_slice(), b"err\n".as_slice()));
    }
}
