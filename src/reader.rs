//! Reading a cartridge through a USB cartridge reader.
//!
//! The reader Omniboy knows is the Epilogue GB Operator. To the computer it
//! is a serial port, so it needs no driver. Omniboy asks it which cartridge
//! is in the slot, then copies the game and its save into the games folder,
//! where they are a game file like any other.
//!
//! Omniboy only ever reads. The commands that write to a cartridge or
//! change the reader itself are not in this file, and `Ask` cannot name
//! them.
//!
//! Epilogue does not publish how the reader is spoken to. What is here
//! follows what others worked out and published: the gbopyrator project by
//! N0ciple (MIT licence) and the notes by jaames, both on GitHub. They
//! cover Game Boy and Game Boy Color cartridges only, and so does this.

use crate::library::{self, Match};
use crate::profile::Profile;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The reader's USB names, as (vendor, product): the three it has had
/// under its own vendor number, then the one of its first firmware.
pub const KNOWN: [(u16, u16); 4] = [
    (0x16D0, 0x123B),
    (0x16D0, 0x123C),
    (0x16D0, 0x123D),
    (0x1D50, 0x6018),
];

/// Everything the reader is told is this long.
const PACKET: usize = 64;
/// The part of a packet that carries the message. A check value of four
/// bytes follows it.
const BODY: usize = 60;
/// A game arrives in runs of this many bytes. After each run the reader
/// waits to be told to go on.
const RUN: usize = 320 * PACKET;
/// Bytes taken at a time while copying, so progress can be shown. Runs
/// are a whole number of these.
const PART: usize = 16 * PACKET;
/// How long the reader may stay silent before Omniboy gives up on it.
const PATIENCE: Duration = Duration::from_secs(5);
/// Silence this long means the reader has said all it had to say.
const QUIET: Duration = Duration::from_millis(150);
/// The largest game and save a Game Boy cartridge can hold.
const LARGEST_GAME: usize = 8 << 20;
const LARGEST_SAVE: usize = 128 << 10;

/// What went wrong, in words for the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No reader is plugged in, as far as Omniboy can tell.
    NoReader,
    /// The reader is there but its port did not open.
    Shut(String),
    NoCartridge,
    /// A Game Boy Advance cartridge, which nobody has worked out yet.
    Advance,
    /// The reader stopped answering.
    Silent {
        doing: &'static str,
        got: usize,
        of: usize,
    },
    /// The reader said something Omniboy does not understand.
    Strange(String),
    /// The game did not arrive whole, twice.
    Unclean,
    /// The connection itself failed.
    Wire(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NoReader if cfg!(any(windows, target_os = "linux")) => write!(
                f,
                "No GB Operator was found. Plug it in, and close the Playback app if it is open."
            ),
            // Finding it on macOS has not been tried with a real reader.
            Problem::NoReader if cfg!(target_os = "macos") => write!(
                f,
                "No GB Operator was found. Plug it in, and close the Playback app if it is open. \
                 If it is plugged in, name its port with --reader, as the README shows."
            ),
            Problem::NoReader => write!(
                f,
                "On this system Omniboy cannot find the GB Operator by itself. \
                 Name its port with --reader, as the README shows."
            ),
            Problem::Shut(why) if cfg!(target_os = "linux") => write!(
                f,
                "The GB Operator did not open ({why}). Close the Playback app if it is open. \
                 Your account may also need to be in the group that owns the port: see the README."
            ),
            Problem::Shut(why) => write!(
                f,
                "The GB Operator did not open ({why}). Close the Playback app and try again."
            ),
            Problem::NoCartridge => write!(
                f,
                "There is no cartridge in the reader, or it is not pushed in all the way."
            ),
            Problem::Advance => write!(
                f,
                "That is not a Game Boy or Game Boy Color cartridge. Omniboy cannot read \
                 Game Boy Advance cartridges yet: copy that one with the Playback app."
            ),
            Problem::Silent { doing, got, of } => write!(
                f,
                "The reader stopped answering while {doing} ({got} of {of} bytes). \
                 Unplug it, plug it in again and try once more."
            ),
            Problem::Strange(what) => write!(
                f,
                "The reader answered in a way Omniboy does not understand: {what}."
            ),
            Problem::Unclean => write!(
                f,
                "The cartridge did not read cleanly. Take it out, blow off the dust, \
                 push it in firmly and try again."
            ),
            Problem::Wire(why) => write!(f, "The connection to the reader failed: {why}."),
        }
    }
}

/// The wire to a reader. Bytes go out, bytes come back.
pub trait Link {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Problem>;
    /// Waits up to `wait` for bytes from the reader, adds them to `into`
    /// and says how many came: none when the reader stayed silent.
    fn receive(&mut self, into: &mut Vec<u8>, wait: Duration) -> Result<usize, Problem>;
}

/// The three things Omniboy asks of a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Which cartridge is in the slot.
    Cartridge,
    /// The game, this many bytes of it.
    Game(usize),
    /// The save, this many bytes of it.
    Save(usize),
}

/// The check value the reader wants at the end of a packet: CRC-32 as
/// MPEG-2 uses it.
fn check_value(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

impl Ask {
    fn packet(self) -> [u8; PACKET] {
        let mut packet = [0u8; PACKET];
        match self {
            Ask::Cartridge => packet[0] = 0x04,
            Ask::Game(size) => {
                packet[0] = 0x00;
                packet[2..6].copy_from_slice(&(size as u32).to_le_bytes());
            }
            Ask::Save(size) => {
                packet[0] = 0x02;
                packet[5..9].copy_from_slice(&(size as u32).to_le_bytes());
            }
        }
        let check = check_value(&packet[..BODY]);
        packet[BODY..].copy_from_slice(&check.to_le_bytes());
        packet
    }
}

/// What the reader says about the cartridge in its slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cartridge {
    pub game_size: usize,
    pub save_size: usize,
    /// The cartridge type from its header: which memory chip it has.
    pub kind: u8,
    /// The reader's whole answer, for the notes.
    pub said: Vec<u8>,
}

impl Cartridge {
    fn from_answer(said: &[u8]) -> Result<Cartridge, Problem> {
        let strange = |what: &str| Problem::Strange(format!("{what} ({})", hex(said)));
        if said.len() < 20 {
            return Err(strange("a short answer"));
        }
        if said[3] == 0 && said[4] == 0 {
            return Err(Problem::NoCartridge);
        }
        if said[2] != 0x20 {
            return Err(Problem::Advance);
        }
        let number = |at: usize| {
            usize::from(said[at]) | usize::from(said[at + 1]) << 8 | usize::from(said[at + 2]) << 16
        };
        let (game_size, save_size) = (number(5), number(9));
        if !game_size.is_power_of_two() || !(0x8000..=LARGEST_GAME).contains(&game_size) {
            return Err(strange("a game size no cartridge has"));
        }
        if save_size > LARGEST_SAVE {
            return Err(strange("a save size no cartridge has"));
        }
        Ok(Cartridge {
            game_size,
            save_size,
            kind: said[14],
            said: said.to_vec(),
        })
    }

    /// The memory chip, as it is usually named.
    pub fn chip(&self) -> &'static str {
        match self.kind {
            0x00 | 0x08 | 0x09 => "no mapper",
            0x01..=0x03 => "MBC1",
            0x05 | 0x06 => "MBC2",
            0x0B..=0x0D => "MMM01",
            0x0F..=0x13 => "MBC3",
            0x19..=0x1E => "MBC5",
            0x20 => "MBC6",
            0x22 => "MBC7",
            0xFC => "camera",
            0xFD => "TAMA5",
            0xFE => "HuC3",
            0xFF => "HuC1",
            _ => "unknown",
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Which part of the copying is under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Game,
    /// The game once more, because the first copy did not check out.
    GameAgain,
    Save,
}

/// A cartridge as copied: the game, and the save if the cartridge has one.
#[derive(Debug, Clone)]
pub struct Copied {
    pub cartridge: Cartridge,
    pub game: Vec<u8>,
    pub save: Option<Vec<u8>>,
    /// The game came out the same twice, but not as the sum in its own
    /// header says it should be. A few cartridges are like that. A worn
    /// contact that fails the same way each time looks like that too.
    pub doubtful: bool,
}

/// A conversation with a reader.
pub struct Reader<'a> {
    link: &'a mut dyn Link,
    /// Bytes that came from the reader and were not asked for yet.
    waiting: Vec<u8>,
    /// What was said in both directions, for finding out what went wrong
    /// on a reader Omniboy has not met. Game and save bytes are left out.
    pub notes: Vec<String>,
}

impl<'a> Reader<'a> {
    pub fn new(link: &'a mut dyn Link) -> Reader<'a> {
        Reader {
            link,
            waiting: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// The next `count` bytes from the reader.
    fn take(&mut self, count: usize, doing: &'static str) -> Result<Vec<u8>, Problem> {
        while self.waiting.len() < count {
            if self.link.receive(&mut self.waiting, PATIENCE)? == 0 {
                let got = self.waiting.len();
                self.notes.push(format!(
                    "silence while {doing}: {got} of {count} bytes came ({})",
                    hex(&self.waiting[..got.min(PACKET)])
                ));
                self.waiting.clear();
                return Err(Problem::Silent {
                    doing,
                    got,
                    of: count,
                });
            }
        }
        let rest = self.waiting.split_off(count);
        Ok(std::mem::replace(&mut self.waiting, rest))
    }

    /// Throws away whatever the reader still has to say.
    fn hush(&mut self) -> Result<(), Problem> {
        let mut thrown = std::mem::take(&mut self.waiting);
        while thrown.len() < 4 * RUN && self.link.receive(&mut thrown, QUIET)? > 0 {}
        if !thrown.is_empty() {
            self.notes.push(format!(
                "left over: {} bytes ({})",
                thrown.len(),
                hex(&thrown[..thrown.len().min(PACKET)])
            ));
        }
        Ok(())
    }

    /// Sends one packet and takes the reader's acknowledgement of it.
    fn tell(&mut self, packet: &[u8; PACKET], doing: &'static str) -> Result<(), Problem> {
        self.notes.push(format!("sent {}", hex(packet)));
        self.link.send(packet)?;
        let heard = self.take(PACKET, doing)?;
        self.notes.push(format!("heard {}", hex(&heard)));
        Ok(())
    }

    /// Asks which cartridge is in the slot.
    pub fn cartridge(&mut self) -> Result<Cartridge, Problem> {
        self.hush()?;
        self.tell(&Ask::Cartridge.packet(), "asking for the cartridge")?;
        let said = self.take(BODY, "asking for the cartridge")?;
        self.notes.push(format!("cartridge {}", hex(&said)));
        self.hush()?;
        let cartridge = Cartridge::from_answer(&said);
        if let Err(problem) = &cartridge {
            self.notes.push(format!("{problem:?}"));
        }
        cartridge
    }

    /// Copies the game. `progress` hears how many bytes have come, of how
    /// many.
    pub fn game(
        &mut self,
        cartridge: &Cartridge,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<Vec<u8>, Problem> {
        const DOING: &str = "copying the game";
        let size = cartridge.game_size;
        self.hush()?;
        self.tell(&Ask::Game(size).packet(), DOING)?;
        // The reader starts, and goes on after each run, when it is sent
        // an empty packet.
        let go_on = [0u8; PACKET];
        self.tell(&go_on, DOING)?;
        let mut game = Vec::with_capacity(size);
        while game.len() < size {
            let part = PART.min(size - game.len());
            game.extend(self.take(part, DOING)?);
            progress(game.len(), size);
            if game.len() % RUN == 0 {
                self.link.send(&go_on)?;
                self.take(PACKET, DOING)?;
            }
        }
        self.notes.push(format!("game: {} bytes came", game.len()));
        self.hush()?;
        Ok(game)
    }

    /// Copies the save. Empty when the cartridge keeps none.
    pub fn save(
        &mut self,
        cartridge: &Cartridge,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<Vec<u8>, Problem> {
        const DOING: &str = "copying the save";
        let size = cartridge.save_size;
        if size == 0 {
            return Ok(Vec::new());
        }
        self.hush()?;
        self.tell(&Ask::Save(size).packet(), DOING)?;
        let mut save = Vec::with_capacity(size);
        while save.len() < size {
            let part = PART.min(size - save.len());
            save.extend(self.take(part, DOING)?);
            progress(save.len(), size);
        }
        self.notes.push(format!("save: {} bytes came", save.len()));
        self.hush()?;
        Ok(save)
    }

    /// The whole job: ask for the cartridge, copy the game, make sure it
    /// arrived whole, and copy the save.
    pub fn copy(
        &mut self,
        progress: &mut dyn FnMut(Step, usize, usize),
    ) -> Result<Copied, Problem> {
        let cartridge = self.cartridge()?;
        let mut game = self.game(&cartridge, &mut |got, of| progress(Step::Game, got, of))?;
        let mut doubtful = false;
        if !(header_adds_up(&game) && game_adds_up(&game)) {
            // A dusty contact changes a byte here and there. A second copy
            // settles it: either it checks out, or it is the same again,
            // which is kept but marked as doubtful.
            self.notes
                .push("the game does not add up; copying it again".into());
            let again = self.game(&cartridge, &mut |got, of| {
                progress(Step::GameAgain, got, of)
            })?;
            if header_adds_up(&again) && game_adds_up(&again) {
                game = again;
            } else if header_adds_up(&again) && again == game {
                self.notes.push("the same again: kept as doubtful".into());
                doubtful = true;
            } else {
                self.notes.push("the second copy does not add up".into());
                return Err(Problem::Unclean);
            }
        }
        let save = self.save(&cartridge, &mut |got, of| progress(Step::Save, got, of))?;
        Ok(Copied {
            cartridge,
            game,
            save: (!save.is_empty()).then_some(save),
            doubtful,
        })
    }
}

/// The sum every Game Boy checks before it starts a game: over the header
/// from the title to the version.
fn header_adds_up(game: &[u8]) -> bool {
    let Some(header) = game.get(0x134..0x14D) else {
        return false;
    };
    let sum = header
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    game[0x14D] == sum
}

/// The sum over the whole game that its header carries.
fn game_adds_up(game: &[u8]) -> bool {
    if game.len() < 0x150 {
        return false;
    }
    let sum = game
        .iter()
        .enumerate()
        .filter(|(at, _)| !(0x14E..0x150).contains(at))
        .fold(0u16, |sum, (_, &b)| sum.wrapping_add(u16::from(b)));
    game[0x14E..0x150] == sum.to_be_bytes()
}

/// The name a copied game is kept under, without its ending: what Omniboy
/// calls the game when it knows it, and the title in its header otherwise.
pub fn name_of(game: &[u8]) -> String {
    let info = library::identify(game, Some(Path::new("cartridge.gb")));
    let profiles = Profile::built_in();
    if let Some((profile, Match::Exact)) = library::find_profile(&info, &profiles) {
        return profile.label.clone();
    }
    let title: String = info
        .title
        .unwrap_or_default()
        .chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '\'' | '!' | '&' | '+' => c,
            _ => ' ',
        })
        .collect();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    // A few short names mean a device to Windows and cannot be files.
    let reserved = matches!(
        title.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) || (title.len() == 4
        && (title[..3].eq_ignore_ascii_case("COM") || title[..3].eq_ignore_ascii_case("LPT")));
    if title.is_empty() {
        "Cartridge".into()
    } else if reserved {
        format!("Game {title}")
    } else {
        title
    }
}

/// Where a copied cartridge was put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub game: PathBuf,
    /// False when the very same game was in the folder already.
    pub new_game: bool,
    /// The save from the cartridge, when it has one. It lies beside the
    /// game under the game's name unless a different save was there
    /// already, which is never replaced.
    pub save: Option<PathBuf>,
    /// True when the save lies beside the game under the game's own name,
    /// where Omniboy picks it up the first time the game is played.
    pub save_in_use: bool,
}

/// Writes a file whole or not at all, and never over another.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(&part);
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(&part, path)
}

/// Puts a copied cartridge in the games folder. Nothing that is there
/// already is changed: the same game is recognised, and anything else in
/// the way gets the new file a number in its name.
pub fn keep(copied: &Copied, folder: &Path) -> std::io::Result<Kept> {
    std::fs::create_dir_all(folder)?;
    let name = name_of(&copied.game);
    // The mark of a Color game is the top bit of the byte after the title.
    let ending = if copied.game.get(0x143).is_some_and(|b| b & 0x80 != 0) {
        "gbc"
    } else {
        "gb"
    };
    let numbered = |count: u32, tail: &str, ending: &str| {
        let number = if count > 1 {
            format!(" ({count})")
        } else {
            String::new()
        };
        folder.join(format!("{name}{tail}{number}.{ending}"))
    };
    let same = |path: &Path, bytes: &[u8]| std::fs::read(path).is_ok_and(|have| have == bytes);

    let mut found = None;
    for count in 1..100 {
        let path = numbered(count, "", ending);
        if same(&path, &copied.game) {
            found = Some((path, false));
            break;
        }
        if !path.exists() {
            write_new(&path, &copied.game)?;
            found = Some((path, true));
            break;
        }
    }
    let (game, new_game) = found.ok_or(std::io::ErrorKind::AlreadyExists)?;

    let mut kept = Kept {
        game,
        new_game,
        save: None,
        save_in_use: false,
    };
    let Some(save) = &copied.save else {
        return Ok(kept);
    };
    let beside = kept.game.with_extension("sav");
    if same(&beside, save) {
        kept.save = Some(beside);
        kept.save_in_use = true;
        return Ok(kept);
    }
    if !beside.exists() {
        write_new(&beside, save)?;
        kept.save = Some(beside);
        kept.save_in_use = true;
        return Ok(kept);
    }
    // A different save is beside the game already. It stays, and this one
    // is kept under a name of its own for the player to decide about.
    for count in 1..100 {
        let path = numbered(count, " cartridge save", "sav");
        if same(&path, save) {
            kept.save = Some(path);
            break;
        }
        if !path.exists() {
            write_new(&path, save)?;
            kept.save = Some(path);
            break;
        }
    }
    Ok(kept)
}

/// True for a key under `Enum\USB` in the Windows registry that names a
/// known reader, such as `VID_16D0&PID_123D` or `VID_16D0&PID_123D&MI_00`.
#[cfg_attr(not(windows), allow(dead_code))]
fn names_a_reader(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    KNOWN
        .iter()
        .any(|(vendor, product)| key.starts_with(&format!("VID_{vendor:04X}&PID_{product:04X}")))
}

/// True for a key under `Enum\USB` that names any device with the vendor
/// number of a known reader.
#[cfg_attr(not(windows), allow(dead_code))]
fn shares_a_maker(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    KNOWN
        .iter()
        .any(|(vendor, _)| key.starts_with(&format!("VID_{vendor:04X}&")))
}

/// From the output of `reg query` on a key: the keys right under it.
#[cfg_attr(not(windows), allow(dead_code))]
fn keys_under(key: &str, listing: &str) -> Vec<String> {
    let prefix = format!("{}\\", key.to_ascii_uppercase());
    listing
        .lines()
        .map(str::trim)
        .filter(|line| {
            let upper = line.to_ascii_uppercase();
            upper.starts_with(&prefix) && !upper[prefix.len()..].contains('\\')
        })
        .map(str::to_string)
        .collect()
}

/// From the output of `reg query ... /v PortName`: the port, such as COM5.
#[cfg_attr(not(windows), allow(dead_code))]
fn port_name(listing: &str) -> Option<String> {
    value_named("PortName", listing)
}

/// From the output of `reg query KEY /v NAME`: the first word of the text
/// kept under that name.
#[cfg_attr(not(windows), allow(dead_code))]
fn value_named(name: &str, listing: &str) -> Option<String> {
    listing.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()?.eq_ignore_ascii_case(name) && words.next()? == "REG_SZ")
            .then(|| words.next().map(str::to_string))?
    })
}

/// The serial ports of known readers under a Linux `/sys/class/tty`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn ports_in(sys: &Path, dev: &Path, notes: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found: Vec<(PathBuf, (u16, u16))> = std::fs::read_dir(sys)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let number = |file: &str| {
                std::fs::read_to_string(entry.path().join("device/..").join(file))
                    .ok()
                    .and_then(|text| u16::from_str_radix(text.trim(), 16).ok())
            };
            Some((
                dev.join(entry.file_name()),
                (number("idVendor")?, number("idProduct")?),
            ))
        })
        .collect();
    found.sort();
    notes.push(format!(
        "Looked in {} for serial ports of USB devices: {}",
        sys.display(),
        found.len()
    ));
    let mut ports = Vec::new();
    for (port, ids) in found {
        notes.push(port_note(&port, ids));
        if KNOWN.contains(&ids) {
            ports.push(port);
        }
    }
    ports
}

/// A line for the log about one serial port and the USB device behind it.
/// A reader with a number Omniboy does not know yet shows up here.
fn port_note(port: &Path, (vendor, product): (u16, u16)) -> String {
    let what = if KNOWN.contains(&(vendor, product)) {
        "the reader"
    } else {
        "not a reader Omniboy knows"
    };
    format!(
        "{} is USB device {vendor:04x}:{product:04x}: {what}",
        port.display()
    )
}

/// From what macOS's `ioreg -r -c IOUSBHostDevice -l` lists: the serial
/// ports of known readers.
///
/// The listing walks every USB device and all that hangs off it. Each
/// thing begins with a line holding `+-o`, and its properties follow as
/// `"name" = value`. A USB device, and each of its parts, states
/// `idVendor` and `idProduct` as plain numbers. A serial port states the
/// file to open as `IOCalloutDevice`. The port belongs to the last thing
/// before it that stated both numbers, because a device is listed before
/// what hangs off it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ports_listed(listing: &str, notes: &mut Vec<String>) -> Vec<PathBuf> {
    /// The value of a property line with this name, without its quotes.
    fn value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
        let (before, after) = line.split_once(" = ")?;
        (before.trim_start_matches(['|', ' ']) == format!("\"{name}\""))
            .then(|| after.trim().trim_matches('"'))
    }
    fn number(text: &str) -> Option<u16> {
        match text.strip_prefix("0x") {
            Some(hex) => u16::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        }
    }
    let mut ports = Vec::new();
    let mut about = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut things = 0;
    // Of the thing being listed, and of the last one that stated both.
    let (mut vendor, mut product) = (None, None);
    let mut owner = None;
    for line in listing.lines() {
        if line.contains("+-o ") {
            things += 1;
            (vendor, product) = (None, None);
        } else if let Some(v) = value(line, "idVendor") {
            vendor = number(v);
        } else if let Some(v) = value(line, "idProduct") {
            product = number(v);
        } else if let Some(file) = value(line, "IOCalloutDevice") {
            let port = PathBuf::from(file);
            if !seen.contains(&port) {
                seen.push(port.clone());
                match owner {
                    Some(ids) => {
                        about.push(port_note(&port, ids));
                        if KNOWN.contains(&ids) {
                            ports.push(port);
                        }
                    }
                    None => about.push(format!(
                        "{} belongs to no USB device listed before it",
                        port.display()
                    )),
                }
            }
            continue;
        }
        if let (Some(vendor), Some(product)) = (vendor, product) {
            owner = Some((vendor, product));
        }
    }
    notes.push(format!(
        "Asked ioreg for the USB devices: {things} things listed, {} serial ports among them",
        seen.len()
    ));
    notes.append(&mut about);
    ports
}

/// The serial ports that belong to a known reader, as far as this system
/// lets Omniboy tell. On other systems than Linux, Windows and macOS it
/// cannot tell, and the port has to be named. `notes` is told what was
/// looked at, for the log: when no reader is found, that is all there is
/// to go by.
pub fn ports(notes: &mut Vec<String>) -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        ports_in(Path::new("/sys/class/tty"), Path::new("/dev"), notes)
    }
    #[cfg(windows)]
    {
        windows_ports(notes)
    }
    #[cfg(target_os = "macos")]
    {
        match std::process::Command::new("ioreg")
            .args(["-r", "-c", "IOUSBHostDevice", "-l"])
            .output()
        {
            Ok(out) => ports_listed(&String::from_utf8_lossy(&out.stdout), notes),
            Err(e) => {
                notes.push(format!(
                    "ioreg, which lists the USB devices, did not run: {e}"
                ));
                Vec::new()
            }
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        notes.push("On this system Omniboy does not know where to look for the reader".into());
        Vec::new()
    }
}

/// On Windows the registry remembers which COM port each USB device was
/// given. `reg` reads it, as it does for the account settings.
#[cfg(windows)]
fn windows_ports(notes: &mut Vec<String>) -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const USB: &str = r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Enum\USB";
    let query = |args: &[&str]| {
        std::process::Command::new("reg")
            .arg("query")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    };
    let mut ports = Vec::new();
    let devices = keys_under(USB, &query(&[USB]));
    notes.push(format!(
        "Looked in the registry under {USB}: {} USB devices known to this computer",
        devices.len()
    ));
    for device in devices {
        let name = device.rsplit('\\').next().unwrap_or_default();
        if !names_a_reader(name) {
            // A reader with a number Omniboy does not know yet would be
            // one of its maker's.
            if shares_a_maker(name) {
                notes.push(format!("{name}: not a reader Omniboy knows"));
            }
            continue;
        }
        notes.push(format!("{name}: the reader"));
        // One key for each USB socket the reader was ever plugged into.
        for plugged in keys_under(&device, &query(&[&device])) {
            let parameters = format!(r"{plugged}\Device Parameters");
            let socket = plugged.rsplit('\\').next().unwrap_or_default();
            match port_name(&query(&[&parameters, "/v", "PortName"])) {
                Some(port) => {
                    notes.push(format!("  plugged in at {socket}: it was given {port}"));
                    let port = PathBuf::from(port);
                    if !ports.contains(&port) {
                        ports.push(port);
                    }
                }
                None => notes.push(format!("  plugged in at {socket}: no port is named there")),
            }
        }
    }
    // Of those, the ones that are plugged in now.
    #[cfg(feature = "reader")]
    match serial2::SerialPort::available_ports() {
        Ok(present) => {
            let names: Vec<String> = present.iter().map(|p| p.display().to_string()).collect();
            notes.push(format!("Serial ports here now: {}", names.join(", ")));
            ports.retain(|port| present.contains(port));
        }
        Err(e) => notes.push(format!(
            "The serial ports here now could not be listed: {e}"
        )),
    }
    ports
}

/// A reader on a serial port.
#[cfg(feature = "reader")]
pub struct Operator {
    port: serial2::SerialPort,
    pub path: PathBuf,
    wait: Duration,
}

#[cfg(feature = "reader")]
impl Operator {
    /// Opens the reader on the port `path`.
    pub fn open(path: &Path) -> Result<Operator, Problem> {
        let port = serial2::SerialPort::open(path, |mut settings: serial2::Settings| {
            settings.set_raw();
            settings.set_baud_rate(115_200)?;
            Ok(settings)
        })
        .map_err(|e| Problem::Shut(format!("{}: {e}", path.display())))?;
        // The lines a program raises to say it is listening.
        let _ = port.set_dtr(true);
        let _ = port.set_rts(true);
        let _ = port.discard_buffers();
        Ok(Operator {
            port,
            path: path.to_path_buf(),
            wait: Duration::ZERO,
        })
    }

    /// Finds the reader and opens it. `named` is the port to use when the
    /// player named one. `notes` is told how the search went, for the log.
    pub fn find(named: Option<&Path>, notes: &mut Vec<String>) -> Result<Operator, Problem> {
        let found = match named {
            Some(path) => {
                notes.push(format!("The port was named: {}", path.display()));
                vec![path.to_path_buf()]
            }
            None => ports(notes),
        };
        let mut shut = None;
        for path in found {
            match Operator::open(&path) {
                Ok(reader) => {
                    notes.push(format!("{} opened", path.display()));
                    return Ok(reader);
                }
                Err(problem) => {
                    // The system's own words. The advice that goes with
                    // them follows once, at the end of the log.
                    let why = match &problem {
                        Problem::Shut(why) => why.clone(),
                        other => other.to_string(),
                    };
                    notes.push(format!("{} did not open: {why}", path.display()));
                    shut = shut.or(Some(problem));
                }
            }
        }
        Err(shut.unwrap_or(Problem::NoReader))
    }
}

#[cfg(feature = "reader")]
impl Link for Operator {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        self.port
            .write_all(bytes)
            .map_err(|e| Problem::Wire(e.to_string()))
    }

    fn receive(&mut self, into: &mut Vec<u8>, wait: Duration) -> Result<usize, Problem> {
        if wait != self.wait {
            self.port
                .set_read_timeout(wait)
                .map_err(|e| Problem::Wire(e.to_string()))?;
            self.wait = wait;
        }
        let mut bytes = [0u8; 4096];
        match self.port.read(&mut bytes) {
            Ok(count) => {
                into.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Ok(0),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Ok(0),
            Err(e) => Err(Problem::Wire(e.to_string())),
        }
    }
}

#[doc(hidden)]
/// A reader made of nothing but memory, with a cartridge in it, for the
/// tests here and elsewhere. It answers the way the notes say the real
/// one does, and it refuses to be told anything but the three questions.
pub mod pretend {
    use super::*;
    use std::collections::VecDeque;

    /// A small game that adds up: `size` bytes with the title `title`.
    pub fn game(title: &str, size: usize, color: bool) -> Vec<u8> {
        let mut game: Vec<u8> = (0..size).map(|at| (at * 7 + at / 251) as u8).collect();
        game[0x134..0x150].fill(0);
        game[0x134..0x134 + title.len()].copy_from_slice(title.as_bytes());
        if color {
            game[0x143] = 0x80;
        }
        game[0x147] = 0x1B;
        game[0x148] = (size / 0x8000).trailing_zeros() as u8;
        game[0x149] = 0x03;
        game[0x14D] = game[0x134..0x14D]
            .iter()
            .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
        let sum = game
            .iter()
            .fold(0u16, |sum, &b| sum.wrapping_add(u16::from(b)));
        game[0x14E..0x150].copy_from_slice(&sum.to_be_bytes());
        game
    }

    enum Doing {
        Nothing,
        /// Sending the game: this much has gone out.
        Game(usize, usize),
    }

    pub struct Pretend {
        pub game: Vec<u8>,
        pub save: Vec<u8>,
        /// False for an empty slot.
        pub cartridge: bool,
        /// The reader's word for the kind of cartridge: 0x20 is Game Boy.
        pub family: u8,
        /// How many copies of the game come out with a wrong byte before
        /// they come out right.
        pub dusty: u32,
        /// The reader goes silent after sending this many bytes.
        pub dies_after: Option<usize>,
        /// Bytes handed over per `receive`, to stand for how a serial
        /// port cuts what it is sent into pieces of its own choosing.
        pub piece: usize,
        /// Every packet it was sent.
        pub heard: Vec<Vec<u8>>,
        out: VecDeque<u8>,
        sent: usize,
        doing: Doing,
    }

    impl Pretend {
        pub fn new(game: Vec<u8>, save: Vec<u8>) -> Pretend {
            Pretend {
                game,
                save,
                cartridge: true,
                family: 0x20,
                dusty: 0,
                dies_after: None,
                piece: 37,
                heard: Vec::new(),
                out: VecDeque::new(),
                sent: 0,
                doing: Doing::Nothing,
            }
        }

        fn answer(&mut self, body: &[u8]) {
            let mut packet = body.to_vec();
            packet.resize(BODY, 0);
            let check = check_value(&packet);
            packet.extend_from_slice(&check.to_le_bytes());
            self.out.extend(packet);
        }

        fn about_the_cartridge(&self) -> Vec<u8> {
            let mut said = vec![0u8; BODY];
            if self.cartridge {
                said[2] = self.family;
                said[3] = 1;
                said[5..8].copy_from_slice(&(self.game.len() as u32).to_le_bytes()[..3]);
                said[9..12].copy_from_slice(&(self.save.len() as u32).to_le_bytes()[..3]);
                said[13] = self.game[0x134];
                said[14] = self.game[0x147];
                said[15] = self.game[0x148];
                said[16] = self.game[0x149];
                said[17] = self.game[0x14D];
                said[18..20].copy_from_slice(&self.game[0x14E..0x150]);
            }
            said
        }

        fn send_run(&mut self, from: usize, size: usize) {
            let to = (from + RUN).min(size);
            let mut run = self.game[from..to].to_vec();
            if self.dusty > 0 && from == 0 {
                run[0x200] ^= 0x04;
            }
            self.out.extend(run);
            if to == size {
                self.dusty = self.dusty.saturating_sub(1);
                self.doing = Doing::Nothing;
            } else {
                self.doing = Doing::Game(to, size);
            }
        }

        /// Every packet it heard was one of the three questions or the
        /// empty packet that means "go on".
        pub fn was_only_read(&self) -> bool {
            self.heard.iter().all(|packet| {
                packet.len() == PACKET
                    && (packet.iter().all(|&b| b == 0) || matches!(packet[0], 0x00 | 0x02 | 0x04))
            })
        }
    }

    impl Link for Pretend {
        fn send(&mut self, bytes: &[u8]) -> Result<(), Problem> {
            self.heard.push(bytes.to_vec());
            assert_eq!(bytes.len(), PACKET, "the reader takes whole packets");
            let empty = bytes.iter().all(|&b| b == 0);
            match self.doing {
                Doing::Game(from, size) => {
                    assert!(empty, "only \"go on\" is expected during a game");
                    self.answer(&[]);
                    self.send_run(from, size);
                }
                Doing::Nothing => {
                    let check = check_value(&bytes[..BODY]).to_le_bytes();
                    assert_eq!(bytes[BODY..], check, "the check value is wrong");
                    let number =
                        |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                    match bytes[0] {
                        0x04 => {
                            self.answer(&[]);
                            let said = self.about_the_cartridge();
                            self.answer(&said);
                        }
                        0x00 => {
                            let size = number(2) as usize;
                            assert_eq!(size, self.game.len());
                            self.answer(&[]);
                            // The game starts at the next "go on".
                            self.doing = Doing::Game(0, size);
                        }
                        0x02 => {
                            let size = number(5) as usize;
                            assert_eq!(size, self.save.len());
                            self.answer(&[]);
                            self.out.extend(self.save.iter());
                        }
                        other => {
                            panic!("the reader was told {other:#04x}, which is not a question")
                        }
                    }
                }
            }
            Ok(())
        }

        fn receive(&mut self, into: &mut Vec<u8>, _wait: Duration) -> Result<usize, Problem> {
            let mut count = self.piece.min(self.out.len());
            if let Some(limit) = self.dies_after {
                count = count.min(limit.saturating_sub(self.sent));
            }
            into.extend(self.out.drain(..count));
            self.sent += count;
            Ok(count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pretend::Pretend;
    use super::*;

    fn cartridge() -> Pretend {
        let save: Vec<u8> = (0..0x8000).map(|at| (at % 253) as u8).collect();
        Pretend::new(pretend::game("OMNI TEST", 0x10000, true), save)
    }

    #[test]
    fn the_check_value_is_the_mpeg_2_one() {
        assert_eq!(check_value(b"123456789"), 0x0376_E6E7);
    }

    #[test]
    fn the_three_questions_are_laid_out_as_the_reader_wants() {
        let ask = Ask::Cartridge.packet();
        assert_eq!(ask[0], 0x04);
        assert!(ask[1..BODY].iter().all(|&b| b == 0));
        assert_eq!(ask[BODY..], check_value(&ask[..BODY]).to_le_bytes());

        let game = Ask::Game(0x10_0000).packet();
        assert_eq!(game[..7], [0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00]);
        let save = Ask::Save(0x8000).packet();
        assert_eq!(save[..9], [0x02, 0, 0, 0, 0, 0x00, 0x80, 0x00, 0x00]);
    }

    #[test]
    fn the_cartridge_is_asked_for() {
        let mut pretend = cartridge();
        let found = Reader::new(&mut pretend).cartridge().unwrap();
        assert_eq!((found.game_size, found.save_size), (0x10000, 0x8000));
        assert_eq!(found.chip(), "MBC5");

        let mut empty = cartridge();
        empty.cartridge = false;
        assert_eq!(
            Reader::new(&mut empty).cartridge(),
            Err(Problem::NoCartridge)
        );

        let mut advance = cartridge();
        advance.family = 0x10;
        assert_eq!(Reader::new(&mut advance).cartridge(), Err(Problem::Advance));
    }

    #[test]
    fn an_answer_that_makes_no_sense_is_not_acted_on() {
        let mut said = vec![0u8; BODY];
        said[2] = 0x20;
        said[3] = 1;
        said[5..8].copy_from_slice(&[0x34, 0x12, 0x00]);
        let problem = Cartridge::from_answer(&said).unwrap_err();
        assert!(matches!(problem, Problem::Strange(_)), "{problem:?}");
        assert!(problem.to_string().contains("0000200100341200"));
    }

    #[test]
    fn a_cartridge_is_copied_whole_and_only_read() {
        let mut pretend = cartridge();
        let (game, save) = (pretend.game.clone(), pretend.save.clone());
        let mut steps = Vec::new();
        let mut reader = Reader::new(&mut pretend);
        let copied = reader
            .copy(&mut |step, got, of| {
                assert!(got <= of);
                if steps.last() != Some(&step) {
                    steps.push(step);
                }
            })
            .unwrap();
        assert_eq!(copied.game, game);
        assert_eq!(copied.save, Some(save));
        assert_eq!(steps, [Step::Game, Step::Save]);
        // The notes hold the conversation, not the game.
        let notes = reader.notes.join("\n");
        assert!(notes.contains("cartridge 00002001"), "{notes}");
        assert!(notes.len() < 4000, "{}", notes.len());
        assert!(pretend.was_only_read());
        // Asked, game, a go for each run of the game, save.
        assert_eq!(pretend.heard.len(), 1 + 1 + 4 + 1);
    }

    #[test]
    fn a_cartridge_without_a_save_gives_none() {
        let mut pretend = Pretend::new(pretend::game("NO SAVE", 0x8000, false), Vec::new());
        let copied = Reader::new(&mut pretend).copy(&mut |_, _, _| {}).unwrap();
        assert_eq!(copied.save, None);
        assert_eq!(copied.game.len(), 0x8000);
    }

    #[test]
    fn a_dusty_copy_is_made_again() {
        let mut pretend = cartridge();
        pretend.dusty = 1;
        let game = pretend.game.clone();
        let mut again = false;
        let copied = Reader::new(&mut pretend)
            .copy(&mut |step, _, _| again |= step == Step::GameAgain)
            .unwrap();
        assert!(again);
        assert_eq!(copied.game, game);
        assert!(!copied.doubtful);

        let mut hopeless = cartridge();
        hopeless.dusty = 2;
        // The same wrong byte both times: kept, and marked.
        let copied = Reader::new(&mut hopeless).copy(&mut |_, _, _| {}).unwrap();
        assert_ne!(copied.game, game);
        assert!(copied.doubtful);
    }

    #[test]
    fn a_header_that_does_not_add_up_is_never_kept() {
        let mut pretend = cartridge();
        pretend.game[0x134] ^= 0x01;
        assert_eq!(
            Reader::new(&mut pretend).copy(&mut |_, _, _| {}).err(),
            Some(Problem::Unclean)
        );
    }

    #[test]
    fn a_reader_that_goes_silent_is_given_up_on() {
        let mut pretend = cartridge();
        pretend.dies_after = Some(64 + 64 + 64 + 30_000);
        let mut reader = Reader::new(&mut pretend);
        let problem = reader.copy(&mut |_, _, _| {}).unwrap_err();
        assert!(
            matches!(problem, Problem::Silent { doing, .. } if doing == "copying the game"),
            "{problem:?}"
        );
        assert!(problem.to_string().contains("stopped answering"));
        assert!(reader.notes.iter().any(|n| n.starts_with("silence")));
    }

    #[test]
    fn a_copied_game_gets_a_name_a_folder_can_hold() {
        assert_eq!(
            name_of(&pretend::game("OMNI TEST", 0x8000, true)),
            "OMNI TEST"
        );
        assert_eq!(name_of(&pretend::game("A_B:C/D", 0x8000, false)), "A B C D");
        assert_eq!(name_of(&pretend::game("COM1", 0x8000, false)), "Game COM1");
        assert_eq!(name_of(&pretend::game("", 0x8000, false)), "Cartridge");
    }

    #[test]
    fn nothing_in_the_games_folder_is_replaced() {
        let dir = std::env::temp_dir().join(format!("omniboy-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cartridge = Cartridge {
            game_size: 0x8000,
            save_size: 4,
            kind: 0x1B,
            said: Vec::new(),
        };
        let mut copied = Copied {
            cartridge,
            game: pretend::game("OMNI TEST", 0x8000, true),
            save: Some(vec![1, 2, 3, 4]),
            doubtful: false,
        };

        // The first time: the game and its save, side by side.
        let kept = keep(&copied, &dir).unwrap();
        assert_eq!(kept.game, dir.join("OMNI TEST.gbc"));
        assert_eq!(kept.save, Some(dir.join("OMNI TEST.sav")));
        assert!(kept.new_game && kept.save_in_use);
        assert_eq!(std::fs::read(&kept.game).unwrap(), copied.game);

        // The same cartridge again changes nothing.
        let again = keep(&copied, &dir).unwrap();
        assert_eq!(
            (again.game.clone(), again.new_game),
            (kept.game.clone(), false)
        );
        assert!(again.save_in_use);

        // The same game with a newer save: the save beside the game stays.
        copied.save = Some(vec![9, 9, 9, 9]);
        let newer = keep(&copied, &dir).unwrap();
        assert_eq!(newer.save, Some(dir.join("OMNI TEST cartridge save.sav")));
        assert!(!newer.save_in_use);
        assert_eq!(
            std::fs::read(dir.join("OMNI TEST.sav")).unwrap(),
            [1, 2, 3, 4]
        );

        // Another game with the same title gets a number.
        copied.game = pretend::game("OMNI TEST", 0x10000, true);
        copied.save = None;
        let other = keep(&copied, &dir).unwrap();
        assert_eq!(other.game, dir.join("OMNI TEST (2).gbc"));
        assert!(other.new_game);
        assert_eq!(other.save, None);

        // A game without the Color mark.
        copied.game = pretend::game("PLAIN", 0x8000, false);
        assert_eq!(keep(&copied, &dir).unwrap().game, dir.join("PLAIN.gb"));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 5, "no half-written files are left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The listing is written after what `ioreg` prints, not taken from a
    /// Mac with a reader plugged in: nobody has tried that yet.
    #[test]
    fn the_macos_device_listing_is_read_for_the_readers_port() {
        let listing = r#"
+-o USB Receiver@14200000  <class IOUSBHostDevice, id 0x100000b1c, registered, matched, active, busy 0 (5 ms), retain 28>
  | {
  |   "idProduct" = 50475
  |   "USB Product Name" = "USB Receiver"
  |   "idVendor" = 1133
  | }
  |
  +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0x100000b21, registered, matched, active, busy 0 (2 ms), retain 9>
      {
        "idProduct" = 50475
        "idVendor" = 1133
      }

+-o Some Board@14300000  <class IOUSBHostDevice, id 0x100000c00, registered, matched, active, busy 0 (5 ms), retain 20>
  | {
  |   "idVendor" = 9025
  |   "idProduct" = 67
  | }
  |
  +-o AppleUSBACMData  <class AppleUSBACMData, id 0x100000c08, registered, matched, active, busy 0 (0 ms), retain 6>
    | {
    |   "IOClass" = "AppleUSBACMData"
    | }
    |
    +-o IOSerialBSDClient  <class IOSerialBSDClient, id 0x100000c0b, registered, matched, active, busy 0 (0 ms), retain 5>
        {
          "IOTTYBaseName" = "usbmodem"
          "IOCalloutDevice" = "/dev/cu.usbmodem14301"
          "IODialinDevice" = "/dev/tty.usbmodem14301"
        }

+-o GB Operator@14100000  <class IOUSBHostDevice, id 0x100000a1b, registered, matched, active, busy 0 (3 ms), retain 30>
  | {
  |   "sessionID" = 9876543210
  |   "idProduct" = 4669
  |   "bDeviceClass" = 2
  |   "USB Product Name" = "GB Operator"
  |   "IOPropertyMatch" = {"idVendor"=1,"idProduct"=2}
  |   "idVendor" = 5840
  | }
  |
  +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0x100000a20, registered, matched, active, busy 0 (2 ms), retain 9>
  | | {
  | |   "idProduct" = 4669
  | |   "idVendor" = 5840
  | | }
  | |
  | +-o AppleUSBACMControl  <class AppleUSBACMControl, id 0x100000a25, registered, matched, active, busy 0 (0 ms), retain 6>
  |     {
  |       "IOClass" = "AppleUSBACMControl"
  |     }
  |
  +-o IOUSBHostInterface@1  <class IOUSBHostInterface, id 0x100000a22, registered, matched, active, busy 0 (2 ms), retain 9>
    | {
    |   "idProduct" = 4669
    |   "idVendor" = 5840
    | }
    |
    +-o AppleUSBACMData  <class AppleUSBACMData, id 0x100000a28, registered, matched, active, busy 0 (0 ms), retain 6>
      | {
      |   "IOClass" = "AppleUSBACMData"
      | }
      |
      +-o IOSerialBSDClient  <class IOSerialBSDClient, id 0x100000a2b, registered, matched, active, busy 0 (0 ms), retain 5>
          {
            "IOClass" = "IOSerialBSDClient"
            "IOTTYBaseName" = "usbmodem"
            "IOCalloutDevice" = "/dev/cu.usbmodem14101"
            "IODialinDevice" = "/dev/tty.usbmodem14101"
            "IOTTYDevice" = "usbmodem14101"
          }
"#;
        // 5840:4669 is 16d0:123d, the reader. The board's port is not ours.
        let mut notes = Vec::new();
        assert_eq!(
            ports_listed(listing, &mut notes),
            [PathBuf::from("/dev/cu.usbmodem14101")]
        );
        // The log says what was looked at, the other board included: a
        // reader with a number Omniboy does not know would show up so.
        assert_eq!(
            notes,
            [
                "Asked ioreg for the USB devices: 11 things listed, 2 serial ports among them",
                "/dev/cu.usbmodem14301 is USB device 2341:0043: not a reader Omniboy knows",
                "/dev/cu.usbmodem14101 is USB device 16d0:123d: the reader",
            ]
        );
        // Listed twice, numbers in hex, the reader's first firmware: once.
        let twice = listing.replace("5840", "0x1d50").replace("4669", "0x6018");
        let twice = format!("{twice}{twice}");
        assert_eq!(
            ports_listed(&twice, &mut Vec::new()),
            [PathBuf::from("/dev/cu.usbmodem14101")]
        );
        let mut notes = Vec::new();
        assert!(ports_listed("", &mut notes).is_empty());
        assert!(ports_listed("ioreg: error\n", &mut notes).is_empty());
        assert_eq!(notes.len(), 2, "an empty listing is still noted");
    }

    #[test]
    fn the_windows_registry_is_read_for_the_readers_port() {
        const USB: &str = r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Enum\USB";
        let listing = "\r\n\
            HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\USB\\ROOT_HUB30\r\n\
            HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\USB\\VID_046D&PID_C52B\r\n\
            HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\USB\\VID_16D0&PID_123D\r\n\
            HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\USB\\vid_16d0&pid_123d&mi_00\r\n";
        let keys = keys_under(USB, listing);
        assert_eq!(keys.len(), 4);
        let readers: Vec<&String> = keys
            .iter()
            .filter(|key| names_a_reader(key.rsplit('\\').next().unwrap()))
            .collect();
        assert_eq!(readers.len(), 2);
        assert!(readers[0].ends_with("VID_16D0&PID_123D"));

        let plugged = format!(
            "\r\n{0}\r\n    DeviceDesc    REG_SZ    x\r\n\r\n{0}\\5&2a3b&0&2\r\n{0}\\5&2a3b&0&2\\Deeper\r\n",
            readers[0]
        );
        assert_eq!(
            keys_under(readers[0], &plugged),
            [format!("{}\\5&2a3b&0&2", readers[0])]
        );

        // A device of the reader's maker with a number Omniboy does not
        // know is worth a line in the log; any other device is not.
        assert!(shares_a_maker("VID_16D0&PID_FFFF"));
        assert!(shares_a_maker("vid_1d50&pid_0001&mi_00"));
        assert!(!shares_a_maker("VID_046D&PID_C52B"));
        assert!(!shares_a_maker("ROOT_HUB30"));

        let value = "\r\nHKEY_LOCAL_MACHINE\\...\\Device Parameters\r\n    PortName    REG_SZ    COM5\r\n\r\n";
        assert_eq!(port_name(value), Some("COM5".into()));
        assert_eq!(
            port_name("ERROR: The system was unable to find the specified registry key or value."),
            None
        );
    }

    /// The test above reads registry listings written down by hand. This
    /// one asks a real Windows, for keys and a value every Windows has,
    /// and reads the answers the same way: it shows that what `reg` prints
    /// today is what Omniboy expects. The answers go to the build log.
    #[test]
    #[cfg(windows)]
    fn a_real_registry_answers_in_the_form_omniboy_reads() {
        use std::io::Write;
        let ask = |args: &[&str]| {
            let out = std::process::Command::new("reg")
                .arg("query")
                .args(args)
                .output()
                .expect("reg runs");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        // The key the search starts from is one level below this one.
        const ENUM: &str = r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Enum";
        let listing = ask(&[ENUM]);
        let keys = keys_under(ENUM, &listing);
        let _ = writeln!(
            std::io::stderr(),
            "reg query {ENUM} printed:\n{listing}\nread as the keys {keys:?}"
        );
        assert!(
            keys.iter()
                .any(|key| key.to_ascii_uppercase().ends_with(r"\ROOT")),
            "{listing}"
        );
        assert!(keys.iter().all(|key| !key.ends_with(char::is_whitespace)));

        const VERSION: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let listing = ask(&[VERSION, "/v", "SystemRoot"]);
        let root = value_named("SystemRoot", &listing);
        let _ = writeln!(
            std::io::stderr(),
            "reg query {VERSION} /v SystemRoot printed:\n{listing}\nread as {root:?}"
        );
        let expected = std::env::var("SystemRoot").expect("Windows names its folder");
        assert!(
            root.as_deref()
                .is_some_and(|root| root.eq_ignore_ascii_case(&expected)),
            "{listing}"
        );
        // A value that is not there is no value.
        assert_eq!(
            value_named("NoSuchValue", &ask(&[VERSION, "/v", "NoSuchValue"])),
            None
        );
    }

    #[test]
    fn linux_serial_ports_are_matched_by_their_usb_names() {
        let dir = std::env::temp_dir().join(format!("omniboy-tty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = |name: &str, ids: Option<(&str, &str)>| {
            let at = dir.join(name);
            std::fs::create_dir_all(at.join("device")).unwrap();
            if let Some((vendor, product)) = ids {
                std::fs::write(at.join("idVendor"), format!("{vendor}\n")).unwrap();
                std::fs::write(at.join("idProduct"), format!("{product}\n")).unwrap();
            }
        };
        port("ttyACM1", Some(("16d0", "123d")));
        port("ttyACM0", Some(("2341", "0043")));
        port("ttyACM2", Some(("1d50", "6018")));
        port("ttyS0", None);
        let mut notes = Vec::new();
        assert_eq!(
            ports_in(&dir, Path::new("/dev"), &mut notes),
            [PathBuf::from("/dev/ttyACM1"), PathBuf::from("/dev/ttyACM2")]
        );
        // The log names every USB serial port, so a reader with a number
        // Omniboy does not know can be told from no reader at all.
        assert_eq!(notes.len(), 4, "{notes:?}");
        assert!(notes[0].ends_with("for serial ports of USB devices: 3"));
        // The port is written the way this system writes paths.
        let named = |port: &str| Path::new("/dev").join(port).display().to_string();
        assert_eq!(
            notes[1],
            format!(
                "{} is USB device 2341:0043: not a reader Omniboy knows",
                named("ttyACM0")
            )
        );
        assert_eq!(
            notes[2],
            format!("{} is USB device 16d0:123d: the reader", named("ttyACM1"))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
