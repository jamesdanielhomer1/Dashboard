# Dashboard

A web dashboard for one Linux server: see how it is doing, from any browser on your network or
VPN. It is one program that runs on any Linux with systemd.

It is in development. Today you can sign in with your Linux account, watch the server live
and arrange the page your way. It shows processor, memory, storage, temperature, network and
drives, with 24 hours of history. Only real readings are shown. What comes next is in
[docs/PLAN.md](docs/PLAN.md).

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

## Plugins

Plugins add tabs and tiles. The dashboard works without any of them. They are in the `plugins`
folder of `dist`, and you add the ones you want:

```bash
sudo mainlib plugin add plugins/agent-tasks
```

It first says what the plugin does and which program it runs. `mainlib plugin help` shows how to
switch one off, choose who may use it, or remove it. [docs/PLUGINS.md](docs/PLUGINS.md) explains how
to write one.

**Agents** (`agent-tasks`) runs AI agents on this server that keep working when you close the page.
It needs [Claude Code](https://code.claude.com/docs/en/setup) installed for each person who uses it,
and an Anthropic API key or a model on your own network. Both are set on the page, under More.

## How it is kept safe

- The part that faces the network has no root rights. It cannot read passwords or use Docker.
- A small root helper checks passwords with the server's own login rules. Only the web service
  can reach it, and it accepts a short fixed list of requests.
- Your own files are read and written by a process that runs as you, not by the web service. It
  ends when you sign out.
- The program of a plugin runs as you too, never as root. Its page runs in a sandbox that cannot reach
  the rest of the dashboard.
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
