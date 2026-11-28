//! Shared bounded short-clip PCM decoder & CPAL player for voice previews and soundboard clips.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use eframe::egui;
use std::{
	io::Cursor,
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

const MAX_CLIP_SECONDS: usize = 125;

pub struct PlaybackHandle {
	generation: Arc<AtomicU64>,
	id: u64,
	finished: Arc<AtomicBool>,
	progress_milli: Arc<AtomicU32>,
}

impl PlaybackHandle {
	pub fn is_finished(&self) -> bool {
		self.finished.load(Ordering::Acquire) || self.generation.load(Ordering::Acquire) != self.id
	}

	pub fn progress(&self) -> f32 {
		(self.progress_milli.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0)
	}

	pub fn stop(&self) {
		let _ = self.generation.compare_exchange(
			self.id,
			self.id.wrapping_add(1),
			Ordering::AcqRel,
			Ordering::Acquire,
		);
	}
}

/// Decodes an Ogg/Opus, MP3, or WAV buffer off the UI thread and plays it to `output_device`.
pub fn spawn_clip(
	bytes: Vec<u8>,
	output_device: Option<String>,
	volume: f32,
	generation: Arc<AtomicU64>,
	ctx: &egui::Context,
) -> Result<PlaybackHandle, &'static str> {
	let id = generation.fetch_add(1, Ordering::AcqRel) + 1;
	let finished = Arc::new(AtomicBool::new(false));
	let progress_milli = Arc::new(AtomicU32::new(0));
	let handle = PlaybackHandle {
		generation: generation.clone(),
		id,
		finished: finished.clone(),
		progress_milli: progress_milli.clone(),
	};
	let wake = ctx.clone();
	std::thread::Builder::new()
		.name("rustcord-clip-player".into())
		.spawn(move || {
			let _ = play_sync(
				bytes,
				output_device.as_deref(),
				volume.clamp(0.0, 2.0),
				generation,
				id,
				finished.clone(),
				progress_milli,
			);
			finished.store(true, Ordering::Release);
			wake.request_repaint();
		})
		.map_err(|_| "Could not start clip playback thread")?;
	Ok(handle)
}

fn select_output(host: &cpal::Host, id: Option<&str>) -> Option<cpal::Device> {
	if let Some(raw) = id
		&& let Ok(parsed) = raw.parse()
		&& let Some(device) = host.device_by_id(&parsed)
	{
		return Some(device);
	}
	host.default_output_device()
}

fn play_sync(
	bytes: Vec<u8>,
	output_device: Option<&str>,
	volume: f32,
	generation: Arc<AtomicU64>,
	request: u64,
	finished: Arc<AtomicBool>,
	progress_milli: Arc<AtomicU32>,
) -> Result<(), &'static str> {
	let current = || generation.load(Ordering::Acquire) == request;
	let mut pcm: Vec<f32> = Vec::new();
	let mut source_channels = 0usize;
	let mut source_rate = 0u32;

	crate::audio::decode_stream(
		Box::new(Cursor::new(bytes)),
		&current,
		&mut |chunk, channels, rate, _| {
			if source_rate == 0 {
				source_rate = rate;
				source_channels = channels;
			}
			if rate != source_rate || channels != source_channels {
				return Err("Unsupported mixed-format audio clip");
			}
			let max_samples = rate as usize * 2 * MAX_CLIP_SECONDS;
			if channels == 1 {
				if pcm.len() + chunk.len() * 2 > max_samples {
					return Err("Audio clip exceeds maximum duration");
				}
				for &s in chunk {
					let v = if s.is_finite() {
						s.clamp(-1.0, 1.0)
					} else {
						0.0
					};
					pcm.push(v);
					pcm.push(v);
				}
			} else {
				if pcm.len() + chunk.len() > max_samples {
					return Err("Audio clip exceeds maximum duration");
				}
				pcm.extend(chunk.iter().map(|s| {
					if s.is_finite() {
						s.clamp(-1.0, 1.0)
					} else {
						0.0
					}
				}));
			}
			Ok(())
		},
	)?;

	if !current() || pcm.is_empty() || source_rate == 0 {
		return Err("Audio clip is empty");
	}

	let host = cpal::default_host();
	let device = select_output(&host, output_device).ok_or("No audio output device available")?;
	let supported = platform::audio::output_config(
		&device,
		platform::audio::OutputConfigPreference::Notification,
	)?;
	let config = crate::audio::playback_config(host.id(), supported.config());
	let frames = pcm.len() / 2;
	let target_frames = (frames * config.sample_rate as usize).div_ceil(source_rate as usize);
	let mut resampled: Vec<[f32; 2]> = Vec::with_capacity(target_frames);
	for frame in 0..target_frames {
		let position = frame as f64 * f64::from(source_rate) / f64::from(config.sample_rate);
		let index = (position as usize).min(frames - 1);
		let next = (index + 1).min(frames - 1);
		let frac = (position - index as f64) as f32;
		resampled.push([
			pcm[index * 2] + (pcm[next * 2] - pcm[index * 2]) * frac,
			pcm[index * 2 + 1] + (pcm[next * 2 + 1] - pcm[index * 2 + 1]) * frac,
		]);
	}

	let duration = Duration::from_secs_f64(resampled.len() as f64 / f64::from(config.sample_rate));
	let stream = match supported.sample_format() {
		cpal::SampleFormat::F32 => build_stream::<f32>(
			&device,
			config,
			resampled,
			volume,
			&generation,
			request,
			&finished,
			&progress_milli,
		),
		cpal::SampleFormat::I16 => build_stream::<i16>(
			&device,
			config,
			resampled,
			volume,
			&generation,
			request,
			&finished,
			&progress_milli,
		),
		cpal::SampleFormat::I32 => build_stream::<i32>(
			&device,
			config,
			resampled,
			volume,
			&generation,
			request,
			&finished,
			&progress_milli,
		),
		cpal::SampleFormat::U16 => build_stream::<u16>(
			&device,
			config,
			resampled,
			volume,
			&generation,
			request,
			&finished,
			&progress_milli,
		),
		_ => return Err("Unsupported output audio format"),
	}?;

	stream
		.play()
		.map_err(|_| "Could not start audio playback")?;
	let deadline = Instant::now() + duration + Duration::from_secs(2);
	while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
		if !current() {
			break;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
	drop(stream);
	Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
	device: &cpal::Device,
	config: cpal::StreamConfig,
	samples: Vec<[f32; 2]>,
	volume: f32,
	generation: &Arc<AtomicU64>,
	request: u64,
	finished: &Arc<AtomicBool>,
	progress_milli: &Arc<AtomicU32>,
) -> Result<cpal::Stream, &'static str> {
	let generation = generation.clone();
	let err_flag = finished.clone();
	let done_flag = finished.clone();
	let progress = progress_milli.clone();
	let total = samples.len().max(1);
	let mut position = 0usize;
	let mut end = None;
	let channels = usize::from(config.channels);
	let gain = volume.clamp(0.0, 2.0);

	device
		.build_output_stream(
			config,
			move |data: &mut [T], info| {
				data.fill(T::from_sample(0.0));
				if generation.load(Ordering::Acquire) != request {
					return;
				}
				let timestamp = info.timestamp();
				if end.is_some_and(|t| timestamp.callback >= t) {
					progress.store(1000, Ordering::Relaxed);
					done_flag.store(true, Ordering::Release);
					return;
				}
				for frame in data.chunks_exact_mut(channels) {
					let Some(sample) = samples.get(position) else {
						break;
					};
					if frame.len() == 1 {
						let mixed = ((sample[0] + sample[1]) * 0.5 * gain).clamp(-1.0, 1.0);
						frame[0] = T::from_sample(mixed);
					} else {
						for (dst, src) in frame.iter_mut().zip(sample) {
							*dst = T::from_sample((*src * gain).clamp(-1.0, 1.0));
						}
					}
					position += 1;
				}
				let milli = ((position * 1000) / total).min(1000) as u32;
				progress.store(milli, Ordering::Relaxed);
				if position >= samples.len() && end.is_none() {
					end = timestamp.playback.checked_add(Duration::from_secs_f64(
						data.len() as f64
							/ f64::from(config.channels)
							/ f64::from(config.sample_rate),
					));
				}
			},
			move |_| {
				err_flag.store(true, Ordering::Release);
			},
			None,
		)
		.map_err(|_| "Could not open audio output stream")
}
