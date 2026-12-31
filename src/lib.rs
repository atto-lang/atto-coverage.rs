#![forbid(unsafe_code)]

pub mod qualification;
pub mod inventory;
pub mod feature_observation;
pub mod exec;
pub mod native;
pub mod function_inventory;
pub mod pr;
pub mod localize;
pub mod bound_receipts;
pub mod closed_contract;

use rusqlite::{params, Connection, OptionalExtension, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path, time::Duration};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const VERSION: u32 = 1;

fn deny<T>(reason: &str) -> Result<T> { Err(reason.to_owned().into()) }
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
}
fn sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn digest<T: Serialize>(v: &T) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(v)?)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub source_tree: String,
    pub artifact_sha256: String,
    pub compiler_sha256: String,
    pub config_sha256: String,
    /// AttoIndex v1 manifest digest, emitted by the same compilation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_manifest_sha256: Option<String>,
    pub backend: String,
    pub target: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub semantic_id: String,
    pub kind: String,
    pub symbol: String,
    pub file: String,
    /// 1-based. Line and column are both 0 when the compiler has no position.
    pub line: u32,
    pub column: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    pub version: u32,
    pub build: Build,
    pub sites: Vec<Site>,
}
impl Map {
    pub fn validate(&self) -> Result<()> {
        if self.version != VERSION || self.sites.is_empty() || self.sites.len() > 1_000_000 {
            return deny("unsupported version, empty map or too many sites");
        }
        let b = &self.build;
        if !valid_id(&b.source_tree) || !valid_id(&b.backend) || !valid_id(&b.target)
            || !sha256(&b.artifact_sha256) || !sha256(&b.compiler_sha256) || !sha256(&b.config_sha256)
            || b.static_manifest_sha256.as_deref().is_some_and(|s| !sha256(s)) {
            return deny("invalid build identity");
        }
        let mut ids = HashSet::new();
        for s in &self.sites {
            if !valid_id(&s.semantic_id) || !ids.insert(&s.semantic_id) ||
                !valid_id(&s.symbol) || !valid_id(&s.file) || (s.line == 0) != (s.column == 0) ||
                !matches!(s.kind.as_str(), "function" | "region" | "branch" | "condition" |
                    "error" | "cleanup" | "ownership" | "cancellation" | "actor" | "resource") {
                return deny("invalid or duplicate coverage site");
            }
        }
        Ok(())
    }
    pub fn id(&self) -> Result<String> { self.validate()?; digest(self) }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub version: u32,
    pub run_id: String,
    pub map_id: String,
    pub test_id: String,
    pub complete: bool,
    pub passed: bool,
    pub lost_events: u64,
    // Dense indices correspond exactly to Map.sites. MAX is reserved for loss.
    pub hits: Vec<u32>,
    /// Producer-reported assertions, tied to this exact test and hit site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assertions: Vec<Assertion>,
}
impl Run {
    /// One run as a runner saw it. Assertions are never inferred from hits.
    pub(crate) fn observed(map_id: String, test_id: &str, hits: Vec<u32>, passed: bool, saturated: bool) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        Self {
            version: VERSION,
            run_id: format!("{test_id}@{nanos}"),
            map_id,
            test_id: test_id.to_string(),
            complete: !saturated,
            passed,
            lost_events: u64::from(saturated),
            hits,
            assertions: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    pub ordinal: u32,
    pub contract_id: String,
    pub passed: bool,
}

/// A stored position for reports: 0 means unknown and is reported as null.
pub(crate) fn known(position: i64) -> Option<i64> { (position != 0).then_some(position) }

const SCHEMA: &str = include_str!("schema.sql");
pub struct Store { conn: Connection }
impl Store {
    /// Budget for typed AQL queries, on the host only. An interrupted
    /// statement returns an error, never partial qualifying evidence.
    pub fn with_query_budget<T>(&self, query: impl FnOnce() -> Result<T>) -> Result<T> {
        crate::query_budget::run(&self.conn, 2000, std::time::Duration::from_secs(2), query)
    }

    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute_batch(include_str!("bound_receipt_schema.sql"))?;
        let version: u32 = tx.query_row("SELECT version FROM cov_schema WHERE singleton=1", [], |r| r.get(0))?;
        if version != VERSION { return deny("unsupported coverage database schema"); }
        tx.commit()?;
        Ok(Self { conn })
    }
    pub fn read_only(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::from_millis(250))?;
        conn.pragma_update(None, "query_only", "ON")?;
        conn.pragma_update(None, "trusted_schema", "OFF")?;
        let version: u32 = conn.query_row("SELECT version FROM cov_schema WHERE singleton=1", [], |r| r.get(0))?;
        if version != VERSION { return deny("unsupported coverage database schema"); }
        Ok(Self { conn })
    }
    pub fn import_map(&mut self, map: &Map) -> Result<String> {
        let tx = self.conn.transaction()?;
        let id = Self::import_map_tx(&tx, map)?;
        tx.commit()?;
        Ok(id)
    }

    /// Publish one map and its unbound execution receipt atomically.
    /// If any validation or insertion fails, neither a new map nor a
    /// partial run becomes visible. Standalone imports remain separate APIs.
    pub fn import_map_and_run(&mut self, map: &Map, run: &Run) -> Result<String> {
        self.import_map_and_run_inner(map, run, None)
    }

    /// Publish the map, bound receipt and every dependent row together.
    pub fn import_map_and_bound_run(&mut self, map: &Map, receipt: &bound_receipts::BoundRun) -> Result<String> {
        Self::validate_bound_run(receipt)?;
        self.import_map_and_run_inner(map, &receipt.run, Some(&receipt.binding))
    }

    fn import_map_and_run_inner(&mut self, map: &Map, run: &Run, binding: Option<&bound_receipts::Binding>) -> Result<String> {
        if map.id()? != run.map_id { return deny("run map identity mismatch"); }
        let tx = self.conn.transaction()?;
        let id = Self::import_map_tx(&tx, map)?;
        Self::import_run_tx(&tx, run, binding)?;
        tx.commit()?;
        Ok(id)
    }

    fn import_map_tx(tx: &rusqlite::Transaction<'_>, map: &Map) -> Result<String> {
        let id = map.id()?;
        let json = serde_json::to_string(map)?;
        let existing: Option<String> = tx.query_row("SELECT payload FROM cov_maps WHERE map_id=?1", [&id], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            if old != json { return deny("map identity collision"); }
        } else {
            tx.execute("INSERT INTO cov_maps(map_id,payload,backend,target,source_tree,site_count) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id,json,map.build.backend,map.build.target,map.build.source_tree,map.sites.len() as i64])?;
            for (i,s) in map.sites.iter().enumerate() {
                tx.execute("INSERT INTO cov_sites VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![id,i as i64,s.semantic_id,s.kind,s.symbol,s.file,s.line,s.column])?;
            }
        }
        Ok(id)
    }
    pub fn import_run(&mut self, run: &Run) -> Result<()> {
        self.import_run_inner(run,None)
    }
    pub fn import_bound_run(&mut self, receipt:&bound_receipts::BoundRun)->Result<()> {
        Self::validate_bound_run(receipt)?;
        self.import_run_inner(&receipt.run,Some(&receipt.binding))
    }
    fn validate_bound_run(receipt: &bound_receipts::BoundRun) -> Result<()> {
        receipt.binding.validate()?;
        if !bound_receipts::portable_id(&receipt.run.run_id) || !bound_receipts::portable_id(&receipt.run.test_id) {
            return deny("invalid portable bound test or run ID");
        }
        Ok(())
    }
    fn import_run_inner(&mut self, run: &Run, binding:Option<&bound_receipts::Binding>) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::import_run_tx(&tx, run, binding)?;
        tx.commit()?;
        Ok(())
    }
    fn import_run_tx(tx: &rusqlite::Transaction<'_>, run: &Run, binding:Option<&bound_receipts::Binding>) -> Result<()> {
        if run.version != VERSION || !valid_id(&run.run_id) || !valid_id(&run.test_id) || !sha256(&run.map_id) {
            return deny("invalid run identity");
        }
        if run.complete && (run.lost_events != 0 || run.hits.contains(&u32::MAX)) {
            return deny("complete run claims lost or saturated evidence");
        }
        if run.assertions.len()>1_000_000 { return deny("assertion budget exceeded"); }
        let mut unique=HashSet::new();
        for a in &run.assertions {
            if !valid_id(&a.contract_id) || !unique.insert((a.ordinal,&a.contract_id))
                || !run.hits.get(a.ordinal as usize).is_some_and(|n| *n>0 && *n<u32::MAX)
                || (run.passed && !a.passed) {
                return deny("duplicate, invalid, unhit or contradictory assertion");
            }
        }
        let fingerprint = digest(run)?;
        let n: i64 = tx.query_row("SELECT site_count FROM cov_maps WHERE map_id=?1", [&run.map_id], |r| r.get(0))?;
        if n != run.hits.len() as i64 { return deny("counter count does not match map"); }
        if let Some(b)=binding {
            let payload:String=tx.query_row("SELECT payload FROM cov_maps WHERE map_id=?1",[&run.map_id],|r|r.get(0))?;
            let map:Map=serde_json::from_str(&payload)?;
            if map.id()?!=run.map_id || map.build.artifact_sha256!=b.artifact_sha256 {
                return deny("bound receipt artifact or map mismatch");
            }
        }
        let existing: Option<String> = tx.query_row("SELECT fingerprint FROM cov_runs WHERE run_id=?1", [&run.run_id], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            if old != fingerprint { return deny("conflicting run ID"); }
            let previous:Option<bound_receipts::Binding>=tx.query_row(
                "SELECT test_sha256,inventory_sha256,artifact_sha256 FROM cov_run_bindings_v1 WHERE run_id=?1 AND map_id=?2",
                params![run.run_id,run.map_id],|r|Ok(bound_receipts::Binding{
                    test_sha256:r.get(0)?,inventory_sha256:r.get(1)?,artifact_sha256:r.get(2)?
                })).optional()?;
            if previous.as_ref()!=binding {return deny("conflicting or retroactive receipt binding");}
        } else {
            tx.execute("INSERT INTO cov_runs VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![run.run_id,run.map_id,run.test_id,run.complete,run.passed,run.lost_events.to_string(),fingerprint])?;
            if let Some(b)=binding {
                tx.execute("INSERT INTO cov_run_bindings_v1 VALUES (?1,?2,?3,?4,?5)",
                    params![run.run_id,run.map_id,b.test_sha256,b.inventory_sha256,b.artifact_sha256])?;
            }
            for (i,count) in run.hits.iter().enumerate().filter(|(_,n)| **n != 0) {
                tx.execute("INSERT INTO cov_hits VALUES (?1,?2,?3,?4)", params![run.run_id,run.map_id,i as i64,*count])?;
            }
            for a in &run.assertions {
                tx.execute("INSERT INTO cov_assertions VALUES (?1,?2,?3,?4,?5)",
                    params![run.run_id,run.map_id,a.ordinal,a.contract_id,a.passed])?;
            }
        }
        Ok(())
    }
    fn check_map(&self, map: &str) -> Result<()> {
        if !sha256(map) { return deny("invalid map ID"); }
        let exists: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM cov_maps WHERE map_id=?1)", [map], |r| r.get(0))?;
        if !exists { return deny("unknown map ID"); }
        Ok(())
    }
    pub fn list_maps(&self, after: &str, limit: u32) -> Result<Vec<serde_json::Value>> {
        if (!after.is_empty() && !sha256(after)) || !(1..=1000).contains(&limit) { return deny("invalid pagination"); }
        let mut stmt=self.conn.prepare("SELECT map_id,backend,target,source_tree,site_count FROM cov_maps WHERE map_id>?1 ORDER BY map_id LIMIT ?2")?;
        let rows=stmt.query_map(params![after,limit], |r| Ok(serde_json::json!({
            "map_id":r.get::<_,String>(0)?,"backend":r.get::<_,String>(1)?,"target":r.get::<_,String>(2)?,
            "source_tree":r.get::<_,String>(3)?,"site_count":r.get::<_,i64>(4)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn summary(&self, map: &str) -> Result<serde_json::Value> {
        self.check_map(map)?;
        let tx=self.conn.unchecked_transaction()?;
        let (total,covered): (i64,i64) = tx.query_row(
            "SELECT COUNT(*),COALESCE(SUM(CASE WHEN EXISTS(SELECT 1 FROM cov_eligible_hits h WHERE h.map_id=s.map_id AND h.ordinal=s.ordinal) THEN 1 ELSE 0 END),0) FROM cov_sites s WHERE s.map_id=?1",
            [map], |r| Ok((r.get(0)?,r.get(1)?)))?;
        let (runs,bad): (i64,i64) = tx.query_row(
            "SELECT COUNT(*),COALESCE(SUM(CASE WHEN complete=0 OR passed=0 THEN 1 ELSE 0 END),0) FROM cov_runs WHERE map_id=?1",
            [map], |r| Ok((r.get(0)?,r.get(1)?)))?;
        let mut stmt = tx.prepare("SELECT s.kind,COUNT(*),SUM(CASE WHEN EXISTS(SELECT 1 FROM cov_eligible_hits h WHERE h.map_id=s.map_id AND h.ordinal=s.ordinal) THEN 1 ELSE 0 END) FROM cov_sites s WHERE s.map_id=?1 GROUP BY s.kind ORDER BY s.kind")?;
        let kinds = stmt.query_map([map], |r| Ok(serde_json::json!({"kind":r.get::<_,String>(0)?,"total":r.get::<_,i64>(1)?,"covered":r.get::<_,i64>(2)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        tx.commit()?;
        Ok(serde_json::json!({"map_id":map,"total":total,"covered":covered,"runs":runs,"failed_or_incomplete_runs":bad,
            "declared_sites_gate": total>0 && total==covered && runs>0 && bad==0,
            "g8_certified":false,"kinds":kinds,"scope":"declared sites only; compiler completeness, receipt authenticity and correctness not established"}))
    }
    pub fn uncovered(&self, map: &str, after: i64, limit: u32) -> Result<Vec<serde_json::Value>> {
        self.check_map(map)?;
        if after < -1 || !(1..=1000).contains(&limit) { return deny("invalid pagination"); }
        let mut stmt = self.conn.prepare("SELECT ordinal,semantic_id,kind,symbol,file,line,column_no FROM cov_sites s WHERE map_id=?1 AND ordinal>?2 AND NOT EXISTS(SELECT 1 FROM cov_eligible_hits h WHERE h.map_id=s.map_id AND h.ordinal=s.ordinal) ORDER BY ordinal LIMIT ?3")?;
        let rows = stmt.query_map(params![map,after,limit], |r| Ok(serde_json::json!({
            "ordinal":r.get::<_,i64>(0)?,"semantic_id":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,
            "symbol":r.get::<_,String>(3)?,"file":r.get::<_,String>(4)?,"line":known(r.get(5)?),"column":known(r.get(6)?)
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn tests_for(&self, map: &str, site: &str, after: &str, limit: u32) -> Result<Vec<String>> {
        self.check_map(map)?;
        if !valid_id(site) || after.len()>512 || !(1..=1000).contains(&limit) { return deny("invalid query"); }
        let mut stmt = self.conn.prepare("SELECT DISTINCT h.test_id FROM cov_eligible_hits h JOIN cov_sites s ON s.map_id=h.map_id AND s.ordinal=h.ordinal WHERE s.map_id=?1 AND s.semantic_id=?2 AND h.test_id>?3 ORDER BY h.test_id LIMIT ?4")?;
        let rows=stmt.query_map(params![map,site,after,limit], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }
}

pub mod aql;

pub mod service;

mod query_budget;

#[cfg(test)]
mod atomic_collection_tests {
    use super::*;

    fn store() -> Store {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch(include_str!("bound_receipt_schema.sql")).unwrap();
        Store { conn }
    }

    fn fixture(source: &str, run_id: &str) -> (Map, Run) {
        let map = Map {
            version: VERSION,
            build: Build {
                source_tree: source.into(),
                artifact_sha256: "a".repeat(64),
                compiler_sha256: "b".repeat(64),
                config_sha256: "c".repeat(64),
                static_manifest_sha256: None,
                backend: "rs".into(),
                target: "wasm".into(),
            },
            sites: vec![Site {
                semantic_id: "main/0".into(), kind: "function".into(),
                symbol: "main".into(), file: "test.atto".into(), line: 1, column: 1,
            }],
        };
        let run = Run {
            version: VERSION, run_id: run_id.into(), map_id: map.id().unwrap(),
            test_id: "test".into(), complete: true, passed: true,
            lost_events: 0, hits: vec![1], assertions: vec![],
        };
        (map, run)
    }

    fn counts(s: &Store) -> [i64; 6] {
        ["cov_maps", "cov_sites", "cov_runs", "cov_hits", "cov_assertions", "cov_run_bindings_v1"].map(|table|
            s.conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap())
    }

    #[test]
    fn combined_import_rolls_back_late_failure_and_preserves_prior_evidence() {
        let mut s = store();
        let (map, run) = fixture("prior", "prior-run");
        let id = s.import_map_and_run(&map, &run).unwrap();
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);
        assert_eq!(s.import_map_and_run(&map, &run).unwrap(), id);
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);

        let (new_map, new_run) = fixture("new", "new-run");
        let mut bad = new_run.clone();
        bad.hits.clear();
        assert!(s.import_map_and_run(&new_map, &bad).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);
        bad = new_run.clone();
        bad.run_id = run.run_id.clone();
        assert!(s.import_map_and_run(&new_map, &bad).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);
        bad = new_run.clone();
        bad.map_id = id.clone();
        assert!(s.import_map_and_run(&new_map, &bad).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);

        // Force a failure after map, site and run insertion.
        s.conn.execute_batch("CREATE TEMP TRIGGER reject_hit BEFORE INSERT ON cov_hits
            BEGIN SELECT RAISE(ABORT, 'injected hit write failure'); END;").unwrap();
        assert!(s.import_map_and_run(&new_map, &new_run).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 0]);
        assert_eq!(s.summary(&id).unwrap()["covered"], 1);
        s.conn.execute_batch("DROP TRIGGER reject_hit;").unwrap();

        assert_eq!(s.import_map_and_run(&new_map, &new_run).unwrap(), new_map.id().unwrap());
        assert_eq!(counts(&s), [2, 2, 2, 2, 0, 0]);
    }

    #[test]
    fn bound_publication_preserves_binding_and_rolls_back_late_assertion_failure() {
        let mut s = store();
        let (prior, run) = fixture("prior-bound", "prior-run");
        let receipt = bound_receipts::BoundRun {
            run,
            binding: bound_receipts::Binding {
                test_sha256: "d".repeat(64),
                inventory_sha256: "e".repeat(64),
                artifact_sha256: prior.build.artifact_sha256.clone(),
            },
        };
        let id = s.import_map_and_bound_run(&prior, &receipt).unwrap();
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 1]);
        assert_eq!(s.import_map_and_bound_run(&prior, &receipt).unwrap(), id);
        let mut conflict = receipt.clone();
        conflict.binding.test_sha256 = "f".repeat(64);
        assert!(s.import_map_and_bound_run(&prior, &conflict).is_err());
        assert!(s.import_map_and_run(&prior, &receipt.run).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 1]);

        let (new_map, mut new_run) = fixture("new-bound", "new-run");
        new_run.assertions.push(Assertion { ordinal: 0, contract_id: "contract".into(), passed: true });
        let next = bound_receipts::BoundRun { run: new_run, binding: receipt.binding.clone() };
        let mut bad = next.clone();
        bad.binding.artifact_sha256 = "f".repeat(64);
        assert!(s.import_map_and_bound_run(&new_map, &bad).is_err());
        bad = next.clone();
        bad.binding.inventory_sha256 = "invalid".into();
        assert!(s.import_map_and_bound_run(&new_map, &bad).is_err());
        bad = next.clone();
        bad.run.run_id = "nonportable@run".into();
        assert!(s.import_map_and_bound_run(&new_map, &bad).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 1]);

        // Fail after the map, run, binding and hit have already been inserted.
        s.conn.execute_batch("CREATE TEMP TRIGGER reject_assertion BEFORE INSERT ON cov_assertions
            BEGIN SELECT RAISE(ABORT, 'injected assertion write failure'); END;").unwrap();
        assert!(s.import_map_and_bound_run(&new_map, &next).is_err());
        assert_eq!(counts(&s), [1, 1, 1, 1, 0, 1]);
        assert_eq!(s.summary(&id).unwrap()["runs"], 1);
        s.conn.execute_batch("DROP TRIGGER reject_assertion;").unwrap();
        assert_eq!(s.import_map_and_bound_run(&new_map, &next).unwrap(), new_map.id().unwrap());
        assert_eq!(counts(&s), [2, 2, 2, 2, 1, 2]);

        // A previously unbound receipt may never acquire a retroactive binding.
        let (unbound_map, unbound_run) = fixture("unbound", "unbound-run");
        s.import_map_and_run(&unbound_map, &unbound_run).unwrap();
        let retroactive = bound_receipts::BoundRun { run: unbound_run, binding: receipt.binding };
        assert!(s.import_map_and_bound_run(&unbound_map, &retroactive).is_err());
        assert_eq!(counts(&s), [3, 3, 3, 3, 1, 2]);
    }
}
