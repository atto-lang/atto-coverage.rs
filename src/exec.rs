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
use std::process::Command;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{Map, Result, Run, Store};

const RUNNER: &str = include_str!("../runner/run-wasm.mjs");

pub struct ExecOutcome { pub run: Run, pub stdout: String, pub ret: Option<String>, pub trap: Option<String> }

fn hex(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

pub fn execute(map: &Map, wasm: &Path, test_id: &str, node: &str) -> Result<ExecOutcome> {
    let bytes = std::fs::read(wasm)?;
    let got = hex(&bytes);
    if got != map.build.artifact_sha256 {
        return Err(format!("artifact mismatch: map describes {} but {} is {}", map.build.artifact_sha256, wasm.display(), got).into());
    }
    let map_id = map.id()?;
    let dir = std::env::temp_dir().join(format!("atto-coverage-run-{}-{}", std::process::id(), got));
    std::fs::create_dir_all(&dir)?;
    let script = dir.join("run-wasm.mjs");
    std::fs::write(&script, RUNNER)?;
    let out = Command::new(node).arg(&script).arg(wasm).output()
        .map_err(|e| format!("cannot run node '{node}': {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    let line = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(line.trim())
        .map_err(|e| format!("runner produced no result (exit {:?}): {e}; stderr: {}", out.status.code(), String::from_utf8_lossy(&out.stderr)))?;
    if let Some(u) = v.get("unsupported").and_then(Value::as_str) {
        return Err(format!("guest needs host import '{u}' that the coverage runner does not provide; no evidence recorded").into());
    }
    let counters: Vec<u64> = v["counters"].as_array().ok_or("runner output lacks counters")?
        .iter().map(|c| c.as_u64().ok_or("non-integer counter")).collect::<std::result::Result<_, _>>()?;
    if counters.len() != map.sites.len() {
        return Err(format!("guest exports {} counters but the map declares {} sites (wrong map for this artifact?)", counters.len(), map.sites.len()).into());
    }
    let saturated = counters.iter().any(|c| *c >= u32::MAX as u64);
    let hits: Vec<u32> = counters.iter().map(|c| (*c).min(u32::MAX as u64) as u32).collect();
    let trap = v["trap"].as_str().map(str::to_string);
    let panic = v["panic"].as_i64().unwrap_or(0);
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
