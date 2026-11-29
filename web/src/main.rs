#![forbid(unsafe_code)]
mod server;
use serde_json::json;
use std::path::PathBuf;
#[tokio::main]
async fn main() {
    if let Err(e)=run().await { eprintln!("atto-coverage-web: {e}"); std::process::exit(1); }
}
async fn run() -> Result<(),String> {
    let args: Vec<_>=std::env::args_os().skip(1).collect();
    if args.is_empty() || args.len()>2 {return Err("usage: atto-coverage-web DB [PORT]".into());}
    let db=PathBuf::from(&args[0]);
    let port=args.get(1).map(|p|p.to_str().ok_or("invalid port")?.parse::<u16>().map_err(|_|"invalid port")).transpose()?.unwrap_or(7420);
    let schema=json!({"service":"coverage","version":"aql-v0","examples":json!([{"label":"List maps","query":"call list_coverage_maps"},{"label":"Map summary (replace ID)","query":"call coverage_summary\nmap_id = \"REPLACE_WITH_MAP_ID\""},{"label":"Uncovered sites (replace ID)","query":"call find_uncovered_sites\nmap_id = \"REPLACE_WITH_MAP_ID\"\nlimit = 50"}])});
    server::serve(port,schema,move |q| {
        let store=atto_coverage::Store::read_only(&db).map_err(|e|e.to_string())?;
        atto_coverage::service::call(&store,&json!({"name":"execute_aql","arguments":{"query":q}})).map_err(|e|e.to_string())
    }).await
}
