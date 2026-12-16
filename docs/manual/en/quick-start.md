# Quick start

[Manual](README.md) · Deutsch: [Schnellstart](../de/quick-start.md)

This page takes you from the first terminal to an edited file on a server in fifteen minutes. It applies to Werkterm 1.8 on Linux and Windows 10/11 (x64).

## Prerequisites

- Werkterm is installed. Installation, system requirements and package sources: [README.md, section Installing](../../../README.md#installing).
- For the SSH steps: a server with SSH access, here `server.example.com` and user `deploy`. SFTP should be enabled on the server.

## First start

Werkterm asks for the data folder: the default folder or a folder of your own, for example a synchronized one. Details: [README.md, section Data folder](../../../README.md#data-folder).

The next time you start Werkterm, the main window reopens at its previous position and size, maximized if you left it that way.

![Werkterm home page](../../appstream/werkterm-home-1.png)

## Open a local terminal

1. On the Home tab, choose **Start local terminal**, or press **Ctrl+Shift+T**.
2. On Windows, the menu next to **+** in the tab bar opens more shells (PowerShell, Command Prompt, WSL distributions).

## Connect quickly

1. Choose **Terminal > Quick connect…**, or enter the address in the search field on the Home tab (**Quick connect: {target}**).
2. Enter `deploy@server.example.com`, or with a port `deploy@server.example.com:2222`.
3. On first contact, Werkterm shows the server fingerprint. Confirm with **Trust and connect** if the fingerprint is correct.
4. Enter the credentials if prompted.

Werkterm then asks **Save connection?** (**Save…** or **Not now**).

## Save a session

1. Choose **Sessions > New session…**.
2. Leave **Type** on SSH, then enter **Name**, **Host** (`server.example.com`) and **User** (`deploy`).
3. Choose the method under **Authentication**. Passwords go to the system keyring, not to a file.
4. Save. A double-click on the session in the sidebar connects.

More: [Sessions](sessions.md).

## Use the SSH browser

1. In the sidebar, choose the globe icon **SSH browser**.
2. The browser shows the folder of the active SSH session and follows the terminal when it changes to another folder.
3. Upload files by dragging them in. Right-click and choose **Download** or **Permissions…**.

![Terminal next to the SFTP browser](../../screenshots/terminal-sftp.png)

More: [SSH browser](ssh-browser.md).

## Open, edit and save a file

1. In the SSH browser, double-click a text file, or right-click and choose **Open in editor**.
2. Change the file.
3. **Ctrl+S** saves. For server files, Werkterm asks **Overwrite file on the server?** before uploading; file permissions are kept.

More: [Editor](editor.md).

## Tools at a glance

The tools are in the **Tools** menu and in the sidebar under **Tools**; macros have their own **Macros** menu. **Root terminal** and **Running processes** exist on Linux only.

| Tool | Purpose | Page |
| --- | --- | --- |
| **Certificates** | Monitor a certificate folder, create requests, view files, check servers | [Certificates](certificates.md) |
| **SSH tunnels** | Forward ports over SSH | [SSH tunnels](tunnels.md) |
| **Macros** | Record and play back input | [Macros](macros.md) |
| **Compare files…** | Compare files and folders | [Compare files](compare.md) |
| **Generate SSH key** | Create an ed25519 or RSA key pair | [Small tools](small-tools.md) |
| **Show open local ports** | Show listening ports and processes | [Small tools](small-tools.md) |
| **ASCII table** | Look up characters | [Small tools](small-tools.md) |
| **Root terminal**, **Running processes**, **Show hardware** | System tools | [Small tools](small-tools.md) |
| **MultiExec** | Send input to several terminals at once | [Terminal](terminal.md) |

## Main keyboard shortcuts

| Shortcut | Effect |
| --- | --- |
| Ctrl+Shift+T | New local terminal |
| Ctrl+Shift+W | Close tab |
| Ctrl+Shift+M | MultiExec on/off |
| Ctrl+, | Settings (except in the terminal) |
| Ctrl+S | Save in the editor |
| F11 | Full screen |

All shortcuts: [Keyboard shortcuts](shortcuts.md).

Next: [Sessions](sessions.md)
