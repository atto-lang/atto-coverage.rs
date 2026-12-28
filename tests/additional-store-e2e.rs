//! Additional Store/Map tests: validation boundaries, idempotent import,
//! and fail-closed handling of malformed build identities.
use atto_coverage::{Build, Map, Run, Site, Store};

fn build() -> Build {
    Build {
        source_tree: "tree-e2e".into(),
        artifact_sha256: "a".repeat(64),
        compiler_sha256: "b".repeat(64),
        config_sha256: "c".repeat(64),
        static_manifest_sha256: None,
        backend: "llvm".into(),
        target: "linux".into(),
    }
}
fn map() -> Map {
    Map {
        version: 1,
        build: build(),
        sites: vec![
            Site {
                semantic_id: "s0".into(),
                kind: "region".into(),
                symbol: "f".into(),
                file: "f.atto".into(),
                line: 1,
                column: 1,
            },
            Site {
                semantic_id: "s1".into(),
                kind: "branch".into(),
                symbol: "f".into(),
                file: "f.atto".into(),
                line: 2,
                column: 1,
            },
        ],
    }
}

#[test]
fn map_validation_rejects_uppercase_and_short_digests() {
    let mut m = map();
    m.build.artifact_sha256 = "A".repeat(64);
    assert!(
        m.validate().is_err(),
        "uppercase hex digest must be rejected"
    );
    m.build.artifact_sha256 = "a".repeat(63);
    assert!(m.validate().is_err(), "short digest must be rejected");
    m.build.artifact_sha256 = "a".repeat(64);
    assert!(m.validate().is_ok());
}

#[test]
fn map_validation_rejects_duplicate_sites_and_bad_kinds() {
    let mut m = map();
    m.sites[1].semantic_id = "s0".into();
    assert!(m.validate().is_err(), "duplicate semantic_id");
    let mut m = map();
    m.sites[0].kind = "mystery".into();
    assert!(m.validate().is_err(), "unknown site kind");
    let mut m = map();
    m.sites.clear();
    assert!(m.validate().is_err(), "empty map");
}

#[test]
fn store_import_is_idempotent_and_run_hits_drive_uncovered() {
    let mut db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let id = db.import_map(&map()).unwrap();
    assert_eq!(
        db.import_map(&map()).unwrap(),
        id,
        "re-import must return the same id"
    );
    let run = Run {
        version: 1,
        run_id: "r1".into(),
        map_id: id.clone(),
        test_id: "r1".into(),
        complete: true,
        passed: true,
        lost_events: 0,
        hits: vec![1, 0],
        assertions: vec![],
    };
    db.import_run(&run).unwrap();
    db.import_run(&run).unwrap();
    let uncovered: Vec<_> = db.uncovered(&id, -1, 100).unwrap();
    assert_eq!(uncovered.len(), 1);
    assert_eq!(uncovered[0]["semantic_id"], "s1");
    assert_eq!(
        db.summary(&id).unwrap()["runs"],
        1,
        "duplicate run must not double-count"
    );
}

#[test]
fn map_id_is_stable_for_identical_content() {
    assert_eq!(map().id().unwrap(), map().id().unwrap());
    let mut other = map();
    other.sites[0].line = 99;
    assert_ne!(map().id().unwrap(), other.id().unwrap());
}
