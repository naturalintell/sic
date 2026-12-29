import Sic.Basic
/-!
# Totals, averages and correlation triples

`total_refute`: addends printed to the same precision cannot miss their printed
total by more than half a unit each, plus half a unit for the total.

`gram_nonneg` is the fact behind the correlation-matrix check: for any data
columns, a weighted sum of columns has a non-negative sum of squares.
-/

namespace Sic

/-- `x / d` is a value that prints as mantissa `m` in units of one: `|x/d - m| ≤ 1/2`. -/
def Prints (m x d : Int) : Prop := 2 * m * d - d ≤ 2 * x ∧ 2 * x ≤ 2 * m * d + d

/-- Pointwise: each true part prints as the corresponding reported mantissa. -/
def PrintsAll : List Int → List Int → Int → Prop
  | [], [], _ => True
  | m :: ms, x :: xs, d => Prints m x d ∧ PrintsAll ms xs d
  | _, _, _ => False

theorem printsAll_sum {d : Int} : (ms xs : List Int) → PrintsAll ms xs d →
    2 * ms.sum * d - ms.length * d ≤ 2 * xs.sum ∧ 2 * xs.sum ≤ 2 * ms.sum * d + ms.length * d
  | [], [], _ => by simp
  | m :: ms, x :: xs, h => by
    obtain ⟨h1, h2⟩ := printsAll_sum ms xs h.2
    obtain ⟨h3, h4⟩ := h.1
    simp only [List.sum_cons, List.length_cons, Int.natCast_add, Int.natCast_one]
    constructor <;> grind
  | [], _ :: _, h => by simp [PrintsAll] at h
  | _ :: _, [], h => by simp [PrintsAll] at h

/-- Reported parts `ms` and reported total `T` (same printed precision) are irreconcilable. -/
theorem total_refute {ms : List Int} {T : Int}
    (h : ((ms.length : Int) + 1 < 2 * (T - ms.sum)) ∨ ((ms.length : Int) + 1 < 2 * (ms.sum - T))) :
    ¬ ∃ (d : Int) (xs : List Int), 0 < d ∧ PrintsAll ms xs d ∧ Prints T xs.sum d := by
  rintro ⟨d, xs, hd, hp, h3, h4⟩
  obtain ⟨h1, h2⟩ := printsAll_sum ms xs hp
  rcases h with h | h
  · have := Int.mul_lt_mul_of_pos_right h hd
    grind
  · have := Int.mul_lt_mul_of_pos_right h hd
    grind

def dot : List Int → List Int → Int
  | v :: vs, x :: xs => v * x + dot vs xs
  | _, _ => 0

/-- Sum over observations of (weighted combination of the columns)². -/
def quad (v : List Int) (rows : List (List Int)) : Int :=
  (rows.map fun r => dot v r * dot v r).sum

theorem gram_nonneg (v : List Int) (rows : List (List Int)) : 0 ≤ quad v rows := by
  induction rows with
  | nil => simp [quad]
  | cons r rs ih =>
    simp only [quad, List.map_cons, List.sum_cons] at *
    have : 0 ≤ dot v r * dot v r := by
      rcases Int.le_total 0 (dot v r) with h | h
      · exact Int.mul_nonneg h h
      · have := Int.mul_nonneg (Int.neg_nonneg.2 h) (Int.neg_nonneg.2 h)
        rwa [Int.neg_mul_neg] at this
    omega

end Sic
