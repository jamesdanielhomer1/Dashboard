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

## Next

Milestone 5: actions, sudo, terminal, commands and agent keys.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04, Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Milestone 3 in a real browser: moving, splitting, resizing, tabs, undo, YAML with mistakes, a file
  changed elsewhere while editing, a stopped session process, only the keyboard, and phone width.
- Milestone 4 with a real Docker: a container stopped elsewhere showed as stopped within 2 seconds,
  and typing its name and Enter opened its page. Broken on purpose, one at a time: Docker, the
  watcher, a service, `services.yaml`, and a log without the right to read it.
- Memory matched `free`, and storage matches `df` (a test compares it).

## Not checked

- Temperature against `sensors`, and processor use against `top`.
- Pools and drives on real hardware: ZFS, Btrfs, RAID and `smartctl`. Tests cover what they print.
- A real server. Everything ran in containers.
- A review of the root helper and the watcher by a person. Do this before opening the dashboard to a network.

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
- **No libraries for Docker and systemd.** The watcher speaks to Docker's socket itself, and
  services come from `systemctl`, which every version of systemd answers the same way.
- **The watcher is apart from the helper.** One checks passwords, the other looks at things every few
  seconds, and neither needs the rights of the other.
- **Container logs are only for people who can read them anyway**: root and the group docker. The
  journal checks the person itself.
- **A Docker that someone stopped is left alone.** Connecting to its socket would start it again.
- **Certificates of services are not checked** when asking whether a page answers. Most home
  servers make their own, and nothing secret is sent.
- **SQLite stores minute averages only.** The last hour of full readings lives in memory.
