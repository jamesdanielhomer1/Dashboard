# How it is kept safe

**Before you open it to a network:** no person has reviewed the parts that run as root yet. Never open it to the
internet. Use a VPN to reach it from elsewhere.

## What you can do, and what others can

- You sign in with your Linux name and password. Only names on a list may do so, whatever their password.
- Everything you do runs as you. You can do what you can do in a terminal, and no more. What needs more goes through
  sudo, which may ask for your password.
- Everyone who may sign in sees which containers and services run, and the readings of the server.
- Whatever interrupts something, such as a stop or a restart, asks first. The Action log keeps who did what.
- An AI agent has a key of its own and never more rights than its person. See [AI agents](GUIDE.md#ai-agents).

## The parts, and the rights of each

| Part | Runs as | What it can do |
| --- | --- | --- |
| Web service | A user without rights | The only part that faces the network. It cannot read passwords or home folders, or use Docker |
| Root helper | root | Checks passwords with the server's own login rules. Only the web service can reach it, and it accepts a short fixed list of requests |
| Watcher | root | Looks at Docker, libvirt, storage pools and drives. It only reads, and cannot reach the network |
| Your files | You | Reads and writes your dashboards. It ends when you sign out |
| Your actions | You | Runs buttons, scripts and terminals |
| Plugins | You, never root | The program of a plugin can do what you can do without sudo. Its page is in a sandbox that cannot reach the rest of the dashboard |

If someone took over the web service, they could act as the people who are signed in at that moment, as far as sudo
lets those people without a password.

## Signing in

- The connection always uses HTTPS.
- Five wrong passwords lock that name and address for 30 seconds, then longer each time.
- You are signed out after 15 minutes without activity. Security and sessions, under your name, shows where you are
  signed in and can sign you out everywhere.
- Requests that another website makes in your name are refused.

## What it asks the internet

| What | When | To turn it off |
| --- | --- | --- |
| Whether images of containers have a newer version, from the places they come from | Twice a day | `check_images: false` in `/etc/mainlib/config.yaml` |
| What changes in an update, from the makers of the package | When you open that update | Nothing is asked unless you open one |

Plugins and tiles that you add can ask for more. A plugin says so before you add it.
