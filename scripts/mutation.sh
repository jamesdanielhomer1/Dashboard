#!/usr/bin/env bash
# Mutation testing: makes small deliberate bugs ("mutants") in your code and checks the tests catch them.
# Green tests that miss most mutants are weak tests.
# Usage:  bash scripts/mutation.sh            only code changed since origin/main (fast; what PRs run)
#         bash scripts/mutation.sh <base>     only code changed since <base>, e.g. origin/develop
#         bash scripts/mutation.sh --all      the whole project (slow; CI runs this weekly)
# Pass mark: at least MUTATION_MIN percent of mutants caught (default 80).
set -euo pipefail
cd "$(dirname "$0")/.."
MIN="${MUTATION_MIN:-80}"
KILLED=0
SURVIVED=0
if [ "${1:-}" = "--all" ]; then
  SCOPE=all
  CHANGED=""
else
  SCOPE=diff
  BASE="${1:-origin/main}"
  if ! MB="$(git merge-base "$BASE" HEAD 2>/dev/null)"; then
    echo "MUTATION CHECK FAILED TO START: can't find $BASE. Run: git fetch origin"
    exit 2
  fi
  # Committed, uncommitted and new untracked files since the branch point; deleted files left out
  CHANGED="$(git diff --name-only --diff-filter=AMR "$MB"; git ls-files --others --exclude-standard)"
fi
# Rust: cargo-mutants (install once: cargo install cargo-mutants --locked)
if ! command -v cargo-mutants >/dev/null; then
  echo "MUTATION CHECK FAILED TO START: run  cargo install cargo-mutants --locked"
  exit 2
fi
ARGS=()
PATCH="$(mktemp)"
trap 'rm -rf mutants.out mutants.out.old "$PATCH"' EXIT
if [ "$SCOPE" = diff ]; then
  { git diff "$MB"; git ls-files --others --exclude-standard | while IFS= read -r f; do git diff --no-index /dev/null "$f" || true; done; } > "$PATCH"
  ARGS=(--in-diff "$PATCH")
fi
cargo mutants "${ARGS[@]}" || true # exit code says "some missed"; the score below decides
if [ -f mutants.out/outcomes.json ]; then
  read -r KILLED SURVIVED < <(python3 -c "import json; d = json.load(open('mutants.out/outcomes.json')); print(d['caught'] + d['timeout'], d['missed'])")
fi
TOTAL=$((KILLED + SURVIVED))
if [ "$TOTAL" -eq 0 ]; then
  echo "No mutants to test in the changed code. Mutation check passed."
  exit 0
fi
SCORE=$((100 * KILLED / TOTAL))
echo "Mutation score: $SCORE% ($KILLED of $TOTAL mutants caught; pass mark $MIN%)"
if [ "$SCORE" -lt "$MIN" ]; then
  echo "MUTATION CHECK FAILED: the tests miss too many deliberate bugs. Add or strengthen tests; never weaken the code or the check."
  exit 1
fi
echo "Mutation check passed"
