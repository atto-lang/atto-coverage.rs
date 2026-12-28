//! Compiler-instrumented guests (fixtures are real `attoc --coverage=full`
//! output from atto-source.rs) executed by `atto coverage run`.

use std::path::{Path, PathBuf};

use atto_coverage::{exec, Map, Store};

fn fx(n: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(n) }
fn map(n: &str) -> Map { serde_json::from_str(&std::fs::read_to_string(fx(n)).unwrap()).unwrap() }
fn db(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("atto-cov-{tag}-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}
fn node_available() -> bool {
    std::process::Command::new("node").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

#[test]
fn full_coverage_passes_the_declared_site_gate() {
    assert!(node_available(),"Node required for coverage runner qualification");
    let d = db("full");
    let r = exec::run_and_record(&d, &map("full.map.json"), &fx("full.wasm"), "sign-all-arms", "node").unwrap();
    assert_eq!(r["passed"], true);
    assert_eq!(r["sites_hit"], r["sites"]);
    assert_eq!(r["summary"]["declared_sites_gate"], true, "{r}");
    assert_eq!(r["summary"]["g8_certified"], false, "a declared-site gate is never G8 certification");
}

#[test]
fn partial_coverage_fails_and_names_the_uncovered_sites() {
    assert!(node_available(),"Node required for coverage runner qualification");
    let d = db("pay");
    let r = exec::run_and_record(&d, &map("pay.map.json"), &fx("pay.wasm"), "pay-main", "node").unwrap();
    assert_eq!(r["stdout"], "127\n");
    assert_eq!(r["summary"]["declared_sites_gate"], false);
    let s = Store::read_only(&d).unwrap();
    let ids: Vec<String> = s.uncovered(r["map_id"].as_str().unwrap(), -1, 100).unwrap()
        .iter().map(|u| u["semantic_id"].as_str().unwrap().to_string()).collect();
    // never reached: apply_discount's fall-through and implicit else, and both early-return arms of charge
    // (branch sites are positioned at the condition, like AttoIndex guards)
    for want in ["src/pay.atto::apply_discount/1@9:3#region", "src/pay.atto::apply_discount/1@6:3#branch.else-implicit",
                 "src/pay.atto::charge/2@22:13#branch.arm0", "src/pay.atto::charge/2@24:18#branch.arm1",
                 "src/pay.atto::charge/2@23:5#region", "src/pay.atto::charge/2@25:5#region"] {
        assert!(ids.iter().any(|i| i == want), "missing {want} in {ids:?}");
    }
    // the taken else arm is covered
    assert!(!ids.iter().any(|i| i.contains("charge/2@21") && i.ends_with("#branch.else")), "{ids:?}");
}

#[test]
fn evidence_is_bound_to_the_exact_artifact() {
    assert!(node_available(),"Node required for coverage runner qualification");
    let tampered = std::env::temp_dir().join(format!("atto-cov-tampered-{}.wasm", std::process::id()));
    let mut b = std::fs::read(fx("pay.wasm")).unwrap();
    b.extend_from_slice(&[0, 4, b'x', b'x', b'x', 0]); // valid custom section, different bytes
    std::fs::write(&tampered, b).unwrap();
    let e = exec::execute(&map("pay.map.json"), &tampered, "t", "node").err().unwrap().to_string();
    assert!(e.contains("artifact mismatch"), "{e}");
    // a map for a different artifact is refused too
    let e = exec::execute(&map("full.map.json"), &fx("pay.wasm"), "t", "node").err().unwrap().to_string();
    assert!(e.contains("artifact mismatch"), "{e}");
    let _ = std::fs::remove_file(&tampered);
}

#[test]
fn unsuccessful_runner_never_supplies_eligible_evidence(){
    let e=exec::execute(&map("pay.map.json"),&fx("pay.wasm"),"t","no-such-atto-node-executable").err().unwrap();
    assert!(!e.to_string().is_empty());
}

#[test]
fn source_pilot_rejects_invalid_unit_before_compilation() {
    let d = db("source-pilot-invalid-unit");
    for unit in ["", "/a.atto", "../a.atto", "a//b.atto", "a\\b.atto", "a.txt"] {
        let e = exec::compile_and_record(&d, Path::new("missing.atto"), unit, "test",
            Path::new("missing-compiler"), "node").err().unwrap().to_string();
        assert!(e.contains("canonical relative"), "{unit}: {e}");
        assert!(!d.exists());
    }
}

#[test]
fn source_pilot_rejects_missing_compiler_without_evidence() {
    let d = db("source-pilot-missing-compiler");
    assert!(exec::compile_and_record(&d, Path::new("missing.atto"), "a.atto", "test",
        Path::new("missing-compiler-atto-coverage"), "node").is_err());
    assert!(!d.exists());
}

#[test]
#[ignore = "requires explicit candidate attoc and Node; run with --ignored"]
fn source_pilot_compiles_and_executes_real_guest() {
    let compiler = std::env::var_os("ATTO_COVERAGE_TEST_COMPILER")
        .expect("set ATTO_COVERAGE_TEST_COMPILER to the actual #897 compiler");
    let d = db("source-pilot-real-compiler");
    let input = d.with_extension("atto");
    std::fs::write(&input, "fnc main(): int { return 42; }\n").unwrap();
    let result = exec::compile_and_record(&d, &input, "src/main.atto", "real-compiler",
        Path::new(&compiler), "node");
    let _ = std::fs::remove_file(&input);
    let r = result.unwrap();
    assert_eq!(r["ret"], "42");
    assert_eq!(r["passed"], true);
    assert_eq!(r["complete"], true);
    assert_eq!(r["summary"]["g8_certified"], false);
    assert!(r["sites_hit"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_file(&d);
}

#[test]
fn error_and_cleanup_hooks_are_recorded_from_a_guest_that_prints_strings() {
    assert!(node_available(),"Node required for coverage runner qualification");
    let d = db("errors");
    let r = exec::run_and_record(&d, &map("errors.map.json"), &fx("errors.wasm"), "errors-main", "node").unwrap();
    assert_eq!((r["passed"].clone(), r["ret"].clone()), (true.into(), "43".into()), "{r}");
    assert_eq!(r["stdout"], "cleanup\nfinally\nfinally\nquiet\n");
    let kinds = r["summary"]["kinds"].as_array().unwrap();
    let of = |k: &str| kinds.iter().find(|x| x["kind"] == k).map(|x| (x["covered"].clone(), x["total"].clone())).unwrap();
    // quiet() registers a recover and a catch that never run.
    assert_eq!(of("error"), (4.into(), 6.into()), "{r}");
    assert_eq!(of("cleanup"), (3.into(), 3.into()), "{r}");
    let _ = std::fs::remove_file(&d);
}

#[test]
fn actor_counters_are_added_across_instances() {
    assert!(node_available(),"Node required for coverage runner qualification");
    let m = map("actors.map.json");
    let o = exec::execute(&m, &fx("actors.wasm"), "actors-main", "node").unwrap();
    assert!(o.run.passed, "{:?}", o.trap);
    // Each instance has its own state: only a's second message is doubled.
    assert_eq!(o.stdout, "5\n12\n7\n");
    let receive = m.sites.iter().position(|s| s.kind == "function" && s.symbol.starts_with("Doubler.receive")).unwrap();
    assert_eq!(o.run.hits[receive], 3, "two messages to a plus one to b");
}
