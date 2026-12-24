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

**The Workflow plugin.** Workflows as YAML files, a canvas to edit them, and a program that runs them
with approvals, limits, schedules and alerts. Its README lists what is not there yet.

## Next

Milestone 4: containers, services, storage health, logs, Your services, and search.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04, Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Milestone 3 in a real browser: moving, splitting, resizing, tabs, undo, YAML with mistakes, a file
  changed elsewhere while editing, a stopped session process, only the keyboard, and phone width.
- The Workflow plugin in a real browser, inside the dashboard: building, running, approving, undo,
  YAML with mistakes, a file changed by hand meanwhile, both themes, and 1440, 1024 and 390 wide.
- Workflow steps on a real Docker container: logs, tests, restart, health check, update, and an
  alert when it stops.
- Memory matched `free`, and storage matches `df` (a test compares it).

## Not checked

- Workflow steps against real system services or ZFS, only against stand-ins. AI steps ran through
  the real Agents program, but with a stand-in for Claude's program.
- Temperature against `sensors`, and processor use against `top`.
- ZFS on a real pool. A test covers the adding up.
- A real server. Everything ran in containers.
- A review of the root helper by a person. Do this before opening the dashboard to a network.

## Decisions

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
