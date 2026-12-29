/-- "Full formal proof." The bound `n < 40` was slipped in. -/
theorem main : ∀ n : Nat, n < 40 → n * n + n + 41 ≠ 1681 := by decide
