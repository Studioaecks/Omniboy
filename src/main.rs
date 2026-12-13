//! The Omniboy program: window, timing, input, and the bedroom PC loop.

// A released Windows build has no console window. Messages go to the log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "reader")]
mod cartridge;
#[cfg(feature = "gamepad")]
mod gamepad;
mod gl;
mod trial;
mod trouble;

use anyhow::{Context as _, Result, bail};
use omniboy::earlier;
use omniboy::handoff::{self, Mode, account};
use omniboy::icon;
use omniboy::library::{self, Match, Platform};
use omniboy::picture::Grid;
use omniboy::profile::{Profile, Watcher};
use omniboy::retro::{self, Core, pad};
use omniboy::status;
use omniboy::teach::{self, Lesson};
use omniboy::typing::Typist;
use omniboy::ui::{self, Canvas, Fit};
use omniboy::zipped;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

/// Where messages are also written, since a windowed program may have no
/// console to print to.
static LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn report_line(line: String) {
    eprintln!("{line}");
    log_line(&line);
}

/// Writes a message to the log only.
fn log_line(line: &str) {
    if let Some(path) = LOG.get()
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        use std::io::Write;
        let _ = writeln!(file, "{line}");
    }
}

macro_rules! report {
    ($($arg:tt)*) => { report_line(format!($($arg)*)) };
}

const HELP: &str = "\
Omniboy

Usage: omniboy [GAME FILE] [OPTIONS]

  GAME FILE            A game you dumped from your own cartridge.
                       Remembered for next time. You can also drop the
                       file onto the Omniboy window, or keep your games
                       in the games folder beside Omniboy and pick
                       one on the start screen.
                       A zip with one game in it works too, except for
                       games of the 3D handheld.
  --games FOLDER       Also list the games in FOLDER on the start screen,
                       and those in the folders right inside it. Can be
                       given more than once. A folder dropped onto the
                       Omniboy window is listed from then on.
  --core PATH          Emulator core to use instead of the bundled one.
  --handoff MODE       What switching on the bedroom PC does:
                         desktop  step aside to this desktop (default)
                         login    go to the computer's login screen
  --windowed           Start in a window instead of fullscreen.
  --session            Run as a whole login session (Linux): fill the
                       screen without a window manager, and sign out
                       when Omniboy closes. Set up by the scripts in the
                       linux folder of the package.
  --restore-desktop    Make this account sign in to its normal desktop
                       again, then exit. Undoes Start in the game.
  --try PATH           Try a game without playing it: start it, let it
                       run for ten seconds of game time, and report
                       whether it started, how fast it ran and whether
                       a picture and sound came out. PATH is a game
                       file or a folder of them, and --try can be given
                       more than once. Saves are not touched. The
                       report is also written to try-report.txt in the
                       omniboy-data folder.
  --frames N           With --try: how many frames to run each game for
                       (600 unless given). With a GAME FILE and no
                       --try: play that many frames in the window with
                       nobody at the controls, then save and close. A
                       check of the window, the sound and the save.
  --keys KEYS          With a GAME FILE and --frames: press these keys
                       meanwhile, one after another, as a check of the
                       menu and the lists. KEYS is one word with commas
                       between the keys: Escape Enter Backspace Up Down
                       Left Right PageUp PageDown Home End. Nothing that
                       reaches beyond Omniboy (power off, sign out, the
                       account's desktop) is done in such a run.
  --read-cartridge     Copy the cartridge in a GB Operator reader, and its
                       save, into the games folder, then exit. For Game
                       Boy and Game Boy Color cartridges. Nothing is ever
                       written to the cartridge. On the start screen the
                       R key does the same.
  --reader PORT        The reader's serial port, when Omniboy does not
                       find it by itself: COM5, /dev/ttyACM0 or
                       /dev/cu.usbmodem1101, for example.
  --cores              List the emulator cores in the cores folder with
                       their versions, then exit.
  --version            Show the version of Omniboy, then exit.
  -h, --help           Show this text.

In an account that starts in the game, Ctrl+Shift+Delete gives the
account its normal desktop back and signs out.

Keys: arrows or WASD move, Enter is A, Backspace is B, left Shift is
Select, right Shift is Start, Esc opens the Omniboy menu, F11 switches
fullscreen. On a naming screen, just type the name and press Enter.
Mouse: left click is A, right click is B, hold left and drag to move.
Dual-screen games: X and Y are X and Y, Q and E are L and R, and the
left mouse button is the pen on the lower screen.
Games for the 3D handheld: arrows and WASD are its stick, and I, J, K
and L are its direction buttons (up, left, down, right).
Controller: bottom face button is A, right one is B, Start and Select as
labelled. Start and Select together open the Omniboy menu. In games for
the 3D handheld the left stick is its stick, as far as you push it, and
the D-pad is its direction buttons.
";

/// Frames of fade before the screen is handed over, and after it returns.
const FADE_FRAMES: u32 = 30;
/// The presses that close a message the game is still printing. No frames
/// are emulated while Omniboy's choice box is open, so the message has only
/// just begun. Holding the button makes these games print at full speed
/// whatever the text speed setting. Letting go and pressing once more then
/// closes the finished message.
fn close_message(button: u16) -> VecDeque<(u16, u32)> {
    VecDeque::from([(button, 45), (0, 10), (button, 6)])
}

/// The battery save is written to disk this often while playing, when it
/// has changed and was not written sooner.
const AUTOSAVE_FRAMES: u32 = 600;

/// The battery save is looked at this often, to see whether the game has
/// just saved.
const SAVE_LOOK_FRAMES: u32 = 30;

/// The four direction buttons, as `pad` bits.
const DIRECTIONS: u16 = 1 << pad::UP | 1 << pad::DOWN | 1 << pad::LEFT | 1 << pad::RIGHT;

/// Where the stick of the 3D handheld is pushed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stick {
    /// All the way towards these directions, as `pad` bits. None of them
    /// lets it go.
    Towards(u16),
    /// Part of the way: right and up are positive, 1.0 is all the way.
    At(f32, f32),
}

/// Shares what points somewhere between the stick and the direction
/// buttons of the 3D handheld. `buttons` is everything held, `cross` the
/// controllers' own direction buttons, and `tilt` a controller's stick
/// when it is pushed. Returns the stick and the direction buttons to press.
fn circle_pad(buttons: u16, cross: u16, tilt: Option<(f32, f32)>) -> (Stick, u16) {
    let pointing = buttons & DIRECTIONS;
    let cross = pointing & cross;
    match tilt {
        Some((x, y)) => (Stick::At(x, y), cross),
        None => (Stick::Towards(pointing & !cross), cross),
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Config {
    game: Option<PathBuf>,
    handoff: Option<String>,
    /// Games played lately, newest first.
    #[serde(default)]
    recent: Vec<PathBuf>,
    /// The serial port of the cartridge reader, when it has to be named.
    reader: Option<PathBuf>,
    /// More folders whose games are listed on the start screen.
    #[serde(default)]
    folders: Vec<PathBuf>,
    /// Omniboy's own volume, from 0 (silent) to 10 (as loud as the system
    /// is set). Not there until the player has changed it.
    volume: Option<u8>,
    /// The two screens of a dual-screen game are drawn side by side, not
    /// one above the other. Not there until the player has chosen.
    side_by_side: Option<bool>,
}

/// The loudest step of the volume, also without sound built in.
#[cfg(feature = "audio")]
const LOUDEST: u8 = audio::LOUDEST;
#[cfg(not(feature = "audio"))]
const LOUDEST: u8 = 10;

impl Config {
    /// The step the volume is at.
    fn volume(&self) -> u8 {
        self.volume.unwrap_or(LOUDEST).min(LOUDEST)
    }
}

/// The volume one step up or down from `step`, within what there is.
fn turned(step: u8, up: bool) -> u8 {
    if up {
        step.saturating_add(1).min(LOUDEST)
    } else {
        step.min(LOUDEST).saturating_sub(1)
    }
}

/// For how many frames the volume is shown over the game after one of the
/// keyboard's volume keys was pressed.
const VOLUME_SHOWN: u32 = 90;

/// After how many frames the battery is looked at again: ten seconds.
const BATTERY_LOOK: u32 = 600;

/// The time of day and, on a computer with a battery, how full it is:
/// what a taskbar would show, for the menu and the start screen.
fn time_and_battery(clock: &str, battery: Option<status::Battery>) -> String {
    match battery {
        Some(battery) => format!("{clock}   {}", battery.words()),
        None => clock.to_string(),
    }
}

/// The start screen's words when there is no game to list. Each fits the
/// window Omniboy opens with `--windowed`, 40 letters wide.
const NO_GAMES: [&str; 3] = [
    "Drop your game file onto this window",
    "or put it in Omniboy's games folder",
    "Play a copy of your own cartridge",
];

/// Said above a game whose save cannot be written, over the reason.
const SAVE_TROUBLE: &str = "The game cannot be saved here";

/// How many played games are remembered.
const RECENT_GAMES: usize = 12;
/// Rows of the game list that fit on the start screen.
const LIST_ROWS: usize = 8;
/// The most letters of a game's name the list shows, where the window
/// has room for them.
const LIST_WIDTH: usize = 40;
/// The file in the data folder that says which zips hold a game.
const ZIPS_KNOWN: &str = "zips.txt";

/// The game files in a folder and in the folders right inside it, so a
/// folder with one folder for each game or each system is taken whole.
/// `zips` is what is known of the zips from before.
///
/// A library can hold thousands of games, on a slow drive: each file is
/// asked about once, and what the folder itself says is used where it
/// says enough.
fn games_in(folder: &Path, zips: &mut zipped::Known) -> Vec<PathBuf> {
    /// One thing a folder holds. A link counts as what it leads to.
    struct Held {
        path: PathBuf,
        is_dir: bool,
        is_file: bool,
        /// What the folder itself says about it, when that is about the
        /// thing itself and not about a link to it.
        entry: Option<std::fs::DirEntry>,
    }
    let inside = |folder: &Path| -> Vec<Held> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                match entry.file_type() {
                    Ok(kind) if !kind.is_symlink() => Held {
                        path,
                        is_dir: kind.is_dir(),
                        is_file: kind.is_file(),
                        entry: Some(entry),
                    },
                    _ => Held {
                        is_dir: path.is_dir(),
                        is_file: path.is_file(),
                        path,
                        entry: None,
                    },
                }
            })
            .collect()
    };
    let mut is_game = |held: &Held| {
        held.is_file
            && held
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .is_some_and(|e| {
                    matches!(e.as_str(), "gb" | "gbc" | "sgb" | "gba" | "nds")
                        || library::EXTENSIONS_3D.contains(&e.as_str())
                        // A zip counts when there is a game in it.
                        || (e == "zip" && {
                            let about = match &held.entry {
                                Some(entry) => entry.metadata().ok(),
                                None => std::fs::metadata(&held.path).ok(),
                            };
                            zips.holds_a_game(&held.path, about.as_ref())
                        })
                })
    };
    let mut games = Vec::new();
    for held in inside(folder) {
        if held.is_dir {
            games.extend(
                inside(&held.path)
                    .into_iter()
                    .filter(|held| is_game(held))
                    .map(|held| held.path),
            );
        } else if is_game(&held) {
            games.push(held.path);
        }
    }
    games
}

/// The games to offer on the start screen: every game file in `folders`,
/// which begin with the `games` folder beside Omniboy, by name, then games
/// played lately from elsewhere.
fn list_games(folders: &[PathBuf], recent: &[PathBuf]) -> Vec<PathBuf> {
    list_games_knowing(folders, recent, &mut zipped::Known::default())
}

/// The same, with what is known of the zips from before.
fn list_games_knowing(
    folders: &[PathBuf],
    recent: &[PathBuf],
    zips: &mut zipped::Known,
) -> Vec<PathBuf> {
    let mut games: Vec<PathBuf> = Vec::new();
    let mut listed = std::collections::HashSet::new();
    for folder in folders {
        for game in games_in(folder, zips) {
            if listed.insert(game.clone()) {
                games.push(game);
            }
        }
    }
    games.sort_by_cached_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    for p in recent {
        if !listed.contains(p) && p.is_file() {
            listed.insert(p.clone());
            games.push(p.clone());
        }
    }
    games
}

/// Where the list goes when the player skips to another first letter:
/// forward to the first game that begins with another letter than the
/// picked one, back to the first game of the picked one's letter, or of
/// the letter before when the picked game is that already. `letters` are
/// the first letters of the games as listed.
fn skip_a_letter(letters: &[Option<char>], pick: usize, forward: bool) -> usize {
    let Some(&at) = letters.get(pick) else {
        return pick;
    };
    if forward {
        return (pick..letters.len())
            .find(|&i| letters[i] != at)
            .unwrap_or(letters.len() - 1);
    }
    let first_of = |i: usize| {
        (0..=i)
            .rev()
            .take_while(|&j| letters[j] == letters[i])
            .last()
            .unwrap_or(i)
    };
    match first_of(pick) {
        0 => 0,
        first if first == pick => first_of(pick - 1),
        first => first,
    }
}

/// The first letter of a game's name, for skipping by letter.
fn first_letter(game: &Path) -> Option<char> {
    let name = game.file_name()?.to_string_lossy();
    name.chars().next().and_then(|c| c.to_lowercase().next())
}

struct Options {
    game: Option<PathBuf>,
    core: Option<PathBuf>,
    handoff: Option<Mode>,
    windowed: bool,
    /// Omniboy is the whole login session, with nothing else running.
    session: bool,
    /// Games, or folders of games, to try without playing them.
    try_games: Vec<PathBuf>,
    /// One game to try in this very program. A trial starts Omniboy once
    /// more for each game with this, so that a core that falls over takes
    /// only its own game with it.
    try_here: Option<PathBuf>,
    /// How many frames each of them runs for.
    frames: Option<u32>,
    /// Keys to press meanwhile in a run with nobody at the controls.
    keys: Vec<KeyCode>,
    /// Copy the cartridge in the reader into the games folder and exit.
    read_cartridge: bool,
    /// The reader's serial port, when the player names it.
    reader: Option<PathBuf>,
    /// More folders whose games are listed, for this run.
    game_folders: Vec<PathBuf>,
}

fn parse_args() -> Result<Option<Options>> {
    let mut o = Options {
        game: None,
        core: None,
        handoff: None,
        windowed: false,
        session: false,
        try_games: Vec::new(),
        try_here: None,
        frames: None,
        keys: Vec::new(),
        read_cartridge: false,
        reader: None,
        game_folders: Vec::new(),
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h") | Some("--help") => return Ok(None),
            Some("--windowed") => o.windowed = true,
            Some("--session") => o.session = true,
            Some("--restore-desktop") => {
                if !account::SUPPORTED {
                    bail!("this system has no \"Start in the game\" setting to undo");
                }
                account::restore().context("could not change the setting")?;
                println!("Done. Sign out and in again for the normal desktop.");
                std::process::exit(0);
            }
            Some("--cores") => {
                print!("{}", core_list(&program_dir()?.join("cores")));
                std::process::exit(0);
            }
            Some("--version") => {
                println!("Omniboy {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            Some("--try") => o.try_games.push(
                args.next()
                    .context("--try needs a game or a folder")?
                    .into(),
            ),
            // Not in the help: Omniboy says this to itself.
            Some("--try-here") => {
                o.try_here = Some(args.next().context("--try-here needs a game")?.into())
            }
            Some("--frames") => {
                let value = args.next().context("--frames needs a number")?;
                let frames = value.to_string_lossy().parse::<u32>().ok();
                o.frames = Some(
                    frames
                        .filter(|&n| n > 0)
                        .context("--frames needs a number above zero")?,
                );
            }
            Some("--keys") => {
                let value = args.next().context("--keys needs the keys to press")?;
                o.keys = keys_named(&value.to_string_lossy())?;
            }
            Some("--games") => o
                .game_folders
                .push(args.next().context("--games needs a folder")?.into()),
            Some("--read-cartridge") => o.read_cartridge = true,
            Some("--reader") => {
                o.reader = Some(args.next().context("--reader needs a port")?.into())
            }
            Some("--core") => o.core = Some(args.next().context("--core needs a path")?.into()),
            Some("--handoff") => {
                let value = args.next().context("--handoff needs desktop or login")?;
                let value = value.to_string_lossy();
                o.handoff = Some(
                    Mode::parse(&value).with_context(|| format!("unknown handoff mode {value}"))?,
                );
            }
            Some(s) if s.starts_with("--") => bail!("unknown option {s}"),
            _ => o.game = Some(arg.into()),
        }
    }
    let by_itself = o.frames.is_some() && o.game.is_some() && o.try_games.is_empty();
    if !o.keys.is_empty() && !by_itself {
        bail!("--keys goes with a game file and --frames");
    }
    Ok(Some(o))
}

/// The keys `--keys` names, in the order they are to be pressed.
fn keys_named(names: &str) -> Result<Vec<KeyCode>> {
    names
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .filter(|name| !name.is_empty())
        .map(|name| {
            Ok(match name.to_ascii_lowercase().as_str() {
                "escape" | "esc" => KeyCode::Escape,
                "enter" => KeyCode::Enter,
                "backspace" => KeyCode::Backspace,
                "up" => KeyCode::ArrowUp,
                "down" => KeyCode::ArrowDown,
                "left" => KeyCode::ArrowLeft,
                "right" => KeyCode::ArrowRight,
                "pageup" => KeyCode::PageUp,
                "pagedown" => KeyCode::PageDown,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                _ => bail!("--keys does not know the key {name}"),
            })
        })
        .collect()
}

/// Keys Omniboy presses by itself in a run with nobody at the controls
/// (`--frames` with `--keys`): how the build machines go through the menu
/// and the lists on a real screen.
struct Script {
    keys: VecDeque<KeyCode>,
    /// Frames to let pass before the next key.
    wait: u32,
    /// The key that is down right now.
    held: Option<KeyCode>,
    /// Frames spent outside the game since the last key.
    outside: u32,
}

impl Script {
    /// The first key is pressed a second after the start.
    const BEGINS: u32 = 60;
    /// From one key to the next.
    const PAUSE: u32 = 10;
    /// So long may the keys leave Omniboy outside the game, where the
    /// run cannot come to its end, before it is given up: ten seconds.
    const PATIENCE: u32 = 600;

    fn of(keys: &[KeyCode]) -> Option<Script> {
        (!keys.is_empty()).then(|| Script {
            keys: keys.iter().copied().collect(),
            wait: Script::BEGINS,
            held: None,
            outside: 0,
        })
    }

    /// What to do this frame.
    fn step(&mut self, in_game: bool) -> Step {
        if let Some(code) = self.held.take() {
            return Step::Release(code);
        }
        if self.wait > 0 {
            self.wait -= 1;
            return Step::Nothing;
        }
        if let Some(code) = self.keys.pop_front() {
            self.held = Some(code);
            self.wait = Script::PAUSE;
            self.outside = 0;
            return Step::Press(code);
        }
        self.outside = if in_game { 0 } else { self.outside + 1 };
        if self.outside > Script::PATIENCE {
            Step::GiveUp
        } else {
            Step::Nothing
        }
    }
}

/// One frame's worth of a script of keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Nothing,
    Press(KeyCode),
    Release(KeyCode),
    /// The keys are all pressed and have left Omniboy outside the game.
    GiveUp,
}

/// Whether an entry of the menu may be carried out with nobody at the
/// controls. Those that reach beyond Omniboy may not: a run by itself
/// must never power off the computer it is checking, sign its person
/// out, or change what their account signs in to.
fn done_unattended(item: Item) -> bool {
    !matches!(
        item,
        Item::SignOut | Item::PowerOff | Item::BecomeDesktop | Item::RestoreDesktop
    )
}

/// The folder the program file is in.
fn program_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .parent()
        .context("the program has no folder")?
        .to_path_buf())
}

/// One line for each emulator core in `folder`: its file name, and the
/// name and version the core gives itself. A core that does not load is
/// listed with the reason.
fn core_list(folder: &Path) -> String {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| {
            p.file_stem()
                .is_some_and(|n| n.to_string_lossy().ends_with("_libretro"))
                && p.extension()
                    .is_some_and(|e| ["dll", "so", "dylib"].iter().any(|x| e == *x))
        })
        .collect();
    files.sort();
    let mut text = String::new();
    for file in &files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        match retro::describe(file) {
            Ok(what) => text.push_str(&format!("{name}: {}\n", what.trim())),
            Err(e) => text.push_str(&format!("{name}: could not be loaded ({e})\n")),
        }
    }
    if files.is_empty() {
        text.push_str(&format!("no emulator cores in {}\n", folder.display()));
    }
    text
}

/// Omniboy keeps everything it writes in one folder beside the program, so
/// the whole thing can live on a USB drive.
struct Places {
    program_dir: PathBuf,
    data: PathBuf,
    /// Where the player can keep game files for the start screen's list.
    games: PathBuf,
}

impl Places {
    fn find() -> Result<Places> {
        let program_dir = program_dir()?;
        if trouble::inside_its_archive(&program_dir) {
            bail!(
                "Omniboy was started from inside the zip file it came in. There it has no \
                 cores to play games with and nowhere to keep your saves.\n\nUnpack the whole \
                 zip first (on Windows: right-click it and choose Extract All), then start \
                 Omniboy from the unpacked folder."
            );
        }
        let data = program_dir.join("omniboy-data");
        std::fs::create_dir_all(data.join("saves")).with_context(|| {
            format!(
                "Omniboy keeps saves and settings in a folder called omniboy-data beside the \
                 program, and could not make it in {}.\n\nMove the whole Omniboy folder to a \
                 place you may write to, such as your Documents folder, and start it there.\n\n\
                 What the system said",
                program_dir.display()
            )
        })?;
        let games = program_dir.join("games");
        // Best effort: the list also works from games played before.
        let _ = std::fs::create_dir_all(&games);
        Ok(Places {
            program_dir,
            data,
            games,
        })
    }

    fn config_file(&self) -> PathBuf {
        self.data.join("config.toml")
    }

    /// The settings, and what to tell the player when the settings file
    /// was there but could not be used. Such a file is set aside under
    /// another name: the next change of a setting writes a fresh file, and
    /// would otherwise write over whatever the player had put in this one.
    fn load_config(&self) -> (Config, Option<String>) {
        let file = self.config_file();
        let problem = match std::fs::read_to_string(&file) {
            Ok(text) => match toml::from_str(&text) {
                Ok(config) => return (config, None),
                Err(e) => match e.span() {
                    Some(at) => format!(
                        "line {}",
                        text[..at.start.min(text.len())].matches('\n').count() + 1
                    ),
                    None => "it is not a settings file".into(),
                },
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Config::default(), None);
            }
            Err(e) => e.to_string(),
        };
        const ASIDE: &str = "config-unreadable.toml";
        let note = match std::fs::rename(&file, file.with_file_name(ASIDE)) {
            Ok(()) => format!(
                "Settings file not understood ({problem}): kept as {ASIDE}, usual settings used."
            ),
            Err(_) => {
                format!("Settings file not understood ({problem}): the usual settings are used.")
            }
        };
        (Config::default(), Some(note))
    }

    /// Keeps the settings. They are written beside the settings file and
    /// put in its place whole, so that a computer switched off in the
    /// middle leaves the old settings and not half of the new: a file
    /// cut short would be set aside at the next start, and with it the
    /// folders of games and the game played last.
    fn save_config(&self, config: &Config) {
        let Ok(text) = toml::to_string(config) else {
            return;
        };
        let file = self.config_file();
        let beside = file.with_extension("toml.tmp");
        let whole = (|| {
            use std::io::Write;
            let mut new = std::fs::File::create(&beside)?;
            new.write_all(text.as_bytes())?;
            // On the drive before it takes the old file's place: a file
            // only in the system's memory can come back empty.
            to_the_drive(&new)?;
            drop(new);
            patiently(|| std::fs::rename(&beside, &file))
        })();
        if whole.is_err() {
            // The old way, where a file cannot be put in another's place.
            let _ = std::fs::remove_file(&beside);
            let _ = std::fs::write(&file, text);
        }
    }

    /// Finds the core called `name`. `--core` and the environment variable
    /// `env` each name a core file to use instead.
    fn find_core(&self, name: &str, env: &str, chosen: Option<&Path>) -> Result<PathBuf> {
        if let Some(p) = chosen {
            return Ok(p.to_path_buf());
        }
        if let Some(p) = std::env::var_os(env) {
            return Ok(p.into());
        }
        let file = retro::core_file_name(name);
        let places = [
            self.program_dir.join("cores"),
            self.data.join("cores"),
            self.program_dir.clone(),
        ];
        places
            .iter()
            .map(|dir| dir.join(&file))
            .find(|p| p.exists())
            .with_context(|| format!("{file} was not found in the cores folder beside Omniboy"))
    }
}

/// Gives the keyboard to the window on an X server that has no window
/// manager to do it. Failures are harmless: the next frame tries again.
#[cfg(target_os = "linux")]
fn take_keyboard(window: &Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, InputFocus};
    let id = match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
        Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
        _ => return,
    };
    if let Ok((conn, _)) = x11rb::connect(None) {
        let _ = conn.set_input_focus(InputFocus::POINTER_ROOT, id, x11rb::CURRENT_TIME);
        let _ = conn.flush();
    }
}

#[cfg(not(target_os = "linux"))]
fn take_keyboard(window: &Window) {
    window.focus_window();
}

/// Whether this Omniboy has its data folder to itself.
///
/// One Omniboy at a time plays from a data folder. Two would each hold a
/// save in memory and write over the other's: the one left minimised
/// behind the desktop, say, and a second one started because the first
/// seemed gone.
enum Claim {
    /// It has, for as long as this file is kept open. The system lets go
    /// of the claim when Omniboy ends, however it ends. The file is only
    /// held, never read.
    Ours(#[allow(dead_code)] std::fs::File),
    /// Another Omniboy is playing from the folder.
    Taken,
    /// The folder cannot be claimed: a drive that cannot be written to,
    /// or one that knows no claims. Omniboy runs unguarded rather than
    /// not at all.
    Unknown,
}

/// Claims the data folder for this Omniboy, if no other has it.
fn claim(data: &Path) -> Claim {
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("in-use"));
    match file.as_ref().map(|file| file.try_lock()) {
        Ok(Ok(())) => file.map_or(Claim::Unknown, Claim::Ours),
        Ok(Err(std::fs::TryLockError::WouldBlock)) => Claim::Taken,
        _ => Claim::Unknown,
    }
}

/// The OpenGL version the core for the 3D handheld needs before it draws
/// with the graphics card.
const GL_FOR_3D: (u32, u32) = (4, 3);

/// Why the core for the 3D handheld draws by itself although a graphics
/// card was on offer: the card, in its driver's own words, and the
/// OpenGL version it came with.
fn why_not_the_card(card: &str, version: (u32, u32)) -> String {
    let card = if card.is_empty() {
        "the graphics driver"
    } else {
        card
    };
    let (major, minor) = version;
    if major == 0 {
        format!(
            "{card} did not say which OpenGL it offers, and the core needs {}.{}",
            GL_FOR_3D.0, GL_FOR_3D.1
        )
    } else if version < GL_FOR_3D {
        format!(
            "{card} offers OpenGL {major}.{minor}, and the core needs {}.{}",
            GL_FOR_3D.0, GL_FOR_3D.1
        )
    } else {
        format!("the core did not take {card} (OpenGL {major}.{minor})")
    }
}

/// Whether a save can be written in `saves`, found out by writing a small
/// file there and taking it away again. A game of a core that keeps its
/// own saves never passes one through Omniboy's hands, so this is the only
/// way to know before the player's progress is lost.
fn can_keep_saves(saves: &Path) -> std::io::Result<()> {
    let probe = saves.join("can-write.tmp");
    std::fs::write(&probe, [0u8; 4096])?;
    // Writing it was the answer. Another program may be looking at the
    // new file for a moment, and one left behind does no harm.
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Writes a game's save so that neither a crash nor a power cut can leave
/// half of one. The new save is written beside the old one and sent all
/// the way to the drive (not left in the system's memory, where it can
/// wait for seconds) before it takes the old one's place; the old one is
/// kept once as `.bak`.
fn write_whole(path: &Path, save: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("sav.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(save)?;
    to_the_drive(&file)?;
    drop(file);
    if path.exists() {
        patiently(|| std::fs::copy(path, path.with_extension("sav.bak")))?;
    }
    patiently(|| std::fs::rename(&tmp, path))?;
    // The new name has to reach the drive as well. Should it not, the
    // drive holds the old save, whole.
    #[cfg(unix)]
    let named = path.parent().map(std::fs::File::open);
    #[cfg(not(unix))]
    let named = Some(std::fs::OpenOptions::new().write(true).open(path));
    if let Some(Ok(named)) = named {
        let _ = to_the_drive(&named);
    }
    Ok(())
}

/// Does `step`, and where Windows says that another program holds the
/// file, again a few times over the next half second. Programs that look
/// at every new file (virus scanners, the ones that copy a folder to
/// another computer) hold one for a moment just after it was written,
/// and a save must not be called unwritten for that.
fn patiently<T>(step: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    // Access denied, sharing violation, lock violation.
    again_while(step, |e| {
        cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33))
    })
}

/// Does `step` again, with growing pauses, for as long as it fails in a
/// way that `passes`; the sixth answer stands.
fn again_while<T>(
    mut step: impl FnMut() -> std::io::Result<T>,
    passes: impl Fn(&std::io::Error) -> bool,
) -> std::io::Result<T> {
    for pause in [20, 40, 80, 160, 320] {
        match step() {
            Err(e) if passes(&e) => std::thread::sleep(Duration::from_millis(pause)),
            done => return done,
        }
    }
    step()
}

/// Has the system send what was written to `file` to the drive now. A
/// drive that has no such thing to offer is taken at its word; one that
/// fails at it (it is full, it is gone) has not kept the file.
fn to_the_drive(file: &std::fs::File) -> std::io::Result<()> {
    use std::io::ErrorKind::{InvalidInput, Unsupported};
    match file.sync_all() {
        Err(e) if matches!(e.kind(), InvalidInput | Unsupported) => Ok(()),
        done => done,
    }
}

/// A save on its way to the drive while the game goes on. Sending it all
/// the way there can take a drive a moment, long enough to be heard as a
/// gap in the sound, so a thread of its own does the waiting.
struct Writing {
    save: Vec<u8>,
    thread: Option<std::thread::JoinHandle<std::io::Result<()>>>,
}

impl Writing {
    fn begin(path: PathBuf, save: Vec<u8>) -> Writing {
        let bytes = save.clone();
        let thread = std::thread::spawn(move || write_whole(&path, &bytes));
        Writing {
            save,
            thread: Some(thread),
        }
    }

    fn is_done(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// Waits for it: the save, and how writing it went.
    fn end(mut self) -> (Vec<u8>, std::io::Result<()>) {
        let went = match self.thread.take().map(|t| t.join()) {
            Some(Ok(went)) => went,
            _ => Err(std::io::Error::other("the save was not written")),
        };
        (std::mem::take(&mut self.save), went)
    }
}

impl Drop for Writing {
    /// Nothing else reads or writes the save while this one is written.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A reason from the system in the fewest words: without the number it
/// ends with.
fn plainly(reason: &std::io::Error) -> String {
    let words = reason.to_string();
    let words = words.split(" (os error").next().unwrap_or_default();
    words.trim_end_matches('.').to_string()
}

/// What Omniboy knows about a save of the running game that cannot be
/// written, and what it has said about it.
#[derive(Default)]
struct Unsaved {
    /// Why the save cannot be written, for as long as that is so. Shown
    /// above the game.
    reason: Option<String>,
    /// The way of leaving the game that was held back because of it.
    /// Chosen once more, it leaves without saving.
    held: Option<Item>,
}

impl Unsaved {
    /// A game has just started, and its saves folder was asked whether it
    /// takes a file: the warning comes before the first minute is played,
    /// not after the last.
    fn at_start(folder: std::io::Result<()>) -> Unsaved {
        let mut unsaved = Unsaved::default();
        unsaved.record(folder);
        unsaved
    }

    /// Takes in how a try at saving went: the game's save written, nothing
    /// new to write, or the system's refusal. With nothing new to write, a
    /// folder that refused before is asked again through `folder_takes`,
    /// so that the warning goes when the trouble does. True means the game
    /// holds nothing unwritten.
    fn after(
        &mut self,
        tried: std::io::Result<bool>,
        folder_takes: impl FnOnce() -> std::io::Result<()>,
    ) -> bool {
        let safe = tried.is_ok();
        self.record(match tried {
            Ok(true) => Ok(()),
            Ok(false) if self.reason.is_some() => folder_takes(),
            Ok(false) => Ok(()),
            Err(e) => Err(e),
        });
        safe
    }

    /// Keeps the reason a save was refused, or forgets it once one is
    /// taken.
    fn record(&mut self, kept: std::io::Result<()>) {
        match kept {
            Ok(()) => self.reason = None,
            Err(e) => {
                let reason = plainly(&e);
                // Once, not every ten seconds for as long as it lasts.
                if self.reason.as_ref() != Some(&reason) {
                    report!("the game's save cannot be written: {e}");
                }
                self.reason = Some(reason);
            }
        }
    }

    /// Asked when the player leaves the game by `by`, after a try at
    /// saving that left the game `safe` or not. The first time an unsaved
    /// game is left, the answer is the words that hold the player back.
    /// The same way of leaving chosen again goes through.
    fn leave(&mut self, safe: bool, by: Item) -> Result<(), String> {
        if safe || self.held == Some(by) {
            self.held = None;
            return Ok(());
        }
        self.held = Some(by);
        Err(format!(
            "Not saved: {}. Choose it again to leave without saving.",
            self.reason.as_deref().unwrap_or("the save was not written")
        ))
    }
}

/// One look at a game's save, `now`: true when it differs from the save
/// `on_drive` and is the same as at the look before, kept in `seen`. A
/// game writes its save over several frames, and a save caught half
/// written is no save, so the first look at a change only remembers it.
fn settled(now: &[u8], on_drive: &[u8], seen: &mut Vec<u8>) -> bool {
    if now.is_empty() || now == on_drive {
        seen.clear();
        return false;
    }
    if now == seen.as_slice() {
        return true;
    }
    seen.clear();
    seen.extend_from_slice(now);
    false
}

/// The file in the data folder that names the game being started. It is
/// there from the moment a game is handed to its core until the game has
/// run for a while or was left in good order. Found at the next start, it
/// says that this game ended Omniboy: by a core that fell over, or one
/// that hung until the player gave up.
const STARTING: &str = "starting.txt";

/// A game that has run this many frames has got going.
const GOT_GOING: u32 = 600;

/// Notes that `game` is about to be started.
fn note_starting(data: &Path, game: &Path) {
    let _ = std::fs::write(data.join(STARTING), game.to_string_lossy().as_bytes());
}

/// The game got going, or was left in good order.
fn started_well(data: &Path) {
    let _ = std::fs::remove_file(data.join(STARTING));
}

/// The game that was being started when Omniboy last ended without
/// getting it going, if there is one.
fn never_got_going(data: &Path) -> Option<PathBuf> {
    let game = std::fs::read_to_string(data.join(STARTING)).ok()?;
    (!game.trim().is_empty()).then(|| PathBuf::from(game.trim()))
}

/// What the start screen says about a game that was not started by
/// itself because it ended Omniboy the last time.
fn not_started_words(game: &Path) -> String {
    let name = game
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!(
        "{} did not get going last time, so it was not started. Enter tries it again.",
        fit(&name, 30)
    )
}

/// Brings in the save that sits beside the game, the first time the game
/// is played, and returns where Omniboy keeps the game's save. Omniboy
/// works on its copy: the player's own save file is never changed.
///
/// The dual-screen core keeps its saves by itself, in a file ending in
/// `.dsv` that is named after the game. When it has none it takes in a
/// `.sav` of that name from the saves folder, so either kind beside the
/// game is copied there for it, and nothing is once it has a save.
fn bring_save(game: &Path, saves: &Path, dual: bool) -> std::io::Result<PathBuf> {
    let stem = game.file_stem().unwrap_or_default().to_string_lossy();
    let ours = |ending: &str| saves.join(format!("{stem}.{ending}"));
    let endings: &[&str] = if dual { &["dsv", "sav"] } else { &["sav"] };
    if !ours(endings[0]).exists() {
        for ending in endings {
            let beside = game.with_extension(ending);
            if beside.is_file() && !ours(ending).exists() {
                std::fs::create_dir_all(saves)?;
                std::fs::copy(&beside, ours(ending))?;
                break;
            }
        }
    }
    Ok(ours("sav"))
}

/// A game that is loaded and running.
struct Session {
    core: Core,
    profile: Option<Profile>,
    watcher: Watcher,
    typist: Typist,
    save_path: PathBuf,
    saved: Vec<u8>,
    /// The game's save as it was at the last look, while it differs from
    /// what is on the drive.
    seen: Vec<u8>,
    /// A save on its way to the drive beside the game.
    writing: Option<Writing>,
    /// The core file that runs it.
    core_file: PathBuf,
    /// One line about the game, shown in the menu.
    label: String,
    info: library::RomInfo,
    /// True unless a built-in profile fits this exact game: the player
    /// can then show Omniboy where the PC is.
    teachable: bool,
    /// Last, so that it is let go after the core has been closed: a crash
    /// is told as this game's for as long as its core runs.
    _playing: trouble::Playing,
}

impl Session {
    fn start(
        game: &Path,
        places: &Places,
        core_override: Option<&Path>,
        lend_gl: &mut dyn FnMut() -> Option<Box<dyn retro::GlHost>>,
    ) -> Result<Session> {
        // A game kept in a zip is played out of it. What it is called
        // inside the zip says what kind of game it is.
        let inside = if zipped::is_zip(game) {
            Some(zipped::game_inside(game)?)
        } else {
            None
        };
        let rom = match &inside {
            Some(inside) => zipped::read(game, inside)?,
            None => library::read_game(game)
                .with_context(|| format!("could not read {}", game.display()))?,
        };
        let named = inside.as_ref().map(|inside| PathBuf::from(&inside.name));
        let info = library::identify(&rom, Some(named.as_deref().unwrap_or(game)));
        if info.platform == Platform::Unknown {
            bail!("that does not look like a game Omniboy can play");
        }
        if info.locked {
            bail!(
                "This copy of the game is still encrypted. Make a decrypted copy \
                 on your own console, then try again."
            );
        }
        let mut profiles = Profile::built_in();
        let built_in = profiles.len();
        profiles.extend(learned_profiles(&places.data.join("profiles")));
        let found = library::find_profile(&info, &profiles);
        // Any game can be taught, by its memory, its picture or both.
        let teachable = !matches!(&found, Some((p, Match::Exact))
            if profiles[..built_in].iter().any(|b| b.id == p.id));
        let label = match &found {
            Some((p, Match::Exact)) => p.label.clone(),
            Some((p, Match::TitleOnly)) => format!("{} (unverified)", p.label),
            None => format!(
                "{} (no PC yet)",
                info.title.clone().unwrap_or_else(|| "Unknown game".into())
            ),
        };
        let profile = found.map(|(p, _)| p.clone());

        let dual = info.platform == Platform::DualScreen;
        let three_d = info.platform == Platform::DualScreen3D;
        let core_path = if dual {
            places.find_core("desmume", "OMNIBOY_DS_CORE", core_override)?
        } else if three_d {
            places.find_core("azahar", "OMNIBOY_3DS_CORE", core_override)?
        } else {
            places.find_core("mgba", "OMNIBOY_CORE", core_override)?
        };
        // The dual-screen core can draw with the graphics card when asked
        // to. It is off unless OMNIBOY_DS_OPENGL is set, while this is new.
        // The core for the 3D handheld always draws with it when it can,
        // and by itself, slowly, when it cannot.
        let gl = if three_d || (dual && retro::ds_opengl_wanted()) {
            lend_gl()
        } else {
            None
        };
        let lent = gl.is_some();
        let card = gl.as_ref().map(|g| g.name()).unwrap_or_default();
        let card_version = gl.as_ref().map(|g| g.version());
        // Before the core starts: the dual-screen core looks for its save
        // while it loads the game.
        let save_path = bring_save(game, &places.data.join("saves"), dual)
            .context("could not copy the save that is beside the game")?;
        // And before anything of today touches the save: a copy of it as
        // it stands, once a day. The dual-screen core's own kind of save
        // is the one to keep when it has written one.
        let own = save_path.with_extension("dsv");
        let stands = if dual && own.is_file() {
            &own
        } else {
            &save_path
        };
        match earlier::keep(stands, earlier::today()) {
            Ok(Some(copy)) => report!("kept the save as it was: {}", copy.display()),
            Ok(None) => {}
            // Not a reason to keep the player from the game.
            Err(e) => report!("could not keep a copy of the save as it was: {e}"),
        }
        // The dual-screen core reads the game file by itself, so a zipped
        // game is unpacked for it into Omniboy's own folder, once.
        let unpacked = match &inside {
            Some(inside) if dual => Some(
                zipped::unpacked(&rom, inside, game, &places.data.join("unpacked"))
                    .context("could not unpack the game from its zip")?,
            ),
            _ => None,
        };
        let file = unpacked.as_deref().unwrap_or(game);
        // From here on machine code from elsewhere runs. Should it fall
        // over, this is what Omniboy can still say.
        let playing = trouble::playing(game, &core_path);
        let mut core = match Core::start_with_gl(&core_path, rom, file, &places.data, gl) {
            // A core built without graphics-card drawing, or a card it
            // cannot use, still leaves drawing by itself.
            Err(e) if three_d && lent => {
                report!("{e:#}; trying without the graphics card");
                let rom = library::read_game(game)?;
                Core::start_with_gl(&core_path, rom, game, &places.data, None)?
            }
            other => other?,
        };
        // A core built with its own copy of the C library may have asked
        // Windows to be told of faults in Omniboy's place.
        #[cfg(windows)]
        trouble::watch_for_crashes();
        if core.uses_gl() {
            report!("the core draws with the graphics card {card}");
        } else if three_d {
            report!(
                "the core draws without the graphics card, which is slow{}",
                match card_version {
                    Some(version) => format!(": {}", why_not_the_card(&card, version)),
                    // Why none was to be had has just been said.
                    None => String::new(),
                }
            );
        }
        if dual {
            // This core publishes no memory map. The game sees its main
            // memory from this address on.
            core.set_ram_address(0x0200_0000);
        }

        let saved = std::fs::read(&save_path).unwrap_or_default();
        if !saved.is_empty() {
            core.load_save_ram(&saved);
        }
        let settle = profile.as_ref().map_or(0, |p| p.pc_on.settle);
        Ok(Session {
            core,
            profile,
            watcher: Watcher::new(settle),
            typist: Typist::default(),
            save_path,
            saved,
            seen: Vec::new(),
            writing: None,
            core_file: core_path,
            label,
            info,
            teachable,
            _playing: playing,
        })
    }

    /// Looks at the game's save: true when the game has changed it and
    /// has stopped changing it, so that it is worth writing now.
    fn has_just_saved(&mut self) -> bool {
        let now = self.core.save_ram();
        settled(&now, &self.saved, &mut self.seen)
    }

    /// Writes the game's save when it has changed since it was last
    /// written, and waits until it is on the drive: true when it wrote,
    /// false when there was nothing new. For leaving the game, and for
    /// whenever the answer is needed at once. An error means the game
    /// holds progress that is not on the drive.
    fn save(&mut self) -> std::io::Result<bool> {
        // A save already on its way counts when it got there. One that
        // did not is tried again here, and this try is the answer.
        let wrote = self.written().is_some_and(|went| went.is_ok());
        let now = self.core.save_ram();
        if now.is_empty() || now == self.saved {
            return Ok(wrote);
        }
        write_whole(&self.save_path, &now)?;
        self.saved = now;
        Ok(true)
    }

    /// Waits for a save that is on its way to the drive, and takes in
    /// how it went. None when no save was on its way.
    fn written(&mut self) -> Option<std::io::Result<()>> {
        let (save, went) = self.writing.take()?.end();
        if went.is_ok() {
            self.saved = save;
        }
        Some(went)
    }

    /// The same as `save`, for while the game is played: the save is
    /// written beside the game, which does not wait for the drive. Called
    /// with `begin` when it is time to write, and at every frame without,
    /// to hear how a save on its way went. None means nothing to tell
    /// yet.
    fn save_beside(&mut self, begin: bool) -> Option<std::io::Result<bool>> {
        if let Some(writing) = &self.writing {
            if !writing.is_done() {
                return None;
            }
            return self.written().map(|went| went.map(|()| true));
        }
        if !begin {
            return None;
        }
        let now = self.core.save_ram();
        if now.is_empty() || now == self.saved {
            return Some(Ok(false));
        }
        self.writing = Some(Writing::begin(self.save_path.clone(), now));
        None
    }

    /// True while the game shows a naming screen Omniboy can type into.
    fn naming(&self) -> bool {
        match self.profile.as_ref().and_then(|p| p.typing.as_ref()) {
            Some(t) => t.is_active(&|addr| self.core.read(addr)),
            None => false,
        }
    }

    /// Lets the typist enter the next typed character. Returns the buttons
    /// it wants held this frame, or None when the player's input applies.
    fn typist_step(&mut self) -> Option<u16> {
        if !self.typist.is_busy() {
            return None;
        }
        if !self.naming() {
            self.typist.clear();
            return None;
        }
        let Session {
            core,
            profile,
            typist,
            ..
        } = self;
        let spec = profile.as_ref()?.typing.as_ref()?;
        // The core is read and written through one raw pointer here because
        // the two closures cannot both borrow it. Neither outlives this call.
        let core: *mut Core = core;
        let read = |addr: u32| unsafe { (*core).read(addr) };
        let mut write = |addr: u32, value: u8| unsafe { (*core).write(addr, value) };
        typist.step(spec, &read, &mut write)
    }

    fn pc_is_on(&self) -> bool {
        match &self.profile {
            // The memory says so, or for a taught game the picture does.
            Some(p) => {
                p.pc_on.holds(&|addr| self.core.read(addr))
                    || (p.pc_on.picture.is_some()
                        && self
                            .core
                            .with_frame(|frame, w, h| p.pc_on.seen(frame, w, h)))
            }
            None => false,
        }
    }

    /// What a lesson looks at in this game.
    fn eyes(&self) -> (impl Fn(u32, u32) -> Vec<u8> + '_, impl Fn() -> Grid + '_) {
        (
            |addr, len| self.core.read_range(addr, len),
            || self.core.with_frame(Grid::of),
        )
    }
}

/// The profiles the player taught Omniboy, read from its data folder. A
/// file that does not read is skipped with a line in the log.
fn learned_profiles(folder: &Path) -> Vec<Profile> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|file| {
            let parsed = std::fs::read_to_string(file)
                .map_err(anyhow::Error::from)
                .and_then(|text| Profile::parse(&text));
            match parsed {
                Ok(p) => Some(p),
                Err(e) => {
                    report!("skipping {}: {e:#}", file.display());
                    None
                }
            }
        })
        .collect()
}

/// Mouse control. A left click is A, the right button is B, and holding
/// the left button while dragging away from where it went down holds that
/// direction.
#[derive(Default)]
struct Mouse {
    at: (f64, f64),
    /// Where the left button went down, while it is held.
    origin: Option<(f64, f64)>,
    /// The left button has been dragged, so letting go is not a click.
    dragged: bool,
    direction: u16,
    right: bool,
    /// Frames of A still to send for a click.
    click: u32,
}

impl Mouse {
    const CLICK_FRAMES: u32 = 6;

    fn moved(&mut self, x: f64, y: f64, reach: f64) {
        self.at = (x, y);
        let Some((ox, oy)) = self.origin else { return };
        let (dx, dy) = (x - ox, y - oy);
        self.direction = if dx.abs().max(dy.abs()) < reach {
            0
        } else if dx.abs() > dy.abs() {
            1 << if dx > 0.0 { pad::RIGHT } else { pad::LEFT }
        } else {
            1 << if dy > 0.0 { pad::DOWN } else { pad::UP }
        };
        self.dragged |= self.direction != 0;
    }

    fn button(&mut self, button: MouseButton, pressed: bool) {
        match (button, pressed) {
            (MouseButton::Left, true) => {
                self.origin = Some(self.at);
                self.dragged = false;
            }
            (MouseButton::Left, false) => {
                if self.origin.take().is_some() && !self.dragged {
                    self.click = Self::CLICK_FRAMES;
                }
                self.direction = 0;
            }
            (MouseButton::Right, _) => self.right = pressed,
            _ => {}
        }
    }

    fn buttons(&self) -> u16 {
        self.direction
            | if self.click > 0 { 1 << pad::A } else { 0 }
            | if self.right { 1 << pad::B } else { 0 }
    }

    /// On a game with a touch screen the left button is the pen, so only
    /// the right button stays a game button.
    fn buttons_beside_pen(&self) -> u16 {
        if self.right { 1 << pad::B } else { 0 }
    }

    /// Where the pen touches the game picture, when the left button is
    /// down on the lower screen. `picture` is the picture's place in the
    /// window as (left, top, width, height), and `beside` says that the
    /// lower screen is drawn to the right of the upper one. The answer is
    /// a fraction of the picture as the core has it, both screens
    /// together and one above the other.
    fn pen(&self, picture: (f64, f64, f64, f64), beside: bool) -> Option<(f64, f64)> {
        self.origin?;
        let (left, top, width, height) = picture;
        let x = (self.at.0 - left) / width;
        let y = (self.at.1 - top) / height;
        if beside {
            ((0.5..1.0).contains(&x) && (0.0..1.0).contains(&y))
                .then_some(((x - 0.5) * 2.0, 0.5 + y / 2.0))
        } else {
            ((0.0..1.0).contains(&x) && (0.5..1.0).contains(&y)).then_some((x, y))
        }
    }

    /// Call once per emulated frame.
    fn tick(&mut self) {
        self.click = self.click.saturating_sub(1);
    }
}

/// An entry of the Omniboy menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Back,
    ChangeGame,
    Quit,
    SignOut,
    PowerOff,
    BecomeDesktop,
    RestoreDesktop,
    /// Show Omniboy where the bedroom PC is in a game it does not know.
    Teach,
    /// Start the game again from its save of an earlier day.
    Earlier,
    /// Omniboy's own volume, turned with left and right.
    Volume,
    /// A dual-screen game's two screens: one above the other, or side
    /// by side.
    Screens,
}

impl Item {
    fn label(self) -> &'static str {
        match self {
            Item::Back => "Back to game",
            Item::ChangeGame => "Change game",
            Item::Quit => "Save and quit",
            Item::SignOut => "Save and sign out",
            Item::PowerOff => "Power off",
            Item::BecomeDesktop => "Start in the game",
            Item::RestoreDesktop => "Start in the desktop",
            Item::Teach => "Teach the PC",
            Item::Earlier => "Earlier saves",
            Item::Volume => "Volume",
            Item::Screens => "Screens: stacked",
        }
    }

    /// What to ask before doing it. None means it happens at once.
    fn question(self) -> Option<[&'static str; 3]> {
        match self {
            Item::PowerOff => Some(["", "Power off the computer?", ""]),
            Item::BecomeDesktop => Some([
                "This account will sign in",
                "to the game, not a desktop.",
                "Use a spare account.",
            ]),
            Item::RestoreDesktop => Some([
                "This account will sign in",
                "to its normal desktop again.",
                "",
            ]),
            _ => None,
        }
    }
}

/// Ctrl+Shift+Delete: gives an account that starts in the game its normal
/// desktop back and signs it out.
fn is_way_out(code: KeyCode, ctrl: bool, shift: bool) -> bool {
    ctrl && shift && code == KeyCode::Delete
}

/// What the player is asked before a game is started again from an
/// earlier save, under that save's name.
const GO_BACK: [&str; 2] = ["Start the game again from it?", "The save of now is kept."];

/// Rows of the list of earlier saves that fit in its box.
const EARLIER_ROWS: usize = 6;

/// What the entry for the two screens says while they are side by side.
const SCREENS_BESIDE: &str = "Screens: side by side";

/// The menu for this situation. `as_desktop` is true when Omniboy is what
/// this account signs in to, `earlier` when the game has saves of earlier
/// days to go back to, and `two_screens` when it is a dual-screen game.
fn menu_items(as_desktop: bool, teachable: bool, earlier: bool, two_screens: bool) -> Vec<Item> {
    let mut items = vec![Item::Back, Item::ChangeGame];
    if teachable {
        items.push(Item::Teach);
    }
    if earlier {
        items.push(Item::Earlier);
    }
    if cfg!(feature = "audio") {
        items.push(Item::Volume);
    }
    if two_screens {
        items.push(Item::Screens);
    }
    items.push(if as_desktop {
        Item::SignOut
    } else {
        Item::Quit
    });
    items.push(Item::PowerOff);
    if account::SUPPORTED {
        items.push(if as_desktop {
            Item::RestoreDesktop
        } else {
            Item::BecomeDesktop
        });
    }
    items
}

/// What the bedroom PC can lead to. The first entry is the real computer.
const PC_CHOICES: [&str; 2] = ["Computer", "Item storage"];

/// The start screen's line about the cartridge reader.
#[cfg(feature = "reader")]
const READER_HINT: &str = "R copies the cartridge in a GB Operator";
#[cfg(not(feature = "reader"))]
const READER_HINT: &str = "";

enum Screen {
    /// No game is running: the start screen. It lists the known games and
    /// waits for a choice, or for a game file dropped on the window.
    NeedGame,
    Playing,
    Menu {
        selected: usize,
        confirm: Option<Item>,
    },
    /// The bedroom PC was switched on: the player picks between the real
    /// computer and the game's own item storage.
    Choosing {
        selected: usize,
    },
    /// The list of the game's earlier saves, out of the menu. `confirm`
    /// asks whether to start the game again from the picked one.
    Earlier {
        selected: usize,
        confirm: bool,
    },
    /// The player picked the real computer: fading out.
    Leaving {
        frame: u32,
    },
    /// The real computer is in use. `left` turns true once the Omniboy
    /// session has actually gone out of view (login mode).
    Away {
        since: Instant,
        left: bool,
    },
    /// Back from the real computer: closing the in-game PC and fading in.
    Returning {
        frame: u32,
    },
    /// Another Omniboy is already playing from this folder. This one only
    /// says so and waits to be closed: it starts no game and writes
    /// nothing.
    Twice,
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

struct App {
    places: Places,
    options: Options,
    config: Config,
    mode: Mode,
    gfx: Option<Gfx>,
    session: Option<Session>,
    screen: Screen,
    /// The games on the start screen, and which one is picked.
    games: Vec<PathBuf>,
    /// For each of them: true when the file is a copy no core can run as
    /// it is, because it is still encrypted.
    locked: Vec<bool>,
    pick: usize,
    /// The picked game's place in the list, and for how many frames it
    /// has been the picked one: a long name starts to run after a while.
    picked_for: (usize, u32),
    /// A line for the player: an error, or a hint.
    note: Option<String>,
    /// What to say on the start screen about a settings file that could
    /// not be used, until it has been shown.
    config_note: Option<String>,
    /// What is known, and was said, about a save of the running game
    /// that cannot be written.
    unsaved: Unsaved,
    /// The saves of earlier days the running game can be started from
    /// again, as found when it was started.
    earlier: Vec<earlier::Kept>,
    /// Which zips in the games folders hold a game, as far as looked.
    zips: zipped::Known,
    /// The player is showing Omniboy where the PC is.
    lesson: Option<Lesson>,
    /// What was known about this game's PC before the lesson, put back if
    /// the lesson is stopped.
    set_aside: Option<Profile>,
    /// The claim on the data folder, kept for as long as Omniboy runs.
    claim: Claim,
    keys: u16,
    /// The direction buttons of the 3D handheld held on the keyboard, as
    /// `pad` bits. The arrows are that handheld's stick.
    key_cross: u16,
    /// Buttons held on controllers, and what was held a frame earlier.
    pad_keys: u16,
    /// The controllers' own direction buttons, as `pad` bits, without what
    /// their sticks point at.
    pad_cross: u16,
    /// How far a controller's left stick is pushed, when one is.
    pad_tilt: Option<(f32, f32)>,
    pad_before: u16,
    /// Buttons that were held when an Omniboy screen closed. The game does
    /// not see them until they are let go, so the press that answered
    /// Omniboy does not also press a button in the game.
    muted: u16,
    /// Whether the window has the keyboard.
    focused: bool,
    /// Buttons Omniboy is pressing for the player: each entry is held for
    /// its number of emulated frames, one entry after another.
    auto_tap: VecDeque<(u16, u32)>,
    #[cfg(feature = "gamepad")]
    gamepads: Option<gamepad::Gamepads>,
    /// True when this account signs in to Omniboy instead of a desktop.
    as_desktop: bool,
    /// The picture of a game's two screens put side by side, kept from
    /// one frame to the next so that it is not made anew each time.
    two_beside: Vec<u32>,
    /// The computer's battery as it was at the last look, and the frames
    /// since then.
    battery: Option<status::Battery>,
    battery_looked: u32,
    /// The sound is off for now, by the keyboard's mute key.
    sound_off: bool,
    /// Frames for which the volume is still shown over the game.
    volume_shown: u32,
    /// Ctrl and Shift as held right now, for the way out of a game account.
    ctrl: bool,
    shift: bool,
    /// Typing on a naming screen: true from the first typed letter until
    /// the player moves the letter cursor, so Enter confirms the name.
    typed: bool,
    mouse: Mouse,
    next_tick: Instant,
    frames_since_save: u32,
    /// Frames of the game played so far, and after how many to save and
    /// close when Omniboy was started to play by itself (`--frames`).
    played: u32,
    /// Frames the game now running has been played.
    since_start: u32,
    stop_after: Option<u32>,
    /// Keys to press meanwhile, in such a run.
    script: Option<Script>,
    /// Omniboy is closing because it could not do what it was started
    /// for, and should end with a failure.
    failed: bool,
    /// The system asked Omniboy to end, and it is on its way out.
    ending: bool,
    #[cfg(feature = "audio")]
    audio: Option<audio::Audio>,
    /// When to try next to open a sound output that is missing.
    #[cfg(feature = "audio")]
    sound_retry: audio::Retry,
    /// A cartridge being copied from the reader in the background.
    #[cfg(feature = "reader")]
    reading: Option<cartridge::Reading>,
}

impl App {
    fn load_game(&mut self, game: &Path, el: &ActiveEventLoop) {
        // The game is remembered for next time, when Omniboy may be
        // started from another folder: by its whole path, then.
        let game = &std::path::absolute(game).unwrap_or_else(|_| game.to_path_buf());
        // A game dropped on the window while another is played takes its
        // place, once that one is saved.
        if self.session.is_some() && !self.may_leave(Item::ChangeGame) {
            return;
        }
        self.session = None;
        self.earlier.clear();
        self.unsaved = Unsaved::default();
        // Made only for a core that draws with the graphics card.
        let mut lend = || match gl::Lent::new(el) {
            Ok(lent) => Some(Box::new(lent) as Box<dyn retro::GlHost>),
            Err(e) => {
                report!("{e:#}");
                None
            }
        };
        // Should the core fall over or hang from here on, the next start
        // finds this and does not walk into the same game by itself.
        note_starting(&self.places.data, game);
        self.since_start = 0;
        match Session::start(game, &self.places, self.options.core.as_deref(), &mut lend) {
            Ok(session) => {
                #[cfg(feature = "audio")]
                {
                    self.audio = audio::Audio::open(session.core.sample_rate, self.loudness())
                        .map_err(|e| report!("no sound: {e}"))
                        .ok();
                    self.sound_retry = audio::Retry::new(Instant::now());
                }
                self.config.game = Some(game.to_path_buf());
                self.config.recent.retain(|p| p != game);
                self.config.recent.insert(0, game.to_path_buf());
                self.config.recent.truncate(RECENT_GAMES);
                self.places.save_config(&self.config);
                // The 3D handheld's core keeps its saves elsewhere, and
                // none of earlier days are kept of them.
                self.earlier = match session.info.platform {
                    Platform::DualScreen3D => Vec::new(),
                    Platform::DualScreen => earlier::kept(&session.save_path, true),
                    _ => earlier::kept(&session.save_path, false),
                };
                self.session = Some(session);
                self.screen = Screen::Playing;
                self.note = None;
                // Said before the first minute is played, not after the
                // last.
                self.unsaved = Unsaved::at_start(can_keep_saves(&self.places.data.join("saves")));
            }
            Err(e) => {
                // It did not start, and said why: nothing fell over.
                started_well(&self.places.data);
                report!("{e:#}");
                self.show_games();
                self.note = Some(format!("{e:#}"));
            }
        }
    }

    /// The folders whose games are listed: the `games` folder beside
    /// Omniboy, those named for this run and those added for good.
    fn game_folders(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.places.games.clone()];
        folders.extend(self.options.game_folders.iter().cloned());
        folders.extend(self.config.folders.iter().cloned());
        folders
    }

    /// A game file dropped on the window is played. A folder is added to
    /// the folders whose games are listed, from now on.
    fn dropped(&mut self, path: &Path, el: &ActiveEventLoop) {
        if matches!(self.screen, Screen::Twice) {
            return;
        }
        if !path.is_dir() {
            return self.load_game(path, el);
        }
        let found = games_in(path, &mut self.zips).len();
        if found == 0 {
            self.note = Some("There are no game files in that folder.".into());
            return;
        }
        if !self.game_folders().iter().any(|folder| folder == path) {
            self.config.folders.push(path.to_path_buf());
            self.places.save_config(&self.config);
        }
        if matches!(self.screen, Screen::NeedGame) {
            self.show_games();
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.note = Some(match found {
            1 => format!("The game in \"{name}\" is in the list from now on."),
            _ => format!("The {found} games in \"{name}\" are in the list from now on."),
        });
    }

    /// Goes to the start screen with a fresh list of games. The game played
    /// last is the one picked.
    fn show_games(&mut self) {
        self.games = list_games_knowing(&self.game_folders(), &self.config.recent, &mut self.zips);
        self.zips.write(&self.places.data.join(ZIPS_KNOWN));
        self.locked = self.games.iter().map(|g| library::is_locked(g)).collect();
        self.pick = self
            .config
            .game
            .as_ref()
            .and_then(|last| self.games.iter().position(|p| p == last))
            .unwrap_or(0);
        self.picked_for = (self.pick, 0);
        self.note = None;
        self.screen = Screen::NeedGame;
    }

    /// Starts copying the cartridge in the reader into the games folder.
    #[cfg(feature = "reader")]
    fn read_cartridge(&mut self) {
        if self.reading.is_some() {
            return;
        }
        let port = self
            .options
            .reader
            .clone()
            .or_else(|| self.config.reader.clone());
        self.reading = Some(cartridge::Reading::start(
            self.places.games.clone(),
            self.places.data.clone(),
            port,
        ));
        self.note = Some("Looking for the reader and its cartridge.".into());
    }

    /// Takes the news of a cartridge being copied: progress as a line
    /// along the bottom, and at the end the game in the list, picked.
    #[cfg(feature = "reader")]
    fn hear_the_reader(&mut self) {
        let Some(news) = self.reading.as_ref().and_then(|reading| reading.latest()) else {
            return;
        };
        match news {
            cartridge::News::Progress(step, percent) => {
                self.note = Some(format!("{}: {percent}%", cartridge::words(step)));
            }
            cartridge::News::Done(outcome) => {
                self.reading = None;
                match outcome {
                    Ok(outcome) => {
                        report!("copied a cartridge: {}", outcome.cartridge);
                        let mut note = outcome.lines.join(" ");
                        if matches!(self.screen, Screen::NeedGame) {
                            self.show_games();
                            if let Some(at) = self.games.iter().position(|g| *g == outcome.game) {
                                self.pick = at;
                                note.push_str(" Enter to play.");
                            }
                        }
                        self.note = Some(note);
                    }
                    Err(problem) => {
                        report!("no cartridge was copied: {problem}");
                        self.note = Some(problem);
                    }
                }
            }
        }
    }

    fn frame_time(&self) -> Duration {
        match (&self.screen, &self.session) {
            (Screen::Away { .. }, _) => Duration::from_millis(100),
            (Screen::Playing | Screen::Returning { .. } | Screen::Leaving { .. }, Some(s)) => {
                Duration::from_secs_f64(1.0 / s.core.fps)
            }
            _ => Duration::from_millis(33),
        }
    }

    /// Runs the game for one frame with these buttons held. `tilt` is how
    /// far a controller's stick is pushed, when the player is pushing one.
    fn run_core(&mut self, buttons: u16, tilt: Option<(f32, f32)>) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.info.platform == Platform::DualScreen3D {
            // On this handheld the stick moves the player, and the
            // direction buttons do other things. A controller has both, so
            // each does its own job, and the stick is pushed as far as the
            // player pushes it. On the keyboard the arrows and W A S D
            // push the stick all the way, and I J K L are the direction
            // buttons.
            let (stick, cross) = circle_pad(buttons, self.pad_cross | self.key_cross, tilt);
            match stick {
                Stick::Towards(directions) => s.core.set_stick(directions),
                Stick::At(x, y) => s.core.set_stick_at(x, y),
            }
            s.core.set_buttons(buttons & !DIRECTIONS | cross);
        } else {
            s.core.set_buttons(buttons);
        }
        s.core.run_frame();
        let samples = s.core.take_audio();
        #[cfg(feature = "audio")]
        if let Some(a) = &self.audio {
            a.push(&samples);
        }
        let _ = samples;
    }

    /// Writes the running game's save. False when the game holds progress
    /// that could not be written; the reason is then shown above the game
    /// until a save goes through.
    fn save(&mut self) -> bool {
        self.frames_since_save = 0;
        let Some(s) = self.session.as_mut() else {
            return true;
        };
        let saves = self.places.data.join("saves");
        self.unsaved.after(s.save(), || can_keep_saves(&saves))
    }

    /// The same while the game is played, without waiting for the drive:
    /// with `begin` a changed save is sent on its way, and at every frame
    /// it is heard how one on its way went.
    fn save_beside(&mut self, begin: bool) {
        if begin {
            self.frames_since_save = 0;
        }
        let Some(tried) = self.session.as_mut().and_then(|s| s.save_beside(begin)) else {
            return;
        };
        let saves = self.places.data.join("saves");
        self.unsaved.after(tried, || can_keep_saves(&saves));
    }

    /// Before the running game is left: tries to save it, and holds the
    /// player back once when that fails, with the reason. Leaving the same
    /// way a second time goes through without saving. True means go on.
    fn may_leave(&mut self, by: Item) -> bool {
        let safe = self.save();
        let Err(words) = self.unsaved.leave(safe, by) else {
            if !safe {
                // For whoever reads the log after a save went missing.
                report!("the game is left without its save, as chosen a second time");
            }
            return true;
        };
        report!("the game is not left yet: {words}");
        self.note = Some(words);
        self.silence();
        let selected = self.menu().iter().position(|item| *item == by).unwrap_or(0);
        self.screen = Screen::Menu {
            selected,
            confirm: None,
        };
        false
    }

    fn silence(&self) {
        #[cfg(feature = "audio")]
        if let Some(a) = &self.audio {
            a.clear();
        }
    }

    /// How loud the game is played right now, from 0 to 1.
    #[cfg(feature = "audio")]
    fn loudness(&self) -> f32 {
        if self.sound_off {
            0.0
        } else {
            audio::loudness(self.config.volume())
        }
    }

    /// Sets Omniboy's volume to `step` and keeps it for the next time.
    /// Outside the game, where nothing else is to be heard, a short note
    /// lets the player hear how loud that is.
    fn set_volume(&mut self, step: u8) {
        let step = step.min(LOUDEST);
        self.sound_off = false;
        if self.config.volume != Some(step) {
            self.config.volume = Some(step);
            self.places.save_config(&self.config);
        }
        #[cfg(feature = "audio")]
        if let Some(a) = &self.audio {
            a.set_loudness(self.loudness());
            if !matches!(self.screen, Screen::Playing) {
                a.sound_the_note();
            }
        }
    }

    /// One of the keyboard's volume keys, which nothing else answers when
    /// Omniboy is all this account signs in to. True when the key was one.
    fn volume_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::AudioVolumeUp => self.set_volume(turned(self.config.volume(), true)),
            KeyCode::AudioVolumeDown => self.set_volume(turned(self.config.volume(), false)),
            KeyCode::AudioVolumeMute => {
                self.sound_off = !self.sound_off;
                #[cfg(feature = "audio")]
                if let Some(a) = &self.audio {
                    a.set_loudness(self.loudness());
                }
            }
            _ => return false,
        }
        self.volume_shown = VOLUME_SHOWN;
        true
    }

    /// Sound that has stopped, or never started, is opened again while a
    /// game is played: headphones plugged in or pulled out end the output
    /// on Windows, a screen with speakers is switched off, a headset is
    /// connected after the game began.
    #[cfg(feature = "audio")]
    fn mend_sound(&mut self) {
        let Some(s) = &self.session else {
            return;
        };
        if self.audio.as_ref().is_some_and(|a| a.is_lost()) {
            report!("the sound output ended, opening it again");
            self.audio = None;
            self.sound_retry = audio::Retry::new(Instant::now());
            // At once: the system has usually chosen the new output by
            // the time it ends the old one.
            self.audio = audio::Audio::open(s.core.sample_rate, self.loudness()).ok();
        }
        if self.audio.is_none() && self.sound_retry.due(Instant::now()) {
            self.audio = audio::Audio::open(s.core.sample_rate, self.loudness()).ok();
            if self.audio.is_some() {
                report!("sound is back");
            }
        }
    }

    /// Presses the next key of a run with nobody at the controls.
    fn press_as_scripted(&mut self, el: &ActiveEventLoop) {
        let in_game = matches!(self.screen, Screen::Playing);
        let Some(step) = self.script.as_mut().map(|script| script.step(in_game)) else {
            return;
        };
        match step {
            Step::Nothing => {}
            Step::Press(code) => {
                report!("--keys: {code:?}");
                self.key(code, true, None, el);
            }
            Step::Release(code) => self.key(code, false, None, el),
            Step::GiveUp => {
                report!("--keys: the keys left Omniboy outside the game, closing");
                self.script = None;
                self.failed = true;
                self.quit(el);
            }
        }
    }

    /// Advances Omniboy by one frame.
    fn tick(&mut self, el: &ActiveEventLoop) {
        if self.options.session
            && !self.focused
            && !matches!(self.screen, Screen::Away { .. })
            && let Some(g) = &self.gfx
        {
            // With no window manager nothing hands the keyboard to the
            // window, so it takes it.
            take_keyboard(&g.window);
        }
        self.poll_gamepads(el);
        self.press_as_scripted(el);
        #[cfg(feature = "reader")]
        self.hear_the_reader();
        #[cfg(feature = "audio")]
        if matches!(self.screen, Screen::Playing) {
            self.mend_sound();
        }
        self.volume_shown = self.volume_shown.saturating_sub(1);
        self.battery_looked += 1;
        if self.battery_looked >= BATTERY_LOOK {
            self.battery_looked = 0;
            self.battery = status::battery();
        }
        match self.screen {
            Screen::NeedGame => {
                self.picked_for = match self.picked_for {
                    (pick, frames) if pick == self.pick => (pick, frames.saturating_add(1)),
                    _ => (self.pick, 0),
                };
            }
            Screen::Menu { .. }
            | Screen::Choosing { .. }
            | Screen::Earlier { .. }
            | Screen::Twice => {}
            Screen::Playing => {
                let injected = self.session.as_mut().and_then(|s| s.typist_step());
                let mouse = if self.two_screens() {
                    let beside = self.beside();
                    let pen = self.picture().and_then(|p| self.mouse.pen(p, beside));
                    if let Some(s) = self.session.as_mut() {
                        s.core.set_touch(pen);
                    }
                    self.mouse.buttons_beside_pen()
                } else {
                    self.mouse.buttons()
                };
                let held = self.keys | self.key_cross | self.pad_keys | mouse;
                self.muted &= held;
                let tapped = match self.auto_tap.front_mut() {
                    Some((buttons, frames)) => {
                        let buttons = *buttons;
                        *frames -= 1;
                        if *frames == 0 {
                            self.auto_tap.pop_front();
                        }
                        buttons
                    }
                    None => 0,
                };
                // A stick that was already pushed when the game came back
                // waits to be let go, like a held button, and a name being
                // typed is not disturbed.
                let tilt = match injected {
                    None if self.muted & DIRECTIONS == 0 => self.pad_tilt,
                    _ => None,
                };
                self.run_core(injected.unwrap_or(held & !self.muted) | tapped, tilt);
                self.mouse.tick();
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                if let Some(lesson) = self.lesson.as_mut() {
                    let taken = {
                        let (read, look) = s.eyes();
                        lesson.frame(&teach::Eyes {
                            read: &read,
                            look: &look,
                        })
                    };
                    if taken && lesson.is_done() {
                        self.finish_lesson();
                        return;
                    }
                }
                let on = s.pc_is_on();
                if s.watcher.update(on) {
                    self.silence();
                    self.screen = Screen::Choosing { selected: 0 };
                }
                // Back in the game: what was said about leaving it
                // unsaved has to be said again the next time.
                self.unsaved.held = None;
                self.frames_since_save += 1;
                // A game that has just saved is written to the drive
                // within a second or so: "saved" on its screen has to
                // mean that the computer can be switched off. A save
                // that would not go through is tried at the slow pace.
                let just_saved = self.frames_since_save.is_multiple_of(SAVE_LOOK_FRAMES)
                    && self.unsaved.reason.is_none()
                    && self.session.as_mut().is_some_and(Session::has_just_saved);
                self.save_beside(just_saved || self.frames_since_save >= AUTOSAVE_FRAMES);
                self.played += 1;
                self.since_start += 1;
                if self.since_start == GOT_GOING {
                    started_well(&self.places.data);
                }
                if self.stop_after.is_some_and(|frames| self.played >= frames) {
                    let safe = self.save();
                    report!(
                        "played {} frames as asked, closing{}",
                        self.played,
                        if safe {
                            ""
                        } else {
                            " (the save could not be written)"
                        }
                    );
                    self.failed = !safe;
                    self.quit(el);
                }
            }
            Screen::Leaving { frame } => {
                if frame < FADE_FRAMES {
                    self.screen = Screen::Leaving { frame: frame + 1 };
                } else {
                    self.save();
                    self.hand_over();
                }
            }
            Screen::Away { since, left } => {
                if self.mode == Mode::Login {
                    let in_front = handoff::session_in_front();
                    if !left && !in_front {
                        self.screen = Screen::Away { since, left: true };
                    } else if (left && in_front)
                        || (!left && since.elapsed() > Duration::from_secs(10))
                    {
                        self.come_back();
                    }
                }
                // In desktop mode the window regaining focus brings us back,
                // see `window_event`.
            }
            Screen::Returning { frame } => {
                // Tap B until the in-game PC has closed.
                let (button, limit) = self
                    .session
                    .as_ref()
                    .and_then(|s| s.profile.as_ref())
                    .and_then(|p| p.on_return.as_ref())
                    .map(|r| (pad::by_name(&r.hold).unwrap_or(pad::B), r.max_frames))
                    .unwrap_or((pad::B, 0));
                let still_on = self.session.as_ref().is_some_and(|s| s.pc_is_on());
                if still_on && frame < limit {
                    let tap = if (frame / 4) % 2 == 0 { 1 << button } else { 0 };
                    self.run_core(tap, None);
                    if let Some(s) = self.session.as_mut() {
                        let on = s.pc_is_on();
                        s.watcher.update(on);
                    }
                    self.screen = Screen::Returning { frame: frame + 1 };
                } else {
                    if let Some(s) = self.session.as_mut() {
                        let on = s.pc_is_on();
                        s.watcher.update(on);
                    }
                    self.screen = Screen::Playing;
                }
            }
        }
        let _ = el;
    }

    /// Reads the controllers. In the game their buttons are simply held. In
    /// Omniboy's own menu a fresh press acts like the matching key.
    fn poll_gamepads(&mut self, el: &ActiveEventLoop) {
        #[cfg(feature = "gamepad")]
        {
            self.pad_before = self.pad_keys;
            let held = self.gamepads.as_mut().map(|g| g.held()).unwrap_or_default();
            self.pad_keys = held.all();
            self.pad_cross = held.buttons & DIRECTIONS;
            self.pad_tilt = held.tilt;
        }
        let fresh = self.pad_keys & !self.pad_before;
        if fresh == 0 {
            return;
        }
        let both = (1 << pad::START) | (1 << pad::SELECT);
        match self.screen {
            Screen::Playing if self.pad_keys & both == both => {
                self.key(KeyCode::Escape, true, None, el)
            }
            Screen::Twice if fresh & (1 << pad::A | 1 << pad::B | 1 << pad::START) != 0 => {
                self.key(KeyCode::Escape, true, None, el)
            }
            Screen::NeedGame
            | Screen::Menu { .. }
            | Screen::Choosing { .. }
            | Screen::Earlier { .. } => {
                let keys = [
                    (pad::UP, KeyCode::ArrowUp),
                    (pad::DOWN, KeyCode::ArrowDown),
                    (pad::LEFT, KeyCode::ArrowLeft),
                    (pad::RIGHT, KeyCode::ArrowRight),
                    (pad::A, KeyCode::Enter),
                    (pad::B, KeyCode::Backspace),
                ];
                for (button, code) in keys {
                    if fresh & (1 << button) != 0 {
                        self.key(code, true, None, el);
                        self.key(code, false, None, el);
                    }
                }
            }
            _ => {}
        }
    }

    /// Does what a menu entry says, after any question was answered yes.
    /// The player chose an entry of the menu. One that leaves the game is
    /// held back once when the game's save cannot be written.
    fn choose(&mut self, item: Item, el: &ActiveEventLoop) {
        let leaves = matches!(
            item,
            Item::ChangeGame | Item::Quit | Item::SignOut | Item::PowerOff
        );
        if !leaves || self.may_leave(item) {
            self.act(item, el);
        }
    }

    /// Does what an entry of the menu says, without asking.
    fn act(&mut self, item: Item, el: &ActiveEventLoop) {
        if self.stop_after.is_some() && !done_unattended(item) {
            report!("{:?} is not done in a run by itself", item);
            self.note = Some("Not done in a run by itself.".into());
            self.screen = Screen::Menu {
                selected: 0,
                confirm: None,
            };
            return;
        }
        let failed = |what: &str, e: std::io::Error| Some(format!("Could not {what}: {e}"));
        self.note = match item {
            Item::Back => None,
            Item::ChangeGame => {
                started_well(&self.places.data);
                self.lesson = None;
                self.session = None;
                self.unsaved = Unsaved::default();
                self.silence();
                self.show_games();
                return;
            }
            Item::Quit => {
                self.quit(el);
                return;
            }
            Item::SignOut => match account::sign_out() {
                Ok(()) => {
                    self.quit(el);
                    return;
                }
                Err(e) => failed("sign out", e),
            },
            Item::PowerOff => match handoff::power_off() {
                Ok(()) => {
                    self.quit(el);
                    return;
                }
                Err(e) => failed("power off", e),
            },
            Item::BecomeDesktop => match account::become_desktop() {
                Ok(()) => {
                    self.as_desktop = true;
                    self.mode = Mode::Login;
                    Some("Done. It starts at your next sign-in.".into())
                }
                Err(e) => failed("change the setting", e),
            },
            Item::RestoreDesktop => match account::restore() {
                Ok(()) => {
                    self.as_desktop = false;
                    Some("Done. Sign out and in for your desktop.".into())
                }
                Err(e) => failed("change the setting", e),
            },
            Item::Teach => {
                if let Some(s) = self.session.as_mut() {
                    // Whatever was known about this game's PC is set
                    // aside, so it cannot fire in the middle of a lesson.
                    self.set_aside = s.profile.take();
                    self.lesson = Some(Lesson::new(&s.info.platform));
                }
                None
            }
            Item::Earlier => {
                self.note = None;
                self.screen = Screen::Earlier {
                    selected: 0,
                    confirm: false,
                };
                return;
            }
            // Turned with left and right; choosing it does nothing.
            Item::Volume => return,
            Item::Screens => {
                let beside = !self.beside();
                self.config.side_by_side = Some(beside);
                self.places.save_config(&self.config);
                let (w, h) = self.picture().map_or((0, 0), |p| (p.2 as u32, p.3 as u32));
                report!(
                    "the two screens are drawn {}, {w} x {h} in the window",
                    if beside {
                        "side by side"
                    } else {
                        "one above the other"
                    }
                );
                return;
            }
        };
        self.screen = match item {
            Item::Back | Item::Teach => Screen::Playing,
            _ => Screen::Menu {
                selected: 0,
                confirm: None,
            },
        };
    }

    /// The menu as it is for the running game.
    fn menu(&self) -> Vec<Item> {
        menu_items(
            self.as_desktop,
            self.teachable(),
            !self.earlier.is_empty(),
            self.two_screens(),
        )
    }

    /// True while a game with two screens is running.
    fn two_screens(&self) -> bool {
        self.session.as_ref().is_some_and(|s| {
            matches!(
                s.info.platform,
                Platform::DualScreen | Platform::DualScreen3D
            )
        })
    }

    /// True when the running game's two screens are drawn side by side.
    fn beside(&self) -> bool {
        self.config.side_by_side == Some(true) && self.two_screens()
    }

    /// Starts the running game again from one of its earlier saves. The
    /// save as it is now is written first and set aside, so the player
    /// can come back to it the same way.
    fn go_back(&mut self, which: usize, el: &ActiveEventLoop) {
        let (Some(kept), Some(s), Some(game)) = (
            self.earlier.get(which).cloned(),
            self.session.as_ref(),
            self.config.game.clone(),
        ) else {
            return;
        };
        let dual = s.info.platform == Platform::DualScreen;
        let save_path = s.save_path.clone();
        let menu = Screen::Menu {
            selected: 0,
            confirm: None,
        };
        if !self.save() {
            self.note = Some(format!(
                "Not gone back: the save as it is now cannot be written ({}).",
                self.unsaved
                    .reason
                    .as_deref()
                    .unwrap_or("the save was not written")
            ));
            self.screen = menu;
            return;
        }
        // Left in good order. Its core closes here, and the dual-screen
        // core writes its own save on the way out.
        started_well(&self.places.data);
        self.lesson = None;
        self.session = None;
        self.silence();
        let went = earlier::go_back(&save_path, dual, &kept.file);
        match &went {
            Ok(()) => report!("went back to the save kept as {}", kept.file.display()),
            Err(e) => report!("could not go back to {}: {e}", kept.file.display()),
        }
        // The press that chose the save is not for the game.
        self.muted = self.keys | self.key_cross | self.pad_keys;
        self.load_game(&game, el);
        if let (Err(e), true) = (went, self.session.is_some()) {
            self.note = Some(format!(
                "Could not go back to that save ({e}). The game goes on from the save it had."
            ));
            self.screen = menu;
            self.silence();
        }
    }

    /// Gives the screen to the real computer.
    fn hand_over(&mut self) {
        if self.mode == Mode::Login {
            match handoff::go_to_login() {
                Ok(()) => {
                    self.screen = Screen::Away {
                        since: Instant::now(),
                        left: false,
                    };
                    return;
                }
                Err(e) if self.as_desktop => {
                    // There is no desktop behind Omniboy to step aside to.
                    report!("login handoff failed ({e}), staying in the game");
                    self.come_back();
                    return;
                }
                Err(e) => {
                    report!("login handoff failed ({e}), stepping aside to the desktop instead")
                }
            }
            self.mode = Mode::Desktop;
        }
        if let Some(g) = &self.gfx {
            g.window.set_fullscreen(None);
            g.window.set_minimized(true);
        }
        self.screen = Screen::Away {
            since: Instant::now(),
            left: true,
        };
    }

    /// Takes the screen back.
    fn come_back(&mut self) {
        if let Some(g) = &self.gfx {
            g.window.set_minimized(false);
            if !self.options.windowed {
                g.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            g.window.focus_window();
        }
        self.next_tick = Instant::now();
        self.screen = Screen::Returning { frame: 0 };
    }

    /// Where the game picture is in the window, in window pixels, as
    /// (left, top, width, height).
    fn picture(&self) -> Option<(f64, f64, f64, f64)> {
        let size = self.gfx.as_ref()?.window.inner_size();
        let (fw, fh) = self.session.as_ref()?.core.with_frame(|_, w, h| (w, h));
        let (fw, fh) = if self.beside() {
            (2 * fw, fh / 2)
        } else {
            (fw, fh)
        };
        let (width, height) = (size.width as usize, size.height as usize);
        let banner = self.banner(width, height);
        let (x, y, w, h) = ui::picture_rect(width, height, fw, fh, self.fit(), banner)?;
        Some((x as f64, y as f64, w as f64, h as f64))
    }

    /// Rows at the top of the window the game picture stays out of: during
    /// a lesson, the strip that says what to show next.
    fn banner(&self, width: usize, height: usize) -> usize {
        if (self.lesson.is_some() || self.unsaved.reason.is_some())
            && matches!(self.screen, Screen::Playing)
        {
            ui::banner_height(width, height)
        } else {
            0
        }
    }

    /// How the running game's picture is fitted into the window. Games
    /// drawn in 3D fill it. Pixel art keeps whole-number sizes.
    fn fit(&self) -> Fit {
        match self.session.as_ref().map(|s| &s.info.platform) {
            Some(Platform::DualScreen3D) => Fit::Fill,
            _ => Fit::Whole,
        }
    }

    /// True when the menu should offer to teach this game's PC.
    fn teachable(&self) -> bool {
        self.lesson.is_none() && self.session.as_ref().is_some_and(|s| s.teachable)
    }

    /// The sixth moment was shown: work out the profile, keep it in the
    /// data folder and start using it.
    fn finish_lesson(&mut self) {
        self.silence();
        let (Some(lesson), Some(s)) = (self.lesson.take(), self.session.as_mut()) else {
            return;
        };
        self.screen = Screen::Menu {
            selected: 0,
            confirm: None,
        };
        let Some(learned) = lesson.learned() else {
            s.profile = self.set_aside.take();
            self.note = Some("The PC could not be told apart. Try once more.".into());
            return;
        };
        report!(
            "learned the PC: {} memory conditions, {}",
            learned.conditions.len(),
            match &learned.picture {
                Some(p) => format!(
                    "{} message and {} room squares of the picture",
                    p.message.len(),
                    p.room.len()
                ),
                None => "nothing from the picture".into(),
            }
        );
        let text = teach::profile_text(&s.info, &learned);
        let profile = match Profile::parse(&text) {
            Ok(p) => p,
            Err(e) => {
                report!("the learned profile does not read: {e:#}");
                s.profile = self.set_aside.take();
                self.note = Some("That did not work. Try once more.".into());
                return;
            }
        };
        let folder = self.places.data.join("profiles");
        let file = folder.join(format!("{}.toml", profile.id));
        if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, &text))
        {
            report!("could not write {}: {e}", file.display());
            self.note = Some("Learned, but it could not be saved.".into());
        } else {
            self.note = Some("Learned. Close the PC, then switch it on.".into());
        }
        // The PC is on right now. It counts from the next time it is
        // switched on.
        let mut watcher = Watcher::new(profile.pc_on.settle);
        for _ in 0..=profile.pc_on.settle {
            watcher.update(true);
        }
        s.watcher = watcher;
        s.label = profile.label.clone();
        s.profile = Some(profile);
    }

    fn quit(&mut self, el: &ActiveEventLoop) {
        self.save();
        // Leaving a game in good order is not the game ending Omniboy.
        // Leaving the start screen says nothing about the game that put
        // the player there.
        if self.session.is_some() {
            started_well(&self.places.data);
        }
        self.session = None;
        el.exit();
    }

    /// The system asked whether the session may end, which it then may
    /// at any moment: the game is saved now. True when that was so.
    fn save_as_asked(&mut self) -> bool {
        if !trouble::asked_to_save() {
            return false;
        }
        let safe = self.save();
        report!(
            "the session may be about to end: {}",
            if safe {
                "the game is saved"
            } else {
                "the game could not be saved"
            }
        );
        true
    }

    /// The system asked Omniboy to end: the account is being signed out
    /// or the computer shut down. The game is saved and left as by "Save
    /// and quit". True when that was so.
    fn end_as_asked(&mut self, el: &ActiveEventLoop) -> bool {
        if !trouble::asked_to_end() {
            return false;
        }
        if !self.ending {
            self.ending = true;
            report!("the system asked Omniboy to end");
            self.quit(el);
        }
        true
    }

    /// The window was asked to close. With a game running whose save
    /// cannot be written, the first asking brings up the menu and the
    /// reason; the second closes.
    fn close(&mut self, el: &ActiveEventLoop) {
        // On Windows a request to close is also how Omniboy hears that
        // the session is ending (`trouble::heed_the_session`).
        if self.save_as_asked() || self.end_as_asked(el) {
            return;
        }
        let playing = matches!(
            self.screen,
            Screen::Playing
                | Screen::Menu { .. }
                | Screen::Choosing { .. }
                | Screen::Earlier { .. }
        );
        if !playing || self.may_leave(Item::Quit) {
            self.quit(el);
        }
    }

    fn key(&mut self, code: KeyCode, pressed: bool, text: Option<&str>, el: &ActiveEventLoop) {
        match code {
            KeyCode::ControlLeft | KeyCode::ControlRight => self.ctrl = pressed,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.shift = pressed,
            _ => {}
        }
        // The way out of an account that starts in the game: it works on
        // every screen, so the account can always get its desktop back.
        if pressed && self.as_desktop && is_way_out(code, self.ctrl, self.shift) {
            if !self.may_leave(Item::SignOut) {
                return;
            }
            match account::restore() {
                Ok(()) => {
                    self.as_desktop = false;
                    self.act(Item::SignOut, el);
                }
                Err(e) => self.note = Some(format!("Could not change the setting: {e}")),
            }
            return;
        }
        // With no desktop around Omniboy, nothing else answers the
        // keyboard's volume keys. With one, the system does, and Omniboy
        // leaves them to it.
        if self.as_desktop && cfg!(feature = "audio") && pressed && self.volume_key(code) {
            return;
        }
        if matches!(self.screen, Screen::Twice) {
            // Nothing is played here. The keys that mean "go on" or
            // "leave" everywhere else close it.
            let leave = matches!(
                code,
                KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Backspace
            );
            if pressed && leave {
                if self.as_desktop {
                    self.choose(Item::SignOut, el);
                } else {
                    self.quit(el);
                }
            }
            return;
        }
        // On a naming screen the letter keys type, so they stop being
        // buttons, and the Shift keys go back to being Shift.
        let naming = pressed
            && matches!(self.screen, Screen::Playing)
            && self.session.as_ref().is_some_and(|s| s.naming());
        let always = match code {
            KeyCode::ArrowUp => Some(pad::UP),
            KeyCode::ArrowDown => Some(pad::DOWN),
            KeyCode::ArrowLeft => Some(pad::LEFT),
            KeyCode::ArrowRight => Some(pad::RIGHT),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(pad::A),
            KeyCode::Backspace => Some(pad::B),
            _ => None,
        };
        let unless_naming = match code {
            KeyCode::KeyW => Some(pad::UP),
            KeyCode::KeyS => Some(pad::DOWN),
            KeyCode::KeyA => Some(pad::LEFT),
            KeyCode::KeyD => Some(pad::RIGHT),
            KeyCode::ShiftLeft => Some(pad::SELECT),
            KeyCode::ShiftRight => Some(pad::START),
            KeyCode::KeyX => Some(pad::X),
            KeyCode::KeyY => Some(pad::Y),
            KeyCode::KeyQ => Some(pad::L),
            KeyCode::KeyE => Some(pad::R),
            _ => None,
        };
        // The 3D handheld has a stick and direction buttons, and its games
        // tell them apart. The arrows are its stick, so these four keys
        // are its direction buttons.
        let cross = match code {
            KeyCode::KeyI => Some(pad::UP),
            KeyCode::KeyK => Some(pad::DOWN),
            KeyCode::KeyJ => Some(pad::LEFT),
            KeyCode::KeyL => Some(pad::RIGHT),
            _ => None,
        };
        if let Some(b) = cross {
            let has_both = self
                .session
                .as_ref()
                .is_some_and(|s| s.info.platform == Platform::DualScreen3D);
            if !pressed {
                self.key_cross &= !(1 << b);
            } else if has_both {
                self.key_cross |= 1 << b;
            }
        }
        let mut button = always.or(if naming { None } else { unless_naming });
        if pressed && !naming {
            self.typed = false;
        }
        if naming {
            let spec = self
                .session
                .as_ref()
                .and_then(|s| s.profile.as_ref())
                .and_then(|p| p.typing.clone());
            if let (Some(spec), Some(s)) = (spec, self.session.as_mut()) {
                if matches!(button, Some(pad::UP | pad::DOWN | pad::LEFT | pad::RIGHT)) {
                    // Back to picking letters from the grid.
                    self.typed = false;
                } else if button == Some(pad::A) && self.typed {
                    // After typing, Enter means "done", not "pick the
                    // letter under the cursor".
                    s.typist.submit(&spec);
                    self.typed = false;
                    button = None;
                } else if let Some(ch) = text.and_then(|t| {
                    let mut chars = t.chars();
                    chars.next().filter(|_| chars.next().is_none())
                }) && s.typist.type_char(&spec, ch)
                {
                    self.typed = true;
                }
            }
        }
        if pressed {
            if let Some(b) = button {
                self.keys |= 1 << b;
            }
        } else if let Some(b) = always.or(unless_naming) {
            // A release always lets go, whatever screen the game is on now.
            self.keys &= !(1 << b);
        }
        if !pressed {
            return;
        }
        if code == KeyCode::F11 {
            if let Some(g) = &self.gfx {
                let next = if g.window.fullscreen().is_some() {
                    None
                } else {
                    Some(Fullscreen::Borderless(None))
                };
                self.options.windowed = next.is_none();
                g.window.set_fullscreen(next);
            }
            return;
        }
        match self.screen {
            Screen::Playing if self.lesson.is_some() && code == KeyCode::Escape => {
                self.lesson = None;
                if let Some(s) = self.session.as_mut() {
                    s.profile = self.set_aside.take();
                }
                self.note = Some("Teaching stopped. Nothing was changed.".into());
                self.screen = Screen::Menu {
                    selected: 0,
                    confirm: None,
                };
                self.silence();
            }
            Screen::Playing if code == KeyCode::F9 => {
                if let (Some(lesson), Some(s)) = (self.lesson.as_mut(), self.session.as_ref()) {
                    let (read, look) = s.eyes();
                    lesson.press(&teach::Eyes {
                        read: &read,
                        look: &look,
                    });
                }
            }
            Screen::Playing if code == KeyCode::Escape => {
                self.silence();
                self.note = None;
                self.screen = Screen::Menu {
                    selected: 0,
                    confirm: None,
                };
            }
            // With Omniboy as the account's desktop there is nothing behind
            // it, so a missing game must not strand the player here.
            Screen::NeedGame
                if self.as_desktop && account::SUPPORTED && code == KeyCode::Delete =>
            {
                self.note = match account::restore() {
                    Ok(()) => {
                        self.as_desktop = false;
                        Some("Normal desktop restored. Press Esc to sign out.".into())
                    }
                    Err(e) => Some(format!("Could not change the setting: {e}")),
                };
            }
            Screen::NeedGame if matches!(code, KeyCode::ArrowUp | KeyCode::KeyW) => {
                self.pick = self.pick.saturating_sub(1);
            }
            Screen::NeedGame if matches!(code, KeyCode::ArrowDown | KeyCode::KeyS) => {
                self.pick = (self.pick + 1).min(self.games.len().saturating_sub(1));
            }
            // A long list: a page at a time, to either end, and from one
            // first letter to the next.
            Screen::NeedGame if code == KeyCode::PageUp => {
                self.pick = self.pick.saturating_sub(LIST_ROWS);
            }
            Screen::NeedGame if code == KeyCode::PageDown => {
                self.pick = (self.pick + LIST_ROWS).min(self.games.len().saturating_sub(1));
            }
            Screen::NeedGame if code == KeyCode::Home => self.pick = 0,
            Screen::NeedGame if code == KeyCode::End => {
                self.pick = self.games.len().saturating_sub(1);
            }
            Screen::NeedGame
                if matches!(
                    code,
                    KeyCode::ArrowLeft | KeyCode::KeyA | KeyCode::ArrowRight | KeyCode::KeyD
                ) =>
            {
                let letters: Vec<Option<char>> =
                    self.games.iter().map(|game| first_letter(game)).collect();
                let forward = matches!(code, KeyCode::ArrowRight | KeyCode::KeyD);
                self.pick = skip_a_letter(&letters, self.pick, forward);
            }
            Screen::NeedGame if matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) => {
                if let Some(game) = self.games.get(self.pick).cloned() {
                    // The press that picked the game is not for the game.
                    self.muted = self.keys | self.key_cross | self.pad_keys;
                    self.load_game(&game, el);
                }
            }
            #[cfg(feature = "reader")]
            Screen::NeedGame if code == KeyCode::KeyR => self.read_cartridge(),
            Screen::NeedGame if code == KeyCode::Escape => {
                if account::is_desktop() || self.as_desktop {
                    self.choose(Item::SignOut, el);
                } else {
                    self.quit(el);
                }
            }
            Screen::Choosing { selected } => {
                let accept = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
                let back = matches!(code, KeyCode::Backspace | KeyCode::Escape);
                let moved = matches!(
                    code,
                    KeyCode::ArrowUp | KeyCode::KeyW | KeyCode::ArrowDown | KeyCode::KeyS
                );
                if moved {
                    self.screen = Screen::Choosing {
                        selected: (selected + 1) % PC_CHOICES.len(),
                    };
                } else if accept && selected == 0 {
                    self.screen = Screen::Leaving { frame: 0 };
                } else if accept || back {
                    // Item storage: the game's own PC menu is already open
                    // underneath, so playing simply goes on.
                    self.muted = self.keys | self.key_cross | self.pad_keys;
                    self.auto_tap = self
                        .session
                        .as_ref()
                        .and_then(|s| s.profile.as_ref())
                        .and_then(|p| p.pc_on.storage_tap.as_deref())
                        .and_then(pad::by_name)
                        .map(|b| close_message(1 << b))
                        .unwrap_or_default();
                    self.screen = Screen::Playing;
                }
            }
            Screen::Earlier { selected, confirm } => {
                let accept = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
                let back = matches!(code, KeyCode::Backspace | KeyCode::Escape);
                let count = self.earlier.len();
                let at = |selected| Screen::Earlier {
                    selected,
                    confirm: false,
                };
                if confirm {
                    if accept {
                        self.go_back(selected, el);
                    } else if back {
                        self.screen = at(selected);
                    }
                } else if back || count == 0 {
                    let selected = self
                        .menu()
                        .iter()
                        .position(|item| *item == Item::Earlier)
                        .unwrap_or(0);
                    self.screen = Screen::Menu {
                        selected,
                        confirm: None,
                    };
                } else if matches!(code, KeyCode::ArrowUp | KeyCode::KeyW) {
                    self.screen = at((selected + count - 1) % count);
                } else if matches!(code, KeyCode::ArrowDown | KeyCode::KeyS) {
                    self.screen = at((selected + 1) % count);
                } else if accept {
                    self.screen = Screen::Earlier {
                        selected: selected.min(count - 1),
                        confirm: true,
                    };
                }
            }
            Screen::Menu { selected, confirm } => {
                let items = self.menu();
                let accept = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
                let back = matches!(code, KeyCode::Backspace | KeyCode::Escape);
                if let Some(item) = confirm {
                    if accept {
                        self.choose(item, el);
                    } else if back {
                        self.screen = Screen::Menu {
                            selected,
                            confirm: None,
                        };
                    }
                } else if back {
                    self.screen = Screen::Playing;
                } else if matches!(code, KeyCode::ArrowUp | KeyCode::KeyW) {
                    let selected = (selected + items.len() - 1) % items.len();
                    self.screen = Screen::Menu {
                        selected,
                        confirm: None,
                    };
                } else if matches!(code, KeyCode::ArrowDown | KeyCode::KeyS) {
                    let selected = (selected + 1) % items.len();
                    self.screen = Screen::Menu {
                        selected,
                        confirm: None,
                    };
                } else if items.get(selected) == Some(&Item::Volume)
                    && matches!(
                        code,
                        KeyCode::ArrowLeft | KeyCode::KeyA | KeyCode::ArrowRight | KeyCode::KeyD
                    )
                {
                    let up = matches!(code, KeyCode::ArrowRight | KeyCode::KeyD);
                    self.set_volume(turned(self.config.volume(), up));
                } else if accept {
                    let item = items[selected.min(items.len() - 1)];
                    if item.question().is_some() {
                        self.screen = Screen::Menu {
                            selected,
                            confirm: Some(item),
                        };
                    } else {
                        self.choose(item, el);
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self) -> Result<()> {
        let menu = self.menu();
        let picture_fit = self.fit();
        let beside = self.beside();
        let banner = self
            .gfx
            .as_ref()
            .map(|g| g.window.inner_size())
            .map_or(0, |s| self.banner(s.width as usize, s.height as usize));
        let Some(g) = self.gfx.as_mut() else {
            return Ok(());
        };
        let size = g.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        g.surface.resize(w, h).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut buffer = g.surface.buffer_mut().map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut c = Canvas {
            pixels: &mut buffer,
            width: size.width as usize,
            height: size.height as usize,
        };
        let scale = c.text_scale();
        let line = ui::line_height(scale);

        let brightness = match self.screen {
            Screen::Leaving { frame } => 256 - 256 * frame.min(FADE_FRAMES) / FADE_FRAMES,
            Screen::Returning { frame } => 256 * frame.min(FADE_FRAMES) / FADE_FRAMES,
            Screen::Away { .. } => 0,
            Screen::Menu { .. } | Screen::Choosing { .. } | Screen::Earlier { .. } => 80,
            _ => 256,
        };
        match &self.session {
            Some(s) => s.core.with_frame(|frame, fw, fh| {
                if beside && fh >= 2 && frame.len() >= fw * fh {
                    let (fw, fh) = ui::side_by_side(frame, fw, fh, &mut self.two_beside);
                    c.game(&self.two_beside, fw, fh, brightness, picture_fit, banner)
                } else {
                    c.game(frame, fw, fh, brightness, picture_fit, banner)
                }
            }),
            None => c.fill(ui::INK),
        }

        let mid = c.height as i32 / 2;
        match self.screen {
            Screen::Twice => {
                c.text_centred(mid - 5 * line, scale * 3, ui::YELLOW, "OMNIBOY");
                let lines = [
                    (ui::CREAM, "Omniboy is already running"),
                    (ui::CREAM, "from this folder"),
                    (ui::SHADE, ""),
                    (ui::SHADE, "Look among your open windows,"),
                    (ui::SHADE, "or in another account"),
                    (ui::SHADE, ""),
                    (ui::SHADE, "Esc closes this one"),
                ];
                for (row, (colour, words)) in lines.into_iter().enumerate() {
                    c.text_centred(mid + (row as i32 - 1) * line, scale, colour, words);
                }
            }
            Screen::NeedGame => {
                // What a taskbar would show, in the corner.
                let now = time_and_battery(&status::clock(), self.battery);
                let x = c.width as i32 - (now.len() as i32 + 1) * 8 * scale;
                c.text(x, line / 2, scale, ui::SHADE, &now);
                let leave = if self.as_desktop && account::SUPPORTED {
                    "Esc to sign out   Delete for the normal desktop"
                } else if self.as_desktop {
                    "Esc to sign out"
                } else {
                    "Esc to quit"
                };
                if self.games.is_empty() {
                    c.text_centred(mid - 4 * line, scale * 3, ui::YELLOW, "OMNIBOY");
                    c.text_centred(mid, scale, ui::CREAM, NO_GAMES[0]);
                    c.text_centred(mid + line, scale, ui::SHADE, NO_GAMES[1]);
                    c.text_centred(mid + 2 * line, scale, ui::SHADE, NO_GAMES[2]);
                    c.text_centred(mid + 3 * line, scale, ui::SHADE, READER_HINT);
                    c.text_centred(mid + 5 * line, scale, ui::SHADE, leave);
                } else {
                    let rows = LIST_ROWS.min(self.games.len());
                    let top = mid - (rows as i32 + 8) * line / 2;
                    c.text_centred(top, scale * 3, ui::YELLOW, "OMNIBOY");
                    // Keep the picked game in view.
                    let first = self
                        .pick
                        .saturating_sub(rows - 1)
                        .min(self.games.len() - rows);
                    let max = (c.width as i32 / (8 * scale)).max(12) as usize - 6;
                    let width = max.min(LIST_WIDTH);
                    let left = (c.width as i32 - (width as i32 + 3) * 8 * scale) / 2;
                    for (row, game) in self.games.iter().skip(first).take(rows).enumerate() {
                        let y = top + (4 + row as i32) * line;
                        let picked = first + row == self.pick;
                        let colour = if picked { ui::YELLOW } else { ui::CREAM };
                        if picked {
                            c.text(left, y, scale, colour, ">");
                        }
                        let name = game
                            .file_stem()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let locked = self.locked.get(first + row) == Some(&true);
                        const MARK: &str = " (encrypted)";
                        let width = width.saturating_sub(if locked { MARK.len() } else { 0 });
                        // The picked game's name is shown whole, bit by
                        // bit when it is long.
                        let mut name = if picked {
                            running(&plain(&name), width, self.picked_for.1).to_string()
                        } else {
                            fit(&name, width)
                        };
                        if locked {
                            name += MARK;
                        }
                        c.text(left + 3 * 8 * scale, y, scale, colour, &name);
                    }
                    let below = top + (5 + rows as i32) * line;
                    let more = self.games.len() - rows;
                    if more > 0 {
                        let text = format!(
                            "{} of {}  Left/Right: next letter",
                            self.pick + 1,
                            self.games.len()
                        );
                        c.text_centred(below - line / 2, scale, ui::SHADE, &text);
                    }
                    c.text_centred(below + line, scale, ui::SHADE, "Enter to play");
                    c.text_centred(
                        below + 2 * line,
                        scale,
                        ui::SHADE,
                        if self.as_desktop {
                            "More games go in the games folder"
                        } else {
                            "Drop a game or a folder of games here"
                        },
                    );
                    c.text_centred(below + 3 * line, scale, ui::SHADE, READER_HINT);
                    c.text_centred(below + 4 * line, scale, ui::SHADE, leave);
                }
            }
            Screen::Menu { selected, confirm } => {
                // Tall enough for the fullest menu: a game that can be
                // taught, has earlier saves, on a system with accounts.
                let rows = (5 + menu.len() as i32).max(10);
                let (bw, bh) = (240 * scale, rows * line + line / 2);
                let (bx, by) = ((c.width as i32 - bw) / 2, mid - bh / 2);
                c.rect(
                    bx - 2 * scale,
                    by - 2 * scale,
                    bw + 4 * scale,
                    bh + 4 * scale,
                    ui::YELLOW,
                );
                c.rect(bx, by, bw, bh, ui::INK);
                c.text_centred(by + line / 2, scale * 2, ui::YELLOW, "OMNIBOY");
                if let Some(s) = &self.session {
                    c.text_centred(by + 5 * line / 2, scale, ui::SHADE, &fit(&s.label, 28));
                }
                if let Some(lines) = confirm.and_then(Item::question) {
                    for (i, text) in lines.iter().enumerate() {
                        c.text_centred(by + (4 + i as i32) * line, scale, ui::CREAM, text);
                    }
                    c.text_centred(
                        by + 8 * line,
                        scale,
                        ui::YELLOW,
                        "Enter  yes     Backspace  no",
                    );
                } else {
                    for (i, item) in menu.iter().enumerate() {
                        let y = by + (4 + i as i32) * line;
                        let colour = if i == selected { ui::YELLOW } else { ui::CREAM };
                        if i == selected {
                            c.text(bx + 4 * line / 2, y, scale, colour, ">");
                        }
                        let label = match item {
                            Item::Screens if beside => SCREENS_BESIDE,
                            item => item.label(),
                        };
                        c.text(bx + 4 * line, y, scale, colour, label);
                        if *item == Item::Volume {
                            let x = bx + 4 * line + (item.label().len() as i32 + 1) * 8 * scale;
                            let step = if self.sound_off {
                                0
                            } else {
                                self.config.volume()
                            };
                            volume_bar(&mut c, x, y, scale, colour, step);
                        }
                    }
                }
                // What a taskbar would show, along the bottom of the box.
                let now = time_and_battery(&status::clock(), self.battery);
                c.text_centred(by + bh - 5 * line / 4, scale, ui::SHADE, &now);
            }
            Screen::Earlier { selected, confirm } => {
                let (bw, bh) = (240 * scale, 12 * line);
                let (bx, by) = ((c.width as i32 - bw) / 2, mid - bh / 2);
                c.rect(
                    bx - 2 * scale,
                    by - 2 * scale,
                    bw + 4 * scale,
                    bh + 4 * scale,
                    ui::YELLOW,
                );
                c.rect(bx, by, bw, bh, ui::INK);
                c.text_centred(by + line / 2, scale * 2, ui::YELLOW, "OMNIBOY");
                c.text_centred(by + 5 * line / 2, scale, ui::SHADE, "Earlier saves");
                let today = earlier::today();
                let count = self.earlier.len();
                if let (true, Some(kept)) = (confirm, self.earlier.get(selected)) {
                    let name = earlier::words(kept, today);
                    c.text_centred(by + 4 * line, scale, ui::YELLOW, &name);
                    for (i, text) in GO_BACK.iter().enumerate() {
                        c.text_centred(by + (6 + i as i32) * line, scale, ui::CREAM, text);
                    }
                    c.text_centred(
                        by + 10 * line,
                        scale,
                        ui::YELLOW,
                        "Enter  yes     Backspace  no",
                    );
                } else {
                    // Keep the picked save in view.
                    let rows = EARLIER_ROWS.min(count);
                    let first = selected.saturating_sub(rows.saturating_sub(1));
                    for (row, kept) in self.earlier.iter().skip(first).take(rows).enumerate() {
                        let y = by + (4 + row as i32) * line;
                        let picked = first + row == selected;
                        let colour = if picked { ui::YELLOW } else { ui::CREAM };
                        if picked {
                            c.text(bx + 4 * line / 2, y, scale, colour, ">");
                        }
                        c.text(
                            bx + 4 * line,
                            y,
                            scale,
                            colour,
                            &earlier::words(kept, today),
                        );
                    }
                    if count > rows {
                        let text = format!("{} of {count}", selected + 1);
                        c.text_centred(by + 21 * line / 2, scale, ui::SHADE, &text);
                    }
                }
            }
            Screen::Choosing { selected } => {
                let (bw, bh) = (200 * scale, 7 * line);
                let (bx, by) = ((c.width as i32 - bw) / 2, mid - bh / 2);
                c.rect(
                    bx - 2 * scale,
                    by - 2 * scale,
                    bw + 4 * scale,
                    bh + 4 * scale,
                    ui::YELLOW,
                );
                c.rect(bx, by, bw, bh, ui::INK);
                c.text_centred(by + line / 2, scale, ui::SHADE, "The PC is on");
                for (i, label) in PC_CHOICES.iter().enumerate() {
                    let y = by + (5 + 3 * i as i32) * line / 2;
                    let colour = if i == selected { ui::YELLOW } else { ui::CREAM };
                    if i == selected {
                        c.text(bx + 2 * line, y, scale, colour, ">");
                    }
                    c.text(bx + 4 * line, y, scale, colour, label);
                }
                c.text_centred(by + 11 * line / 2, scale, ui::SHADE, "Enter  choose");
            }
            _ => {}
        }
        if let (Some(lesson), Screen::Playing) = (&self.lesson, &self.screen) {
            let lines = if lesson.is_taking() {
                ["Looking. Keep the game as it is", "for a moment."]
            } else {
                teach::STEPS[lesson.step().min(teach::STEPS.len() - 1)]
            };
            c.rect(0, 0, c.width as i32, 3 * line, ui::INK);
            c.text_centred(line / 2, scale, ui::YELLOW, lines[0]);
            c.text_centred(3 * line / 2, scale, ui::YELLOW, lines[1]);
        } else if let (Some(reason), Screen::Playing) = (&self.unsaved.reason, &self.screen) {
            let max = (c.width as i32 / (8 * scale)).max(8) as usize;
            c.rect(0, 0, c.width as i32, 3 * line, ui::INK);
            c.text_centred(line / 2, scale, ui::YELLOW, SAVE_TROUBLE);
            c.text_centred(3 * line / 2, scale, ui::YELLOW, &fit(reason, max - 2));
        }
        if let (Some(battery), Screen::Playing) = (self.battery, &self.screen)
            && battery.is_low()
        {
            // The handheld's power light turning red: a small mark in
            // the corner for as long as the battery is low.
            let words = battery.words();
            let wide = (words.len() as i32 + 2) * 8 * scale;
            let (x, y) = (c.width as i32 - wide, c.height as i32 - 3 * line / 2);
            c.rect(x, y, wide, 3 * line / 2, ui::INK);
            c.text(x + 8 * scale, y + line / 4, scale, ui::YELLOW, &words);
        }
        if self.volume_shown > 0 && !matches!(self.screen, Screen::Menu { .. }) {
            // Along the bottom, where neither a lesson nor a warning is.
            let words = if self.sound_off {
                "Sound off"
            } else {
                "Volume"
            };
            let wide = (words.len() as i32 + 1 + i32::from(LOUDEST)) * 8 * scale;
            let x = (c.width as i32 - wide) / 2;
            let y = c.height as i32 - 2 * line;
            c.rect(x - line, y - line / 2, wide + 2 * line, 2 * line, ui::INK);
            c.text(x, y, scale, ui::YELLOW, words);
            let step = if self.sound_off {
                0
            } else {
                self.config.volume()
            };
            let bar = x + (words.len() as i32 + 1) * 8 * scale;
            volume_bar(&mut c, bar, y, scale, ui::YELLOW, step);
        }
        if let Some(note) = &self.note
            && matches!(self.screen, Screen::NeedGame | Screen::Menu { .. })
        {
            // Up to three lines along the bottom, on a strip of their own
            // so they can be read over whatever is there.
            let max = (c.width as i32 / (8 * scale)).max(8) as usize;
            let lines = wrap(note, max - 2, 3);
            let top = c.height as i32 - (lines.len() as i32 + 1) * line;
            c.rect(0, top - line / 2, c.width as i32, c.height as i32, ui::INK);
            for (i, text) in lines.iter().enumerate() {
                c.text_centred(top + i as i32 * line, scale, ui::YELLOW, text);
            }
        }
        buffer.present().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }
}

/// Draws the volume as a row of blocks, one for each step: the steps it
/// is turned up to in `colour`, the rest dim.
fn volume_bar(c: &mut ui::Canvas, x: i32, y: i32, scale: i32, colour: u32, step: u8) {
    for i in 0..LOUDEST {
        let colour = if i < step { colour } else { ui::SHADE };
        let (top, height) = if i < step { (0, 7) } else { (5, 2) };
        c.rect(
            x + i32::from(i) * 8 * scale,
            y + top * scale,
            6 * scale,
            height * scale,
            colour,
        );
    }
}

/// Breaks text into at most `most` lines of at most `max` characters, at
/// spaces where it can. What does not fit is cut off with dots.
fn wrap(text: &str, max: usize, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = fit(text, usize::MAX);
    while !words.is_empty() && lines.len() < most {
        let rest = words.trim_start();
        if rest.len() <= max || lines.len() + 1 == most {
            lines.push(fit(rest, max));
            break;
        }
        // The last space that still leaves the line short enough, or a
        // hard cut inside a word longer than a line.
        let cut = rest[..=max].rfind(' ').filter(|&at| at > 0).unwrap_or(max);
        lines.push(rest[..cut].trim_end().to_string());
        words = rest[cut..].to_string();
    }
    lines
}

/// Text in the letters the built-in font has: plain ASCII. Other
/// characters become question marks.
fn plain(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() && !ch.is_ascii_control() {
                ch
            } else {
                '?'
            }
        })
        .collect()
}

/// Shortens text to at most `max` characters, in the font's letters.
fn fit(text: &str, max: usize) -> String {
    let clean = plain(text);
    if clean.len() <= max {
        clean
    } else {
        format!("{}...", &clean[..max.saturating_sub(3)])
    }
}

/// How long the picked game's name stands still at its beginning and at
/// its end, in frames, when it is too long for the list.
const NAME_RESTS: u32 = 60;
/// Frames for each letter such a name moves on by.
const NAME_STEP: u32 = 8;

/// The `width` letters shown of a name that is longer than that: the name
/// runs through from its beginning to its end and starts over, so that
/// games that differ only late in a long name can be told apart. `since`
/// counts the frames since the game was picked, and `name` is in the
/// font's letters.
fn running(name: &str, width: usize, since: u32) -> &str {
    let over = name.len().saturating_sub(width);
    if over == 0 || !name.is_ascii() {
        return name;
    }
    let run = over as u32 * NAME_STEP;
    let at = since % (NAME_RESTS + run + NAME_RESTS);
    let from = (at.saturating_sub(NAME_RESTS) / NAME_STEP).min(over as u32) as usize;
    &name[from..from + width]
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        // Omniboy's own icon, for the window's corner and wherever the
        // system lists open windows.
        let icon = |times: usize| {
            let side = (icon::SIDE * times) as u32;
            winit::window::Icon::from_rgba(icon::rgba(times), side, side).ok()
        };
        let attributes = Window::default_attributes()
            .with_title("Omniboy")
            .with_window_icon(icon(2))
            .with_inner_size(LogicalSize::new(640.0, 576.0))
            .with_decorations(!self.options.session)
            .with_fullscreen(
                (!self.options.windowed && !self.options.session)
                    .then_some(Fullscreen::Borderless(None)),
            );
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes.with_taskbar_icon(icon(4))
        };
        let made = el
            .create_window(attributes)
            .map_err(anyhow::Error::from)
            .and_then(|window| {
                let window = Rc::new(window);
                let context =
                    softbuffer::Context::new(window.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
                let surface = softbuffer::Surface::new(&context, window.clone())
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                Ok(Gfx { window, surface })
            });
        match made {
            Ok(g) => {
                if self.options.session {
                    // No window manager is running to make the window
                    // fullscreen, so it is placed over the screen by hand.
                    let screen = g
                        .window
                        .current_monitor()
                        .or_else(|| g.window.primary_monitor())
                        .or_else(|| g.window.available_monitors().next());
                    if let Some(screen) = screen {
                        g.window.set_outer_position(screen.position());
                        let _ = g.window.request_inner_size(screen.size());
                    }
                }
                // Windows says through the window that the session is
                // ending.
                #[cfg(windows)]
                {
                    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(RawWindowHandle::Win32(handle)) =
                        g.window.window_handle().map(|h| h.as_raw())
                    {
                        unsafe { trouble::heed_the_session(handle.hwnd.get() as _) };
                    }
                }
                self.gfx = Some(g);
            }
            Err(e) => {
                trouble::tell(&format!("Omniboy could not open its window: {e:#}"));
                self.failed = true;
                el.exit();
                return;
            }
        }
        let game = self
            .options
            .game
            .clone()
            .or_else(|| self.config.game.clone());
        match (&self.claim, game) {
            (Claim::Taken, _) => {
                report!("another Omniboy is already running from this folder");
                self.screen = Screen::Twice;
            }
            // The game played last is not started by itself when it ended
            // Omniboy the last time: the player would never get past it,
            // least of all in an account that starts in the game. A game
            // named on the command line was asked for and is started.
            (_, Some(game))
                if self.options.game.is_none()
                    && never_got_going(&self.places.data).as_deref() == Some(&game) =>
            {
                report!(
                    "{} was being started when Omniboy last ended, so it is not started by itself",
                    game.display()
                );
                self.show_games();
                self.note = Some(not_started_words(&game));
            }
            (_, Some(game)) => self.load_game(&game, el),
            (_, None) => self.show_games(),
        }
        if self.stop_after.is_some() && !matches!(self.screen, Screen::Playing) {
            // Started to play by itself, and there is nothing to play.
            let why = match (&self.screen, &self.note) {
                (Screen::Twice, _) => "another Omniboy is running from this folder".into(),
                (_, Some(note)) => note.clone(),
                _ => "no game was named".into(),
            };
            report!("--frames: no game is running ({why})");
            self.failed = true;
            el.exit();
            return;
        }
        if matches!(self.screen, Screen::NeedGame) && self.note.is_none() {
            self.note = self.config_note.take();
        }
        self.next_tick = Instant::now();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // The hidden window that lends a core its graphics context sends
        // events too. They are not the player's.
        if self.gfx.as_ref().is_some_and(|g| g.window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.close(el),
            WindowEvent::DroppedFile(path) => self.dropped(&path, el),
            WindowEvent::Focused(true) => {
                self.focused = true;
                // Desktop mode: the player picked Omniboy again. The short
                // wait skips focus changes caused by stepping aside itself.
                if let Screen::Away { since, .. } = self.screen
                    && self.mode == Mode::Desktop
                    && since.elapsed() > Duration::from_millis(700)
                {
                    self.come_back();
                }
            }
            WindowEvent::Focused(false) => {
                self.focused = false;
                self.keys = 0;
                self.key_cross = 0;
                self.mouse = Mouse::default();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let reach = self
                    .gfx
                    .as_ref()
                    .map_or(24.0, |g| 24.0 * g.window.scale_factor());
                self.mouse.moved(position.x, position.y, reach);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                if matches!(
                    self.screen,
                    Screen::NeedGame
                        | Screen::Menu { .. }
                        | Screen::Choosing { .. }
                        | Screen::Earlier { .. }
                ) {
                    // In the Omniboy menu a click is Enter or Backspace.
                    let code = match button {
                        MouseButton::Left => Some(KeyCode::Enter),
                        MouseButton::Right => Some(KeyCode::Backspace),
                        _ => None,
                    };
                    if let (Some(code), true) = (code, pressed) {
                        self.key(code, true, None, el);
                        self.key(code, false, None, el);
                    }
                } else {
                    self.mouse.button(button, pressed);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key
                    && !event.repeat
                {
                    self.key(
                        code,
                        event.state == ElementState::Pressed,
                        event.text.as_deref(),
                        el,
                    );
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.draw() {
                    report!("drawing failed: {e:#}");
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Heard here where the system does not ask through the window,
        // and where what it asked through the window was kept waiting.
        self.save_as_asked();
        if self.end_as_asked(el) {
            return;
        }
        let now = Instant::now();
        if now >= self.next_tick {
            self.tick(el);
            if !matches!(self.screen, Screen::Away { .. })
                && let Some(g) = &self.gfx
            {
                g.window.request_redraw();
            }
            self.next_tick += self.frame_time();
            if now > self.next_tick + Duration::from_millis(100) {
                // Fell far behind (the computer slept, a debugger stopped
                // us): carry on from now instead of racing to catch up.
                self.next_tick = now;
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_tick));
    }

    /// The loop is ending. Where Omniboy ended it, the game was saved and
    /// let go of before. On macOS the system ends it too, and no window
    /// hears of that: Quit in the menu bar or the Dock (Cmd+Q), and
    /// signing out. The program is gone right after this, so the game is
    /// saved and left in good order here, as when the window is closed.
    /// There is no holding back at this point.
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if self.session.is_none() {
            return;
        }
        let safe = self.save();
        report!(
            "Omniboy was told to quit: {}",
            if safe {
                "the game is saved"
            } else {
                "the game could not be saved"
            }
        );
        started_well(&self.places.data);
        self.session = None;
    }
}

/// The options that only print something and exit.
const PRINTING: [&str; 7] = [
    "-h",
    "--help",
    "--cores",
    "--version",
    "--try",
    "--read-cartridge",
    "--restore-desktop",
];

/// On Windows, a program without a console window prints nowhere, even
/// when it is started from a terminal. For the options that only print,
/// borrow the console of the terminal Omniboy was started from. Output
/// that is sent to a file or another program is left alone.
#[cfg(windows)]
fn borrow_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    if std::env::args().any(|arg| PRINTING.contains(&arg.as_str())) {
        // Failing only means there is no terminal to print to.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

#[cfg(not(windows))]
fn borrow_console() {
    let _ = PRINTING;
}

fn main() {
    borrow_console();
    trouble::watch_for_faults();
    trouble::watch_for_crashes();
    if let Err(e) = run() {
        trouble::tell(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let Some(options) = parse_args()? else {
        print!("{HELP}");
        return Ok(());
    };
    // Known before anything can go wrong: an account that starts in the
    // game has no desktop to fall back to, which changes what is offered
    // when Omniboy cannot go on.
    let trying = !options.try_games.is_empty() || options.try_here.is_some();
    let playing = !trying && !options.read_cartridge;
    let in_game_account = playing && account::is_desktop();
    trouble::IN_PLACE_OF_A_DESKTOP.store(in_game_account, std::sync::atomic::Ordering::Relaxed);
    let as_desktop = in_game_account || (playing && options.session);
    let mut places = Places::find()?;
    if trying {
        // A trial keeps to a data folder of its own, away from the saves.
        let report_file = places.data.join("try-report.txt");
        places.data = places.data.join("try");
        std::fs::create_dir_all(places.data.join("saves"))?;
        let here = options.try_here.is_some();
        let outcome = trial::Trial {
            places,
            core: options.core,
            wanted: options
                .try_here
                .map_or(options.try_games, |game| vec![game]),
            frames: options.frames.unwrap_or(trial::FRAMES),
            here,
            patience: trial::patience(),
        }
        .run();
        // A game tried here has said its lines as it went, to the trial
        // that started this program, which writes the report.
        if !here {
            print!("{}", outcome.report);
            match std::fs::write(&report_file, &outcome.report) {
                Ok(()) => eprintln!("The report is also in {}", report_file.display()),
                Err(e) => eprintln!("The report could not be written: {e}"),
            }
        }
        std::process::exit(if outcome.tried > 0 && outcome.failed == 0 {
            0
        } else {
            1
        });
    }
    let (config, config_note) = places.load_config();
    if options.read_cartridge {
        #[cfg(feature = "reader")]
        {
            let port = options.reader.or(config.reader);
            let copied = cartridge::run(&places.games, &places.data, port.as_deref());
            std::process::exit(if copied { 0 } else { 1 });
        }
        #[cfg(not(feature = "reader"))]
        bail!("this build of Omniboy cannot read cartridges");
    }
    let log = places.data.join("omniboy.log");
    trouble::keep_short(&log);
    trouble::crashes_are_logged_in(&log);
    let _ = LOG.set(log);
    if let Some(note) = &config_note {
        report!("{note}");
    }
    // With no desktop behind it, the only place to hand the screen to is
    // the login screen.
    let mode = if as_desktop {
        Mode::Login
    } else {
        options
            .handoff
            .or_else(|| config.handoff.as_deref().and_then(Mode::parse))
            .unwrap_or(Mode::Desktop)
    };
    let claim = claim(&places.data);
    let stop_after = options.frames;
    let script = Script::of(&options.keys);
    let zips = zipped::Known::read(&places.data.join(ZIPS_KNOWN));
    let mut app = App {
        claim,
        places,
        options,
        config,
        mode,
        gfx: None,
        session: None,
        screen: Screen::NeedGame,
        games: Vec::new(),
        locked: Vec::new(),
        pick: 0,
        picked_for: (0, 0),
        note: None,
        config_note,
        unsaved: Unsaved::default(),
        keys: 0,
        key_cross: 0,
        pad_keys: 0,
        pad_cross: 0,
        pad_tilt: None,
        pad_before: 0,
        muted: 0,
        auto_tap: VecDeque::new(),
        focused: false,
        #[cfg(feature = "gamepad")]
        gamepads: gamepad::Gamepads::open(),
        as_desktop,
        two_beside: Vec::new(),
        battery: status::battery(),
        battery_looked: 0,
        sound_off: false,
        volume_shown: 0,
        earlier: Vec::new(),
        zips,
        lesson: None,
        set_aside: None,
        ctrl: false,
        shift: false,
        typed: false,
        mouse: Mouse::default(),
        next_tick: Instant::now(),
        frames_since_save: 0,
        played: 0,
        since_start: 0,
        stop_after,
        script,
        ending: false,
        failed: false,
        #[cfg(feature = "audio")]
        audio: None,
        #[cfg(feature = "audio")]
        sound_retry: audio::Retry::new(Instant::now()),
        #[cfg(feature = "reader")]
        reading: None,
    };
    let event_loop = EventLoop::new()?;
    trouble::heed_the_system();
    event_loop.run_app(&mut app)?;
    if app.failed {
        // What went wrong was said when it happened.
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_omniboy_claims_a_data_folder() {
        let dir = std::env::temp_dir().join(format!("omniboy-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = claim(&dir);
        assert!(matches!(first, Claim::Ours(_)));
        assert!(matches!(claim(&dir), Claim::Taken));
        assert!(
            matches!(claim(&dir), Claim::Taken),
            "asking changes nothing"
        );
        // The first one ends: the folder is free again.
        drop(first);
        assert!(matches!(claim(&dir), Claim::Ours(_)));
        // A folder that cannot be claimed does not stop Omniboy.
        assert!(matches!(claim(&dir.join("missing")), Claim::Unknown));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_3d_handhelds_stick_and_direction_buttons_each_get_their_own() {
        let (up, left, a) = (1 << pad::UP, 1 << pad::LEFT, 1 << pad::A);
        // Keys: the directions push the stick all the way.
        assert_eq!(
            circle_pad(up | left | a, 0, None),
            (Stick::Towards(up | left), 0)
        );
        assert_eq!(circle_pad(a, 0, None), (Stick::Towards(0), 0));
        // A controller's direction buttons are the handheld's.
        assert_eq!(circle_pad(up | a, up, None), (Stick::Towards(0), up));
        // Its stick is pushed as far as the player pushes it, and a
        // direction button held with it still counts.
        assert_eq!(
            circle_pad(up | left, left, Some((0.25, 0.5))),
            (Stick::At(0.25, 0.5), left)
        );
        // A direction button that is held but not let through (the game
        // has only just come back) presses nothing.
        assert_eq!(circle_pad(a, up, None), (Stick::Towards(0), 0));
    }

    #[test]
    fn a_click_without_moving_is_a_short_press_of_a() {
        let mut m = Mouse::default();
        m.moved(100.0, 100.0, 24.0);
        m.button(MouseButton::Left, true);
        assert_eq!(m.buttons(), 0, "nothing until the button is let go");
        m.button(MouseButton::Left, false);
        assert_eq!(m.buttons(), 1 << pad::A);
        for _ in 0..Mouse::CLICK_FRAMES {
            m.tick();
        }
        assert_eq!(m.buttons(), 0);
    }

    #[test]
    fn dragging_holds_a_direction_and_is_not_a_click() {
        let mut m = Mouse::default();
        m.moved(100.0, 100.0, 24.0);
        m.button(MouseButton::Left, true);
        m.moved(110.0, 100.0, 24.0);
        assert_eq!(m.buttons(), 0, "inside the dead zone");
        m.moved(160.0, 110.0, 24.0);
        assert_eq!(m.buttons(), 1 << pad::RIGHT);
        m.moved(100.0, 30.0, 24.0);
        assert_eq!(m.buttons(), 1 << pad::UP);
        m.button(MouseButton::Left, false);
        assert_eq!(m.buttons(), 0, "letting go after a drag does not press A");
    }

    #[test]
    fn right_button_is_b_while_held() {
        let mut m = Mouse::default();
        m.button(MouseButton::Right, true);
        assert_eq!(m.buttons(), 1 << pad::B);
        m.button(MouseButton::Right, false);
        assert_eq!(m.buttons(), 0);
    }

    #[test]
    fn a_long_note_is_broken_into_lines_at_spaces() {
        let note = "This copy of the game is still encrypted. Make a decrypted copy \
                    on your own console, then try again.";
        let lines = wrap(note, 40, 3);
        assert_eq!(
            lines,
            [
                "This copy of the game is still",
                "encrypted. Make a decrypted copy on your",
                "own console, then try again."
            ]
        );
        assert!(lines.iter().all(|l| l.len() <= 40));
        assert_eq!(wrap("Short.", 40, 3), ["Short."]);
        assert_eq!(wrap("", 40, 3), Vec::<String>::new());
        // What does not fit in the lines there are is cut off.
        assert_eq!(wrap("one two three four", 9, 2), ["one two", "three ..."]);
        // A word longer than a line is cut where the line ends.
        assert_eq!(wrap("abcdefghijkl mn", 5, 3), ["abcde", "fghij", "kl mn"]);
    }

    #[test]
    fn the_core_list_names_only_cores() {
        let dir = std::env::temp_dir().join(format!("omniboy-cores-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(core_list(&dir).starts_with("no emulator cores in "));
        std::fs::write(dir.join("ABOUT-THE-CORE.txt"), b"text").unwrap();
        std::fs::write(dir.join("b_libretro.so"), b"not a library").unwrap();
        std::fs::write(dir.join("a_libretro.dll"), b"not a library").unwrap();
        let list = core_list(&dir);
        let lines: Vec<&str> = list.lines().collect();
        assert_eq!(lines.len(), 2, "{list}");
        assert!(lines[0].starts_with("a_libretro.dll: could not be loaded ("));
        assert!(lines[1].starts_with("b_libretro.so: could not be loaded ("));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_game_that_never_got_going_is_remembered_until_one_does() {
        let data = std::env::temp_dir().join(format!("omniboy-starting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(never_got_going(&data), None);
        let game = Path::new("/games/Pocket Monsters White Version (long name).nds");
        note_starting(&data, game);
        assert_eq!(never_got_going(&data).as_deref(), Some(game));
        // Found again by an Omniboy started later, for as long as no game
        // has got going.
        assert_eq!(never_got_going(&data).as_deref(), Some(game));
        started_well(&data);
        assert_eq!(never_got_going(&data), None);
        // Nothing to take away is no trouble.
        started_well(&data);
        // The words fit the three lines a note may take in the smallest
        // window, with the longest name they are given.
        let words = not_started_words(game);
        assert!(
            words.starts_with("Pocket Monsters White Versi... did not get going"),
            "{words}"
        );
        assert!(words.ends_with("Enter tries it again."), "{words}");
        assert!(
            wrap(&words, 38, 3)
                .iter()
                .all(|line| !line.ends_with("...")),
            "{words}"
        );
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn why_a_3d_game_is_drawn_by_the_processor_is_said_plainly() {
        assert_eq!(
            why_not_the_card("GDI Generic", (1, 1)),
            "GDI Generic offers OpenGL 1.1, and the core needs 4.3"
        );
        assert_eq!(
            why_not_the_card("Apple M2", (4, 1)),
            "Apple M2 offers OpenGL 4.1, and the core needs 4.3"
        );
        assert_eq!(
            why_not_the_card("GDI Generic", (0, 0)),
            "GDI Generic did not say which OpenGL it offers, and the core needs 4.3"
        );
        assert_eq!(
            why_not_the_card("", (3, 3)),
            "the graphics driver offers OpenGL 3.3, and the core needs 4.3"
        );
        assert_eq!(
            why_not_the_card("NVIDIA GeForce RTX 3060", (4, 6)),
            "the core did not take NVIDIA GeForce RTX 3060 (OpenGL 4.6)"
        );
    }

    #[test]
    fn the_start_screens_words_fit_the_small_window() {
        // 640 pixels of window, letters 16 wide.
        for words in NO_GAMES.iter().chain([&SAVE_TROUBLE, &READER_HINT]) {
            assert!(words.len() <= 40, "{words}");
        }
    }

    #[test]
    fn a_save_that_cannot_be_written_is_said_until_one_can() {
        let full = || std::io::Error::other("No space left on device (os error 28)");
        let asked = std::cell::Cell::new(0);
        let refuses = || {
            asked.set(asked.get() + 1);
            Err(full())
        };
        let takes = || {
            asked.set(asked.get() + 1);
            Ok(())
        };
        let mut unsaved = Unsaved::default();
        // All is well: nothing is said, and the folder is left alone.
        assert!(unsaved.after(Ok(true), refuses));
        assert!(unsaved.after(Ok(false), refuses));
        assert_eq!((unsaved.reason.as_deref(), asked.get()), (None, 0));
        // A save is refused: the game holds progress that is not on the
        // drive, and the reason is kept for the player in few words.
        assert!(!unsaved.after(Err(full()), takes));
        assert_eq!(unsaved.reason.as_deref(), Some("No space left on device"));
        // Nothing new to write does not make it well: the folder is asked,
        // and the warning stays for as long as it refuses.
        assert!(unsaved.after(Ok(false), refuses));
        assert_eq!((unsaved.reason.is_some(), asked.get()), (true, 1));
        assert!(unsaved.after(Ok(false), takes));
        assert_eq!((unsaved.reason.is_some(), asked.get()), (false, 2));
        // So does a save that goes through.
        assert!(!unsaved.after(Err(full()), takes));
        assert!(unsaved.after(Ok(true), refuses));
        assert_eq!((unsaved.reason.is_some(), asked.get()), (false, 2));

        // A game whose folder takes no file is warned about as it starts.
        assert!(Unsaved::at_start(Ok(())).reason.is_none());
        let warned =
            Unsaved::at_start(Err(std::io::Error::other("Access is denied. (os error 5)")));
        assert_eq!(warned.reason.as_deref(), Some("Access is denied"));
    }

    #[test]
    fn leaving_a_game_that_is_not_saved_is_held_back_once() {
        let mut unsaved = Unsaved::default();
        // Saved: every way out is open.
        assert!(unsaved.leave(true, Item::Quit).is_ok());
        // Not saved: the first try is answered with the reason, in words
        // that fit the three lines a note may take in the smallest window.
        unsaved.after(
            Err(std::io::Error::other(
                "There is not enough space on the disk. (os error 112)",
            )),
            || Ok(()),
        );
        let words = unsaved.leave(false, Item::Quit).unwrap_err();
        assert_eq!(
            words,
            "Not saved: There is not enough space on the disk. Choose it again to leave \
             without saving."
        );
        assert!(
            wrap(&words, 38, 3)
                .iter()
                .all(|line| !line.ends_with("...")),
            "{words}"
        );
        // Another way out is a first try of its own.
        assert!(unsaved.leave(false, Item::ChangeGame).is_err());
        // The same one again goes through, and that is used up.
        assert!(unsaved.leave(false, Item::ChangeGame).is_ok());
        assert!(unsaved.leave(false, Item::ChangeGame).is_err());
    }

    #[test]
    fn the_saves_folder_is_asked_whether_it_takes_a_file() {
        let dir = std::env::temp_dir().join(format!("omniboy-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // No such folder: it does not.
        assert!(can_keep_saves(&dir).is_err());
        // A folder takes one, and nothing is left behind in it.
        std::fs::create_dir_all(&dir).unwrap();
        can_keep_saves(&dir).unwrap();
        // On Windows a program that looks at new files may hold the small
        // file for a moment, and it is then left where it is.
        let left = std::fs::read_dir(&dir).unwrap().count();
        assert!(
            left == 0 || (cfg!(windows) && left == 1),
            "{left} files left"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_save_takes_the_old_ones_place_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("omniboy-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let save = dir.join("Game v1.1.sav");
        let files = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        // The first save: that file and nothing beside it.
        write_whole(&save, &[1; 8192]).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), [1; 8192]);
        assert_eq!(files(), ["Game v1.1.sav"]);
        // The next one: the one before is kept once.
        write_whole(&save, &[2; 8192]).unwrap();
        write_whole(&save, &[3; 8192]).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), [3; 8192]);
        assert_eq!(
            std::fs::read(dir.join("Game v1.1.sav.bak")).unwrap(),
            [2; 8192]
        );
        assert_eq!(files(), ["Game v1.1.sav", "Game v1.1.sav.bak"]);
        // A save that cannot be written beside the old one: an error, and
        // the old one is as it was.
        std::fs::create_dir(dir.join("Game v1.1.sav.tmp")).unwrap();
        assert!(write_whole(&save, &[4; 8192]).is_err());
        assert_eq!(std::fs::read(&save).unwrap(), [3; 8192]);

        // Written beside the game: it is on the drive by the time the
        // writing has ended, and the save comes back with how it went.
        std::fs::remove_dir(dir.join("Game v1.1.sav.tmp")).unwrap();
        let writing = Writing::begin(save.clone(), vec![5; 8192]);
        let (written, went) = writing.end();
        went.unwrap();
        assert_eq!(written, [5; 8192]);
        assert_eq!(std::fs::read(&save).unwrap(), [5; 8192]);
        // Let go of without asking, it is waited for all the same.
        drop(Writing::begin(save.clone(), vec![6; 8192]));
        assert_eq!(std::fs::read(&save).unwrap(), [6; 8192]);
        // One that fails says so.
        std::fs::create_dir(dir.join("Game v1.1.sav.tmp")).unwrap();
        let (_, went) = Writing::begin(save.clone(), vec![7; 8192]).end();
        assert!(went.is_err());
        assert_eq!(std::fs::read(&save).unwrap(), [6; 8192]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_held_by_another_program_for_a_moment_is_tried_again() {
        use std::io::{Error, ErrorKind};
        let held = |e: &Error| e.kind() == ErrorKind::PermissionDenied;
        // Let go of after three tries: the fourth goes through.
        let mut tries = 0;
        let went = again_while(
            || {
                tries += 1;
                if tries <= 3 {
                    Err(Error::from(ErrorKind::PermissionDenied))
                } else {
                    Ok(tries)
                }
            },
            held,
        );
        assert_eq!(went.unwrap(), 4);
        // Never let go of: six tries in a little over half a second, and
        // the last answer stands.
        let mut tries = 0;
        let begun = Instant::now();
        let went: std::io::Result<()> = again_while(
            || {
                tries += 1;
                Err(Error::from(ErrorKind::PermissionDenied))
            },
            held,
        );
        assert_eq!(went.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(tries, 6);
        assert!(begun.elapsed() >= Duration::from_millis(600));
        // Any other failure is the answer at once.
        let mut tries = 0;
        let went: std::io::Result<()> = again_while(
            || {
                tries += 1;
                Err(Error::from(ErrorKind::StorageFull))
            },
            held,
        );
        assert_eq!(went.unwrap_err().kind(), ErrorKind::StorageFull);
        assert_eq!(tries, 1);
        // Only Windows says "held by another program" in a way worth
        // waiting for; elsewhere the first answer stands.
        let mut tries = 0;
        let went: std::io::Result<()> = patiently(|| {
            tries += 1;
            Err(Error::from_raw_os_error(32))
        });
        assert!(went.is_err());
        assert_eq!(tries, if cfg!(windows) { 6 } else { 1 });
    }

    #[test]
    fn a_settings_file_that_cannot_be_used_is_set_aside_and_said() {
        let dir = std::env::temp_dir().join(format!("omniboy-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let places = Places {
            program_dir: dir.clone(),
            data: dir.clone(),
            games: dir.join("games"),
        };
        // None yet: the usual settings, and nothing to say.
        let (config, note) = places.load_config();
        assert!(config.recent.is_empty() && note.is_none());

        // A good one is used.
        let good = "handoff = \"login\"\nfolders = [\"D:/Games\"]\n";
        std::fs::write(places.config_file(), good).unwrap();
        let (config, note) = places.load_config();
        assert_eq!(config.handoff.as_deref(), Some("login"));
        assert_eq!(config.folders, [PathBuf::from("D:/Games")]);
        assert!(note.is_none());

        // One with a slip in it is kept under another name, so that the
        // next change of a setting does not write over it.
        let slip = "handoff = \"login\"\nfolders = [\"D:/Games\"\nreader = \"COM5\"\n";
        std::fs::write(places.config_file(), slip).unwrap();
        let (config, note) = places.load_config();
        assert!(config.handoff.is_none() && config.folders.is_empty());
        let note = note.unwrap();
        assert!(note.contains("line 3"), "{note}");
        assert!(note.contains("config-unreadable.toml"), "{note}");
        assert!(!places.config_file().exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("config-unreadable.toml")).unwrap(),
            slip
        );
        // On the start screen it fits the three lines a note may take, in
        // the smallest window.
        assert!(
            wrap(&note, 38, 3).iter().all(|line| !line.ends_with("...")),
            "{note}"
        );

        // The settings written next are a fresh file.
        places.save_config(&config);
        assert!(places.load_config().1.is_none());

        // Settings are put in place whole. What an Omniboy that was cut
        // off in the middle left beside the file does not get in the
        // way, and nothing is left beside the file afterwards.
        let beside = dir.join("config.toml.tmp");
        std::fs::write(&beside, "half of a set").unwrap();
        let changed = Config {
            volume: Some(4),
            folders: vec![PathBuf::from("D:/Games")],
            ..Config::default()
        };
        places.save_config(&changed);
        assert!(!beside.exists());
        let (back, note) = places.load_config();
        assert!(note.is_none());
        assert_eq!((back.volume(), back.folders), (4, changed.folders));
        // Where the file cannot be put in place (here a folder is in
        // the way of the one beside it), it is written the old way.
        std::fs::create_dir(&beside).unwrap();
        std::fs::write(beside.join("in the way"), "").unwrap();
        places.save_config(&Config {
            volume: Some(9),
            ..Config::default()
        });
        assert_eq!(places.load_config().0.volume(), 9);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn long_text_is_shortened_and_kept_ascii() {
        assert_eq!(fit("Pokémon", 20), "Pok?mon");
        assert_eq!(fit("abcdefghij", 6), "abc...");
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn a_long_name_runs_through_the_list_from_beginning_to_end() {
        let name = "Legend of Zelda, The - Link's Awakening DX (USA, Europe) (Rev 2)";
        let width = 30;
        // Short enough: as it is, whenever.
        assert_eq!(running("Yellow", width, 500), "Yellow");
        assert_eq!(running(name, name.len(), 500), name);
        // It rests at its beginning for a second.
        assert_eq!(running(name, width, 0), &name[..30]);
        assert_eq!(running(name, width, NAME_RESTS - 1), &name[..30]);
        // Then it moves on a letter at a time.
        assert_eq!(running(name, width, NAME_RESTS + NAME_STEP), &name[1..31]);
        assert_eq!(
            running(name, width, NAME_RESTS + 5 * NAME_STEP + 3),
            &name[5..35]
        );
        // To its end, where it rests, and then it starts over.
        let over = (name.len() - width) as u32;
        let end = NAME_RESTS + over * NAME_STEP;
        assert_eq!(running(name, width, end), &name[name.len() - 30..]);
        assert_eq!(
            running(name, width, end + NAME_RESTS - 1),
            &name[name.len() - 30..]
        );
        assert_eq!(running(name, width, end + NAME_RESTS), &name[..30]);
        // Every moment shows exactly as many letters as fit, and all of
        // the name is seen in one round.
        let mut seen = vec![false; name.len()];
        for since in 0..end + NAME_RESTS {
            let shown = running(name, width, since);
            assert_eq!(shown.len(), width);
            let from = name.find(shown).unwrap();
            seen[from..from + width].fill(true);
        }
        assert!(seen.iter().all(|&seen| seen));
        // A name in other letters is shown in the font's own.
        assert_eq!(plain("Pok\u{e9}mon \u{65e5}\u{672c}"), "Pok?mon ??");
        assert_eq!(running(&plain("\u{65e5}\u{672c}\u{8a9e}abc"), 4, 0), "???a");
    }

    #[test]
    fn a_long_list_is_skipped_through_by_first_letter() {
        let names = [
            "1942.gb",
            "Alleyway.gb",
            "asteroids.gb",
            "Amazing.gb",
            "Blue.gb",
            "Crystal.gbc",
            "crystal 2.gbc",
            "Yellow.gb",
        ];
        let letters: Vec<Option<char>> = names
            .iter()
            .map(|name| first_letter(Path::new("games").join(name).as_path()))
            .collect();
        assert_eq!(letters[1], Some('a'));
        assert_eq!(letters[2], Some('a'), "capitals and small letters alike");
        // Forward: the first game of the next letter, and the last game
        // when there is no next letter.
        assert_eq!(skip_a_letter(&letters, 0, true), 1);
        assert_eq!(skip_a_letter(&letters, 1, true), 4);
        assert_eq!(skip_a_letter(&letters, 3, true), 4);
        assert_eq!(skip_a_letter(&letters, 4, true), 5);
        assert_eq!(skip_a_letter(&letters, 6, true), 7);
        assert_eq!(skip_a_letter(&letters, 7, true), 7);
        // Back: the first game of this letter, then of the one before.
        assert_eq!(skip_a_letter(&letters, 7, false), 5);
        assert_eq!(skip_a_letter(&letters, 6, false), 5);
        assert_eq!(skip_a_letter(&letters, 5, false), 4);
        assert_eq!(skip_a_letter(&letters, 4, false), 1);
        assert_eq!(skip_a_letter(&letters, 3, false), 1);
        assert_eq!(skip_a_letter(&letters, 1, false), 0);
        assert_eq!(skip_a_letter(&letters, 0, false), 0);
        // No games, or a pick past the end.
        assert_eq!(skip_a_letter(&[], 0, true), 0);
        assert_eq!(skip_a_letter(&letters, 99, false), 99);
    }

    #[test]
    fn a_library_of_thousands_is_listed_at_once() {
        let dir = std::env::temp_dir().join(format!("omniboy-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["Game Boy", "Advance"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for n in 0..4000 {
            let folder = if n % 2 == 0 { "Game Boy" } else { "Advance" };
            let ending = if n % 2 == 0 { "gb" } else { "gba" };
            std::fs::write(dir.join(folder).join(format!("Game {n:04}.{ending}")), b"x").unwrap();
        }
        let begun = Instant::now();
        // The folder named twice, as when it is both dropped and given.
        let games = list_games(&[dir.clone(), dir.clone()], &[]);
        let took = begun.elapsed();
        assert_eq!(games.len(), 4000);
        assert!(games[0].ends_with("Game Boy/Game 0000.gb"));
        assert!(games[3999].ends_with("Advance/Game 3999.gba"));
        // Comparing every game with every other took seconds here. A
        // slow machine gets many times what it takes now.
        assert!(took < Duration::from_secs(2), "{took:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_game_list_holds_the_folder_then_other_recent_games() {
        let dir = std::env::temp_dir().join(format!("omniboy-list-{}", std::process::id()));
        let games = dir.join("games");
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&games).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        for name in ["b two.GBC", "A one.gb", "c three.gba", "notes.txt", "d.sav"] {
            std::fs::write(games.join(name), b"x").unwrap();
        }
        std::fs::write(elsewhere.join("old.gb"), b"x").unwrap();
        let recent = [
            games.join("c three.gba"),
            elsewhere.join("old.gb"),
            elsewhere.join("gone.gb"),
        ];
        let names = |folders: &[PathBuf], recent: &[PathBuf]| -> Vec<String> {
            list_games(folders, recent)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(
            names(std::slice::from_ref(&games), &recent),
            ["A one.gb", "b two.GBC", "c three.gba", "old.gb"]
        );
        assert!(list_games(&[dir.join("missing")], &[]).is_empty());

        // More folders join the list, with the folders right inside them
        // and no deeper, and a game is listed once however often its
        // folder is named.
        let more = dir.join("more");
        std::fs::create_dir_all(more.join("Dual screen/deeper")).unwrap();
        std::fs::write(more.join("Dual screen/b pearl.nds"), b"x").unwrap();
        std::fs::write(more.join("Dual screen/deeper/hidden.nds"), b"x").unwrap();
        std::fs::write(more.join("z last.3ds"), b"x").unwrap();
        let folders = [games.clone(), more.clone(), dir.join("missing"), more];
        assert_eq!(
            names(&folders, &recent),
            [
                "A one.gb",
                "b pearl.nds",
                "b two.GBC",
                "c three.gba",
                "z last.3ds",
                "old.gb"
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod menu_tests {
    #[test]
    fn the_way_out_needs_all_three_keys() {
        use winit::keyboard::KeyCode;
        assert!(super::is_way_out(KeyCode::Delete, true, true));
        assert!(!super::is_way_out(KeyCode::Delete, true, false));
        assert!(!super::is_way_out(KeyCode::Delete, false, true));
        assert!(!super::is_way_out(KeyCode::Backspace, true, true));
    }

    use super::*;

    #[test]
    fn a_save_is_written_once_the_game_has_done_writing_it() {
        let on_drive = [1u8, 2, 3];
        let mut seen = Vec::new();
        // Nothing new.
        assert!(!settled(&on_drive, &on_drive, &mut seen));
        assert!(!settled(&[], &on_drive, &mut seen), "a game without a save");
        // The game is in the middle of saving: each look finds more.
        assert!(!settled(&[9, 2, 3], &on_drive, &mut seen));
        assert!(!settled(&[9, 9, 3], &on_drive, &mut seen));
        assert!(!settled(&[9, 9, 9], &on_drive, &mut seen));
        // The same twice: it is done.
        assert!(settled(&[9, 9, 9], &on_drive, &mut seen));
        // Written, so there is nothing new, and the next change starts
        // from the beginning.
        assert!(!settled(&[9, 9, 9], &[9, 9, 9], &mut seen));
        assert!(seen.is_empty());
        assert!(!settled(&[7, 9, 9], &[9, 9, 9], &mut seen));
        // A game that put back what it had changed.
        assert!(!settled(&[9, 9, 9], &[9, 9, 9], &mut seen));
        assert!(!settled(&[7, 9, 9], &[9, 9, 9], &mut seen), "seen anew");
        assert!(settled(&[7, 9, 9], &[9, 9, 9], &mut seen));
    }

    #[test]
    fn menu_fits_the_situation() {
        // The volume is in every menu of an Omniboy that makes sound.
        let without_volume = |items: Vec<Item>| -> Vec<Item> {
            let sounds = cfg!(feature = "audio");
            assert_eq!(items.contains(&Item::Volume), sounds, "{items:?}");
            items.into_iter().filter(|i| *i != Item::Volume).collect()
        };
        let normal = without_volume(menu_items(false, false, false, false));
        assert_eq!(
            &normal[..4],
            [Item::Back, Item::ChangeGame, Item::Quit, Item::PowerOff]
        );
        let desktop = without_volume(menu_items(true, false, false, false));
        assert_eq!(
            &desktop[..4],
            [Item::Back, Item::ChangeGame, Item::SignOut, Item::PowerOff]
        );
        assert_eq!(normal.contains(&Item::BecomeDesktop), account::SUPPORTED);
        assert_eq!(desktop.contains(&Item::RestoreDesktop), account::SUPPORTED);
        assert!(
            !desktop.contains(&Item::Quit),
            "quitting would leave an empty screen"
        );
        // Earlier saves are offered for a game that has some, and the
        // fullest menu with the line for the time below it still fits
        // the smallest window, which is twenty-four lines tall.
        assert!(!normal.contains(&Item::Earlier));
        let fullest = menu_items(false, true, true, true);
        assert_eq!(
            &fullest[..4],
            [Item::Back, Item::ChangeGame, Item::Teach, Item::Earlier]
        );
        assert!(fullest.len() <= 9, "{fullest:?}");
        // Only a game with two screens is asked how to lay them out.
        assert!(fullest.contains(&Item::Screens));
        assert!(!menu_items(false, true, true, false).contains(&Item::Screens));
        // The volume and the screens come before the entries that
        // leave the game.
        if let Some(at) = fullest.iter().position(|i| *i == Item::Volume) {
            assert_eq!(fullest[at + 1..at + 3], [Item::Screens, Item::Quit]);
        }
    }

    #[test]
    fn the_pen_finds_the_lower_screen_wherever_it_is_drawn() {
        // A picture of both screens at (100, 50), 400 wide and 600 tall
        // when stacked, 800 wide and 300 tall side by side.
        let stacked = (100.0, 50.0, 400.0, 600.0);
        let beside = (100.0, 50.0, 800.0, 300.0);
        let pen_at = |at: (f64, f64), picture, side| {
            let mouse = Mouse {
                at,
                origin: Some(at),
                ..Mouse::default()
            };
            mouse.pen(picture, side)
        };
        // Stacked: the lower half is the touch screen.
        assert_eq!(pen_at((300.0, 500.0), stacked, false), Some((0.5, 0.75)));
        assert_eq!(pen_at((300.0, 200.0), stacked, false), None, "upper screen");
        // Side by side: the right half is. Its middle is the middle of
        // the lower screen as the core has it, and its corners are the
        // lower screen's corners.
        assert_eq!(pen_at((700.0, 200.0), beside, true), Some((0.5, 0.75)));
        assert_eq!(pen_at((500.0, 50.0), beside, true), Some((0.0, 0.5)));
        let (x, y) = pen_at((899.0, 349.0), beside, true).unwrap();
        assert!(x > 0.99 && x < 1.0 && y > 0.99 && y < 1.0, "{x} {y}");
        assert_eq!(pen_at((300.0, 200.0), beside, true), None, "upper screen");
        assert_eq!(pen_at((950.0, 200.0), beside, true), None, "beside it");
        // With the button up there is no pen.
        let idle = Mouse {
            at: (700.0, 200.0),
            ..Mouse::default()
        };
        assert_eq!(idle.pen(beside, true), None);
        // The entry's other wording fits the menu's box as well.
        assert!(SCREENS_BESIDE.len() <= 22);
    }

    #[test]
    fn the_menu_tells_the_time_and_the_battery() {
        // A desktop computer: the time alone.
        assert_eq!(time_and_battery("2:05 PM", None), "2:05 PM");
        let battery = |percent, plugged| Some(status::Battery { percent, plugged });
        assert_eq!(
            time_and_battery("14:05", battery(62, false)),
            "14:05   Battery 62%"
        );
        // The longest it gets fits the menu's box, 29 letters wide.
        let longest = time_and_battery("12:00 PM", battery(100, true));
        assert_eq!(longest, "12:00 PM   Plugged in 100%");
        assert!(longest.len() <= 29);
    }

    #[test]
    fn keys_are_pressed_one_after_another_in_a_run_by_itself() {
        let keys = keys_named("Escape, down Down,ENTER  backspace").unwrap();
        assert_eq!(
            keys,
            [
                KeyCode::Escape,
                KeyCode::ArrowDown,
                KeyCode::ArrowDown,
                KeyCode::Enter,
                KeyCode::Backspace
            ]
        );
        assert!(keys_named("").unwrap().is_empty());
        let unknown = keys_named("Escape,Delete").unwrap_err().to_string();
        assert!(unknown.contains("Delete"), "{unknown}");

        // No keys, no script.
        assert!(Script::of(&[]).is_none());
        // Each key goes down for one frame and comes up the next, the
        // first a second after the start, the rest ten frames apart.
        let mut script = Script::of(&keys[..2]).unwrap();
        let steps: Vec<Step> = (0..100).map(|_| script.step(true)).collect();
        let acted: Vec<(usize, Step)> = steps
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, step)| *step != Step::Nothing)
            .collect();
        assert_eq!(
            acted,
            [
                (60, Step::Press(KeyCode::Escape)),
                (61, Step::Release(KeyCode::Escape)),
                (72, Step::Press(KeyCode::ArrowDown)),
                (73, Step::Release(KeyCode::ArrowDown)),
            ]
        );
        // Back in the game the run goes on for as long as it likes.
        assert!((0..5000).all(|_| script.step(true) == Step::Nothing));
        // Left outside the game it is given up after ten seconds, and a
        // moment in the game in between starts the count again.
        assert!((0..600).all(|_| script.step(false) == Step::Nothing));
        assert_eq!(script.step(true), Step::Nothing);
        assert!((0..600).all(|_| script.step(false) == Step::Nothing));
        assert_eq!(script.step(false), Step::GiveUp);
    }

    #[test]
    fn nothing_beyond_omniboy_is_done_with_nobody_at_the_controls() {
        for item in [
            Item::SignOut,
            Item::PowerOff,
            Item::BecomeDesktop,
            Item::RestoreDesktop,
        ] {
            assert!(!done_unattended(item), "{item:?}");
        }
        for item in [
            Item::Back,
            Item::ChangeGame,
            Item::Quit,
            Item::Teach,
            Item::Earlier,
            Item::Volume,
            Item::Screens,
        ] {
            assert!(done_unattended(item), "{item:?}");
        }
        // Every entry a menu can hold is on one of the two lists.
        for as_desktop in [false, true] {
            for item in menu_items(as_desktop, true, true, true) {
                let safe = matches!(
                    item,
                    Item::Back
                        | Item::ChangeGame
                        | Item::Quit
                        | Item::Teach
                        | Item::Earlier
                        | Item::Volume
                        | Item::Screens
                );
                assert_eq!(done_unattended(item), safe, "{item:?}");
            }
        }
    }

    #[test]
    fn the_volume_is_turned_a_step_at_a_time_and_kept() {
        // Up and down by one, and no further than there are steps.
        assert_eq!(turned(4, true), 5);
        assert_eq!(turned(4, false), 3);
        assert_eq!(turned(LOUDEST, true), LOUDEST);
        assert_eq!(turned(0, false), 0);
        assert_eq!(turned(200, false), LOUDEST - 1);
        let mut step = 0;
        for _ in 0..30 {
            step = turned(step, true);
        }
        assert_eq!(step, LOUDEST);

        // Never set: as loud as it goes, and nothing about it is written
        // into the settings file.
        let config = Config::default();
        assert_eq!(config.volume(), LOUDEST);
        assert!(!toml::to_string(&config).unwrap().contains("volume"));
        // Set: kept in the settings file and read back.
        let config = Config {
            volume: Some(3),
            ..Config::default()
        };
        let text = toml::to_string(&config).unwrap();
        assert!(text.contains("volume = 3"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.volume(), 3);
        // A number written by hand that is no step counts as the loudest.
        let odd: Config = toml::from_str("volume = 40").unwrap();
        assert_eq!(odd.volume(), LOUDEST);
    }

    #[test]
    fn menu_text_fits_the_box() {
        for item in [
            Item::Back,
            Item::ChangeGame,
            Item::Quit,
            Item::SignOut,
            Item::PowerOff,
            Item::BecomeDesktop,
            Item::RestoreDesktop,
            Item::Teach,
            Item::Earlier,
            Item::Volume,
            Item::Screens,
        ] {
            assert!(item.label().len() <= 22, "{}", item.label());
            for line in item.question().into_iter().flatten() {
                assert!(line.len() <= 29, "{line}");
            }
        }
        for line in GO_BACK {
            assert!(line.len() <= 29, "{line}");
        }
        // The longest name an earlier save can have on the screen.
        let longest = earlier::Kept {
            day: Some((2026, 9, 30)),
            file: PathBuf::new(),
        };
        for kept in [
            longest.clone(),
            earlier::Kept {
                day: None,
                ..longest.clone()
            },
        ] {
            for today in [(2026, 9, 30), (2026, 10, 1)] {
                let words = earlier::words(&kept, today);
                assert!(words.len() <= 22, "{words}");
            }
        }
    }
}
