//! `atto coverage run DB MAP_JSON GUEST.wasm [--test-id ID] [--node PATH]`
//!
//! Executes one compiler-instrumented guest (`attoc --coverage=full`) and
//! records its counters as a `Run` for that exact map. Fail closed:
//! * the map's `build.artifact_sha256` must equal the SHA-256 of the guest
//!   bytes (evidence binds to the exact artifact the compiler described);
//! * the guest's exported counter count must equal the map's site count;
//! * a guest needing host imports the runner does not implement produces
//!   no run at all;
//! * a trap or nonzero `panic_code` is recorded as `passed=false`; a
//!   saturated counter (u32::MAX) marks the run incomplete.

use std::path::Path;
use std::process::{Command, Stdio};
use std::io::{Read,Write};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{Map, Result, Run, Store};

const RUNNER: &str = include_str!("../runner/run-wasm.mjs");

pub struct ExecOutcome { pub run: Run, pub stdout: String, pub ret: Option<String>, pub trap: Option<String> }

pub(crate) fn hex(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

const MAX_RECEIPT: usize = 18 * 1024 * 1024 + 1;
const MAX_DIAGNOSTIC: usize = 64 * 1024;

enum PipeEvent {
    Input(std::io::Result<()>),
    Output(std::io::Result<Vec<u8>>),
    Diagnostic(std::io::Result<Vec<u8>>),
}

pub(crate) fn bounded_read(pipe: impl Read, max: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.take((max + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "runner pipe budget exceeded"));
    }
    Ok(bytes)
}

// Drain stdout/stderr concurrently with sending the exact artifact. The parent
// deadline includes Node startup and all pipe traffic; it is independent of
// the guest worker timer. The trusted runner does not spawn descendants.
fn bounded_child(mut cmd: Command, bytes: Vec<u8>, timeout: std::time::Duration) -> Result<Vec<u8>> {
    use std::sync::mpsc;
    use std::time::{Instant, Duration};
    let deadline = Instant::now() + timeout;
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let result = (|| -> Result<Vec<u8>> {
        let mut stdin = child.stdin.take().ok_or("missing runner stdin")?;
        let stdout = child.stdout.take().ok_or("missing runner stdout")?;
        let stderr = child.stderr.take().ok_or("missing runner stderr")?;
        let (tx, rx) = mpsc::channel();
        let input_tx = tx.clone();
        std::thread::Builder::new().spawn(move || {
            let result = stdin.write_all(&bytes);
            drop(stdin);
            let _ = input_tx.send(PipeEvent::Input(result));
        })?;
        let output_tx = tx.clone();
        std::thread::Builder::new().spawn(move || {
            let _ = output_tx.send(PipeEvent::Output(bounded_read(stdout, MAX_RECEIPT)));
        })?;
        std::thread::Builder::new().spawn(move || {
            let _ = tx.send(PipeEvent::Diagnostic(bounded_read(stderr, MAX_DIAGNOSTIC)));
        })?;
        let mut input_done = false;
        let mut output = None;
        let mut diagnostic = None;
        let mut status = None;
        loop {
            if Instant::now() >= deadline {
                return Err("host runner deadline exceeded; no evidence recorded".into());
            }
            if status.is_none() { status = child.try_wait()?; }
            if let Some(exit) = status {
                if !exit.success() {
                    return Err(format!("runner failed (exit {:?}); no evidence recorded",exit.code()).into());
                }
                if input_done && diagnostic.is_some() {
                    if let Some(bytes) = output.take() { return Ok(bytes); }
                }
            }
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(PipeEvent::Input(r)) => { r?; input_done = true; }
                Ok(PipeEvent::Output(r)) => output = Some(r?),
                Ok(PipeEvent::Diagnostic(r)) => diagnostic = Some(r?),
                Err(mpsc::RecvTimeoutError::Timeout) => {},
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if !input_done || output.is_none() || diagnostic.is_none() {
                        return Err("runner pipe worker failed".into());
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub fn execute(map: &Map, wasm: &Path, test_id: &str, node: &str) -> Result<ExecOutcome> {
    execute_inner(map,wasm,test_id,node,None)
}
pub(crate) fn execute_scalar(map:&Map,wasm:&Path,test_id:&str,node:&str,inputs:&[String])->Result<ExecOutcome>{
    if inputs.len()>16||inputs.iter().any(|v|!canonical_i64(v)){
        return crate::deny("invalid canonical i64 scalar inputs");
    }
    execute_inner(map,wasm,test_id,node,Some(inputs))
}
pub(crate) fn canonical_i64(v:&str)->bool {
    v.len()<=20 && v.parse::<i64>().is_ok_and(|n|n.to_string()==v)
}
fn execute_inner(map:&Map,wasm:&Path,test_id:&str,node:&str,inputs:Option<&[String]>)->Result<ExecOutcome>{
    // Reserve space for the separator and the full u128 timestamp.
    // Reject invalid test identities before starting any guest process.
    if !crate::valid_id(test_id) || test_id.len() > 472 {
        return Err("invalid or oversized test ID".into());
    }
    const MAX_ARTIFACT:u64=128*1024*1024;
    let mut bytes=Vec::new();
    std::fs::File::open(wasm)?.take(MAX_ARTIFACT+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX_ARTIFACT{return Err("artifact exceeds 128 MiB".into());}
    let got = hex(&bytes);
    if got != map.build.artifact_sha256 {
        return Err(format!("artifact mismatch: map describes {} but {} is {}", map.build.artifact_sha256, wasm.display(), got).into());
    }
    let map_id = map.id()?;
    let (inventory,site_count) = crate::function_inventory::parse_profiles(&bytes)?;
    if let Some(symbols) = &inventory { crate::function_inventory::validate_map(map,symbols)?; }
    if let Some(count) = site_count { crate::function_inventory::validate_site_map(map,count)?; }
    else if crate::function_inventory::site_config(map) { return Err("missing site getter inventory".into()); }
    // The child consumes the same bytes we hashed, not a reopened filename.
    // No temporary script or guest path to replace between check and use.
    let mut cmd=Command::new(node);
    cmd.args(["--input-type=module","-e",RUNNER]).env_remove("NODE_OPTIONS")
        .env_remove("ATTO_COVERAGE_SCALAR_INPUTS_JSON");
    if let Some(inputs)=inputs{
        cmd.env("ATTO_COVERAGE_SCALAR_INPUTS_JSON",serde_json::to_string(inputs)?);
    }
    let output=bounded_child(cmd,bytes,std::time::Duration::from_secs(15))?;
    let v:Value=serde_json::from_slice(&output)?;
    if v.get("unsupported").is_some(){return Err("unsupported runner import or export".into());}
    let profile = v["profile"].as_str().ok_or("missing counter ABI profile")?;
    let expected = if inventory.is_some() { "functions-v1" } else if site_count.is_some() { "sites-v1" } else { "legacy-i64" };
    if profile != expected { return Err("runner counter ABI mismatch".into()); }
    let counters: Vec<u64> = v["counters"].as_array().ok_or("runner output lacks counters")?
        .iter().map(|c| c.as_u64().ok_or("non-integer counter")).collect::<std::result::Result<_, _>>()?;
    if counters.len() != map.sites.len() {
        return Err(format!("guest exports {} counters but the map declares {} sites (wrong map for this artifact?)", counters.len(), map.sites.len()).into());
    }
    if counters.iter().any(|c| *c > u32::MAX as u64){return Err("counter outside u32 range".into());}
    let saturated = counters.iter().any(|c| *c == u32::MAX as u64);
    let hits: Vec<u32> = counters.iter().map(|c| (*c).min(u32::MAX as u64) as u32).collect();
    let trap=match v.get("trap"){Some(Value::Null)=>None,Some(Value::String(s))=>Some(s.clone()),_=>return Err("invalid runner trap field".into())};
    let panic=v["panic"].as_i64().ok_or("invalid runner panic field")?;
    if !v["stdout"].is_string() || (trap.is_none()&&!v["ret"].is_string()){return Err("incomplete runner outcome".into());}
    let run = Run::observed(map_id, test_id, hits, trap.is_none() && panic == 0, saturated);
    Ok(ExecOutcome { run, stdout: v["stdout"].as_str().unwrap_or("").to_string(), ret: v["ret"].as_str().map(str::to_string), trap })
}


pub(crate) fn read_limit(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit { return Err("coverage build input exceeds budget".into()); }
    Ok(bytes)
}

/// A new owner-only directory, removed on drop. Creation is atomic and never
/// reuses existing files.
pub(crate) struct PrivateDir(std::path::PathBuf);
impl PrivateDir {
    pub(crate) fn create(prefix: &str) -> Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{next}", std::process::id()));
        #[allow(unused_mut)]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        let guard = Self(dir);
        Ok(Self(std::fs::canonicalize(&guard.0).inspect(|_| std::mem::forget(guard))?))
    }
    pub(crate) fn path(&self) -> &Path { &self.0 }
}
impl Drop for PrivateDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// Standalone single-source pilot. This is declared-map execution, NOT an
/// independent inventory, trusted build attestation, or G8 qualification.
pub fn compile_and_record(db: &Path, source: &Path, unit: &str, test_id: &str,
                          compiler: &Path, node: &str) -> Result<Value> {
    use std::fs;
    use std::time::Duration;
    const MAX_SOURCE: usize = 8 * 1024 * 1024;
    const MAX_COMPILER: usize = 256 * 1024 * 1024;
    const MAX_MAP: usize = 128 * 1024 * 1024;
    fn valid_unit(s: &str) -> bool {
        !s.is_empty() && s.len() <= 256 && s.ends_with(".atto")
            && !s.contains('\\') && !s.contains(':') && !s.chars().any(char::is_control)
            && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
    }
    if !valid_unit(unit) { return Err("expected canonical relative .atto unit".into()); }
    if !crate::valid_id(test_id) || test_id.len() > 472 {
        return Err("invalid or oversized test ID".into());
    }
    // Explicit executable, not PATH lookup, shell, project configuration or
    // arbitrary compiler flags. The caller must trust the selected compiler.
    let compiler = fs::canonicalize(compiler)?;
    if !compiler.is_file() { return Err("compiler is not a file".into()); }
    let compiler_digest = hex(&read_limit(&compiler, MAX_COMPILER)?);
    let source_bytes = read_limit(source, MAX_SOURCE)?;
    std::str::from_utf8(&source_bytes)?;
    let source_identity = format!("sha256:{}", hex(&source_bytes));
    // The caller must use a trusted local temp directory and an isolated
    // execution environment.
    let dir = PrivateDir::create("atto-coverage-build")?;
    let dir = dir.path();
    let workspace = dir.join("workspace");
    fs::create_dir(&workspace)?;
    let snapshot = workspace.join(unit);
    fs::create_dir_all(snapshot.parent().ok_or("invalid snapshot parent")?)?;
    let map_path = dir.join("map.json");
    let wasm = dir.join("guest.wasm");
    fs::write(&snapshot, &source_bytes)?;
    let mut cmd = Command::new(&compiler);
    cmd.current_dir(&workspace)
        .arg("--coverage=full").arg("--coverage-map").arg(&map_path)
        .arg("--index-unit").arg(unit).arg(&snapshot).arg("-o").arg(&wasm);
    bounded_child(cmd, Vec::new(), Duration::from_secs(60))?;
    let map: Map = serde_json::from_slice(&read_limit(&map_path, MAX_MAP)?)?;
    map.validate()?;
    let config = b"atto-coverage-config-v1;mode=full;backend=atto-source.rs;target=wasm32-browser-guest;site-keys=checked-ordinal-v1";
    if map.build.config_sha256 != hex(config)
        || map.build.source_tree != source_identity
        || read_limit(&snapshot, MAX_SOURCE)? != source_bytes
        || map.build.compiler_sha256 != compiler_digest
        || map.build.backend != "atto-source.rs"
        || map.build.target != "wasm32-browser-guest"
        || map.sites.iter().any(|s| s.file != unit)
        || hex(&read_limit(&compiler, MAX_COMPILER)?) != compiler_digest
    {
        return Err("coverage build identity or unit mismatch".into());
    }
    // The runner independently hashes the actual artifact bytes before
    // execution. No run is imported on compilation/identity failure.
    run_and_record(db, &map, &wasm, test_id, node)
}

/// Import map + run into `db` and return a JSON receipt.
pub fn run_and_record(db: &Path, map: &Map, wasm: &Path, test_id: &str, node: &str) -> Result<Value> {
    record(db, map, execute(map, wasm, test_id, node)?)
}

/// Import one executed run and its map into `db` and return a JSON receipt.
pub fn record(db: &Path, map: &Map, o: ExecOutcome) -> Result<Value> {
    let mut store = Store::open(db)?;
    let map_id = store.import_map_and_run(map, &o.run)?;
    let summary = Store::read_only(db)?.summary(&map_id)?;
    Ok(json!({"map_id": map_id, "run_id": o.run.run_id, "test_id": o.run.test_id, "passed": o.run.passed,
        "complete": o.run.complete, "ret": o.ret, "trap": o.trap, "stdout": o.stdout,
        "sites_hit": o.run.hits.iter().filter(|h| **h > 0).count(), "sites": o.run.hits.len(), "summary": summary}))
}

#[cfg(test)]
mod watchdog_tests {
    use super::*;
    use std::time::{Duration,Instant};
    fn node(script:&str)->Command {
        let mut c=Command::new("node");c.arg("-e").arg(script).env_remove("NODE_OPTIONS");c
    }
    #[test] fn stalled_host_and_full_input_pipe_are_bounded(){
        let start=Instant::now();
        let err=bounded_child(node("setInterval(()=>{},1000)"),vec![0;1024*1024],Duration::from_millis(500)).unwrap_err();
        assert!(err.to_string().contains("deadline"),"{err}");
        assert!(start.elapsed()<Duration::from_secs(5));
    }
    #[test] fn concurrent_pipes_and_output_cap(){
        let script="process.stdin.resume(); process.stdin.on('end',()=>{process.stderr.write('diagnostic');process.stdout.write('ok')});";
        assert_eq!(bounded_child(node(script),vec![0;1024*1024],Duration::from_secs(5)).unwrap(),b"ok");
        let script="process.stdin.resume();process.stdin.on('end',()=>{process.stdout.write('x'.repeat(20*1024*1024))});";
        assert!(bounded_child(node(script),vec![],Duration::from_secs(5)).is_err());
        let script="process.stdin.resume();process.stdin.on('end',()=>{process.stderr.write('x'.repeat(65537))});";
        assert!(bounded_child(node(script),vec![],Duration::from_secs(5)).is_err());
    }
}
