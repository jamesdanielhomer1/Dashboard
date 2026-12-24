# Dashboard

A web dashboard for one Linux server: see how it is doing, from any browser on your network or
VPN. It is one program that runs on any Linux with systemd.

It is in development. Today you can sign in with your Linux account and watch the server live:
processor, memory, storage, temperature, network and drives, with 24 hours of history. Only
real readings are shown. What comes next is in [docs/PLAN.md](docs/PLAN.md).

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

## How it is kept safe

- The part that faces the network has no root rights. It cannot read passwords or use Docker.
- A small root helper checks passwords with the server's own login rules. Only the web service
  can reach it, and it accepts a short fixed list of requests.
- Five wrong passwords lock that name and address for 30 seconds, then longer each time.
- Requests that another website makes for you are refused.
- Sessions end after 15 minutes without activity, and you can sign out everywhere.

## If something fails

One failure does not take the rest down. A tile shows its own error, a mistake in the settings
leaves the last working ones in use, and the page reconnects by itself. The details are in
`journalctl -u 'mainlib*'`.

## Changing the code

Start with [AGENTS.md](AGENTS.md). `bash scripts/check.sh` runs every check.

The typeface is Hanken Grotesk, under the [SIL Open Font License](web/fonts/LICENSE.txt).
