; Full-width inductive/composition properties for linearized bank operations.
; Not a weak-memory, ownership, fairness, or scheduler proof.
(set-logic QF_BV)
(declare-const w (_ BitVec 32))
(declare-const op (_ BitVec 2))
(define-fun seal () (_ BitVec 32) #x80000000)
(define-fun mask () (_ BitVec 32) #x7fffffff)
(define-fun count ((x (_ BitVec 32))) (_ BitVec 32) (bvand x mask))
(define-fun closed ((x (_ BitVec 32))) Bool (distinct (bvand x seal) #x00000000))
(define-fun ready ((x (_ BitVec 32))) Bool (= x seal))
; 00 idle, 01 admit, 10 retire, 11 seal.
(define-fun legal ((x (_ BitVec 32)) (a (_ BitVec 2))) Bool
  (ite (= a #b01) (and (not (closed x)) (bvult (count x) mask))
    (ite (= a #b10) (bvugt (count x) #x00000000) true)))
(define-fun step ((x (_ BitVec 32)) (a (_ BitVec 2))) (_ BitVec 32)
  (ite (= a #b01) (bvadd x #x00000001)
    (ite (= a #b10) (bvsub x #x00000001)
      (ite (= a #b11) (bvor x seal) x))))
; 1. Once closed, every legal transition remains closed.
(push)
(assert (and (closed w) (legal w op) (not (closed (step w op)))))
(check-sat)
(pop)
; 2. Once ready, every legal transition preserves the same packed word.
(push)
(assert (and (ready w) (legal w op) (distinct (step w op) w)))
(check-sat)
(pop)
; 3. No legal transition increases the live-writer count after seal.
(push)
(assert (and (closed w) (legal w op) (bvugt (count (step w op)) (count w))))
(check-sat)
(pop)
; 4. Seal and valid retirement commute, and retirement remains legal after seal.
(push)
(assert (legal w #b10))
(assert (or (not (legal (step w #b11) #b10))
  (distinct (step (step w #b11) #b10) (step (step w #b10) #b11))))
(check-sat)
(pop)
; 5. Retirement after seal reduces the natural-valued rank exactly once.
(push)
(assert (and (closed w) (legal w #b10)))
(assert (or (not (bvult (count (step w #b10)) (count w)))
  (distinct (bvadd (count (step w #b10)) #x00000001) (count w))))
(check-sat)
(pop)
; 6. No admission can be legal after seal, irrespective of the original count.
(push)
(assert (legal (step w #b11) #b01))
(check-sat)
(pop)
; Negative control: XOR-seal reopens a closed word.
(push)
(assert (and (closed w) (not (closed (bvxor w seal)))))
(check-sat)
(pop)
; Negative control: retirement at zero can reopen a ready word.
(push)
(assert (and (ready w) (not (closed (step w #b10)))))
(check-sat)
(pop)
; Negative control: admitting after seal increases the closed rank.
(push)
(assert (and (closed w) (bvult (count w) mask)
  (bvugt (count (step w #b01)) (count w))))
(check-sat)
(pop)
