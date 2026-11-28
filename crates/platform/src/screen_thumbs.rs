//! Bounded off-thread thumbnail capture for the screenshare source picker.
use client_core::screen::SourceId;

/// Maximum number of source thumbnails requested or held for one picker session.
pub const MAX_THUMBNAILS: usize = 24;
/// Maximum thumbnail width in pixels (`16:9` at 180p).
pub const MAX_THUMB_WIDTH: u32 = 320;
/// Maximum thumbnail height in pixels (`16:9` at 180p).
pub const MAX_THUMB_HEIGHT: u32 = 180;

/// Uncompressed RGBA thumbnail ready to upload into an egui texture on the UI thread.
pub struct ScreenThumbnail {
	pub width: u32,
	pub height: u32,
	pub rgba: Vec<u8>,
}

/// Fits a source rectangle inside [`MAX_THUMB_WIDTH`] × [`MAX_THUMB_HEIGHT`] while preserving
/// its aspect ratio. Returns `None` when either input edge is zero.
pub fn fit_dimensions(src_w: u32, src_h: u32) -> Option<(u32, u32)> {
	if src_w == 0 || src_h == 0 {
		return None;
	}
	let scale_w = f64::from(MAX_THUMB_WIDTH) / f64::from(src_w);
	let scale_h = f64::from(MAX_THUMB_HEIGHT) / f64::from(src_h);
	let scale = scale_w.min(scale_h).min(1.0);
	let dst_w = ((f64::from(src_w) * scale).round() as u32).clamp(1, MAX_THUMB_WIDTH);
	let dst_h = ((f64::from(src_h) * scale).round() as u32).clamp(1, MAX_THUMB_HEIGHT);
	Some((dst_w, dst_h))
}

/// Converts top-down 32-bit BGRA GDI DIB bytes to opaque RGBA in place.
/// Returns `false` if the pixel buffer is malformed or completely black/empty.
#[cfg(any(target_os = "windows", test))]
fn bgra_to_rgba(buf: &mut [u8]) -> bool {
	if buf.is_empty() || !buf.len().is_multiple_of(4) {
		return false;
	}
	let mut any_non_zero = false;
	for px in buf.as_chunks_mut::<4>().0 {
		let b = px[0];
		let g = px[1];
		let r = px[2];
		any_non_zero |= (b | g | r) != 0;
		px[0] = r;
		px[1] = g;
		px[2] = b;
		px[3] = 255;
	}
	any_non_zero
}

/// Captures one bounded preview thumbnail for `source`. Safe to call from a worker thread.
pub fn capture_thumbnail(source: SourceId) -> Option<ScreenThumbnail> {
	#[cfg(target_os = "windows")]
	{
		capture_windows(source)
	}
	#[cfg(not(target_os = "windows"))]
	{
		let _ = source;
		None
	}
}

#[cfg(target_os = "windows")]
fn capture_windows(source: SourceId) -> Option<ScreenThumbnail> {
	match source {
		SourceId::Display(raw) if raw != 0 => capture_monitor(raw),
		SourceId::Window(raw) if raw != 0 => capture_window(raw),
		_ => None,
	}
}

#[cfg(target_os = "windows")]
mod win {
	use super::{ScreenThumbnail, bgra_to_rgba, fit_dimensions};
	use core::ffi::c_void;
	use std::mem::size_of;
	use windows::Win32::{
		Foundation::{HWND, RECT},
		Graphics::{
			Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
			Gdi::{
				BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
				DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
				HALFTONE, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY,
				SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
			},
		},
		Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
		UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow},
	};

	const MAX_MONITOR_EDGE: i32 = 16384;
	const MAX_WINDOW_EDGE: i32 = 4096;
	const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

	struct ScreenDc(HDC);

	impl ScreenDc {
		#[allow(unsafe_code)]
		fn acquire() -> Option<Self> {
			// SAFETY: Passing `None` acquires the shared screen device context; dropped via `ReleaseDC`.
			let dc = unsafe { GetDC(None) };
			(!dc.0.is_null()).then_some(Self(dc))
		}
	}

	impl Drop for ScreenDc {
		#[allow(unsafe_code)]
		fn drop(&mut self) {
			// SAFETY: `self.0` was returned by `GetDC(None)` and is non-null.
			unsafe {
				let _ = ReleaseDC(None, self.0);
			}
		}
	}

	struct OffscreenSurface {
		dc: HDC,
		bmp: HBITMAP,
	}

	impl OffscreenSurface {
		#[allow(unsafe_code)]
		fn new(reference: HDC, width: i32, height: i32) -> Option<Self> {
			// SAFETY: Creates a memory DC and compatible bitmap against `reference`; `Drop` releases both.
			unsafe {
				let dc = CreateCompatibleDC(Some(reference));
				if dc.0.is_null() {
					return None;
				}
				let bmp = CreateCompatibleBitmap(reference, width, height);
				if bmp.0.is_null() {
					let _ = DeleteDC(dc);
					return None;
				}
				Some(Self { dc, bmp })
			}
		}

		#[allow(unsafe_code)]
		fn select(&self) -> Option<SelectedBitmap> {
			// SAFETY: `self.dc` and `self.bmp` are live GDI handles owned by `self`.
			unsafe {
				let prev = SelectObject(self.dc, HGDIOBJ(self.bmp.0));
				(!prev.0.is_null()).then_some(SelectedBitmap { dc: self.dc, prev })
			}
		}
	}

	impl Drop for OffscreenSurface {
		#[allow(unsafe_code)]
		fn drop(&mut self) {
			// SAFETY: Any `SelectedBitmap` restoring the stock object drops before `&self`.
			unsafe {
				let _ = DeleteObject(HGDIOBJ(self.bmp.0));
				let _ = DeleteDC(self.dc);
			}
		}
	}

	struct SelectedBitmap {
		dc: HDC,
		prev: HGDIOBJ,
	}

	impl Drop for SelectedBitmap {
		#[allow(unsafe_code)]
		fn drop(&mut self) {
			// SAFETY: Restores the stock bitmap into `self.dc` before `OffscreenSurface::drop`.
			unsafe {
				let _ = SelectObject(self.dc, self.prev);
			}
		}
	}

	#[allow(unsafe_code)]
	fn read_rgba_dib(dc: HDC, bmp: HBITMAP, width: u32, height: u32) -> Option<Vec<u8>> {
		let len = usize::try_from(width)
			.ok()?
			.checked_mul(usize::try_from(height).ok()?)?
			.checked_mul(4)?;
		let mut buf = vec![0u8; len];
		let mut info = BITMAPINFO {
			bmiHeader: BITMAPINFOHEADER {
				biSize: size_of::<BITMAPINFOHEADER>() as u32,
				biWidth: i32::try_from(width).ok()?,
				biHeight: -i32::try_from(height).ok()?,
				biPlanes: 1,
				biBitCount: 32,
				biCompression: BI_RGB.0,
				..Default::default()
			},
			bmiColors: [Default::default(); 1],
		};
		// SAFETY: `buf` is `len` bytes matching `width * height * 4` 32-bit BGRA pixels.
		let scanlines = unsafe {
			GetDIBits(
				dc,
				bmp,
				0,
				height,
				Some(buf.as_mut_ptr().cast::<c_void>()),
				&mut info,
				DIB_RGB_COLORS,
			)
		};
		(scanlines > 0).then_some(buf)
	}

	#[allow(unsafe_code)]
	pub(super) fn capture_monitor(raw: u64) -> Option<ScreenThumbnail> {
		let handle_bits = usize::try_from(raw).ok()?;
		let hmonitor = HMONITOR(handle_bits as *mut c_void);
		let mut info = MONITORINFO {
			cbSize: size_of::<MONITORINFO>() as u32,
			..Default::default()
		};
		// SAFETY: `info.cbSize` is initialized and `hmonitor` came from `Monitor::enumerate`.
		if !unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool() {
			return None;
		}
		let rc = info.rcMonitor;
		let src_w = rc.right.saturating_sub(rc.left);
		let src_h = rc.bottom.saturating_sub(rc.top);
		if src_w <= 0 || src_h <= 0 || src_w > MAX_MONITOR_EDGE || src_h > MAX_MONITOR_EDGE {
			return None;
		}
		let (dst_w, dst_h) = fit_dimensions(src_w as u32, src_h as u32)?;
		let screen = ScreenDc::acquire()?;
		let dst = OffscreenSurface::new(screen.0, dst_w as i32, dst_h as i32)?;
		{
			let _sel = dst.select()?;
			// SAFETY: Validated non-empty source and destination rectangles and live DCs.
			unsafe {
				let _ = SetStretchBltMode(dst.dc, HALFTONE);
				let _ = SetBrushOrgEx(dst.dc, 0, 0, None);
				if !StretchBlt(
					dst.dc,
					0,
					0,
					dst_w as i32,
					dst_h as i32,
					Some(screen.0),
					rc.left,
					rc.top,
					src_w,
					src_h,
					SRCCOPY,
				)
				.as_bool()
				{
					return None;
				}
			}
		}
		let mut rgba = read_rgba_dib(dst.dc, dst.bmp, dst_w, dst_h)?;
		let _ = bgra_to_rgba(&mut rgba);
		Some(ScreenThumbnail {
			width: dst_w,
			height: dst_h,
			rgba,
		})
	}

	#[allow(unsafe_code)]
	pub(super) fn capture_window(raw: u64) -> Option<ScreenThumbnail> {
		let handle_bits = usize::try_from(raw).ok()?;
		let hwnd = HWND(handle_bits as *mut c_void);
		// SAFETY: Checks whether `hwnd` still refers to a non-minimized window before GDI access.
		unsafe {
			if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
				return None;
			}
		}
		let mut win_rect = RECT::default();
		// SAFETY: Validated `hwnd` above; `win_rect` is stack-allocated.
		unsafe { GetWindowRect(hwnd, &mut win_rect) }.ok()?;
		let win_w = win_rect.right.saturating_sub(win_rect.left);
		let win_h = win_rect.bottom.saturating_sub(win_rect.top);
		if win_w <= 0 || win_h <= 0 || win_w > MAX_WINDOW_EDGE || win_h > MAX_WINDOW_EDGE {
			return None;
		}
		let mut ext_rect = RECT::default();
		// SAFETY: Queries optional DWM frame bounds to exclude invisible shadow borders.
		let ext_ok = unsafe {
			DwmGetWindowAttribute(
				hwnd,
				DWMWA_EXTENDED_FRAME_BOUNDS,
				(&mut ext_rect as *mut RECT).cast::<c_void>(),
				size_of::<RECT>() as u32,
			)
		}
		.is_ok();
		let (crop_x, crop_y, crop_w, crop_h) = if ext_ok
			&& ext_rect.left >= win_rect.left
			&& ext_rect.top >= win_rect.top
			&& ext_rect.right <= win_rect.right
			&& ext_rect.bottom <= win_rect.bottom
			&& ext_rect.right > ext_rect.left
			&& ext_rect.bottom > ext_rect.top
		{
			(
				ext_rect.left - win_rect.left,
				ext_rect.top - win_rect.top,
				ext_rect.right - ext_rect.left,
				ext_rect.bottom - ext_rect.top,
			)
		} else {
			(0, 0, win_w, win_h)
		};
		let (dst_w, dst_h) = fit_dimensions(crop_w as u32, crop_h as u32)?;
		let screen = ScreenDc::acquire()?;
		let src = OffscreenSurface::new(screen.0, win_w, win_h)?;
		let dst = OffscreenSurface::new(screen.0, dst_w as i32, dst_h as i32)?;
		{
			let _src_sel = src.select()?;
			// SAFETY: `src.dc` has `src.bmp` selected; `PrintWindow` writes the window image into it.
			let printed = unsafe {
				PrintWindow(hwnd, src.dc, PW_RENDERFULLCONTENT).as_bool()
					|| PrintWindow(hwnd, src.dc, PRINT_WINDOW_FLAGS(0)).as_bool()
			};
			if !printed {
				return None;
			}
			let _dst_sel = dst.select()?;
			// SAFETY: Both `src.dc` and `dst.dc` have appropriately sized bitmaps selected.
			unsafe {
				let _ = SetStretchBltMode(dst.dc, HALFTONE);
				let _ = SetBrushOrgEx(dst.dc, 0, 0, None);
				if !StretchBlt(
					dst.dc,
					0,
					0,
					dst_w as i32,
					dst_h as i32,
					Some(src.dc),
					crop_x,
					crop_y,
					crop_w,
					crop_h,
					SRCCOPY,
				)
				.as_bool()
				{
					return None;
				}
			}
		}
		let mut rgba = read_rgba_dib(dst.dc, dst.bmp, dst_w, dst_h)?;
		if !bgra_to_rgba(&mut rgba) {
			return None;
		}
		Some(ScreenThumbnail {
			width: dst_w,
			height: dst_h,
			rgba,
		})
	}
}

#[cfg(target_os = "windows")]
use win::{capture_monitor, capture_window};

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn fit_dimensions_preserves_aspect_and_bounds() {
		assert_eq!(fit_dimensions(0, 1080), None);
		assert_eq!(fit_dimensions(1920, 0), None);
		assert_eq!(fit_dimensions(1920, 1080), Some((320, 180)));
		assert_eq!(fit_dimensions(2560, 1440), Some((320, 180)));
		assert_eq!(fit_dimensions(3440, 1440), Some((320, 134)));
		assert_eq!(fit_dimensions(1080, 1920), Some((101, 180)));
		assert_eq!(fit_dimensions(200, 100), Some((200, 100)));
	}

	#[test]
	fn bgra_to_rgba_swaps_channels_and_detects_blank() {
		let mut blank = vec![0u8; 8];
		assert!(!bgra_to_rgba(&mut blank));
		let mut invalid = vec![1, 2, 3];
		assert!(!bgra_to_rgba(&mut invalid));

		let mut pixels = vec![10, 20, 30, 0, 0, 0, 0, 0];
		assert!(bgra_to_rgba(&mut pixels));
		assert_eq!(pixels, vec![30, 20, 10, 255, 0, 0, 0, 255]);
	}
}
