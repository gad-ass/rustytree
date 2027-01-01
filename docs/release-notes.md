RustyTree can now bring back what it moved to the Recycle Bin, tells you when there is a newer version and updates itself when you say so, and works with the keyboard alone.

![A folder is chosen on the first screen and its map appears, a large folder is opened and left again, and the colours change from size to age and to folders where nothing changed for half a year](https://raw.githubusercontent.com/gad-ass/rustytree/v2701.2.1/docs/pictures/main.gif)

*The pictures show demo files and drives, and a pretended Recycle Bin.*

**Put back**
- **One click right after a move:** "Put back" is in the line at the bottom. Earlier moves are in the list of the bin, also after RustyTree was closed.
- **Nothing is ever replaced.** Where something with the same name is now, RustyTree asks: leave it in the bin, or put it back as "name (2)".

**Newer versions**
- **RustyTree asks you once** whether it should look for newer versions. After "Yes" it asks github.com once a day for the number of the newest one. Nothing about you is sent.
- **"Update"** downloads the new version, checks it and starts it in the place of the old one. Nothing is downloaded until you press it, and if the new one does not start, the old one stays.
- As an add-on of rustyfiles nothing changes: updates come through the list of add-ons.

**Keyboard**
- **Tab goes from one part of the window to the next,** the arrows choose in the tree, on the map and in the lists. The last line says which keys work there.

**The map**
- **One frame, exactly on the edges of the tile.** A tile too small for a frame is lit in its own colour.
- After an arrow key in a list the map shows what you chose, wherever the mouse rests, and a held arrow moves on evenly in a large scan.

**Not checked yet:** "Put back" of a long list, of large files or on other drives from the real Recycle Bin (five small things came back from it on one drive, in a trial without a click in the window), "Update" with a real release (it was tried with a made-up one), Windows 10 and Windows on ARM, and the translations made by machine. [The full list](https://github.com/gad-ass/rustytree/blob/v2701.2.1/docs/not-checked.md).

The zips are built by this repository's own workflow from the tag. The programs are not signed, so Windows may warn before the first start.

Every change is in [CHANGELOG.md](https://github.com/gad-ass/rustytree/blob/v2701.2.1/CHANGELOG.md).
