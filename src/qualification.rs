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
        self.with_query_budget(|| {
            let tx = self.conn.unchecked_transaction()?;
            let report = self.qualify_in(&tx, policy)?;
            tx.commit()?;
            Ok(report)
        })
    }
    pub(crate) fn qualify_in(&self, tx: &rusqlite::Transaction<'_>, policy: &QualificationPolicy) -> Result<Value> {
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
