# Dashboard

A web dashboard for one Linux server: see how it is doing, from any browser on your network or
VPN. It is one program that runs on any Linux with systemd.

It is in development. Today you can sign in with your Linux account, watch the server live
and arrange the page your way. It shows processor, memory, storage, temperature, network and
drives, with 24 hours of history, and your containers, services, timers, pools and logs. Only
real readings are shown. What comes next is in [docs/PLAN.md](docs/PLAN.md).

## Install

Build it on a computer with [Rust](https://rustup.rs) and Docker:

```bash
bash install/build.sh
```

Copy the `dist` folder to the server. There, inside that folder:

```bash
sudo ./install.sh
```

You may then sign in with your own Linux name and password. Nobody else can until you add them
to `/etc/mainlib/config.yaml`. The dashboard opens on the server only; the installer prints how
to reach it through SSH. To open it on your network or VPN too, give this server's address:

```bash
sudo ./install.sh --listen 192.0.2.10:8443
```

Run the installer again to update. `sudo ./install.sh --remove` takes it off.

## Make it your own

Choose Edit on the page to move, resize, add and set up tiles. Everyone has their own dashboards
and themes. They are YAML files in `~/.config/mainlib/`, so you can also change them with a text
editor, copy them to another server, or let an agent do it:

```yaml
version: 1
name: Overview
layout:
  columns:
    - type: stat
      metric: cpu
      warning: 60
    - type: chart
      size: 3
      metrics: [rx, tx]
      history: 1 hour
```

The page follows the file within a few seconds, and your comments stay when you edit on the page.
After a mistake the last good version stays on screen, with the line to correct. `mainlib schema`
prints a JSON Schema for text editors, and `mainlib check-dashboard FILE` checks a file.

## Your services

Containers with a web page appear in the tile Your services by themselves, and a click opens the
page. Press `/` and type part of a name to do the same from the keyboard. To give a service a
better name, or to add one that is not a container, edit `/etc/mainlib/services.yaml`; the examples
in it explain how. A container can also say it itself, with the labels `mainlib.web` and
`mainlib.about`.

Everyone who may sign in sees which containers and services run. Logs follow the server's own
rules: those of services need the group `systemd-journal`, and those of
containers the group `docker`.

## How it is kept safe

- The part that faces the network has no root rights. It cannot read passwords or use Docker.
- A small root helper checks passwords with the server's own login rules. Only the web service
  can reach it, and it accepts a short fixed list of requests.
- A separate watcher looks at Docker, storage pools and drives as root. It can only read, and
  cannot reach the network.
- Your own files are read and written by a process that runs as you, not by the web service. It
  ends when you sign out.
- Five wrong passwords lock that name and address for 30 seconds, then longer each time.
- Requests that another website makes for you are refused.
- Sessions end after 15 minutes without activity, and you can sign out everywhere.

## If something fails

One failure does not take the rest down. A tile shows its own error, a mistake in the settings
leaves the last working ones in use, and the page reconnects by itself. The details are in
`journalctl -u 'mainlib*'`.

## Changing the code

Start with [AGENTS.md](AGENTS.md). `bash scripts/check.sh` runs every check.

The typeface is Hanken Grotesk, under the [SIL Open Font License](web/fonts/LICENSE.txt).
