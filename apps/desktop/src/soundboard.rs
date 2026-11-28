//! Bounded Soundboard audio cache & playback worker (CDN fetch + shared CPAL playback).
use crate::clip_player::{self, PlaybackHandle};
use client_core::State;
use eframe::egui;
use model::Id;
use std::{
	collections::VecDeque,
	sync::{
		Arc,
		atomic::AtomicU64,
		mpsc::{self, Receiver, Sender},
	},
	time::Duration,
};
use url::Url;

const MAX_CLIPS: usize = 16;
const MAX_CLIP_BYTES: usize = 512 * 1024;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;

type ClipFetch = (Id, f32, Result<Vec<u8>, &'static str>);

pub struct SoundboardHost {
	cache: VecDeque<(Id, Vec<u8>)>,
	cache_bytes: usize,
	client: Option<wreq::Client>,
	tx: Sender<ClipFetch>,
	rx: Receiver<ClipFetch>,
	in_flight: Vec<Id>,
	playback: Option<PlaybackHandle>,
	play_gen: Arc<AtomicU64>,
}

impl Default for SoundboardHost {
	fn default() -> Self {
		let (tx, rx) = mpsc::channel();
		Self {
			cache: VecDeque::new(),
			cache_bytes: 0,
			client: None,
			tx,
			rx,
			in_flight: Vec::new(),
			playback: None,
			play_gen: Arc::new(AtomicU64::new(0)),
		}
	}
}

impl SoundboardHost {
	pub fn poll(
		&mut self,
		state: &mut State,
		messaging: &mut ui::MessagingUi,
		runtime: &tokio::runtime::Handle,
		ctx: &egui::Context,
	) {
		while let Ok((id, gain, result)) = self.rx.try_recv() {
			self.in_flight.retain(|pending| *pending != id);
			if let Ok(bytes) = result {
				self.insert_cache(id, bytes.clone());
				self.play_bytes(bytes, messaging.voice_output.clone(), gain, ctx);
			}
		}

		let sb_scale = f32::from(messaging.soundboard_volume()) / 100.0;
		if let Some((sound_id, clip_vol)) = messaging.soundboard_preview_request.take() {
			let gain = (clip_vol * sb_scale).clamp(0.0, 2.0);
			if gain > 0.0 {
				if state.demo {
					self.play_bytes(
						synthetic_chime_wav(sound_id),
						messaging.voice_output.clone(),
						gain,
						ctx,
					);
				} else {
					self.trigger_sound(
						sound_id,
						gain,
						messaging.voice_output.clone(),
						runtime,
						ctx,
					);
				}
			}
		}

		while let Some((channel, _user, sound_id, clip_vol)) = state.take_soundboard_effect() {
			let same_call = state
				.voice
				.active
				.as_ref()
				.is_some_and(|call| call.channel == channel);
			if !same_call || messaging.voice_deafened || messaging.soundboard_muted {
				continue;
			}
			let gain = (clip_vol * sb_scale).clamp(0.0, 2.0);
			if gain > 0.0 {
				self.trigger_sound(sound_id, gain, messaging.voice_output.clone(), runtime, ctx);
			}
		}
	}

	fn insert_cache(&mut self, id: Id, bytes: Vec<u8>) {
		if bytes.len() > MAX_CLIP_BYTES {
			return;
		}
		if let Some(pos) = self.cache.iter().position(|(cached, _)| *cached == id)
			&& let Some((_, old)) = self.cache.remove(pos)
		{
			self.cache_bytes = self.cache_bytes.saturating_sub(old.len());
		}
		while (self.cache.len() >= MAX_CLIPS || self.cache_bytes + bytes.len() > MAX_CACHE_BYTES)
			&& let Some((_, evicted)) = self.cache.pop_front()
		{
			self.cache_bytes = self.cache_bytes.saturating_sub(evicted.len());
		}
		self.cache_bytes += bytes.len();
		self.cache.push_back((id, bytes));
	}

	fn play_bytes(
		&mut self,
		bytes: Vec<u8>,
		output_device: Option<String>,
		gain: f32,
		ctx: &egui::Context,
	) {
		if let Some(old) = self.playback.take() {
			old.stop();
		}
		if let Ok(handle) =
			clip_player::spawn_clip(bytes, output_device, gain, self.play_gen.clone(), ctx)
		{
			self.playback = Some(handle);
		}
	}

	fn trigger_sound(
		&mut self,
		sound_id: Id,
		gain: f32,
		output_device: Option<String>,
		runtime: &tokio::runtime::Handle,
		ctx: &egui::Context,
	) {
		if sound_id.0 == 0 {
			return;
		}
		if let Some(pos) = self.cache.iter().position(|(id, _)| *id == sound_id) {
			let bytes = self.cache[pos].1.clone();
			self.play_bytes(bytes, output_device, gain, ctx);
			return;
		}
		if self.in_flight.contains(&sound_id) || self.in_flight.len() >= 4 {
			return;
		}
		let Some(url) = soundboard_cdn_url(sound_id) else {
			return;
		};
		let client = match &self.client {
			Some(c) => c.clone(),
			None => {
				let Ok(built) = discord_api::browser_transport(wreq::Client::builder())
					.redirect(wreq::redirect::Policy::none())
					.retry(wreq::retry::Policy::never())
					.no_proxy()
					.connect_timeout(Duration::from_secs(5))
					.read_timeout(Duration::from_secs(10))
					.timeout(Duration::from_secs(15))
					.build()
				else {
					return;
				};
				self.client = Some(built.clone());
				built
			}
		};
		self.in_flight.push(sound_id);
		let tx = self.tx.clone();
		let wake = ctx.clone();
		runtime.spawn(async move {
			let res = fetch_sound_bytes(&client, url).await;
			let _ = tx.send((sound_id, gain, res));
			wake.request_repaint();
		});
	}
}

fn soundboard_cdn_url(id: Id) -> Option<Url> {
	let url = Url::parse(&format!(
		"https://cdn.discordapp.com/soundboard-sounds/{id}"
	))
	.ok()?;
	(url.scheme() == "https" && url.host_str() == Some("cdn.discordapp.com")).then_some(url)
}

async fn fetch_sound_bytes(client: &wreq::Client, url: Url) -> Result<Vec<u8>, &'static str> {
	use futures_util::StreamExt;
	let resp = client
		.get(url.as_str())
		.send()
		.await
		.map_err(|_| "Soundboard download failed")?;
	if !resp.status().is_success() {
		return Err("Soundboard clip unavailable");
	}
	if resp
		.content_length()
		.is_some_and(|n| n > MAX_CLIP_BYTES as u64)
	{
		return Err("Soundboard clip exceeded limit");
	}
	let mut buf = Vec::new();
	let mut stream = std::pin::pin!(resp.bytes_stream());
	while let Some(chunk) = stream
		.next()
		.await
		.transpose()
		.map_err(|_| "Soundboard read failed")?
	{
		if buf.len() + chunk.len() > MAX_CLIP_BYTES {
			return Err("Soundboard clip exceeded limit");
		}
		buf.extend_from_slice(&chunk);
	}
	Ok(buf)
}

/// Generates a short soft two-tone WAV in memory for offline preview mode.
fn synthetic_chime_wav(id: Id) -> Vec<u8> {
	let rate = 48_000u32;
	let samples = 7_200usize; // 150 ms
	let base_hz = 440.0 + f32::from((id.0 % 7) as u16) * 55.0;
	let data_bytes = (samples * 2) as u32;
	let mut out = Vec::with_capacity(44 + data_bytes as usize);
	out.extend_from_slice(b"RIFF");
	out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
	out.extend_from_slice(b"WAVEfmt ");
	out.extend_from_slice(&16u32.to_le_bytes());
	out.extend_from_slice(&1u16.to_le_bytes()); // PCM
	out.extend_from_slice(&1u16.to_le_bytes()); // mono
	out.extend_from_slice(&rate.to_le_bytes());
	out.extend_from_slice(&(rate * 2).to_le_bytes());
	out.extend_from_slice(&2u16.to_le_bytes());
	out.extend_from_slice(&16u16.to_le_bytes());
	out.extend_from_slice(b"data");
	out.extend_from_slice(&data_bytes.to_le_bytes());
	for i in 0..samples {
		let t = i as f32 / rate as f32;
		let env = (1.0 - (i as f32 / samples as f32)).powi(2);
		let s = ((t * base_hz * std::f32::consts::TAU).sin() * 0.25 * env).clamp(-1.0, 1.0);
		out.extend_from_slice(&((s * 32767.0) as i16).to_le_bytes());
	}
	out
}
