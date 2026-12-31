# What it changes on your computer

[Back to the README](../README.md)


- Its settings, in `%APPDATA%\rustytree\settings.json`. They stay when you remove the add-on; delete the folder if you do not want them.
- When you turn on **Show disk usage in a RustyTree tab**, RustyTree writes its add-on ID and version to `disk-usage-v1.json` in the rustyfiles add-ons folder. Turning the switch off removes the file if it still selects that version. After an update rustyfiles ignores the old selection until the new RustyTree is started once: it then writes its own version there, only if RustyTree was selected before. If you remove the add-on, rustyfiles ignores the selection.
- "Scan with RustyTree" in the menu of folders and drives, only if you turn it on. Removing the add-on removes it; `rustytree.exe --uninstall` does the same. In an installed rustyfiles from 1.3.5-beta.2 on, the entry leads to the installed version by itself. In a portable or older one it works again after an update once you have opened RustyTree. An entry that still names another RustyTree on the computer is set to the add-on the next time the add-on starts; one started by itself, from any folder, leaves it alone.
- The preview, only if you say yes: when no rustyfiles 1.3.3 or later is on the computer, the first Space asks whether RustyTree may download the official portable rustyfiles (about 48 MB) from its releases on GitHub. It goes to `%LOCALAPPDATA%\RustyTree\preview`, keeps its own settings there (if an older rustyfiles was used here, they start as a copy of its settings), and is used for the preview only. Nothing is installed, and the rustyfiles you use yourself is not touched by it. To remove it, close RustyTree and delete that folder; the settings of RustyTree show where it is.
- Nothing else. Apart from that download RustyTree does not use the network. Like any server you download from, GitHub sees your address and the name "RustyTree"; nothing about you or your files is sent.

The fast scan opens a window with administrator rights. That window only shows things: it cannot delete, open or save.
