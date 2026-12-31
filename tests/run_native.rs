//! `run-native` on objects compiled here in the shape atto-source.cranelift
//! emits, and (opt in) on the output of the real native compilers.
#![cfg(unix)]
use atto_coverage::{exec, native, native::Tools, Map, Run, Store};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

const CC: Tools = Tools { cc: "cc", link: &[], net_host: None };

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atto-run-native-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn map(backend: &str, artifact: &Path, sites: usize) -> Map {
    let digest = format!("{:x}", Sha256::digest(std::fs::read(artifact).unwrap()));
    let sites: Vec<_> = (0..sites).map(|i| serde_json::json!({
        "semantic_id": format!("p.atto::main/0/site/{i}"), "kind": "region", "symbol": "main/0",
        "file": "p.atto", "line": 0, "column": 0 })).collect();
    let zero = "0".repeat(64);
    serde_json::from_value(serde_json::json!({ "version": 1, "sites": sites, "build": {
        "source_tree": format!("sha256:{zero}"), "artifact_sha256": digest, "compiler_sha256": zero,
        "config_sha256": zero, "backend": backend, "target": "test" } })).unwrap()
}

/// A guest whose entry point runs `body` with counters `c` and result `out`.
fn guest(name: &str, body: &str) -> (PathBuf, Map) {
    let dir = scratch(name);
    let (source, object) = (dir.join("g.c"), dir.join("g.o"));
    std::fs::write(&source, format!(
        "#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <unistd.h>\n\
         int64_t atto_cov_counters_v1[3];\n#define c atto_cov_counters_v1\n\
         int32_t oreslang_scalar_entry(int64_t a,int64_t b,int64_t d,int64_t e,int64_t*out){{(void)a;(void)b;(void)d;(void)e;(void)out;{body}}}\n")).unwrap();
    assert!(Command::new("cc").arg("-c").arg(&source).arg("-o").arg(&object).status().unwrap().success());
    let map = map("atto-source.cranelift", &object, 3);
    (object, map)
}

fn run(name: &str, body: &str) -> atto_coverage::Result<exec::ExecOutcome> {
    let (object, map) = guest(name, body);
    native::execute(&map, &object, name, &CC)
}

#[test]
fn a_finished_guest_is_recorded_with_its_result_and_output() {
    let (object, map) = guest("ok", "c[0]=2;c[2]=1;puts(\"hi\");*out=-7;return 0;");
    let o = native::execute(&map, &object, "ok", &CC).unwrap();
    assert_eq!((o.run.hits.as_slice(), o.run.passed, o.run.complete), ([2, 0, 1].as_slice(), true, true));
    assert_eq!((o.ret.as_deref(), o.stdout.as_str(), o.trap), (Some("-7"), "hi\n", None));
    let db = object.with_file_name("t.sqlite");
    let receipt = exec::record(&db, &map, native::execute(&map, &object, "again", &CC).unwrap()).unwrap();
    assert_eq!((&receipt["sites_hit"], &receipt["sites"], &receipt["passed"]), (&2.into(), &3.into(), &true.into()));
    assert_eq!(Store::read_only(&db).unwrap().summary(&map.id().unwrap()).unwrap()["runs"], 1);
}

#[test]
fn failing_guests_keep_the_hits_before_the_failure() {
    for (name, body, trap) in [
        ("panic", "c[0]=1;return 3;", "guest status 3"),
        ("abort", "c[0]=1;abort();", "signal 6"),
        ("trap", "c[0]=1;__builtin_trap();", "signal"),
        ("overflow", "c[0]=1;volatile char big[1<<16];big[0]=0;return big[0]+oreslang_scalar_entry(a,b,d,e,out)+1;", "signal"),
    ] {
        let o = run(name, body).unwrap();
        assert!(!o.run.passed && o.run.complete && o.ret.is_none(), "{name}");
        assert_eq!(o.run.hits, [1, 0, 0], "{name}");
        assert!(o.trap.as_deref().unwrap().starts_with(trap), "{name}: {:?}", o.trap);
    }
}

#[test]
fn nominal_objects_start_at_their_own_entry_point() {
    let dir = scratch("nominal");
    let (source, object) = (dir.join("g.c"), dir.join("g.o"));
    // As from Cranelift: the status is returned and the result written.
    std::fs::write(&source, "#include <stdint.h>\nint64_t atto_cov_counters_v1[2]; int32_t helper(void);\n\
        int32_t oreslang_nominal_entry_v1(int64_t *out) { atto_cov_counters_v1[1] = 4; *out = 9; return helper(); }\n").unwrap();
    assert!(Command::new("cc").arg("-c").arg(&source).arg("-o").arg(&object).status().unwrap().success());
    let mut map = map("atto-source.cranelift", &object, 2);
    map.build.target = "aarch64-nominal-object".into();
    for (status, ret, trap) in [(0, Some("9"), None), (1, None, Some("guest status 1"))] {
        // The runtime a guest calls comes from --link.
        let runtime = dir.join("runtime.c");
        std::fs::write(&runtime, format!("int helper(void) {{ return {status}; }}\n")).unwrap();
        let o = native::execute(&map, &object, "nominal", &Tools { link: &[runtime], ..CC }).unwrap();
        assert_eq!((o.run.hits.as_slice(), o.ret.as_deref(), o.trap.as_deref()), ([0, 4].as_slice(), ret, trap));
    }
    let unlinked = native::execute(&map, &object, "nominal", &CC);
    assert!(unlinked.err().unwrap().to_string().contains("cannot link"));
}

#[test]
fn a_saturated_counter_makes_the_run_incomplete() {
    let o = run("full", "c[0]=4294967295;c[1]=4294967296;return 0;").unwrap();
    assert_eq!(o.run.hits, [u32::MAX, u32::MAX, 0]);
    assert!(!o.run.complete && o.run.lost_events == 1);
}

#[test]
fn no_run_without_trustworthy_evidence() {
    let refused = |r: atto_coverage::Result<exec::ExecOutcome>| r.err().expect("must be refused").to_string();
    assert!(refused(run("vanish", "c[0]=1;_exit(0);")).contains("no receipt"));
    assert!(refused(run("killed", "kill(getpid(),9);return 0;".replace("kill(", "extern int kill(int,int);kill(").as_str())).contains("no receipt"));
    let (object, mut map) = guest("identity", "return 0;");
    let link = |map: &Map| native::execute(map, &object, "t", &CC);
    assert!(refused(native::execute(&map, &object, "bad id\n", &CC)).contains("test ID"));
    assert!(refused(native::execute(&map, &object, "t", &Tools { cc: "/no/such/cc", ..CC })).contains("cannot start"));
    map.build.backend = "atto-source.java".into();
    assert!(refused(link(&map)).contains("does not support"));
    map.build.backend = "atto-source.net".into();
    assert!(refused(link(&map)).contains("needs --net-host"));
    let missing = native::execute(&map, &object, "t", &Tools { net_host: Some(Path::new("/no/such/host")), ..CC });
    assert!(missing.is_err());
    map.build.backend = "atto-source.cranelift".into();
    map.build.artifact_sha256 = "1".repeat(64);
    assert!(refused(link(&map)).contains("artifact mismatch"));
    std::fs::write(&object, "not an object").unwrap();
    assert!(refused(link(&self::map("atto-source.cranelift", &object, 3))).contains("cannot link"));
}

const SOURCE: &str = "fnc pick(int a): int {\n  if a > 3 { return 5; }\n  return 2;\n}\npub fnc main(): int {\n  return pick(1) + pick(9) + pick(8);\n}\n";

/// Runs one real compiler's output and returns `key -> hits`. The artifact is
/// `OresGenerated.dll` if the compiler wrote it, otherwise its standard output.
fn real(name: &str, compiler: &str, args: &[&str], tools: &Tools) -> Vec<(String, u32)> {
    let dir = scratch(name);
    std::fs::write(dir.join("p.atto"), SOURCE).unwrap();
    let compiled = Command::new(compiler).current_dir(&dir).args(args).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let artifact = dir.join("OresGenerated.dll");
    if !artifact.exists() {
        std::fs::write(&artifact, &compiled.stdout).unwrap();
    }
    let map: Map = serde_json::from_slice(&std::fs::read(dir.join("map.json")).unwrap()).unwrap();
    let Run { hits, passed, .. } = native::execute(&map, &artifact, name, tools).unwrap().run;
    assert!(passed);
    map.sites.iter().map(|s| s.semantic_id.clone()).zip(hits).collect()
}

/// Opt in with ATTO_COVERAGE_TEST_LLVMC, ATTO_COVERAGE_TEST_CRANELIFT, a
/// checkout of atto-source.net in ATTO_COVERAGE_TEST_NET, and a clang that
/// reads the LLVM compiler's IR in ATTO_COVERAGE_CC.
#[test]
#[ignore = "needs the native compilers"]
fn the_native_compilers_report_the_same_hits() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let (cc, net) = (var("ATTO_COVERAGE_CC"), PathBuf::from(var("ATTO_COVERAGE_TEST_NET")));
    let (compiler, host) = (net.join("compiler/Ores.Net.Compiler"), net.join("host/Atto.CoverageNativeHost"));
    let tools = Tools { cc: &cc, net_host: Some(&host), ..CC };
    let llvm = real("llvm", &var("ATTO_COVERAGE_TEST_LLVMC"), &["--coverage-ir-v1", "p.atto", "p.atto", "map.json"], &tools);
    let cranelift = real("cranelift", &var("ATTO_COVERAGE_TEST_CRANELIFT"), &["emit-coverage-object-v1", "p.atto", "p.atto", "map.json"], &tools);
    let net = real("net", "dotnet", &["run", "--project", compiler.to_str().unwrap(), "-c", "Release", "--",
        "compile-coverage-v1", "p.atto", "p.atto", "--map", "map.json", "--out", "OresGenerated.dll"], &tools);
    assert_eq!(llvm, cranelift);
    assert_eq!(llvm, net);
    assert!(llvm.contains(&("p.atto::pick/1/g0".into(), 2)), "{llvm:?}");
    assert!(llvm.contains(&("p.atto::pick/1".into(), 3)), "{llvm:?}");
}
