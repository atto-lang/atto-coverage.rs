// Synthetic Wasm fixtures through the actual bounded Node worker; not Atto guest qualification.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
const runner=fileURLToPath(new URL('../runner/run-wasm.mjs',import.meta.url));
const u=n=>{const a=[];do{const b=n&127;n>>>=7;a.push(b|(n?128:0));}while(n);return a;};
const s=n=>{const a=[];n=BigInt(n);for(;;){const b=Number(n&127n);n>>=7n;const done=(n===0n&&!(b&64))||(n===-1n&&!!(b&64));a.push(b|(done?0:128));if(done)return a;}};
const name=x=>[...u(Buffer.byteLength(x)),...Buffer.from(x)];
const section=(id,a)=>[id,...u(a.length),...a];
const vector=xs=>[...u(xs.length),...xs.flat()];
const body=x=>[...u(x.length+2),0,...x,11];
const sites=p=>section(0,[...name('atto.coverage.sites.v1'),...p]);
const functions=section(0,[...name('atto.coverage.functions.v1'),1,4,...Buffer.from('main')]);
function fixture({mode='sites',hit=1n,initial=0n,metadata,wrongType=false,exportName,globalExport=false,extraExport=false}={}){
  const fn=mode==='functions', legacy=mode==='legacy';
  const ty=fn||wrongType?127:126, op=ty===127?65:66;
  const isGlobal=legacy||globalExport;
  const normalized=v=>ty===127?BigInt.asIntN(32,v):v;
  const key=exportName??(legacy?'__atto_cov_0':fn?'__atto_cov_fn_0':'__atto_cov_site_0');
  const exp=[[...name('main'),0,0],[...name(key),isGlobal?3:0,isGlobal?0:1]];
  if(extraExport)exp.push([...name('__atto_cov_9'),3,0]);
  const types=[[96,0,1,126]];if(!isGlobal)types.push([96,0,1,ty]);
  const codes=[body([op,...s(normalized(hit)),36,0,66,42])];
  if(!isGlobal)codes.push(body([35,0]));
  const custom=metadata??(legacy?[]:fn?functions:sites([1]));
  return Uint8Array.from([0,97,115,109,1,0,0,0,...section(1,vector(types)),...section(3,vector(isGlobal?[[0]]:[[0],[1]])),...section(6,vector([[ty,1,op,...s(normalized(initial)),11]])),...section(7,vector(exp)),...section(10,vector(codes)),...custom]);
}
let admitted=0,denied=0;
function run(options,expected){
  const bytes=fixture(options);assert.ok(WebAssembly.validate(bytes),'test must use valid Wasm');
  const env={...process.env};delete env.NODE_OPTIONS;delete env.ATTO_COVERAGE_SCALAR_INPUTS_JSON;
  const p=spawnSync(process.execPath,[runner],{input:bytes,env,timeout:15000});
  assert.ifError(p.error);
  if(expected===null){assert.notEqual(p.status,0);assert.equal(p.stdout.length,0);denied++;return;}
  assert.equal(p.status,0,p.stderr.toString());
  const r=JSON.parse(p.stdout);assert.deepEqual(r,{ret:'42',trap:null,panic:0,stdout:'',counters:[Number(options.hit)],profile:expected});admitted++;
}
for(const [mode,profile] of [['legacy','legacy-i64'],['functions','functions-v1'],['sites','sites-v1']]){
  for(const hit of [0n,1n,2147483647n,2147483648n,4294967294n,4294967295n])run({mode,hit},profile);
}
for(const o of [
  {metadata:[]},{metadata:sites([])},{metadata:sites([0])},{metadata:sites([2])},
  {metadata:sites([129,0])},{metadata:sites([1,0])},{metadata:sites([193,132,61])},
  {metadata:[...sites([1]),...sites([1])]},{metadata:[...sites([1]),...functions]},
  {wrongType:true},{globalExport:true},{extraExport:true},{exportName:'__atto_cov_site_1'},
  {exportName:'__atto_cov_fn_0'},{initial:1n},{hit:-1n},{hit:4294967296n},
])run(o,null);
console.log(JSON.stringify({admitted,denied,total:admitted+denied}));
