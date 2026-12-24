# Test issues

Tests that look wrong. Nobody changes them before a person has decided.

## The installer test looks for the Action log on the Overview

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- "a mistake in the file is named" and "the last good version is shown" in `install/test/inside.sh`

**What happens.** The test changes `type: audit` in the Overview into a word that is no tile, to see that
the mistake is named and the last good version stays. The Overview of the mock-up has no Action log, so
nothing is changed and no mistake is found.

**Proposal.** Make the same mistake in `type: system`, which the Overview has. What the test checks stays
the same.

## Four tests expect that a new person gets one dashboard

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- `a_new_person_gets_the_overview` and `dashboards_come_go_and_keep_their_order` in
  `crates/mainlib/src/dashboards/files.rs`
- `dashboards_are_added_changed_and_deleted` in `crates/mainlib/src/web/tests.rs`
- `tabs_and_the_theme_can_be_put_back` in `crates/mainlib/src/web/tests/doing.rs`

**What happens.** The mock-up has seven dashboards from the start, and a person asked for a build that
matches it. These tests were written when the Overview was the only one.

**Proposal.** Expect the seven names in their order where the list now has seven. The check that the
only dashboard cannot be deleted first deletes the other six. Every check stays, and none gets weaker.

## Two tests of the Agents plugin fail now and then

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- `local::tests::the_address_that_answers_is_used` in `plugins/agent-tasks/src/local.rs`
- `whole_tests::a_local_model_is_tried_before_it_is_in_the_list` in
  `plugins/agent-tasks/src/whole_tests.rs`

**What happens.** Each closes a server of its own and then expects that nothing answers there. In
about 1 of 12 to 30 runs of all tests, something still answers, and the test fails. It also failed
once on GitHub, in the job `check`.

**Likely cause.** Other tests start programs at the same time. For a moment, a program that is just
starting holds a copy of everything that is open, also the server that was closed. The plugin itself
does nothing wrong: something did answer.

**Proposal.** After closing the server, wait until nothing answers, for at most five seconds, and
fail if something still does. What the tests check stays the same. Tried in a separate copy: 75 runs
of all tests without a failure.
