// Standalone finite reference model; not the production Rust gate.
// Each expected test has a distinct required site and assertion. A receipt
// represents one execution with independent scope, quality, hit and assertion
// evidence. The policy requires exactly one matching execution per test.
export function verify() {
  const tests = [0, 1];
  const variants = [null];
  for (const test of [0, 1, 2])
    for (let bits = 0; bits < 16; ++bits)
      variants.push({test, bound: !!(bits&1), good: !!(bits&2),
        hit: !!(bits&4), assertion: !!(bits&8)});
  const assert = (ok, reason) => { if (!ok) throw new Error(reason); };
  function qualify(rows, mutation = "") {
    if (mutation !== "unexpected" && rows.some(r => !tests.includes(r.test))) return false;
    const eligible = r => (mutation === "scope" || r.bound) &&
      (mutation === "quality" || r.good);
    return tests.every(test => {
      const runs = rows.filter(r => r.test === test);
      if (!runs.length) return mutation === "missing";
      if (mutation === "retry")
        return runs.some(r => eligible(r) && r.hit && r.assertion);
      if (mutation === "split_retry")
        return runs.some(eligible) && runs.some(r=>r.hit) && runs.some(r=>r.assertion);
      if (runs.length !== 1) return false;
      const r = runs[0];
      if (!eligible(r)) return false;
      if (mutation === "cross_test")
        return rows.some(x=>x.hit) && rows.some(x=>x.assertion);
      if (mutation === "hit_as_assertion") return r.hit;
      return r.hit && r.assertion;
    });
  }
  // Independent multiset oracle: the only admitted multiset is exactly the
  // two fully qualified expected execution descriptions, each with count one.
  const signature = r => [r.test, +r.bound, +r.good, +r.hit, +r.assertion].join(":");
  const expected = ["0:1:1:1:1", "1:1:1:1:1"].join("|");
  const oracle = rows => rows.map(signature).sort().join("|") === expected;
  const names = ["unexpected","scope","quality","missing","retry","split_retry",
    "cross_test","hit_as_assertion"];
  const counterexamples = Object.fromEntries(names.map(n=>[n,0]));
  let worlds = 0, accepted = 0;
  for (const a of variants) for (const b of variants) for (const c of variants) {
    const rows = [a,b,c].filter(x=>x!==null);
    const want = oracle(rows);
    assert(qualify(rows)===want, "multiset disagreement");
    assert(qualify(rows.slice().reverse())===want, "order dependence");
    ++worlds; if (want) ++accepted;
    for (const n of names) if (qualify(rows,n)!==want) ++counterexamples[n];
  }
  assert(accepted===6, "unexpected number of accepted slot permutations");
  for(const n of names) assert(counterexamples[n]>0,"undetected mutation "+n);
  return {worlds, accepted, rejected:worlds-accepted, order_checks:worlds, counterexamples};
}
console.log(JSON.stringify(verify()));
