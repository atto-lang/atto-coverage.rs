//! Host-side, content-bound run receipts. Not producer authentication.
use crate::{deny,digest,sha256,Map,Result,Run,Store,VERSION};
use crate::qualification::QualificationPolicy;
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};

// Same portable grammar as atto-cli tools/pr_test_inventory.py.
pub(crate) fn portable_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:/-".contains(&b))
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub test_sha256:String,
    pub inventory_sha256:String,
    pub artifact_sha256:String,
}
impl Binding {
    pub(crate) fn validate(&self)->Result<()> {
        if [&self.test_sha256,&self.inventory_sha256,&self.artifact_sha256].iter().any(|s|!sha256(s)){
            return deny("invalid bound receipt digest");
        }
        Ok(())
    }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundRun { pub run:Run,pub binding:Binding }

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedTest {pub test_id:String,pub test_sha256:String}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundPolicy {
    pub version:u32,
    pub map_id:String,
    pub source_tree:String,
    pub inventory_sha256:String,
    pub artifact_sha256:String,
    pub expected_tests_sha256:String,
    pub expected_tests:Vec<ExpectedTest>,
}
/// Domain-separated, sorted test ID/content-hash projection. Distinct from
/// the external inventory digest, which may cover additional harness inputs.
pub fn expected_tests_digest(tests:&[ExpectedTest])->Result<String>{
    if tests.is_empty()||tests.len()>4096{return deny("invalid expected test count");}
    let mut ordered=BTreeMap::new();
    for t in tests{
        if !portable_id(&t.test_id)||!sha256(&t.test_sha256)
            ||ordered.insert(t.test_id.as_str(),t.test_sha256.as_str()).is_some(){
            return deny("invalid or duplicate expected test");
        }
    }
    let rows:Vec<_>=ordered.into_iter().collect();
    let mut hash=Sha256::new();
    hash.update(b"atto-bound-test-set-v1\n");
    hash.update(serde_json::to_vec(&rows)?);
    Ok(format!("{:x}",hash.finalize()))
}
impl Store {
    /// Separate structural receipt gate, not site/semantic qualification.
    /// Expected inventory must be independently established by the caller.
    pub fn review_bound_receipts(&self,p:&BoundPolicy)->Result<Value>{
        self.with_query_budget(|| {
            let tx=self.conn.unchecked_transaction()?;
            let report=self.review_bound_receipts_in(&tx,p)?;
            tx.commit()?;
            Ok(report)
        })
    }
    pub(crate) fn review_bound_receipts_in(&self,tx:&rusqlite::Transaction<'_>,p:&BoundPolicy)->Result<Value>{
        if p.version!=VERSION||!sha256(&p.map_id)||!sha256(&p.inventory_sha256)||!sha256(&p.artifact_sha256)
            ||!matches!(p.source_tree.len(),40|64)||!p.source_tree.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
            ||p.source_tree.bytes().all(|b|b==b'0')||p.expected_tests.is_empty()||p.expected_tests.len()>4096{
            return deny("invalid bound receipt policy");
        }
        if expected_tests_digest(&p.expected_tests)?!=p.expected_tests_sha256{
            return deny("expected test-set digest mismatch");
        }
        let mut expected=BTreeMap::new();
        for t in &p.expected_tests{
            if !portable_id(&t.test_id)||!sha256(&t.test_sha256)||expected.insert(t.test_id.as_str(),t.test_sha256.as_str()).is_some(){
                return deny("invalid or duplicate expected test");
            }
        }
        {
            let payload:String=tx.query_row("SELECT payload FROM cov_maps WHERE map_id=?1",[&p.map_id],|r|r.get(0))?;
            let map:Map=serde_json::from_str(&payload)?;
            if map.id()?!=p.map_id||map.build.source_tree!=p.source_tree||map.build.artifact_sha256!=p.artifact_sha256{
                return deny("pinned tree/map/artifact mismatch");
            }
            let mut observed:BTreeMap<String,Vec<&'static str>>=BTreeMap::new();
            let mut unexpected=BTreeSet::new();
            {
                let mut q=tx.prepare(include_str!("bound_receipt_rows.sql"))?;
                let mut rows=q.query([&p.map_id])?;
                let mut count=0usize;
                while let Some(row)=rows.next()?{
                    count+=1;
                    if count>16384{return deny("bound receipt budget exceeded");}
                    let test:String=row.get(0)?;
                    let run:String=row.get(1)?;
                    if !portable_id(&test)||!portable_id(&run){return deny("invalid stored test or run ID");}
                    let Some(want)=expected.get(test.as_str()) else {unexpected.insert(test);continue;};
                    let complete:i64=row.get(2)?;
                    let passed:i64=row.get(3)?;
                    let lost:String=row.get(4)?;
                    let test_hash:Option<String>=row.get(5)?;
                    let inventory:Option<String>=row.get(6)?;
                    let artifact:Option<String>=row.get(7)?;
                    let invalid_evidence:bool=row.get(8)?;
                    let status=if test_hash.is_none()||inventory.is_none()||artifact.is_none(){"unbound"}
                        else if test_hash.as_deref()!=Some(*want)||inventory.as_deref()!=Some(p.inventory_sha256.as_str())
                            ||artifact.as_deref()!=Some(p.artifact_sha256.as_str()){"identity_mismatch"}
                        else if complete!=1||passed!=1||lost!="0"||invalid_evidence{"invalid_execution"}
                        else {"declared_match"};
                    observed.entry(test).or_default().push(status);
                }
            }
            let mut tests=Vec::new();
            let mut all=unexpected.is_empty();
            for id in expected.keys(){
                let status=match observed.get(*id).map(Vec::as_slice){
                    None|Some([])=>"missing",
                    Some([s])=>*s,
                    Some(_)=>"duplicate",
                };
                all &= status=="declared_match";
                tests.push(json!({"test_id":id,"status":status}));
            }
            let report=json!({"schema":"atto-pr-bound-receipt-review-v1","map_id":p.map_id,"source_tree":p.source_tree,
                "inventory_sha256":p.inventory_sha256,"artifact_sha256":p.artifact_sha256,"expected_tests_sha256":p.expected_tests_sha256,"tests":tests,
                "unexpected_tests":unexpected,"declared_inventory_match":all,"g8_certified":false,
                "merge_eligible":false,"scope":"declared content bindings only; independent inventory completeness, producer authenticity and semantic/site qualification not established"});
            Ok(report)
        }
    }
    /// Evaluate both gates in one database snapshot. A declared policy match
    /// is not producer authentication, execution attestation, or merge authority.
    pub fn qualify_bound_semantic(&self,p:&CombinedPolicy)->Result<Value>{
        self.with_query_budget(||{
            let tx=self.conn.unchecked_transaction()?;
            let report=self.qualify_bound_semantic_in(&tx,p)?;
            tx.commit()?;
            Ok(report)
        })
    }
    pub(crate) fn qualify_bound_semantic_in(&self,tx:&rusqlite::Transaction<'_>,p:&CombinedPolicy)->Result<Value>{
        if p.version!=VERSION || p.bound.map_id!=p.semantic.map_id{
            return deny("combined policy version or map mismatch");
        }
        let bound_ids:BTreeSet<_>=p.bound.expected_tests.iter().map(|t|t.test_id.as_str()).collect();
        let semantic_ids:BTreeSet<_>=p.semantic.expected_tests.iter().map(String::as_str).collect();
        if bound_ids!=semantic_ids||bound_ids.len()!=p.bound.expected_tests.len()
            ||semantic_ids.len()!=p.semantic.expected_tests.len(){
            return deny("combined policy expected test mismatch");
        }
        let bound=self.review_bound_receipts_in(tx,&p.bound)?;
        // Check the normalized site inventory against the canonical map
        // before treating SQL observations as evidence for that map.
        let (payload,n,backend,target,tree):(String,i64,String,String,String)=tx.query_row(
            "SELECT payload,site_count,backend,target,source_tree FROM cov_maps WHERE map_id=?1",
            [&p.bound.map_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        if !(1..=100000).contains(&n){return deny("site inventory budget exceeded");}
        let map:crate::Map=serde_json::from_str(&payload)?;
        if map.id()?!=p.bound.map_id||n!=map.sites.len() as i64||n>100000||
            backend!=map.build.backend||target!=map.build.target||tree!=map.build.source_tree{
            return deny("canonical map metadata mismatch or site budget exceeded");
        }
        {
            let mut q=tx.prepare(include_str!("bound_semantic_sites.sql"))?;
            let mut rows=q.query([&p.bound.map_id])?;
            let mut i=0usize;
            while let Some(row)=rows.next()?{
                let s=map.sites.get(i).ok_or("extra normalized site")?;
                if row.get::<_,i64>(0)?!=i as i64||row.get::<_,String>(1)?!=s.semantic_id||
                   row.get::<_,String>(2)?!=s.kind||row.get::<_,String>(3)?!=s.symbol||
                   row.get::<_,String>(4)?!=s.file||row.get::<_,u32>(5)?!=s.line||
                   row.get::<_,u32>(6)?!=s.column{
                    return deny("normalized site identity mismatch");
                }
                i+=1;
            }
            if i!=map.sites.len(){return deny("missing normalized site");}
        }
        let semantic=self.qualify_in(tx,&p.semantic)?;
            let passed=bound["declared_inventory_match"]==true
                && semantic["policy_gate"]==true && semantic["semantic_gate"]==true;
            let report=json!({
                "schema":"atto-pr-combined-qualification-v1",
                "map_id":p.bound.map_id,
                "combined_policy_sha256":digest(p)?,
                "declared_combined_gate":passed,
                "bound":bound,"semantic":semantic,
                "g8_certified":false,"merge_eligible":false,
                "scope":"one SQLite snapshot; declared receipts, sites and assertions only; no execution authenticity or obligation completeness"
            });
            Ok(report)
    }
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombinedPolicy {
    pub version:u32,
    pub bound:BoundPolicy,
    pub semantic:QualificationPolicy,
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{Build,Site};
    use std::path::Path;
    #[test]
    fn portable_test_and_run_id_grammar() {
        for b in 0u8..=127 {
            let s=String::from_utf8(vec![b]).unwrap();
            let expected=matches!(b,b'A'..=b'Z'|b'a'..=b'z'|b'0'..=b'9'|b'_'|b'.'|b':'|b'/'|b'-');
            assert_eq!(portable_id(&s),expected);
        }
        for n in [0,1,511,512,513] {
            assert_eq!(portable_id(&"x".repeat(n)),(1..=512).contains(&n));
        }
        for bad in ["a b","a\\b","a\n","é","漢","🙂","a\u{200b}"] {
            assert!(!portable_id(bad));
        }
    }
    #[test]
    fn combined_gate_requires_same_inventory_and_asserted_site(){
        use crate::{Assertion,qualification::{QualificationPolicy,RequiredAssertion}};
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:1,build:Build{source_tree:"a".repeat(40),artifact_sha256:"b".repeat(64),
            compiler_sha256:"c".repeat(64),config_sha256:"d".repeat(64),static_manifest_sha256:None,
            backend:"rs".into(),target:"wasm32".into()},sites:vec![Site{semantic_id:"cleanup".into(),
            kind:"cleanup".into(),symbol:"f".into(),file:"f.atto".into(),line:1,column:1}]};
        let id=store.import_map(&map).unwrap();
        let expected_tests=vec![ExpectedTest{test_id:"t".into(),test_sha256:"e".repeat(64)}];
        let p=CombinedPolicy{version:1,bound:BoundPolicy{version:1,map_id:id.clone(),
            source_tree:"a".repeat(40),inventory_sha256:"f".repeat(64),artifact_sha256:"b".repeat(64),
            expected_tests_sha256:expected_tests_digest(&expected_tests).unwrap(),expected_tests},
            semantic:QualificationPolicy{version:1,map_id:id.clone(),expected_tests:vec!["t".into()],
            required_kinds:vec!["cleanup".into()],required_assertions:vec![RequiredAssertion{
                semantic_id:"cleanup".into(),test_id:"t".into(),contract_id:"exactly_once".into()}]}};
        let mut receipt=BoundRun{run:Run{version:1,run_id:"r".into(),map_id:id.clone(),test_id:"t".into(),
            complete:true,passed:true,lost_events:0,hits:vec![1],assertions:vec![]},
            binding:Binding{test_sha256:"e".repeat(64),inventory_sha256:"f".repeat(64),artifact_sha256:"b".repeat(64)}};
        store.import_bound_run(&receipt).unwrap();
        let report=store.qualify_bound_semantic(&p).unwrap();
        assert_eq!(report["bound"]["declared_inventory_match"],true);
        assert_eq!(report["semantic"]["policy_gate"],true);
        assert_eq!(report["declared_combined_gate"],false);
        let mut other=p.clone();
        other.semantic.expected_tests=vec!["different".into()];
        assert!(store.qualify_bound_semantic(&other).is_err());
        other=p.clone();other.semantic.map_id="0".repeat(64);
        assert!(store.qualify_bound_semantic(&other).is_err());
        let mut fresh=Store::open(Path::new(":memory:")).unwrap();
        fresh.import_map(&map).unwrap();
        receipt.run.assertions.push(Assertion{ordinal:0,contract_id:"exactly_once".into(),passed:true});
        fresh.import_bound_run(&receipt).unwrap();
        let report=fresh.qualify_bound_semantic(&p).unwrap();
        assert_eq!(report["declared_combined_gate"],true);
        assert_eq!(report["merge_eligible"],false);
        // Corrupt each normalized field or map metadata independently.
        for (change,restore) in [
            ("UPDATE cov_sites SET semantic_id='other'", "UPDATE cov_sites SET semantic_id='cleanup'"),
            ("UPDATE cov_sites SET kind='branch'", "UPDATE cov_sites SET kind='cleanup'"),
            ("UPDATE cov_sites SET symbol='g'", "UPDATE cov_sites SET symbol='f'"),
            ("UPDATE cov_sites SET file='g.atto'", "UPDATE cov_sites SET file='f.atto'"),
            ("UPDATE cov_sites SET line=2", "UPDATE cov_sites SET line=1"),
            ("UPDATE cov_sites SET column_no=2", "UPDATE cov_sites SET column_no=1"),
            ("UPDATE cov_maps SET site_count=2", "UPDATE cov_maps SET site_count=1"),
            ("UPDATE cov_maps SET backend='java'", "UPDATE cov_maps SET backend='rs'"),
            ("UPDATE cov_maps SET target='native'", "UPDATE cov_maps SET target='wasm32'"),
            ("UPDATE cov_maps SET source_tree='other'", "UPDATE cov_maps SET source_tree=lower(hex(zeroblob(20)))"),
        ] {
            fresh.conn.execute(change,[]).unwrap();
            assert!(fresh.qualify_bound_semantic(&p).is_err(),"{change}");
            assert!(fresh.conn.is_autocommit());
            if change.contains("source_tree") {
                fresh.conn.execute("UPDATE cov_maps SET source_tree=?1",[&map.build.source_tree]).unwrap();
            } else {
                fresh.conn.execute(restore,[]).unwrap();
            }
            assert_eq!(fresh.qualify_bound_semantic(&p).unwrap()["declared_combined_gate"],true);
        }
        fresh.conn.execute("INSERT INTO cov_sites VALUES (?1,1,'extra','function','g','g.atto',2,1)",[&id]).unwrap();
        assert!(fresh.qualify_bound_semantic(&p).is_err());
        fresh.conn.execute("DELETE FROM cov_sites WHERE ordinal=1",[]).unwrap();
        assert!(fresh.conn.is_autocommit());
        receipt.run.run_id="retry".into();
        fresh.import_bound_run(&receipt).unwrap();
        assert_eq!(fresh.qualify_bound_semantic(&p).unwrap()["declared_combined_gate"],false);
        // Legacy evidence cannot satisfy the bound gate despite semantic pass.
        let mut legacy=Store::open(Path::new(":memory:")).unwrap();
        legacy.import_map(&map).unwrap();
        legacy.import_run(&receipt.run).unwrap();
        let report=legacy.qualify_bound_semantic(&p).unwrap();
        assert_eq!(report["semantic"]["semantic_gate"],true);
        assert_eq!(report["declared_combined_gate"],false);
    }
    #[test]
    fn atomic_binding_replay_and_inventory_review(){
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:1,build:Build{source_tree:"a".repeat(40),artifact_sha256:"b".repeat(64),
            compiler_sha256:"c".repeat(64),config_sha256:"d".repeat(64),static_manifest_sha256:None,
            backend:"rs".into(),target:"wasm32".into()},sites:vec![Site{semantic_id:"site".into(),
            kind:"function".into(),symbol:"f".into(),file:"f.atto".into(),line:1,column:1}]};
        let id=store.import_map(&map).unwrap();
        let run=Run{version:1,run_id:"legacy".into(),map_id:id.clone(),test_id:"t".into(),complete:true,
            passed:true,lost_events:0,hits:vec![1],assertions:vec![]};
        let binding=Binding{test_sha256:"e".repeat(64),inventory_sha256:"f".repeat(64),artifact_sha256:"b".repeat(64)};
        let p=BoundPolicy{version:1,map_id:id,source_tree:"a".repeat(40),inventory_sha256:"f".repeat(64),
            artifact_sha256:"b".repeat(64),expected_tests_sha256:"801d8809662a7141064ffbdb856659f68a06e9aa598092e50256ddf2456f1b5e".into(),expected_tests:vec![ExpectedTest{test_id:"t".into(),test_sha256:"e".repeat(64)}]};
        assert_eq!(store.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"missing");
        store.import_run(&run).unwrap();
        let mut receipt=BoundRun{run:run.clone(),binding};
        assert!(store.import_bound_run(&receipt).is_err());
        assert_eq!(store.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"unbound");
        let mut fresh=Store::open(Path::new(":memory:")).unwrap();
        fresh.import_map(&map).unwrap();
        receipt.run.run_id="bound".into();
        let good=receipt.binding.clone();
        for bad in ["", "test with space", "test/é", "test\\path"] {
            receipt.run.test_id=bad.into();
            assert!(fresh.import_bound_run(&receipt).is_err());
            assert_eq!(fresh.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"missing");
        }
        receipt.run.test_id="t".into();
        receipt.run.run_id="bad run".into();
        assert!(fresh.import_bound_run(&receipt).is_err());
        receipt.run.run_id="bound".into();
        assert_eq!(expected_tests_digest(&p.expected_tests).unwrap(),p.expected_tests_sha256);
        let mut stale=p.clone();
        stale.expected_tests[0].test_sha256="0".repeat(64);
        assert!(fresh.review_bound_receipts(&stale).is_err());
        let mut bad_policy=p.clone();
        bad_policy.expected_tests[0].test_id="t with space".into();
        assert!(fresh.review_bound_receipts(&bad_policy).is_err());
        receipt.binding.artifact_sha256="0".repeat(64);
        assert!(fresh.import_bound_run(&receipt).is_err());
        assert_eq!(fresh.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"missing");
        receipt.binding=good;
        fresh.import_bound_run(&receipt).unwrap();
        fresh.import_bound_run(&receipt).unwrap();
        assert!(fresh.import_run(&receipt.run).is_err());
        let v=fresh.review_bound_receipts(&p).unwrap();
        assert_eq!(v["declared_inventory_match"],true);
        assert_eq!(v["merge_eligible"],false);
        // SQL consistency check also covers legacy/external database writers.
        fresh.conn.execute("INSERT INTO cov_assertions VALUES (?1,?2,0,'contradiction',0)",rusqlite::params![receipt.run.run_id,receipt.run.map_id]).unwrap();
        assert_eq!(fresh.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"invalid_execution");
        fresh.conn.execute("DELETE FROM cov_assertions WHERE run_id=?1",[&receipt.run.run_id]).unwrap();
        receipt.binding.test_sha256="0".repeat(64);
        assert!(fresh.import_bound_run(&receipt).is_err());
        receipt.run.run_id="retry".into();
        fresh.import_bound_run(&receipt).unwrap();
        assert_eq!(fresh.review_bound_receipts(&p).unwrap()["tests"][0]["status"],"duplicate");
    }
}
