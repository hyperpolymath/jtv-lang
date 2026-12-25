import Lake
open Lake DSL

package JtvProofs where
  -- Lean 4 package for JtV formal semantics proofs
  leanOptions := #[
    ⟨`pp.unicode.fun, true⟩,
    ⟨`autoImplicit, false⟩
  ]

@[default_target]
lean_lib JtvCore where
  -- Core definitions: semantic domains, evaluation functions
  roots := #[`JtvCore]

lean_lib JtvGround where
  -- Arithmetic and state-update base proved with no axioms, so that the
  -- theorems built on it inherit none (Lean 4.12 core lemmas carry propext)
  roots := #[`JtvGround]

lean_lib JtvTheorems where
  -- Theorems: totality, determinism, security, algebraic properties
  roots := #[`JtvTheorems]

lean_lib JtvOperational where
  -- Operational semantics: small-step and big-step
  roots := #[`JtvOperational]

lean_lib JtvTypes where
  -- Type system: typing rules, purity, type soundness
  roots := #[`JtvTypes]

lean_lib JtvSecurity where
  -- Security properties: injection impossibility, sandboxing
  roots := #[`JtvSecurity]

lean_lib JtvEcho where
  -- Echo Types: structured-loss lattice + fibre correspondence
  -- (aligns with the echo-types Agda library / EchoTypes.jl)
  roots := #[`JtvEcho]

lean_lib JtvConditional where
  -- The reversible `if`: the tokenless strategy is not an identity, and the
  -- recorded-branch repair is (Lean counterpart of theory/agda Jtv.Conditional)
  roots := #[`JtvConditional]

lean_lib JtvPromotion where
  -- Promotion-aware reversal grading: the grade bounds the promoted carrier,
  -- and arithmetic inversion cannot undo a promotion (Lean counterpart of
  -- theory/agda Jtv.Promotion)
  roots := #[`JtvPromotion]

lean_lib JtvExtended where
  -- Extended metatheory: algebraic cancellation/distribution, expression
  -- size/complexity, semantic-equivalence congruences, optimization
  -- correctness, decidability, reversibility composition, and the Data
  -- sandboxing bundle. Imports every other library (the apex module).
  roots := #[`JtvExtended]

-- Build all proofs
@[default_target]
lean_lib JtvAll where
  roots := #[`JtvCore, `JtvGround, `JtvTheorems, `JtvOperational, `JtvTypes, `JtvSecurity, `JtvEcho, `JtvConditional, `JtvPromotion, `JtvExtended]
