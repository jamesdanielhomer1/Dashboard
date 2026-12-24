# Agents, for whoever changes it

A plugin of the dashboard. Read the `AGENTS.md` of the repository first, and `docs/PLUGINS.md` for
what the dashboard gives a plugin. The page is called Agents. Its id is `agent-tasks`.

## How it works

One program for each person, `mainlib-agents`, runs as that person. For each message it starts
Claude's own program (`claude -p`), reads its JSON lines and resumes the same conversation the next
time. The agent reports its plan and asks for permission through a small tool server, which is the
same program started as `mainlib-agents mcp` and talks to it over a socket.

What it keeps is in `~/.local/state/mainlib/agent-tasks/`: `agents/` (a record and a log for each),
`chats/`, `trees/` (each agent's own copy of a project), `steps/` (results for Workflow), `key` and
`trusted.json`. Local models are in `~/.config/mainlib/agents.yaml`.

## Where things are

| File | What is in it |
| --- | --- |
| `src/settings.rs` | Models, limits, waiting times, and what agents are told about the page. Start here |
| `src/record.rs` | What is known about an agent, and the rules for plan, queue and permissions |
| `src/office.rs` | All agents of a person: start, stop, queue, merge, chats |
| `src/run.rs` | One run of Claude's program, questions and permissions |
| `src/stream.rs` | Reads Claude's JSON lines and puts tools in plain words |
| `src/claude.rs` | Finds Claude's program and starts it with the right options |
| `src/tools.rs` | The tools an agent reports with |
| `src/git.rs` | Copies, commits, changes and merging |
| `src/local.rs` | Local models, and the check that their address is on an own network |
| `src/api.rs`, `commands.rs` | Requests of the page, and the same as text commands |
| `src/step.rs` | `mainlib-agents step`: one AI step for the Workflow plugin |
| `src/files.rs` | Saving and reading |
| `src/whole_tests.rs` | Whole runs with a stand-in for Claude's program |
| `web/app.js` | The page. Its first lines list the other files |

## Rules

- **Only people answer, allow, merge, skip, reorder, stop and continue.** The list is `ONLY_PEOPLE`
  in `api.rs`. A new request that decides for a person goes in it.
- **The key never leaves.** It is not in an answer, a log, the environment or an argument.
- **Nothing from a project folder runs before the person trusts it.** See `claude.rs`.
- **A merge is all or nothing**, and only for an agent that has stopped.
- **A step for Workflow never runs twice.** If it is not sure, it says `unknown`.
- **No sample data.** What an agent did not report is left out.

## Recipes

**Change a model or a limit.** `settings.rs`.

**Add something the page can do.** Add it to `act()` or `get()` in `api.rs`, to `COMMANDS` in
`commands.rs`, and to `ACTIONS` in `web/app.js`. A button names it with `data-do`.

**Try the page.** `cargo build`, then `mainlib web` with `--plugins` as in `docs/PLUGINS.md`.

**Test.** `cargo test -p mainlib-agents` and `node --test 'plugins/agent-tasks/web/*.test.js'`.
The tests never start the real Claude program or reach the internet.
