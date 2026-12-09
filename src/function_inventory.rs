//! Artifact-scoped inventory for the merged Rust/Wasm function-only pilot.
//! Source positions and static manifest claims are not attested by this ABI.
use crate::{Map, Result};
use serde_json::{json, Value};
use sha2::{Digest,Sha256};
use std::{io::Read,path::Path};

const SECTION:&str="atto.coverage.functions.v1";
const SITE_SECTION:&str="atto.coverage.sites.v1";
const SITE_CONFIG:&str="atto-coverage-config-v1;mode=full;backend=atto-source.rs;target=wasm32-browser-guest;site-keys=checked-ordinal-v1;counter-abi=site-getters-v1";
const MAX_FUNCTIONS:usize=4096;
const MAX_ARTIFACT:u64=128*1024*1024;

fn leb(data:&mut &[u8],canonical:bool)->Result<usize>{
    let mut value=0u32;
    for i in 0..5 {
        let (&b,tail)=data.split_first().ok_or("truncated uleb")?;
        *data=tail;
        if i==4 && b>15{return Err("uleb overflow".into());}
        value|=((b&127) as u32)<<(7*i);
        if b&128==0 {
            if canonical&&i>0&&b==0{return Err("noncanonical uleb".into());}
            return Ok(value as usize);
        }
    }
    Err("uleb overflow".into())
}
fn take<'a>(data:&mut &'a [u8],n:usize)->Result<&'a [u8]>{
    if n>data.len(){return Err("truncated wasm section".into());}
    let (head,tail)=data.split_at(n);*data=tail;Ok(head)
}
fn name<'a>(data:&mut &'a [u8],canonical:bool)->Result<&'a str>{
    let n=leb(data,canonical)?;
    Ok(std::str::from_utf8(take(data,n)?)?)
}
pub(crate) fn parse(mut bytes:&[u8])->Result<Option<Vec<String>>>{
    if take(&mut bytes,8)?!=b"\0asm\x01\0\0\0"{return Err("invalid Wasm header".into());}
    let mut found=None;
    while !bytes.is_empty(){
        let id=take(&mut bytes,1)?[0];
        // Wasm permits padded u32 LEB encodings in its outer framing.
        // Only our own inventory payload requires canonical encodings.
        let n=leb(&mut bytes,false)?;
        let mut section=take(&mut bytes,n)?;
        if id!=0{continue;}
        if name(&mut section,false)?!=SECTION{continue;}
        if found.is_some(){return Err("duplicate function inventory".into());}
        let count=leb(&mut section,true)?;
        if !(1..=MAX_FUNCTIONS).contains(&count){return Err("invalid function inventory count".into());}
        let mut symbols=Vec::with_capacity(count);
        for _ in 0..count{
            let symbol=name(&mut section,true)?;
            if !crate::valid_id(symbol){return Err("invalid function symbol".into());}
            symbols.push(symbol.to_owned());
        }
        if !section.is_empty(){return Err("trailing function inventory bytes".into());}
        found=Some(symbols);
    }
    Ok(found)
}
pub(crate) fn parse_site_count(mut bytes:&[u8])->Result<Option<usize>> {
    if take(&mut bytes,8)?!=b"\0asm\x01\0\0\0"{return Err("invalid Wasm header".into());}
    let mut found=None;
    while !bytes.is_empty(){
        let id=take(&mut bytes,1)?[0];
        let n=leb(&mut bytes,false)?;
        let mut section=take(&mut bytes,n)?;
        if id!=0 || name(&mut section,false)?!=SITE_SECTION{continue;}
        if found.is_some(){return Err("duplicate site inventory".into());}
        let count=leb(&mut section,true)?;
        if !(1..=1_000_000).contains(&count) || !section.is_empty(){return Err("invalid site inventory".into());}
        found=Some(count);
    }
    Ok(found)
}
/// Shared metadata admission for inspection and execution. Both parsers
/// validate their own canonical payloads; mixed profiles are never admitted.
pub(crate) fn parse_profiles(bytes:&[u8])->Result<(Option<Vec<String>>,Option<usize>)> {
    let functions=parse(bytes)?;
    let sites=parse_site_count(bytes)?;
    if functions.is_some() && sites.is_some() {
        return Err("mixed coverage inventories".into());
    }
    Ok((functions,sites))
}
pub(crate) fn site_config(map:&Map)->bool {
    map.build.config_sha256 == format!("{:x}",Sha256::digest(SITE_CONFIG.as_bytes()))
}
// Count metadata cannot attest semantic IDs; rely on the exact artifact/map
// binding and require canonical order. Do not infer source provenance.
pub(crate) fn validate_site_map(map:&Map,count:usize)->Result<()> {
    if !site_config(map) || map.build.backend!="atto-source.rs" || map.build.target!="wasm32-browser-guest" || map.sites.len()!=count {
        return Err("site getter map profile/count mismatch".into());
    }
    if map.sites.windows(2).any(|p|p[0].semantic_id>=p[1].semantic_id) {
        return Err("site getter map must use canonical identity order".into());
    }
    Ok(())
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
    let (functions,_)=parse_profiles(&bytes)?;
    let symbols=functions.ok_or("missing function inventory")?;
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
  let mut padded=b.clone();padded[9]|=0x80;padded.insert(10,0);
  assert_eq!(parse(&padded).unwrap().unwrap(),vec!["f","g"]);
  // Legacy custom section with padded length and no coverage inventory.
  let mut legacy=b"\0asm\x01\0\0\0".to_vec();legacy.extend([0,0x82,0,1,b'x']);
  assert!(parse(&legacy).unwrap().is_none());
 }
}

#[cfg(test)]mod map_tests{
 use super::*;
 #[test]fn map_scope_and_order(){
  let symbols=vec!["a".to_owned(),"b".to_owned()];
  let map:Map=serde_json::from_value(json!({"version":1,"build":{
    "source_tree":"test","artifact_sha256":"a".repeat(64),"compiler_sha256":"b".repeat(64),
    "config_sha256":"c".repeat(64),"backend":"rs","target":"wasm"},
    "sites":[{"semantic_id":"wasm-function/0","kind":"function","symbol":"a","file":"test.atto","line":1,"column":1},
    {"semantic_id":"wasm-function/1","kind":"function","symbol":"b","file":"test.atto","line":2,"column":1}]})).unwrap();
  assert!(validate_map(&map,&symbols).is_ok());
  let mut wrong=map.clone();wrong.sites.swap(0,1);assert!(validate_map(&wrong,&symbols).is_err());
  let mut wrong=map.clone();wrong.sites[0].kind="branch".into();assert!(validate_map(&wrong,&symbols).is_err());
  let mut wrong=map.clone();wrong.sites[0].symbol="b".into();assert!(validate_map(&wrong,&symbols).is_err());
  let mut wrong=map.clone();wrong.sites[0].semantic_id="arbitrary".into();assert!(validate_map(&wrong,&symbols).is_err());
  let mut wrong=map.clone();wrong.build.static_manifest_sha256=Some("d".repeat(64));assert!(validate_map(&wrong,&symbols).is_err());
  let mut wrong=map;wrong.sites.pop();assert!(validate_map(&wrong,&symbols).is_err());
 }
}

#[cfg(test)]
mod framing_boundary_tests {
    use super::*;

    #[test]
    fn rejects_invalid_outer_framing_and_preserves_padded_names() {
        let header = b"\0asm\x01\0\0\0";
        let mut body = vec![(SECTION.len() as u8) | 0x80, 0];
        body.extend_from_slice(SECTION.as_bytes());
        body.extend_from_slice(&[1, 1, b'f']);
        let mut valid = header.to_vec();
        valid.extend_from_slice(&[0, body.len() as u8]);
        valid.extend_from_slice(&body);
        assert_eq!(parse(&valid).unwrap().unwrap(), vec!["f"]);
        for end in 0..valid.len() {
            if end == header.len() {
                assert!(parse(&valid[..end]).unwrap().is_none());
            } else {
                assert!(parse(&valid[..end]).is_err(), "prefix {end}");
            }
        }
        for length in [
            &[0x80][..],
            &[0xff, 0xff, 0xff, 0xff, 0x10][..],
            &[0x80, 0x80, 0x80, 0x80, 0x80, 0][..],
        ] {
            let mut invalid = header.to_vec();
            invalid.push(0);
            invalid.extend_from_slice(length);
            assert!(parse(&invalid).is_err());
        }
    }
}

#[cfg(test)]
mod site_count_tests {
    use super::*;
    fn section(payload:&[u8])->Vec<u8>{
        let mut body=vec![SITE_SECTION.len() as u8];body.extend(SITE_SECTION.as_bytes());body.extend(payload);
        let mut b=b"\0asm\x01\0\0\0".to_vec();b.extend([0,body.len() as u8]);b.extend(body);b
    }
    #[test]fn canonical_site_count(){
        for (p,n) in [(&[1][..],1),(&[0x80,1][..],128),(&[0xc0,0x84,0x3d][..],1_000_000)] {
            assert_eq!(parse_site_count(&section(p)).unwrap(),Some(n));
        }
        for p in [&[][..],&[0],&[0x81,0],&[1,0],&[0xc1,0x84,0x3d],&[0xff,0xff,0xff,0xff,0x10]]{
            assert!(parse_site_count(&section(p)).is_err());
        }
        let mut duplicate=section(&[1]);duplicate.extend_from_slice(&section(&[1])[8..]);
        assert!(parse_site_count(&duplicate).is_err());
        assert_eq!(parse_site_count(b"\0asm\x01\0\0\0").unwrap(),None);
    }
}

#[cfg(test)]
mod shared_profile_admission_tests {
    use super::*;
    fn append(b:&mut Vec<u8>,name:&str,payload:&[u8]){
        let mut body=vec![name.len() as u8];
        body.extend(name.as_bytes());
        body.extend(payload);
        b.extend([0,body.len() as u8]);
        b.extend(body);
    }
    #[test]
    fn profile_dispatch_is_exclusive_and_order_independent(){
        let header=b"\0asm\x01\0\0\0";
        let states=[0,1,2]; // absent, valid, malformed
        for f in states { for s in states { for reverse in [false,true] {
            let mut b=header.to_vec();
            let mut items=vec![(SECTION,f,vec![1,1,b'f']), (SITE_SECTION,s,vec![1])];
            if reverse {items.reverse();}
            for (name,state,valid) in items {
                if state==1 {append(&mut b,name,&valid);}
                if state==2 {append(&mut b,name,&[0]);}
            }
            let got=parse_profiles(&b);
            if f==2 || s==2 || (f==1 && s==1) {
                assert!(got.is_err(),"f={f} s={s} reverse={reverse}");
            }else{
                let (functions,sites)=got.unwrap();
                assert_eq!(functions.is_some(),f==1);
                assert_eq!(sites,s.eq(&1).then_some(1));
            }
        }}}
    }
}
