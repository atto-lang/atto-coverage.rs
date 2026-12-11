; 32-bit packed-word refinement of QuiescentBank atomic transitions.
; Assumes each RMW linearizes and retirement owns one live lease.
; Does not encode Rust/C++ weak memory, scheduler liveness or lease authenticity.
(set-logic QF_BV)
(declare-const word (_ BitVec 32))
(declare-const count (_ BitVec 32))
(declare-const closed Bool)
(declare-const counter (_ BitVec 32))
(define-fun seal () (_ BitVec 32) #x80000000)
(define-fun mask () (_ BitVec 32) #x7fffffff)
(define-fun max () (_ BitVec 32) #xffffffff)
(define-fun rep ((w (_ BitVec 32)) (c (_ BitVec 32)) (s Bool)) Bool
  (and (bvule c mask) (= w (bvor c (ite s seal #x00000000)))))
(define-fun admitted () Bool
  (and (= (bvand word seal) #x00000000) (distinct word mask)))
(define-fun hit ((v (_ BitVec 32))) (_ BitVec 32)
  (ite (= v max) v (bvadd v #x00000001)))
(assert (rep word count closed))
; 1. Admission guard agrees with the abstract protocol, in both directions.
(push)
(assert (distinct admitted (and (not closed) (bvult count mask))))
(check-sat)
(pop)
; 2. Successful admission increments count without changing the seal bit.
(push)
(assert admitted)
(assert (not (rep (bvadd word #x00000001) (bvadd count #x00000001) closed)))
(check-sat)
(pop)
; 3. Seal preserves live count and is idempotent.
(push)
(assert (or (not (rep (bvor word seal) count true))
            (distinct (bvor (bvor word seal) seal) (bvor word seal))))
(check-sat)
(pop)
; 4. A valid retirement decrements count without changing the seal bit.
(push)
(assert (bvugt count #x00000000))
(assert (not (rep (bvsub word #x00000001) (bvsub count #x00000001) closed)))
(check-sat)
(pop)
; 5. Exact readiness is equivalent to sealed and no live writers.
(push)
(assert (distinct (= word seal) (and closed (= count #x00000000))))
(check-sat)
(pop)
; 6. Full count and sealed states cannot admit.
(push)
(assert (or closed (= count mask)))
(assert admitted)
(check-sat)
(pop)
; 7. Saturating counter never decreases and max is absorbing.
(push)
(assert (or (bvult (hit counter) counter)
            (and (= counter max) (distinct (hit counter) max))))
(check-sat)
(pop)
; 8. Every nonmax hit increments exactly once, without wrapping.
(push)
(assert (distinct counter max))
(assert (or (distinct (hit counter) (bvadd counter #x00000001))
            (bvule (hit counter) counter)))
(check-sat)
(pop)
; Negative controls must be satisfiable.
; 9. Unguarded admission at full count manufactures the seal bit.
(push)
(assert (not closed))
(assert (= count mask))
(assert (= (bvadd word #x00000001) seal))
(check-sat)
(pop)
; 10. A seal-bit-only readiness test admits an active writer.
(push)
(assert closed)
(assert (bvugt count #x00000000))
(assert (= (bvand word seal) seal))
(check-sat)
(pop)
; 11. Unguarded retirement at zero crosses the state representation.
(push)
(assert (= count #x00000000))
(assert (not (rep (bvsub word #x00000001) (bvsub count #x00000001) closed)))
(check-sat)
(pop)
; 12. Wrapping increment loses the saturation sentinel.
(push)
(assert (= counter max))
(assert (= (bvadd counter #x00000001) #x00000000))
(check-sat)
(pop)
