; Reference model only: not a proof of Atto compiler lowering, scheduler, or ABI.
(set-logic QF_BV)
(declare-const fail_acquire Bool)
(declare-const cancel Bool)
(declare-const fail_write Bool)
(declare-const fail_close Bool)
; Symbolic transition relation. 0=acquire, 1=acquisition error, 2=acquired,
; 3=cancelled, 4=write error, 5=write success. Terminal result codes 0..4.
(define-fun acquired_state () (_ BitVec 3) (ite fail_acquire #b001 #b010))
(define-fun body_state () (_ BitVec 3)
  (ite (= acquired_state #b010)
    (ite cancel #b011 (ite fail_write #b100 #b101)) acquired_state))
(define-fun cleanup () Bool (or (= body_state #b011) (= body_state #b100) (= body_state #b101)))
(define-fun cleanup_count () (_ BitVec 2) (ite cleanup #b01 #b00))
(define-fun prior () (_ BitVec 3)
  (ite (= body_state #b011) #b010 (ite (= body_state #b100) #b011 #b000)))
(define-fun result () (_ BitVec 3)
  (ite (= acquired_state #b001) #b001
    (ite (and (= prior #b000) fail_close) #b100 prior)))
; Ten probes, in reference fixture order.
(define-fun p0 () Bool (= acquired_state #b010))
(define-fun p1 () Bool (= acquired_state #b001))
(define-fun p2 () Bool (= body_state #b011))
(define-fun p3 () Bool (= body_state #b100))
(define-fun p4 () Bool (= body_state #b101))
(define-fun p5 () Bool (and cleanup (= prior #b010)))
(define-fun p6 () Bool (and cleanup (= prior #b011)))
(define-fun p7 () Bool (and cleanup (= prior #b000)))
(define-fun p8 () Bool (and cleanup (not fail_close)))
(define-fun p9 () Bool (and cleanup fail_close))
; 1. No release before acquisition; exactly one cleanup attempt otherwise.
(push)
(assert (not (= cleanup_count (ite fail_acquire #b00 #b01))))
(check-sat) ; unsat
(pop)
; 2. Fixture error precedence (illustrative, not normative language semantics).
(push)
(assert (not (= result (ite fail_acquire #b001 (ite cancel #b010
  (ite fail_write #b011 (ite fail_close #b100 #b000)))))))
(check-sat) ; unsat
(pop)
; 3. All probes agree with independent input predicates, including suppressed failures.
(push)
(assert (not (and (= p0 (not fail_acquire)) (= p1 fail_acquire)
  (= p2 (and (not fail_acquire) cancel))
  (= p3 (and (not fail_acquire) (not cancel) fail_write))
  (= p4 (and (not fail_acquire) (not cancel) (not fail_write)))
  (= p5 p2) (= p6 p3) (= p7 p4)
  (= p8 (and (not fail_acquire) (not fail_close)))
  (= p9 (and (not fail_acquire) fail_close)))))
(check-sat) ; unsat
(pop)
; 4. Exactly one acquisition outcome, at most one body outcome,
; exactly one cleanup reason and one close outcome iff acquired.
(define-fun bit ((x Bool)) (_ BitVec 2) (ite x #b01 #b00))
(push)
(assert (not (and (xor p0 p1)
  (= (bvadd (bvadd (bit p2) (bit p3)) (bit p4)) cleanup_count)
  (= (bvadd (bvadd (bit p5) (bit p6)) (bit p7)) cleanup_count)
  (= (bvadd (bit p8) (bit p9)) cleanup_count))))
(check-sat) ; unsat
(pop)
; 5-14. Each declared probe is reachable (sat is required, not vacuous proof).
(push) (assert p0) (check-sat) (pop)
(push) (assert p1) (check-sat) (pop)
(push) (assert p2) (check-sat) (pop)
(push) (assert p3) (check-sat) (pop)
(push) (assert p4) (check-sat) (pop)
(push) (assert p5) (check-sat) (pop)
(push) (assert p6) (check-sat) (pop)
(push) (assert p7) (check-sat) (pop)
(push) (assert p8) (check-sat) (pop)
(push) (assert p9) (check-sat) (pop)
; 15-17. One successful atomic counter transition (not CAS memory-order proof).
(declare-const count (_ BitVec 32))
(define-fun next () (_ BitVec 32)
  (ite (= count #xffffffff) #xffffffff (bvadd count #x00000001)))
(push) (assert (bvult next count)) (check-sat) (pop) ; unsat
(push) (assert (and (= count #xffffffff) (not (= next count)))) (check-sat) (pop) ; unsat
(push) (assert (and (not (= count #xffffffff)) (not (bvugt next count)))) (check-sat) (pop) ; unsat
; 18-20. Negative controls: mutants have actual counterexamples.
(push) (assert (and cleanup (not (= #b00 cleanup_count)))) (check-sat) (pop) ; sat
(push) (assert (and cleanup (not (= #b10 cleanup_count)))) (check-sat) (pop) ; sat
(push) (assert (and fail_close cleanup (not (= #b100 result)))) (check-sat) (pop) ; sat
