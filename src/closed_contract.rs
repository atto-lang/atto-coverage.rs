//! Closed artifact contract runner. No external inputs or Git source attestation.
use crate::{deny,sha256,Map,Result,Store,VERSION};
use crate::bound_receipts::{portable_id,Binding,BoundRun,BoundPolicy,ExpectedTest,expected_tests_digest};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},io::Read,path::Path};

const MAX_SUITE:usize=8*1024*1024;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedTest {
    pub test_id:String,
    pub expected_return:String,
    pub expected_stdout:String,
    pub required_hit_sites:Vec<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub inputs_i64:Option<Vec<String>>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedSuite {
    pub schema:String,
    pub map_id:String,
    pub artifact_sha256:String,
    pub source_tree:String,
    pub tests:Vec<ClosedTest>,
}
fn hash(bytes:&[u8])->String {format!("{:x}",Sha256::digest(bytes))}
fn test_hash(suite:&ClosedSuite,test:&ClosedTest)->Result<String>{
    let mut h=Sha256::new();
    if suite.schema=="atto-scalar-artifact-contract-v2"{
        h.update(b"atto-scalar-artifact-contract-test-v2\n");
    }else{h.update(b"atto-closed-artifact-contract-test-v1\n");}
    h.update(serde_json::to_vec(&(&suite.map_id,&suite.artifact_sha256,&suite.source_tree,test))?);
    Ok(format!("{:x}",h.finalize()))
}
fn load(map:&Map,path:&Path,pinned:&str)->Result<(ClosedSuite,BoundPolicy)>{
    let mut bytes=Vec::new();
    std::fs::File::open(path)?.take((MAX_SUITE+1) as u64).read_to_end(&mut bytes)?;
    if bytes.len()>MAX_SUITE||!sha256(pinned)||hash(&bytes)!=pinned{return deny("closed suite byte digest mismatch or budget exceeded");}
    let s:ClosedSuite=serde_json::from_slice(&bytes)?;
    let scalar=s.schema=="atto-scalar-artifact-contract-v2";
    if (!scalar&&s.schema!="atto-closed-artifact-contract-v1")||s.map_id!=map.id()?||
        s.artifact_sha256!=map.build.artifact_sha256||s.source_tree!=map.build.source_tree||
        !matches!(s.source_tree.len(),40|64)||!s.source_tree.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||
        s.source_tree.bytes().all(|b|b==b'0')||s.tests.is_empty()||s.tests.len()>4096 {
        return deny("invalid closed suite or map/tree/artifact mismatch");
    }
    let keys:BTreeSet<_>=map.sites.iter().map(|x|x.semantic_id.as_str()).collect();
    let mut ids=BTreeSet::new();
    let mut expected=Vec::new();
    for t in &s.tests{
        if !portable_id(&t.test_id)||t.test_id.len()>472||!ids.insert(&t.test_id)||
            t.expected_return.len()>256||t.expected_stdout.len()>1024*1024||
            t.required_hit_sites.len()>4096{return deny("invalid closed test contract");}
        match (&t.inputs_i64,scalar){
            (Some(inputs),true) if inputs.len()<=16&&inputs.iter().all(|v|crate::exec::canonical_i64(v))
                &&crate::exec::canonical_i64(&t.expected_return)=>{},
            (None,false)=>{},
            _=>return deny("invalid or mismatched scalar input contract"),
        }
        let mut hits=BTreeSet::new();
        for k in &t.required_hit_sites {
            if !keys.contains(k.as_str())||!hits.insert(k){return deny("unknown or duplicate required hit site");}
        }
        expected.push(ExpectedTest{test_id:t.test_id.clone(),test_sha256:test_hash(&s,t)?});
    }
    expected.sort_by(|a,b|a.test_id.cmp(&b.test_id));
    let mut h=Sha256::new();
    if scalar{h.update(b"atto-scalar-artifact-contract-suite-v2\n");}
    else{h.update(b"atto-closed-artifact-contract-suite-v1\n");}
    h.update(&bytes);
    let p=BoundPolicy{version:VERSION,map_id:s.map_id.clone(),source_tree:s.source_tree.clone(),
        artifact_sha256:s.artifact_sha256.clone(),inventory_sha256:format!("{:x}",h.finalize()),
        expected_tests_sha256:expected_tests_digest(&expected)?,expected_tests:expected};
    Ok((s,p))
}
pub fn policy(map:&Map,path:&Path,pinned:&str)->Result<BoundPolicy>{
    Ok(load(map,path,pinned)?.1)
}
fn outcome_matches(t:&ClosedTest,o:&crate::exec::ExecOutcome,map:&Map)->bool{
    let ordinals:BTreeMap<_,_>=map.sites.iter().enumerate().map(|(i,s)|(s.semantic_id.as_str(),i)).collect();
    o.run.complete&&o.run.passed&&o.trap.is_none()&&o.run.lost_events==0&&
        o.ret.as_deref()==Some(t.expected_return.as_str())&&o.stdout==t.expected_stdout&&
        t.required_hit_sites.iter().all(|k|ordinals.get(k.as_str())
            .and_then(|i|o.run.hits.get(*i)).is_some_and(|n|*n>0&&*n<u32::MAX))
}
/// Executes the same artifact bytes already verified by exec::execute, evaluates
/// the exact pinned suite loaded before execution, then records a bound run.
/// The caller independently chooses the suite digest and trusted Node binary.
/// The suite is intentionally NOT the general Git test-inventory format.
pub fn run(db:&Path,map:&Map,wasm:&Path,suite:&Path,pinned:&str,test_id:&str,node:&str)->Result<Value>{
    let (s,p)=load(map,suite,pinned)?;
    let t=s.tests.iter().find(|t|t.test_id==test_id).ok_or("unknown closed test")?;
    let test=p.expected_tests.iter().find(|t|t.test_id==test_id).ok_or("missing derived test identity")?;
    let mut o=match &t.inputs_i64{
        Some(inputs)=>crate::exec::execute_scalar(map,wasm,test_id,node,inputs)?,
        None=>crate::exec::execute(map,wasm,test_id,node)?,
    };
    let pass=outcome_matches(t,&o,map);
    // The existing runner uses '@' in run IDs, outside the bound portable grammar.
    o.run.run_id=o.run.run_id.replace('@',":");
    o.run.passed=pass;
    // Required hit sites are coverage checks, not site-specific semantic assertions.
    let receipt=BoundRun{run:o.run,binding:Binding{test_sha256:test.test_sha256.clone(),
        inventory_sha256:p.inventory_sha256.clone(),artifact_sha256:p.artifact_sha256.clone()}};
    let mut store=Store::open(db)?;
    store.import_map(map)?;
    store.import_bound_run(&receipt)?;
    Ok(json!({"schema":if t.inputs_i64.is_some(){"atto-scalar-artifact-contract-run-v2"}else{"atto-closed-artifact-contract-run-v1"},"receipt":receipt,
        "supplied_i64_inputs":t.inputs_i64,
        "suite_sha256":pinned,"contract_passed":pass,"observed_return":o.ret,"observed_stdout":o.stdout,
        "trap":o.trap,"merge_eligible":false,"scope":"artifact return/stdout/required-hit contract; explicit scalar inputs passed only for scalar profile; trusted local runner, source-to-artifact provenance, arbitrary file input consumption and full ABI attestation not established"}))
}
