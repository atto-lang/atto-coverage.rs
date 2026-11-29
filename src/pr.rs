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
    let m = crate::verified_map(db, id)?;
    crate::verify_receipt_consistency(db, id)?;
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
    let mut stmt = db.prepare("SELECT ordinal,semantic_id,kind,symbol,covered FROM cov_index_sites_v1 WHERE map_id=?1 ORDER BY ordinal LIMIT 100001")?;
    let rows = stmt.query_map([id], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() != m.sites.len() { return Err("map/site count mismatch".into()); }
    let mut out = BTreeMap::new();
    for (i,(ordinal,key,kind,symbol,observed)) in rows.into_iter().enumerate() {
        let s = &m.sites[i];
        if ordinal != i as i64 || key != s.semantic_id || kind != s.kind || symbol != s.symbol || (observed && !eligible) {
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
// An eligible ID set hides failed/incomplete retries. A stricter cohort
// requires every submitted test ID to have exactly one eligible receipt.
fn clean_cohort(db: &Connection, id: &str) -> Result<bool> {
    let clean: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1)
         AND NOT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1 GROUP BY test_id
           HAVING COUNT(*)!=1 OR SUM(CASE WHEN complete=1 AND passed=1
             AND lost_events='0' THEN 1 ELSE 0 END)!=1)",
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
    if a.len()!=6 { return Err("expected BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST".into()); }
    let tx=db.unchecked_transaction()?;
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
    tx.commit()?;
    Ok(json!({"schema":"atto-pr-coverage-delta-v1","base_map":a[0],"head_map":a[1],
        "base_tree":a[2],"head_tree":a[3],"base_manifest":a[4],"head_manifest":a[5],
        "backend":b.build.backend,"target":b.build.target,
        "base_has_eligible_run":be,"head_has_eligible_run":he,"changes":changes,
        "same_nonempty_eligible_test_id_set":comparable_ids,"same_clean_receipt_cohorts":clean_cohorts,"base_only_test_ids":base_only_test_ids,"head_only_test_ids":head_only_test_ids,
        "merge_eligible":false,"scope":"declared map identities and observed hits only; no test-code/input equivalence, producer attestation, fresh GitHub refs or semantic proof"}))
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
        assert_eq!(different["same_clean_receipt_cohorts"],false);
        let mut stale=args;stale[3]="9".repeat(40);
        assert!(analyze(&store.conn,&stale).is_err());
    }
}
