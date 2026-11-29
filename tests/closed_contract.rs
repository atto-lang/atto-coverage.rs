use atto_coverage::{closed_contract,Map,Store};
use sha2::{Digest,Sha256};
use std::path::Path;
#[test]
fn closed_contract_real_guest_records_match_and_failure(){
    let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut map:Map=serde_json::from_slice(&std::fs::read(root.join("pay.map.json")).unwrap()).unwrap();
    // Synthetic tree identity for this fixture test, not repository membership.
    map.build.source_tree="a".repeat(40);
    let dir=std::env::temp_dir().join(format!("atto-closed-contract-{}",std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let suite=dir.join("suite.json");
    let db=dir.join("runtime.sqlite");
    let _=std::fs::remove_file(&db);
    // Independent oracle from pay.atto: 120 + 12 - 5 = 127, main returns 0.
    let make=|ret:&str,stdout:&str,sites:Vec<&str>|serde_json::to_vec(&serde_json::json!({
        "schema":"atto-closed-artifact-contract-v1","map_id":map.id().unwrap(),
        "artifact_sha256":map.build.artifact_sha256,"source_tree":map.build.source_tree,
        "tests":[{"test_id":"pay","expected_return":ret,
            "expected_stdout":stdout,"required_hit_sites":sites}]
    })).unwrap();
    let good=make("0","127\n",vec!["src/pay.atto::calculate_tax/1@1:5#function"]);
    std::fs::write(&suite,&good).unwrap();
    let pin=format!("{:x}",Sha256::digest(&good));
    assert!(closed_contract::policy(&map,&suite,&"0".repeat(64)).is_err());
    assert!(closed_contract::run(&db,&map,&root.join("pay.wasm"),&suite,&"0".repeat(64),"pay","node").is_err());
    assert!(!db.exists());
    let p=closed_contract::policy(&map,&suite,&pin).unwrap();
    let r=closed_contract::run(&db,&map,&root.join("pay.wasm"),&suite,&pin,"pay","node").unwrap();
    assert_eq!(r["contract_passed"],true);
    assert_eq!(Store::read_only(&db).unwrap().review_bound_receipts(&p).unwrap()["declared_inventory_match"],true);
    let bad=make("0","wrong",vec![]);
    std::fs::write(&suite,&bad).unwrap();
    assert!(closed_contract::policy(&map,&suite,&pin).is_err());
    let badpin=format!("{:x}",Sha256::digest(&bad));
    let bad_db=dir.join("wrong.sqlite");
    let _=std::fs::remove_file(&bad_db);
    let r=closed_contract::run(&bad_db,&map,&root.join("pay.wasm"),&suite,&badpin,"pay","node").unwrap();
    assert_eq!(r["contract_passed"],false);
    assert_eq!(r["receipt"]["run"]["passed"],false);
    let wrong=closed_contract::policy(&map,&suite,&badpin).unwrap();
    assert_eq!(Store::read_only(&bad_db).unwrap().review_bound_receipts(&wrong).unwrap()["declared_inventory_match"],false);
    for (i,bytes) in [make("1","127\n",vec![]),
        make("0","127\n",vec!["src/pay.atto::charge/2@23:5#region"])].into_iter().enumerate(){
        std::fs::write(&suite,&bytes).unwrap();
        let pin=format!("{:x}",Sha256::digest(&bytes));
        let db=dir.join(format!("negative-{i}.sqlite"));
        let _=std::fs::remove_file(&db);
        let report=closed_contract::run(&db,&map,&root.join("pay.wasm"),&suite,&pin,"pay","node").unwrap();
        assert_eq!(report["contract_passed"],false);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
