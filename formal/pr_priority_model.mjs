// Independent bounded oracle for historical test scheduling, not native Rust execution.
const states = [
  {n:0,ok:0,hits:0}, {n:1,ok:0,hits:0},
  ...[0,1,2,3].map(hits=>({n:1,ok:1,hits})),
  {n:2,ok:1,hits:3}, {n:2,ok:2,hits:3}
];
function impl(rows, affected, expected) {
  return expected.map(id=>{
    const r=rows[id], valid=r.n===1&&r.ok===1;
    const score=valid ? ((r.hits&affected)&1)+(((r.hits&affected)>>1)&1) : 0;
    return {id,tier:!valid?0:score>0?1:2,score};
  }).sort((a,b)=>a.tier-b.tier||b.score-a.score||a.id.localeCompare(b.id));
}
function oracle(rows,affected,expected) {
  const urgent=[],hit2=[],hit1=[],remaining=[];
  for(const id of [...expected].sort()){
    const r=rows[id];
    if(r.n!==1||r.ok!==1){urgent.push(id);continue;}
    const hits=[0,1].filter(i=>(affected&(1<<i))&&(r.hits&(1<<i))).length;
    (hits===2?hit2:hits===1?hit1:remaining).push(id);
  }
  return [...urgent,...hit2,...hit1,...remaining];
}
function run(){
  let cases=0, omitMutants=0, duplicateMutants=0;
  for(const a of states)for(const b of states)for(const c of states)
    for(let mask=1;mask<8;mask++)for(let affected=0;affected<4;affected++){
      const rows={a,b,c}, expected=['c','b','a'].filter((_,i)=>mask&(1<<i));
      const actual=impl(rows,affected,expected);
      if(JSON.stringify(actual.map(x=>x.id))!==JSON.stringify(oracle(rows,affected,expected)))throw Error('ordering');
      if(actual.length!==expected.length||new Set(actual.map(x=>x.id)).size!==expected.length)throw Error('inventory');
      if(actual.some(x=>x.tier===2))omitMutants++;
      if(actual.some(x=>rows[x.id].n===2&&rows[x.id].ok>=1&&x.tier===0))duplicateMutants++;
      cases++;
    }
  if(!omitMutants||!duplicateMutants)throw Error('mutant survived');
  return {cases,omitMutants,duplicateMutants,scope:'finite scheduling reference; no test omission or Rust execution'};
}
console.log(JSON.stringify(run()));
