import Sic.Basic
/-!
# Classification metrics must come from whole-number confusion matrices

With `P` real positives and `N` real negatives, everything is determined by the
integers `tp ≤ P` and `tn ≤ N`. Each reported metric is a ratio of integers, so a
set of reported metrics is possible only if some `(tp, tn)` rounds to all of them.
-/

namespace Sic

/-- A reported metric `m / t` on the 0-1 scale times `c` (100 for percentages). -/
structure Metric where
  m : Int
  t : Int
  c : Int
deriving Repr

def Metric.ok (x : Metric) (num den : Int) : Prop := 0 < den ∧ Rounds x.m x.t (x.c * num) den

instance (x : Metric) (num den : Int) : Decidable (x.ok num den) :=
  inferInstanceAs (Decidable (_ ∧ _))

def okOpt : Option Metric → Int → Int → Prop
  | none, _, _ => True
  | some x, a, b => x.ok a b

instance : (x : Option Metric) → (a b : Int) → Decidable (okOpt x a b)
  | none, _, _ => inferInstanceAs (Decidable True)
  | some x, a, b => inferInstanceAs (Decidable (x.ok a b))

structure Metrics where
  sens : Option Metric := none
  spec : Option Metric := none
  prec : Option Metric := none
  acc : Option Metric := none
  f1 : Option Metric := none

/-- `tp` true positives of `P`, `tn` true negatives of `N`, matching every reported metric. -/
def Realizes (r : Metrics) (P N tp tn : Nat) : Prop :=
  tp ≤ P ∧ tn ≤ N ∧
  okOpt r.sens tp P ∧ okOpt r.spec tn N ∧
  okOpt r.prec tp (tp + (N - tn : Int)) ∧
  okOpt r.acc (tp + tn) (P + N) ∧
  okOpt r.f1 (2 * tp) (tp + (N - tn : Int) + P)

def confusionCheck (r : Metrics) (P N : Nat) : Bool :=
  (List.range (P + 1)).any fun tp =>
    decide (okOpt r.sens tp P) &&
    (List.range (N + 1)).any fun tn =>
      decide (okOpt r.spec tn N) &&
      decide (okOpt r.prec tp (tp + (N - tn : Int))) &&
      decide (okOpt r.acc (tp + tn) (P + N)) &&
      decide (okOpt r.f1 (2 * tp) (tp + (N - tn : Int) + P))

theorem confusion_iff (r : Metrics) (P N : Nat) :
    confusionCheck r P N = true ↔ ∃ tp tn : Nat, Realizes r P N tp tn := by
  simp only [confusionCheck, Realizes, List.any_eq_true, List.mem_range, Bool.and_eq_true,
    decide_eq_true_iff]
  constructor
  · rintro ⟨tp, h1, h2, tn, h3, ⟨⟨h4, h5⟩, h6⟩, h7⟩
    exact ⟨tp, tn, by omega, by omega, h2, h4, h5, h6, h7⟩
  · rintro ⟨tp, tn, h1, h2, h3, h4, h5, h6, h7⟩
    exact ⟨tp, by omega, h3, tn, by omega, ⟨⟨h4, h5⟩, h6⟩, h7⟩

theorem confusion_refute {r : Metrics} {P N : Nat} (h : confusionCheck r P N = false) :
    ¬ ∃ tp tn : Nat, Realizes r P N tp tn := by
  intro hx
  have := (confusion_iff r P N).2 hx
  simp [this] at h

end Sic
