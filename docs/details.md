# RustyTree in detail

[Back to the README](../README.md)

- [The scan](#the-scan)
- [What changed since the last scan](#what-changed-since-the-last-scan)
- [Tree, map and lists](#tree-map-and-lists)
- [Filter](#filter)
- [Numbered files](#numbered-files)
- [Preview](#preview)
- [Duplicates](#duplicates)
- [Older versions](#older-versions)
- [Finding and sparing in "Clean up"](#finding-and-sparing-in-clean-up)
- [Moving things to the Recycle Bin](#moving-things-to-the-recycle-bin)
- [Putting things back](#putting-things-back)
- [Emptying the Recycle Bin](#emptying-the-recycle-bin)
- [In a tab of rustyfiles](#in-a-tab-of-rustyfiles)
- [With the keyboard](#with-the-keyboard)
- [Look and language](#look-and-language)
- [Settings](#settings)
- [Updates and the files of a release](#updates-and-the-files-of-a-release)

## The scan

The first screen lists every drive and shows them by size, with what is used and what is free; one with less than a tenth free is marked. A click
starts the scan, and so do Tab, the arrows and Enter. A drive that is slow to answer does not hold up the others.

The scan shows itself while it runs and can be stopped at any time. It needs no administrator rights. Links (junctions, symbolic links) are
shown, not followed.

A local NTFS drive can also be read from its file table (the shield beside the drive). That takes administrator rights, and Windows asks for
them only when you choose it. The window with administrator rights only shows things: it deletes, opens and saves nothing, and it has no preview.
Where every program has those rights (User Account Control turned off, or Windows' built-in Administrator account) this is so in every window.
"Normal window" opens the same folder in a window that can delete.

RustyTree notices when something in the folder changes. A small scan (under two seconds and fewer than 300,000 entries) is made anew by
itself, with the same folder and choice on the screen. This waits while a question is open, and does not happen once duplicates were searched
for or while older versions are being marked. For a larger scan a line says that it is old and what changed first, and a click scans again.
Memory sticks are not watched, so that they can be ejected, and some network drives do not report changes: press F5 there.

"Scan again" keeps what you marked and what you collected, as far as the files are still the same.

## What changed since the last scan

After a scan RustyTree compares the folder with the last one it remembered. The tab "Changes" lists what is new, larger, smaller or gone, the largest
change first. The map colours the same, red for more and green for less, and the tree has a column with it. The line at the bottom says how much came
since the last scan. An earlier scan can be chosen by its date.

![The tab Changes](pictures/changes.png)

It compares by name and place: a folder that was renamed or moved is gone in one place and new in the other, and RustyTree does not guess. A new folder
is one line, with all that is in it. A folder that only one of the two scans could read is left out of the sums, and the list says how many those are.

The last five scans of each folder are kept, 500 MB at most for all together. Not remembered are a scan that was stopped, one from the window with
administrator rights, and the small ones that RustyTree makes by itself when something changes; "Scan again" is. A saved scan that is damaged is refused
with a message, and the others stay. Where they lie, and how to turn this off: [What it changes on your computer](what-it-changes.md).

## Tree, map and lists

A bigger file is a bigger tile. Click a tile and the tree opens at that file; double-click to look at one folder alone. Pointing at a row, a
tile or a line of a list lights the same thing in the other two. What cannot be seen there is shown by the nearest folder around it; nothing
is opened or scrolled for it.

Tiles are coloured by size (at the start, green to red), by file type, by age, by how much of its folder a file takes or by depth. Files of 1% of
the scan or more have a frame, which can be switched off. Small files can be drawn one by one or as one tile.

What the mouse points at and what is chosen has one frame, exactly on the edges of its tile. A tile too small for a frame is lit instead: lighter in its own colour, or darker on
the light ground.

The age is that of the last change, and it has three views:

- **Age scale**: blue is new, red is older than two years. A folder too small to open has the age that at least half of it has reached. Under the
  map stands how much there is of each age; a click on one leaves only that and what is older in colour, a second click shows all again.
- **Old and large**: the older and larger a file, the redder. What is new or small stays grey.
- **Sleeping folders**: whole folders in which no file changed for half a year, with the date of the last change.

A date before 1990 or still to come says nothing, so such a file is grey.

![The map coloured by file type: videos red, pictures purple, archives orange, documents green, code light blue, programs blue](pictures/map.png)

There are lists of the largest files and of the file types. A click on a type shows only its files, and a second click shows all again.

With the wheel held, moving the mouse scrolls the tree and the lists.

## Filter

Type a condition or pick one from the list of ready ones. The map, the tree and the lists then show and count only what matches.

| Write | For |
|---|---|
| `holiday` | names with this in them, and all in folders of such a name |
| `*.rar *.zip` or `ext:rar,zip` | file types |
| `report *.pdf` | PDFs with "report" in the name |
| `kind:video` | videos, pictures, documents and so on |
| `size:>1gb`, `size:10mb..1gb` | size |
| `date:<2024`, `date:2025` | the last change |
| `-word`, `-ext:zip` | everything but this |

![The filter set to videos: 192 GB of 450 GB](pictures/filter.png)

`*` stands for any characters and `?` for one. Two file types mean "or"; different conditions mean "and". rustyfiles' own search takes
`*.rar *.zip` as one pattern of the whole name, RustyTree as two file types.

A folder that holds more than the filter shows is not deleted.

## Numbered files

Pictures such as `storm_0001.jpg` to `storm_0240.jpg` are one row and one tile, drawn as a stack. It takes three pictures or more. The row opens
to the single files, and missing numbers are said ("238 of 240"). Photos with a camera's own names, such as `IMG_0001.jpg`, stay single. A switch
in the settings turns it off.

![Numbered pictures as one row and one tile, drawn as a stack](pictures/numbered.png)

They go to the Recycle Bin together, after one question with their number. Every one of them is looked at before the question, with the room
for all of them, and once more before its own move. If one cannot go, none does, and RustyTree says which and why. With a filter only those
shown go. A single file of the set can be moved alone.

## Preview

Space shows what is under the pointer, without a click: pictures, films, PDFs, texts, what is inside an archive. It works in the tree, on the map
and in the lists. Hold Space and move, and the preview follows. While the pointer goes towards the preview or is in it, nothing changes, so that you can
reach the timeline of a film; it follows again when the pointer stands still on something else or goes elsewhere. The arrows go on to the next entry of the list it was
opened from. Space or Esc closes it, and so does letting go of a Space that was held for 0.4 seconds, unless that is switched off in the DirectLook settings of that
rustyfiles. Delete in the preview only leads to the question of RustyTree, and the preview closes when a question opens.

From the tree the preview opens over the middle of the map. From the map it opens over the tree and the edge of the map, in the same place for every
tile; near that edge it is narrower, so that it does not cover what is pointed at. From a list it opens over the tree. In a window that is too small for
this it opens in the middle. When you move it or change its size, the next ones open there until RustyTree is closed.

Of numbered files it shows the first. Of a version that is a folder it shows the first frame, the largest film or the largest picture, and of any
other folder its size and what it holds. What is only in the cloud is not shown, because that would download it.

The preview is DirectLook, a part of rustyfiles 1.3.3 or later. RustyTree starts one for itself and ends it when it closes. It takes the first it
finds of these: the rustyfiles that started RustyTree, the portable one around it, the installed one, or one of yours that is running with the
same rights.

If there is none, Space asks whether the official portable one may be downloaded, and shows how far it is, with a Stop. RustyTree takes only the
file of the newest release of gelenmedya/rustyfiles, over HTTPS, and starts it only when its size and its SHA-256 are the ones GitHub names for
it. Without that sum it downloads nothing. The copy lies in `%LOCALAPPDATA%\RustyTree\preview` with settings of its own. RustyTree does not look
for a newer one later: delete the folder, and the next Space asks again.

## Duplicates

"Clean up", then "Duplicates", finds files with the same content, whatever their names. First the sizes are compared, then the start and the end
of files of one size, then all of what is still alike. Two names of one file are no copies. What lies only in the cloud is not downloaded, and
what lies in a Recycle Bin is left out.

Nothing is marked for you, and one copy of each file always stays. The buttons "Mark all but the original", "Mark all but the newest" and "Mark all
but the oldest" leave one of your own, also when Windows or a program has one more. The original is the copy that was created first. One in a folder
called Downloads is taken for it only when there is no other.

On the map beside the list the copy that stays is blue, the spare ones are red and everything else is grey; what is marked has a white frame. "A
colour for each file" gives the eight files that would free the most a colour and a number, on the map and in the list. A click on a
tile opens its group in the list, and the tree has a column with what the duplicates in each folder take. In a narrow window the map is above the
list, and where that leaves no room for five lines the list is there alone.

In a narrow tree the column with the duplicates goes first, so that the names can be read.

The smallest size can be changed after the search. A larger one only hides the smaller files. For a smaller one only the files not read yet are
read. "Search again" reads everything anew.

**Parts of programs** are searched apart, because every program needs its own copy: libraries such as `.dll`, `.exe` and `.pyd`, and all in
folders such as `AppData`, `node_modules`, `site-packages`, `steamapps` or one whose name starts with a dot. At first they are only counted by their
sizes, in one line under the list; a click reads and lists them. No button marks them, only you can, one by one.

**Image sequences** (`shot.0001.exr` and on, three images or more) count as one. No single frame can be marked in the list of the duplicates. A
whole sequence is a copy only when another one has the same numbers and, frame by frame, the same content, and it goes whole. When a frame also
lies somewhere else on its own, only the one on its own can go. The same goes for numbered files of simulations and scenes (`.vdb`, `.bgeo`,
`.bgeo.sc`, `.bgeo.gz`, `.bin.gz`, `.geo`, `.sim`, `.abc`, `.ass`, `.rs`, `.vrscene`, `.usd`, `.usda`, `.usdc`, `.obj`, `.ply`), though the map and the
lists show each of them singly. Numbered files of other formats are not seen as a sequence.

## Older versions

"Clean up", then "Older versions", lists what was saved again under a higher number: files, whole folders and numbered pictures. It goes by the
name: the same name in the same folder, with `v`, `ver`, `version` or `rev` and another number. What is inside the folders of versions is compared
too. The newest comes first, and you choose whether the newest one, two or three stay. One version of each always stays.

The map beside the list shows only what could go, and in the frame of each folder how much that would free. "Age scale" beside it colours all
versions: blue ones stay, and the older one of the others is, the redder. What to check first is violet and never red.

![Seven versions of one file in the list, the older ones with an orange mark; the map shows where they are, and the tree is open at the newest one](pictures/older-versions.png)

RustyTree does not know whether some project still uses an older file. That is for you to say.

A group stands under "Check first", sorted by the reason, when something does not fit together:

- files inside have the number of another version, or the names in one version are not those of the others;
- the newest one is empty, much smaller or has gaps;
- an older one was changed after a newer one;
- all were saved at the same time, or one number is there twice;
- a folder could not be read;
- it is also in a cloud.

Nothing there is marked by a button, only by hand, and the question before the move says once more what does not fit.

A version that is a folder can be unfolded to its five largest files or sequences. Drawing the pointer over the boxes marks many at once, but never
a newest version. Shift and a click do the same for all lines from the one clicked before.

Windows, programs and their code are left out here, and so are folders whose name starts with a dot.

## Finding and sparing in "Clean up"

The field over "Older versions" and "Duplicates" lists only what fits all of the words, each anywhere in a name or in the folders around it. The folders
above the one scanned count only in a word with `\` or `:`. "Mark what was found" and "Unmark what was found" are about these lines alone. The marks and
the map stay as they are: the map still shows everything, and over the button that moves things stands how many of the marked ones are not in the list now.
Esc empties the field.

"Never mark in ..." in the right-click menu of a folder, or of a line in these lists, keeps every button away from that folder and all in it. What is
marked there loses its mark. You can still mark it by hand. Such files have a small shield, and the settings list the folders and let you take them off.

**Folders in a cloud.** What is deleted in a folder that is synced with a cloud is deleted there too, also for the people it is shared with. RustyTree
knows the folders that a cloud program has registered with Windows, those of OneDrive and Dropbox, and those that Google Drive mirrors, by the hidden
folders it keeps in them. Any other can be added in the settings. What lies there has a small cloud. No button marks its copies, its older versions stand
under "Check first", and the question before a move says it. "Leave those out" takes them out of that question.

## Moving things to the Recycle Bin

Nothing moves without a question. Several things can go after one question: drag them from the tree, the map or a list to the strip at the bottom, or
use "Collect for the Recycle Bin" in their menu. They stay where they are until you answer, and can be taken out again. What lies in a folder that is
collected already does not count twice. A scan of another folder forgets the collection, unless something of the first one is still on
its way to the bin; closing the window always does.

What a question, a message or the collection lists can be looked at: Space shows the row under the pointer, and a right click offers the preview, the
folder, the path, the place in the tree (which closes the question; nothing moves) and "Remove from the list". That one stays where it is and loses its
mark, and the question counts anew. Space over a question never presses a button. Esc closes the menu first, then the preview, then the question.

![The question before older versions go to the Recycle Bin, with the list of them](pictures/question.png)

Before the question, and again before the move, RustyTree looks whether the bin of that drive is on and has room, and whether the item is still the
one that was scanned. It refuses, and says why:

- on network drives, on memory sticks and on drives that are not NTFS;
- when the bin has no room for it (Windows can have a smaller limit for Downloads or Documents; then that one counts);
- for what is only in the cloud, and for links;
- when the item or anything in it has a path too long for the bin, or a name Windows could take for another;
- for Windows, Program Files, ProgramData, the profile folders themselves and other people's files.

When a whole Desktop, Documents, Downloads, Pictures, Videos, Music or OneDrive folder would go, the question says so in red.

Right before a duplicate or an older version moves, RustyTree looks whether one that stays is there and unchanged: by its id on the drive, its size and
the time it was last written, not by reading it once more. A program that changes a file and sets the old time again would not be noticed.

While files go, the tree, the map and the lists follow. A line at the top of every view and of the first screen says what goes and how far it is. You can
scan another folder meanwhile: "Show" in that line leads back to the list, and "Back to ..." to where you were. Neither needs a new scan, unless that one had
not been finished.

More lists can be sent off in the meantime. They go one after another, and each is looked at anew before it begins. "Waiting" shows them, and each can be
taken out. Only what is on its way is locked: it has a small clock in the place of its box, and it never counts as the version or the copy that stays. Stop
leaves the rest where it is, and what was not moved is marked again. When a list is through, the line says what was moved; "Why?" gives the reason for each
thing that was not.

Files go together, up to 50 in one step (up to 200 frames of a sequence), because Windows takes most of the time to get ready for one. Every file is still
looked at by itself, once before the step and again right before its turn, and so is the copy or version that stays (for a sequence before each step). The
first one that cannot go ends the step; the others are looked at anew and go on. A folder, and a file that is open in another program, goes alone. In a
trial with an ordinary folder in the place of the bin 400 small files took 2.5 seconds; one at a time, each took about 0.09 seconds. How long the real
bin takes was not measured.

Closing the window while a list is on its way asks whether to finish in the background or to stop. A tab of rustyfiles closes without that
question, and what had not been moved by then stays where it is.

Afterwards RustyTree looks whether the bin has that very item; when that cannot be seen, it says so.

The bin is Windows' own. What Windows does with it later, and what another program changes during the move, is not in RustyTree's hands.

## Putting things back

After a move, the line at the bottom has "Put back": it brings everything of that move back to where it was. "Recycle Bin" at the bottom has the list
of earlier moves with the same button, also after RustyTree was closed.

Before anything is moved, RustyTree looks whether what lies in the bin is still the same thing: its number on the drive, its size and its date. Then:

- when something with the same name is there by now, nothing is replaced. The rest comes back, and one question asks about all of those: leave them in
  the bin ("Skip"), or put them back as "name (2)";
- when the folder is gone, it is made again;
- when the drive is not connected, the button is grey and says so;
- when something did not work, the number says how many came back and how many did not, "Why?" has the reasons, and the rest stays in the list.

What you put back or deleted in Windows itself, or emptied, disappears from the list. Things that came to the bin from elsewhere, or before this
version, are not in it. While things are on their way to the bin or back, the other direction waits. The window with administrator rights puts nothing
back.

## Emptying the Recycle Bin

"Recycle Bin" at the bottom shows what the bin holds, of the scanned drive and of all drives, and opens or empties it. Before it is emptied RustyTree
asks, with the drive, the number of items and their size. It cannot be undone. When something else is in the bin by then, it asks again. While things are
on their way to the bin it cannot be emptied, and the window with administrator rights never empties it.

## In a tab of rustyfiles

In a rustyfiles whose tabs can show add-ons, the disk usage button of a drive on Home can open RustyTree in a tab. Open the installed RustyTree add-on and
turn on Settings → rustyfiles → "Show disk usage in a RustyTree tab". You can switch tabs and come back to the same scan.

![RustyTree as a tab shows it, with the switch in the settings](pictures/disk-usage-tab.png)

Turn the switch off to use the view of rustyfiles for new scans. After an update of RustyTree, rustyfiles shows its own view until you have opened the
new RustyTree once; the switch stays on.

## With the keyboard

Everything but the right-click menus can be done without the mouse. Tab goes from one part of the window to the next, Shift+Tab back. A frame shows
where you are, and the last line names the keys that do something there. Both are seen only while the keyboard is used: a press of a mouse button takes them away.

The one used last, the keyboard or the mouse, says what is lit in the tree, on the map, in the list and in the line at the bottom. After an arrow what the pointer happens to rest on
is not lit, also when a list goes by under it; it is again as soon as the mouse is really moved. With an arrow held down the tree opens down to the file when the key is let go.

| Key | What it does |
|---|---|
| Tab, Shift+Tab | the next part: tree, map, list, buttons, tabs |
| arrows | the next line, the tile on that side, the next button; in the tree and in "Clean up" left and right close and open |
| Enter | opens what is chosen, or presses the button |
| Backspace, Alt+Left | back; what was chosen there is chosen again |
| Alt+Up | the folder above |
| Space | the preview |
| Shift+Space | marks the chosen line in "Clean up", or takes the mark away |
| Del | to the Recycle Bin, after the question |
| Ctrl+F | the filter; in "Clean up" first the field over the list |
| F5 | scans again |
| Ctrl+Z | takes back the last change of the settings |
| Esc | closes what lies over the window, or ends the filter |

Over a question Tab and the arrows go only through its buttons. Cancel is chosen at first, so Enter alone never moves anything.

## Look and language

As an add-on RustyTree follows rustyfiles' theme, accent colour, font, text size and glass. On its own it is light or dark, as Windows is set.

It speaks the 49 languages of rustyfiles: one chosen in the settings, else the one of rustyfiles when it is an add-on, else the one of Windows. When
Windows is in Arabic, Hebrew or Persian it starts in English, and the language has to be chosen; these three are laid out from right to left. How
many texts were translated by machine: [Translations](translations.md).

## Settings

![The settings](pictures/settings.png)

When RustyTree opens for the first time, it asks whether folders and drives should get "Scan with RustyTree" in their right-click menu. Later the same
switch is at the bottom of the settings.

## Updates and the files of a release

As an add-on, updates come through rustyfiles: a new version shows in the list of add-ons, with an Update button. It also works while RustyTree is open;
the open window stays the old version until you close it. The add-on never asks for versions by itself.

On its own RustyTree asks you once, on the first screen, whether it should look for newer versions. Before you answer, and after "No", it asks nobody.
Closed without an answer, the question comes once more at a later start and then never again. It does not come when RustyTree was opened for a folder from
the right-click menu. "Tell me when there is a newer version" in the settings has the same answer and changes it at any time.

After "Yes" it asks GitHub for the number of the newest release: a few seconds after the start, in the background, once a day at most over all its
windows. Of the answer only that number is taken. Is it higher than yours, the line at the bottom says so, with the button "Update" and the way to the
releases page. Without a network nothing is said and it waits until the next day. Nothing is downloaded until you press "Update".

"Update" downloads the new version, checks it, puts it in the place of the old one and opens it with the folder you were looking at. You see how far it is
and can stop it. While something goes to the Recycle Bin or comes back from there, the button waits for that.

- The address is made in RustyTree from the number of the version and the kind of your processor: always HTTPS, always the releases of
  `gad-ass/rustytree`, and only GitHub's own servers are followed from there.
- Before anything is replaced, the size and the SHA-256 have to be those GitHub names for the file, and the program in it has to be for your processor and
  have just the version that was announced, newer than yours. Out of the zip only `rustytree.exe` is taken.
- The new program is written beside the old one as `rustytree.exe.new`. Then RustyTree lets go of it for a moment, because Windows tells the version only
  then, takes hold of it and compares its SHA-256 with that of what was in the zip. From there until it was started no other program can write to it,
  rename it or take it away, also while the update waits for the Recycle Bin.
- It takes the name of the old one, which is `rustytree.exe.old` until the new one has shown its window. If anything fails, the old one stays or comes back.
  On an ordinary Windows drive there is no moment without a `rustytree.exe`. On a memory stick there is a very short one: should the power fail just then,
  rename `rustytree.exe.old` back. Closing the window meanwhile does not stop it halfway: the program ends when it is done.
- Should the old one not get its name back, because another program holds the file or the memory stick was pulled out, the message says where it is and what
  to rename. RustyTree tries it again every three seconds as long as its window is open.
- A new version that shows no window within a minute does not count as a good one: the old one takes its name back and stays open. The new one is not ended,
  because it may be about to show its window; then there are two, and either can be closed. Its file, `rustytree.exe.new`, goes at a later start.
- Started through a link to the file, RustyTree updates the file itself, and the link stays as it is.
- It does not update, and says why, when another window of the same RustyTree is open, when the folder cannot be written to (it never asks for administrator
  rights), and when the program has another name than `rustytree.exe`. Then take the new zip from the releases page.

The check finds a damaged or exchanged download. It cannot help if somebody took over the place the releases come from: the releases are not signed yet.

"Releases page" beside the version in the settings opens [the list of releases](https://github.com/gad-ass/rustytree/releases) in your browser. You can always
download the new zip there and unpack it yourself.

The version you have is at the bottom of RustyTree's settings, with "What's new" beside it: the list of changes, also in
[CHANGELOG.md](../CHANGELOG.md).

Each `.sha256` file of a release holds the checksum of its zip, to check the download with. `rustytree-256.png` is the program's picture for the
add-on list.
