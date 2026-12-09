//! The text `zaun-host help` prints.

/// The text `zaun-host help` prints.
pub const USAGE: &str = "\
zaun-host: the Zaun community host over SimpleX (AGPL-3.0-only)

USAGE:
  zaun-host init --data-dir D [--smp smp://FP@HOST[:PORT]]... [--xftp xftp://...]... [--config F]
      Create D (host.key, secret.key and simplex.key mode 0600, host.db) and a config
      (default D/zaun-host.toml). Refuses to overwrite. Without --smp the host uses the
      official SimpleX servers (simplex-client's presets). D defaults to $ZAUN_HOST_DATA_DIR.
  zaun-host run     [--config F | --data-dir D] [--passphrase-file P]   Serve until killed
                                                                        (alias: serve)
  zaun-host address [--config F | --data-dir D]   Print the SimpleX address (after one run)
  zaun-host id      [--config F | --data-dir D]   Print the host id and public key
  zaun-host status  [--config F | --data-dir D] [--passphrase-file P]
      Check config, files and permissions
  zaun-host doctor  [--config F | --data-dir D] [--passphrase-file P]
      Offline, read-only checks (config, data directory modes, keys, lock, host.db
      schema and integrity, SimpleX store, relays, memory, disk encryption), each ok /
      warn / FAIL; exits non-zero on any FAIL. Connects to nothing; safe while `run` is
      serving.
  zaun-host backup  [--config F | --data-dir D] DIR
      Copy host.db and the SimpleX store (SQLite online backups), stored attachment
      files, bot storage and the key files into the new directory DIR (mode 0700). Safe
      while `run` is serving. The copy holds every secret: keep it encrypted.
  zaun-host restore [--config F | --data-dir D] DIR
      Put a backup back into the data directory, replacing what is there, and give
      host.db a new incarnation so clients resync. Stop `run` first.
  zaun-host export [--config F | --data-dir D] --community ID --out FILE --passphrase-file P
      Write one community (its members, roles, channels, bans, admission policy, history,
      audit log and stored attachment files) to a new bundle FILE, signed by this host and
      encrypted with the passphrase in P (mode 0600, at least 16 bytes). Invitation secrets
      never leave. Prints the manifest hash for the owner to approve. Stop `run` first.
  zaun-host import [--config F | --data-dir D] --passphrase-file P --approval A [--descriptor F] [--dry-run] FILE
      Load a bundle. A is the owner's export approval of this bundle (JSON `bytes`/`sig`,
      signed by the community's current root key over the manifest hash export printed).
      The owner's descriptor in force must delegate the community to this
      host: it is in the bundle when the owner published it on the old host before the
      export, else give it as F (JSON with `descriptor` and `delegation`). Stop `run` first.
      --dry-run checks everything (the approval only when given) and prints who could run
      the community and which bots come with what grants, then keeps nothing.
  zaun-host purge [--config F | --data-dir D] --community ID --yes
      Delete a community for good: every row (history, members, bans, audit log, bots),
      its attachment files and its bots' storage, then compact host.db. Stop `run` first.
      Copies members already received are not reachable from here.
  zaun-host compact [--config F | --data-dir D]
      VACUUM host.db and truncate its WAL, so deleted rows leave no copy in free pages.
      Stop `run` first.
  zaun-host dev --bot FILE [--config KEY=VALUE]... [--data D]
      DEVELOPMENT ONLY: a throwaway local community with no SimpleX networking (no relay,
      no file server) for the bot in FILE (a .zbot package or a .wasm component), installed
      with everything it asks for granted. #general, #moderation, a voice channel
      (signalling only), and two members: \"you\" (the owner) and \"tester\". Speaks JSON lines
      on stdin and stdout (requests say, command, click, submit, reload, config, commands,
      quit; out ready, event, log, crash, file, reply); `zbot dev` is its front end.
      `reload` swaps in a new build as an update of the same bot, keeping its storage.
      State lives in a new temporary folder, or in D, which must be new, empty or an earlier
      dev run's (marked .zaun-dev): it is emptied first and never a real host's.
  zaun-host bot search  [--registry NAME] [QUERY]
  zaun-host bot install --community ID [--registry NAME] [--prerelease] [--grant-all | --grant CAP,...] [--yes] APP_ID[@VERSION]
  zaun-host bot install --community ID [--sha3 HEX] [--grant-all | --grant CAP,...] [--yes] FILE|https-URL
      Without --grant, what the bot asks for is shown and granted on yes; --grant-all grants
      it without asking; --yes alone grants nothing (add grants later with `bot grant`).
  zaun-host bot list    [--community ID]
  zaun-host bot info    --community ID BOT
  zaun-host bot update  --community ID (BOT [FILE|https-URL] | --all) [--check] [--sha3 HEX]
  zaun-host bot registry list | reset NAME|KEY_ID [--yes]
  zaun-host bot grant   --community ID BOT [--permissions DECIMAL] [--capabilities CAP,...]
  zaun-host bot config  --community ID BOT [--set KEY=VALUE]... [--value-file KEY=FILE]...
                        [--unset KEY]... [--list]
      --value-file reads the value from FILE (- for stdin; one trailing newline dropped),
      for secrets that should not sit in shell history or the process list.
  zaun-host bot enable | disable | remove | logs [--follow]  --community ID BOT
      Hosted bots (ADR-0019), through the running host's control socket
      (<data_dir>/control.sock). BOT is its id or app id. install shows what the bot asks for
      in plain words and asks first unless --yes. config sets the settings the bot's
      manifest declares (secret values print as ••••). CAP: message_content, members,
      presence, timers, attachments, voice, dms, storage:<MiB>, network:<host>,
      local_network:<host:port>. Every bot option also takes --config F | --data-dir D.
      An argument with / or ending in .zbot is a file (write ./name for a file without
      .zbot), https://... is a URL, anything else is an app id resolved through the
      registries in [bots] (their signed catalogs are verified first). update without a
      package uses the registry the bot came from; --check only reports updates,
      advisories, yanks and revoked keys. An update that asks for more waits for the owner.
  zaun-host update check [--channel stable|dev]
  zaun-host update apply [--channel stable|dev] [--yes]
  zaun-host update rollback [--yes]
      This host's own updates. Releases are verified against the release key compiled
      into this binary (then size and SHA-256), never downgraded, and tried on a copy of
      host.db before anything is replaced. check: what is available, and whether this
      install can take it (or the commands to do it by hand). apply: download, verify, try,
      then back up the databases and the binary into <data_dir>/update/previous/ and swap
      it in; a running host applies it within seconds and restarts in place, a stopped one
      on its next start. If the new version does not come up healthy, it rolls back by
      itself. rollback (host stopped): put back the previous binary and the databases from
      before the update, under a new incarnation; what happened since is lost. [update] in
      the config: mode = \"notify\" (default) | \"auto\" | \"off\", channel, check_hours,
      window (UTC), health_secs, url, http_proxy. In a container it only notifies.
  zaun-host help | version

The config defaults to $ZAUN_HOST_CONFIG, else /etc/zaun-host/zaun-host.toml.
The store passphrase comes from --passphrase-file, else $ZAUN_HOST_PASSPHRASE, else
$CREDENTIALS_DIRECTORY/zaun-host-passphrase (systemd), else passphrase_file (default
<data_dir>/simplex.key), never the config itself. Nothing here prints keys, passphrases
or message content.
";
