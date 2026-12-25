# Installing

The four steps to install are in the [README](../README.md#install). This page has the rest.

- [Try it first, without installing](#try-it-first-without-installing)
- [Open it on your network or VPN](#open-it-on-your-network-or-vpn)
- [The warning about the certificate](#the-warning-about-the-certificate)
- [Who may sign in, and other settings](#who-may-sign-in-and-other-settings)
- [Update](#update)
- [Remove](#remove)
- [If something does not work](#if-something-does-not-work)

## Try it first, without installing

This runs the dashboard in a container with its own small Ubuntu. It needs only Docker, so it also works on systems
where the installer does not, such as Unraid. Inside `dist`, as someone who may use Docker:

```bash
bash sandbox.sh
```

It says how to open it and gives you a name and password. It shows the container's own services, not those of your
server. To open it from other computers without SSH, put the server's network address in front:
`ADDRESS=192.0.2.10 bash sandbox.sh`. Whoever gets in with the password can use sudo in the container, and Docker
does not lock this container down fully, so use it only on a network you trust, and remove it when you are done:

```bash
bash sandbox.sh remove
```

## Open it on your network or VPN

At first only the server itself can open the dashboard, which is why the README connects through SSH. Read
[How it is kept safe](SECURITY.md) before you change that.

**When you install it**, give the server's own network or VPN address:

```bash
sudo ./install.sh --listen 192.0.2.10:8443
```

**When it is already installed**, the installer keeps your settings, so change them yourself:

1. Open the settings: `sudo nano /etc/mainlib/config.yaml`
2. Add the address under `listen`, below the one that is there:

   ```yaml
   listen:
     - 127.0.0.1:8443
     - 192.0.2.10:8443
   ```

3. Restart the dashboard: `sudo systemctl restart mainlib`

Then open `https://192.0.2.10:8443`. If the server has a firewall, allow that port in it. The port must be 1024 or
higher. Do not forward it from the internet: use a VPN to reach it from elsewhere.

## The warning about the certificate

The installer makes a certificate for this server, which your browser does not know yet. To be sure that you
reached your own server, compare the SHA-256 fingerprint in the browser's details of the certificate with this one:

```bash
sudo mainlib fingerprint
```

If they are the same, go on to the page. Your browser remembers it.

## Who may sign in, and other settings

Whoever installs it may sign in. To let someone else be the first, install with `--user NAME`. After that:

| Command | What it does |
| --- | --- |
| `sudo mainlib set allow NAME` | Lets a Linux user sign in |
| `sudo mainlib set refuse NAME` | Signs them out, and does not let them in again |
| `sudo mainlib set terminal off` | Turns off terminals and scripts for everyone; `on` brings them back |
| `sudo mainlib set timeout 30` | Signs people out after 5, 15, 30 or 60 minutes without use |

The same switches are on the page: click your name, then Security and sessions.

| File in `/etc/mainlib/` | What is in it |
| --- | --- |
| `config.yaml` | Addresses, who may sign in, and the settings above |
| `services.yaml` | Names and web pages of [your services](GUIDE.md#your-services) |
| `agents.yaml` | [Agents](GUIDE.md#ai-agents) that have a key |
| `plugins/` | Which plugins are on, and for whom |

Comments in the first two files explain each setting. A change works when you save, except for `listen`. After a
mistake the last working settings stay in use, and the page says what is wrong. To check the file yourself, run
`sudo mainlib check-config`.

## Update

1. Get the new code and build it again:

   ```bash
   git pull
   bash install/build.sh
   ```

2. Copy `dist` to the server as before, and inside it run:

   ```bash
   sudo ./install.sh
   ```

3. Update each plugin that you use. The installer does not do this:

   ```bash
   sudo mainlib plugin list
   sudo mainlib plugin add plugins/workflow
   ```

Your settings, dashboards and history stay. If the new version does not answer within a minute, the installer puts
the previous one back.

## Remove

| Command, inside `dist` | What goes |
| --- | --- |
| `sudo ./install.sh --remove` | The program and its plugins. Settings and history stay |
| `sudo ./install.sh --remove --purge` | Settings and history too |

People's own dashboards stay in `~/.config/mainlib/`, and what they made with plugins stays in their home folders
and in `/var/lib/dashboard-plugins/`.

## If something does not work

Look at the messages of the dashboard first:

```bash
journalctl -u 'mainlib*' -n 50
```

| What you see | What to do |
| --- | --- |
| The browser cannot connect | Is `systemctl status mainlib` active? Is the `ssh -L` command still running? From another computer, is the address under `listen`? |
| Your name or password is refused | Is your name under `allowed_users` in `config.yaml`? After five wrong tries, wait 30 seconds or longer |
| The installer says the program does not run here | Build on a computer with the same type of processor. The server needs glibc 2.31 or newer, and PAM |
| A tile shows an error | Only that tile is affected, and it says why. It tries again by itself |
| The page names a mistake in the settings | Correct the line that it names. The last working settings stay in use |
| No containers are shown | Is Docker running? Try `sudo docker ps` |
| Logs of a service or container are refused | See [Logs](GUIDE.md#logs) |
