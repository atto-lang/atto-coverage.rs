//! Qualification against an independently supplied test and obligation policy.
//! This is a structural evidence gate, not a proof of correctness or authenticity.
use crate::{deny, sha256, valid_id, Result, Store, VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QualificationPolicy {
    pub version: u32,
    pub map_id: String,
    pub expected_tests: Vec<String>,
    pub required_kinds: Vec<String>,
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub required_assertions: Vec<RequiredAssertion>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredAssertion {
    pub semantic_id: String,
    pub test_id: String,
    pub contract_id: String,
}

const KINDS: &[&str] = &[
    "function", "region", "branch", "condition", "error", "cleanup",
    "ownership", "cancellation", "actor", "resource",
];

impl QualificationPolicy {
    fn validate(&self) -> Result<()> {
        if self.version != VERSION || !sha256(&self.map_id)
            || self.expected_tests.is_empty() || self.expected_tests.len() > 100_000
            || self.required_kinds.is_empty() || self.required_kinds.len() > KINDS.len()
        {
            return deny("invalid qualification policy");
        }
        let mut tests = BTreeSet::new();
        for test in &self.expected_tests {
            if !valid_id(test) || !tests.insert(test) {
                return deny("invalid or duplicate expected test");
            }
        }
        let mut kinds = BTreeSet::new();
        for kind in &self.required_kinds {
            if !KINDS.contains(&kind.as_str()) || !kinds.insert(kind) {
                return deny("invalid or duplicate required kind");
            }
        }
        if self.required_assertions.len()>100_000 { return deny("assertion policy budget exceeded"); }
        let mut unique=BTreeSet::new();
        for a in &self.required_assertions {
            if !valid_id(&a.semantic_id) || !valid_id(&a.contract_id)
                || !tests.contains(&a.test_id)
                || !unique.insert((&a.semantic_id,&a.test_id,&a.contract_id)) {
                return deny("invalid or duplicate required assertion");
            }
        }
        Ok(())
    }
}

impl Store {
    /// Evaluate in one SQLite snapshot. Exactly one complete passing receipt
    /// per expected test is required. Retrying requires a fresh evidence DB,
    /// rather than hiding an earlier failure behind a later success.
    pub fn qualify(&self, policy: &QualificationPolicy) -> Result<Value> {
        let tx = self.conn.unchecked_transaction()?;
        let report=Self::qualify_in_snapshot(&tx,policy)?;
        tx.commit()?;
        Ok(report)
    }
    fn qualify_in_snapshot(tx:&rusqlite::Connection,policy:&QualificationPolicy)->Result<Value>{
        policy.validate()?;
        let declared: i64 = tx.query_row(
            "SELECT site_count FROM cov_maps WHERE map_id=?1",
            [&policy.map_id], |r| r.get(0),
        )?;
        let mut stmt = tx.prepare(
            "SELECT test_id, COUNT(*), SUM(CASE WHEN complete=1 AND passed=1 AND lost_events='0' THEN 1 ELSE 0 END)
             FROM cov_runs WHERE map_id=?1 GROUP BY test_id ORDER BY test_id"
        )?;
        let receipts = stmt.query_map([&policy.map_id], |r| {
            Ok((r.get::<_,String>(0)?, (r.get::<_,i64>(1)?, r.get::<_,i64>(2)?)))
        })?.collect::<rusqlite::Result<BTreeMap<_,_>>>()?;
        drop(stmt);
        let expected: BTreeSet<&str> = policy.expected_tests.iter().map(String::as_str).collect();
        let missing: Vec<_> = expected.iter().copied()
            .filter(|t| !receipts.contains_key(*t)).collect();
        let unexpected: Vec<_> = receipts.keys().filter(|t| !expected.contains(t.as_str())).collect();
        let invalid: Vec<_> = receipts.iter()
            .filter(|(_, counts)| **counts != (1, 1)).map(|(t, _)| t).collect();

        let mut stmt = tx.prepare(
            "SELECT s.kind, COUNT(*), SUM(CASE WHEN EXISTS(
              SELECT 1 FROM cov_eligible_hits h WHERE h.map_id=s.map_id AND h.ordinal=s.ordinal
             ) THEN 1 ELSE 0 END)
             FROM cov_sites s WHERE s.map_id=?1 GROUP BY s.kind ORDER BY s.kind"
        )?;
        let kinds = stmt.query_map([&policy.map_id], |r| {
            Ok((r.get::<_,String>(0)?, (r.get::<_,i64>(1)?, r.get::<_,i64>(2)?)))
        })?.collect::<rusqlite::Result<BTreeMap<_,_>>>()?;
        drop(stmt);
        let absent: Vec<_> = policy.required_kinds.iter().filter(|k| !kinds.contains_key(*k)).collect();
        let total: i64 = kinds.values().map(|(n,_)| *n).sum();
        let covered: i64 = kinds.values().map(|(_,n)| *n).sum();
        let passed = total > 0 && total == declared && covered == total
            && missing.is_empty() && unexpected.is_empty() && invalid.is_empty() && absent.is_empty();
        // Each non-happy-path site needs at least one independently specified
        // contract. Each expected contract needs a passing assertion in the
        // same eligible test/run/site, not merely a hit in some other run.
        let mut query=tx.prepare("SELECT semantic_id FROM cov_sites WHERE map_id=?1 AND kind IN ('error','cleanup','ownership','cancellation','actor','resource') ORDER BY semantic_id")?;
        let critical=query.query_map([&policy.map_id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
        drop(query);
        let specified:BTreeSet<&str>=policy.required_assertions.iter().map(|a|a.semantic_id.as_str()).collect();
        let unspecified:Vec<_>=critical.iter().filter(|id|!specified.contains(id.as_str())).collect();
        let mut missing_assertions=Vec::new();
        {
            let mut stmt=tx.prepare("SELECT EXISTS(SELECT 1 FROM cov_index_assertions_v1 a JOIN cov_sites s ON s.map_id=a.map_id AND s.ordinal=a.ordinal WHERE a.map_id=?1 AND s.semantic_id=?2 AND a.test_id=?3 AND a.contract_id=?4)")?;
            for a in &policy.required_assertions {
                let found:bool=stmt.query_row(rusqlite::params![policy.map_id,a.semantic_id,a.test_id,a.contract_id],|r|r.get(0))?;
                if !found { missing_assertions.push(a); }
            }
        }
        let semantic_gate=passed && unspecified.is_empty() && missing_assertions.is_empty();
        let report = json!({
            "map_id": policy.map_id,
            "policy_gate": passed,
            "semantic_gate": semantic_gate,
            "critical_sites_without_contract": unspecified,
            "missing_assertions": missing_assertions,
            "g8_certified": false,
            "total": total,
            "covered": covered,
            "missing_tests": missing,
            "unexpected_tests": unexpected,
            "invalid_or_duplicate_tests": invalid,
            "missing_required_kinds": absent,
            "scope": "declared sites and externally supplied test inventory; authenticity, completeness and correctness not established"
        });
        Ok(report)
    }
}


/// A combined declared-evidence gate, pinned to one map and one test set.
/// Not an attestation that the producer or test inventory is authentic.
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoundSemanticPolicy {
    pub bound:crate::bound_receipts::BoundPolicy,
    pub semantic:QualificationPolicy,
}
impl Store {
    pub fn qualify_bound_semantic(&self,p:&BoundSemanticPolicy)->Result<Value>{
        p.semantic.validate()?;
        let expected:BTreeSet<_>=p.bound.expected_tests.iter().map(|t|t.test_id.as_str()).collect();
        let semantic:BTreeSet<_>=p.semantic.expected_tests.iter().map(String::as_str).collect();
        if p.bound.map_id!=p.semantic.map_id||expected!=semantic||expected.len()!=p.bound.expected_tests.len(){
            return deny("bound and semantic policy map/test set mismatch");
        }
        self.with_query_budget(|| {
            let tx=self.conn.unchecked_transaction()?;
            let bound=Self::review_bound_in_snapshot(&tx,&p.bound)?;
            // Check the normalized site inventory against the canonical map
            // before treating SQL observations as evidence for that map.
            let (payload,n,backend,target,tree):(String,i64,String,String,String)=tx.query_row(
                "SELECT payload,site_count,backend,target,source_tree FROM cov_maps WHERE map_id=?1",
                [&p.bound.map_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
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
            let semantic=Self::qualify_in_snapshot(&tx,&p.semantic)?;
            let gate=bound["declared_inventory_match"]==true && semantic["policy_gate"]==true &&
                semantic["semantic_gate"]==true;
            let report=json!({"schema":"atto-pr-bound-semantic-v1","map_id":p.bound.map_id,
                "declared_bound_semantic_gate":gate,"bound_receipts":bound,"semantic":semantic,
                "single_read_transaction":true,"g8_certified":false,"merge_eligible":false,
                "scope":"declared content, site and contract evidence in one SQLite snapshot; no authenticity, compiler completeness or test dependency completeness claim"});
            tx.commit()?;
            Ok(report)
        })
    }
}

#[cfg(test)]
mod combined_tests {
    use super::*;
    use crate::{Build,Map,Site,Run,Assertion};
    use crate::bound_receipts::{Binding,BoundRun,BoundPolicy,ExpectedTest,expected_tests_digest};
    use std::path::Path;
    #[test]
    fn requires_same_inventory_and_both_evidence_lanes(){
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:1,build:Build{source_tree:"a".repeat(40),artifact_sha256:"b".repeat(64),
            compiler_sha256:"c".repeat(64),config_sha256:"d".repeat(64),static_manifest_sha256:None,
            backend:"rs".into(),target:"wasm32".into()},sites:vec![Site{semantic_id:"cleanup".into(),
            kind:"cleanup".into(),symbol:"f".into(),file:"f.atto".into(),line:1,column:1}]};
        let id=store.import_map(&map).unwrap();
        let tests=vec![ExpectedTest{test_id:"t".into(),test_sha256:"e".repeat(64)}];
        let p=BoundSemanticPolicy{bound:BoundPolicy{version:1,map_id:id.clone(),source_tree:"a".repeat(40),
            inventory_sha256:"f".repeat(64),artifact_sha256:"b".repeat(64),
            expected_tests_sha256:expected_tests_digest(&tests).unwrap(),expected_tests:tests},
            semantic:QualificationPolicy{version:1,map_id:id.clone(),expected_tests:vec!["t".into()],
                required_kinds:vec!["cleanup".into()],required_assertions:vec![RequiredAssertion{
                    semantic_id:"cleanup".into(),test_id:"t".into(),contract_id:"released".into()}]}};
        assert_eq!(store.qualify_bound_semantic(&p).unwrap()["declared_bound_semantic_gate"],false);
        let mut run=Run{version:1,run_id:"r".into(),map_id:id.clone(),test_id:"t".into(),
            complete:true,passed:true,lost_events:0,hits:vec![1],assertions:vec![]};
        let binding=Binding{test_sha256:"e".repeat(64),inventory_sha256:"f".repeat(64),artifact_sha256:"b".repeat(64)};
        store.import_bound_run(&BoundRun{run:run.clone(),binding:binding.clone()}).unwrap();
        let v=store.qualify_bound_semantic(&p).unwrap();
        assert_eq!(v["bound_receipts"]["declared_inventory_match"],true);
        assert_eq!(v["declared_bound_semantic_gate"],false);
        let mut fresh=Store::open(Path::new(":memory:")).unwrap();
        fresh.import_map(&map).unwrap();
        run.assertions.push(Assertion{ordinal:0,contract_id:"released".into(),passed:true});
        fresh.import_bound_run(&BoundRun{run,binding}).unwrap();
        let v=fresh.qualify_bound_semantic(&p).unwrap();
        assert_eq!(v["declared_bound_semantic_gate"],true);
        assert_eq!(v["merge_eligible"],false);
        let mut mismatched=p.clone();
        mismatched.semantic.expected_tests=vec!["other".into()];
        assert!(fresh.qualify_bound_semantic(&mismatched).is_err());
        fresh.conn.execute("UPDATE cov_sites SET column_no=2 WHERE map_id=?1",[id]).unwrap();
        assert!(fresh.qualify_bound_semantic(&p).is_err());
        assert!(fresh.conn.is_autocommit());
    }
}
