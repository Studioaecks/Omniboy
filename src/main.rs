//! The Omniboy program: window, timing, input, and the bedroom PC loop.

#[cfg(feature = "audio")]
mod audio;

use anyhow::{Context as _, Result, bail};
use omniboy::handoff::{self, Mode};
use omniboy::library::{self, Match, Platform};
use omniboy::profile::{Profile, Watcher};
use omniboy::retro::{self, Core, pad};
use omniboy::ui::{self, Canvas};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

const HELP: &str = "\
Omniboy

Usage: omniboy [GAME FILE] [OPTIONS]

  GAME FILE            A game you dumped from your own cartridge.
                       Remembered for next time. You can also drop the
                       file onto the Omniboy window.
  --core PATH          Emulator core to use instead of the bundled one.
  --handoff MODE       What switching on the bedroom PC does:
                         desktop  step aside to this desktop (default)
                         login    go to the computer's login screen
  --windowed           Start in a window instead of fullscreen.
  -h, --help           Show this text.

Keys: arrows move, X is A, Z is B, Enter is Start, Backspace is Select,
Esc opens the Omniboy menu, F11 switches fullscreen.
";

/// Frames of fade before the screen is handed over, and after it returns.
const FADE_FRAMES: u32 = 30;
/// The battery save is written to disk this often while playing.
const AUTOSAVE_FRAMES: u32 = 600;

#[derive(Default, Serialize, Deserialize)]
struct Config {
    game: Option<PathBuf>,
    handoff: Option<String>,
}

struct Options {
    game: Option<PathBuf>,
    core: Option<PathBuf>,
    handoff: Option<Mode>,
    windowed: bool,
}

fn parse_args() -> Result<Option<Options>> {
    let mut o = Options {
        game: None,
        core: None,
        handoff: None,
        windowed: false,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h") | Some("--help") => return Ok(None),
            Some("--windowed") => o.windowed = true,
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
    Ok(Some(o))
}

/// Omniboy keeps everything it writes in one folder beside the program, so
/// the whole thing can live on a USB drive.
struct Places {
    program_dir: PathBuf,
    data: PathBuf,
}

impl Places {
    fn find() -> Result<Places> {
        let exe = std::env::current_exe()?;
        let program_dir = exe
            .parent()
            .context("the program has no folder")?
            .to_path_buf();
        let data = program_dir.join("omniboy-data");
        std::fs::create_dir_all(data.join("saves"))
            .with_context(|| format!("could not create {}", data.display()))?;
        Ok(Places { program_dir, data })
    }

    fn config_file(&self) -> PathBuf {
        self.data.join("config.toml")
    }

    fn load_config(&self) -> Config {
        std::fs::read_to_string(self.config_file())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save_config(&self, config: &Config) {
        if let Ok(text) = toml::to_string(config) {
            let _ = std::fs::write(self.config_file(), text);
        }
    }

    fn find_core(&self, name: &str, chosen: Option<&Path>) -> Result<PathBuf> {
        if let Some(p) = chosen {
            return Ok(p.to_path_buf());
        }
        if let Some(p) = std::env::var_os("OMNIBOY_CORE") {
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

/// A game that is loaded and running.
struct Session {
    core: Core,
    profile: Option<Profile>,
    watcher: Watcher,
    save_path: PathBuf,
    saved: Vec<u8>,
    /// One line about the game, shown in the menu.
    label: String,
}

impl Session {
    fn start(game: &Path, places: &Places, core_override: Option<&Path>) -> Result<Session> {
        let rom =
            std::fs::read(game).with_context(|| format!("could not read {}", game.display()))?;
        if rom.starts_with(b"PK\x03\x04") {
            bail!("that is a zip archive, unpack the game file first");
        }
        let info = library::identify(&rom, Some(game));
        if info.platform == Platform::Unknown {
            bail!("that does not look like a Game Boy or Game Boy Advance game");
        }
        let profiles = Profile::built_in();
        let found = library::find_profile(&info, &profiles);
        let label = match &found {
            Some((p, Match::Exact)) => p.label.clone(),
            Some((p, Match::TitleOnly)) => format!("{} (unverified)", p.label),
            None => format!(
                "{} (no PC yet)",
                info.title.clone().unwrap_or_else(|| "Unknown game".into())
            ),
        };
        let profile = found.map(|(p, _)| p.clone());

        let core_path = places.find_core("mgba", core_override)?;
        let mut core = Core::start(&core_path, rom, game, &places.data)?;

        let stem = game
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let save_path = places.data.join("saves").join(format!("{stem}.sav"));
        let beside_game = game.with_extension("sav");
        if !save_path.exists() && beside_game.exists() {
            // Work on a copy. The player's own save file is never changed.
            std::fs::copy(&beside_game, &save_path)?;
        }
        let saved = std::fs::read(&save_path).unwrap_or_default();
        if !saved.is_empty() {
            core.load_save_ram(&saved);
        }
        Ok(Session {
            core,
            profile,
            watcher: Watcher::default(),
            save_path,
            saved,
            label,
        })
    }

    /// Writes the battery save if it changed. The previous file is kept
    /// once as `.bak`, and the new one is written whole before it replaces
    /// the old, so a crash or power cut cannot leave half a save.
    fn save(&mut self) {
        let now = self.core.save_ram();
        if now.is_empty() || now == self.saved.as_slice() {
            return;
        }
        let now = now.to_vec();
        let tmp = self.save_path.with_extension("sav.tmp");
        let written = std::fs::write(&tmp, &now).and_then(|_| {
            if self.save_path.exists() {
                std::fs::copy(&self.save_path, self.save_path.with_extension("sav.bak"))?;
            }
            std::fs::rename(&tmp, &self.save_path)
        });
        match written {
            Ok(()) => self.saved = now,
            Err(e) => eprintln!("could not write the save: {e}"),
        }
    }

    fn pc_is_on(&self) -> bool {
        match &self.profile {
            Some(p) => p.pc_on.holds(&|addr| self.core.read(addr)),
            None => false,
        }
    }
}

const MENU: [&str; 3] = ["Back to game", "Save and quit", "Power off"];

enum Screen {
    /// No game is running. Waiting for one to be dropped on the window.
    NeedGame,
    Playing,
    Menu {
        selected: usize,
        confirm_power: bool,
    },
    /// The bedroom PC was switched on: fading out.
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
    /// A line for the player: an error, or a hint.
    note: Option<String>,
    keys: u16,
    next_tick: Instant,
    frames_since_save: u32,
    #[cfg(feature = "audio")]
    audio: Option<audio::Audio>,
}

impl App {
    fn load_game(&mut self, game: &Path) {
        if let Some(mut old) = self.session.take() {
            old.save();
        }
        match Session::start(game, &self.places, self.options.core.as_deref()) {
            Ok(session) => {
                #[cfg(feature = "audio")]
                {
                    self.audio = audio::Audio::open(session.core.sample_rate)
                        .map_err(|e| eprintln!("no sound: {e}"))
                        .ok();
                }
                self.config.game = Some(game.to_path_buf());
                self.places.save_config(&self.config);
                self.session = Some(session);
                self.screen = Screen::Playing;
                self.note = None;
            }
            Err(e) => {
                eprintln!("{e:#}");
                self.note = Some(format!("{e:#}"));
                self.screen = Screen::NeedGame;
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

    fn run_core(&mut self, buttons: u16) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        s.core.set_buttons(buttons);
        s.core.run_frame();
        let samples = s.core.take_audio();
        #[cfg(feature = "audio")]
        if let Some(a) = &self.audio {
            a.push(&samples);
        }
        let _ = samples;
    }

    fn save(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.save();
        }
        self.frames_since_save = 0;
    }

    fn silence(&self) {
        #[cfg(feature = "audio")]
        if let Some(a) = &self.audio {
            a.clear();
        }
    }

    /// Advances Omniboy by one frame.
    fn tick(&mut self, el: &ActiveEventLoop) {
        match self.screen {
            Screen::NeedGame | Screen::Menu { .. } => {}
            Screen::Playing => {
                self.run_core(self.keys);
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                let on = s.pc_is_on();
                if s.watcher.update(on) {
                    self.silence();
                    self.screen = Screen::Leaving { frame: 0 };
                }
                self.frames_since_save += 1;
                if self.frames_since_save >= AUTOSAVE_FRAMES {
                    self.save();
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
                    self.run_core(tap);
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
                Err(e) => {
                    eprintln!("login handoff failed ({e}), stepping aside to the desktop instead")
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

    fn quit(&mut self, el: &ActiveEventLoop) {
        self.save();
        self.session = None;
        el.exit();
    }

    fn key(&mut self, code: KeyCode, pressed: bool, el: &ActiveEventLoop) {
        let button = match code {
            KeyCode::ArrowUp => Some(pad::UP),
            KeyCode::ArrowDown => Some(pad::DOWN),
            KeyCode::ArrowLeft => Some(pad::LEFT),
            KeyCode::ArrowRight => Some(pad::RIGHT),
            KeyCode::KeyX => Some(pad::A),
            KeyCode::KeyZ => Some(pad::B),
            KeyCode::Enter => Some(pad::START),
            KeyCode::Backspace | KeyCode::ShiftRight => Some(pad::SELECT),
            KeyCode::KeyA => Some(pad::L),
            KeyCode::KeyS => Some(pad::R),
            _ => None,
        };
        if let Some(b) = button {
            if pressed {
                self.keys |= 1 << b;
            } else {
                self.keys &= !(1 << b);
            }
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
            Screen::Playing if code == KeyCode::Escape => {
                self.silence();
                self.screen = Screen::Menu {
                    selected: 0,
                    confirm_power: false,
                };
            }
            Screen::NeedGame if code == KeyCode::Escape => self.quit(el),
            Screen::Menu {
                selected,
                confirm_power,
            } => {
                let accept = matches!(code, KeyCode::KeyX | KeyCode::Enter);
                let back = matches!(code, KeyCode::KeyZ | KeyCode::Escape);
                if confirm_power {
                    if accept {
                        self.save();
                        match handoff::power_off() {
                            Ok(()) => self.quit(el),
                            Err(e) => {
                                self.note = Some(format!("Could not power off: {e}"));
                                self.screen = Screen::Menu {
                                    selected,
                                    confirm_power: false,
                                };
                            }
                        }
                    } else if back {
                        self.screen = Screen::Menu {
                            selected,
                            confirm_power: false,
                        };
                    }
                } else if back {
                    self.screen = Screen::Playing;
                } else if code == KeyCode::ArrowUp {
                    self.screen = Screen::Menu {
                        selected: (selected + MENU.len() - 1) % MENU.len(),
                        confirm_power,
                    };
                } else if code == KeyCode::ArrowDown {
                    self.screen = Screen::Menu {
                        selected: (selected + 1) % MENU.len(),
                        confirm_power,
                    };
                } else if accept {
                    match selected {
                        0 => self.screen = Screen::Playing,
                        1 => self.quit(el),
                        _ => {
                            self.screen = Screen::Menu {
                                selected,
                                confirm_power: true,
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self) -> Result<()> {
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
        let line = 12 * scale;

        let brightness = match self.screen {
            Screen::Leaving { frame } => 256 - 256 * frame.min(FADE_FRAMES) / FADE_FRAMES,
            Screen::Returning { frame } => 256 * frame.min(FADE_FRAMES) / FADE_FRAMES,
            Screen::Away { .. } => 0,
            Screen::Menu { .. } => 80,
            _ => 256,
        };
        match &self.session {
            Some(s) => s
                .core
                .with_frame(|frame, fw, fh| c.game(frame, fw, fh, brightness)),
            None => c.fill(ui::INK),
        }

        let mid = c.height as i32 / 2;
        match self.screen {
            Screen::NeedGame => {
                c.text_centred(mid - 4 * line, scale * 3, ui::YELLOW, "OMNIBOY");
                c.text_centred(
                    mid,
                    scale,
                    ui::CREAM,
                    "Drop your game file onto this window",
                );
                c.text_centred(
                    mid + line,
                    scale,
                    ui::SHADE,
                    "Use a game you dumped from your own cartridge",
                );
                c.text_centred(mid + 3 * line, scale, ui::SHADE, "Esc to quit");
            }
            Screen::Menu {
                selected,
                confirm_power,
            } => {
                let (bw, bh) = (240 * scale, 9 * line);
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
                if confirm_power {
                    c.text_centred(by + 4 * line, scale, ui::CREAM, "Power off the computer?");
                    c.text_centred(by + 6 * line, scale, ui::YELLOW, "X  yes        Z  no");
                } else {
                    for (i, item) in MENU.iter().enumerate() {
                        let y = by + (4 + i as i32) * line;
                        let colour = if i == selected { ui::YELLOW } else { ui::CREAM };
                        if i == selected {
                            c.text(bx + 4 * line / 2, y, scale, colour, ">");
                        }
                        c.text(bx + 4 * line, y, scale, colour, item);
                    }
                }
            }
            _ => {}
        }
        if let Some(note) = &self.note
            && matches!(self.screen, Screen::NeedGame | Screen::Menu { .. })
        {
            let max = (c.width as i32 / (8 * scale)).max(8) as usize;
            c.text_centred(
                c.height as i32 - 2 * line,
                scale,
                ui::YELLOW,
                &fit(note, max - 2),
            );
        }
        buffer.present().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }
}

/// Shortens text to at most `max` characters. The built-in font only has
/// plain ASCII, so other characters become question marks.
fn fit(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|ch| {
            if ch.is_ascii() && !ch.is_ascii_control() {
                ch
            } else {
                '?'
            }
        })
        .collect();
    if clean.len() <= max {
        clean
    } else {
        format!("{}...", &clean[..max.saturating_sub(3)])
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Omniboy")
            .with_inner_size(LogicalSize::new(640.0, 576.0))
            .with_fullscreen((!self.options.windowed).then_some(Fullscreen::Borderless(None)));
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
            Ok(g) => self.gfx = Some(g),
            Err(e) => {
                eprintln!("could not open a window: {e:#}");
                el.exit();
                return;
            }
        }
        let game = self
            .options
            .game
            .clone()
            .or_else(|| self.config.game.clone());
        if let Some(game) = game {
            self.load_game(&game);
        }
        self.next_tick = Instant::now();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.quit(el),
            WindowEvent::DroppedFile(path) => self.load_game(&path),
            WindowEvent::Focused(true) => {
                // Desktop mode: the player picked Omniboy again. The short
                // wait skips focus changes caused by stepping aside itself.
                if let Screen::Away { since, .. } = self.screen
                    && self.mode == Mode::Desktop
                    && since.elapsed() > Duration::from_millis(700)
                {
                    self.come_back();
                }
            }
            WindowEvent::Focused(false) => self.keys = 0,
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key
                    && !event.repeat
                {
                    self.key(code, event.state == ElementState::Pressed, el);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.draw() {
                    eprintln!("drawing failed: {e:#}");
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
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
}

fn main() -> Result<()> {
    let Some(options) = parse_args()? else {
        print!("{HELP}");
        return Ok(());
    };
    let places = Places::find()?;
    let config = places.load_config();
    let mode = options
        .handoff
        .or_else(|| config.handoff.as_deref().and_then(Mode::parse))
        .unwrap_or(Mode::Desktop);
    let mut app = App {
        places,
        options,
        config,
        mode,
        gfx: None,
        session: None,
        screen: Screen::NeedGame,
        note: None,
        keys: 0,
        next_tick: Instant::now(),
        frames_since_save: 0,
        #[cfg(feature = "audio")]
        audio: None,
    };
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut app)?;
    Ok(())
}
