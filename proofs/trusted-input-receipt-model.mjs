// Host-only bounded protocol reference; not an OS sandbox or attestation.
// A trusted broker independently pins the artifact and contract before start.
// Actual consumed input events occur DURING execution, not during staging.
// A failed/partial/mismatched execution is retained as nonqualifying evidence.
function verify() {
  const ops=["pin","pin_wrong","contract","contract_wrong","start","read0","read1","read_wrong",
    "pass","fail","incomplete","publish","reset"];
  const initial={phase:"new",reads:0,contract:false,tainted:false,outcome:null,receipt:null};
  const key=s=>JSON.stringify(s);
  function qualifies(s,m=""){
    return (s.outcome==="pass"||m==="launder_failure") &&
      (s.reads===2||m==="missing_input") && (!s.tainted||m==="ignore_mismatch") &&
      (s.contract||m==="missing_contract");
  }
  function step(s,op,m="") {
    const n={...s};
    if(op==="reset") return null;
    if(s.phase==="published") return m==="replay"&&op==="publish"?n:null;
    if(op==="pin"&&s.phase==="new"){n.phase="bound";return n;}
    if(op==="pin_wrong"&&s.phase==="new"){n.phase=m==="wrong_artifact"?"bound":"poison";return n;}
    if(s.phase==="bound"){
      if(op==="contract_wrong"||op==="contract"&&s.contract){n.phase="poison";return n;}
      if(op==="contract"){n.contract=true;return n;}
      if(op==="start"&&(s.contract||m==="missing_contract")){n.phase="running";return n;}
    }
    if(s.phase==="running"){
      if(op==="read_wrong"){if(m!=="ignore_mismatch")n.tainted=true;return n;}
      if(op==="read0"||op==="read1"){
        const index=Number(op[4]);
        if(index===s.reads||m==="unordered"&&s.reads<2)n.reads++;
        else n.tainted=true;
        return n;
      }
      if(["pass","fail","incomplete"].includes(op)){n.phase="finished";n.outcome=op;return n;}
      if(op==="publish"&&m==="early_publish"){
        n.phase="published";n.receipt={outcome:"pass",qualified:true};return n;
      }
    }
    if(op==="publish"&&s.phase==="finished"){
      n.phase="published";n.receipt={outcome:s.outcome,qualified:qualifies(s,m)};return n;
    }
    return null;
  }
  // Separate phase-indexed successor specification.
  function relation(s) {
    const out=new Map(), add=(op,delta={})=>out.set(op,{...s,...delta});
    switch(s.phase){
      case "new":add("pin",{phase:"bound"});add("pin_wrong",{phase:"poison"});break;
      case "bound":
        add("contract",s.contract?{phase:"poison"}:{contract:true});
        add("contract_wrong",{phase:"poison"});
        if(s.contract)add("start",{phase:"running"});
        break;
      case "running":
        for(const [i,op] of ["read0","read1"].entries())
          add(op,i===s.reads?{reads:i+1}:{tainted:true});
        add("read_wrong",{tainted:true});
        for(const outcome of ["pass","fail","incomplete"])add(outcome,{phase:"finished",outcome});
        break;
      case "finished":
        add("publish",{phase:"published",receipt:{outcome:s.outcome,
          qualified:JSON.stringify([s.outcome,s.reads,s.tainted,s.contract])===JSON.stringify(["pass",2,false,true])}});
        break;
    }
    return out;
  }
  const assert=(v,msg)=>{if(!v)throw Error(msg)};
  const mutations=["wrong_artifact","ignore_mismatch","unordered","missing_input","missing_contract",
    "launder_failure","early_publish","replay"];
  const witnesses=Object.fromEntries(mutations.map(x=>[x,0]));
  const reached=new Map([[key(initial),initial]]), queue=[initial];
  let transitions=0,admitted=0,receipts=0,nonqualifying=0,observedFailures=0;
  while(queue.length){
    const s=queue.pop(), spec=relation(s);
    assert(s.reads>=0&&s.reads<=2,"prefix bound");
    if(["running","finished","published"].includes(s.phase))
      assert(s.contract,"no execution without independently bound contract");
    else assert(s.reads===0&&!s.tainted,"staging is not consumed input evidence");
    if(s.phase==="published"){
      assert(s.receipt.outcome===s.outcome&&s.outcome!==null,"exact observed outcome");
      assert(s.receipt.qualified===(s.outcome==="pass"&&s.reads===2&&!s.tainted),"qualification");
      receipts++;if(!s.receipt.qualified)nonqualifying++;
      if(s.outcome!=="pass")observedFailures++;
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
  assert(receipts===18&&nonqualifying===17&&observedFailures===12,"terminal outcome preservation");
  for(const m of mutations)assert(witnesses[m]>0,"undetected mutation "+m);
  return {states:reached.size,transitions,admitted,rejected:transitions-admitted,receipts,nonqualifying,observedFailures,witnesses};
}
console.log(JSON.stringify(verify()));
