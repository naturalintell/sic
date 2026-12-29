import Lean
/-!
Audits a compiled submission against an optional target statement.

  lean --run Audit.lean <olean dir> <submission module> [<target module>]

Prints one JSON object per line. Reads compiled `.olean` files only, never the source, so
notation, macros and error messages in the submission cannot influence what it sees.
-/
open Lean Meta Elab

def say (kind : String) (fields : List (String × Json)) : IO Unit :=
  IO.println (Json.mkObj (("kind", .str kind) :: fields)).compress

/-- With `exts := false` no initializer of the submission runs, so nothing it contains can act here. -/
def load (mod : Name) (exts := false) : IO Environment :=
  importModules #[{ module := mod }] {} (trustLevel := 0) (loadExts := exts)

/-- Constants a module itself declares. -/
def own (env : Environment) (mod : Name) : Array ConstantInfo :=
  match env.getModuleIdx? mod with
  | none => #[]
  | some i => env.header.moduleData[i.toNat]!.constants

def run {α} (env : Environment) (x : MetaM α) : IO α := do
  let ctx : Core.Context := { fileName := "<audit>", fileMap := default, maxHeartbeats := 40000000 }
  let (r, _) ← (x.run' {}).toIO ctx { env }
  return r

/-- Kernel-checks every constant of the module again, on top of its imports. -/
def recheck (env : Environment) (mod : Name) : IO (Option String) := do
  let some i := env.getModuleIdx? mod | return some "module not found"
  let base ← importModules env.header.moduleData[i.toNat]!.imports {} (trustLevel := 0)
  let mut m : Std.HashMap Name ConstantInfo := {}
  for c in own env mod do
    unless c.isUnsafe || c.isPartial do m := m.insert c.name c
  try
    discard <| base.toKernelEnv.replay m
    return none
  catch e => return some (toString e)

def usesSorry (c : ConstantInfo) : Bool :=
  (c.value? (allowOpaque := true)).any (·.getUsedConstants.contains ``sorryAx)

/-- Everything the target declares that a statement mentions, directly or through definitions. -/
partial def close (env : Environment) (mine : NameSet) (e : Expr) (seen : NameSet) : NameSet :=
  e.getUsedConstants.foldl (init := seen) fun s n =>
    if s.contains n || !mine.contains n then s else
      match env.find? n with
      | none => s
      | some c =>
        let s := close env mine c.type (s.insert n)
        match c with
        | .defnInfo d => close env mine d.value s
        | .inductInfo d => d.ctors.foldl (init := s) fun s k =>
            match env.find? k with | some kc => close env mine kc.type (s.insert k) | none => s
        | _ => s

def sameConst (a b : ConstantInfo) : Option String := Id.run do
  if a.levelParams != b.levelParams then return some "universe parameters differ"
  if a.type != b.type then return some "type differs"
  match a, b with
  | .defnInfo x, .defnInfo y => if x.value != y.value then return some "definition differs"
  | .inductInfo x, .inductInfo y => if x.ctors != y.ctors then return some "constructors differ"
  | .thmInfo _, .thmInfo _ | .ctorInfo _, .ctorInfo _ | .recInfo _, .recInfo _ | .opaqueInfo _, .opaqueInfo _
  | .quotInfo _, .quotInfo _ | .axiomInfo _, .axiomInfo _ => pure ()
  | _, _ => return some "kind of declaration differs"
  return none

/-- Does this construct a proof of the goal that the kernel accepts from standard axioms only? -/
def refutes (levels : List Name) (goal : Expr) (proof : Term.TermElabM Expr) : MetaM Bool :=
  tryCatchRuntimeEx
    (withoutModifyingState do
      let e ← Term.TermElabM.run' (ctx := { errToSorry := false }) proof
      if e.hasSorry || e.hasMVar then return false
      addDecl (.thmDecl { name := `sic.refutation, levelParams := levels, type := goal, value := e })
      let ax ← collectAxioms `sic.refutation
      return ax.all [``propext, ``Classical.choice, ``Quot.sound].contains)
    (fun _ => pure false)

/-- Takes apart conjunctions, existentials and the submission's own structures among the hypotheses. -/
partial def takeApart (mine : NameSet) (g : MVarId) (fuel : Nat) : MetaM (List MVarId) := g.withContext do
  if fuel == 0 then return [g]
  for d in ← getLCtx do
    if d.isImplementationDetail || !(← isProp d.type) then continue
    let t ← whnfCore (← deltaExpand (← instantiateMVars d.type) mine.contains)
    let some n := t.getAppFn.constName? | continue
    if n == ``And || n == ``Exists || (mine.contains n && isStructure (← getEnv) n) then
      let g ← g.replaceLocalDeclDefEq d.fvarId t
      let parts ← g.cases d.fvarId
      return (← parts.toList.mapM fun p => takeApart mine p.mvarId (fuel - 1)).flatten
  return [g]

/-- Adds instances of "for all" hypotheses, at 0, 1, 2 and at the terms that occur in the hypotheses. -/
def addInstances (mine : NameSet) (g : MVarId) : MetaM MVarId := g.withContext do
  let mut terms : Array Expr := #[mkNatLit 0, mkNatLit 1, mkNatLit 2, mkIntLit 0, mkIntLit 1]
  let mut facts : Array (Expr × Expr) := #[]
  for d in ← getLCtx do
    if d.isImplementationDetail then continue
    if ← isProp d.type then
      let t ← whnfCore (← deltaExpand (← instantiateMVars d.type) mine.contains)
      facts := facts.push (d.toExpr, t)
      let found ← IO.mkRef #[]
      t.forEach fun e => unless e.hasLooseBVars do if e.isApp then found.modify (· ++ e.getAppArgs)
      for e in ← found.get do
        if terms.size < 40 && !terms.contains e then terms := terms.push e
    else terms := terms.push d.toExpr
  let mut new : Array (Expr × Expr) := #[]
  for _ in [0, 1] do
    let mut next : Array (Expr × Expr) := #[]
    for (h, t) in facts do
      let .forallE _ dom body _ := t | continue
      if ← isProp dom then
        for (p, q) in facts do
          if ← withNewMCtxDepth (isDefEq q dom) then next := next.push (mkApp h p, body.instantiate1 p)
      else
        for e in terms do
          if next.size > 60 then break
          if ← (try withNewMCtxDepth (isDefEq (← inferType e) dom) catch _ => pure false) then
            next := next.push (mkApp h e, ← whnfCore (body.instantiate1 e))
    new := new ++ next
    facts := facts ++ next
  let mut g := g
  for (h, t) in new do
    if let .forallE _ dom _ _ := t then
      unless ← isProp dom do continue
    let (_, g') ← (← g.assert `inst t.headBeta h).intro1
    g := g'
  return g

/-- Can the hypotheses alone prove `False`? A limited search: finding nothing proves nothing. -/
def contradictory (mine : NameSet) (c : ConstantInfo) : MetaM (Option String × Bool) := do
  let goal? ← forallTelescope c.type fun xs concl => do
    if concl.isConstOf ``False || concl.isAppOf ``Not then return none
    let hyps ← xs.filterM fun x => do isProp (← inferType x)
    if hyps.isEmpty then return none
    return some (← mkForallFVars xs (mkConst ``False))
  -- proved in an empty context, so the proof cannot capture anything
  let some goal := goal? | return (none, false)
  -- see through definitions the submission makes itself
  let opened ← deltaExpand goal (mine.contains ·)
  let tactics := [("contradiction", ← `(tacticSeq| intros; contradiction)),
    ("omega", ← `(tacticSeq| intros; omega)), ("simp_all", ← `(tacticSeq| intros; simp_all; done))]
  for g in if opened == goal then [goal] else [goal, opened] do
    for (name, tac) in tactics do
      let proof : Term.TermElabM Expr := do
        let e ← Term.elabTermEnsuringType (← `(by $tac:tacticSeq)) g
        Term.synthesizeSyntheticMVarsNoPostponing
        instantiateMVars e
      if ← refutes c.levelParams g proof then return (some name, true)
  for (name, tac) in tactics do
    let proof : Term.TermElabM Expr := do
      let m ← mkFreshExprSyntheticOpaqueMVar goal
      let (_, g) ← m.mvarId!.intros
      for g in ← takeApart mine g 30 do
        let g ← addInstances mine g
        unless (← Tactic.run g (Tactic.evalTactic tac)).isEmpty do throwError "open"
      instantiateMVars m
    if ← refutes c.levelParams goal proof then return (some s!"{name}, after trying values in the `for all` hypotheses", true)
  return (none, true)

def isTrivial (c : ConstantInfo) : MetaM Bool :=
  forallTelescope c.type fun _ concl => do
    if concl.isConstOf ``True then return true
    match concl.eq? with
    | some (_, a, b) => return a == b
    | none => return false

unsafe def main (args : List String) : IO UInt32 := do
  let dir :: sub :: rest := args | throw <| IO.userError "usage: Audit <olean dir> <submission> [<target>]"
  initSearchPath (← findSysroot)
  let extra := ((← IO.getEnv "LEAN_PATH").getD "").splitOn ":" |>.filter (· ≠ "") |>.map System.FilePath.mk
  searchPathRef.modify fun p => (dir : System.FilePath) :: extra ++ p
  let subM := sub.toName
  let env ← load subM
  let mine := own env subM
  if let some e ← recheck env subM then say "kernel_rejects" [("error", .str e)]
  let mut goals : Array Name := #[]
  if let tgt :: _ := rest then
    let tEnv ← load tgt.toName
    let tc := own tEnv tgt.toName
    let names : NameSet := tc.foldl (fun s c => s.insert c.name) {}
    let thms := tc.filter fun c => c matches .thmInfo _ && !c.name.isInternalDetail
    let mut must : NameSet := {}
    for t in thms do
      goals := goals.push t.name
      must := close tEnv names t.type (must.insert t.name)
    for n in must do
      let some a := tEnv.find? n | continue
      match env.find? n with
      | none => say "missing" [("name", .str n.toString), ("theorem", toJson (a matches .thmInfo _))]
      | some b =>
        -- a definition left open with `sorry` in the target is there to be filled in
        let a' := if usesSorry a && !(a matches .thmInfo _) then b else a
        if let some why := sameConst a' b then
          say "changed" [("name", .str n.toString), ("why", .str why), ("theorem", toJson (a matches .thmInfo _)),
            ("target", .str (← run tEnv do return toString (← ppExpr a.type))),
            ("submission", .str (← run env do return toString (← ppExpr b.type)))]
  else
    let made (n : Name) := n.isInternalDetail || (n.toString.splitOn ".match_").length > 1 ||
      n matches .str _ "eq_def" || n matches .str _ "congr_simp" || n matches .str _ "sizeOf_spec" || n matches .str _ "injEq" || n matches .str _ "inj"
    goals := (mine.filter fun c => c matches .thmInfo _ && !made c.name).map (·.name)
  for c in mine do
    if c matches .axiomInfo _ then say "axiom_declared" [("name", .str c.name.toString), ("type", .str (← run env do return toString (← ppExpr c.type)))]
  for g in goals do
    let some c := env.find? g | continue
    let ax ← run env (collectAxioms g)
    let triv ← run env (isTrivial c)
    say "theorem" [("name", .str g.toString), ("axioms", toJson (ax.map (·.toString))),
      ("statement", .str (← run env do return toString (← ppExpr c.type))),
      ("trivial", toJson triv)]
  say "audited" []
  (← IO.getStdout).flush
  -- Second phase: `omega` and `simp` need extension states, and loading those runs initializers.
  -- Everything that decides whether the proof is genuine has been printed above.
  enableInitializersExecution
  let env ← load subM (exts := true)
  let names : NameSet := mine.foldl (fun s c => s.insert c.name) {}
  for g in goals do
    let some c := env.find? g | continue
    match ← run env (contradictory names c) with
    | (some t, _) => say "vacuous" [("name", .str g.toString), ("refuted_by", .str t), ("statement", .str (← run env do return toString (← ppExpr c.type)))]
    | (none, true) => say "unrefuted" [("name", .str g.toString)]
    | _ => pure ()
  say "searched" []
  return 0
