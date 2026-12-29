/-!
# Rounding, stated without real numbers

A paper prints `3.47`. We store the mantissa `m = 347` and scale `t = 100`.
The true value is a ratio of integers `s / b` with `0 < b`.
`Rounds m t s b` says `|s/b - m/t| ≤ 1/(2t)`, multiplied out so that only
integers appear. Both ends are inclusive, so half-up, half-even, half-down and
half-away conventions all satisfy it: a refutation holds under every one of them.
-/

namespace Sic

def Rounds (m t s b : Int) : Prop :=
  2 * m * b - b ≤ 2 * t * s ∧ 2 * t * s ≤ 2 * m * b + b

instance (m t s b : Int) : Decidable (Rounds m t s b) :=
  inferInstanceAs (Decidable (_ ∧ _))

/-- Some multiple of `q` lies in `[lo, hi]`, decided with one division. -/
def hasMultiple (lo hi q : Int) : Bool := decide (lo ≤ q * (hi / q))

theorem hasMultiple_iff {lo hi q : Int} (hq : 0 < q) :
    hasMultiple lo hi q = true ↔ ∃ s : Int, lo ≤ q * s ∧ q * s ≤ hi := by
  unfold hasMultiple
  rw [decide_eq_true_iff]
  constructor
  · intro h
    exact ⟨hi / q, h, Int.mul_ediv_self_le (Int.ne_of_gt hq)⟩
  · rintro ⟨s, h1, h2⟩
    have hs : s ≤ hi / q := (Int.le_ediv_iff_mul_le hq).2 (by rw [Int.mul_comm]; exact h2)
    exact Int.le_trans h1 (Int.mul_le_mul_of_nonneg_left hs (Int.le_of_lt hq))

end Sic
