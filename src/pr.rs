//! Read-only PR coverage evidence comparison for two exact candidate maps.
//! This does not run tests, attest producers, or certify G8.
#![forbid(unsafe_code)]
use crate::Map;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_SITES: usize = 100_000;

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn tree(s: &str) -> bool { hex(s, 40) || hex(s, 64) }
fn load(db: &Connection, id: &str, expected_tree: &str, manifest: &str) -> Result<Map> {
    if !hex(id,64) || !tree(expected_tree) || !hex(manifest,64) {
        return Err("invalid map/tree/manifest identity".into());
    }
    let payload: String = db.query_row("SELECT payload FROM cov_maps WHERE map_id=?1", [id], |r| r.get(0))?;
    let m: Map = serde_json::from_str(&payload)?;
    if m.sites.len() > MAX_SITES || m.id()? != id || m.build.source_tree != expected_tree
        || m.build.static_manifest_sha256.as_deref() != Some(manifest) {
        return Err("map budget exceeded or exact identity mismatch".into());
    }
    Ok(m)
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct SiteEvidence { kind: String, symbol: String, observed: bool }
fn read_sites(db: &Connection, id: &str, m: &Map) -> Result<(bool, BTreeMap<String,SiteEvidence>)> {
    let eligible: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1 AND complete=1 AND passed=1 AND lost_events='0')",
        [id], |r| r.get(0))?;
    let (count,backend,target,tree):(i64,String,String,String)=db.query_row(
        "SELECT site_count,backend,target,source_tree FROM cov_maps WHERE map_id=?1",[id],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    if count!=m.sites.len() as i64 || backend!=m.build.backend || target!=m.build.target || tree!=m.build.source_tree {
        return Err("normalized map metadata mismatch".into());
    }
    let mut stmt = db.prepare(include_str!("candidate_site_rows.sql"))?;
    let rows = stmt.query_map([id], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,u32>(5)?,r.get::<_,u32>(6)?,r.get::<_,bool>(7)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() != m.sites.len() { return Err("map/site count mismatch".into()); }
    let mut out = BTreeMap::new();
    for (i,(ordinal,key,kind,symbol,file,line,column,observed)) in rows.into_iter().enumerate() {
        let s = &m.sites[i];
        if ordinal != i as i64 || key != s.semantic_id || kind != s.kind || symbol != s.symbol || file != s.file || line != s.line || column != s.column || (observed && !eligible) {
            return Err("map/site identity mismatch".into());
        }
        out.insert(key,SiteEvidence{kind,symbol,observed});
    }
    Ok((eligible,out))
}
// Compare actual eligible test ID sets, not a declared inventory or test code.
// Equal sets still do not establish equivalent test inputs or execution.
fn eligible_tests(db: &Connection, id: &str) -> Result<BTreeSet<String>> {
    let mut stmt = db.prepare("SELECT DISTINCT test_id FROM cov_runs WHERE map_id=?1 AND complete=1 AND passed=1 AND lost_events='0' ORDER BY test_id COLLATE BINARY LIMIT 100001")?;
    let rows = stmt.query_map([id], |r| r.get::<_,String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() > MAX_SITES { return Err("eligible test ID budget exceeded".into()); }
    Ok(rows.into_iter().collect())
}
// Advisory only: same test IDs may conceal failed, incomplete or duplicate
// receipts. Saturation and failed assertions also disqualify a clean cohort.
fn clean_cohort(db: &Connection, id: &str) -> Result<bool> {
    let count: i64 = db.query_row("SELECT COUNT(*) FROM (SELECT 1 FROM cov_runs WHERE map_id=?1 LIMIT 100001)",
        [id], |r| r.get(0))?;
    if count > 100000 { return Err("clean cohort receipt budget exceeded".into()); }
    let clean: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1)
        AND NOT EXISTS(SELECT 1 FROM cov_runs r WHERE r.map_id=?1 GROUP BY r.test_id
          HAVING COUNT(*)!=1 OR SUM(CASE WHEN r.complete=1 AND r.passed=1
            AND r.lost_events='0'
            AND NOT EXISTS(SELECT 1 FROM cov_hits h WHERE h.map_id=r.map_id AND h.run_id=r.run_id AND h.count=4294967295)
            AND NOT EXISTS(SELECT 1 FROM cov_assertions a WHERE a.map_id=r.map_id AND a.run_id=r.run_id AND a.passed=0)
            THEN 1 ELSE 0 END)!=1)",
        [id], |r| r.get(0))?;
    Ok(clean)
}
fn observation(s: Option<&SiteEvidence>, eligible: bool) -> &'static str {
    match s {
        None => "absent_from_declared_map",
        Some(_) if !eligible => "no_eligible_evidence",
        Some(s) if s.observed => "observed",
        Some(_) => "not_observed",
    }
}
fn delta(b: &BTreeMap<String,SiteEvidence>, h: &BTreeMap<String,SiteEvidence>, be: bool, he: bool) -> Vec<Value> {
    let keys: BTreeSet<_> = b.keys().chain(h.keys()).collect();
    keys.into_iter().filter_map(|k| {
        let x=b.get(k); let y=h.get(k);
        let before=observation(x,be); let after=observation(y,he);
        let identity=match (x,y) {
            (Some(a),Some(z)) if a.kind==z.kind && a.symbol==z.symbol => "shared_declared_id",
            (Some(_),Some(_)) => "ambiguous_reused_id",
            (None,Some(_)) => "added",
            (Some(_),None) => "removed",
            _ => unreachable!(),
        };
        if before==after && identity=="shared_declared_id" { return None; }
        Some(json!({"semantic_id":k,"identity":identity,"before":before,"after":after,
            "observed_hit_loss":identity=="shared_declared_id" && before=="observed" && after=="not_observed"}))
    }).collect()
}
pub fn analyze(db: &Connection, a: &[String]) -> Result<Value> {
    let tx=db.unchecked_transaction()?;
    let report=analyze_in(&tx,a)?;
    tx.commit()?;
    Ok(report)
}
fn analyze_in(tx:&rusqlite::Transaction<'_>, a:&[String])->Result<Value>{
    if a.len()!=6 { return Err("expected BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST".into()); }
    let version:i64=tx.query_row("SELECT version FROM cov_schema WHERE singleton=1",[],|r|r.get(0))?;
    if version!=1 { return Err("unsupported coverage schema".into()); }
    let b=load(&tx,&a[0],&a[2],&a[4])?;
    let h=load(&tx,&a[1],&a[3],&a[5])?;
    if b.build.backend!=h.build.backend || b.build.target!=h.build.target ||
       b.build.compiler_sha256!=h.build.compiler_sha256 || b.build.config_sha256!=h.build.config_sha256 {
        return Err("incomparable backend, target, compiler or configuration".into());
    }
    let (be,bs)=read_sites(&tx,&a[0],&b)?;
    let (he,hs)=read_sites(&tx,&a[1],&h)?;
    let bt=eligible_tests(&tx,&a[0])?;
    let ht=eligible_tests(&tx,&a[1])?;
    let comparable_ids=!bt.is_empty() && bt==ht;
    let clean_cohorts=comparable_ids && clean_cohort(&tx,&a[0])? && clean_cohort(&tx,&a[1])?;
    let base_only_test_ids:Vec<_>=bt.difference(&ht).cloned().collect();
    let head_only_test_ids:Vec<_>=ht.difference(&bt).cloned().collect();
    let mut changes=delta(&bs,&hs,be,he);
    for change in &mut changes {
        change["same_test_id_set_hit_loss"]=json!(comparable_ids && change["observed_hit_loss"]==true);
        change["clean_cohort_hit_loss"]=json!(clean_cohorts && change["observed_hit_loss"]==true);
    }
    Ok(json!({"schema":"atto-pr-coverage-delta-v1","base_map":a[0],"head_map":a[1],
        "base_tree":a[2],"head_tree":a[3],"base_manifest":a[4],"head_manifest":a[5],
        "backend":b.build.backend,"target":b.build.target,
        "compiler_sha256":b.build.compiler_sha256,"config_sha256":b.build.config_sha256,
        "base_artifact_sha256":b.build.artifact_sha256,"head_artifact_sha256":h.build.artifact_sha256,
        "base_has_eligible_run":be,"head_has_eligible_run":he,"changes":changes,
        "same_nonempty_eligible_test_id_set":comparable_ids,"same_clean_receipt_cohorts":clean_cohorts,"base_only_test_ids":base_only_test_ids,"head_only_test_ids":head_only_test_ids,
        "merge_eligible":false,"scope":"declared map identities and observed hits only; no test-inventory equivalence, producer attestation, fresh GitHub refs or semantic proof"}))
}
/// Operator-selected local database. No arbitrary query or remote execution.
pub fn compare_file(path: &Path, args: &[String]) -> Result<Value> {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    analyze(&db,args)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn one(kind:&str,observed:bool)->BTreeMap<String,SiteEvidence>{
        BTreeMap::from([("k".into(),SiteEvidence{kind:kind.into(),symbol:"f".into(),observed})])
    }
    #[test] fn missing_evidence_is_not_hit_loss(){
        let v=delta(&one("branch",true),&one("branch",false),true,false);
        assert_eq!(v[0]["after"],"no_eligible_evidence");
        assert_eq!(v[0]["observed_hit_loss"],false);
    }
    #[test] fn only_comparable_observations_count(){
        assert_eq!(delta(&one("branch",true),&one("branch",false),true,true)[0]["observed_hit_loss"],true);
        assert_eq!(delta(&one("branch",true),&one("cleanup",false),true,true)[0]["observed_hit_loss"],false);
        assert_eq!(delta(&one("branch",true),&BTreeMap::new(),true,true)[0]["identity"],"removed");
    }
    #[test] fn malformed_ids_fail(){assert!(!tree("HEAD"));assert!(!hex(&"A".repeat(64),64));}
    #[test] fn real_store_identity_and_receipts(){
        use crate::{Build,Site,Run,Store};
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let mk=|tree:&str,manifest:&str| Map{
            version:1,build:Build{source_tree:tree.into(),artifact_sha256:"a".repeat(64),
                compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),
                static_manifest_sha256:Some(manifest.into()),backend:"rs".into(),target:"wasm32".into()},
            sites:vec![Site{semantic_id:"k".into(),kind:"branch".into(),symbol:"f".into(),
                file:"f.atto".into(),line:1,column:1}]
        };
        let a="1".repeat(40);let b="2".repeat(40);let am="3".repeat(64);let bm="4".repeat(64);
        let base=store.import_map(&mk(&a,&am)).unwrap();
        let head=store.import_map(&mk(&b,&bm)).unwrap();
        let receipt=|id:&str,map:&str,hits:Vec<u32>|Run{version:1,run_id:id.into(),map_id:map.into(),
            test_id:"test".into(),complete:true,passed:true,lost_events:0,hits,assertions:vec![]};
        store.import_run(&receipt("base",&base,vec![1])).unwrap();
        let args=vec![base.clone(),head.clone(),a,b,am,bm];
        let report=analyze(&store.conn,&args).unwrap();
        assert_eq!(report["changes"][0]["after"],"no_eligible_evidence");
        assert_eq!(report["changes"][0]["observed_hit_loss"],false);
        store.import_run(&receipt("head",&head,vec![0])).unwrap();
        let same=analyze(&store.conn,&args).unwrap();
        assert_eq!(same["changes"][0]["observed_hit_loss"],true);
        assert_eq!(same["compiler_sha256"],"b".repeat(64));
        assert_eq!(same["config_sha256"],"c".repeat(64));
        assert_eq!(same["head_artifact_sha256"],"a".repeat(64));
        assert_eq!(same["changes"][0]["same_test_id_set_hit_loss"],true);
        assert_eq!(same["same_clean_receipt_cohorts"],true);
        assert_eq!(same["changes"][0]["clean_cohort_hit_loss"],true);
        let mut failed=receipt("failed_retry",&head,vec![0]); failed.passed=false;
        store.import_run(&failed).unwrap();
        let retry=analyze(&store.conn,&args).unwrap();
        assert_eq!(retry["same_nonempty_eligible_test_id_set"],true);
        assert_eq!(retry["same_clean_receipt_cohorts"],false);
        assert_eq!(retry["changes"][0]["clean_cohort_hit_loss"],false);
        let mut extra=receipt("extra",&head,vec![0]); extra.test_id="different".into();
        store.import_run(&extra).unwrap();
        let different=analyze(&store.conn,&args).unwrap();
        assert_eq!(different["same_nonempty_eligible_test_id_set"],false);
        assert_eq!(different["head_only_test_ids"],json!(["different"]));
        assert_eq!(different["changes"][0]["observed_hit_loss"],true);
        assert_eq!(different["changes"][0]["same_test_id_set_hit_loss"],false);
        let mut stale=args;stale[3]="9".repeat(40);
        assert!(analyze(&store.conn,&stale).is_err());
    }
}


/// Operator-supplied expected test inventory and exact historical map identity.
/// Site keys must be obtained from an independently checked static/map join.
#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct TestPriorityRequest {
    pub map_id: String,
    pub source_tree: String,
    pub static_manifest_sha256: String,
    pub expected_tests: Vec<String>,
    pub affected_sites: Vec<String>,
}
const MAX_PRIORITY_IDS: usize = 4096;
const MAX_PRIORITY_PAIRS: usize = 200_000;

fn priority_ids(ids: &[String], allow_empty: bool) -> Result<BTreeSet<String>> {
    if ids.len() > MAX_PRIORITY_IDS || (!allow_empty && ids.is_empty()) {
        return Err("invalid priority inventory size".into());
    }
    let mut set = BTreeSet::new();
    for id in ids {
        if !crate::valid_id(id) || !set.insert(id.clone()) {
            return Err("invalid or duplicate priority identity".into());
        }
    }
    Ok(set)
}

/// Read-only scheduling advice, never permission to omit any expected test.
/// Failed/incomplete/duplicate receipts take precedence over historical hits.
pub fn prioritize_tests(db: &Connection, request: &TestPriorityRequest) -> Result<Value> {
    let expected = priority_ids(&request.expected_tests, false)?;
    let affected = priority_ids(&request.affected_sites, true)?;
    if request.source_tree.bytes().all(|b|b==b'0') {return Err("zero tree identity".into());}
    let tx = db.unchecked_transaction()?;
    let version:i64=tx.query_row("SELECT version FROM cov_schema WHERE singleton=1", [], |r|r.get(0))?;
    if version!=1 { return Err("unsupported coverage schema".into()); }
    let map=load(&tx,&request.map_id,&request.source_tree,&request.static_manifest_sha256)?;
    // Verify the persisted site identity/ordinal mapping against canonical map.
    let (_, declared)=read_sites(&tx,&request.map_id,&map)?;
    let unknown_sites: Vec<_>=affected.iter().filter(|id|!declared.contains_key(*id)).cloned().collect();
    let ordinals:BTreeSet<i64>=map.sites.iter().enumerate()
        .filter(|(_,site)|affected.contains(&site.semantic_id)).map(|(i,_)|i as i64).collect();
    let receipts = {
        let mut q=tx.prepare("SELECT test_id, COUNT(*), SUM(CASE WHEN complete=1 AND passed=1 AND lost_events='0' AND NOT EXISTS (SELECT 1 FROM cov_hits h WHERE h.run_id=cov_runs.run_id AND h.map_id=cov_runs.map_id AND h.count=4294967295) THEN 1 ELSE 0 END) FROM cov_runs WHERE map_id=?1 GROUP BY test_id ORDER BY test_id LIMIT 100001")?;
        let rows=q.query_map([&request.map_id],|r|Ok((r.get::<_,String>(0)?,(r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))))?
            .collect::<rusqlite::Result<BTreeMap<_,_>>>()?;
        if rows.len()>MAX_SITES {return Err("receipt inventory budget exceeded".into());}
        rows
    };
    let mut hits:BTreeMap<String,BTreeSet<i64>>=BTreeMap::new();
    {
        let mut q=tx.prepare("SELECT DISTINCT test_id,ordinal FROM cov_eligible_hits WHERE map_id=?1 ORDER BY test_id,ordinal LIMIT 200001")?;
        let mut rows=q.query([&request.map_id])?;
        let mut pairs=0usize;
        while let Some(row)=rows.next()? {
            pairs+=1;
            if pairs>MAX_PRIORITY_PAIRS {return Err("historical test/site pair budget exceeded".into());}
            let test:String=row.get(0)?;
            let ordinal:i64=row.get(1)?;
            if ordinal<0 || ordinal as usize>=map.sites.len() {return Err("invalid hit ordinal".into());}
            if expected.contains(&test) && receipts.get(&test)==Some(&(1,1)) && ordinals.contains(&ordinal) {
                hits.entry(test).or_default().insert(ordinal);
            }
        }
    }
    let mut order:Vec<_>=expected.iter().map(|test|{
        let count=hits.get(test).map_or(0,BTreeSet::len);
        let tier=if receipts.get(test)!=Some(&(1,1)) {0}
            else if count>0 {1} else {2};
        (tier,std::cmp::Reverse(count),test.clone())
    }).collect();
    order.sort();
    let seen:BTreeSet<i64>=hits.values().flat_map(|s|s.iter().copied()).collect();
    let unobserved_sites:Vec<_>=ordinals.difference(&seen)
        .map(|i|map.sites[*i as usize].semantic_id.clone()).collect();
    let unexpected_tests:Vec<_>=receipts.keys().filter(|t|!expected.contains(*t)).cloned().collect();
    let ordered_tests:Vec<_>=order.into_iter().map(|(tier,std::cmp::Reverse(count),test)|json!({
        "test_id":test,"historical_affected_site_count":count,
        "reason":match tier {0=>"missing_or_invalid_receipt",1=>"historical_affected_site_hit",_=>"no_eligible_affected_site_hit"}
    })).collect();
    let inventory_sha256=crate::digest(&expected)?;
    let affected_sites_sha256=crate::digest(&affected)?;
    let report=json!({"schema":"atto-pr-test-priority-v1","map_id":request.map_id,
        "source_tree":request.source_tree,"static_manifest_sha256":request.static_manifest_sha256,
        "expected_test_ids_sha256":inventory_sha256,"affected_sites_sha256":affected_sites_sha256,"ordered_tests":ordered_tests,
        "unknown_affected_sites":unknown_sites,"affected_sites_without_eligible_expected_test":unobserved_sites,
        "unexpected_historical_test_ids":unexpected_tests,"full_inventory_required":true,
        "can_skip_tests":false,"merge_eligible":false,
        "scope":"historical declared hits only; not fresh execution, test content identity, semantic correspondence or dependency completeness"});
    tx.commit()?;
    Ok(report)
}

pub fn prioritize_file(path:&Path, request:&TestPriorityRequest)->Result<Value>{
    let store=crate::Store::read_only(path)?;
    store.with_query_budget(||prioritize_tests(&store.conn,request))
}

#[cfg(test)]
mod priority_tests {
    use super::*;
    use crate::{Build,Site,Run,Store};
    #[test]
    fn priority_preserves_all_expected_tests_and_rejects_stale_identity(){
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:1,build:Build{source_tree:"a".repeat(40),
            artifact_sha256:"b".repeat(64),compiler_sha256:"c".repeat(64),config_sha256:"d".repeat(64),
            static_manifest_sha256:Some("e".repeat(64)),backend:"rs".into(),target:"wasm32".into()},
            sites:vec![Site{semantic_id:"site".into(),kind:"region".into(),symbol:"f".into(),
                file:"src/f.atto".into(),line:1,column:1}]};
        let id=store.import_map(&map).unwrap();
        for (run_id,test_id,passed,hit) in [("r1","hit",true,1),("r2","miss",true,0),
            ("r3","retry",false,1),("r4","retry",true,1),("r5","unexpected",true,1)] {
            store.import_run(&Run{version:1,run_id:run_id.into(),map_id:id.clone(),test_id:test_id.into(),
                complete:true,passed,lost_events:0,hits:vec![hit],assertions:vec![]}).unwrap();
        }
        let mut req=TestPriorityRequest{map_id:id,source_tree:"a".repeat(40),
            static_manifest_sha256:"e".repeat(64),expected_tests:["miss","missing","retry","hit"].map(str::to_owned).to_vec(),
            affected_sites:vec!["site".into(),"unknown".into()]};
        let report=prioritize_tests(&store.conn,&req).unwrap();
        let ids:Vec<_>=report["ordered_tests"].as_array().unwrap().iter().map(|x|x["test_id"].as_str().unwrap()).collect();
        assert_eq!(ids,vec!["missing","retry","hit","miss"]);
        assert_eq!(report["ordered_tests"][1]["historical_affected_site_count"],0);
        assert_eq!(report["unknown_affected_sites"],json!(["unknown"]));
        assert_eq!(report["unexpected_historical_test_ids"],json!(["unexpected"]));
        assert_eq!(report["can_skip_tests"],false);
        req.source_tree="f".repeat(40);
        assert!(prioritize_tests(&store.conn,&req).is_err());
        req.source_tree="a".repeat(40);
        req.expected_tests.push("miss".into());
        assert!(prioritize_tests(&store.conn,&req).is_err());
    }
}


/// One database snapshot, one candidate map, independently supplied policy.
#[derive(Debug,serde::Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateQualification {
    pub version:u32,
    pub base_map:String,
    pub candidate_map:String,
    pub base_tree:String,
    pub candidate_tree:String,
    pub base_manifest:String,
    pub candidate_manifest:String,
    pub policy:crate::bound_receipts::CombinedPolicy,
}
impl crate::Store {
    pub fn qualify_candidate(&self,p:&CandidateQualification)->Result<Value>{
        if p.version!=1 || p.policy.bound.map_id!=p.candidate_map ||
            p.policy.bound.source_tree!=p.candidate_tree || p.policy.semantic.map_id!=p.candidate_map {
            return Err("candidate policy map/tree mismatch".into());
        }
        self.with_query_budget(||{
            let tx=self.conn.unchecked_transaction()?;
            let args=[p.base_map.clone(),p.candidate_map.clone(),p.base_tree.clone(),
                p.candidate_tree.clone(),p.base_manifest.clone(),p.candidate_manifest.clone()];
            let delta=analyze_in(&tx,&args)?;
            if delta["head_artifact_sha256"]!=p.policy.bound.artifact_sha256 {
                return Err("candidate artifact mismatch".into());
            }
            let qualification=self.qualify_bound_semantic_in(&tx,&p.policy)?;
            let passed=delta["head_has_eligible_run"]==true && qualification["declared_combined_gate"]==true;
            let report=json!({"schema":"atto-pr-candidate-qualification-v1",
                "candidate_map":p.candidate_map,"candidate_tree":p.candidate_tree,
                "candidate_manifest":p.candidate_manifest,
                "candidate_request_sha256":crate::digest(p)?,
                "single_read_transaction":true,"declared_candidate_gate":passed,
                "coverage_delta":delta,"qualification":qualification,
                "g8_certified":false,"merge_eligible":false,
                "scope":"one SQLite snapshot of declared map and content-bound semantic evidence; no authenticity, dependency completeness or merge authorization"});
            tx.commit()?;
            Ok(report)
        })
    }
}

#[cfg(test)]
mod candidate_tests {
    use super::*;
    use crate::{Build,Site,Run,Store,Assertion};
    use crate::bound_receipts::{Binding,BoundRun,BoundPolicy,CombinedPolicy,ExpectedTest,expected_tests_digest};
    use crate::qualification::{QualificationPolicy,RequiredAssertion};
    #[test]
    fn candidate_only_gate_and_normalized_site_identity(){
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let make=|tree:&str,manifest:&str| Map{version:1,build:Build{source_tree:tree.into(),
            artifact_sha256:"a".repeat(64),compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),
            static_manifest_sha256:Some(manifest.into()),backend:"rs".into(),target:"wasm32".into()},
            sites:vec![Site{semantic_id:"cleanup".into(),kind:"cleanup".into(),symbol:"main".into(),
                file:"main.atto".into(),line:1,column:1}]};
        let bt="1".repeat(40);let mt="2".repeat(40);let bm="3".repeat(64);let mm="4".repeat(64);
        let base=store.import_map(&make(&bt,&bm)).unwrap();
        let candidate=store.import_map(&make(&mt,&mm)).unwrap();
        let tests=vec![ExpectedTest{test_id:"t".into(),test_sha256:"e".repeat(64)}];
        let mut req=CandidateQualification{version:1,base_map:base.clone(),candidate_map:candidate.clone(),
            base_tree:bt,candidate_tree:mt.clone(),base_manifest:bm,candidate_manifest:mm,
            policy:CombinedPolicy{version:1,bound:BoundPolicy{version:1,map_id:candidate.clone(),source_tree:mt,
                inventory_sha256:"f".repeat(64),artifact_sha256:"a".repeat(64),
                expected_tests_sha256:expected_tests_digest(&tests).unwrap(),expected_tests:tests},
                semantic:QualificationPolicy{version:1,map_id:candidate.clone(),expected_tests:vec!["t".into()],
                    required_kinds:vec!["cleanup".into()],required_assertions:vec![RequiredAssertion{
                        semantic_id:"cleanup".into(),test_id:"t".into(),contract_id:"released".into()}]}}};
        let mut receipt=BoundRun{run:Run{version:1,run_id:"base".into(),map_id:base,test_id:"t".into(),
            complete:true,passed:true,lost_events:0,hits:vec![1],assertions:vec![Assertion{
                ordinal:0,contract_id:"released".into(),passed:true}]},
            binding:Binding{test_sha256:"e".repeat(64),inventory_sha256:"f".repeat(64),artifact_sha256:"a".repeat(64)}};
        store.import_bound_run(&receipt).unwrap();
        assert_eq!(store.qualify_candidate(&req).unwrap()["declared_candidate_gate"],false);
        receipt.run.run_id="candidate".into();receipt.run.map_id=candidate.clone();
        store.import_bound_run(&receipt).unwrap();
        let report=store.qualify_candidate(&req).unwrap();
        assert_eq!(report["declared_candidate_gate"],true);
        assert_eq!(report["single_read_transaction"],true);
        assert_eq!(report["merge_eligible"],false);
        req.policy.bound.source_tree="0".repeat(40);
        assert!(store.qualify_candidate(&req).is_err());
        req.policy.bound.source_tree=req.candidate_tree.clone();
        store.conn.execute("UPDATE cov_sites SET column_no=2 WHERE map_id=?1",[candidate]).unwrap();
        assert!(store.qualify_candidate(&req).is_err());
        assert!(store.conn.is_autocommit());
    }
}
