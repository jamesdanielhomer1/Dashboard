# Project notes for Claude

- Start with AGENTS.md: where things are, rules to keep, and recipes
- Languages: Rust on the server, plain JavaScript in the browser with no build step
- Check (must pass before you say done): bash scripts/check.sh
- Test quality (run before you say done): bash scripts/test-guard.sh, and bash scripts/mutation.sh or (Lean) bash scripts/comparator.sh
- If a test or fixture looks wrong: stop, write it up in TEST_ISSUES.md and ask me. Never edit, skip or weaken it.
- Run one test: cargo test <name>, or node --test web/<file>.test.js
- Fix formatting: cargo fmt
- Mutation test (run before saying done): bash scripts/mutation.sh (needs: cargo install cargo-mutants --locked)
- Gotchas: (add one line whenever Claude makes the same mistake twice)
