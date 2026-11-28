//! DWM draws a system backdrop only inside the window frame. The app paints its own caption,
//! so the frame is extended over the whole client area while blur is on; the transparent
//! composition swapchain then lets the acrylic show through wherever surfaces are translucent.
#![allow(unsafe_code)]

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
	DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
	DwmExtendFrameIntoClientArea,
};
use windows::Win32::Graphics::Gdi::{
	BLACKNESS, CreateRectRgn, DeleteObject, GetDC, HDC, HGDIOBJ, InvalidateRect, PatBlt, ReleaseDC,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
	GWL_STYLE, GetClientRect, GetPropW, GetWindowLongPtrW, HTCAPTION, IsIconic, IsWindowVisible,
	RemovePropW, SC_MOVE, SIZE_MINIMIZED, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE,
	SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetForegroundWindow,
	SetPropW, SetWindowLongPtrW, SetWindowPos, WINDOWPOS, WM_ERASEBKGND, WM_NCACTIVATE,
	WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_SETFOCUS, WM_SIZE, WM_STYLECHANGING, WM_SYSCOMMAND,
	WM_WINDOWPOSCHANGED, WS_SYSMENU,
};
use windows::core::{PCWSTR, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

// A nonzero scalar, not a pointer: WS_SYSMENU plus a presence bit, even in fullscreen.
const REQUESTED_MENU: PCWSTR = w!("Rustcord.CustomCaption.RequestedMenu");
// Modal move loops dispatch other windows' messages on this same thread.
const TEMPORARY_DRAG: PCWSTR = w!("Rustcord.CustomCaption.TemporaryDragDepth");
// Distinct from `custom_caption`'s subclass ID (`0`) so both coexist on the same HWND.
const TRANSPARENT_SURFACE_SUBCLASS_ID: usize = 1;
const TRANSPARENT_SURFACE_PROP: PCWSTR = w!("Rustcord.TransparentSurface");

pub(super) fn visual_styles() -> bool {
	// SAFETY: IsAppThemed takes no arguments and only reads the process's theme state.
	unsafe { windows::Win32::UI::Controls::IsAppThemed() }.as_bool()
}

// winit retains WS_SYSMENU even for undecorated windows and restores it on style changes.
// With a full-client DWM frame this paints native buttons underneath our custom buttons.
unsafe extern "system" fn custom_caption(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
	id: usize,
	_data: usize,
) -> LRESULT {
	// SAFETY: the subclass only receives messages for its live HWND on the window thread.
	unsafe {
		if message == WM_NCDESTROY {
			let _ = RemoveWindowSubclass(hwnd, Some(custom_caption), id);
			let _ = RemovePropW(hwnd, REQUESTED_MENU);
			let _ = RemovePropW(hwnd, TEMPORARY_DRAG);
		}
		if (message == WM_NCLBUTTONDOWN && wparam.0 == HTCAPTION as usize)
			|| (message == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_MOVE as usize)
		{
			let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
			let depth = GetPropW(hwnd, TEMPORARY_DRAG).0 as usize;
			if let Some(next) = depth.checked_add(1)
				&& SetPropW(hwnd, TEMPORARY_DRAG, Some(HANDLE(next as _))).is_ok()
			{
				let added_menu = style & WS_SYSMENU.0 as isize == 0;
				if added_menu {
					SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_SYSMENU.0 as isize);
				}
				let result = DefSubclassProc(hwnd, message, wparam, lparam);
				// Suppression may have been disabled while the modal move loop dispatched events.
				if added_menu && !GetPropW(hwnd, REQUESTED_MENU).0.is_null() {
					let current_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
					SetWindowLongPtrW(hwnd, GWL_STYLE, current_style & !(WS_SYSMENU.0 as isize));
				}
				if !GetPropW(hwnd, TEMPORARY_DRAG).0.is_null() {
					if depth == 0 {
						let _ = RemovePropW(hwnd, TEMPORARY_DRAG);
					} else {
						let _ = SetPropW(hwnd, TEMPORARY_DRAG, Some(HANDLE(depth as _)));
					}
				}
				return result;
			}
		}
		let result = DefSubclassProc(hwnd, message, wparam, lparam);
		if message == WM_STYLECHANGING
			&& wparam.0 as i32 == GWL_STYLE.0
			&& GetPropW(hwnd, TEMPORARY_DRAG).0.is_null()
		{
			// WM_STYLECHANGING supplies a writable STYLESTRUCT for this synchronous call.
			let style = &mut *(lparam.0 as *mut STYLESTRUCT);
			let menu = (style.styleNew & WS_SYSMENU.0) as usize | 1;
			// Store the latest window-mode request before masking it, including fullscreen.
			let _ = SetPropW(hwnd, REQUESTED_MENU, Some(HANDLE(menu as _)));
			style.styleNew &= !WS_SYSMENU.0;
		}
		result
	}
}

fn set_custom_caption(hwnd: HWND, enabled: bool) -> Result<(), String> {
	// SAFETY: called on the window thread with a live HWND. No borrowed callback data is stored.
	unsafe {
		let requested_menu = GetPropW(hwnd, REQUESTED_MENU);
		let installed = !requested_menu.0.is_null();
		if enabled == installed {
			return Ok(());
		}
		let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
		if style == 0 {
			return Err(windows::core::Error::from_win32().to_string());
		}
		let style = if enabled {
			let menu = (style as u32 & WS_SYSMENU.0) as usize | 1;
			SetPropW(hwnd, REQUESTED_MENU, Some(HANDLE(menu as _)))
				.map_err(|error| error.to_string())?;
			if !SetWindowSubclass(hwnd, Some(custom_caption), 0, 0).as_bool() {
				let _ = RemovePropW(hwnd, REQUESTED_MENU);
				return Err("Could not install the custom-caption subclass.".to_owned());
			}
			// Let the callback mask the initial request too, without recording our own mask.
			style
		} else {
			RemoveWindowSubclass(hwnd, Some(custom_caption), 0)
				.ok()
				.map_err(|error| error.to_string())?;
			let _ = RemovePropW(hwnd, REQUESTED_MENU);
			(style & !(WS_SYSMENU.0 as isize)) | (requested_menu.0 as isize & WS_SYSMENU.0 as isize)
		};
		if SetWindowLongPtrW(hwnd, GWL_STYLE, style) == 0 {
			return Err(windows::core::Error::from_win32().to_string());
		}
	}
	Ok(())
}

/// Opts the HWND into DWM per-pixel alpha compositing without applying a fullscreen blur mask.
unsafe fn enable_blur_behind_alpha(hwnd: HWND) -> Result<(), String> {
	// `(-1, -1)` yields a 1px region outside the client area so DWM honors alpha without darkening.
	let region = unsafe { CreateRectRgn(0, 0, -1, -1) };
	if region.0.is_null() {
		return Err("Could not create blur-behind region.".to_owned());
	}
	let bb = DWM_BLURBEHIND {
		dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
		fEnable: true.into(),
		hRgnBlur: region,
		fTransitionOnMaximized: false.into(),
	};
	let result = unsafe { DwmEnableBlurBehindWindow(hwnd, &bb) };
	unsafe {
		let _ = DeleteObject(HGDIOBJ(region.0));
	}
	result.map_err(|error| error.to_string())
}

/// Zeroes all 4 BGRA bytes of the client redirection surface so DirectComposition's
/// `RGBA = 0` corners do not blend over an uninitialized opaque-white Win32 bitmap.
unsafe fn clear_client_black(hwnd: HWND) {
	let mut rect = RECT::default();
	if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
		return;
	}
	let width = rect.right - rect.left;
	let height = rect.bottom - rect.top;
	if width <= 0 || height <= 0 {
		return;
	}
	let hdc = unsafe { GetDC(Some(hwnd)) };
	if !hdc.0.is_null() {
		let _ = unsafe { PatBlt(hdc, 0, 0, width, height, BLACKNESS) };
		let _ = unsafe { ReleaseDC(Some(hwnd), hdc) };
	}
}

unsafe extern "system" fn transparent_surface(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
	id: usize,
	_data: usize,
) -> LRESULT {
	// SAFETY: this subclass only runs on the live window thread for the registered HWND.
	unsafe {
		if message == WM_NCDESTROY {
			let _ = RemoveWindowSubclass(hwnd, Some(transparent_surface), id);
			let _ = RemovePropW(hwnd, TRANSPARENT_SURFACE_PROP);
			return DefSubclassProc(hwnd, message, wparam, lparam);
		}
		if message == WM_ERASEBKGND {
			let hdc = HDC(wparam.0 as _);
			let mut rect = RECT::default();
			if !hdc.0.is_null() && GetClientRect(hwnd, &mut rect).is_ok() {
				let width = rect.right - rect.left;
				let height = rect.bottom - rect.top;
				if width > 0 && height > 0 {
					let _ = PatBlt(hdc, 0, 0, width, height, BLACKNESS);
				}
			}
			return LRESULT(1);
		}
		let result = DefSubclassProc(hwnd, message, wparam, lparam);
		if message == WM_SETFOCUS
			&& GetActiveWindow() == hwnd
			&& IsWindowVisible(hwnd).as_bool()
			&& !IsIconic(hwnd).as_bool()
		{
			let _ = DefSubclassProc(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(0));
		}
		if message == WM_SIZE && wparam.0 as u32 != SIZE_MINIMIZED {
			clear_client_black(hwnd);
		} else if message == WM_WINDOWPOSCHANGED && lparam.0 != 0 {
			let wp = &*(lparam.0 as *const WINDOWPOS);
			if (wp.flags.0 & (SWP_FRAMECHANGED.0 | SWP_SHOWWINDOW.0)) != 0 {
				clear_client_black(hwnd);
			}
		}
		result
	}
}

pub fn enable_transparent_surface(window: &Window) -> Result<(), String> {
	let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
		return Err("Expected a Win32 window.".to_owned());
	};
	let hwnd = HWND(handle.hwnd.get() as _);
	// SAFETY: called on the window thread with a live HWND; prop & subclass are idempotent.
	unsafe {
		if GetPropW(hwnd, TRANSPARENT_SURFACE_PROP).0.is_null() {
			SetPropW(hwnd, TRANSPARENT_SURFACE_PROP, Some(HANDLE(1 as _)))
				.map_err(|error| error.to_string())?;
			if !SetWindowSubclass(
				hwnd,
				Some(transparent_surface),
				TRANSPARENT_SURFACE_SUBCLASS_ID,
				0,
			)
			.as_bool()
			{
				let _ = RemovePropW(hwnd, TRANSPARENT_SURFACE_PROP);
				return Err("Could not install the transparent-surface subclass.".to_owned());
			}
		}
		enable_blur_behind_alpha(hwnd)?;
		clear_client_black(hwnd);
		let _ = InvalidateRect(Some(hwnd), None, true);
	}
	Ok(())
}

pub fn extend_frame(window: &Window, extended: bool) -> Result<(), String> {
	let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
		return Err("Expected a Win32 window.".to_owned());
	};
	// -1 on every side extends the frame over the full client area ("sheet of glass").
	let inset = if extended { -1 } else { 0 };
	let margins = MARGINS {
		cxLeftWidth: inset,
		cxRightWidth: inset,
		cyTopHeight: inset,
		cyBottomHeight: inset,
	};
	// SAFETY: winit keeps this HWND alive for the borrowed window, and `margins` outlives the call.
	let hwnd = HWND(handle.hwnd.get() as _);
	set_custom_caption(hwnd, extended && !window.is_decorated())?;
	// Re-run winit's undecorated WM_NCCALCSIZE handling after DWM changes the frame.
	unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }.map_err(|error| error.to_string())?;
	unsafe {
		SetWindowPos(
			hwnd,
			None,
			0,
			0,
			0,
			0,
			SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
		)
	}
	.map_err(|error| error.to_string())?;
	// SAFETY: hwnd is live on the window thread; preserve rounded-corner alpha when blur turns off.
	unsafe {
		if !GetPropW(hwnd, TRANSPARENT_SURFACE_PROP).0.is_null() {
			if !extended {
				let _ = enable_blur_behind_alpha(hwnd);
			}
			clear_client_black(hwnd);
		}
	}
	Ok(())
}

unsafe fn reconcile_active_focus(
	hwnd: HWND,
	active: HWND,
	focus: HWND,
	visible: bool,
	iconic: bool,
) -> bool {
	if !visible || iconic || active != hwnd {
		return false;
	}
	if focus.0.is_null() {
		// SAFETY: `hwnd` is the calling thread's active visible top-level window.
		let _ = unsafe { SetFocus(Some(hwnd)) };
	} else if focus != hwnd {
		// A child surface (such as the temporary login/verification webview) owns focus.
		return false;
	}
	// egui-winit's SetTheme sends WM_NCACTIVATE(0) whenever !window.has_focus(), clearing
	// winit's `is_active` even when Win32 still considers `hwnd` active.
	// SAFETY: synchronous dispatch on the window thread for `hwnd`.
	let _ = unsafe { SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0))) };
	true
}

pub fn sync_active_focus(window: &Window) -> bool {
	if window.has_focus() {
		return false;
	}
	let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
		return false;
	};
	let hwnd = HWND(handle.hwnd.get() as _);
	// SAFETY: queried and dispatched on the window thread for a live HWND.
	let synced = unsafe {
		reconcile_active_focus(
			hwnd,
			GetActiveWindow(),
			GetFocus(),
			IsWindowVisible(hwnd).as_bool(),
			IsIconic(hwnd).as_bool(),
		)
	};
	synced && window.has_focus()
}

pub fn activate_shown_window(window: &Window) {
	let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
		return;
	};
	let hwnd = HWND(handle.hwnd.get() as _);
	// SAFETY: polite OS foreground request on first show after cloaked maximize; no SendInput.
	unsafe {
		if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
			let _ = SetForegroundWindow(hwnd);
			if GetActiveWindow() == hwnd && GetFocus().0.is_null() {
				let _ = SetFocus(Some(hwnd));
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::cell::Cell;
	use windows::Win32::UI::WindowsAndMessaging::{
		CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WM_KILLFOCUS, WS_CHILD, WS_MAXIMIZE,
		WS_OVERLAPPEDWINDOW,
	};
	use windows::core::w;

	#[test]
	fn custom_caption_survives_style_rewrites_and_restores_native_controls() {
		// SAFETY: this hidden test window is created, used and destroyed on this thread.
		unsafe {
			let hwnd = CreateWindowExW(
				WINDOW_EX_STYLE::default(),
				w!("STATIC"),
				w!("caption test"),
				WS_OVERLAPPEDWINDOW,
				0,
				0,
				100,
				100,
				None,
				None,
				None,
				None,
			)
			.unwrap();
			let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
			set_custom_caption(hwnd, true).unwrap();
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style & !(WS_SYSMENU.0 as isize)
			);
			// winit rewrites all style bits during maximize, restore and transparency changes.
			SetWindowLongPtrW(hwnd, GWL_STYLE, style);
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style & !(WS_SYSMENU.0 as isize)
			);
			set_custom_caption(hwnd, false).unwrap();
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), style);
			set_custom_caption(hwnd, true).unwrap();
			// Borderless fullscreen removes the menu while suppression is active.
			let fullscreen_style = style & !(WS_OVERLAPPEDWINDOW.0 as isize);
			SetWindowLongPtrW(hwnd, GWL_STYLE, fullscreen_style);
			set_custom_caption(hwnd, false).unwrap();
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), fullscreen_style);
			// Disabling twice, or enabling in fullscreen, must not invent a menu.
			set_custom_caption(hwnd, false).unwrap();
			set_custom_caption(hwnd, true).unwrap();
			set_custom_caption(hwnd, false).unwrap();
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), fullscreen_style);
			// Returning to windowed mode must restore the latest request, not the
			// absent menu captured when the subclass was installed in fullscreen.
			set_custom_caption(hwnd, true).unwrap();
			SetWindowLongPtrW(hwnd, GWL_STYLE, style);
			set_custom_caption(hwnd, true).unwrap();
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style & !(WS_SYSMENU.0 as isize)
			);
			set_custom_caption(hwnd, false).unwrap();
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), style);
			set_custom_caption(hwnd, true).unwrap();
			DestroyWindow(hwnd).unwrap();
		}
	}

	thread_local! {
		static PROBE_SEEN_SYSMENU: Cell<u32> = const { Cell::new(0) };
		static PROBE_OTHER_WINDOW: Cell<usize> = const { Cell::new(0) };
		static PROBE_DISABLE: Cell<bool> = const { Cell::new(false) };
		static PROBE_DISABLED: Cell<bool> = const { Cell::new(false) };
		static PROBE_NESTED: Cell<bool> = const { Cell::new(false) };
		static PROBE_DEPTH: Cell<usize> = const { Cell::new(0) };
	}

	unsafe extern "system" fn probe_subclass(
		hwnd: HWND,
		message: u32,
		wparam: WPARAM,
		lparam: LPARAM,
		_id: usize,
		_data: usize,
	) -> LRESULT {
		unsafe {
			if (message == WM_NCLBUTTONDOWN && wparam.0 == HTCAPTION as usize)
				|| (message == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_MOVE as usize)
			{
				let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
				if style & WS_SYSMENU.0 as isize != 0 {
					PROBE_SEEN_SYSMENU.set(PROBE_SEEN_SYSMENU.get() + 1);
				}
				if PROBE_OTHER_WINDOW.get() != 0 {
					let other = HWND(PROBE_OTHER_WINDOW.get() as _);
					let style = GetWindowLongPtrW(other, GWL_STYLE);
					SetWindowLongPtrW(other, GWL_STYLE, style | WS_SYSMENU.0 as isize);
				}
				if PROBE_NESTED.replace(false) {
					use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
					let _ = SendMessageW(
						hwnd,
						WM_SYSCOMMAND,
						Some(WPARAM(SC_MOVE as usize)),
						Some(LPARAM(0)),
					);
					PROBE_DEPTH.set(GetPropW(hwnd, TEMPORARY_DRAG).0 as usize);
				}
				if PROBE_DISABLE.replace(false) {
					PROBE_DISABLED.set(set_custom_caption(hwnd, false).is_ok());
					return LRESULT(0);
				}
				if message == WM_SYSCOMMAND {
					let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_MAXIMIZE.0 as isize);
					return LRESULT(0);
				}
			}
			DefSubclassProc(hwnd, message, wparam, lparam)
		}
	}

	#[test]
	fn custom_caption_allows_drag_without_leaking_menu() {
		// SAFETY: this hidden test window is created, used and destroyed on this thread.
		unsafe {
			let hwnd = CreateWindowExW(
				WINDOW_EX_STYLE::default(),
				w!("STATIC"),
				w!("drag test"),
				WS_OVERLAPPEDWINDOW,
				0,
				0,
				100,
				100,
				None,
				None,
				None,
				None,
			)
			.unwrap();
			let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
			assert!(SetWindowSubclass(hwnd, Some(probe_subclass), 1, 0).as_bool());
			set_custom_caption(hwnd, true).unwrap();
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style & !(WS_SYSMENU.0 as isize)
			);
			let initial_menu = GetPropW(hwnd, REQUESTED_MENU);
			PROBE_SEEN_SYSMENU.set(0);

			use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
			let _ = SendMessageW(
				hwnd,
				WM_NCLBUTTONDOWN,
				Some(WPARAM(HTCAPTION as usize)),
				Some(LPARAM(0)),
			);
			assert_eq!(PROBE_SEEN_SYSMENU.get(), 1);
			assert_eq!(GetPropW(hwnd, REQUESTED_MENU), initial_menu);
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style & !(WS_SYSMENU.0 as isize)
			);

			let _ = SendMessageW(
				hwnd,
				WM_SYSCOMMAND,
				Some(WPARAM(SC_MOVE as usize)),
				Some(LPARAM(0)),
			);
			assert_eq!(PROBE_SEEN_SYSMENU.get(), 2);
			assert_eq!(GetPropW(hwnd, REQUESTED_MENU), initial_menu);
			let expected_moved_style = (style | WS_MAXIMIZE.0 as isize) & !(WS_SYSMENU.0 as isize);
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), expected_moved_style);

			set_custom_caption(hwnd, false).unwrap();
			assert_eq!(
				GetWindowLongPtrW(hwnd, GWL_STYLE),
				style | WS_MAXIMIZE.0 as isize
			);

			let _ = RemoveWindowSubclass(hwnd, Some(probe_subclass), 1);
			DestroyWindow(hwnd).unwrap();
		}
	}

	#[test]
	fn drag_guard_is_window_local_and_survives_nested_dispatch() {
		// SAFETY: both hidden windows and the probe are owned by this test thread.
		unsafe {
			let window = || {
				CreateWindowExW(
					WINDOW_EX_STYLE::default(),
					w!("STATIC"),
					w!("reentrant drag test"),
					WS_OVERLAPPEDWINDOW,
					0,
					0,
					100,
					100,
					None,
					None,
					None,
					None,
				)
				.unwrap()
			};
			let hwnd = window();
			let other = window();
			assert!(SetWindowSubclass(hwnd, Some(probe_subclass), 1, 0).as_bool());
			set_custom_caption(hwnd, true).unwrap();
			set_custom_caption(other, true).unwrap();
			PROBE_OTHER_WINDOW.set(other.0 as usize);
			PROBE_NESTED.set(true);
			use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
			let _ = SendMessageW(
				hwnd,
				WM_SYSCOMMAND,
				Some(WPARAM(SC_MOVE as usize)),
				Some(LPARAM(0)),
			);
			assert_eq!(PROBE_DEPTH.get(), 1);
			assert!(GetPropW(hwnd, TEMPORARY_DRAG).0.is_null());
			assert_eq!(
				GetWindowLongPtrW(other, GWL_STYLE) & WS_SYSMENU.0 as isize,
				0
			);
			assert_eq!(
				GetPropW(other, REQUESTED_MENU).0 as usize,
				WS_SYSMENU.0 as usize | 1
			);
			PROBE_OTHER_WINDOW.set(0);
			DestroyWindow(other).unwrap();
			DestroyWindow(hwnd).unwrap();
		}
	}

	#[test]
	fn disabling_suppression_during_drag_preserves_restored_native_controls() {
		// SAFETY: this hidden window and its probe are owned by this test thread.
		unsafe {
			let hwnd = CreateWindowExW(
				WINDOW_EX_STYLE::default(),
				w!("STATIC"),
				w!("disable during drag test"),
				WS_OVERLAPPEDWINDOW,
				0,
				0,
				100,
				100,
				None,
				None,
				None,
				None,
			)
			.unwrap();
			let original = GetWindowLongPtrW(hwnd, GWL_STYLE);
			assert!(SetWindowSubclass(hwnd, Some(probe_subclass), 1, 0).as_bool());
			set_custom_caption(hwnd, true).unwrap();
			PROBE_DISABLE.set(true);
			use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
			let _ = SendMessageW(
				hwnd,
				WM_SYSCOMMAND,
				Some(WPARAM(SC_MOVE as usize)),
				Some(LPARAM(0)),
			);
			assert!(PROBE_DISABLED.get());
			assert!(GetPropW(hwnd, REQUESTED_MENU).0.is_null());
			assert!(GetPropW(hwnd, TEMPORARY_DRAG).0.is_null());
			assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE), original);
			DestroyWindow(hwnd).unwrap();
		}
	}

	thread_local! {
		static PROBE_ACTIVE_FOCUS: Cell<(bool, bool)> = const { Cell::new((false, false)) };
	}

	unsafe extern "system" fn focus_probe_subclass(
		hwnd: HWND,
		message: u32,
		wparam: WPARAM,
		lparam: LPARAM,
		_id: usize,
		_data: usize,
	) -> LRESULT {
		unsafe {
			let (active, focused) = PROBE_ACTIVE_FOCUS.get();
			match message {
				WM_NCACTIVATE => {
					PROBE_ACTIVE_FOCUS.set((wparam.0 != 0, focused));
					return LRESULT(1);
				}
				WM_SETFOCUS => {
					PROBE_ACTIVE_FOCUS.set((active, true));
					return LRESULT(0);
				}
				WM_KILLFOCUS => {
					PROBE_ACTIVE_FOCUS.set((active, false));
					return LRESULT(0);
				}
				_ => {}
			}
			DefSubclassProc(hwnd, message, wparam, lparam)
		}
	}

	#[test]
	fn active_focus_reconciliation_recovers_ncactivate_desync_without_stealing_focus() {
		// SAFETY: hidden windows and subclass are created, exercised, and destroyed on this thread.
		unsafe {
			let make = |title, style, parent| {
				CreateWindowExW(
					WINDOW_EX_STYLE::default(),
					w!("STATIC"),
					title,
					style,
					0,
					0,
					100,
					100,
					parent,
					None,
					None,
					None,
				)
				.unwrap()
			};
			let hwnd = make(w!("main focus test"), WS_OVERLAPPEDWINDOW, None);
			let other = make(w!("other focus test"), WS_OVERLAPPEDWINDOW, None);
			let child = make(w!("child focus test"), WS_CHILD, Some(hwnd));

			PROBE_ACTIVE_FOCUS.set((false, false));
			assert!(SetWindowSubclass(hwnd, Some(focus_probe_subclass), 2, 0).as_bool());

			let _ = SendMessageW(hwnd, WM_SETFOCUS, Some(WPARAM(0)), Some(LPARAM(0)));
			let _ = SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(0)), Some(LPARAM(0)));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(!reconcile_active_focus(hwnd, hwnd, hwnd, false, false));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(!reconcile_active_focus(hwnd, hwnd, hwnd, true, true));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(!reconcile_active_focus(
				hwnd,
				HWND::default(),
				hwnd,
				true,
				false
			));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(!reconcile_active_focus(hwnd, other, hwnd, true, false));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(!reconcile_active_focus(hwnd, hwnd, child, true, false));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (false, true));

			assert!(reconcile_active_focus(hwnd, hwnd, hwnd, true, false));
			assert_eq!(PROBE_ACTIVE_FOCUS.get(), (true, true));

			let _ = RemoveWindowSubclass(hwnd, Some(focus_probe_subclass), 2);
			DestroyWindow(child).unwrap();
			DestroyWindow(other).unwrap();
			DestroyWindow(hwnd).unwrap();
		}
	}
}
