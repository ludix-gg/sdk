//! The native start-up splash (Windows): the customer's picture in a borderless, see-through (layered) window on its
//! own thread, shown before Tauri creates the webview, so it is up within tens of milliseconds instead of after
//! WebView2 and the page have loaded (about 0.8 s later on a fast PC, more on a slow one).
//!
//! The template passes the picture to [`crate::run_with_splash`] (`src-tauri/splash.png`, which `ldx launcher build`
//! writes from the baked `splash.image`) and starts its main window hidden. Then:
//! - no picture, not Windows, or a picture that doesn't decode: no splash; the core shows the main window at once;
//! - otherwise the splash shows; the page's `<Splash>` sees [`active`] (`splash_state`) and calls `app_ready` once the
//!   launcher is ready; the core waits until `minMs` since the process started, shows the main window, and fades the
//!   splash out (150 ms). Without `app_ready` within [`SAFETY_TIMEOUT`] the main window shows anyway.
//!
//! Styles: `floating` is the picture alone, fitted in [`FLOATING_BOX`] logical pixels; `window` is a window the size
//! of the launcher's main window filled with the background colour, the picture fitted in 70% × 60% of it (as the
//! kit's in-page splash). Placed in the middle of the monitor the main window will open on (its saved position, else
//! the primary monitor), scaled for that monitor's DPI.

use ludix_spec::baked::{SplashSettings, SplashStyle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Shows the main window even if the page never says it is ready.
pub const SAFETY_TIMEOUT: Duration = Duration::from_secs(15);
/// The fade-out when the main window shows.
pub const FADE: Duration = Duration::from_millis(150);
/// `floating`: the picture is fitted in this many logical pixels (never enlarged).
pub const FLOATING_BOX: (u32, u32) = (640, 400);

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether the native splash is showing (the page then leaves its own `<Splash>` out and calls `app_ready`).
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// A decoded picture: `w`×`h` pixels, RGBA, straight (not premultiplied) alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Decode an 8-bit PNG of any colour type to RGBA. `None` for empty bytes or anything that isn't such a PNG.
pub fn decode_png(bytes: &[u8]) -> Option<Rgba> {
    if bytes.is_empty() {
        return None;
    }
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let px = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None, // EXPAND turns palettes into RGB(A)
    };
    (w > 0 && h > 0 && px.len() == (w * h * 4) as usize).then_some(Rgba { w, h, px })
}

/// The largest size with `w`:`h`'s aspect that fits in `max_w`×`max_h`, never larger than `w`×`h`; at least 1×1.
pub fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let s = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(1.0);
    (
        ((w as f64 * s).round() as u32).max(1),
        ((h as f64 * s).round() as u32).max(1),
    )
}

/// Bilinear resize (premultiplied internally, so see-through edges don't darken).
pub fn resize(img: &Rgba, w: u32, h: u32) -> Rgba {
    if (w, h) == (img.w, img.h) {
        return img.clone();
    }
    let pm = premultiply(img);
    let at = |x: u32, y: u32, c: usize| pm.px[((y * img.w + x) * 4) as usize + c] as f64;
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = ((y as f64 + 0.5) * img.h as f64 / h as f64 - 0.5).clamp(0.0, (img.h - 1) as f64);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        let y1 = (y0 + 1).min(img.h - 1);
        for x in 0..w {
            let fx =
                ((x as f64 + 0.5) * img.w as f64 / w as f64 - 0.5).clamp(0.0, (img.w - 1) as f64);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let x1 = (x0 + 1).min(img.w - 1);
            for c in 0..4 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                out[((y * w + x) * 4) as usize + c] =
                    (top * (1.0 - ty) + bottom * ty).round() as u8;
            }
        }
    }
    unpremultiply(&Rgba { w, h, px: out })
}

/// RGBA with each colour multiplied by its alpha.
pub fn premultiply(img: &Rgba) -> Rgba {
    let mut px = img.px.clone();
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    Rgba {
        w: img.w,
        h: img.h,
        px,
    }
}

fn unpremultiply(img: &Rgba) -> Rgba {
    let mut px = img.px.clone();
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            if let Some(v) = (*c as u32 * 255 + a / 2).checked_div(a) {
                *c = v.min(255) as u8;
            }
        }
    }
    Rgba {
        w: img.w,
        h: img.h,
        px,
    }
}

/// The picture (already fitted) centred on a `w`×`h` canvas of `bg`; the result is opaque.
pub fn compose(bg: [u8; 3], w: u32, h: u32, pic: &Rgba) -> Rgba {
    let mut px: Vec<u8> = std::iter::repeat_n([bg[0], bg[1], bg[2], 255], (w * h) as usize)
        .flatten()
        .collect();
    let (ox, oy) = (w.saturating_sub(pic.w) / 2, h.saturating_sub(pic.h) / 2);
    for y in 0..pic.h.min(h) {
        for x in 0..pic.w.min(w) {
            let s = ((y * pic.w + x) * 4) as usize;
            let d = (((y + oy) * w + x + ox) * 4) as usize;
            let a = pic.px[s + 3] as u32;
            for c in 0..3 {
                px[d + c] =
                    ((pic.px[s + c] as u32 * a + px[d + c] as u32 * (255 - a) + 127) / 255) as u8;
            }
        }
    }
    Rgba { w, h, px }
}

/// The splash bitmap for `scale` (monitor DPI / 96): floating, the picture fitted in [`FLOATING_BOX`]; window, a
/// `canvas` (the main window's size in physical pixels) of the background with the picture in 70% × 60% of it, its
/// corners rounded by `radius` (logical pixels, as the template's window shape).
pub fn render(pic: &Rgba, settings: &SplashSettings, canvas: (u32, u32), scale: f64) -> Rgba {
    let px = |v: u32| ((v as f64) * scale).round().max(1.0) as u32;
    match settings.style {
        SplashStyle::Floating => {
            let (w, h) = fit(pic.w, pic.h, px(FLOATING_BOX.0), px(FLOATING_BOX.1));
            resize(pic, w, h)
        }
        SplashStyle::Window => {
            let (cw, ch) = (canvas.0.max(1), canvas.1.max(1));
            let (w, h) = fit(pic.w, pic.h, cw * 7 / 10, ch * 6 / 10);
            let bg = settings.background_rgb().unwrap_or([0x11, 0x13, 0x1c]);
            let mut img = compose(bg, cw, ch, &resize(pic, w, h));
            round_corners(&mut img, settings.radius as f64 * scale);
            img
        }
    }
}

/// Make the corners outside a circle of radius `r` see-through (anti-aliased edge). `r` <= 0: square corners.
pub fn round_corners(img: &mut Rgba, r: f64) {
    let r = r.min(img.w as f64 / 2.0).min(img.h as f64 / 2.0);
    if r <= 0.0 {
        return;
    }
    let ri = r.ceil() as u32;
    for y in 0..ri.min(img.h) {
        for x in 0..ri.min(img.w) {
            // from this pixel's centre to the corner circle's centre
            let (dx, dy) = (r - (x as f64 + 0.5), r - (y as f64 + 0.5));
            let cover = if dx <= 0.0 || dy <= 0.0 {
                1.0
            } else {
                (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
            };
            if cover >= 1.0 {
                continue;
            }
            let (rx, by) = (img.w - 1 - x, img.h - 1 - y);
            for (cx, cy) in [(x, y), (rx, y), (x, by), (rx, by)] {
                let a = &mut img.px[((cy * img.w + cx) * 4 + 3) as usize];
                *a = (*a as f64 * cover).round() as u8;
            }
        }
    }
}

/// Top-left corner that centres a `w`×`h` window in `area` (left, top, right, bottom), kept inside it when larger.
pub fn centre(area: (i32, i32, i32, i32), w: u32, h: u32) -> (i32, i32) {
    let (l, t, r, b) = area;
    let x = l + ((r - l) - w as i32) / 2;
    let y = t + ((b - t) - h as i32) / 2;
    (x.max(l), y.max(t))
}

/// The main window's saved place (left, top, width, height in physical pixels) from tauri-plugin-window-state's
/// file, when there is one with a size.
pub fn saved_rect(state_json: &str) -> Option<(i32, i32, u32, u32)> {
    let v: serde_json::Value = serde_json::from_str(state_json).ok()?;
    let m = v.get("main")?;
    let n = |k: &str| m.get(k)?.as_i64();
    let (x, y, w, h) = (n("x")?, n("y")?, n("width")?, n("height")?);
    (w > 0 && h > 0).then_some((x as i32, y as i32, w as u32, h as u32))
}

/// Start the splash (Windows), unless there is nothing to show. `main` is the main window's logical size;
/// `state_file` is where tauri-plugin-window-state keeps its position (`None`: the primary monitor).
pub fn start(
    png: &[u8],
    settings: Option<&SplashSettings>,
    main: (u32, u32),
    state_file: Option<std::path::PathBuf>,
) {
    let Some(settings) = settings.filter(|s| s.image.is_some()) else {
        return;
    };
    let Some(pic) = decode_png(png) else {
        if !png.is_empty() {
            tauri_plugin_ludix::diag::log(
                "splash",
                "the splash picture could not be read; starting without it",
            );
        }
        return;
    };
    if win::start(pic, settings.clone(), main, state_file) {
        ACTIVE.store(true, Ordering::SeqCst);
    }
}

/// Fade the splash out and close it (no-op without one).
pub fn close() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        win::close();
    }
}

/// Milliseconds since this process was created (0 where unknown).
pub fn since_start() -> Duration {
    win::since_start()
}

#[cfg(windows)]
mod win {
    use super::{centre, render, saved_rect, Rgba, FADE};
    use ludix_spec::baked::SplashSettings;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
        MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        MDT_EFFECTIVE_DPI,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PostMessageW, PostQuitMessage, RegisterClassExW, ShowWindow, TranslateMessage,
        UpdateLayeredWindow, MSG, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_DESTROY, WNDCLASSEXW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const WM_FADE_OUT: u32 = WM_APP + 1;

    /// Windows 11 (build 22000 or later), where DWM rounds undecorated windows' corners.
    fn rounds_corners() -> bool {
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
        };
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (key, value) = (
            wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            wide("CurrentBuildNumber"),
        );
        let mut buf = [0u16; 32];
        let mut len = std::mem::size_of_val(&buf) as u32;
        // SAFETY: NUL-terminated names; `buf` and `len` describe a writable buffer.
        let ok = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        } == 0;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        ok && String::from_utf16_lossy(&buf[..n])
            .trim()
            .parse::<u32>()
            .is_ok_and(|b| b >= 22000)
    }
    static WINDOW: AtomicIsize = AtomicIsize::new(0);

    pub fn since_start() -> Duration {
        let z = || FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user, mut now) = (z(), z(), z(), z(), z());
        let ticks = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        // SAFETY: plain out-parameters; the pseudo handle needs no closing.
        let ok = unsafe {
            GetSystemTimePreciseAsFileTime(&mut now);
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return Duration::ZERO;
        }
        Duration::from_nanos(ticks(&now).saturating_sub(ticks(&created)) * 100)
    }

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(h, m, w, l)
    }

    /// Starts the splash thread and waits (briefly) until its window is up or has failed.
    pub fn start(
        pic: Rgba,
        settings: SplashSettings,
        main: (u32, u32),
        state_file: Option<std::path::PathBuf>,
    ) -> bool {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("ludix-splash".into())
            .spawn(move || {
                // SAFETY: Win32 calls on this thread's own window; every handle is released before the thread ends.
                unsafe { run(pic, settings, main, state_file, tx) }
            });
        spawned.is_ok() && rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
    }

    unsafe fn run(
        pic: Rgba,
        settings: SplashSettings,
        main: (u32, u32),
        state_file: Option<std::path::PathBuf>,
        shown: mpsc::Sender<bool>,
    ) {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let saved = state_file
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| saved_rect(&s));
        let monitor = match saved {
            Some((x, y, w, h)) => MonitorFromPoint(
                POINT {
                    x: x + w as i32 / 2,
                    y: y + h as i32 / 2,
                },
                MONITOR_DEFAULTTONEAREST,
            ),
            None => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            let _ = shown.send(false);
            return;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx.max(96) as f64 / 96.0;
        // Where the main window will open: its saved place (size included: the player may have resized it), else
        // its configured size in the middle of the monitor's work area.
        let work = info.rcWork;
        let (area, canvas) = match saved {
            Some((x, y, w, h)) => ((x, y, x + w as i32, y + h as i32), (w, h)),
            None => {
                let px = |v: u32| ((v as f64) * scale).round() as u32;
                (
                    (work.left, work.top, work.right, work.bottom),
                    (px(main.0), px(main.1)),
                )
            }
        };
        // Windows 11 rounds the launcher's corners (DWM); Windows 10 does not, so neither does the splash. DWM does not
        // round a layered window itself, hence the mask.
        let mut settings = settings;
        if !rounds_corners() {
            settings.radius = 0;
        }
        let img = render(&pic, &settings, canvas, scale);
        let (x, y) = centre(area, img.w, img.h);

        let inst = GetModuleHandleW(std::ptr::null());
        let class: Vec<u16> = "LudixSplash\0".encode_utf16().collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            x,
            y,
            img.w as i32,
            img.h as i32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            let _ = shown.send(false);
            return;
        }
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = img.w as i32;
        bmi.bmiHeader.biHeight = -(img.h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(
            mem,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if dib.is_null() || bits.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            DestroyWindow(hwnd);
            let _ = shown.send(false);
            return;
        }
        // Premultiplied BGRA, as UpdateLayeredWindow wants it.
        let pm = super::premultiply(&img);
        let out = std::slice::from_raw_parts_mut(bits as *mut u8, pm.px.len());
        for (d, s) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pm.px.as_chunks::<4>().0)
        {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
        }
        let old = SelectObject(mem, dib);
        let blend = |alpha: u8| BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (pos, size, src) = (
            POINT { x, y },
            SIZE {
                cx: img.w as i32,
                cy: img.h as i32,
            },
            POINT { x: 0, y: 0 },
        );
        UpdateLayeredWindow(
            hwnd,
            screen,
            &pos,
            &size,
            mem,
            &src,
            0,
            &blend(255),
            ULW_ALPHA,
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        WINDOW.store(hwnd as isize, Ordering::SeqCst);
        tauri_plugin_ludix::diag::log(
            "splash",
            &format!(
                "shown ({:?}, {}x{} px) {} ms after start",
                settings.style,
                img.w,
                img.h,
                since_start().as_millis()
            ),
        );
        let _ = shown.send(true);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_FADE_OUT && msg.hwnd == hwnd {
                let steps = 10u32;
                for i in (0..steps).rev() {
                    let a = (255 * i / steps) as u8;
                    UpdateLayeredWindow(
                        hwnd,
                        std::ptr::null_mut(),
                        std::ptr::null(),
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                        0,
                        &blend(a),
                        ULW_ALPHA,
                    );
                    std::thread::sleep(FADE / steps);
                }
                WINDOW.store(0, Ordering::SeqCst);
                DestroyWindow(hwnd);
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
    }

    pub fn close() {
        let h = WINDOW.load(Ordering::SeqCst);
        if h != 0 {
            // SAFETY: posting to a window handle; a stale one is refused by Windows, nothing else.
            unsafe { PostMessageW(h as HWND, WM_FADE_OUT, 0, 0) };
        }
    }
}

#[cfg(not(windows))]
mod win {
    use super::Rgba;
    use ludix_spec::baked::SplashSettings;
    use std::time::Duration;

    pub fn start(_: Rgba, _: SplashSettings, _: (u32, u32), _: Option<std::path::PathBuf>) -> bool {
        false
    }
    pub fn close() {}
    pub fn since_start() -> Duration {
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(color);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    fn settings(style: SplashStyle) -> SplashSettings {
        SplashSettings {
            image: Some("x.png".into()),
            style,
            background: Some("#102030".into()),
            min_ms: 0,
            radius: 0,
        }
    }

    #[test]
    fn decodes_rgba_rgb_and_gray_and_refuses_junk() {
        let rgba = decode_png(&png(1, 1, png::ColorType::Rgba, &[1, 2, 3, 4])).unwrap();
        assert_eq!((rgba.w, rgba.h, rgba.px), (1, 1, vec![1, 2, 3, 4]));
        assert_eq!(
            decode_png(&png(1, 1, png::ColorType::Rgb, &[1, 2, 3]))
                .unwrap()
                .px,
            vec![1, 2, 3, 255]
        );
        assert_eq!(
            decode_png(&png(1, 1, png::ColorType::Grayscale, &[9]))
                .unwrap()
                .px,
            vec![9, 9, 9, 255]
        );
        assert_eq!(decode_png(&[]), None);
        assert_eq!(decode_png(b"not a png"), None);
    }

    #[test]
    fn fit_keeps_the_aspect_and_never_enlarges() {
        assert_eq!(fit(1280, 800, 640, 400), (640, 400));
        assert_eq!(fit(806, 443, 640, 400), (640, 352));
        assert_eq!(fit(100, 50, 640, 400), (100, 50));
        assert_eq!(fit(1, 10_000, 640, 400), (1, 400));
    }

    #[test]
    fn premultiply_and_resize_keep_see_through_edges_clean() {
        let img = Rgba {
            w: 2,
            h: 1,
            px: vec![255, 255, 255, 255, 0, 0, 0, 0],
        };
        assert_eq!(
            premultiply(&Rgba {
                w: 1,
                h: 1,
                px: vec![200, 100, 50, 128]
            })
            .px,
            vec![100, 50, 25, 128]
        );
        let half = resize(&img, 1, 1);
        assert_eq!(half.px[3], 128);
        assert!(
            half.px[..3].iter().all(|&c| c == 255),
            "no dark fringe: {:?}",
            half.px
        );
        assert_eq!(resize(&img, 2, 1), img);
    }

    #[test]
    fn floating_is_the_picture_alone_scaled_for_dpi() {
        let pic = Rgba {
            w: 1280,
            h: 800,
            px: vec![0; 1280 * 800 * 4],
        };
        let s = settings(SplashStyle::Floating);
        let one = render(&pic, &s, (1100, 688), 1.0);
        assert_eq!((one.w, one.h), (640, 400));
        let big = render(&pic, &s, (1100, 688), 1.5);
        assert_eq!((big.w, big.h), (960, 600));
    }

    #[test]
    fn window_is_the_main_window_size_with_the_picture_centred_on_the_background() {
        let pic = Rgba {
            w: 2,
            h: 2,
            px: vec![255; 16],
        };
        let s = settings(SplashStyle::Window);
        let img = render(&pic, &s, (10, 10), 1.0);
        assert_eq!((img.w, img.h), (10, 10));
        assert_eq!(
            &img.px[..4],
            &[0x10, 0x20, 0x30, 255],
            "corner is the background"
        );
        let mid = ((5 * 10 + 5) * 4) as usize;
        assert_eq!(
            &img.px[mid..mid + 4],
            &[255, 255, 255, 255],
            "middle is the picture"
        );
        assert!(
            img.px.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
            "opaque"
        );
        let wide = render(&pic, &s, (1280, 760), 2.0);
        assert_eq!(
            (wide.w, wide.h),
            (1280, 760),
            "the canvas is in physical pixels"
        );
    }

    #[test]
    fn window_corners_follow_the_radius() {
        let pic = Rgba {
            w: 2,
            h: 2,
            px: vec![255; 16],
        };
        let mut s = settings(SplashStyle::Window);
        s.radius = 4;
        let img = render(&pic, &s, (20, 20), 1.0);
        let a = |x: u32, y: u32| img.px[((y * 20 + x) * 4 + 3) as usize];
        assert_eq!(
            [a(0, 0), a(19, 0), a(0, 19), a(19, 19)],
            [0; 4],
            "corners see-through"
        );
        assert_eq!(
            [a(10, 0), a(0, 10), a(10, 10)],
            [255; 3],
            "edges and middle opaque"
        );
        assert!(
            a(1, 1) > 0 && a(1, 1) < 255,
            "anti-aliased curve: {}",
            a(1, 1)
        );
        let big = render(&pic, &s, (40, 40), 2.0);
        assert_eq!(
            big.px[((40 + 1) * 4 + 3) as usize],
            0,
            "radius scales with DPI"
        );
        s.radius = 0;
        let square = render(&pic, &s, (20, 20), 1.0);
        assert_eq!(square.px[3], 255);
    }

    #[test]
    fn centred_in_the_work_area_and_kept_inside() {
        assert_eq!(centre((0, 0, 1920, 1040), 640, 400), (640, 320));
        assert_eq!(centre((1920, 0, 3840, 1080), 100, 100), (2830, 490));
        assert_eq!(centre((0, 0, 800, 600), 1000, 700), (0, 0));
    }

    #[test]
    fn saved_rect_reads_the_window_state_file() {
        let json = r#"{"main":{"width":1100,"height":688,"x":2000,"y":100,"prev_x":0,"prev_y":0,"maximized":false,"visible":true,"decorated":false,"fullscreen":false}}"#;
        assert_eq!(saved_rect(json), Some((2000, 100, 1100, 688)));
        assert_eq!(
            saved_rect(r#"{"main":{"width":0,"height":0,"x":0,"y":0}}"#),
            None
        );
        assert_eq!(saved_rect("{}"), None);
        assert_eq!(saved_rect("not json"), None);
    }

    #[test]
    fn no_picture_means_no_splash() {
        start(
            &[],
            Some(&settings(SplashStyle::Floating)),
            (1100, 688),
            None,
        );
        assert!(!active());
        let mut none = settings(SplashStyle::Floating);
        none.image = None;
        start(
            &png(1, 1, png::ColorType::Rgba, &[1, 2, 3, 4]),
            Some(&none),
            (1100, 688),
            None,
        );
        assert!(!active());
        start(
            &png(1, 1, png::ColorType::Rgba, &[1, 2, 3, 4]),
            None,
            (1100, 688),
            None,
        );
        assert!(!active());
        close(); // no-op
    }
}
