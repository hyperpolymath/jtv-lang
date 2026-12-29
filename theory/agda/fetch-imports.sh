#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
#
# Fetch the files that imports.pin lists, and copy them to _build/imports,
# the include directory check.sh passes to Agda.
#
#   fetch-imports.sh                      every pinned file, then the copy
#   fetch-imports.sh --clone REPO COMMIT  only make COMMIT of REPO present and
#                                         checked out; print the clone's path
#
# The pin is a git commit, and git checks what it fetches against that hash,
# so the bytes are the ones that were reviewed. Clones live in the top-level
# _build, outside the directory CI uploads as the check's artifact.
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
clones="$here/../../_build/imports"

ensure_clone() {
  local repo="$1" commit="$2" dir="$clones/$1"
  if [[ ! "$repo" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ || ! "$commit" =~ ^[0-9a-f]{40}$ ]]; then
    printf 'bad pin: %s %s (OWNER/REPO and a full commit are needed)\n' "$repo" "$commit" >&2; exit 2
  fi
  [[ -d "$dir/.git" ]] || git init -q "$dir"
  if ! git -C "$dir" cat-file -e "$commit^{commit}" 2>/dev/null; then
    local try
    for try in 1 2 3 4; do
      if git -C "$dir" fetch -q --depth 1 "https://github.com/$repo.git" "$commit"; then break; fi
      [[ "$try" != 4 ]] || { printf 'cannot fetch %s at %s\n' "$repo" "$commit" >&2; exit 1; }
      sleep $((try * 2))
    done
  fi
  git -C "$dir" -c advice.detachedHead=false checkout -q --force "$commit"
  (cd "$dir" && pwd)
}

if [[ "${1:-}" == --clone ]]; then
  [[ $# -eq 3 ]] || { echo 'usage: fetch-imports.sh --clone REPO COMMIT' >&2; exit 2; }
  ensure_clone "$2" "$3"
  exit 0
fi
[[ $# -eq 0 ]] || { echo 'usage: fetch-imports.sh [--clone REPO COMMIT]' >&2; exit 2; }

out="$here/_build/imports"
rm -rf "$out"
mkdir -p "$out"
seen=' '
while read -r repo commit path; do
  [[ -n "$repo" && "$repo" != '#'* ]] || continue
  if [[ "$seen" == *" $repo@"* && "$seen" != *" $repo@$commit "* ]]; then
    printf 'imports.pin names %s at two commits\n' "$repo" >&2; exit 2
  fi
  if [[ "$seen" != *" $repo@$commit "* ]]; then
    ensure_clone "$repo" "$commit" >/dev/null
    seen+="$repo@$commit "
  fi
  # The modules used here are top-level ones, so the file name is the module.
  name="$(basename "$path")"
  [[ ! -e "$out/$name" ]] || { printf 'two pinned files are called %s\n' "$name" >&2; exit 2; }
  git -C "$clones/$repo" show "$commit:$path" > "$out/$name"
  printf 'import:          %s@%s %s\n' "$repo" "$commit" "$path"
done < "$here/imports.pin"
