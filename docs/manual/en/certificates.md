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

Profiles store organization data and key type: **Save profile**, **Delete profile**, **Set as default**, **Linked project**.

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
4. Optionally enter a **Scheme folder (optional)**, for example `/etc/apache2/cer` (absolute path). It contains certificate folders such as `fqdn-2025.07-2026.06`.
5. Set **Days before expiry warning** (1 to 365).
6. **Save**.

### Read the result

For each server, the overview shows a section **Server: <name>** and, for each virtual host with TLS, a card: **Configuration file**, **Certificate chain**, **Key** (matches or not, missing, encrypted, not readable), **Name coverage**, **Subject common name (CN)** and validity. Werkterm hides hosts without TLS. Werkterm does not evaluate hosts with macros or variables; hosts in `<IfModule>` are marked.

- **Sort**: **Urgency**, **Expiry date**, **Name**.
- **Refresh** queries the server again.
- If a scheme folder is set, Werkterm shows each entry as **Used** or **Not used by any vhost**.
- If the sudo password is missing or sudo rejects it, **Set sudo password** appears.

## Verification

- Request: a new folder `<domain>-<date>` with CSR and key is in the main folder; the overview shows **Request pending**.
- Certificate in the folder: the overview shows **Valid** with the expiry date.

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

Next: [SSH tunnels](tunnels.md)
