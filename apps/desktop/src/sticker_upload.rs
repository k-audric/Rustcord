//! One bounded local sticker preparation job; selecting a file never uploads it.
use crate::group_icon::{Scope, ScopedPicker, read_bounded_bytes};
use eframe::egui;
use model::Id;
use std::{
	path::PathBuf,
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
};

type Prepared = (String, String, Vec<u8>, egui::ColorImage);
type Selected = Result<Option<Prepared>, &'static str>;

#[derive(Default)]
pub struct StickerUpload {
	picker: ScopedPicker<Option<Prepared>>,
}

impl StickerUpload {
	pub fn start(
		&mut self,
		scope: Scope,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		parent: Arc<winit::window::Window>,
	) -> Result<(), &'static str> {
		let dialog = platform::save::icon_source(parent, "Choose sticker artwork");
		self.picker.start(
			scope,
			"Close the previous sticker picker first",
			"Sticker preparation interrupted; choose it again",
			None,
			runtime,
			context,
			move |flag| async move {
				match dialog.await {
					Some(path) if !flag.load(Ordering::Acquire) => {
						tokio::task::spawn_blocking(move || read(path, &flag).map(Some))
							.await
							.unwrap_or(Err("Sticker preparation interrupted; choose it again"))
					}
					_ => Ok(None),
				}
			},
		)
	}

	pub fn cancel(&self) {
		self.picker.cancel();
	}

	pub fn poll(
		&mut self,
		generation: u64,
		valid: impl FnOnce(Id) -> bool,
	) -> Option<(Scope, Selected)> {
		self.picker.poll(generation, valid)
	}
}

fn read(path: PathBuf, cancelled: &AtomicBool) -> Result<Prepared, &'static str> {
	const MAX_INPUT: usize = 8 * 1024 * 1024;
	let input = read_bounded_bytes(
		&path,
		MAX_INPUT,
		true,
		"Could not open the chosen sticker artwork",
		"Choose a regular PNG, JPEG or WebP image up to 8 MB",
		"Choose a regular PNG, JPEG or WebP image up to 8 MB",
		"Could not read the chosen sticker artwork",
	)?;
	if cancelled.load(Ordering::Acquire) {
		return Err("Sticker preparation cancelled");
	}
	let (file, preview) = crate::group_icon::decode_png(&input, 320, true, 512 * 1024)
		.map_err(|_| "Use a static PNG, JPEG or WebP image that can fit within 512 KB")?;
	let mut name: String = path
		.file_stem()
		.and_then(|name| name.to_str())
		.unwrap_or("sticker")
		.chars()
		.filter(|character| !character.is_control())
		.take(30)
		.collect();
	if name.trim().is_empty() {
		name = "sticker".into();
	}
	Ok((name, "sticker.png".into(), file, preview))
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::io::Cursor;

	#[test]
	fn prepared_sticker_is_bounded_square_png() {
		let root = std::env::temp_dir().join("rustcord-sticker-upload-test.png");
		let mut source = Cursor::new(Vec::new());
		image::DynamicImage::new_rgba8(640, 400)
			.write_to(&mut source, image::ImageFormat::Png)
			.unwrap();
		std::fs::write(&root, source.into_inner()).unwrap();
		let (_, filename, bytes, preview) = read(root.clone(), &AtomicBool::new(false)).unwrap();
		assert_eq!(filename, "sticker.png");
		assert_eq!(preview.resolution(), [320, 320]);
		assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() <= 512 * 1024);
		std::fs::remove_file(root).unwrap();
	}
}
