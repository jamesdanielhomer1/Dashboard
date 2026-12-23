#!/usr/bin/env bash
# Test guard: flags changes that make tests weaker instead of making code better.
# It fails when, compared with the base branch, a change:
#   - adds a skip or "only" marker to a test
#   - deletes a test file
#   - removes more assertions from test files than it adds
#   - adds new mocks (check by hand that they don't mock the code being tested)
#   - changes test fixtures or golden files
#   - turns off mutation testing for some code (pragma: no mutate, mutants::skip, Stryker disable)
# Usage:  bash scripts/test-guard.sh            compare with origin/main
#         bash scripts/test-guard.sh <base>     compare with another branch
# If a flagged change is genuinely right, a person approves it: on GitHub, add the label
# "tests-approved" to the pull request and the CI job is skipped.
set -euo pipefail
cd "$(dirname "$0")/.."
BASE="${1:-origin/main}"
if ! MB="$(git merge-base "$BASE" HEAD 2>/dev/null)"; then
  echo "TEST GUARD FAILED TO START: can't find $BASE. Run: git fetch origin"
  exit 2
fi

TEST_FILES='(^|/)(tests?|__tests__|spec|testdata)/|(^|/)test_[^/]*\.py$|_test\.(py|go)$|\.(test|spec)\.[cm]?[jt]sx?$|\.rs$'
FIXTURES='(^|/)(fixtures|golden|testdata|__snapshots__)/'
SKIPS='@pytest\.mark\.(skip|xfail)|pytest\.skip\(|@unittest\.skip|\b(it|test|describe)\.(skip|only|todo)\b|\b(xit|xdescribe|xtest|fit|fdescribe)\(|#\[ignore|t\.Skip(f|Now)?\('
ASSERTS='\bassert|expect\(|\bt\.(Error|Fatal)|\brequire\.'
MOCKS='mock\.patch|MagicMock|\bMock\(|monkeypatch\.setattr|vi\.(mock|spyOn)\(|jest\.(mock|spyOn)\(|mockall|gomock|#\[automock'

PROBLEMS=0
flag() { echo "TEST GUARD: $1"; PROBLEMS=$((PROBLEMS + 1)); }

# The whole change: committed and uncommitted edits, plus new files not yet added to git
all_diff() {
  git diff -U0 "$MB" -- .
  git ls-files --others --exclude-standard | while IFS= read -r f; do git diff -U0 --no-index /dev/null "$f" || true; done
}
# changed_lines <+|-> <file regex>: added or removed lines, with the file name in front
changed_lines() {
  all_diff | awk -v sign="$1" -v re="$2" '
    /^\+\+\+ / { f = substr($0, 7); next }
    /^--- / { next }
    substr($0, 1, 1) == sign && f ~ re && f != "scripts/test-guard.sh" { print f ": " substr($0, 2) }'
}
ADDED="$(changed_lines + "$TEST_FILES")"
REMOVED="$(changed_lines - "$TEST_FILES")"

SKIP_HITS="$(printf '%s\n' "$ADDED" | grep -E "$SKIPS" || true)"
[ -n "$SKIP_HITS" ] && flag "new skip/only markers:
$SKIP_HITS"

DELETED="$(git diff --name-only --diff-filter=D "$MB" | grep -E "$TEST_FILES" | grep -vE '\.rs$' || true)"
[ -n "$DELETED" ] && flag "deleted test files:
$DELETED"

ADD_ASSERTS="$(printf '%s\n' "$ADDED" | grep -cE "$ASSERTS" || true)"
DEL_ASSERTS="$(printf '%s\n' "$REMOVED" | grep -cE "$ASSERTS" || true)"
[ "$DEL_ASSERTS" -gt "$ADD_ASSERTS" ] && flag "assertions removed from tests ($DEL_ASSERTS removed, $ADD_ASSERTS added)"

MOCK_HITS="$(printf '%s\n' "$ADDED" | grep -E "$MOCKS" || true)"
[ -n "$MOCK_HITS" ] && flag "new mocks (make sure they don't replace the code being tested):
$MOCK_HITS"

NOMUT_HITS="$(changed_lines + '.' | grep -E 'pragma: *no mutate|mutants::skip|Stryker disable|gremlins:ignore' || true)"
[ -n "$NOMUT_HITS" ] && flag "code excluded from mutation testing (only a person should approve this):
$NOMUT_HITS"

FIXTURE_HITS="$(git diff --name-only "$MB" | grep -E "$FIXTURES" || true)"
[ -n "$FIXTURE_HITS" ] && flag "test fixtures or golden files changed:
$FIXTURE_HITS"

if [ "$PROBLEMS" -gt 0 ]; then
  echo "TEST GUARD FAILED: $PROBLEMS problem(s). If a test really is wrong, write it up in TEST_ISSUES.md and ask the human."
  exit 1
fi
echo "Test guard passed"
