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


#[test]
fn scalar_contract_binds_ordered_inputs(){
    use atto_coverage::{Build,Site};
    // Synthetic ()/i64 Wasm fixture: main(i64,i64)->i64 subtracts inputs.
    let mut wasm=vec![0,97,115,109,1,0,0,0,
        1,7,1,96,2,126,126,1,126,3,2,1,0,6,6,1,126,0,66,1,11,
        7,23,2,4,109,97,105,110,0,0,12,95,95,97,116,116,111,95,99,111,118,95,48,3,0,
        10,9,1,7,0,32,0,32,1,125,11];
    let dir=std::env::temp_dir().join(format!("atto-scalar-contract-{}",std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let artifact=dir.join("guest.wasm");
    std::fs::write(&artifact,&wasm).unwrap();
    let map=Map{version:1,build:Build{source_tree:"a".repeat(40),artifact_sha256:format!("{:x}",Sha256::digest(&wasm)),
        compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),static_manifest_sha256:None,
        backend:"synthetic".into(),target:"wasm".into()},sites:vec![Site{semantic_id:"main".into(),
        kind:"function".into(),symbol:"main".into(),file:"fixture.atto".into(),line:1,column:1}]};
    let suite=dir.join("suite.json");
    let make=|inputs:Vec<&str>,ret:&str|serde_json::to_vec(&serde_json::json!({
        "schema":"atto-scalar-artifact-contract-v2","map_id":map.id().unwrap(),
        "artifact_sha256":map.build.artifact_sha256,"source_tree":map.build.source_tree,
        "tests":[{"test_id":"subtract","inputs_i64":inputs,"expected_return":ret,
            "expected_stdout":"","required_hit_sites":["main"]}]
    })).unwrap();
    let mut previous=None;
    for (i,(inputs,ret,pass)) in [(vec!["42","21"],"21",true),(vec!["21","42"],"21",false)].into_iter().enumerate(){
        let bytes=make(inputs,ret);
        std::fs::write(&suite,&bytes).unwrap();
        let pin=format!("{:x}",Sha256::digest(&bytes));
        let policy=closed_contract::policy(&map,&suite,&pin).unwrap();
        let digest=policy.expected_tests[0].test_sha256.clone();
        if let Some(old)=previous.take(){assert_ne!(old,digest);}
        previous=Some(digest);
        let db=dir.join(format!("run-{i}.sqlite"));
        let _=std::fs::remove_file(&db);
        let r=closed_contract::run(&db,&map,&artifact,&suite,&pin,"subtract","node").unwrap();
        assert_eq!(r["contract_passed"],pass);
        assert_eq!(Store::read_only(&db).unwrap().review_bound_receipts(&policy).unwrap()["declared_inventory_match"],pass);
    }
    wasm.clear();
    std::fs::remove_dir_all(&dir).unwrap();
}
