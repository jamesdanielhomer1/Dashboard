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
| `.../helper.rs`, `pam.rs` | The root helper: its fixed list of requests, and the password check |
| `.../session.rs` | The session process: runs as the signed-in person and looks after their files |
| `.../dashboards/layout.rs` | What a dashboard file may contain: every tile type and setting |
| `.../dashboards/theme.rs` | The same for themes, and a person's own choices |
| `.../dashboards/rewrite.rs` | Puts a changed layout into a file and keeps its comments |
| `.../dashboards/files.rs` | Reading, saving and deleting those files |
| `.../dashboards/overview.yaml` | The dashboard that everyone starts with |
| `.../web.rs`, `web/` | The web service: checks on every request, the API, the event stream |
| `.../sessions.rs` | Who is signed in |
| `.../plugins/` | Plugins: `plugin.yaml`, the list, talking to their programs, `mainlib plugin` |
| `crates/plugin-kit/` | What the program of a plugin uses to answer the dashboard |
| `plugins/` | One folder for each plugin: `plugin.yaml`, `web/` and its program |
| `plugins/blender/` | The Blender plugin. Its `AGENTS.md` says where things are in it |
| `plugins/workflow/` | The Workflow plugin. Its `README.md` says where things are in it |
| `.../sources/` | One file for each data source |
| `.../hub.rs` | Runs the sources apart from each other and keeps one hour of readings |
| `.../store.rs` | The database: 24 hours of history, and the action log |
| `web/settings.js` | Metric names, units, limits and times |
| `web/tiles/` | One folder for each tile type |
| `web/tiles/frame.js` | Runs one tile, and keeps its errors inside it |
| `web/app.js` | Starts the page: sign-in or dashboards |
| `web/dashboards.js` | The page of a signed-in person: tabs, notices, keys |
| `web/layout.js` | Moving, splitting and sizing tiles, as plain data; tested alone |
| `web/grid.js` | Shows a layout, and lets tiles be dragged |
| `web/editor.js`, `yaml.js` | Edit mode and its panel; the box for writing YAML |
| `web/plugins.js`, `kit.js` | Frames for the pages of plugins; what those pages import |
| `web/theme.js` | Light and dark, and themes |
| `crates/mainlib/tests/` | The program run as systemd and the installer run it |
| `install/` | Installer, systemd units, example settings, and `test/` to try it on other Linuxes |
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
  which checks every value itself. Never pass it a command to run.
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
in `web/settings.js`. If the hardware may be missing, return `Reading::Absent`.

**Add a tile type.** Copy a folder in `web/tiles/`. Add it to `web/tiles/index.js` and to
`crates/mainlib/src/assets.rs`. Add its name and settings to `TILE_TYPES` in
`dashboards/layout.rs`: the check, the form on the page and the schema all come from there.

**Add a plugin.** Read `docs/PLUGINS.md`. Make a folder in `plugins/` and add its crate to `Cargo.toml`.
Nothing in `crates/mainlib` or `web/` has to change for it.

**Change someone's dashboard as an agent.** Edit the YAML in `~/.config/mainlib/dashboards/` as that
person. `mainlib schema` prints what is allowed and `mainlib check-dashboard FILE` checks it. The
page shows the change within a few seconds, and keeps the last good version if there is a mistake.

**Add a request to the API.** Add a route in `router()` in `web.rs`. Start its function with
`app.session(...)`, and answer errors with `ApiError`. Add it to the test that tries everything
without signing in.

**Add a setting.** Add it to `Config` in `config.rs` with a default, check it in `check()`, and
explain it in `install/config.example.yaml`.
