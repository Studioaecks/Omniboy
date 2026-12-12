# Omniboy

**Your game is the front door to your computer.**

Omniboy starts a game you own instead of a desktop. You play as usual. When
your character switches on the PC in their bedroom, the game steps aside and
the real computer appears. When you are done, you leave the computer and
land back in the game on the same frame.

Supported so far, in English:

| Games | Bedroom PC | Typing names | Tried with a real game |
| --- | --- | --- | --- |
| Yellow | yes | yes | PC yes, typing not yet |
| Red, Blue | yes | yes | not yet |
| Gold, Silver, Crystal | yes | yes | not yet |
| Ruby, Sapphire, Emerald, FireRed, LeafGreen | yes | no | not yet |

Dual-screen games (`.nds` files: Diamond, Pearl, Platinum, HeartGold,
SoulSilver, Black, White, Black 2, White 2 and any other) run too, with
both screens shown one above the other. The mouse is the pen on the lower
screen. Their bedroom PC is not built in: show it to Omniboy once with
**Teach the PC**, described below. This is new and has not been tried with
a real game yet.

Games for the 3D dual-screen handheld (`.3ds`, `.cci`, `.cxi` files: X, Y,
Omega Ruby, Alpha Sapphire, Sun, Moon, Ultra Sun, Ultra Moon and any other)
start too, drawn with the graphics card, with the picture fitted to the
whole screen. This is the newest part and has only been tried with a small
test program, not with a real game. Two things to know:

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

Any other Game Boy, Color or Advance game runs too, without the PC. More
games follow by adding small profile files, see [profiles](profiles).

> Status: milestone 1, early. The loop works end to end with a real
> emulator core in automated tests, and the bedroom PC loop has been
> confirmed on Windows with a real cartridge dump.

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

Omniboy is an independent project. It is not affiliated with, endorsed by or
sponsored by Nintendo, Game Freak, Creatures or The Pokémon Company. Game
names are used only to say which cartridges Omniboy is compatible with.

## Running it

1. Get Omniboy and unpack it anywhere, including a USB drive. The first
   public release will be v1.0 on the [releases page](../../releases).
   Until then, packages come from the `omniboy-<system>` files attached to
   the latest run of the build workflow under the Actions tab.
2. Make sure the `cores` folder beside the program holds the mGBA core
   (`mgba_libretro.dll` on Windows, `.so` on Linux, `.dylib` on macOS).
   Release packages include it. If you build Omniboy yourself, get the core
   from the libretro project or build it from the mGBA source. Dual-screen
   games use the DeSmuME core (`desmume_libretro`) from the same folder,
   and games for the 3D handheld the Azahar core (`azahar_libretro`). That
   one wants a graphics card with OpenGL 4.3; without it the game is drawn
   by the processor alone, which is slow.
3. Put your game files in the `games` folder beside the program and start
   Omniboy. Pick a game from the list with the arrow keys and Enter. You
   can also drop a game file onto the window from anywhere. Omniboy starts
   the game you played last, and **Change game** in its menu brings the
   list back.

Everything Omniboy writes (settings, saves) goes in an `omniboy-data` folder
beside the program. The clock of games that have one is kept with the save. If a save file sits next to your game file, Omniboy
copies it in on first start and never changes your original.

| Input | Does |
| --- | --- |
| Arrow keys or W A S D | Move (the Circle Pad, in games for the 3D handheld) |
| Enter / Backspace | A (accept) / B (back) |
| X / Y | X / Y, in dual-screen and 3D games |
| Q / E | L / R shoulder buttons |
| Left Shift / Right Shift | Select / Start |
| Esc | Omniboy menu: back to game, save and quit, power off |
| F11 | Fullscreen on or off |
| Left click / right click | A / B |
| Hold left button and drag | Move in the direction you drag |
| Left button on the lower screen | The pen, in dual-screen and 3D games (right click is still B) |
| Controller | Bottom face button is A, right one is B, D-pad or left stick moves, Start and Select as labelled. Start and Select together open the Omniboy menu. |

**Typing names.** When the game asks for a name, type it on the keyboard and
press Enter. Backspace deletes. The game's own letter grid still works with
the arrow keys and Enter. Letter keys and Shift go back to being game
buttons when the naming screen closes.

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

One test runs a real emulator core. It builds its own tiny test game from a
few bytes of original code, so no commercial game is needed. Point it at a
core to run it:

```
OMNIBOY_TEST_CORE=/path/to/mgba_libretro.so cargo test
```

## How it works

| Part | File | Job |
| --- | --- | --- |
| Core host | `src/retro.rs` | Loads an emulator core through the libretro interface and gives it a screen, sound, buttons and a save file. |
| Game library | `src/library.rs` | Recognises the game file by SHA-1 and by its header. |
| Game profiles | `src/profile.rs`, `profiles/` | Per game: which memory values mean "the bedroom PC is on". Data only. |
| Teaching | `src/teach.rs`, `src/picture.rs` | Learns a game's bedroom PC from six moments the player shows, by memory and by picture. |
| Handoff | `src/handoff.rs` | Gives the screen to the real system and notices when the player is back. |
| Typing | `src/typing.rs` | Enters names typed on the real keyboard into the game's naming screen. |
| Program | `src/main.rs`, `src/ui.rs`, `src/audio.rs` | Window, timing, input, menu, sound. |

Where this is going: [docs/ROADMAP.md](docs/ROADMAP.md).

## Releasing

The first public release is v1.0, so no tag is pushed before then.
Pushing a tag that starts with `v` (for example `v1.0.0`) makes the build
workflow publish a GitHub release with one zip for each of Windows, Linux
and macOS, each holding Omniboy and the mGBA core.

## Licence

Omniboy's own code is licensed under either the [MIT licence](LICENSE-MIT)
or the [Apache Licence 2.0](LICENSE-APACHE), at your choice. The mGBA core
that release packages include is a separate work under the Mozilla Public
Licence 2.0.
