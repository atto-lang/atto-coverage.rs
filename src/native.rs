//! `atto coverage run-native DB MAP ARTIFACT [--link FILE]...`
//!
//! Links one ahead-of-time compiled guest with a small C host, runs it once
//! and records its counters. Nothing is recorded when the artifact is not the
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
const RUN_DEADLINE: Duration = Duration::from_secs(15);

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

pub fn execute(map: &Map, artifact: &Path, test_id: &str, cc: &str, link: &[PathBuf]) -> Result<ExecOutcome> {
    if !crate::valid_id(test_id) || test_id.len() > 472 {
        return Err("invalid or oversized test ID".into());
    }
    map.validate()?;
    let (name, scalar_entry) = match map.build.backend.as_str() {
        "atto-source.llvm" => ("guest.ll", false),
        "atto-source.cranelift" => ("guest.o", true),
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
    let (host, guest, program, out) = (dir.join("host.c"), dir.join(name), dir.join("guest"), dir.join("receipt"));
    std::fs::write(&host, HOST)?;
    std::fs::write(&guest, &bytes)?;
    let mut linker = Command::new(cc);
    linker.arg("-O1").arg(format!("-DATTO_COVERAGE_SITES={}", map.sites.len()));
    if scalar_entry {
        linker.arg("-DATTO_COVERAGE_SCALAR_ENTRY");
    }
    linker.arg(&host).arg(&guest).args(link).arg("-o").arg(&program).arg("-pthread").arg("-lm");
    let linked = finish(linker, LINK_DEADLINE, "the linker")?;
    if !linked.status.success() {
        let why: String = String::from_utf8_lossy(&linked.stderr).chars().take(2000).collect();
        return Err(format!("cannot link the guest; no evidence recorded:\n{why}").into());
    }
    let mut run = Command::new(&program);
    run.current_dir(dir).env("ATTO_COVERAGE_RECEIPT", &out);
    let done = finish(run, RUN_DEADLINE, "the guest")?;
    // The host creates the file at start and fills it only when the guest ends.
    let raw = read_limit(&out, 8 * (5 + map.sites.len())).unwrap_or_default();
    if raw.is_empty() {
        return Err(format!("the guest left no receipt ({}); no evidence recorded", done.status).into());
    }
    let got = receipt(&raw, map.sites.len())?;
    // The receipt is written just before the process ends: both must agree.
    if fatal_signal(&done.status).unwrap_or(0) as u64 != got.signal {
        return Err(format!("the guest ended with {} after writing its receipt; no evidence recorded", done.status).into());
    }
    let trap = if got.signal != 0 { Some(format!("signal {}", got.signal)) }
        else if scalar_entry && got.entry_status != 0 { Some(format!("guest status {}", got.entry_status)) }
        else { None };
    let ret = match (&trap, scalar_entry) {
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
