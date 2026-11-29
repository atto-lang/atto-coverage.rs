#![forbid(unsafe_code)]
use atto_coverage::{Map, Run, Store, Result, aql};
use atto_coverage::qualification::QualificationPolicy;
use atto_coverage::inventory::Inventory;
use std::{fs::File, io::{self, BufRead, Read, Write}, path::Path};
use serde_json::{json, Value};

fn load<T: serde::de::DeserializeOwned>(path: &str) -> Result<T> {
    const MAX: u64 = 128 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX { return Err("input exceeds 128 MiB".into()); }
    Ok(serde_json::from_slice(&bytes)?)
}
fn arg<'a>(a: &'a [String], i: usize) -> Result<&'a str> {
    a.get(i).map(String::as_str).ok_or_else(|| "missing argument".into())
}
fn run() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.is_empty() {
        return Err("atto coverage: automatic instrumented build/test workflow is not implemented yet; use atto coverage --help for evidence commands".into());
    }
    if a.len()==1 && matches!(a[0].as_str(),"--help"|"-h"|"help") {
        println!("atto coverage\n  import-map DB MAP_JSON\n  import-run DB RUN_JSON\n  list-maps DB\n  summary DB MAP_ID\n  gate DB MAP_ID\n  qualify DB POLICY_JSON\n  qualify-semantic DB POLICY_JSON\n  plan-probes INVENTORY_JSON\n  verify-map INVENTORY_JSON MAP_JSON\n  aql DB QUERY\n  mcp DB\nAutomatic build/test workflow pending compiler integration.");
        return Ok(());
    }
    let cmd=arg(&a,0)?;
    // Compiler-facing commands do not require a database.
    match (cmd,a.len()) {
        ("plan-probes",2) => {
            println!("{}", serde_json::to_string(&load::<Inventory>(arg(&a,1)?)?.plan()?)?);
            return Ok(());
        }
        ("verify-map",3) => {
            let inventory=load::<Inventory>(arg(&a,1)?)?;
            let map=load::<Map>(arg(&a,2)?)?;
            let id=inventory.verify_lowered_map(&map)?;
            println!("{}", json!({"map_id":id,"inventory_matches":true,"g8_certified":false}));
            return Ok(());
        }
        ("plan-probes" | "verify-map",_) => return Err("usage: plan-probes INVENTORY_JSON or verify-map INVENTORY_JSON MAP_JSON".into()),
        _ => {}
    }
    let db=Path::new(arg(&a,1)?);
    match (cmd,a.len()) {
        ("import-map",3) => println!("{}", Store::open(db)?.import_map(&load::<Map>(arg(&a,2)?)?)?),
        ("import-run",3) => Store::open(db)?.import_run(&load::<Run>(arg(&a,2)?)?)?,
        ("list-maps",2) => println!("{}", json!(Store::read_only(db)?.list_maps("",100)?)),
        ("summary",3) => println!("{}", Store::read_only(db)?.summary(arg(&a,2)?)?),
        ("gate",3) => {
            let v=Store::read_only(db)?.summary(arg(&a,2)?)?;
            println!("{v}");
            if v["declared_sites_gate"] != true { return Err("declared site coverage gate failed".into()); }
        }
        ("qualify",3) | ("qualify-semantic",3) => {
            let policy=load::<QualificationPolicy>(arg(&a,2)?)?;
            let v=Store::read_only(db)?.qualify(&policy)?;
            println!("{v}");
            let gate=if cmd=="qualify-semantic" {"semantic_gate"} else {"policy_gate"};
            if v[gate] != true { return Err("coverage qualification policy failed".into()); }
        }
        ("aql",3) => { let q=aql::parse(aql::Service::Coverage,arg(&a,2)?)?; println!("{}",call(&Store::read_only(db)?,&json!({"name":q.name,"arguments":q.args}))?); },
        ("mcp",2) => serve(&Store::read_only(db)?)?,
        _ => return Err("usage: atto coverage {import-map|import-run|summary|gate|qualify|qualify-semantic} DB INPUT_OR_MAP_ID; atto coverage {mcp|list-maps} DB".into()),
    }
    Ok(())
}
fn tools() -> Value {
    let map=json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
    json!([
        {"name":"execute_aql","description":"Execute bounded typed AQL v0; no SQL","inputSchema":{"type":"object","properties":{"query":{"type":"string","maxLength":8192}},"required":["query"],"additionalProperties":false}},
        {"name":"list_coverage_maps","description":"Discover exact coverage maps, paginated by map ID","inputSchema":{"type":"object","properties":{"after":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":1000}},"additionalProperties":false}},
        {"name":"coverage_summary","description":"Coverage of declared sites for one exact map; not a proof","inputSchema":{"type":"object","properties":{"map_id":map},"required":["map_id"],"additionalProperties":false}},
        {"name":"find_uncovered_sites","description":"Uncovered declared sites, paginated by ordinal","inputSchema":{"type":"object","properties":{"map_id":map,"after":{"type":"integer","minimum":-1},"limit":{"type":"integer","minimum":1,"maximum":1000}},"required":["map_id"],"additionalProperties":false}},
        {"name":"find_tests_covering","description":"Passing complete tests covering a semantic site; paginate by test ID","inputSchema":{"type":"object","properties":{"map_id":map,"semantic_id":{"type":"string"},"after":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":1000}},"required":["map_id","semantic_id"],"additionalProperties":false}}
    ])
}
fn call(store: &Store, p: &Value) -> Result<Value> {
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
        "find_uncovered_sites" => Ok(json!(store.uncovered(map,match a.get("after") {
            None=>-1, Some(v)=>v.as_i64().ok_or("invalid after")?,
        },limit)?)),
        "find_tests_covering" => Ok(json!(store.tests_for(map,a.get("semantic_id").and_then(Value::as_str).ok_or("missing semantic_id")?,
            match a.get("after") {None=>"",Some(v)=>v.as_str().ok_or("invalid after")?},limit)?)),
        _ => Err("unknown tool".into()),
    }
}
fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn dispatch(store: &Store, v: Value, state: &mut u8) -> Option<Value> {
    let id=v.get("id").cloned().unwrap_or(Value::Null);
    if v["jsonrpc"] != "2.0" || !v["method"].is_string() || !(id.is_null() || id.is_string() || id.is_i64() || id.is_u64()) {
        return Some(error(Value::Null,-32600,"invalid request"));
    }
    let method=v["method"].as_str()?;
    if v.get("id").is_none() {
        if method=="notifications/initialized" && *state==1 { *state=2; }
        return None;
    }
    let result=match method {
        "initialize" if *state==0 => {
            if !v["params"]["protocolVersion"].is_string() { return Some(error(id,-32602,"protocolVersion required")); }
            *state=1;
            json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"atto-coverage","version":"0.1.0"}})
        }
        "ping" => json!({}),
        "tools/list" if *state==2 => json!({"tools":tools()}),
        "tools/call" if *state==2 => match call(store,&v["params"]) {
            Ok(data)=>json!({"content":[{"type":"text","text":data.to_string()}],"isError":false}),
            Err(e)=>json!({"content":[{"type":"text","text":e.to_string()}],"isError":true}),
        },
        _ => return Some(error(id,-32601,"unsupported method or not initialized")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn serve(store: &Store) -> Result<()> {
    let stdin=io::stdin();
    let mut input=stdin.lock();
    let mut out=io::stdout().lock();
    let mut state=0;
    loop {
        let mut line=Vec::new();
        let n=(&mut input).take(1024*1024+1).read_until(b'\n',&mut line)?;
        if n==0 { break; }
        if n>1024*1024 { return Err("MCP message exceeds 1 MiB".into()); }
        let response=match serde_json::from_slice(&line) {
            Ok(v)=>dispatch(store,v,&mut state),
            Err(_)=>Some(error(Value::Null,-32700,"parse error")),
        };
        if let Some(v)=response {
            writeln!(out,"{v}")?;
            out.flush()?;
        }
    }
    Ok(())
}
fn main() {
    if let Err(e)=run() { eprintln!("{e}"); std::process::exit(1); }
}
