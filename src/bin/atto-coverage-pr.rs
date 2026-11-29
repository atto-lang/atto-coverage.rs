//! Read-only PR coverage evidence comparison for two exact candidate maps.
//! This does not run tests, attest producers, or certify G8.
#![forbid(unsafe_code)]
use atto_coverage::Map;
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
fn analyze(db: &Connection, a: &[String]) -> Result<Value> {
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
    let changes=delta(&bs,&hs,be,he);
    tx.commit()?;
    Ok(json!({"schema":"atto-pr-coverage-delta-v1","base_map":a[0],"head_map":a[1],
        "base_tree":a[2],"head_tree":a[3],"base_manifest":a[4],"head_manifest":a[5],
        "backend":b.build.backend,"target":b.build.target,
        "base_has_eligible_run":be,"head_has_eligible_run":he,"changes":changes,
        "merge_eligible":false,"scope":"declared map identities and observed hits only; no test-inventory equivalence, producer attestation, fresh GitHub refs or semantic proof"}))
}
fn run() -> Result<()> {
    let args:Vec<String>=std::env::args().skip(1).collect();
    if args.len()!=7 { return Err("usage: atto-coverage-pr DB BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST".into()); }
    let db=Connection::open_with_flags(Path::new(&args[0]),OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    println!("{}",analyze(&db,&args[1..])?);
    Ok(())
}
fn main() { if let Err(e)=run(){eprintln!("{e}");std::process::exit(1);} }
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
}
