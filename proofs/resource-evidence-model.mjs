// Bounded reference policy; not the production coverage gate or attestation.
function resourceEvidenceModel(){
 // Abstract identities are already authenticated by an external trusted broker.
 // Three independent receipt classes: model, production certificate, execution.
 const variants=[null];
 for(const kind of ["model","certificate","execution"])
  for(const identity of [false,true])
   for(const complete of [false,true])
    for(const status of ["pass","fail","not_executed"])
     variants.push({kind,identity,complete,status});
 function qualify(rows){
  const required=["model","certificate","execution"];
  if(rows.length!==required.length)return false;
  return required.every(kind=>{
   const selected=rows.filter(r=>r.kind===kind);
   return selected.length===1&&selected[0].identity&&selected[0].complete&&selected[0].status==="pass";
  });
 }
 const sig=r=>`${r.kind}:${+r.identity}:${+r.complete}:${r.status}`;
 const expected=["certificate:1:1:pass","execution:1:1:pass","model:1:1:pass"].join("|");
 let worlds=0,accepted=0,rejected=0;
 for(const a of variants)for(const b of variants)for(const c of variants){
  const rows=[a,b,c].filter(r=>r!==null);
  const want=rows.map(sig).sort().join("|")===expected;
  if(qualify(rows)!==want||qualify(rows.slice().reverse())!==want)throw Error("resource qualification mismatch");
  worlds++;if(want)accepted++;else rejected++;
 }
 // An allocation measurement is a separate scoped observation, not a proof.
 function measurement(observed,complete,counts){
  if(!observed||!complete||!Array.isArray(counts)||counts.length!==5||
     counts.some(x=>!Number.isSafeInteger(x)||x<0))return "NOT_MEASURED";
  return counts.every(x=>x===0)?"ZERO_OBSERVED":"NONZERO_OBSERVED";
 }
 let observations=0;
 for(const observed of [false,true])for(const complete of [false,true])
  for(let bits=0;bits<32;bits++){
   const counts=Array.from({length:5},(_,i)=>(bits>>i)&1);
   const want=!observed||!complete?"NOT_MEASURED":bits===0?"ZERO_OBSERVED":"NONZERO_OBSERVED";
   if(measurement(observed,complete,counts)!==want)throw Error("measurement mismatch");
   observations++;
  }
 for(const counts of [null,[],[0,0,0,0,-1],[0,0,0,0,0.5],[0,0,0,0,Infinity]])
  if(measurement(true,true,counts)!=="NOT_MEASURED")throw Error("malformed measurement");
 if(worlds!==50653||accepted!==6||observations!==128)throw Error("resource census");
 return {worlds,accepted,rejected,orderChecks:worlds,observations,malformedControls:5};
}
console.log(JSON.stringify(resourceEvidenceModel()));
