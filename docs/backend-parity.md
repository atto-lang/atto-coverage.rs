# Backend coverage qualification contract (draft)

All Tier 1 backends emit the same semantic obligation vocabulary before
optimization. Compile-time lowering is normative; live JIT instrumentation
may optionally supply diagnostic observations but cannot replace AOT evidence.

Each compiler must produce: source/semantic map, build and compiler identity,
static manifest binding, bounded counter layout, and exact test inventory
receipts. Disabled coverage emits no probes, counters, runtime linkage or
guest-visible side effects. Enabled probes may not allocate, suspend, throw,
change ownership, introduce GC/JIT dependencies, or depend on tracing.

Conformance matrix: Rust/native and Rust/Wasm, JVM/Graal native image,
LLVM/native, Forge/native, Cranelift/native, .NET NativeAOT, JS/host and
browser/Wasm where supported. Test identical positive and negative guests:
branch true/false; result Ok/Err; option Some/None; allocator exhaustion;
partial initialization cleanup; cancellation; deferred cleanup; actor
mailbox saturation and failed ownership transfer. Report unsupported
obligations as unsupported; do not merge coverage across backend targets.

For each lane independently: compare ordinary and instrumented outputs and
exit codes, exact test receipt inventory, declared site coverage, no lost
events, and no hidden fallback. Check ordinary artifact link/IR for omitted
probes. Review platform-specific counter lowering and export quiescence.
The finite oracle is an independent simplified model, not a proof of the
Rust implementation, atomic memory ordering, compiler transformation or
semantic map completeness. No backend is certified by this document.

The reference Rust runtime now offers Bank<N>, static probe ordinals and a
caller-owned export array. Saturation produces the existing loss sentinel.
This is a compile-time storage API, not evidence that any compiler emits it.
The exact-schema assertion oracle enumerates 512 combinations of receipt,
hit and contract identity/eligibility plus the missing-hit FK control.

## 2026-11-29 compiler integration slice

Rust/Wasm [atto-source.rs #892](https://github.com/atto-lang/atto-source.rs/pull/892)
now carries an opt-in typed-IR function-entry emission pilot (head
5790c9e9f694d7a3d44f684d38015fc8ed23d0c6). Fixed instance-private i32 counters,
saturation sentinel, getter functions instead of exported mutable storage.
AOT code emission has no probe allocation, imports or runtime JIT requirement.
The pilot is limited to checked synchronous scalar modules, and is not
wired to the public compiler CLI or to the authenticated coverage collector.

Local Node 22.16.0 executed formal/wasm_probe_model.js: 1,568/1,568 bounded
actual Wasm schedules, 7,840 hit comparisons. This independently executes
the same probe opcode sequence in a small constructed module; it does not
execute the Rust emitter or prove the full Atto lowering. Exact compiler
guest test execution is pending.

Compiler-native index [atto-index.rs #5](https://github.com/atto-lang/atto-index.rs/pull/5)
accepts explicit checked-body region keys. Region ordinals are build-scoped
and can change after edits; overload identity and manifest binding are
mandatory. No positional fallback. Java pilot #2136 lacks equivalent
checked source-site IDs and spans. LLVM, Forge, Cranelift, .NET and JS
instrumentation emitters are unqualified; unsupported is never a pass.

## Native reference and query-budget evidence

The portable C11 reference implements the same saturating unsigned counter
contract as the scalar Wasm pilot. Locally GCC 14.2 and Clang 17 each passed
1,568 schedules at -O0 and -O2 (6,272 schedules, 31,360 hit comparisons across
four executions), including negative versus nonnegative branch outcomes.
Source blob adc7e653fbe4c4b50b5d92ea1d5c1abace7ca661. This checks a reference
native implementation, not Forge or LLVM Atto emitter parity, concurrency,
or the absence of allocations in the whole host executable. No backend
qualification is implied.

The typed AQL host budget is exercised by an independent SQLite model
(20/20 actual interruption/recovery cases on SQLite 3.46.1) and a 2,048-state
finite callback model. The Rust progress-hook implementation still requires
actual build/test evidence. Neither model proves wall-clock CPU bounds.
