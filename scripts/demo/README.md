# The demo hub

A hub that shows Maker Connect with made-up data (the space "Acme"), put back to its demo state
every night at 04:00 UTC. It runs as its own server (a Debian 13 container); visitors sign in
with `demo` / `makerconnect`, a member.

| File | On the server | What it does |
|---|---|---|
| `maker-connect-demo-reset` | `/usr/local/sbin/` | Stops the hub, restores the saved database and files, runs `history.sql`, starts the hub |
| `maker-connect-demo-reset.service`, `.timer` | `/etc/systemd/system/` | The reset at 04:00 UTC |
| `history.sql` | `/var/lib/maker-connect-demo/` | What depends on the time: 7 days of jobs and temperatures before now, the Classroom MINI's queue, the cameras and their stills, the demo login's grants |
| `cams/*.jpg` | `/var/lib/maker-connect-demo/cams/` | The cameras' stills (generated placeholders) |
| `hub-demo.conf` | `/etc/systemd/system/maker-connect-hub.service.d/demo.conf` | The hub on 127.0.0.1:8461, behind nginx |
| `nginx-maker-connect-demo` | `/etc/nginx/sites-available/` (linked from `sites-enabled/`) | Ports 80 and 8460 to the hub; refused: `/account/password` (the shared login keeps its password) and `POST /spaces` (no space of a visitor's own, so no devices paired to the demo); uploads up to 20 MB; 10 requests a second per visitor (Cloudflare's `CF-Connecting-IP`), bursts of 60 |

The saved state is not here: `demo.dump` and `files.tar` in
`/var/lib/maker-connect-demo/`, owned by `postgres`. To save the demo as it is now, with the hub
stopped:

```
su postgres -c "pg_dump -Fc -d maker_connect -f /var/lib/maker-connect-demo/demo.dump"
tar -C /var/lib/maker-connect -cpf /var/lib/maker-connect-demo/files.tar maker-connect-files
```

The demo's machines are virtual, so its hub is built with the feature `dev-virtual` (release
builds leave it off):
`SQLX_OFFLINE=true cargo zigbuild --release --locked -p maker-connect-hub --features laser-design,cameras,dev-virtual --target x86_64-unknown-linux-gnu.2.31`.

A new hub binary needs no new save: the hub migrates the restored database when it starts.
