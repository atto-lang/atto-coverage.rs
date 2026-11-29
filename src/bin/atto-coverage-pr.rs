//! Compatibility preview entry point; delegates to canonical library.
#![forbid(unsafe_code)]
fn main() {
    let a:Vec<String>=std::env::args().skip(1).collect();
    let result=if a.len()==7 {atto_coverage::pr::compare_file(std::path::Path::new(&a[0]),&a[1..])}
        else {Err("usage: atto-coverage-pr DB BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST".into())};
    match result { Ok(report)=>println!("{report}"),Err(e)=>{eprintln!("{e}");std::process::exit(1);} }
}
