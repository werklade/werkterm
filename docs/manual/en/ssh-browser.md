# SSH browser

[Manual](README.md) · Deutsch: [SSH-Browser](../de/ssh-browser.md)

The SSH browser shows the file system of the active session next to the terminal. It transfers files, creates folders, changes permissions and opens files in the editor. This page applies to Werkterm 1.8.

## Prerequisites

- An active SSH session. The browser does not exist for Telnet and serial sessions (**Not available for Telnet/serial**).
- SFTP on the server for all write actions and transfers. Without SFTP, Werkterm falls back to a read-only listing with `ls`; that needs GNU coreutils (not BusyBox or BSD).
- For sudo mode: sudo rights and an `sftp-server` program on the server.

## Open the browser

1. In the sidebar, choose the globe icon **SSH browser**. A click on the active icon collapses the sidebar.
2. The heading names the source: **SSH: <session>**, **WSL: <distribution>** or **Local**.
3. Type a path into the field **Path (empty: home)**.

![Terminal with SFTP browser](../../screenshots/terminal-sftp.png)

Change the sidebar width by dragging its edge. A double-click on the edge (or Home with the edge focused) restores the default width. Under **View > Sidebar** you can place the sidebar on the left or right.

## Follow the terminal folder

With **Follow terminal folder**, the browser changes along when the folder changes in the terminal. Werkterm evaluates OSC 7 sequences for this.

| Switch | Effect |
| --- | --- |
| **Follow terminal folder** | Browser follows the terminal |
| **Shell integration** | Enables OSC 7 in new local and WSL sessions |
| **PROMPT_COMMAND in SSH sessions** | Enables OSC 7 once in new SSH sessions. Bash only; no file on the server is changed |

On Windows, following works in PowerShell and WSL tabs, not in Command Prompt tabs.

## Manage files and folders

The browser toolbar:

| Button | Effect |
| --- | --- |
| **Up one folder** | One level up |
| **Refresh** | Reload the list |
| **Upload** | Upload files or folders |
| **Download** | Download the selection |
| **New folder**, **New file** | Create |
| **Delete**, **Rename**, **Open in editor** | Same as in the context menu |
| **sudo mode** (key icon) | Browser with sudo rights, see below |

The list shows **Name**, **Size** and **Modified** and can be sorted by clicking the column headers. Select several entries with Shift and Ctrl.

Right-click an entry:

| Entry | Effect |
| --- | --- |
| **Open in editor** | Opens the file in the [editor](editor.md) |
| **Download**, **Upload** | Transfer |
| **Prepare for dragging out** | Downloads in advance; the file can then be dragged into the file manager |
| **Rename** | New name |
| **Delete** | With confirmation, folders recursively |
| **Permissions…** | Permissions dialog |
| **Copy path** | Path to the clipboard |
| **Insert path into terminal** | Also with the middle mouse button |
| **Properties** | Path, type, size, modification date, owner, group, permissions |
| **Mark for comparison** | See [Compare files](compare.md) |
| **Open as certificate** | Shows the file in the certificate tool |

You can also drag files from the file manager into the browser (upload) or onto a folder in the browser (move, with confirmation).

## Transfer files

Transfers run in a queue with progress and cancel. If the target exists, Werkterm asks: **Overwrite**, **Skip** or **Overwrite all**.

Limits for folders: at most 10,000 entries and 32 levels; symbolic links are skipped. Each file is a separate transfer, so many small files take correspondingly longer. On Windows, the download skips names that Windows cannot store.

## Change permissions

Warning: recursive permission changes cannot be undone automatically. Note the current permissions first; the dialog shows them under **Current permissions:**. Symlinks are skipped.

![Permissions dialog with sudo mode](../../screenshots/permissions-sudo.png)

1. Right-click a file or folder, **Permissions…**.
2. In the grid **Owner**, **Group** and **Others**, set **Read**, **Write**, **Execute**, or use the field **Octal** (3 to 4 digits).
3. For folders, optionally open **Advanced**: **Apply recursively**, then **Same for all entries** or **Folders and files separately** with one octal value each.
4. **Apply**. For recursive changes, Werkterm asks first and afterwards shows how many entries were changed or failed.

## Use sudo mode

1. Click the key icon **sudo mode**.
2. Enter the sudo password. It goes only to sudo and is not stored.
3. The browser then works with root rights (**sudo mode enabled**). Clicking again disables it.

The mode applies to SSH sessions only. In this mode, the editor writes opened files as root.

## Verification

- After **Upload**, the file appears in the list and the status bar reports **Upload complete**.
- After changing permissions, **Properties** shows the new permissions.

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| **Requires SFTP** | The server offers no SFTP; viewing only. |
| **sftp-server not found** | sudo mode needs an `sftp-server` program on the server. |
| **sudo not permitted** / **sudo requires a password** | The user has no sudo rights or the password is missing. |
| **Wrong sudo password; not sent again** | sudo rejected the password. Werkterm sends it at most once and only after sudo asks for it. Check the password. |
| Server returns no list | Server without SFTP and without GNU `ls`: an error message instead of a list. |

## Known limitations

- Dragging out of the browser does not start on some Wayland desktops; Werkterm reports this. In the experimental Wayland session of Cinnamon, files dragged from the file manager do not arrive; use **Upload** then.
- More limitations: [README.md, Known limitations](../../../README.md#known-limitations).

Next: [Editor](editor.md)
