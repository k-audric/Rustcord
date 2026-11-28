//! Desktop controller for recording, previewing, and staging Ogg/Opus voice messages.
use crate::clip_player::{self, PlaybackHandle};
use client_core::{Command, State};
use discord_api::upload::Source;
use discord_voice::voice_note::{RecordedVoiceNote, RecorderHandle};
use eframe::egui;
use model::Id;
use std::sync::{Arc, atomic::AtomicU64};

#[derive(Default)]
pub struct VoiceNoteHost {
	scope: Option<(u64, Id)>,
	recorder: Option<RecorderHandle>,
	finishing: bool,
	recorded: Option<RecordedVoiceNote>,
	preview: Option<PlaybackHandle>,
	preview_gen: Arc<AtomicU64>,
}

impl VoiceNoteHost {
	pub fn cancel_all(&mut self, ui: &mut ui::VoiceNoteUi) {
		if let Some(recorder) = self.recorder.take() {
			recorder.cancel();
		}
		self.finishing = false;
		if let Some(preview) = self.preview.take() {
			preview.stop();
		}
		self.recorded = None;
		self.scope = None;
		ui.reset();
	}

	pub fn poll(
		&mut self,
		state: &mut State,
		messaging: &mut ui::MessagingUi,
		uploads: &mut crate::uploads::Uploads,
		ctx: &egui::Context,
	) -> Option<Command> {
		let active_scope = state.selected.map(|c| (state.generation, c));
		if !messaging.voice_note.is_idle() && active_scope != self.scope {
			self.cancel_all(&mut messaging.voice_note);
		}
		if let Some(recorder) = &self.recorder {
			if let Some(outcome) = recorder.try_result() {
				self.recorder = None;
				let was_finishing = std::mem::replace(&mut self.finishing, false);
				match outcome {
					Ok(note) => {
						messaging.voice_note.duration_secs = note.duration_secs;
						messaging.voice_note.waveform = note.waveform.clone();
						messaging.voice_note.preview_playing = false;
						messaging.voice_note.preview_progress = 0.0;
						messaging.voice_note.phase = ui::VoiceNotePhase::Ready;
						messaging.voice_note.error = None;
						self.recorded = Some(note);
					}
					Err(err) => {
						self.cancel_all(&mut messaging.voice_note);
						if was_finishing {
							messaging.toasts.push(ui::design::Level::Warning, err);
						} else {
							messaging.voice_note.error = Some(err);
							messaging.toasts.push(ui::design::Level::Error, err);
						}
					}
				}
			} else {
				messaging
					.voice_note
					.push_live_level(recorder.elapsed().as_secs_f32(), recorder.level_db());
				if recorder.is_at_limit() && !self.finishing {
					self.finishing = true;
					recorder.stop_recording();
				}
			}
		}
		if let Some(preview) = &self.preview {
			if preview.is_finished() {
				self.preview = None;
				messaging.voice_note.preview_playing = false;
				messaging.voice_note.preview_progress = 0.0;
			} else {
				messaging.voice_note.preview_playing = true;
				messaging.voice_note.preview_progress = preview.progress();
			}
		}

		let action = messaging.voice_note.action.take()?;
		match action {
			ui::VoiceNoteAction::Start => {
				let (session_gen, channel) = active_scope?;
				if !state.can_send(channel) || !state.can_attach(channel) {
					messaging.voice_note.error = Some("Voice messages are unavailable here");
					return None;
				}
				self.cancel_all(&mut messaging.voice_note);
				let wake_ctx = ctx.clone();
				match RecorderHandle::start(messaging.voice_input.clone(), move || {
					wake_ctx.request_repaint();
				}) {
					Ok(handle) => {
						self.scope = Some((session_gen, channel));
						self.recorder = Some(handle);
						messaging.voice_note.phase = ui::VoiceNotePhase::Recording;
					}
					Err(err) => {
						messaging.voice_note.error = Some(err);
						messaging.toasts.push(ui::design::Level::Error, err);
					}
				}
				None
			}
			ui::VoiceNoteAction::Stop => {
				if let Some(recorder) = &self.recorder {
					self.finishing = true;
					recorder.stop_recording();
					ctx.request_repaint_after(std::time::Duration::from_millis(50));
				} else {
					self.cancel_all(&mut messaging.voice_note);
				}
				None
			}
			ui::VoiceNoteAction::Cancel => {
				self.cancel_all(&mut messaging.voice_note);
				None
			}
			ui::VoiceNoteAction::TogglePreview => {
				if let Some(preview) = self.preview.take() {
					preview.stop();
					messaging.voice_note.preview_playing = false;
					messaging.voice_note.preview_progress = 0.0;
					return None;
				}
				let Some(note) = &self.recorded else {
					return None;
				};
				let volume = f32::from(messaging.voice_gain.output_percent) / 100.0;
				match clip_player::spawn_clip(
					note.ogg_opus.clone(),
					messaging.voice_output.clone(),
					volume,
					self.preview_gen.clone(),
					ctx,
				) {
					Ok(handle) => {
						self.preview = Some(handle);
						messaging.voice_note.preview_playing = true;
						messaging.voice_note.preview_progress = 0.0;
					}
					Err(err) => {
						messaging.voice_note.error = Some(err);
						messaging.toasts.push(ui::design::Level::Error, err);
					}
				}
				None
			}
			ui::VoiceNoteAction::Send => {
				if state.demo {
					messaging.toasts.push(
						ui::design::Level::Info,
						"Voice message sending is disabled in offline preview",
					);
					return None;
				}
				let (session_gen, channel) = self.scope?;
				if Some((session_gen, channel)) != active_scope {
					self.cancel_all(&mut messaging.voice_note);
					return None;
				}
				let Some(note) = self.recorded.take() else {
					self.cancel_all(&mut messaging.voice_note);
					return None;
				};
				if let Some(preview) = self.preview.take() {
					preview.stop();
				}
				let source = match Source::voice_message(
					note.ogg_opus,
					note.duration_secs,
					&note.waveform,
				) {
					Ok(s) => s,
					Err(err) => {
						self.cancel_all(&mut messaging.voice_note);
						messaging.toasts.push(ui::design::Level::Error, err);
						return None;
					}
				};
				if let Err(err) = uploads.stage_voice_note(session_gen, channel, source) {
					messaging.toasts.push(ui::design::Level::Error, err);
					return None;
				}
				let command = state.prepare_image_send(&["voice-message.ogg"]);
				messaging.voice_note.reset();
				self.scope = None;
				if command.is_none() {
					uploads.remove();
					messaging.toasts.push(
						ui::design::Level::Error,
						"Could not send voice message right now",
					);
				}
				command
			}
		}
	}
}
