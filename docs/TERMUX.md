# Run Sandeep Database on Android with Termux

This is a free development and testing setup. Your Android phone becomes the database host while the service is running. It is not a reliable 24/7 production host: Android may stop background processes, the phone may lose power or internet, and mobile networks may block inbound connections.

## 1. Install Termux

Install Termux from its official F-Droid distribution or the official Termux GitHub releases. Avoid mixing Termux and add-on apps from different sources.

Open Termux and update packages:

```bash
pkg update && pkg upgrade -y
pkg install -y git rust clang make pkg-config
```

## 2. Download and build Sandeep Database

```bash
git clone https://github.com/chsandeep829-bot/Sandeep-Database.git
cd Sandeep-Database
cargo test --all-targets
cargo build --release
```

The executable should be at `target/release/sandeep-database`. If Rust reports that a dependency or target is unsupported on your device, stop and share the complete error output rather than changing the database engine blindly.

## 3. Start the API locally

Create a private API token and export it in the current Termux session:

```bash
export SDB_API_TOKEN="$(openssl rand -hex 32)"
```

If `openssl` is not installed, install it with `pkg install openssl` first. Keep this token private. Start the database API on the phone's loopback interface:

```bash
mkdir -p "$HOME/sandeep-data"
./target/release/sandeep-database --db "$HOME/sandeep-data/main.sdb" serve --bind 127.0.0.1:8787
```

Leave this Termux session running. In a second Termux session, check it:

```bash
curl http://127.0.0.1:8787/health
curl -H "Authorization: Bearer $SDB_API_TOKEN" http://127.0.0.1:8787/v1/kv
```

The second session may not inherit the token variable. If needed, copy the token securely into that session by exporting it there; do not paste it into public chats or commit it to Git.

## 4. Keep it running during testing

In the server session, you can request a wake lock:

```bash
termux-wake-lock
```

Also set Termux battery usage to Unrestricted in Android settings if that option is available. Keep the phone charging and connected to a stable network. Android vendor battery managers may still stop the process. Use `termux-wake-unlock` when you no longer need the wake lock.

## 5. Connect Sendvanta later

The API above listens only on the phone itself. Sendvanta running in the cloud cannot reach `127.0.0.1` on your phone. Do not expose port 8787 directly to the internet or put the API token in frontend/browser code.

For a temporary integration test, we must set up a secure private tunnel or another authenticated network path and verify HTTPS, access control, and reachability first. For dependable production service, move the same database process and persistent data file to an always-on VPS or other always-on host.

## 6. Data and backup

The database file is:

```text
$HOME/sandeep-data/main.sdb
```

Keep a separate backup. Before upgrading the engine, stop the server cleanly and copy the data file. The current engine is an early single-process prototype; do not use it for important customer data until the documented production-readiness work is complete.
