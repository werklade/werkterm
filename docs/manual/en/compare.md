# Compare files

[Manual](README.md) · Deutsch: [Dateien vergleichen](../de/compare.md)

The comparison shows differences between two files or two folders, local or on servers. It changes nothing in the files. This page applies to Werkterm 1.8.

![File comparison](../../appstream/werkterm-compare-1.png)

## Prerequisites

- For remote sources: an active SSH session. Folder comparison on servers needs SFTP (**Folder comparison requires SFTP**).
- Both sides must be of the same type: two files or two folders.

## Start a comparison

With the dialog:

1. Choose **Tools > Compare files…**.
2. For **1. file or folder** and **2. file or folder**, choose **File…** or **Folder…** each. Sources can be local or remote.
3. Click **Compare**.

With the SSH browser:

1. Right-click the first file, **Mark for comparison**.
2. Right-click the second file, **Compare with <name>**.

## Compare files

The view **File comparison** shows both sides next to each other, read-only. The heading names the number of differences or **Files are identical**.

| Button | Effect |
| --- | --- |
| **Previous change**, **Next change** | Jump to the difference |
| **Ignore whitespace** | Ignores whitespace; not available for files over 1 MB |
| **Collapse unchanged** | Hides identical areas |
| **Swap sides** | Swaps left and right |
| **Reload** | Reads both sides again |
| **Open in editor** | Opens the file in the [editor](editor.md) |

Limits: files up to 5 MB, UTF-8 only, no binary files. If encoding or line endings differ, Werkterm points this out; the comparison then uses LF text.

## Compare folders

The view **Folder comparison** lists the entries of both folders with **Name**, **Folder (relative)**, **Result**, **Date left**, **Size left**, **Date right** and **Size right**.

Results: **same**, **different**, **left only**, **right only**, **type differs**.

| Option | Effect |
| --- | --- |
| **Include subfolders** | Compares recursively |
| **Compare contents** | Checks the content, not only size and time |
| **Differences only** | Hides identical entries |
| **Search name…** | Filters the list |

An entry that is a file on both sides opens in the file comparison (double-click).

Limits: symbolic links are not followed. The comparison goes at most 64 levels deep; from 50,000 entries, Werkterm shows **truncated** and marks missing entries as unconfirmed. If the content to compare exceeds 2 GB in total, Werkterm compares only size and time (**2 GB limit exceeded**).

## Verification

Two identical files show **Files are identical**. Changed content appears highlighted in color; the counter names the number of differences.

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| Select two files or two folders | Mixed types are not possible. |
| The file exceeds the 5 MB limit | Larger files cannot be compared. |
| The session has ended. Select the file again. | Reconnect the SSH session. |
| Only regular files and folders can be compared | Symbolic links are not followed. |

Next: [Small tools](small-tools.md)
