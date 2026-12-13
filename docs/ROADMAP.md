# Roadmap

Omniboy grows from "a game in front of your desktop" into "a small system
on a drive that turns almost any computer into yours". Near versions are
concrete. Far versions are a direction, not a promise.

Two rules hold for every version:

- **Bring your own.** Games, artwork packs and AI models are supplied by the
  person using Omniboy. The project ships none of them.
- **Your devices only.** Omniboy runs on hardware you own and can already
  start software on. It does not bypass locks or take over anyone else's
  device, and every change it makes to a computer can be undone.

## v0.1: the bedroom PC loop

- [x] Host an emulator core (mGBA) with picture, sound, keyboard and saves.
- [x] Recognise a game file by SHA-1 and header.
- [x] Yellow Version profile: detect the bedroom PC being switched on.
- [x] Hand the screen to the desktop or the login screen and take it back.
- [x] Menu with save and quit, and power off.
- [x] First run on Windows: the bedroom PC loop works.
- [x] Keyboard layout that leaves the letters free, WASD, mouse control.
- [x] Type names on the real keyboard.
- [x] Controller support.
- [x] Red and Blue profiles.
- [x] Windows: one account can sign in to the game in place of a desktop,
      with a way back.
- [x] The bedroom PC asks "Computer or item storage", so the game's own
      storage stays reachable.

## v1.0: the game is the way in

- [x] Gold, Silver and Crystal profiles.
- [x] Type names on the real keyboard in Gold, Silver and Crystal.
- [x] Release workflow: a version tag publishes packages for three systems.
- [x] The clock of Gold, Silver and Crystal keeps running between sessions.
- [x] A game list on the start screen, fed by a `games` folder, and
      "Change game" in the menu. Nothing has to be dragged in, which matters
      when the game is the desktop.
- [x] `--restore-desktop` to undo "Start in the game" from outside.
- [x] Ruby, Sapphire, Emerald, FireRed and LeafGreen profiles (FireRed run
      with a real game, the others not yet).
- Typing names in the Advance games: set aside. The games' own letter grid
  works well with the keys, so this waits until someone asks for it.
- [x] "Teach the PC": the player shows Omniboy the bedroom PC in a game,
      language or revision it has no profile for, and Omniboy learns it.
- [x] Teach the PC also learns what the screen looks like while the PC is
      on, so a game whose memory cannot be seen, or moves about, is still
      recognised (tried with test programs on three cores, not with a real
      game).
- Built-in profiles for other languages of every supported game. These
  need a real dump of each to check against.
- [x] Windows: a guided setup that creates a dedicated Omniboy account whose
      "desktop" is the game, with a way out on Ctrl+Shift+Delete and a
      one-step removal.
- [x] Linux: Omniboy as its own login session, with an installer and
      uninstaller of one file (not yet tried behind a real login screen).
- [x] Reading a cartridge directly through a USB cartridge reader: the R
      key on the start screen, or `omniboy --read-cartridge`, copies the
      Game Boy or Game Boy Color cartridge in an Epilogue GB Operator, and
      its save, into the games folder. Read-only (tried against a pretend
      reader only, not yet with a real one). Omniboy finds the reader
      by itself on Windows, Linux and macOS, and a log says where it
      looked.
- Reading Game Boy Advance cartridges through the reader.
- [x] Games that live elsewhere: a folder dropped on the window, or named
      with `--games`, is listed on the start screen with the folders right
      inside it, and its games stay where they are.
- [x] A library of thousands of games: the list is there at once (six
      thousand games took a second to list and take a fiftieth of that),
      each zip is opened only once, and the list is paged through and
      skipped through by first letter. The picked game's name runs
      through the list when it is too long for it.
- [x] A game kept in a zip plays straight out of it: Game Boy, Color,
      Advance and dual-screen games, one game to a zip. The zip is only
      read.
- [x] One Omniboy at a time plays from a folder, so that a second one
      started by mistake cannot write over the first one's save.
- [x] Release packages that carry what a public release must: the licence
      texts of the emulator cores and where their source code is, the exact
      version of each core, and the licences of the Rust packages Omniboy
      is built from.
- [x] `omniboy --try`: start a game or a folder of games with nobody at
      the controls and report whether each one started, how fast it ran
      and whether picture and sound came out.
- [x] Omniboy says what stopped it: started from inside its zip, a folder
      it may not write in, a fault of its own. On Windows that is a box
      where it used to do nothing (the tests on Windows read it off the
      screen).
- [x] An emulator core that falls over in the middle of a game is named
      before the system ends Omniboy, with the game it was playing. A
      trial of a folder of games goes on with the next game, and a core
      that hangs is given up after two minutes. A game that ended Omniboy
      is not started by itself the next time: the game list is shown.
- [x] A save that cannot be written is told to the player, above the game
      and before the game is left.
- [x] A game that has saved is on the drive within about a second, where
      it could take ten: sent all the way to the drive before it takes
      the old save's place, by a thread of its own, so the game does not
      wait for a slow drive. Asked to end by the system (sign-out, shutdown),
      Omniboy saves and leaves in good order: on Linux and macOS, and on
      Windows, where the system asks through the window (tried by saying
      to the window what the system says, not with a real shutdown). On
      a Mac, Quit in the menu bar (Cmd+Q) ends the program without asking
      its window; the game is saved there too (not tried on a Mac).
- [x] Saves from earlier days: the save as it stood at the first start
      of a day is set aside, for the last ten days it had changed (not
      yet for games of the 3D handheld). **Earlier saves** in the menu
      starts the game again from one of them, and sets aside the save
      that is left behind.
- [x] Sound follows the system when it changes where sound goes
      (headphones in or out), which used to leave the game silent on
      Windows (not yet tried with a real change of device).
- [x] A volume of Omniboy's own in the menu, kept between sessions.
      Where the game is the way into the computer, the keyboard's volume
      keys turn it, since no desktop is there to answer them (seen on a
      virtual screen; no person has heard it yet).
- [x] The time of day and the battery in the menu and on the start
      screen, and a mark over the game while the battery is low: with
      the game filling the screen, no taskbar shows them (the battery on
      Windows and Linux; seen with a pretend battery only).
- [x] Games and folders named in any language and alphabet (tried on the
      Windows build machine with all three packaged cores).
- [x] `omniboy GAME --frames N` plays a game by itself in the window and
      closes: the build machines use it to run the whole program on
      Windows and macOS. With `--keys` it presses keys meanwhile, so the
      menu, the earlier saves and the game list are gone through on a
      real screen at every change.
- The first public release, for Windows, Linux and macOS. Nothing is
  published before v1.0.

## v2.0: the home room

- A hub room of Omniboy's own design: pick an imported game, the desktop, or
  a streaming or web app.
- [x] A second core for dual-screen handhelds: `.nds` games run with both
      screens, the mouse as the pen, and Teach the PC (brought forward at
      Alex's request; not yet tried with a real game). Its 3D pictures
      are drawn on up to four processor cores (a test program with a
      hundred screen-filling shapes a picture ran at 0.42 times full speed
      on one core and 1.27 times on four). The two screens can be put
      side by side from the menu, which makes each larger on a wide
      screen.
- [x] Cores that draw with the graphics card: Omniboy lends them an
      OpenGL context and reads the picture back (tried with the dual-screen
      core's OpenGL mode, `OMNIBOY_DS_OPENGL=1`). Every build runs the
      lending with the 3D handheld's core on Linux and on Windows, with a
      driver that draws with the processor; no real graphics card has
      been tried yet.
- [x] Games for the 3D handheld that followed, on top of that, with the
      Azahar core: they start, with both screens, the pen and the Circle
      Pad (tried with a test program only). Only decrypted dumps of the
      player's own cartridges; no console keys.
- [x] The bedroom PC in those games, through Teach the PC. Their core does
      not show Omniboy the game's memory, so the PC is learned from the
      picture (tried with a test program only).
- [x] A picture that fills small screens: games drawn in 3D are fitted to
      the whole window and smoothed. Pixel-art games keep whole-number
      sizes.
- [x] Games of the 3D handheld are drawn finer on large screens: as many
      whole times the handheld's own size as fit, up to four, or as
      `OMNIBOY_3DS_SCALE` says (tried with a test program on a software
      graphics driver only).
- [x] The 3D handheld's Circle Pad and direction buttons each have their
      own controls: a controller's left stick is the Circle Pad, pushed as
      far as the player pushes it, and its D-pad is the direction buttons;
      on the keyboard the arrows and W A S D are the Circle Pad and I J K L
      the direction buttons (not tried with a real controller or game).

## v3.0: Omniboy on a drive

- A bootable drive: a minimal Linux system whose only interface is Omniboy.
  Plug it into a PC, boot from it, and the computer's installed system stays
  asleep and untouched.
- **The pantry.** The drive keeps the installers of every app it has seen,
  so they can be installed again later with no internet. Online, it updates
  them. It always keeps exactly one previous version of each app and rolls
  back by itself when an update fails to start.
- A bigger drive means more capability: an external hard drive can carry
  large games and run them in place on machines with no free storage.
- Controllers, mice and keyboards work through the drivers in the image:
  ordinary Bluetooth adapters, 2.4 GHz receivers, and Xbox controllers over
  Bluetooth or the Xbox wireless adapter. Nothing is installed on the
  accessories themselves.
- Low power use, a tiled minimal interface, signed automatic updates.
- Honest limit: most televisions cannot boot from USB. The route to a TV is
  a small computer on its HDMI port (a stick PC, a mini PC, a Raspberry Pi)
  started from the Omniboy drive.

## v4.0: packs

- Optional packs dropped into a `packs` folder change how Omniboy looks: a
  pixel-art icon pack fills the interface with sprites, and a creature
  sprite set you already have unlocks a complete-collection theme.
- Packs are data only. Nothing in a pack is ever run. Each pack keeps its
  own licence, and none are distributed with Omniboy.

## v5.0: bring your own AI

- A local language model from a folder on the drive, no internet needed.
- It lives where it belongs in the fiction: on the bedroom PC. It answers
  questions, helps set up the machine, and explains what went wrong.

## v6.0: messages without the internet

- Omniboy devices that can reach each other (same Wi-Fi, a cable, a hotspot)
  find each other and exchange end-to-end encrypted messages.
- Messages wait on a device until the recipient is reachable.

## v7.0: the drive is the network

- A drive carried between two places moves everything that is waiting:
  messages, app updates for the pantry, and knowledge packs such as offline
  encyclopedias and manuals.

## v8.0: shared memory

- Local-first shared notes, maps and notice boards that merge when devices
  meet, with no server.
- The local AI can search what the community has written down.

## v9.0: long range

- Text over low-power long-range radio (LoRa) between places that have no
  other link.

## v10.0: the rebuild kit

- One drive that boots almost any PC into a working machine with games,
  tools, a library, an assistant and a way to talk to other machines, with
  no internet and no subscriptions.
- **Any game you own.** Omniboy grows past one series: import the games
  you already own, including a PC store library such as Steam, and start
  them from the home room. Store-bought PC games keep their own launcher and
  copy protection, so they run through that store's client on the Omniboy
  drive (on Linux, through its compatibility layer) rather than as loose
  copies.
- **A drive with any game.** Build an Omniboy drive that carries a chosen
  game ready to play: a store library folder on the drive for PC games, or
  your own cartridge dump for console games.
- **Any screen.** Play on whatever display is nearby. A screen that takes
  video (HDMI, USB-C display input) shows the game directly from the
  computer running the Omniboy drive. A screen that only has a media USB
  port, such as most car stereos, cannot run or show a PC game by itself:
  the route there is streaming to it from a small computer, which works on
  Android-based units and on units with a video input. A game like GTA V
  still needs a computer strong enough to run it somewhere in the chain.
- **The workshop.** Select any object in any game (the bed in your room, a
  tree, a creature in the overworld, a character) and open it: save it,
  change how it looks or behaves, and keep several versions to switch
  between. Changes are stored as small add-ons beside your game, never
  written into the game file itself.
- **The share space.** An online place to publish and download workshop
  creations. It hosts only what people made themselves: an add-on describes
  changes and carries original artwork, and contains nothing copied from a
  game, so it only works for someone who owns that game.
