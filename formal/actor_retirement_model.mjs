// Exhaustive bounded serialized coordinator model; not a scheduler or memory-model proof.
// Each admitted incarnation remains in the roster, including after retirement.
import assert from 'node:assert/strict';
const N=2;
const initial={frozen:false,published:false,slots:[]};
const copy=s=>structuredClone(s);
function steps(s, mutant='') {
  const result=[];
  const add=(name,edit)=>{const t=copy(s);edit(t);result.push([name,t]);};
  if ((!s.frozen||mutant==='late_admit')&&s.slots.length<N)
    add('admit',t=>t.slots.push({phase:'active',writer:true,reason:'',claims:0,receipts:0}));
  if (!s.frozen) add('freeze',t=>{t.frozen=true;});
  for(let i=0;i<s.slots.length;i++){
    const a=s.slots[i];
    const change=(name,edit)=>add(`${i}:${name}`,t=>edit(t.slots[i]));
    if(a.phase==='active')for(const reason of ['normal','cancel','panic'])
      change('stop:'+reason,b=>{b.phase='retiring';b.reason=reason;});
    if(a.writer)change('writer_retire',b=>{b.writer=false;});
    if(a.phase==='retiring'&&(!a.writer||mutant==='early_cleanup')||
       mutant==='double_cleanup'&&a.phase==='cleaned')
      change('claim',b=>{b.phase='cleaning';b.claims++;});
    if(a.phase==='cleaning'){
      change('cleanup_ok',b=>{b.phase='cleaned';});
      change('cleanup_fail',b=>{b.phase='failed';});
    }
    if(a.phase==='cleaned'||mutant==='failed_receipt'&&a.phase==='failed'||
       mutant==='duplicate_receipt'&&a.phase==='receipted')
      change('receipt',b=>{b.phase='receipted';b.receipts++;});
  }
  if(s.frozen&&!s.published&&s.slots.length>0&&
     (mutant==='early_publish'||s.slots.every(a=>a.phase==='receipted')))
    add('publish',t=>{t.published=true;});
  return result;
}
function violation(s,action,t){
  if(s.frozen&&t.slots.length!==s.slots.length)return 'late admission';
  if(s.published&&JSON.stringify(s)!==JSON.stringify(t))return 'publication changed';
  for(let i=0;i<t.slots.length;i++){
    const a=t.slots[i],b=s.slots[i];
    if(a.claims>1)return 'cleanup claimed twice';
    if(a.claims&&a.writer)return 'cleanup while writer active';
    if(a.receipts>1)return 'receipt duplicated';
    if(a.receipts&&(!a.claims||b?.phase==='failed'))return 'invalid receipt';
    if(b?.phase==='failed'&&a.phase!=='failed')return 'failed cleanup retried or accepted';
  }
  if(t.published&&(!t.frozen||!t.slots.length||t.slots.some(a=>a.phase!=='receipted'||a.claims!==1||a.receipts!==1||a.writer)))return 'premature publication';
  return null;
}
function explore(mutant=''){
  const queue=[initial],seen=new Set([JSON.stringify(initial)]);let edges=0,published=0,failed=0;
  const reasons=new Set();
  for(let p=0;p<queue.length;p++){
    const s=queue[p];if(s.published){published++;s.slots.forEach(a=>reasons.add(a.reason));}
    if(s.slots.some(a=>a.phase==='failed'))failed++;
    for(const [name,t] of steps(s,mutant)){
      edges++;const error=violation(s,name,t);if(error)return {error,name};
      const key=JSON.stringify(t);if(!seen.has(key)){seen.add(key);queue.push(t);}
    }
  }
  return {states:seen.size,edges,published,failed,reasons:[...reasons].sort()};
}
const result=explore();assert.ok(result.published&&result.failed);assert.deepEqual(result.reasons,['cancel','normal','panic']);
const mutants=['late_admit','early_cleanup','double_cleanup','failed_receipt','duplicate_receipt','early_publish'];
for(const m of mutants)assert.ok(explore(m).error,m);
console.log(JSON.stringify({result,mutants:mutants.map(m=>[m,explore(m).error])}));
