use atto_coverage::{Build, Map, Run, Site, Store};
use std::path::Path;

#[test]
fn reordered_maps_do_not_inherit_ordinal_hits() {
    let mut db = Store::open(Path::new(":memory:")).unwrap();
    let mut map = Map {
        version: 1,
        build: Build {
            source_tree: "tree".into(), artifact_sha256: "a".repeat(64),
            compiler_sha256: "b".repeat(64), config_sha256: "c".repeat(64),
            static_manifest_sha256: None, backend: "llvm".into(), target: "linux".into(),
        },
        sites: ["a", "b"].iter().enumerate().map(|(i, id)| Site {
            semantic_id: (*id).into(), kind: "region".into(), symbol: "f".into(),
            file: "f.atto".into(), line: i as u32 + 1, column: 1,
        }).collect(),
    };
    let old = db.import_map(&map).unwrap();
    let run = Run { version: 1, run_id: "r1".into(), map_id: old.clone(),
        test_id: "t1".into(), complete: true, passed: true, lost_events: 0,
        hits: vec![1, 0], assertions: vec![] };
    db.import_run(&run).unwrap();
    map.sites.swap(0, 1);
    let new = db.import_map(&map).unwrap();
    assert_ne!(old, new);
    assert_eq!(db.summary(&new).unwrap()["covered"], 0);
    let mut conflict = run.clone();
    conflict.map_id = new.clone();
    assert!(db.import_run(&conflict).is_err());
    assert_eq!(db.summary(&new).unwrap()["runs"], 0);
    assert_eq!(db.tests_for(&old, "a", "", 10).unwrap(), vec!["t1".to_string()]);
    assert!(db.tests_for(&new, "b", "", 10).unwrap().is_empty());
}
