use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

/// A display mode expressed in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub aspect: f64,
}

impl DisplayMode {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, aspect: f64::from(width) / f64::from(height.max(1)) }
    }

    fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// The current and selectable modes of the host's primary display.
#[derive(Debug, Clone, Serialize)]
pub struct DisplayInfo {
    pub supported: bool,
    pub current: Option<DisplayMode>,
    pub modes: Vec<DisplayMode>,
    pub detail: String,
}

/// Result of trying to apply a viewer-requested display size.
#[derive(Debug, Clone)]
pub enum DisplayOutcome {
    Switched { mode: DisplayMode },
    Unchanged { detail: String },
    Unsupported { detail: String },
    Failed { detail: String },
}

impl DisplayOutcome {
    pub fn switched(&self) -> bool {
        matches!(self, Self::Switched { .. })
    }

    pub fn message(&self) -> String {
        match self {
            Self::Switched { mode } => {
                format!("switched to {}x{}", mode.width, mode.height)
            }
            Self::Unchanged { detail } => detail.clone(),
            Self::Unsupported { detail } => detail.clone(),
            Self::Failed { detail } => detail.clone(),
        }
    }
}

/// Shared state for the one-shot viewer-to-display negotiation.
///
/// Only the first valid viewer request changes the display. Later requests
/// still update the remembered target so `GET /api/display` can explain what
/// the browser asked for, but they never reconfigure a live stream.
#[derive(Default)]
pub struct DisplayController {
    attempted: AtomicBool,
    desired: Mutex<Option<DisplayMode>>,
    last: Mutex<Option<String>>,
}

impl DisplayController {
    /// Remember a new target and report whether this is the first attempt.
    pub fn claim(&self, desired: DisplayMode) -> bool {
        if let Ok(mut slot) = self.desired.lock() {
            *slot = Some(desired);
        }

        !self.attempted.swap(true, Ordering::SeqCst)
    }

    pub fn desired(&self) -> Option<DisplayMode> {
        self.desired.lock().ok().and_then(|slot| *slot)
    }

    pub fn last(&self) -> Option<String> {
        self.last.lock().ok().and_then(|slot| slot.clone())
    }

    /// Try to match the host display to `desired`, never producing an error.
    pub fn apply(&self, desired: DisplayMode) -> DisplayOutcome {
        let info = info();

        let outcome = if !info.supported {
            DisplayOutcome::Unsupported { detail: info.detail.clone() }
        } else if let Some(mode) = choose_mode(&info.modes, desired) {
            if info.current.is_some_and(|current| same_mode(current, mode)) {
                DisplayOutcome::Unchanged {
                    detail: format!(
                        "viewer already matches the current {}x{} mode",
                        mode.width, mode.height
                    ),
                }
            } else {
                match platform::set_mode(mode) {
                    Ok(()) => DisplayOutcome::Switched { mode },
                    Err(error) => DisplayOutcome::Failed { detail: error.to_string() },
                }
            }
        } else {
            DisplayOutcome::Unchanged {
                detail: format!(
                    "no {:.3}:1 mode fits the requested {}x{}; keeping the current mode",
                    desired.aspect, desired.width, desired.height
                ),
            }
        };

        match &outcome {
            DisplayOutcome::Switched { mode } => {
                tracing::info!(
                    width = mode.width,
                    height = mode.height,
                    "display mode switched to match the viewer"
                );
            }
            DisplayOutcome::Unchanged { detail } => {
                tracing::info!(%detail, "display mode left unchanged");
            }
            DisplayOutcome::Unsupported { detail } => {
                tracing::info!(%detail, "display mode switching is unavailable");
            }
            DisplayOutcome::Failed { detail } => {
                tracing::warn!(%detail, "display mode switch failed; keeping the current mode");
            }
        }

        if let Ok(mut slot) = self.last.lock() {
            *slot = Some(outcome.message());
        }

        outcome
    }
}

/// Enumerate the primary display's current mode and available modes.
pub fn info() -> DisplayInfo {
    platform::info()
}

/// Pick the best mode that fits inside `target` and matches its aspect ratio.
///
/// Keeping the mode at or below the requested size avoids producing more
/// pixels than the viewer can show. A 1% aspect tolerance absorbs the rounding
/// introduced by multiplying CSS pixels by `devicePixelRatio`.
fn choose_mode(modes: &[DisplayMode], target: DisplayMode) -> Option<DisplayMode> {
    const ASPECT_TOLERANCE: f64 = 0.01;

    modes
        .iter()
        .copied()
        .filter(|mode| mode.width > 0 && mode.height > 0)
        .filter(|mode| {
            (mode.aspect - target.aspect).abs() / target.aspect.max(f64::EPSILON)
                <= ASPECT_TOLERANCE
        })
        .filter(|mode| mode.width <= target.width && mode.height <= target.height)
        .max_by_key(|mode| mode.area())
}

fn same_mode(a: DisplayMode, b: DisplayMode) -> bool {
    a.width == b.width && a.height == b.height
}

#[cfg(target_os = "linux")]
mod platform {
    use std::process::Command;

    use anyhow::{Result, anyhow};

    use super::{DisplayInfo, DisplayMode};

    #[derive(Debug, Default)]
    struct Output {
        name: String,
        primary: bool,
        current: Option<DisplayMode>,
        modes: Vec<DisplayMode>,
    }

    pub fn info() -> DisplayInfo {
        let outputs = match query() {
            Ok(outputs) => outputs,
            Err(error) => {
                return DisplayInfo {
                    supported: false,
                    current: None,
                    modes: Vec::new(),
                    detail: error.to_string(),
                };
            }
        };

        let Some(output) = select_output(&outputs) else {
            return DisplayInfo {
                supported: false,
                current: None,
                modes: Vec::new(),
                detail: "xrandr reported no connected output".to_string(),
            };
        };

        DisplayInfo {
            supported: !output.modes.is_empty(),
            current: output.current,
            modes: output.modes.clone(),
            detail: format!("xrandr output {} (primary: {})", output.name, output.primary),
        }
    }

    pub fn set_mode(mode: DisplayMode) -> Result<()> {
        let outputs = query()?;
        let output = select_output(&outputs)
            .ok_or_else(|| anyhow!("xrandr reported no connected output"))?;
        let size = format!("{}x{}", mode.width, mode.height);

        let result = Command::new("xrandr")
            .args(["--output", output.name.as_str(), "--mode", size.as_str()])
            .output()
            .map_err(|error| anyhow!("could not run xrandr: {error}"))?;

        if result.status.success() {
            Ok(())
        } else {
            let detail = String::from_utf8_lossy(&result.stderr);
            Err(anyhow!("xrandr --output {} --mode {size} failed: {}", output.name, detail.trim()))
        }
    }

    fn select_output(outputs: &[Output]) -> Option<&Output> {
        outputs
            .iter()
            .find(|output| output.primary && !output.modes.is_empty())
            .or_else(|| outputs.iter().find(|output| !output.modes.is_empty()))
    }

    fn query() -> Result<Vec<Output>> {
        let result = Command::new("xrandr")
            .arg("--query")
            .output()
            .map_err(|error| anyhow!("could not run xrandr: {error}"))?;

        if !result.status.success() {
            return Err(anyhow!(
                "xrandr --query failed: {}",
                String::from_utf8_lossy(&result.stderr).trim()
            ));
        }

        Ok(parse(&String::from_utf8_lossy(&result.stdout)))
    }

    fn parse(text: &str) -> Vec<Output> {
        let mut outputs: Vec<Output> = Vec::new();

        for line in text.lines() {
            let indented = line.chars().next().is_some_and(char::is_whitespace);
            let tokens: Vec<&str> = line.split_whitespace().collect();

            if !indented {
                if tokens.get(1).copied() != Some("connected") {
                    continue;
                }

                outputs.push(Output {
                    name: tokens[0].to_string(),
                    primary: tokens.contains(&"primary"),
                    current: tokens.iter().find_map(|token| parse_size(token)),
                    modes: Vec::new(),
                });
                continue;
            }

            let Some(output) = outputs.last_mut() else {
                continue;
            };

            if let Some(mode) = tokens.first().and_then(|token| parse_size(token))
                && !output.modes.contains(&mode)
            {
                output.modes.push(mode);
            }
        }

        outputs
    }

    fn parse_size(token: &str) -> Option<DisplayMode> {
        let token = token.split('+').next()?;
        let (width, height) = token.split_once('x')?;
        let width = width.parse::<u32>().ok()?;
        let height = height.parse::<u32>().ok()?;

        (width > 0 && height > 0).then(|| DisplayMode::new(width, height))
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::mem::size_of;

    use anyhow::{Result, anyhow};
    use windows::Win32::Graphics::Gdi::{
        CDS_TYPE, ChangeDisplaySettingsW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_PELSHEIGHT,
        DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
    };
    use windows::core::PCWSTR;

    use super::{DisplayInfo, DisplayMode};

    const ENUM_LIMIT: u32 = 4096;

    pub fn info() -> DisplayInfo {
        let current = current_mode();
        let modes = modes();

        DisplayInfo {
            supported: current.is_some() || !modes.is_empty(),
            current,
            modes,
            detail: "Win32 EnumDisplaySettingsW on the primary display".to_string(),
        }
    }

    pub fn set_mode(mode: DisplayMode) -> Result<()> {
        let mut devmode = current_devmode()?;
        devmode.dmPelsWidth = mode.width;
        devmode.dmPelsHeight = mode.height;
        devmode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;

        // A zero flags value applies the mode to this session only; writing it
        // to the registry would make a browser window permanently resize the
        // runner for every later login.
        let result =
            unsafe { ChangeDisplaySettingsW(Some(std::ptr::from_ref(&devmode)), CDS_TYPE(0)) };

        if result == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(anyhow!("ChangeDisplaySettingsW returned {result:?}"))
        }
    }

    fn current_mode() -> Option<DisplayMode> {
        let mut devmode = empty_devmode();
        let ok =
            unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut devmode) };

        (ok.as_bool() && devmode.dmPelsWidth > 0 && devmode.dmPelsHeight > 0)
            .then(|| DisplayMode::new(devmode.dmPelsWidth, devmode.dmPelsHeight))
    }

    fn modes() -> Vec<DisplayMode> {
        let mut modes = Vec::new();

        for index in 0..ENUM_LIMIT {
            let mut devmode = empty_devmode();
            let ok = unsafe {
                EnumDisplaySettingsW(
                    PCWSTR::null(),
                    ENUM_DISPLAY_SETTINGS_MODE(index),
                    &mut devmode,
                )
            };

            if !ok.as_bool() {
                break;
            }
            if devmode.dmPelsWidth == 0 || devmode.dmPelsHeight == 0 {
                continue;
            }
            // Low-colour modes look noticeably worse after encoding.
            if devmode.dmBitsPerPel != 0 && devmode.dmBitsPerPel < 24 {
                continue;
            }

            let mode = DisplayMode::new(devmode.dmPelsWidth, devmode.dmPelsHeight);
            if !modes.contains(&mode) {
                modes.push(mode);
            }
        }

        modes
    }

    fn current_devmode() -> Result<DEVMODEW> {
        let mut devmode = empty_devmode();
        let ok =
            unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut devmode) };

        if ok.as_bool() {
            Ok(devmode)
        } else {
            Err(anyhow!("could not read the current display mode"))
        }
    }

    fn empty_devmode() -> DEVMODEW {
        DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..DEVMODEW::default() }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use anyhow::{Result, anyhow};
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;
    use core_graphics::display::{
        CGConfigureDisplayWithDisplayMode, CGConfigureOption, CGDisplay,
        CGDisplayCopyAllDisplayModes, CGDisplayModeGetPixelHeight, CGDisplayModeGetPixelWidth,
    };

    use super::{DisplayInfo, DisplayMode};

    // `CGDisplayMode::all_display_modes` in core-graphics 0.25 wraps every mode
    // with a +0 reference but releases it on drop. The modes are owned by the
    // returned array, so as soon as the array is freed the wrapped values
    // dangle and the first `pixel_width()` call reads freed memory. Enumerate
    // the array ourselves instead, and only read dimensions while it is alive.
    fn copy_modes(
        display: &CGDisplay,
    ) -> Option<CFArray<*const core_graphics::sys::CGDisplayMode>> {
        let array_ref = unsafe { CGDisplayCopyAllDisplayModes(display.id, std::ptr::null()) };

        (!array_ref.is_null()).then(|| unsafe { CFArray::wrap_under_create_rule(array_ref) })
    }

    fn mode_size(mode: *mut core_graphics::sys::CGDisplayMode) -> Option<DisplayMode> {
        let width = u32::try_from(unsafe { CGDisplayModeGetPixelWidth(mode) }).ok()?;
        let height = u32::try_from(unsafe { CGDisplayModeGetPixelHeight(mode) }).ok()?;

        (width > 0 && height > 0).then(|| DisplayMode::new(width, height))
    }

    pub fn info() -> DisplayInfo {
        let display = CGDisplay::main();
        let current = current_mode(&display);
        let modes = modes(&display);

        DisplayInfo {
            supported: current.is_some() || !modes.is_empty(),
            current,
            modes,
            detail: format!("CoreGraphics display {}", display.id),
        }
    }

    pub fn set_mode(mode: DisplayMode) -> Result<()> {
        let display = CGDisplay::main();
        let modes = copy_modes(&display)
            .ok_or_else(|| anyhow!("CoreGraphics returned no display modes"))?;

        // Keep `modes` alive until the configuration completes: its array owns
        // the mode reference passed to CoreGraphics.
        let selected = modes
            .get_all_values()
            .into_iter()
            .find(|candidate| {
                let candidate = *candidate as *mut core_graphics::sys::CGDisplayMode;
                mode_size(candidate) == Some(mode)
            })
            .map(|candidate| candidate as *mut core_graphics::sys::CGDisplayMode)
            .ok_or_else(|| {
                anyhow!(
                    "display mode {}x{} disappeared before it could be applied",
                    mode.width,
                    mode.height
                )
            })?;

        // A session configuration is reverted at logout, so a viewer cannot
        // permanently change the runner's display.
        let configuration = display
            .begin_configuration()
            .map_err(|error| anyhow!("CGBeginDisplayConfiguration failed: {error}"))?;

        let result = unsafe {
            CGConfigureDisplayWithDisplayMode(configuration, display.id, selected, std::ptr::null())
        };

        if result != 0 {
            let _ = display.cancel_configuration(&configuration);
            return Err(anyhow!("CGConfigureDisplayWithDisplayMode failed: {result}"));
        }

        display
            .complete_configuration(&configuration, CGConfigureOption::ConfigureForSession)
            .map_err(|error| anyhow!("CGCompleteDisplayConfiguration failed: {error}"))
    }

    fn current_mode(display: &CGDisplay) -> Option<DisplayMode> {
        let mode = display.display_mode()?;
        let width = u32::try_from(mode.pixel_width()).ok()?;
        let height = u32::try_from(mode.pixel_height()).ok()?;

        (width > 0 && height > 0).then(|| DisplayMode::new(width, height))
    }

    fn modes(display: &CGDisplay) -> Vec<DisplayMode> {
        let Some(modes) = copy_modes(display) else {
            return Vec::new();
        };

        let mut unique = Vec::new();
        for mode in modes.get_all_values() {
            let Some(size) = mode_size(mode as *mut core_graphics::sys::CGDisplayMode) else {
                continue;
            };

            if !unique.contains(&size) {
                unique.push(size);
            }
        }

        unique
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod platform {
    use anyhow::{Result, anyhow};

    use super::{DisplayInfo, DisplayMode};

    pub fn info() -> DisplayInfo {
        DisplayInfo {
            supported: false,
            current: None,
            modes: Vec::new(),
            detail: "display mode switching is unsupported on this operating system".to_string(),
        }
    }

    pub fn set_mode(_mode: DisplayMode) -> Result<()> {
        Err(anyhow!("display mode switching is unsupported on this operating system"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32) -> DisplayMode {
        DisplayMode::new(width, height)
    }

    #[test]
    fn picks_the_largest_mode_that_fits_the_viewer() {
        let modes = [mode(1024, 768), mode(1280, 720), mode(1600, 900), mode(1920, 1080)];

        // A 1440x810 window matches the 16:9 family; 1600x900 is too large.
        assert_eq!(choose_mode(&modes, mode(1440, 810)), Some(mode(1280, 720)));
        // An exact match is preferred over a smaller one.
        assert_eq!(choose_mode(&modes, mode(1600, 900)), Some(mode(1600, 900)));
    }

    #[test]
    fn rejects_modes_with_a_different_aspect_ratio() {
        let modes = [mode(1024, 768)];

        // 1600x900 is 16:9; switching to 4:3 would distort the desktop.
        assert_eq!(choose_mode(&modes, mode(1600, 900)), None);
        // 1280x960 is 4:3 and fits the requested 1366x1024 window.
        assert_eq!(choose_mode(&modes, mode(1366, 1024)), Some(mode(1024, 768)));
    }

    #[test]
    fn never_selects_a_mode_larger_than_the_viewer() {
        let modes = [mode(1920, 1080)];

        assert_eq!(choose_mode(&modes, mode(1280, 720)), None);
    }
}
