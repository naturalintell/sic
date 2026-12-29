/-!
# Number facts used by counterexample certificates
-/
namespace Sic

/-- Two or more, and no divisors besides one and itself. -/
def Prime (n : Nat) : Prop := 2 ≤ n ∧ ∀ d, d ∣ n → d = 1 ∨ d = n

/-- A proper factorisation refutes primality. Fast for numbers of any size. -/
theorem not_prime_mul {a b : Nat} (ha : 1 < a) (hb : 1 < b) : ¬ Prime (a * b) := by
  rintro ⟨_, h⟩
  rcases h a (Nat.dvd_mul_right a b) with h1 | h1
  · omega
  · have : a * 1 < a * b := Nat.mul_lt_mul_of_pos_left hb (by omega)
    omega

/-- Trial division over every candidate. -/
def isPrime (n : Nat) : Bool :=
  decide (2 ≤ n) && (List.range n).all fun d => decide (d < 2) || decide (n % d ≠ 0)

theorem isPrime_iff (n : Nat) : isPrime n = true ↔ Prime n := by
  unfold isPrime Prime
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, List.mem_range, Bool.or_eq_true]
  constructor
  · rintro ⟨h2, h⟩
    refine ⟨h2, fun d hd => ?_⟩
    have hle : d ≤ n := Nat.le_of_dvd (by omega) hd
    have hpos : 0 < d := Nat.pos_of_dvd_of_pos hd (by omega)
    rcases Nat.lt_or_ge d n with hlt | hge
    · rcases h d hlt with h1 | h1
      · left; omega
      · exact absurd (Nat.mod_eq_zero_of_dvd hd) h1
    · right; omega
  · rintro ⟨h2, h⟩
    refine ⟨h2, fun d hd => ?_⟩
    rcases Nat.lt_or_ge d 2 with hlt | hge
    · left; exact hlt
    · right
      intro hm
      rcases h d (Nat.dvd_of_mod_eq_zero hm) with h1 | h1 <;> omega

instance (n : Nat) : Decidable (Prime n) := decidable_of_iff _ (isPrime_iff n)

end Sic
