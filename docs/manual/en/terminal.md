# Terminal

[Manual](README.md) · Deutsch: [Terminal](../de/terminal.md)

Tabs, split views, MultiExec, pasting, logging and the monitoring bar. This page applies to Werkterm 1.8.

![Terminal with tabs and sidebar](../../appstream/werkterm-terminal-1.png)

## Manage tabs

- **+** in the tab bar opens a local terminal (**Ctrl+Shift+T**). The menu next to it (**Choose shell**) offers more shells.
- On Windows, PowerShell 7, Windows PowerShell 5.1, **Command Prompt** and every WSL distribution (**WSL: <name>**) appear. Entries with **(Administrator)** start with elevated rights; they exist only with an MSI installation for all users, see [docs/elevate.md](../../elevate.md).
- Local shell tabs are named `user@computer` like SSH tabs, so it is clear which computer the shell runs on; the shell (for example PowerShell) is in the tooltip. WSL and tool tabs keep their names, a custom tab name wins. Turn it off: **Settings > Terminal > Show user and computer in local shell tabs**. Under **Settings > Terminal > Show user and host instead of the session name in saved session tabs**, saved SSH tabs can show `user@host` (or just the host if there is no user) and Telnet tabs can show the host. SSH uses the hostname reported by the server (`uname -n`). The connection address is shown while the lookup is pending or if the server does not return a usable hostname.
- With many tabs, use the arrows **Scroll tabs left/right**, the mouse wheel and **Show open tabs**.
- Right-click a tab: **Rename tab**, **Use original name**, start/stop logging, open log folder, close tab. The name applies only to the open session.
- **Ctrl+Shift+W** closes the active tab.

The Home tab offers **Start local terminal**, **Restore previous sessions**, the search **Search sessions or servers…** and the list **Recently used**.

Below **Restore previous sessions**, a line names the tabs the button reopens, for example "Opens 4 tabs: web1, db-backup, PowerShell +1". The button tooltip lists all tabs. The restore skips deleted saved sessions, WSL tabs without WSL and invalid quick-connect targets, and the line does not list them. If nothing is left, the button is disabled.

## Quick connect

**Terminal > Quick connect…** accepts `[-o Option=Value …] [user@]host[:port]`. IPv6 addresses go in square brackets. Example: `deploy@server.example.com:2222`. Werkterm then asks **Save connection?**.

The **Quick connect** field above the sidebar is as wide as the sidebar. For more tab space, drag the grip between the field and the tab bar (at least 160 px) or focus the grip and press the arrow keys. The width is kept on this device. Double-clicking the grip, **Home** or **Reset width** in the grip's context menu ties the field to the sidebar again.

## Split the terminal

1. Open the **Split** menu.
2. Choose **Single terminal**, **Two side by side**, **Two stacked** or **Four terminals**.
3. In each pane, assign an open tab with **Choose terminal**. **Clear pane <n>** frees the pane.
4. Drag the divider lines to resize.

While MultiExec is active, the layout stays locked.

## Use MultiExec

MultiExec sends input to several terminals at once.

1. Choose **Tools > MultiExec** or press **Ctrl+Shift+M**. The bar **MultiExec active** appears.
2. For each terminal, tick **Receive input**. **Select all** and **Select none** set all at once.
3. Type in the active terminal.
4. **End** turns MultiExec off.

The footer shows **MultiExec: x of n terminals**. Take care with commands that affect servers: every input goes to all selected terminals.

## Paste text

Paste with **Edit > Paste** or the context menu. If the text contains several lines, more than 1024 characters or control characters, the dialog **Confirm paste** appears:

- It shows the number of target terminals, lines and characters. The text can be edited.
- **Remove last line break** and **As one line** change the text before sending.
- **Remember choice?**: **Do not remember**, **Remember for this tab**, **Remember for this session** or **Remember permanently**.
- For control characters (for example ESC), Werkterm always asks, even with a remembered choice.

When the dialog appears is set by **Settings > Terminal > Confirm paste** (**For multiple lines**, **Always**, **Never**).

## Color a tab

Right-click a terminal tab, **Tab color**: one of 8 colors (red, yellow, green, teal, blue, violet, pink, gray), **Custom color…** or **Reset color**. The tab gets a color bar at the bottom and a light tint; the connection keeps running. The orange line at the top still marks the active tab. Werkterm only tints as far as the tab text stays readable (at least 4.5:1), otherwise it keeps the bar only.

- Tab of a saved session: the color is saved with the session, applies to all open tabs of that session and when it is opened again. The session dialog shows it under **Advanced > Tab color**; export and import keep it.
- Local tab, WSL or quick connect: the color lasts as long as the tab is open.

## Use the context menu

Right-click in the terminal: **Copy**, **Paste**, **Select all**, **Copy all**, **Save terminal content…** (as TXT, HTML or RTF), **Clear terminal**, **Reset font size**, **Send break** (serial sessions only) and logging options. The setting **Right click** can paste directly instead.

## Change the font size

**Ctrl+Shift+Plus**, **Ctrl+Shift+Minus** and **Ctrl+Shift+0** (default), or **Ctrl** + mouse wheel, or two-finger zoom on the touchpad. The menu items are under **View**.

Werkterm shows Nerd Font symbols (for example from `lsd`, `eza --icons` or Starship) with every terminal font: the font "Symbols Nerd Font Mono" is built in and only fills in characters the selected font lacks. No Nerd Font needs to be installed.

## Log a session

- One terminal: tab context menu or **Terminal > Start logging** / **Stop logging**.
- One session always: in the session dialog under **Advanced**, **Always log this session**.
- All sessions: **Settings > Log > Log all sessions**.
- **Terminal > Open log folder** shows the files.

The log contains what the terminal displays, including the echo of input. Hidden password input does not appear. Still, do not write secrets into commands or output. **Remove color and control codes** (Settings) makes logs easier to read.

## End a session

When a session ends, the tab stays with **Session ended**:

| Key | Effect |
| --- | --- |
| Enter | Close tab |
| R | Reconnect in the same tab (**Restart session**) |
| S | Save output to a file (**Save terminal output to file**) |

Before disconnecting active SSH connections, Werkterm asks if **Ask before disconnecting active SSH connections** is on. When quitting, the prompt lists connections and running tunnels.

## Use the monitoring bar

**View > Monitoring bar** shows a status bar. For SSH connections to Linux servers and for local terminals (Linux, Windows, WSL) it shows:

- CPU load with a history of the last 60 samples, load (1/5/15 min)
- RAM and swap, network throughput
- Uptime, logged-in users, file systems

Tooltips show host, system and CPU cores. Local Windows tabs show no swap (–). For SSH targets that are not Linux, the bar shows **Monitoring unavailable (not Linux)**.

## Verification

- A tab opens and shows the prompt: the terminal works.
- Logging is running: the tab carries a dot (●); its tooltip shows "Log: <path>".

## Known limitations

- Renamed tabs keep the automatic name for log file names and **Recently used**.
- Administrator tabs are not restored at start.
- More limitations: [README.md, Known limitations](../../../README.md#known-limitations).

Next: [SSH browser](ssh-browser.md)
