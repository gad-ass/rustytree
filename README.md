# RustyTree

RustyTree shows what takes up the space on a Windows drive or in a folder: the folder tree on one side, a map on the other. A bigger file is a bigger tile.

![The folder tree, and beside it the map coloured by file type: videos red, pictures purple, archives orange, documents green, code light blue, programs blue](docs/pictures/map.png)

*The pictures show demo files and drives; their names and sizes are made up.*

It is free and open source, and runs on its own or as an add-on of the file manager [rustyfiles](https://github.com/gelenmedya/rustyfiles).

## Download and first start

1. Download `rustytree-<version>-x64.zip` from the [newest release](https://github.com/gad-ass/rustytree/releases/latest) (`arm64` for a PC with an ARM processor).
2. Unpack it and run `rustytree.exe`. The program is not signed, so Windows may warn you.
3. Say whether you want "Scan with RustyTree" in the right-click menu of folders and drives, then pick what to scan.

In rustyfiles: Settings → Add-ons → RustyTree → Install.

## What it does

**All drives at the start.** The first screen shows your drives by size, with what is used and free. Click one to scan it.

![The first screen: five drives as tiles, with used and free space](docs/pictures/start.png)

**Map and tree.** The map fills while the scan runs. Click a tile and the tree opens at that file. Double-click a folder to see it alone. A numbered sequence of pictures is one row and one tile.

**Filter.** Type `kind:video`, `size:>1gb`, `*.zip` or part of a name, and only what matches is shown and counted.

**Preview.** Point at a file and press Space. Hold Space and move the pointer to look through several.

![Space held over a list of pictures and a film: the preview changes with the pointer](docs/pictures/preview.gif)

**Clean up.** It lists older versions (`cut_v1`, `cut_v2`, `cut_v3`) and files with the same content. Nothing is marked until you mark it. RustyTree cannot know whether a project still uses an older file, so check before you delete.

![Older versions with the space they take, and where they are on the map](docs/pictures/older-versions.png)

Everything else, with the search rules and the settings: [RustyTree in detail](docs/details.md).

## What changed since the last scan

RustyTree remembers the last five scans of each folder. After the next one, the tab "Changes" lists what is new, larger, smaller or gone, and the map shows where. Only names, sizes and dates are kept, on your computer; you can turn it off or delete them in the settings.

![The tab Changes: 56 GB more than three days before, and the files that made it](docs/pictures/changes.png)

## With and without rustyfiles

On its own RustyTree is light or dark, as Windows is set, and does not look for updates. As an add-on it takes the theme, font and language of rustyfiles, and updates come through the add-on list.

The preview is a part of rustyfiles 1.3.3 or later. If RustyTree finds none, it offers to download the official portable one (about 45 MB, 109 MB on the disk) and uses it for the preview only.

rustyfiles also has a Disk usage page of its own. If that is enough for you, you do not need RustyTree. In a rustyfiles whose tabs can show add-ons, RustyTree can take its place: turn on "Show disk usage in a RustyTree tab" in the settings of RustyTree. [How that works](docs/details.md#in-a-tab-of-rustyfiles).

## Deleting and the network

- Files and folders go to the Recycle Bin, after a question. You can also empty the bin from RustyTree, after another question; that cannot be undone.
- RustyTree refuses, and says why, when the bin has no room, on network drives and memory sticks, and for Windows' own folders.
- In "Clean up" at least one version, or one copy, always stays.
- It uses the network only to download the preview, after you say yes.

Where it keeps its settings and how to remove everything: [What it changes on your computer](docs/what-it-changes.md).

## Not checked yet

- Windows 10, and Windows on ARM.
- Deleting on a real network drive or memory stick.
- The fast scan of a whole drive, which asks for administrator rights. The usual scan does not need them.
- Moving older versions or a whole numbered sequence to the real Recycle Bin, and emptying it. This was only tried with a pretended bin; a single file was really moved.
- The translations. RustyTree has 49 languages, but more than half of the texts were translated by machine and no speaker has read them.

[The full list](docs/not-checked.md). If something looks wrong, please [open an issue](https://github.com/gad-ass/rustytree/issues) and say which Windows you have.

## More

- [Build it yourself](docs/building.md): `cargo build --release -p rustytree`
- [What changed](CHANGELOG.md) in each version
- [How it compares](docs/comparison.md) with other programs
- [Correct a translation](docs/translations.md)

## Licence

MIT, see [LICENSE](LICENSE). Parts come from rustyfiles: see [NOTICE.md](NOTICE.md). The libraries in the program and their licences are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
