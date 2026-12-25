# Plugins

A plugin adds a tab, tiles, or both. The dashboard is complete without any, and a plugin that
fails, is switched off or is removed changes nothing else.

## Using them

```bash
sudo mainlib plugin add FOLDER --for alex   # shows what it does, then asks
sudo mainlib plugin list
sudo mainlib plugin off agent-tasks         # its data stays
sudo mainlib plugin people agent-tasks alex sam
sudo mainlib plugin remove agent-tasks
```

`add` on a newer folder updates it and asks only about what is new. On the page, Add a plugin in the panel Plugins does
the same with a folder on this server: it shows what the plugin asks for, then runs this command with your
sudo. The web service cannot do it by itself, and an agent cannot do it at all.

## The folder of a plugin

```text
plugins/notes/
  plugin.yaml
  web/index.html      the tab, with any scripts and stylesheets beside it
  mainlib-notes       its program, if it has one
```

```yaml
id: notes
name: Notes
about: Keeps notes about this server
icon: list            # a name from ICONS in web/dom.js, for its tab
version: 1.0.0
api: 1                        # the version of what this page describes
tab: true
page: index.html
program: mainlib-notes        # the name starts with mainlib-
always: false                 # true: runs from the start of the server, for schedules
network: false                # true: the program may use the network
jobs: 0                       # up to 4 locked-away jobs side by side, see below
permissions: [tiles, notify]
tiles:
  - type: last                # a dashboard says: type: notes/last
    name: Last note
    about: The newest note
    every: 5                  # seconds between updates
    settings: [folder]        # its own settings, all text, all optional
```

In this repository a program is a crate in the same folder, listed in `Cargo.toml`.
`install/build.sh` puts every plugin in `dist/plugins/`.

| Where | What |
| --- | --- |
| `/etc/mainlib/plugins/ID.yaml` | What a person decided: on or off, for whom, which permissions |
| `/usr/local/lib/mainlib/plugins/ID/` | `plugin.yaml` and `web/` |
| `/usr/local/bin/PROGRAM` | Its program |
| `mainlib-plugin-ID@UID.socket`, `.service` | The program for one person |
| `mainlib-plugin-ID.jobN@UID.socket`, `.service` | One of its places for a locked-away job |
| Home folders, `/var/lib/dashboard-plugins/ID/UID/` | Everything people make with it. Removing the plugin leaves this |

## The program

There is one for each person on its list. It runs **as that person**, not as the web service: it
reads and writes their files itself, and can do what they can do without sudo. It goes on when they
sign out or the web service restarts. Without `network: true` it has no network at all.
`XDG_RUNTIME_DIR` is set, so it finds that person's own services, such as rootless Podman.

`crates/plugin-kit` does the talking. A program is one function:

```rust
struct Notes { events: Events }

impl Program for Notes {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        match request["do"].as_str() {
            Some("add") => Ok(json!({ "id": "n1" })),
            _ => Err(Refusal::new("I do not know that request.").hint("Try add.")),
        }
    }
    fn events(&self) -> Option<&Events> { Some(&self.events) }
}

fn main() -> Result<(), String> { plugin_kit::run(Arc::new(Notes { events: Events::default() })) }
```

In another language: systemd passes the listening Unix socket as standard input. Each connection
is one request, one line of JSON, and gets one line back.

```json
{"user": "alex", "by": {"kind": "person", "name": "alex"}, "request": {"do": "add", "id": "n1"}}
{"ok": true, "id": "n1"}
{"ok": false, "error": "No such note.", "field": "id", "hint": "Load the list again."}
```

- `user` and `by` come from the dashboard, never from the page. `by.kind` is `person` or `agent`.
  Check it where only a person may do something.
- **A request that changes something has `do`.** The dashboard writes it to the action log before
  passing it on, with `id` as what it was about, and writes the result after. A request that only
  reads has no `do`.
- An answer must come within 20 seconds. Start longer work, answer at once, and send events.
- A request may be 1 MB, and an answer 8 MB.

**Events.** `{"events": {"since": 0}}` keeps the connection open and gets one line for each event:
`{"seq": 7, "type": "note", "data": {…}}`. The type `again` means: load everything again. The kit
does this; call `events.push("note", data)`.

**Tiles.** `{"tile": "last", "settings": {"folder": "work"}}` is answered with what to show. Every
field may be left out:

```json
{"title": "Fix the login", "status": "blocked", "text": "It has a question", "progress": 40,
 "open": "n1", "tasks": [{"title": "Read the code", "status": "done", "text": "", "open": "n2"}]}
```

`status` is `queued`, `running`, `blocked`, `done`, `failed` or `cancelled`. `open` makes the title a
link to the plugin's tab, which is told what to open.

## Locked-away jobs

For work that is not to be trusted, such as a script from elsewhere. `jobs: 2` gives each person two
places that run one job at a time each. The program connects to
`/run/mainlib-plugin/ID/UID.jobN.sock`, with N from 1. systemd then starts `PROGRAM job` as that
person and passes the listening socket as standard input. It accepts one connection, does the job and
ends. What the two say to each other is up to the plugin.

A job has no home folder, no network, no view of other programs and no way to more rights. It can
read the system and use the graphics card. It can write only in `/var/lib/dashboard-plugins/ID/UID/`,
which the program finds in `STATE_DIRECTORY`. When it ends, everything it started ends too. The
program must not trust what it finds in that folder: a job may have put links there.

The Blender plugin does all this in `runner.rs` and `work.rs`.

## The page

It runs in a sandboxed frame. It has no cookie, cannot reach the dashboard around it or the
network, and inline scripts and styles are blocked. It talks to its own program through `kit.js`:

```html
<link rel="stylesheet" href="/style.css">
<link rel="stylesheet" href="notes.css">
<script type="module" src="notes.js"></script>
```

```js
import { dashboard } from "/kit.js";
import { h } from "/dom.js";

const { user } = await dashboard.start;
const answer = await dashboard.ask({ do: "add", id: "n1" });  // or throws Refused, with a hint
dashboard.events(({ type, data }) => {});   // also "again" and "lost"
dashboard.opened((what) => {});             // a tile's link was used
dashboard.notify("Saved");                  // needs the permission notify
```

`/style.css` brings the colours of the person's theme, in light and dark, and the look of buttons and
inputs. `h()` builds elements and keeps text as text. The rules in `AGENTS.md` hold here too. The page
has no bar at the top, because the dashboard already has one.

## Permissions

| Name | What it allows |
| --- | --- |
| `tiles` | Fill its own tiles on people's dashboards |
| `notify` | Show short notes in the corner of the page |

More will follow when the dashboard has them to give, such as asking for an action. Until then a
plugin cannot restart a service or do anything else that needs root.
