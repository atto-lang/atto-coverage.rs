use atto_coverage::Store;
use serde_json::{json,Value};
use crate::local_aql::{parse,validate};
pub fn schema()->Value{json!({"version":"aql-preview-1","examples":[{"label":"Coverage maps","query":"FROM coverage.maps LIMIT 30"},{"label":"Summary (replace MAP_ID)","query":"FROM coverage.summary WHERE map_id eq \"MAP_ID\""},{"label":"Uncovered sites","query":"FROM coverage.uncovered WHERE map_id eq \"MAP_ID\" LIMIT 30"}]})}
pub fn query(store:&Store,input:&str)->Result<Value,String>{
    let mut p=parse(input)?;
    let (name,required,optional):(&str,&[(&str,&str)],&[(&str,&str)])=match p.dataset.as_str(){
        "coverage.maps"=>("list_coverage_maps",&[],&[("after","cursor"),("limit","limit")]),
        "coverage.summary"=>("coverage_summary",&[("map_id","digest")],&[]),
        "coverage.uncovered"=>("find_uncovered_sites",&[("map_id","digest")],&[("after","integer"),("limit","limit")]),
        "coverage.tests"=>("find_tests_covering",&[("map_id","digest"),("semantic_id","string")],&[("after","cursor"),("limit","limit")]),
        _=>return Err("unknown coverage dataset".into()),
    };
    validate(&p,required,optional)?;
    if optional.iter().any(|(k,_)|*k=="limit"){p.args.entry("limit").or_insert(json!(30));}
    store.with_query_budget(|| crate::call(store,&json!({"name":name,"arguments":p.args}))).map_err(|e|e.to_string())
}
