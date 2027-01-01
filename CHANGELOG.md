# What changed in RustyTree

The newest version comes first. A version's number is its date: year and month, day, and which one of that day. Not every version here was published as a release.

## 2701.2.1 (2 January 2027)

New
- "Put back" brings back what RustyTree moved to the Recycle Bin: the button is in the line at the bottom right after a move, and in the list of the bin for earlier ones, also after RustyTree was closed. Nothing is ever replaced: where something with the same name is now, it asks whether to leave those in the bin or to put them back as "name (2)". The lists are kept on this computer only.
- RustyTree can say when there is a newer version. On its own it asks you once whether it should; then it asks github.com once a day for the number of the newest version. Nothing about you is sent. The switch is in the settings, and is off until you say yes.
- "Update" beside that downloads the new version, checks it and starts it in the place of the old one. Nothing is downloaded until you press it. If the new one does not start, the old one stays.
- RustyTree can be used with the keyboard alone: Tab goes from one part of the window to the next, the arrows choose in the tree, on the map and in the lists, and the last line says which keys work there.

Changed
- What is chosen on the map has one frame, exactly on the edges of its tile. A tile too small for a frame is lit in its own colour.

Fixed
- After an arrow key in a list of "Clean up", the map went on showing what the resting mouse was on. Now the one used last counts, the keys or the mouse.
- An arrow key held down in the list of a large scan moves on evenly: in a trial with 300,000 files, 100 lines took 3.3 seconds instead of 15.7.

## 2701.1.2 (1 January 2027)

New
- The first screen shows all your drives by size, with what is used and free. Click one to scan it.
- RustyTree remembers its last scans of a folder and shows what grew since: the tab "Changes" lists what is new, larger, smaller or gone, the map colours it, the tree has a column for it, and the line at the bottom says how much it is. The scans stay on this computer. A switch in the settings turns it off, and a button there forgets them.
- What a question, a message or "Collect for the Recycle Bin" lists can be looked at: Space shows the row under the pointer, and a right click has the preview, the folder, the path and the place in the tree.
- "Remove from the list" in that menu leaves one thing out of what goes to the Recycle Bin, without starting again.
- The disk usage button of a drive on Home of rustyfiles can open RustyTree in a tab, in a rustyfiles whose tabs can show add-ons. The switch is in the settings, under "rustyfiles", and is off until you turn it on. Made by Youssef Ayman (@ELJoOker2004).
- "Releases page" beside the version in the settings opens the list of newer versions in the browser. RustyTree still never looks for them by itself.
- The map can be coloured by age: "Age" beside "Size", blue for new and red for old, with how much there is of each age under the map. A click on an age leaves only what is as old or older in colour. Two more views are beside it: "Old and large", and "Sleeping folders" in which no file changed for half a year.
- The map of "Clean up" shows what could go: the older versions, with how much each folder would free, or all versions by age; the copy that stays in blue and the spare ones in red, or a colour and a number for each file with copies. The usual colours are beside it.
- "Mark all but the original" keeps the copy that was created first, and one in Downloads only when there is no other. It is also what a box of a group marks until another button is pressed.
- While things move to the Recycle Bin, a line at the top of every view says what goes, how far it is and about how long it still takes. "Show" leads back to the list it was chosen in, as you left it.
- More can be sent to the Recycle Bin meanwhile, also from another folder. The lists go one after another, and each can be taken out again. What was not moved is said, with the reasons under "Why?".
- Closing the window while a list is on its way asks first: "Finish in background" or "Stop".
- A field over "Older versions" and "Duplicates" finds names and folders in the list. What was found can be marked and unmarked at once. What is marked but not in the list now stays marked, and a line over the button below says how many those are.
- "Never mark in ..." in the right-click menu keeps the buttons of "Clean up" away from a folder. The settings list these folders.
- What is also in OneDrive, Dropbox, Google Drive or another cloud has a small cloud in the lists. The question before a move says that it is deleted there too, and can leave it out. A folder that RustyTree does not know as one of these can be added in the settings.

Changed
- New settings begin with colours by size. Settings saved before stay as they are.
- The buttons over "Older versions" stay in their places when another number of versions is kept.
- Older versions in a folder that is synced with a cloud stand under "Check first", and no button marks copies in such a folder.
- The preview has a steady place: from the tree over the map, from the map over the tree. Where you move it, the next ones open too, until RustyTree is closed.
- Duplicates are found sooner on an SSD: in a trial with 8,263 files (1.7 GB) that were not in memory yet, in 0.4 seconds instead of 0.9. Older versions are found sooner too: in a made-up scan of about 1 million files and folders, in 0.03 seconds instead of 0.19.
- A long list goes to the Recycle Bin much faster: up to 50 files go in one step, and each is still looked at right before its turn. In a trial with an ordinary folder in the place of the bin, 400 small files took 2.5 seconds; before, each file took about 0.09 seconds.
- The map moves with less work when it has thousands of tiles.
- In a small window the lists of "Clean up" come before the map: where it would leave less than five lines, the list is there alone.
- In a narrow tree the column "Duplicates" goes first, and the names have its room.
- The program is about 11% smaller.
- The question about the download for the preview begins with what is downloaded, and says how much it takes on the disk: about 109 MB.
- When that download fails because of the network or of GitHub, the message says what happened and what to do, with a button to the page of rustyfiles.

Fixed
- Without rustyfiles, an open window follows at once when Windows changes between light and dark.
- Without rustyfiles, "Scan with RustyTree" in the menu of folders went on opening the old version after a newer one was started. Now the newer one takes the entry over.
- With Space held, the preview missed some of the files pointed at. Now it goes to every one.
- With Space held, the preview changed to whatever the pointer passed on its way to it. Now it stays while the pointer goes towards it or is in it, so you can reach the timeline of a film.
- The small tiles of the map flickered while a large drive was read.
- "Show in folder" on a folder opened it. Now it is selected in the folder around it, as a file is.

## 2612.30.1 (30 December 2026)

Changed
- "Older versions" has a switch at the top: "Safe to mark" and "Check first". It takes the place of the line at the bottom of the list. What to check is sorted by what does not fit, and each kind can be folded.
- A file with a number of its own in a version's folder (`notes_V01.txt` in `film_V30`) is no reason to check a group any more, so "Mark the older ones" marks such a group too. Unfolded, the group says which numbers those are. Files that are another version of the same thing are still a reason.
- Something very small that is lit on the map has a second, larger frame around it.
- A click on a line in "File types" shows only the files of that type, and a second click shows all again.
- The questions and messages look like those of rustyfiles: a small symbol by the title, what goes as a list with its sizes, and the button that does it before "Cancel". A long list scrolls. They fade in and out, unless animations are off.
- The question about older versions, copies, numbered files or what was collected lists all that goes, and why a version is one to check.
- When a whole Desktop, Documents, Downloads, Pictures, Videos, Music or OneDrive folder would go, the question says so in red, with how many files that is. They are known by where Windows has them, also when they were moved.
- The button that moves what is marked is always in the same place, and grey while nothing is marked.
- In a low window "Clean up" leaves out the map and keeps the list, and nothing can be marked at once while no line of the list can be read. The tree always shows the size.
- The buttons of the duplicates say that they only mark: "Mark all but the newest". An empty folder says that it is empty.

Fixed
- A click on a group in "Older versions" chose its newest version for the Delete key and for the button at the bottom. Now it chooses nothing, and when the newest version is moved by itself, the question says that it is the newest. Enter presses "Cancel".
- When all that was marked was too much for the Recycle Bin together, the first file was named as too large and lost its mark. Now the message says how much too much it is, and the marks stay.
- Older versions, single files and what was collected are not moved when they were changed since the scan. The version that stays has to be there whole.
- "Clean up" went on opening the duplicates after a folder that has no older versions.
- The frames of large files can be seen in the light theme, and a depth has the same colour in every size of the window.

## 2612.29.10 (29 December 2026)

New
- A strip at the bottom, the same under every tab, shows what is on its way to the Recycle Bin, how far it is, and a Stop.
- The same strip has a button that moves the chosen file or folder to the Recycle Bin, after the question.
- Things can be collected for the Recycle Bin: drag them to the strip from the tree, the map or a list, look through the list, and move them all after one question.
- "Recycle Bin" at the bottom shows what Windows' bin holds, and opens or empties it. Emptying is asked about first and cannot be undone.
- Space works without rustyfiles too: RustyTree asks whether it may download the official portable one for the preview. It uses the network for nothing else.
- The menu of a group in "Clean up" can move what is marked in that group.

Changed
- "Move to the Recycle Bin" is always in the menu. Where it cannot be used, it says why. The window with administrator rights offers a normal window of the same folder.

## 2612.29.9 (29 December 2026)

New
- While files go to the Recycle Bin, the tree, the map and the lists follow: what is gone leaves them at once.
- "What's new" at the bottom of the settings shows this list. After an update a line at the bottom of the window says so once.
- "Scan again" keeps the duplicates found and their marks, as far as the files are still the same.
- Pointing at "It has changed since the scan" says what changed first.

Changed
- After a click on a line of a list the arrow keys go on in that list, through the groups and what is unfolded under them.
- On the map the versions of the chosen group have a frame in the accent colour while something is marked, so that a white frame always means marked.

## 2612.29.7 (29 December 2026)

New
- Space shows the row under the pointer, without a click. Hold Space and move, and the preview follows. After the arrow keys it shows the chosen row, as before.
- Space on a version that is a folder shows its first frame, its largest film or its largest picture, not only a card with its size. Ctrl+Space does the same as Space.
- A version that is a folder can be unfolded: its five largest files or sequences, and how many more there are.
- Marking the last copy that stays unmarks the one marked before it, so that one always stays.
- `rustytree.exe --settings` opens with the settings unfolded; `--menu on` and `--menu off` put "Scan with RustyTree" into the right-click menu or take it out, without a window.
- This list of changes.

Changed
- The map in "Clean up" keeps its colours: what is marked has its full colour and a white frame, the rest is only a little dimmed. While no copy is marked, all duplicates of the list have their full colour.
- New settings begin with colours by depth. Settings saved before stay as they are.
- A filter unfolds the groups to look at yourself, and each of them says in its line why it is there.
- A copy's row says its name first, then its folder.
- Notes in the lists no longer move the rows.

## 2612.29.6 (29 December 2026)

New
- A double click puts a slider back to its default.
- "Scan again" keeps the marks and the unfolded groups.
- The row with the number of files shows on the map where they lie.

Changed
- Another number of versions to keep marks nothing more where you chose only some.
- Removing one RustyTree leaves the right-click menu entry of another one alone.

## 2612.29.5 (29 December 2026)

New
- A choice of how the map is coloured, small files of a folder drawn as one tile, and a box that marks a whole group of older versions.

Fixed
- A small group of older versions no longer turns the map grey.

## 2612.29.4 (29 December 2026)

New
- The edge between the map and the list can be dragged, and a click on the drive's name opens the list of drives.

Changed
- Lists that wait for the scan say how far it is.

Fixed
- Small folders keep their marks on the map.

## 2612.29.3 (29 December 2026)

Changed
- Older versions are one line each beside the map, and the doubtful ones come last.

Fixed
- A render pass with a version number of its own is no longer called another version.

## 2612.29.2 (29 December 2026)

Changed
- The preview lies over the window, and closes when a held Space is let go.

## 2612.29.1 (29 December 2026)

New
- Pointing at a row lights its place on the map, and the other way round.
- Shift and a click mark all lines of a list from the one clicked before.
- Hold the mouse wheel and move: the tree and the lists scroll along.
- Sliders for the corners, spacing and depth of the map.

Changed
- "Clean up" opens with the older versions, then with the list used last.
- Moving the mouse and scrolling no longer draw the whole map again.
- Another smallest size for duplicates reads only the files that were not read yet.

Fixed
- Space finds a rustyfiles that is running in any folder.
- The right-click menu entry still works after an update of the add-on.

## 2612.28.8 (28 December 2026)

Fixed
- Every file of a chosen simulation lights up on the map, not only the first.

## 2612.28.7 (28 December 2026)

Fixed
- The frames of an image sequence or a simulation are no longer listed as copies of each other. Only a whole sequence can be a duplicate, and it goes whole. Please update before you clean up duplicates.
- Space finds a portable rustyfiles too: the one that started RustyTree comes first.

## 2612.28.6 (28 December 2026)

Changed
- Duplicates are shown on the map, beside the list. (Not yet in the release 2612.28.7.)

## 2612.28.5 (28 December 2026)

New
- Space shows the chosen file in the preview of rustyfiles, and the arrow keys go on to the next one.

Changed
- "Keep the newest" and "Keep the oldest" leave the parts of programs alone.
- The light theme has thin, light frames.

Fixed
- The map no longer flickers when the pointer goes from file to file.
- The filter takes `*.rar *.zip` as two file types.

## 2612.28.4 (28 December 2026)

New
- Older versions of files and folders are listed under "Clean up", and can be moved to the Recycle Bin.

## 2612.28.3 (28 December 2026)

New
- A filter for the map, the tree and the lists: a part of a name, `kind:video`, `ext:zip`, `size:>1gb`.
- Numbered files are shown as one row and one tile.

## 2612.28.2 (28 December 2026)

New
- The first public version: a folder tree beside a map that shows what takes up the space on a drive, the largest files, the file types and duplicates.
