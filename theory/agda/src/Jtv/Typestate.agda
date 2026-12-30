{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.Typestate — reversal tokens with a type (ADR-0020), as an instance of
-- the residue-cell discipline of echo-types.
--
-- `reversible { b } -> k` runs `b` and keeps a log of it under the name
-- `k`; `reverse k` undoes the log and uses the token up; `abandon k`
-- discards it. ADR-0020 gives a token a type, `Tok[x: A => B, ...]`, or a
-- choice of such records. This module states those rules and proves the
-- two obligations the ADR lists:
--
--   * NO MISSING TOKEN (`no-missing-token`). No run of a typed program
--     reaches `reverse k` or `abandon k` with the token absent or used.
--   * TYPE RESTORATION (`reverse-restores`). When a typed `reverse k` has
--     run, there is a record in the type of k such that every variable of
--     the record has the type it had before the block, no other variable
--     has changed, and no variable has been unset.
--
-- `sound` carries both through a whole program: a typed program, run from a
-- state its contexts describe, ends in a state its final contexts describe,
-- and does not end at a missing token.
--
-- What is imported, and what it carries. The token store is the store of
-- `EchoResidueTypestate.Discipline`: a token is a residue cell that holds
-- a log, or is spent. Binding, reversing and abandoning a token are its
-- `arm` and `take`, evaluated by its semantics, and a missing token is its
-- `fault`. `Tok[r₁ | r₂]` is its `live P`, where `P ℓ` says that undoing
-- the log ℓ does what one of the records says. Its `sound`, `no-fault`,
-- `take-progress` and `⊩-≼` then give every fact about tokens used here.
-- The instance is made at each use of a token and not for a whole program,
-- because upstream arms a cell with a fixed input, and the log of a block
-- depends on the run.
-- The step map of the instance is the identity on logs: the loss a token
-- guards against is that of the block, and the log is its residue. The
-- cell adds only that the residue is used once. echo-types is imported at
-- the commit in `imports.pin`; its cone is checked, not assumed.
--
-- What is proved here and not upstream: the types of variables, the block
-- and its log, and that undoing the log restores those types. A step is
-- undone as `crates/jtv-core/src/reversible.rs` does it: by the inverse
-- operation on the CURRENT value, or by putting a saved value back. The
-- inverse is allowed only where the step kept the carrier, which is what
-- `needs_snapshot` ensures. (It takes a snapshot in more cases; the model
-- allows a snapshot in every case, so it covers those.)
--
-- Scope, stated so the theorems are not read for more than they say.
--
--   * Types only. Nothing says that a reversal restores the old VALUE. It
--     need not: a target may be given another value of the same type
--     between the block and the reversal.
--   * Partial correctness. A step that fails for another reason (a sum the
--     run time refuses, an overflow, an unset variable) has no run here.
--     `token-ready` says only that the token itself is there. A variable
--     that is not set satisfies any type, as in `Jtv.ReturnType`.
--   * The values are those of `Jtv.ReturnType`: numbers and `()`.
--   * Top level only (ADR-0020 D6): no token is a parameter, an argument
--     or a result. Expressions may call the functions of `Jtv.ReturnType`.
--   * Token names and variable names are separate here and share one name
--     space in JtV. Copying or moving a token to another name, and giving
--     a token's name to a value, are not modelled.
--   * `reversible { b }` without a token, and the tokenless `reverse { b }`,
--     are not modelled.
--   * Conditions are not evaluated: either branch may run, and a loop may
--     run any number of times. Every real run is one of these runs.
--   * An `if` inside a block may only assign, as in the interpreter, and
--     its record is flattened into the block's log. Undoing the flat log
--     is undoing the nested one, since only the branch that ran is in it.
--   * The rules are declarative: `c-sub` may forget type information at
--     any point. They admit everything the decided rules admit
--     (`if-choice` for D4, `while-equal` for D5) and also the meet rule
--     for loops, which the owner did not choose. They are no algorithm.
--   * The Rust checker follows these rules (`typechecker.rs`). No proof
--     relates the two: agreement is tested (`tests/typestate_tokens.rs`).
------------------------------------------------------------------------

module Jtv.Typestate where

open import EchoResidueTypestate using (module Discipline)
open import EchoResidueCell using (holding; takeForReverse)

open import Jtv.Promotion using (Carrier; int; float; promote; just-injective)
open import Jtv.ReturnType
  using (Ty; num; any; Name; Map; Ctx; empty; _[_↦_]; _≼_; ≼-refl; sumTy;
         sumTy-agrees; module Sound)

open import Data.Empty using (⊥; ⊥-elim)
open import Data.List using (List; []; _∷_; _++_; map)
open import Data.List.Membership.Propositional using (_∈_)
open import Data.List.Membership.Propositional.Properties
  using (∈-++⁺ˡ; ∈-++⁺ʳ; ∈-++⁻)
open import Data.List.Properties using (map-++)
open import Data.List.Relation.Unary.Any using (here; there)
open import Data.Maybe using (Maybe; just; nothing)
open import Data.Nat using (zero; suc)
open import Data.Nat.Properties using () renaming (_≟_ to _≟ℕ_)
open import Data.Product using (Σ; _×_; _,_; proj₁; proj₂)
open import Data.Sum using (_⊎_; inj₁; inj₂)
open import Data.Unit using (⊤; tt)
open import Function using (id)
open import Level using (Lift; lower; 0ℓ)
open import Relation.Binary.PropositionalEquality
  using (_≡_; _≢_; refl; sym; trans; cong; subst; subst₂)
open import Relation.Nullary using (¬_; yes; no)

------------------------------------------------------------------------
-- SECTION 1: records and token types.

-- `x: A => B`: the type of x before the block and after it.
Entry : Set
Entry = Name × (Ty × Ty)

Rec : Set
Rec = List Entry

names : Rec → List Name
names = map proj₁

-- The type of a token name: not live, or `Tok[r₁ | r₂ | ...]`.
data TokTy : Set where
  dead : TokTy
  tok  : List Rec → TokTy

-- `t ⊑ t′`: t′ promises no more than t. A token may be dropped, and a
-- choice may gain records.
data _⊑_ : TokTy → TokTy → Set where
  ⊑-dead : ∀ {t} → t ⊑ dead
  ⊑-tok  : ∀ {rs ss} → (∀ {r} → r ∈ rs → r ∈ ss) → tok rs ⊑ tok ss

⊑-refl : ∀ {t} → t ⊑ t
⊑-refl {dead}  = ⊑-dead
⊑-refl {tok _} = ⊑-tok id

-- D4: where two paths meet, a token is live only if both leave it live,
-- and then its type is the choice of both.
_⊓_ : TokTy → TokTy → TokTy
dead   ⊓ _      = dead
tok _  ⊓ dead   = dead
tok rs ⊓ tok ss = tok (rs ++ ss)

⊓-left : ∀ t u → t ⊑ (t ⊓ u)
⊓-left dead     _        = ⊑-dead
⊓-left (tok _)  dead     = ⊑-dead
⊓-left (tok rs) (tok ss) = ⊑-tok ∈-++⁺ˡ

⊓-right : ∀ t u → u ⊑ (t ⊓ u)
⊓-right dead     _        = ⊑-dead
⊓-right (tok _)  dead     = ⊑-dead
⊓-right (tok rs) (tok ss) = ⊑-tok (∈-++⁺ʳ rs)

-- The context after undoing a record: each of its variables has the type
-- it had before the block.
undone : Rec → Ctx → Ctx
undone []                Γ = Γ
undone ((x , A , _) ∷ r) Γ = undone r Γ [ x ↦ A ]

undone-case : ∀ r {Γ y τ} → undone r Γ y ≡ just τ →
  Σ Ty (λ B → (y , τ , B) ∈ r) ⊎ (¬ (y ∈ names r) × (Γ y ≡ just τ))
undone-case [] p = inj₂ ((λ ()) , p)
undone-case ((x , A , B) ∷ r) {y = y} p with x ≟ℕ y
undone-case ((x , A , B) ∷ r) refl | yes refl = inj₁ (B , here refl)
undone-case ((x , A , B) ∷ r) p    | no  x≢y with undone-case r p
... | inj₁ (B′ , m)  = inj₁ (B′ , there m)
... | inj₂ (y∉ , gy) =
  inj₂ ((λ { (here y≡x) → x≢y (sym y≡x) ; (there m) → y∉ m }) , gy)

------------------------------------------------------------------------
-- SECTION 2: blocks and their logs, over any value type that satisfies
-- the assumptions of `Jtv.ReturnType.Sound`.

module Reversal
  (V       : Set)
  (tag     : V → Carrier)
  (add     : V → V → Maybe V)
  (neg     : V → Maybe V)
  (add-tag : ∀ x v r → add x v ≡ just r → promote (tag x) (tag v) ≡ just (tag r))
  (neg-tag : ∀ v r → neg v ≡ just r → tag r ≡ tag v)
  (sig     : Name → Maybe (List Ty × Ty))
  (body    : Name → Maybe (List Name × List (Sound.Stmt V tag add neg add-tag neg-tag)))
  where

  open Sound V tag add neg add-tag neg-tag hiding (_∈_; _:=_)
  open Sound V tag add neg add-tag neg-tag using () renaming (_∈_ to _∈ᵛ_)
  open Program sig body

  Asgn : Set
  Asgn = Name × Expr

  -- A statement of a reversible block: `x += e`, `x -= e`, or an `if`
  -- whose two branches assign.
  data Step : Set where
    _+=_   : Name → Expr → Step
    _-=_   : Name → Expr → Step
    branch : List Asgn → List Asgn → Step

  -- The variables a block writes. All of them are recorded.
  targets : List Step → List Name
  targets []                 = []
  targets ((x += _) ∷ b)     = x ∷ targets b
  targets ((x -= _) ∷ b)     = x ∷ targets b
  targets (branch s₁ s₂ ∷ b) = map proj₁ s₁ ++ map proj₁ s₂ ++ targets b

  -- One recorded operation: an addition or a subtraction with its operand,
  -- or the value a variable had.
  data Op : Set where
    plus minus : Name → V → Op
    snap       : Name → Val → Op

  Log : Set
  Log = List Op

  data Undo₁ : Op → Store → Store → Set where
    u-plus  : ∀ {σ x a v v′ r} → σ x ≡ just (numv a) → neg v ≡ just v′ →
              add a v′ ≡ just r → Undo₁ (plus x v) σ (σ [ x ↦ numv r ])
    u-minus : ∀ {σ x a v r} → σ x ≡ just (numv a) →
              add a v ≡ just r → Undo₁ (minus x v) σ (σ [ x ↦ numv r ])
    u-snap  : ∀ {σ x w} → Undo₁ (snap x w) σ (σ [ x ↦ w ])

  -- A log is in the order of the steps, and is undone from its end.
  data Undo : Log → Store → Store → Set where
    []  : ∀ {σ} → Undo [] σ σ
    _∷_ : ∀ {o ℓ σ σ₁ σ₂} → Undo ℓ σ σ₁ → Undo₁ o σ₁ σ₂ → Undo (o ∷ ℓ) σ σ₂

  -- What a step from value a to value r may record: its own operation, if
  -- it kept the carrier, or the old value.
  data Logged (x : Name) (a r : V) (own : Op) : Op → Set where
    by-inverse  : tag a ≡ tag r → Logged x a r own own
    by-snapshot : Logged x a r own (snap x (numv a))

  data _⊢ᵃ_⇓_∣_ : Store → List Asgn → Store → Log → Set where
    []  : ∀ {σ} → σ ⊢ᵃ [] ⇓ σ ∣ []
    set : ∀ {σ σ′ x e old w s ℓ} → σ x ≡ just old → σ ⊢ e ⇓ w →
          (σ [ x ↦ w ]) ⊢ᵃ s ⇓ σ′ ∣ ℓ →
          σ ⊢ᵃ (x , e) ∷ s ⇓ σ′ ∣ (snap x old ∷ ℓ)

  data _⊢ᵇ_⇓_∣_ : Store → List Step → Store → Log → Set where
    []      : ∀ {σ} → σ ⊢ᵇ [] ⇓ σ ∣ []
    b-plus  : ∀ {σ σ′ x e a v r o b ℓ} →
              σ x ≡ just (numv a) → σ ⊢ e ⇓ numv v → add a v ≡ just r →
              Logged x a r (plus x v) o → (σ [ x ↦ numv r ]) ⊢ᵇ b ⇓ σ′ ∣ ℓ →
              σ ⊢ᵇ (x += e) ∷ b ⇓ σ′ ∣ (o ∷ ℓ)
    b-minus : ∀ {σ σ′ x e a v v′ r o b ℓ} →
              σ x ≡ just (numv a) → σ ⊢ e ⇓ numv v → neg v ≡ just v′ →
              add a v′ ≡ just r →
              Logged x a r (minus x v) o → (σ [ x ↦ numv r ]) ⊢ᵇ b ⇓ σ′ ∣ ℓ →
              σ ⊢ᵇ (x -= e) ∷ b ⇓ σ′ ∣ (o ∷ ℓ)
    b-then  : ∀ {σ σ₁ σ′ s₁ s₂ b ℓ₁ ℓ} →
              σ ⊢ᵃ s₁ ⇓ σ₁ ∣ ℓ₁ → σ₁ ⊢ᵇ b ⇓ σ′ ∣ ℓ →
              σ ⊢ᵇ branch s₁ s₂ ∷ b ⇓ σ′ ∣ (ℓ₁ ++ ℓ)
    b-else  : ∀ {σ σ₁ σ′ s₁ s₂ b ℓ₁ ℓ} →
              σ ⊢ᵃ s₂ ⇓ σ₁ ∣ ℓ₁ → σ₁ ⊢ᵇ b ⇓ σ′ ∣ ℓ →
              σ ⊢ᵇ branch s₁ s₂ ∷ b ⇓ σ′ ∣ (ℓ₁ ++ ℓ)

  -- D2, as the checker has it since jtv-lang#140: an assignment in a
  -- branch keeps the type of its variable.
  data _⊢ᵏ_ (Γ : Ctx) : List Asgn → Set where
    []   : Γ ⊢ᵏ []
    keep : ∀ {x e τ s} → Γ x ≡ just τ → Γ ⊢ e ∶ τ → Γ ⊢ᵏ s → Γ ⊢ᵏ ((x , e) ∷ s)

  -- D2: the types of a step's target and operand are known, and the target
  -- takes the carrier of the sum.
  data _⊢ᵇ_⊣_ : Ctx → List Step → Ctx → Set where
    []       : ∀ {Γ} → Γ ⊢ᵇ [] ⊣ Γ
    t-plus   : ∀ {Γ Γ′ x e a c d b} →
               Γ x ≡ just (num a) → Γ ⊢ e ∶ num c → sumTy a c ≡ just d →
               (Γ [ x ↦ num d ]) ⊢ᵇ b ⊣ Γ′ → Γ ⊢ᵇ (x += e) ∷ b ⊣ Γ′
    t-minus  : ∀ {Γ Γ′ x e a c d b} →
               Γ x ≡ just (num a) → Γ ⊢ e ∶ num c → sumTy a c ≡ just d →
               (Γ [ x ↦ num d ]) ⊢ᵇ b ⊣ Γ′ → Γ ⊢ᵇ (x -= e) ∷ b ⊣ Γ′
    t-branch : ∀ {Γ Γ′ s₁ s₂ b} →
               Γ ⊢ᵏ s₁ → Γ ⊢ᵏ s₂ → Γ ⊢ᵇ b ⊣ Γ′ → Γ ⊢ᵇ branch s₁ s₂ ∷ b ⊣ Γ′

  -- The record of a block: its targets, each with its type before and
  -- after.
  record Records (b : List Step) (Γ Γ′ : Ctx) (r : Rec) : Set where
    field
      covers : names r ≡ targets b
      types  : ∀ {x A B} → (x , A , B) ∈ r → (Γ x ≡ just A) × (Γ′ x ≡ just B)

  ----------------------------------------------------------------------
  -- SECTION 3: undoing the log of a typed block.

  -- The value of x, if it has one, has the type Γ gives x.
  TypedAt : Store → Ctx → Name → Set
  TypedAt σ Γ x = ∀ τ w → Γ x ≡ just τ → σ x ≡ just w → w ∈ᵛ τ

  -- What a log must do to fit a record: undone from a store in which the
  -- recorded variables have their types after the block, it gives them
  -- their types before it, and touches nothing else.
  Conforms : Rec → Log → Set
  Conforms r ℓ = ∀ σ σ′ → Undo ℓ σ σ′ →
    (∀ {x A B} → (x , A , B) ∈ r → ∀ w → σ x ≡ just w → w ∈ᵛ B) →
    (∀ {x A B} → (x , A , B) ∈ r → ∀ w → σ′ x ≡ just w → w ∈ᵛ A)
    × (∀ y → ¬ (y ∈ names r) → σ′ y ≡ σ y)

  update-hit : ∀ {A : Set} (m : Map A) x {a : A} → (m [ x ↦ a ]) x ≡ just a
  update-hit m x with x ≟ℕ x
  ... | yes _  = refl
  ... | no  x≢ = ⊥-elim (x≢ refl)

  update-miss : ∀ {A : Set} (m : Map A) {x y} {a : A} → x ≢ y → (m [ x ↦ a ]) y ≡ m y
  update-miss m {x} {y} x≢y with x ≟ℕ y
  ... | yes x≡y = ⊥-elim (x≢y x≡y)
  ... | no  _   = refl

  op-name : Op → Name
  op-name (plus x _)  = x
  op-name (minus x _) = x
  op-name (snap x _)  = x

  undo₁-miss : ∀ {o σ σ′ y} → Undo₁ o σ σ′ → op-name o ≢ y → σ′ y ≡ σ y
  undo₁-miss {σ = σ} (u-plus _ _ _) x≢y = update-miss σ x≢y
  undo₁-miss {σ = σ} (u-minus _ _)  x≢y = update-miss σ x≢y
  undo₁-miss {σ = σ} u-snap         x≢y = update-miss σ x≢y

  undo₁-hit : ∀ {o σ σ′} → Undo₁ o σ σ′ → Σ Val (λ w → σ′ (op-name o) ≡ just w)
  undo₁-hit {σ = σ} (u-plus {x = x} _ _ _) = _ , update-hit σ x
  undo₁-hit {σ = σ} (u-minus {x = x} _ _)  = _ , update-hit σ x
  undo₁-hit {σ = σ} (u-snap {x = x})       = _ , update-hit σ x

  undo-miss : ∀ {ℓ σ σ′ y} → Undo ℓ σ σ′ → ¬ (y ∈ map op-name ℓ) → σ′ y ≡ σ y
  undo-miss []       _  = refl
  undo-miss (u ∷ u₁) y∉ =
    trans (undo₁-miss u₁ (λ eq → y∉ (here (sym eq)))) (undo-miss u (λ m → y∉ (there m)))

  -- Undoing a log never unsets a variable.
  undo-set : ∀ {ℓ σ σ′ y w} → Undo ℓ σ σ′ → σ y ≡ just w →
             Σ Val (λ w′ → σ′ y ≡ just w′)
  undo-set [] sy = _ , sy
  undo-set {ℓ = o ∷ _} {y = y} (u ∷ u₁) sy with op-name o ≟ℕ y
  ... | yes refl = undo₁-hit u₁
  ... | no  x≢y with undo-set u sy
  ...   | w , eq = w , trans (undo₁-miss u₁ x≢y) eq

  undo-++ : ∀ ℓ₁ {ℓ₂ σ σ′} → Undo (ℓ₁ ++ ℓ₂) σ σ′ →
            Σ Store (λ σ₁ → Undo ℓ₂ σ σ₁ × Undo ℓ₁ σ₁ σ′)
  undo-++ []       u        = _ , u , []
  undo-++ (_ ∷ ℓ₁) (u ∷ u₁) with undo-++ ℓ₁ u
  ... | σ₁ , v , v₁ = σ₁ , v , (v₁ ∷ u₁)

  num-tag : ∀ {v c} → numv v ∈ᵛ num c → tag v ≡ c
  num-tag h-num = refl

  tag-num : ∀ {v c} → tag v ≡ c → numv v ∈ᵛ num c
  tag-num refl = h-num

  -- Undoing one step restores the type of its target, given that the
  -- target has the type the step left it with.
  --
  -- By the inverse: the step kept the carrier, so adding the operand (or
  -- its negation, which has the same carrier) again keeps it. By a
  -- snapshot: the saved value had the old type.
  undo-plus-types : ∀ {σ σ′ x a v r o c d} →
    Logged x a r (plus x v) o → tag a ≡ c → tag r ≡ d →
    promote (tag a) (tag v) ≡ just (tag r) →
    Undo₁ o σ σ′ → (∀ w → σ x ≡ just w → w ∈ᵛ num d) →
    ∀ w → σ′ x ≡ just w → w ∈ᵛ num c
  undo-plus-types {σ = σ} {x = x} {a = a} {v} {r}
    (by-inverse same) refl refl pr (u-plus {a = a′} {v′ = v′} {r = r′} sx nv ad) after w eq
    with trans (sym (update-hit σ x)) eq
  ... | refl = tag-num (just-injective (trans (sym (add-tag a′ v′ r′ ad)) kept))
    where
      kept : promote (tag a′) (tag v′) ≡ just (tag a)
      kept rewrite num-tag (after (numv a′) sx) | neg-tag v v′ nv | sym same = pr
  undo-plus-types {σ = σ} {x = x} by-snapshot refl _ _ u-snap _ w eq
    with trans (sym (update-hit σ x)) eq
  ... | refl = h-num

  undo-minus-types : ∀ {σ σ′ x a v v′ r o c d} →
    Logged x a r (minus x v) o → tag a ≡ c → tag r ≡ d → tag v′ ≡ tag v →
    promote (tag a) (tag v′) ≡ just (tag r) →
    Undo₁ o σ σ′ → (∀ w → σ x ≡ just w → w ∈ᵛ num d) →
    ∀ w → σ′ x ≡ just w → w ∈ᵛ num c
  undo-minus-types {σ = σ} {x = x} {a = a} {v} {v′}
    (by-inverse same) refl refl nt pr (u-minus {a = a′} {r = r′} sx ad) after w eq
    with trans (sym (update-hit σ x)) eq
  ... | refl = tag-num (just-injective (trans (sym (add-tag a′ v r′ ad)) kept))
    where
      kept : promote (tag a′) (tag v) ≡ just (tag a)
      kept rewrite num-tag (after (numv a′) sx) | sym nt | sym same = pr
  undo-minus-types {σ = σ} {x = x} by-snapshot refl _ _ _ u-snap _ w eq
    with trans (sym (update-hit σ x)) eq
  ... | refl = h-num

  -- The variables of a log are among those the block writes.
  asgn-names : ∀ {σ s σ′ ℓ} → σ ⊢ᵃ s ⇓ σ′ ∣ ℓ → map op-name ℓ ≡ map proj₁ s
  asgn-names []           = refl
  asgn-names (set _ _ rs) = cong (_ ∷_) (asgn-names rs)

  logged-name : ∀ {x a r own o} → op-name own ≡ x → Logged x a r own o → op-name o ≡ x
  logged-name eq (by-inverse _) = eq
  logged-name _  by-snapshot    = refl

  block-names : ∀ {σ b σ′ ℓ y} → σ ⊢ᵇ b ⇓ σ′ ∣ ℓ → y ∈ map op-name ℓ → y ∈ targets b
  block-names (b-plus _ _ _ lg rs) (here eq) = here (trans eq (logged-name refl lg))
  block-names (b-plus _ _ _ _  rs) (there m) = there (block-names rs m)
  block-names (b-minus _ _ _ _ lg rs) (here eq) = here (trans eq (logged-name refl lg))
  block-names (b-minus _ _ _ _ _  rs) (there m) = there (block-names rs m)
  block-names {y = y} (b-then {s₁ = s₁} {ℓ₁ = ℓ₁} {ℓ = ℓ} as rs) m
    with ∈-++⁻ (map op-name ℓ₁) (subst (y ∈_) (map-++ op-name ℓ₁ ℓ) m)
  ... | inj₁ m₁ = ∈-++⁺ˡ (subst (y ∈_) (asgn-names as) m₁)
  ... | inj₂ m₂ = ∈-++⁺ʳ (map proj₁ s₁) (∈-++⁺ʳ _ (block-names rs m₂))
  block-names {y = y} (b-else {s₁ = s₁} {ℓ₁ = ℓ₁} {ℓ = ℓ} as rs) m
    with ∈-++⁻ (map op-name ℓ₁) (subst (y ∈_) (map-++ op-name ℓ₁ ℓ) m)
  ... | inj₁ m₁ = ∈-++⁺ʳ (map proj₁ s₁) (∈-++⁺ˡ (subst (y ∈_) (asgn-names as) m₁))
  ... | inj₂ m₂ = ∈-++⁺ʳ (map proj₁ s₁) (∈-++⁺ʳ _ (block-names rs m₂))

  typed-set : ∀ (σ : Store) (Γ : Ctx) x y {w} → (∀ τ → Γ x ≡ just τ → w ∈ᵛ τ) →
              TypedAt σ Γ y → TypedAt (σ [ x ↦ w ]) Γ y
  typed-set σ Γ x y hw at τ w′ gy sy with x ≟ℕ y
  typed-set σ Γ x y hw at τ w′ gy refl | yes refl = hw τ gy
  typed-set σ Γ x y hw at τ w′ gy sy   | no  _    = at τ w′ gy sy

  -- What undoing a log does to the types: a variable that has its type
  -- after the block (Γ′) gets its type before it (Γ).
  Restores : Ctx → Ctx → Log → Set
  Restores Γ Γ′ ℓ = ∀ {ρ ρ′} → Undo ℓ ρ ρ′ → ∀ y → TypedAt ρ Γ′ y → TypedAt ρ′ Γ y

  restores-++ : ∀ {Γ Γ₁ Γ′} ℓ₁ {ℓ₂} → Restores Γ Γ₁ ℓ₁ → Restores Γ₁ Γ′ ℓ₂ →
                Restores Γ Γ′ (ℓ₁ ++ ℓ₂)
  restores-++ ℓ₁ r₁ r₂ u y at with undo-++ ℓ₁ u
  ... | _ , u₂ , u₁ = r₁ u₁ y (r₂ u₂ y at)

  -- One more step in front of a log.
  restores-∷ : ∀ {Γ Γ′ x o c d ℓ} → Γ x ≡ just (num c) → op-name o ≡ x →
    (∀ {ρ ρ′} → Undo₁ o ρ ρ′ → (∀ w → ρ x ≡ just w → w ∈ᵛ num d) →
      ∀ w → ρ′ x ≡ just w → w ∈ᵛ num c) →
    Restores (Γ [ x ↦ num d ]) Γ′ ℓ → Restores Γ Γ′ (o ∷ ℓ)
  restores-∷ {Γ} {x = x} gx nm one rest (u ∷ u₁) y at with x ≟ℕ y | rest u y at
  ... | yes refl | at₁ = λ τ w gy sy →
    subst (w ∈ᵛ_) (just-injective (trans (sym gx) gy))
      (one u₁ (λ w′ sx → at₁ _ w′ refl sx) w sy)
  ... | no x≢y | at₁ = λ τ w gy sy →
    at₁ τ w gy
      (trans (sym (undo₁-miss u₁ (λ eq → x≢y (trans (sym nm) eq)))) sy)

  sum-tag : ∀ {a v r ca cv d} → tag a ≡ ca → tag v ≡ cv → sumTy ca cv ≡ just d →
            add a v ≡ just r → tag r ≡ d
  sum-tag {a} {v} {r} refl refl s p =
    just-injective (trans (sym (sumTy-agrees (tag a) (tag v) (tag r) (add-tag a v r p))) s)

  module _ (ok : ProgramOK) where

    -- Assignments in a branch keep every type, and so does undoing them.
    asgn-sound : ∀ {σ Γ s σ′ ℓ} → σ ⊨ Γ → Γ ⊢ᵏ s → σ ⊢ᵃ s ⇓ σ′ ∣ ℓ →
                 (σ′ ⊨ Γ) × Restores Γ Γ ℓ
    asgn-sound sat [] [] = sat , λ { [] y at → at }
    asgn-sound {σ} {Γ} sat (keep gx te ts) (set {x = x} sx de ds)
      with asgn-sound (λ y → typed-set σ Γ x y (λ τ gy → subst (_ ∈ᵛ_)
             (just-injective (trans (sym gx) gy)) (eval-sound ok sat te de)) (sat y)) ts ds
    ... | sat′ , back = sat′ , λ { (_∷_ {σ₁ = ρ₁} u u-snap) y at →
            typed-set ρ₁ Γ x y (λ τ gy → sat x τ _ gy sx) (back u y at) }

    -- A typed block ends in a store its final context describes, and
    -- undoing its log restores the types it started from.
    block-sound : ∀ {σ Γ b Γ′ σ′ ℓ} → σ ⊨ Γ → Γ ⊢ᵇ b ⊣ Γ′ → σ ⊢ᵇ b ⇓ σ′ ∣ ℓ →
                  (σ′ ⊨ Γ′) × Restores Γ Γ′ ℓ
    block-sound sat [] [] = sat , λ { [] y at → at }
    block-sound sat (t-plus {x = x} gx te s tb) (b-plus {a = a} {v = v} {r = r} sx de ad lg db)
      with num-tag (sat x _ _ gx sx) | num-tag (eval-sound ok sat te de)
    ... | ta | tv with sum-tag ta tv s ad
    ...   | tr with block-sound (⊨-update sat (tag-num tr)) tb db
    ...     | sat′ , back = sat′ ,
      restores-∷ gx (logged-name refl lg) (undo-plus-types lg ta tr (add-tag a v r ad)) back
    block-sound sat (t-minus {x = x} gx te s tb)
      (b-minus {a = a} {v = v} {v′ = v′} {r = r} sx de ng ad lg db)
      with num-tag (sat x _ _ gx sx) | num-tag (eval-sound ok sat te de)
    ... | ta | tv with sum-tag ta (trans (neg-tag v v′ ng) tv) s ad
    ...   | tr with block-sound (⊨-update sat (tag-num tr)) tb db
    ...     | sat′ , back = sat′ ,
      restores-∷ gx (logged-name refl lg)
        (undo-minus-types lg ta tr (neg-tag v v′ ng) (add-tag a v′ r ad)) back
    block-sound sat (t-branch t₁ t₂ tb) (b-then {ℓ₁ = ℓ₁} as db) with asgn-sound sat t₁ as
    ... | sat₁ , back₁ with block-sound sat₁ tb db
    ...   | sat′ , back = sat′ , restores-++ ℓ₁ back₁ back
    block-sound sat (t-branch t₁ t₂ tb) (b-else {ℓ₁ = ℓ₁} as db) with asgn-sound sat t₂ as
    ... | sat₁ , back₁ with block-sound sat₁ tb db
    ...   | sat′ , back = sat′ , restores-++ ℓ₁ back₁ back

    -- The log of a typed block fits the block's record.
    block-conforms : ∀ {σ Γ b Γ′ σ′ ℓ r} → σ ⊨ Γ → Γ ⊢ᵇ b ⊣ Γ′ →
                     σ ⊢ᵇ b ⇓ σ′ ∣ ℓ → Records b Γ Γ′ r → Conforms r ℓ
    block-conforms sat tb db rc _ _ u after =
      (λ {x} m w sx → proj₂ (block-sound sat tb db) u x
         (λ τ w′ g′x sx′ → subst (w′ ∈ᵛ_)
            (just-injective (trans (sym (proj₂ (Records.types rc m))) g′x)) (after m w′ sx′))
         _ w (proj₁ (Records.types rc m)) sx)
      , λ y y∉ → undo-miss u
          (λ m → y∉ (subst (y ∈_) (sym (Records.covers rc)) (block-names db m)))

  -- Every typed block has a record, so the rule for binding a token below
  -- never fails for want of one.
  Known : Ctx → Name → Set
  Known Γ y = Σ Ty (λ τ → Γ y ≡ just τ)

  known-back : ∀ Γ x {a d y} → Γ x ≡ just a → Known (Γ [ x ↦ d ]) y → Known Γ y
  known-back Γ x {y = y} gx kn with x ≟ℕ y
  ... | yes refl = _ , gx
  ... | no  _    = kn

  known-on : ∀ Γ x {d y} → Known Γ y → Known (Γ [ x ↦ d ]) y
  known-on Γ x {y = y} kn with x ≟ℕ y
  ... | yes _ = _ , refl
  ... | no  _ = kn

  known-after : ∀ {Γ b Γ′ y} → Γ ⊢ᵇ b ⊣ Γ′ → Known Γ y → Known Γ′ y
  known-after []                  kn = kn
  known-after {Γ} (t-plus {x = x} _ _ _ tb) kn = known-after tb (known-on Γ x kn)
  known-after {Γ} (t-minus {x = x} _ _ _ tb) kn = known-after tb (known-on Γ x kn)
  known-after (t-branch _ _ tb)   kn = known-after tb kn

  kept-known : ∀ {Γ s y} → Γ ⊢ᵏ s → y ∈ map proj₁ s → Known Γ y
  kept-known (keep gx _ _) (here refl) = _ , gx
  kept-known (keep _ _ ts) (there m)   = kept-known ts m

  targets-known : ∀ {Γ b Γ′ y} → Γ ⊢ᵇ b ⊣ Γ′ → y ∈ targets b → Known Γ y
  targets-known (t-plus gx _ _ _)   (here refl) = _ , gx
  targets-known {Γ} (t-plus {x = x} gx _ _ tb) (there m) = known-back Γ x gx (targets-known tb m)
  targets-known (t-minus gx _ _ _)  (here refl) = _ , gx
  targets-known {Γ} (t-minus {x = x} gx _ _ tb) (there m) = known-back Γ x gx (targets-known tb m)
  targets-known (t-branch {s₁ = s₁} {s₂ = s₂} t₁ t₂ tb) m with ∈-++⁻ (map proj₁ s₁) m
  ... | inj₁ m₁ = kept-known t₁ m₁
  ... | inj₂ m′ with ∈-++⁻ (map proj₁ s₂) m′
  ...   | inj₁ m₂ = kept-known t₂ m₂
  ...   | inj₂ m₃ = targets-known tb m₃

  private
    build : ∀ {Γ Γ′} ys → (∀ {y} → y ∈ ys → Known Γ y) → (∀ {y} → y ∈ ys → Known Γ′ y) →
            Σ Rec (λ r → (names r ≡ ys) ×
              (∀ {x A B} → (x , A , B) ∈ r → (Γ x ≡ just A) × (Γ′ x ≡ just B)))
    build []       _  _  = [] , refl , λ ()
    build (y ∷ ys) k₁ k₂ with build ys (λ m → k₁ (there m)) (λ m → k₂ (there m))
                            | k₁ (here refl) | k₂ (here refl)
    ... | r , eq , ts | A , gy | B , g′y =
      (y , A , B) ∷ r , cong (y ∷_) eq , λ { (here refl) → gy , g′y ; (there m) → ts m }

  has-record : ∀ {Γ b Γ′} → Γ ⊢ᵇ b ⊣ Γ′ → Σ Rec (Records b Γ Γ′)
  has-record {b = b} tb
    with build (targets b) (targets-known tb) (λ m → known-after tb (targets-known tb m))
  ... | r , eq , ts = r , record { covers = eq ; types = ts }

  ----------------------------------------------------------------------
  -- SECTION 4: programs that bind and use tokens.

  -- The upstream discipline, at logs, with token names as its cells.
  module D = Discipline {A = Log} {B = Log} id _≟ℕ_ 0ℓ 0ℓ

  -- What a token type says about the cell: it holds a log that fits one of
  -- the records.
  Holding : List Rec → Log → Set
  Holding rs ℓ = Σ Rec (λ r → (r ∈ rs) × Conforms r ℓ)

  ⟦_⟧ : TokTy → D.TState
  ⟦ dead ⟧   = D.dead
  ⟦ tok rs ⟧ = D.live (Holding rs)

  TokCtx : Set
  TokCtx = Name → TokTy

  -- Forgetting about a token is upstream's weakening, and the meet of D4
  -- is upstream's, up to how a union of choices is written.
  ⟦⊑⟧ : ∀ {t t′} → t ⊑ t′ → ⟦ t ⟧ D.≼ ⟦ t′ ⟧
  ⟦⊑⟧ ⊑-dead      = D.≼-dead
  ⟦⊑⟧ (⊑-tok sub) = D.≼-live λ { (r , m , c) → r , sub m , c }

  ⟦⊓⟧ : ∀ t u → (⟦ t ⟧ D.⊓ ⟦ u ⟧) D.≼ ⟦ t ⊓ u ⟧
  ⟦⊓⟧ dead     _        = D.≼-dead
  ⟦⊓⟧ (tok _)  dead     = D.≼-dead
  ⟦⊓⟧ (tok rs) (tok ss) = D.≼-live λ
    { (inj₁ (r , m , c)) → r , ∈-++⁺ˡ m , c
    ; (inj₂ (r , m , c)) → r , ∈-++⁺ʳ rs m , c }

  infixr 6 _⨾_

  data Cmd : Set where
    skip    : Cmd
    _≔_     : Name → Expr → Cmd
    block   : List Step → Name → Cmd   -- reversible { b } -> k
    reverse : Name → Cmd
    abandon : Name → Cmd
    _⨾_     : Cmd → Cmd → Cmd
    if      : Cmd → Cmd → Cmd          -- either branch may run
    while   : Cmd → Cmd                -- any number of turns

  -- D3: the record fits the context, that is, each of its variables has
  -- the type the block left it with.
  Fits-record : Ctx → Rec → Set
  Fits-record Γ r = ∀ {x A B} → (x , A , B) ∈ r → Γ x ≡ just B

  data _∣_⊢_⊣_∣_ : Ctx → TokCtx → Cmd → Ctx → TokCtx → Set where
    c-skip    : ∀ {Γ T} → Γ ∣ T ⊢ skip ⊣ Γ ∣ T
    c-set     : ∀ {Γ T x e τ} → Γ ⊢ e ∶ τ → Γ ∣ T ⊢ x ≔ e ⊣ (Γ [ x ↦ τ ]) ∣ T
    -- D1, D2: a block binds a token whose one record is the block's.
    c-block   : ∀ {Γ Γ′ T b k r} → Γ ⊢ᵇ b ⊣ Γ′ → Records b Γ Γ′ r →
                Γ ∣ T ⊢ block b k ⊣ Γ′ ∣ (T D.[ k ↦ tok (r ∷ []) ])
    -- D3: every record the token may hold fits, and the context afterwards
    -- says no more than any of them gives. So a variable gets the type the
    -- records agree on, or no known type.
    c-reverse : ∀ {Γ Δ T k rs} → T k ≡ tok rs →
                (∀ {r} → r ∈ rs → Fits-record Γ r) →
                (∀ {r} → r ∈ rs → undone r Γ ≼ Δ) →
                Γ ∣ T ⊢ reverse k ⊣ Δ ∣ (T D.[ k ↦ dead ])
    c-abandon : ∀ {Γ T k rs} → T k ≡ tok rs →
                Γ ∣ T ⊢ abandon k ⊣ Γ ∣ (T D.[ k ↦ dead ])
    c-seq     : ∀ {Γ Γ₁ Γ₂ T T₁ T₂ c₁ c₂} →
                Γ ∣ T ⊢ c₁ ⊣ Γ₁ ∣ T₁ → Γ₁ ∣ T₁ ⊢ c₂ ⊣ Γ₂ ∣ T₂ →
                Γ ∣ T ⊢ c₁ ⨾ c₂ ⊣ Γ₂ ∣ T₂
    c-if      : ∀ {Γ Γ′ T T′ c₁ c₂} →
                Γ ∣ T ⊢ c₁ ⊣ Γ′ ∣ T′ → Γ ∣ T ⊢ c₂ ⊣ Γ′ ∣ T′ →
                Γ ∣ T ⊢ if c₁ c₂ ⊣ Γ′ ∣ T′
    c-while   : ∀ {Γ T c} → Γ ∣ T ⊢ c ⊣ Γ ∣ T → Γ ∣ T ⊢ while c ⊣ Γ ∣ T
    -- Information may be forgotten before a command and after it.
    c-sub     : ∀ {Γ Γ₁ Γ₂ Γ₃ T T₁ T₂ T₃ c} →
                Γ ≼ Γ₁ → (∀ j → T j ⊑ T₁ j) → Γ₁ ∣ T₁ ⊢ c ⊣ Γ₂ ∣ T₂ →
                Γ₂ ≼ Γ₃ → (∀ j → T₂ j ⊑ T₃ j) → Γ ∣ T ⊢ c ⊣ Γ₃ ∣ T₃

  -- D4 as the owner decided it is admitted: after an `if`, a token is live
  -- where both branches leave it live, with the records of both.
  if-choice : ∀ {Γ Γ₁ Γ₂ Δ T T₁ T₂ c₁ c₂} →
    Γ ∣ T ⊢ c₁ ⊣ Γ₁ ∣ T₁ → Γ ∣ T ⊢ c₂ ⊣ Γ₂ ∣ T₂ → Γ₁ ≼ Δ → Γ₂ ≼ Δ →
    Γ ∣ T ⊢ if c₁ c₂ ⊣ Δ ∣ (λ j → T₁ j ⊓ T₂ j)
  if-choice {T₁ = T₁} {T₂ = T₂} t₁ t₂ w₁ w₂ =
    c-if (c-sub ≼-refl (λ _ → ⊑-refl) t₁ w₁ (λ j → ⊓-left (T₁ j) (T₂ j)))
         (c-sub ≼-refl (λ _ → ⊑-refl) t₂ w₂ (λ j → ⊓-right (T₁ j) (T₂ j)))

  -- D5 as the owner decided it is admitted: the body ends with the tokens
  -- it started with, and the types of variables may weaken to the head's.
  while-equal : ∀ {Γ Δ Δ′ T T′ c} →
    Γ ≼ Δ → Δ ∣ T ⊢ c ⊣ Δ′ ∣ T′ → (∀ j → T′ j ≡ T j) → Δ′ ≼ Δ →
    Γ ∣ T ⊢ while c ⊣ Δ ∣ T
  while-equal {T′ = T′} w₀ t same wb =
    c-sub w₀ (λ _ → ⊑-refl)
      (c-while (c-sub ≼-refl (λ _ → ⊑-refl) t wb
        (λ j → subst (T′ j ⊑_) (same j) ⊑-refl)))
      ≼-refl (λ _ → ⊑-refl)

  -- How a program ends: in a variable store and a token store, or at a
  -- `reverse` or an `abandon` whose token is absent or used.
  data End : Set where
    done    : Store → D.Store → End
    missing : End

  -- A use of a token that makes no claim about the log.
  use : Name → D.Use
  use k = D.take k (λ _ → ⊤)

  data _∣_⊢_⇓_ : Store → D.Store → Cmd → End → Set₁ where
    r-skip     : ∀ {σ θ} → σ ∣ θ ⊢ skip ⇓ done σ θ
    r-set      : ∀ {σ θ x e w} → σ ⊢ e ⇓ w → σ ∣ θ ⊢ x ≔ e ⇓ done (σ [ x ↦ w ]) θ
    -- The block runs and its log is put in the cell.
    r-block    : ∀ {σ σ′ θ θ′ b k ℓ} →
                 σ ⊢ᵇ b ⇓ σ′ ∣ ℓ → θ D.⊢ D.arm k ℓ ⇓ D.done θ′ →
                 σ ∣ θ ⊢ block b k ⇓ done σ′ θ′
    -- The log in the cell is undone, and the cell is spent.
    r-reverse  : ∀ {σ σ′ θ θ′ k} →
                 θ D.⊢ D.take k (λ ℓ → Undo ℓ σ σ′) ⇓ D.done θ′ →
                 σ ∣ θ ⊢ reverse k ⇓ done σ′ θ′
    r-abandon  : ∀ {σ θ θ′ k} → θ D.⊢ use k ⇓ D.done θ′ →
                 σ ∣ θ ⊢ abandon k ⇓ done σ θ′
    r-reverse-missing : ∀ {σ θ k} → θ D.⊢ use k ⇓ D.fault → σ ∣ θ ⊢ reverse k ⇓ missing
    r-abandon-missing : ∀ {σ θ k} → θ D.⊢ use k ⇓ D.fault → σ ∣ θ ⊢ abandon k ⇓ missing
    r-seq      : ∀ {σ σ′ θ θ′ c₁ c₂ o} →
                 σ ∣ θ ⊢ c₁ ⇓ done σ′ θ′ → σ′ ∣ θ′ ⊢ c₂ ⇓ o → σ ∣ θ ⊢ c₁ ⨾ c₂ ⇓ o
    r-seq-missing : ∀ {σ θ c₁ c₂} → σ ∣ θ ⊢ c₁ ⇓ missing → σ ∣ θ ⊢ c₁ ⨾ c₂ ⇓ missing
    r-then     : ∀ {σ θ c₁ c₂ o} → σ ∣ θ ⊢ c₁ ⇓ o → σ ∣ θ ⊢ if c₁ c₂ ⇓ o
    r-else     : ∀ {σ θ c₁ c₂ o} → σ ∣ θ ⊢ c₂ ⇓ o → σ ∣ θ ⊢ if c₁ c₂ ⇓ o
    r-stop     : ∀ {σ θ c} → σ ∣ θ ⊢ while c ⇓ done σ θ
    r-again    : ∀ {σ σ′ θ θ′ c o} →
                 σ ∣ θ ⊢ c ⇓ done σ′ θ′ → σ′ ∣ θ′ ⊢ while c ⇓ o → σ ∣ θ ⊢ while c ⇓ o
    r-while-missing : ∀ {σ θ c} → σ ∣ θ ⊢ c ⇓ missing → σ ∣ θ ⊢ while c ⇓ missing

  ----------------------------------------------------------------------
  -- SECTION 5: the two obligations.

  -- The state agrees with the contexts: the variables as in ReturnType,
  -- the tokens as upstream.
  Agrees : Ctx → TokCtx → Store → D.Store → Set₁
  Agrees Γ T σ θ = (σ ⊨ Γ) × (∀ j → ⟦ T j ⟧ D.⊩ θ j)

  weaken-tokens : ∀ {T T′ : TokCtx} {θ : D.Store} → (∀ j → T j ⊑ T′ j) →
                  (∀ j → ⟦ T j ⟧ D.⊩ θ j) → ∀ j → ⟦ T′ j ⟧ D.⊩ θ j
  weaken-tokens le inv j = D.⊩-≼ (⟦⊑⟧ (le j)) (inv j)

  -- Upstream's theorem gives the tokens after one use of the discipline;
  -- this reads its context as a context of token types.
  read-back : ∀ (T : TokCtx) k t {θ : D.Store} →
    ((λ j → ⟦ T j ⟧) D.[ k ↦ ⟦ t ⟧ ]) D.⊨ θ → ∀ j → ⟦ (T D.[ k ↦ t ]) j ⟧ D.⊩ θ j
  read-back T k t inv j with k ≟ℕ j | inv j
  ... | yes _ | h = h
  ... | no  _ | h = h

  done-inj : ∀ {θ₁ θ₂} → D.done θ₁ ≡ D.done θ₂ → θ₁ ≡ θ₂
  done-inj refl = refl

  -- Using a live token is typed upstream, so it leaves the token dead and
  -- the others as they were.
  use-typed : ∀ (T : TokCtx) k {rs} → T k ≡ tok rs →
    D.⊢ use k ∶ (λ j → ⟦ T j ⟧) ⇒ ((λ j → ⟦ T j ⟧) D.[ k ↦ D.dead ])
  use-typed T k Tk = D.t-take (cong ⟦_⟧ Tk) (λ _ _ _ → tt)

  use-sound : ∀ (T : TokCtx) k {θ θ′ : D.Store} {rs} → (∀ j → ⟦ T j ⟧ D.⊩ θ j) →
    T k ≡ tok rs → θ D.⊢ use k ⇓ D.done θ′ → ∀ j → ⟦ (T D.[ k ↦ dead ]) j ⟧ D.⊩ θ′ j
  use-sound T k inv Tk ev with D.sound inv (use-typed T k Tk) ev
  ... | _ , eq , inv′ rewrite done-inj eq = read-back T k dead inv′

  use-ready : ∀ (T : TokCtx) k {θ : D.Store} {rs} → (∀ j → ⟦ T j ⟧ D.⊩ θ j) →
    T k ≡ tok rs → ¬ (θ D.⊢ use k ⇓ D.fault)
  use-ready T k inv Tk = D.no-fault inv (use-typed T k Tk)

  -- A use that makes a claim is also a use that makes none.
  forget-claim : ∀ {θ θ′ : D.Store} {k} {R : Log → Set} →
    θ D.⊢ D.take k R ⇓ D.done θ′ → θ D.⊢ use k ⇓ D.done θ′
  forget-claim (D.e-take θk tk _) = D.e-take θk tk tt

  -- What a completed reversal undid: a log that fits a record of the
  -- token's type.
  undid : ∀ (T : TokCtx) k {θ θ′ : D.Store} {rs σ σ′} → (∀ j → ⟦ T j ⟧ D.⊩ θ j) →
    T k ≡ tok rs → θ D.⊢ D.take k (λ ℓ → Undo ℓ σ σ′) ⇓ D.done θ′ →
    Σ Rec (λ r → (r ∈ rs) × Σ Log (λ ℓ → Conforms r ℓ × Undo ℓ σ σ′))
  undid T k inv Tk (D.e-take {x = ℓ} θk tk un)
    with D.held-take (subst₂ D._⊩_ (cong ⟦_⟧ Tk) θk (inv k)) tk
  ... | (r , m , c) , refl = r , m , ℓ , c , un

  -- A record of the token's type fits, so after the reversal the store
  -- agrees with the context the record gives.
  undone-agrees : ∀ {Γ σ σ′ r ℓ} → σ ⊨ Γ → Fits-record Γ r → Conforms r ℓ →
                  Undo ℓ σ σ′ → σ′ ⊨ undone r Γ
  undone-agrees {r = r} sat fit conf un x τ w ux sx
    with undone-case r ux | conf _ _ un (λ m w′ → sat _ _ w′ (fit m))
  ... | inj₁ (_ , m)   | typed , _    = typed m w sx
  ... | inj₂ (x∉ , gx) | _     , same = sat x τ w gx (trans (sym (same x x∉)) sx)

  Ends : Ctx → TokCtx → End → Set₁
  Ends Γ T (done σ θ) = Agrees Γ T σ θ
  Ends Γ T missing    = Lift (Level.suc 0ℓ) ⊥

  module _ (ok : ProgramOK) where

    sound : ∀ {Γ Γ′ T T′ c σ θ o} → Γ ∣ T ⊢ c ⊣ Γ′ ∣ T′ → Agrees Γ T σ θ →
            σ ∣ θ ⊢ c ⇓ o → Ends Γ′ T′ o
    sound c-skip ag r-skip = ag
    sound (c-set te) (sat , inv) (r-set de) = ⊨-update sat (eval-sound ok sat te de) , inv
    sound (c-block {T = T} {k = k} {r = r} tb rc) (sat , inv) (r-block db D.e-arm) =
      proj₁ (block-sound ok sat tb db) ,
      read-back T k (tok (r ∷ []))
        (D.⊨-update k inv (D.live-held _
          (r , here refl , block-conforms ok sat tb db rc)))
    sound (c-reverse {T = T} {k = k} Tk fit after) (sat , inv) (r-reverse ev)
      with undid T k inv Tk ev
    ... | r , m , ℓ , conf , un =
      ⊨-weaken (undone-agrees sat (fit m) conf un) (after m) ,
      use-sound T k inv Tk (forget-claim ev)
    sound (c-reverse {T = T} {k = k} Tk _ _) (_ , inv) (r-reverse-missing ev) =
      ⊥-elim (use-ready T k inv Tk ev)
    sound (c-abandon {T = T} {k = k} Tk) (sat , inv) (r-abandon ev) =
      sat , use-sound T k inv Tk ev
    sound (c-abandon {T = T} {k = k} Tk) (_ , inv) (r-abandon-missing ev) =
      ⊥-elim (use-ready T k inv Tk ev)
    sound (c-seq t₁ t₂) ag (r-seq ev₁ ev₂) = sound t₂ (sound t₁ ag ev₁) ev₂
    sound (c-seq t₁ t₂) ag (r-seq-missing ev₁) = ⊥-elim (lower (sound t₁ ag ev₁))
    sound (c-if t₁ t₂) ag (r-then ev) = sound t₁ ag ev
    sound (c-if t₁ t₂) ag (r-else ev) = sound t₂ ag ev
    sound (c-while t) ag r-stop = ag
    sound (c-while t) ag (r-again ev₁ ev₂) = sound (c-while t) (sound t ag ev₁) ev₂
    sound (c-while t) ag (r-while-missing ev) = sound t ag ev
    sound {o = o} (c-sub {Γ₂ = Γ₂} {Γ₃ = Γ₃} {T₂ = T₂} {T₃ = T₃} w le t w′ le′) (sat , inv) ev =
      weaken-end o (sound t (⊨-weaken sat w , weaken-tokens le inv) ev)
      where
        weaken-end : ∀ o → Ends Γ₂ T₂ o → Ends Γ₃ T₃ o
        weaken-end (done _ _) (sat′ , inv′) = ⊨-weaken sat′ w′ , weaken-tokens le′ inv′
        weaken-end missing    bad           = bad

    -- NO MISSING TOKEN.
    no-missing-token : ∀ {Γ Γ′ T T′ c σ θ} → Γ ∣ T ⊢ c ⊣ Γ′ ∣ T′ → Agrees Γ T σ θ →
                       ¬ (σ ∣ θ ⊢ c ⇓ missing)
    no-missing-token t ag ev = lower (sound t ag ev)

  -- What undoing a record does to the store: each of its variables, if
  -- set, has its type before the block; the others are untouched; and no
  -- variable is unset.
  record Restored (r : Rec) (σ σ′ : Store) : Set where
    field
      before    : ∀ {x A B} → (x , A , B) ∈ r → ∀ w → σ′ x ≡ just w → w ∈ᵛ A
      untouched : ∀ y → ¬ (y ∈ names r) → σ′ y ≡ σ y
      still-set : ∀ {y w} → σ y ≡ just w → Σ Val (λ w′ → σ′ y ≡ just w′)

  ≼-trans : ∀ {Γ Δ Θ} → Γ ≼ Δ → Δ ≼ Θ → Γ ≼ Θ
  ≼-trans p q x τ tx with q x τ tx
  ... | inj₁ e  = inj₁ e
  ... | inj₂ dx = p x τ dx

  ⊑-tok-inv : ∀ {t rs} → t ⊑ tok rs →
              Σ (List Rec) (λ ss → (t ≡ tok ss) × (∀ {r} → r ∈ ss → r ∈ rs))
  ⊑-tok-inv (⊑-tok sub) = _ , refl , sub

  -- A typed `reverse k` means that k is live, and that each record of its
  -- type fits what the context says, or less than that.
  reverse-inv : ∀ {Γ Γ′ T T′ k} → Γ ∣ T ⊢ reverse k ⊣ Γ′ ∣ T′ →
    Σ (List Rec) (λ rs → (T k ≡ tok rs) ×
      Σ Ctx (λ Γ₁ → (Γ ≼ Γ₁) × (∀ {r} → r ∈ rs → Fits-record Γ₁ r)))
  reverse-inv (c-reverse Tk fit _) = _ , Tk , _ , ≼-refl , fit
  reverse-inv {k = k} (c-sub w le t _ _) with reverse-inv t
  ... | _ , Tk , _ , w₁ , fit with ⊑-tok-inv (subst (_ ⊑_) Tk (le k))
  ...   | _ , Tk′ , sub = _ , Tk′ , _ , ≼-trans w w₁ , λ m → fit (sub m)

  -- TYPE RESTORATION. When a typed `reverse k` has run, the store has been
  -- restored to one of the records in the type of k.
  reverse-restores : ∀ {Γ Γ′ T T′ k σ σ′ θ θ′} → Γ ∣ T ⊢ reverse k ⊣ Γ′ ∣ T′ →
    Agrees Γ T σ θ → σ ∣ θ ⊢ reverse k ⇓ done σ′ θ′ →
    Σ (List Rec) (λ rs → (T k ≡ tok rs) × Σ Rec (λ r → (r ∈ rs) × Restored r σ σ′))
  reverse-restores {T = T} {k = k} t (sat , inv) (r-reverse ev) with reverse-inv t
  ... | rs , Tk , _ , w , fit with undid T k inv Tk ev
  ...   | r , m , _ , conf , un with conf _ _ un (λ m′ w′ → ⊨-weaken sat w _ _ w′ (fit m m′))
  ...     | typed , same = rs , Tk , r , m ,
    record { before = typed ; untouched = same ; still-set = undo-set un }

  -- At a typed `reverse k` the token is there to be used.
  token-ready : ∀ {Γ Γ′ T T′ k σ θ} → Γ ∣ T ⊢ reverse k ⊣ Γ′ ∣ T′ → Agrees Γ T σ θ →
                Σ D.Store (λ θ′ → θ D.⊢ use k ⇓ D.done θ′)
  token-ready t (_ , inv) with reverse-inv t
  ... | _ , Tk , _ = D.take-progress inv (cong ⟦_⟧ Tk) (λ _ _ _ → tt)

  no-vars : Store
  no-vars _ = nothing

  no-tokens : D.Store
  no-tokens _ = nothing

  all-dead : TokCtx
  all-dead _ = dead

  -- Every program starts here.
  start : Agrees empty all-dead no-vars no-tokens
  start = (λ _ _ _ ()) , (λ _ → D.dead-any)

------------------------------------------------------------------------
-- SECTION 6: programs that show the rules are neither empty nor idle.
-- Values are the carriers themselves, as at the end of `Jtv.ReturnType`,
-- and there are no functions. `v` is a variable and `k` a token.

module Examples where

  private
    module Tags =
      Sound Carrier id promote just (λ _ _ _ p → p) (λ _ _ p → sym (just-injective p))

  no-sig : Name → Maybe (List Ty × Ty)
  no-sig _ = nothing

  no-body : Name → Maybe (List Name × List Tags.Stmt)
  no-body _ = nothing

  open Tags using (lit; numv; h-num; h-any; module Program)
  open Program no-sig no-body using (ProgramOK; t-lit; e-lit)
  open Reversal Carrier id promote just (λ _ _ _ p → p)
    (λ _ _ p → sym (just-injective p)) no-sig no-body public

  ok : ProgramOK
  ok _ _ _ _ _ ()

  v k : Name
  v = 0
  k = 1

  runs-to : Cmd → Carrier → Set₁
  runs-to c a = Σ Tags.Store (λ σ → Σ D.Store (λ θ →
    (no-vars ∣ no-tokens ⊢ c ⇓ done σ θ) × (σ v ≡ just (numv a))))

  goes-missing : Cmd → Set₁
  goes-missing c = no-vars ∣ no-tokens ⊢ c ⇓ missing

  -- Some typing from the start, and one that ends with v : num a.
  Typed : Cmd → Set
  Typed c = Σ Ctx (λ Γ → Σ TokCtx (λ T → empty ∣ all-dead ⊢ c ⊣ Γ ∣ T))

  Typed-as : Cmd → Carrier → Set
  Typed-as c a = Σ Ctx (λ Γ → Σ TokCtx (λ T →
    (empty ∣ all-dead ⊢ c ⊣ Γ ∣ T) × (Γ v ≡ just (num a))))

  missing-refused : ∀ {c} → goes-missing c → ¬ Typed c
  missing-refused ev (_ , _ , t) = no-missing-token ok t start ev

  -- A program cannot be given a type that one of its runs does not have.
  other-refused : ∀ {c a a′} → a ≢ a′ → runs-to c a → ¬ Typed-as c a′
  other-refused a≢ (_ , _ , ev , σv) (_ , _ , t , Γv) =
    a≢ (num-tag′ (proj₁ (sound ok t start ev) v _ _ Γv σv))
    where
      num-tag′ : ∀ {a c} → numv a Tags.∈ num c → a ≡ c
      num-tag′ h-num = refl

  int-to-float float-to-float int-to-int : Rec
  int-to-float   = (v , num int   , num float) ∷ []
  float-to-float = (v , num float , num float) ∷ []
  int-to-int     = (v , num int   , num int)   ∷ []

  private
    only : ∀ {Γ Γ′ A B b} → targets b ≡ v ∷ [] → Γ v ≡ just A → Γ′ v ≡ just B →
           Records b Γ Γ′ ((v , A , B) ∷ [])
    only eq gv g′v = record
      { covers = sym eq ; types = λ { (here refl) → gv , g′v } }

  add-float : Cmd
  add-float = block ((v += lit float) ∷ []) k

  -- The block turns an int into a float; its token turns the type back.
  promoted : Cmd
  promoted = (v ≔ lit int) ⨾ add-float ⨾ reverse k

  promoted-typed : Typed-as promoted int
  promoted-typed = _ , _ ,
    c-seq (c-set t-lit)
      (c-seq (c-block {r = int-to-float} (t-plus refl t-lit refl []) (only refl refl refl))
        (c-reverse refl (λ { (here refl) (here refl) → refl }) (λ { (here refl) → ≼-refl }))) ,
    refl

  promoted-runs : runs-to promoted int
  promoted-runs = _ , _ ,
    r-seq (r-set e-lit)
      (r-seq (r-block (b-plus refl e-lit refl by-snapshot []) D.e-arm)
        (r-reverse (D.e-take refl refl ([] ∷ u-snap)))) ,
    refl

  -- D3, used up: a second `reverse k` finds no token, and is refused.
  twice : Cmd
  twice = (v ≔ lit int) ⨾ add-float ⨾ reverse k ⨾ reverse k

  twice-goes-missing : goes-missing twice
  twice-goes-missing =
    r-seq (r-set e-lit)
      (r-seq (r-block (b-plus refl e-lit refl by-snapshot []) D.e-arm)
        (r-seq (r-reverse (D.e-take refl refl ([] ∷ u-snap)))
          (r-reverse-missing (D.e-spent refl refl))))

  twice-refused : ¬ Typed twice
  twice-refused = missing-refused twice-goes-missing

  -- D4, live on one branch only: the other branch leaves no token.
  one-sided : Cmd
  one-sided = (v ≔ lit int) ⨾ if add-float skip ⨾ reverse k

  one-sided-goes-missing : goes-missing one-sided
  one-sided-goes-missing =
    r-seq (r-set e-lit)
      (r-seq (r-else r-skip) (r-reverse-missing (D.e-unarmed refl)))

  one-sided-refused : ¬ Typed one-sided
  one-sided-refused = missing-refused one-sided-goes-missing

  -- D3, the condition on types: v becomes a float after its block, and the
  -- inverse operation keeps it one. So the record's int is not restored,
  -- and no typing says that it is.
  retyped : Cmd
  retyped = (v ≔ lit int) ⨾ block ((v += lit int) ∷ []) k ⨾ (v ≔ lit float) ⨾ reverse k

  retyped-runs : runs-to retyped float
  retyped-runs = _ , _ ,
    r-seq (r-set e-lit)
      (r-seq (r-block (b-plus refl e-lit refl (by-inverse refl) []) D.e-arm)
        (r-seq (r-set e-lit)
          (r-reverse (D.e-take refl refl ([] ∷ u-plus refl refl refl))))) ,
    refl

  retyped-refused : ¬ Typed-as retyped int
  retyped-refused = other-refused (λ ()) retyped-runs

  -- D4, a choice: the token is int => float or float => float. It can be
  -- reversed, and then the type of v is not known. It is not int, since
  -- the second branch leaves a float.
  chosen : Cmd
  chosen = (v ≔ lit int) ⨾ if add-float ((v ≔ lit float) ⨾ add-float) ⨾ reverse k

  chosen-typed : Typed chosen
  chosen-typed = _ , _ ,
    c-seq (c-set t-lit)
      (c-seq
        (if-choice {Δ = empty [ v ↦ num float ]}
          (c-block {r = int-to-float} (t-plus refl t-lit refl []) (only refl refl refl))
          (c-seq (c-set t-lit)
            (c-block {r = float-to-float} (t-plus refl t-lit refl []) (only refl refl refl)))
          (λ { zero _ p → inj₂ p ; (suc _) _ () })
          (λ { zero _ p → inj₂ p ; (suc _) _ () }))
        (c-reverse {Δ = empty} refl
          (λ { (here refl) (here refl) → refl ; (there (here refl)) (here refl) → refl })
          (λ _ _ _ ())))

  chosen-runs : runs-to chosen float
  chosen-runs = _ , _ ,
    r-seq (r-set e-lit)
      (r-seq
        (r-else (r-seq (r-set e-lit)
          (r-block (b-plus refl e-lit refl by-snapshot []) D.e-arm)))
        (r-reverse (D.e-take refl refl ([] ∷ u-snap)))) ,
    refl

  chosen-not-int : ¬ Typed-as chosen int
  chosen-not-int = other-refused (λ ()) chosen-runs

  -- D5: a loop whose body binds a token and reverses it keeps v an int.
  looped : Cmd
  looped = (v ≔ lit int) ⨾ while (add-float ⨾ reverse k)

  looped-typed : Typed-as looped int
  looped-typed = _ , _ ,
    c-seq (c-set t-lit)
      (while-equal ≼-refl
        (c-seq (c-block {r = int-to-float} (t-plus refl t-lit refl []) (only refl refl refl))
          (c-reverse refl (λ { (here refl) (here refl) → refl }) (λ { (here refl) → ≼-refl })))
        (λ { zero → refl ; (suc zero) → refl ; (suc (suc _)) → refl })
        (λ { zero _ p → inj₂ p ; (suc _) _ () })) ,
    refl

  -- ... and one whose body reverses a token bound before it goes missing
  -- on its second turn, and is refused.
  outer : Cmd
  outer = (v ≔ lit int) ⨾ add-float ⨾ while (reverse k)

  outer-goes-missing : goes-missing outer
  outer-goes-missing =
    r-seq (r-set e-lit)
      (r-seq (r-block (b-plus refl e-lit refl by-snapshot []) D.e-arm)
        (r-again (r-reverse (D.e-take refl refl ([] ∷ u-snap)))
          (r-while-missing (r-reverse-missing (D.e-spent refl refl)))))

  outer-refused : ¬ Typed outer
  outer-refused = missing-refused outer-goes-missing
