# Dashboard

A web dashboard for one Linux server: see how it is doing, from any browser on your network or
VPN. It is one program that runs on any Linux with systemd.

Sign in with your Linux account, watch the server live, arrange the page your way, and start,
stop and restart what runs on it. It shows processor, memory, storage, temperature, network and
drives, with 30 days of history, and your containers, services, timers, pools, logs and waiting updates. It tells
you when something needs attention. Only real readings are shown. It is new: [docs/STATUS.md](docs/STATUS.md) says what was checked and what was not.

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
After a mistake the last good version stays on screen, with the line to correct. A tile can do something
when you click it, with `on_click`: open its big view, a service, another dashboard or a web page. The menu
of a dashboard saves it as a file, and adds one from a file. `mainlib schema` prints a JSON Schema for
text editors (also for `theme`, `settings`, `services` and `agents`), and `mainlib check-dashboard FILE` checks a file.

## Your services

Containers with a web page appear in the tile Your services by themselves, and a click opens the
page. Press `/` and type part of a name to do the same from the keyboard. To give a service a
better name, or to add one that is not a container, edit `/etc/mainlib/services.yaml`; the examples
in it explain how. A container can also say it itself, with the labels `mainlib.web` and
`mainlib.about`.

Everyone who may sign in sees which containers and services run. Logs follow the server's own
rules: those of services need the group `systemd-journal`, and those of
containers the group `docker`.

## Updates

The tile Updates, or the System tile, shows how many updates wait and which close a security hole. The
window behind it says in plain words what each package is and what changes, and whether the server has to
restart. It only shows them: you install them in a terminal, with the command it gives. What changes is
fetched from the makers of the package when you open it, so the server needs the internet for that.

## Doing things

Select a container, service or virtual machine to get its buttons. They can do what you can do in a terminal, and no
more: with a key on them they use sudo, which may ask for your password. What would interrupt
something asks first. The tile Actions holds the buttons you use most.

Virtual machines of libvirt start, shut down and reboot here too, and Console opens their text console. It
stays empty if the system inside has none, as Windows does. Members of the group `libvirt` need no password.

Pools can be scrubbed, and drives tested or sent to sleep. An update of a container's image is shown, but
installing it is up to you. The dashboard asks the places the images come from twice a day;
`check_images: false` in `/etc/mainlib/config.yaml` stops that.

The tile Custom script shows what a script of yours says. Lines such as `Load=0.4` become figures. It
runs as you, and only after you approved it on the page. A file or an agent cannot do that for you.

A Live tile shows what you send it: text, a number, progress, a table, a chart, or an agent at work with
its questions. Click the address at its bottom for the token and an example. Then anything can fill it:

```bash
curl -X PATCH https://SERVER:8443/api/tiles/backup -H "Authorization: Bearer $TILE_TOKEN" \
  -d '{"value": 41, "text": "Copying archive 5 of 12", "status": "running"}'
```

Press `T` for a terminal, or add one as a tile. It keeps running when you open another dashboard, and
ends when you close the page or sign out. `terminal: false` in `/etc/mainlib/config.yaml` turns off
terminals and scripts.

Who may sign in, terminals and the time until you are signed out are switches under your name, in
Security and sessions. They need sudo. In a terminal, `sudo mainlib set` does the same.

## Agents

Everything on the dashboard can also be done with short commands; press `C` to see and try them. To
let an AI agent use them, give it a key of its own:

```bash
sudo mainlib agent add NAME
```

On this server the agent runs `mainlib run help` with the key in `MAINLIB_KEY`, or `mainlib mcp` if it
speaks MCP. From elsewhere it sends the same commands to `/api/commands`. It can look at everything you
can see and change your dashboards, which you can undo. When it wants to do something to the server,
you get a request with Allow and Decline, and nothing happens before that. `/etc/mainlib/agents.yaml` can
give an agent less, or let it do single things such as `container.restart` alone.

## Plugins

Plugins add tabs and tiles. The dashboard works without any of them. They are in the `plugins`
folder of `dist`, and you add the ones you want:

```bash
sudo mainlib plugin add plugins/agent-tasks
```

It first says what the plugin does and which program it runs. After that, press `P` on the page to
switch it on or off or to remove it. `mainlib plugin help` shows how to choose who may use it. [docs/PLUGINS.md](docs/PLUGINS.md) explains how
to write one.

**Agents** (`agent-tasks`) runs AI agents on this server that keep working when you close the page.
It needs [Claude Code](https://code.claude.com/docs/en/setup) installed for each person who uses it,
and an Anthropic API key or a model on your own network. Both are set on the page, under More.

## How it is kept safe

- The part that faces the network has no root rights. It cannot read passwords or use Docker.
- A small root helper checks passwords with the server's own login rules. Only the web service
  can reach it, and it accepts a short fixed list of requests.
- A separate watcher looks at Docker, libvirt, storage pools and drives as root. It can only read, and
  cannot reach the network.
- Your own files are read and written by a process that runs as you, not by the web service. It
  ends when you sign out. Buttons and terminals run as you too, in a second process.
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

The typefaces are Hanken Grotesk and IBM Plex Mono, and as choices under Style also Archivo, Arimo,
Libre Franklin, IBM Plex Sans, B612 and Atkinson Hyperlegible. All are under the SIL Open Font License.
The licenses are beside them in `web/fonts/`.
