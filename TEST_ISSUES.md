# Test issues

Tests that look wrong. Nobody changes them before a person has decided.

## Two tests of the Agents plugin fail now and then

Open since 24 December 2026.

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

## One test of the Blender plugin fails now and then

Open since 24 December 2026.

- `work::tests::a_job_gives_its_log_reports_and_files` in `plugins/blender/src/work.rs`

**What happens.** The test starts a stand-in for Blender that prints two lines and then sends a
report. It expects the two lines directly after each other. It failed once, on a very busy computer,
because the report came between them.

**Likely cause.** The log and the reports come from Blender over two separate connections, so nothing
fixes their order. The plugin itself does nothing wrong: every line and the report arrived.

**Proposal.** Put the lines of the log and the reports in two lists in the test, and look for the
two lines in the list of the log. What the test checks stays the same.
