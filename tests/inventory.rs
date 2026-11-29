use atto_coverage::{Build, Map, Site};
use atto_coverage::inventory::Inventory;
use atto_coverage_runtime::Counter;

fn site(id: &str, kind: &str, line: u32) -> Site {
    Site { semantic_id:id.into(), kind:kind.into(), symbol:"save".into(),
        file:"save.atto".into(), line, column:1 }
}
fn inventory() -> Inventory {
    Inventory { version:1, source_tree:"source-tree".into(),
        compiler_sha256:"b".repeat(64), config_sha256:"c".repeat(64),
        static_manifest_sha256:None, backend:"llvm".into(), target:"linux".into(),
        sites:vec![site("save/return","region",5),site("save/write/err","error",4),
            site("save/cleanup/err","cleanup",3),site("save/cleanup/ok","cleanup",3)] }
}
fn lowered(i:&Inventory) -> Map {
    Map { version:1, build:Build { source_tree:i.source_tree.clone(),
        artifact_sha256:"a".repeat(64), compiler_sha256:i.compiler_sha256.clone(),
        config_sha256:i.config_sha256.clone(),static_manifest_sha256:i.static_manifest_sha256.clone(),
        backend:i.backend.clone(),target:i.target.clone() },
        sites:i.plan().unwrap().into_iter().map(|p|p.site).collect() }
}

#[test]
fn canonical_ordinals_ignore_ir_visitation_order() {
    let mut i=inventory();
    let a=i.plan().unwrap();
    i.sites.reverse();
    let b=i.plan().unwrap();
    assert_eq!(serde_json::to_value(a).unwrap(),serde_json::to_value(b).unwrap());
    assert_eq!(i.verify_lowered_map(&lowered(&i)).unwrap(),lowered(&i).id().unwrap());
}
#[test]
fn removed_error_or_cleanup_edge_rejected() {
    let i=inventory();
    for kind in ["error","cleanup"] {
        let mut m=lowered(&i);
        m.sites.retain(|s|s.kind!=kind);
        assert!(i.verify_lowered_map(&m).is_err());
    }
}
#[test]
fn wrong_ordinals_and_substituted_metadata_rejected() {
    let i=inventory();
    let mut m=lowered(&i); m.sites.swap(0,1);
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.sites[0].kind="region".into();
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.sites[0].line+=1;
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.sites.push(site("extra","region",6));
    assert!(i.verify_lowered_map(&m).is_err());
}
#[test]
fn identity_and_invalid_inventory_fail_closed() {
    let i=inventory();
    let mut m=lowered(&i); m.build.backend="forge".into();
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.build.config_sha256="d".repeat(64);
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.build.source_tree="other".into();
    assert!(i.verify_lowered_map(&m).is_err());
    let mut m=lowered(&i); m.build.artifact_sha256="bad".into();
    assert!(i.verify_lowered_map(&m).is_err());
    let mut q=i.clone(); q.sites.push(q.sites[0].clone()); assert!(q.plan().is_err());
    let mut q=i.clone(); q.sites.clear(); assert!(q.plan().is_err());
    let mut q=i; q.version=2; assert!(q.plan().is_err());
}

// A reference producer simulation, not an Atto compiler backend.
#[test]
fn reference_producer_distinguishes_success_and_error_cleanup() {
    let i=inventory();
    let plan=i.plan().unwrap();
    let bank:[Counter;4]=std::array::from_fn(|_|Counter::new());
    let hit=|id:&str| {
        let ordinal=plan.iter().find(|p|p.site.semantic_id==id).unwrap().ordinal;
        bank[ordinal as usize].hit();
    };
    let save=|fail:bool| -> Result<u32,()> {
        if fail {
            hit("save/write/err");
            hit("save/cleanup/err");
            return Err(());
        }
        hit("save/cleanup/ok");
        hit("save/return");
        Ok(42)
    };
    assert_eq!(save(false),Ok(42));
    assert_eq!(bank.iter().map(|c|c.snapshot_after_quiescence().unwrap()).collect::<Vec<_>>(),vec![0,1,1,0]);
    assert_eq!(save(true),Err(()));
    assert_eq!(bank.iter().map(|c|c.snapshot_after_quiescence().unwrap()).collect::<Vec<_>>(),vec![1,1,1,1]);
}

#[test]
fn index_manifest_is_bound_to_independent_inventory() {
    let mut i=inventory();
    let legacy=lowered(&i);
    let json=serde_json::to_value(&i).unwrap();
    assert!(json.get("static_manifest_sha256").is_none());
    assert!(serde_json::from_value::<Inventory>(json).unwrap().verify_lowered_map(&legacy).is_ok());
    i.static_manifest_sha256=Some("d".repeat(64));
    let linked=lowered(&i);
    assert!(i.verify_lowered_map(&linked).is_ok());
    assert_ne!(legacy.id().unwrap(),linked.id().unwrap());
    assert!(i.verify_lowered_map(&legacy).is_err());
    assert!(inventory().verify_lowered_map(&linked).is_err());
    let mut wrong=linked.clone();
    wrong.build.static_manifest_sha256=Some("e".repeat(64));
    assert!(i.verify_lowered_map(&wrong).is_err());
    i.static_manifest_sha256=Some("bad".into());
    assert!(i.plan().is_err());
}
