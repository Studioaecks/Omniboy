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
const ENV_SET_MESSAGE: c_uint = 6;
const ENV_GET_SYSTEM_DIRECTORY: c_uint = 9;
const ENV_SET_PIXEL_FORMAT: c_uint = 10;
const ENV_SET_HW_RENDER: c_uint = 14;
const ENV_GET_VARIABLE: c_uint = 15;
const ENV_GET_LOG_INTERFACE: c_uint = 27;
const ENV_GET_SAVE_DIRECTORY: c_uint = 31;
const ENV_SET_MEMORY_MAPS: c_uint = 36;
const ENV_SET_HW_SHARED_CONTEXT: c_uint = 44;
const ENV_GET_PREFERRED_HW_RENDER: c_uint = 56;
/// Memory map flag: the core never changes this block, and nobody may.
const MEMDESC_CONST: u64 = 1;
const ENV_EXPERIMENTAL: c_uint = 0x10000;

const DEVICE_JOYPAD: c_uint = 1;
const DEVICE_ANALOG: c_uint = 5;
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

/// What a core that draws with the graphics card asks the host for, and
/// what the host hands back, in the libretro layout.
#[repr(C)]
struct HwRender {
    context_type: c_uint,
    context_reset: Option<unsafe extern "C" fn()>,
    get_current_framebuffer: Option<unsafe extern "C" fn() -> usize>,
    get_proc_address: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
    depth: bool,
    stencil: bool,
    bottom_left_origin: bool,
    version_major: c_uint,
    version_minor: c_uint,
    cache_context: bool,
    context_destroy: Option<unsafe extern "C" fn()>,
    debug_context: bool,
}

/// The two kinds of context Omniboy can offer: desktop OpenGL, old style
/// and core profile.
const HW_OPENGL: c_uint = 1;
const HW_OPENGL_CORE: c_uint = 3;
/// In place of a picture, a core that drew with the graphics card passes
/// this to say "it is in the framebuffer you gave me".
const HW_FRAME_BUFFER_VALID: usize = usize::MAX;

/// An OpenGL context somebody else made, for a core to draw with. The host
/// program supplies it. Omniboy only ever uses it from one thread.
pub trait GlHost {
    fn make_current(&self);
    /// The address of an OpenGL function by name, or null.
    fn proc_address(&self, name: &CStr) -> *const c_void;
    /// The OpenGL version of the context, as (major, minor).
    fn version(&self) -> (u32, u32);
    /// What draws: the graphics card's name as its driver gives it, or
    /// nothing when the driver does not say.
    fn name(&self) -> String {
        String::new()
    }
    /// How many times finer than its own small picture a core may draw,
    /// if it can: the screen has room for that many of its pixels each
    /// way.
    fn fineness(&self) -> u32 {
        1
    }
}

/// What a core asked for with its hardware rendering request.
#[derive(Clone, Copy)]
struct HwWanted {
    depth: bool,
    stencil: bool,
    bottom_left_origin: bool,
    reset: Option<unsafe extern "C" fn()>,
    destroy: Option<unsafe extern "C" fn()>,
}

/// The framebuffer a core draws into, and the context it lives in.
struct HwTarget {
    host: Box<dyn GlHost>,
    gl: glow::Context,
    framebuffer: glow::NativeFramebuffer,
    texture: glow::NativeTexture,
    depth: Option<glow::NativeRenderbuffer>,
    width: usize,
    height: usize,
    bottom_left_origin: bool,
    /// Scratch space for reading a picture back.
    bytes: Vec<u8>,
}

// The slot these live in is only touched from the thread that runs the core.
unsafe impl Send for HwTarget {}

impl HwTarget {
    fn new(host: Box<dyn GlHost>, wanted: HwWanted, width: usize, height: usize) -> Result<Self> {
        use glow::HasContext;
        host.make_current();
        unsafe {
            let gl = glow::Context::from_loader_function_cstr(|name| host.proc_address(name));
            let err = |e: String| anyhow!("OpenGL: {e}");
            let framebuffer = gl.create_framebuffer().map_err(err)?;
            let texture = gl.create_texture().map_err(err)?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let depth = if wanted.depth {
                let rb = gl.create_renderbuffer().map_err(err)?;
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(rb));
                let (format, attachment) = if wanted.stencil {
                    (glow::DEPTH24_STENCIL8, glow::DEPTH_STENCIL_ATTACHMENT)
                } else {
                    (glow::DEPTH_COMPONENT24, glow::DEPTH_ATTACHMENT)
                };
                gl.renderbuffer_storage(glow::RENDERBUFFER, format, width as i32, height as i32);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    Some(rb),
                );
                gl.bind_renderbuffer(glow::RENDERBUFFER, None);
                Some(rb)
            } else {
                None
            };
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                bail!("OpenGL: the framebuffer for the core is not usable ({status:#x})");
            }
            Ok(HwTarget {
                host,
                gl,
                framebuffer,
                texture,
                depth,
                width,
                height,
                bottom_left_origin: wanted.bottom_left_origin,
                bytes: Vec::new(),
            })
        }
    }

    /// Copies the picture the core drew into `frame` as 0x00RRGGBB rows,
    /// top row first.
    fn read_back(&mut self, w: usize, h: usize, frame: &mut Vec<u32>) {
        use glow::HasContext;
        let (w, h) = (w.min(self.width), h.min(self.height));
        self.bytes.resize(w * h * 4, 0);
        frame.resize(w * h, 0);
        unsafe {
            // The core may have left a buffer of its own bound as the place
            // pixels are read into. Ours is plain memory, so it is set
            // aside for the read and put back after.
            let pack = self.gl.get_parameter_i32(glow::PIXEL_PACK_BUFFER_BINDING) as u32;
            self.gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            let reading = self.gl.get_parameter_i32(glow::READ_FRAMEBUFFER_BINDING) as u32;
            self.gl
                .bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.framebuffer));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            // OpenGL counts rows from the bottom. A core that draws
            // "bottom left origin" has its first row there, so what is read
            // comes out upside down for us and is flipped; a core that
            // draws top-down has already put its top row at the bottom of
            // the stretch it used.
            self.gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut self.bytes)),
            );
            self.gl.bind_framebuffer(
                glow::READ_FRAMEBUFFER,
                std::num::NonZeroU32::new(reading).map(glow::NativeFramebuffer),
            );
            self.gl.bind_buffer(
                glow::PIXEL_PACK_BUFFER,
                std::num::NonZeroU32::new(pack).map(glow::NativeBuffer),
            );
        }
        for y in 0..h {
            let src_row = if self.bottom_left_origin {
                h - 1 - y
            } else {
                y
            };
            let src = &self.bytes[src_row * w * 4..(src_row + 1) * w * 4];
            for (o, p) in frame[y * w..(y + 1) * w]
                .iter_mut()
                .zip(src.chunks_exact(4))
            {
                *o = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
            }
        }
    }

    fn delete(&mut self) {
        use glow::HasContext;
        self.host.make_current();
        unsafe {
            self.gl.delete_framebuffer(self.framebuffer);
            self.gl.delete_texture(self.texture);
            if let Some(rb) = self.depth {
                self.gl.delete_renderbuffer(rb);
            }
        }
    }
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
    /// Where the analogue stick is: each coordinate runs from -0x7FFF at
    /// the left or top to 0x7FFF at the other end.
    stick: (i16, i16),
    regions: Vec<Region>,
    system_dir: CString,
    save_dir: CString,
    /// True when the host program can supply an OpenGL context.
    gl_offered: bool,
    /// The OpenGL version of that context.
    gl_version: (u32, u32),
    /// How many times finer than its own size the core may draw.
    fineness: u32,
    /// What the core wanted the player to read, oldest first.
    messages: Vec<String>,
    hw_wanted: Option<HwWanted>,
    hw: Option<HwTarget>,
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

/// The finest a core is asked to draw: this many times its own size.
pub const FINEST: u32 = 8;

/// How many times finer than its own size the player wants games of the 3D
/// handheld drawn, when they said so by setting OMNIBOY_3DS_SCALE (1 is
/// the handheld's own size).
pub fn fineness_wanted() -> Option<u32> {
    let wanted = std::env::var("OMNIBOY_3DS_SCALE").ok()?;
    wanted
        .trim()
        .parse()
        .ok()
        .filter(|n| (1..=FINEST).contains(n))
}

/// True when the player asked for the dual-screen core to draw with the
/// graphics card, by setting OMNIBOY_DS_OPENGL.
pub fn ds_opengl_wanted() -> bool {
    std::env::var_os("OMNIBOY_DS_OPENGL").is_some()
}

/// How many processor cores the dual-screen core is told to use: as many
/// as the computer has, up to the four the core takes. Left to itself it
/// draws its 3D pictures on one. OMNIBOY_DS_CORES names another number.
fn ds_cores() -> &'static CStr {
    let has = std::thread::available_parallelism().map_or(1, |n| n.get());
    ds_cores_of(std::env::var("OMNIBOY_DS_CORES").ok().as_deref(), has)
}

fn ds_cores_of(wanted: Option<&str>, has: usize) -> &'static CStr {
    const COUNTS: [&CStr; 4] = [c"1", c"2", c"3", c"4"];
    let cores = wanted
        .and_then(|w| w.trim().parse::<usize>().ok())
        .filter(|n| (1..=COUNTS.len()).contains(n))
        .unwrap_or(has);
    COUNTS[cores.clamp(1, COUNTS.len()) - 1]
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

/// The latest thing the core wanted the player to read.
fn last_message() -> Option<String> {
    with_shared(|s| s.messages.last().cloned()).flatten()
}

/// Where a core sees the analogue stick when it is pushed part of the way:
/// right and up are positive and 1.0 is as far as it goes. Cores count
/// downwards as positive.
fn stick_at(x: f32, y: f32) -> (i16, i16) {
    let scale = |v: f32| {
        let v = if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        (v * 32767.0).round() as i16
    };
    (scale(x), scale(-y))
}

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
        ENV_SET_HW_RENDER => {
            let ask = unsafe { &mut *(data as *mut HwRender) };
            if !matches!(ask.context_type, HW_OPENGL | HW_OPENGL_CORE) {
                return false;
            }
            // A core that names a version cannot draw with an older one.
            let has = with_shared(|s| s.gl_version).unwrap_or((0, 0));
            if ask.context_type == HW_OPENGL_CORE && (ask.version_major, ask.version_minor) > has {
                return false;
            }
            let wanted = HwWanted {
                depth: ask.depth,
                stencil: ask.stencil,
                bottom_left_origin: ask.bottom_left_origin,
                reset: ask.context_reset,
                destroy: ask.context_destroy,
            };
            let offered = with_shared(|s| {
                if s.gl_offered {
                    s.hw_wanted = Some(wanted);
                }
                s.gl_offered
            })
            .unwrap_or(false);
            if offered {
                ask.get_current_framebuffer = Some(on_get_framebuffer);
                ask.get_proc_address = Some(on_get_proc_address);
            }
            offered
        }
        // A core that can draw in more than one way asks which the host
        // likes. Omniboy lends OpenGL, or nothing.
        ENV_GET_PREFERRED_HW_RENDER => {
            let offered = with_shared(|s| s.gl_offered).unwrap_or(false);
            if offered {
                unsafe { *(data as *mut c_uint) = HW_OPENGL_CORE };
            }
            offered
        }
        // The lent context is the core's alone, so it may keep what it
        // makes there for as long as it runs. (Without the "experimental"
        // mark this number is another, unrelated question.)
        ENV_SET_HW_SHARED_CONTEXT if cmd & ENV_EXPERIMENTAL != 0 => {
            with_shared(|s| s.gl_offered).unwrap_or(false)
        }
        // Something the core wants the player to read: usually why it
        // cannot run a game. The text is the core's only for this call.
        ENV_SET_MESSAGE => {
            let text = unsafe { *(data as *const *const c_char) };
            if text.is_null() {
                return false;
            }
            let text = unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned();
            with_shared(|s| s.messages.push(text)).is_some()
        }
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
            if key == c"desmume_opengl_mode" && ds_opengl_wanted() {
                var.value = c"enabled".as_ptr();
                return true;
            }
            if key == c"desmume_num_cores" {
                var.value = ds_cores().as_ptr();
                return true;
            }
            if key == c"citra_graphics_api" {
                // This core's graphics-card drawing needs OpenGL 4.3.
                let enough = with_shared(|s| s.gl_offered && s.gl_version >= (4, 3));
                var.value = if enough == Some(true) {
                    c"OpenGL"
                } else {
                    c"Software"
                }
                .as_ptr();
                return true;
            }
            if key == c"citra_resolution_factor" {
                // Only the graphics card draws finer. Left to draw by
                // itself, the core keeps to its own size.
                const TIMES: [&CStr; FINEST as usize] =
                    [c"1", c"2", c"3", c"4", c"5", c"6", c"7", c"8"];
                let fine = with_shared(|s| {
                    if s.gl_offered && s.gl_version >= (4, 3) {
                        s.fineness.clamp(1, FINEST)
                    } else {
                        1
                    }
                });
                var.value = TIMES[fine.unwrap_or(1) as usize - 1].as_ptr();
                return true;
            }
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

/// The framebuffer a core that draws with the graphics card must draw into.
unsafe extern "C" fn on_get_framebuffer() -> usize {
    with_shared(|s| s.hw.as_ref().map(|t| t.framebuffer.0.get() as usize))
        .flatten()
        .unwrap_or(0)
}

unsafe extern "C" fn on_get_proc_address(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return std::ptr::null();
    }
    let name = unsafe { CStr::from_ptr(name) };
    with_shared(|s| s.hw.as_ref().map(|t| t.host.proc_address(name) as usize))
        .flatten()
        .unwrap_or(0) as *const c_void
}

unsafe extern "C" fn on_video(data: *const c_void, width: c_uint, height: c_uint, pitch: usize) {
    if data.is_null() {
        return; // The core repeated the previous frame.
    }
    let (w, h) = (width as usize, height as usize);
    if data as usize == HW_FRAME_BUFFER_VALID {
        with_shared(|s| {
            if let Some(target) = s.hw.as_mut() {
                target.read_back(w, h, &mut s.frame);
                s.width = w.min(target.width);
                s.height = h.min(target.height);
            }
        });
        return;
    }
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
    index: c_uint,
    id: c_uint,
) -> i16 {
    // The left analogue stick; there is no right one.
    if port == 0 && device == DEVICE_ANALOG {
        let (x, y) = with_shared(|s| s.stick).unwrap_or((0, 0));
        return match (index, id) {
            (0, 0) => x,
            (0, 1) => y,
            _ => 0,
        };
    }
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
        Self::start_with_gl(core_path, rom, rom_path, data_dir, None)
    }

    /// Like `start`, for a host program that can lend the core an OpenGL
    /// context. A core that draws with the graphics card gets it. Without
    /// one, such a core is told no and may fall back to drawing by itself.
    pub fn start_with_gl(
        core_path: &Path,
        rom: Vec<u8>,
        rom_path: &Path,
        data_dir: &Path,
        gl: Option<Box<dyn GlHost>>,
    ) -> Result<Core> {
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
                stick: (0, 0),
                regions: Vec::new(),
                system_dir: dir,
                // Cores that write their own save files put them with the
                // saves Omniboy writes.
                save_dir: CString::new(data_dir.join("saves").to_string_lossy().as_bytes())?,
                gl_offered: gl.is_some(),
                gl_version: gl.as_ref().map_or((0, 0), |g| g.version()),
                fineness: fineness_wanted()
                    .or(gl.as_ref().map(|g| g.fineness()))
                    .unwrap_or(1),
                messages: Vec::new(),
                hw_wanted: None,
                hw: None,
            });
        }
        let started = unsafe { Self::start_inner(core_path, rom, rom_path, gl) };
        if started.is_err() {
            *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        started
    }

    unsafe fn start_inner(
        core_path: &Path,
        rom: Vec<u8>,
        rom_path: &Path,
        gl: Option<Box<dyn GlHost>>,
    ) -> Result<Core> {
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
                return Err(match last_message() {
                    Some(why) => anyhow!("the emulator core refused this game file: {why}"),
                    None => anyhow!("the emulator core refused this game file"),
                });
            }
            let mut av = AvInfo::default();
            (api.get_system_av_info)(&mut av);
            // A core that asked to draw with the graphics card gets its
            // framebuffer now, and is told the context is ready.
            let wanted = with_shared(|s| s.hw_wanted).flatten();
            if let (Some(wanted), Some(host)) = (wanted, gl) {
                let g = &av.geometry;
                // The size the core draws at. Its "largest" size can be many
                // times that, for settings Omniboy never turns on.
                let width = g.base_width.max(1) as usize;
                let height = g.base_height.max(1) as usize;
                match HwTarget::new(host, wanted, width, height) {
                    Ok(target) => {
                        with_shared(|s| {
                            s.hw = Some(target);
                            s.messages.clear();
                        });
                        if let Some(reset) = wanted.reset {
                            reset();
                        }
                        // A core may only start the game now, and can only
                        // say that it failed with a message.
                        if let Some(why) = last_message() {
                            if let Some(destroy) = wanted.destroy {
                                destroy();
                            }
                            (api.unload_game)();
                            (api.deinit)();
                            return Err(anyhow!("the emulator core could not start: {why}"));
                        }
                    }
                    Err(e) => {
                        (api.unload_game)();
                        (api.deinit)();
                        return Err(e);
                    }
                }
            }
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

    /// True when the running core draws with the graphics card.
    pub fn uses_gl(&self) -> bool {
        with_shared(|s| s.hw.is_some()).unwrap_or(false)
    }

    /// Touches the picture at a place, or lifts the pen with None. Each
    /// coordinate runs from 0.0 at the left or top edge of the whole
    /// picture to 1.0 at the other.
    pub fn set_touch(&mut self, at: Option<(f64, f64)>) {
        let scale = |v: f64| ((v.clamp(0.0, 1.0) * 2.0 - 1.0) * 32767.0) as i16;
        with_shared(|s| s.touch = at.map(|(x, y)| (scale(x), scale(y))));
    }

    /// Pushes the analogue stick as far as it goes towards the held
    /// directions, given as `pad` bits. No direction centres it.
    pub fn set_stick(&mut self, directions: u16) {
        let axis = |minus: u32, plus: u32| {
            let held = |bit: u32| directions & (1 << bit) != 0;
            match (held(minus), held(plus)) {
                (true, false) => -0x7FFF,
                (false, true) => 0x7FFF,
                _ => 0,
            }
        };
        with_shared(|s| s.stick = (axis(pad::LEFT, pad::RIGHT), axis(pad::UP, pad::DOWN)));
    }

    /// Pushes the analogue stick part of the way: right and up are
    /// positive, and 1.0 is as far as it goes.
    pub fn set_stick_at(&mut self, x: f32, y: f32) {
        let at = stick_at(x, y);
        with_shared(|s| s.stick = at);
    }

    /// Says where the game sees its working memory, for a core that
    /// publishes no memory map of its own.
    pub fn set_ram_address(&mut self, addr: u32) {
        self.ram_at = addr;
    }

    /// Emulates one video frame.
    pub fn run_frame(&mut self) {
        with_shared(|s| {
            if let Some(target) = &s.hw {
                target.host.make_current();
            }
        });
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
        let destroy = with_shared(|s| {
            if let Some(t) = s.hw.as_ref() {
                t.host.make_current();
            }
            s.hw_wanted
                .filter(|_| s.hw.is_some())
                .and_then(|w| w.destroy)
        })
        .flatten();
        unsafe {
            if let Some(destroy) = destroy {
                destroy();
            }
            (self.api.unload_game)();
            (self.api.deinit)();
        }
        if let Some(mut target) = with_shared(|s| s.hw.take()).flatten() {
            target.delete();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dual_screen_core_is_told_how_many_processor_cores_to_use() {
        assert_eq!(ds_cores_of(None, 1), c"1");
        assert_eq!(ds_cores_of(None, 3), c"3");
        assert_eq!(ds_cores_of(None, 16), c"4", "four is all the core takes");
        assert_eq!(ds_cores_of(None, 0), c"1");
        assert_eq!(ds_cores_of(Some("1"), 16), c"1", "the player's own word");
        assert_eq!(ds_cores_of(Some(" 2 "), 16), c"2");
        assert_eq!(ds_cores_of(Some("9"), 2), c"2", "not a number it takes");
        assert_eq!(ds_cores_of(Some("many"), 8), c"4");
    }

    #[test]
    fn a_stick_pushed_part_of_the_way_is_told_to_the_core() {
        assert_eq!(stick_at(0.0, 0.0), (0, 0));
        assert_eq!(stick_at(1.0, 0.0), (0x7FFF, 0));
        assert_eq!(stick_at(0.0, 1.0), (0, -0x7FFF), "up is the core's minus");
        assert_eq!(stick_at(-0.5, -0.5), (-16384, 16384));
        assert_eq!(stick_at(3.0, -3.0), (0x7FFF, 0x7FFF), "never past the end");
        assert_eq!(stick_at(f32::NAN, f32::INFINITY), (0, 0));
    }
}
