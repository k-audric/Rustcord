//! Transient notices: one outcome, stated once, that then leaves on its own.
//!
//! A status line has no natural end, so a failed action strands its text in the chrome
//! until something unrelated overwrites it. Every toast here carries a deadline instead,
//! which is the whole point of the type: nothing pushed can outlive it. Hovering holds
//! the deadline open so a notice cannot expire out from under someone reading it.
//!
//! Colours, icons and severities come from [`crate::design`], so a toast and an inline
//! [`crate::design::notice`] read as the same message in two places.
use crate::{design, icons};
use egui::Align2;

/// How long a toast rests on screen once drawn. Problems outlast pleasantries.
fn lifetime(level: design::Level) -> f64 {
	match level {
		design::Level::Info | design::Level::Success => 4.0,
		design::Level::Warning => 6.0,
		design::Level::Error => 7.5,
	}
}
const HUD_LIFETIME: f64 = 1.5;
/// Trailing fade, counted inside the lifetime.
const FADE: f64 = 0.45;
const DISMISS_FADE: f64 = 0.14;
/// Entry fade and slide; a handful of frames, then the toast is a still image again.
const APPEAR: f64 = 0.18;
const SLIDE: f32 = 10.0;
/// Older notices are dropped past this. A stack of toasts is just a status line again.
const MAX: usize = 3;
/// Longest line before the text wraps; shorter notices shrink the card to fit.
const TEXT_WIDTH: f32 = 340.0;
const BADGE: f32 = 24.0;
const RADIUS: u8 = 12;
const GAP: f32 = 8.0;

struct Toast {
	id: u64,
	tag: Option<&'static str>,
	level: design::Level,
	lifetime: f64,
	text: String,
	/// Deadline, set on the first frame this toast is actually drawn so one pushed while
	/// another view is up does not expire unseen.
	deadline: Option<f64>,
	/// First frame drawn, for the entry animation.
	shown: Option<f64>,
	dismissing: bool,
}

#[derive(Default)]
pub struct Toasts {
	items: Vec<Toast>,
	next_id: u64,
}

impl Toasts {
	/// States `text` briefly. Repeating a notice that is still on screen restarts its
	/// deadline rather than stacking a copy, so a repeated failure reads as one event.
	pub fn push(&mut self, level: design::Level, text: impl Into<String>) {
		let text = text.into();
		if let Some(shown) = self
			.items
			.iter_mut()
			.find(|toast| toast.tag.is_none() && toast.level == level && toast.text == text)
		{
			shown.deadline = None;
			shown.dismissing = false;
			return;
		}
		self.items.push(Toast {
			id: self.next_id,
			tag: None,
			level,
			lifetime: lifetime(level),
			text,
			deadline: None,
			shown: None,
			dismissing: false,
		});
		self.next_id += 1;
		if self.items.len() > MAX {
			self.items.remove(0);
		}
	}

	/// Updates a single keyed HUD readout in place so rapid nudges never stack or re-slide.
	pub fn push_hud(&mut self, tag: &'static str, text: impl Into<String>) {
		let text = text.into();
		if let Some(shown) = self.items.iter_mut().find(|toast| toast.tag == Some(tag)) {
			shown.text = text;
			shown.lifetime = HUD_LIFETIME;
			shown.deadline = None;
			shown.dismissing = false;
			return;
		}
		self.items.push(Toast {
			id: self.next_id,
			tag: Some(tag),
			level: design::Level::Info,
			lifetime: HUD_LIFETIME,
			text,
			deadline: None,
			shown: None,
			dismissing: false,
		});
		self.next_id += 1;
		if self.items.len() > MAX {
			self.items.remove(0);
		}
	}
	/// Draws the live toasts stacked under the window chrome. `top` is the inset that
	/// clears whatever the caller draws above them.
	pub fn show(&mut self, ctx: &egui::Context, top: f32) {
		if self.items.is_empty() {
			return;
		}
		let now = ctx.input(|input| input.time);
		let colors = design::palette_for(ctx);
		let shadow = ctx.style_of(ctx.theme()).visuals.window_shadow;
		let mut offset = top;
		// Badge, close button and padding take about 80 points beside the text.
		let text_width = TEXT_WIDTH.min(ctx.content_rect().width() - 96.0).max(120.0);
		let reduced = design::reduced_motion(ctx);
		let instant = reduced || now <= 0.0;
		let mut appearing = false;
		for toast in &mut self.items {
			let deadline = *toast.deadline.get_or_insert(now + toast.lifetime);
			let remaining = deadline - now;
			if remaining <= 0.0 {
				continue;
			}
			let hud = toast.tag.is_some();
			let appear = if instant {
				1.0
			} else {
				let raw = ((now - *toast.shown.get_or_insert(now)) / APPEAR).clamp(0.0, 1.0);
				appearing |= raw < 1.0;
				1.0 - (1.0 - raw as f32).powi(3)
			};
			let slide_offset = if instant { 0.0 } else { SLIDE * (1.0 - appear) };
			let dismiss_drift = if toast.dismissing && !instant {
				let p = (remaining / DISMISS_FADE).clamp(0.0, 1.0) as f32;
				-6.0 * (1.0 - p)
			} else {
				0.0
			};
			let area_id = egui::Id::unique(("toast", toast.id));
			let y_slot = ctx.animate_value_with_time(
				area_id.with("toast-y"),
				offset,
				if instant { 0.0 } else { 0.16 },
			);
			let (tint, icon) = match toast.level {
				design::Level::Info => (colors.accent, icons::Icon::Bell),
				design::Level::Success => (colors.positive, icons::Icon::Check),
				design::Level::Warning => (colors.warning, icons::Icon::ShieldWarning),
				design::Level::Error => (colors.danger, icons::Icon::ShieldWarning),
			};
			let hot_key = area_id.with("toast-hot-state");
			let prev_hot = ctx.data(|d| d.get_temp::<bool>(hot_key).unwrap_or(false));
			let hover_t = ctx.animate_bool_with_time(
				area_id.with("toast-hot"),
				prev_hot,
				if instant {
					0.0
				} else if prev_hot {
					0.06
				} else {
					0.12
				},
			);
			let mut dismissed = false;
			let response = egui::Area::new(area_id)
				.anchor(
					Align2::CENTER_TOP,
					egui::vec2(0.0, y_slot - slide_offset + dismiss_drift),
				)
				.order(egui::Order::Foreground)
				.show(ctx, |ui| {
					let fade = if instant {
						1.0
					} else if toast.dismissing {
						let p = (remaining / DISMISS_FADE).clamp(0.0, 1.0) as f32;
						egui::emath::easing::cubic_out(p) * appear
					} else {
						let p = (remaining / FADE).clamp(0.0, 1.0) as f32;
						(1.0 - (1.0 - p).powi(2)) * appear
					};
					ui.set_opacity(fade);
					let rim = design::hairline(ui)
						.color
						.lerp_to_gamma(tint.gamma_multiply(0.28), hover_t);
					// Severity lives in the badge alone; the card stays the same neutral
					// surface as every other popover, sized to what it says.
					let frame = egui::Frame::new()
						.fill(colors.raised.to_opaque())
						.stroke(egui::Stroke::new(1.0, rim))
						.corner_radius(RADIUS)
						.shadow(shadow)
						.inner_margin(if hud {
							egui::Margin::symmetric(14, 7)
						} else {
							egui::Margin {
								left: 10,
								right: 6,
								top: 8,
								bottom: 8,
							}
						});
					frame.show(ui, |ui| {
						ui.horizontal(|ui| {
							if hud {
								if toast.tag == Some("copied") {
									ui.spacing_mut().item_spacing.x = 6.0;
									let (icon_rect, _) = ui.allocate_exact_size(
										egui::Vec2::splat(14.0),
										egui::Sense::hover(),
									);
									icons::paint(
										ui.painter(),
										icons::Icon::Check,
										icon_rect,
										colors.positive,
									);
								}
								let text = ui.painter().layout_no_wrap(
									toast.text.clone(),
									egui::FontId::new(13.5, design::medium_family(ui.ctx())),
									colors.text_strong,
								);
								ui.add(egui::Label::new(text).selectable(false));
							} else {
								ui.spacing_mut().item_spacing.x = 10.0;
								let (badge, _) = ui.allocate_exact_size(
									egui::Vec2::splat(BADGE),
									egui::Sense::hover(),
								);
								ui.painter().circle_filled(
									badge.center(),
									BADGE / 2.0,
									tint.gamma_multiply(0.16),
								);
								icons::paint(ui.painter(), icon, badge.shrink(5.5), tint);
								let text = ui.painter().layout(
									toast.text.clone(),
									egui::FontId::proportional(13.5),
									colors.text_strong,
									text_width,
								);
								ui.add(egui::Label::new(text).selectable(false));
								ui.spacing_mut().item_spacing.x = 4.0;
								dismissed |= icons::button(
									ui,
									icons::Icon::Close,
									24.0,
									&crate::i18n::translate("toasts-show-dismiss"),
								)
								.clicked();
							}
						});
					});
				})
				.response;
			offset += response.rect.height() + GAP;
			let contains = response.contains_pointer();
			ctx.data_mut(|d| d.insert_temp(hot_key, contains && !toast.dismissing));
			// Pause expiry while hovered unless already dismissed.
			if dismissed && !toast.dismissing {
				if instant {
					toast.deadline = Some(now);
				} else {
					toast.dismissing = true;
					toast.deadline = Some(now + DISMISS_FADE);
				}
			} else if !toast.dismissing && contains {
				let held = remaining.max(FADE + 0.5).min(toast.lifetime);
				toast.deadline = Some(now + held);
			}
		}
		self.items
			.retain(|toast| toast.deadline.is_none_or(|deadline| deadline > now));
		// A resting toast is a still image, so sleep until the soonest fade begins and
		// only then drive frames; repainting for the whole lifetime burns a CPU core to
		// redraw the same pixels. Hovering pushes its deadline out and reschedules here.
		let wake = self
			.items
			.iter()
			.filter_map(|toast| {
				let deadline = toast.deadline?;
				Some(if reduced || toast.dismissing {
					deadline - now
				} else {
					deadline - FADE - now
				})
			})
			.fold(f64::INFINITY, f64::min);
		let active_dismiss = !instant && self.items.iter().any(|toast| toast.dismissing);
		if appearing || active_dismiss || (!reduced && wake <= 0.0) {
			ctx.request_repaint();
		} else if wake.is_finite() && wake > 0.0 {
			ctx.request_repaint_after(std::time::Duration::from_secs_f64(wake));
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn run_toast_frame(
		ctx: &egui::Context,
		toasts: &mut Toasts,
		time: f64,
		events: Vec<egui::Event>,
	) -> Option<egui::Rect> {
		let mut dismiss_rect = None;
		let output = ctx.run_ui(
			egui::RawInput {
				focused: true,
				time: Some(time),
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(1280.0, 720.0),
				)),
				events,
				..Default::default()
			},
			|_| {
				toasts.show(ctx, 8.0);
			},
		);
		let label = crate::i18n::translate("toasts-show-dismiss");
		if let Some(update) = &output.platform_output.accesskit_update {
			for (_, node) in &update.nodes {
				if node.label() == Some(label.as_str())
					&& let Some(bounds) = node.bounds()
				{
					dismiss_rect = Some(egui::Rect::from_min_max(
						egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
						egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
					));
				}
			}
		}
		output.drop_without_applying_deltas();
		dismiss_rect
	}

	fn click_at(ctx: &egui::Context, toasts: &mut Toasts, time: f64, pos: egui::Pos2) {
		run_toast_frame(ctx, toasts, time, vec![egui::Event::PointerMoved(pos)]);
		for pressed in [true, false] {
			run_toast_frame(
				ctx,
				toasts,
				time,
				vec![egui::Event::PointerButton {
					pos,
					button: egui::PointerButton::Primary,
					pressed,
					modifiers: egui::Modifiers::NONE,
				}],
			);
		}
	}

	#[test]
	fn dismiss_click_fades_out_without_hover_extension() {
		let ctx = egui::Context::default();
		ctx.enable_accesskit();
		design::apply(&ctx);
		let mut toasts = Toasts::default();
		toasts.push(design::Level::Info, "Dismissable");
		// First frame runs the Area anchor sizing pass; second frame exposes settled bounds.
		run_toast_frame(&ctx, &mut toasts, 1.0, vec![]);
		let dismiss_rect = run_toast_frame(&ctx, &mut toasts, 1.02, vec![])
			.expect("dismiss button bounds in accesskit update");
		click_at(&ctx, &mut toasts, 1.2, dismiss_rect.center());
		let inside_card = egui::pos2(dismiss_rect.left() - 24.0, dismiss_rect.center().y);
		run_toast_frame(
			&ctx,
			&mut toasts,
			1.25,
			vec![egui::Event::PointerMoved(inside_card)],
		);
		assert_eq!(toasts.items.len(), 1);
		assert!(toasts.items[0].dismissing);
		run_toast_frame(
			&ctx,
			&mut toasts,
			1.30,
			vec![egui::Event::PointerMoved(inside_card)],
		);
		assert_eq!(toasts.items.len(), 1);
		assert_eq!(toasts.items[0].deadline, Some(1.2 + DISMISS_FADE));
		run_toast_frame(
			&ctx,
			&mut toasts,
			1.36,
			vec![egui::Event::PointerMoved(inside_card)],
		);
		assert!(
			toasts.items.is_empty(),
			"hovering a dismissing toast must not hold it past its dismiss fade"
		);
	}

	#[test]
	fn dismiss_click_removes_immediately_under_reduced_motion() {
		let ctx = egui::Context::default();
		ctx.enable_accesskit();
		design::set_reduced_motion(&ctx, true);
		design::apply(&ctx);
		let mut toasts = Toasts::default();
		toasts.push(design::Level::Info, "Instant dismiss");
		run_toast_frame(&ctx, &mut toasts, 1.0, vec![]);
		let dismiss_rect = run_toast_frame(&ctx, &mut toasts, 1.02, vec![])
			.expect("dismiss button bounds in accesskit update");
		click_at(&ctx, &mut toasts, 1.2, dismiss_rect.center());
		assert!(
			toasts.items.is_empty(),
			"reduced motion dismissal must complete without delay"
		);
	}

	#[test]
	fn hud_updates_in_place_without_stacking() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut toasts = Toasts::default();
		toasts.push_hud("zoom", "Zoom · 95%");
		run_toast_frame(&ctx, &mut toasts, 1.0, vec![]);
		assert_eq!(toasts.items.len(), 1);
		let id = toasts.items[0].id;
		let shown = toasts.items[0].shown;
		toasts.push_hud("zoom", "Zoom · 94%");
		run_toast_frame(&ctx, &mut toasts, 2.0, vec![]);
		assert_eq!(toasts.items.len(), 1);
		assert_eq!(toasts.items[0].id, id);
		assert_eq!(toasts.items[0].shown, shown);
		assert_eq!(toasts.items[0].text, "Zoom · 94%");
		assert_eq!(toasts.items[0].deadline, Some(2.0 + HUD_LIFETIME));
	}
}
