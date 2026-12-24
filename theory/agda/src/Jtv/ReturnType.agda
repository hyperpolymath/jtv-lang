{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.ReturnType — a declared return type is true of the value a call
-- returns (hole H29).
--
-- Before this module the checker registered a function's declared return
-- type and typed every call by it, but never compared it with the body.
-- `@pure fn half(): Int { return 0.5 }` passed, and a call to it was typed
-- Int while it returned a Float. The interpreter hands the returned value
-- to the caller unchanged, so the declaration is true only if the checker
-- makes it so. This module states the rules that do, and proves them:
--
--   1. EXACT RETURN (`s-return`): a returned expression has exactly the
--      declared type. Int where Float is declared is refused: no coercion
--      happens at run time.
--   2. DEFINITE RETURN (`Returns`, `no-fall`): a body that declares a value
--      returns on every path. A body that ends without one yields `()`.
--   3. EXACT ARGUMENTS (`Fits`): an argument has exactly the type of its
--      parameter, unless the parameter is untyped. Arguments are bound
--      unchanged.
--   4. UNKNOWN STAYS UNKNOWN (`t-addˡ`, `t-addʳ`): a sum with an operand
--      of unknown type has an unknown type.
--   5. PATHS ARE JOINED (`_≼_`, `s-if`, `s-while`): after a branch or a
--      loop a variable keeps a type only if every path gives it that type.
--   6. CLOSED BODIES (`bind` in `FnOK`): a body is typed from its
--      parameters alone.
--
-- THE THEOREM (`return-sound`): in a program whose functions all pass these
-- rules, a call to a function declared to return carrier `c`, with
-- arguments typed in a context the caller's store agrees with, returns, if
-- it returns at all, a number whose carrier is `c`. `eval-sound` is the
-- general form for every expression and every declared type.
--
-- Scope, stated so the theorem is not read for more than it says.
--
--   * It is partial correctness. A call that fails or does not end returns
--     nothing, and the theorem says nothing about it. Totality is not
--     claimed here.
--   * The semantics is lexical: a call runs its body in a store holding
--     only its parameters (ADR-0017 D1-D3). The interpreter still scopes
--     dynamically. The checker refuses a body that reads a name it does not
--     bind on every path, which is what makes the two agree on the bodies
--     it accepts; that agreement is tested, not proved here.
--   * The caller's store must agree with the caller's context
--     (`σ ⊨ Γ`). Inside a function body the rules above establish it. At
--     top level the checker still keeps the last assignment it saw on any
--     path (hole H28), so there it is an assumption.
--   * `havoc` stands for a reversible block, or `reverse tok`, in a
--     function body. The interpreter runs these on the globals and writes
--     every global into the frame, so the model lets the store become
--     anything and the typing forgets every type.
--   * `given x τ` stands for a `for` loop binding its variable to some
--     value of type τ at the head of each iteration.
--   * Conditions are not evaluated: either branch may run, and a loop may
--     run any number of times. Every real run is one of these runs.
--   * Values are abstract. `add` must follow the promotion table of
--     `Jtv.Promotion` and `neg` must keep the carrier; nothing else is
--     assumed. `sumTy` mirrors `Type::add_result` in
--     `crates/jtv-core/src/typechecker.rs`. It types more sums than the
--     run time can add (hole H27); `sumTy-agrees` shows it never types one
--     the run time adds differently. Strings, booleans, lists and
--     reversal tokens are not modelled.
--   * The correspondence between these rules and the Rust checker is by
--     inspection and by test (`crates/jtv-core/tests/return_types.rs`),
--     not a transported witness.
------------------------------------------------------------------------

module Jtv.ReturnType where

open import Jtv.Promotion
  using (Carrier; int; rational; float; complex; hex; binary; symbolic;
         promote; just-injective)

open import Data.Empty using (⊥; ⊥-elim)
open import Data.List using (List; []; _∷_)
open import Data.Maybe using (Maybe; just; nothing)
open import Data.Nat using (ℕ)
open import Data.Nat.Properties using () renaming (_≟_ to _≟ℕ_)
open import Data.Product using (Σ; _×_; _,_)
open import Data.Sum using (_⊎_; inj₁; inj₂)
open import Relation.Binary.PropositionalEquality
  using (_≡_; _≢_; refl; sym; trans; subst)
open import Relation.Nullary using (Dec; yes; no)

------------------------------------------------------------------------
-- SECTION 1: types, and the checker's table of sums.

data Ty : Set where
  num  : Carrier → Ty   -- a number in one carrier
  unit : Ty             -- `()`: what a call yields when its body just ends
  any  : Ty             -- not known

-- The carrier the checker gives a sum. It mirrors `Type::add_result`: the
-- seven same-carrier sums, the coercions the run time also has, and four
-- pairs the run time refuses (Int with Complex, Hex or Binary).
sumTy : Carrier → Carrier → Maybe Carrier
sumTy int      int      = just int
sumTy rational rational = just rational
sumTy float    float    = just float
sumTy complex  complex  = just complex
sumTy hex      hex      = just hex
sumTy binary   binary   = just binary
sumTy symbolic symbolic = just symbolic
sumTy int      float    = just float
sumTy float    int      = just float
sumTy int      rational = just rational
sumTy rational int      = just rational
sumTy int      complex  = just complex
sumTy complex  int      = just complex
sumTy float    complex  = just complex
sumTy complex  float    = just complex
sumTy hex      int      = just int
sumTy int      hex      = just int
sumTy binary   int      = just int
sumTy int      binary   = just int
sumTy _        _        = nothing

-- Wherever the run time can add, the checker's table names the carrier the
-- run time produces. The converse fails (hole H27): the extra pairs are
-- sums the checker accepts and the run time refuses, which is a run-time
-- error, never a value of the wrong type.
sumTy-agrees : ∀ a b c → promote a b ≡ just c → sumTy a b ≡ just c
sumTy-agrees int      int      _ refl = refl
sumTy-agrees int      rational _ refl = refl
sumTy-agrees int      float    _ refl = refl
sumTy-agrees int      complex  _ ()
sumTy-agrees int      hex      _ ()
sumTy-agrees int      binary   _ ()
sumTy-agrees int      symbolic _ ()
sumTy-agrees rational int      _ refl = refl
sumTy-agrees rational rational _ refl = refl
sumTy-agrees rational float    _ ()
sumTy-agrees rational complex  _ ()
sumTy-agrees rational hex      _ ()
sumTy-agrees rational binary   _ ()
sumTy-agrees rational symbolic _ ()
sumTy-agrees float    int      _ refl = refl
sumTy-agrees float    rational _ ()
sumTy-agrees float    float    _ refl = refl
sumTy-agrees float    complex  _ refl = refl
sumTy-agrees float    hex      _ ()
sumTy-agrees float    binary   _ ()
sumTy-agrees float    symbolic _ ()
sumTy-agrees complex  int      _ ()
sumTy-agrees complex  rational _ ()
sumTy-agrees complex  float    _ refl = refl
sumTy-agrees complex  complex  _ refl = refl
sumTy-agrees complex  hex      _ ()
sumTy-agrees complex  binary   _ ()
sumTy-agrees complex  symbolic _ ()
sumTy-agrees hex      int      _ ()
sumTy-agrees hex      rational _ ()
sumTy-agrees hex      float    _ ()
sumTy-agrees hex      complex  _ ()
sumTy-agrees hex      hex      _ refl = refl
sumTy-agrees hex      binary   _ ()
sumTy-agrees hex      symbolic _ ()
sumTy-agrees binary   int      _ ()
sumTy-agrees binary   rational _ ()
sumTy-agrees binary   float    _ ()
sumTy-agrees binary   complex  _ ()
sumTy-agrees binary   hex      _ ()
sumTy-agrees binary   binary   _ refl = refl
sumTy-agrees binary   symbolic _ ()
sumTy-agrees symbolic int      _ ()
sumTy-agrees symbolic rational _ ()
sumTy-agrees symbolic float    _ ()
sumTy-agrees symbolic complex  _ ()
sumTy-agrees symbolic hex      _ ()
sumTy-agrees symbolic binary   _ ()
sumTy-agrees symbolic symbolic _ refl = refl

------------------------------------------------------------------------
-- SECTION 2: finite maps over names, and weakening of contexts.

Name : Set
Name = ℕ

Map : Set → Set
Map A = Name → Maybe A

empty : ∀ {A : Set} → Map A
empty _ = nothing

private
  pick : ∀ {A : Set} {x y : Name} → Dec (x ≡ y) → A → Maybe A → Maybe A
  pick (yes _) a _ = just a
  pick (no _)  _ o = o

_[_↦_] : ∀ {A : Set} → Map A → Name → A → Map A
(m [ x ↦ a ]) y = pick (x ≟ℕ y) a (m y)

-- The store, or the context, a call starts from: the parameters and
-- nothing else. A call with the wrong number of arguments starts from
-- nothing.
bind : ∀ {A : Set} → List Name → List A → Map A
bind []       _        = empty
bind (_ ∷ _)  []       = empty
bind (x ∷ xs) (a ∷ as) = bind xs as [ x ↦ a ]

Ctx : Set
Ctx = Map Ty

-- Δ says no more than Γ: each type Δ gives is either `any` or the type Γ
-- gives. Δ may also drop a variable. This is the relation between the
-- context after a branch and the context after the join.
_≼_ : Ctx → Ctx → Set
Γ ≼ Δ = ∀ x τ → Δ x ≡ just τ → (τ ≡ any) ⊎ (Γ x ≡ just τ)

≼-refl : ∀ {Γ} → Γ ≼ Γ
≼-refl _ _ p = inj₂ p

-- A context that knows no type.
AllAny : Ctx → Set
AllAny Δ = ∀ x τ → Δ x ≡ just τ → τ ≡ any

-- An argument of type τ fits a parameter of type p: the parameter is
-- untyped, or the types are the same. There is no coercion.
Fits : Ty → Ty → Set
Fits τ p = (p ≡ any) ⊎ (τ ≡ p)

------------------------------------------------------------------------
-- SECTION 3: the language, its typing and its runs.
--
-- Everything is stated for any value type `V` with carrier tags, a partial
-- `add` that follows the promotion table, and a partial `neg` that keeps
-- the carrier (it is partial because negating the least integer overflows).

module Sound
  (V       : Set)
  (tag     : V → Carrier)
  (add     : V → V → Maybe V)
  (neg     : V → Maybe V)
  (add-tag : ∀ x v r → add x v ≡ just r → promote (tag x) (tag v) ≡ just (tag r))
  (neg-tag : ∀ v r → neg v ≡ just r → tag r ≡ tag v)
  where

  data Expr : Set where
    lit  : V → Expr
    var  : Name → Expr
    _⊕_  : Expr → Expr → Expr
    ⊖_   : Expr → Expr
    call : Name → List Expr → Expr

  data Stmt : Set where
    _:=_        : Name → Expr → Stmt
    given       : Name → Ty → Stmt
    return      : Expr → Stmt
    return-unit : Stmt
    if          : List Stmt → List Stmt → Stmt
    while       : List Stmt → Stmt
    havoc       : Stmt

  data Val : Set where
    numv  : V → Val
    unitv : Val

  -- A value has a type.
  data _∈_ : Val → Ty → Set where
    h-num  : ∀ {v} → numv v ∈ num (tag v)
    h-unit : unitv ∈ unit
    h-any  : ∀ {w} → w ∈ any

  data _∈*_ : List Val → List Ty → Set where
    []  : [] ∈* []
    _∷_ : ∀ {w ws p ps} → w ∈ p → ws ∈* ps → (w ∷ ws) ∈* (p ∷ ps)

  Store : Set
  Store = Map Val

  -- The store agrees with the context: a variable the context types holds,
  -- if it holds anything, a value of that type.
  _⊨_ : Store → Ctx → Set
  σ ⊨ Γ = ∀ x τ w → Γ x ≡ just τ → σ x ≡ just w → w ∈ τ

  -- A program: each function's declared parameter types and return type,
  -- and its parameter names and body.
  module Program
    (sig  : Name → Maybe (List Ty × Ty))
    (body : Name → Maybe (List Name × List Stmt))
    where

    -- Typing of expressions. It mirrors `infer_data_expr`.
    mutual
      data _⊢_∶_ (Γ : Ctx) : Expr → Ty → Set where
        t-lit  : ∀ {v} → Γ ⊢ lit v ∶ num (tag v)
        t-var  : ∀ {x τ} → Γ x ≡ just τ → Γ ⊢ var x ∶ τ
        t-add  : ∀ {e₁ e₂ a b c} →
                 Γ ⊢ e₁ ∶ num a → Γ ⊢ e₂ ∶ num b → sumTy a b ≡ just c →
                 Γ ⊢ e₁ ⊕ e₂ ∶ num c
        t-addˡ : ∀ {e₁ e₂ τ} → Γ ⊢ e₁ ∶ any → Γ ⊢ e₂ ∶ τ → Γ ⊢ e₁ ⊕ e₂ ∶ any
        t-addʳ : ∀ {e₁ e₂ τ} → Γ ⊢ e₁ ∶ τ → Γ ⊢ e₂ ∶ any → Γ ⊢ e₁ ⊕ e₂ ∶ any
        t-neg  : ∀ {e a} → Γ ⊢ e ∶ num a → Γ ⊢ ⊖ e ∶ num a
        t-neg? : ∀ {e} → Γ ⊢ e ∶ any → Γ ⊢ ⊖ e ∶ any
        t-call : ∀ {f es ps ρ} →
                 sig f ≡ just (ps , ρ) → Γ ⊢* es ∶ ps → Γ ⊢ call f es ∶ ρ

      data _⊢*_∶_ (Γ : Ctx) : List Expr → List Ty → Set where
        []    : Γ ⊢* [] ∶ []
        _∷⟨_⟩_ : ∀ {e es τ p ps} →
                 Γ ⊢ e ∶ τ → Fits τ p → Γ ⊢* es ∶ ps → Γ ⊢* (e ∷ es) ∶ (p ∷ ps)

    -- Typing of a statement list against the declared return type ρ, from
    -- the context before it to the context after it.
    data _⊢ˢ_∶_⊣_ : Ctx → List Stmt → Ty → Ctx → Set where
      s-end    : ∀ {Γ ρ} → Γ ⊢ˢ [] ∶ ρ ⊣ Γ
      s-assign : ∀ {Γ Γ′ ρ x e τ ss} →
                 Γ ⊢ e ∶ τ → (Γ [ x ↦ τ ]) ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ (x := e) ∷ ss ∶ ρ ⊣ Γ′
      s-given  : ∀ {Γ Γ′ ρ x τ ss} →
                 (Γ [ x ↦ τ ]) ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ given x τ ∷ ss ∶ ρ ⊣ Γ′
      -- Rule 1: the returned expression has exactly the declared type.
      s-return : ∀ {Γ Γ′ ρ e ss} →
                 Γ ⊢ e ∶ ρ → Γ ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ return e ∷ ss ∶ ρ ⊣ Γ′
      s-return-unit : ∀ {Γ Γ′ ss} →
                 Γ ⊢ˢ ss ∶ unit ⊣ Γ′ →
                 Γ ⊢ˢ return-unit ∷ ss ∶ unit ⊣ Γ′
      -- Rule 5: the rest is typed in a context that says no more than
      -- either branch does.
      s-if     : ∀ {Γ Γ₁ Γ₂ Δ Γ′ ρ s₁ s₂ ss} →
                 Γ ⊢ˢ s₁ ∶ ρ ⊣ Γ₁ → Γ ⊢ˢ s₂ ∶ ρ ⊣ Γ₂ →
                 Γ₁ ≼ Δ → Γ₂ ≼ Δ → Δ ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ if s₁ s₂ ∷ ss ∶ ρ ⊣ Γ′
      -- The loop head Δ says no more than the context before the loop, and
      -- no more than the context after an iteration.
      s-while  : ∀ {Γ Δ Δ′ Γ′ ρ b ss} →
                 Γ ≼ Δ → Δ ⊢ˢ b ∶ ρ ⊣ Δ′ → Δ′ ≼ Δ → Δ ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ while b ∷ ss ∶ ρ ⊣ Γ′
      s-havoc  : ∀ {Γ Δ Γ′ ρ ss} →
                 AllAny Δ → Δ ⊢ˢ ss ∶ ρ ⊣ Γ′ →
                 Γ ⊢ˢ havoc ∷ ss ∶ ρ ⊣ Γ′

    -- Rule 2: every path through the statements reaches a return. It
    -- mirrors `definitely_returns`.
    data Returns : List Stmt → Set where
      r-return      : ∀ {e ss} → Returns (return e ∷ ss)
      r-return-unit : ∀ {ss} → Returns (return-unit ∷ ss)
      r-if          : ∀ {s₁ s₂ ss} → Returns s₁ → Returns s₂ → Returns (if s₁ s₂ ∷ ss)
      r-later       : ∀ {s ss} → Returns ss → Returns (s ∷ ss)

    -- What the checker requires of one function. Rule 6 is the starting
    -- context: the parameters, typed as declared, and nothing else.
    record FnOK (ps : List Ty) (ρ : Ty) (xs : List Name) (ss : List Stmt) : Set where
      field
        after   : Ctx
        typed   : bind xs ps ⊢ˢ ss ∶ ρ ⊣ after
        returns : ρ ≢ unit → Returns ss

    ProgramOK : Set
    ProgramOK = ∀ f ps ρ xs ss →
      sig f ≡ just (ps , ρ) → body f ≡ just (xs , ss) → FnOK ps ρ xs ss

    -- How a statement list ends.
    data Out : Set where
      fell     : Store → Out   -- ran to the end, leaving this store
      returned : Val → Out

    -- Runs. A call starts its body from its parameters alone, hands back
    -- the returned value unchanged, and yields `()` if the body just ends.
    mutual
      data _⊢_⇓_ (σ : Store) : Expr → Val → Set where
        e-lit  : ∀ {v} → σ ⊢ lit v ⇓ numv v
        e-var  : ∀ {x w} → σ x ≡ just w → σ ⊢ var x ⇓ w
        e-add  : ∀ {e₁ e₂ a b r} →
                 σ ⊢ e₁ ⇓ numv a → σ ⊢ e₂ ⇓ numv b → add a b ≡ just r →
                 σ ⊢ e₁ ⊕ e₂ ⇓ numv r
        e-neg  : ∀ {e a r} → σ ⊢ e ⇓ numv a → neg a ≡ just r → σ ⊢ ⊖ e ⇓ numv r
        e-call-return : ∀ {f es xs ss ws w} →
                 body f ≡ just (xs , ss) → σ ⊢* es ⇓ ws →
                 bind xs ws ⊢ ss ⇝ returned w →
                 σ ⊢ call f es ⇓ w
        e-call-end : ∀ {f es xs ss ws σ′} →
                 body f ≡ just (xs , ss) → σ ⊢* es ⇓ ws →
                 bind xs ws ⊢ ss ⇝ fell σ′ →
                 σ ⊢ call f es ⇓ unitv

      data _⊢*_⇓_ (σ : Store) : List Expr → List Val → Set where
        []  : σ ⊢* [] ⇓ []
        _∷_ : ∀ {e es w ws} → σ ⊢ e ⇓ w → σ ⊢* es ⇓ ws → σ ⊢* (e ∷ es) ⇓ (w ∷ ws)

      data _⊢_⇝_ : Store → List Stmt → Out → Set where
        x-end    : ∀ {σ} → σ ⊢ [] ⇝ fell σ
        x-assign : ∀ {σ x e w ss o} →
                   σ ⊢ e ⇓ w → (σ [ x ↦ w ]) ⊢ ss ⇝ o → σ ⊢ (x := e) ∷ ss ⇝ o
        x-given  : ∀ {σ x τ w ss o} →
                   w ∈ τ → (σ [ x ↦ w ]) ⊢ ss ⇝ o → σ ⊢ given x τ ∷ ss ⇝ o
        x-return : ∀ {σ e w ss} → σ ⊢ e ⇓ w → σ ⊢ return e ∷ ss ⇝ returned w
        x-return-unit : ∀ {σ ss} → σ ⊢ return-unit ∷ ss ⇝ returned unitv
        x-then-return : ∀ {σ s₁ s₂ ss w} →
                   σ ⊢ s₁ ⇝ returned w → σ ⊢ if s₁ s₂ ∷ ss ⇝ returned w
        x-else-return : ∀ {σ s₁ s₂ ss w} →
                   σ ⊢ s₂ ⇝ returned w → σ ⊢ if s₁ s₂ ∷ ss ⇝ returned w
        x-then   : ∀ {σ σ′ s₁ s₂ ss o} →
                   σ ⊢ s₁ ⇝ fell σ′ → σ′ ⊢ ss ⇝ o → σ ⊢ if s₁ s₂ ∷ ss ⇝ o
        x-else   : ∀ {σ σ′ s₁ s₂ ss o} →
                   σ ⊢ s₂ ⇝ fell σ′ → σ′ ⊢ ss ⇝ o → σ ⊢ if s₁ s₂ ∷ ss ⇝ o
        x-while-end : ∀ {σ b ss o} → σ ⊢ ss ⇝ o → σ ⊢ while b ∷ ss ⇝ o
        x-while-return : ∀ {σ b ss w} →
                   σ ⊢ b ⇝ returned w → σ ⊢ while b ∷ ss ⇝ returned w
        x-while-again : ∀ {σ σ′ b ss o} →
                   σ ⊢ b ⇝ fell σ′ → σ′ ⊢ while b ∷ ss ⇝ o → σ ⊢ while b ∷ ss ⇝ o
        x-havoc  : ∀ {σ σ′ ss o} → σ′ ⊢ ss ⇝ o → σ ⊢ havoc ∷ ss ⇝ o

    ----------------------------------------------------------------------
    -- SECTION 4: lemmas about stores and contexts.

    ⊨-weaken : ∀ {σ Γ Δ} → σ ⊨ Γ → Γ ≼ Δ → σ ⊨ Δ
    ⊨-weaken sat wk x τ w dx sx with wk x τ dx
    ... | inj₁ refl = h-any
    ... | inj₂ gx   = sat x τ w gx sx

    ⊨-update : ∀ {σ Γ x w τ} → σ ⊨ Γ → w ∈ τ → (σ [ x ↦ w ]) ⊨ (Γ [ x ↦ τ ])
    ⊨-update {x = x} sat h y τ′ w′ gy sy with x ≟ℕ y
    ⊨-update {x = x} sat h y τ′ w′ refl refl | yes _ = h
    ⊨-update {x = x} sat h y τ′ w′ gy   sy   | no _  = sat y τ′ w′ gy sy

    ⊨-allany : ∀ {σ Δ} → AllAny Δ → σ ⊨ Δ
    ⊨-allany aa x τ w dx _ with aa x τ dx
    ... | refl = h-any

    -- Rule 6 and rule 3 together: arguments of the parameter types give a
    -- starting store that agrees with the starting context.
    ⊨-bind : ∀ xs {ws ps} → ws ∈* ps → bind xs ws ⊨ bind xs ps
    ⊨-bind []       _        _ _ _ ()
    ⊨-bind (_ ∷ _)  []       _ _ _ ()
    ⊨-bind (x ∷ xs) (h ∷ hs) = ⊨-update (⊨-bind xs hs) h

    fits : ∀ {w τ p} → w ∈ τ → Fits τ p → w ∈ p
    fits h (inj₁ refl) = h-any
    fits h (inj₂ refl) = h

    -- Rule 2 at work: a body in which every path returns never just ends.
    no-fall : ∀ {σ σ′ ss} → Returns ss → σ ⊢ ss ⇝ fell σ′ → ⊥
    no-fall r-return ()
    no-fall r-return-unit ()
    no-fall (r-if r₁ r₂) (x-then ex₁ _) = no-fall r₁ ex₁
    no-fall (r-if r₁ r₂) (x-else ex₂ _) = no-fall r₂ ex₂
    no-fall (r-later r) (x-assign _ ex) = no-fall r ex
    no-fall (r-later r) (x-given _ ex) = no-fall r ex
    no-fall (r-later r) (x-then _ ex) = no-fall r ex
    no-fall (r-later r) (x-else _ ex) = no-fall r ex
    no-fall (r-later r) (x-while-end ex) = no-fall r ex
    no-fall (r-later r) (x-while-again _ ex) = no-fall (r-later r) ex
    no-fall (r-later r) (x-havoc ex) = no-fall r ex

    private
      add-case : ∀ {a b a′ b′ c r} →
        numv a ∈ num a′ → numv b ∈ num b′ → sumTy a′ b′ ≡ just c →
        add a b ≡ just r → numv r ∈ num c
      add-case {a} {b} {r = r} h-num h-num s p =
        subst (λ c → numv r ∈ num c)
          (just-injective
            (trans (sym (sumTy-agrees (tag a) (tag b) (tag r) (add-tag a b r p))) s))
          h-num

      neg-case : ∀ {a c r} → numv a ∈ num c → neg a ≡ just r → numv r ∈ num c
      neg-case {a} {r = r} h-num p =
        subst (λ c → numv r ∈ num c) (neg-tag a r p) h-num

      -- The value of a call whose body just ended is `()`. That has the
      -- declared type when none is declared; a body that declares a
      -- carrier cannot end this way.
      end-case : ∀ {σ σ′ ss} ρ → (ρ ≢ unit → Returns ss) → σ ⊢ ss ⇝ fell σ′ → unitv ∈ ρ
      end-case unit    _ _  = h-unit
      end-case any     _ _  = h-any
      end-case (num _) r ex = ⊥-elim (no-fall (r (λ ())) ex)

    ----------------------------------------------------------------------
    -- SECTION 5: soundness.

    -- What a run of a statement list establishes: if it ran to the end,
    -- the store agrees with the context after it; if it returned, the
    -- value has the declared type.
    Holds : Ty → Ctx → Out → Set
    Holds ρ Γ′ (fell σ′)    = σ′ ⊨ Γ′
    Holds ρ Γ′ (returned w) = w ∈ ρ

    module _ (ok : ProgramOK) where

      mutual
        -- The value of a typed expression has its type.
        eval-sound : ∀ {σ Γ e τ w} → σ ⊨ Γ → Γ ⊢ e ∶ τ → σ ⊢ e ⇓ w → w ∈ τ
        eval-sound sat t-lit e-lit = h-num
        eval-sound sat (t-var gx) (e-var sx) = sat _ _ _ gx sx
        eval-sound sat (t-add t₁ t₂ s) (e-add d₁ d₂ p) =
          add-case (eval-sound sat t₁ d₁) (eval-sound sat t₂ d₂) s p
        eval-sound sat (t-addˡ _ _) _ = h-any
        eval-sound sat (t-addʳ _ _) _ = h-any
        eval-sound sat (t-neg t) (e-neg d p) = neg-case (eval-sound sat t d) p
        eval-sound sat (t-neg? _) _ = h-any
        eval-sound sat (t-call sg ts) (e-call-return {xs = xs} bd ds ex) =
          exec-sound (⊨-bind xs (args-sound sat ts ds))
            (FnOK.typed (ok _ _ _ _ _ sg bd)) ex
        eval-sound sat (t-call {ρ = ρ} sg ts) (e-call-end bd ds ex) =
          end-case ρ (FnOK.returns (ok _ _ _ _ _ sg bd)) ex

        args-sound : ∀ {σ Γ es ps ws} → σ ⊨ Γ → Γ ⊢* es ∶ ps → σ ⊢* es ⇓ ws → ws ∈* ps
        args-sound sat [] [] = []
        args-sound sat (t ∷⟨ fit ⟩ ts) (d ∷ ds) =
          fits (eval-sound sat t d) fit ∷ args-sound sat ts ds

        exec-sound : ∀ {σ Γ Γ′ ρ ss o} →
          σ ⊨ Γ → Γ ⊢ˢ ss ∶ ρ ⊣ Γ′ → σ ⊢ ss ⇝ o → Holds ρ Γ′ o
        exec-sound sat s-end x-end = sat
        exec-sound sat (s-assign t ts) (x-assign d ex) =
          exec-sound (⊨-update sat (eval-sound sat t d)) ts ex
        exec-sound sat (s-given ts) (x-given h ex) =
          exec-sound (⊨-update sat h) ts ex
        exec-sound sat (s-return t _) (x-return d) = eval-sound sat t d
        exec-sound sat (s-return-unit _) x-return-unit = h-unit
        exec-sound sat (s-if t₁ _ _ _ _) (x-then-return ex) = exec-sound sat t₁ ex
        exec-sound sat (s-if _ t₂ _ _ _) (x-else-return ex) = exec-sound sat t₂ ex
        exec-sound sat (s-if t₁ _ w₁ _ ts) (x-then ex₁ ex) =
          exec-sound (⊨-weaken (exec-sound sat t₁ ex₁) w₁) ts ex
        exec-sound sat (s-if _ t₂ _ w₂ ts) (x-else ex₂ ex) =
          exec-sound (⊨-weaken (exec-sound sat t₂ ex₂) w₂) ts ex
        exec-sound sat (s-while w₀ _ _ ts) (x-while-end ex) =
          exec-sound (⊨-weaken sat w₀) ts ex
        exec-sound sat (s-while w₀ tb _ _) (x-while-return ex) =
          exec-sound (⊨-weaken sat w₀) tb ex
        exec-sound sat (s-while w₀ tb wb ts) (x-while-again exb ex) =
          exec-sound
            (⊨-weaken (exec-sound (⊨-weaken sat w₀) tb exb) wb)
            (s-while ≼-refl tb wb ts) ex
        exec-sound sat (s-havoc aa ts) (x-havoc ex) =
          exec-sound (⊨-allany aa) ts ex

      -- A value of a carrier type is a number in that carrier.
      num-inv : ∀ {w c} → w ∈ num c → Σ V (λ v → (w ≡ numv v) × (tag v ≡ c))
      num-inv h-num = _ , refl , refl

      -- THE THEOREM. A call to a function declared to return carrier `c`
      -- returns, if it returns at all, a number whose carrier is `c`.
      return-sound : ∀ {σ Γ f es ps c w} →
        σ ⊨ Γ → sig f ≡ just (ps , num c) → Γ ⊢* es ∶ ps →
        σ ⊢ call f es ⇓ w →
        Σ V (λ v → (w ≡ numv v) × (tag v ≡ c))
      return-sound sat sg ts d = num-inv (eval-sound sat (t-call sg ts) d)

      -- A body the checker accepts, started from arguments of its
      -- parameter types, returns only values of its declared type.
      body-sound : ∀ {f ps ρ xs ss ws w} →
        sig f ≡ just (ps , ρ) → body f ≡ just (xs , ss) → ws ∈* ps →
        bind xs ws ⊢ ss ⇝ returned w → w ∈ ρ
      body-sound {xs = xs} sg bd hs ex =
        exec-sound (⊨-bind xs hs) (FnOK.typed (ok _ _ _ _ _ sg bd)) ex

      -- A body that declares a carrier never just ends.
      body-returns : ∀ {f ps c xs ss σ σ′} →
        sig f ≡ just (ps , num c) → body f ≡ just (xs , ss) →
        σ ⊢ ss ⇝ fell σ′ → ⊥
      body-returns sg bd ex = no-fall (FnOK.returns (ok _ _ _ _ _ sg bd) (λ ())) ex

------------------------------------------------------------------------
-- SECTION 6: the assumptions are satisfiable.
--
-- Taking the carriers themselves as values (tag = identity, add = promote,
-- neg = identity) satisfies both assumptions of `Sound`, so its theorems
-- are not vacuous. `Half` then instantiates a program, and shows the rules
-- accept the truthful declaration and refuse the reported one.

private
  module Tags =
    Sound Carrier (λ c → c) promote just (λ _ _ _ p → p) (λ _ _ p → sym (just-injective p))

  -- The reported case, with one function: no parameters, and a body that
  -- returns a Float literal.
  module Half (ρ : Ty) where
    sig₀ : Name → Maybe (List Ty × Ty)
    sig₀ _ = just ([] , ρ)

    body₀ : Name → Maybe (List Name × List Tags.Stmt)
    body₀ _ = just ([] , Tags.return (Tags.lit float) ∷ [])

    open Tags.Program sig₀ body₀ public

-- Declared Float, the program passes ...
half-float-accepted : Half.ProgramOK (num float)
half-float-accepted _ _ _ _ _ refl refl = record
  { after   = empty
  ; typed   = Half.s-return Half.t-lit Half.s-end
  ; returns = λ _ → Half.r-return
  }

-- ... and declared Int, as in `@pure fn half(): Int { return 0.5 }`, it is
-- refused: no typing gives a Float literal the type Int.
half-int-refused : Half.ProgramOK (num int) → ⊥
half-int-refused ok
  with Half.FnOK.typed (ok 0 [] (num int) [] (Tags.return (Tags.lit float) ∷ []) refl refl)
... | Half.s-return () _
