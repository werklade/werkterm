# Editor

[Manual](README.md) · Deutsch: [Editor](../de/editor.md)

The editor opens local and remote text files with syntax colors, find and replace, color code highlighting and control over line endings. This page applies to Werkterm 1.8.

![Editor with syntax colors](../../appstream/werkterm-editor-1.png)

## Open a file

- Remote: in the [SSH browser](ssh-browser.md), double-click the file or choose **Open in editor**. Werkterm loads it over SFTP into the app cache.
- Local: **Tools > Open local file…**.

The editor rejects binary files, files over 10 MiB and files that are not encoded as UTF-8.

## Save a file

1. Press **Ctrl+S** or choose **Save** in the toolbar.
2. For remote files, **Overwrite file on the server?** appears. Confirm with **Save to server**. The checkbox **Don't ask again for this file** suppresses the prompt for this file.
3. Werkterm uploads over the same SFTP channel and keeps the file permissions.

The prompt can be turned off globally: **Settings > Editor > Ask before saving to the server**.

Note: saving overwrites the file on the server immediately. Services that use it may need a restart or a configuration reload. If the file was opened in sudo mode, Werkterm writes it as root.

### Handle a change on the server

If the file has changed on the server since it was opened, **File was changed on the server** appears with **Overwrite** or **Reload**. **Reload** discards local changes after a confirmation.

Detection uses file size and modification time to the second. Changes of the same size within one second can go unnoticed.

If saving fails, the content stays in the editor; save again.

## Toolbar and status bar

| Element | Function |
| --- | --- |
| **Save** | Ctrl+S |
| **Undo**, **Redo** | Ctrl+Z, Ctrl+Shift+Z |
| **Find / replace** | Ctrl+F, Ctrl+H |
| **Toggle line wrapping** | Wrap long lines |
| CRLF, LF, CR | Line endings, see below |

The status bar shows line and column, the number of selected characters, **Mixed** for mixed line endings, **Read-only** and the detected language.

The search offers the options **match case**, **by word** and **regexp**; **Go to line** jumps to a line number. Syntax colors and code folding are available for the detected languages.

## Choose line endings

Three buttons set the line ending: Windows logo = CRLF, Tux = LF, Apple logo = CR. The active one is highlighted. Werkterm detects the line ending from the raw bytes when loading and assembles the file with the chosen line ending when saving.

If the file contains mixed line endings, the editor shows **Mixed line endings (LF n, CRLF n, CR n)**. Then:

- Choose the desired line ending with the three buttons, or
- Click **Unify**; this adopts the most frequent line ending of the file.

Before that, the file cannot be saved. The encoding (UTF-8 with or without BOM) is kept.

## Recognize color codes

Color codes such as `#1769ff`, `#fff`, `#rrggbbaa` or `rgb(…)` and `rgba(…)` appear with their own color as background. Werkterm chooses the text color by perceived brightness (ITU-R BT.601): black on light colors, white on dark colors. Werkterm first blends transparent colors onto the editor background.

![Color codes in the editor](../../screenshots/editor-colors.png)

## Settings

Under **Settings > Editor**: font size, **Wrap lines by default**, **Tab width** (2, 4 or 8) and the prompt before saving. See [Settings](settings.md).

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| The file is not encoded as UTF-8. | Only UTF-8 is supported. Convert the file first. |
| Binary files cannot be opened in the editor. | Use another tool for them. |
| The file is too large for the editor. | The limit is 10 MiB. |
| The SSH session has ended. | The content stays in the editor. Reconnect the session and save again. |
| sudo mode is no longer active. | Enable it again in the SSH browser; the content is kept. |
| Saving failed – the file may be incomplete. | The content stays in the editor; save again. If named, a backup is at the given path. |

Next: [Certificates](certificates.md)
