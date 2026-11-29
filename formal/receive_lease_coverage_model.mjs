function checkReceiveCoverage() {
  // Bounded reference for one actor with two possible receive invocations.
  // No scheduler fairness, weak-memory, actual Ores code or liveness claim.
  // phase: 0=not admitted, 1=running (carrier), 2=suspended, 3=retired.
  // A single-use coverage writer lease spans the whole invocation.
  function explore(serial, mutant="") {
    const initial={phase:[0,0],closed:false,published:false};
    const queue=[initial], seen=new Set([JSON.stringify(initial)]);
    let transitions=0,ready=0,published=0,ordinaryReentry=0,serialBlocked=0;
    const live=s=>s.phase.filter(v=>v===1||v===2).length;
    const active=s=>s.phase.filter(v=>v===1).length;
    const add=(s,phase,closed,pub,label)=>{
      const t={phase,closed,published:pub};
      transitions++;
      if(active(t)>1)return {violation:"physical carrier limit",label,s,t};
      if(serial&&live(t)>1)return {violation:"serial admission",label,s,t};
      if(t.published&&(!t.closed||live(t)!==0))return {violation:"published with live invocation",label,s,t};
      if(s.closed&&(!t.closed||s.phase.some((v,i)=>v===0&&t.phase[i]!==0)))return {violation:"post-close admission",label,s,t};
      if(s.phase.some((v,i)=>v===3&&t.phase[i]!==3))return {violation:"retired lease resurrected",label,s,t};
      if(s.published&&JSON.stringify(s)!==JSON.stringify(t))return {violation:"published cohort mutated",label,s,t};
      const k=JSON.stringify(t);
      if(!seen.has(k)){seen.add(k);queue.push(t)}
      return null;
    };
    for(let n=0;n<queue.length;n++){
      const s=queue[n],count=live(s),running=active(s);
      if(s.closed&&count===0)ready++;
      if(s.published)published++;
      if(s.published)continue;
      let e;
      if(!s.closed&&(e=add(s,[...s.phase],true,false,"close")))return e;
      // Fix physical parallelism at one in both profiles: a suspended
      // ordinary receive permits another logical invocation on that carrier.
      for(let i=0;i<2;i++){
        const v=s.phase[i];
        const next=(p,label)=>{
          let phase=[...s.phase];phase[i]=p;
          return add(s,phase,s.closed,s.published,label);
        };
        if(v===0&&(!s.closed||mutant==="late_admit")&&(running===0||mutant==="ignore_carrier")){
          if(serial&&count>0&&mutant!=="serial_counts_only_carriers")serialBlocked++;
          else {
            if(!serial&&count>0)ordinaryReentry++;
            if((e=next(1,"admit")))return e;
          }
        }
        if(v===1){
          if((e=next(2,"suspend")))return e;
          if((e=next(3,"retire-running")))return e;
        }
        if(v===2){
          if(running===0&&(e=next(1,"resume")))return e;
          // Cancellation of parked work represents completed cleanup,
          // not mere cancellation request or queue removal.
          if((e=next(3,"cancel-cleaned")))return e;
        }
        if(v===3&&mutant==="resurrect"&&running===0&&(e=next(1,"resurrect")))return e;
      }
      if(s.closed&&(mutant==="publish_on_idle_carriers"?running===0:count===0)){
        if((e=add(s,[...s.phase],true,true,"publish")))return e;
      }
    }
    return {states:seen.size,transitions,ready,published,ordinaryReentry,serialBlocked};
  }
  const serial=explore(true),ordinary=explore(false);
  const expectedSerial={states:28,transitions:52,ready:8,published:4,ordinaryReentry:0,serialBlocked:2};
  const expectedOrdinary={states:34,transitions:77,ready:8,published:4,ordinaryReentry:2,serialBlocked:0};
  if(JSON.stringify(serial)!==JSON.stringify(expectedSerial)||JSON.stringify(ordinary)!==JSON.stringify(expectedOrdinary))throw Error("incomplete coverage");
  const cases=[[true,"serial_counts_only_carriers"],[false,"publish_on_idle_carriers"],[true,"publish_on_idle_carriers"],[false,"late_admit"],[false,"ignore_carrier"],[false,"resurrect"]];
  const mutations=cases.map(([serial,mutant])=>({serial,mutant,result:explore(serial,mutant)}));
  if(mutations.some(m=>!m.result.violation))throw Error("missing negative control");
  return {serial,ordinary,mutations};
}
console.log(JSON.stringify(checkReceiveCoverage()));
