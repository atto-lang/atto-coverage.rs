// Finite packed-state refinement against independent writer identities.
// Reduced 1/2/3-bit counts, 3/4 single-use writers, one saturating counter.
// Abstract atomic RMWs and publication; NOT a Rust memory model solver.
// A non-retired lease can remain pending indefinitely; no liveness claim.
function checkBank(bits, writers, mutant = "") {
  const seal = 2 ** bits, cap = seal - 1, maxCounter = 3;
  const start = {word:0, closed:false, phase:Array(writers).fill(0), hits:Array(writers).fill(0), counter:0, published:0};
  const key = s => JSON.stringify(s);
  const clone = s => ({...s,phase:[...s.phase],hits:[...s.hits]});
  const live = s => s.phase.filter(p=>p===1).length;
  const allHits = s => s.hits.reduce((a,b)=>a+b,0);
  const retiredMask = s => s.phase.reduce((m,p,i)=>p===2?m|(1<<i):m,0);
  const queue = [start], seen = new Set([key(start)]);
  let edges=0, snapshots=0, pending=0, saturated=0, fullDenials=0, zeroRetires=0, partialRetires=0;
  const failure=(why,s,action)=>({why,action,state:s});
  for(let pos=0;pos<queue.length;pos++){
    const s=queue[pos];
    if ((s.word&cap)!==live(s) || Boolean(s.word&seal)!==s.closed) return {failure:failure("packed/reference mismatch",s,"state")};
    if(s.counter!==Math.min(maxCounter,allHits(s))) return {failure:failure("counter mismatch",s,"state")};
    if(s.published!==retiredMask(s))return {failure:failure("retirement publication lost",s,"state")};
    const offer=(t)=>{edges++;const k=key(t);if(!seen.has(k)){seen.add(k);queue.push(t);}};
    for(let i=0;i<writers;i++){
      if(s.phase[i]===0){
        const expected=!s.closed&&live(s)<cap;
        const admitted=(mutant==="late_admit"||!(s.word&seal))&&(mutant==="wrap_admit"||s.word!==cap);
        if(admitted!==expected)return {failure:failure("admission disagreement",s,`admit ${i}`)};
        if(admitted){let t=clone(s);t.word=(t.word+1)&(seal|cap);t.phase[i]=1;offer(t);}
        else if(!s.closed&&live(s)===cap)fullDenials++;
      }
      if(s.phase[i]===1){
        if(s.hits[i]<2){
          let t=clone(s);t.hits[i]++;t.counter=mutant==="wrap_counter"?(t.counter+1)%(maxCounter+1):Math.min(maxCounter,t.counter+1);offer(t);
        }
        let t=clone(s);t.phase[i]=2;t.word--;t.published=mutant==="no_chain"?(1<<i):t.published|(1<<i);
        if(s.hits[i]===0)zeroRetires++;if(s.hits[i]===1)partialRetires++;offer(t);
      }
    }
    let t=clone(s);t.word|=seal;t.closed=true;offer(t);
    const expectedReady=s.closed&&live(s)===0;
    const ready=mutant==="early_snapshot"?!!(s.word&seal):s.word===seal;
    const before=[99],out=[...before];
    let status="Pending";
    if(ready){out[0]=s.counter;status=mutant==="false_complete"?"Complete":s.counter===maxCounter?"Saturated":"Complete";}
    else if(mutant==="pending_write")out[0]=s.counter;
    const expectedStatus=!expectedReady?"Pending":allHits(s)>=maxCounter?"Saturated":"Complete";
    if(status!==expectedStatus)return {failure:failure("snapshot status disagreement",s,"snapshot")};
    if(!expectedReady&&JSON.stringify(out)!==JSON.stringify(before))return {failure:failure("pending snapshot changed buffer",s,"snapshot")};
    if(expectedReady){if(out[0]!==Math.min(maxCounter,allHits(s))||s.published!==retiredMask(s))return {failure:failure("snapshot data mismatch",s,"snapshot")};snapshots++;if(status==="Saturated")saturated++;}
    else pending++;
    // Snapshot is a self-transition, so repeat reads cannot change the model.
    edges++;
  }
  return {states:seen.size,edges,snapshots,pending,saturated,fullDenials,zeroRetires,partialRetires};
}
function verify(){
  const profiles=[[1,3],[2,4],[3,4]];
  const results=profiles.map(([bits,writers])=>({bits,writers,...checkBank(bits,writers)}));
  if(results.some(r=>r.failure)||!results.some(r=>r.fullDenials>0)||!results.every(r=>r.zeroRetires&&r.partialRetires&&r.saturated))throw Error(JSON.stringify(results));
  const mutants=["late_admit","wrap_admit","wrap_counter","no_chain","early_snapshot","false_complete","pending_write"];
  const killed=mutants.map(m=>({mutant:m,...checkBank(1,3,m)}));
  if(killed.some(r=>!r.failure))throw Error(JSON.stringify(killed));
  return {results,totals:results.reduce((a,r)=>({states:a.states+r.states,edges:a.edges+r.edges}),{states:0,edges:0}),killed:killed.map(r=>({mutant:r.mutant,why:r.failure.why}))};
}
console.log(JSON.stringify(verify()));
