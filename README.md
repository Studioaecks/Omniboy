# Omniboy

**Your game is the front door to your computer.**

Omniboy starts a game you own instead of a desktop. You play as usual. When
your character switches on the PC in their bedroom, the game steps aside and
the real computer appears. When you are done, you leave the computer and
land back in the game on the same frame.

Supported so far, in English:

| Games | Bedroom PC | Typing names | Tried with a real game |
| --- | --- | --- | --- |
| Yellow | yes | yes | yes |
| Red, Blue | yes | yes | yes |
| Gold, Silver, Crystal | yes | yes | yes |
| Ruby, Sapphire, Emerald, FireRed, LeafGreen | yes | no | FireRed yes, the others not yet |

Dual-screen games (`.nds` files: Diamond, Pearl, Platinum, HeartGold,
SoulSilver, Black, White, Black 2, White 2 and any other) run too, with
both screens shown one above the other. **Screens** in the Omniboy menu
puts them side by side instead, the lower screen on the right, which
makes each of them larger on a wide screen (half as large again on a
1920 x 1080 one); the choice is kept, and goes for games of the 3D
handheld as well. The mouse is the pen on the lower
screen. Their bedroom PC is not built in: show it to Omniboy once with
**Teach the PC**, described below. Their 3D pictures are drawn on up to
four of the computer's processor cores at once; should that ever give
trouble, `OMNIBOY_DS_CORES=1` in the environment keeps it to one. This is
new and has not been tried with a real game yet.

Games for the 3D dual-screen handheld (`.3ds`, `.cci`, `.cxi` files: X, Y,
Omega Ruby, Alpha Sapphire, Sun, Moon, Ultra Sun, Ultra Moon and any other)
start too, drawn with the graphics card, with the picture fitted to the
whole screen. This is the newest part and has only been tried with a small
test program, not with a real game. Three things to know:

- The file must be a **decrypted** copy of your own cartridge. A copy
  straight off the cartridge is still encrypted and no emulator core can
  run it. Omniboy marks such a file "(encrypted)" in its game list and
  says so instead of starting it. Decrypting is done on your own console,
  with that console's own keys. Omniboy holds no console keys and takes
  none from other programs.
- Their bedroom PC is not built in either: show it to Omniboy once with
  **Teach the PC**. The core for these games does not show Omniboy the
  game's memory, so for them Omniboy learns the PC from the picture on
  the screen alone.
- On a large screen they are drawn finer than the handheld drew them: as
  many whole times its own size as fit the screen, up to four (twice on a
  1920 x 1080 screen). That asks more of the graphics card. If a game
  runs slowly, set the environment variable `OMNIBOY_3DS_SCALE=1` for the
  handheld's own size; a number up to 8 asks for that many times.
  `omniboy --try` reports the size and the speed.

Any other Game Boy, Color or Advance game runs too, without the PC. More
games follow by adding small profile files, see [profiles](profiles).

> Status: on the way to the first release, v1.0. The bedroom PC loop,
> typing names, the controller, Teach the PC and the account that starts
> in the game have been tried on Windows with real cartridge dumps of the
> Game Boy and Advance games. Dual-screen and 3D games are newer and have
> only run test programs so far.

## Bring your own game

Omniboy ships with **no games, no game artwork, no sounds and no console
firmware**, and none may be added to this repository. You supply a game file
that you dumped from a cartridge you own.

A cartridge reader plugs into USB and copies your cartridge (and its save)
to a file:

| Reader | Cartridges | Notes |
| --- | --- | --- |
| Epilogue GB Operator | Game Boy, Color, Advance | The easiest to use. Its app also backs up and restores saves. |
| insideGadgets GBxCart RW | Game Boy, Color, Advance | Cheaper. Works with the open-source FlashGBX program. |

### Copying a cartridge with Omniboy

With a GB Operator plugged in, Omniboy can copy a Game Boy or Game Boy
Color cartridge by itself. Push the cartridge into the reader, close
Epilogue's Playback app if it is open, and press **R** on Omniboy's start
screen. The game appears in the list, named after its cartridge, with its
save. From a terminal, `omniboy --read-cartridge` does the same and exits.

- Omniboy only reads. It never writes to the cartridge and never changes
  the reader, so the save on the cartridge stays as it is.
- The game goes in the `games` folder, and the cartridge's save beside it
  under the same name. Nothing that is already in the folder is replaced:
  a game that is there already is recognised, and a save that differs from
  one already there is kept under a name of its own. Once you have played
  a game, Omniboy goes on with its own save and leaves the cartridge's
  aside.
- A copy is checked against the sums in the game's own header, and made a
  second time if it does not add up. A cartridge that will not read
  cleanly usually wants its contacts cleaned.
- Game Boy Advance cartridges are not read yet. Copy those with Playback.
- The reader is a serial port to the computer and needs no driver.
  Omniboy finds it by itself (on macOS this has not been tried with a
  real reader yet). On Linux your account must be allowed to use the
  port, which Epilogue's Linux setup page explains (usually: add yourself
  to the `dialout` or `uucp` group). If it is not found, name the port:
  `omniboy --read-cartridge --reader /dev/cu.usbmodem1101` (or `COM5`,
  `/dev/ttyACM0`), or put `reader = "COM5"` in
  `omniboy-data/config.toml` for the R key.
- If something goes wrong, `omniboy-data/reader-log.txt` holds where
  Omniboy looked for the reader and what the two said to each other. It
  holds no game data.

Epilogue does not publish how the reader is spoken to. Omniboy follows
what the [gbopyrator](https://github.com/N0ciple/gbopyrator) project and
the [notes by jaames](https://github.com/jaames/gb-operator-reverse-engineering)
worked out. This part has been tried against a pretend reader only, not
yet with a real one.

Omniboy is an independent project. It is not affiliated with, endorsed by or
sponsored by Nintendo, Game Freak, Creatures, The Pokémon Company or
Epilogue. Game and product names are used only to say what Omniboy is
compatible with.

## Running it

1. Get Omniboy and unpack the whole zip somewhere you may write to,
   which can be a USB drive: Omniboy keeps your saves and settings in a
   folder called `omniboy-data` beside the program. The first
   public release will be v1.0 on the [releases page](../../releases).
   Until then, packages come from the `omniboy-<system>` files attached to
   the latest run of the build workflow under the Actions tab. The
   packages are for Windows and Linux on 64-bit Intel or AMD processors,
   and for macOS on Apple processors.

   The program is not signed with a paid certificate. Windows may show
   "Windows protected your PC" the first time: choose **More info**, then
   **Run anyway**. macOS marks downloaded programs it cannot verify. If
   it refuses to open Omniboy or one of the cores, take the mark off the
   unpacked folder in Terminal with
   `xattr -dr com.apple.quarantine path/to/the/omniboy/folder` (the macOS
   package is built and tested automatically, but no person has tried it
   on a Mac yet).
2. The `cores` folder beside the program holds the emulator cores, and
   release packages include them: the mGBA core (`mgba_libretro.dll` on
   Windows, `.so` on Linux, `.dylib` on macOS) for Game Boy, Color and
   Advance games, the DeSmuME core (`desmume_libretro`) for dual-screen
   games, and the Azahar core (`azahar_libretro`) for games of the 3D
   handheld. That last one wants a graphics card with OpenGL 4.3; without
   it the game is drawn by the processor alone, which is slow. macOS
   offers no OpenGL newer than 4.1, so on a Mac these games are drawn the
   slow way for now. If you
   build Omniboy yourself, get the cores from the libretro project or
   build them from their source. `omniboy --cores` lists the cores it
   finds with their versions.
3. Put your game files in the `games` folder beside the program and start
   Omniboy. Pick a game from the list with the arrow keys and Enter. You
   can also drop a game file onto the window from anywhere. Omniboy starts
   the game you played last, and **Change game** in its menu brings the
   list back.

   In a long list, Page Up and Page Down move a screenful, Home and End
   go to either end, and the left and right arrows (or left and right on
   a controller) skip to the next first letter. A name too long for the
   list runs through it from beginning to end while its game is the
   picked one, so games that differ only at the end of a long name can
   be told apart. A library of thousands is listed at once; Omniboy
   notes in `omniboy-data/zips.txt` which zips hold a game, so that it
   opens each zip only once.

   Games and folders may be named in any language and alphabet.

   If your games already live somewhere else, drop that folder onto the
   window: its games, and those in the folders right inside it, are in the
   list from then on, and stay where they are. `--games FOLDER` lists a
   folder for one run only. The folders added for good are the `folders`
   line of `omniboy-data/config.toml`; take one out there to stop listing
   it.

   A game kept in a zip plays straight out of it, as long as the zip
   holds one game: Game Boy, Color, Advance and dual-screen games. The
   zip is only read, and the save is named after the zip. For a
   dual-screen game Omniboy keeps an unpacked copy in
   `omniboy-data/unpacked`, because that core reads the file by itself;
   only the four played last are kept, and the folder can be emptied at
   any time. Games of the 3D handheld are too large for this, so unpack
   those yourself, and a zip with a password has to be unpacked too.

Everything Omniboy writes (settings, saves) goes in an `omniboy-data` folder
beside the program. The clock of games that have one is kept with the
save. If a save file sits next to your game file, Omniboy copies it in on
first start and never changes your original. That is a `.sav` file of the
game's name; for a dual-screen game a `.dsv` file, the kind the DeSmuME
emulator writes, is taken as well.

When a Game Boy, Color or Advance game says it has saved, the save is
on the drive within about a second, so the computer can be switched off
as the handheld could. It is sent all the way to the drive, not left
waiting in the system's memory, before it takes the old save's place,
and the save before it is kept beside it as a `.bak` file. Signing out or
shutting down while Omniboy runs also saves the game first, on all three
systems, and so does **Quit** in a Mac's menu bar (Cmd+Q).

If a save cannot be written (a full drive, a folder Omniboy may not
write in), Omniboy says so above the game, with the reason, from the
start of the game and for as long as it lasts. Leaving such a game is
held back once: the menu says that it is not saved, and choosing the same
thing again leaves without saving.

Omniboy also keeps saves from earlier days. The first time a game is
started on a day, its save as it stands is copied into
`omniboy-data/saves/earlier` and named after the game and the day, as in
`Yellow 2026-12-12.sav`. The copies of the last ten days on which the
save had changed are kept.

To go back to one, open the Omniboy menu in the game (Esc) and choose
**Earlier saves**. It lists the days; pick one and the game starts again
from the save as it was at the start of that day. Nothing is lost by
it: the save you leave behind is set aside too, and is in the same list
afterwards as **Before going back**, so the same steps bring it back.
The entry is in the menu once the game has a save from an earlier start.
Games of the 3D handheld are not covered yet: their core keeps its saves
in a folder of its own, `omniboy-data/saves/Azahar`.

Sound goes where the system sends it. When that changes in the middle
of a game (headphones plugged in or pulled out, a headset connecting),
Omniboy opens the new output by itself.

Omniboy has a volume of its own: **Volume** in the Omniboy menu (Esc),
turned with left and right, in ten steps from silent up to as loud as
the system is set. A short note lets you hear each step, and the volume
is kept for the next time. Where the game is the way into the computer
there is no desktop to turn the sound down with, and the keyboard's
volume keys may do nothing by themselves, so there Omniboy answers them:
louder, quieter and sound off, shown along the bottom for a moment. On a
normal desktop those keys are left to the system.

The menu and the start screen also tell the time of day, written as
your system writes it, and on a laptop how full the battery is. While
the battery is at a tenth or less and no charger is in, a small mark in
the corner of the game says so, as the handheld's power light went red.
(The battery is read on Windows and Linux, not yet on macOS.)

One Omniboy at a time plays from a folder. Two would write over each
other's saves: the one waiting behind your desktop, say, and a second one
started because the first seemed gone. A second one says so and starts no
game.

| Input | Does |
| --- | --- |
| Arrow keys or W A S D | Move (the Circle Pad, in games for the 3D handheld) |
| I / J / K / L | Up / left / down / right on the direction buttons, in games for the 3D handheld |
| Enter / Backspace | A (accept) / B (back) |
| X / Y | X / Y, in dual-screen and 3D games |
| Q / E | L / R shoulder buttons |
| Left Shift / Right Shift | Select / Start |
| Esc | Omniboy menu: back to game, change game, earlier saves, volume, the two screens stacked or side by side, save and quit, power off |
| Volume keys | Omniboy's own volume, where the game is the way into the computer |
| F11 | Fullscreen on or off |
| Left click / right click | A / B |
| Hold left button and drag | Move in the direction you drag |
| Left button on the lower screen | The pen, in dual-screen and 3D games (right click is still B) |
| Controller | Bottom face button is A, right one is B, D-pad or left stick moves, Start and Select as labelled. Start and Select together open the Omniboy menu. |

Games for the 3D handheld tell its Circle Pad from its direction buttons:
in some of them the pad runs and the buttons walk, in others the buttons
are shortcuts. So there a controller's left stick is the Circle Pad, pushed
as far as you push it (a gentle push is a slow walk where the game has
one), and its D-pad is the direction buttons. On the keyboard the arrows
and W A S D push the Circle Pad all the way, and I J K L are the direction
buttons.

**Typing names.** When the game asks for a name, type it on the keyboard and
press Enter. Backspace deletes. The game's own letter grid still works with
the arrow keys and Enter. Letter keys and Shift go back to being game
buttons when the naming screen closes.

### If Omniboy does not start

Omniboy says what stopped it. On Windows that is a box with the reason:
that it was started from inside its zip (unpack the whole zip first),
that it may not write in the folder it is in (move the folder), or that a
fault in the program itself stopped it. Started from a terminal, it
prints the reason there. Once it has its data folder the reason is also
written to `omniboy-data/omniboy.log`, which is the file to send us.

An emulator core can fall over in the middle of a game, and the system
then ends Omniboy on the spot. Omniboy still says that this is what
happened, with the game and the core by name: in the log, on the
terminal, and on Windows in a box, where it also names the file the fault
is in. What the game had saved before is kept.

Omniboy starts the game you played last. When that game ended Omniboy
the last time (its core fell over, or hung until you closed Omniboy by
force), it is not started by itself again: Omniboy shows the game list
and says so, and Enter tries the game once more. That way a game that
does not work cannot stand between you and the others, which matters most
in an account that starts in the game.

A settings file (`omniboy-data/config.toml`) with a slip in it is not
thrown away: Omniboy sets it aside as `config-unreadable.toml`, says so
on the start screen and carries on with the usual settings.

### Checking that a game works

`omniboy --try` starts a game without you playing it, lets it run for ten
seconds of game time, and reports what happened: which system and core,
whether the graphics card draws it and what the card's driver calls
itself, how fast it ran compared with full speed, and whether a picture
and sound came out. If the driver turns out to be a program that draws
with the processor in a graphics card's place, the report says so, since
that makes games of the 3D handheld slow. Give it one game file or a
folder of them (the folders right inside it are looked into as well):

```
omniboy --try games
```

Each game is tried in a program of its own, so a game whose core falls
over or hangs is reported as that, and the trial goes on with the next.
A game is given two minutes; `OMNIBOY_TRY_PATIENCE=600` in the
environment gives each ten.

On Windows, type `.\omniboy.exe --try games` in a terminal opened in the
Omniboy folder. The report is printed and also written to
`omniboy-data/try-report.txt`. A trial keeps its own data under
`omniboy-data/try` and never reads or changes your saves. It is the quick
way to find out which of your games start on a computer, and the report
is the thing to attach when you tell us about one that does not.

To check the whole of Omniboy on a computer, window and sound and save
included, have it play a game by itself: `omniboy GAME --frames 600`
plays ten seconds of the game in the window with nobody at the controls,
then saves and closes. `--windowed` keeps that in a window. With
`--keys Escape,Down,Enter` and the like Omniboy presses those keys
meanwhile, one after another, which is how the build machines go
through the menu and the lists. In such a run nothing is done that
reaches beyond Omniboy: no power off, no sign-out, no change to what the
account signs in to.

### What "switching on the PC" does

| Mode | Behaviour | Use it when |
| --- | --- | --- |
| `desktop` (default) | Omniboy steps aside and your desktop appears. Pick Omniboy again from the taskbar to return to the game. | You run Omniboy inside your normal account. |
| `login` | The computer goes to its login screen. Sign in to your own account and use the computer. Signing out or switching back returns to the game. | The computer has a dedicated Omniboy account that starts Omniboy instead of a desktop. |

Choose with `--handoff login`, or `handoff = "login"` in
`omniboy-data/config.toml`. Run `omniboy --help` for all options.

### Making the game the way into the computer (Windows)

Windows lets each account choose the program it signs in to. Normally that
is the desktop. Omniboy can take that place for one account, so the
computer starts in the game, and the bedroom PC leads to the login screen
where you sign in to your real account.

The quick way is the guided setup. In the Omniboy folder, open the
`windows` folder and double-click **setup-account**. Windows asks for
administrator rights, and then the setup:

- adds a standard account named "Omniboy" (you may give it a password),
- copies Omniboy to `C:\Omniboy` for it,
- makes that one account start in the game.

Put your games in `C:\Omniboy\games`, sign out and pick "Omniboy" on the
sign-in screen. Your own account is not changed.

Ways back, from mildest to complete:

| What | How |
| --- | --- |
| A normal desktop in the Omniboy account | Inside Omniboy, hold Ctrl and Shift and press Delete. It saves, restores the desktop and signs out. |
| The same, from your own account | Run `remove-account -KeepAccount` in `C:\Omniboy\windows`. |
| Remove everything | Double-click **remove-account** in `C:\Omniboy\windows` from your own account. It copies the saves to your Desktop, then removes the account and the folder. |

You can also do it by hand. Do this in a **spare account made for Omniboy**, never in your main one:

1. In Windows Settings, add a second local account, for example "Omniboy".
2. Sign in to it, put Omniboy somewhere that account can read and that is
   always there (not a removable drive), and start a game once.
3. Press Esc and choose **Start in the game**.
4. Sign out and sign in again. The account now opens straight into the game.

In that account the menu offers **Save and sign out** in place of quitting,
and **Start in the desktop** to undo the change. Only that one account's
setting is touched, and no administrator rights are used.

If the account ever shows an empty screen (for example because the Omniboy
folder was moved), press Ctrl+Alt+Del, open Task Manager, choose
"Run new task", and run:

```
reg delete "HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon" /v Shell /f
```

If Omniboy itself still starts, running it once as
`omniboy --restore-desktop` does the same thing.

Then sign out and in. Messages from Omniboy are written to
`omniboy-data/omniboy.log`.

### Making the game the way into the computer (Linux)

On Linux, Omniboy can be a session of its own on the login screen, next to
the desktop the computer already has. Unpack Omniboy somewhere permanent
that every account can read, for example `/opt/omniboy`, put your games in
its `games` folder, then run:

```
sudo sh /opt/omniboy/linux/install-session.sh
```

On the login screen, pick the account, choose the **Omniboy** session (often
behind a small gear near the password box) and sign in. The computer opens
straight into the game. Switching on the PC in the game and choosing
Computer shows the login screen again, where you sign in to a normal
desktop. **Save and sign out** in the Omniboy menu ends the session.

The installer writes one file, `/usr/share/xsessions/omniboy.desktop`.
`sudo sh /opt/omniboy/linux/uninstall-session.sh` removes it, and that is
the whole uninstall. Use an account made for Omniboy. This has been tried on
a bare display server but not yet behind a real login screen, and how well
"show the login screen" works depends on the display manager (LightDM and
SDDM are the best supported).

### Computer or item storage

When the bedroom PC is switched on, Omniboy asks where it should lead.
**Computer** hands the screen to the real computer. **Item storage** (or
Backspace) stays in the game, on the PC's own storage menu.

### Teaching Omniboy a game it does not know

Omniboy knows where the bedroom PC is in the English games in the table
above. For another language, another revision or another game, the menu
says "(no PC yet)" or "(unverified)" beside the game's name and offers
**Teach the PC**. Choose it and Omniboy asks you to show it six moments,
pressing F9 at each one:

1. standing at the PC in your room, PC off
2. the PC switched on, its message showing
3. the PC closed, a few steps away
4. the game's own menu open
5. outside the room
6. back at the PC, switched on again

Omniboy compares two things across those moments and keeps what tells
"the PC in my room is on" apart from the rest:

- the game's working memory, where the core shows it: a few places whose
  numbers change with the PC and with the room,
- the picture on the screen: the squares the PC's message fills, and
  squares of the room around it, each remembered as one average colour.

Afterwards the PC counts as on when either says so. The picture is what
makes this work for games whose memory Omniboy cannot see, and for games
that keep moving their memory about. It also means the lesson is tied to
how the game looked: if you change the text box style or the text
language in the game's options, teach again.

If the room in your game has no PC, anything in it that shows a message
when you look at it can stand in for one. Keep the game still while
Omniboy looks, which takes about a second at each moment.

Esc stops the lesson and changes nothing. What it learns is one small text
file of addresses, screen squares and numbers in `omniboy-data/profiles`.
Delete the file to forget it, or teach again to replace it.

A taught game gets the PC handoff. Typing names on the keyboard is only
there for the built-in games.

## Building

```
cargo build --release
cargo test
```

Linux needs the ALSA and udev development packages for sound and
controllers (`libasound2-dev libudev-dev` on Debian and Ubuntu). To build
without either: `cargo build --release --no-default-features`.

Some tests run real emulator cores. They build their own tiny test
programs from a few bytes of original code, so no commercial game is
needed. Point them at the cores to run them; without a core its tests pass
without doing anything:

```
OMNIBOY_TEST_CORE=/path/to/mgba_libretro.so \
OMNIBOY_TEST_DS_CORE=/path/to/desmume_libretro.so \
OMNIBOY_TEST_3DS_CORE=/path/to/azahar_libretro.so cargo test
```

One test has the core for the 3D handheld draw with a graphics card that
Omniboy lends it. It runs where `OMNIBOY_TEST_GL` is set as well, on a
system that offers OpenGL 4.3. The build machines have no such graphics
card, so the build workflow gives them Mesa's driver, which draws with
the processor: Ubuntu's own on a virtual screen, and on Windows the
[mesa-dist-win](https://github.com/pal1000/mesa-dist-win) build, whose
`opengl32.dll` and `libgallium_wgl.dll` the test puts beside a copy of the
program when `OMNIBOY_TEST_GL` names the folder they are in. That driver
is for the test only and is in no package.

Copying a cartridge can be tried without a reader or a cartridge. On
Linux, make a pair of connected ports with
`socat -d -d pty,raw,echo=0 pty,raw,echo=0`, stand a pretend reader with a
made-up cartridge on one with
`cargo run --example pretend_reader -- /dev/pts/3`, and point Omniboy at
the other with `--reader /dev/pts/4`.

## How it works

| Part | File | Job |
| --- | --- | --- |
| Core host | `src/retro.rs` | Loads an emulator core through the libretro interface and gives it a screen, sound, buttons and a save file. |
| Game library | `src/library.rs` | Recognises the game file by SHA-1 and by its header. |
| Zipped games | `src/zipped.rs` | Finds the one game in a zip and unpacks it, into memory or, for a core that reads files, into `omniboy-data/unpacked`. |
| Game profiles | `src/profile.rs`, `profiles/` | Per game: which memory values mean "the bedroom PC is on". Data only. |
| Teaching | `src/teach.rs`, `src/picture.rs` | Learns a game's bedroom PC from six moments the player shows, by memory and by picture. |
| Handoff | `src/handoff.rs` | Gives the screen to the real system and notices when the player is back. |
| Typing | `src/typing.rs` | Enters names typed on the real keyboard into the game's naming screen. |
| Program | `src/main.rs`, `src/ui.rs`, `src/audio.rs`, `src/gamepad.rs` | Window, timing, input, menu, sound, controllers. |
| Graphics card | `src/gl.rs` | Lends an OpenGL context to a core that draws with the graphics card, and reads the picture back. |
| Cartridge reader | `src/reader.rs`, `src/cartridge.rs` | Copies a cartridge and its save from a GB Operator into the games folder. Only reads. |
| Trial | `src/trial.rs` | `--try`: starts each game in a program of its own for ten seconds and reports what happened. |
| Time and battery | `src/status.rs` | What a taskbar would tell, where the game fills the screen. |
| Earlier saves | `src/earlier.rs` | Sets a game's save aside once a day before the game is started, keeps the last ten, and puts one back when the player goes back to it. |
| Trouble | `src/trouble.rs` | Says what stopped Omniboy, a crashing emulator core included: in the log, on the terminal, and on Windows in a box when there is no terminal. |
| Icon | `src/icon.rs`, `build.rs` | Omniboy's icon, drawn in code. The window shows it, and on Windows the build puts it into the program file. |

Where this is going: [docs/ROADMAP.md](docs/ROADMAP.md).

## Releasing

The first public release is v1.0, so no tag is pushed before then.
Pushing a tag that starts with `v` (for example `v1.0.0`) makes the build
workflow publish a GitHub release with one zip for each of Windows, Linux
and macOS. Every build makes those zips and checks them, so the tag only
adds the publishing. Each zip holds:

- Omniboy, this guide and Omniboy's two licence files,
- `THIRD-PARTY-LICENCES.txt`: the Rust packages built into the program,
  with their licences, written by `packaging/third-party-licences.py`,
- the `cores` folder: the emulator cores, the licence texts they are under,
  and `ABOUT-THE-CORE.txt`, which names where each core's source code is
  and the exact version in the package,
- an empty `games` folder with a note on what goes in it,
- the account setup for Windows, or the session installer for Linux.

The version number comes from `Cargo.toml`. Set it there before tagging:
the build stops if the tag does not name that version (`v1.0.0`, or `v1.0`
for short, for version 1.0.0).

## Licence

Omniboy's own code is licensed under either the [MIT licence](LICENSE-MIT)
or the [Apache Licence 2.0](LICENSE-APACHE), at your choice.

The emulator cores that release packages include are separate programs
by other authors, loaded when a game starts, each under its own licence:
the mGBA core under the Mozilla Public Licence 2.0, the DeSmuME and Azahar
cores under the GNU General Public Licence, version 2 or later. The
packages carry those licence texts and say where each core's source code
is. The Rust packages Omniboy is built from are under permissive licences
(MIT, Apache 2.0, BSD and similar), listed in each package.
