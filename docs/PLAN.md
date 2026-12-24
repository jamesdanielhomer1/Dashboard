# Main dashboard: plan

## Recommendation
One Rust program with plain web files built in, for any Linux server with systemd. It is complete
by itself. Workflow, Agents and Blender are plugins.

## Milestones
Each one can be used by itself, and its check passes before the next one starts.

1. **Sign-in.** Installer, web service, root helper, settings file, action log.
   *Check:* a user not on the list is refused. The web service cannot read `/etc/shadow` or the
   Docker socket. A mistake in the settings file leaves the last working settings in use.
2. **Live readings.** Event stream, number and chart tiles, 24 hours of history.
   *Check:* values match `top`, `df` and `sensors`. A lost connection shows as old within
   6 seconds, then recovers. A source made to hang affects only its own tiles.
3. **Your own dashboards.** Layout editor, dashboards and themes as YAML, editable on the page or as text.
   *Check:* an edit by hand changes only its own lines and keeps comments. A file with a mistake
   leaves the last good version showing. A tile made to crash leaves the rest working.
4. **What runs on the server.** Containers, services, storage health, logs, Your services, search.
   *Check:* stopping a container elsewhere shows within 5 seconds. Typing a service's name and
   Enter opens its web page.
5. **Doing things.** Actions, sudo, terminal, commands and agent keys.
   *Check:* two clicks run one restart. A user or agent without rights is refused by the server.
   An agent's request does nothing until a person allows it.
6. **Finishing.** Updates screen, gauges, a click action for each tile, dashboards as files to download
   and add, tests of storage on a virtual server with real disks to break.
   *Check:* the updates match the package manager's own list. A drive that is pulled out shows within a minute.

## Plugins
- **The plugin system.** Tabs and tiles that the dashboard does not depend on.
  *Check:* a plugin that crashes, hangs or is removed leaves the dashboard working.
- **Agents.** *Check:* an agent keeps working with the page closed and through a restart. It asks
  before it runs a program, and nothing is merged until a person does it.
- **Workflow.** Built after Agents, because its AI steps use the same program.

## Not in this plan
Live Tiles, Blender, history beyond 24 hours, alerts, and everything the
feature list does not mark for the first version.

## Risks
- **The helper runs as root.** It has a fixed list of requests, checks every value, and needs a
  review by a person before the dashboard is opened to a network.
- **The watcher runs as root too**, but only ever reads. It cannot reach the network.
- **The act process has all the rights of the person.** Only the web service can reach it, so whoever
  takes over the web service can act as the people who are signed in, as far as sudo lets them
  without a password.
- **Linux versions differ.** `install/test` installs it on several of them for every change.
