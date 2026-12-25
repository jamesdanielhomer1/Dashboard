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

**Milestone 4, what runs on the server.** Containers, services, timers, pools and drives, each from
its own source. Logs, line by line as they are written. Your services with links to their pages,
from containers and from `services.yaml`. Search, which opens a service's page with Enter.

**Milestone 5, doing things.** Buttons that start, stop and restart containers and services, run timers,
and restart or shut down the server, through sudo where the person's own rights are not enough. A
terminal. Commands for people and agents, agent keys, requests with Allow and Decline, and Undo for
what agents change on dashboards.

**Milestone 6, finishing.** The Updates screen: what waits, in the words of each package, which ones close
a security hole, what changes, and whether a restart is needed. It only shows them. Works with apt, dnf
and pacman. Gauges, other units, a click action for each tile, and dashboards as files to download and add.

**The look of the mock-up, second part.** Tables that sort, with buttons and a menu in each row. Details
with small lines, the Action log with a filter, all the hotkeys. Style, security, plugins and commands
open in a panel beside the tiles. The account menu says what you may do. Who may sign in, terminals, the
time until signing out and plugins have switches that run `mainlib set` and `mainlib plugin` with sudo.

**The look of the mock-up, third part.** Tiles for processes, shares, graphics cards, a UPS, usage by day and
states over time, with 30 days of history. Scrubs of pools, tests and sleep of drives, and what SMART says.
Whether a container's image has a newer version. A tile that shows what a script of the person says.

**The look of the mock-up, fourth part.** Alerts: a processor that stays busy, heat, a file system that fills
up, containers and services that end with an error, trouble with pools and drives, a UPS on battery. Everyone
has their own switches and limits, and says for themselves what they have seen. Charts mark what happened.
Alerts are only shown on the page, nothing sends them on.

**The look of the mock-up, fifth part.** Live tiles, which anything with a web request can fill: text, numbers,
progress, lists, tables, charts, logs, custom HTML, and an agent at work with its questions. Each has its own
token. A tile can also ask a web address or run a script of its person, while someone looks at it.

**The look of the mock-up, sixth part.** Virtual machines of libvirt: state, processor, memory, address, and
their text console. They start, shut down, reboot and stop by force. A service in `services.yaml` can be in one.

**Plugins.** A plugin adds a tab and tiles from its own page and program, and nothing in the
dashboard depends on one. `sudo mainlib plugin add` puts one on the server. `PLUGINS.md` explains it.

**Agents, the first plugin.** Agents that keep working when the page is closed: a plan, questions
and permissions, a queue, a branch for each agent, past chats, Claude's models and local ones. It
is in `plugins/agent-tasks/`.

**The Blender plugin.** Blender without a display: a 3D view to move and change objects, scripts, a
render queue and undo. Each job runs locked away from the person's other files and the network. Its
`AGENTS.md` explains it.

**The Workflow plugin.** Workflows as YAML files, a canvas to edit them, and a program that runs them
with approvals, limits, schedules and alerts. Its README lists what is not there yet.

**The look of the mock-up, first part.** Seven dashboards to start with, in the order of the mock-up. The
top bar, menus, the number, services, system and log tiles, phone preview and wall display. A person who
never changed one of the seven gets newer versions of it with the program. Who had only the Overview keeps
it and adds the others with "Put back what came with the program" in the menu behind the plus.

## Next

A comparison with the mock-up, page by page, and a list of what stays different.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04 and 26.04 (24.04 also with a plugin), Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Milestone 3 in a real browser: moving, splitting, resizing, tabs, undo, YAML with mistakes, a file
  changed elsewhere while editing, a stopped session process, only the keyboard, and phone width.
- Milestone 4 with a real Docker: a container stopped elsewhere showed as stopped within 2 seconds,
  and typing its name and Enter opened its page. Broken on purpose, one at a time: Docker, the
  watcher, a service, `services.yaml`, and a log without the right to read it.
- Milestone 5 with a real Docker, sudo and systemd: two clicks ran one restart, also when both came at
  the same moment. A person without rights was refused by the server. A request of an agent did
  nothing until someone pressed Allow. The terminal with `vi` and `htop`, 60,000 long lines at once, a
  shell inside a container, and phone width. Restarting with a wrong and then the right password also on
  Ubuntu 26.04, which has another program for sudo.
- The Workflow plugin in a real browser, inside the dashboard: building, running, approving, undo,
  YAML with mistakes, a file changed by hand meanwhile, both themes, and 1440, 1024 and 390 wide.
- Workflow steps on a real Docker container: logs, tests, restart, health check, update, and an
  alert when it stops.
- Both plugins installed on a virtual Ubuntu 24.04 with its own kernel: system services and a
  person's own, their logs and alerts, a ZFS snapshot, a schedule, and a power cut during a run.
- The Blender plugin with the real Blender 5.3.1 and its locked-away service, in containers with
  Ubuntu 22.04, 24.04 and 26.04, AlmaLinux 9 and Fedora 43: a new project, a render, and a script
  that tried to reach the home folder, the network, other programs and root, and could not.
- The same on Ubuntu 24.04 in a real browser: editing, scripts, animation, undo, 3,000 objects, both
  themes, phone width, and a workflow that renders. Also the program killed during a render, a script
  without an end, too little memory, a crash of Blender and a broken file.
- Workflow's AI steps through the Agents plugin and Claude's own program with a small local model
  (Qwen2.5 1.5B in llama.cpp): a summary, and a step that wrote a file.
- Memory matched `free`, processor use matched `top`, and storage matches `df` (a test compares it).
- On a virtual server with Ubuntu 26.04 and seven disks: a ZFS mirror, a RAID and a Btrfs pair, each with
  a drive taken away and brought back, a repair, damaged data, and a restart. Drive health and temperature
  matched `smartctl`. The updates matched `apt`, before and after installing some. A new Linux version
  asked for a restart, and no longer did after it.
- Updates with dnf 4 inside the installed service on Red Hat 9, and with dnf 5 under the same locks.
- One part taken away at a time: the watcher, the root helper, `apt-get`, good settings, and the web
  service itself. Only what needed it was missing, and it came back by itself.
- Pools and drives on that virtual server: starting, pausing and cancelling a scrub of ZFS and of a RAID, a
  short drive test, sleep and waking up.
- With nobody looking, the web service used 0.2% of one core and 15 MB.
- Plugins in a real browser: what the sandbox stops, a plugin switched off while it is open, a
  tile, and only the keyboard.
- Agents with Claude's own program (2.1.358) against a stand-in for the model: from a task to a
  merged branch, questions, a permission left open for five minutes, stopping, the queue, and a
  restart in the middle of work. In light, dark and phone width.
- An agent with a real local model (Qwen3 4B in llama.cpp, without a graphics card): it read a file
  and wrote another in its own copy, very slowly. It made no plan and did not end by itself, so
  use a larger model. Qwen2.5 1.5B was turned down, because it could not use a tool.

## Not checked

- Blender on a graphics card, `mainlib-blender get` against the real download site, and any Blender
  other than 5.3.1. The oldest it accepts is 4.2.
- An agent with one of Claude's models. That needs a key.
- Temperature of the processor against `sensors`. Virtual servers have none.
- Pools and drives on real hardware. The disks above were virtual.
- Virtual machines with a whole system in them. The three that were tried only had their firmware running.
- The address of a virtual machine that is on the network of the house, and not behind the server. It is only
  known after the server spoke with it.
- A program inside a container that ignores Ctrl+C and Ctrl+D, such as an editor, keeps running there when
  its terminal is closed. Docker offers no way to end it without asking for the rights again.
- A real server. Everything ran in containers and one virtual server.
- A review of the root helper and the watcher by a person. Do this before opening the dashboard to a network.

## Decisions

- **A script runs only after its person approved exactly this text**, on the page. So a dashboard from someone
  else, or from an agent, cannot run anything.
- **The registries of images are asked for the newest version and told nothing but the name of the image.**
  Private ones that need a password are left out.
- **An update of an image is only shown.** How a container was made is not known here, so making it again could lose
  something.
- **Who uses an NFS share is only known while a file is open**, because the server keeps no list.
- **The Updates screen changes nothing**, not even the lists: it shows the command to type. So there is no
  button to check again. It looks at the lists that the server fetched itself.
- **What changes with a package comes from the internet**, from the servers of its makers, and only when
  someone opens it. Arch publishes no such notes, and does not mark which updates are for security.
- **Limits in a dashboard file stay in the usual unit** of a reading, whichever unit the tile shows.
- **Slow commands get more time and are used less.** After a look that took long the services rest for a
  multiple of it, so a slow server is not kept busy by its dashboard.

- **A terminal tile starts its shell when you click it.** There is room for 20, and each one is logged.
- **A dashboard cannot have a button for people, settings or plugins**, because someone else can have written
  the file and given the button another name.
- **A plugin is added from a folder on this server, by a person with sudo**, in a terminal or on the page. The
  page shows what it asks for first, and what was read is what is added. It is never fetched from a web address.
- **One agents program for each person**, running as them. It starts Claude's own program once
  for each message, which is how Anthropic documents using it from other languages.
- **The API key goes to Claude's program through a file**, not its environment, where every
  command that an agent runs could read it.
- **A permission waits in the run for ten minutes.** After that the run ends, and the answer
  starts a new one. So an answer can also come days later.
- **An agent goes on by itself after a restart**, but not twice within ten minutes.
- **Blender's jobs run as the person, but locked away**, instead of as a user of their own, so that
  projects stay ordinary files of the person. A job works on a copy.
- **Scripts of agents in Blender wait for a person** unless the settings say otherwise.
- **An agent key does not reach plugins yet.** Such an agent can use the dashboard, but not the page Agents.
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
- **No libraries for Docker and systemd.** The watcher speaks to Docker's socket itself, and
  services come from `systemctl`, which every version of systemd answers the same way.
- **The watcher is apart from the helper.** One checks passwords, the other looks at things every few
  seconds, and neither needs the rights of the other.
- **Actions run in a process of their own, apart from the session process.** That one is locked down as it
  only needs files, and sudo and a shell cannot work under those locks.
- **Nothing runs twice.** Each click has its own id, one thing can only have one action at a time, and what
  counts is how the thing is afterwards, read again, not that the command ended well.
- **sudo decides, not the dashboard.** The password goes straight to it and is not kept. sudo may
  remember it for some minutes, as in a terminal, but never for an agent that acts alone.
- **Agents start with the right to ask.** They change dashboards at once, because that can be taken back.
  Restarting and shutting down the server always waits for a person, whatever `agents.yaml` says.
- **Requests, changes and notes are kept in memory only.** After a restart an agent asks again. The action
  log keeps what was done.
- **The terminal is on** for everyone who may sign in, because they have the same over SSH. `terminal: false`
  switches it off. The log says when one was opened and closed, never what was typed.
- **Our own screen for the terminal and our own MCP**, because both are small here and need no library.
- **Container logs are only for people who can read them anyway**: root and the group docker. The
  journal checks the person itself.
- **A Docker that someone stopped is left alone.** Connecting to its socket would start it again.
- **Certificates of services are not checked** when asking whether a page answers. Most home
  servers make their own, and nothing secret is sent.
- **SQLite stores minute averages only.** The last hour of full readings lives in memory.
