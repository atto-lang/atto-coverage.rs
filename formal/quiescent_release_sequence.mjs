// Bounded release-sequence/read-from model of runtime QuiescentBank.
// Distinct per-writer counters, up to three single-use leases, zero or one hit,
// two idempotent seals. No scheduler, arbitrary Rust execution or liveness claim.
// All state writes in the real protocol are RMWs. An acquire load reading an
// RMW observes every earlier release head whose release sequence includes it.
function verify(mutant = "none") {
  let histories=0, pending=0, complete=0, missing=0, witness=null;
  for(let n=0;n<=3;n++)for(let hitMask=0;hitMask<(1<<n);hitMask++){
    const all=(1<<n)-1;
    function walk(admitted,retired,hits,seals,modifications,trace){
      if(admitted===all&&retired===all&&seals===2){
        histories++;
        const totalHits=hits;
        // Enumerate every potentially read-from state modification, including
        // a stale initial/nonterminal one. Conservative overapproximation:
        // actual read-read coherence may exclude some stale observations.
        for(let j=-1;j<modifications.length;j++){
          const s=j<0?{live:0,sealed:false}:modifications[j];
          if(!s.sealed||s.live!==0){pending++;continue;}
          complete++;
          let visible=0;
          if(mutant!=="relaxed_snapshot"){
            // Traverse contiguous RMW release sequence backwards from reads-from.
            // A foreign plain store terminates earlier sequences.
            for(let k=j;k>=0;k--){
              const m=modifications[k];
              if(m.release)visible|=m.publishes;
              if(!m.rmw)break;
            }
          }
          // Coherence of the per-writer atomic counter forbids a pre-hit read
          // once its hit happens-before this snapshot. Otherwise stale zero
          // is allowed by this reduced model.
          if((visible&totalHits)!==totalHits){
            missing++;
            if(!witness)witness={trace,readsFrom:j,visible,totalHits};
          }
        }
        return;
      }
      const count=x=>x.toString(2).replaceAll("0","").length;
      const append=(a,r,h,s,label,publishes,release,rmw=true)=>walk(a,r,h,s,[...modifications,{live:count(a&~r),sealed:s>0,publishes,release,rmw}],[...trace,label]);
      for(let i=0;i<n;i++){
        const b=1<<i;
        if(!(admitted&b)&&seals===0)append(admitted|b,retired,hits,seals,"admit"+i,0,true);
        if((admitted&b)&&!(retired&b)){
          if((hitMask&b)&&!(hits&b))walk(admitted,retired,hits|b,seals,modifications,[...trace,"hit"+i]);
          else append(admitted,retired|b,hits,seals,"retire"+i,hits&b,mutant!=="relaxed_retire");
        }
      }
      if(seals<2)append(admitted,retired,hits,seals+1,"seal",0,true,mutant!=="plain_seal");
    }
    walk(0,0,0,0,[],[]);
  }
  return {histories,pending,complete,missing,witness};
}
const good=verify();
if(good.missing!==0||good.histories===0||good.complete===0||good.pending===0)throw Error(JSON.stringify(good));
const mutants=["relaxed_snapshot","relaxed_retire","plain_seal"].map(name=>({name,...verify(name)}));
if(mutants.some(x=>x.missing===0))throw Error("mutation survived");
console.log(JSON.stringify({good,mutants}));
