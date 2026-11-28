//! Composer voice message recorder and pre-send waveform preview bar.
use crate::{design, icons};
use egui::RichText;
use std::collections::VecDeque;

const MAX_BARS: usize = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceNotePhase {
	#[default]
	Idle,
	Recording,
	Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceNoteAction {
	Start,
	Stop,
	Cancel,
	TogglePreview,
	Send,
}

#[derive(Default)]
pub struct VoiceNoteUi {
	pub phase: VoiceNotePhase,
	pub elapsed_secs: f32,
	pub level_db: f32,
	pub live_bars: VecDeque<f32>,
	pub duration_secs: f32,
	pub waveform: Vec<u8>,
	pub preview_playing: bool,
	pub preview_progress: f32,
	pub error: Option<&'static str>,
	pub action: Option<VoiceNoteAction>,
	last_bar_sample: f32,
}

impl VoiceNoteUi {
	pub fn is_idle(&self) -> bool {
		self.phase == VoiceNotePhase::Idle
	}

	pub fn reset(&mut self) {
		self.phase = VoiceNotePhase::Idle;
		self.elapsed_secs = 0.0;
		self.level_db = -100.0;
		self.live_bars.clear();
		self.duration_secs = 0.0;
		self.waveform.clear();
		self.preview_playing = false;
		self.preview_progress = 0.0;
		self.error = None;
		self.action = None;
		self.last_bar_sample = 0.0;
	}

	pub fn push_live_level(&mut self, elapsed_secs: f32, level_db: f32) {
		self.elapsed_secs = elapsed_secs;
		self.level_db = level_db;
		if elapsed_secs - self.last_bar_sample >= 0.08 || self.live_bars.is_empty() {
			self.last_bar_sample = elapsed_secs;
			let norm = ((level_db + 65.0) / 65.0).clamp(0.08, 1.0);
			if self.live_bars.len() >= MAX_BARS {
				self.live_bars.pop_front();
			}
			self.live_bars.push_back(norm);
		}
	}

	pub fn show_bar(&mut self, ui: &mut egui::Ui, demo: bool) {
		let colors = design::palette(ui);
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 10.0;
			match self.phase {
				VoiceNotePhase::Idle => {}
				VoiceNotePhase::Recording => {
					ui.ctx()
						.request_repaint_after(std::time::Duration::from_millis(50));
					if icons::button(ui, icons::Icon::Trash, 32.0, "Discard recording").clicked() {
						self.action = Some(VoiceNoteAction::Cancel);
					}
					let (dot_rect, _) =
						ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
					let pulse = if crate::design::reduced_motion(ui.ctx()) {
						1.0
					} else {
						((ui.input(|i| i.time) * 3.2).sin() as f32 * 0.35 + 0.65).clamp(0.25, 1.0)
					};
					ui.painter().circle_filled(
						dot_rect.center(),
						4.5,
						colors.danger.gamma_multiply(pulse),
					);
					ui.label(
						design::semibold(
							ui,
							format!("{} / 2:00", format_time(self.elapsed_secs)),
							13.0,
						)
						.color(colors.text_strong),
					);
					let bar_width = (ui.available_width() - 48.0).max(40.0);
					let (rect, _) =
						ui.allocate_exact_size(egui::vec2(bar_width, 28.0), egui::Sense::hover());
					paint_live_bars(
						ui.painter(),
						rect,
						&self.live_bars,
						colors.accent,
						colors.border,
					);
					if icons::button(ui, icons::Icon::Check, 32.0, "Stop and preview").clicked() {
						self.action = Some(VoiceNoteAction::Stop);
					}
				}
				VoiceNotePhase::Ready => {
					if self.preview_playing {
						ui.ctx()
							.request_repaint_after(std::time::Duration::from_millis(50));
					}
					if icons::button(ui, icons::Icon::Trash, 32.0, "Discard voice message")
						.clicked()
					{
						self.action = Some(VoiceNoteAction::Cancel);
					}
					let (play_rect, play_resp) =
						ui.allocate_exact_size(egui::Vec2::splat(30.0), egui::Sense::click());
					let play_resp = play_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
					let play_label = if self.preview_playing {
						"Pause preview"
					} else {
						"Preview voice message"
					};
					play_resp.widget_info(|| {
						egui::WidgetInfo::labeled(egui::Role::Button, true, play_label)
					});
					let hot = play_resp.hovered() || play_resp.has_focus();
					ui.painter().circle_filled(
						play_rect.center(),
						14.0,
						if hot {
							colors.accent.linear_multiply(1.12)
						} else {
							colors.accent
						},
					);
					if play_resp.has_focus() {
						ui.painter().circle_stroke(
							play_rect.center(),
							16.0,
							egui::Stroke::new(2.0, colors.text_strong),
						);
					}
					if self.preview_playing {
						let bar_w = 3.0;
						let bar_h = 10.0;
						let cy = play_rect.center().y;
						let cx = play_rect.center().x;
						ui.painter().rect_filled(
							egui::Rect::from_center_size(
								egui::pos2(cx - 3.5, cy),
								egui::vec2(bar_w, bar_h),
							),
							1,
							colors.accent_text,
						);
						ui.painter().rect_filled(
							egui::Rect::from_center_size(
								egui::pos2(cx + 3.5, cy),
								egui::vec2(bar_w, bar_h),
							),
							1,
							colors.accent_text,
						);
					} else {
						let c = play_rect.center();
						ui.painter().add(egui::Shape::convex_polygon(
							vec![
								egui::pos2(c.x - 3.5, c.y - 5.5),
								egui::pos2(c.x + 6.0, c.y),
								egui::pos2(c.x - 3.5, c.y + 5.5),
							],
							colors.accent_text,
							egui::Stroke::NONE,
						));
					}
					if play_resp.on_hover_text(play_label).clicked() {
						self.action = Some(VoiceNoteAction::TogglePreview);
					}
					ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
						let send = ui.add_enabled(
							!demo,
							egui::Button::new(design::semibold(ui, "Send", 12.5).color(if demo {
								colors.muted
							} else {
								colors.accent_text
							}))
							.fill(if demo { colors.hover } else { colors.accent })
							.corner_radius(8),
						);
						let send = if demo {
							send.on_disabled_hover_text("Sending is disabled in offline preview")
						} else {
							send.on_hover_text("Send voice message")
						};
						if send.clicked() {
							self.action = Some(VoiceNoteAction::Send);
						}
						ui.label(
							RichText::new(format_time(self.duration_secs))
								.size(12.5)
								.color(colors.muted),
						);
						let bar_width = ui.available_width().max(40.0);
						let (rect, _) = ui
							.allocate_exact_size(egui::vec2(bar_width, 28.0), egui::Sense::hover());
						paint_waveform(
							ui.painter(),
							rect,
							&self.waveform,
							self.preview_progress,
							colors.accent,
							colors.border,
						);
					});
				}
			}
		});
		if let Some(error) = self.error {
			ui.label(RichText::new(error).size(11.5).color(colors.danger));
		}
	}
}

fn format_time(secs: f32) -> String {
	let total = secs.max(0.0).floor() as u32;
	format!("{}:{:02}", total / 60, total % 60)
}

fn paint_live_bars(
	painter: &egui::Painter,
	rect: egui::Rect,
	bars: &VecDeque<f32>,
	active: egui::Color32,
	track: egui::Color32,
) {
	let slots = MAX_BARS;
	let step = rect.width() / slots as f32;
	let bar_w = (step - 2.0).max(2.0);
	let offset = slots.saturating_sub(bars.len());
	for slot in 0..slots {
		let amp = if slot >= offset {
			bars.get(slot - offset).copied().unwrap_or(0.08)
		} else {
			0.08
		};
		let h = (amp * rect.height()).clamp(3.0, rect.height());
		let x = rect.left() + slot as f32 * step;
		let y = rect.center().y - h * 0.5;
		painter.rect_filled(
			egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bar_w, h)),
			bar_w * 0.5,
			if slot >= offset { active } else { track },
		);
	}
}

fn paint_waveform(
	painter: &egui::Painter,
	rect: egui::Rect,
	waveform: &[u8],
	progress: f32,
	played: egui::Color32,
	unplayed: egui::Color32,
) {
	let slots = ((rect.width() / 5.0).floor() as usize).clamp(16, 56);
	let step = rect.width() / slots as f32;
	let bar_w = (step - 2.0).max(2.0);
	for slot in 0..slots {
		let sample = if waveform.is_empty() {
			32
		} else {
			waveform[slot * waveform.len() / slots]
		};
		let amp = (f32::from(sample) / 255.0).clamp(0.1, 1.0);
		let h = (amp * rect.height()).clamp(3.0, rect.height());
		let x = rect.left() + slot as f32 * step;
		let y = rect.center().y - h * 0.5;
		let frac = (slot as f32 + 0.5) / slots as f32;
		painter.rect_filled(
			egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bar_w, h)),
			bar_w * 0.5,
			if frac <= progress { played } else { unplayed },
		);
	}
}
