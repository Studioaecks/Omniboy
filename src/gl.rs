//! An OpenGL context to lend to an emulator core that draws with the
//! graphics card.
//!
//! The context belongs to a small window that is never shown. The core
//! draws into a framebuffer of Omniboy's, and the picture is read back
//! into the same place every other core's picture goes, so the rest of
//! Omniboy does not know the difference.

use anyhow::{Context as _, Result, anyhow};
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{
    ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext,
    PossiblyCurrentGlContext, Version,
};
use glutin::display::{Display, GetGlDisplay, GlDisplay};
use glutin::surface::{Surface, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use omniboy::retro::GlHost;
use std::ffi::{CStr, c_void};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle;
use winit::window::Window;

/// The two screens of the 3D handheld, one above the other.
const PICTURE_3D: (u32, u32) = (400, 480);
/// The finest Omniboy picks by itself. Finer than this costs more than it
/// shows on the screens there are.
const FINEST_BY_ITSELF: u32 = 4;

pub struct Lent {
    version: (u32, u32),
    name: String,
    fineness: u32,
    // Dropped in this order: the context and surface before their window.
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    display: Display,
    _window: Window,
}

impl Lent {
    /// Makes the hidden window and the newest core-profile context the
    /// graphics driver offers, down to version 3.3.
    pub fn new(el: &ActiveEventLoop) -> Result<Lent> {
        // The screen the game will fill decides how fine it is drawn.
        let fineness = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next())
            .map_or(1, |monitor| {
                let size = monitor.size();
                omniboy::ui::fineness((size.width, size.height), PICTURE_3D, FINEST_BY_ITSELF)
            });
        let attributes = Window::default_attributes()
            .with_title("Omniboy graphics")
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(16, 16));
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attributes))
            .build(el, ConfigTemplateBuilder::new(), |configs| {
                // The first format the graphics card itself draws. Windows
                // also lists formats of its own old drawing program, which
                // knows no OpenGL new enough for any core.
                configs
                    .reduce(|best, next| {
                        if next.hardware_accelerated() && !best.hardware_accelerated() {
                            next
                        } else {
                            best
                        }
                    })
                    .expect("the driver offers a pixel format")
            })
            .map_err(|e| anyhow!("no OpenGL on this computer: {e}"))?;
        let window = window.context("the hidden graphics window was not made")?;
        let display = config.display();
        let handle = window.window_handle().map_err(|e| anyhow!("{e}"))?.as_raw();
        let mut last = anyhow!("no OpenGL context could be made");
        for (major, minor) in [(4, 6), (4, 3), (3, 3)] {
            let wanted = ContextAttributesBuilder::new()
                .with_profile(GlProfile::Core)
                .with_context_api(ContextApi::OpenGl(Some(Version::new(major, minor))))
                .build(Some(handle));
            let made = unsafe { display.create_context(&config, &wanted) };
            let not_current = match made {
                Ok(c) => c,
                Err(e) => {
                    last = anyhow!("OpenGL {major}.{minor}: {e}");
                    continue;
                }
            };
            let surface_attributes = window
                .build_surface_attributes(Default::default())
                .map_err(|e| anyhow!("{e}"))?;
            let surface = unsafe { display.create_window_surface(&config, &surface_attributes) }
                .map_err(|e| anyhow!("{e}"))?;
            let context = not_current
                .make_current(&surface)
                .map_err(|e| anyhow!("{e}"))?;
            // The driver may give a newer version than was asked for.
            let mut version = [0i32; 2];
            let get = display.get_proc_address(c"glGetIntegerv");
            if !get.is_null() {
                const MAJOR_VERSION: u32 = 0x821B;
                const MINOR_VERSION: u32 = 0x821C;
                let get: unsafe extern "system" fn(u32, *mut i32) =
                    unsafe { std::mem::transmute(get) };
                unsafe {
                    get(MAJOR_VERSION, &mut version[0]);
                    get(MINOR_VERSION, &mut version[1]);
                }
            }
            let mut version = (version[0].max(0) as u32, version[1].max(0) as u32);
            // What draws, in the driver's own words.
            let mut name = String::new();
            let say = display.get_proc_address(c"glGetString");
            if !say.is_null() {
                const RENDERER: u32 = 0x1F01;
                const VERSION: u32 = 0x1F02;
                let say: unsafe extern "system" fn(u32) -> *const std::ffi::c_char =
                    unsafe { std::mem::transmute(say) };
                let said = |what| {
                    let words = unsafe { say(what) };
                    (!words.is_null()).then(|| {
                        unsafe { CStr::from_ptr(words) }
                            .to_string_lossy()
                            .into_owned()
                    })
                };
                name = said(RENDERER).unwrap_or_default();
                // An OpenGL older than 3.0 does not know the two numbers
                // asked for above and leaves them at nought (the driver
                // Windows itself brings is 1.1): its version is in words.
                if version.0 == 0 {
                    version = said(VERSION)
                        .and_then(|words| version_in(&words))
                        .unwrap_or(version);
                }
            }
            return Ok(Lent {
                version,
                name,
                fineness,
                context,
                surface,
                display,
                _window: window,
            });
        }
        Err(last)
    }
}

/// The version at the start of an OpenGL driver's version words, such as
/// "1.1.0" or "4.6.0 NVIDIA 551.23".
fn version_in(words: &str) -> Option<(u32, u32)> {
    let numbers = words.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = numbers.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

impl GlHost for Lent {
    fn make_current(&self) {
        let _ = self.context.make_current(&self.surface);
    }

    fn proc_address(&self, name: &CStr) -> *const c_void {
        self.display.get_proc_address(name)
    }

    fn version(&self) -> (u32, u32) {
        self.version
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn fineness(&self) -> u32 {
        self.fineness
    }
}

#[cfg(test)]
mod tests {
    use super::version_in;

    #[test]
    fn an_old_drivers_version_is_read_from_its_words() {
        assert_eq!(version_in("1.1.0"), Some((1, 1)));
        assert_eq!(version_in("4.6.0 NVIDIA 551.23"), Some((4, 6)));
        assert_eq!(version_in("4.5 (Core Profile) Mesa 23.2.1"), Some((4, 5)));
        assert_eq!(version_in("OpenGL ES 3.2 Mesa 23.2.1"), Some((3, 2)));
        assert_eq!(version_in("2.1 Metal - 89.3"), Some((2, 1)));
        assert_eq!(version_in(""), None);
        assert_eq!(version_in("unknown"), None);
        assert_eq!(version_in("4"), None);
    }
}
