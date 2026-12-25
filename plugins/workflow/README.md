# Workflow plugin

Connected cards that the server runs in order: steps for AI, steps for a person, and steps that work
on the server. Each workflow is one YAML file of the person who made it, changed on a canvas, as
text, or with commands. `docs/PLUGINS.md` explains how a plugin talks to the dashboard.

## Try it

```bash
bash install/build.sh
sudo mainlib plugin add dist/plugins/workflow --for alex
cargo test -p mainlib-workflow            # the program
node --test plugins/workflow/web/*.test.js  # the rules of the page
mainlib-workflow check FILE               # is a file right
mainlib-workflow schema                   # what a file may contain
```

## Where things are

| File | What it is for |
| --- | --- |
| `src/cards.rs` | Every card type, setting and control. The page, the check and the commands use it |
| `src/workflow.rs` | Reads a file, and says which line is wrong |
| `src/rewrite.rs` | Puts a change into a file and keeps its comments |
| `src/order.rs`, `place.rs` | In which order cards run, and where they go on the canvas |
| `src/advice.rs` | Suggestions and loose ends. Fixed rules, not AI |
| `src/run.rs` | What a run does next, as plain data without a clock or a server |
| `src/engine.rs` | Starts steps, saves every change first, and looks after schedules and alerts |
| `src/steps.rs` | What each step does on the server |
| `src/store.rs`, `files.rs` | The database of runs, and the files |
| `src/requests.rs`, `commands.rs` | What the page and agents can ask |
| `web/state.js` | What the page knows: saving, undo, runs |
| `web/canvas.js`, `details.js`, `activity.js`, `top.js`, `yaml.js` | The parts of the page |
| `web/model.js` | The rules of the page without the page. Tested in `web/model.test.js` |

**Add a card type.** Add it to `TYPES` in `cards.rs`, with its settings. If it is a step, add what it does
to `steps.rs`. Give it an icon in `web/icons.js`. Nothing else has to change.

## A workflow file

In `~/.config/mainlib/workflows/`. Everything except `name` and the `type` of a card can be left out.

```yaml
name: Nightly clean-up
cards:
  - id: every-night
    type: sched
    settings: {time: "03:00", days: [mon, thu]}
    to: [allow]
  - {id: allow, type: approve, name: Allow the clean-up, who: alex, to: [clean]}
  - id: clean
    type: command
    settings: {command: docker image prune -f, minutes: 5}
    controls: [Time limit]
```

## Rules of a run

- It works on a copy of the workflow from when it started, with the rights of the person whose
  program this is. It never uses sudo, so a step that needs root fails and says so.
- A step starts when everything before it is done. What comes before it is its input: for a
  command on standard input, never as part of the command.
- AI steps only read, except "Write code", which may change files in the folder on its card.
- If a step fails or is declined, nothing after it runs. Other branches finish.
- After a restart it goes on. A step that was changing something at that moment is marked
  "Not known" and asks a person. It is never repeated by itself.
- A line back makes a loop, which needs a retry limit. The check at its end decides.
- The same workflow never runs twice at once. One more can wait.
- Turning on a schedule or alert keeps the version of that moment. A later change only counts once a
  person turns it on again.
- Runs are deleted after 90 days, unless a card has "Keep a record".

## Agents

Agents send commands; `help` lists them, and every answer is JSON. A card that an agent changed carries its
name until a person changes it. Only a person can answer a step, turn on a schedule, or start a
workflow that changes the server or that an agent changed.

An agent that works as the person can also edit the files by hand. The page shows that within a few
seconds. Check the file first with `mainlib-workflow check`.

## Not there yet

- AI steps need the Agents plugin, and render needs the Blender plugin. Their cards say so if it is not there.
- AI steps cannot run commands.
- Chat, webhooks, and searching by meaning (embed).
- The controls Role-based access, Local network only and Dry run first. A run with one is refused.
- Steps that need the root helper, such as restarting a system service without rights to it.

Some steps need a right that an administrator gives the person: reading system logs (the group
`systemd-journal`), Docker (the group `docker`, which is as good as root), and snapshots
(`zfs allow alex snapshot,mount tank/files`). Without it the step fails and says so.
