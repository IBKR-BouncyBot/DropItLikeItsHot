# dilih-stable 1.4

dilih-stable (called larp-dilih before 1.4) runs the Xbox Series version of the game on Windows PCs. It is a
compatibility layer: it runs the console program on your PC and translates its graphics work to Direct3D 12 on your own graphics card, with DLSS or
FSR upscaling, frame generation, HDR, keyboard and mouse, PlayStation controller features and a launcher. It is a
fork in the larp family: CNF's larp with the DropItLikeItsHot (DILIH) work and fixes from other larp forks ported
in.

**Current version: 1.4.** Changes: [CHANGELOG.md](CHANGELOG.md). Known problems: [ISSUES.md](ISSUES.md).

**This repository and the release contain no game files, code or assets.** You need your own copy of the game
(the Xbox Series files). dilih-stable is not affiliated with or endorsed by the game's developer or publisher.

- [What you need](#what-you-need)
- [Quick start](#quick-start)
- [Where files live](#where-files-live)
- [What's new in 1.3](#whats-new-in-13)
- [Settings](#settings)
- [Controls](#controls)
- [Troubleshooting](#troubleshooting)
- [Advanced: every switch](#advanced-every-switch)
- [Building from source](#building-from-source)
- [Credits](#credits)
- [Licence](#licence)

## What you need

- Windows 10 or 11, 64-bit.
- A DirectX 12 graphics card with ray tracing and mesh shaders: NVIDIA RTX 20 series or newer, AMD RX 6000 or
  newer, or Intel Arc. GeForce GTX 10 cards are not supported (they have no mesh shaders, so most of the world does
  not draw).
- 16 GB of RAM at least, 32 GB recommended. The game on an SSD.
- A current graphics driver. DLSS needs an NVIDIA RTX card; other cards use FSR.
- Resizable BAR on in the BIOS is recommended. On Windows 11 24H2 or later with Resizable BAR on, larp writes some
  of the game's data straight into card memory; other PCs use a copy queue instead.

## Quick start

1. **Download** the release zip from this repository's [Releases](../../releases) page. To check the download,
   run `Get-FileHash .\dilih-stable-<version>.zip -Algorithm SHA256` in PowerShell (with the zip's own name) and
   compare the hash with the zip's line in the release's `SHA256SUMS.txt` (upper or lower case is the same).
2. **Unzip it into a new, empty folder.** Not inside the game's folder and not in Program Files.
3. **Start `dilih-stable.exe`.** It looks for the game first (in the folders beside this one); if it doesn't find it, it asks for the game's exe: pick `game_scarlett_master.exe` in the game's folder. If SmartScreen or an antivirus warns: the launcher is new and unsigned; the source is here.
4. **Settings start at the console's defaults.** There is no settings tier to pick any more (1.4). Change any setting
   on the Settings tab; System > Check again suggests lighter settings for a card with 8 GB or less.
5. **Press Play.** On an NVIDIA card the first Play asks once for administrator rights: larp puts a larger shader
   heap into its NVIDIA driver profile, which prevents GPU crashes. Say yes. If you say no, Play does not ask again,
   but the Play tab says "NVIDIA shader heap: not set" until **Set (admin)** there (or on the System tab) sets it.
6. **Wait for the shaders once.** Before the game starts, the launcher prepares the game's shaders in a
   "Preparing shaders" window with a progress bar and the time left. The first time this is long (many minutes,
   longer on CPUs with fewer cores). Later it only does what changed: after an update, a driver update, some setting
   changes, or new pipelines from the last session. Cancel starts the game at once; the next Play goes on where it
   stopped. The first session in the world still makes some pipelines while you play, so expect some stutter at
   first; later starts reuse what was made.
7. **Play.** In the game, F10 opens larp's settings menu and F1 (or F9) the performance panel.

**Updating:** from 1.4 on, a banner at the top of Play says when a newer release is out (the launcher asks once, at its
first start, whether to check for updates at each start: Yes asks GitHub once a start, No never goes online by
itself; Settings > Game & Folders > Check for updates at start changes it). **Update & Restart** does it in
place (checked against the release's SHA256SUMS; your settings, saves, keys and add-ons stay; the replaced program
files are deleted, not kept); **Later** hides it until the next version. Or
unzip the new version into a new folder and start it: it offers to bring over the older folder's saves, and
**Bring over from an older version…** (Settings > Game & Folders) copies its saves, settings, keys and cache.

The package's `guides\` folder has nine short user guides: getting started, settings, controls, frame generation,
performance tips, troubleshooting, where files live, mods and autosave, and saves.

## Where files live

Your saves, settings and cache live in the install folder again, as before 1.4 (1.4.0 kept them in your Windows
user folder); save backups, save sets and the launcher's own settings and logs stay in the user folder.

```
<install>\                         where you unzipped it
  dilih-stable.exe                 the launcher (larp-launcher.exe before 1.4)
  README.txt  CHANGELOG.md  CREDITS.md  LICENSE
  guides\                          01-getting-started.txt ... 09-saves.txt
  data\                            your saves and settings.ini (LARP_DATA_DIR; launcher: Data folder; never in the
                                   package: the first start makes it from bin\defaults)
  cache\                           translated shaders and compiled pipelines, several GB (LARP_CACHE_DIR; Cache folder)
  bin\                             larp.exe, its runtime, bindings.ini (your keys), BUILD.txt, SOURCE-OFFER.txt,
                                   licenses\, add-ons when installed (mfg\, vise\), vise-scripts\ (the autosave)
%LOCALAPPDATA%\dilih-stable\
  backups\                         save backups (Back up all, and one before every change on the Saves tab)
  save-sets\                       your other save sets (the Saves tab)
  launcher\                        launcher.ini, logs\ (and the save backups of the launcher before 1.4)
```

- **From 1.4.0:** when `%LOCALAPPDATA%\dilih-stable` has `data\` or `cache\` and the install has none of its own (no
  saves, no cache files), they are used until the launcher's one question at the start: **Move here** (a rename on
  the same drive; otherwise copied, checked by file count and sizes, then deleted there; what the install had there,
  the package's `settings.ini`, is moved aside into `update\`) or **Keep using AppData** (the Data and Cache folders
  point at them). The free space is checked first: when it does not fit only Keep is offered, and under 25 GB left
  Keep comes first. larp.exe on its own does the same choice of folder (larp-core `config.rs`).
- **A Data folder chosen elsewhere** is made from the install's `data\` where it lacks something: saves (when it has
  none) and `settings.ini`, each file checked, nothing overwritten.
- Before 1.4 the launcher's settings were in
  `%LOCALAPPDATA%\larp-launcher` (copied once into `launcher\`; the old folder is left as it is). Program files 1.4
  no longer uses (`larp-launcher.exe`, `configure.cmd`, `series-x.cmd`, `series-s.cmd`, `HOW-TO-PLAY.txt`,
  `bin\larp-v3.exe`) are deleted when 1.4 is unzipped over them; your old `options.ini` and `controls.ini` stay.

## What's new in 1.3

The full list, with every switch, is in [CHANGELOG.md](CHANGELOG.md).

### Frame delivery and loading

- **Fewer long frames.** These are now on by default: the game's graphics heap and buffer objects written straight
  into card memory (PCs with GPU upload heaps), a texture budget that lets streamed textures go by where they are on
  the map, kept textures sized to the card's spare memory, the driver's shader cache trimmed only at quiet times,
  narrower barriers between compute passes and ray-tracing builds, and the D3D12 runtime's background shader work off.
- **Smooth frame pacing.** Frames come at one even rate instead of quick-slow-quick. A frame is held
  at most a fifth over the typical frame, so slower PCs are not locked to a low rate. (Since dilih-stable 1.4.1 frame
  pacing is Off by default; Smooth is a choice.)
- **GPU submissions are prepared on a thread of larp's own** instead of the game's submit thread. Fewer clock reads,
  mesh pipelines compiled before first use and the buffer-view pass made ahead of the frame come with it.
- **Shorter first-start wait.** Pipelines compile largest first and, while the game waits at its menu, on every
  logical processor. Pipeline chunks make the pipelines of the places around you before the game asks for them.
- **A steadier time estimate while shaders are prepared.** "About N min left" now covers the whole job,
  learns this PC's own speed (kept in the cache, so the next Play starts from it), counts down smoothly between
  updates and never says 0 while work remains.
- **The shader cache cleans itself.** Old shader sets, pipelines of old drivers and leftovers of a crash are
  deleted in the background a few minutes into a game, and the cache is capped at 24 GB.
- **No stutter from the controller features when no PlayStation pad is connected.**

### Picture

- **Ray-tracing and shadow settings follow the console's own defaults instead of being locked.** Left at their
  default, they run what the game runs on the console you chose (Series X or Series S), except soft shadows, which
  larp runs at Low. Any value can be picked; one neither console uses is marked in F10
  and asks first, naming its known issue (see [Console defaults](#console-defaults-ray-tracing-and-shadows)). At
  the defaults hair casts its shadow in the sun and lamp shadows have no black blocks.
- **Water edges with DLSS:** DLSS now gets the game's mask for water and other moving surfaces, so no blue outline
  builds up along railings, poles and shores, and the old once-a-second reset that made the world flicker is off.
- **No more dimming and brightening at night:** the upscaler (DLSS, Ray Reconstruction, FSR) uses the game's own
  exposure. The old way is a setting now: **Upscaler auto exposure** (Launcher > Upscaling or F10 > Upscaling, off
  by default), taken at the next start.
- **Sharper interface at 1440p**, and no ghosting of the player and the car in fast camera turns with DLSS or frame
  generation.
- **Fixes in the world:** no sky rectangles on poles and trees, no 4 x 4 squares in reflections on water and glass,
  no sand sheets standing up through the water, no blocky smoke, fire or blood, and rain clouds bring rain.
- **DLSS Ray Reconstruction** (Launcher > Upscaling): cleaner reflections, shadows and bounce light. Off by
  default since 1.4, as in 1.2.4 (1.3 had it on for RTX cards). RTX 20 and 30 cards use NVIDIA's
  lighter CNN model.
- **Native resolution with the game's own anti-aliasing:** Upscaler Off, Render scale 100%, and frame generation
  and sharpening still work.
- **HDR tone mappers work on more setups**, and the tone mapper is now a launcher row (Display, under HDR). Its
  shaders are read when the game starts: one turned on in F10 from Off is marked RESTART, and its peak and grading
  rows say "restart to apply" until the next start. Switching between tone mappers, or to Off, in a game that
  started with one still works at once.

### Stability

- **People no longer flash into a T-pose for a frame** (likely fixed: say if you still see it).
- **AMD: no GPU crash when drawing some weapons** (for example taking a rifle out of a car trunk).
- **AMD and Intel: a crash inside the graphics driver's shader compiler no longer closes the game** (#296). That
  one pipeline is left out and named in the log. The guard is on by default on AMD and Intel cards and off on
  NVIDIA.
- **Skodar frame generation no longer gets stuck at 2x** after the card runs short of video memory (#297).
- **No crash after about half an hour of play** ("index out of bounds"), plus several other crash fixes.
- **Cards with less than 10 GB show frame generation at 2x at most**: 3x and 4x filled 8 GB cards and reset the
  driver.
- **Audio:** no reverb crackle, no short cut-outs with frame generation on, and sound on a virtual audio device.
- **The game stays offline:** its own crash reporter no longer writes or uploads memory dumps.

### Controls

- **A new default keyboard layout:** melee on X, look up and down on I and K, phone and menu navigation on the arrow
  keys, map on M. It works on the game's default control scheme (1.2 needed Classic).
- **Rebind keys in the game: F10 > Controls.** Pick a situation (On foot, Driving, Weapon wheel, ...), then an
  action: A (Enter) listens for a key that replaces its keys, Right for one added to them. Shift, Ctrl or Alt with a
  key or mouse button makes a combination, and the mouse buttons and wheel can be bound. A key the situation already
  uses for something else is named, to keep on both, swap or cancel. Y puts an action back to the shipped keys. The
  change works at once and is written into `controls.ini`.
- **More default keys** (each can be rebound): P pauses (with Esc), CapsLock is focus (with T), Mouse4 opens and
  holds the weapon wheel (with Tab), Mouse5 takes cover (with Q). An older `controls.ini` gets them at the first
  Play, on lines you never changed.
- **Bikes lean on Shift (forward) and Ctrl (back).** So in a vehicle the handbrake is Space alone and duck is Z;
  a bicycle's sprint is V and its bell H; a plane's landing gear is G. Q no longer fires on bicycles and planes, and Ctrl
  no longer works a plane's landing gear or a bicycle's bell.
- **Held keys keep what they press when the situation changes:** the weapon wheel stays open while its key is held
  (#280), and a key held out of a car walks instead of pressing the throttle on.
- **Diagonals on keys are no stronger than a straight push** (no faster walking on W+D).
- **Alt+Enter and Alt+Tab are Windows' again:** they no longer jump, open the weapon wheel or turn the camera.
- **Very fast mouse flicks keep up:** a fast swipe no longer loses part of its turn or snaps back after a hitch, and
  the character no longer flicks while the camera blends into or out of first person.
- **First person:** the View (camera) button cycles the third-person views only (Close, Medium, Far). First person
  is F7, or, on a controller, **holding View** half a second: the **Hold for 1st person** option (Launcher > Controls
  or F10 > Controller; off by default). After F7 turned first person off, the next View press no longer brings it
  back.
- **The camera in charge is read** (the normal camera, the cinematic camera in a vehicle, cut-scenes) as groundwork
  for the controls; nothing changes with it yet.
- **Button prompts follow the device you use:** keyboard keys with keyboard and mouse, the pad's buttons with a
  controller (PlayStation symbols for a DualSense or DualShock 4).
- **Controller fixes:** R2 shoots again, and the other pad buttons keep working, with Keys reach = The game; the
  right stick turns the camera while you also use the mouse; the sticks work with native keyboard and mouse;
  keyboard and mouse no longer stop working after Alt+Tab or a touch of the controller.
- **DualSense:** haptics over USB on by default, haptics over Bluetooth (a test), a new F10 DualSense page,
  trigger rumble over the trigger resistance, rumble boost. The touchpad opens the map; L3 + Start opens F10.

### Launcher and menus

- **The settings tier picker** at the first start (Picture page > Settings tier to change it later).
- **Save a bug report:** one zip on your Desktop with everything we need (see
  [Troubleshooting](#troubleshooting)).
- **The NVIDIA shader heap is set before Play.** On NVIDIA cards Play checks it first and, where it needs
  administrator rights, asks once. Until it is set an orange "NVIDIA shader heap not set" line shows above Play;
  Advanced > **Set NVIDIA shader heap (admin)** sets it any time (`configure.cmd` did too, until 1.4).
- **The launcher and F10 show every setting, with every value.** Nothing is locked or hidden; a choice with a
  known issue has a mark and asks once. **Developer mode** (a box on the Advanced page, the same as `DEV=1` in
  Further switches) is only for test switches known to break the game: it asks first, and a red DEVELOPER MODE
  shows above Play while it is on.
- **Launcher defaults now match the game:** the game's hidden menus off, VISE mods off, the vignette on, and Render
  scale (upscaler off) at the game's own default. Settings you chose before stay as chosen.
- **Exit Game in the pause menu is on by default:** Pause > Game > Exit closes the game to the desktop. F10 >
  Display turns it off (takes effect at the next start).
- **VISE** (a script extender and mod loader) installs from the Game page; its button also turns the VISE mods row
  on, and larp starts it.
- **Autosave:** the package ships a VISE script, `bin\vise\scripts\autosave.luau`, that saves the game every 5
  minutes (first save 2 minutes after loading). It runs once VISE is installed and on; delete the file to turn it off.
- Bring over finds older versions in nested folders; Reset controls resets the whole keyboard and mouse section;
  Enter makes a new line in Further switches.

## Settings

### The launcher

The launcher (1.4) has its tabs down the left: **Play** (the settings that matter most, and a line with a coloured dot
for each thing Play needs: the game, the shaders, the NVIDIA shader heap, the System checks; at the top the update
banner, or the version with a small **Check for updates** link), **System**
(checks of this PC with an OK / Warning / Problem tag and one-click fixes that say what they change and ask first:
the driver, the game's files, replacement shader files left by an older version, the NVIDIA shader heap, Windows Developer Mode, the CPU build, GPU
scheduling, which graphics larp runs on, RAM, the page file, free space, overlays, controller remappers, card memory and
texture detail; administrator rights only where Windows needs them), **Settings** (Graphics,
Upscaling & Frame generation, Controls, Game & Folders, Advanced), **Add-ons** (MFG Unlocker and VISE, downloaded
only when you press Install: Update, Verify, Remove; Manage VISE turns its plugins and scripts on or off), **Saves** (your save slots with their names, Play this save, Duplicate, Copy from another folder, Export, Import,
save sets, Back up all, Restore a backup)
and **Console** (larp's newest log, with Warnings / Errors filters, a search box and Follow). Play and Prepare shaders
are at the bottom of every tab; **Update & Restart** is on the update banner at the top of Play (it checks the
download against the release's SHA256SUMS, keeps your settings, saves, shaders, keys and add-ons, and restarts the
launcher; nothing is installed without your click). Keys: **Ctrl+1** to **Ctrl+6** show the tabs in that order,
**Ctrl+Enter** is Play, **Esc** closes a dialog.

Every setting starts at the console's own default. A dot marks a
setting you changed; **Reset tab** puts a page back, a right click one setting. A setting that does nothing with the
others as they are is greyed out, and its help says why first (the frame rate cap, for one, works with Frame pacing
Cap only). Point at a setting for its help: what it does, the recommended value, a few facts, and More for the rest.
**Settings > Controls > Change keys...** changes the keys a situation at a time in `bin\bindings.ini`, the file F10's
Controls page writes. **Settings > Advanced > Further switches** takes one `NAME=value` a line; a line in yellow has no `=` or a name larp
doesn't know. The window can be resized and follows Windows' scaling per display, its text size and High Contrast.
**Settings > Advanced > Theme** (Dark, Light, High contrast, OLED black) and **Accent colour** (orange, blue, green, purple, red,
pink) change the appearance of the launcher and larp's in-game menus at once; F10's Performance overlay page has the
same as Menu theme and Menu accent. Dark and orange, the defaults, look as before.

The upscaler, its quality, sharpening, exposure, upscaler auto exposure, the HDR tone mapper, frame generation,
frame pacing, frame rate cap, texture detail and first person are the same settings as the F10 menu's: a change in one shows in
the other. Launcher settings live in `%LOCALAPPDATA%\dilih-stable\launcher\launcher.ini`, its logs in
`%LOCALAPPDATA%\dilih-stable\launcher\logs` (`%LOCALAPPDATA%\larp-launcher` before 1.4: copied over once).

### Recommended settings

| Setting | Recommended | Why |
|---|---|---|
| Frame pacing | **Off** (the default; launcher's Play tab or Settings > Upscaling & Frame generation, F10 > Display) | No frame-rate cap and no smoothing: the game runs as fast as it can, frames show as soon as they're ready. `Smooth` evens frame times out, also without a cap; `Cap` holds the game to the Frame rate cap. |
| Frame rate cap | **60** (the default) | Only with Frame pacing at Cap: 30 and 40 hold the game's real frames at that rate however fast your card is; frame generation adds pictures, not responsiveness. |
| Upscaler | **DLSS** on RTX cards, **FSR** elsewhere | DLSS Quality on 16 GB cards; Balanced on 10 to 12 GB; Performance on 8 GB cards and laptops. |
| Ray Reconstruction | Off (the default) or On | On: cleaner ray tracing. Off: the game's own denoising. |
| Frame generation | **2x** with the Automatic generator | Automatic is Skodar on RTX 40/50 cards, DLSS on RTX 20/30 cards with the MFG Unlocker, and FSR on other cards. |
| Texture detail | **Full**; **1 level down** on 8 to 12 GB cards if memory fills | Each level down takes about three quarters off the nearest textures' memory. |
| Ray tracing | **Auto** (the default) | The console's own (structures Low on Series S, High on Series X). |
| HDR | HDR10 when Windows' HDR is on | Then pick a tone mapper (Settings > Graphics > HDR tone mapper, or F10 > Display): RenoDRT, ACES, DICE, Reinhard or the game's curve (off by default). |

More frame generation. The frame generators are **Skodar** (DLSS frame generation through NVIDIA Streamline, which
shows and paces the frames; the default where the card runs it), **DLSS** (DLSS frame generation shown and paced by
larp, or through Streamline with the Frame gen. backend row), **FSR**, **MVFG** and **Ditto**. Only what the card
can do limits them:

| Card | Without the MFG Unlocker | With the MFG Unlocker |
|---|---|---|
| RTX 50 | Skodar / DLSS up to 4x | the same (not needed) |
| RTX 40 | Skodar / DLSS 2x | Skodar / DLSS up to 4x |
| RTX 20 and 30 | FSR (DLSS upscales) | DLSS 2x (Streamline refuses Skodar on these cards, #247) |
| GTX, AMD, Intel | FSR | FSR |

- **FSR** makes 2x and **MVFG** up to 4x on any card.
- **RTX 40, 3x and 4x without the mod:** `dlss_mfg_unlock = on` (F10 > Frame generation; it changes something on
  RTX 40 cards alone; off by default) offers 3x and 4x with Skodar or the Streamline backend. RTX 40 has no hardware frame pacing past 2x.
- **Cards under 10 GB:** 3x and 4x can be chosen, but they can fill the card's memory until the driver resets
  the card; 2x is the safe choice there (the log warns once).
- On a base of about 30 fps the generated pictures come unevenly; Frame pacing at Smooth evens them out.
- Generated frames make motion smoother; they do not make the game respond faster.

### The F10 menu

F10 (or L3 + Start on a controller) opens larp's settings over the game: display, upscaling, frame generation,
the World page (weather, time of day, field of view), the DualSense page, **Controls** (rebind keys) and more. Pad:
up and down move, left and right change a value, LB and RB turn pages, B closes. Keyboard: the arrows, Enter,
Escape, Page Up and Page Down. F10 shows only the settings you can change there; a page with hidden rows says so at
its foot. Exit Game (F10 > Display, on by default) puts an Exit item in the game's pause menu (Pause > Game);
a change takes effect at the next start.

F1 or F9 shows the performance panel: frame rate and time, lows, the card, CPU and memory.

### Console defaults (ray tracing and shadows)

The ray-tracing and shadow settings are not locked. Left at their default (the launcher's Ray tracing row at
**Auto**), each runs the game's own value for the console chosen in Settings > Game & Folders (Xbox Series X or
Series S), except soft shadows, which larp runs at Low:

| Setting (F10 > Ray tracing; global illumination: F10 > Detail) | Series S | Series X | larp default | Known issue |
|---|---|---|---|---|
| Global illumination quality | Medium | Medium | the console's | Ultra: an 8 x 8 grid on cars and glass (PR #248) |
| Ray-tracing structure quality | Low | High | the console's | |
| Ray-traced sun shadows | Low | Low | the console's | above Low: hair casts no shadow in the sun |
| Ray-traced local (lamp) shadows | Low | Low | the console's | above Low: black 16 x 16 blocks in lamp shadows (#244) |
| Ray-traced distant lights | Off | Off | the console's | |
| Ray-traced moving shadows | On | On | the console's | |
| Soft shadows | High | High | **Low** | |

Since 1.4 the structures run the console's own value too (1.3 to 1.3.3 ran them at Low); soft shadows stay at larp's Low.

The ray-traced sun and lamp shadows take every level again (they were held at Low from 1.3.1): Low is their
default, both consoles' own; higher levels are heavier and have the known issues in the table. A settings file of
an older build that holds Medium for them now runs Medium: set them to `default` or `low` for the picture as before.

Any value can be picked in F10 or `settings.ini`, and in the launcher wherever it has the row. F10 marks a value that is neither larp's default
nor a console's: `non-console`, or its known issue. Picking such a value asks first, in F10 (A applies, B keeps the
old value) and in the launcher (OK or Cancel). The launcher's other Ray tracing presets (Ultra, High, Medium, Low)
keep sun and lamp shadows at Low and set the structures; Ultra, High and Medium set values the consoles don't use,
so they ask first. A mix set in F10 shows as Custom, and Play leaves it alone.

**For testing only:** Settings > Advanced > **Developer mode** (the same as `DEV=1` in Further switches) lets the
few test switches known to break the game take effect; no setting needs it. It asks first; while it is on a red DEVELOPER
MODE shows above Play, and the log and F10's header say so. Not for normal play.

## Controls

A controller is recommended. Xbox pads work as they are; a DualSense, DualSense Edge or DualShock 4 works over USB
or Bluetooth, without Steam Input or DS4Windows.

Pick how you play at the top of the launcher's Settings > Controls page, **Play with: Keyboard & Mouse** or
**Controller**; the page then shows only that mode's options. With Keyboard & Mouse a controller still works when you pick it up.

### Keyboard and mouse

Native mouse and keyboard, as larp-frontier has it: the game reads the keys itself, as on a PC (the launcher's
Settings > Controls > Mouse and keyboard, on by default). The mouse turns the camera 1:1, points and clicks in the game's menus
and drags the map; **F2** frees the pointer. **Use the game's Default control scheme** (Settings > Controls > Control
scheme), or the Classic keys for Classic (below).

| Keys | On foot | In a vehicle |
|---|---|---|
| W A S D | move | drive, steer |
| Mouse1 / Mouse2 | shoot / aim | shoot / aim |
| Space, Enter | jump, climb | handbrake |
| Shift | run (twice: sprint) | horn (LS) |
| Ctrl, Backspace | crouch | |
| F | melee | |
| E | interact, get in | get out |
| R | reload | |
| Q | cover | |
| Tab | weapon wheel, holster | |
| C, Mouse3 | look behind | look behind |
| Mouse wheel, 1-9, 0 | next / previous weapon, weapon slots | |
| X / G / V | other shoulder / quick throw, detonate / camera view | |
| H / comma, full stop | | headlights / radio |
| M | map | map |
| Arrow keys | the D-pad (phone up) | the D-pad |
| Esc, P | pause | pause |
| F7 | first person on and off | first person on and off |

Aircraft: W and S throttle, A and D yaw, Num8 / Num5 pitch, Num4 / Num6 roll. Bicycle: W pedals, Shift sprints, H
rings the bell. Parachute: Q and E brake, F detaches. larp keeps F1 and F9 (performance panel), F2 (pointer), F7
(first person) and F10 (its menu) for itself.

Every key is in `bin\bindings.ini`. Change them in the game with **F10 > Controls** (also the mouse sensitivity,
its sensitivity when aimed in and the turn speed cap), or on the launcher's Settings > Controls page: **Change keys...**, **Open
bindings.ini**, **Reset controls** and **Classic keys** (for the game's Classic control scheme). A `controls.ini` of
1.3 is no longer read.

### Controllers

- **Button prompts** follow the device you use: keyboard keys after a key or the mouse, the pad's buttons after a
  pad (PlayStation symbols for a DualSense or DualShock 4, Xbox's for other pads). Xbox, PlayStation and Keyboard
  fix them (Settings > Controls > Button prompts, or F10).
- **DualSense:** adaptive triggers, haptics over USB (on by default), haptics over Bluetooth (a test, on by default),
  the game's light bar colours, rumble boost and the F10 DualSense page. A DualShock 4 gets the light bar and rumble.
- The touchpad press opens the map. L3 + Start opens F10.

### First person

- The View (camera) button, on a pad or M on the keyboard, cycles the third-person views only: Close, Medium, Far.
- **F7** switches first person on and off, on foot and in a vehicle.
- **On a controller:** turn on **Hold for 1st person** (Settings > Controls, or F10 > Controller, at once; off by
  default). Then holding the camera button (View on Xbox, Create or the touchpad press on PlayStation) half a second
  switches first person on and off as F7 does; short taps still cycle the third-person views. In menus, the map and
  pause the button works as before.
- The launcher's First person row (Settings > Game & Folders) and F10 > Display set it too.

### 5K DLAA and Ultra global illumination

If startup stops while allocating render targets, try `LARP_5K_GI_MEMORY=1` in Further switches.
This experimental option is off by default. It requires Series X, a 5120x2880 output, DLSS or DLSS-RR set
to DLAA and Ultra global illumination at startup. It can commit an extra 1 GiB for textures. Stock RC8
still renders at up to 3840x2160 for this output. Native 5K rendering also needs the extended DLAA changes
from [#453](https://github.com/RicerBoy/DropItLikeItsHot/pull/453) or equivalent support.
See the [memory settings](docs/SWITCHES.md#5k-render-target-memory) for details.

## Troubleshooting

**Before anything:** use the newest release and a current graphics driver, and read [ISSUES.md](ISSUES.md).

**Two larp programs: larp.exe and larp-avx2.exe.** `bin\` has `larp.exe`, for every x86-64 processor, and
`larp-avx2.exe`, the same larp built for newer processors with AVX2 (most from 2013 on). With CPU
build on Auto (Settings > Advanced > CPU build), Play starts `larp-avx2.exe` where the processor supports it. If the
game crashes only with `larp-avx2.exe`, or your processor is an unusual one, set CPU build to **Standard**. The bug
report and the launcher's log say which one ran.

**The game closes with a GPU crash ("device removed", 0x887A0005).**
- NVIDIA: make sure the shader heap is set. If the Play tab says **NVIDIA shader heap: not set**, press **Set
  (admin)** there (or at the System tab's NVIDIA shader heap check) and say yes to Windows' prompt (without the launcher:
  `bin\larp.exe nvprofile` as administrator). It applies from the next start of the game.
- Cards with 8 to 12 GB: see the memory tips below.
- Turn frame generation down to 2x or off and see if it stops.
- If it happens again, send a bug report: after a crash larp turns on GPU breadcrumbs for the next start, which
  name the command that failed.

**Stutter or crashes on 8 to 12 GB cards (memory).**
- Texture detail **1 level down** (Settings > Graphics, or F10), and a lower upscaler quality.
- Frame generation 2x at most (3x and 4x can fill a card under 10 GB until the driver resets it).
- **Video memory limit** (Settings > Advanced) leaves room for OBS, a browser or a second program.
- If "Memory running low - save and restart soon" shows at the top of the screen, do that.

**The game runs at 30 fps, or feels slow even with frame generation.** Check **Frame pacing**: with **Cap** the
**Frame rate cap** holds the game's real frames (at 30 or 40 however fast your card is), and frame generation only
adds pictures between them. Set Frame pacing to **Off** (no cap, the default), **Smooth** (no cap either) or the cap to **60**.

**Frame generation on an RTX 20 or 30 card.** NVIDIA offers DLSS frame generation on RTX 40 and 50 cards; on RTX 20
and 30 cards FSR generates the frames. The **MFG Unlocker** is a third-party mod (not part of larp) that unlocks DLSS
frame generation on cards NVIDIA does not offer it on (2x on RTX 20/30; 3x and 4x on RTX 40). The **Add-ons**
tab's MFG Unlocker card (**Install**) downloads its latest release from its GitHub page, checks it against the
release's checksums and turns the **MFG Unlocker** row (Settings > Upscaling & Frame generation) on. Then Automatic (or DLSS) uses DLSS frame generation, at
most 2x on RTX 20/30. Skodar goes through Streamline, which refuses RTX 20/30 cards with the unlocker too: there the
game uses DLSS in its place.

**Black blocks in shadows, or hair without a shadow in the sun.** Put the ray-tracing and shadow settings back to
their defaults (the launcher's Ray tracing row at Auto; right-click a row for its default). F10 marks the values
with a known issue (see [Console defaults](#console-defaults-ray-tracing-and-shadows)).

**No sound, for example after a GPU crash.** A graphics driver reset can take the sound device on your monitor or TV
(HDMI or DisplayPort audio) with it. Check Windows' sound output, then start the game again. If your default device
refuses the game's spatial audio (a virtual audio device, for example), larp tries stereo and then your other
playback devices, headphones first.

**Stereo only on 5.1 or 7.1 speakers** (a receiver or soundbar over HDMI). With Windows' Spatial sound off, the game
mixes stereo there. Until a proper fix lands, turn on **Dolby Atmos for Home Theater** or **DTS:X for Home Theater**
in Windows' sound settings (the speakers' Properties > Spatial sound; your receiver needs to support it). Don't use
Windows Sonic for Headphones on speakers: it's a headphone mix. The log's `audio: spatial setup` line says what your
device offers.

**The cache folder is large, or something looks wrong right after an update.** The cache cleans itself a few
minutes into each game and is capped at 24 GB. Settings > Game & Folders > **Clean old cache** does it now and shows the cache's size.
Delete the whole cache folder (`cache\` in the install folder) only to troubleshoot a crash or missing objects right after an update: the next
start prepares all shaders again (long).

**Keys do the wrong thing** (Shift jumps, Space punches): set the game to its default control scheme, or see
[Keyboard and mouse](#keyboard-and-mouse). To change a key, use F10 > Controls.

**Filing a bug.** Press **Save a bug report** (under Play in the launcher). It makes one zip on your Desktop with
your newest logs, your settings, `BUILD.txt` and your PC's details (Windows, CPU, RAM, card and driver, displays),
and shows it in Explorer. No saves (only a list of their file and folder names), cache or game files are in it, your
Windows user name is taken out of paths, and nothing is uploaded. Open an issue, attach the zip, and say what you saw
and how to make it happen.
[AGENTS.md](AGENTS.md) has the details.

## Advanced: every switch

Every `LARP_*` switch, the launcher's and F10's inner workings, the shader and cache steps, memory, audio and
ray-tracing switches, the ports from other larp forks and the tester package are in
**[docs/SWITCHES.md](docs/SWITCHES.md)**. Put a switch in Settings > Advanced > **Further switches**, one
`NAME=value` a line (the `LARP_` prefix is optional). Test switches are off by default; some need Developer mode.

Also in docs/: [asset-policy.md](docs/asset-policy.md) (what the repository may hold) and
[vendor-support.md](docs/vendor-support.md) (AMD, NVIDIA and Intel cards; AMD and Intel processors).

## Building from source

You need Windows 10/11 x64, Rust (the version in `rust-toolchain.toml`), a C++17 compiler and `dxc`.

```powershell
cargo build --release -p larp           # larp.exe
.\scripts\get-runtime.ps1               # the D3D12 Agility SDK runtime, SDL3, FSR, DLSS and fonts beside it
.\scripts\build-launcher.ps1            # dilih-stable.exe
.\scripts\check.ps1                     # clippy with warnings as errors, and the tests, before a push
```

The replacement shaders are not in the repository and are not distributed by it (they are translations of the
game's own shader programs; see [docs/asset-policy.md](docs/asset-policy.md)). Packages do not hold them either, and a run reads
them only from a folder it names (`LARP_SHADER_REPLACE`, for research): a build without them runs the translator's
own output, with its rules by hash ([docs/dev/NATIVE-RULES.md](docs/dev/NATIVE-RULES.md)). The details, and the tester package (`scripts\package-testers.ps1`),
are in [docs/SWITCHES.md](docs/SWITCHES.md#building).

Text in the repository (code comments, this README, the changelog, `docs/SWITCHES.md`, the guides) says what a
change does, not how much faster it is: no fps figures, percentages or bench results. See [AGENTS.md](AGENTS.md).

## Credits

dilih-stable is CNF's larp with DropItLikeItsHot's work and many community fixes ported in.
**[CREDITS.md](CREDITS.md) names the projects and people it builds on, with their licences.** Also:

- **[XCL](https://github.com/ivall/xcl)** by ivall and its contributors (GPL-2.0-only) was used as a reference for
  how the same title behaves under another layer. Fixes inspired by it were written anew.
- **Darner** (TrustNo1/Darner) by TrustNo1 and its contributors (GPL-3.0) is the source of the mouse and keyboard
  support: the bindings, the 1:1 look hook and the map and menu hooks were ported from its v2026.12.04.01 release.
- Includes Atlas Package (Atlas, Mid-Layer, Loom) — GPL-3.0-or-later.

## Licence

dilih-stable is GPL-3.0-or-later: see [LICENSE](LICENSE). The release package holds no source code; its
`bin\SOURCE-OFFER.txt` (GPL-3.0 section 6(b)) says how to get it. The release also ships Microsoft's D3D12 Agility SDK
runtime and Visual C++ runtime, NVIDIA DLSS and Streamline and AMD FidelityFX. They are not covered by the GPL:
their own licences are in the package's `bin\licenses\` folder. `LICENSE` stays at the top of the package.
