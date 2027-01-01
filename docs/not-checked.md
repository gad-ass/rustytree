# Not checked yet

[Back to the README](../README.md)

- Windows 10, and Windows on ARM.
- Deleting on a real memory stick or network drive (it should refuse).
- The fast scan of a whole real drive.
- The menu entry in the real menu of folders: turning it on, and its going when the add-on is removed, were tried with a registry key of our own only.
- Installing, updating and removing in a normally installed rustyfiles. It was tried in a copy with its own settings folder and a list on the disk; updating also in a portable copy. The lasting path that keeps the menu entry working right after an update was made by our test script there, not by rustyfiles.
- Moving a long list to the real Recycle Bin. We started with 50 small files and stopped after 10: all 10 came back unchanged. The author has also moved older versions there. How long hundreds or thousands of files take in the real bin is not known.
- Moving a whole set of numbered files to the real Recycle Bin. The question before it was seen, and its parts were tested with a pretended move.
- Several lists in the queue, and "Finish in background", with the real Recycle Bin. They were tried with a pretended move only.
- The preview with an installed rustyfiles, and with a file that really is only in the cloud. It was tried with a copy of rustyfiles 1.3.5 and with a file only marked as one in the cloud; on a real desktop only Space held over a few pictures and a film.
- The way to the timeline of a film with a real mouse and keyboard, and with several screens. It was tried on a hidden desktop. In rustyfiles 1.3.4 a click in the preview closes it while Space is held; in 1.3.6-beta.3 it does not.
- Downloading the preview on Windows on ARM, behind a proxy, and on a computer where no rustyfiles ever was: it was tried with the ones here hidden from it, into a folder for the trial.
- Dragging with a real mouse to what is collected for the bin: it was tried on a hidden desktop with messages sent to the window, from the tree and the map, and the move after it was pretended.
- Putting a long list, large files, or things on other drives back from the real Recycle Bin. Five small things (four files, and a folder with one file) went to it on one drive and all came back; one whose name was taken meanwhile came back as "taken (2).txt". That trial used the same code, but without a click in the window. Up to 20,000 files were tried with an ordinary folder in the place of the bin.
- The window with a screen reader. Its parts have no names for one.
- Emptying the Recycle Bin. It was tried with a pretended bin only; reading what the real one holds was not tried on its own.
- Going from the window with administrator rights to a normal one ("Normal window"). How it looks was seen, the step itself was not.
- The remembered scans of a whole real drive: they were tried with a demo folder, and with damaged files.
- The question for a newer version behind a proxy, and over several days: the day was tried with a clock of our own.
- Updating RustyTree on its own ("Update") with a real release on GitHub: it was tried with a release in a folder on the disk, and the way through the redirects with a server on this computer. Not tried at all: on a memory stick, where the program cannot be replaced in one step (the steps of it were tried on an ordinary drive), and on Windows on ARM.
- The translations: 249 of the 360 texts were translated by machine, and no speaker has read them.
- Most of the 49 languages on the screen: seen were English, Polish, German, Finnish and Arabic.

**Good to know:** RustyTree puts back only what it moved to the Recycle Bin itself. Everything else is put back in Windows, from the bin itself: "Open" in RustyTree's list of the bin leads there.

**Known limit:** closed during the scan of a busy hard disk, the window goes at once, but the program can stay in the Task Manager for some seconds (up to 16 in our trials), probably until Windows has its answer from the disk.

If something looks wrong, please open an issue and say which Windows you have.
