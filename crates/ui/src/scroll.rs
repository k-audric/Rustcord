use crate::design;
use egui::{AsIdSalt, IdSalt, Pos2, Rect, ScrollArea, Shape, Stroke, pos2};

#[derive(Clone, Copy, Default)]
struct SmoothWheel {
	remaining: egui::Vec2,
}

fn smooth_wheel_id() -> egui::Id {
	egui::Id::unique("rustcord-smooth-wheel")
}

/// Apply once before rendering the app's scroll areas. Zoom gestures remain unchanged.
pub fn apply_preferences(ctx: &egui::Context, preferences: model::ReadingPreferences) {
	if !preferences.is_valid() {
		return;
	}
	let options = ctx.options(|options| options.input_options);
	let scale = f32::from(preferences.scroll_speed_percent) / 100.0;
	if !preferences.smooth_scrolling {
		ctx.data_mut(|data| {
			data.remove::<SmoothWheel>(smooth_wheel_id());
		});
		ctx.input_mut(|input| {
			let delta =
				instant_wheel_delta(&input.raw.events, options, input.viewport_rect().height());
			input.smooth_scroll_delta = delta * scale;
		});
		return;
	}
	let (point_delta, stepped_delta, dt) = ctx.input(|input| {
		let (point, stepped) =
			split_wheel_deltas(&input.raw.events, options, input.viewport_rect().height());
		(
			point * scale,
			stepped * scale,
			input.stable_dt.clamp(1.0 / 240.0, 0.05),
		)
	});
	let mut wheel = ctx
		.data_mut(|data| data.get_temp::<SmoothWheel>(smooth_wheel_id()))
		.unwrap_or_default();
	if point_delta != egui::Vec2::ZERO {
		// Precision trackpad input drives 1:1 immediately; drop stale wheel glide.
		wheel.remaining = egui::Vec2::ZERO;
	}
	if stepped_delta != egui::Vec2::ZERO {
		if wheel.remaining.x * stepped_delta.x < 0.0 {
			wheel.remaining.x = 0.0;
		}
		if wheel.remaining.y * stepped_delta.y < 0.0 {
			wheel.remaining.y = 0.0;
		}
		wheel.remaining.x = (wheel.remaining.x + stepped_delta.x).clamp(-3200.0, 3200.0);
		wheel.remaining.y = (wheel.remaining.y + stepped_delta.y).clamp(-3200.0, 3200.0);
	}
	let factor = 1.0 - (-dt / 0.085_f32).exp();
	let mut step = wheel.remaining * factor;
	wheel.remaining -= step;
	if wheel.remaining.length() < 0.35 {
		step += wheel.remaining;
		wheel.remaining = egui::Vec2::ZERO;
	}
	let keep_gliding = wheel.remaining != egui::Vec2::ZERO;
	ctx.data_mut(|data| {
		data.insert_temp(smooth_wheel_id(), wheel);
	});
	if keep_gliding {
		ctx.request_repaint();
	}
	ctx.input_mut(|input| {
		input.smooth_scroll_delta = point_delta + step;
	});
}

fn split_wheel_deltas(
	events: &[egui::Event],
	options: egui::InputOptions,
	page_height: f32,
) -> (egui::Vec2, egui::Vec2) {
	let mut point_delta = egui::Vec2::ZERO;
	let mut stepped_delta = egui::Vec2::ZERO;
	for event in events {
		let egui::Event::MouseWheel {
			unit,
			delta,
			phase,
			modifiers,
			..
		} = event
		else {
			continue;
		};
		if *phase != egui::TouchPhase::Move || modifiers.matches_any(options.zoom_modifier) {
			continue;
		}
		let mut converted = match unit {
			egui::MouseWheelUnit::Point => *delta,
			egui::MouseWheelUnit::Line => options.line_scroll_speed * *delta,
			egui::MouseWheelUnit::Page => page_height * *delta,
		};
		let horizontal = modifiers.matches_any(options.horizontal_scroll_modifier);
		let vertical = modifiers.matches_any(options.vertical_scroll_modifier);
		if horizontal && !vertical {
			converted = egui::vec2(converted.x + converted.y, 0.0);
		}
		if !horizontal && vertical {
			converted = egui::vec2(0.0, converted.x + converted.y);
		}
		match unit {
			egui::MouseWheelUnit::Point => point_delta += converted,
			egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => stepped_delta += converted,
		}
	}
	(point_delta, stepped_delta)
}

pub(super) fn instant_wheel_delta(
	events: &[egui::Event],
	options: egui::InputOptions,
	page_height: f32,
) -> egui::Vec2 {
	let (point, stepped) = split_wheel_deltas(events, options, page_height);
	point + stepped
}
/// Chromium / Discord default: 3 wheel lines times 40 px. winit reports one notch as `LineDelta` 1.0.
pub const DISCORD_LINE_SCROLL_SPEED: f32 = 120.0;

/// Chromium's middle-click autoscroll shape (`autoscroll_controller.cc`): a dead zone, then
/// the full distance from the origin raised to a power. The dead zone is a gate, not subtracted.
pub const DEAD_ZONE: f32 = 15.0;
const CURVE: f32 = 2.2;
const GAIN: f32 = 0.11;
const CEILING: f32 = 48_000.0;

/// The middle button over one frame, delivered outside egui's pointer state.
///
/// egui starts a text selection on `any_pressed()` while a selectable label is hovered, and
/// keeps extending it while any button is down. Middle counts. The window layer never gives
/// egui the button; it arrives here instead.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Middle {
	/// Position of the frame's first press, if it pressed.
	pub pressed: Option<Pos2>,
	/// Down at the end of the frame.
	pub down: bool,
}

/// Mouse 4 / mouse 5 edge presses for this frame, delivered outside egui's pointer state.
///
/// Label selection uses `any_pressed()`, so these buttons must not enter egui.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct SidePress {
	pub back: bool,
	pub forward: bool,
}

#[derive(Clone, Copy, Default)]
enum Drive {
	#[default]
	Idle,
	Driving {
		aim: Aim,
		hold: Hold,
	},
}

#[derive(Clone, Copy)]
struct Aim {
	origin: Pos2,
	cursor: Pos2,
	target: egui::Id,
}

#[derive(Clone, Copy)]
enum Hold {
	Button { wandered: bool },
	Latched,
}

#[derive(Default)]
pub struct Session {
	drive: Drive,
	middle: Middle,
	frame: Option<u64>,
	bound: bool,
	last_offset: Option<(egui::Id, f32)>,
	ignore_press: bool,
}

/// Scroll speed in points per second for a cursor `offset` points from the drive origin.
/// Signed like `offset`. Dead zone is a gate, not subtracted.
pub fn speed(offset: f32) -> f32 {
	let distance = offset.abs();
	if distance <= DEAD_ZONE {
		return 0.0;
	}
	offset.signum() * (GAIN * distance.powf(CURVE)).min(CEILING)
}

impl Session {
	/// Feed the frame's middle button before any `bind`/`attach`. Never fed means never pressed.
	pub fn middle(&mut self, middle: Middle) {
		self.middle = middle;
	}

	/// True while a drive needs the cursor position, including outside the window.
	pub fn tracking(&self) -> bool {
		matches!(self.drive, Drive::Driving { .. })
	}

	pub fn holding(&self) -> bool {
		!matches!(self.drive, Drive::Idle)
	}

	pub fn bind(&mut self, ui: &egui::Ui, target: egui::Id, area: Rect) -> f32 {
		let frame = ui.ctx().cumulative_frame_nr();
		if self.frame != Some(frame) {
			self.frame = Some(frame);
			self.bound = false;
			self.ignore_press = self.step(ui);
		}
		if !self.ignore_press {
			self.try_start(ui, target, area);
		}
		match self.drive {
			Drive::Driving { aim, .. } if aim.target == target => {
				self.bound = true;
				let dt = ui.input(|input| input.stable_dt).min(0.05);
				-speed(aim.cursor.y - aim.origin.y) * dt
			}
			_ => 0.0,
		}
	}

	pub fn attach(
		&mut self,
		ui: &egui::Ui,
		salt: impl AsIdSalt + Copy,
		builder: ScrollArea,
	) -> ScrollArea {
		let builder = builder.id_salt(salt);
		let target = ui.make_persistent_id(IdSalt::new(salt));
		let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
		let delta = self.bind(ui, target, area);
		if delta == 0.0 {
			if !self.holding() {
				self.last_offset = None;
			}
			return builder;
		}
		let Some(state) = egui::scroll_area::State::load(ui.ctx(), target) else {
			return builder;
		};
		let next = (state.clamped_offset().y - delta).max(0.0);
		if (next - state.clamped_offset().y).abs() < f32::EPSILON {
			return builder;
		}
		if let Some((id, last)) = self.last_offset
			&& id == target
			&& clamped_away(last, state.clamped_offset().y, next)
		{
			return builder;
		}
		self.last_offset = Some((target, next));
		ui.ctx().request_repaint();
		builder.vertical_scroll_offset(next)
	}

	pub fn paint(&self, ctx: &egui::Context) {
		let origin = match self.drive {
			Drive::Driving { aim, .. } => aim.origin,
			Drive::Idle => return,
		};
		let colors = design::palette_for(ctx);
		let painter = ctx.layer_painter(egui::LayerId::new(
			egui::Order::Foreground,
			egui::Id::unique("rustcord-autoscroll"),
		));
		painter.circle_filled(origin, 12.0, colors.raised);
		painter.circle_stroke(origin, 12.0, Stroke::new(1.0, colors.muted));
		let tip = 3.6;
		let gap = 1.6;
		painter.add(Shape::convex_polygon(
			vec![
				pos2(origin.x, origin.y - gap - tip),
				pos2(origin.x - tip, origin.y - gap),
				pos2(origin.x + tip, origin.y - gap),
			],
			colors.text,
			Stroke::NONE,
		));
		painter.add(Shape::convex_polygon(
			vec![
				pos2(origin.x, origin.y + gap + tip),
				pos2(origin.x - tip, origin.y + gap),
				pos2(origin.x + tip, origin.y + gap),
			],
			colors.text,
			Stroke::NONE,
		));
		ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
	}

	pub fn clear_if_unbound(&mut self, ctx: &egui::Context) {
		if self.frame != Some(ctx.cumulative_frame_nr()) || !self.bound {
			self.drive = Drive::Idle;
			self.last_offset = None;
		}
	}

	fn step(&mut self, ui: &egui::Ui) -> bool {
		let Drive::Driving { mut aim, hold } = self.drive else {
			return false;
		};
		let middle = std::mem::take(&mut self.middle);
		let (focused, egui_pressed, escape, wheel, hover) = ui.input(|input| {
			(
				input.focused,
				input.pointer.any_pressed(),
				input.key_pressed(egui::Key::Escape),
				input.smooth_scroll_delta() != egui::Vec2::ZERO,
				input.pointer.hover_pos(),
			)
		});
		aim.cursor = hover.unwrap_or(aim.cursor);

		if !focused || escape || wheel || egui_pressed {
			self.idle();
			return egui_pressed;
		}
		match hold {
			Hold::Button { wandered } => {
				let wandered = wandered || (aim.cursor.y - aim.origin.y).abs() > DEAD_ZONE;
				if middle.down {
					self.drive = Drive::Driving {
						aim,
						hold: Hold::Button { wandered },
					};
				} else if wandered {
					self.idle();
				} else {
					self.drive = Drive::Driving {
						aim,
						hold: Hold::Latched,
					};
				}
			}
			Hold::Latched => {
				if middle.pressed.is_some() {
					self.idle();
					return true;
				}
				self.drive = Drive::Driving {
					aim,
					hold: Hold::Latched,
				};
			}
		}
		false
	}

	fn idle(&mut self) {
		self.drive = Drive::Idle;
		self.last_offset = None;
	}

	fn try_start(&mut self, ui: &egui::Ui, target: egui::Id, area: Rect) {
		if !matches!(self.drive, Drive::Idle) {
			return;
		}
		let Some(pos) = self.middle.pressed.filter(|pos| area.contains(*pos)) else {
			return;
		};
		if ui.input(|input| input.pointer.any_down()) {
			return;
		}
		self.drive = Drive::Driving {
			aim: Aim {
				origin: pos,
				cursor: pos,
				target,
			},
			hold: Hold::Button { wandered: false },
		};
		self.bound = true;
	}
}

fn clamped_away(requested: f32, current: f32, next: f32) -> bool {
	(requested - current).abs() > 0.5 && (next - current).signum() == (requested - current).signum()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn step_frame(
		ctx: &egui::Context,
		time: f64,
		events: Vec<egui::Event>,
		preferences: model::ReadingPreferences,
	) -> egui::Vec2 {
		let mut delivered = egui::Vec2::ZERO;
		ctx.run_ui(
			egui::RawInput {
				time: Some(time),
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(800.0, 600.0),
				)),
				events,
				..Default::default()
			},
			|ui| {
				apply_preferences(ui.ctx(), preferences);
				delivered = ui.ctx().input(|input| input.smooth_scroll_delta);
			},
		)
		.drop_without_applying_deltas();
		delivered
	}

	fn notch_event(lines: f32) -> egui::Event {
		egui::Event::MouseWheel {
			unit: egui::MouseWheelUnit::Line,
			delta: egui::vec2(0.0, lines),
			modifiers: egui::Modifiers::NONE,
			phase: egui::TouchPhase::Move,
			source: egui::MouseWheelSource::Unknown,
		}
	}

	#[test]
	fn smooth_wheel_glides_and_preserves_total_notch_distance() {
		let ctx = egui::Context::default();
		ctx.options_mut(|o| o.input_options.line_scroll_speed = DISCORD_LINE_SCROLL_SPEED);
		let prefs = model::ReadingPreferences {
			smooth_scrolling: true,
			scroll_speed_percent: 100,
			..Default::default()
		};
		let _ = step_frame(&ctx, 0.0, vec![], prefs);
		let first = step_frame(&ctx, 1.0 / 60.0, vec![notch_event(1.0)], prefs).y;
		assert!(first > 0.0 && first < DISCORD_LINE_SCROLL_SPEED);
		let mut total = first;
		for frame in 2..=60 {
			total += step_frame(&ctx, f64::from(frame) / 60.0, vec![], prefs).y;
		}
		assert!(
			(total - DISCORD_LINE_SCROLL_SPEED).abs() < 0.01,
			"expected total glide {DISCORD_LINE_SCROLL_SPEED}, got {total}"
		);
	}

	#[test]
	fn reversing_or_disabling_smooth_scroll_cancels_stale_glide() {
		let ctx = egui::Context::default();
		ctx.options_mut(|o| o.input_options.line_scroll_speed = DISCORD_LINE_SCROLL_SPEED);
		let smooth = model::ReadingPreferences {
			smooth_scrolling: true,
			scroll_speed_percent: 100,
			..Default::default()
		};
		let instant = model::ReadingPreferences {
			smooth_scrolling: false,
			scroll_speed_percent: 100,
			..Default::default()
		};
		let _ = step_frame(&ctx, 0.0, vec![], smooth);
		let _ = step_frame(&ctx, 1.0 / 60.0, vec![notch_event(1.0)], smooth);
		let reversed = step_frame(&ctx, 2.0 / 60.0, vec![notch_event(-1.0)], smooth).y;
		assert!(reversed < 0.0);
		let off = step_frame(&ctx, 3.0 / 60.0, vec![notch_event(1.0)], instant).y;
		assert_eq!(off, DISCORD_LINE_SCROLL_SPEED);
		assert_eq!(
			step_frame(&ctx, 4.0 / 60.0, vec![], smooth),
			egui::Vec2::ZERO
		);
	}
}
