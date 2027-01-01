RustyTree now remembers its scans and shows what has grown since, the first screen shows all your drives, and moving a long list to the Recycle Bin no longer holds you up.

![A folder is chosen on the first screen and its map appears, a large folder is opened and left again, and the colours change from size to age and to folders where nothing changed for half a year](https://raw.githubusercontent.com/gad-ass/rustytree/v2701.1.1/docs/pictures/main.gif)

*The pictures show demo files and drives, and a pretended Recycle Bin.*

**What changed since the last scan**
- **A tab "Changes"** lists what is new, larger, smaller or gone, the largest change first. The map colours it, and the tree has a column for it.
- **You choose the scan to compare with.** The last five of each folder are kept, 500 MB at most for all together. They stay on this computer, and the settings can turn this off or forget them.

**The first screen**
- **All your drives by size,** with what is used and free. Click one to scan it.

**Colours**
- **By age:** new files are blue, old ones red. Two more views are beside it: "Old and large", and "Sleeping folders" in which no file changed for half a year.
- New settings begin with colours by size. Settings saved before stay as they are.

**Clean up**
- **The map shows what could go:** older versions in orange, spare copies in red, and the copy that stays in blue.
- **A search field** over the lists. What was found can be marked and unmarked at once.
- **"Mark all but the original"** keeps the copy that was created first.
- **"Never mark in ..."** in the right-click menu keeps the mark buttons away from a folder.
- Duplicates and older versions are found sooner. In a trial with 8,263 files on an SSD, duplicates took 0.4 seconds instead of 0.9.

**The Recycle Bin**
- **Go on working while files move.** A line at the top shows how far it is, more can be added to the queue, and "Show" leads back to the list.
- **Long lists go much faster.** In a trial with an ordinary folder in the place of the bin, 400 small files took 2.5 seconds; before, each file took about 0.09 seconds.
- **A warning about the cloud:** what is also in OneDrive, Dropbox, Google Drive or another cloud has a small cloud in the lists, and the question says that it is deleted there too.
- **Look at what a question lists:** Space shows the row under the pointer, and "Remove from the list" leaves one thing out.

**Preview**
- With Space held it goes to every file you point at, and stays while you move to it, so you can reach the timeline of a film. It also keeps a steady place.

**In a tab of rustyfiles**
- The disk usage button of a drive on Home can open RustyTree in a tab, in a rustyfiles whose tabs can show add-ons. It is off until you turn it on in the settings. Made by Youssef Ayman (@ELJoOker2004).

**Also**
- The program is about 11% smaller.
- The small tiles no longer flicker while a large drive is read, and "Show in folder" selects a folder instead of opening it.
- Without rustyfiles: the window follows light and dark at once, and a newer RustyTree takes over the menu entry of an older one.

**Not checked yet:** Windows 10 and Windows on ARM, a long list in the real Recycle Bin (10 files went there and came back unchanged), and the translations made by machine. [The full list](https://github.com/gad-ass/rustytree/blob/v2701.1.1/docs/not-checked.md).

The zips are built by this repository's own workflow from the tag. The programs are not signed, so Windows may warn before the first start.

Every change is in [CHANGELOG.md](https://github.com/gad-ass/rustytree/blob/v2701.1.1/CHANGELOG.md).
