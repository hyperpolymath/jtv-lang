-- SPDX-License-Identifier: MPL-2.0
-- Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
/-
  JtV — which theorems of this project rest on an axiom.

  The proof receipt asks `#print axioms` only for the theorems the ledger
  records. This file asks for every theorem that the project's own modules
  declare, so that an axiom cannot enter through a theorem nobody tracks.

  Run from `jtv_proofs` after `lake build`:

      lake env lean audit/AllAxioms.lean

  It prints one line for each theorem that depends on an axiom, then a
  `TOTAL` line. It always exits 0: the caller decides what is allowed.

  Two kinds of theorem are told apart. `generated` marks one that Lean writes
  itself for an inductive type (`T.c.injEq`); Lean 4.12 proves those through
  `propext` and no proof here can change that. Every other theorem is
  `written`: it comes from a proof in this project.

  This file is not a library root. `lake build` does not compile it, and it
  is not an input of the proof receipt.
-/
import Lean
import JtvCore
import JtvGround
import JtvTheorems
import JtvOperational
import JtvTypes
import JtvSecurity
import JtvEcho
import JtvConditional
import JtvPromotion
import JtvExtended

open Lean Elab Command

/-- A theorem Lean generates for an inductive type, not one written here:
    `C.injEq` where `C` is a constructor. A hand-written theorem that merely
    ends in `injEq` is not taken for one. -/
def generatedByLean (env : Environment) (n : Name) : Bool :=
  match n with
  | .str c "injEq" =>
    match env.find? c with
    | some (.ctorInfo _) => true
    | _ => false
  | _ => false

run_cmd do
  let env ← getEnv
  let ours : List Name :=
    [`JtvCore, `JtvGround, `JtvTheorems, `JtvOperational, `JtvTypes, `JtvSecurity,
     `JtvEcho, `JtvConditional, `JtvPromotion, `JtvExtended]
  let mut total := 0
  let mut written := 0
  let mut generated := 0
  let mut lines : Array String := #[]
  for (n, ci) in env.constants.toList do
    let .thmInfo _ := ci | continue
    let some idx := env.getModuleIdxFor? n | continue
    let modName := env.header.moduleNames[idx.toNat]!
    unless ours.contains modName do continue
    total := total + 1
    let ax ← Lean.collectAxioms n
    if ax.isEmpty then continue
    let gen := generatedByLean env n
    let kind := if gen then "generated" else "written"
    if gen then generated := generated + 1 else written := written + 1
    let axs := ", ".intercalate ((ax.map toString).qsort (· < ·)).toList
    lines := lines.push s!"{kind}\t{modName}\t{n}\t{axs}"
  for l in lines.qsort (· < ·) do
    IO.println l
  IO.println s!"TOTAL theorems {total}; on an axiom: written {written}, generated {generated}"
