# Certificates

[Manual](README.md) · Deutsch: [Zertifikate](../de/certificates.md)

The certificate tool monitors a folder of certificates, creates keys and certificate signing requests (CSR), displays certificate files, checks TLS servers and manages certificates in Nginx Proxy Manager (NPM). It opens with **Tools > Certificates** and has the sections **Overview**, **Request**, **View** and **Check server**. This page applies to Werkterm 1.8.

Whether the tool opens as a tab or in its own window is set by **Settings > General > Open tools as**.

## Set the main folder

On first opening, the overview asks for a main folder. Change it later with **Change…** in the overview or under **Settings > General > Main folder for certificates**.

1. In the overview, click **Choose folder…**.
2. Choose a folder where requests and certificates should be stored.

For every request, Werkterm creates a folder `<domain>-<date>` with the CSR and the key. Put issued certificates (`.crt`, `.cer`, `.pem`) into the matching domain folder. For existing certificates without a request, create a folder of your own. The button **Note** repeats this explanation.

## Use the overview

The overview lists the domain folders with validity, state and the check whether certificate and key match.

States: **Request pending**, **Valid**, **Expires soon**, **Expired**, **Does not match key**, **Not yet valid**, **Certificate only**, **Empty**.

| Control | Effect |
| --- | --- |
| **Search** | Filters by text |
| **Sort by** | **Needs attention**, **Expiry date**, **Issue date**, **Request date**, **Domain**; **Descending** reverses the order |
| **Group by** | **None**, **Project**, **Expiry month**, **State** |
| **Only needing attention** | Hides unremarkable entries |
| **Copy expiry list** | Copies the list of expiry dates |
| **Open folder** | Opens the main folder in the file manager |

### Use projects

Projects group domain folders. **New project…** creates one (project name without `/ \ : * ? " < > |`, no trailing dot). **Move to project…** assigns a request folder.

### Export a certificate

1. For an entry, choose **Export…**.
2. Choose the **Format**: PEM certificate only, PEM with chain (`fullchain.pem`), DER, PKCS#7 (PEM or DER) or PKCS#12 (`.pfx` with key and chain).
3. For PKCS#12, set an **Export password**. The file contains the private key; the password protects it. PKCS#12 needs exactly one matching key file in the folder. If the key is encrypted, Werkterm asks for the **Key passphrase**.
4. Choose the target file.

### Archive and delete

Warning: **Permanently delete** removes folders for good. Key files are not securely overwritten. Use **Export first…** beforehand.

1. **Archive** moves a folder or project into the archive. The dialog shows the number of requests, keys and certificates and the usage in NPM.
2. **Show archive** lists the archive; there, **Restore** or **Permanently delete**. Deleting requires the confirmation **The key and certificate are no longer needed**.

Archiving affects only the local copy. NPM continues to run unchanged.

## Create a request

The section **Request** creates a key and a CSR in one step in the main folder.

1. Choose the **Certificate type**: **Single domain** (optionally **Include www variant**), **Multiple domains (SAN)** or **Wildcard** (covers `*.example.com` and `example.com`).
2. Enter the **Domain**, for example `example.com`. Enter internationalized domains as `xn--…`. For SAN, add further names with **Add**.
3. Optionally fill in the fields under **Organization**. For DV certificates, the CA ignores this data.
4. Choose the **Key type**. A **Passphrase (optional)** encrypts the key with AES-256. Without a passphrase, nginx and Apache can read it directly.
5. Click **Create request**. The result shows folder and names; **Copy CSR** puts the request on the clipboard, **Go to overview** switches back.

Profiles store organization data: **Save profile**, **Delete profile**, **Set as default**, **Linked project**. If the organization data you enter matches a profile, Werkterm selects that profile in the field **Profile** and reports it below the form. This happens only while the profile selection is empty or was set by Werkterm itself. Werkterm does not replace a default profile or your own choice.

### Profiles from certificates and requests

The cards in the overview and the section **View** show in the field **Profile** which profile belongs to a certificate or request. **View** shows only the automatic assignment; saved assignments and **Change** exist only on the overview cards. The assignment is automatic when organization, locality, state and country of the certificate match a profile. Case and extra spaces are ignored. Certificates without these fields match no profile. An automatic assignment carries the mark **automatic**; if several profiles match, Werkterm names the number of further ones.

1. For **No matching profile**, choose **Save as profile** (overview and **View**), enter a profile name and click **Save**. The profile takes over organization, locality, state and country of the certificate or request.
2. To assign another profile or none to a request folder, choose **Change** on its overview card, pick **Automatic (…)**, a profile or **No profile** in the list and click **Apply**.

The assignment stays stored on this device. It follows the profile when it is renamed and the request folder when it moves to another project.

## View a certificate

The section **View** shows certificates, chains, CSRs and PKCS#12 files.

1. Choose **Open file…**. Alternatively, choose **Open as certificate** in the [SSH browser](ssh-browser.md).
2. For PKCS#12 or encrypted files, enter the **File password**.
3. The cards show subject, issuer, validity, subject alternative names (SAN), key usage, fingerprints and more.

Werkterm never displays private keys. If a chain is not ordered, Werkterm points this out.

## Check a server

The section **Check server** reads the certificate chain of a TLS server.

1. Enter the **Host**, for example `server.example.com`, and the **Port** (for example 443).
2. Optionally set the **Server name (SNI, optional)**.
3. Click **Fetch chain**.

The display shows address, TLS version, cipher suite, name check and the chain. The function only displays and performs no trust check. Werkterm connects only to the target you entered.

## Manage Nginx Proxy Manager

Werkterm can view and change certificates in Nginx Proxy Manager instances. Access happens only on click or when opening the overview, not in the background.

### Set up a connection

1. In the overview, choose **NPM connections…**, then **Add connection**.
2. Choose the **Connection method**:
   - **Via SSH session (recommended)**: access through an SSH tunnel of a saved session. The target is seen from the SSH server; `localhost` is the SSH server itself.
   - **HTTPS**: Werkterm remembers the SHA-256 fingerprint of the server certificate (**Trust fingerprint**). If it changes, Werkterm asks before replacing it.
   - **HTTP (unencrypted)**: only after **Allow unencrypted connection**; password and token travel unencrypted over the network.
3. Enter the **Email** and **Password** of the NPM user. The password is stored in the keyring, the sign-in token only in memory. With two-factor sign-in, Werkterm asks for the **One-time code**.

### Edit certificates

The NPM user role (**Read only** or **Read and write**) determines which actions are possible.

| Action | Effect |
| --- | --- |
| **Create Let’s Encrypt certificate…** | NPM requests a certificate with the HTTP method; port 80 must be reachable for all domains, no DNS method. The Let’s Encrypt terms must be accepted. |
| **Renew…** | Let’s Encrypt certificates only |
| **Assign…** | Assigns a certificate to a proxy host; Force SSL, HTTP/2 and HSTS stay unchanged |
| **Delete…** | Deletes the certificate from NPM permanently; NPM refuses while it is assigned |
| **Upload to NPM…** | Uploads a local certificate, as new or replacing (own certificates only). The private key is sent to NPM. |

Some actions take minutes.

## View server certificates (from 1.8.0)

The overview also shows the certificates of Apache servers that Werkterm queries through a saved SSH session. Only Apache is supported. Werkterm queries the configured servers when the overview opens and when you switch back to the section **Overview**, after editing a server and with **Refresh**; it does not query in the background.

### Add a server

1. In the overview, choose **Manage servers**, then **Add server**.
2. Enter a **Name** and choose the saved SSH session under **Session**.
3. Optionally enable **Use sudo to read keys and protected configuration**. The **sudo password** is stored in the keyring and goes to sudo only when sudo asks for it. With `NOPASSWD`, none is needed.
4. Optionally choose the server's store under **Certificate store**: **None**, **One folder, entries named Domain-YYYY.MM-YYYY.MM** or **Folders by domain and period, with separate roots for certificates, keys and CSRs**. Alternatively click **Detect store** (see below).
   - For one folder, enter the **Scheme folder (optional)**, for example `/etc/apache2/cer` (absolute path). It contains certificate folders such as `fqdn-2025.07-2026.06`.
   - For folders by domain and period, enter the **Certificate folder (required)** and optionally **Key folder (optional)** and **CSR folder (optional)**. Periods are named `MM.YYYY-MM.YYYY` or `YYYY.MM-YYYY.MM`.
5. Set **Days before expiry warning** (1 to 365).
6. **Save**.

### Detect the store

**Detect store** reads the Apache configuration of the server once and proposes the store. The button is active only after a **Session** is chosen. Werkterm reads neither certificates nor keys.

1. In the server dialog, click **Detect store**.
2. Check the proposal: **Detected: …** names the store (**Folders by domain and period** or **One folder for all domains**) and how many TLS vhosts follow it. Below it are the certificate, key and CSR folders. **Key folder not detected** means no known path scheme could be derived from the vhost paths; Werkterm does not check whether the folder exists. **CSR folder not found** means none of the candidates derived from the certificate folder exists on the server. Neither proves that a folder is missing; you can fill in the fields by hand.
3. **Apply** enters the proposal in the fields, **Discard** closes it.
4. **Save** stores the server configuration and closes the editor. Nothing changes until then.

If Werkterm finds no store, it reports **No store detected: no TLS vhosts** or **No store detected: paths follow no known pattern**.

### Read the result

For each server, the overview shows a section **Server: <name>** and, for each virtual host with TLS, a card: **Configuration file**, **Certificate chain**, **Key** (matches or not, missing, encrypted, not readable), **Name coverage**, **Subject common name (CN)** and validity. Werkterm hides hosts without TLS. Werkterm does not evaluate hosts with macros or variables; hosts in `<IfModule>` are marked.

- **Sort**: **Urgency**, **Expiry date**, **Name**.
- **Refresh** queries the server again.
- If a scheme folder is set, Werkterm shows each entry as **Used** or **Not used by any vhost**.
- If the sudo password is missing or sudo rejects it, **Set sudo password** appears.

### Prepare a renewal

For a server certificate, Werkterm creates a key and a CSR for the next period. A main folder must be set. You import the issued certificate locally and then install it with **Install on server** (see below).

1. On the certificate's card, choose **Prepare renewal**. The action is in the **More actions** menu; during the expiry warning or for an expired certificate it sits directly on the card.
2. Check the names, **Period** and **Key type**. Werkterm proposes the next period according to the server's scheme, takes over the names of the current certificate and picks a key of the same type: EC keeps its curve, RSA becomes at least 3072 bits, Ed25519 or an unknown type becomes RSA 3072 with a warning. Period and key type can be changed.
3. Read the notes on the names. Werkterm does not put the `www.` name of the main domain (CN) into the request; it appears as an option for ordering, and many CAs add it themselves.
4. Click **Prepare renewal**.
5. Submit the CSR to the CA. Take over the issued certificate (PEM, CRT, CER, CA bundle, P7B or the CA's ZIP) with **Import certificate**, either on the card or, for the prepared renewal, in the overview. The renewal then shows **Certificate imported, ready to install (…)**.
6. Install the certificate on the server (see [Install on the server](#install-on-the-server)).

Where key and CSR are created depends on the server:

- **With a scheme folder:** Werkterm creates key and CSR with `openssl` on the server, in a new period folder next to the current one (owner root, key 0600, CSR 0644). Werkterm never reads the private key; it only checks the returned CSR (signature, names). sudo works as for the query. If a step fails, Werkterm removes what it created.
- **Without a scheme folder**, or for a certificate outside the scheme (for example a `-current` folder that is a symlink): key and CSR are created locally in a request folder in the main folder. Optionally a passphrase protects the key.

Renewals in server mode appear only in the section of their server, not in the local list:

- The vhost's row shows the status (**Renewal prepared** or **Certificate imported, ready to install**) with the actions. **Show folder** opens the full card of the local folder below it.
- Renewals that no row shows are in the collapsed group **More renewals (n)** at the end of the section. These are installed and unassignable renewals, and all of them while the server query is not loaded.
- The section header shows the number of renewals (for example **2 renewals**).
- When grouped by project, the project section states how many of its renewals are listed with their servers (**1 renewal is listed with its server.**). If all folders are listed with their servers, the local list says **All folders are listed with their servers.**
- Renewals whose server entry has been deleted stay in the local list.

The server query shows the prepared periods per certificate (**Renewal prepared**).

#### Install on the server

Werkterm places the imported certificate in the period folder, adjusts the Apache configuration and backs up the originals first. Target platform is the Apache server reached over SSH (the commands run as root through sudo and, among other things, need `flock`, `sha256sum` and GNU `stat`). Werkterm does not reload Apache by itself; that is a separate step.

Prerequisites:

- The renewal is prepared in server mode (key and CSR are on the server) and belongs to exactly this certificate.
- The issued certificate is imported. If it already is the served one, Werkterm does not offer the installation.
- The server has been queried and the vhost's card is visible.
- sudo is enabled for the server (**Use sudo to read keys and protected configuration**): either `NOPASSWD` or a **sudo password** stored in the keyring. Without sudo, installing is blocked.
- Reloading expects the `apache2` service as on Debian/Ubuntu (systemd unit `apache2` or pid file `/var/run/apache2/apache2.pid` or `/run/apache2/apache2.pid`).

Warning: The installation changes files on the server (new files and folders, lines of the Apache configuration, possibly symlinks). Read the preview first. Do not run it against a production server whose way back you have not checked.

1. On the renewal, choose **Install on server**. Werkterm loads the preview from the server.
2. Check the preview:
   - **New files** (certificate, and **Chain** if the chain is kept separate) and **New folders** with mode and owner.
   - **Changes to the Apache configuration**: per line **Before:** and **After:**, or **Line is removed**. If a directive reaches the certificate through a symlink, Werkterm retargets the symlink (**Symlinks**: points to … now, to … afterwards) instead of changing the line. If no line changes, it says **No line of the configuration changes.**
   - **Backup of the originals:** a folder `/var/backups/werkterm/<timestamp>` (UTC, `YYYYMMDD-HHMMSS`).
   - **Checks**: the key matches the certificate, all previous names are in the new certificate, the certificate is valid at this time (**Passed**, **Note**, **Error**). If the key does not match or names are missing, installing stays blocked. A certificate that is not valid yet or has expired shows a **Note** and does not block.
   - Notes, among others: a client CA file (`SSLCACertificateFile`) stays unchanged; Apache still reads a file from the old period folder (do not delete the old folder); a retargeted symlink may also be used by programs outside Apache.
3. Optionally enable **Bundle chain into the certificate**. The intermediate certificates then sit in the certificate file and no separate chain file is needed (an existing `SSLCertificateChainFile` line is dropped; the preview shows **Line is removed**). If a client CA file stays, the option is fixed on: **The client CA file stays, so the chain goes into the certificate.** Changing the option reloads the preview.
4. Click **Install on server**. Werkterm runs exactly the plan the preview shows. If Werkterm detects a change on the server, it stops the install and rolls back any steps already performed. Select **Reload preview** once you have checked the server state.
   Sequence on the server: create the backup of the originals including `revert.sh`, create folders and the certificate file, check the key on the server (`openssl`, public key of certificate and key), then change chain file, configuration lines and symlinks and test with `apache2ctl configtest` (or `apachectl configtest`). The key check runs before the configuration or symlinks are changed. Apache keeps running unchanged meanwhile.
5. Read the result (**Installed**): configuration test and key check, changed files and symlinks, backup folder and the commands to **Revert**. Take them over with **Copy commands**. The note **Apache still uses the old configuration.** stays until Apache is reloaded.
6. Choose **Reload Apache** and confirm with **Reload now**. Werkterm runs the configuration test first. If systemd is present on the server, it reloads with `systemctl reload apache2` (Method: systemctl reload); otherwise it sends signal USR1 to the Apache master process, found through the pid file and verified (Method: graceful). Open connections stay up. Werkterm never starts a stopped Apache; if it is not active, it reports **Apache is not running. Start the service and reload again.**
7. In **Check served certificate**, click **Check** per name (or **Check all**) before you close the dialog. Werkterm opens a TLS connection to the host of the server's saved SSH session (only there, only on click) with the vhost's name and compares the fingerprint of the served certificate with the imported one. Result: **New certificate is served**, **Still the previous certificate**, **A different certificate is served** or **Check failed**. The check list exists only in this dialog, not on the card.
8. **Close**. The card shows **Installed on … on …**; the renewal no longer counts as open and is listed in the server's group **More renewals (n)**.

Werkterm does not delete the old period folder.

If a step fails before completion, Werkterm rolls the changes back by itself. After a failed configuration test or a failed key check, the dialog reports **The installation was rolled back. Apache keeps using the previous configuration.** and shows the server output. Installing stays blocked until you choose **Reload preview**. If the rollback is not complete, the dialog names the paths you have to check and, if needed, reset by hand, and the backup folder. The originals stay in the backup folder.

Revert after a successful installation (rollback):

1. On the server (Bash), run with sudo; the dialog shows the path under **Revert**:

   ```bash
   sudo sh '/var/backups/werkterm/<timestamp>/revert.sh'
   ```

   `revert.sh` first checks whether configuration files or symlinks changed since the installation and stops if they did. `FORCE=1` skips this check: `sudo env FORCE=1 sh '/var/backups/werkterm/<timestamp>/revert.sh'`. The script restores the originals, runs the configuration test and reloads Apache. It refuses an unfinished or rolled-back installation and configuration files that are symlinks.
2. The newly created certificate files and folders stay and can be removed by hand later.

Limits:

- Certificates outside the scheme, for example a `-current` folder that is a symlink, cannot yet be prepared in server mode (see above) and therefore cannot be installed this way.
- Werkterm never changes the file behind `SSLCACertificateFile`.
- Reloading works only with the `apache2` service as on Debian/Ubuntu. With other layouts (for example `httpd` on RHEL) Werkterm reports that Apache is not running; reload Apache by hand then.
- Werkterm changes the configuration only if it can be adjusted unambiguously. With `Include`, macros, variables or shared symlinks it refuses (**The Apache configuration cannot be adjusted unambiguously …**); change the configuration by hand then.

#### Discard a renewal

Warning: Werkterm deletes nothing on the server. You run the commands yourself and first check that no configuration uses the files.

1. For the prepared renewal, choose **Discard**.
2. After **Refresh**, check the commands for the server and take them over with **Copy commands**. The `rm` and `rmdir` commands cover the prepared key, the CSR and their folders.
3. **Move to archive** archives the local folder. It can be restored from the archive.

Commands appear only after a complete, current server check. Werkterm shows none for files a virtual host uses. If Werkterm could not read the configuration completely (`Include`, `Define`, a macro inside a vhost, a TLS vhost without its own `SSLCertificateFile`/`SSLCertificateKeyFile`, an unreadable vhost), it shows the paths only, without commands. Werkterm does not detect symlinks and variables that point at the prepared files; check before running. If the local folder is gone, **Discard** still shows the server commands.

## Verification

- Request: a new folder `<domain>-<date>` with CSR and key is in the main folder; the overview shows **Request pending**.
- Certificate in the folder: the overview shows **Valid** with the expiry date.
- Renewal: the server's section shows **Renewal prepared** with the period in the vhost's row; key and CSR are on the server in the new period folder.
- Installation: the dialog shows **Installed** with a passed configuration test and key check; the backup folder `/var/backups/werkterm/<timestamp>` holds `revert.sh` and `manifest.json`.
- After **Reload Apache**, the dialog shows **Apache runs with the new configuration.**; **Check** reports **New certificate is served** per name.
- The renewal shows **Installed on … on …** and is no longer open.

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| **Does not match key** | The certificate does not belong to the key in the folder. Put matching files together. |
| Key is encrypted | Enter the passphrase. Legacy key encryption is not supported; convert with `openssl pkcs8 -topk8 -v2 aes-256-cbc`. |
| RSA keys below 2048 bits are unsupported | Generate a new key. |
| The server certificate has changed | NPM over HTTPS: check the new fingerprint, then **Trust new fingerprint**. |
| NPM sign-in failed | Check the credentials; after changing the method, host or port, enter the password again. |
| Unclear whether NPM created the entry | Reload the list and check. |
| **sudo rejected the password** | Under **Manage servers**, set the sudo password again. |
| The server changed since the preview. Nothing was installed. | **Reload preview**, check the new preview, install again. |
| The server changed during the install. The install was undone. | Review the server output, select **Reload preview**, and check the new preview. |
| The Apache configuration test failed. | When installing: Werkterm rolled the installation back. Read the server output, fix the cause, **Reload preview**. |
| The Apache configuration test failed. Apache was not reloaded. | When reloading: the installation stays, Apache keeps running with the old configuration. Read the server output, fix the cause and choose **Reload Apache** again, or reset with `revert.sh`. |
| The installation could not be rolled back completely. | Check the listed paths, reset them from the backup folder if needed, then **Reload preview**. Reload Apache only afterwards. |
| **Apache is not running. Start the service and reload again.** | Start the service on the server, then choose **Reload Apache** again. |
| **Still the previous certificate** after the reload | Check whether another vhost, a proxy or another host serves the name; the check connects only to the host of the saved session. |

Next: [SSH tunnels](tunnels.md)
