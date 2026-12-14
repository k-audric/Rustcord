//! Bounded local emoji preparation. Only the settings confirmation sends an upload.
use crate::group_icon::{Scope, ScopedPicker, image_limits, read_bounded_bytes};
use eframe::egui;
use image::{AnimationDecoder, ImageDecoder};
use model::Id;
use std::{
	io::Cursor,
	path::{Path, PathBuf},
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
};

type Prepared = (String, String, bool, egui::ColorImage);
type Selected = Result<Vec<Prepared>, &'static str>;

#[derive(Default)]
pub struct EmojiUpload {
	picker: ScopedPicker<Vec<Prepared>>,
}
impl EmojiUpload {
	pub fn start(
		&mut self,
		scope: Scope,
		paths: Vec<PathBuf>,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		parent: Arc<winit::window::Window>,
	) -> Result<(), &'static str> {
		if paths.len() > 10 {
			return Err("Choose at most 10 emoji at a time");
		}
		let dialog = paths
			.is_empty()
			.then(|| platform::save::emoji_sources(parent));
		self.picker.start(
			scope,
			"Close the previous emoji picker first",
			"Emoji preparation interrupted; choose the images again",
			Vec::new(),
			runtime,
			context,
			move |flag| async move {
				let paths = match dialog {
					Some(dialog) => dialog.await.unwrap_or_default(),
					None => paths,
				};
				tokio::task::spawn_blocking(move || {
					if paths.len() > 10 {
						return Err("Choose at most 10 emoji at a time");
					}
					let mut prepared = Vec::new();
					for path in paths {
						if flag.load(Ordering::Acquire) {
							return Ok(Vec::new());
						}
						prepared.push(read(&path, &flag)?);
					}
					Ok(prepared)
				})
				.await
				.unwrap_or(Err(
					"Emoji preparation interrupted; choose the images again",
				))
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

fn read(path: &Path, cancelled: &AtomicBool) -> Result<Prepared, &'static str> {
	const MAX_INPUT: usize = 8 * 1024 * 1024;
	let bytes = read_bounded_bytes(
		path,
		MAX_INPUT,
		true,
		"Could not open the chosen emoji",
		"Choose regular image files up to 8 MB",
		"Choose images up to 8 MB",
		"Could not read the chosen emoji",
	)?;
	let gif = bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a");
	let (uri, preview) = if gif {
		if bytes.len() > 256 * 1024 {
			return Err("Animated emoji must be at most 256 KB");
		}
		let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(&bytes))
			.map_err(|_| "Invalid GIF image")?;
		decoder
			.set_limits(image_limits())
			.map_err(|_| "GIF image is too large")?;
		let mut preview = None;
		let mut total = 0usize;
		for (index, frame) in decoder.into_frames().enumerate() {
			if cancelled.load(Ordering::Acquire) {
				return Err("Emoji preparation cancelled");
			}
			if index >= 120 {
				return Err("Choose a GIF with at most 120 frames");
			}
			let frame = frame.map_err(|_| "Invalid GIF animation")?.into_buffer();
			total = total.saturating_add(frame.as_raw().len());
			if total > 64 * 1024 * 1024 {
				return Err("Choose a smaller GIF animation");
			}
			if preview.is_none() {
				let pixels = image::imageops::thumbnail(&frame, 128, 128);
				preview = Some(egui::ColorImage::from_rgba_unmultiplied(
					[pixels.width() as usize, pixels.height() as usize],
					pixels.as_raw(),
				));
			}
		}
		(
			discord_protocol::server_admin::emoji_data_uri(&bytes, true)
				.ok_or("Invalid emoji image")?,
			preview.ok_or("GIF has no frames")?,
		)
	} else {
		crate::group_icon::decode_image(&bytes, 128, false)?
	};
	let mut name: String = path
		.file_stem()
		.and_then(|name| name.to_str())
		.unwrap_or("emoji")
		.chars()
		.filter(|c| c.is_ascii_alphanumeric() || *c == '_')
		.take(32)
		.collect();
	if name.len() < 2 {
		name = "emoji".into();
	}
	Ok((name, uri, gif, preview))
}
