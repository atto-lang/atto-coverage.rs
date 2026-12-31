#![forbid(unsafe_code)]
#[path = "../../src/local_aql.rs"]
mod local_aql;
#[path = "../../src/local_web.rs"]
mod local_web;
#[path = "../../src/web_queries.rs"]
mod web_queries;
use atto_coverage::{Map, Run, Store, Result, aql, service};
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
const RUN_NATIVE_USAGE: &str = "usage: atto coverage run-native DB MAP_JSON ARTIFACT [--test-id ID] [--cc PATH] [--link FILE]... [--net-host DIR]";
fn run() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.is_empty() {
        return Err("atto coverage: automatic instrumented build/test workflow is not implemented yet; use atto coverage --help for evidence commands".into());
    }
    if a.len()==1 && matches!(a[0].as_str(),"--help"|"-h"|"help") {
        println!("atto coverage\n  function-inventory GUEST.wasm\n  import-map DB MAP_JSON\n  import-run DB RUN_JSON\n  import-bound-run DB RECEIPT_JSON\n  review-bound-receipts DB POLICY_JSON\n  qualify-bound-semantic DB POLICY_JSON\n  closed-policy MAP_JSON SUITE_JSON SUITE_SHA256\n  run-closed-contract DB MAP_JSON GUEST.wasm SUITE_JSON SUITE_SHA256 TEST_ID [NODE]\n  list-maps DB\n  summary DB MAP_ID\n  gate DB MAP_ID\n  qualify DB POLICY_JSON\n  qualify-semantic DB POLICY_JSON\n  plan-probes INVENTORY_JSON\n  verify-map INVENTORY_JSON MAP_JSON\n  aql DB QUERY\n  pr prioritize DB REQUEST_JSON\n  pr qualify-candidate DB REQUEST_JSON\n  pr delta DB BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST\n  mcp DB\n  run DB MAP_JSON GUEST.wasm [--test-id ID] [--node PATH]\n  run-native DB MAP_JSON ARTIFACT [--test-id ID] [--cc PATH] [--link FILE]... [--net-host DIR]\n  run-source DB SOURCE --compiler PATH --unit LOGICAL.atto --test-id ID\n  serve [--db PATH] [--port PORT]\n  studio\n  query DB AQL\n  localize DB MAP_ID [ochiai|tarantula|dstar]\nAutomatic build/test workflow pending compiler integration.");
        return Ok(());
    }
    let cmd=arg(&a,0)?;
    if cmd=="function-inventory" {
        if a.len()!=2{return Err("usage: atto coverage function-inventory GUEST.wasm".into());}
        println!("{}",atto_coverage::function_inventory::inspect(Path::new(&a[1]))?);
        return Ok(());
    }
    // Compiler-facing commands do not require a database.
    match (cmd,a.len()) {
        ("closed-policy",4) => {
            let map=load::<Map>(&a[1])?;
            println!("{}",serde_json::to_string(&atto_coverage::closed_contract::policy(&map,Path::new(&a[2]),&a[3])?)?);
            return Ok(());
        }
        ("closed-policy",_) => return Err("usage: closed-policy MAP_JSON SUITE_JSON SUITE_SHA256".into()),
        ("studio",1) => {
            // Native tool descriptor for Atto Studio (protocol 1.0).
            // Permissions are requests, never grants.
            println!(r#"{{"id":"atto.coverage","version":"0.1.0","protocol_version":"1.0","kind":"native_tool","capabilities":["coverage_gate","fault_localization","mcp","web_ui"],"commands":[{{"id":"coverage.serve","title":"Serve coverage web UI"}},{{"id":"coverage.mcp","title":"Coverage MCP server"}}],"permissions":[{{"kind":"fs_read","path_glob":"**/*.json"}},{{"kind":"ui_notify"}}],"limits":{{"max_input_bytes":134217728,"max_query_rows":10000}}}}"#);
            return Ok(());
        }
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
    if cmd=="pr" {
        if a.len()==4 && a[1]=="prioritize" {
            let request=load::<atto_coverage::pr::TestPriorityRequest>(&a[3])?;
            println!("{}",atto_coverage::pr::prioritize_file(Path::new(&a[2]),&request)?);
            return Ok(());
        }
        if a.len()==4 && a[1]=="qualify-candidate" {
            let request=load::<atto_coverage::pr::CandidateQualification>(&a[3])?;
            let report=Store::read_only(Path::new(&a[2]))?.qualify_candidate(&request)?;
            println!("{report}");
            if report["declared_candidate_gate"]!=true{return Err("candidate declared qualification failed".into());}
            return Ok(());
        }
        if a.len()!=9 || a[1]!="delta" {return Err("usage: atto coverage pr delta DB BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST".into());}
        println!("{}",atto_coverage::pr::compare_file(Path::new(&a[2]),&a[3..])?);
        return Ok(());
    }
    if cmd=="serve" {
        let (mut db,mut port)=(".atto/index/runtime.sqlite".to_owned(),7401u16);
        let mut flags=a[1..].iter();let mut seen=std::collections::HashSet::new();
        while let Some(flag)=flags.next(){
            if !seen.insert(flag.split('=').next().unwrap_or("")){return Err("duplicate serve flag".into());}
            match flag.as_str(){
                "--db"=>db=flags.next().ok_or("missing --db")?.clone(),
                "--port"=>port=flags.next().ok_or("missing --port")?.parse()?,
                _ if flag.starts_with("--port=")=>port=flag[7..].parse()?,
                _=>return Err("usage: atto coverage serve [--db PATH] [--port PORT]".into()),
            }
        }
        let store=Store::read_only(Path::new(&db))?;
        return local_web::serve(port,"AttoCoverage",web_queries::schema(),|q|web_queries::query(&store,q)).map_err(Into::into);
    }
    if cmd=="query" && a.len()==3 {
        let store=Store::read_only(Path::new(&a[1]))?;
        println!("{}",web_queries::query(&store,&a[2])?);return Ok(());
    }
    let db=Path::new(arg(&a,1)?);
    match (cmd,a.len()) {
        ("import-map",3) => println!("{}", Store::open(db)?.import_map(&load::<Map>(arg(&a,2)?)?)?),
        ("import-run",3) => Store::open(db)?.import_run(&load::<Run>(arg(&a,2)?)?)?,
        ("import-bound-run",3) => Store::open(db)?.import_bound_run(&load::<atto_coverage::bound_receipts::BoundRun>(arg(&a,2)?)?)?,
        ("review-bound-receipts",3) => {
            let p=load::<atto_coverage::bound_receipts::BoundPolicy>(arg(&a,2)?)?;
            let v=Store::read_only(db)?.review_bound_receipts(&p)?;
            println!("{v}");
            if v["declared_inventory_match"]!=true {return Err("bound receipt inventory mismatch".into());}
        },
        ("qualify-bound-semantic",3) => {
            let p=load::<atto_coverage::bound_receipts::CombinedPolicy>(arg(&a,2)?)?;
            let v=Store::read_only(db)?.qualify_bound_semantic(&p)?;
            println!("{v}");
            if v["declared_combined_gate"]!=true {return Err("combined declared qualification failed".into());}
        },
        ("run-closed-contract",7) | ("run-closed-contract",8) => {
            let map=load::<Map>(&a[2])?;
            let node=a.get(7).map(String::as_str).unwrap_or("node");
            let r=atto_coverage::closed_contract::run(db,&map,Path::new(&a[3]),Path::new(&a[4]),&a[5],&a[6],node)?;
            println!("{r}");
            if r["contract_passed"]!=true{return Err("closed execution contract failed".into());}
        },
        ("list-maps",2) => println!("{}", json!(Store::read_only(db)?.list_maps("",100)?)),
        ("summary",3) => println!("{}", Store::read_only(db)?.summary(arg(&a,2)?)?),
        ("localize",3|4) => println!("{}", Store::read_only(db)?.fault_localization(arg(&a,2)?, atto_coverage::localize::Formula::parse(a.get(3).map(String::as_str).unwrap_or("ochiai"))?, 100)?),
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
        ("run-source",9) if a[3]=="--compiler" && a[5]=="--unit" && a[7]=="--test-id" => {
            let node = std::env::var("ATTO_COVERAGE_NODE").unwrap_or_else(|_| "node".into());
            let receipt = atto_coverage::exec::compile_and_record(db, Path::new(&a[2]),
                &a[6], &a[8], Path::new(&a[4]), &node)?;
            println!("{receipt}");
            if receipt["passed"] != true || receipt["complete"] != true {
                return Err("coverage source run failed or incomplete".into());
            }
        }
        ("run-source",_) => return Err("usage: atto coverage run-source DB SOURCE --compiler PATH --unit LOGICAL.atto --test-id ID".into()),
        ("run",n) if n >= 4 => {
            let mut test_id = Path::new(arg(&a,3)?).file_stem().and_then(|s| s.to_str()).unwrap_or("guest").to_string();
            let mut node = std::env::var("ATTO_COVERAGE_NODE").unwrap_or_else(|_| "node".into());
            let mut i = 4;
            while i < a.len() {
                match (a[i].as_str(), a.get(i+1)) {
                    ("--test-id", Some(v)) => test_id = v.clone(),
                    ("--node", Some(v)) => node = v.clone(),
                    _ => return Err("usage: atto coverage run DB MAP_JSON GUEST.wasm [--test-id ID] [--node PATH]".into()),
                }
                i += 2;
            }
            println!("{}", atto_coverage::exec::run_and_record(db, &load::<Map>(arg(&a,2)?)?, Path::new(arg(&a,3)?), &test_id, &node)?);
        }
        ("run-native",n) if n >= 4 => {
            let artifact = Path::new(arg(&a,3)?);
            let mut test_id = artifact.file_stem().and_then(|s| s.to_str()).unwrap_or("guest").to_string();
            let mut cc = std::env::var("ATTO_COVERAGE_CC").unwrap_or_else(|_| "cc".into());
            let mut link = Vec::new();
            let mut net_host = None;
            for option in a[4..].chunks(2) {
                match option {
                    [name, v] if name == "--test-id" => test_id = v.clone(),
                    [name, v] if name == "--cc" => cc = v.clone(),
                    // Absolute, so that a file name can never read as a linker option.
                    [name, v] if name == "--link" => link.push(std::fs::canonicalize(v)?),
                    [name, v] if name == "--net-host" => net_host = Some(Path::new(v)),
                    _ => return Err(RUN_NATIVE_USAGE.into()),
                }
            }
            let map = load::<Map>(arg(&a,2)?)?;
            let tools = atto_coverage::native::Tools { cc: &cc, link: &link, net_host };
            let outcome = atto_coverage::native::execute(&map, artifact, &test_id, &tools)?;
            println!("{}", atto_coverage::exec::record(db, &map, outcome)?);
        }
        ("run-native",_) => return Err(RUN_NATIVE_USAGE.into()),
        _ => return Err("usage: atto coverage {import-map|import-run|summary|gate|qualify|qualify-semantic} DB INPUT_OR_MAP_ID; atto coverage {mcp|list-maps} DB".into()),
    }
    Ok(())
}
fn tools() -> Value {
    let map=json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
    json!([
        {"name":"execute_aql","description":"Execute bounded typed AQL v0; no SQL","inputSchema":{"type":"object","properties":{"query":{"type":"string","maxLength":8192}},"required":["query"],"additionalProperties":false}},
        {"name":"atto_query","description":"Read-only AQL preview","inputSchema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}},
        {"name":"list_coverage_maps","description":"Discover exact coverage maps, paginated by map ID","inputSchema":{"type":"object","properties":{"after":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":1000}},"additionalProperties":false}},
        {"name":"coverage_summary","description":"Coverage of declared sites for one exact map; not a proof","inputSchema":{"type":"object","properties":{"map_id":map},"required":["map_id"],"additionalProperties":false}},
        {"name":"find_uncovered_sites","description":"Uncovered declared sites, paginated by ordinal","inputSchema":{"type":"object","properties":{"map_id":map,"after":{"type":"integer","minimum":-1},"limit":{"type":"integer","minimum":1,"maximum":1000}},"required":["map_id"],"additionalProperties":false}},
        {"name":"find_tests_covering","description":"Passing complete tests covering a semantic site; paginate by test ID","inputSchema":{"type":"object","properties":{"map_id":map,"semantic_id":{"type":"string"},"after":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":1000}},"required":["map_id","semantic_id"],"additionalProperties":false}}
,{"name":"fault_localization","description":"Rank sites and functions of one exact map by suspiciousness (Ochiai, Tarantula or DStar) from complete passing and failing runs. Evidence class INFERRED: ranks where to look, not causation.","inputSchema":{"type":"object","properties":{"map_id":map,"formula":{"type":"string","enum":["ochiai","tarantula","dstar"]},"limit":{"type":"integer","minimum":1,"maximum":1000}},"required":["map_id"],"additionalProperties":false}}
    ])
}
/// MCP/CLI dispatch: the shared library service, plus the binary-local AQL
/// preview (`atto_query`, web_queries), which the library cannot reach.
fn call(store: &Store, p: &Value) -> Result<Value> {
    if p["name"].as_str()==Some("atto_query") {
        let a=p["arguments"].as_object().ok_or("missing arguments")?;
        if a.len()!=1{return Err("expected only query".into());}
        return web_queries::query(store,a.get("query").and_then(Value::as_str).ok_or("missing query")?).map_err(Into::into);
    }
    service::call(store,p)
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
            // Negotiate the versions atto-studio-mcp supports; echo the
            // client's choice when supported, else fall back to 2025-06-18.
            let requested=v["params"]["protocolVersion"].as_str();
            let version=match requested {
                Some("2025-06-18") | Some("2024-11-05") => requested.unwrap(),
                Some(_) => "2025-06-18",
                None => return Some(error(id,-32602,"protocolVersion required")),
            };
            *state=1;
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"atto-coverage","version":"0.1.0"}})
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn json_depth(v: &Value) -> usize {
        match v {
            Value::Array(a) => a.iter().map(json_depth).max().unwrap_or(0) + 1,
            Value::Object(o) => o.values().map(json_depth).max().unwrap_or(0) + 1,
            _ => 0,
        }
    }
    fn json_nodes(v: &Value) -> usize {
        1 + match v {
            Value::Array(a) => a.iter().map(json_nodes).sum(),
            Value::Object(o) => o.values().map(json_nodes).sum(),
            _ => 0,
        }
    }

    #[test]
    fn tools_list_within_atto_studio_mcp_bounds() {
        // Bounds from atto-studio-mcp: <=256 tools, names <=64 bytes and
        // [A-Za-z0-9_.:-], descriptions <=8 KiB, schemas <=64 KiB,
        // JSON depth <=16, <=4096 nodes.
        let tools = tools();
        assert!(tools.as_array().unwrap().len() <= 256);
        for t in tools.as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            assert!(name.len() <= 64 && !name.is_empty());
            assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')), "{name}");
            assert!(t["description"].as_str().unwrap().len() <= 8192);
            let schema = t["inputSchema"].to_string();
            assert!(schema.len() <= 65536, "{name}");
            assert!(json_depth(&t["inputSchema"]) <= 16, "{name}");
            assert!(json_nodes(&t["inputSchema"]) <= 4096, "{name}");
        }
    }

    #[test]
    fn initialize_negotiates_atto_studio_mcp_versions() {
        let dir = std::env::temp_dir().join(format!("atto-coverage-mcp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&PathBuf::from(&dir).join("test.sqlite")).unwrap();
        let mut state = 0u8;
        let r = dispatch(&store, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}), &mut state).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(state, 1);
        let mut state = 0u8;
        let r = dispatch(&store, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}), &mut state).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
