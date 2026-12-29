/-- A prime has no divisor above 1 except itself. -/
def IsPrime (n : Nat) : Prop := 1 < n ∧ ∀ d, d ∣ n → 1 < d → d = n

/-- Goldbach's conjecture: every even number above 2 is the sum of two primes. -/
theorem goldbach : ∀ n, 2 < n → n % 2 = 0 → ∃ p q, IsPrime p ∧ IsPrime q ∧ p + q = n := by
  sorry
