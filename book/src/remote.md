# Remote sessions

Run kagan on one machine and use it from another. The host keeps projects, threads, agent programs, plugins, and the database; a desktop remote window, `kg-phone` on iOS, or `kg --host <alias>` controls it over an encrypted connection.

Do not expose the host port to the public internet. Use an SSH tunnel or Tailscale below.

## Quick start

On the server, install and sign in to your agent CLI (for example `claude` or `codex`). Claude and Codex Chat also need Node and `npx` on the server's `PATH` ([Agents & usage](agents.md)).

A newly connected client opens read-only as a **Viewer** until you confirm it on the host — `kg host confirm <device-id>` on a headless server, or **Approve** in **Settings → Remote → This host** on a desktop host — and then becomes an **Operator**.

### Option A — Headless Linux over SSH (zero extra software)

The headless archive has no X11, GTK, or WebKitGTK dependencies. Download `kagan-headless_<ver>_linux_x86_64.tar.gz` or `kagan-headless_<ver>_linux_aarch64.tar.gz` from [Releases](https://github.com/kagan-sh/kagan/releases).

```bash
# on the server
tar -xzf kagan-headless_<ver>_linux_x86_64.tar.gz
sudo install -m 0755 kg /usr/local/bin/kg
kg host install --listen 127.0.0.1:8766   # run as yourself, not with sudo
loginctl enable-linger "$USER"            # keep the service after logout
kg host pair --label "my-macbook"          # copy the kagan://pair?... link

# on your Mac: one terminal holds the tunnel, another pairs and opens the window
ssh -N -L 8766:127.0.0.1:8766 <server>
kg connect 'kagan://pair?…' --alias build --app

# back on the server, once the Mac has redeemed the link
kg host devices                            # copy the new device id
kg host confirm <device-id>
```

`--label` names the client device being paired, so this one is `my-macbook`, not the server. `--auto-confirm` on `kg host pair` approves the redeeming device as an Operator at once; use it only when you trust the link's channel, because anyone who redeems the link becomes an Operator. The link is single-use and short-lived.

If local port `8766` is taken, forward another port (`ssh -N -L 18766:127.0.0.1:8766 <server>`) and generate the link with `kg host pair --label "my-macbook" --advertise 127.0.0.1:18766`.

### Option B — Tailscale (recommended for always-on + iPhone)

Tailscale gives the server, your Mac, and an iPhone a private address in your tailnet; no router ports open and no tunnel process is needed on the phone. Install Tailscale on all three and sign in to the same tailnet.

1. On the server, read its tailnet address with `tailscale ip -4` (for example `100.64.0.10`) and note its MagicDNS name (for example `build.tailnet-name.ts.net`).
2. Bind the host to that address and advertise the MagicDNS name in pairing links:

   ```bash
   kg host install --listen 100.64.0.10:8766 --advertise build.tailnet-name.ts.net:8766
   loginctl enable-linger "$USER"            # on Linux: keep the service after logout
   ```

   Replace the example values with the server's own. Tailnet ACLs decide which devices can reach the port.

3. Pair and connect with no SSH tunnel. On the server, run `kg host pair --label "my-macbook"` (or **Settings → Remote → This host → Generate link**). On your Mac:

   ```bash
   kg connect 'kagan://pair?…' --alias build --app
   ```

   Back on the server, confirm the redeemed device: `kg host confirm <device-id>` (or use the 6-digit code from `kg host pair --code`). The link carries the tailnet endpoint, so the Mac and `kg-phone` connect directly over the tailnet. For the phone, see Option C below.

### Option C — Connect your iPhone (`kg-phone`)

`kg-phone` is not on the App Store yet. Build it from source on a Mac with Xcode: add the simulator target (`rustup target add aarch64-apple-ios-sim` on Apple silicon), run `bash scripts/phone-ios.sh`, and install `target/phone-ios/KaganPhone.app` in the Simulator with `xcrun simctl install booted target/phone-ios/KaganPhone.app`. For a device, run `KAGAN_IOS_TARGET=aarch64-apple-ios KAGAN_IOS_PROFILE=release bash scripts/phone-ios.sh --locked` with signing configured, or take the `phone-ios-ipa` artifact from a **Phone iOS** workflow run. Check [Releases](https://github.com/kagan-sh/kagan/releases) for a published build.

1. Keep the host on Tailscale (Option B); `kg-phone` needs a reachable tailnet endpoint, not an SSH tunnel.
2. On the host, generate a link with `kg host pair --label "iphone" --code`, or **Settings → Remote → This host → Generate link**.
3. On the phone, open `kg-phone` and on **Connect** paste the link into **Pairing link**, enter a **Device name**, and tap **Pair & Connect**. `--label` sets the device label the host shows (`kg host devices`); the phone's **Device name** is the name used in its pairing handshake — use the same name for both. The phone shows its device id while it waits.
4. Approve it from the host: on a desktop host click **Approve** in **Settings → Remote → This host**; on a headless server run `kg host confirm <device-id>` (or `kg host confirm <code>` with the 6-digit code). The screen connects automatically once approved; **Connect now** checks again.

Live threads appear in **Threads**. Pending questions and approvals appear in **Approvals**; answer them with a signed approval receipt. File changes and diffs stay on the desktop.

## Pair, verify, and revoke

A pairing link (`kagan://pair?...`) is single-use and short-lived. Redeeming it registers a pending device; only the local host socket with its host token can create a link or approve a device. A remote client cannot do either.

### Desktop app

On the host, open **Settings → Remote → This host**:

1. Turn on **Remote access**.
2. Click **Generate link**, then **Copy link**.
3. Have the device redeem the link. The row shows the redeeming device's short fingerprint and id; **Approve** becomes enabled only after a device redeems it.
4. Check that the fingerprint and id match the device, then click **Approve**. **New link** replaces the current link.

Paired devices are listed under **This host** with their label, scope, fingerprint, and id. Click **Revoke** beside a device to revoke it and disconnect its live sessions immediately. Turning **Remote access** off disconnects every live session.

On the client, open **Settings → Remote → Remote hosts**:

1. Paste the pairing link into **Pairing link** and enter a **Host alias**.
2. Click **Pair host**.
3. Click **Connect** on the saved host to open a dedicated remote window for that alias. **Remove** deletes the saved alias.

One remote window connects to one host. A headless server has no **This host** UI; use the CLI.

### CLI

On the host:

```bash
kg host pair --label "my-macbook"       # prints a kagan://pair?... link
kg host pair --label "iphone" --code    # also prints a 6-digit code
kg host confirm <code-or-device-id>     # approve the redeemed device
kg host devices                         # list id, label, scope, and state
kg host revoke <device-id>              # revoke and disconnect its sessions
```

`--label` names the device being paired. Use `--advertise <host:port>` on `kg host pair` to choose the endpoint in the link. `--auto-confirm` approves a redeemed device automatically and requires the same local host authority as confirmation.

On the client:

```bash
kg connect 'kagan://pair?…' --alias build    # redeem and save the alias
kg connect build --app                       # open the remote window
kg connect 'kagan://pair?…' --alias build --app
kg --host build thread list                  # run any kg command on the host
```

`kg connect` without `--app` pairs, saves the alias, and prints the paired host and device ids. With `--app` it opens the remote window. Once an alias is saved, every `kg` command accepts `--host <alias>`, and `kg connect <alias> --app` opens its remote window. `kg host confirm` accepts the pending device id or the 6-digit code from `kg host pair --code`; approving a code before a device has redeemed it is refused.

## What works remotely

| Surface | Status | Notes |
| --- | --- | --- |
| Terminal | Works | Remote desktop window, `kg --host <alias>`, and `kg-phone` Terminal. |
| Chat | Works | ACP transcripts, prompts, steering, and approvals with signed receipts. |
| Diffs | Limited | Review and Changes work in a remote desktop window; `kg-phone` shows **Changes stay on desktop**. |
| Automations | Works | Schedules and runs stay on the host; manage in the remote window or with `kg --host <alias> automation …`. |
| Skills | Works | Skills live on the host; manage in the remote window or with `kg --host <alias> skill …`. |
| Browser | Local-only | The Browser tab is a client window surface; an agent on a headless host cannot drive it. |
| Preview | Limited | Opens changed files from a thread; no local folder picker. |
| Plugins | Limited | Plugins, including VSCodium, run on the host. Remote Settings → Installed is read-only; install on a headless host with `kg --host <alias> plugin install …` and approve the install card in the remote window or `kg-phone`. |
| Folder picker | Local-only | **Add project** asks for a host folder path instead of opening your local picker. |
| Attachments | Limited | Images are sent inline; non-image local files are refused. |
| Theme, layout & keymap files | Local-only | **Open themes folder**, **New theme**, **Open layouts folder**, **Export…**, and **Import…** are disabled in a remote window. |

A remote window shows its host alias badge in the page header and native window title. When the connection drops, an inline banner shows **Reconnecting to `<alias>`…** or **Disconnected from `<alias>`** with **Reconnect**, and returns to the remote work once the host answers.

## Operations & troubleshooting

- **Keep the service after logout (Linux):** run `loginctl enable-linger "$USER"` on the server so the systemd user service keeps running after SSH disconnects and reboots. `kg host status` shows whether the host socket and service are up.
- **Never run `kg host install` with `sudo`:** the service must run as your user so it sees your projects, agent CLI, and `~/.kagan`. Use `sudo` only to install the binary if needed.
- **Run in the foreground instead:** `kg host run --listen 127.0.0.1:8766` serves the same host without installing a service. `kg host uninstall` removes the service.
- **Disconnects vs. restarts:** closing the remote window, locking the phone, or losing the network leaves agents running on the host; reconnecting resumes the same live sessions. `kg host stop`, `kg host start`, and `kg host install` restart the host process and kill live PTYs and agent sessions; threads stay in history and can be started again.
- **Link expired or already used:** pairing links are single-use and short-lived. Generate a new one with `kg host pair` (or **New link**). `kg host devices` lists paired and pending devices; `kg host revoke <device-id>` disconnects a device immediately.
- **Viewer vs. Operator:** a newly redeemed device starts as a read-only **Viewer** until approved; it becomes an **Operator** after `kg host confirm <code-or-device-id>` or **Approve**. A Viewer can read threads but not send input or change anything. No remote session can quit or update the host.

## Security & architecture

A **host** is one kagan instance owning one machine's work: a headless server running `kg host`, or the desktop app with **Remote access** on in Settings. A client holds a connection to that host and never runs projects or agents locally. Agents run on the host, not in the client; when a client reconnects it reads missed events from the host's store and resumes the same live sessions.

Every remote connection uses **Noise IK** with mutual authentication. The host and each paired device have their own **Ed25519** identity. The client verifies the host's public key from the pairing link, and the host accepts only device keys in its signed paired-device store. Approvals answered from a remote client carry a device-signed **receipt** bound to the connection, thread, action, and the exact prompt, fields, and detail shown, so a prompt cannot be swapped in transit. There is no kagan cloud account or relay.

Only the local host socket with its host token can create a pairing link or approve a device; no TCP or remote session can do either. A non-loopback bind accepts only paired devices over Noise IK; loopback is for SSH forwarding. Revoking a device or turning off the listener disconnects its live sessions immediately. `kg host install` writes and starts the platform service (`systemd --user` on Linux, `launchd` on macOS, a scheduled task on Windows); `kg host status`, `kg host start`, `kg host stop`, and `kg host uninstall` manage it. `--listen` accepts `<port>`, `127.0.0.1:<port>`, or `<ip>:<port>`; `--advertise <host:port>` sets the endpoint written into pairing links.
