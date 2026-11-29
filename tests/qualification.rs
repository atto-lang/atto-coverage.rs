use atto_coverage::{Build, Map, Run, Site, Store};
use atto_coverage::qualification::QualificationPolicy;
use std::path::Path;

fn fixture() -> (Store, QualificationPolicy) {
    let mut db = Store::open(Path::new(":memory:")).unwrap();
    let map = Map {
        version: 1,
        build: Build {
            source_tree: "tree".into(), artifact_sha256: "a".repeat(64),
            compiler_sha256: "b".repeat(64), config_sha256: "c".repeat(64), static_manifest_sha256: None,
            backend: "llvm".into(), target: "linux".into(),
        },
        sites: ["region", "error", "cleanup"].iter().enumerate().map(|(i,k)| Site {
            semantic_id: format!("s{i}"), kind: k.to_string(), symbol: "save".into(),
            file: "save.atto".into(), line: i as u32 + 1, column: 1,
        }).collect(),
    };
    let map_id = db.import_map(&map).unwrap();
    let policy = QualificationPolicy {
        version: 1, map_id, expected_tests: vec!["ok".into(), "disk-full".into()],
        required_kinds: vec!["region".into(), "error".into(), "cleanup".into()],
    };
    (db, policy)
}
fn receipt(p: &QualificationPolicy, id: &str, test: &str, hits: Vec<u32>) -> Run {
    Run { version:1, run_id:id.into(), map_id:p.map_id.clone(), test_id:test.into(),
        complete:true, passed:true, lost_events:0, hits }
}
fn complete(db: &mut Store, p: &QualificationPolicy) {
    db.import_run(&receipt(p,"r1","ok",vec![1,0,1])).unwrap();
    db.import_run(&receipt(p,"r2","disk-full",vec![0,1,1])).unwrap();
}
#[test]
fn exact_suite_passes_without_claiming_certification() {
    let (mut db,p)=fixture();
    complete(&mut db,&p);
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["policy_gate"],true);
    assert_eq!(v["g8_certified"],false);
    assert_eq!(v["covered"],3);
}
#[test]
fn one_test_covering_everything_cannot_hide_missing_test() {
    let (mut db,p)=fixture();
    db.import_run(&receipt(&p,"r1","ok",vec![1,1,1])).unwrap();
    assert_eq!(db.summary(&p.map_id).unwrap()["declared_sites_gate"],true);
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["policy_gate"],false);
    assert_eq!(v["missing_tests"],serde_json::json!(["disk-full"]));
}
#[test]
fn missing_error_kind_and_uncovered_error_fail() {
    let (mut db,mut p)=fixture();
    db.import_run(&receipt(&p,"r1","ok",vec![1,0,1])).unwrap();
    db.import_run(&receipt(&p,"r2","disk-full",vec![1,0,1])).unwrap();
    assert_eq!(db.qualify(&p).unwrap()["policy_gate"],false);
    p.required_kinds.push("ownership".into());
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["missing_required_kinds"],serde_json::json!(["ownership"]));
}
#[test]
fn duplicates_unexpected_and_failed_receipts_are_rejected() {
    let (mut db,p)=fixture();
    complete(&mut db,&p);
    db.import_run(&receipt(&p,"extra","unknown",vec![1,1,1])).unwrap();
    let mut r=receipt(&p,"retry","disk-full",vec![1,1,1]); r.passed=false;
    db.import_run(&r).unwrap();
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["policy_gate"],false);
    assert_eq!(v["unexpected_tests"],serde_json::json!(["unknown"]));
    assert_eq!(v["invalid_or_duplicate_tests"],serde_json::json!(["disk-full"]));
}
#[test]
fn incomplete_receipt_cannot_qualify() {
    let (mut db,p)=fixture();
    db.import_run(&receipt(&p,"r1","ok",vec![1,0,1])).unwrap();
    let mut r=receipt(&p,"r2","disk-full",vec![0,1,1]); r.complete=false;
    db.import_run(&r).unwrap();
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["policy_gate"],false);
    assert_eq!(v["invalid_or_duplicate_tests"],serde_json::json!(["disk-full"]));
}
#[test]
fn invalid_policies_and_unknown_maps_fail_closed() {
    let (db,p)=fixture();
    let mut q=p.clone(); q.expected_tests.clear(); assert!(db.qualify(&q).is_err());
    let mut q=p.clone(); q.expected_tests.push("ok".into()); assert!(db.qualify(&q).is_err());
    let mut q=p.clone(); q.required_kinds.clear(); assert!(db.qualify(&q).is_err());
    let mut q=p.clone(); q.required_kinds.push("bogus".into()); assert!(db.qualify(&q).is_err());
    let mut q=p.clone(); q.required_kinds.push("error".into()); assert!(db.qualify(&q).is_err());
    let mut q=p.clone(); q.map_id="d".repeat(64); assert!(db.qualify(&q).is_err());
    let mut q=p; q.version=2; assert!(db.qualify(&q).is_err());
}
