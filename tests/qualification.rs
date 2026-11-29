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
        required_assertions:vec![],
    };
    (db, policy)
}
fn receipt(p: &QualificationPolicy, id: &str, test: &str, hits: Vec<u32>) -> Run {
    Run { version:1, run_id:id.into(), map_id:p.map_id.clone(), test_id:test.into(),
        complete:true, passed:true, lost_events:0, hits, assertions:vec![] }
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

#[test]
fn semantic_gate_requires_same_test_site_contract() {
    use atto_coverage::Assertion;
    use atto_coverage::qualification::RequiredAssertion;
    let (mut db,mut p)=fixture();
    p.required_assertions=vec![
        RequiredAssertion{semantic_id:"s1".into(),test_id:"disk-full".into(),contract_id:"correct-error".into()},
        RequiredAssertion{semantic_id:"s2".into(),test_id:"disk-full".into(),contract_id:"released".into()},
    ];
    let mut ok=receipt(&p,"r1","ok",vec![1,0,1]);
    ok.assertions.push(Assertion{ordinal:2,contract_id:"released".into(),passed:true});
    db.import_run(&ok).unwrap();
    let mut err=receipt(&p,"r2","disk-full",vec![0,1,1]);
    err.assertions.push(Assertion{ordinal:1,contract_id:"correct-error".into(),passed:true});
    db.import_run(&err).unwrap();
    let v=db.qualify(&p).unwrap();
    assert_eq!(v["policy_gate"],true);
    assert_eq!(v["semantic_gate"],false);
    assert_eq!(v["missing_assertions"].as_array().unwrap().len(),1);
    // An assertion from another test cannot fulfill the required contract.
    p.required_assertions[1].test_id="ok".into();
    assert_eq!(db.qualify(&p).unwrap()["semantic_gate"],true);
    p.required_assertions.pop();
    assert_eq!(db.qualify(&p).unwrap()["semantic_gate"],false);
}
#[test]
fn assertion_import_rejects_unhit_duplicate_and_contradictory_receipts(){
    use atto_coverage::Assertion;
    let (mut db,p)=fixture();
    let mut r=receipt(&p,"r","ok",vec![1,0,1]);
    r.assertions.push(Assertion{ordinal:1,contract_id:"error".into(),passed:true});
    assert!(db.import_run(&r).is_err());
    r.assertions[0].ordinal=2;
    r.assertions[0].passed=false;
    assert!(db.import_run(&r).is_err());
    r.assertions[0].passed=true;
    r.assertions.push(r.assertions[0].clone());
    assert!(db.import_run(&r).is_err());
    r.assertions.pop();
    db.import_run(&r).unwrap();
    db.import_run(&r).unwrap();
    r.assertions[0].contract_id="different".into();
    assert!(db.import_run(&r).is_err());
}
