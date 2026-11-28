//! Bounded off-UI microphone capture and RFC 7845 Ogg/Opus encoding for voice messages.
use crate::Frame;
use cpal::traits::{DeviceTrait, StreamTrait};
use opus2::{Application, Bitrate, Channels, Encoder};
use std::{
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering},
		mpsc,
	},
	time::Duration,
};

pub const MAX_DURATION_SECS: u32 = 120;
pub const MAX_FRAMES: u32 = MAX_DURATION_SECS * 50; // 20 ms per frame
pub const MAX_ENCODED_BYTES: usize = 2 * 1024 * 1024;
pub const WAVEFORM_SAMPLES: usize = 256;

const PRE_SKIP: u16 = 312;
const FRAMES_PER_PAGE: usize = 25; // 500 ms per Ogg page
const OPUS_RATE: u32 = 48_000;
const SAMPLES_PER_FRAME: u64 = 960;

#[derive(Clone, Debug)]
pub struct RecordedVoiceNote {
	pub ogg_opus: Vec<u8>,
	pub duration_secs: f32,
	pub waveform: Vec<u8>,
}

pub struct RecorderHandle {
	gate: Arc<crate::audio::Gate>,
	active: Arc<AtomicBool>,
	cancel: Arc<AtomicBool>,
	reached_limit: Arc<AtomicBool>,
	level_db_encoded: Arc<AtomicU16>,
	frames_recorded: Arc<AtomicU32>,
	result_rx: mpsc::Receiver<Result<RecordedVoiceNote, &'static str>>,
}

impl RecorderHandle {
	pub fn start(
		input_device: Option<String>,
		wake: impl Fn() + Send + Sync + 'static,
	) -> Result<Self, &'static str> {
		let gate = Arc::new(crate::audio::Gate::default());
		gate.ready.store(true, Ordering::Release);
		let active = Arc::new(AtomicBool::new(true));
		let cancel = Arc::new(AtomicBool::new(false));
		let reached_limit = Arc::new(AtomicBool::new(false));
		let level_db_encoded = Arc::new(AtomicU16::new(0));
		let frames_recorded = Arc::new(AtomicU32::new(0));

		let (result_tx, result_rx) = mpsc::sync_channel(1);

		let w_gate = gate.clone();
		let w_active = active.clone();
		let w_cancel = cancel.clone();
		let w_cancel_outer = cancel.clone();
		let w_limit = reached_limit.clone();
		let w_level = level_db_encoded.clone();
		let w_frames = frames_recorded.clone();

		std::thread::Builder::new()
			.name("rustcord-voice-note".into())
			.spawn(move || {
				let outcome = run_recorder(
					input_device,
					w_gate,
					w_active,
					w_cancel,
					w_limit,
					w_level,
					w_frames,
				);
				if !w_cancel_outer.load(Ordering::Acquire) {
					let _ = result_tx.send(outcome);
					wake();
				}
			})
			.map_err(|_| "Could not start voice message recorder")?;

		Ok(Self {
			gate,
			active,
			cancel,
			reached_limit,
			level_db_encoded,
			frames_recorded,
			result_rx,
		})
	}

	pub fn level_db(&self) -> f32 {
		f32::from(self.level_db_encoded.load(Ordering::Relaxed)) - 100.0
	}

	pub fn elapsed(&self) -> Duration {
		Duration::from_millis(u64::from(self.frames_recorded.load(Ordering::Acquire)) * 20)
	}

	pub fn is_at_limit(&self) -> bool {
		self.reached_limit.load(Ordering::Acquire)
	}

	pub fn stop_recording(&self) {
		self.active.store(false, Ordering::Release);
	}

	pub fn try_result(&self) -> Option<Result<RecordedVoiceNote, &'static str>> {
		match self.result_rx.try_recv() {
			Ok(result) => Some(result),
			Err(mpsc::TryRecvError::Empty) => None,
			Err(mpsc::TryRecvError::Disconnected) => {
				Some(Err("Voice recording worker stopped unexpectedly"))
			}
		}
	}

	pub fn cancel(self) {}
}

impl Drop for RecorderHandle {
	fn drop(&mut self) {
		self.cancel.store(true, Ordering::Release);
		self.active.store(false, Ordering::Release);
		self.gate.ready.store(false, Ordering::Release);
	}
}

struct RawCapture {
	previous: Option<f32>,
	phase: f64,
	step: f64,
	frame: Frame,
	index: usize,
	output: rtrb::Producer<Frame>,
	active: Arc<AtomicBool>,
}

impl RawCapture {
	fn new(rate: u32, output: rtrb::Producer<Frame>, active: Arc<AtomicBool>) -> Self {
		Self {
			previous: None,
			phase: 0.0,
			step: f64::from(rate) / f64::from(OPUS_RATE),
			frame: [0.0; 960],
			index: 0,
			output,
			active,
		}
	}

	fn process<T: cpal::SizedSample>(&mut self, data: &[T], channels: usize)
	where
		f32: cpal::FromSample<T>,
	{
		if !self.active.load(Ordering::Acquire) {
			return;
		}
		for chunk in data.chunks_exact(channels) {
			let sum: f32 = chunk.iter().map(|v| v.to_sample::<f32>()).sum();
			let mono = sum / channels as f32;
			let sample = if mono.is_finite() {
				mono.clamp(-1.0, 1.0)
			} else {
				0.0
			};
			if let Some(previous) = self.previous {
				while self.phase < 1.0 {
					self.frame[self.index] = previous + (sample - previous) * self.phase as f32;
					self.index += 1;
					if self.index == 960 {
						let _ = self.output.push(self.frame);
						self.index = 0;
					}
					self.phase += self.step;
				}
				self.phase -= 1.0;
			}
			self.previous = Some(sample);
		}
	}
}

fn build_raw_input<T: cpal::SizedSample>(
	device: &cpal::Device,
	config: &cpal::StreamConfig,
	mut capture: RawCapture,
	failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, &'static str>
where
	f32: cpal::FromSample<T>,
{
	let channels = usize::from(config.channels);
	device
		.build_input_stream(
			*config,
			move |data: &[T], _| capture.process(data, channels),
			move |_| {
				failed.store(true, Ordering::Release);
			},
			None,
		)
		.map_err(|_| "Could not open microphone; check device and microphone permission")
}

fn run_recorder(
	input_device: Option<String>,
	gate: Arc<crate::audio::Gate>,
	active: Arc<AtomicBool>,
	cancel: Arc<AtomicBool>,
	reached_limit: Arc<AtomicBool>,
	level_db_encoded: Arc<AtomicU16>,
	frames_recorded: Arc<AtomicU32>,
) -> Result<RecordedVoiceNote, &'static str> {
	#[cfg(target_os = "macos")]
	crate::audio::authorize_input(&gate, 0)?;
	#[cfg(not(target_os = "macos"))]
	let _ = &gate;
	if cancel.load(Ordering::Acquire) {
		return Err("Voice recording cancelled");
	}
	let host = cpal::default_host();
	let input = crate::audio::choose(&host, input_device.as_deref(), true)?;
	let config = crate::audio::input_config(&input)?;
	let stream_config = config.config();
	#[cfg(target_os = "linux")]
	let stream_config = {
		let mut stream_config = stream_config;
		if host.id() == cpal::HostId::PulseAudio {
			stream_config.buffer_size =
				cpal::BufferSize::Fixed((stream_config.sample_rate / 50).max(1));
		}
		stream_config
	};
	if cancel.load(Ordering::Acquire) {
		return Err("Voice recording cancelled");
	}
	let (producer, mut consumer) = rtrb::RingBuffer::new(32);
	let capture = RawCapture::new(config.sample_rate(), producer, active.clone());
	let stream_failed = Arc::new(AtomicBool::new(false));
	let stream = match config.sample_format() {
		cpal::SampleFormat::F32 => {
			build_raw_input::<f32>(&input, &stream_config, capture, stream_failed.clone())
		}
		cpal::SampleFormat::I16 => {
			build_raw_input::<i16>(&input, &stream_config, capture, stream_failed.clone())
		}
		cpal::SampleFormat::I32 => {
			build_raw_input::<i32>(&input, &stream_config, capture, stream_failed.clone())
		}
		cpal::SampleFormat::U16 => {
			build_raw_input::<u16>(&input, &stream_config, capture, stream_failed.clone())
		}
		_ => Err("Microphone sample format is not supported"),
	}?;
	stream
		.play()
		.map_err(|_| "Could not start microphone; check system microphone permission")?;
	let mut encoder = Encoder::new(OPUS_RATE, Channels::Mono, Application::Voip)
		.map_err(|_| "Opus voice encoder initialization failed")?;
	encoder
		.set_bitrate(Bitrate::Bits(32_000))
		.map_err(|_| "Opus bitrate configuration failed")?;
	encoder
		.set_vbr(true)
		.map_err(|_| "Opus VBR configuration failed")?;
	encoder
		.set_lsb_depth(24)
		.map_err(|_| "Opus depth configuration failed")?;

	let mut muxer = OggOpusMuxer::new();
	let mut peaks: Vec<f32> = Vec::with_capacity(1024);
	let mut packet_buf = [0u8; 1275];

	while !cancel.load(Ordering::Acquire) {
		let mut drained = false;
		while let Ok(frame) = consumer.pop() {
			drained = true;
			let count = frames_recorded.load(Ordering::Acquire);
			if count >= MAX_FRAMES || muxer.bytes.len() + packet_buf.len() + 64 > MAX_ENCODED_BYTES
			{
				reached_limit.store(true, Ordering::Release);
				active.store(false, Ordering::Release);
				break;
			}
			let db = crate::activity::level_db(&frame);
			level_db_encoded.store((db + 100.0).clamp(0.0, 100.0) as u16, Ordering::Relaxed);
			let peak = frame
				.iter()
				.map(|s| s.abs())
				.fold(0.0_f32, f32::max)
				.clamp(0.0, 1.0);
			peaks.push(peak);
			let len = encoder
				.encode_float(&frame, &mut packet_buf)
				.map_err(|_| "Opus voice encoding failed")?;
			muxer.push_packet(&packet_buf[..len]);
			frames_recorded.store(count + 1, Ordering::Release);
		}
		if stream_failed.load(Ordering::Acquire) {
			drop(stream);
			return Err("Microphone disconnected while recording");
		}
		if !active.load(Ordering::Acquire) {
			break;
		}
		if !drained {
			std::thread::sleep(Duration::from_millis(5));
		}
	}

	drop(stream);
	if cancel.load(Ordering::Acquire) {
		return Err("Voice recording cancelled");
	}
	let total_frames = frames_recorded.load(Ordering::Acquire);
	if total_frames < 5 {
		return Err("Recording too short");
	}
	let ogg_opus = muxer.finish();
	if ogg_opus.len() > MAX_ENCODED_BYTES {
		return Err("Voice message exceeded maximum size");
	}
	let duration_secs = (total_frames as f32) * 0.02;
	let waveform = downsample_waveform(&peaks);
	Ok(RecordedVoiceNote {
		ogg_opus,
		duration_secs,
		waveform,
	})
}

fn downsample_waveform(peaks: &[f32]) -> Vec<u8> {
	if peaks.is_empty() {
		return vec![0];
	}
	let count = peaks.len().min(WAVEFORM_SAMPLES);
	let mut out = Vec::with_capacity(count);
	for bucket in 0..count {
		let start = bucket * peaks.len() / count;
		let end = ((bucket + 1) * peaks.len() / count)
			.max(start + 1)
			.min(peaks.len());
		let max_peak = peaks[start..end].iter().copied().fold(0.0_f32, f32::max);
		let amp = (max_peak.sqrt().clamp(0.0, 1.0) * 255.0).round() as u8;
		out.push(amp);
	}
	out
}

struct OggOpusMuxer {
	serial: u32,
	sequence: u32,
	granule: u64,
	bytes: Vec<u8>,
	pending: Vec<Vec<u8>>,
}

impl OggOpusMuxer {
	fn new() -> Self {
		let mut random = [0u8; 4];
		let _ = getrandom::fill(&mut random);
		let mut muxer = Self {
			serial: u32::from_le_bytes(random).max(1),
			sequence: 0,
			granule: 0,
			bytes: Vec::with_capacity(4096),
			pending: Vec::with_capacity(FRAMES_PER_PAGE),
		};
		let head = opus_head();
		muxer.write_page(0x02, 0, std::slice::from_ref(&head));
		let tags = opus_tags();
		muxer.write_page(0x00, 0, std::slice::from_ref(&tags));
		muxer
	}

	fn push_packet(&mut self, packet: &[u8]) {
		self.pending.push(packet.to_vec());
		if self.pending.len() >= FRAMES_PER_PAGE {
			let packets = std::mem::take(&mut self.pending);
			self.granule += (packets.len() as u64) * SAMPLES_PER_FRAME;
			self.write_page(0x00, self.granule, &packets);
		}
	}

	fn finish(mut self) -> Vec<u8> {
		let packets = std::mem::take(&mut self.pending);
		self.granule += (packets.len() as u64) * SAMPLES_PER_FRAME;
		self.write_page(0x04, self.granule, &packets);
		self.bytes
	}

	fn write_page(&mut self, header_type: u8, granule: u64, packets: &[Vec<u8>]) {
		let mut segments = Vec::with_capacity(packets.len() * 2 + 1);
		let mut body_len = 0usize;
		for packet in packets {
			body_len += packet.len();
			let mut rem = packet.len();
			while rem >= 255 {
				segments.push(255u8);
				rem -= 255;
			}
			segments.push(rem as u8);
		}
		if packets.is_empty() {
			segments.push(0);
		}
		let start = self.bytes.len();
		self.bytes.extend_from_slice(b"OggS");
		self.bytes.push(0); // stream structure version
		self.bytes.push(header_type);
		self.bytes.extend_from_slice(&granule.to_le_bytes());
		self.bytes.extend_from_slice(&self.serial.to_le_bytes());
		self.bytes.extend_from_slice(&self.sequence.to_le_bytes());
		self.sequence += 1;
		self.bytes.extend_from_slice(&[0u8; 4]); // CRC placeholder
		self.bytes.push(segments.len() as u8);
		self.bytes.extend_from_slice(&segments);
		let _ = body_len;
		for packet in packets {
			self.bytes.extend_from_slice(packet);
		}
		let crc = ogg_crc(&self.bytes[start..]);
		self.bytes[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
	}
}

fn opus_head() -> Vec<u8> {
	let mut head = Vec::with_capacity(19);
	head.extend_from_slice(b"OpusHead");
	head.push(1); // version
	head.push(1); // mono channels
	head.extend_from_slice(&PRE_SKIP.to_le_bytes());
	head.extend_from_slice(&OPUS_RATE.to_le_bytes());
	head.extend_from_slice(&0i16.to_le_bytes()); // output gain
	head.push(0); // channel mapping family 0
	head
}

fn opus_tags() -> Vec<u8> {
	let vendor = b"Rustcord";
	let mut tags = Vec::with_capacity(16 + vendor.len());
	tags.extend_from_slice(b"OpusTags");
	tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
	tags.extend_from_slice(vendor);
	tags.extend_from_slice(&0u32.to_le_bytes());
	tags
}

fn ogg_crc(data: &[u8]) -> u32 {
	let mut crc = 0u32;
	for &byte in data {
		crc ^= u32::from(byte) << 24;
		for _ in 0..8 {
			crc = if (crc & 0x8000_0000) != 0 {
				(crc << 1) ^ 0x04c1_1db7
			} else {
				crc << 1
			};
		}
	}
	crc
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn muxer_produces_valid_ogg_opus_headers_and_pages() {
		let mut muxer = OggOpusMuxer::new();
		muxer.push_packet(&[0xf8, 0xff, 0xfe]);
		muxer.push_packet(&[0xf8, 0xff, 0xfe]);
		let bytes = muxer.finish();
		assert_eq!(&bytes[..4], b"OggS");
		assert_eq!(bytes[5], 0x02); // BOS
		assert!(bytes.windows(8).any(|w| w == b"OpusHead"));
		assert!(bytes.windows(8).any(|w| w == b"OpusTags"));
		let wf = downsample_waveform(&[0.0, 0.25, 1.0]);
		assert_eq!(wf, vec![0, 128, 255]);
	}
}
