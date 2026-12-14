//! One explicit icon selection; bounded local decoding never uploads or retains a file path.
use eframe::egui;
use image::GenericImageView;
use model::Id;
use std::{
	io::{Cursor, Read},
	path::Path,
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
		mpsc,
	},
};

pub(crate) type Scope = (u64, Id, u64);
type Selected = Result<Option<(String, egui::ColorImage)>, &'static str>;
const MAX_INPUT: usize = 8 * 1024 * 1024;

struct Choosing<T> {
	scope: Scope,
	result: mpsc::Receiver<Result<T, &'static str>>,
	cancelled: Arc<AtomicBool>,
	disconnect_error: &'static str,
}

pub(crate) struct ScopedPicker<T> {
	choosing: Option<Choosing<T>>,
}

impl<T> Default for ScopedPicker<T> {
	fn default() -> Self {
		Self { choosing: None }
	}
}

impl<T: Send + 'static> ScopedPicker<T> {
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn start<Fut>(
		&mut self,
		scope: Scope,
		busy_error: &'static str,
		disconnect_error: &'static str,
		cancelled_value: T,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		work: impl FnOnce(Arc<AtomicBool>) -> Fut,
	) -> Result<(), &'static str>
	where
		Fut: std::future::Future<Output = Result<T, &'static str>> + Send + 'static,
	{
		if self.choosing.is_some() {
			return Err(busy_error);
		}
		let (send, result) = mpsc::sync_channel(1);
		let cancelled = Arc::new(AtomicBool::new(false));
		let flag = cancelled.clone();
		let fut = work(flag.clone());
		let context = context.clone();
		runtime.spawn(async move {
			let out = fut.await;
			let _ = send.send(if flag.load(Ordering::Acquire) {
				Ok(cancelled_value)
			} else {
				out
			});
			context.request_repaint();
		});
		self.choosing = Some(Choosing {
			scope,
			result,
			cancelled,
			disconnect_error,
		});
		Ok(())
	}

	pub(crate) fn cancel(&self) {
		if let Some(choosing) = &self.choosing {
			choosing.cancelled.store(true, Ordering::Release);
		}
	}

	pub(crate) fn poll(
		&mut self,
		generation: u64,
		valid: impl FnOnce(Id) -> bool,
	) -> Option<(Scope, Result<T, &'static str>)> {
		let choosing = self.choosing.as_ref()?;
		if choosing.scope.0 != generation || !valid(choosing.scope.1) {
			self.cancel();
		}
		let result = match choosing.result.try_recv() {
			Ok(result) => result,
			Err(mpsc::TryRecvError::Empty) => return None,
			Err(mpsc::TryRecvError::Disconnected) => Err(choosing.disconnect_error),
		};
		let choosing = self.choosing.take()?;
		(!choosing.cancelled.load(Ordering::Acquire)).then_some((choosing.scope, result))
	}
}

impl<T> Drop for ScopedPicker<T> {
	fn drop(&mut self) {
		if let Some(choosing) = &self.choosing {
			choosing.cancelled.store(true, Ordering::Release);
		}
	}
}

#[derive(Default)]
pub struct GroupIcon {
	picker: ScopedPicker<Option<(String, egui::ColorImage)>>,
}
impl GroupIcon {
	pub fn start(
		&mut self,
		scope: Scope,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		parent: Arc<winit::window::Window>,
		title: &'static str,
		output_edge: u32,
	) -> Result<(), &'static str> {
		self.start_with(scope, runtime, context, parent, title, move |path| {
			read(path, output_edge)
		})
	}
	pub fn start_banner(
		&mut self,
		scope: Scope,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		parent: Arc<winit::window::Window>,
		title: &'static str,
	) -> Result<(), &'static str> {
		self.start_with(scope, runtime, context, parent, title, read_banner)
	}
	fn start_with(
		&mut self,
		scope: Scope,
		runtime: &tokio::runtime::Handle,
		context: &egui::Context,
		parent: Arc<winit::window::Window>,
		title: &'static str,
		decode_fn: impl FnOnce(&Path) -> Result<(String, egui::ColorImage), &'static str>
		+ Send
		+ 'static,
	) -> Result<(), &'static str> {
		let dialog = platform::save::icon_source(parent, title);
		self.picker.start(
			scope,
			"Close the previous image picker first",
			"Image preparation interrupted; choose it again",
			None,
			runtime,
			context,
			move |flag| async move {
				match dialog.await {
					Some(path) if !flag.load(Ordering::Acquire) => {
						tokio::task::spawn_blocking(move || {
							if flag.load(Ordering::Acquire) {
								Ok(None)
							} else {
								decode_fn(&path).map(Some)
							}
						})
						.await
						.unwrap_or(Err("Image preparation interrupted; choose it again"))
					}
					_ => Ok(None),
				}
			},
		)
	}
	pub fn cancel(&self) {
		self.picker.cancel();
	}
	pub fn poll(&mut self, state: &client_core::State) -> Option<(Scope, Selected)> {
		self.poll_scoped(state.generation, |id| state.is_group_dm(id))
	}
	pub fn poll_server(&mut self, state: &client_core::State) -> Option<(Scope, Selected)> {
		self.poll_scoped(state.generation, |id| {
			state.server_settings.guild == Some(id) && state.can_manage_guild(id)
		})
	}
	pub(crate) fn poll_scoped(
		&mut self,
		generation: u64,
		valid: impl FnOnce(Id) -> bool,
	) -> Option<(Scope, Selected)> {
		self.picker.poll(generation, valid)
	}
}

pub(crate) fn image_limits() -> image::Limits {
	let mut limits = image::Limits::default();
	limits.max_image_width = Some(4096);
	limits.max_image_height = Some(4096);
	limits.max_alloc = Some(64 * 1024 * 1024);
	limits
}

pub(crate) fn read_bounded_bytes(
	path: &Path,
	max_input: usize,
	check_path: bool,
	err_open: &'static str,
	err_regular: &'static str,
	err_size: &'static str,
	err_read: &'static str,
) -> Result<Vec<u8>, &'static str> {
	if check_path && (!path.is_absolute() || path.as_os_str().as_encoded_bytes().len() > 4096) {
		return Err("Choose a local image with a supported path");
	}
	let metadata = std::fs::symlink_metadata(path).map_err(|_| err_open)?;
	if !metadata.is_file() || metadata.file_type().is_symlink() {
		return Err(err_regular);
	}
	if metadata.len() == 0 || metadata.len() > max_input as u64 {
		return Err(err_size);
	}
	let file = std::fs::File::open(path).map_err(|_| err_open)?;
	let mut bytes = Vec::with_capacity(metadata.len() as usize);
	file.take(max_input as u64 + 1)
		.read_to_end(&mut bytes)
		.map_err(|_| err_read)?;
	if bytes.is_empty() || bytes.len() > max_input {
		return Err(err_size);
	}
	Ok(bytes)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, &'static str> {
	read_bounded_bytes(
		path,
		MAX_INPUT,
		false,
		"Could not open the chosen image",
		"Choose a regular image file",
		"Choose an image up to 8 MB",
		"Could not read the chosen image",
	)
}

fn read(path: &Path, output_edge: u32) -> Result<(String, egui::ColorImage), &'static str> {
	let bytes = read_bytes(path)?;
	decode(&bytes, output_edge)
}

fn read_banner(path: &Path) -> Result<(String, egui::ColorImage), &'static str> {
	let bytes = read_bytes(path)?;
	decode_banner(&bytes)
}

fn decode_banner(bytes: &[u8]) -> Result<(String, egui::ColorImage), &'static str> {
	if bytes.len() > MAX_INPUT {
		return Err("Choose an image up to 8 MB");
	}
	let mut reader = image::ImageReader::new(Cursor::new(bytes))
		.with_guessed_format()
		.map_err(|_| "Choose a PNG, JPEG, GIF or WebP image")?;
	reader.limits(image_limits());
	let decoded = reader
		.decode()
		.map_err(|_| "Image is unsupported or too large; use at most 4096 × 4096 pixels")?;
	// Center-crop to 5:2 aspect ratio and scale to 600x240 for Discord profile banners.
	let (w, h) = decoded.dimensions();
	if w == 0 || h == 0 {
		return Err("Image is empty");
	}
	let (crop_w, crop_h) = if u64::from(w) * 2 > u64::from(h) * 5 {
		((u64::from(h) * 5 / 2) as u32, h)
	} else {
		(w, (u64::from(w) * 2 / 5).max(1) as u32)
	};
	let crop_x = (w - crop_w) / 2;
	let crop_y = (h - crop_h) / 2;
	let cropped = decoded.crop_imm(crop_x, crop_y, crop_w, crop_h);
	let resized = image::DynamicImage::ImageRgba8(image::imageops::resize(
		&cropped.to_rgba8(),
		600,
		240,
		image::imageops::FilterType::Lanczos3,
	));
	let mut png = Cursor::new(Vec::new());
	resized
		.write_to(&mut png, image::ImageFormat::Png)
		.map_err(|_| "Could not prepare the banner")?;
	let uri = if let Some(uri) =
		discord_protocol::group_actions::banner_data_uri("image/png", png.get_ref())
	{
		uri
	} else {
		let mut jpg = Cursor::new(Vec::new());
		let rgb = resized.to_rgb8();
		let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 85);
		encoder
			.encode_image(&rgb)
			.map_err(|_| "Could not prepare the banner")?;
		discord_protocol::group_actions::banner_data_uri("image/jpeg", jpg.get_ref())
			.ok_or("Prepared banner is too large; choose a simpler image")?
	};
	let pixels = resized.into_rgba8();
	let preview = egui::ColorImage::from_rgba_unmultiplied(
		[pixels.width() as usize, pixels.height() as usize],
		pixels.as_raw(),
	);
	Ok((uri, preview))
}

fn decode(bytes: &[u8], output_edge: u32) -> Result<(String, egui::ColorImage), &'static str> {
	decode_image(bytes, output_edge, true)
}

pub(crate) fn decode_image(
	bytes: &[u8],
	output_edge: u32,
	square: bool,
) -> Result<(String, egui::ColorImage), &'static str> {
	let (png, preview) = decode_png(bytes, output_edge, square, 256 * 1024)?;
	let uri = discord_protocol::group_actions::icon_data_uri(&png)
		.ok_or("Prepared icon exceeds 256 KB; choose a simpler image")?;
	Ok((uri, preview))
}

pub(crate) fn decode_png(
	bytes: &[u8],
	output_edge: u32,
	square: bool,
	max_output: usize,
) -> Result<(Vec<u8>, egui::ColorImage), &'static str> {
	if bytes.len() > MAX_INPUT {
		return Err("Choose an image up to 8 MB");
	}
	let mut reader = image::ImageReader::new(Cursor::new(bytes))
		.with_guessed_format()
		.map_err(|_| "Choose a PNG, JPEG, GIF or WebP image")?;
	reader.limits(image_limits());
	let image = reader
		.decode()
		.map_err(|_| "Image is unsupported or too large; use at most 4096 × 4096 pixels")?;
	let edge = image.width().min(image.height());
	let crop = if square {
		image.view(
			(image.width() - edge) / 2,
			(image.height() - edge) / 2,
			edge,
			edge,
		)
	} else {
		image.view(0, 0, image.width(), image.height())
	};
	let image = image::DynamicImage::ImageRgba8(image::imageops::thumbnail(
		&*crop,
		crop.width().min(output_edge.clamp(1, 512)),
		crop.height().min(output_edge.clamp(1, 512)),
	));
	let mut png = Cursor::new(Vec::new());
	image
		.write_to(&mut png, image::ImageFormat::Png)
		.map_err(|_| "Could not prepare the icon")?;
	if png.get_ref().len() > max_output {
		return Err("Prepared image is too large; choose a simpler image");
	}
	let pixels = image.into_rgba8();
	let preview = egui::ColorImage::from_rgba_unmultiplied(
		[pixels.width() as usize, pixels.height() as usize],
		pixels.as_raw(),
	);
	Ok((png.into_inner(), preview))
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn icon_decode_is_square_bounded_and_rejects_invalid_input() {
		let mut png = Cursor::new(Vec::new());
		image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
			512,
			320,
			image::Rgba([255, 0, 0, 255]),
		))
		.write_to(&mut png, image::ImageFormat::Png)
		.unwrap();
		let (uri, preview) = decode(png.get_ref(), 256).unwrap();
		assert_eq!(preview.resolution(), [256, 256]);
		assert!(uri.starts_with("data:image/png;base64,"));
		assert!(decode(b"invalid", 256).is_err());
		assert!(decode(&vec![0; MAX_INPUT + 1], 256).is_err());
		png = Cursor::new(Vec::new());
		image::DynamicImage::new_rgba8(4097, 1)
			.write_to(&mut png, image::ImageFormat::Png)
			.unwrap();
		assert!(decode(png.get_ref(), 256).is_err());
	}
	#[test]
	fn stale_picker_retains_single_slot_until_completion_and_discards_result() {
		let (send, result) = mpsc::sync_channel(1);
		let mut picker = GroupIcon {
			picker: ScopedPicker {
				choosing: Some(Choosing {
					scope: (1, Id(1), 1),
					result,
					cancelled: Arc::new(AtomicBool::new(false)),
					disconnect_error: "Image preparation interrupted; choose it again",
				}),
			},
		};
		let state = client_core::State::default();
		assert!(picker.poll(&state).is_none());
		assert!(
			picker
				.picker
				.choosing
				.as_ref()
				.unwrap()
				.cancelled
				.load(Ordering::Acquire)
		);
		send.send(Err("old result")).unwrap();
		assert!(picker.poll(&state).is_none());
		assert!(picker.picker.choosing.is_none());
		let mut state = test_support::chat_demo_state();
		let mut group = state.channels[0].clone();
		group.id = Id(987);
		group.guild = None;
		group.kind = 3;
		state.channels.push(group);
		state.invalidate_navigation();
		let scope = (state.generation, Id(987), 2);
		let (send, result) = mpsc::sync_channel(1);
		picker.picker.choosing = Some(Choosing {
			scope,
			result,
			cancelled: Arc::new(AtomicBool::new(false)),
			disconnect_error: "Image preparation interrupted; choose it again",
		});
		send.send(Ok(None)).unwrap();
		let (received_scope, result) = picker.poll(&state).unwrap();
		assert_eq!(received_scope, scope);
		assert!(result.unwrap().is_none());
	}
}
