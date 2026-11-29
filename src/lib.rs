#![forbid(unsafe_code)]

pub mod qualification;
pub mod inventory;
pub mod exec;
pub mod pr;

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
                !valid_id(&s.symbol) || !valid_id(&s.file) || s.line == 0 || s.column == 0 ||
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
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    pub ordinal: u32,
    pub contract_id: String,
    pub passed: bool,
}

// Check the denormalized projection against the content-addressed map in
// the caller's existing SQLite snapshot. This detects accidental corruption
// or mismatched materialization, not an authenticated database or producer.
pub(crate) fn verified_map(conn: &Connection, id: &str) -> Result<Map> {
    if !sha256(id) { return deny("invalid map ID"); }
    let (payload, backend, target, tree, count): (String, String, String, String, i64) =
        conn.query_row("SELECT payload,backend,target,source_tree,site_count FROM cov_maps WHERE map_id=?1",
            [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    let map: Map = serde_json::from_str(&payload)?;
    if map.id()? != id || count != map.sites.len() as i64 ||
        backend != map.build.backend || target != map.build.target || tree != map.build.source_tree {
        return deny("map identity or metadata mismatch");
    }
    let mut stmt = conn.prepare("SELECT ordinal,semantic_id,kind,symbol,file,line,column_no FROM cov_sites WHERE map_id=?1 ORDER BY ordinal")?;
    let mut rows = stmt.query([id])?;
    for (i, site) in map.sites.iter().enumerate() {
        let row = rows.next()?.ok_or("missing materialized coverage site")?;
        if row.get::<_,i64>(0)? != i as i64 ||
            row.get::<_,String>(1)? != site.semantic_id || row.get::<_,String>(2)? != site.kind ||
            row.get::<_,String>(3)? != site.symbol || row.get::<_,String>(4)? != site.file ||
            row.get::<_,u32>(5)? != site.line || row.get::<_,u32>(6)? != site.column {
            return deny("materialized coverage site differs from map");
        }
    }
    if rows.next()?.is_some() { return deny("unexpected materialized coverage site"); }
    Ok(map)
}

// Reject internally contradictory persisted receipts, even if a different
// run covers the same site. Ordinary failed/incomplete receipts remain
// reportable. This does not authenticate receipt provenance or fingerprints.
pub(crate) fn verify_receipt_consistency(conn: &Connection, id: &str) -> Result<()> {
    let inconsistent: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM cov_runs r WHERE r.map_id=?1 AND (
            (r.complete=1 AND (r.lost_events!='0' OR EXISTS(
              SELECT 1 FROM cov_hits h WHERE h.run_id=r.run_id AND h.map_id=r.map_id AND h.count=4294967295)))
            OR (r.passed=1 AND EXISTS(
              SELECT 1 FROM cov_assertions a WHERE a.run_id=r.run_id AND a.map_id=r.map_id AND a.passed=0))))",
        [id], |r| r.get(0))?;
    if inconsistent { return deny("contradictory materialized coverage receipt"); }
    // SQLite INTEGER affinity does not forbid real-valued counts. Foreign
    // keys may also have been disabled by another writer. Never qualify
    // dangling or non-integral evidence simply because it joins a view.
    let invalid_projection: bool = conn.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM cov_hits h
           LEFT JOIN cov_runs r ON r.run_id=h.run_id AND r.map_id=h.map_id
           LEFT JOIN cov_sites s ON s.map_id=h.map_id AND s.ordinal=h.ordinal
           WHERE h.map_id=?1 AND (r.run_id IS NULL OR s.ordinal IS NULL
             OR typeof(h.ordinal)!='integer' OR typeof(h.count)!='integer'
             OR h.count NOT BETWEEN 1 AND 4294967295)
           UNION ALL
           SELECT 1 FROM cov_assertions a
           LEFT JOIN cov_hits h ON h.run_id=a.run_id AND h.map_id=a.map_id AND h.ordinal=a.ordinal
           WHERE a.map_id=?1 AND (h.run_id IS NULL OR h.count=4294967295
             OR typeof(a.ordinal)!='integer' OR typeof(a.passed)!='integer'
             OR a.passed NOT IN (0,1)))",
        [id], |r| r.get(0))?;
    if invalid_projection { return deny("invalid persisted hit or assertion projection"); }
    Ok(())
}

// Idempotent replay must be exact even when a database was damaged outside
// the importer. Assertion ordering is already bound by the saved fingerprint;
// compare the relational assertion set independently of row order.
fn verify_replayed_run(conn: &Connection, run: &Run) -> Result<()> {
    let header: (String, String, bool, bool, String) = conn.query_row(
        "SELECT map_id,test_id,complete,passed,lost_events FROM cov_runs WHERE run_id=?1",
        [&run.run_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    if header != (run.map_id.clone(), run.test_id.clone(), run.complete, run.passed, run.lost_events.to_string()) {
        return deny("replayed run header differs from materialized receipt");
    }
    let mut stmt = conn.prepare("SELECT map_id,ordinal,count FROM cov_hits WHERE run_id=?1 ORDER BY ordinal")?;
    let mut rows = stmt.query([&run.run_id])?;
    for (i, n) in run.hits.iter().enumerate().filter(|(_, n)| **n != 0) {
        let row = rows.next()?.ok_or("missing materialized hit")?;
        if row.get::<_,String>(0)? != run.map_id || row.get::<_,i64>(1)? != i as i64 || row.get::<_,u32>(2)? != *n {
            return deny("replayed run hit differs from materialized receipt");
        }
    }
    if rows.next()?.is_some() { return deny("unexpected materialized hit"); }
    drop(rows);
    drop(stmt);
    let expected: std::collections::BTreeSet<_> = run.assertions.iter()
        .map(|a| (a.ordinal, a.contract_id.clone(), a.passed)).collect();
    let mut stmt = conn.prepare("SELECT map_id,ordinal,contract_id,passed FROM cov_assertions WHERE run_id=?1")?;
    let mut rows = stmt.query([&run.run_id])?;
    let mut actual = std::collections::BTreeSet::new();
    while let Some(row) = rows.next()? {
        if row.get::<_,String>(0)? != run.map_id ||
            !actual.insert((row.get::<_,u32>(1)?,row.get::<_,String>(2)?,row.get::<_,bool>(3)?)) ||
            actual.len() > expected.len() {
            return deny("unexpected or duplicate materialized assertion");
        }
    }
    if actual != expected { return deny("replayed run assertions differ from materialized receipt"); }
    Ok(())
}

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
        let id = map.id()?;
        let json = serde_json::to_string(map)?;
        let tx = self.conn.transaction()?;
        let existing: Option<String> = tx.query_row("SELECT payload FROM cov_maps WHERE map_id=?1", [&id], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            if old != json { return deny("map identity collision"); }
            verified_map(&tx, &id)?;
        } else {
            tx.execute("INSERT INTO cov_maps(map_id,payload,backend,target,source_tree,site_count) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id,json,map.build.backend,map.build.target,map.build.source_tree,map.sites.len() as i64])?;
            for (i,s) in map.sites.iter().enumerate() {
                tx.execute("INSERT INTO cov_sites VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![id,i as i64,s.semantic_id,s.kind,s.symbol,s.file,s.line,s.column])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }
    pub fn import_run(&mut self, run: &Run) -> Result<()> {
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
        let tx = self.conn.transaction()?;
        let n = verified_map(&tx, &run.map_id)?.sites.len() as i64;
        if n != run.hits.len() as i64 { return deny("counter count does not match map"); }
        let existing: Option<String> = tx.query_row("SELECT fingerprint FROM cov_runs WHERE run_id=?1", [&run.run_id], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            if old != fingerprint { return deny("conflicting run ID"); }
            // A matching saved fingerprint alone does not establish that the
            // materialized rows still describe the submitted receipt.
            verify_replayed_run(&tx, run)?;
        } else {
            tx.execute("INSERT INTO cov_runs VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![run.run_id,run.map_id,run.test_id,run.complete,run.passed,run.lost_events.to_string(),fingerprint])?;
            for (i,count) in run.hits.iter().enumerate().filter(|(_,n)| **n != 0) {
                tx.execute("INSERT INTO cov_hits VALUES (?1,?2,?3,?4)", params![run.run_id,run.map_id,i as i64,*count])?;
            }
            for a in &run.assertions {
                tx.execute("INSERT INTO cov_assertions VALUES (?1,?2,?3,?4,?5)",
                    params![run.run_id,run.map_id,a.ordinal,a.contract_id,a.passed])?;
            }
        }
        tx.commit()?;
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
        let tx=self.conn.unchecked_transaction()?;
        let declared = verified_map(&tx, map)?.sites.len() as i64;
        verify_receipt_consistency(&tx, map)?;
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
            "declared_sites_gate": total>0 && total==declared && total==covered && runs>0 && bad==0,
            "g8_certified":false,"kinds":kinds,"scope":"declared sites only; compiler completeness, receipt authenticity and correctness not established"}))
    }
    pub fn uncovered(&self, map: &str, after: i64, limit: u32) -> Result<Vec<serde_json::Value>> {
        self.check_map(map)?;
        if after < -1 || !(1..=1000).contains(&limit) { return deny("invalid pagination"); }
        let mut stmt = self.conn.prepare("SELECT ordinal,semantic_id,kind,symbol,file,line,column_no FROM cov_sites s WHERE map_id=?1 AND ordinal>?2 AND NOT EXISTS(SELECT 1 FROM cov_eligible_hits h WHERE h.map_id=s.map_id AND h.ordinal=s.ordinal) ORDER BY ordinal LIMIT ?3")?;
        let rows = stmt.query_map(params![map,after,limit], |r| Ok(serde_json::json!({
            "ordinal":r.get::<_,i64>(0)?,"semantic_id":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,
            "symbol":r.get::<_,String>(3)?,"file":r.get::<_,String>(4)?,"line":r.get::<_,u32>(5)?,"column":r.get::<_,u32>(6)?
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
mod projection_integrity_tests {
    use super::*;
    use crate::qualification::QualificationPolicy;

    fn fixture() -> (Store, Map, QualificationPolicy) {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let map = Map { version: VERSION,
            build: Build { source_tree: "tree".into(), artifact_sha256: "a".repeat(64),
                compiler_sha256: "b".repeat(64), config_sha256: "c".repeat(64),
                static_manifest_sha256: None, backend: "atto-source.rs".into(), target: "wasm32".into() },
            sites: (0..2).map(|i| Site { semantic_id: format!("s{i}"), kind: "region".into(),
                symbol: "f".into(), file: "f.atto".into(), line: i+1, column: 1 }).collect() };
        let id = store.import_map(&map).unwrap();
        store.import_run(&Run { version: VERSION, run_id: "r".into(), map_id: id.clone(),
            test_id: "t".into(), complete: true, passed: true, lost_events: 0,
            hits: vec![1,1], assertions: vec![] }).unwrap();
        let policy = QualificationPolicy { version: VERSION, map_id: id,
            expected_tests: vec!["t".into()], required_kinds: vec!["region".into()],
            required_assertions: vec![] };
        (store, map, policy)
    }

    #[test]
    fn exact_projection_and_complete_receipts_still_pass() {
        let (mut store, map, p) = fixture();
        assert_eq!(store.summary(&p.map_id).unwrap()["declared_sites_gate"], true);
        assert_eq!(store.qualify(&p).unwrap()["policy_gate"], true);
        assert_eq!(store.import_map(&map).unwrap(), p.map_id);
    }

    #[test]
    fn missing_or_changed_materialized_rows_cannot_shrink_or_relabel_gate() {
        for sql in [
            "DELETE FROM cov_hits WHERE ordinal=1; DELETE FROM cov_sites WHERE ordinal=1;",
            "UPDATE cov_sites SET semantic_id='wrong' WHERE ordinal=1",
            "UPDATE cov_sites SET file='different.atto' WHERE ordinal=1",
            "UPDATE cov_sites SET line=99 WHERE ordinal=1",
            "UPDATE cov_sites SET column_no=99 WHERE ordinal=1",
            "UPDATE cov_sites SET kind='branch' WHERE ordinal=1",
            "UPDATE cov_sites SET symbol='other' WHERE ordinal=1",
            "UPDATE cov_maps SET site_count=1",
            "UPDATE cov_maps SET target='different'",
            "UPDATE cov_maps SET backend='different'",
            "UPDATE cov_maps SET source_tree='different'",
            "UPDATE cov_maps SET payload='{}'",
        ] {
            let (mut store, map, p) = fixture();
            store.conn.execute_batch(sql).unwrap();
            assert!(store.summary(&p.map_id).is_err(), "{sql}");
            assert!(store.qualify(&p).is_err(), "{sql}");
            assert!(store.import_map(&map).is_err(), "{sql}");
        }
    }

    #[test]
    fn inconsistent_complete_or_passing_receipt_fails_even_with_other_hits() {
        for sql in [
            "UPDATE cov_runs SET lost_events='1'",
            "UPDATE cov_hits SET count=4294967295 WHERE ordinal=1",
            "INSERT INTO cov_assertions SELECT run_id,map_id,ordinal,'bad',0 FROM cov_hits WHERE ordinal=0",
        ] {
            let (mut store, _, p) = fixture();
            store.import_run(&Run { version: VERSION, run_id: "other".into(), map_id: p.map_id.clone(),
                test_id: "other".into(), complete: true, passed: true, lost_events: 0,
                hits: vec![1,1], assertions: vec![] }).unwrap();
            store.conn.execute_batch(sql).unwrap();
            assert!(store.summary(&p.map_id).is_err(), "{sql}");
            assert!(store.qualify(&p).is_err(), "{sql}");
        }
    }
}

#[cfg(test)]
mod replay_integrity_tests {
    use super::*;
    fn fixture() -> (Store, Run) {
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:VERSION,build:Build{source_tree:"tree".into(),artifact_sha256:"a".repeat(64),
            compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),static_manifest_sha256:None,
            backend:"atto-source.rs".into(),target:"wasm32".into()},
            sites:(0..3).map(|i|Site{semantic_id:format!("s{i}"),kind:"region".into(),symbol:"f".into(),
                file:"f.atto".into(),line:i+1,column:1}).collect()};
        let id=store.import_map(&map).unwrap();
        let run=Run{version:VERSION,run_id:"r".into(),map_id:id,test_id:"t".into(),
            complete:true,passed:true,lost_events:0,hits:vec![1,0,3],
            assertions:vec![Assertion{ordinal:2,contract_id:"z".into(),passed:true},
                Assertion{ordinal:0,contract_id:"a".into(),passed:true}]};
        store.import_run(&run).unwrap();
        (store,run)
    }
    #[test]
    fn unchanged_replay_accepts_unordered_assertions() {
        let (mut store,run)=fixture();
        store.import_run(&run).unwrap();
        assert_eq!(store.conn.query_row("SELECT COUNT(*) FROM cov_runs",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    #[test]
    fn unchanged_fingerprint_does_not_hide_changed_rows() {
        for sql in [
            "UPDATE cov_runs SET test_id='wrong'",
            "UPDATE cov_runs SET complete=0",
            "UPDATE cov_runs SET passed=0",
            "UPDATE cov_runs SET lost_events='1'",
            "UPDATE cov_hits SET count=9 WHERE ordinal=0",
            "DELETE FROM cov_assertions WHERE ordinal=2",
            "UPDATE cov_assertions SET contract_id='changed' WHERE ordinal=0",
            "UPDATE cov_assertions SET passed=0 WHERE ordinal=0",
            "DELETE FROM cov_hits WHERE ordinal=0; ",
            "INSERT INTO cov_hits SELECT run_id,map_id,1,1 FROM cov_runs",
        ] {
            let (mut store,run)=fixture();
            // Remove dependent assertion first when deleting the hit.
            if sql.starts_with("DELETE FROM cov_hits") {
                store.conn.execute_batch("DELETE FROM cov_assertions WHERE ordinal=0;").unwrap();
            }
            store.conn.execute_batch(sql).unwrap();
            assert!(store.import_run(&run).is_err(),"{sql}");
        }
    }
}

#[cfg(test)]
mod relational_evidence_tests {
    use super::*;
    use crate::qualification::QualificationPolicy;
    fn fixture() -> (Store, Run, QualificationPolicy) {
        let mut store=Store::open(Path::new(":memory:")).unwrap();
        let map=Map{version:VERSION,build:Build{source_tree:"tree".into(),artifact_sha256:"a".repeat(64),
            compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),static_manifest_sha256:None,
            backend:"atto-source.rs".into(),target:"wasm32".into()},
            sites:vec![Site{semantic_id:"s0".into(),kind:"region".into(),symbol:"f".into(),
                file:"f.atto".into(),line:1,column:1}]};
        let id=store.import_map(&map).unwrap();
        let run=Run{version:VERSION,run_id:"r".into(),map_id:id.clone(),test_id:"t".into(),
            complete:true,passed:true,lost_events:0,hits:vec![1],assertions:vec![]};
        store.import_run(&run).unwrap();
        let policy=QualificationPolicy{version:VERSION,map_id:id,expected_tests:vec!["t".into()],
            required_kinds:vec!["region".into()],required_assertions:vec![]};
        (store,run,policy)
    }
    #[test]
    fn real_affinity_and_orphan_mutations_fail_closed() {
        for sql in [
            "UPDATE cov_hits SET count=1.5",
            "INSERT INTO cov_hits SELECT 'orphan',map_id,ordinal,1 FROM cov_hits",
            "INSERT INTO cov_hits SELECT run_id,map_id,ordinal+1,1 FROM cov_hits",
            "INSERT INTO cov_assertions SELECT 'orphan',map_id,ordinal,'c',1 FROM cov_hits",
            "UPDATE cov_runs SET complete=0; UPDATE cov_hits SET count=4294967295; INSERT INTO cov_assertions SELECT run_id,map_id,ordinal,'c',1 FROM cov_hits",
        ] {
            let (store,_,policy)=fixture();
            assert_eq!(store.qualify(&policy).unwrap()["policy_gate"],true);
            store.conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
            store.conn.execute_batch(sql).unwrap();
            assert!(store.summary(&policy.map_id).is_err(),"{sql}");
            assert!(store.qualify(&policy).is_err(),"{sql}");
        }
    }
    #[test]
    fn import_run_does_not_trust_damaged_map_projection() {
        let (mut store,mut run,_)=fixture();
        store.conn.execute_batch("UPDATE cov_sites SET symbol='wrong'").unwrap();
        run.run_id="next".into();
        assert!(store.import_run(&run).is_err());
        assert_eq!(store.conn.query_row("SELECT COUNT(*) FROM cov_runs",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
}
