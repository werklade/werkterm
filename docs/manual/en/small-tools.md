# Small tools

[Manual](README.md) · Deutsch: [Kleine Werkzeuge](../de/small-tools.md)

Short descriptions of the smaller tools: generating SSH keys, open ports, ASCII table, root terminal, processes, hardware, Tux walker and the help for serial permissions. This page applies to Werkterm 1.8.

The tools ASCII table, SSH keys, certificates, open ports and SSH tunnels open as a tab or in their own window (**Settings > General > Open tools as**). Each tool also offers **Open in its own window** or **Open as tab**.

## Generate an SSH key

Creates a key pair and saves it as files. **Tools > Generate SSH key**.

1. Choose the **Type**: ed25519 or RSA. For RSA, choose the **Key length** (default 3072 bit).
2. Optionally enter a **Comment**.
3. Set a **Passphrase (optional)** and confirm it under **Repeat passphrase**.
4. Click **Generate**. The **Public key** appears in the field.
5. Choose **Save private key…** and **Save public key…** and set the targets.

Warnings:

- If the target file exists, Werkterm asks **Overwrite key file?**. The previous content is lost when overwriting; back up existing keys first.
- On Windows, Werkterm does not restrict the file permissions of the key file. A passphrase is recommended there; without a passphrase, Werkterm asks before saving.
- Enter the public key on the server in `~/.ssh/authorized_keys`. Never share the private key.

## View open local ports

Lists listening ports of this computer with **Protocol**, **Address**, **Port**, **PID** and **Process**. **Tools > Show open local ports**; **Filter ports…** narrows the list.

Process names of other users need root rights. Werkterm reads only local operating system data and does not scan any network.

## Look up ASCII characters

**Tools > ASCII table** shows the characters 0 to 127 with **Dec**, **Hex**, **Oct**, **Char** and **Name**.

- Search field: character, decimal number, `0x` hex value or name.
- **128–255 (ISO-8859-1)** shows the extended range.
- A click on a value copies it.

## Open a root terminal (Linux)

Warning: all input in the tab takes effect with root rights.

**Tools > Root terminal** opens a tab (**Root**) that starts `sudo -i` on the local computer. sudo asks for the password in the tab. Linux only.

## View running processes (Linux)

**Tools > Running processes** opens a tab (**Processes**) that starts `htop` if installed, otherwise `top`. The shell stays open afterwards. Linux only.

## Show hardware

**Tools > Show hardware** opens a tab (**Hardware**) with a read-only hardware overview from a bundled script (Linux: shell script, Windows: PowerShell). The shell stays open afterwards.

## Use the Tux walker

An idle animation: after a period without input, penguins walk across the window.

- **Tools > Start Tux walker** starts the animation immediately.
- Under **Settings > Terminal > Tux walker**: **Enable Tux walker**, **Idle time (minutes)** (1 to 120), **Number of Tuxes** (1 to 8), **Speed**, **Fall speed**, **Digging**, **Performance** and **Test now**.
- **Number of Tuxes**: the retro scenes of the designs show at most 6 (Lemminge), 5 (Hüpfer) or 3 (Gerüst) Tuxes.
- **Speed** (**Slow**, **Normal**, **Fast**, **Very fast**) speeds up or slows down all scenes: walking, falling, digging and climbing.
- **Fall speed** (**Slow**, **Normal**, **Fast**) and **Digging** (**Off**, **Low**, **Normal**, **High**) apply to the classic walker and the Lemminge. With **Off**, no Tux digs holes into the text.
- **Performance**: **Normal** draws 30 frames per second. **Low** draws 5 frames per second and shows at most 2 Tuxes; this eases computers without a graphics card. The Tuxes move at the same speed, but less smoothly. **Normal** brings back the number you set before.
- **Virtual machines (Linux)**: if Werkterm detects a virtual machine, the Tux walker does not start by itself there, because the processor often draws the graphics. **Test now** and **Tools > Start Tux walker** still work. **Start by itself in this virtual machine anyway** allows the start after the idle time; the switch only appears in virtual machines and applies to this device.

## Fix serial permissions on Linux

If the permission for a serial device is missing, Werkterm shows **No permission for <device>**. The help determines the device group (for example `dialout` or `uucp`).

Warning: the command changes user groups of the system and needs root rights. Read the command before running it. If Werkterm cannot determine the group, `dialout` is only a guess and must be checked before running.

1. Choose the tool for the permissions (recommended is marked) and check the **Full command**.
2. Choose **Run in local terminal**; the password is entered in the local terminal. Alternatively, choose **Copy command** and run it yourself.
3. Log out and in again. The group takes effect only afterwards; it takes effect immediately in a shell started with the group command (the dialog names it).
4. **Reconnect**.

If the required tools are missing, the dialog shows them and the installation hint for root.

## Known limitations

- The permission help has not yet been tested on real devices in the packaged application, see [README.md, Known limitations](../../../README.md#known-limitations).

Next: [Settings](settings.md)
