//! Trying a game without playing it.
//!
//! `omniboy --try GAME` starts a game the way playing it would, lets it run
//! for ten seconds of game time with nobody at the controls, and says what
//! happened: what the game is, which core ran it and how, how fast it went,
//! and whether a picture and sound came out. It is the quick answer to
//! "does this game work on this computer", for one game or a whole folder.
//!
//! A trial keeps its own data folder, so it never reads or changes the
//! player's saves.

use super::{GL_FOR_3D, Places, Session, gl, list_games, why_not_the_card};
use omniboy::library::Platform;
use omniboy::retro;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::WindowId;

/// Game time each game is given, in frames.
pub const FRAMES: u32 = 600;
/// The longest one game may take to get through them.
const LONGEST: Duration = Duration::from_secs(30);
/// The picture is looked at on every this-many-th frame.
const LOOK_EVERY: u32 = 30;
/// Slower than this share of full speed is too slow to play.
const PLAYABLE: f64 = 0.9;
/// How long one game may take in all, starting included, before it is
/// given up: a core can hang as well as fall over.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long one game may take: `PATIENCE`, or as many seconds as
/// `OMNIBOY_TRY_PATIENCE` says, for a computer that needs longer.
pub fn patience() -> Duration {
    std::env::var("OMNIBOY_TRY_PATIENCE")
        .ok()
        .and_then(|seconds| seconds.trim().parse().ok())
        .map_or(PATIENCE, Duration::from_secs)
}

pub struct Trial {
    pub places: Places,
    pub core: Option<PathBuf>,
    /// Game files and folders of game files, as given.
    pub wanted: Vec<PathBuf>,
    pub frames: u32,
    /// Try the games in this very program. Otherwise Omniboy is started
    /// once more for each game: an emulator core that falls over or hangs
    /// then takes only its own game with it, and the trial goes on to the
    /// next.
    pub here: bool,
    /// How long a game in a program of its own is waited for.
    pub patience: Duration,
}

/// One line of the report about a game.
fn line(what: &str, text: &str) -> String {
    format!("{:<9} {text}\n", format!("{what}:"))
}

/// The lines about one game. Tried in a program of its own, a game has
/// them printed as they come: should its core fall over, what was found
/// out until then has been said.
struct Lines {
    kept: Vec<(&'static str, String)>,
    aloud: bool,
}

impl Lines {
    fn push(&mut self, (what, text): (&'static str, String)) {
        if self.aloud {
            let mut out = std::io::stdout();
            let _ = out.write_all(format!("{MARK}{}", line(what, &text)).as_bytes());
            let _ = out.flush();
        }
        self.kept.push((what, text));
    }
}

/// Put before each line a game's own program prints about the game. Cores
/// print to the same place whatever comes to their mind, and this is how
/// the trial tells the two apart.
const MARK: char = '\u{1e}';

/// What a game's own program printed, told apart: the lines about the
/// game, and what its core printed among them. A core's line can be cut
/// in two by one of ours, because the core's words are kept back and sent
/// a block at a time.
fn told_apart(printed: &str) -> (String, String) {
    let (mut ours, mut cores) = (String::new(), String::new());
    for line in printed.split_inclusive('\n') {
        match line.split_once(MARK) {
            Some((before, about_the_game)) => {
                cores.push_str(before);
                ours.push_str(about_the_game);
            }
            None => cores.push_str(line),
        }
    }
    (ours, cores)
}

/// Reads all that a program started by the trial prints, while it runs.
fn listen<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut all = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut all);
        }
        String::from_utf8_lossy(&all).into_owned()
    })
}

/// The first lines of a report.
fn opening() -> String {
    let mut report = format!("Omniboy {} trying games\n", env!("CARGO_PKG_VERSION"));
    if let Some(names) = names_note() {
        report.push_str(&format!("{names}\n"));
    }
    report
}

/// The heading over a game's lines.
fn heading(game: &Path) -> String {
    format!(
        "\n== {} ==\n",
        game.file_name().unwrap_or_default().to_string_lossy()
    )
}

/// The last line of a report.
fn closing(tried: usize, failed: usize) -> String {
    if tried == 0 {
        "\nNo game files were found to try.\n".into()
    } else {
        format!("\n{} of {tried} started and ran.\n", tried - failed)
    }
}

/// What trying the games came to.
pub struct Outcome {
    pub report: String,
    pub tried: usize,
    pub failed: usize,
}

/// Lends an OpenGL context, or says why it cannot.
type Lender<'a> = dyn FnMut() -> Result<Box<dyn retro::GlHost>, String> + 'a;

impl Trial {
    /// The game files to try: each file given, and every game file in each
    /// folder given and in the folders right inside it.
    fn games(&self) -> Vec<PathBuf> {
        let mut games = Vec::new();
        for path in &self.wanted {
            if path.is_dir() {
                games.extend(list_games(std::slice::from_ref(path), &[]));
            } else {
                games.push(path.clone());
            }
        }
        games
    }

    /// Tries every game with the event loop running, so that a core that
    /// draws with the graphics card can be lent a context.
    pub fn run(self) -> Outcome {
        let games = self.games();
        if !self.here
            && let Ok(program) = std::env::current_exe()
        {
            return self.try_apart(&program, &games);
        }
        struct Runner<'a> {
            trial: &'a Trial,
            games: &'a [PathBuf],
            outcome: Option<Outcome>,
        }
        impl ApplicationHandler for Runner<'_> {
            fn resumed(&mut self, el: &ActiveEventLoop) {
                if self.outcome.is_none() {
                    let mut lend = || match gl::Lent::new(el) {
                        Ok(lent) => Ok(Box::new(lent) as Box<dyn retro::GlHost>),
                        Err(e) => Err(format!("{e:#}")),
                    };
                    self.outcome = Some(self.trial.try_all(self.games, &mut lend));
                }
                el.exit();
            }
            fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        }
        let mut runner = Runner {
            trial: &self,
            games: &games,
            outcome: None,
        };
        if let Ok(event_loop) = EventLoop::new() {
            let _ = event_loop.run_app(&mut runner);
        }
        // With no screen to open an event loop on, the games are tried
        // without a graphics card.
        runner.outcome.unwrap_or_else(|| {
            self.try_all(&games, &mut || {
                Err("there is no screen to ask for a graphics card on".into())
            })
        })
    }

    /// Tries every game in a program of its own, one after the other.
    fn try_apart(&self, program: &Path, games: &[PathBuf]) -> Outcome {
        let mut report = opening();
        let mut failed = 0;
        for game in games {
            let (lines, ok) = self.try_in_its_own(program, game);
            report.push_str(&heading(game));
            report.push_str(&lines);
            failed += usize::from(!ok);
        }
        report.push_str(&closing(games.len(), failed));
        Outcome {
            report,
            tried: games.len(),
            failed,
        }
    }

    /// Starts Omniboy once more to try one game, waits for it and returns
    /// the game's lines. A program that falls over, or does not come
    /// back, is one more thing found out about the game.
    fn try_in_its_own(&self, program: &Path, game: &Path) -> (String, bool) {
        let mut command = Command::new(program);
        command
            .arg("--try-here")
            .arg(game)
            .args(["--frames", &self.frames.to_string()]);
        if let Some(core) = &self.core {
            command.arg("--core").arg(core);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                let why = format!("was not tried: Omniboy could not start itself once more ({e})");
                return (line("result", &why), false);
            }
        };
        let (printed, said) = (listen(child.stdout.take()), listen(child.stderr.take()));
        let begun = Instant::now();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if begun.elapsed() < self.patience => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let (mut lines, chatter) = told_apart(&printed.join().unwrap_or_default());
        let said = said.join().unwrap_or_default();
        // What the core and Omniboy said along the way is not part of the
        // report: it goes beside it.
        eprint!("{chatter}{said}");
        let ok = match ended {
            Some(status) if status.success() => true,
            // Tried, and found wanting in its own words.
            Some(status) if status.code() == Some(1) && lines.contains("result:") => false,
            Some(status) => {
                let why = said
                    .lines()
                    .rev()
                    .find(|line| line.starts_with("Omniboy was stopped by a fault"))
                    // A trial has no save to speak of.
                    .map(|line| line.split(" Omniboy could not save").next().unwrap_or(line))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("it ended without a word ({status})"));
                lines.push_str(&line("result", &format!("stops Omniboy: {why}")));
                false
            }
            None => {
                let why = format!(
                    "did not finish in {} s and was stopped: the core may have hung \
                     (OMNIBOY_TRY_PATIENCE=600 waits ten minutes)",
                    self.patience.as_secs()
                );
                lines.push_str(&line("result", &why));
                false
            }
        };
        (lines, ok)
    }

    fn try_all(&self, games: &[PathBuf], lend: &mut Lender) -> Outcome {
        let mut report = opening();
        let mut failed = 0;
        for game in games {
            let (lines, ok) = self.try_one(game, lend);
            report.push_str(&heading(game));
            for (what, text) in lines {
                report.push_str(&line(what, &text));
            }
            failed += usize::from(!ok);
        }
        report.push_str(&closing(games.len(), failed));
        Outcome {
            report,
            tried: games.len(),
            failed,
        }
    }

    /// Starts one game, runs it and describes what happened as lines of
    /// (what, text). The flag is false when the game did not start or
    /// showed nothing.
    fn try_one(&self, game: &Path, lend: &mut Lender) -> (Vec<(&'static str, String)>, bool) {
        let mut lines = Lines {
            kept: Vec::new(),
            aloud: self.here,
        };
        let mut gl_version = None;
        let mut gl_name = String::new();
        let mut gl_problem = None;
        let mut lend_and_note = || match lend() {
            Ok(lent) => {
                gl_version = Some(lent.version());
                gl_name = lent.name();
                Some(lent)
            }
            Err(problem) => {
                gl_problem = Some(problem);
                None
            }
        };
        let begun = Instant::now();
        let started = Session::start(game, &self.places, self.core.as_deref(), &mut lend_and_note);
        let mut session = match started {
            Ok(session) => session,
            Err(e) => {
                lines.push(("result", format!("does not start: {e:#}")));
                return (lines.kept, false);
            }
        };
        let start_time = begun.elapsed();
        let system = match session.info.platform {
            Platform::GameBoy => "Game Boy or Game Boy Color",
            Platform::GameBoyAdvance => "Game Boy Advance",
            Platform::DualScreen => "dual-screen handheld",
            Platform::DualScreen3D => "3D dual-screen handheld",
            Platform::Unknown => "unknown",
        };
        lines.push(("system", system.into()));
        lines.push((
            "title",
            session.info.title.clone().unwrap_or_else(|| "none".into()),
        ));
        lines.push((
            "PC",
            match (&session.profile, session.teachable) {
                (Some(p), false) => format!("{}, built in", p.label),
                (Some(p), true) => format!("{}; Teach the PC can replace it", p.label),
                (None, _) => "not known yet: show it with Teach the PC".into(),
            },
        ));
        lines.push((
            "core",
            retro::describe(&session.core_file)
                .unwrap_or_else(|e| format!("{} ({e})", session.core_file.display())),
        ));
        lines.push((
            "drawing",
            match (session.core.uses_gl(), gl_version) {
                (true, Some((major, minor))) if gl_name.is_empty() => {
                    format!("with the graphics card (OpenGL {major}.{minor})")
                }
                (true, Some((major, minor))) => {
                    format!("with the graphics card ({gl_name}, OpenGL {major}.{minor})")
                }
                (true, None) => "with the graphics card".into(),
                // A game of the 3D handheld would rather have had one.
                (false, Some(version)) => format!(
                    "by the processor alone: {}",
                    why_not_the_card(&gl_name, version)
                ),
                (false, None) => match &gl_problem {
                    Some(problem) => format!(
                        "by the processor alone: no graphics card could be asked ({problem})"
                    ),
                    None => "by the processor alone".into(),
                },
            },
        ));
        let no_card = !session.core.uses_gl() && (gl_problem.is_some() || gl_version.is_some());
        let too_old = gl_version.is_some_and(|version| version < GL_FOR_3D);

        // Run it, looking at the picture now and then.
        let mut looks = HashSet::new();
        let mut sound = false;
        let mut ran = 0;
        let running = Instant::now();
        while ran < self.frames && running.elapsed() < LONGEST {
            session.core.run_frame();
            ran += 1;
            sound |= session.core.take_audio().iter().any(|&s| s != 0);
            if ran % LOOK_EVERY == 0 {
                looks.insert(session.core.with_frame(|frame, _, _| fingerprint(frame)));
            }
        }
        let took = running.elapsed().as_secs_f64().max(1e-6);
        let speed = ran as f64 / took / session.core.fps;
        let slow = speed < PLAYABLE;
        lines.push((
            "ran",
            format!(
                "{ran} of {} frames in {took:.1} s after {:.1} s to start: {speed:.2} times full speed{}",
                self.frames,
                start_time.as_secs_f64(),
                if slow { ", too slow to play" } else { "" }
            ),
        ));
        let (width, height, colours) = session.core.with_frame(|frame, w, h| {
            let colours: HashSet<u32> = frame.iter().take(w * h).copied().collect();
            (w, h, colours.len())
        });
        let blank = width == 0 || (colours <= 1 && looks.len() <= 1);
        // A game of the 3D handheld may be drawn finer than the handheld
        // did, when the screen has room and the graphics card draws it.
        let finer = match session.info.platform {
            Platform::DualScreen3D => width / 400,
            _ => 1,
        };
        lines.push((
            "picture",
            if width == 0 {
                "none came out".into()
            } else {
                format!(
                    "{width} x {height}{}, {colours} colours at the end, {} different pictures in {} looks{}",
                    if finer > 1 {
                        format!(" ({finer} times the handheld's own size)")
                    } else {
                        String::new()
                    },
                    looks.len(),
                    ran / LOOK_EVERY,
                    if blank { ": nothing was drawn" } else { "" }
                )
            },
        ));
        lines.push(("sound", if sound { "yes" } else { "silent so far" }.into()));
        let ram = match session.info.platform {
            Platform::GameBoy => 0xC000,
            Platform::DualScreen3D => 0x0800_0000,
            _ => 0x0200_0000,
        };
        lines.push((
            "memory",
            if session.core.read(ram).is_some() {
                "readable"
            } else {
                "not shown by this core: Teach the PC goes by the picture"
            }
            .into(),
        ));
        lines.push((
            "result",
            if blank {
                "starts, but shows nothing"
            } else if slow {
                "starts and runs, but too slowly"
            } else {
                "starts and runs"
            }
            .into(),
        ));
        if slow && finer > 1 {
            lines.push((
                "advice",
                "set OMNIBOY_3DS_SCALE=1 to draw it at the handheld's own size, which is faster"
                    .into(),
            ));
        }
        // Not on a Mac: there no driver is to be had, and none would bring
        // the OpenGL this core needs.
        if stands_in_for_a_card(&gl_name) && !cfg!(target_os = "macos") {
            lines.push((
                "advice",
                format!(
                    "\"{gl_name}\" is a program that draws with the processor, not a graphics \
                     card: install the graphics card's own driver and games of the 3D handheld \
                     will run faster"
                ),
            ));
        } else if cfg!(windows) && no_card && (gl_problem.is_some() || too_old) {
            // On Windows a card whose own driver is missing is the usual
            // reason for no OpenGL, or for a very old one.
            lines.push((
                "advice",
                "installing the graphics card's own driver (from Intel, AMD or NVIDIA) usually \
                 brings a newer OpenGL, and games of the 3D handheld then run faster"
                    .into(),
            ));
        }
        (lines.kept, !blank)
    }
}

/// On Windows: how the system reads a file name that a core hands it the
/// old way. Omniboy gives cores names in UTF-8 and asks Windows to read
/// them so. The packaged cores do not depend on it, but another core
/// may, and an older Windows does not listen: then a game or folder with
/// letters outside the system's own alphabet may not be found.
#[cfg(windows)]
fn names_note() -> Option<String> {
    const UTF_8: u32 = 65001;
    let page = unsafe { windows_sys::Win32::Globalization::GetACP() };
    Some(if page == UTF_8 {
        "File names reach the cores as Unicode (UTF-8).".into()
    } else {
        format!(
            "This Windows reads file names from cores in code page {page}, not as Unicode: \
             if a game is not found, try it from a folder named in plain letters."
        )
    })
}

/// Elsewhere file names are UTF-8 to begin with.
#[cfg(not(windows))]
fn names_note() -> Option<String> {
    None
}

/// Whether the name a driver gives for what draws is that of a program
/// drawing with the processor in a graphics card's place: Mesa's llvmpipe
/// and softpipe, the drivers Windows and macOS keep for a card they do not
/// know, and SwiftShader.
fn stands_in_for_a_card(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "llvmpipe",
        "softpipe",
        "swiftshader",
        "gdi generic",
        "microsoft basic render",
        "software rasterizer",
        "software renderer",
    ]
    .iter()
    .any(|stand_in| name.contains(stand_in))
}

/// A number that changes when the picture does.
fn fingerprint(frame: &[u32]) -> u64 {
    frame.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &p| {
        (hash ^ p as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_a_graphics_cards_place_is_known_by_its_name() {
        for stand_in in [
            "llvmpipe (LLVM 20.1.2, 256 bits)",
            "softpipe",
            "GDI Generic",
            "Microsoft Basic Render Driver",
            "Google SwiftShader",
            "Apple Software Renderer",
        ] {
            assert!(stands_in_for_a_card(stand_in), "{stand_in}");
        }
        for card in [
            "",
            "NVIDIA GeForce RTX 3060/PCIe/SSE2",
            "AMD Radeon RX 6600 (radeonsi, navi23, LLVM 17.0.6, DRM 3.57)",
            "Intel(R) UHD Graphics 620",
            "Mesa Intel(R) Xe Graphics (TGL GT2)",
            "Apple M2",
        ] {
            assert!(!stands_in_for_a_card(card), "{card}");
        }
    }

    #[test]
    fn a_cores_own_words_are_kept_out_of_the_report() {
        let printed = format!(
            "{MARK}system:   dual-screen handheld\nMicrophone inited.\nROM cr{MARK}result:   starts and runs\nc: 9BE0\n"
        );
        let (ours, cores) = told_apart(&printed);
        assert_eq!(
            ours,
            "system:   dual-screen handheld\nresult:   starts and runs\n"
        );
        assert_eq!(cores, "Microphone inited.\nROM crc: 9BE0\n");
        assert_eq!(told_apart(""), (String::new(), String::new()));
    }

    #[test]
    fn a_fingerprint_follows_the_picture() {
        let a = vec![0x112233u32; 64];
        let mut b = a.clone();
        assert_eq!(fingerprint(&a), fingerprint(&b));
        b[40] = 0x112234;
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn a_file_that_is_no_game_is_reported_and_counted() {
        let dir = std::env::temp_dir().join(format!("omniboy-try-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data/saves")).unwrap();
        std::fs::create_dir_all(dir.join("games")).unwrap();
        std::fs::write(dir.join("games/letter.gb"), b"this is not a game").unwrap();
        std::fs::write(dir.join("games/notes.txt"), b"nor is this").unwrap();
        let trial = Trial {
            places: Places {
                program_dir: dir.clone(),
                data: dir.join("data"),
                games: dir.join("games"),
            },
            core: None,
            wanted: vec![dir.join("games")],
            frames: FRAMES,
            here: true,
            patience: PATIENCE,
        };
        // A folder is tried game file by game file.
        assert_eq!(trial.games(), [dir.join("games/letter.gb")]);
        let outcome = trial.try_all(&trial.games(), &mut || Err("no screen".into()));
        assert_eq!((outcome.tried, outcome.failed), (1, 1));
        assert!(
            outcome.report.contains("== letter.gb =="),
            "{}",
            outcome.report
        );
        assert!(outcome.report.contains("result:   does not start: "));
        assert!(outcome.report.contains("0 of 1 started and ran."));
        std::fs::remove_dir_all(&dir).ok();
    }
}
