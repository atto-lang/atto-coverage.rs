//! Artifact-scoped inventory for the merged Rust/Wasm function-only pilot.
//! Source positions and static manifest claims are not attested by this ABI.
use crate::{Map, Result};
use serde_json::{json, Value};
use sha2::{Digest,Sha256};
use std::{io::Read,path::Path};

const SECTION:&str="atto.coverage.functions.v1";
const MAX_FUNCTIONS:usize=4096;
const MAX_ARTIFACT:u64=128*1024*1024;

fn leb(data:&mut &[u8])->Result<usize>{
    let mut value=0u32;
    for i in 0..5 {
        let (&b,tail)=data.split_first().ok_or("truncated uleb")?;
        *data=tail;
        if i==4 && b>15{return Err("uleb overflow".into());}
        value|=((b&127) as u32)<<(7*i);
        if b&128==0 {
            if i>0&&b==0{return Err("noncanonical uleb".into());}
            return Ok(value as usize);
        }
    }
    Err("uleb overflow".into())
}
fn take<'a>(data:&mut &'a [u8],n:usize)->Result<&'a [u8]>{
    if n>data.len(){return Err("truncated wasm section".into());}
    let (head,tail)=data.split_at(n);*data=tail;Ok(head)
}
fn name<'a>(data:&mut &'a [u8])->Result<&'a str>{
    let n=leb(data)?;
    Ok(std::str::from_utf8(take(data,n)?)?)
}
pub(crate) fn parse(mut bytes:&[u8])->Result<Option<Vec<String>>>{
    if take(&mut bytes,8)?!=b"\0asm\x01\0\0\0"{return Err("invalid Wasm header".into());}
    let mut found=None;
    while !bytes.is_empty(){
        let id=take(&mut bytes,1)?[0];
        let n=leb(&mut bytes)?;
        let mut section=take(&mut bytes,n)?;
        if id!=0{continue;}
        if name(&mut section)?!=SECTION{continue;}
        if found.is_some(){return Err("duplicate function inventory".into());}
        let count=leb(&mut section)?;
        if !(1..=MAX_FUNCTIONS).contains(&count){return Err("invalid function inventory count".into());}
        let mut symbols=Vec::with_capacity(count);
        for _ in 0..count{
            let symbol=name(&mut section)?;
            if !crate::valid_id(symbol){return Err("invalid function symbol".into());}
            symbols.push(symbol.to_owned());
        }
        if !section.is_empty(){return Err("trailing function inventory bytes".into());}
        found=Some(symbols);
    }
    Ok(found)
}
fn id(i:usize)->String{format!("wasm-function/{i}")}
pub(crate) fn validate_map(map:&Map,symbols:&[String])->Result<()>{
    if map.build.static_manifest_sha256.is_some(){return Err("function inventory does not attest a static manifest".into());}
    if map.sites.len()!=symbols.len(){return Err("function map count mismatch".into());}
    for (i,(site,symbol)) in map.sites.iter().zip(symbols).enumerate(){
        if site.kind!="function" || site.symbol!=*symbol || site.semantic_id!=id(i){
            return Err(format!("function inventory mismatch at ordinal {i}").into());
        }
    }
    Ok(())
}
pub fn inspect(path:&Path)->Result<Value>{
    let mut bytes=Vec::new();
    std::fs::File::open(path)?.take(MAX_ARTIFACT+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX_ARTIFACT{return Err("artifact exceeds 128 MiB".into());}
    let symbols=parse(&bytes)?.ok_or("missing function inventory")?;
    Ok(json!({"profile":SECTION,"artifact_sha256":format!("{:x}",Sha256::digest(&bytes)),
        "scope":"artifact-scoped function ordinals; source positions and compiler provenance unverified",
        "sites":symbols.iter().enumerate().map(|(i,s)|json!({"ordinal":i,"semantic_id":id(i),"kind":"function","symbol":s})).collect::<Vec<_>>()}))
}
#[cfg(test)]mod tests{
 use super::*;
 fn section(payload:&[u8])->Vec<u8>{
  let mut body=vec![SECTION.len() as u8];body.extend(SECTION.as_bytes());body.extend(payload);
  let mut b=b"\0asm\x01\0\0\0".to_vec();b.extend([0,body.len() as u8]);b.extend(body);b
 }
 #[test]fn strict_inventory(){
  let b=section(&[2,1,b'f',1,b'g']);
  assert_eq!(parse(&b).unwrap().unwrap(),vec!["f","g"]);
  for p in [&[0][..],&[1,1,255],&[1,0],&[1,1,b'f',0],&[0x81,0,1,b'f'],&[2,1,b'f']]{
   assert!(parse(&section(p)).is_err(),"{p:?}");
  }
  let mut duplicate=b.clone();duplicate.extend_from_slice(&b[8..]);assert!(parse(&duplicate).is_err());
 }
}
