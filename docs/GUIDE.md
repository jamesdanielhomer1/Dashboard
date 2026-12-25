# Using the dashboard

- [The page](#the-page)
- [Change your dashboards](#change-your-dashboards)
- [Every tile](#every-tile)
- [Dashboards as files](#dashboards-as-files)
- [Your services](#your-services)
- [Doing things](#doing-things)
- [Logs](#logs)
- [Updates](#updates)
- [Alerts](#alerts)
- [Live tiles](#live-tiles)
- [Scripts](#scripts)
- [AI agents](#ai-agents)
- [Plugins](#plugins)
- [Hotkeys](#hotkeys)

## The page

The **tabs** at the top are your dashboards. You start with seven: Overview, Live, Containers, Storage,
Services, Monitoring and Admin. The plus beside them makes a new one or adds a plugin.

Each box on a dashboard is a **tile**. Click a container, service or drive in one tile, and tiles such as Details
and Logs follow what you selected. A tile for something this server does not have, such as a graphics card, is left
out of the dashboards that you start with.

**Search** (`Ctrl K`) finds services, containers, tiles and commands. Enter on a service opens its web page if it
has one.

Search also switches the **view**: Automatic, Tiles, Phone preview, or Wall display for a screen that is always on.

## Change your dashboards

1. Press `E`, or click the pencil at the top.
2. Drag the title of a tile to move or swap it, and the gap between two tiles to resize them. The buttons on a tile
   split it, open its settings or remove it. Add tile offers every kind.
3. Press `Ctrl S` to save. `Ctrl Z` takes back a step.

Tiles can only be moved and resized while you edit. Nobody else sees your changes, because everyone has their own
dashboards. Style, which you find with `Ctrl K`, changes colours and fonts.

## Every tile

| Tile | `type` in a file | What it shows |
| --- | --- | --- |
| Number | `stat` | One reading as a large number with a scale |
| Gauge | `gauge` | One reading on a round scale |
| Chart | `chart` | Up to three readings, over 5 minutes to 30 days |
| Heat map | `heatmap` | One reading by day, over the last 12 months |
| State timeline | `timeline` | When containers, services or virtual machines ran, stopped or failed |
| System | `system` | Facts about this server |
| File systems | `filesystems` | Free space on each file system |
| Your services | `launcher` | The services you use, with links to their web pages |
| Containers | `containers` | Docker containers with their state, processor and memory |
| Services | `services` | What systemd runs, and what failed |
| Timers | `timers` | Work that starts at set times |
| Processes | `processes` | What runs, how busy it is, and a way to end it |
| Status | `status` | One small box for each container, service or virtual machine |
| Pools | `pools` | Health and space of ZFS, Btrfs and RAID |
| Drives | `drives` | Health, temperature and age of each drive |
| Shares | `shares` | Folders shared over SMB and NFS, and who uses them |
| Virtual machines | `vms` | Virtual machines of libvirt, with their address and console |
| Graphics card | `gpu` | Load, memory and power |
| UPS | `ups` | Battery, load and how long it lasts |
| Logs | `logs` | Lines of a log as they are written |
| Details | `detail` | Everything about what you selected in another tile |
| Actions | `actions` | Buttons that you choose |
| Custom script | `script` | What [your own script](#scripts) says |
| Live tile | `live` | What [something else sends](#live-tiles) |
| Terminal | `terminal` | A shell on this server, or inside a container |
| Updates | `updates` | Packages that can be updated |
| Alerts | `alerts` | What needs attention now |
| Action log | `audit` | Who did what, and when |

## Dashboards as files

Each dashboard is a YAML file in `~/.config/mainlib/dashboards/` on the server, and each theme one in
`~/.config/mainlib/themes/`. Change them with a text editor, or on the page with "Dashboard as YAML" in the search.
The menu of a dashboard also saves it as a file, and the plus adds one from a file.

This one has a number above a larger chart:

```yaml
version: 1
name: My server
layout:
  rows:
    - type: stat
      metric: cpu
      warning: 60
      on_click: zoom
    - type: chart
      size: 3
      metrics: [rx, tx]
      history: 1 hour
```

- `rows` puts tiles below each other, `columns` beside each other and `tabs` behind each other. They can be inside
  one another.
- `size` compares a tile with the ones beside it. Here the chart is three times as high.
- `title` gives any tile another name.
- `on_click` says what a click does: `zoom`, `terminal`, `updates`, `dashboard:storage`, `container:NAME`, an action
  such as `container.restart NAME`, or a web address.
- `only_when` hides a tile until it matters: `alerts`, `ups`, or a reading such as
  `{metric: temp, is: above, value: 70}`.

| Reading for `metric` | Name |
| --- | --- |
| Processor, load | `cpu`, `load` |
| Memory, storage | `memp`, `disk` |
| Temperature | `temp` |
| Network in, network out | `rx`, `tx` |
| Drives read, drives written | `rd`, `wr` |
| Graphics card, its temperature | `gpu`, `gput` |
| UPS battery, UPS load | `upsb`, `upsl` |

The page follows the file within a few seconds, and your comments stay when you edit on the page. After a mistake the
last good version stays on screen, with the line to correct.

To check a file, run `mainlib check-dashboard FILE`. For suggestions while you type, `mainlib schema` prints a JSON
Schema for your text editor, and `mainlib schema theme`, `settings`, `services` or `agents` one for those files.

## Your services

Containers with a web page appear in the tile Your services by themselves. To give one a better name, or to add
something that is not a container, edit `/etc/mainlib/services.yaml`:

```yaml
version: 1
services:
  - name: Photos
    about: Albums and backups
    container: photo-server
    web: 8080
  - name: Router
    web: https://router.example
```

The examples in that file show the rest. A container can also say it itself, with the labels `mainlib.web` and
`mainlib.about`. If you reach the dashboard through SSH, write whole addresses, because a port alone would point to
your own computer.

## Doing things

Select a container, service, virtual machine, pool or drive to get its buttons.

- They can do what you can do in a terminal, and no more. A button with a key on it uses sudo, which may ask for your
  password.
- What would interrupt something asks first.
- Pools can be scrubbed. Drives can be tested or sent to sleep.
- Virtual machines need no password if you are in the group `libvirt`. Their console stays empty if the system inside
  has no text console, as with Windows.
- The tile Actions holds the buttons that you use most.

Press `T` for a terminal. It keeps running when you open another dashboard, and ends when you close the page or
sign out.

## Logs

You see the logs that Linux lets you see. For more, an administrator can add you to a group:

| Logs of | Group | Command |
| --- | --- | --- |
| The system and its services | `systemd-journal` | `sudo usermod -aG systemd-journal NAME` |
| Containers | `docker`, which is as good as root | `sudo usermod -aG docker NAME` |

Sign out of the dashboard and in again after that.

## Updates

The tiles Updates and System show how many updates wait and which close a security hole. Open the list to read what
each package is, what changes, and whether the server has to restart. It works with apt, dnf and pacman.

The dashboard never installs them. It gives you the command to use in a terminal. A newer image of a container is
shown too, and installing it is also up to you.

## Alerts

The bell shows what needs attention: a processor or temperature that stays high, a file system that fills up, a
container or service that ended with an error, trouble with a pool or drive, and a UPS on battery. Everyone sets their
own limits in its panel.

Alerts are only shown on the page. Nothing is sent to your phone or by e-mail.

## Live tiles

A live tile shows what you send it: text, a number, progress, a table, a chart, a log or a checklist.

1. Add the tile Live tile, and save.
2. Click the address at its bottom. A panel shows its token, an example, and a button that copies the command.
3. Send updates from anything that can make a web request:

   ```bash
   curl -X PATCH https://SERVER:8443/api/tiles/backup -H "Authorization: Bearer $TILE_TOKEN" \
     -d '{"value": 41, "text": "Copying archive 5 of 12", "status": "running"}'
   ```

curl does not know the server's own certificate. Print it on the server with `sudo cat /etc/mainlib/tls/cert.pem`,
save it as `cert.pem` where you send from, and add `--cacert cert.pem` to the command. Use the server's name as `SERVER`, because an
address that you opened later is not in the certificate.

## Scripts

The tile Custom script runs a script of yours again and again and shows what it says. Lines such as `Load=0.4` become
figures. It runs as you, and only after you approved exactly that text on the page. A file or an agent cannot approve
it for you.

## AI agents

An agent can do everything on the dashboard with short commands. Press `C` to see and try them yourself.

1. On the server, give the agent a key. Keep it secret.

   ```bash
   sudo mainlib agent add NAME
   ```

2. Let the agent use it in one of these ways:

   | Where the agent is | What it uses |
   | --- | --- |
   | On this server | `mainlib run help`, with the key in `MAINLIB_KEY` |
   | On this server, and it speaks MCP | `mainlib mcp`, with the key in `MAINLIB_KEY` |
   | On another computer | `{"text": "help"}` sent to `https://SERVER:8443/api/commands`, with the headers `Authorization: Bearer KEY` and `Content-Type: application/json` |

When it wants to do something to the server, you get a request with Allow and Decline on the page, and nothing happens
before that. It changes your dashboards at once, and you can undo that.

Choose how much it may do with `--rights` when you add it, or later in `/etc/mainlib/agents.yaml`:

| Rights | What the agent may do |
| --- | --- |
| `look` | Only look |
| `ask` | Change your dashboards, and ask before anything happens to the server. This is the usual one |
| `change` | The same, but the actions that you list under `may`, such as `container.restart`, do not wait for you |

Restarting and shutting down the server always waits for you.

`sudo mainlib agent remove NAME` takes the key away. This is about agents that use the dashboard. To run agents
on this server, add the plugin Agents.

## Plugins

The [README](../README.md#plugins) lists them. `sudo mainlib plugin add FOLDER` first says what the plugin does, which
program it runs and what it may use, and then asks. After that:

| Command | What it does |
| --- | --- |
| `sudo mainlib plugin list` | Shows which ones are here |
| `sudo mainlib plugin people ID NAME...` | Says who may use it |
| `sudo mainlib plugin off ID` | Switches it off. `on` brings it back |
| `sudo mainlib plugin remove ID` | Removes it. What people made with it stays |

You can also press `P` on the page to add, switch or remove them.

## Hotkeys

| Key | What it does |
| --- | --- |
| Ctrl K | Search and commands. Enter opens the web page of a service |
| 1 to 9 | Switch tab |
| Shift + arrows | Move between tiles |
| [ and ] | Previous or next tab in a tile |
| Z | Full screen tile |
| L | Follow the selection on or off |
| / | Filter the tile in use |
| T | Terminal. Shift Esc leaves it |
| A | Alerts |
| P | Plugins |
| C | Commands |
| E | Edit layout |
| Arrows, Enter | Go to a tile, or its settings, while editing |
| S and D | Split right or down, while editing |
| X | Remove tile, while editing |
| Ctrl Z, Ctrl Shift Z | Undo, redo layout change |
| Ctrl S | Save the layout |
| W | Wall display |
| ? | This list |
| Esc | Close or go back |
