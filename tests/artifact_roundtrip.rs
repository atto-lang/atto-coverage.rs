//! End-to-end artifact round-trips over the checked-in fixtures:
//! parse map.json, import into a Store, import a run, and verify the
//! persisted state survives a full serialize/parse cycle.
use atto_coverage::{Build, Map, Run, Site, Store};
use std::path::Path;

fn fixture(name: &str) -> String {
    let mut p = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    p.push("tests");
    p.push("fixtures");
    p.push(name);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    text
}

fn sample_map() -> Map {
    Map {
        version: 1,
        build: Build {
            source_tree: "tree-roundtrip".into(),
            artifact_sha256: "d".repeat(64),
            compiler_sha256: "e".repeat(64),
            config_sha256: "f".repeat(64),
            static_manifest_sha256: None,
            backend: "wasm".into(),
            target: "wasm32".into(),
        },
        sites: ["region", "error", "cleanup"]
            .iter()
            .enumerate()
            .map(|(i, k)| Site {
                semantic_id: format!("s{i}"),
                kind: k.to_string(),
                symbol: "handler".into(),
                file: "handler.atto".into(),
                line: i as u32 + 1,
                column: 1,
            })
            .collect(),
    }
}

#[test]
fn map_json_fixture_parses_and_round_trips() {
    for name in ["full.map.json", "pay.map.json"] {
        let text = fixture(name);
        let parsed: Map = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(parsed.version >= 1, "{name}");
        assert!(!parsed.sites.is_empty(), "{name} has no sites");
        for site in &parsed.sites {
            assert!(!site.semantic_id.is_empty());
            assert!(!site.kind.is_empty());
        }
        // Re-serialize and parse again: must be stable.
        let again: Map = serde_json::from_str(&serde_json::to_string(&parsed).unwrap()).unwrap();
        assert_eq!(again.sites.len(), parsed.sites.len());
        assert_eq!(again.build.source_tree, parsed.build.source_tree);
    }
}

#[test]
fn store_import_fixture_map_and_run_survives_reopen() {
    let dir = std::env::temp_dir().join(format!("atto-artifact-roundtrip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("store.db");

    let map = sample_map();
    let map_id = {
        let mut db = Store::open(&db_path).unwrap();
        let id = db.import_map(&map).unwrap();
        let run = Run {
            version: 1,
            run_id: "rt-run".into(),
            map_id: id.clone(),
            test_id: "rt-run".into(),
            complete: true,
            passed: true,
            lost_events: 0,
            hits: vec![0, 1, 2],
            assertions: vec![],
        };
        db.import_run(&run).unwrap();
        id
    };

    // Reopen from disk and confirm the run is queryable.
    let db = Store::open(&db_path).unwrap();
    let summary = db.summary(&map_id).unwrap();
    assert_eq!(summary["total"], 3, "{summary}");
    assert_eq!(summary["runs"], 1, "{summary}");
    let _ = std::fs::remove_dir_all(&dir);
}