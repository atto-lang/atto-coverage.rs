use atto_coverage::{Build, Map, Run, Site, Store};
use std::path::Path;

fn map() -> Map {
    Map { version:1, build:Build{source_tree:"tree-1".into(),artifact_sha256:"a".repeat(64),
        compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),static_manifest_sha256:None,backend:"llvm".into(),target:"linux".into()},
        sites: ["region","error"].iter().enumerate().map(|(i,k)| Site{semantic_id:format!("s{i}"),
            kind:k.to_string(),symbol:"f".into(),file:"f.atto".into(),line:i as u32+1,column:1}).collect() }
}
fn run(id:&str,map:&str,hits:Vec<u32>)->Run {
    Run{version:1,run_id:id.into(),map_id:map.into(),test_id:id.into(),complete:true,passed:true,lost_events:0,hits,assertions:vec![]}
}
#[test]
fn aggregate_and_deduplicate() {
    let mut db=Store::open(Path::new(":memory:")).unwrap();
    let m=map(); let id=db.import_map(&m).unwrap();
    assert_eq!(db.import_map(&m).unwrap(),id);
    assert_eq!(db.summary(&id).unwrap()["declared_sites_gate"],false);
    let r=run("ok",&id,vec![1,0]);
    db.import_run(&r).unwrap(); db.import_run(&r).unwrap();
    assert_eq!(db.uncovered(&id,-1,100).unwrap()[0]["semantic_id"],"s1");
    assert_eq!(db.summary(&id).unwrap()["runs"],1);
    db.import_run(&run("err",&id,vec![0,1])).unwrap();
    assert_eq!(db.summary(&id).unwrap()["declared_sites_gate"],true);
    assert_eq!(db.tests_for(&id,"s1","",100).unwrap(),vec!["err".to_string()]);
    assert_eq!(db.summary(&id).unwrap()["g8_certified"],false);
}
#[test]
fn fail_closed_on_stale_loss_conflict_and_failure() {
    let mut db=Store::open(Path::new(":memory:")).unwrap();
    let id=db.import_map(&map()).unwrap();
    assert!(db.import_run(&run("unknown",&"d".repeat(64),vec![1,1])).is_err());
    assert!(db.import_run(&run("wrong",&id,vec![1])).is_err());
    assert!(db.import_run(&run("overflow",&id,vec![1,u32::MAX])).is_err());
    db.import_run(&run("same",&id,vec![1,0])).unwrap();
    assert!(db.import_run(&run("same",&id,vec![1,1])).is_err());
    let mut r=run("fail",&id,vec![0,1]); r.passed=false;
    db.import_run(&r).unwrap();
    assert_eq!(db.summary(&id).unwrap()["covered"],1);
    assert_eq!(db.summary(&id).unwrap()["declared_sites_gate"],false);
    let mut m=map(); m.build.artifact_sha256="e".repeat(64);
    let next=db.import_map(&m).unwrap();
    assert_ne!(id,next);
    assert_eq!(db.summary(&next).unwrap()["covered"],0);
}
#[test]
fn invalid_map_and_incomplete_run() {
    let mut db=Store::open(Path::new(":memory:")).unwrap();
    let mut m=map(); m.sites[1].semantic_id=m.sites[0].semantic_id.clone();
    assert!(db.import_map(&m).is_err());
    m.sites.clear(); assert!(db.import_map(&m).is_err());
    let id=db.import_map(&map()).unwrap();
    let mut r=run("lost",&id,vec![1,1]); r.complete=false; r.lost_events=1;
    db.import_run(&r).unwrap();
    assert_eq!(db.summary(&id).unwrap()["covered"],0);
    assert!(db.uncovered(&id,-1,0).is_err());
}
#[test]
fn counter_concurrency() {
    use atto_coverage_runtime::Counter;
    let c=Counter::new();
    std::thread::scope(|s| {
        for _ in 0..4 { s.spawn(|| { for _ in 0..1000 { c.hit(); } }); }
    });
    assert_eq!(c.snapshot_after_quiescence(),Some(4000));
}

#[test]
fn static_manifest_binding_changes_map_identity_and_validates() {
    let mut m=map(); let old=m.id().unwrap();
    m.build.static_manifest_sha256=Some("f".repeat(64));
    assert_ne!(old,m.id().unwrap());
    m.build.static_manifest_sha256=Some("bad".into());
    assert!(m.id().is_err());
}
/// Map and failing receipt written by atto-source.java for tests/fixtures/java.atto.
#[test]
fn a_java_map_without_positions_is_accepted_and_reported_as_unknown() {
    let map: Map = serde_json::from_str(include_str!("fixtures/java.map.json")).unwrap();
    let run: Run = serde_json::from_str(include_str!("fixtures/java.run.json")).unwrap();
    let mut db = Store::open(Path::new(":memory:")).unwrap();
    // Java computed the same map identity from its own bytes.
    assert_eq!(db.import_map(&map).unwrap(), run.map_id);
    db.import_run(&run).unwrap();
    let gaps = db.uncovered(&run.map_id, -1, 100).unwrap();
    assert_eq!(gaps.len(), map.sites.len(), "a failed run proves nothing covered");
    assert!(gaps.iter().all(|g| g["line"].is_null() && g["column"].is_null()));
    let ranked = db.fault_localization(&run.map_id, atto_coverage::localize::Formula::Ochiai, 10).unwrap();
    assert!(ranked.to_string().contains("\"line\":null"), "{ranked}");
}
#[test]
fn half_a_position_is_rejected() {
    for (line, column) in [(0, 1), (1, 0)] {
        let mut m = map(); m.sites[0].line = line; m.sites[0].column = column;
        assert!(m.validate().is_err());
    }
}
