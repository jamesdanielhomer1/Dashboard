# Status

Update this file when a milestone changes. The plan is in `PLAN.md`.

## Done

**Milestone 1, sign-in.** Installer, web service without special rights, root helper with two
requests (check a password, keep a copy of the settings), settings file, action log.

**Milestone 2, live readings.** Processor, memory, load, temperature, network, drives and
storage, each from its own source. Number and chart tiles, 24 hours of history.

**Milestone 3, your own dashboards.** Dashboards and themes are YAML files in the person's home
folder. The page edits them by dragging, with forms, or as text. A session process that runs as
the person reads and writes them.

**Plugins.** A plugin adds a tab and tiles from its own page and program, and nothing in the
dashboard depends on one. `sudo mainlib plugin add` puts one on the server. `PLUGINS.md` explains it.

**Agents, the first plugin.** Agents that keep working when the page is closed: a plan, questions
and permissions, a queue, a branch for each agent, past chats, Claude's models and local ones. It
is in `plugins/agent-tasks/`.

**The Workflow plugin.** Workflows as YAML files, a canvas to edit them, and a program that runs them
with approvals, limits, schedules and alerts. Its README lists what is not there yet.

**The Blender plugin.** Blender without a display: a 3D view to move and change objects, scripts, a
render queue and undo. Each job runs locked away from the person's other files and the network. Its
`AGENTS.md` explains it.

## Next

Milestone 4: containers, services, storage health, logs, Your services, and search.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04, also with a plugin, and before that on Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Milestone 3 in a real browser: moving, splitting, resizing, tabs, undo, YAML with mistakes, a file
  changed elsewhere while editing, a stopped session process, only the keyboard, and phone width.
- The Workflow plugin in a real browser, inside the dashboard: building, running, approving, undo,
  YAML with mistakes, a file changed by hand meanwhile, both themes, and 1440, 1024 and 390 wide.
- Workflow steps on a real Docker container: logs, tests, restart, health check, update, and an
  alert when it stops.
- Both plugins installed on a virtual Ubuntu 24.04 with its own kernel: system services and a
  person's own, their logs and alerts, a ZFS snapshot, a schedule, and a power cut during a run.
- Workflow's AI steps through the Agents plugin and Claude's own program with a small local model
  (Qwen2.5 1.5B in llama.cpp): a summary, and a step that wrote a file.
- The Blender plugin with the real Blender 5.3.1 and its locked-away service, in containers with
  Ubuntu 22.04, 24.04 and 26.04, AlmaLinux 9 and Fedora 43: a new project, a render, and a script
  that tried to reach the home folder, the network, other programs and root, and could not.
- The same on Ubuntu 24.04 in a real browser: editing, scripts, animation, undo, 3,000 objects, both
  themes, phone width, and a workflow that renders. Also the program killed during a render, a script
  without an end, too little memory, a crash of Blender and a broken file.
- Memory matched `free`, and storage matches `df` (a test compares it).
- Plugins in a real browser: what the sandbox stops, a plugin switched off while it is open, a
  tile, and only the keyboard.
- Agents with Claude's own program (2.1.358) against a stand-in for the model: from a task to a
  merged branch, questions, a permission left open for five minutes, stopping, the queue, and a
  restart in the middle of work. In light, dark and phone width.
- An agent with a real local model (Qwen3 4B in llama.cpp, without a graphics card): it read a file
  and wrote another in its own copy, very slowly. It made no plan and did not end by itself, so
  use a larger model. Qwen2.5 1.5B was turned down, because it could not use a tool.

## Not checked

- An agent with one of Claude's models. That needs a key.
- Blender on a graphics card, `mainlib-blender get` against the real download site, and any Blender
  other than 5.3.1. The oldest it accepts is 4.2.
- Temperature against `sensors`, and processor use against `top`.
- ZFS on a real pool. A test covers the adding up.
- A real server. Everything ran in containers.
- A review of the root helper by a person. Do this before opening the dashboard to a network.

## Decisions

- **A plugin is added in a terminal with sudo**, not on the page, because it installs a program.
- **One agents program for each person**, running as them. It starts Claude's own program once
  for each message, which is how Anthropic documents using it from other languages.
- **The API key goes to Claude's program through a file**, not its environment, where every
  command that an agent runs could read it.
- **A permission waits in the run for ten minutes.** After that the run ends, and the answer
  starts a new one. So an answer can also come days later.
- **An agent goes on by itself after a restart**, but not twice within ten minutes.
- **An agent cannot use the page's commands from outside yet.** Keys for agents are milestone 5.
- **Blender's jobs run as the person, but locked away**, instead of as a user of their own, so that
  projects stay ordinary files of the person. A job works on a copy.
- **Scripts of agents in Blender wait for a person** unless the settings say otherwise.
- **aws-lc-rs for encryption**, because the older choice, ring, is no longer recommended by
  rustls and has no post-quantum key exchange.
- **Ports below 1024 are refused.** Opening them would need an extra right for the web service.
- **A clock that is set back starts the hour of live readings again**, because times must grow.
- **One session process for each person**, started by the root helper at sign-in and stopped at
  sign-out. The web service cannot read home folders, and does not get to.
- **Resizing only works in edit mode**, so nothing moves by accident.
- **yaml-edit changes single values, and our own code moves tiles**, because moving a tile together
  with its comments is more than the library does. Both are read again before saving, and
  refused if they do not say exactly what was asked for.
- **SQLite stores minute averages only.** The last hour of full readings lives in memory.
