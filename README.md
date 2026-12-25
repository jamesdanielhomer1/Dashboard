# Dashboard

A web page that shows how your Linux server is doing and lets you control what runs on it, from any browser on
your network or VPN.

![The Overview: processor, memory and storage at the top, a chart, your services, and facts about the server](docs/overview.png)

- **See everything live.** Processor, memory, storage, temperature, network and drives, with history.
- **Control what runs.** Start, stop and restart containers, services and virtual machines. Read their logs, or
  open a terminal.
- **Hear about trouble.** The page points out a full disk, a failed service or a sick drive, and shows which updates wait.
- **Arrange it your way.** Drag tiles around, or edit simple YAML files. Everyone has their own dashboards.
- **Let AI agents help.** They use the same dashboard, and ask you before they change anything on the server.

It is one program, for one server, and you sign in with your normal Linux name and password. It shows only real
readings: what your server does not have is left out.

> [!WARNING]
> This is new. It was tried in containers and on a virtual server, not yet on a physical one, and nobody has
> reviewed the parts that run as root. Keep it reachable from the server itself until someone has, and never open
> it to the internet. [Status](docs/STATUS.md) lists what was checked and what was not.

## Install

**The server** needs a Linux with systemd and glibc 2.31 or newer. It was tried on Ubuntu 24.04 and 26.04, Debian 13,
Fedora 45, Red Hat 9, AlmaLinux 9 and Arch.
**The computer you build on** needs [Git](https://git-scm.com), [Rust](https://rustup.rs) and
[Docker](https://docs.docker.com/engine/install/), and the same type of processor. It can be the server itself.

1. Download the code and build it. This makes a folder called `dist`.

   ```bash
   git clone https://github.com/jamesdanielhomer1/Dashboard.git
   cd Dashboard
   bash install/build.sh
   ```

2. Copy `dist` to the server, with your own name and the server's address. Skip this if you built it there.

   ```bash
   scp -r dist alex@SERVER:
   ```

3. On the server, install it.

   ```bash
   cd dist
   sudo ./install.sh
   ```

4. On your own computer, connect to it and leave this running. Then open <https://localhost:8443> and sign in with
   your Linux name and password.

   ```bash
   ssh -L 8443:127.0.0.1:8443 alex@SERVER
   ```

Your browser warns about the certificate the first time, because the server made it itself.
[Installing](docs/INSTALL.md) explains how to check it, open the dashboard on your network, let others sign in,
update, and remove it.

## First steps

1. **Look around.** The tabs at the top are seven ready-made dashboards. Click a container or service to see its
   details, its log and its buttons.
2. **Find something.** Press `Ctrl K` and type a name. Enter opens the web page of a service.
3. **Change the page.** Press `E` to move, resize, add and remove tiles, and `Ctrl S` to save.
4. **See all the keys.** Press `?`.

[Using the dashboard](docs/GUIDE.md) explains the rest.

## Plugins

Plugins add a tab and tiles. The dashboard works without them, and you add only the ones you want. Each is a folder
in `dist/plugins`:

| Plugin | What it does | Add it with, inside `dist` | It also needs |
| --- | --- | --- | --- |
| Agents | AI agents that work on this server and keep going when you close the page | `sudo mainlib plugin add plugins/agent-tasks` | [Claude Code](https://code.claude.com/docs/en/setup), and an Anthropic API key or a model on your own network |
| Workflow | Steps that run one after another, by hand or on a schedule, with your approval where you want it | `sudo mainlib plugin add plugins/workflow` | Agents for AI steps, Blender for renders |
| Blender | Change and render Blender projects on a server without a screen | `sudo mainlib plugin add plugins/blender` | Blender 4.2 or newer; `sudo mainlib-blender get` fetches it |

## Documents

| Read this | When you want to |
| --- | --- |
| [Installing](docs/INSTALL.md) | Install, open it on your network, update, remove, or solve a problem |
| [Using the dashboard](docs/GUIDE.md) | Know what each tile does, change your dashboards, or give an agent access |
| [How it is kept safe](docs/SECURITY.md) | Know what runs as root and who can do what |
| [Status](docs/STATUS.md) | Know what works, what was tested and what was not |
| [Writing a plugin](docs/PLUGINS.md) | Add your own tab or tiles |
| [Guide for changing the code](AGENTS.md) | Work on the dashboard itself. `bash scripts/check.sh` runs every check |

The typefaces are Hanken Grotesk and IBM Plex Mono, and as choices under Style also Archivo, Arimo, Libre Franklin,
IBM Plex Sans, B612 and Atkinson Hyperlegible. All are under the SIL Open Font License. The licenses are beside them
in `web/fonts/`.
