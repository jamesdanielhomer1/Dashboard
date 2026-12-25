# Guide for changing this code

One Rust program with several roles, and plain web files built into it. No build step for the
web files and no web libraries.

## Where things are

| Folder or file | What it is for |
| --- | --- |
| `crates/rules/` | Who may do what. Plain functions, no other libraries, tested alone |
| `crates/mainlib/src/main.rs` | The commands of the program and starting each role |
| `.../defaults.rs` | Every default time, limit and path |
| `.../config.rs` | The settings file, and keeping the last good one |
| `.../change.rs` | `mainlib set`: changes one setting in the file, for people and for the switches on the page |
| `.../helper.rs`, `pam.rs` | The root helper: its fixed list of requests, and the password check |
| `.../session.rs` | The session process: runs as the signed-in person and looks after their files |
| `.../act.rs` | The act process: runs actions and terminals with the rights of the signed-in person, and asks sudo for more |
| `.../actions.rs`, `web/actions.rs` | The one list of actions and the command behind each; running one exactly once |
| `.../terminal.rs`, `web/terminal.rs` | A shell and its screen size; joining it to a page |
| `.../care.rs` | `mainlib pool` and `mainlib drive`: scrubs, drive tests and sleep, as root and only for what is there |
| `.../script.rs`, `web/scripts.rs` | Runs a script of a person in their act process, and only one that they approved |
| `.../agents.rs`, `web/keys.rs` | Agents and their keys, in `/etc/mainlib/agents.yaml` and `agent-keys/` |
| `.../web/commands.rs`, `commands/` | The commands that people type and agents send |
| `.../web/desk.rs` | Requests of agents that wait for a person, their changes, and notes |
| `.../tool.rs` | `mainlib run` and `mainlib mcp`, for agents on this server |
| `.../watch.rs`, `watch/` | The watcher: looks at Docker, libvirt, pools and drives as root, and changes nothing |
| `.../runs.rs`, `runs/` | What runs here: services and timers, web pages, and the list for Your services |
| `.../runs/images.rs` | Asks the registries whether an image of a container has a newer version |
| `.../runs/updates.rs`, `updates/` | The updates that wait, one file for each package manager |
| `.../web/alerts.rs` | The rules, what needs attention for each person, and what happened for the marks on charts |
| `.../web/live.rs`, `live/kinds.rs` | Live tiles: tokens, updates and answers; what each kind takes |
| `.../web/updates.rs` | Fetches what changes with a package when someone looks at it |
| `.../logs.rs`, `web/logs.rs` | One line of a log, whatever wrote it; following a log for a page |
| `.../command.rs` | Runs a program such as `systemctl`, without a shell and with a time limit |
| `.../dashboards/layout.rs` | What a dashboard file may contain: every tile type and setting |
| `.../schemas.rs` | `mainlib schema`: what each of the YAML files may contain, for text editors |
| `.../dashboards/theme.rs` | The same for themes, and a person's own choices |
| `.../dashboards/rewrite.rs` | Puts a changed layout into a file and keeps its comments |
| `.../dashboards/files.rs` | Reading, saving and deleting those files |
| `.../dashboards/pages/*.yaml` | The seven dashboards that everyone starts with |
| `.../dashboards/pages.rs` | Their list and order, and when a copy may follow the program |
| `.../web.rs`, `web/` | The web service: checks on every request, the API, the event stream |
| `.../sessions.rs` | Who is signed in |
| `.../plugins/` | Plugins: `plugin.yaml`, the list, talking to their programs, `mainlib plugin` |
| `crates/plugin-kit/` | What the program of a plugin uses to answer the dashboard |
| `plugins/` | One folder for each plugin: `plugin.yaml`, `web/` and its program |
| `plugins/blender/` | The Blender plugin. Its `AGENTS.md` says where things are in it |
| `plugins/workflow/` | The Workflow plugin. Its `README.md` says where things are in it |
| `.../sources/` | One file for each data source |
| `.../hub.rs` | Runs the sources apart from each other and keeps one hour of readings |
| `.../store.rs` | The database: 24 hours by the minute, 30 days by the quarter of an hour, states, approved scripts, and the action log |
| `web/settings.js` | Metric names, units, limits and times |
| `web/tiles/` | One folder for each tile type |
| `web/tiles/frame.js` | Runs one tile, and keeps its errors inside it |
| `web/app.js` | Starts the page: sign-in or dashboards |
| `web/dashboards.js` | The page of a signed-in person: tabs, notices, keys |
| `web/layout.js` | Moving, splitting and sizing tiles, as plain data; tested alone |
| `web/grid.js` | Shows a layout, and lets tiles be dragged |
| `web/menu.js` | The menu that opens beside a button or the pointer |
| `web/panel.js` | The panel at the right: one at a time, for style, security, plugins and commands |
| `web/account.js`, `security.js` | The sign-in form and the account menu; who may sign in, sessions, the connection |
| `web/view.js` | Automatic, tiles, phone preview and wall display |
| `web/editor.js`, `yaml.js` | Edit mode and its panel; the box for writing YAML |
| `web/plugins.js`, `kit.js` | Frames for the pages of plugins; what those pages import |
| `web/things.js`, `table.js` | Containers, services, pools and drives as the tiles share them; a table of them |
| `web/search.js` | The search box |
| `web/doing.js` | Buttons that do something: asking first, the password for sudo, no second click |
| `web/agents.js` | Requests with Allow and Decline, changes with Undo, and the Commands panel |
| `web/alerts.js`, `happened.js` | The bell, its panel and the list in the tile; the marks on charts |
| `web/composer.js` | The panel with the address and token of a live tile, and an update to try |
| `web/updates.js` | The window with the updates |
| `web/term.js` | What a terminal shows, as plain data; tested alone |
| `web/theme.js` | Light and dark, and themes |
| `crates/mainlib/tests/` | The program run as systemd and the installer run it |
| `install/` | Installer, `sandbox.sh` to try it in a container, systemd units, example settings, and `test/` to try it on other Linuxes |
| `docs/` | `PLAN.md` says what is planned, `STATUS.md` what is done, `PLUGINS.md` how plugins work |

## Run and check

```bash
bash scripts/check.sh                 # every check; must pass before you say done
cargo test NAME                       # one Rust test
node --test web/live.test.js          # one web test
bash install/build.sh                 # the program, in dist/
bash install/test/run.sh IMAGE dist/mainlib   # install it in a container and try it
```

Building needs PAM's header files: `libpam0g-dev` on Debian and Ubuntu, `pam-devel` on Fedora.

## Rules to keep

- **No invented data.** Show real readings, or say what is missing. An unknown value is a dash,
  never a zero. Test data stays in tests.
- **One failure never breaks the rest.** Give anything that can hang or crash its own limit, and
  show its error where it belongs.
- **The web service gets no extra rights.** What needs root is a new request in `helper.rs`,
  which checks every value itself. Never pass it a command to run. What only needs a look as root
  goes in `watch.rs`, which never changes anything.
- **What a person does runs in their act process**, as them. It takes the name of an action from the
  list in `actions.rs`, never a command. More rights come from sudo, which decides itself.
- **What changes the dashboard for everyone** (people, settings, plugins) is an action that agents always
  have to ask for, and that a dashboard cannot have behind a button or a click.
- **An agent gets no more than its person**, and what it wants to do to the server waits for a person
  unless `agents.yaml` says otherwise. Buttons, API and commands all go through `perform()`.
- **A person's files are only touched by their session process**, never by the web service or as
  root. It reads YAML too, so a file that breaks the reader breaks nothing else.
- **What a person wrote in a file stays.** Change only the lines that must change, and refuse
  rather than guess. Never save over a version that the page has not seen.
- **A plugin is a stranger.** Nothing in the dashboard depends on one. Check what its page and program
  send, and give it nothing that `docs/PLUGINS.md` does not name.
- **Decisions about rights go in `crates/rules`**, and the server makes them, not the page.
- **Write the attempt to the action log before doing it.** Never log a password.
- **The page never builds HTML from text.** Use `h()` in `web/dom.js`. The content policy blocks
  inline scripts and styles.
- **Errors use plain words** and a hint about what to do next.
- **One name for one thing**, the same in the YAML, the API, the code and the spec.
- Ask before adding a library. Only `pam.rs` may use `unsafe`.
- The repository is public: no server names, addresses, keys or passwords.

## Recipes

**Add a data source.** Copy `sources/load.rs`. Change the name, the metrics and `read()`. Add it to
`all()` and its metrics to `METRICS` in `sources/mod.rs`. Give each metric a name, unit and limits
in `web/settings.js`. If the hardware may be missing, return `Reading::Absent`. A source that is a
list has no metrics: copy `runs/services.rs`, and name it in `SOURCES` in `web/settings.js`. If it can
take long, raise its `patience()`, or the page calls it stuck.

**Add a package manager.** Copy a file in `runs/updates/`, implement `Manager`, and add it to `ALL` in
`runs/updates.rs`. It may only ask, never fetch lists or install.

**Add a tile type.** Copy a folder in `web/tiles/`. Add it to `web/tiles/index.js` and to
`crates/mainlib/src/assets.rs`. Add its name and settings to `TILE_TYPES` in
`dashboards/layout.rs`: the check, the form on the page and the schema all come from there.

**Add a rule for alerts.** Add a line to `RULES` in `web/alerts.rs` and say there what breaks it. The panel,
the commands and the switch come from that list.

**Add a kind of live tile.** Add it to `KINDS` in `web/live/kinds.rs` with its fields and an example, and
draw it in `web/tiles/live/views.js`. The check, the panel and the schema come from that list.

**Fill a live tile as an agent.** With a key, use the command `push`. Without one, a person gives you the
address and the token of one tile: send JSON with `PATCH /api/tiles/ADDRESS` and `Authorization: Bearer TOKEN`,
and `GET` the same address for answers to your questions.

**Add a click action.** What `on_click` accepts is checked in `dashboards/layout.rs`. `follow` and
`clickWords` in `web/dashboards.js` do it and name it.

**Add a plugin.** Read `docs/PLUGINS.md`. Make a folder in `plugins/` and add its crate to `Cargo.toml`.
Nothing in `crates/mainlib` or `web/` has to change for it.

**Change someone's dashboard as an agent.** Edit the YAML in `~/.config/mainlib/dashboards/` as that
person. `mainlib schema dashboard` prints what is allowed and `mainlib check-dashboard FILE` checks it. The
page shows the change within a few seconds, and keeps the last good version if there is a mistake.

**Add an action.** Add a line to `OPS` in `actions.rs`: its name, words, command, the states in which it
makes sense, and whether it is disruptive. A disruptive one needs a sentence in `warning()`. The
buttons, the editor, the check of the YAML and the commands all come from that list.

**Add a command.** Add a line to `COMMANDS` in `web/commands.rs` and say what it touches, which decides
what an agent needs. Then answer it in `commands/`. Add it to the test that sends every command.

**Use the dashboard as an agent.** A person runs `sudo mainlib agent add NAME` and gives you the key.
Then `MAINLIB_KEY=… mainlib run help` lists everything, and `mainlib mcp` offers the same over MCP.
From another computer, send `{"text": "help"}` to `/api/commands` with
`Authorization: Bearer KEY` and `Content-Type: application/json`.

**Add a request to the API.** Add a route in `router()` in `web.rs`. Start its function with
`app.session(...)`, and answer errors with `ApiError`. Add it to the test that tries everything
without signing in.

**Add a setting.** Add it to `Config` in `config.rs` with a default, check it in `check()`, and
explain it in `install/config.example.yaml`.
