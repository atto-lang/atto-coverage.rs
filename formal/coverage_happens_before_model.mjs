function verifyPublication() {
  // Sufficient happens-before chain model, not a Rust/C++ weak-memory simulator.
  // Each successful state RMW reads its immediate predecessor in modification
  // order. An AcqRel RMW acquires the predecessor's release and publishes
  // that history plus its own prior hits. No alternate synchronization paths
  // are modeled. Each writer has a unique lease and at most two relaxed hits.
  // If a lease moves or is shared, all hit operations must happen-before its
  // retirement; this is assumed here, not proven by the model.
  const N=3;
  const initial={phase:[0,0,0],seal:0,hits:0,history:0};
  const clone=s=>({phase:[...s.phase],seal:s.seal,hits:s.hits,history:s.history});
  function explore(mutant="") {
    const queue=[initial],seen=new Set([JSON.stringify(initial)]);
    let transitions=0,ready=0,pending=0,retireBeforeSeal=0,sealBeforeRetire=0;
    for(let p=0;p<queue.length;p++){
      const s=queue[p];
      const active=s.phase.some(v=>v>=1&&v<=3);
      if(s.seal&&!active){
        ready++;
        const visible=mutant==="relaxed_snapshot"?0:s.history;
        if((visible&s.hits)!==s.hits)return {violation:"missing retired hit",state:s};
      } else pending++;
      const add=t=>{transitions++;const k=JSON.stringify(t);if(!seen.has(k)){seen.add(k);queue.push(t);}};
      for(let i=0;i<N;i++){
        const v=s.phase[i],mask=3<<(2*i);
        if(v===0&&!s.seal){
          const t=clone(s);t.phase[i]=1;add(t);
        }
        if(v===1||v===2){
          const t=clone(s);t.phase[i]++;t.hits|=1<<(2*i+v-1);add(t);
        }
        if(v>=1&&v<=3){
          const t=clone(s);t.phase[i]=4;
          // The releasing retire RMW adds this lease's preceding hits to
          // the accumulated acquired history. In the negative control,
          // omit that publication edge, not all C++ release-sequence edges.
          t.history|=mutant==="retire_omits_release"?0:(s.hits&mask);
          if(s.seal)sealBeforeRetire++;else retireBeforeSeal++;
          add(t);
        }
      }
      // Both initial and idempotent sealing are AcqRel RMWs and therefore
      // preserve the acquired history. Model up to two such operations.
      if(s.seal<2){const t=clone(s);t.seal++;add(t);}
    }
    return {states:seen.size,transitions,ready,pending,retireBeforeSeal,sealBeforeRetire};
  }
  const result=explore();
  const expected={states:1029,transitions:3038,ready:128,pending:901,retireBeforeSeal:441,sealBeforeRetire:882};
  if(JSON.stringify(result)!==JSON.stringify(expected))throw Error(JSON.stringify(result));
  const mutations=["relaxed_snapshot","retire_omits_release"].map(name=>({name,result:explore(name)}));
  if(mutations.some(m=>!m.result.violation))throw Error("missing negative control");
  return {result,mutations};
}
console.log(JSON.stringify(verifyPublication()));
