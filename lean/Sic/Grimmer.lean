import Sic.Basic
/-!
# GRIMMER: which (mean, SD) pairs can integer data have?

`ys` are the participants' integer totals over `k` items, so a reported score is
`y / k`. For any such list, with `S = sum` and `Q = sum of squares`:

* `Q ≡ S (mod 2)`                               (`sumSq_parity`)
* `Q ≥ (2f+1)S - n f (f+1)` for every integer `f` (`sumSq_lower`)
* `Q ≤ (a+b)S - n a b` when all values are in `[a, b]` (`sumSq_upper`, Bhatia-Davis)

The reported mean confines `S`; the reported SD confines `Q`. If no integer pair
survives, no dataset exists: `grimmer_refute`.
-/

namespace Sic

def sumSq (xs : List Int) : Int := (xs.map fun x => x * x).sum

@[simp] theorem sumSq_nil : sumSq [] = 0 := rfl
@[simp] theorem sumSq_cons (x : Int) (xs : List Int) : sumSq (x :: xs) = x * x + sumSq xs := by
  simp [sumSq]

theorem consecutive_nonneg (z : Int) : 0 ≤ z * (z - 1) := by
  rcases Int.lt_or_le z 1 with h | h
  · have h1 : 0 ≤ -z := by omega
    have h2 : 0 ≤ -(z - 1) := by omega
    have := Int.mul_nonneg h1 h2
    rwa [Int.neg_mul_neg] at this
  · exact Int.mul_nonneg (by omega) (by omega)

theorem sq_parity (x : Int) : (x * x - x) % 2 = 0 := by
  rcases (by omega : x % 2 = 0 ∨ x % 2 = 1) with h | h
  · rw [Int.sub_emod, Int.mul_emod, h]; decide
  · rw [Int.sub_emod, Int.mul_emod, h]; decide

theorem sumSq_parity (xs : List Int) : (sumSq xs - xs.sum) % 2 = 0 := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have := sq_parity x
    simp only [sumSq_cons, List.sum_cons]
    omega

theorem sumSq_lower (f : Int) (xs : List Int) :
    (2 * f + 1) * xs.sum - xs.length * (f * (f + 1)) ≤ sumSq xs := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have h := consecutive_nonneg (x - f)
    simp only [sumSq_cons, List.sum_cons, List.length_cons, Int.natCast_add, Int.natCast_one]
    grind

theorem sumSq_upper (a b : Int) (xs : List Int) (h : ∀ x ∈ xs, a ≤ x ∧ x ≤ b) :
    sumSq xs ≤ (a + b) * xs.sum - xs.length * (a * b) := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have hx := h x (by simp)
    have h1 : 0 ≤ (x - a) * (b - x) := Int.mul_nonneg (by omega) (by omega)
    have h2 := ih fun y hy => h y (by simp [hy])
    simp only [sumSq_cons, List.sum_cons, List.length_cons, Int.natCast_add, Int.natCast_one]
    grind

theorem sum_lower (a : Int) (xs : List Int) (h : ∀ x ∈ xs, a ≤ x) : xs.length * a ≤ xs.sum := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have hx := h x (by simp)
    have h2 := ih fun y hy => h y (by simp [hy])
    simp only [List.sum_cons, List.length_cons, Int.natCast_add, Int.natCast_one]
    grind

theorem sum_upper (b : Int) (xs : List Int) (h : ∀ x ∈ xs, x ≤ b) : xs.sum ≤ xs.length * b := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have hx := h x (by simp)
    have h2 := ih fun y hy => h y (by simp [hy])
    simp only [List.sum_cons, List.length_cons, Int.natCast_add, Int.natCast_one]
    grind

/-- Optional scale limits, already multiplied by the number of items. -/
def InRange (lo hi : Option Int) (ys : List Int) : Prop :=
  (∀ a, lo = some a → ∀ y ∈ ys, a ≤ y) ∧ (∀ b, hi = some b → ∀ y ∈ ys, y ≤ b)

/-- `n² k²` times the variance numerator: `n·Σy² - (Σy)²`. -/
def spread (n : Int) (ys : List Int) : Int := n * sumSq ys - ys.sum * ys.sum

/-- The SD of `y / k` with divisor `n - ddof` rounds to `r / u`, squared and multiplied out. -/
def SDRounds (r u n k ddof : Int) (ys : List Int) : Prop :=
  (if r = 0 then 0 else (2 * r - 1) * (2 * r - 1) * (n * (n - ddof) * (k * k)))
      ≤ 4 * (u * u) * spread n ys ∧
  4 * (u * u) * spread n ys ≤ (2 * r + 1) * (2 * r + 1) * (n * (n - ddof) * (k * k))

instance (r u n k ddof : Int) (ys : List Int) : Decidable (SDRounds r u n k ddof ys) :=
  inferInstanceAs (Decidable (_ ∧ _))

/-- Ceiling division. -/
def cdiv (a b : Int) : Int := -((-a) / b)

theorem cdiv_le {a b x : Int} (hb : 0 < b) (h : a ≤ b * x) : cdiv a b ≤ x := by
  unfold cdiv
  have : -x ≤ (-a) / b := (Int.le_ediv_iff_mul_le hb).2 (by rw [Int.mul_comm]; grind)
  omega

theorem le_fdiv {a b x : Int} (hb : 0 < b) (h : b * x ≤ a) : x ≤ a / b :=
  (Int.le_ediv_iff_mul_le hb).2 (by rw [Int.mul_comm]; exact h)

/-- Could a dataset with total `s` have the reported SD? -/
def feasible (r u n k ddof : Int) (lo hi : Option Int) (s : Int) : Bool :=
  let base := n * (n - ddof) * (k * k)
  let c := 4 * (u * u)
  let ql := cdiv (cdiv (if r = 0 then 0 else (2 * r - 1) * (2 * r - 1) * base) c + s * s) n
  let qh := ((2 * r + 1) * (2 * r + 1) * base / c + s * s) / n
  let f := s / n
  let ql := max ql ((2 * f + 1) * s - n * (f * (f + 1)))
  let qh := match lo, hi with
    | some a, some b => min qh ((a + b) * s - n * (a * b))
    | _, _ => qh
  let ql := ql + (ql - s) % 2
  decide (ql ≤ qh) &&
    (match lo with | some a => decide (n * a ≤ s) | none => true) &&
    (match hi with | some b => decide (s ≤ n * b) | none => true)

theorem feasible_of_data {r u n k ddof : Int} {lo hi : Option Int} {ys : List Int}
    (hn : 0 < n) (hu : 0 < u) (hlen : (ys.length : Int) = n) (hr : InRange lo hi ys)
    (hsd : SDRounds r u n k ddof ys) : feasible r u n k ddof lo hi ys.sum = true := by
  obtain ⟨h1, h2⟩ := hsd
  have hc : 0 < 4 * (u * u) := by have := Int.mul_pos hu hu; omega
  have ql1 := cdiv_le hc h1
  have qh1 := le_fdiv hc h2
  unfold spread at ql1 qh1
  have ql2 := cdiv_le (x := sumSq ys) hn (a := cdiv (if r = 0 then 0 else
    (2 * r - 1) * (2 * r - 1) * (n * (n - ddof) * (k * k))) (4 * (u * u)) + ys.sum * ys.sum)
    (by omega)
  have qh2 := le_fdiv (x := sumSq ys) hn (a := (2 * r + 1) * (2 * r + 1) *
    (n * (n - ddof) * (k * k)) / (4 * (u * u)) + ys.sum * ys.sum) (by omega)
  have hl := sumSq_lower (ys.sum / n) ys
  rw [hlen] at hl
  have hp := sumSq_parity ys
  have hlo : ∀ a, lo = some a → n * a ≤ ys.sum := fun a ha => by
    have := sum_lower a ys (hr.1 a ha); rwa [hlen] at this
  have hhi : ∀ b, hi = some b → ys.sum ≤ n * b := fun b hb => by
    have := sum_upper b ys (hr.2 b hb); rwa [hlen] at this
  have hup : ∀ a b, lo = some a → hi = some b →
      sumSq ys ≤ (a + b) * ys.sum - n * (a * b) := fun a b ha hb => by
    have := sumSq_upper a b ys fun y hy => ⟨hr.1 a ha y hy, hr.2 b hb y hy⟩
    rwa [hlen] at this
  unfold feasible
  cases lo with
  | none =>
    cases hi with
    | none => simp; omega
    | some b => have := hhi b rfl; simp; omega
  | some a =>
    cases hi with
    | none => have := hlo a rfl; simp; omega
    | some b =>
      have := hlo a rfl; have := hhi b rfl; have := hup a b rfl rfl
      simp; omega

/-- Every integer total compatible with the reported mean, tried in turn. -/
def grimmerCheck (m t r u n k ddof : Int) (lo hi : Option Int) : Bool :=
  let den := n * k
  let s0 := cdiv (2 * m * den - den) (2 * t)
  let s1 := (2 * m * den + den) / (2 * t)
  (List.range (s1 - s0 + 1).toNat).any fun i => feasible r u n k ddof lo hi (s0 + i)

/-- If the check fails there is no dataset at all. This is what certificates cite. -/
theorem grimmer_refute {m t r u n k ddof : Int} {lo hi : Option Int}
    (hn : 0 < n) (ht : 0 < t) (hu : 0 < u)
    (h : grimmerCheck m t r u n k ddof lo hi = false) :
    ¬ ∃ ys : List Int, (ys.length : Int) = n ∧ InRange lo hi ys ∧
        Rounds m t ys.sum (n * k) ∧ SDRounds r u n k ddof ys := by
  rintro ⟨ys, hlen, hr, hm, hsd⟩
  have hf := feasible_of_data hn hu hlen hr hsd
  have h0 := cdiv_le (by omega : 0 < 2 * t) hm.1
  have h1 := le_fdiv (by omega : 0 < 2 * t) hm.2
  unfold grimmerCheck at h
  simp only [List.any_eq_false, List.mem_range] at h
  refine h (ys.sum - cdiv (2 * m * (n * k) - n * k) (2 * t)).toNat (by omega) ?_
  have e : cdiv (2 * m * (n * k) - n * k) (2 * t) +
      ((ys.sum - cdiv (2 * m * (n * k) - n * k) (2 * t)).toNat : Int) = ys.sum := by omega
  rw [e]; exact hf

/-- Mean alone against the scale limits. -/
theorem mean_range_refute {m t n : Int} {lo hi : Option Int} (ht : 0 < t)
    (h : (match lo with | some a => decide (2 * m * n + n < 2 * t * (n * a)) | none => false) = true ∨
         (match hi with | some b => decide (2 * t * (n * b) < 2 * m * n - n) | none => false) = true) :
    ¬ ∃ ys : List Int, (ys.length : Int) = n ∧ InRange lo hi ys ∧ Rounds m t ys.sum n := by
  rintro ⟨ys, hlen, hr, hm⟩
  have h2t : (0 : Int) ≤ 2 * t := by omega
  rcases h with h | h
  · cases lo with
    | none => simp at h
    | some a =>
      have hs := sum_lower a ys (hr.1 a rfl); rw [hlen] at hs
      have := Int.mul_le_mul_of_nonneg_left hs h2t
      have := hm.2; simp at h; omega
  · cases hi with
    | none => simp at h
    | some b =>
      have hs := sum_upper b ys (hr.2 b rfl); rw [hlen] at hs
      have := Int.mul_le_mul_of_nonneg_left hs h2t
      have := hm.1; simp at h; omega

end Sic
