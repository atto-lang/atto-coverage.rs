//! Shared typed CLI, MCP and browser query service.
use crate::{aql, Store, Result};
use serde_json::{json, Value};

pub fn call(store: &Store, p: &Value) -> Result<Value> {
    let name=p["name"].as_str().ok_or("missing tool name")?;
    if name=="execute_aql" {
        let q=aql::parse(aql::Service::Coverage,aql::query_text(&p["arguments"])?)?;
        return call(store,&json!({"name":q.name,"arguments":q.args}));
    }
    let a=p["arguments"].as_object().ok_or("missing arguments")?;
    let allowed: &[&str] = match name {
        "list_coverage_maps" => &["after","limit"],
        "coverage_summary" => &["map_id"],
        "find_uncovered_sites" => &["map_id","after","limit"],
        "find_tests_covering" => &["map_id","semantic_id","after","limit"],
        "fault_localization" => &["map_id","formula","limit"],
        _ => return Err("unknown tool".into()),
    };
    if a.keys().any(|k| !allowed.contains(&k.as_str())) { return Err("unknown argument".into()); }
    let limit=match a.get("limit") {
        None=>100,
        Some(v)=>u32::try_from(v.as_u64().ok_or("invalid limit")?)?,
    };
    if name=="list_coverage_maps" {
        return Ok(json!(store.list_maps(match a.get("after") {
            None=>"", Some(v)=>v.as_str().ok_or("invalid after")?,
        },limit)?));
    }
    let map=a.get("map_id").and_then(Value::as_str).ok_or("missing map_id")?;
    match name {
        "coverage_summary" => store.summary(map),
        "fault_localization" => store.fault_localization(map, crate::localize::Formula::parse(a.get("formula").and_then(Value::as_str).unwrap_or("ochiai"))?, limit),
        "find_uncovered_sites" => Ok(json!(store.uncovered(map,match a.get("after") {
            None=>-1, Some(v)=>v.as_i64().ok_or("invalid after")?,
        },limit)?)),
        "find_tests_covering" => Ok(json!(store.tests_for(map,a.get("semantic_id").and_then(Value::as_str).ok_or("missing semantic_id")?,
            match a.get("after") {None=>"",Some(v)=>v.as_str().ok_or("invalid after")?},limit)?)),
        _ => Err("unknown tool".into()),
    }
}
