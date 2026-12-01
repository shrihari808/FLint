# flint-daemon for Linux (seeder)

This archive contains the FLint daemon only. On Linux it is used as an **always-on seeder**: a
server (VPS, home server, Raspberry Pi) that keeps a copy of a session's versions so
collaborators can sync even when the author's computer is off.

A seeder **can read everything in the sessions it seeds** (files are not encrypted yet). Run it
only on a machine you trust, and give it a read-only ticket.

## Quick start

On your own computer (in FLint: Settings → *Copy Read-Only Ticket (Seeder)*, or with the CLI):

```bash
flint-daemon session share <session-id> --read-only
```

On the server:

```bash
tar -xzf flint-daemon-*-linux-*.tar.gz
cd flint-daemon-*-linux-*
./flint-daemon --data-dir ~/flint-seeder seeder --add '<read-only ticket>'
```

Later starts don't need the ticket again: `./flint-daemon --data-dir ~/flint-seeder seeder`.

## Run it as a service (systemd)

```ini
# /etc/systemd/system/flint-seeder.service
[Unit]
Description=FLint seeder
After=network-online.target
Wants=network-online.target

[Service]
User=flint
ExecStart=/opt/flint/flint-daemon --data-dir /var/lib/flint-seeder seeder
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

```bash
sudo useradd --system --create-home --home-dir /var/lib/flint-seeder flint
sudo mkdir -p /opt/flint && sudo cp flint-daemon /opt/flint/
sudo -u flint /opt/flint/flint-daemon --data-dir /var/lib/flint-seeder seeder --add '<ticket>'   # once, then Ctrl+C
sudo systemctl enable --now flint-seeder
```

No ports need to be opened: FLint connects out through NAT and falls back to encrypted relays.

Licences: `LICENSE.md` (overview), `LICENSE-daemon-MIT.txt`.
