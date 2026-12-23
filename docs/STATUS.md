# Status

Update this file when a milestone changes. The plan is in `PLAN.md`.

## Done

**Milestone 1, sign-in.** Installer, web service without special rights, root helper with two
requests (check a password, keep a copy of the settings), settings file, action log.

**Milestone 2, live readings.** Processor, memory, load, temperature, network, drives and
storage, each from its own source. Number and chart tiles, 24 hours of history. The layout of the
Overview is still fixed in `web/settings.js`; milestone 3 moves it to YAML.

## Next

Milestone 3: the layout editor, and dashboards and themes as YAML files.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04, Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Memory matched `free`, and storage matches `df` (a test compares it).

## Not checked

- Temperature against `sensors`, and processor use against `top`.
- ZFS on a real pool. A test covers the adding up.
- A real server. Everything ran in containers.
- A review of the root helper by a person. Do this before opening the dashboard to a network.

## Decisions

- **aws-lc-rs for encryption**, because the older choice, ring, is no longer recommended by
  rustls and has no post-quantum key exchange.
- **Ports below 1024 are refused.** Opening them would need an extra right for the web service.
- **A clock that is set back starts the hour of live readings again**, because times must grow.
- **SQLite stores minute averages only.** The last hour of full readings lives in memory.
