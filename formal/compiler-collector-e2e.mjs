// Actual compiler-produced scalar Wasm -> collector -> SQLite -> read-only MCP.
// A declared-site receipt is not independent source/probe completeness or G8.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';

assert.equal(process.argv.length, 5, 'usage: compiler-collector-e2e.mjs SOURCE_ROOT ATTOC COLLECTOR');
const [sourceRoot, compiler, collector] = process.argv.slice(2).map(x => resolve(x));
const root = mkdtempSync(join(tmpdir(), 'atto-collector-e2e-'));
const sha = b => createHash('sha256').update(b).digest('hex');
const json = path => JSON.parse(readFileSync(path, 'utf8'));
const env = { ...process.env };
delete env.NODE_OPTIONS;
delete env.ATTO_COVERAGE_NODE;
delete env.ATTO_COVERAGE_SCALAR_INPUTS_JSON;
function processResult(bin, args, input) {
  const r = spawnSync(bin, args, { cwd: sourceRoot, env, input, encoding: 'utf8', timeout: 60000, maxBuffer: 4*1024*1024 });
  assert.ifError(r.error);
  return r;
}
function run(bin, args, input) {
  const r = processResult(bin, args, input);
  assert.equal(r.status, 0, r.stderr);
  return r.stdout;
}
function deny(args) {
  const r = processResult(collector, args);
  assert.notEqual(r.status, null, 'must exit rather than be killed');
  assert.notEqual(r.status, 0);
  assert.equal(r.stdout, '', 'no successful receipt for rejected input');
}
function query(db, name, args) {
  const messages = [
    { jsonrpc:'2.0', id:1, method:'initialize', params:{protocolVersion:'2025-03-26'} },
    { jsonrpc:'2.0', method:'notifications/initialized' },
    { jsonrpc:'2.0', id:2, method:'tools/call', params:{name,arguments:args} }
  ];
  const lines = run(collector,['mcp',db],messages.map(x=>JSON.stringify(x)).join('\n')+'\n').trim().split('\n').map(JSON.parse);
  assert.equal(lines.length,2);
  assert.equal(lines[1].id,2);
  assert.equal(lines[1].result.isError,false);
  return JSON.parse(lines[1].result.content[0].text);
}
// A validated module with no memory section or imports cannot allocate guest
// linear memory. This does not measure host/runtime allocations or other targets.
function noLinearMemory(bytes) {
  const m = new WebAssembly.Module(bytes);
  assert.equal(WebAssembly.Module.imports(m).length,0);
  assert.ok(WebAssembly.Module.exports(m).every(x=>x.kind!=='memory'));
  let i=8;
  while(i<bytes.length) {
    const id=bytes[i++]; let len=0, end=false;
    for(let j=0;j<5;j++) {
      assert.ok(i<bytes.length);
      const b=bytes[i++];len+=(b&127)*2**(7*j);
      if(!(b&128)){end=true;break;}
    }
    assert.ok(end && len<=bytes.length-i);
    assert.notEqual(id,5,'guest must not declare linear memory');
    i+=len;
  }
  assert.equal(i,bytes.length);
  return m;
}
function direct(bytes,map,readonly) {
  const m=noLinearMemory(bytes), e=new WebAssembly.Instance(m).exports;
  const prefix=readonly?'__atto_cov_site_':'__atto_cov_';
  const names=WebAssembly.Module.exports(m).filter(x=>x.name.startsWith('__atto_cov_'));
  assert.equal(names.length,map.sites.length);
  assert.ok(names.every(x=>x.kind===(readonly?'function':'global')));
  const snapshot=()=>map.sites.map((_,i)=>{
    const value=readonly?e[prefix+i]():e[prefix+i].value;
    assert.equal(typeof value,'bigint'); assert.ok(value>=0n&&value<4294967295n);
    return Number(value);
  });
  assert.ok(snapshot().every(n=>n===0));
  const ret=String(e.main()), hits=snapshot();
  assert.deepEqual(snapshot(),hits);
  return {ret,hits};
}
let cases=0,negative=0,withoutMemory=0;
try {
  for(const [fixture,expected] of [
    ['tests/fixtures/pass/04-binding-forms.atto','52'],
    ['tests/fixtures/pass/14-for-c-style.atto','10'],
    ['formal/fixtures/index-nested.atto','10']
  ]) {
    const unit='src/e2e.atto', db=join(root,'case-'+cases+'.sqlite');
    const plain=join(root,'plain.wasm');
    run(compiler,[fixture,'-o',plain]);
    noLinearMemory(readFileSync(plain));withoutMemory++;
    let prior=null;
    for(const readonly of [false,true]){
      const artifact=join(root,'guest.wasm'), mapFile=join(root,'map.json'), facts=join(root,'facts.jsonl');
      const flags=['--coverage=full','--coverage-map',mapFile,'--index',facts,'--index-unit',unit];
      if(readonly)flags.push('--coverage-site-getters');
      run(compiler,[fixture,...flags,'-o',artifact]);
      const map=json(mapFile), bytes=readFileSync(artifact);
      assert.equal(map.build.artifact_sha256,sha(bytes));
      assert.equal(map.build.compiler_sha256,sha(readFileSync(compiler)));
      assert.equal(map.build.backend,'atto-source.rs');
      assert.equal(map.build.target,'wasm32-browser-guest');
      assert.match(map.build.static_manifest_sha256,/^[0-9a-f]{64}$/);
      const raw=direct(bytes,map,readonly);withoutMemory++;
      assert.equal(raw.ret,expected);
      const hitCount=raw.hits.filter(n=>n>0).length;
      const expectedUncovered=map.sites.flatMap((site,i)=>raw.hits[i]===0?[site.semantic_id]:[]);
      const testId=readonly?'getter':'legacy';
      const receipt=JSON.parse(run(collector,['run',db,mapFile,artifact,'--test-id',testId,'--node',process.execPath]));
      assert.equal(receipt.passed,true);assert.equal(receipt.complete,true);assert.equal(receipt.ret,expected);
      assert.equal(receipt.sites,map.sites.length);assert.equal(receipt.sites_hit,hitCount);
      assert.equal(receipt.summary.total,map.sites.length);
      assert.equal(receipt.summary.covered,hitCount);
      assert.equal(receipt.summary.runs,1);
      assert.equal(receipt.summary.g8_certified,false);
      const summary=()=>JSON.parse(run(collector,['summary',db,receipt.map_id]));
      assert.deepEqual(summary(),receipt.summary);
      const uncovered=query(db,'find_uncovered_sites',{map_id:receipt.map_id,after:-1,limit:1000});
      assert.deepEqual(uncovered.map(x=>x.semantic_id),expectedUncovered);
      const first=map.sites[raw.hits.findIndex(n=>n>0)].semantic_id;
      assert.deepEqual(query(db,'find_tests_covering',{map_id:receipt.map_id,semantic_id:first,after:'',limit:100}),[testId]);
      if(prior){
        assert.deepEqual(map.sites,prior.map.sites);assert.deepEqual(raw,prior.raw);
        assert.notEqual(map.build.config_sha256,prior.map.build.config_sha256);
        assert.notEqual(receipt.map_id,prior.id);
        const bad=join(root,'bad-map.json');
        // A config mismatch and reordered semantic IDs must fail on the getter profile.
        for(const wrong of [
          {...map,build:{...map.build,config_sha256:prior.map.build.config_sha256}},
          {...map,sites:[...map.sites].reverse()},
          {...map,build:{...map.build,artifact_sha256:'0'.repeat(64)}}
        ]){
          writeFileSync(bad,JSON.stringify(wrong));
          deny(['run',db,bad,artifact,'--test-id','invalid','--node',process.execPath]);negative++;
          assert.deepEqual(summary(),receipt.summary,'rejected run changed stored evidence');
          assert.equal(JSON.parse(run(collector,['list-maps',db])).length,2,'rejected run added a map');
        }
      }else prior={map,raw,id:receipt.map_id};
      cases++;
      console.log(JSON.stringify({fixture,profile:testId,ret:raw.ret,sites:map.sites.length,covered:hitCount,uncovered:expectedUncovered.length}));
    }
  }
  assert.equal(cases,6);assert.equal(negative,9);assert.equal(withoutMemory,9);
  console.log(JSON.stringify({compilerCollectorRuns:cases,rejectedMaps:negative,modulesWithoutLinearMemory:withoutMemory,scope:'closed scalar fixtures; not G8 or native allocation proof'}));
}finally{rmSync(root,{recursive:true,force:true});}
