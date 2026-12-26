# Settings

[Manual](README.md) · Deutsch: [Einstellungen](../de/settings.md)

Settings open with **Settings…** (menu **Settings**) or **Ctrl+,** (except in the terminal) and are divided into seven sections. Changes apply immediately. This page applies to Werkterm 1.8.

## General

| Setting | Effect |
| --- | --- |
| **Language** | **System language**, **Deutsch**, **English** |
| **Interface size** | Scales the interface in percent |
| **Open tools as** | **Tab** or **Separate window**; applies to ASCII table, SSH keys, certificates, open ports and SSH tunnels |
| **Main folder for certificates** | See [Certificates](certificates.md) |
| **Clear recently used** | Clears the list on the Home tab |

## Terminal

| Setting | Effect |
| --- | --- |
| **Tux walker** | Idle animation, see [Small tools](small-tools.md#use-the-tux-walker) |
| **Confirm paste** | **For multiple lines**, **Always**, **Never**. **Reset remembered choice** deletes remembered answers |
| **Font** | Default (Cascadia Mono / DejaVu Sans Mono), installed fonts, imported fonts; **Show all fonts** |
| **Import font** | Loads a `.ttf` or `.otf` file; **Remove font** deletes it again |
| **Font size**, **Line height** | Size 8 to 32, line height 1 to 2 |
| **Cursor shape** | **Block**, **Bar**, **Underline**; **Blinking cursor** |
| **Ask before disconnecting active SSH connections** | Prompt when closing |
| **Copy selected text automatically** | Copies on every selection |
| **Right click** | **Context menu** or **Paste directly (like PuTTY)** |
| **Scrollback lines** | 1000 to 100000 |
| **Show timestamp per line** | Time left of every terminal line. When switched on in a running session, the times of earlier lines appear too; with prompt highlighting off, the display starts with the current line |
| **Time format** | Presets such as `13:05:09`, `1:05:09 PM`, `13.12.2026 13:05` or `Mon 13:05:09`; **Custom format…** takes a pattern with a preview. Tokens: `yyyy`/`yy` year, `MMMM`/`MMM`/`MM`/`M` month (long/short name, number), `dddd`/`ddd` weekday long/short, `dd`/`d` day, `HH`/`H` hour 24 h, `hh`/`h` hour 12 h, `tt` AM/PM, `mm`/`m` minute, `ss`/`s` second. Text in `'…'` stays as it is (for example `HH:mm 'h'`). The column is as wide as the longest possible text |
| **Show user and computer in local shell tabs** | Local tabs are named `user@computer`, see [Terminal](terminal.md#manage-tabs) |
| **Show user and host instead of the session name in saved session tabs** | SSH tabs are named `user@host` with the name the server reports |
| **Color scheme** | **From design**, built-in or imported schemes |
| **Import colors from MobaXterm…** | Reads the colors from a `MobaXterm.ini` |

## Editor

**Font size**, **Wrap lines by default**, **Tab width** (2, 4, 8) and **Ask before saving to the server**. See [Editor](editor.md).

## Log

| Setting | Effect |
| --- | --- |
| **Log folder** | Target folder of the logs (**Choose folder…**) |
| **Log all sessions** | Writes a log for every session |
| **Remove color and control codes** | Makes logs easier to read |

If input is echoed by the server, it appears in the log. Hidden password input does not.

## Design

The design sets colors for **Interface**, **Accent and status**, **Terminal**, **Editor** and **Monitoring**.

Included: **Werkterm Dark**, **Werklade Dark**, **Werklade Light**, **Retro Lemminge**, **Retro Gerüst**, **Retro Hüpfer**.

### Change the design

1. Under **Design**, choose a design. The preview shows the effect.
2. Change colors with the color picker or a hex value. For an included design, Werkterm automatically creates a copy of its own (**(copy)**).
3. The display **contrast n:1 (recommended 4.5:1)** warns about hard-to-read color pairs.

More actions: **Duplicate**, **Rename**, **Delete** (with confirmation), **Export…** and **Import…**. Designs are stored in the data folder under `designs/`. Werkterm does not reload external changes to designs.

Back to the starting point:

- **Discard changes** restores the colors an own design had when the **Design** tab was opened. For a copy that was just created, these are the colors of the included design.
- **Reset to original** gives an own design, after a confirmation, all colors of the included design it started from; name and design are kept. The original is the included design that shares the most colors; the confirmation names it.
- The arrow next to a changed color resets only that color to the original.
- **Use default design** switches to **Werklade Dark** after a confirmation. The own design is kept and can be selected again or removed with **Delete**. If the terminal color scheme is set to **From design**, the terminal shows the default colors again too.

### Use icon sets

Icon sets replace the symbols of the interface.

1. Under **Icons**, choose an **Icon set**. **Default** is preset.
2. **Export template…** writes all icon names as SVG files into a folder. The export does not overwrite existing files.
3. Edit the files. File names must match the icon names, for example `folder.svg`. Werkterm uses the default for missing icons. The class `class="wl-fill"` marks areas that receive the accent tint in the Werklade set.
4. Choose **Import icon set…** and enter a name.
5. **Delete** (icon set) removes the set; afterwards **Default** applies.

Werkterm validates imported SVG files. Invalid files, files with DOCTYPE or entities and files that are too large are rejected or skipped. Icon sets are stored in the data folder under `icon-sets/`.

## Updates

**Check for updates on start** (on by default from 1.8.0; a stored setting "off" stays off) and **Update channel** (**Stable** or **Test**). See [Updates](updates.md).

## Data folder

Shows the current data folder. **Change folder…** switches it; Werkterm restarts afterwards. Open connections are disconnected after a prompt, running tunnels are stopped. Details and behavior when the folder is unreachable: [README.md, Data folder](../../../README.md#data-folder).

Warning: the files in the data folder are not encrypted. They contain host names and user names, but no passwords.

1. Choose **Change folder…** and select the target folder. Werkterm reports whether data already exists there.
2. Optionally **Copy existing data there** (nothing is overwritten, the source stays unchanged).
3. **Apply**. Werkterm restarts.

Rollback: choose the old folder again in the same dialog. If the folder is unreachable, Werkterm offers **Try again**, **Choose another folder…** and **Use default folder**.

## View

Display options are not in the settings but in the **View** menu: menu bar and toolbar (**Show menu bar**, **Show toolbar**, **Both**), toolbar size (**Small buttons**, **Standard**, **Standard with labels**), **Compact mode**, sidebar (show/hide, **Left**, **Right**), **Show tab numbers**, **Show close button**, **Monitoring bar**, font size and **Full screen** (F11).

The sidebar has four sections: **Sessions**, **Tools**, **Macros** and **SSH browser**. The **View** menu marks the open one; choose another there or with the icons. **Show sidebar** shows or hides the whole sidebar including the icons.

**Compact mode** hides the menu bar and toolbar. To return, choose **Leave compact mode** on the right of the status bar. F10 brings up the menu temporarily, also from the terminal and editor.

Next: [Updates](updates.md)
