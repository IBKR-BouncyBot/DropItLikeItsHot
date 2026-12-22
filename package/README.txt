dilih-stable 1.4
================

dilih-stable runs the Xbox Series version of the game on a Windows PC: larp by CNF with the
DropItLikeItsHot work and fixes from other larp forks (called larp-dilih before 1.4). You need your own
copy of the game; nothing of it is in here. bin\BUILD.txt says which build this is.

Quick start
1. Unzip into a new, empty folder (not the game's folder, not Program Files).
2. Start dilih-stable.exe. It looks for the game; if it asks, pick game_scarlett_master.exe in the
   game's folder.
3. Press Play. On an NVIDIA card say yes to the one administrator prompt (the shader heap).
4. Wait once while the shaders are prepared (a progress bar; many minutes the first time).
5. Play. In the game F10 opens larp's menu, F1 or F9 the performance panel.

Where things live
- This folder: the program (dilih-stable.exe, bin\, these texts, guides\) and yours: data\ (saves and
  settings) and cache\ (shader cache, several GB). The first start makes them.
- Updating: use "Update & Restart" on the Play tab. If you update by hand or with another tool, keep the
  data folder: it holds your saves. Never delete or replace it (guides\09-saves.txt).
- Coming from an older version: the launcher offers to bring its saves, keys and cache over; nothing is
  overwritten.
- Save backups, save sets, the launcher's settings and logs: %LOCALAPPDATA%\dilih-stable.

Guides (in guides\)
  01-getting-started.txt     install, first start, the game, Play, shader preparation
  02-settings-guide.txt      the launcher's tabs and what the main settings cost
  03-controls.txt            keyboard and mouse, controllers, changing keys
  04-frame-generation.txt    DLSS, Skodar, FSR, which cards, the MFG Unlocker
  05-performance-tips.txt    Windows settings, overlays, 8 to 12 GB cards, Further switches
  06-troubleshooting.txt     common problems and how to report a bug
  07-where-files-live.txt    every folder, logs, backups, moving things
  08-mods-and-autosave.txt   VISE (downloaded on Install, off until you turn it on) and the opt-in autosave
  09-saves.txt               the Saves tab: slots, play an older save, export/import, save sets, backups

Changes: CHANGELOG.md. Credits: CREDITS.md. Licence: LICENSE (GPL-3.0-or-later); the source is not in this
package, bin\SOURCE-OFFER.txt says how to get it. The third-party files in bin\ (Microsoft, NVIDIA, AMD) are
not covered by the GPL: their own licences are in bin\licenses\.
