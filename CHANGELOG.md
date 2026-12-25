# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- SSH: Review changed host keys and choose whether to replace the stored keys or trust an additional key for the same address and port (issue #110).

- Window: Werkterm remembers the position, size and maximized state of the main window and restores them on the next start; a position that is no longer on a connected monitor falls back to the primary monitor (issue #106).
- Certificates: server-mode renewal follows certificate symlinks such as `<domain>-current` within the scheme folder. Werkterm prepares the key and CSR for the new period and retargets the symlink during installation (issue #82)
- Tux walker: Settings > Terminal > Tux walker gets "Tempo" (Speed: slow, normal, fast, very fast) for all scenes, and "Fallgeschwindigkeit" (Fall speed) and "Grablust" (Digging, off to high) for the classic walker and Retro Lemminge; a note names the Tux limits of the retro scenes. The defaults keep the previous behaviour (issue #98).
- Terminal: the line timestamps can use another format. Settings > Terminal > "Zeitformat" (Time format) offers presets (`13:05:09`, `13:05`, `1:05:09 PM`, `13.12. 13:05:09`, `13.12.2026 13:05`, `Mo 13:05:09`) and a custom pattern with a live preview (year, month and weekday names in the app language, 12 h with AM/PM, text in quotes stays as it is); the timestamp column is as wide as the longest possible text (issue #96).
- Terminal tabs: local shell tabs (default shell, PowerShell, Command Prompt, administrator shells) are named `user@computer` like SSH tabs, so it is clear which computer they run on; the shell name moves into the tooltip. WSL and tool tabs keep their names and a custom tab name still wins. Settings > Terminal > "Benutzer und Rechner im Tab lokaler Shells zeigen" (on by default) turns it off (issue #97). A separate Terminal setting, off by default, shows the connection user and host in saved SSH tabs and the host in saved Telnet tabs. SSH uses the hostname reported by the connected server (`uname -n`) when available and shows the connection address while the lookup is pending or if it fails. The tooltip keeps the saved session name and includes the connection address when it differs from the title.
- Terminal tabs: right-click > "Tab-Farbe" (Tab color) gives a tab one of 8 colors or a custom one; it shows as a bar at the bottom and a light tint that keeps the tab text at 4.5:1 or more, and the active tab keeps its orange line. For a saved session the color is stored with the session (also in the session dialog under Advanced, and in export/import), so all its tabs and the next opening get it; other tabs keep it while they are open. "Farbe zurücksetzen" (Reset color) removes it (issue #88).
- Quick connect: the field above the sidebar can get its own width. Drag the grip between the field and the tab bar (at least 160 px, arrow keys work too) to leave more room for tabs; the width is kept per device. Double-click, Home or "Breite zurücksetzen" (Reset width) in the grip's context menu makes it follow the sidebar again (issue #87).
- AppImage: `THIRD-PARTY-APPIMAGE.md` lists the system libraries the AppImage bundles from Ubuntu 24.04 (GTK, WebKitGTK, GStreamer and their dependencies) and the parts of the AppImage runtime, with package, version and license texts. The source code of the libraries under the GNU GPL, LGPL or another copyleft license is available as one archive on its own permanent GitHub release, and the file contains a written offer. The release build writes the list from the actual AppImage and checks it. The GStreamer plugins aasink and cacasink (ASCII-art video output) are no longer bundled (issue #103).
- Packages ship `THIRD-PARTY-LIBRARIES.md` with the license texts of all Rust crates and npm packages compiled into Werkterm. `npm run third-party` generates it with cargo-about; the release build checks that it is up to date and that every license is on the allow-list (issue #102).
- SSH: very old servers that only offer DSA host keys (`ssh-dss`) can be reached by explicit opt-in. In the session's advanced SSH options, `HostKeyAlgorithms=+ssh-dss` accepts a DSA host key and `PubkeyAcceptedAlgorithms=+ssh-dss` allows DSA user keys. `ssh-dss` is never used without the option and is listed as a weak algorithm in the terminal when active (issue #100).
- Tux walker: Settings > Terminal > Tux walker > "Leistung" (Performance). "Sparsam" (Low) draws 15 instead of 30 frames per second and shows at most 2 Tuxes, also in the retro designs. The setting is kept per device (issue #90).

### Changed

- Tux walker: the retro designs only repaint what moves. The text cover (soil, bricks, girders) lives on its own layer that is redrawn only when it changes; in a 120×40 test scene about 6 % of the area is repainted per frame instead of all of it. This lowers the load on the desktop compositor. Frames now follow a fixed rate; before, 60 Hz displays got only about 20 frames per second (issue #90).

### Fixed

- Designs: deleting an own design and "Standarddesign verwenden" (Use default design) work again, as do deleting an icon set and removing an imported font. The main window lacked the permission for the confirmation dialog, so all four were rejected (issue #93).

- Designs: "Auf Original zurücksetzen" (Reset to original) gives an own design all colors of the built-in design it started from, and a button next to each changed color resets just that one. "Änderungen verwerfen" (Discard changes) only knew the state from when the page was opened (issue #93).

- View: compact mode hides the menu bar and toolbar and left no visible way back. The status bar now shows "Kompaktmodus beenden" (Leave compact mode) while it is on (issue #107).

- SSH: Host key warnings now report the correct `known_hosts` line number even after comments and blank lines (issue #110).

- Tux walker: all scenes reach the right edge of the terminal instead of stopping about one scrollbar width before it (issue #105).
- Certificates: when the server changes during installation and Werkterm undoes the completed steps, the dialog reports the rollback and shows the server output and restored paths (issue #85).
- Certificates: Reload Apache after a server certificate install now supports both `apache2` and `httpd`, including systems without systemd (issue #84)
- Terminal and editor: Nerd Font symbols (for example from `lsd`, `eza --icons` or Starship) no longer show as boxes. Werkterm ships Symbols Nerd Font Mono 3.5.1 unmodified as a fallback that only fills in characters the selected font lacks; the package grows by about 2.6 MB. Packages now also contain `THIRD-PARTY-NOTICES.md` with the license texts of the bundled icons and fonts (issue #92).
- Certificates: the hint about the main folder in the overview no longer opens again by itself. Opening and closing it is kept per device with the overview view (issue #89).
- Design editor: "Änderungen verwerfen" (Discard changes) is only enabled when an own design differs from its state when the dialog opened, and "Standarddesign verwenden" (Use default design) switches back to Werklade Dunkel after a confirmation (issue #93).
- Sidebar: the menus now match the one sidebar with its four sections. View > Sidebar lists "Sitzungen", "Werkzeuge", "Makros" and "SSH-Browser" (Sessions, Tools, Macros, SSH browser) and marks the open one; "Seitenleiste anzeigen" (Show sidebar) shows or hides the whole sidebar. Sessions > "Gespeicherte Sitzungen öffnen" (Open saved sessions) opens the sessions section, also from a hidden or collapsed sidebar, and puts the cursor in the search field. Werkterm starts with the sessions instead of an empty SSH browser (issue #94).
- Tux walker: a running scene ends when the terminal changes its columns or rows, and the next start measures the terminal again, so scenes no longer end in the wrong place after the window was enlarged (issue #91).
- Tux walker: with line timestamps on, the scenes are no longer shifted left into the timestamp column (issue #90).
- Monitoring bar: CPU, RAM, network rates and disk values keep a fixed width, so the bar no longer jumps while values change; sizes of 1000 or more switch to the next unit (issue #99).

## [1.8.0] – 2026-12-06

### Added

- Help > "Kurzanleitung" (Quick guide) and "Handbuch" (User manual) open the manual of the installed version in a tab, offline and in the UI language (English as fallback); links between pages, anchors and images work inside the app, links to other files and web pages open in the system browser on click only. Markdown is shown without executing HTML from the pages (issue #74).
- Terminal: prompts stand out (issue #78). Lines starting with `user@host:path` are coloured in every local and SSH terminal: user red, host or IP green, path yellow, in the colours of the active theme with at least 4.5:1 contrast; the text and copied output stay unchanged. Optionally a column left of the terminal shows the arrival time (HH:MM:SS) of every line, including output that arrives without input. Settings > Terminal: "Prompt hervorheben" (on by default) and "Zeitstempel je Zeile anzeigen" (off by default). Detection works on the screen content, so nothing is sent to or changed on the server; full-screen programs (vim, less, htop) are left out.
- User manual and quick guide in German and English under `docs/manual/`: one page per area (sessions, terminal, SSH browser, editor) and per tool (certificates, tunnels, macros, comparison, small tools), plus settings, updates and keyboard shortcuts. Linked from both READMEs and from the AppStream metadata as help URL (issue #73).
- Certificates: organization profiles from certificates and requests (issue #72). Overview cards and the viewer show the profile whose organization, locality, state and country match the certificate or request (compared without regard to case and extra spaces; certificates without these fields match no profile), marked "automatisch". "Ändern" assigns another profile or none for a request folder; the choice is kept per device and follows profile renames and moves to another project. "Als Profil speichern" creates a profile from the data of a certificate or request. In the request form, typed organization data that matches a profile selects it.
- Session import (MobaXterm, WindTerm): the import dialog lists the key files the sessions reference and shows whether each exists on this computer; missing ones are highlighted. Choose a replacement once for all sessions using the same path, or for a single session in the table (the single choice wins). Unchanged sessions keep the original path. Network and device paths (e.g. `\\server\share`) are not checked, so an import file cannot make Werkterm contact other hosts (issue #68).
- Certificates: servers (issue #67, stage 1, read-only). "Manage servers" adds Apache servers reached through a saved SSH session; the certificate overview shows a section "Server: <name>" per server with each TLS vhost (from `apachectl -S`), its certificates (issuer, expiry, days left), chain, whether the key file matches, and whether the certificate covers the server name and aliases. Optional: a certificate store is listed, either one folder with dated certificate folders (e.g. `/etc/apache2/cer`) or a nested store with a folder per domain and period, separate for certificates, keys and requests (e.g. `/etc/apache2/ssl.crt`, `ssl.key`, `ssl.csr`; periods as `MM.YYYY-MM.YYYY` or `YYYY.MM-YYYY.MM`); it shows which folders vhosts use, older periods and missing key or request folders. A chain provided through `SSLCACertificateFile` is recognised (with a hint to bundle it into `SSLCertificateFile`). Fields that cause a problem (name coverage, chain, key) are outlined in red. Keys and protected configuration can be read with sudo: NOPASSWD works without a password; otherwise the sudo password is stored in the OS keyring for this session and only sent after sudo asks for it, and a rejected password is not retried. Server certificates appear in the copied expiry list. The server is only contacted when the overview opens or on refresh.
- Certificates: "Ablage erkennen" (Detect store) in "Manage servers" reads the Apache configuration of the server once and proposes the certificate store: layout (one folder or a folder per domain and period), certificate, key and request folders, and how many TLS vhosts follow it. Certificates and keys are not read; nothing changes until "Übernehmen" (Apply) and saving the dialog (issue #79).
- Certificates: prepare renewals of server certificates (issue #67, stage 2). "Erneuerung vorbereiten" (Prepare renewal) on a server certificate proposes the next period, a key of the same type (EC keeps its curve, RSA at least 3072 bits) and the names of the current certificate. If the server uses a certificate store, the key and the request (CSR) are created on the server with openssl in a new period folder next to the current one (root:root, key 0600); Werkterm never reads the key and checks the returned request (signature, names) before keeping it. Otherwise key and request are created locally as a request folder. The `www.` name of the main domain is offered as an order option instead of being put in the request. The server scan shows key type, organization and already prepared periods. Renewals prepared in server mode appear only in the section of their server (in the row of their vhost, or in the collapsed group "Weitere Erneuerungen (n)" for installed and unassigned ones and while the scan is not loaded; the server header shows their number, issue #83); renewals of a deleted server entry stay in the local list; the issued certificate (file, bundle or ZIP) is imported into the local record. Discarding archives the local record and shows the `rm`/`rmdir` commands for the prepared server files; Werkterm deletes nothing on the server and shows no commands for files Apache uses or when the server configuration could not be read completely (e.g. `Include` or `Define` inside a vhost, or a vhost that inherits certificate or key from the main configuration).
- Certificates: install a renewed certificate on the server (issue #67, stage 3). "Auf Server installieren" (Install on server) on a prepared server renewal with an imported certificate first shows a preview read from the server: new files and folders with mode and owner, the changed lines of the Apache configuration (before/after) or the symlinks that are retargeted, the backup folder `/var/backups/werkterm/<timestamp>` and checks (key matches the certificate, all previous names covered, validity). Missing names or a mismatching key block the install, as does missing sudo; a kept client CA file (`SSLCACertificateFile`) and an old period folder that is still referenced are shown as notes. "Kette ins Zertifikat bündeln" (Bundle chain into the certificate) puts the intermediates into the certificate file instead of a separate chain file; it is forced while a client CA file stays. The install runs exactly the previewed plan and refuses if the server configuration changed since the preview. It backs up the originals together with `revert.sh`, creates the files, checks the key on the server before the configuration or symlinks are changed, edits the configuration and runs `apache2ctl configtest`; on any failure the changes are rolled back automatically and a retry needs a reloaded preview. sudo works as for the scan (NOPASSWD or the stored password). Afterwards "Apache neu laden" (Reload Apache) runs the configuration test and then `systemctl reload` where systemd is present, otherwise sends USR1 to the Apache master verified through its pid file; it never starts a stopped Apache. "Prüfen" (Check) per name opens a TLS connection only to the host of the saved session and compares the fingerprint of the served certificate with the imported one. The result shows the revert command (`sudo sh '<backup>/revert.sh'`, which refuses if files changed since the install unless `FORCE=1`); the renewal is then marked "Installiert am … auf …" (Installed on … on …) and no longer open. The old period folder is not deleted and `SSLCACertificateFile` is never changed.
- Start page: a short line under "Vorherige Sitzungen wiederherstellen" (Restore previous sessions) names the tabs it would reopen, e.g. "Öffnet 4 Tabs: web1, db-backup, PowerShell +1"; the button tooltip lists all of them. Deleted saved sessions, WSL tabs without WSL and invalid quick-connect targets are left out, as the restore skips them; if nothing is left, the button stays disabled (issue #71).

### Changed

- "Beim Start nach Updates suchen" (Settings > Updates) is on by default: new installations and settings files without this setting check https://pkg.werklade.de once at startup; no data is transmitted and a found update is only marked in the Help menu. A setting already saved as off stays off (issue #69).

### Fixed

- Certificates on Linux: the overview no longer reloads itself every few seconds while the certificate tool is open. The folder watcher reacted to the overview's own reads of the main folder. Reloads after a real change no longer show the loading line, so the list does not jump; they pause while the overview is not visible (issue #81).
- SSH browser sudo mode: the sudo password is written only after sudo actually asks for it, and at most once. Before, it was sent unconditionally, so with a `NOPASSWD` rule it reached `sftp-server` and broke the connection. A wrong password is reported as such ("Wrong sudo password; not sent again") instead of a generic error, and without a password sudo is started so that it never prompts (issue #70).

## [1.7.0] – 2026-12-04

### Added

- Certificates: archive request folders and projects (moved to `_archive` in the main folder), show the archive, restore entries to their original place and delete archived entries permanently. Confirmations name keys, still valid certificates, files that may hold private keys (e.g. PFX) and NPM usage; deleting those needs an extra acknowledgement and offers an export first (issue #60).
- Certificates: Nginx Proxy Manager connections (issue #57, stage 1, read-only). The certificate overview shows the certificates of your own NPM instances as sections "NPM: <name>" with provider, expiry state, the proxy hosts using them and, for custom certificates, issuer and a match with a local request folder. Connect through a saved SSH session (recommended, the admin port stays internal), HTTPS (system roots, or a confirmed certificate fingerprint) or HTTP after a clear warning; 2FA codes are asked when needed. The password is stored in the OS keyring, the login token only in memory; NPM is only contacted when the overview opens or on refresh.
- Certificates: manage NPM certificates from Werkterm (issue #57, stage 2). Each NPM section shows whether the NPM user may only read or also write certificates. With write access: upload a local request's certificate and key as a new custom certificate or replace an existing one (the private key is sent to NPM only after a warning), request Let's Encrypt certificates via the HTTP challenge (no DNS credentials pass through Werkterm), renew and delete them, and assign a certificate to an existing proxy host the user may edit; its SSL settings stay as set in NPM. Creating proxy hosts stays in NPM.

### Changed

- Only one Werkterm instance runs; starting it again brings the open window to the front (issue #65).
- Tools (ASCII table, SSH key generation, certificates, local ports, SSH tunnels) open as a tab next to the terminals or in their own window instead of a dialog that blocks the main window. Settings > General > "Open tools as" chooses the default (Tab); each tool can move between tab and window. Opening a tool again shows the existing one; tool windows remember size and position and close with the main window (issue #63).
- Software centers (AppStream/DEP-11) list the certificate management among the features (issue #66).
- SSH tunnels: the editor groups the listening side (this computer or the SSH server) and the target side with hints such as "localhost = the SSH server itself", shows the route as a preview line (e.g. `127.0.0.1:8181 → via "server" → localhost:81`) and the list column is now "Listens on"; IPv6 addresses are shown in brackets (issue #59).
- SSH tunnels: a local tunnel on a port below 1024 on Linux reports that the port usually needs root privileges and suggests a port from 1024 up; the editor warns about such ports on Linux, and the tunnel list uses the dialog width with shortened status texts (issue #61).

### Fixed

- Certificates: requesting a Let's Encrypt certificate in Nginx Proxy Manager 2.13 and newer failed with "data/meta must NOT have additional properties"; Werkterm now sends the fields the NPM version expects (issue #57).
- Certificates: the "Note" button toggles the folder guide also while the overview is empty, instead of moving it (issue #62).
- MobaXterm import: Telnet sessions are imported as Telnet sessions (host, port, user; port 23 when missing), and SSH sessions with a custom icon or with a space after `=` (as `MobaXterm.ini` writes them) are no longer skipped. The session type is read from the type code instead of the icon. Serial and browser sessions are skipped with a clear message, other types (RDP, VNC, …) name the unsupported type, and duplicates are only detected within the same session kind (issue #64).

## [1.6.0] – 2026-12-03

### Added

- Tools > Certificates: a certificate tool with four areas (issue #13).
  - View: certificate, chain, CSR and PKCS#12 files (PEM, DER, `.p12`/`.pfx` with password, including the older 3DES and RC2-40 formats) with subject, issuer, alternative names, key usage, validity state with expiry warning (30 days), self-signed state and SHA-256/SHA-1 fingerprints. Private keys in a file are only noted, never shown. The file browser opens a local, WSL or remote file (also symbolic links such as Let's Encrypt `live` files) with "Open as certificate".
  - Request: create key and CSR in one step for a single domain (optionally with the www name), several domains (SAN, up to 100 extra names) or a wildcard. Each request gets its own folder `<domain>-<date>` in a main folder you choose per device; the key (RSA 2048/3072/4096, ECDSA P-256/P-384, optionally encrypted with a passphrase) and the CSR are written there and the key never reaches the interface. Organisation data can be saved as named profiles that sync between devices.
  - Overview: lists the request folders of the main folder with state (request pending, valid, expiring soon, expired, certificate does not match the key, certificate only), expiry date and remaining days, names and per-file errors; certificates placed in a folder are checked against the key. The list refreshes itself when files change. Each entry can be viewed, opened in the file manager or exported.
  - Projects, views and profiles (issue #58): requests can be filed in project folders inside the main folder (create a project in the request form, the overview or when moving; move existing folders with "Move to project…"). The overview can be searched, sorted (needs attention, expiry, issue date, request date, domain; ascending or descending), grouped (project, expiry month, state) with collapsible sections and limited to entries that need attention; a summary line counts expired, expiring, valid and pending entries, and "Copy expiry list" puts a tab-separated list on the clipboard. The view choices are stored per device. Organisation profiles are listed alphabetically, can be edited and renamed, set as default (preselected when the form opens) and linked to a project (choosing the project preselects the profile).
  - Export: save a certificate as PEM, PEM with chain (fullchain), DER, PKCS#7 (PEM or DER) or PKCS#12 (.pfx with key and chain, protected by an export password); an existing file is only replaced after confirmation.
  - Check server: fetch the certificate chain a TLS server sends for a host and port you choose, with TLS version, cipher suite and whether the name matches. Nothing is checked against trusted roots; the chain is shown even when the handshake fails afterwards.
  - Hostile files are bounded: key and PKCS#12 parameters that would take excessive time or memory are refused before decrypting, files are limited to 4 MiB, and the server check stops after 20 s.

## [1.5.0] – 2026-12-03

### Added

- File browser (SSH, SFTP mode): move entries by dragging them onto a folder in the list or onto the "Up" button; a confirmation names the count and the target. All targets are checked first, nothing is overwritten, a folder cannot be moved into itself, and if a move fails in the middle the message says how many entries were already moved. Up to 1000 entries at a time; near the edges the list scrolls while dragging (issue #32).
- File browser (SSH): drag files and folders out to the desktop or a file manager. Because a drag must start with the files already on disk, it works in two steps: "Prepare for dragging out" in the context menu (or releasing a row drag outside the window) downloads the entries into a staging folder of the app cache; then the chip "… ready – drag out" below the list is dragged to the target. Dismissing the chip, a new preparation or switching the tab cancels open downloads and frees the space; leftovers of earlier runs are removed at start. Names Windows cannot store (for example `CON` or a trailing dot) are refused on Windows. Under Wayland the drag may not start on every desktop; the app then shows "Dragging out is not possible" (issue #32).

### Changed

- Linux: the AppStream metadata in the .deb now carries five screenshots with English and German captions, so software centers such as GNOME Software or the Ubuntu App Center show them; the APT repository additionally provides DEP-11 data with the screenshots and the icon (issue #10).

### Fixed

- WSL file browser on Windows: symbolic links to folders can be opened. Windows cannot follow links inside the `\\wsl.localhost` share, so Werkterm resolves them inside the distribution (`realpath`, one `find` call per folder that contains links) and shows the folder the link points to; links to files open in the editor. Delete and rename still act on the link itself, not on its target (issue #51).
- Release text: the English text names the English menu path "Help > Check for updates" (issue #56).

## [1.4.0] – 2026-12-02

### Added

- Settings > Terminal: the font is now chosen from a real list instead of a text field whose suggestions disappeared as soon as it held a value. The list has the groups "Default", "Imported" and "Installed" (installed monospaced fonts, read from the system with fontdb on Windows and Linux; "Show all fonts" adds proportional ones). "Import font" copies a `.ttf` or `.otf` file (at most 20 MB, checked as a font) into the `fonts` folder of the data folder; nothing is installed in the system. Several styles of one family (for example Regular and Bold) can be imported and are used by weight and style; "Remove font" asks and removes all styles of the selected family. Imported fonts are used by terminal and editor, survive a restart and move with the data folder. A font that cannot be loaded is marked and can be removed. A value typed into the old field that matches no font stays selected as "Custom: …"; free text input is gone (issue #41).
- Windows: choose the shell for a new local tab. The "▾" menu next to "+" and the Terminal menu list every installed PowerShell 7 (`pwsh.exe` from `PATH`, `%ProgramFiles%\PowerShell\<n>` and the Store/winget alias; several installs such as a preview are listed separately, with their version where the file has one), Windows PowerShell 5.1, Command Prompt (`cmd.exe`, system code page) and every installed WSL distribution ("WSL: Ubuntu-24.04"; the default distribution is marked, Docker Desktop's internal distributions are hidden). The list is read again each time a menu opens, so new or removed shells appear without a restart. "+" still opens the default shell as before. Restored tabs reopen with their shell; a shell that is no longer installed ends the tab with a clear message instead of silently starting another one. Starting a tab checks only the chosen shell; a WSL distribution name is passed to `wsl.exe -d` as its own argument. "Follow terminal folder" works for PowerShell and WSL tabs, not yet for Command Prompt. (issues #19, #39, #40).
- Monitoring bar for local terminals: local and WSL tabs show CPU, RAM, network, disks, uptime and users like SSH tabs (Settings, same switch). Linux and WSL tabs read the same `/proc` values as SSH (`/proc/meminfo` "kB" are KiB and are converted to bytes). Windows tabs use the Windows API directly, without PowerShell or WMI: RAM from `GlobalMemoryStatusEx` (bytes; total is the memory usable by Windows, slightly below the installed size), cache from `GetPerformanceInfo` (pages times page size), CPU from `GetSystemTimes`, network from `GetIfTable2`, fixed and removable drives from `GetDiskFreeSpaceExW` (size and free space for the current user; network and CD drives are never queried). RAM is shown in GiB and MiB (1024-based), as before. Windows has no Linux-style swap, so swap shows "–". Closing the tab or turning monitoring off ends the sampling, including the helper process inside WSL (issue #12).
- Windows: open PowerShell 7, Windows PowerShell 5.1 and Command Prompt as administrator. The "▾" menu next to "+" and the Terminal menu list an "(Administrator)" entry for each; it asks through the regular UAC prompt, never for a password. The tab is marked with a shield. A small helper (`werkterm-elevate.exe`, installed next to `werkterm.exe`) runs only that one shell elevated and ends with the tab; Werkterm itself never runs elevated. Helper and tab talk over a named pipe that only the current user can open, with both process IDs and a one-time token checked. The helper starts only `cmd.exe` and `powershell.exe` from the Windows system folder and `pwsh.exe` from Program Files or from the Microsoft PowerShell MSIX package that winget and the Store install (issue #44; the app execution alias in the user profile is never started elevated), after checking owner and permissions of each file and folder up to the drive root, and starts them in the system folder. .NET loader variables (`COR_*`, `CORECLR_*`, `DOTNET_*`, `COMPLUS_*`) and `PSModulePath` are not passed to the elevated shell. Administrator entries are offered only for an installation for all users (MSI in Program Files); otherwise the menu says so. A declined UAC prompt or a missing helper shows a message in the tab. Administrator tabs are not reopened at start. PowerShell profiles and the Command Prompt AutoRun setting run as with Windows' own "Run as administrator"; see `docs/elevate.md` (issues #19, #40).
- File browser: the context menu of an entry gets "Copy path" (several entries one per line), "Insert path into terminal" and "Properties". Inserting puts the path at the cursor of the tab's own terminal, quoted for its shell (POSIX single quotes for SSH, WSL and Linux, single quotes for PowerShell, double quotes for Command Prompt), through the normal paste path and never with Enter; MultiExec does not distribute it. A middle click on an entry does the same, also from an editor tab opened from that terminal. Paths with control characters, and for Command Prompt paths with `"`, `%` or `!`, are not inserted. "Properties" shows name, full path, type, size, owner, group, permissions and modification time from the listing; local Windows folders show no Unix owner or permissions. Not yet: the target of symbolic links; SSH to a Windows OpenSSH server or a csh/tcsh login shell gets POSIX quoting (issue #45).
- Editor: saving a file opened from a server asks first ("Overwrite file on the server?") with the path and the session, because the file on the running system is replaced directly and services using it may need a reload or restart. If the file was opened in sudo mode, the dialog says it is written as root. "Save to server" (Enter) saves, "Cancel" (Escape) leaves the server file untouched and the tab unsaved. "Don't ask again for this file" applies to that editor tab until it is closed. Settings > Editor > "Ask before saving to the server" turns the question off (default on). Local and WSL files save without asking (issue #42).
- Tab bar: every open tab stays reachable in a small window. Tabs shrink with the available space down to 120 px (164 px with administrator, recording or log indicators); the title is shortened, icon, indicators and close button stay visible. When the tabs still do not fit, left and right arrows next to "+" scroll the bar without switching the session; the mouse wheel over the bar scrolls it too, and the active tab is brought into view when it changes. With two or more tabs, a list button shows all open tabs with the active one marked; it works with the keyboard (issue #48).
- Window title: shows the version and the update channel, for example "Werkterm v1.4.0 [Channel: stable]" (German "[Kanal: stable]"). The channel is the one in effect (Settings > Updates, or `WERKTERM_UPDATE_CHANNEL` if set); the title follows a change of channel or language at once (issue #49).
- Tabs: terminal tabs can be renamed for the open session, from the tab context menu ("Rename tab"), by double-clicking the tab or with F2 on a focused tab. Enter or leaving the field applies the name, Escape cancels; an empty field or "Use original name" brings back the automatic name. The tab, the list of open tabs, the MultiExec footer and the split view show the new name; the tooltip shows it together with the automatic name. Log and export file names, the recent connections and restored tabs keep the automatic name. Names are limited to 100 characters, control and text direction characters are removed. Editor and comparison tabs keep their file names. While a name is typed, menu shortcuts such as Ctrl+Shift+W do not act, also when renaming in the file browser (issue #55).

### Fixed

- Terminal: underscores are visible again at line height 1 on Linux. Fonts such as DejaVu Sans Mono (the fallback when Cascadia Mono is not installed) draw the underscore just below the cell, and the terminal cut every row off at its edge. Rows may now overflow downwards; the terminal as a whole is still clipped. Seen on Debian 13 (GNOME) and Linux Mint 22.3 (issue #7).
- SSH: the one-liner for "Follow terminal folder" (OSC 7) is no longer typed into targets without Bash, such as network device command lines, which rejected it as an invalid command. After connecting, Werkterm asks the target once over a separate, short-lived exec channel on the same connection whether its login shell is Bash (at most 5 seconds) and sends the one-liner only then. Output from shell startup files does not disturb the check. Servers without exec support no longer get the one-liner (issues #36, #8).
- SSH options: an algorithm in the wrong option now names the right one, for example "hmac-sha1 belongs to MACs, not HostKeyAlgorithms", instead of claiming it is not supported (issue #37).
- AppImage: local shells and other programs started by Werkterm no longer inherit the AppImage launcher environment. The launcher puts the bundled libraries first in `LD_LIBRARY_PATH` (and adds its own entries to `PATH`, `XDG_DATA_DIRS`, `PYTHONPATH`, `PERLLIB`, `QT_PLUGIN_PATH`, `LD_PRELOAD` and the GStreamer paths), so host programs on systems with newer libraries failed, for example `findmnt: … libmount.so.1: version 'MOUNT_2_41' not found` on Arch-based systems. Werkterm now removes every entry inside the AppImage from these lists and keeps the user's own entries in their order; GTK, GIO, GStreamer and Python variables pointing into the AppImage, `GTK_THEME`, `PYTHONDONTWRITEBYTECODE`, `APPDIR` and `APPIMAGE` are removed. This works with any shell, needs no change to shell startup files, and also covers an extracted AppImage (`squashfs-root/AppRun`). Werkterm itself keeps the launcher environment; the `.deb` package, Windows and SSH connections are not affected (issue #38).
- SSH browser: if the server answers the first folder listing of a connection with the generic SFTP error "Failure", Werkterm waits 300 ms and tries once more instead of showing an error until a manual refresh. If it fails again, the message names the step and the path ("Folder /home/user could not be read") and no longer repeats itself ("Failure: Failure"). Other errors are not retried (issue #35).
- Windows: folders on mounted Windows drives can be opened in the file browser of a WSL tab again. Windows denies them through `\\wsl.localhost` (for example `/mnt/c`, "Access denied (os error 5)"), so file browser, editor and folder comparison now read them through the drive (`C:\`). Mounts come from the distribution's own mount table, so a changed automount root and bind mounts work. Where the table gives no clear answer, and for read-only mounts, the old way stays and Windows may deny access. `/mnt` can be listed as well. The folder comparison skips WSL subfolders without access and marks the result as incomplete. Not covered: drives mounted with virtiofs, and Linux mounts below a Windows folder in the folder comparison (issue #50).
- Windows: PowerShell 7 LTS installed as MSIX package (winget, 7.6) is recognised for administrator tabs. It has its own package family, `Microsoft.PowerShell-LTS`, which was not on the list (issue #52).
- Monitoring bar: Windows drives are shown as "C: 70 %" instead of "C:: 70 %" (issue #53).
- Terminal: scrolling with a selection no longer jumps back to the end of the selection when the release of the mouse button got lost during dragging. xterm.js kept its scroll timer running, after the next click for good; Werkterm now ends such a drag at the next click, when the pointer moves without a pressed button, or when the window loses the focus. A mouse release outside the terminal no longer counts as keyboard input for MultiExec (issue #54).

## [1.3.0] – 2026-11-21

### Added

- File browser: select several entries. Click selects one entry, Ctrl+click adds or removes an entry, Shift+click selects the range from the last clicked entry; the arrow keys, Home and End move the selection, with Shift they extend it, Ctrl+A selects all entries and Escape keeps only the focused one. Right-clicking a selected entry keeps the selection, right-clicking another entry selects only that one. Opening another folder clears the selection; a refresh or a new sort order keeps it and only drops entries that are gone. With more than one entry selected, "Download" asks once for a target folder and queues all files and folders as one batch, so "Overwrite all" and "Cancel" apply to all of them and existing local files are not replaced without asking; "Delete" asks once with the number and the first names (and the number of entries inside selected folders), deletes one entry after the other and names failed entries in the status line; "Permissions" applies one dialog to all selected entries (symbolic links are skipped, the recursive option applies to the folders). "Rename" and "Open in editor" are disabled for several entries, F2 then does nothing. The list shows "n selected" below the entries. A single selection behaves as before (issue #34).
- Sessions panel: organise saved sessions with the mouse or the keyboard. Drag a session, or the whole multi-selection, onto a folder or onto free space in the list (top level); drag folders into other folders. The target folder is outlined while dragging; Escape cancels, and a folder can never be dropped into itself or one of its subfolders. Dragging uses pointer events, not HTML drag and drop, so it works the same on Windows, X11 and Wayland and does not interfere with dropping files on the file browser. Context menu (also via the context-menu key or Shift+F10): "Move to…" opens a dialog with the folder list and a path field (a new path creates the missing folders), "Rename folder" (also F2, edited in place; renaming onto an existing sibling asks before merging, dragging merges without asking), "New folder…" (also in the toolbar) and "Remove empty folder". Renaming or moving a folder takes all sessions and subfolders below it along; moving into an existing folder merges them. After each move or rename the status line offers "Undo" for 10 seconds. Undo turns back exactly that change in one step: a session returns only if it is still where the change put it (sessions changed or deleted on another device in the meantime are left alone and counted in the status line), only the empty folders the change added or removed are taken back, and expanded folders return to their previous state. A rename is checked for every resulting path first and is rejected as a whole if one would be invalid or longer than 1024 characters. Session IDs and jump-host references never change. Every change is a single atomic write of `sessions.json` and is not reported as an external change in a shared data folder. Empty folders are stored in an optional `folders` list in `sessions.json` (format version stays 1; older Werkterm versions ignore the list and drop it when they save). A folder emptied by a move stays until it is removed; "Delete folder with all sessions" removes the sessions and the empty subfolders in the same single write (if a session is protected as jump host or by a tunnel, the folder stays). Folder names are trimmed of spaces, tabs, line breaks, Unicode spaces and U+FEFF at both ends of each level, the same way in the panel and in the file (issue #1).
- Three dark retro designs whose Tuxes follow their own rules instead of the normal walker, drawn in the design's look in every state. "Retro Lemminge": every 2nd row counted from the bottom turns into soil while the Tuxes are active, the rows in between stay readable; numbers and paths on soil rows become steel; Tuxes dig by hand straight down, as a tunnel through a word or diagonally, and shrug and turn round on steel; umbrella and climber abilities (the climber shows a blue badge and climbs a wall one level up); a fall of one level is survived, two only with umbrella, the drop out of the hatch does not count; stopper, builder (one level of stairs), hatch and exit door. "Retro Gerüst": girders on every 2nd row counted from the lowest text row, the rows in between stay readable; ladders span the rows between two girders and prefer free columns; a crane robot on the top girder (always visible) throws barrels and crumbles the top 3 text rows; a barrel only hits a Tux on the same girder or ladder, the hit Tux restarts bottom left, the goal is at the top. "Retro Hüpfer": every 2nd row counted from the bottom turns into bricks while the Tuxes are active, the rows in between stay readable; the Tuxes zigzag over the bricks, stomp through a brick row one level down with a crouch jump and never land higher after a random hop; ?-blocks sit in a word gap of the brick row above a Tux (never in the top 3 text rows), items come out below and fall to the Tux's level; goal flag and exit pipe bottom left. On terminal activity the Tuxes leave in the design's own way within a second (Lemminge pop from left to right, Hüpfer jump away with a coin sparkle, Gerüst beam out) without holding up input, then the normal text returns. Soil, bricks and destroyed text are overlay only; Tuxes leave on their own after 10 minutes; nothing runs with Tux off or reduced motion. Designs are defined in the app, not in the design tokens (issue #25).
- SSH sessions: "Advanced SSH options" field (one option per line as `-o Key=Value`, `Key=Value` or `Key Value`), stored with the session and included in session export/import. Quick connect accepts the same `-o Key=Value` arguments before `user@host[:port]`. Supported: `KexAlgorithms`, `HostKeyAlgorithms`, `PubkeyAcceptedAlgorithms` (alias `PubkeyAcceptedKeyTypes`), `Ciphers`, `MACs` with OpenSSH list syntax (`+` appends, `-` removes, `^` puts first, a plain list replaces), plus `ConnectTimeout`, `ServerAliveInterval` and `ServerAliveCountMax`. This reaches older servers that only offer legacy algorithms such as `diffie-hellman-group14-sha1`, `diffie-hellman-group1-sha1`, CBC ciphers (including `3des-cbc`) or `hmac-sha1`; the defaults are unchanged. Weak algorithms enabled this way are flagged in the session dialog, in the Werkterm import preview and as a line in the terminal after connecting. Naming a group exchange algorithm explicitly accepts groups from 2048 bits (default minimum 3072; 1024-bit groups are not supported). `ConnectTimeout` limits each TCP connect attempt, like OpenSSH, and never shortens the default handshake time. Encrypted key files whose type `PubkeyAcceptedAlgorithms` excludes are skipped without asking for the passphrase. Unknown options, unknown algorithm names and malformed lines are rejected with the line number before connecting. A jump host uses the options of its own session.
- APT test distribution for `.deb` installs: test builds are published to the APT distribution `test` as well (`npm run publish-pkg -- <version> --channel test` now uploads the .deb with `deb-test`). With the update channel on Test, the update dialog of a `.deb` install explains how to add `test` to `Suites:` in `/etc/apt/sources.list.d/werklade.sources` and offers the steps plus a one-line command to copy. Back on Stable, a `.deb` install with a newer test build now sees the stable release as a downgrade offer and gets the commands to remove `test` and install the stable version with `sudo apt install werkterm=<version>`. Werkterm only shows and copies these commands; it never runs them.
- Session dialog: under "Advanced", a saved session with a remembered paste choice ("Remember for the profile" in the paste dialog) shows that choice and offers "Reset remembered paste choice". The reset takes effect immediately, without saving the session, and only affects this session; other sessions and the choice remembered for all terminals stay. A choice remembered for an open tab stays until the tab is closed; the button's tooltip says so (issue #5).
- Settings > General > Interface size: scales the whole interface to 90 %, 100 %, 110 %, 125 % or 150 % (100 % by default). The size is stored per device and not synced through the data folder, because screens differ between devices. It is applied at startup from the local cache before the first render (waiting at most 300 ms) and immediately on change; if a change fails, the status line says so and the selection returns to the size actually shown; terminals and the Tux overlay adapt to the new size. Unknown values fall back to 100 %. The per-terminal font zoom with Ctrl+mouse wheel is unchanged (issue #6).
- File browser: rename files and folders over SFTP, also in sudo mode. "Rename" in the toolbar (next to "Delete"), in the context menu or F2 on the selected entry edits the name in place; for files the name without the extension is preselected. Enter or leaving the field applies, Escape cancels. The entry stays in its folder: names with "/", "." and ".." are rejected, and an existing file, folder or link of the new name is never replaced. After the rename the list is reloaded and the renamed entry stays selected (issue #33).
- File browser: folder download and upload over SFTP, also in sudo mode. "Download" on a folder asks for a local target folder and creates the folder of the same name inside it; the upload button now offers "Upload files" and "Upload folder", and dropped folders are uploaded as well. Folders are created first (remote with 0755), then every file runs as its own job in the transfer queue with progress, cancellation and the existing overwrite question; the status line shows the position ("Folder logs: 12 of 40 files"). "Overwrite all" and "Cancel" apply to the whole folder; existing folders are reused, and files that already exist locally are no longer replaced without asking. Symbolic links inside the folder are not followed but skipped and counted in the final status line, like special files and names that cannot be used on the target (on Windows for example `a:b`, `nul.txt` or a trailing dot). Downloads to Windows are rejected before anything is transferred if two names differ only in case. Folders with more than 10,000 entries or nested deeper than 32 levels are rejected before anything is transferred; Cancel also stops reading the folder. The final status line names up to five failed files, and after a cancel it says how many files were transferred; if the connection is lost, the rest of the folder is dropped with one message instead of one error per file. New uploaded files get 0644, or 0755 if the local file is executable (Linux). Without SFTP (exec listing) folder transfers stay unavailable (issue #11).

### Fixed

- Linux: a touchpad pinch no longer scales the whole interface. It now changes the font size of the focused terminal or editor, in the same steps as Ctrl+mouse wheel (one size per 10 % pinch); a pinch while neither has the focus does nothing. WebKitGTK handled the pinch itself as page zoom, out of reach of the app's zoom guard; Werkterm now turns that off and handles the gesture itself. The interface size setting is unchanged. Windows already ignored the pinch for the interface (issue #27).
- Terminal: a connection that fails to start (for example a connect, name resolution or address timeout, a rejected login or a cancelled password prompt) now ends like a regular disconnect. The error stays visible and is followed by the usual hints: Return closes the tab, R restarts the session, S saves the output. If the shell already ended while the connection was still being set up, the error is shown once, above the hints, instead of below them.
- Paste dialog: Enter now confirms the paste as soon as the dialog opens, and Escape cancels. Focus used to land in the text field, so Enter only inserted a line break. In the text field Enter still inserts a line break; checkbox, selection and the other buttons keep their own Enter behaviour. The confirming Enter is no longer passed on to the terminal.
- Shared data folder: designs and icon sets changed outside Werkterm (for example on another device through a cloud folder) are now picked up when the window gets focus, like sessions, tunnels, macros and settings. New designs appear, changed ones are replaced and deleted ones disappear; a changed active design is applied right away. If the active design is still missing at the next check (so a half-synced file or a rename that arrives before the settings does not count), the default design is used and the status line says so. Designs being edited in Werkterm are not reloaded until the edit is saved. The active imported icon set is reloaded; if it no longer exists, the default icons are used. A folder that cannot be read, or a reload that fails, is tried again at the next check (issue #3).
- Data folder switch: if copying the current data to the new folder fails, or the new location cannot be saved afterwards, everything the switch created there is removed again, including folders created for the new path. Files and folders that already existed in the target are never touched. Folders only go when they are empty, files only when their size and modification time are still those of the copy (a sync client may have replaced them in the meantime), and nothing is removed through a symlink or junction that replaced a folder on the way. The error message keeps the original cause and adds the result: partial copy removed, or how many entries remain in which folder (issue #4).
- Transfers: the cancel button and a progress bar (share of the file, or of the folder by files) now stay at a fixed place on the left of the status bar instead of moving with the length of the transfer text (issue #29).
- Toolbar: at a large interface size the labels wrap below the icons instead of overlapping them (issue #30).
- Paste dialog: the remembered choice is offered "for this session", matching the session dialog, instead of "for the profile" (issue #31).
- Linux: dropping files or folders onto the file browser works on HiDPI screens (for example Ubuntu 26.04 at 200 %). The drop position, already in logical pixels on Linux, was scaled down a second time and missed the file list. Under the experimental Cinnamon Wayland session (Linux Mint) the desktop delivers no drop events at all; there the upload button or the X11 session works (issue #28).

## [1.2.0] – 2026-11-20

### Added

- Settings > Updates > Update channel: Stable or Test, stored per device and not synced (Stable by default). The test channel offers whichever is newer, the latest test build or the latest stable release; if one of the two cannot be read, the other one is used and the update dialog says which one was not checked. Back on Stable, the latest stable release is offered even when an installed test build is newer; installing that downgrade needs an explicit confirmation in the update dialog, which warns that settings only known to the newer version may be lost. The install only proceeds with the exact version the dialog showed. `WERKTERM_UPDATE_CHANNEL=test` or `=stable` still overrides the setting. .deb installs keep getting updates through APT; the settings say so.

## [1.1.0] – 2026-11-16

### Fixed

- Linux: the window no longer stays black on NVIDIA graphics with the open-source nouveau driver; Werkterm now applies the WebKit workaround (`WEBKIT_DISABLE_DMABUF_RENDERER=1`, also under Wayland) there too.
- Linux: started from a shell without a graphical session (for example over SSH, after `su -` or on a text console), Werkterm now prints a short explanation and exits with code 1 instead of aborting with a GTK panic.
- SSH: the helper command for "Follow terminal folder" no longer stays visible on hosts with slow logins (it is only sent once a shell prompt is recognised, never into password prompts, questions or full-screen programs, and not after the user started typing), and it no longer appears in the shell history on systems without `HISTCONTROL=ignorespace` (for example AlmaLinux).

### Changed

- Settings: the tabs are listed on the left and the dialog is wider, so all tabs fit without scrolling sideways; only the content scrolls. Arrow keys, Home and End move between tabs. "Clear recent" is a button in the General tab.
- The update dialog shows the release notes formatted (headings, lists, code) instead of raw Markdown. Links stay plain text.

## [1.0.0] – 2026-11-15

### Added

- AppStream metadata in the .deb, so software centers show Werkterm with description, license and links to the project page and issue tracker on GitHub.
- Linux menu entry: the description (`Comment`) is English by default with a German translation (`Comment[de]`), so desktop environments show it in the system language. It is listed only under System (terminal emulators), no longer also under Network, so it no longer appears twice in some menus.
- Interface language German or English: Settings > General > Language ("System language" by default; any system language other than English falls back to German). Stored per device. Menus, toolbar, sidebar, tabs, start page, keyboard-shortcut help and the settings tabs are translated, and so are all dialogs, the editor (including the search panel and folding), the file browser, sessions, tunnels, macros, tools, data folder and update dialogs. Messages from the backend (connection, file, session, tunnel, update and device errors) are sent as codes and shown in the interface language; technical details from libraries and the operating system (for example "os error 2") stay in their original English wording.

### Changed

- German menu and toolbar names are now consistently German: Sitzungen, Werkzeuge, Ansicht, Teilen, Einstellungen, Hilfe, Makros, Schnellverbindung. Alt shortcuts for the German menus follow the new names (for example Alt+A for Ansicht instead of Alt+V, Alt+W for Werkzeuge instead of Alt+O); the shortcut help lists them for the current language.
- Dates, numbers and sorting follow the interface language instead of a fixed German locale.
- The settings dialog opens on the new General tab.
- German texts follow one style: no "bitte", no direct address, consistent terms (for example Sprungserver instead of "Jump host", Übertragung instead of "Transfer", Im Editor öffnen, Aktualisieren, Fingerabdruck); English leftovers such as "Refresh" or "Follow Terminal Folder" are German now.
- Sizes and counts use the decimal and thousands separators of the interface language (German "1,5 KB", "100.000").
- Session logs of Telnet and serial connections record connection notices as language-neutral codes (for example `[SERIAL_REMOVED device=/dev/ttyUSB0]`) instead of German text.
- When several tunnels fail to start automatically, every failure is reported with its tunnel name instead of one combined text.
- Errors in damaged data files (macros, sessions, tunnels, recent list) only name line and column, so no values from the file (such as typed text) appear in the status line.

### Removed

- Takeover of sessions, keyring entries and interface preferences from installations made before the rename to Werkterm (before 0.1.0).

### Fixed

- AppImage: the GStreamer plugins WebKitGTK needs are now included. Before, the window could stay black or rendering could crash unless `GST_PLUGIN_PATH_1_0` pointed to the system plugins; remove this variable from 1.0.0 on.

## [0.1.8] – 2026-11-13

### Added

- Update check: "Hilfe > Nach Updates suchen…" asks https://pkg.werklade.de for a newer version. AppImage, NSIS and MSI installations download and install the signed update themselves; .deb installations are pointed to the package manager. A check at startup is opt-in (Settings > Updates, off by default). Werkterm contacts no other host, and never without this click or setting.

- Paste confirmation dialog: the new list "Remember choice?" offers "Don't remember", "Remember for this tab", "Remember for the profile" (saved session) and "Remember permanently". The remembered choice is the action (paste / paste as one line) including "Remove last line break". Content with control characters always asks. With MultiExec only "Remember permanently" applies. Settings show the current state and offer "Reset remembered choice".
- `npm run check-paths` checks release binaries for user paths of the build machine.
- Selectable data folder: on first start Werkterm asks "Choose data folder" (default folder or a folder of your own, for example one synchronized by a cloud client and shared by several devices). Changeable later under Settings > Data folder; Werkterm restarts on change, running tunnels are stopped and open connections are closed after confirmation.
  - The data folder holds `sessions.json`, `tunnels.json`, `macros.json`, `settings.json`, `designs/` and `icon-sets/`. Per device stay: passwords (OS keyring), recent list, last open tabs, editor cache, logs and the log folder path, window and column widths.
  - If the chosen folder already contains Werkterm data, it is used; otherwise the existing data can be copied there (nothing is overwritten, the source stays unchanged).
  - If the folder is unreachable (for example a cloud drive that is not mounted), a dialog offers "Try again", "Choose another folder" and "Use default folder". Nothing is written until then; there is no silent fallback.
  - Changes from outside (sync client) are detected when the window regains focus and reloaded. Before saving, settings are compared with the last version read; if they differ, only your own changes are applied on top of the new version.
  - Settings now live in `settings.json` instead of the webview storage; existing settings are taken over once.
  - Known limit: if two devices edit the same session at the same time, the last saved version wins or the sync client creates a conflict copy. The files are not encrypted and contain host names and user names, but no passwords.

### Changed

- Ctrl+mouse wheel and the two-finger zoom gesture now change the font size of the terminal or editor tab under the pointer instead of scaling the whole window. The zoom applies to that tab only and is not saved; the terminal context menu and "Schrift Standard" reset it.
- .deb: `libdbus-1-3` is now a dependency, `xdg-utils` a recommendation.
- Linux packages require glibc 2.39 or newer (Debian 13, Ubuntu 24.04 and derivatives). The .deb now declares `libc6 (>= 2.39)`, so older systems such as Debian 12 refuse the installation instead of failing at startup.

### Fixed

- Linux/GNOME: the running window showed a gear instead of the Werkterm icon in the panel, and a pinned launcher was not recognized as running. The desktop entry now names the window class (`StartupWMClass`).
- Windows: saving sessions, tunnels, macros and settings repeats the last step briefly if a sync client currently holds the file locked.
- Linux: black window on systems with NVIDIA graphics and the proprietary driver. At startup Werkterm sets `WEBKIT_DISABLE_DMABUF_RENDERER=1`, under Wayland also `__NV_DISABLE_EXPLICIT_SYNC=1`, only if such a graphics card is detected and none of these variables (including `WEBKIT_DISABLE_COMPOSITING_MODE`) is set by the user. The variables are not passed on to local terminals. Disable with `WERKTERM_NO_WEBKIT_WORKAROUND=1`; force on affected systems without a detected NVIDIA card with `WERKTERM_WEBKIT_WORKAROUND=1`.
- Release packages no longer contain directory paths of the build machine (source paths in the executable are rewritten).
- Paste: control characters in the range U+0080–U+009F are recognized as control characters.
- Monitor bar: RAM is now shown in binary units (GiB, tooltip MiB) and matches what Proxmox and `free -h` report. Before, 93.46 GiB appeared as 100.35 GB.

## [0.1.7] – 2026-11-08

### Fixed

- SSH: shells started inside an SSH session, for example `pct enter` on Proxmox, `su` or new tmux windows, no longer print `__werkterm_osc7: command not found` before every prompt. The Follow Terminal Folder hook no longer exports `PROMPT_COMMAND` and only runs where its function is defined.

## [0.1.6] – 2026-11-08

### Changed

- Werklade Hell: text on orange buttons is now slate instead of white, so it meets WCAG AA contrast (4.5:1 instead of 3.3:1).
- The primary dialog button uses the new design token `accent-hover-fill` under the pointer (Werklade Hell: a lighter orange, so slate text stays readable). Custom designs saved without this token keep their own hover colour.

## [0.1.5] – 2026-11-08

### Changed

- New Werkterm logo and app icon in the Werklade style (slate tile, orange drawer with a prompt, grey drawer), taken from the shared Werklade design set; replaces the blue terminal icon with Tux.

## [0.1.4] – 2026-11-08

### Changed

- Werklade Dunkel and Werklade Hell are built directly from the shared Werklade design tokens; `npm run sync-design` also copies the shared icons, `npm run check-design` reports differences without changing files.
- The home, MultiExec, help, split, view and quit icons now come from the shared Werklade icon set.

### Fixed

- Werklade icons: the quit icon sits in a tinted ring like the refresh and undo icons instead of an open, filled power symbol.

## [0.1.3] – 2026-11-08

### Added

- Windows 10/11 x64 packages: NSIS installer (per user, no admin rights, German/English) and MSI.
- Hardware overview on Windows with the same sections as on Linux (System, CPU, Memory, Hardware, Disks, Network, DNS).

### Changed

- Werklade icons: new-session, new-folder, new-file and parent-folder icons carry a round badge (plus or arrow) that closes the outline; refresh, undo, redo, wrap and jump arrows sit in a tinted ring instead of a filled disc.

## [0.1.2] – 2026-11-08

### Added

- Designs: the whole app (interface, terminal, editor, monitoring) follows a design. New built-in designs Werklade Dunkel (default for new installs) and Werklade Hell; a Design tab edits colours with live preview and contrast warnings, duplicates, exports and imports designs.
- Icon sets: Standard and Werklade (duotone with a soft accent fill) built in; import a folder of SVG files (sanitized) and export a template to create your own.
- Export all, selected or folder sessions to a Werkterm session file (no passwords) and import it on another device with preview, duplicate detection and jump-host remapping.

### Changed

- The Sessions menu lists new session, panel and import/export actions above the saved sessions.

## [0.1.1] – 2026-11-08

### Fixed

- The hardware overview keeps the shell open instead of ending the session.
- WindTerm import explains `profiles.config` problems (Windows paths, missing `user.sessions`) and falls back to other `default.v*` profiles.
- Shell dotfiles (`.bashrc`, `.profile`, …) and env/config files without extensions are syntax-highlighted.
- In MultiExec, clicking a terminal makes it active, so the monitoring bar and SSH browser follow it.

## [0.1.0] – 2026-11-08

### Added

- Tauri 2 application for Linux with Rust and React/TypeScript, Debian and AppImage packaging; Windows/WSL development support.
- Local, SSH, Telnet and serial terminals, split views, MultiExec, terminal settings and Linux root/process/hardware tools.
- SSH/SFTP on one connection, exec listing fallback, known_hosts checks, agent/key/password authentication, PuTTY keys, keepalive, jump-host chains and local/remote/SOCKS5 tunnels.
- Remote monitoring with detailed tooltips.
- OSC 7 directory following, queued file transfers, drag and drop, file/directory creation, recursive deletion/chmod and sudo mode.
- Saved session folders, search, recent sessions, last-tab restoration, MobaXterm/WindTerm session imports, MobaXterm color import and keyring-backed passwords.
- Local/remote editor with syntax highlighting, folding, search/replace, color-code backgrounds, UTF-8/EOL/BOM handling, conflict checks, in-place writes and per-instance cache backups.
- File comparison and recursive folder/content comparison.
- Macro recording/playback, text/wait/prompt steps, shortcuts and MultiExec integration.
- Terminal copy/export (TXT/HTML/RTF), editable paste confirmation, session logging, close confirmation and Return/R/S session-end menu.
- SSH key generation, open local ports, ASCII table, Linux serial-permission assistance and Tux idle animation.
- English/German READMEs with Linux screenshots and architecture documentation.

### Changed

- Renamed the project to Werkterm, including product, package/executable and application identifier (`de.werklade.werkterm`); the integrated editor is named Editor.
- Copy valid legacy `sessions.json` when the new configuration has no session file, preserving the original. Migrate legacy keyring entries on use. Frontend localStorage preferences start fresh.
- Open the SSH shell before SFTP to preserve PAM login messages; drain terminal output immediately to avoid setup deadlocks.
- Use cancellable Linux PTY reading and process-group termination with SIGKILL escalation.
