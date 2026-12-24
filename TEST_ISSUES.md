# Test issues

Tests that look wrong. Nobody changes them before a person has decided.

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
