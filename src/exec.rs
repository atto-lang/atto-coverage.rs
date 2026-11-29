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

fn hex(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

pub fn execute(map: &Map, wasm: &Path, test_id: &str, node: &str) -> Result<ExecOutcome> {
    const MAX_ARTIFACT:u64=128*1024*1024;
    let mut bytes=Vec::new();
    std::fs::File::open(wasm)?.take(MAX_ARTIFACT+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX_ARTIFACT{return Err("artifact exceeds 128 MiB".into());}
    let got = hex(&bytes);
    if got != map.build.artifact_sha256 {
        return Err(format!("artifact mismatch: map describes {} but {} is {}", map.build.artifact_sha256, wasm.display(), got).into());
    }
    let map_id = map.id()?;
    // The child consumes the same bytes we hashed, not a reopened filename.
    // No temporary script or guest path to replace between check and use.
    let mut child=Command::new(node).args(["--input-type=module","-e",RUNNER])
        .env_remove("NODE_OPTIONS")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let sent=child.stdin.take().ok_or("missing child stdin")?.write_all(&bytes);
    let out=child.wait_with_output()?;
    sent?;
    if !out.status.success(){return Err(format!("runner failed (exit {:?}); no evidence recorded",out.status.code()).into());}
    if out.stdout.len()>18*1024*1024+1{return Err("runner receipt budget exceeded".into());}
    let v:Value=serde_json::from_slice(&out.stdout)?;
    if v.get("unsupported").is_some(){return Err("unsupported runner import or export".into());}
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
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let run = Run {
        version: crate::VERSION,
        run_id: format!("{test_id}@{nanos}"),
        map_id,
        test_id: test_id.to_string(),
        complete: !saturated,
        passed: trap.is_none() && panic == 0,
        lost_events: if saturated { 1 } else { 0 },
        hits,
        assertions: Vec::new(), // No semantic assertions inferred from counter hits.
    };
    Ok(ExecOutcome { run, stdout: v["stdout"].as_str().unwrap_or("").to_string(), ret: v["ret"].as_str().map(str::to_string), trap })
}

/// Import map + run into `db` and return a JSON receipt.
pub fn run_and_record(db: &Path, map: &Map, wasm: &Path, test_id: &str, node: &str) -> Result<Value> {
    let o = execute(map, wasm, test_id, node)?;
    let mut store = Store::open(db)?;
    let map_id = store.import_map(map)?;
    store.import_run(&o.run)?;
    let summary = Store::read_only(db)?.summary(&map_id)?;
    Ok(json!({"map_id": map_id, "run_id": o.run.run_id, "test_id": o.run.test_id, "passed": o.run.passed,
        "complete": o.run.complete, "ret": o.ret, "trap": o.trap, "stdout": o.stdout,
        "sites_hit": o.run.hits.iter().filter(|h| **h > 0).count(), "sites": o.run.hits.len(), "summary": summary}))
}
