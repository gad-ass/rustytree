# RustyTree in detail

[Back to the README](../README.md)

RustyTree is a window of its own, with the whole folder tree, a map deeper than the one in Disk usage of rustyfiles, and more ways to colour it.

- [Everything it does](#everything-it-does)
- [The finer points](#the-finer-points)
- [Settings](#settings)
- [Updates and the files of a release](#updates-and-the-files-of-a-release)

## Everything it does

- **Tree and map together.** The bigger the file, the bigger the tile. Click a tile and the tree opens at that file. Double-click to look at one folder alone.
- **All drives at the start.** The first screen lists every drive and shows them by size, with what is used and what is free; one with less than a tenth free is marked. A click starts the scan, and so do Tab, the arrows and Enter.
- **You watch it while it scans**, and can stop at any time. No administrator rights needed.
- **Filter.** Type `ext:zip`, `kind:video`, `size:>1gb`, `date:<2024`, `*.rar *.zip` or a part of a name, or pick from a list of ready ones. The map, the tree and the lists then show and count only what matches. Two file types mean "or"; different conditions mean "and". A folder that holds more than the filter shows is not deleted.
- **Look before you delete.** Space shows what is under the pointer, without a click, in the preview of rustyfiles: pictures, films, PDFs, texts, what is inside an archive. Hold it and move, and the preview follows. The arrows go on to the next one in the list, Space or Esc closes it, and Delete there asks the same question as in RustyTree. It needs rustyfiles 1.3.3 or later: the one that started RustyTree, an installed one, or one that is running.
- **Numbered files as one.** Pictures such as `storm_0001.jpg` to `storm_0240.jpg` are one row and one tile, drawn as a stack. The row opens to the single files, and numbers that are missing are said ("238 of 240"). The photos of a camera stay single. A switch in the settings turns it off.
- **Colours** by depth, by file type, by size (green to red) or by how much of its folder a file takes. Small files can be drawn one by one or as one tile.
- **Lists** of the largest files and of the file types. A click on a type shows only its files.
- **Copies.** Finds files with the same content, by the whole content and not by name. The map beside the list shows where they are: the duplicates keep their full colour and the rest is dimmed. Nothing is marked for you, and one copy of each file always stays. The frames of an image sequence are never copies of each other: only a whole sequence can be one.
- **Older versions.** Lists what was saved again under a higher number (`film_v1`, `film_v2`, `film_v3`: files, whole folders and numbered pictures), the newest first. You choose whether the newest one, two or three stay. Where something does not fit together, for example a newest version that looks unfinished, the group stands under "Check first", sorted by the reason, and nothing there is marked by itself. A version that is a folder can be unfolded to its largest files. RustyTree does not know whether an older file is still used by some project: that is for you to say.
- **It notices changes.** A small scan is made anew by itself; for a larger one a line says that it is old and what changed first. "Scan again" keeps what you marked, as far as the files are still the same.
- **What changed since the last scan.** RustyTree remembers its last scans of a folder. After the next one the tab "Changes" lists what is new, larger, smaller or gone, the largest change first, the map colours the same (red for more, green for less), and the tree has a column with it. The line at the bottom says how much came since the last scan. An older scan can be chosen instead.
- **Careful deleting.** Only to the Recycle Bin, and only after asking. It first checks that the bin has room for the item. On network drives, memory sticks and anything else it cannot be sure about, it refuses and tells you why. Windows' own folders are never offered. While files go, the tree, the map and the lists follow, and Stop leaves the rest where it is.
- **Your look.** It follows rustyfiles' theme, accent colour, font, text size and glass.
- **49 languages**, the ones of rustyfiles, also from right to left. 110 of the 275 texts are rustyfiles' own; the other 165 were translated by machine and not checked by speakers. Corrections are welcome.

## The finer points

- The scan shows itself while it runs and can be stopped at any time. It needs no administrator rights.
- A drive with NTFS can be read faster, from its file table: that takes administrator rights, and Windows asks for them only when you
  choose it (the shield beside the drive).
- Tiles are coloured by depth (at the start), by file type, by size (green to red) or by how much of its folder a file takes; files of 1% of the
  scan or more have a frame, which can be switched off.
- The window with administrator rights only shows things: it deletes, opens and saves nothing. Where every program has those rights (User
  Account Control turned off, or Windows' built-in Administrator account) this is so in every window.
- A file or folder can be moved to the Recycle Bin, after a question. Before it, and again before the move, RustyTree looks whether the bin
  of that drive is on and has room, and whether the item is still the one that was scanned. It refuses, and says why, on network drives and
  memory sticks, on drives that are not NTFS, for what the bin has no room for (Windows can have a
  smaller limit for Downloads or Documents; then that one counts), for what is only in the cloud, and when the item or anything
  in it has a path too long for the bin or a name Windows could take for another. Afterwards it looks whether the bin has that very item; when
  that cannot be seen it says so.
- Things can be collected first: dragged from the tree, the map or a list to the strip at the bottom, or with "Collect for the Recycle Bin" in
  their menu. Nothing moves until one question about all of them is answered. What lies in a folder that is collected already does not count
  twice. "Scan again" keeps what was collected as far as it is still the same; a scan of another folder, or closing the window, forgets it.
- "Recycle Bin" at the bottom shows what the bin holds, of the scanned drive and of all drives, and opens or empties it. Before it is
  emptied RustyTree asks, with the drive, the number of items and their size, and it cannot be undone. When something else is in the bin by
  then, it asks again. While things are on their way to the bin it cannot be emptied, and the window with administrator rights never empties it.
- Numbered files shown as one go to the bin together, after one question with their number. Every one of them is looked at before the
  question, with the room for all of them, and once more before its own move; if one cannot go, none does, and it is said which and why.
  With a filter only those shown go. A single file of the set can be moved alone.
- What the filter takes: parts of a name (`*` and `?` too), `ext:`, `kind:`, `size:`, `date:`, and `-` in front for "not". `*.rar *.zip` (also
  with `;` or `,` between them) means the same as `ext:rar,zip`, and `report *.pdf` finds the PDFs with "report" in the name. rustyfiles' own search takes such a
  text as one pattern of the whole name.
- The preview (Space, or the menu of an entry) is DirectLook of rustyfiles 1.3.3 or later (the one that started RustyTree, else the portable
  one around it, else the installed one, else one of yours that is running from any other folder, with the same rights as RustyTree), started for
  RustyTree alone and ended with it. It works in the tree, on the map and in the lists of the largest files, of the copies and of the older versions; the arrows
  follow the list it was opened from. Of numbered files it shows the first, of a version that is a folder its first frame, its largest film
  or its largest picture, of any other folder its size and what it holds. Delete in it only
  leads to the question of RustyTree, and the preview closes when a question opens. What is only in the cloud is not shown, because that would download it.
  In the window with administrator rights there is no preview. The preview lies over the window of RustyTree, also after a click in that.
  Space or Esc in either of the two closes it, and so does letting go of a Space that was held for 0.4 seconds, unless that is switched off in
  the DirectLook settings of that rustyfiles.
- The list in a question, in a message and in what was collected can be looked at too: Space shows the row under the pointer, and a right click
  offers the preview, the folder, the path, the place in the tree (which closes the question; nothing moves) and "Remove from the list". That
  one stays where it is and loses its mark, and the question counts anew; what is checked before the others move does not change. Space over a
  question never presses a button. Esc closes the menu first, then the preview, then the question.
- Pointing at a row of the tree, a tile or a line of a list lights the same thing in the other two. What is not to be seen there is shown by the
  nearest folder around it; nothing is opened or scrolled for it.
- A scan is compared with the last one of the same folder that was remembered, or with an earlier one chosen by its date. RustyTree compares by name and place:
  a folder that was renamed or moved is gone in one place and new in the other, and it does not guess. A folder that only one of the two scans could read is left
  out of the sums, and the list says how many those are. A new folder is one line, with all that is in it. The small scans that RustyTree makes by itself when
  something changes are not remembered; "Scan again" is. Neither are a scan that was stopped and one from the window with administrator rights. A saved scan
  that is damaged is refused with a message, and the others stay. An earlier scan can only be looked at: what is gone has no menu.
- With the wheel held, moving the mouse scrolls the tree and the lists, as rustyfiles can do it too.
- Windows, Program Files, ProgramData, the profile folders themselves and other people's files are never offered.
- Files with the same content can be searched for (the tab "Clean up", then "Duplicates"): first their sizes are compared, then the start and the end of
  those of one size, then all of what is still alike. Two names of one file are no copies, and what lies only in the cloud is not
  downloaded; what lies in a Recycle Bin is no copy either. Nothing is marked for you, and one copy of each file always stays. The buttons
  "Mark all but the newest" and "Mark all but the oldest" always leave one of your own, also when Windows or a program has one more.
- The smallest size can be changed after the search. A larger one only hides the smaller files; for a smaller one the files not read yet are read, and
  what was read in this scan is taken as it was, as long as the file has the same size and the same time. "Search again" reads everything anew.
- What is part of a program (libraries such as `.dll`, `.exe` and `.pyd`, and all in folders such as `AppData`, `node_modules`, `site-packages`,
  `steamapps` or one whose name starts with a dot) is searched apart, because every program needs its own copy. At first these files are only
  counted by their sizes, in one line under the list, and not read; a click reads and lists them. No button marks them, and they can only be marked
  by hand while they are listed. So a picture of yours that a program keeps too is not called a duplicate.
- The frames of a numbered sequence (`shot.0001.exr` and on, three images or more) belong together: no button marks one of them, and none can be
  marked by hand in the list of the duplicates. A whole sequence is listed as one copy when another one has the same numbers and, frame by frame,
  the same content, and it goes whole. Of a picture that is a frame and lies somewhere else on its own too, only the one on its own can go.
  The same goes for the numbered files of simulations and scenes (`fire.0001.vdb`; `.bgeo`, `.bgeo.sc`, `.bgeo.gz`, `.geo`, `.sim`, `.abc`, `.ass`, `.rs`,
  `.vrscene`, `.usd`, `.usda`, `.usdc`, `.obj`, `.ply`, `.bin.gz`), though the map and the lists show each of them singly. Numbered files of other
  formats are not seen as a sequence.
- Beside the duplicates and the older versions what is marked has a white frame and its full colour, and the rest is a little dimmed. While the search runs it shows the files that are still being compared. A click on a tile
  opens its group in the list, and the tree has a column with what the duplicates in each folder take. In a narrow window the map is above the list.
- Older versions are found by their names (the tab "Clean up", then "Older versions"): the same name with `v`, `ver`, `version` or `rev` and another number, in the
  same folder. What is inside the folders of versions is compared too. Something has to be checked first when files inside have another
  number, when the names in one version are not those of the others, when the newest one is empty, much smaller or has gaps, when an older one was
  changed later, when all were saved at the same time, when one number is there twice, or when a folder could not be read. Such groups stand folded at the end of the list and are only marked by hand, and
  the question before the move says once more what does not fit. Drawing the pointer over the boxes, or Shift,
  marks many at once but never a newest version; with Shift a click on a line does the same for all from the line clicked before. One version of each always stays, and right before each move it is looked whether one is still there.
  Windows, programs and their code are left out here, and so are folders whose name starts with a dot.
- Right before each move it is looked whether a copy that stays is there and unchanged: by its id on the drive, its size and the time it
  was last written, not by reading it once more. A program that changes a file and sets the old time again would not be noticed.
- Where no such rustyfiles is found, Space asks whether the official portable one may be downloaded, and shows how far it is, with a Stop. RustyTree takes
  only the file of the newest release of gelenmedya/rustyfiles, over HTTPS, and starts it only when its size and its SHA-256 are the ones GitHub
  names for it; without that sum it downloads nothing. It lies in `%LOCALAPPDATA%\RustyTree\preview` with settings of its own. A rustyfiles of yours always
  comes first. RustyTree does not look for a newer one later: delete the folder, and the next Space asks again.
- Links (junctions, symbolic links) are shown, not followed, and never deleted.
- The bin is Windows' own: what Windows does with it later, and what another program changes during the move, is not in RustyTree's hands.
- What changes in the folder meanwhile is noticed. A small scan (under two seconds) is made anew by itself, with the same folder and
  choice on the screen, but never while a question is open; of a larger one a line below says that it is old, and a click scans again.
  Memory sticks are not watched, so that they can be ejected, and some network drives do not report changes: there it is F5.
- It uses the network for one thing only, after a yes: to download the preview where no rustyfiles is.
- The window speaks the 49 languages of rustyfiles: the one rustyfiles is set to, else the one of Windows, or one chosen in the settings.
  Arabic, Hebrew and Persian are laid out from right to left.

## Settings

![The settings](pictures/settings.png)

## Updates and the files of a release

**Updates** come through rustyfiles: a new version shows in the same list, with an Update button. It also works while RustyTree is open; the open window stays the old version until you close it. The version you have is at the bottom of RustyTree's settings, with "What's new" beside it: the list of changes, also in [CHANGELOG.md](../CHANGELOG.md).

RustyTree does not look for new versions by itself. Without rustyfiles, "Releases page" beside the version opens [the list of releases](https://github.com/gad-ass/rustytree/releases) in your browser: download the new zip there and unpack it.

The other files of a release are not needed for this: each `.sha256` file holds the checksum of its zip, to check the download with, and `rustytree-256.png` is the program's picture for the add-on list.

When RustyTree opens for the first time, it asks whether folders and drives should get "Scan with RustyTree" in their right-click menu. Later the same switch is at the bottom of the settings.
