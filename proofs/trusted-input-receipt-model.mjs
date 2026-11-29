// Host-only bounded model of receipt issuance from a trusted input broker.
// This is a protocol specification, not an OS sandbox or guest attestation.
// Each session has two ordered inputs and an independent contract. Mismatches
// poison the session; failed/incomplete executions remain recorded as such.
function verify() {
  const ops=["pin","pin_wrong","read0","read1","read_wrong","contract","contract_wrong",
    "start","pass","fail","incomplete","publish","reset"];
  const initial={phase:"new",reads:0,contract:false,outcome:null,receipt:null};
  const key=s=>JSON.stringify(s);
  function step(s,op,m="") {
    const n={...s};
    if(op==="reset") return null; // a run identity cannot be recycled
    if(s.phase==="published") return m==="replay"&&op==="publish"?n:null;
    if(op==="pin"&&s.phase==="new"){n.phase="bound";return n;}
    if(op==="pin_wrong"&&s.phase==="new"){n.phase=m==="wrong_artifact"?"bound":"poison";return n;}
    if(s.phase==="bound"){
      if(op==="read_wrong"||op==="contract_wrong"){
        if(m==="wrong_content")return n;
        n.phase="poison";return n;
      }
      if(op==="read0"||op==="read1"){
        const index=Number(op[4]);
        if(index!==s.reads){
          if(m==="unordered"&&s.reads<2){n.reads++;return n;}
          n.phase="poison";return n;
        }
        n.reads++;return n;
      }
      if(op==="contract"){
        if(s.contract){n.phase="poison";return n;}
        n.contract=true;return n;
      }
      if(op==="start"){
        if((s.reads===2||m==="missing_input")&&(s.contract||m==="missing_contract")){
          n.phase="running";return n;
        }
        return null;
      }
    }
    if(s.phase==="running"&&["pass","fail","incomplete"].includes(op)){
      n.phase="finished";n.outcome=op;return n;
    }
    if(op==="publish"&&s.phase==="finished"){
      n.phase="published";
      n.receipt=m==="launder_failure"?"pass":s.outcome;return n;
    }
    if(op==="publish"&&s.phase==="running"&&m==="early_publish"){
      n.phase="published";n.receipt="pass";return n;
    }
    return null;
  }
  // Independent phase-indexed relation for exact ordered input prefix,
  // separately established contract and observed outcome.
  function relation(s) {
    const out=new Map(), add=(op,delta={})=>out.set(op,{...s,...delta});
    switch(s.phase){
      case "new":add("pin",{phase:"bound"});add("pin_wrong",{phase:"poison"});break;
      case "bound":
        for(const [i,op] of ["read0","read1"].entries())
          add(op,i===s.reads?{reads:i+1}:{phase:"poison"});
        add("read_wrong",{phase:"poison"});add("contract_wrong",{phase:"poison"});
        add("contract",s.contract?{phase:"poison"}:{contract:true});
        if(s.reads===2&&s.contract)add("start",{phase:"running"});
        break;
      case "running":
        for(const outcome of ["pass","fail","incomplete"])add(outcome,{phase:"finished",outcome});
        break;
      case "finished":add("publish",{phase:"published",receipt:s.outcome});break;
    }
    return out;
  }
  const assert=(v,msg)=>{if(!v)throw Error(msg)};
  const mutations=["wrong_artifact","wrong_content","unordered","missing_input","missing_contract",
    "launder_failure","early_publish","replay"];
  const witnesses=Object.fromEntries(mutations.map(x=>[x,0]));
  const reached=new Map([[key(initial),initial]]), queue=[initial];
  let transitions=0,admitted=0,receipts=0,nonpassing=0;
  while(queue.length){
    const s=queue.pop(), spec=relation(s);
    assert(s.reads>=0&&s.reads<=2,"prefix bound");
    if(["running","finished","published"].includes(s.phase))
      assert(s.reads===2&&s.contract,"no execution without complete bound evidence");
    if(s.phase==="published"){
      assert(s.receipt===s.outcome&&s.outcome!==null,"exact observed outcome");
      receipts++;if(s.receipt!=="pass")nonpassing++;
    }else assert(s.receipt===null,"no premature receipt");
    for(const op of ops){
      const want=spec.get(op)??null,got=step(s,op);
      assert(key(want)===key(got),"relation mismatch "+op);
      transitions++;
      if(got){
        admitted++;const k=key(got);if(!reached.has(k)){reached.set(k,got);queue.push(got);}
      }
      for(const m of mutations)if(key(step(s,op,m))!==key(want))witnesses[m]++;
    }
  }
  assert(receipts===3&&nonpassing===2,"terminal outcome preservation");
  for(const m of mutations)assert(witnesses[m]>0,"undetected mutation "+m);
  return {states:reached.size,transitions,admitted,rejected:transitions-admitted,receipts,nonpassing,witnesses};
}
console.log(JSON.stringify(verify()));
