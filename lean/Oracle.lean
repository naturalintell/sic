import Sic
/-!
Differential-testing oracle. Reads one query per line and prints the verdict of
the *proved* checker, so the Rust implementation can be compared against it.

  grim    m t c b
  grimmer m t r u n k ddof lo hi      (`-` for a missing limit)
-/
open Sic

def optInt (s : String) : Option Int := if s == "-" then none else s.toInt?

def answer (line : String) : String :=
  match (line.trimAscii.toString.splitOn " ").filter (· ≠ "") with
  | ["grim", m, t, c, b] =>
    toString (grimCheck m.toInt! t.toInt! c.toInt! b.toInt!)
  | ["grimmer", m, t, r, u, n, k, d, lo, hi] =>
    toString (grimmerCheck m.toInt! t.toInt! r.toInt! u.toInt! n.toInt! k.toInt! d.toInt!
      (optInt lo) (optInt hi))
  | _ => "bad query"

partial def loop (h : IO.FS.Stream) (out : IO.FS.Stream) : IO Unit := do
  let l ← h.getLine
  if l.isEmpty then return
  out.putStrLn (answer l)
  loop h out

def main : IO Unit := do
  loop (← IO.getStdin) (← IO.getStdout)
