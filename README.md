# Zaun Community

**Communities on top of [SimpleX](https://simplex.chat): channels, roles,
moderation and history, with no accounts, no phone numbers and no central company.**

SimpleX is a private messenger. It has no user IDs, and its servers can't tell who is
talking to whom. But on its own it only does direct chats and small groups, where every
member's phone sends each message to every other member. That breaks down for a community
of thousands.

Zaun Community adds the missing layer: a small program, **`zaun-host`**, that runs a
community. Members talk to the host over normal SimpleX connections, and the host does the
community work: who may post where, who is a moderator, who is banned, and what a member
missed while offline.

## How it works

```
   member's app ─┐
   member's app ─┼──  encrypted SimpleX connections  ──▶  zaun-host
   owner's app  ─┘    (through SimpleX relay servers)     │  one program, one folder:
                                                          │  members, roles, channels,
                                                          └─ messages, audit log (SQLite)
```

1. **The owner runs `zaun-host`** on a home PC, a cheap VPS or a Raspberry Pi. It needs no
   domain, no open port and no public IP: it only connects *out* to SimpleX relay servers.
2. **Members connect to the host** with an invite link (`zaun://join/…`). It holds the
   host's SimpleX address and the invite's secret.
3. **Every connection is post-quantum.** SimpleX encrypts each connection with a double
   ratchet that includes a post-quantum key exchange, and the host refuses any connection
   without it.
4. **Each member has its own key**, which combines **Ed25519 and ML-DSA-65** (RFC 10073), so
   signatures stay safe even against a future quantum computer. The member signs with it once,
   when joining (and again when a community moves to a new host), to prove the key is theirs.
   The host then ties that member's connection to the key. Community descriptors, which name
   the owner and the host, are signed the same way with the community's root key, which only
   the owner holds.
5. **Members send commands** such as "post this in #general", "show me the history" or
   "ban this person": small JSON messages over that authenticated, post-quantum connection.
   The host knows who sent each one from the connection it came on, checks the member's roles,
   channel permissions, rate limits, slowmode and lockdown, then saves the message and sends it
   to everyone allowed to see it.
6. **Nobody misses anything.** Every channel's messages are numbered. An app that was offline
   reconnects and asks for "everything after number 41".

The relay servers only carry encrypted packets. They never see communities, names or
messages.

### The one trade-off to know

**Connections are encrypted, but the host can read the channels.** Channel messages are not
end-to-end encrypted between members. Whoever runs the host is trusted, the way any
hosted chat service is, except that here you can run it yourself.

That trade-off is what makes large communities work. One host sends each post to thousands
of members, instead of every phone sending to everyone. Search, moderation and catch-up also
become simple.

### Bots you own

A Zaun bot is not someone else's service that you invite. It is a small, signed WebAssembly
package that runs **inside your own host**, so it adds no new reader of your community and
answers without any extra SimpleX round trips.

- **Only whoever runs the host installs it**, and grants it exactly what it may do: which
  permissions, whether it may read messages, which internet hosts it may reach (none by
  default), how much storage. The operator sets a ceiling the owner can't exceed.
- **The owner decides who else manages bots.** The **Manage Bots** permission lets a role
  install, update, configure, enable, disable and remove bots below it, and grant them
  permissions it holds itself. Only the owner can give or take away Manage Bots (an
  administrator holds it only when a role gives it), and the owner alone grants a bot the
  sensitive abilities: reading every message, reviewing posts, direct messages, voice and
  network access. Bot logs stay the owner's. Every change names who made it in the audit log.
- **It is sandboxed**: no files, no environment, no sockets, capped memory and CPU per call.
- **Every member can see it**: bots carry a BOT badge, and anyone can read a bot's card with
  its exact grants. Every change is announced.
- **Interactions**: slash, user and message commands with options and
  autocomplete, buttons, selects, Components V2 layouts, modals, and replies only you see.

Bots are written with the SDKs in [zaun-bot](https://github.com/zaunchat/zaun-bot) and installed
with `zaun-host bot install` (or by the community owner, or a member with Manage Bots, from the
app).

- **Registries** list signed bots. `zaun-host bot search` and `bot install APP_ID` read a
  registry's signed catalog, check it with the registry key in `[[bots.registry]]`, then
  check the package's SHA3-256 and signature. `bot install` also takes a file, or an
  `https://` URL whose SHA3-256 you give with `--sha3`.
- **Nothing updates by itself.** `bot update --check` shows what is new and what it asks for.
  An update that asks for more waits for the owner, and the bot keeps running its current
  version meanwhile. A registry can never stop a bot.

```sh
zaun-host bot search  [--registry NAME] [QUERY]
zaun-host bot install --community ID [--registry NAME] [--prerelease] [--grant-all | --grant CAP,...] [--yes] APP_ID[@VERSION]
zaun-host bot install --community ID [--sha3 HEX] [--grant-all | --grant CAP,...] [--yes] FILE|https-URL
zaun-host bot update  --community ID (BOT [FILE|https-URL] | --all) [--check] [--sha3 HEX]
zaun-host bot registry list                      # each registry, its key id, mark and stored serial
zaun-host bot registry reset NAME|KEY_ID [--yes] # forget a registry's stored catalog serial
```

`search`, `install` and `update` ask the running host. `bot registry` reads the config and the
data directory, so it works while the host is stopped. Registries are set in `[bots]`:

```toml
[bots]
install_policy = "any"        # "any", "registries" (only bots a registry lists) or "publishers"
trusted_publishers = []       # publisher key ids, for install_policy = "publishers"
allow_update_checks = false   # true: fetch each registry's catalog once a day and log updates
auto_update = "off"           # "within-grants" applies updates that ask for nothing new
default_registries = true     # the built-in official and community registries

[[bots.registry]]
name = "acme"                                  # a-z, 0-9 and -, not official or community
url = "https://bots.acme.example/catalog.json" # https only
key = "<the key value of the registry's .pub file>"
# mirror_dir = "/srv/acme-registry"            # absolute: read the registry from this directory
# private = true                               # the catalog may be on a private address
```

The official and community registries are built in, with their keys compiled into the host.
Registries you add with `[[bots.registry]]` show their key id and name on their bots, never
Official or Community.

A bot's `http.fetch` gives up after 10 s, and voice playback waits 10 s for a track URL's
first response. For a slower server (a media server next to the host, behind a slow proxy),
raise them in `[bots]`:

```toml
[bots]
http_timeout_secs = 30        # 1..=120: the longest one fetch may take (a bot may ask for less)
media_open_timeout_secs = 30  # 1..=60: a track URL's first response, and each seek's re-open
```

## What's inside

| Crate | What it does |
|---|---|
| `zaun-community-protocol` | The language apps and hosts speak: message formats, signatures, ids, permission rules and a ready-made client session. No networking, so it runs anywhere. |
| `zaun-community-engine` | The host's brain: members, roles, channels, invites, bans, timeouts, lockdown, rate limits, history and sync, stored in SQLite. Also no networking. |
| `zaun-host` | The program you run. It connects the engine to SimpleX through `simplex-client`, a SimpleX client written in pure Rust, built from the [zaun-client](https://github.com/zaunchat/zaun-client) fork. |
| `zaun-bot-runtime` | Runs bots inside the host: WebAssembly components in a sandbox, with only the permissions and abilities the owner granted. |
| `zaun-bench` | Load tests, from 10 to 10 000 members, on local infrastructure only. |

What a community has today:

- **Channels and categories:** text and announcement channels, edits, deletes, reactions
  and history.
- **Attachments:** images and files up to 25 MB by default. They travel as SimpleX files
  over the same post-quantum connections, encrypted with a fresh key for each file, and the
  host checks each one's size and SHA3-256 hash before keeping it. The host uploads each
  file to the file servers once, when it is posted, and reuses that upload for every member
  who downloads it.
- **Voice channels:** join, mute, deafen, and moderators' server mute, move and disconnect.
  Audio never goes through the host. `zaun-client` sends it through the host's TURN relay by
  default, so members don't learn each other's IP addresses. A direct peer-to-peer path is an
  option apps can turn on, and a host with no TURN relay only gets voice from apps that do.
  Calls hold up to 10 members, and audio is encrypted end to end with SFrame (RFC 9605) under keys exchanged with X-Wing, a
  post-quantum hybrid, and signed by each member's key. Relays, the network and a host that
  only passes keys along can't listen in. A host that hands out a fake key for someone could,
  so `zaun-client` pins each member's key the first time it sees it, refuses a changed one, and
  shows a fingerprint people can compare.
- **Roles and permissions:** with per-channel overrides and a management
  hierarchy, so nobody can act above their own rank.
- **Invites:** limited uses, expiry and optional approval.
- **Moderation:** probation for newcomers, kicks, bans, timeouts, suspensions, reports and an
  audit log.
- **Lockdown:** an emergency switch that restricts everyone except the owner during a raid.
- **Rate limits:** layered limits with no IP addresses involved.

Attachment bytes go through XFTP file servers, the official SimpleX ones by default. The host
keeps every file, and `[attachments]` in the config caps the file size, each community's
storage and the transfers at once.

### Moving to a new host

A community isn't tied to its host. The owner hands it to a new host, the old host's operator
runs `zaun-host export` (one encrypted, signed file with everything but invite secrets), and
the new host runs `zaun-host import`, which checks every signature and hash first. Members'
apps follow on their own and keep their identity, roles and history; bans stay in force.

## Run a host

### With Docker (easiest)

```sh
docker run -d --name zaun-host --restart unless-stopped --memory 512m \
  -v zaun-host:/var/lib/zaun-host ghcr.io/zaunchat/zaun-host
docker exec zaun-host zaun-host address   # the address members and owners connect to
```

The first start creates the host's keys, database and config in the `zaun-host` volume,
then serves. There are no ports to publish. The image is Alpine with one static binary, runs
as an unprivileged user, and is built for amd64 and arm64 (Raspberry Pi 4/5).
`deploy/compose.yaml` does the same with `docker compose`.

### From source

You need Rust (the exact version is pinned in `rust-toolchain.toml`) on Linux, x86_64 or
aarch64.

```sh
cargo build --release -p zaun-host
./target/release/zaun-host init --data-dir ./zaun-data   # keys, database, config
./target/release/zaun-host doctor --data-dir ./zaun-data # offline health check
./target/release/zaun-host run --data-dir ./zaun-data    # serve until stopped
./target/release/zaun-host address --data-dir ./zaun-data # (another terminal) the host's address
```

- **Servers:** by default the host uses the official SimpleX servers. To use your own
  `smp-server`, or anyone else's, pass `--smp smp://…` to `init` or list them in
  `smp_servers`.
- **Who can create communities:** `zaun-data/zaun-host.toml` controls this with
  `community_creation`. It is `"closed"` by default; the other values are `"allow_list"` and
  `"open"`.
- **Secrets stay out of the config:** the config file holds no secrets and refuses any you
  paste into it. The host key and the store passphrase are separate files with mode `0600`.
- **Running as a service:** `deploy/zaun-host.service` is a hardened systemd unit, and
  `deploy/Dockerfile` builds a small container image. Both are optional; the single binary
  is enough.

### Rate limits

The host limits what each member, connection, channel and community may do, and the host as a
whole, with token buckets: short bursts are fine, floods are not. A message costs more with many
links or mentions and more at the host when many members are online; uploads also spend bytes.

- **People are never in the way of themselves:** chatting, pasting a long message, reacting,
  opening history or uploading a few files stay far below every limit. New members (a day, no
  role) get half the message and reaction budget; members of a month, moderators and bots twice
  it; the owner four times, and nothing locks the owner out of moderation.
- **Abuse slows down by itself:** the fifth copy of a message in a minute waits, and so does
  the ninth message of one shape ("spam 1", "spam 2", "buy now 37"; never plain numbers, long
  messages or code); a member has at most a few kept uploads in progress at once; a client that
  keeps sending before its `retry_after_ms` cools down (15 s, then 1 min, 4 min, 15 min); a
  join flood tells the moderators (`safety.alert`, suggesting a lockdown) and slows the new
  arrivals; guessing invitations, churning connections and hello floods are paced before
  anything is stored.
- **Bots have budgets of their own:** beyond its member budget, each bot gets about one post,
  one edit and one reaction a second over an hour, 120 HTTP requests and 600 storage writes a
  minute, and all bots together a quarter of the host, so a looping bot never starves members.
  Giving a bot's role Bypass slowmode lets it go four times faster. Refusals tell the bot how
  long to wait and land in its log.
- **Under load** the host drops typing and presence first, then makes bulk reads (history,
  search, sync) from non-moderators wait, so messages and moderation keep flowing.
- **Every refusal says how long to wait** (`RATE_LIMITED` with `retry_after_ms`, `scope` and,
  when it applies, `reason`: `duplicate`, `cooldown`, `overload`, `concurrent` or
  `bot_budget`). Clients wait and send
  what was queued; nothing is dropped silently.
- **Tuning:** `[limits]` in `zaun-host.toml` picks a preset (`small`, `default`, `large`,
  `strict`), the abuse settings and single rules (see `deploy/zaun-host.example.toml`);
  `zaun-host doctor` checks them. The host logs one line a minute with what it refused, by rule
  and sender id, never content.

### Updates

Hosts learn about new releases by themselves: `[update] mode = "notify"` (the default) logs
a newer release, and `zaun-host update check` shows it and what to run. Every release carries a
manifest signed by the project's release key, whose public half is built into `zaun-host`, so
neither GitHub nor a mirror can slip in a binary the project didn't sign, and an update is never
older than what runs.

- **Hands-free:** set `mode = "auto"` (and a `window`, in UTC) and install the binary where the
  host's user may replace it (see `deploy/zaun-host.service`). The host downloads and verifies
  the release, tries it on a copy of `host.db`, stops, backs up its databases, swaps the binary
  and restarts in place. If the new version doesn't come up, it puts the old binary and
  databases back by itself, and skips that version.
- **By hand, once:** `zaun-host update apply` does the same right away; `zaun-host update
  rollback` (host stopped) goes back to the previous version.
- **Docker:** the container only notifies. Pull a new tag (`ghcr.io/zaunchat/zaun-host:<version>`,
  `:<major.minor>` or `:latest`) and recreate the container, or let Watchtower do it.
- `channel = "dev"` follows the prereleases made from every green `main`.

## Soak test

A long run of real clients and hosted bots against one host, on a local SimpleX relay and file
server only, that fails on anything a member or an operator would notice:

```sh
scripts/soak/run.sh quick     # about 8 minutes of workload (plus the build)
scripts/soak/run.sh nightly   # about 90 minutes
```

- **Who:** six clients (the protocol crate's client session over `simplex-client`), passers-by
  who join and leave, a recorder bot that counts every event it gets, and the official
  Counting, Moderation, Welcome, Giveaway and Tickets bots, downloaded from the official
  catalog and checked against its SHA3-256 hashes.
- **What they do:** a seeded workload of posts, edits, deletes, reactions, pins, typing,
  presence, small and multi-chunk attachments, role changes, voice joins, counting moves and
  giveaways.
- **What goes wrong on purpose:** graceful restarts, a crash (SIGKILL), a self-update from the
  previous stable release (its signature checked against the release key), network cuts to the
  relay for everyone or one client, a relay restart, clients asleep, a clock off by a minute or
  two, and with `ZAUN_SOAK_DESYNC=1` a client's ratchets rolled back.
- **What must hold:** every message reaches every member once and in order; nothing is deleted
  that the test or a bot's rules didn't delete; a bot gets each event at most once and misses
  none; running bots show online; clients are ready again soon after each disruption; files
  arrive with the same bytes; the update comes up healthy; the host never panics, exits or
  disables a bot, and its memory, threads and file descriptors stay bounded; `message.send`
  latency stays within budget.

The report (`summary.md`, `results.json`, `resources.csv` and every log) lands in
`target/soak/`. The `Soak` workflow runs it every night and keeps one issue labelled `soak`
open while it fails. The script's header lists the settings (seed, minutes, clients, ports).

## Status

- **Done:** the protocol, the engine and the host. They are tested end to end against a real
  local SimpleX relay: an owner and two members, with a host restart in the middle, and soaked
  nightly (above).
- **Not done yet:**
  - the app side. The Rust client library,
    [`zaun-client`](https://github.com/zaunchat/zaun-client/tree/main/zaun), has its first
    version (join, post, attachments, moderate, voice, an audio player for bots, a local
    cache, permission checks and rich embeds). Its JavaScript/WebAssembly build, for
    browsers, Node.js and Bun, does all of that too, voice included (Chromium and Firefox are
    tested; Safari uses the same standard API but is untested; Node.js and Bun use werift).
    Integration with the Zaun desktop app hasn't started;
  - end-to-end encrypted channels.

## Licence

AGPL-3.0-only. See `LICENSE`.
