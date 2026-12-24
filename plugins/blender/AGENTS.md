# Blender, for whoever changes it

A plugin of the dashboard. Read the `AGENTS.md` of the repository first, and `docs/PLUGINS.md` for
what the dashboard gives a plugin.

## How it works

One program for each person, `mainlib-blender`, keeps the queue and never starts Blender itself. It
hands each job to `mainlib-blender job`, a service that systemd starts for that one job. The service
runs as the person, but without their home folder, the network or their other programs, because a
script in Blender, or in a `.blend` file from elsewhere, may do anything. There are two such places
(`jobs: 2` in `plugin.yaml`): one for renders, one for short work, so editing goes on during a render.

A job works on a copy. When it ended well, the program keeps the old version for undo and puts the
new one in its place. A job never changes a project itself.

| Where | What |
| --- | --- |
| `/var/lib/dashboard-plugins/blender/UID/` | Projects, and pictures in `renders/`. `~/blender` links to it. The one folder a job can write in |
| `~/.local/state/mainlib/blender/` | Jobs, logs, earlier versions, scenes for the page. Jobs cannot reach it |
| `~/.config/mainlib/blender.yaml` | Settings |

## Where things are

| File | What is in it |
| --- | --- |
| `src/settings.rs` | Limits, defaults, which Blender. Start here |
| `src/studio.rs` | Projects, the queue, what happens when a job ends |
| `src/record.rs` | What is known about a job, and the options of a render |
| `src/work.rs`, `runner.rs` | The two ends of handing over a job |
| `src/job.py` | The part that runs inside Blender |
| `src/blender.rs`, `get.rs` | Finds Blender and what works with it; fetches it |
| `src/folder.rs`, `files.rs`, `versions.rs` | The projects folder; the plugin's own files; undo |
| `src/api.rs`, `commands.rs`, `step.rs` | Requests of the page; the same as text commands; the same for agents and Workflow |
| `src/whole_tests.rs` | The whole plugin with a stand-in for Blender |
| `web/app.js` | The page: what each button does |
| `web/store.js` | What the page knows, and its requests |
| `web/viewport.js`, `viewer.js`, `model.js`, `math.js` | The 3D view: its tools, drawing, the scene, sums |
| `web/objects.js`, `cards.js`, `work.js`, `bottom.js` | Objects; the rows; Render, Queue and Settings; Script, Log and Commands |

The service itself is `job_unit` in `crates/mainlib/src/plugins/install.rs`.

## Rules

- **The projects folder is not trusted.** Scripts write in it. Open everything through `folder.rs`,
  which follows no links.
- **What a job says is not trusted either.** Check it in `work.rs` and `studio.rs`.
- **Only people allow scripts and change settings.** An agent's script waits, unless the person
  chose otherwise.
- **Nothing is lost.** Keep the old version before a project changes, and refuse if the file
  changed meanwhile.
- **No sample data.** Without projects or Blender, the page says what to do.
- **Class names start with `bl-`**, because the dashboard's stylesheet is on the page too.

## Recipes

**Add something the page can do to a scene.** Add it to `job.py`, to the check of changes in
`record.rs` or `api.rs`, to `commands.rs`, and to the page.

**Try it with the real Blender.** Build with `install/build.sh`, and on a server with systemd run
`sudo mainlib plugin add dist/plugins/blender`, then `sudo mainlib-blender get`. Try at least: new
project, an edit, undo, a script, a Cycles render, and killing `mainlib-blender` during a render.
The tests never start the real Blender.

**Test.** `cargo test -p mainlib-blender` and `node --test 'plugins/blender/web/*.test.js'`.
`install/test/run.sh` checks that a job reaches nothing but its folder.
