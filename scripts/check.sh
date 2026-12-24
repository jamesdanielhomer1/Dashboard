#!/usr/bin/env bash
# The one check for this project. Exit 0 means everything passed.
# Used by: you, Claude's Stop hook (.claude/settings.json) and CI (.github/workflows/checks.yml).
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

# The web files: tests for the parts that work without a browser
node --test 'web/**/*.test.js' 'plugins/*/web/**/*.test.js'
# The installer: does it parse
for script in install/*.sh install/test/*.sh; do bash -n "$script"; done
# Nothing secret in the repository, which anyone may be able to read
if git grep -nE 'BEGIN [A-Z ]*PRIVATE KEY|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{30}|sk-ant-[A-Za-z0-9]' -- ':!scripts/check.sh'; then
  echo "The lines above look like secrets. Take them out."
  exit 1
fi

echo "All checks passed"
