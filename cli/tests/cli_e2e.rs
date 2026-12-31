//! Runs the real `atto-coverage` binary the way a build script would: import a
//! map, run compiled Atto guests, and trust only the exit code of `gate`.
//! The guests in tests/fixtures are real instrumented compiler output.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_atto-coverage");

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("atto-coverage-cli-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap();
        Workspace(dir)
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
    fn db(&self) -> String {
        self.path("coverage.sqlite")
    }
    fn write(&self, name: &str, value: &Value) -> String {
        std::fs::write(self.0.join(name), value.to_string()).unwrap();
        self.path(name)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures").join(name).to_str().unwrap().to_owned()
}
fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).env_remove("ATTO_COVERAGE_NODE").stdin(Stdio::null()).output().unwrap()
}
fn ok(args: &[&str]) -> String {
    let out = run(args);
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}
fn ok_json(args: &[&str]) -> Value {
    serde_json::from_str(&ok(args)).unwrap()
}
/// Refused: exit 1 and a reason. Returns the reason.
fn refused(args: &[&str]) -> String {
    let out = run(args);
    let reason = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(1), "{args:?} was accepted: {}", String::from_utf8_lossy(&out.stdout));
    assert!(!reason.trim().is_empty(), "{args:?} gave no reason");
    reason
}

#[test]
fn gate_exit_code_follows_what_the_guest_really_executed() {
    let w = Workspace::new();
    let run_guest = |name: &str| {
        ok_json(&["run", &w.db(), &fixture(&format!("{name}.map.json")), &fixture(&format!("{name}.wasm")), "--test-id", name])
    };

    // Every actor message arrives in order, and every declared site is reached.
    let actors = run_guest("actors");
    assert_eq!(actors["stdout"], "5\n12\n7\n");
    ok(&["gate", &w.db(), actors["map_id"].as_str().unwrap()]);

    // This guest succeeds too, but leaves two raises and two regions unreached.
    let errors = run_guest("errors");
    assert_eq!((errors["passed"].clone(), errors["ret"].clone()), (json!(true), json!("43")));
    let id = errors["map_id"].as_str().unwrap();
    assert!(refused(&["gate", &w.db(), id]).contains("gate failed"));
    let summary = ok_json(&["summary", &w.db(), id]);
    assert_eq!(summary["total"].as_u64().unwrap() - summary["covered"].as_u64().unwrap(), 4);

    // One map's result never leaks into another's.
    ok(&["gate", &w.db(), actors["map_id"].as_str().unwrap()]);
}

/// A database holding one map, and a run that reached every site in it.
fn imported(w: &Workspace) -> (String, Value) {
    let id = ok(&["import-map", &w.db(), &fixture("full.map.json")]);
    let sites = ok_json(&["summary", &w.db(), &id])["total"].as_u64().unwrap() as usize;
    let run = json!({"version": 1, "run_id": "run-1", "map_id": id, "test_id": "test-1",
        "complete": true, "passed": true, "lost_events": 0, "hits": vec![1; sites]});
    (id, run)
}

#[test]
fn a_map_nobody_ran_does_not_pass() {
    let w = Workspace::new();
    let (id, _) = imported(&w);
    refused(&["gate", &w.db(), &id]);
}

#[test]
fn a_failed_or_incomplete_run_fails_the_gate_even_next_to_a_good_one() {
    for (field, value) in [("passed", json!(false)), ("complete", json!(false))] {
        let w = Workspace::new();
        let (id, good) = imported(&w);
        ok(&["import-run", &w.db(), &w.write("good.json", &good)]);
        ok(&["gate", &w.db(), &id]);
        let mut bad = good.clone();
        bad["run_id"] = json!("run-2");
        bad[field] = value;
        ok(&["import-run", &w.db(), &w.write("bad.json", &bad)]);
        assert!(refused(&["gate", &w.db(), &id]).contains("gate failed"), "{field}");
    }
}

#[test]
fn importing_twice_is_harmless_but_a_changed_run_is_refused() {
    let w = Workspace::new();
    let (id, run_doc) = imported(&w);
    assert_eq!(ok(&["import-map", &w.db(), &fixture("full.map.json")]), id, "the same map keeps its ID");
    let file = w.write("run.json", &run_doc);
    ok(&["import-run", &w.db(), &file]);
    ok(&["import-run", &w.db(), &file]);
    assert_eq!(ok_json(&["summary", &w.db(), &id])["runs"], 1);

    let mut changed = run_doc.clone();
    changed["hits"][0] = json!(2);
    assert!(refused(&["import-run", &w.db(), &w.write("changed.json", &changed)]).contains("conflicting run ID"));
}

#[test]
fn refused_runs_leave_the_database_as_it_was() {
    let w = Workspace::new();
    let (id, good) = imported(&w);
    let before = ok(&["summary", &w.db(), &id]);
    let mutate = |change: &dyn Fn(&mut Value)| {
        let mut run_doc = good.clone();
        change(&mut run_doc);
        w.write("bad.json", &run_doc)
    };
    for file in [
        mutate(&|r| r["lost_events"] = json!(1)),
        mutate(&|r| r["hits"][0] = json!(u32::MAX)),
        mutate(&|r| { r["hits"].as_array_mut().unwrap().pop(); }),
        mutate(&|r| r["map_id"] = json!("0".repeat(64))),
        mutate(&|r| r["version"] = json!(2)),
        mutate(&|r| r["hits"][0] = json!(-1)),
    ] {
        refused(&["import-run", &w.db(), &file]);
        assert_eq!(ok(&["summary", &w.db(), &id]), before);
    }
}

#[test]
fn a_guest_that_does_not_match_its_map_is_not_run() {
    let w = Workspace::new();
    let reason = refused(&["run", &w.db(), &fixture("full.map.json"), &fixture("pay.wasm")]);
    assert!(reason.contains("artifact mismatch"), "{reason}");
}

#[test]
fn reading_a_database_that_does_not_exist_fails_and_does_not_create_it() {
    let w = Workspace::new();
    for command in [&["list-maps"][..], &["summary", "x"], &["gate", "x"], &["localize", "x"]] {
        let db = w.db();
        let mut args = vec![command[0], &db];
        args.extend(&command[1..]);
        refused(&args);
        assert!(!Path::new(&db).exists(), "{command:?} created a database");
    }
}
