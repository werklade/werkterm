# Updates

[Manual](README.md) · Deutsch: [Updates](../de/updates.md)

Werkterm checks for new versions and, depending on the installation type, installs them itself or shows the matching procedure. This page applies to Werkterm 1.8 on Linux and Windows 10/11 (x64). For a detailed description of the channels and APT commands: [README.md, section Updates](../../../README.md#updates).

## Privacy

The check contacts only `pkg.werklade.de` and transmits no data. It runs on click and once at start, as long as **Check for updates on start** is on. From 1.8.0 the setting is on by default; an already stored setting "off" stays off.

## Check for updates

1. Choose **Help > Check for updates…**. If a new version is known, the entry reads **Check for updates… (version <x> available)**; the footer shows **Version <x> available**.
2. The dialog names the installed version with its installation type (**AppImage**, **DEB package**, **RPM package**, **Windows installer (NSIS)**, **Windows installer (MSI)**), the available version, the date and the changes.
3. Continue depending on the installation type:

| Installation type | Procedure |
| --- | --- |
| AppImage, NSIS, MSI | **Download and install**. Werkterm verifies the signature against a built-in key, installs and restarts. |
| DEB package | The dialog shows APT commands to copy, normally `sudo apt update && sudo apt upgrade`. Werkterm never runs them itself. This requires that the Werklade repository is set up. |
| RPM package, other installation | The dialog names the download address; the update is done by hand. |

Warning before the step: when installing, Werkterm closes open connections and stops tunnels and logs. Running transfers are cancelled; the dialog warns about this. Stopped tunnels and logs do not start automatically after the restart. On Windows, an administrator prompt can appear after quitting; if declined, the previous version stays installed and Werkterm must be started by hand.

## Choose the update channel

Under **Settings > Updates > Update channel**:

- **Stable**: default.
- **Test**: delivers test builds before the release. They can be unfinished.

The setting applies per device. The environment variable `WERKTERM_UPDATE_CHANNEL` (`test` or `stable`) takes precedence; the setting then has no effect.

Bash:

```bash
WERKTERM_UPDATE_CHANNEL=test ./Werkterm_<version>_amd64.AppImage
```

PowerShell:

```powershell
$env:WERKTERM_UPDATE_CHANNEL='test'; & "$env:LOCALAPPDATA\Werkterm\werkterm.exe"
```

### Switch back to Stable

Warning: the switch can lead to an older version. Settings that exist only in the newer version can be lost.

1. Set **Update channel** to **Stable**.
2. Choose **Check for updates…**. Werkterm offers the stable version, even if it is older than the installed test version.
3. Read the note and confirm **Switch back to Stable**.

For DEB installations, the dialog shows APT commands instead, to remove `test` from the package source and to install the stable version with `sudo apt install werkterm=<version>`. `apt policy werkterm` shows the available stable version.

## Verification

- After the restart, the window title shows `Werkterm v<version> [Channel: <channel>]`.
- **Help > Check for updates…** reports **Werkterm is up to date (version <x>)**.

## Rollback

The previous version is kept as a backup if an update fails (**The update failed; the previous version is kept as a backup next to the app**). Older packages are on the [GitHub releases page](https://github.com/werklade/werkterm/releases).

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| The update server is unreachable | Check the network and try again. |
| The update signature is invalid | Do not install the update; search again. |
| The AppImage folder is not writable | Put the AppImage in a writable folder. |
| This installation is updated through the package manager | DEB installation: use APT. |
| The update was not installed. Werkterm must be restarted. | Restart Werkterm and search again. |
| Test channel not reachable, only Stable checked. | The test channel does not respond; check again later. |

## Known limitations

- After an update, the Windows taskbar may still show the old icon; remedy: [README.md, Windows installation](../../../README.md#appimage-windows-installers-and-deb-file).

Next: [Keyboard shortcuts](shortcuts.md)
