# Native VPS deployment (no Docker)

Sandeep Database is a native Rust process and stores data in a local persistent file. It needs a Linux VM/VPS with a durable disk. A GitHub repository or Cloudflare Worker alone cannot keep this database file running.

## Recommended first hosting option

Try Oracle Cloud Infrastructure (OCI) Always Free compute first if you want to avoid a monthly server bill. The published Always Free allowance includes up to 2 Ampere A1 OCPUs and 12 GB RAM, plus 200 GB total block-volume storage, subject to account eligibility, home-region availability, and OCI terms. New account verification may require a payment card, and free capacity can be temporarily unavailable.

If OCI signup or capacity is a problem, use a small paid Ubuntu VPS in India (start with 2 vCPU, 2–4 GB RAM, and 40+ GB SSD). Confirm the provider's current price, renewal price, backups, and billing before paying.

## Prepare the server

Use Ubuntu 24.04 LTS (ARM64 is supported by Rust). Connect by SSH, then run:

```bash
sudo apt update
sudo apt install -y build-essential curl git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
git clone https://github.com/chsandeep829-bot/Sandeep-Database.git
cd Sandeep-Database
cargo test --all-targets
cargo build --release
```

Do not proceed to production until the GitHub Actions build is green.

## Install the service

Create a dedicated account and persistent data directory:

```bash
sudo useradd --system --home-dir /var/lib/sandeep-db --shell /usr/sbin/nologin sdb
sudo install -d -o sdb -g sdb -m 0750 /var/lib/sandeep-db
sudo install -m 0755 target/release/sandeep-database /usr/local/bin/sdb
```

Create a long random API token and environment file:

```bash
openssl rand -hex 32
sudo install -m 0600 /dev/null /etc/sandeep-database.env
sudo nano /etc/sandeep-database.env
```

Put this in the file, replacing the value with the generated token:

```ini
SDB_API_TOKEN=PASTE_A_LONG_RANDOM_SECRET_HERE
```

Create `/etc/systemd/system/sandeep-database.service`:

```ini
[Unit]
Description=Sandeep Database API
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=sdb
Group=sdb
EnvironmentFile=/etc/sandeep-database.env
ExecStart=/usr/local/bin/sdb --db /var/lib/sandeep-db/main.sdb serve --bind 127.0.0.1:8787
Restart=always
RestartSec=3
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=/var/lib/sandeep-db

[Install]
WantedBy=multi-user.target
```

Enable it:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now sandeep-database
sudo systemctl status sandeep-database
curl http://127.0.0.1:8787/health
```

## HTTPS and network security

The API should listen on localhost as shown above. Put Caddy or another maintained reverse proxy in front of it to provide HTTPS for your domain. Open only SSH (restricted to your IP where possible), HTTP, and HTTPS in the cloud firewall. Do not expose port 8787 directly to the public internet. Store the API token only in the server environment file and Sendvanta's server-side secret store, never in browser code.

## Backups

Back up `/var/lib/sandeep-db/main.sdb` to a separate storage location on a schedule. A backup on the same VM is not sufficient protection. Test restoring a backup before storing important customer data.

## Before production

This deployment guide is for the current prototype. Before real customer use, finish tenant isolation, per-database API keys, rate limits, concurrency and crash-recovery tests, automated off-server backups, HTTPS deployment verification, and load testing.