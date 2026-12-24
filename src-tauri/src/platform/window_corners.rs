//! Pictures at the corners of the window that reach out over the desktop: what
//! a theme lays on it. Each is a window of its own that belongs to the app's:
//! always right above it, clicked through. One that moves was drawn beforehand
//! at every moment, so that showing the next is a copy. Windows only.

use std::cell::RefCell;
use tauri::{ipc, Window};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetClientRect, IsIconic, IsWindowVisible, IsZoomed, SetTimer,
    SetWindowPos, ShowWindow, UpdateLayeredWindow, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

const HEADER: usize = 6 * 4;
const MAX_SIDE: usize = 1024;
const MAX_FRAMES: usize = 64;

#[derive(Debug, PartialEq)]
struct Picture {
    width: usize,
    height: usize,
    /// The point of it that lies on the window's corner.
    x: i32,
    y: i32,
    /// How long one of its moments shows, in milliseconds.
    ms: u32,
    /// Its moments, one after another: blue, green, red, alpha; the colours
    /// already multiplied by alpha.
    pixels: Vec<u8>,
}

impl Picture {
    fn frame_bytes(&self) -> usize {
        self.width * self.height * 4
    }
}

struct Placed {
    hwnd: HWND,
    picture: Picture,
    frame: usize,
}

thread_local! {
    /// Top left, top right, bottom left, bottom right. Only the main thread
    /// has windows.
    static CORNERS: RefCell<[Option<Placed>; 4]> = const { RefCell::new([None, None, None, None]) };
}

/// Which corner, and its picture: six little-endian numbers (corner, width,
/// height, x, y, milliseconds), then its moments as red, green, blue, alpha.
/// Without a picture the corner is cleared.
fn parse(body: &[u8]) -> Option<(usize, Option<Picture>)> {
    let number = |i: usize| {
        let b = body.get(i * 4..i * 4 + 4)?;
        Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
    };
    let corner = number(0).filter(|c| *c < 4)?;
    if body.len() == 4 {
        return Some((corner, None));
    }
    let (width, height, x, y) = (number(1)?, number(2)?, number(3)?, number(4)?);
    let ms = number(5)?;
    let fits = (1..=MAX_SIDE).contains(&width)
        && (1..=MAX_SIDE).contains(&height)
        && x <= width
        && y <= height
        && (40..=60_000).contains(&ms);
    if !fits {
        return None;
    }
    let pixels = body.get(HEADER..)?;
    let frame = width * height * 4;
    if pixels.len() % frame != 0 || !(1..=MAX_FRAMES).contains(&(pixels.len() / frame)) {
        return None;
    }
    let shade = |c: u8, a: u8| (c as u16 * a as u16 / 255) as u8;
    let pixels = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            [
                shade(p[2], p[3]),
                shade(p[1], p[3]),
                shade(p[0], p[3]),
                p[3],
            ]
        })
        .collect();
    let picture = Picture {
        width,
        height,
        x: x as i32,
        y: y as i32,
        ms: ms as u32,
        pixels,
    };
    Some((corner, Some(picture)))
}

/// Puts one moment of the picture on the layered window `hwnd`.
fn paint(hwnd: HWND, picture: &Picture, frame: usize) {
    let (width, height) = (picture.width, picture.height);
    let start = frame * picture.frame_bytes();
    let Some(pixels) = picture.pixels.get(start..start + picture.frame_bytes()) else {
        return;
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // From the top down.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let size = SIZE {
        cx: width as i32,
        cy: height as i32,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: the bitmap holds width * height * 4 bytes, the length of
    // `pixels`; it and its device context are given back before returning.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if !bitmap.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
            let before = SelectObject(dc, bitmap);
            let from = POINT { x: 0, y: 0 };
            UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                std::ptr::null(),
                &size,
                dc,
                &from,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(dc, before);
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
    }
}

/// Shows the next moment of a picture that moves, while it is seen.
unsafe extern "system" fn next_frame(hwnd: HWND, _: u32, _: usize, _: u32) {
    // SAFETY: called by the system with the window its timer belongs to.
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return;
    }
    CORNERS.with(|corners| {
        let Ok(mut corners) = corners.try_borrow_mut() else {
            return;
        };
        if let Some(placed) = corners.iter_mut().flatten().find(|p| p.hwnd == hwnd) {
            let count = placed.picture.pixels.len() / placed.picture.frame_bytes();
            placed.frame = (placed.frame + 1) % count;
            paint(hwnd, &placed.picture, placed.frame);
        }
    });
}

/// The inside of the window on the screen: left, top, width, height. None
/// while it has no corners to decorate: minimized, maximized or full screen.
fn inside(window: &Window, main: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut rect = RECT::default();
    let mut corner = POINT { x: 0, y: 0 };
    // SAFETY: plain calls on the app's own window.
    unsafe {
        if IsIconic(main) != 0 || IsZoomed(main) != 0 || window.is_fullscreen().unwrap_or(true) {
            return None;
        }
        if GetClientRect(main, &mut rect) == 0 || ClientToScreen(main, &mut corner) == 0 {
            return None;
        }
    }
    (rect.right > 0 && rect.bottom > 0).then_some((corner.x, corner.y, rect.right, rect.bottom))
}

/// Brings the pictures to where the window is now.
pub fn follow(window: &Window) {
    let Ok(main) = window.hwnd() else { return };
    CORNERS.with(|corners| {
        // Moving one can report back here before it is done.
        let Ok(corners) = corners.try_borrow_mut() else {
            return;
        };
        if corners.iter().all(Option::is_none) {
            return;
        }
        let at = inside(window, main.0 as HWND);
        for (i, placed) in corners.iter().enumerate() {
            let Some(placed) = placed else { continue };
            // SAFETY: windows made in `set_window_corner`.
            unsafe {
                let Some((left, top, width, height)) = at else {
                    ShowWindow(placed.hwnd, SW_HIDE);
                    continue;
                };
                SetWindowPos(
                    placed.hwnd,
                    std::ptr::null_mut(),
                    left + if i % 2 == 1 { width } else { 0 } - placed.picture.x,
                    top + if i >= 2 { height } else { 0 } - placed.picture.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
                );
                ShowWindow(placed.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    });
}

/// Puts a picture at a corner of the window, or clears it; see [`parse`] for
/// what is sent. Runs on the main thread, as commands that
/// are not async do.
#[tauri::command]
pub fn set_window_corner(window: Window, request: ipc::Request<'_>) -> Result<(), String> {
    let ipc::InvokeBody::Raw(body) = request.body() else {
        return Err("window corner: expected bytes".into());
    };
    let (i, picture) = parse(body).ok_or("window corner: invalid picture")?;
    let main = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
    let hwnd = picture.is_some().then(|| {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a system class and the app's own window as the owner, with
        // which it is hidden, minimized and destroyed.
        unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                main,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        }
    });
    if hwnd.is_some_and(|h| h.is_null()) {
        return Err("window corner: could not make its window".into());
    }
    let new = hwnd.zip(picture).map(|(hwnd, picture)| {
        paint(hwnd, &picture, 0);
        if picture.pixels.len() > picture.frame_bytes() {
            // SAFETY: a window of this thread; its timer ends with it.
            unsafe { SetTimer(hwnd, 1, picture.ms, Some(next_frame)) };
        }
        Placed {
            hwnd,
            picture,
            frame: 0,
        }
    });
    let old = CORNERS.with(|corners| std::mem::replace(&mut corners.borrow_mut()[i], new));
    follow(&window);
    if let Some(old) = old {
        // SAFETY: made above, and no longer used.
        unsafe { DestroyWindow(old.hwnd) };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(numbers: &[u32], pixels: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        v.extend(pixels);
        v
    }

    #[test]
    fn takes_only_a_whole_picture() {
        assert_eq!(parse(&sent(&[1], &[])), Some((1, None)));
        let (corner, picture) = parse(&sent(&[0, 1, 1, 0, 0, 80], &[200, 100, 50, 128])).unwrap();
        assert_eq!(
            (corner, picture.unwrap().pixels),
            (0, vec![25, 50, 100, 128])
        );
        // Two moments of it.
        assert!(parse(&sent(&[0, 1, 1, 0, 0, 80], &[0; 8])).is_some());
        let refused = [
            vec![],
            sent(&[4], &[]),
            sent(&[0, 1, 1], &[]),
            sent(&[0, 2, 1, 0, 0, 80], &[0; 4]),
            sent(&[0, 2, 1, 0, 0, 80], &[]),
            sent(&[0, 2, 1, 3, 0, 80], &[0; 8]),
            sent(&[0, 2, 1, 0, 0, 1], &[0; 8]),
            sent(&[0, 0, 1, 0, 0, 80], &[]),
            sent(&[0, u32::MAX, u32::MAX, 0, 0, 80], &[0; 4]),
            sent(&[0, 1, 1, 0, 2, 80], &[0; 4]),
            sent(&[0, 1, 1, 0, 0, 80], &[0; 4 * (MAX_FRAMES + 1)]),
        ];
        for (i, body) in refused.iter().enumerate() {
            assert_eq!(parse(body), None, "{i}");
        }
    }
}
