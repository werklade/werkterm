# Sessions

[Manual](README.md) · Deutsch: [Sitzungen](../de/sessions.md)

Sessions store connection data for SSH, Telnet and serial devices, organize it in folders and can be imported from MobaXterm or WindTerm. This page applies to Werkterm 1.8.

## Create a session

1. Choose **Sessions > New session…**, or click **New session** in the sidebar under **Sessions**.
2. Choose **Type**: **SSH**, **Telnet** or **Serial**.
3. Enter **Name** and optionally **Folder**, for example `Work/Servers`. Missing folders are created automatically.
4. Fill in the fields for the type (see below) and save.

A session opens with a double-click, with Enter or with **Connect** in the context menu.

### SSH

| Field | Meaning |
| --- | --- |
| **Host**, **Port** | Target, for example `server.example.com`, port 22 |
| **User** | Leave empty: Werkterm asks when connecting |
| **Authentication** | **Default (agent/~/.ssh)**, **Key file** (also `.ppk`), **Password (in keyring)**, **Ask when connecting** |

If the file chosen under **Key file** cannot be used (for example empty, not found or rejected by the server), the password dialog names the file and the reason. Logging in with a password remains possible.

With **Password (in keyring)**, leave the **Password** field empty to keep the stored password.

Under **Advanced**:

| Field | Meaning |
| --- | --- |
| **Jump host** | Another saved SSH session as an intermediate hop, like `ssh -J`; chains of up to 5 hops |
| **Interval (seconds)** | Keepalive, 0 to 3600; 0 turns it off |
| **Unanswered keepalives** | 1 to 100 |
| **Advanced SSH options** | One option per line as `Option=Value`; supported: `KexAlgorithms`, `HostKeyAlgorithms`, `PubkeyAcceptedAlgorithms`, `Ciphers`, `MACs`, `ConnectTimeout`, `ServerAliveInterval`, `ServerAliveCountMax`. Very old servers that only offer DSA: `HostKeyAlgorithms=+ssh-dss`, for an own DSA key also `PubkeyAcceptedAlgorithms=+ssh-dss`. Werkterm then warns about weak algorithms |

`ServerAliveInterval` and `ServerAliveCountMax` in the SSH options take precedence over the keepalive fields. Werkterm warns when the options enable weak algorithms; use that only for old servers. The options do not apply to the jump host.

### Telnet

**Host**, **Port** and **User**. Telnet is unencrypted: passwords travel over the network in plain text. There is no SSH browser for Telnet.

### Serial

| Field | Meaning |
| --- | --- |
| Device | For example `/dev/ttyUSB0` or `COM3`; **Refresh** reloads the list |
| **Baud rate** | List, or **Other…** with **Custom baud rate** |
| **Data bits**, **Parity**, **Stop bits** | Parity: **None**, **Odd**, **Even** |
| **Flow control** | **None**, **Software (XON/XOFF)**, **Hardware (RTS/CTS)** |
| **Enter sends**, **Local echo** | Input behavior |

If the permission for the device is missing on Linux, [Serial permissions](small-tools.md#fix-serial-permissions-on-linux) helps.

### For all types

Under **Advanced**: **Always log this session** and, as soon as a paste choice is remembered for the session, **Reset remembered paste choice**.

## Organize sessions

The **Sessions** sidebar shows folders and sessions. The search field **Search sessions…** filters; with Shift and Ctrl you can select several entries.

Depending on the selection, the context menu offers: **Connect**, **Edit**, **Move to…**, **New folder…**, **Rename folder** (also **F2**), **Remove empty folder**, **Export folder…**, **Delete folder with all sessions**, **Delete session**.

- Move: drag onto a folder or use **Move to…**. In the path, `/` separates the levels; missing folders are created. A moved folder is merged with a target folder of the same name without a prompt. When renaming to an existing name, Werkterm asks first (**Merge**).
- After moving sessions and after renaming or moving folders, the footer shows **Undo** for about 10 seconds. Deleting, new folders and changes to sessions cannot be undone this way.
- When deleting, Werkterm removes the stored passwords of these sessions from the keyring. A session that serves as a jump host or in an SSH tunnel cannot be deleted.
- **Open saved sessions** in the **Sessions** menu shows the **Sessions** section of the sidebar and puts the cursor in the search field.

## Export sessions

1. Choose **Sessions > Export sessions…**, or click **Export** in the sidebar (all sessions or only the selected ones).
2. To back up a folder, use **Export folder…** in the context menu.
3. Choose the target file. Default: `werkterm-sessions-<date>.json`.

The export contains no passwords. Sessions therefore ask for the password after an import on another computer.

## Import sessions

Import with **Sessions > Import from Werkterm file…**, **Import from MobaXterm…** or **Import from WindTerm…**, or with **Import** in the sidebar.

![Import dialog with preview](../../screenshots/sessions-import.png)

1. Choose the source file:
   - Werkterm: a previously exported JSON file.
   - Import from MobaXterm: `MobaXterm.ini` or `*.mxtsessions`. SSH and Telnet sessions are imported.
   - Import from WindTerm: `user.sessions` or `profiles.config`. Only SSH sessions are imported.
2. **Load preview**. The table shows **Name**, **Folder**, **Target** and **Key**. Duplicates are marked (**Duplicate**, **already exists**).
3. Select with **All** or **None** and the checkboxes.
4. **Import**.

Notes:

- Encrypted passwords from MobaXterm and WindTerm are not restored. Affected sessions ask for the password when connecting.
- From 1.8.0 (MobaXterm, WindTerm): if the sessions point to key files, the dialog lists each file under **Key files** and shows whether it is **Present** or **Missing** on this computer; missing ones are highlighted.
  - Enter a **Replacement** file for all sessions that use the same path in the list, or choose it with **Browse…**. **Reset** removes the replacement.
  - For a single session, choose **Change…** in the table. The choice per session wins over the choice per path.
  - Sessions you leave unchanged keep the original path.
  - Werkterm does not check network and device paths (for example `\\server\share`), so an import file cannot make it contact other hosts.
- WindTerm **OneKey** credentials are not imported. Assign user and authentication in the dialog under **OneKey mapping**.
- If `profiles.config` points to a Windows path, copy the file `user.sessions` from the WindTerm profile and select it directly.
- Terminal colors from MobaXterm: **Settings > Terminal > Import colors from MobaXterm…** (see [Settings](settings.md)).

## Security

- Passwords are stored only in the system keyring (Windows Credential Manager or Secret Service), never in `sessions.json`.
- Werkterm checks the host key against `known_hosts`. An unknown key appears with its fingerprint for confirmation (**Trust and connect**). If the key changes, verify the new fingerprint through an independent channel. **Replace old key** removes all previous keys for this address and port after saving `known_hosts.old` next to `known_hosts`. If `known_hosts` is a symbolic link, Werkterm saves the backup next to the target, appending `.old` to the target filename. **Add another key** keeps the previous keys. Revoked keys are refused.
- Without an available keyring, Werkterm asks for the password when connecting.

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| No keyring available | Secret Service or D-Bus is missing, often on WSL. Choose the authentication **Ask when connecting**. |
| The keyring is locked | Unlock the keyring or choose **Ask when connecting**. |
| Host key has changed | Cancel if unsure. After a reinstall, replace the old key once verified. For different servers at the same address, add the verified new key instead. |

Next: [Terminal](terminal.md)
