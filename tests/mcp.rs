use atto_coverage::{Build, Map, Site, Store};
use serde_json::{json, Value};
use std::{io::Write, process::{Command, Stdio}, time::{SystemTime, UNIX_EPOCH}};

#[test]
fn stdio_protocol_and_query_boundary() {
    let path=std::env::temp_dir().join(format!("atto-cov-mcp-{}-{}.sqlite",
        std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    let mut db=Store::open(&path).unwrap();
    let id=db.import_map(&Map{version:1,build:Build{source_tree:"tree".into(),
        artifact_sha256:"a".repeat(64),compiler_sha256:"b".repeat(64),config_sha256:"c".repeat(64),static_manifest_sha256:None,
        backend:"llvm".into(),target:"linux".into()},sites:vec![Site{semantic_id:"error-1".into(),
        kind:"error".into(),symbol:"f".into(),file:"f.atto".into(),line:1,column:1}]}).unwrap();
    drop(db);
    let mut child=Command::new(env!("CARGO_BIN_EXE_atto-coverage")).arg("mcp").arg(&path)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let requests=[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"find_uncovered_sites","arguments":{"map_id":id}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"execute_sql","arguments":{"sql":"DROP TABLE cov_sites"}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"coverage_summary","arguments":{"map_id":id}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"list_coverage_maps","arguments":{}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"execute_aql","arguments":{"query":"call list_coverage_maps\nlimit = 100"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"execute_aql","arguments":{"query":"call execute_sql"}}}),
    ];
    {
        let mut stdin=child.stdin.take().unwrap();
        for req in requests { writeln!(stdin,"{req}").unwrap(); }
    }
    let output=child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout=String::from_utf8(output.stdout).unwrap();
    let rows:Vec<Value>=stdout.lines().map(|s|serde_json::from_str(s).unwrap()).collect();
    assert_eq!(rows.len(),8);
    // 2025-03-26 is not a supported version, so the server offers its fallback.
    assert_eq!(rows[0]["result"]["protocolVersion"],"2025-06-18");
    // typed AQL v0 (execute_aql) and the earlier AQL preview (atto_query) are both served
    let names:Vec<&str>=rows[1]["result"]["tools"].as_array().unwrap().iter().map(|t|t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(),7,"{names:?}");
    assert!(names.contains(&"fault_localization"),"{names:?}");
    assert!(names.contains(&"execute_aql") && names.contains(&"atto_query"),"{names:?}");
    let uncovered:Value=serde_json::from_str(rows[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(uncovered[0]["semantic_id"],"error-1");
    assert_eq!(rows[3]["result"]["isError"],true);
    assert_eq!(rows[4]["result"]["isError"],false);
    let maps:Value=serde_json::from_str(rows[5]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(maps[0]["map_id"],id);
    assert_eq!(rows[6]["result"],rows[5]["result"]);
    assert_eq!(rows[7]["result"]["isError"],true);
    std::fs::remove_file(path).unwrap();
}
