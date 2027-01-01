# RustyTree

RustyTree shows what takes up the space on a Windows drive or in a folder: the folder tree on one side, a map on the other. A bigger file is a bigger tile.

![A folder is chosen on the first screen and its map appears, a large folder is opened and left again, and the colours change from size to age and to folders where nothing changed for half a year](docs/pictures/main.gif)

*The pictures show demo files and drives; their names and sizes are made up. The Recycle Bin in them is a pretended one: no file went to the real bin.*

It is free and open source, and runs on its own or as an add-on of the file manager [rustyfiles](https://github.com/gelenmedya/rustyfiles).

## Download and first start

1. Download `rustytree-<version>-x64.zip` from the [newest release](https://github.com/gad-ass/rustytree/releases/latest) (`arm64` for a PC with an ARM processor).
2. Unpack it and run `rustytree.exe`. The program is not signed, so Windows may warn you.
3. Say whether you want "Scan with RustyTree" in the right-click menu of folders and drives, then pick what to scan.

In rustyfiles: Settings → Add-ons → RustyTree → Install.

## What it does

**All drives at the start.** The first screen shows your drives by size. Click one to scan it.

**Map and tree.** Click a tile and the tree opens at that file. Double-click a folder to see it alone.

**Colours.** At the start the map is coloured by size. You can also colour it by file type, share of the folder, depth or age: new files are blue, old ones red. "Sleeping folders" shows where no file changed for half a year.

![The map coloured by file type: videos red, pictures purple, archives orange, documents green, code light blue, programs blue](docs/pictures/map.png)

**Filter.** Type `kind:video`, `size:>1gb`, `*.zip` or part of a name, and only what matches is shown and counted.

**Preview.** Point at a file and press Space. Hold Space and move the pointer to look through several. The preview stays while you move to it, so you can reach the timeline of a film.

![Space is held and the pointer moves over pictures and a film on the map: the preview follows it, then stays while the pointer goes to the timeline and drags along it](docs/pictures/preview.gif)

**Clean up.** It lists older versions (`cut_v1`, `cut_v2`, `cut_v3`) and files with the same content. The map shows older versions that could go in orange. Of the copies, the one that stays is blue and the spare ones are red.

You can search the list and mark only what was found. "Never mark in ..." in the right-click menu keeps the mark buttons away from a folder. Nothing is marked until you mark it. RustyTree cannot know whether a project still uses an older file, so check before you delete.

![Older versions are orange on the map, then spare copies red. "beach" is typed in the search, what was found is marked and moved to a pretended Recycle Bin. Another folder is scanned meanwhile, and "Show" leads back to the list](docs/pictures/clean-up.gif)

**Keyboard.** Tab goes from one part of the window to the next, and the arrows move over the tiles, the lists and the buttons. The last line shows [which keys work there](docs/details.md#with-the-keyboard).

Everything else, with the search rules and the settings: [RustyTree in detail](docs/details.md).

## What changed since the last scan

RustyTree remembers the last five scans of each folder. After the next one, the tab "Changes" lists what is new, larger, smaller or gone, and the map shows where. Only names, sizes and dates are kept, on your computer; you can turn it off or delete them in the settings.

![The tab Changes: 56 GB more than three days before, and the files that made it](docs/pictures/changes.png)

## With and without rustyfiles

On its own RustyTree is light or dark, as Windows is set, and asks at its first start whether it should look for newer versions. As an add-on it takes the theme, font and language of rustyfiles, and updates come through the add-on list.

When there is a newer version, RustyTree on its own says so in the line at the bottom. "Update" downloads it, checks it and starts it in the place of the old one. [How that works](docs/details.md#updates-and-the-files-of-a-release).

The preview is a part of rustyfiles 1.3.3 or later. If RustyTree finds none, it offers to download the official portable one (about 45 MB, 109 MB on the disk) and uses it for the preview only.

rustyfiles also has a Disk usage page of its own. If that is enough for you, you do not need RustyTree. In a rustyfiles whose tabs can show add-ons, RustyTree can take its place: turn on "Show disk usage in a RustyTree tab" in its settings. [How that works](docs/details.md#in-a-tab-of-rustyfiles).

## Deleting and the network

- Files and folders go to the Recycle Bin, after a question. You can also empty the bin from RustyTree, after another question; that cannot be undone.
- "Put back" brings back what RustyTree moved to the bin, right after the move or another day. It never replaces a file: where something with the same name is now, it asks.
- While files move, a line at the top shows how far it is. You can scan another folder and add more to the queue; "Show" leads back to the list.
- Up to 50 files go in one step, and each is still checked right before its turn. In a trial with an ordinary folder in the place of the bin, 400 small files took 2.5 seconds.
- If a file is also in OneDrive, Dropbox, Google Drive or another cloud that RustyTree knows, the question says that it is deleted there too. You can add other cloud folders in the settings.
- RustyTree refuses, and says why, when the bin has no room, on network drives and memory sticks, and for Windows' own folders.
- In "Clean up" at least one version, or one copy, always stays.
- It uses the network only after you say yes: to download the preview, and once a day to ask GitHub for the number of the newest version. A newer RustyTree is downloaded only when you press "Update". Nothing about you or your files is sent.

Where it keeps its settings and how to remove everything: [What it changes on your computer](docs/what-it-changes.md).

## Not checked yet

- Windows 10, and Windows on ARM.
- Deleting on a real network drive or memory stick.
- The fast scan of a whole drive, which asks for administrator rights. The usual scan does not need them.
- Moving a long list to the real Recycle Bin. We started with 50 small files and stopped after 10; all 10 came back unchanged. The author has also moved older versions there.
- "Put back" of a long list, of large files, or on other drives, with the real Recycle Bin. Five small things (four files, and a folder with one file) went to it on one drive and all came back; one whose name was taken meanwhile came back as "taken (2).txt". That trial used the same code, but without a click in the window. Up to 20,000 files were tried with an ordinary folder in the place of the bin.
- "Update" with a real release on GitHub. It was tried with a made-up one on this computer.
- Moving a whole numbered sequence to the real bin, and emptying it. Both were only tried with a pretended bin.
- The translations. RustyTree has 49 languages, but more than half of the texts were translated by machine and no speaker has read them.

[The full list](docs/not-checked.md). If something looks wrong, please [open an issue](https://github.com/gad-ass/rustytree/issues) and say which Windows you have.

## More

- [Build it yourself](docs/building.md): `cargo build --release -p rustytree`
- [What changed](CHANGELOG.md) in each version
- [How it compares](docs/comparison.md) with other programs
- [Correct a translation](docs/translations.md)

## Licence

MIT, see [LICENSE](LICENSE). Parts come from rustyfiles: see [NOTICE.md](NOTICE.md). The libraries in the program and their licences are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
