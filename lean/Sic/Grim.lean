import Sic.Basic
/-!
# GRIM: which means can integer data have?

`grimCheck m t c b` decides whether some integer total `s` gives `c * s / b`
rounding to `m / t`. Use `c = 1` for means and `c = 100` for percentages.
The test is sound *and* complete (`grim_iff`).
-/

namespace Sic

def grimCheck (m t c b : Int) : Bool :=
  hasMultiple (2 * m * b - b) (2 * m * b + b) (2 * t * c)

theorem grim_iff {m t c b : Int} (ht : 0 < t) (hc : 0 < c) :
    grimCheck m t c b = true ↔ ∃ s : Int, Rounds m t (c * s) b := by
  have hq : 0 < 2 * t * c := Int.mul_pos (by omega) hc
  unfold grimCheck Rounds
  rw [hasMultiple_iff hq]
  simp only [Int.mul_assoc]

/-- The form used by certificates for a mean of integer data. -/
theorem grim_refute {m t n : Int} (ht : 0 < t) (h : grimCheck m t 1 n = false) :
    ¬ ∃ xs : List Int, (xs.length : Int) = n ∧ Rounds m t xs.sum n := by
  rintro ⟨xs, _, hr⟩
  have : grimCheck m t 1 n = true :=
    (grim_iff ht (by decide)).2 ⟨xs.sum, by simpa using hr⟩
  simp [this] at h

/-- The form used by certificates for a percentage of a whole number of cases. -/
theorem percent_refute {m t n : Int} (ht : 0 < t) (h : grimCheck m t 100 n = false) :
    ¬ ∃ cases : Int, Rounds m t (100 * cases) n := by
  intro hx
  have := (grim_iff ht (by decide)).2 hx
  simp [this] at h

end Sic
