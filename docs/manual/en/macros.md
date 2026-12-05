# Macros

[Manual](README.md) · Deutsch: [Makros](../de/macros.md)

Macros play recorded or hand-written input into a terminal. This page applies to Werkterm 1.8.

Warning: macro text is stored in plain text in `macros.json`. Do not record or enter passwords. For secrets, use the step **Prompt during playback** with **Masked input**.

## Record a macro

1. Open **Macros** in the sidebar, or choose **Macros > Start recording**. In the panel, the button is called **Record**.
2. Optionally enable **Record pauses** so that waiting times between inputs appear as wait steps.
3. Type in the active terminal. The panel shows **Recording (n characters)**; the tab carries the marker **Recording**.
4. **Stop** (or **Macros > Stop recording**) ends the recording. The editor **Edit macro** opens.
5. Enter a **Name**, optionally set a shortcut, and save.

Everything typed during the recording ends up in the macro as plain text. The dialog **Record macro** points this out: do not enter passwords during the recording; create a prompt step afterwards instead.

## Create a macro by hand

1. Choose **Macros > New macro…**.
2. Enter a **Name** (1 to 80 characters).
3. Add steps with **Add text**, **Add wait** or **Add prompt**. **Up** and **Down** change the order.
4. Save.

### Step types

| Step | Content |
| --- | --- |
| **Text** | Typed into the terminal. Escapes: `\n` Enter, `\t` Tab, `\e` ESC, `\x03` Ctrl+C, `\\` backslash, `\xNN` any byte in hex |
| **Wait** | Pause in milliseconds, 0 to 60000 |
| **Prompt during playback** | Asks for a value during playback (**Label**, 1 to 200 characters). With **Masked input**, the input is hidden and the macro does not contain it |

**Convert to prompt** turns a text step into a prompt.

Limits: at most 500 steps and 64 KB of text per macro. When the limit is reached, the recording stops; check the steps before saving.

## Assign a shortcut

In the field **Shortcut**, press the combination; Backspace clears it. Alt combinations and function keys are allowed. Werkterm rejects shortcuts that collide with app shortcuts or are already assigned.

## Play a macro

- In the **Macros** menu, choose the entry with the macro name (a shortcut is shown next to it), or press the shortcut.
- In the **Macros** panel: right-click, **Play**.
- The macro runs in the active terminal. If there is no active terminal, Werkterm reports **No active terminal for the macro**.
- **Cancel macro** in the footer stops the playback.

Playback deliberately bypasses the paste prompt. Check macros with commands before the first run, especially before using them on servers.

## Manage macros

Right-click a macro in the panel: **Play**, **Edit**, **Duplicate**, **Delete**. Deleting asks first and is final. **Macros > Manage macros** opens the panel.

Macros are stored in the data folder in `macros.json` (see [README.md, Data folder](../../../README.md#data-folder)) and move with it to other devices.

## Verification

After playback, the status bar reports **Macro played**. On errors, **Could not play the macro** or **Macro cancelled** appears.

## Troubleshooting

| Message | Cause and remedy |
| --- | --- |
| End the recording or playback first | A recording or playback is already running. |
| Invalid escape sequence | Allowed are `\n`, `\t`, `\e`, `\xNN`, `\\`. |
| Shortcut already in use | Choose another shortcut. |
| Terminal no longer available | The target terminal was closed. |

Next: [Compare files](compare.md)
