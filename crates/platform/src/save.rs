//! Native destination selection; never interprets an attachment name as a path.
use std::{path::PathBuf, sync::Arc};

fn dialog(
	parent: &winit::window::Window,
	title: &str,
	filters: &[(&str, &[&str])],
) -> rfd::AsyncFileDialog {
	let mut dialog = rfd::AsyncFileDialog::new()
		.set_parent(parent)
		.set_title(title);
	for &(name, extensions) in filters {
		dialog = dialog.add_filter(name, extensions);
	}
	dialog
}

async fn pick_one(
	parent: Arc<winit::window::Window>,
	dialog: impl std::future::Future<Output = Option<rfd::FileHandle>>,
) -> Option<PathBuf> {
	let file = dialog.await?;
	drop(parent);
	Some(file.path().to_owned())
}

async fn pick_many(
	parent: Arc<winit::window::Window>,
	dialog: impl std::future::Future<Output = Option<Vec<rfd::FileHandle>>>,
	limit: usize,
) -> Option<Vec<PathBuf>> {
	let files = dialog.await?;
	drop(parent);
	Some(
		files
			.into_iter()
			.take(limit)
			.map(|file| file.path().to_owned())
			.collect(),
	)
}

/// Explicit local extension import; selection grants no plugin capabilities.
pub fn extension_source(
	parent: Arc<winit::window::Window>,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let future = dialog(
		&parent,
		"Import Rustcord extension",
		&[("Rustcord extensions", &["rustcord-extension", "json"])],
	)
	.pick_file();
	pick_one(parent, future)
}

pub fn icon_source(
	parent: Arc<winit::window::Window>,
	title: &'static str,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let future = dialog(
		&parent,
		title,
		&[("Images", &["png", "jpg", "jpeg", "gif", "webp"])],
	)
	.pick_file();
	pick_one(parent, future)
}

pub fn theme_background_source(
	parent: Arc<winit::window::Window>,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let future = dialog(
		&parent,
		"Choose theme background",
		&[("Static images", &["png", "jpg", "jpeg"])],
	)
	.pick_file();
	pick_one(parent, future)
}

pub fn theme_cover_source(
	parent: Arc<winit::window::Window>,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let future = dialog(
		&parent,
		"Choose theme card cover",
		&[("Static images", &["png", "jpg", "jpeg"])],
	)
	.pick_file();
	pick_one(parent, future)
}

pub fn theme_destination(
	parent: Arc<winit::window::Window>,
	filename: &str,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let future = dialog(
		&parent,
		"Export Rustcord theme",
		&[("Rustcord theme", &["rustcord-extension"])],
	)
	.set_file_name(safe_filename(filename))
	.save_file();
	pick_one(parent, future)
}

pub fn emoji_sources(
	parent: Arc<winit::window::Window>,
) -> impl std::future::Future<Output = Option<Vec<PathBuf>>> + Send + 'static {
	let future = dialog(
		&parent,
		"Choose emoji images",
		&[("Images", &["png", "jpg", "jpeg", "gif", "webp"])],
	)
	.pick_files();
	// Keep one excess entry so the caller can report the selection limit.
	pick_many(parent, future, 11)
}

pub fn attachment_source(
	parent: Arc<winit::window::Window>,
) -> impl std::future::Future<Output = Option<Vec<PathBuf>>> + Send + 'static {
	let future = dialog(&parent, "Choose attachments", &[]).pick_files();
	pick_many(parent, future, usize::MAX)
}

pub fn attachment_destination(
	parent: Arc<winit::window::Window>,
	filename: &str,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let filename = safe_filename(filename);
	let dialog = dialog(&parent, "Save attachment", &[]);
	// Windows hides known extensions in the name box and only restores them from a
	// default extension, which rfd derives from the first filter.
	#[cfg(target_os = "windows")]
	let dialog = match attachment_extension(&filename) {
		Some(extension) => dialog
			.add_filter(
				format!("{} file", extension.to_ascii_uppercase()),
				&[extension],
			)
			.add_filter("All files", &["*"]),
		None => dialog,
	};
	let future = dialog.set_file_name(filename).save_file();
	pick_one(parent, future)
}

/// A save dialog for one text file the owner attaches to a bug report.
pub fn text_destination(
	parent: Arc<winit::window::Window>,
	filename: &str,
) -> impl std::future::Future<Output = Option<PathBuf>> + Send + 'static {
	let filename = safe_filename(filename);
	let future = dialog(
		&parent,
		"Save diagnostics",
		&[("Text file", &["txt"]), ("All files", &["*"])],
	)
	.set_file_name(filename)
	.save_file();
	pick_one(parent, future)
}

/// Publish a completed sibling file without replacing a concurrently created destination.
/// Native exclusive rename also works on volumes that do not support hard links.
#[allow(unsafe_code)]
pub fn publish_new(source: &std::path::Path, destination: &std::path::Path) -> std::io::Result<()> {
	#[cfg(any(target_os = "macos", target_os = "linux"))]
	{
		use std::{ffi::CString, os::unix::ffi::OsStrExt};
		let source = CString::new(source.as_os_str().as_bytes())?;
		let destination = CString::new(destination.as_os_str().as_bytes())?;
		#[cfg(target_os = "macos")]
		unsafe extern "C" {
			fn renamex_np(
				from: *const std::ffi::c_char,
				to: *const std::ffi::c_char,
				flags: u32,
			) -> i32;
		}
		#[cfg(target_os = "linux")]
		unsafe extern "C" {
			fn renameat2(
				from_fd: i32,
				from: *const std::ffi::c_char,
				to_fd: i32,
				to: *const std::ffi::c_char,
				flags: u32,
			) -> i32;
		}
		// SAFETY: both pointers are valid NUL-terminated paths for the call.
		#[cfg(target_os = "macos")]
		let result = unsafe { renamex_np(source.as_ptr(), destination.as_ptr(), 4) }; // RENAME_EXCL
		#[cfg(target_os = "linux")]
		let result = unsafe { renameat2(-100, source.as_ptr(), -100, destination.as_ptr(), 1) }; // AT_FDCWD, RENAME_NOREPLACE
		if result == 0 {
			Ok(())
		} else {
			Err(std::io::Error::last_os_error())
		}
	}
	#[cfg(target_os = "windows")]
	{
		use std::os::windows::ffi::OsStrExt;
		let path = |path: &std::path::Path| -> std::io::Result<Vec<u16>> {
			let mut value: Vec<_> = path.as_os_str().encode_wide().collect();
			if value.contains(&0) {
				return Err(std::io::ErrorKind::InvalidInput.into());
			}
			value.push(0);
			Ok(value)
		};
		let source = path(source)?;
		let destination = path(destination)?;
		#[link(name = "kernel32")]
		unsafe extern "system" {
			fn MoveFileW(from: *const u16, to: *const u16) -> i32;
		}
		// SAFETY: both paths are valid NUL-terminated UTF-16 buffers. MoveFileW refuses replacement.
		if unsafe { MoveFileW(source.as_ptr(), destination.as_ptr()) } != 0 {
			Ok(())
		} else {
			Err(std::io::Error::last_os_error())
		}
	}
	#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
	{
		std::fs::hard_link(source, destination)
	}
}

/// Short alphanumeric extension of a sanitized attachment name, if it has one.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn attachment_extension(filename: &str) -> Option<&str> {
	let (stem, extension) = filename.rsplit_once('.')?;
	(!stem.is_empty()
		&& (1..=16).contains(&extension.len())
		&& extension.bytes().all(|byte| byte.is_ascii_alphanumeric()))
	.then_some(extension)
}

pub fn safe_filename(filename: &str) -> String {
	let name: String = filename
		.chars()
		.filter(|c| {
			!c.is_control() && !matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
		})
		.take(120)
		.collect();
	let name = name.trim_matches(['.', ' ']);
	let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
	if name.is_empty() {
		"attachment".into()
	} else if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
		|| stem
			.strip_prefix("COM")
			.or_else(|| stem.strip_prefix("LPT"))
			.is_some_and(|suffix| {
				matches!(suffix.as_bytes(), [b'0'..=b'9']) || matches!(suffix, "¹" | "²" | "³")
			}) {
		format!("_{name}")
	} else {
		name.into()
	}
}

#[cfg(test)]
mod tests {
	#[test]
	fn completed_files_publish_without_clobbering() {
		let mut random = [0_u8; 16];
		getrandom::fill(&mut random).unwrap();
		let root = std::env::temp_dir().join(format!("rustcord-save-{random:02x?}"));
		std::fs::create_dir(&root).unwrap();
		let source = root.join("partial");
		let destination = root.join("attachment");
		std::fs::write(&source, b"complete").unwrap();
		super::publish_new(&source, &destination).unwrap();
		assert_eq!(std::fs::read(&destination).unwrap(), b"complete");
		std::fs::write(&source, b"replacement").unwrap();
		assert!(super::publish_new(&source, &destination).is_err());
		assert_eq!(std::fs::read(&destination).unwrap(), b"complete");
		std::fs::remove_dir_all(root).unwrap();

		{
			for name in [
				"../../",
				"C:\\private\\file.png",
				"CON.png",
				"../NUL",
				"\0\n",
				"...",
			] {
				let safe = super::safe_filename(name);
				assert!(!safe.is_empty() && !safe.contains(['/', '\\', ':', '\0', '\n']));
				assert!(!matches!(safe.as_str(), "." | ".." | "CON.png" | "NUL"));
			}
			assert_eq!(super::safe_filename("photo.png"), "photo.png");
			assert_eq!(super::safe_filename("report.pdf"), "report.pdf");
			assert_eq!(super::safe_filename("archive.bin"), "archive.bin");
			assert_eq!(super::safe_filename("..."), "attachment");
			assert_eq!(super::attachment_extension("example.mp4"), Some("mp4"));
			assert_eq!(super::attachment_extension("clip.final.MOV"), Some("MOV"));
			for name in ["example", ".mp4", "archive.tar gz", "notes."] {
				assert_eq!(super::attachment_extension(name), None);
			}
			for prefix in ["COM", "LPT", "com", "lpt"] {
				for digit in ["1", "9", "¹", "²", "³"] {
					let name = format!("{prefix}{digit}.png");
					assert_eq!(super::safe_filename(&name), format!("_{name}"));
				}
			}
			for name in ["COM10.png", "LPT12.png", "COM¹photo.png", "COM⁴.png"] {
				assert_eq!(super::safe_filename(name), name);
			}
		}
	}
}
