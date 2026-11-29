//! Spectrum-based fault localization over a real compiler map (tests/fixtures/pay.map.json,
//! emitted by `attoc --coverage=full`) with constructed passing/failing receipts.

use std::path::Path;

use atto_coverage::localize::{score, Formula};
use atto_coverage::{Map, Run, Store};

fn store() -> (Store, std::path::PathBuf, Map, String) {
    // Unique per test even when tests start within the same clock tick.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let db = std::env::temp_dir().join(format!("atto-cov-localize-{}-{n}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&db);
    let map: Map = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pay.map.json")).unwrap()).unwrap();
    let mut s = Store::open(&db).unwrap();
    let id = s.import_map(&map).unwrap();
    (s, db, map, id)
}

fn run(map: &Map, id: &str, run_id: &str, passed: bool, complete: bool, hit: &[usize]) -> Run {
    let mut hits = vec![0u32; map.sites.len()];
    for &i in hit { hits[i] = 1; }
    Run { version: 1, run_id: run_id.into(), map_id: id.into(), test_id: run_id.into(), complete, passed,
        lost_events: if complete { 0 } else { 1 }, hits, assertions: Vec::new() }
}

fn ordinal(map: &Map, needle: &str) -> usize {
    map.sites.iter().position(|s| s.semantic_id.contains(needle)).unwrap_or_else(|| panic!("no site {needle}"))
}

#[test]
fn site_executed_only_by_failing_runs_ranks_first() {
    let (mut s, db, map, id) = store();
    let common: Vec<usize> = (0..map.sites.len()).filter(|i| map.sites[*i].kind == "function").collect();
    let bug = ordinal(&map, "charge/2@24");          // the `balance < amount` arm
    let mut failing = common.clone(); failing.push(bug);
    s.import_run(&run(&map, &id, "fail-1", false, true, &failing)).unwrap();
    s.import_run(&run(&map, &id, "fail-2", false, true, &failing)).unwrap();
    for k in 0..3 { s.import_run(&run(&map, &id, &format!("pass-{k}"), true, true, &common)).unwrap(); }
    // An incomplete failing run must not be counted.
    s.import_run(&run(&map, &id, "lossy", false, false, &common)).unwrap();
    drop(s);
    let r = Store::read_only(&db).unwrap().fault_localization(&id, Formula::Ochiai, 20).unwrap();
    assert_eq!(r["evidence"], "INFERRED");
    assert_eq!(r["failing_runs"], 2);
    assert_eq!(r["passing_runs"], 3);
    assert_eq!(r["excluded_incomplete_runs"], 1);
    assert_eq!(r["sites"][0]["semantic_id"], map.sites[bug].semantic_id, "{r:#}");
    assert_eq!(r["sites"][0]["score"], 1.0);
    assert_eq!(r["functions"][0]["symbol"], "charge/2");
    // function entries were executed by everything: Ochiai = 2/sqrt(2*5)
    let f = r["sites"].as_array().unwrap().iter().find(|x| x["kind"] == "function").unwrap();
    assert!((f["score"].as_f64().unwrap() - 0.6325).abs() < 1e-4, "{f}");
    for formula in [Formula::Tarantula, Formula::DStar] {
        let r = Store::read_only(&db).unwrap().fault_localization(&id, formula, 20).unwrap();
        assert_eq!(r["sites"][0]["semantic_id"], map.sites[bug].semantic_id, "{formula:?}");
    }
    let _ = std::fs::remove_file(&db);
}

#[test]
fn formulas_match_hand_computation() {
    // e_f=2, e_p=1, F=4, P=5
    assert!((score(Formula::Ochiai, 2, 1, 4, 5).unwrap() - 2.0 / (4.0f64 * 3.0).sqrt()).abs() < 1e-12);
    assert!((score(Formula::Tarantula, 2, 1, 4, 5).unwrap() - (0.5 / (0.5 + 0.2))).abs() < 1e-12);
    assert!((score(Formula::DStar, 2, 1, 4, 5).unwrap() - 4.0 / 3.0).abs() < 1e-12);
    assert_eq!(score(Formula::Ochiai, 0, 7, 4, 5), None, "never executed by a failing run: no score");
    assert_eq!(score(Formula::DStar, 4, 0, 4, 5), Some(f64::MAX), "perfect separation ranks first");
}

#[test]
fn refuses_without_a_failing_run() {
    let (mut s, db, map, id) = store();
    s.import_run(&run(&map, &id, "pass", true, true, &[0])).unwrap();
    drop(s);
    let e = Store::read_only(&db).unwrap().fault_localization(&id, Formula::Ochiai, 10).err().unwrap().to_string();
    assert!(e.contains("failing run"), "{e}");
    let _ = std::fs::remove_file(&db);
}
