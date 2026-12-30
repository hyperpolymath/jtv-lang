#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
#
# grade-receipt.sh: the proof receipt of this repository in the estate form,
# verification/receipts/jtv-lang_praxis.deed (PROOF-POLICY §8.5.1, profile
# proof-receipt), written and checked by the estate's shared generator
# (standards scripts/proof-receipt.sh).  This file holds only what is
# jtv-lang's own: where the claim list comes from, and the hooks that name
# each leg's invocation and input set.  The run ledger is the data file
# verification/receipts/runs.ledger.  The generator, the reader, the
# reference digest, the §8.5.3 git checker and the checker-image list are
# fetched below at one standards commit, each checked against its sha256.
#
#   --check   regenerate the receipt and refuse any difference, run the
#             §8.5.3 git checks, check that the ledger only grew against
#             main, and run the pinned reader with its negative control.
#             With RECEIPT_REQUIRE_CURRENT=1 in the environment, a stale
#             receipt is refused as well (see below: not for pull requests)
#   --agree   compare the receipt's grades, as the pinned reader derives
#             them, with `jtv-proof-ledger grades`, claim by claim
#   --write   write the receipt from the ledgers and git
#   --run-row PROVER --run URL --commit SHA --checker TEXT --reported TEXT
#             --axioms none|NAME:c|b|debt[,…] [--image NAME@sha256:<64 hex>]
#             print the ledger row of a run that just passed.  --axioms is
#             what the run's own report listed ("none" when it listed none)
#   --record ROWS
#             check those rows against the tree, write the receipt they
#             give, and append them to the ledger file
#   --inputs PROVER, --digest PROVER, --trusted-base
#             print one leg's input set, its digest, or the trusted base
#
# What is typed and what is derived.  The claim list is not typed here: it
# is read from verification/ledger/theorems.json, the record the JSON
# receipts and verification/ledger/PWG.adoc are also derived from, so the
# two receipt forms cannot name different claims.  Each ledger row is
# printed by --run-row inside the CI run it describes.  Stale and
# superseded states, every digest and every grade are derived.
#
# Two receipts, two kinds of evidence.  The JSON receipts
# (verification/receipts/{agda,lean}.json) record a run on the tree of the
# change itself, made wherever the author ran it, and `jtv-proof-ledger
# check --require-current` refuses a change whose JSON receipt is stale.
# This receipt records CI runs on main, by run and commit.  A row names a
# commit on the default branch (§8.5.3), so a pull request that changes a
# proof cannot carry a current receipt of its own tree here: it rewrites
# this receipt with --write, which derives the changed leg as stale, and
# the leg is current again once the run on main is recorded.  In that
# window this receipt grades less than the JSON ledger, never more, and
# --agree checks exactly that.
#
# Needs: git, jq, sha256sum, curl; bun for --check and --agree (the
# reader); cargo for --agree.
# The receipt_* hooks below are called by the sourced generator, not here.
# shellcheck disable=SC2317
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
export LC_ALL=C.UTF-8

# ── The pinned standard ───────────────────────────────────────────────────────
# c5df5f9 is the first standards commit whose generator lists axioms per
# claim, refuses a Lean leg without lake-manifest.json, and can refuse a
# stale receipt (standards pull request 1899).
RECEIPT_STANDARDS_COMMIT=c5df5f99138ab6b66f44f8ef571047703a35567e
RECEIPT_STD=_build/standards
standards_raw="https://raw.githubusercontent.com/metadatastician/standards/$RECEIPT_STANDARDS_COMMIT"
pinned_files=(
  "scripts/proof-receipt.sh:c1d0564c81e033d6f5b4bda0ba2d440685b1a10985b7367e4cecb9ae6ef6a33b"
  "1-formats/deed/tools/deed_lint.js:2ef1cb745bc10fce94e766da1d89d86ca2fd105f6d478fa76e5dad3e7ae6e4f2"
  "scripts/proof-inputs-sha256.sh:dfc6dde01a3a79df638eebe4cad0eae584d8f17280077e149174c0667e9508f4"
  "scripts/check-proof-receipt.sh:f18d798a32bfb0ab65d0935752c000b4464776c459a4ec05bf0284d28475107a"
  "3-practice/proof-checker-images.json:7ed480d915b8c135bd4cfbed048e546d83e6d93ff2275c4a2c0580e555d6ff7f"
)
fetch_standard() {
  local pair rel sha f
  for pair in "${pinned_files[@]}"; do
    rel="${pair%%:*}"; sha="${pair#*:}"; f="$RECEIPT_STD/$rel"
    if [ ! -f "$f" ] || ! printf '%s  %s\n' "$sha" "$f" | sha256sum -c --quiet - 2>/dev/null; then
      mkdir -p "$(dirname "$f")"
      # One refused fetch is not a failed proof: retry what curl calls
      # transient (408, 429, 5xx, timeouts).  The sha256 below decides what
      # is accepted, however many tries it took.
      curl --proto '=https' --tlsv1.2 -sSfL --retry 5 --retry-delay 3 -o "$f" "$standards_raw/$rel"
    fi
    printf '%s  %s\n' "$sha" "$f" | sha256sum -c --quiet - \
      || { printf 'ERROR: %s does not match its pinned sha256\n' "$f" >&2; exit 1; }
  done
}
fetch_standard

RECEIPT_OUT=verification/receipts/jtv-lang_praxis.deed
RECEIPT_REPOSITORY=hyperpolymath/jtv-lang
RECEIPT_DEFAULT_BRANCH=main
RECEIPT_CANONICAL_NAME=jtv-lang-proof-receipt
RECEIPT_SCRIPT=scripts/grade-receipt.sh
# The run ledger is a data file, append-only (see its header).
RECEIPT_LEDGER=verification/receipts/runs.ledger
# 0 unless the caller sets it.  A pull-request gate cannot require a
# current receipt (see "Two receipts" above); a check on main or before a
# release can, with RECEIPT_REQUIRE_CURRENT=1 in its environment.
RECEIPT_REQUIRE_CURRENT="${RECEIPT_REQUIRE_CURRENT:-0}"
records=verification/ledger/theorems.json

# ── The claim list ────────────────────────────────────────────────────────────
# id | §5 token of the Agda proof | kind | Rocq route | Rocq §2.2 state |
# Lean route | Lean state | Rocq reason | Lean reason, one claim a line, from
# the theorem records.  A record with no Agda proof is `open` and ungraded.
# No Rocq development exists, so every Rocq leg is unavailable.
receipt_claims() {
  jq -r '.theorems[] |
    [ .id, (if .agda then "proven" else "open" end), "theorem",
      "unavailable", "",
      (.lean.route // "unavailable"),
      (if (.lean.route // "unavailable") == "unavailable" then "" else .lean.state end),
      "no Rocq development exists",
      (if (.lean.route // "unavailable") == "unavailable"
       then "no Lean development of this theorem" else "" end)
    ] | join("|")' "$records"
}

receipt_echoes() { :; }
receipt_header() {
  cat <<'HDR'
;; SPDX-License-Identifier: CC-BY-SA-4.0
;; Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
;; The proof receipt of jtv-lang (PROOF-POLICY §8.5.1).
;; GENERATED by scripts/grade-receipt.sh with the shared standards generator:
;; regenerate with --write, check with --check.  Each (receipt …) is a row of
;; the run ledger verification/receipts/runs.ledger, printed inside the CI
;; run it describes; every digest is computed from git objects.  The grade
;; is derived, and the pinned reader refuses a :pwg its legs do not support.
;; Human record: verification/PROOF-STATUS.adoc.
HDR
}
# The prover primitives the Agda modules rest on, imported ones included, each bound by its
# BUILTIN pragma: the universe levels, and Char and String (variable names).
receipt_trusted_base() {
  cat <<'TB'
Agda.Builtin.Char|Char|BUILTIN CHAR
Agda.Builtin.String|String|BUILTIN STRING
Agda.Primitive|Level|BUILTIN LEVEL
Agda.Primitive|lzero|BUILTIN LEVELZERO
Agda.Primitive|lsuc|BUILTIN LEVELSUC
Agda.Primitive|_⊔_|BUILTIN LEVELMAX
TB
}
receipt_invocation() {
  case "$1" in
    agda) printf '%s\n' 'agda --safe --without-K --cubical-compatible --warning=noUnsupportedIndexedMatch --two-level --double-check --library-file <tmp> --no-default-libraries -i src -i _build/imports <module>.agda for each module (theory/agda/check.sh)' ;;
    lean) printf '%s\n' 'lake build in jtv_proofs, then #print axioms for each recorded theorem (jtv-proof-ledger receipt lean)' ;;
    *) receipt_die "no $1 leg" ;;
  esac
}
# §8.5.1 input sets, from the tree.
#  agda: the modules of theory/agda/src, the library file that names the
#        standard-library dependency, negative controls, and check.sh, the gate that holds the
#        flags and the hole and postulate scans; and the list of files imported
#        from other repositories, with the script that fetches them.
#  lean: the .lean files of jtv_proofs (the lakefile among them), the
#        toolchain file and the Lake manifest, which §8.5.1 makes a pinned
#        input.  The same set as jtv-proof-ledger's Lean receipt.
receipt_inputs() {
  case "$1" in
    agda) git ls-files -- 'theory/agda/src/*.agda' 'theory/agda/mutants/*.agda'
          printf '%s\n' theory/agda/jtv-theory.agda-lib theory/agda/check.sh \
            theory/agda/imports.pin theory/agda/fetch-imports.sh ;;
    lean) git ls-files -- ':(glob)jtv_proofs/*.lean' jtv_proofs/lean-toolchain jtv_proofs/lake-manifest.json ;;
    rocq) : ;;
    *) receipt_die "unknown prover: $1" ;;
  esac
}
# The files of other repositories a leg read at home commit C (§8.5.1,
# Imported repositories): what theory/agda/imports.pin listed at C, and
# nothing before that file existed.  The generator wants a clone checked out
# at the pin, which fetch-imports.sh makes.
receipt_imports() {
  local prover="$1" pin="$2:theory/agda/imports.pin" repo commit path dir
  [[ "$prover" == agda ]] || return 0
  git cat-file -e "$pin" 2>/dev/null || return 0
  while read -r repo commit path; do
    [[ -n "$repo" && "$repo" != '#'* ]] || continue
    dir="$(bash theory/agda/fetch-imports.sh --clone "$repo" "$commit")" || return 1
    printf '%s|%s|%s|%s\n' "$repo" "$commit" "$dir" "$path"
  done < <(git show "$pin")
}
# The claim ids the derived ledger grades (verification/ledger/PWG.adoc).
receipt_status_ids() { sed -n 's/^|\*\([A-Za-z0-9_-]*\)\* +$/\1/p' verification/ledger/PWG.adoc; }
# The claims with a recheck leg the theorem records give as RECONCILED.
receipt_recorded_legs() {
  jq -r '.theorems[] | select((.lean.state // "") == "RECONCILED" or (.rocq.state // "") == "RECONCILED") | .id' "$records"
}

# ── --agree: this receipt against the JSON ledger ─────────────────────────────
# Every claim of one is a claim of the other.  A claim none of whose
# receipts here is stale has the same grade in both.  A claim with a stale
# receipt here has a grade no stronger than the JSON ledger gives it.
if [ "${1:-}" = --agree ]; then
  [ "$#" -eq 1 ] || { echo "ERROR: --agree takes no argument" >&2; exit 2; }
  agree_tmp="$(mktemp -d)"
  trap 'rm -rf "$agree_tmp"' EXIT
  bun "$RECEIPT_STD/1-formats/deed/tools/deed_lint.js" --proof-receipt-json "$RECEIPT_OUT" > "$agree_tmp/deed.json"
  cargo run -q -p jtv-proof-ledger -- grades > "$agree_tmp/ledger.tsv"
  jq -rn --slurpfile deedfile "$agree_tmp/deed.json" --rawfile ledger "$agree_tmp/ledger.tsv" '
    def rank: {"ungraded":0,"PWG-3":1,"PWG-2i":2,"PWG-2ii":3,"PWG-1":4}[.];
    ($ledger | split("\n") | map(select(length > 0) | split("\t") | {key: .[0], value: .[1]}) | from_entries) as $l
    | ($deedfile[0].claims | map({key: .id, value: {pwg, stale: ([.legs[].receipts[]?.state] | any(. == "stale"))}}) | from_entries) as $d
    | [ ($l | keys[]) as $id | select($d[$id] == null) | "only in the JSON ledger: \($id)" ]
    + [ ($d | keys[]) as $id | select($l[$id] == null) | "only in the deed receipt: \($id)" ]
    + [ ($d | to_entries[]) | select($l[.key] != null) | . as $c
        | if $c.value.stale
          then select(($c.value.pwg | rank) > ($l[$c.key] | rank))
               | "\($c.key): the deed receipt is stale yet grades \($c.value.pwg), above the JSON ledger (\($l[$c.key]))"
          else select($c.value.pwg != $l[$c.key])
               | "\($c.key): deed receipt \($c.value.pwg), JSON ledger \($l[$c.key])"
          end ]
    | if length == 0
      then "PASS: \($d | length) claims; the deed receipt and the JSON ledger agree (\([$d[] | select(.stale)] | length) with a stale deed receipt, graded no higher)"
      else (.[] | "DISAGREE: \(.)"), ("ERROR: the two receipt forms disagree" | halt_error(1))
      end'
  exit 0
fi

. "$RECEIPT_STD/scripts/proof-receipt.sh"
# With no argument, check: the shared generator would write, and a bare
# run should never replace the receipt.
if [ "$#" -eq 0 ]; then set -- --check; fi
receipt_main "$@"
