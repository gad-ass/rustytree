# RustyTree

**See what fills your drive: every folder in a tree, and beside it a map where the biggest files are the biggest tiles.**

![A scan, a tile that leads to its file in the tree, and a folder that grows to the whole map and back](docs/pictures/main.gif)

*Recorded from the screen in RustyTree 2612.29.9. The files are a demo, with pretended sizes.*

It runs on its own, or as an add-on of the file manager [rustyfiles](https://github.com/gelenmedya/rustyfiles), in the same look. Free, open source, in 49 languages.

## Why

I kept a separate program just to find out what had filled my drive. I wanted that in the look of the file manager I use, with the tree and the map side by side, and with a delete that says no when the Recycle Bin would not keep the file. rustyfiles has a Disk usage page of its own; if that is enough for you, you do not need this.

## What you can do with it

### See what fills the drive

Pick a drive or a folder and the map fills while it is being read. Click a tile and the tree opens at that file; double-click a folder to look at it alone. The colours show how deep a file lies, what type it is, or how big it is.

![The same map coloured by file type: videos red, pictures purple](docs/pictures/map-by-type.png)

### Look at a file before you decide

Point at something and press Space. Keep Space held and move on, and the preview follows. This part needs rustyfiles 1.3.3 or later. If you do not have it, RustyTree offers to download the official portable one for the preview (about 45 MB, and about 109 MB on the disk).

![Space held over a list of pictures and a film: the preview changes with the pointer](docs/pictures/preview.gif)

*Recorded from the screen. The pictures are invented.*

### Show only what you are looking for

Type `kind:video`, `size:>1gb`, `*.zip` or a part of a name. The map, the tree and the numbers then count only what matches.

![The filter set to videos: 192 GB of 450 GB](docs/pictures/filter.png)

### Clean up old versions and duplicates

RustyTree finds files that were saved again and again (`cut_v1`, `cut_v2`, `cut_v3`) and files with the same content. You choose what goes; at least one version, or one copy, always stays. It cannot know whether a project still uses an older file: that is for you to say.

![Older versions are marked and moved, and the tree and the map follow](docs/pictures/clean-up.gif)

*Recorded from the screen, with a trial build that only pretends to move the files: nothing went to the Recycle Bin here. The sizes are pretended too.*

### Numbered pictures count as one

240 pictures of a time-lapse are one row and one tile, not 240. If some are missing, it says so: "238 of 240".

![Numbered pictures as one row and one tile, drawn as a stack](docs/pictures/numbered.png)

### Delete carefully

Files only go to the Recycle Bin, and only after a question. If the bin has no room, or the file is on a network drive or a memory stick, RustyTree refuses and says why. It never offers Windows' own folders.

To clean up in one go, drag things from the tree, the map or a list to the strip at the bottom. They are collected there, stay where they are, and can be taken out again; then one question moves them all.

The bin itself is at the bottom of the window: what it holds, a way to open it, and one to empty it, after a question of its own. What was emptied cannot be brought back.

![The question before older versions go to the Recycle Bin, with the list of them](docs/pictures/question.png)

There is more, and how each thing works: [RustyTree in detail](docs/details.md).

## Install

**In rustyfiles:** Settings → Add-ons → RustyTree → Install. Updates show up in the same list.

**On its own:**

1. Download `rustytree-<version>-x64.zip` from the [newest release](https://github.com/gad-ass/rustytree/releases/latest) (`arm64` for a PC with an ARM processor).
2. Unpack it into a folder of your choice.
3. Run `rustytree.exe`. Windows may warn the first time, because the program is not signed.

**What it changes on your computer:** it keeps its settings in `%APPDATA%\rustytree`, adds "Scan with RustyTree" to the right-click menu only if you switch that on, and uses the network only if you say yes to downloading the preview. [More about that](docs/what-it-changes.md).

### Show disk usage in a rustyfiles tab

This comes with the next version of RustyTree. In a version of rustyfiles that supports add-on tabs, open the installed RustyTree add-on and choose **Settings → rustyfiles → Show disk usage in a RustyTree tab**. You can open Settings before picking a drive. Then click the disk usage button next to a drive on Home. Switch tabs and come back to the same scan.

![Settings on the welcome screen with Show disk usage in a RustyTree tab turned on](docs/pictures/disk-usage-tab.png)

Turn the switch off to use the built-in view for new scans. After an update of RustyTree, rustyfiles shows its built-in view until you have opened the new RustyTree once; the switch stays on.

## Not checked yet

RustyTree is young. These were never tried for real:

- Windows 10, and Windows on ARM.
- Deleting on a real network drive or memory stick (it should refuse).
- The fast scan of a whole real drive, the one that asks for administrator rights.
- Moving older versions or a whole set of numbered pictures to the real Recycle Bin. That was only tried with a pretended move; a single file was really moved.
- Emptying the real Recycle Bin. That was only tried with a pretended bin.
- The translations: 165 of the 275 texts were translated by machine, and no speaker has read them.

[The full list](docs/not-checked.md). If something looks wrong, please [open an issue](https://github.com/gad-ass/rustytree/issues) and say which Windows you have.

## More

- [How it compares](docs/comparison.md) with other programs
- [What changed](CHANGELOG.md) in each version
- [Correct a translation](docs/translations.md)
- [Build it yourself](docs/building.md)

## Licence

MIT, see [LICENSE](LICENSE). Parts come from rustyfiles: see [NOTICE.md](NOTICE.md). The libraries in the program and their licences are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
