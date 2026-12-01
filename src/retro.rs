//! A small host for libretro emulator cores.
//!
//! Omniboy does not emulate anything itself. It loads an existing open
//! emulator core (a shared library that speaks the libretro interface) and
//! gives it a screen, speakers, buttons and a save file. One host, many
//! cores: the same code runs Game Boy games today and other systems later.
//!
//! The libretro interface passes plain C function pointers with no user
//! data, so the callbacks reach the host through one process-wide slot.
//! Only one core can be loaded at a time.

use anyhow::{Context, Result, anyhow, bail};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::path::Path;
use std::sync::Mutex;

/// Button numbers of the standard libretro pad.
pub mod pad {
    pub const B: u32 = 0;
    pub const Y: u32 = 1;
    pub const SELECT: u32 = 2;
    pub const START: u32 = 3;
    pub const UP: u32 = 4;
    pub const DOWN: u32 = 5;
    pub const LEFT: u32 = 6;
    pub const RIGHT: u32 = 7;
    pub const A: u32 = 8;
    pub const X: u32 = 9;
    pub const L: u32 = 10;
    pub const R: u32 = 11;

    pub fn by_name(name: &str) -> Option<u32> {
        Some(match name.to_ascii_lowercase().as_str() {
            "a" => A,
            "b" => B,
            "x" => X,
            "y" => Y,
            "start" => START,
            "select" => SELECT,
            "up" => UP,
            "down" => DOWN,
            "left" => LEFT,
            "right" => RIGHT,
            "l" => L,
            "r" => R,
            _ => return None,
        })
    }
}

const ENV_GET_CAN_DUPE: c_uint = 3;
const ENV_GET_SYSTEM_DIRECTORY: c_uint = 9;
const ENV_SET_PIXEL_FORMAT: c_uint = 10;
const ENV_GET_VARIABLE: c_uint = 15;
const ENV_GET_LOG_INTERFACE: c_uint = 27;
const ENV_GET_SAVE_DIRECTORY: c_uint = 31;
const ENV_SET_MEMORY_MAPS: c_uint = 36;
/// Memory map flag: the core never changes this block, and nobody may.
const MEMDESC_CONST: u64 = 1;
const ENV_EXPERIMENTAL: c_uint = 0x10000;

const DEVICE_JOYPAD: c_uint = 1;
/// A finger or pen on a screen: where it is, and whether it touches.
const DEVICE_POINTER: c_uint = 6;
const POINTER_X: c_uint = 0;
const POINTER_Y: c_uint = 1;
const POINTER_PRESSED: c_uint = 2;
const JOYPAD_MASK: c_uint = 256;

const MEMORY_SAVE_RAM: c_uint = 0;
const MEMORY_RTC: c_uint = 1;
const MEMORY_SYSTEM_RAM: c_uint = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PixelFormat {
    Rgb1555,
    Xrgb8888,
    Rgb565,
}

#[repr(C)]
struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
#[derive(Default)]
struct Geometry {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: f32,
}

#[repr(C)]
#[derive(Default)]
struct Timing {
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
#[derive(Default)]
struct AvInfo {
    geometry: Geometry,
    timing: Timing,
}

/// One stretch of the console's address space, as the core describes it.
#[repr(C)]
struct MemoryDescriptor {
    flags: u64,
    ptr: *mut c_void,
    offset: usize,
    start: usize,
    select: usize,
    disconnect: usize,
    len: usize,
    addrspace: *const c_char,
}

#[repr(C)]
struct MemoryMap {
    descriptors: *const MemoryDescriptor,
    num_descriptors: c_uint,
}

/// A readable stretch of the console's address space.
#[derive(Clone, Copy)]
struct Region {
    start: usize,
    len: usize,
    /// Address of the first byte in this process. Stored as a number so the
    /// shared slot can live in a static.
    base: usize,
    /// False for read-only memory such as the game cartridge.
    writable: bool,
}

type EnvironmentFn = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
type VideoFn = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
type AudioSampleFn = unsafe extern "C" fn(i16, i16);
type AudioBatchFn = unsafe extern "C" fn(*const i16, usize) -> usize;
type InputPollFn = unsafe extern "C" fn();
type InputStateFn = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

/// What the callbacks write to and read from.
struct Shared {
    format: PixelFormat,
    /// Latest frame as 0x00RRGGBB, row by row.
    frame: Vec<u32>,
    width: usize,
    height: usize,
    /// Interleaved stereo samples produced since the host last took them.
    audio: Vec<i16>,
    /// Pressed buttons, one bit per `pad` number.
    buttons: u16,
    /// Where the picture is being touched, if it is: each coordinate runs
    /// from -0x7FFF at the left or top edge to 0x7FFF at the other.
    touch: Option<(i16, i16)>,
    regions: Vec<Region>,
    system_dir: CString,
    save_dir: CString,
}

/// One core option: the core fills in `key` and asks for `value`.
#[repr(C)]
struct Variable {
    key: *const c_char,
    value: *const c_char,
}

/// The few core options Omniboy sets. Every Game Boy game runs as on a
/// Game Boy Color. Left to itself the core starts some games as on a Super
/// Game Boy, at another speed and inside a picture frame.
///
/// The dual-screen core is told to take touches as positions on the
/// picture, and to use its faster way of running the game where it has one.
const CORE_OPTIONS: [(&CStr, &CStr); 5] = [
    (c"mgba_gb_model", c"Game Boy Color"),
    (c"mgba_sgb_borders", c"OFF"),
    (c"desmume_pointer_mouse", c"enabled"),
    (c"desmume_pointer_type", c"touch"),
    (c"desmume_cpu_mode", c"jit"),
];

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn with_shared<R>(f: impl FnOnce(&mut Shared) -> R) -> Option<R> {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(f)
}

/// Where a core sends its log lines. Some cores call this without
/// checking that the host gave them one, so Omniboy always does. The lines
/// are dropped: the core passes a format and a varying list of values, of
/// which only the fixed first two are declared here and none are read.
unsafe extern "C" fn on_log(_level: c_uint, _format: *const c_char) {}

unsafe extern "C" fn on_environment(cmd: c_uint, data: *mut c_void) -> bool {
    match cmd & !ENV_EXPERIMENTAL {
        ENV_GET_LOG_INTERFACE => {
            unsafe {
                *(data as *mut unsafe extern "C" fn(c_uint, *const c_char)) = on_log;
            }
            true
        }
        ENV_GET_CAN_DUPE => {
            unsafe { *(data as *mut bool) = true };
            true
        }
        ENV_SET_PIXEL_FORMAT => {
            let format = match unsafe { *(data as *const c_uint) } {
                0 => PixelFormat::Rgb1555,
                1 => PixelFormat::Xrgb8888,
                2 => PixelFormat::Rgb565,
                _ => return false,
            };
            with_shared(|s| s.format = format).is_some()
        }
        ENV_GET_SYSTEM_DIRECTORY => with_shared(|s| unsafe {
            *(data as *mut *const c_char) = s.system_dir.as_ptr();
        })
        .is_some(),
        ENV_GET_SAVE_DIRECTORY => with_shared(|s| unsafe {
            *(data as *mut *const c_char) = s.save_dir.as_ptr();
        })
        .is_some(),
        ENV_GET_VARIABLE => {
            let var = unsafe { &mut *(data as *mut Variable) };
            if var.key.is_null() {
                return false;
            }
            let key = unsafe { CStr::from_ptr(var.key) };
            match CORE_OPTIONS.iter().find(|(k, _)| *k == key) {
                Some((_, value)) => {
                    var.value = value.as_ptr();
                    true
                }
                // Any other option keeps the core's default.
                None => false,
            }
        }
        ENV_SET_MEMORY_MAPS => {
            let map = unsafe { &*(data as *const MemoryMap) };
            if map.descriptors.is_null() {
                return false;
            }
            let descs = unsafe {
                std::slice::from_raw_parts(map.descriptors, map.num_descriptors as usize)
            };
            let regions: Vec<Region> = descs
                .iter()
                .filter(|d| !d.ptr.is_null() && d.len > 0)
                .map(|d| Region {
                    start: d.start,
                    len: d.len,
                    base: d.ptr as usize + d.offset,
                    writable: d.flags & MEMDESC_CONST == 0,
                })
                .collect();
            with_shared(|s| s.regions = regions).is_some()
        }
        // Everything else (core options, logging, rumble, ...) is optional.
        // Answering "not supported" makes the core use its defaults.
        _ => false,
    }
}

unsafe extern "C" fn on_video(data: *const c_void, width: c_uint, height: c_uint, pitch: usize) {
    if data.is_null() {
        return; // The core repeated the previous frame.
    }
    let (w, h) = (width as usize, height as usize);
    with_shared(|s| {
        s.width = w;
        s.height = h;
        s.frame.resize(w * h, 0);
        for y in 0..h {
            let row = unsafe { (data as *const u8).add(y * pitch) };
            let out = &mut s.frame[y * w..(y + 1) * w];
            match s.format {
                PixelFormat::Xrgb8888 => {
                    let src = unsafe { std::slice::from_raw_parts(row as *const u32, w) };
                    for (o, &p) in out.iter_mut().zip(src) {
                        *o = p & 0x00FF_FFFF;
                    }
                }
                PixelFormat::Rgb565 => {
                    let src = unsafe { std::slice::from_raw_parts(row as *const u16, w) };
                    for (o, &p) in out.iter_mut().zip(src) {
                        let (r, g, b) = ((p >> 11) & 0x1F, (p >> 5) & 0x3F, p & 0x1F);
                        *o = expand(r, 5) << 16 | expand(g, 6) << 8 | expand(b, 5);
                    }
                }
                PixelFormat::Rgb1555 => {
                    let src = unsafe { std::slice::from_raw_parts(row as *const u16, w) };
                    for (o, &p) in out.iter_mut().zip(src) {
                        let (r, g, b) = ((p >> 10) & 0x1F, (p >> 5) & 0x1F, p & 0x1F);
                        *o = expand(r, 5) << 16 | expand(g, 5) << 8 | expand(b, 5);
                    }
                }
            }
        }
    });
}

/// Widens a 5 or 6 bit colour channel to 8 bits.
fn expand(v: u16, bits: u32) -> u32 {
    let v = v as u32;
    (v << (8 - bits)) | (v >> (2 * bits - 8))
}

unsafe extern "C" fn on_audio_sample(left: i16, right: i16) {
    with_shared(|s| s.audio.extend_from_slice(&[left, right]));
}

unsafe extern "C" fn on_audio_batch(data: *const i16, frames: usize) -> usize {
    if !data.is_null() {
        let samples = unsafe { std::slice::from_raw_parts(data, frames * 2) };
        with_shared(|s| s.audio.extend_from_slice(samples));
    }
    frames
}

unsafe extern "C" fn on_input_poll() {}

unsafe extern "C" fn on_input_state(
    port: c_uint,
    device: c_uint,
    _index: c_uint,
    id: c_uint,
) -> i16 {
    if port == 0 && device == DEVICE_POINTER {
        let touch = with_shared(|s| s.touch).flatten();
        return match (id, touch) {
            (POINTER_X, Some((x, _))) => x,
            (POINTER_Y, Some((_, y))) => y,
            (POINTER_PRESSED, Some(_)) => 1,
            _ => 0,
        };
    }
    if port != 0 || device != DEVICE_JOYPAD {
        return 0;
    }
    let buttons = with_shared(|s| s.buttons).unwrap_or(0);
    if id == JOYPAD_MASK {
        buttons as i16
    } else if id < 16 {
        ((buttons >> id) & 1) as i16
    } else {
        0
    }
}

/// The functions Omniboy calls in a core.
struct Api {
    deinit: unsafe extern "C" fn(),
    get_system_av_info: unsafe extern "C" fn(*mut AvInfo),
    load_game: unsafe extern "C" fn(*const GameInfo) -> bool,
    unload_game: unsafe extern "C" fn(),
    run: unsafe extern "C" fn(),
    get_memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void,
    get_memory_size: unsafe extern "C" fn(c_uint) -> usize,
}

/// A loaded core with a game running in it.
pub struct Core {
    api: Api,
    pub fps: f64,
    pub sample_rate: f64,
    /// For a core that publishes no memory map: the address the game sees
    /// its working memory at.
    ram_at: u32,
    // Kept alive for as long as the core may read them.
    _rom: Vec<u8>,
    _rom_path: CString,
    // Dropped last: unloading the library invalidates every pointer above.
    _lib: Library,
}

impl Core {
    /// Loads the core at `core_path` and starts `rom` in it.
    ///
    /// `data_dir` is where the core may keep its own files.
    pub fn start(core_path: &Path, rom: Vec<u8>, rom_path: &Path, data_dir: &Path) -> Result<Core> {
        let dir = CString::new(data_dir.to_string_lossy().as_bytes())?;
        {
            let mut slot = SHARED.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                bail!("a core is already running");
            }
            *slot = Some(Shared {
                format: PixelFormat::Rgb1555,
                frame: Vec::new(),
                width: 0,
                height: 0,
                audio: Vec::new(),
                buttons: 0,
                touch: None,
                regions: Vec::new(),
                system_dir: dir,
                // Cores that write their own save files put them with the
                // saves Omniboy writes.
                save_dir: CString::new(data_dir.join("saves").to_string_lossy().as_bytes())?,
            });
        }
        let started = unsafe { Self::start_inner(core_path, rom, rom_path) };
        if started.is_err() {
            *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        started
    }

    unsafe fn start_inner(core_path: &Path, rom: Vec<u8>, rom_path: &Path) -> Result<Core> {
        unsafe {
            let lib = Library::new(core_path).with_context(|| {
                format!("could not load the emulator core {}", core_path.display())
            })?;
            macro_rules! sym {
                ($name:literal, $ty:ty) => {
                    *lib.get::<$ty>($name).with_context(|| {
                        format!("the core is missing {}", String::from_utf8_lossy($name))
                    })?
                };
            }
            let api_version = sym!(b"retro_api_version", unsafe extern "C" fn() -> c_uint);
            if api_version() != 1 {
                bail!(
                    "the core speaks libretro version {}, Omniboy needs 1",
                    api_version()
                );
            }
            sym!(
                b"retro_set_environment",
                unsafe extern "C" fn(EnvironmentFn)
            )(on_environment);
            sym!(b"retro_set_video_refresh", unsafe extern "C" fn(VideoFn))(on_video);
            sym!(
                b"retro_set_audio_sample",
                unsafe extern "C" fn(AudioSampleFn)
            )(on_audio_sample);
            sym!(
                b"retro_set_audio_sample_batch",
                unsafe extern "C" fn(AudioBatchFn)
            )(on_audio_batch);
            sym!(b"retro_set_input_poll", unsafe extern "C" fn(InputPollFn))(on_input_poll);
            sym!(b"retro_set_input_state", unsafe extern "C" fn(InputStateFn))(on_input_state);
            sym!(b"retro_init", unsafe extern "C" fn())();

            let api = Api {
                deinit: sym!(b"retro_deinit", unsafe extern "C" fn()),
                get_system_av_info: sym!(
                    b"retro_get_system_av_info",
                    unsafe extern "C" fn(*mut AvInfo)
                ),
                load_game: sym!(
                    b"retro_load_game",
                    unsafe extern "C" fn(*const GameInfo) -> bool
                ),
                unload_game: sym!(b"retro_unload_game", unsafe extern "C" fn()),
                run: sym!(b"retro_run", unsafe extern "C" fn()),
                get_memory_data: sym!(
                    b"retro_get_memory_data",
                    unsafe extern "C" fn(c_uint) -> *mut c_void
                ),
                get_memory_size: sym!(
                    b"retro_get_memory_size",
                    unsafe extern "C" fn(c_uint) -> usize
                ),
            };

            let rom_path_c = CString::new(rom_path.to_string_lossy().as_bytes())?;
            let info = GameInfo {
                path: rom_path_c.as_ptr(),
                data: rom.as_ptr() as *const c_void,
                size: rom.len(),
                meta: std::ptr::null(),
            };
            if !(api.load_game)(&info) {
                (api.deinit)();
                return Err(anyhow!("the emulator core refused this game file"));
            }
            let mut av = AvInfo::default();
            (api.get_system_av_info)(&mut av);
            Ok(Core {
                api,
                fps: if av.timing.fps > 1.0 {
                    av.timing.fps
                } else {
                    60.0
                },
                sample_rate: if av.timing.sample_rate > 1.0 {
                    av.timing.sample_rate
                } else {
                    48000.0
                },
                ram_at: 0xC000,
                _rom: rom,
                _rom_path: rom_path_c,
                _lib: lib,
            })
        }
    }

    /// Sets which buttons are held, as a bit per `pad` number.
    pub fn set_buttons(&mut self, buttons: u16) {
        with_shared(|s| s.buttons = buttons);
    }

    /// Touches the picture at a place, or lifts the pen with None. Each
    /// coordinate runs from 0.0 at the left or top edge of the whole
    /// picture to 1.0 at the other.
    pub fn set_touch(&mut self, at: Option<(f64, f64)>) {
        let scale = |v: f64| ((v.clamp(0.0, 1.0) * 2.0 - 1.0) * 32767.0) as i16;
        with_shared(|s| s.touch = at.map(|(x, y)| (scale(x), scale(y))));
    }

    /// Says where the game sees its working memory, for a core that
    /// publishes no memory map of its own.
    pub fn set_ram_address(&mut self, addr: u32) {
        self.ram_at = addr;
    }

    /// Emulates one video frame.
    pub fn run_frame(&mut self) {
        unsafe { (self.api.run)() };
    }

    /// Hands the latest picture to `f` as (pixels, width, height).
    pub fn with_frame<R>(&self, f: impl FnOnce(&[u32], usize, usize) -> R) -> R {
        let mut f = Some(f);
        with_shared(|s| (f.take().unwrap())(&s.frame, s.width, s.height))
            .unwrap_or_else(|| (f.take().unwrap())(&[], 0, 0))
    }

    /// Takes the sound produced since the last call (interleaved stereo).
    pub fn take_audio(&mut self) -> Vec<i16> {
        with_shared(|s| std::mem::take(&mut s.audio)).unwrap_or_default()
    }

    fn memory(&self, id: c_uint) -> &[u8] {
        unsafe {
            let ptr = (self.api.get_memory_data)(id) as *const u8;
            let len = (self.api.get_memory_size)(id);
            if ptr.is_null() || len == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(ptr, len)
            }
        }
    }

    fn memory_mut(&mut self, id: c_uint) -> &mut [u8] {
        unsafe {
            let ptr = (self.api.get_memory_data)(id) as *mut u8;
            let len = (self.api.get_memory_size)(id);
            if ptr.is_null() || len == 0 {
                &mut []
            } else {
                std::slice::from_raw_parts_mut(ptr, len)
            }
        }
    }

    /// The console's working memory, as the core exposes it.
    pub fn system_ram(&self) -> &[u8] {
        self.memory(MEMORY_SYSTEM_RAM)
    }

    /// The cartridge's battery save. A cartridge with a clock has the
    /// clock's state added at the end, the way mGBA's own save files do.
    pub fn save_ram(&self) -> Vec<u8> {
        let mut save = self.memory(MEMORY_SAVE_RAM).to_vec();
        if !save.is_empty() {
            save.extend_from_slice(self.memory(MEMORY_RTC));
        }
        save
    }

    /// Puts an existing save into the cartridge, and the clock's state if
    /// the save carries one. Call before the first frame.
    pub fn load_save_ram(&mut self, save: &[u8]) {
        let ram = self.memory_mut(MEMORY_SAVE_RAM);
        let n = ram.len().min(save.len());
        ram[..n].copy_from_slice(&save[..n]);
        let rest = &save[n..];
        let clock = self.memory_mut(MEMORY_RTC);
        // Older files leave out the clock's last four bytes. A block of
        // nothing but 0xFF is a clock the core never wrote.
        if !clock.is_empty() && rest.len() + 4 >= clock.len() && rest.iter().any(|&b| b != 0xFF) {
            let n = clock.len().min(rest.len());
            clock[..n].copy_from_slice(&rest[..n]);
        }
    }

    /// Reads one byte of the console's memory by the address the game
    /// itself uses (for Game Boy, the 16-bit bus address).
    ///
    /// Cores that publish a memory map are read through it. For cores that
    /// do not, the plain system memory block is read, taken to start at
    /// the address given to `set_ram_address` (Game Boy working memory at
    /// 0xC000 unless told otherwise). Anything else returns None.
    pub fn read(&self, addr: u32) -> Option<u8> {
        let addr = addr as usize;
        let region = with_shared(|s| {
            s.regions
                .iter()
                .find(|r| addr >= r.start && addr - r.start < r.len)
                .copied()
        })
        .flatten();
        if let Some(r) = region {
            // The core keeps these blocks alive while a game is loaded, and
            // `self` existing means a game is loaded.
            return Some(unsafe { *((r.base + (addr - r.start)) as *const u8) });
        }
        let ram_at = self.ram_at as usize;
        if addr >= ram_at {
            return self.system_ram().get(addr - ram_at).copied();
        }
        None
    }

    /// Reads a stretch of the console's memory in one go. Bytes that
    /// cannot be read come back as zero.
    pub fn read_range(&self, start: u32, len: u32) -> Vec<u8> {
        let (start, len) = (start as usize, len as usize);
        let regions = with_shared(|s| s.regions.clone()).unwrap_or_default();
        let mut out = vec![0; len];
        if regions.is_empty() {
            if let Some(from) = start.checked_sub(self.ram_at as usize) {
                let ram = self.system_ram();
                let from = from.min(ram.len());
                let n = len.min(ram.len() - from);
                out[..n].copy_from_slice(&ram[from..from + n]);
            }
            return out;
        }
        // The stretch may run across several blocks of the core's map.
        let mut done = 0;
        while done < len {
            let addr = start + done;
            let Some(r) = regions
                .iter()
                .find(|r| addr >= r.start && addr - r.start < r.len)
            else {
                done += 1;
                continue;
            };
            let n = (len - done).min(r.len - (addr - r.start));
            let src =
                unsafe { std::slice::from_raw_parts((r.base + (addr - r.start)) as *const u8, n) };
            out[done..done + n].copy_from_slice(src);
            done += n;
        }
        out
    }

    /// Writes one byte of the console's memory by the address the game
    /// itself uses. Only memory the core's map marks as writable can be
    /// changed. Returns false when the address cannot be written.
    pub fn write(&mut self, addr: u32, value: u8) -> bool {
        let addr = addr as usize;
        let region = with_shared(|s| {
            s.regions
                .iter()
                .find(|r| addr >= r.start && addr - r.start < r.len)
                .copied()
        })
        .flatten();
        match region {
            Some(r) if r.writable => {
                unsafe { *((r.base + (addr - r.start)) as *mut u8) = value };
                true
            }
            Some(_) => false,
            None => {
                let ram_at = self.ram_at as usize;
                let ram = self.memory_mut(MEMORY_SYSTEM_RAM);
                match addr.checked_sub(ram_at).and_then(|i| ram.get_mut(i)) {
                    Some(byte) => {
                        *byte = value;
                        true
                    }
                    None => false,
                }
            }
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        unsafe {
            (self.api.unload_game)();
            (self.api.deinit)();
        }
        *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// The file name a core has on this system, for example `mgba_libretro.dll`.
pub fn core_file_name(core: &str) -> String {
    let ext = if cfg!(windows) {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    format!("{core}_libretro.{ext}")
}

/// Reads a core's own name and version without starting it.
pub fn describe(core_path: &Path) -> Result<String> {
    #[repr(C)]
    struct SystemInfo {
        library_name: *const c_char,
        library_version: *const c_char,
        valid_extensions: *const c_char,
        need_fullpath: bool,
        block_extract: bool,
    }
    unsafe {
        let lib = Library::new(core_path)?;
        let get = *lib.get::<unsafe extern "C" fn(*mut SystemInfo)>(b"retro_get_system_info")?;
        let mut info: SystemInfo = std::mem::zeroed();
        get(&mut info);
        let text = |p: *const c_char| {
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        Ok(format!(
            "{} {}",
            text(info.library_name),
            text(info.library_version)
        ))
    }
}
