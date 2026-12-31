# Remote sessions

Run kagan on one machine and use it from another. The host keeps projects, threads, agent programs, plugins, and the database; a desktop remote window, `kg-phone` on iOS, or `kg --host <alias>` controls it over an encrypted connection.

Do not expose the host port to the public internet. Use [Tailscale](#tailscale-recommended) or an [SSH tunnel](#ssh-port-forwarding); kagan's transport is encrypted and mutually authenticated either way.

## How it works

A **host** is one kagan instance owning one machine's work. It can be a headless server running `kg host`, or the desktop app with **Remote access** on in Settings. A client holds a connection to that host and never runs projects or agents locally.

Agents run on the host, not in the client. Closing the desktop app, locking the phone, or losing the network does not stop a running thread. When a client reconnects, it reads missed thread events from the host's store and resumes the same live sessions.

Every remote connection uses **Noise IK** with mutual authentication. The host and each paired device have their own Ed25519 identity. The client verifies the host's public key from the pairing link, and the host accepts only device keys in its signed paired-device store. Approvals answered from a remote client carry a device-signed receipt bound to the connection, thread, action, and the exact prompt, fields, and detail shown, so a prompt cannot be swapped in transit. There is no kagan cloud account or relay.

A newly redeemed device starts as a read-only `Viewer`. After the host approves it, it becomes an `Operator`. No remote session can quit or update the host. Revoking a device or turning off the listener disconnects its live sessions immediately.

## Headless Linux server

Release archives include a headless Linux build with no X11, GTK, or WebKit2GTK dependencies. Download `kagan-headless_<ver>_linux_x86_64.tar.gz` or `kagan-headless_<ver>_linux_aarch64.tar.gz` from [Releases](https://github.com/kagan-sh/kagan/releases).

```bash
tar -xzf kagan-headless_<ver>_linux_x86_64.tar.gz
sudo install -m 0755 kg /usr/local/bin/kg
```

Install the user-level service, which keeps running without the desktop app:

```bash
kg host install --listen 127.0.0.1:8766
```

To run the host in the foreground instead:

```bash
kg host run --listen 127.0.0.1:8766
```

`kg host install` writes and starts the platform service (`systemd --user` on Linux). `kg host status`, `kg host start`, `kg host stop`, and `kg host uninstall` manage it. `--listen` accepts `<port>`, `127.0.0.1:<port>`, or `<ip>:<port>`; a non-loopback address accepts only paired devices over Noise IK. `--advertise <host:port>` sets the endpoint written into pairing links when it differs from the bound address.

## Tailscale (recommended)

Tailscale gives the host and each client a private address in your tailnet, including an iPhone running the Tailscale app. No router ports are opened and no extra tunneling process is needed on the phone.

1. Install Tailscale on the host server, the desktop computer, and the iPhone, and sign in to the same tailnet.
2. Find the server's tailnet address with `tailscale ip -4` (for example `100.64.0.10`), or use its MagicDNS name.
3. Bind the host to that address and advertise the tailnet name for pairing links:

   ```bash
   kg host install --listen 100.64.0.10:8766 --advertise build.tailnet-name.ts.net:8766
   ```

   Replace the example address and name with the server's own. `kg host run --listen ... --advertise ...` works the same way. Tailnet ACLs decide which of your devices can reach the port.
4. Pair each client as described below. The pairing link carries the tailnet endpoint, so the desktop window and `kg-phone` connect directly over the tailnet.

## SSH port forwarding

The host stays on loopback and the client opens an SSH tunnel. No server port is exposed and no extra software is needed beyond an SSH login. This works for the desktop app and `kg` CLI; `kg-phone` on iOS needs Tailscale instead.

1. On the server, bind the host to loopback:

   ```bash
   kg host install --listen 127.0.0.1:8766
   ```

2. On the client computer, forward local port `8766` to the server's loopback port:

   ```bash
   ssh -L 8766:127.0.0.1:8766 <server>
   ```

   Keep the SSH session open while connected, or add `-N` to hold the tunnel without opening a shell.
3. On the server, run `kg host pair` (below) and use the printed link on the client. Its `127.0.0.1:8766` endpoint goes through the tunnel, and Noise IK still authenticates both ends.

If local port `8766` is already taken, forward another port, for example `ssh -L 18766:127.0.0.1:8766 <server>`, and generate the link with a matching endpoint: `kg host pair --advertise 127.0.0.1:18766`.

## Pair, verify, and revoke

A pairing link (`kagan://pair?...`) is single-use and short-lived. Redeeming it registers a pending device and makes it available for approval. Only the local host socket with its host token can create a link or approve a device; a remote client cannot do either.

### Desktop app

On the host, open **Settings → Remote → This host**:

1. Turn on **Remote access**.
2. Click **Generate link**, then **Copy link**.
3. Have the device redeem the link. The row shows the redeeming device's short fingerprint and id, and **Approve** becomes enabled only after a device redeems it.
4. Check that the fingerprint and id match the device, then click **Approve**. **New link** replaces the current link.

Paired devices are listed under **This host** with their label, scope, fingerprint, and id. Click **Revoke** beside a device to revoke it and disconnect its live sessions immediately. Turning **Remote access** off disconnects every live session.

On the client, open **Settings → Remote → Remote hosts**:

1. Paste the pairing link into **Pairing link** and enter a **Host alias**.
2. Click **Pair host**.
3. Click **Connect** on the saved host to open a dedicated remote window for that alias. **Remove** deletes the saved alias.

One remote window connects to one host. A headless server has no **This host** UI; use the CLI below to create and confirm links.

### CLI

On the host:

```bash
kg host pair --label "build server"     # prints a kagan://pair?... link
kg host pair --code --label "phone"     # also prints a 6-digit code
kg host confirm <code-or-device-id>     # approve the redeemed device
kg host devices                         # list id, label, scope, and state
kg host revoke <device-id>              # revoke and disconnect its sessions
```

Use `--advertise <host:port>` on `kg host pair` to choose the endpoint in the link. `--auto-confirm` approves a redeemed device automatically and requires the same local host authority as confirmation.

On the client:

```bash
kg connect 'kagan://pair?…' --alias build    # redeem and save the alias
kg connect build --app                       # open the remote window
kg connect 'kagan://pair?…' --alias build --app
kg --host build thread list                  # run any kg command on the host
```

`kg connect` without `--app` pairs and saves the alias, and prints the paired host and device ids. With `--app` it opens the remote window. Once an alias is saved, every `kg` command accepts `--host <alias>`, and `kg connect <alias> --app` opens its remote window. `kg host confirm` accepts the pending device id or the 6-digit code from `kg host pair --code`; approving a code before a device has redeemed it is refused.

### `kg-phone` on iOS

1. On the host, generate a pairing link with **Settings → Remote → This host** or `kg host pair`.
2. Open `kg-phone`. On the **Connect** screen, paste the link into **Pairing link**, enter a **Device name**, and tap **Pair & Connect**. Use **Paste** if the clipboard has the link.
3. The phone shows **Waiting for approval on Kagan Desktop…** and its device id. On the host, verify the fingerprint and id and click **Approve** or run `kg host confirm <device-id>`. The screen connects automatically once approved; **Connect now** checks again.
4. Live threads appear in **Threads**. Pending questions and approvals appear in **Approvals**; answer them with a signed approval receipt. File changes and diffs stay on the desktop.

## Remote windows

A remote window has a host alias badge in the page header (**Remote · `<alias>`**) and in the native window title. When the connection drops, an inline banner shows **Reconnecting to `<alias>`…** or **Disconnected from `<alias>`** with **Reconnect**, and returns to the remote work once the host answers.

Local-only surfaces are limited while the window is remote:

- **Add project** asks for a **Host folder path** on the host instead of opening a local folder picker.
- **Plugins**, including VSCodium, run on the host. Settings → Installed shows **Plugins run on the host** instead of local plugin controls; install and manage plugins from a window on that host.
- Theme file actions (**New theme**, **Open themes folder**, opening a broken theme file) are disabled. Theme files live on the host.
- Layout and keymap file actions are disabled: **Open layouts folder**, **Export…**, and **Import…** operate on your local computer, not the host.
- Preview opens from a changed file in the thread, not from a local folder picker. Non-image local files cannot be attached to a remote prompt; images are sent inline.

The host keeps running when a remote window closes, so its threads and agents continue until stopped on the host.
