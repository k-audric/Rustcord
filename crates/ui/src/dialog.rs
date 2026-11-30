//! Shared modal chrome.
//!
//! Every dialog in the app — confirmations, channel editors, invite pickers, the settings
//! shells — uses the same surface, header, section padding, footer strip and action buttons
//! from this module. Colours and type come from [`crate::design`]; nothing here introduces a
//! second theme.
//!
//! ```ignore
//! let response = dialog::Dialog::new("delete-channel", &crate::i18n::translate("dialog-module-delete-channel"))
//!     .danger()
//!     .show(ctx, |d| {
//!         d.content(|ui| { ui.label(&crate::i18n::translate("dialog-module-this-cannot-be-undone")); });
//!         d.footer(|ui| {
//!             confirmed = dialog::action(ui, "dialog-module-delete", dialog::Action::Danger).clicked();
//!             cancelled = dialog::action(ui, "dialog-module-cancel", dialog::Action::Neutral).clicked();
//!         });
//!     });
//! ```
use crate::{design, icons};
use egui::{Color32, RichText, Stroke};

// Dialog-flavoured names for the shared primitives, so call sites read as dialog chrome.
pub use crate::design::{ButtonKind as Action, button as action};
pub use crate::design::{Level, hint, input, label, notice};

/// Corner radius of a dialog surface.
pub const RADIUS: u8 = 14;
/// Horizontal padding of dialog content. The footer strip bleeds back over it.
pub const PAD: f32 = 22.0;

/// Whether a dialog's confirming action is destructive.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tone {
	#[default]
	Neutral,
	Danger,
}

/// Elevated dialog frame with no inner margin so the footer can span edge-to-edge.
pub fn frame(ctx: &egui::Context) -> egui::Frame {
	let colors = design::palette_for(ctx);
	let dark = design::effective_dark(ctx.theme() == egui::Theme::Dark);
	let fill = if dark {
		design::mix(colors.chat, colors.raised, 0.22).to_opaque()
	} else {
		colors.chat.to_opaque()
	};
	let rim = if dark {
		Color32::from_white_alpha(24)
	} else {
		design::hairline_color(false)
	};
	egui::Frame::new()
		.fill(fill)
		.stroke(Stroke::new(1.0, rim))
		.corner_radius(RADIUS)
		.shadow(egui::epaint::Shadow {
			offset: [0, 18],
			blur: 48,
			spread: 0,
			color: Color32::from_black_alpha(if dark { 155 } else { 55 }),
		})
		.inner_margin(0)
}

/// Backdrop that dims the app behind a dialog.
pub fn backdrop(ctx: &egui::Context) -> Color32 {
	let dark = design::effective_dark(ctx.theme() == egui::Theme::Dark);
	Color32::from_black_alpha(if dark { 165 } else { 95 })
}

pub fn backdrop_faded(ctx: &egui::Context, alpha: f32) -> Color32 {
	backdrop(ctx).gamma_multiply(alpha)
}

/// A modal dialog with the shared header, body and footer chrome.
pub struct Dialog {
	id: egui::Id,
	title: String,
	subtitle: Option<String>,
	tone: Tone,
	icon: Option<icons::Icon>,
	width: f32,
}

/// Outcome of [`Dialog::show`].
pub struct Response<R> {
	pub inner: R,
	/// The close button, the Escape key or a backdrop click asked to dismiss the dialog.
	pub close: bool,
}

impl Dialog {
	/// `id` only needs to be unique among dialogs; `title` is the header text.
	pub fn new(id: impl std::hash::Hash + std::fmt::Debug, title: impl Into<String>) -> Self {
		Self {
			id: egui::Id::unique(id),
			title: title.into(),
			subtitle: None,
			tone: Tone::Neutral,
			icon: None,
			width: 440.0,
		}
	}
	/// Supporting line under the title. Keep it to one sentence.
	pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
		self.subtitle = Some(subtitle.into());
		self
	}
	/// Muted glyph shown before the title, naming what the dialog is about.
	pub fn icon(mut self, icon: icons::Icon) -> Self {
		self.icon = Some(icon);
		self
	}
	/// Marks the dialog destructive: the header gains a tinted warning glyph.
	pub fn danger(mut self) -> Self {
		self.tone = Tone::Danger;
		self
	}
	/// Preferred width; always clamped to the viewport.
	pub fn width(mut self, width: f32) -> Self {
		self.width = width;
		self
	}
	pub fn show<R>(self, ctx: &egui::Context, add: impl FnOnce(&mut Body<'_>) -> R) -> Response<R> {
		self.show_inner(ctx, None::<fn(&mut egui::Ui)>, add)
	}
	/// Uses the title row for compact search or action controls.
	pub fn show_with_toolbar<R>(
		self,
		ctx: &egui::Context,
		add: impl FnOnce(&mut Body<'_>) -> R,
		toolbar: impl FnOnce(&mut egui::Ui),
	) -> Response<R> {
		self.show_inner(ctx, Some(toolbar), add)
	}
	fn show_inner<R, T>(
		self,
		ctx: &egui::Context,
		toolbar: Option<T>,
		add: impl FnOnce(&mut Body<'_>) -> R,
	) -> Response<R>
	where
		T: FnOnce(&mut egui::Ui),
	{
		let Self {
			id,
			title,
			subtitle,
			tone,
			icon,
			width,
		} = self;
		let available = ctx.content_rect().size();
		let width = width.min(available.x - 32.0).max(200.0);
		let mut close = false;
		let mut toolbar = toolbar;
		let motion = design::modal_motion(ctx, id);
		let modal = egui::Modal::new(id)
			.backdrop_color(backdrop_faded(ctx, motion.eased))
			.frame(design::fade_frame(frame(ctx), motion.opacity))
			.show(ctx, |ui| {
				ui.multiply_opacity(motion.opacity);
				ui.set_width(width);
				ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
				ui.spacing_mut().item_spacing.y = 8.0;
				close |= if let Some(toolbar) = toolbar.take() {
					toolbar_header(ui, &title, tone, icon, toolbar)
				} else {
					header(ui, &title, subtitle.as_deref(), tone, icon)
				};
				let mut body = Body {
					ui,
					available_height: available.y,
					footer_drawn: false,
				};
				let inner = add(&mut body);
				if !body.footer_drawn {
					body.ui.add_space(PAD);
				}
				inner
			});
		design::apply_modal_transform(ctx, modal.response.layer_id, modal.response.rect, motion);
		// A centred modal positions itself from the previous pass's size, so the first pass
		// after opening would paint the dialog off-centre. Re-run instead of showing the jump.
		let size = modal.response.rect.size();
		let key = id.with("dialog-size");
		let settled = ctx
			.data(|data| data.get_temp::<egui::Vec2>(key))
			.is_some_and(|previous| (previous - size).length() < 0.5);
		if !settled {
			ctx.data_mut(|data| data.insert_temp(key, size));
			if !ctx.will_discard() {
				ctx.request_discard("dialog layout settling");
			}
		}
		let close = close || modal.should_close();
		Response {
			inner: modal.inner,
			close,
		}
	}
}

/// Cursor inside an open [`Dialog`]: content sections first, then at most one footer.
pub struct Body<'a> {
	ui: &'a mut egui::Ui,
	available_height: f32,
	footer_drawn: bool,
}

impl Body<'_> {
	pub fn available_height(&self) -> f32 {
		self.available_height
	}
	/// Padded content block. Call once per logical section.
	pub fn content<R>(&mut self, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
		egui::Frame::new()
			.inner_margin(egui::Margin {
				left: PAD as i8,
				right: PAD as i8,
				top: 0,
				bottom: 0,
			})
			.show(self.ui, |ui| {
				ui.set_width(ui.available_width());
				add(ui)
			})
			.inner
	}
	/// The most [`Self::scroll`] shows before it scrolls, given the same `reserved` space.
	pub fn scroll_height(&self, reserved: f32) -> f32 {
		(self.available_height - reserved).clamp(120.0, 620.0)
	}
	/// Padded content that scrolls once it outgrows the viewport. `reserved` is the vertical
	/// space the header and footer need.
	pub fn scroll<R>(&mut self, reserved: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
		let max = self.scroll_height(reserved);
		self.content(|ui| {
			egui::ScrollArea::vertical()
				.max_height(max)
				.auto_shrink([false, true])
				.animated(false)
				.show(ui, |ui| {
					const BODY_SCROLL_GUTTER: f32 = 12.0;
					let layout = *ui.layout();
					design::scroll_gutter(
						ui,
						"dialog-scroll-body",
						BODY_SCROLL_GUTTER,
						80.0,
						layout,
						add,
					)
				})
				.inner
		})
	}
	/// Full-bleed action strip pinned under the content. Add the confirming action first: the
	/// strip lays its children out from the right edge.
	pub fn footer<R>(&mut self, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
		self.footer_drawn = true;
		let colors = design::palette(self.ui);
		self.ui.add_space(PAD - 8.0);
		let footer = egui::Frame::new()
			.fill(colors.sidebar.to_opaque())
			.stroke(Stroke::NONE)
			.corner_radius(egui::CornerRadius {
				nw: 0,
				ne: 0,
				sw: RADIUS,
				se: RADIUS,
			})
			.inner_margin(egui::Margin {
				left: PAD as i8,
				right: PAD as i8,
				top: 14,
				bottom: 14,
			})
			.show(self.ui, |ui| {
				ui.set_width(ui.available_width());
				ui.spacing_mut().item_spacing.x = 10.0;
				// A right-to-left row with centred children fills all the height it is offered.
				// Inside a modal that is the previous frame's size, so a plain `with_layout`
				// made the strip keep the height of the tallest page shown so far. Offer one
				// button row instead; taller children still grow it.
				let size = egui::vec2(ui.available_width(), design::BUTTON_HEIGHT);
				ui.allocate_ui_with_layout(
					size,
					egui::Layout::right_to_left(egui::Align::Center),
					add,
				)
				.inner
			});
		self.ui.painter().hline(
			footer.response.rect.x_range(),
			footer.response.rect.top(),
			design::hairline(self.ui),
		);
		footer.inner
	}
}

/// Where a [`SettingsShell`] asks its caller to draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShellRegion {
	/// The page list. `compact` when the window is too narrow for a sidebar: draw the pages
	/// inline above the body instead.
	Navigation { compact: bool },
	/// Unsaved-change bars pinned under the page. Requested only while
	/// [`SettingsShell::save_bar`] is on; frame each bar with [`save_bar_frame`].
	SaveBar,
	/// The selected page. Use [`settings_page`] unless the page scrolls itself.
	Body,
}

/// Full-window settings layer shared by server and channel settings: a sidebar of pages, the
/// round ESC close control, the page body and a Discord-style floating save bar. Its size
/// depends only on the viewport, so switching pages never resizes it.
pub struct SettingsShell {
	id: egui::Id,
	save_bar: bool,
}

impl SettingsShell {
	pub fn new(id: impl std::hash::Hash + std::fmt::Debug) -> Self {
		Self {
			id: egui::Id::unique(id),
			save_bar: false,
		}
	}
	/// Show the save bar region under the page this frame.
	pub fn save_bar(mut self, visible: bool) -> Self {
		self.save_bar = visible;
		self
	}
	/// Draws the layer, calling `add` once per region. Returns whether the close control, the
	/// Escape key or a backdrop click asked to dismiss it.
	pub fn show(
		self,
		ctx: &egui::Context,
		mut add: impl FnMut(&mut egui::Ui, ShellRegion),
	) -> bool {
		let Self { id, save_bar } = self;
		let colors = design::palette_for(ctx);
		let size = ctx.content_rect().size();
		let width = (size.x - 32.0).clamp(260.0, 1160.0);
		let height = (size.y - 32.0).max(220.0);
		let wide = width >= 720.0;
		let mut close = false;
		let motion = design::modal_motion(ctx, id);
		let modal = egui::Modal::new(id)
			.backdrop_color(backdrop_faded(ctx, motion.eased))
			.frame(design::fade_frame(frame(ctx), motion.opacity))
			.show(ctx, |ui| {
				ui.multiply_opacity(motion.opacity);
				ui.set_width(width);
				ui.set_height(height);
				ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
				ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
				if wide {
					let nav = egui::Panel::left(id.with("navigation"))
						.exact_size(232.0)
						.resizable(false)
						.show_separator_line(false)
						.frame(
							egui::Frame::new()
								.fill(colors.sidebar.to_opaque())
								.corner_radius(egui::CornerRadius {
									nw: RADIUS,
									sw: RADIUS,
									ne: 0,
									se: 0,
								})
								.inner_margin(egui::Margin::symmetric(12, 28)),
						)
						.show(ui, |ui| {
							// Long page lists (and short windows) scroll instead of clipping
							// the destructive entry at the bottom.
							egui::ScrollArea::vertical()
								.id_salt(id.with("navigation-scroll"))
								.auto_shrink([false, false])
								.show(ui, |ui| {
									let layout = *ui.layout();
									design::scroll_gutter(
										ui,
										"navigation-scroll-body",
										10.0,
										80.0,
										layout,
										|ui| add(ui, ShellRegion::Navigation { compact: false }),
									);
								});
						});
					ui.painter().vline(
						nav.response.rect.right(),
						nav.response.rect.y_range(),
						design::hairline(ui),
					);
				}
				egui::CentralPanel::default()
					.frame(egui::Frame::new().inner_margin(egui::Margin {
						left: if wide { 36 } else { 16 },
						right: if wide { 20 } else { 16 },
						top: 16,
						bottom: 24,
					}))
					.show(ui, |ui| {
						if wide {
							ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
								close = crate::settings::close_control(ui).clicked();
							});
							ui.add_space(4.0);
						} else {
							ui.horizontal_top(|ui| {
								let width = (ui.available_width() - 48.0).max(120.0);
								ui.allocate_ui_with_layout(
									egui::vec2(width, 0.0),
									egui::Layout::top_down(egui::Align::Min),
									|ui| {
										ui.set_width(width);
										add(ui, ShellRegion::Navigation { compact: true });
									},
								);
								close = crate::settings::close_control(ui).clicked();
							});
							ui.add_space(8.0);
						}
						if save_bar {
							let (bar_fade, bar_y) =
								design::popout_entrance(ctx, id.with("save-bar"));
							egui::Panel::bottom(id.with("save-bar"))
								.frame(egui::Frame::NONE)
								.show_separator_line(false)
								.resizable(false)
								.show(ui, |ui| {
									ui.multiply_opacity(bar_fade);
									let slide_key = egui::Id::unique("active-save-bar-y");
									ctx.data_mut(|data| data.insert_temp(slide_key, bar_y));
									add(ui, ShellRegion::SaveBar);
									ctx.data_mut(|data| data.remove_temp::<f32>(slide_key));
								});
						}
						add(ui, ShellRegion::Body);
					});
			});
		design::apply_modal_transform(ctx, modal.response.layer_id, modal.response.rect, motion);
		close || modal.should_close()
	}
}

pub const SCROLL_GUTTER: f32 = 16.0;

/// Floating card around one unsaved-changes bar inside a [`SettingsShell`].
pub fn save_bar_frame(ctx: &egui::Context) -> egui::Frame {
	let colors = design::palette_for(ctx);
	let shift = ctx
		.data(|data| data.get_temp::<f32>(egui::Id::unique("active-save-bar-y")))
		.map_or(0, |y| (y * 1.5).round().clamp(0.0, 6.0) as i8);
	egui::Frame::new()
		.fill(colors.base.to_opaque())
		.stroke(Stroke::new(1.0, colors.border))
		.corner_radius(10)
		.shadow(ctx.style_of(ctx.theme()).visuals.window_shadow)
		.inner_margin(egui::Margin::symmetric(14, 12))
		.outer_margin(egui::Margin {
			left: 0,
			right: SCROLL_GUTTER as i8,
			top: 8 + shift,
			bottom: 8 - shift,
		})
}

pub fn settings_page<R>(
	ui: &mut egui::Ui,
	id_salt: impl std::hash::Hash + std::fmt::Debug,
	add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
	let page = egui::Id::unique(&id_salt);
	egui::ScrollArea::vertical()
		.id_salt(id_salt)
		.auto_shrink([false, false])
		.show(ui, |ui| {
			page_fade(ui, page);
			let layout = *ui.layout();
			design::scroll_gutter(ui, "fixed-width", SCROLL_GUTTER, 120.0, layout, |ui| {
				let inner = add(ui);
				ui.add_space(24.0);
				inner
			})
		})
		.inner
}

/// Fades a settings page in when `page` differs from the page shown last frame.
/// Only one settings layer is visible at a time, so one shared slot is enough; the first
/// page of a freshly opened layer appears immediately. Follows `animation_time`, so a zero
/// animation time disables the motion.
pub fn page_fade(ui: &mut egui::Ui, page: egui::Id) {
	let ctx = ui.ctx().clone();
	let now = ctx.input(|input| input.time);
	let duration = f64::from(design::anim_time(&ctx, 0.14));
	if design::reduced_motion(&ctx) || now <= 0.0 || duration <= 0.0 {
		return;
	}
	let start = ctx.data_mut(|data| {
		let slot = data.get_temp_mut_or_insert_with(egui::Id::unique("settings-page-fade"), || {
			(page, f64::NEG_INFINITY)
		});
		if slot.0 != page {
			*slot = (page, now);
		}
		slot.1
	});
	if duration <= 0.0 || now - start >= duration {
		return;
	}
	let t = ((now - start) / duration).clamp(0.0, 1.0) as f32;
	// Opacity only: the layout never moves, so click targets stay put while it settles.
	ui.multiply_opacity(egui::lerp(0.35..=1.0, egui::emath::easing::cubic_out(t)));
	ctx.request_repaint();
}

/// Destructive entry at the bottom of a settings sidebar, such as "Delete Server".
pub fn danger_nav_item(ui: &mut egui::Ui, label: &str) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let colors = design::palette(ui);
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
	let response = if ui.is_enabled() {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	};
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let tint = if ui.is_enabled() {
		colors.danger
	} else {
		colors.danger.gamma_multiply(0.45)
	};
	let hot = ui.is_enabled() && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("danger-nav-hover"),
		hot,
		if hot {
			design::motion_time(ui, 0.06)
		} else {
			ui.style().animation_time
		},
	);
	if ui.is_enabled() && response.is_pointer_button_down_on() {
		ui.painter()
			.rect_filled(rect, 8, colors.danger.gamma_multiply(0.24));
	} else if hover_t > 0.01 {
		ui.painter()
			.rect_filled(rect, 8, colors.danger.gamma_multiply(0.16 * hover_t));
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 8);
	}
	ui.painter().text(
		egui::pos2(rect.left() + 12.0, rect.center().y),
		egui::Align2::LEFT_CENTER,
		&label,
		egui::FontId::new(15.0, design::medium_family(ui.ctx())),
		tint,
	);
	icons::paint(
		ui.painter(),
		icons::Icon::Trash,
		egui::Rect::from_center_size(
			egui::pos2(rect.right() - 17.0, rect.center().y),
			egui::Vec2::splat(18.0),
		),
		tint,
	);
	response
}

/// Lays `add` out at exactly the available width and reports only that width to the parent,
/// so a child that overflows cannot widen the surrounding dialog from one page to the next.
pub fn fixed_width<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
	let available = ui.available_rect_before_wrap();
	let width = available.width();
	let top_left = available.min;
	let mut child = ui.new_child(
		egui::UiBuilder::new()
			.id_salt("fixed-width")
			.max_rect(available)
			.layout(*ui.layout()),
	);
	child.set_width(width);
	let inner = add(&mut child);
	let height = child.min_rect().height();
	ui.advance_cursor_after_rect(egui::Rect::from_min_size(
		top_left,
		egui::vec2(width, height),
	));
	inner
}

fn close_button(ui: &mut egui::Ui) -> egui::Response {
	let label = crate::i18n::translate("dialog-header-close-dialog-esc");
	let colors = design::palette(ui);
	let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(32.0), egui::Sense::click());
	let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
	let hot = response.hovered() || response.has_focus();
	let t = ui.ctx().animate_bool_with_time(
		response.id.with("dialog-close"),
		hot,
		if hot {
			design::motion_time(ui, 0.06)
		} else {
			ui.style().animation_time
		},
	);
	let fill = if response.is_pointer_button_down_on() {
		colors.selected
	} else {
		colors.raised.lerp_to_gamma(colors.hover, t)
	};
	let rim = design::hairline_color(design::effective_dark(ui.visuals().dark_mode));
	ui.painter().circle(
		rect.center(),
		15.5,
		fill,
		Stroke::new(1.0, rim.lerp_to_gamma(colors.border, t)),
	);
	if response.has_focus() {
		ui.painter()
			.circle_stroke(rect.center(), 17.5, Stroke::new(2.0, colors.accent));
	}
	icons::paint(
		ui.painter(),
		icons::Icon::Close,
		egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(14.0)),
		colors.muted.lerp_to_gamma(colors.text_strong, t),
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
	response.on_hover_text(label)
}

fn toolbar_header(
	ui: &mut egui::Ui,
	title: &str,
	tone: Tone,
	icon: Option<icons::Icon>,
	toolbar: impl FnOnce(&mut egui::Ui),
) -> bool {
	let title = crate::i18n::translate_if_key(title);
	let colors = design::palette(ui);
	let mut close = false;
	egui::Frame::new()
		.inner_margin(egui::Margin {
			left: PAD as i8,
			right: PAD as i8 - 4,
			top: PAD as i8,
			bottom: 4,
		})
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			let width = ui.available_width();
			ui.allocate_ui_with_layout(
				egui::vec2(width, 38.0),
				egui::Layout::left_to_right(egui::Align::Center),
				|ui| {
					header_icon(ui, tone, icon, &colors);
					ui.add(
						egui::Label::new(
							design::semibold(ui, title, 18.0).color(colors.text_strong),
						)
						.wrap_mode(egui::TextWrapMode::Extend),
					);
					ui.separator();
					let toolbar_width = (ui.available_width() - 38.0).max(80.0);
					ui.allocate_ui_with_layout(
						egui::vec2(toolbar_width, 38.0),
						egui::Layout::left_to_right(egui::Align::Center),
						toolbar,
					);
					close = close_button(ui).clicked();
				},
			);
		});
	ui.add_space(8.0);
	close
}

fn header_icon(ui: &mut egui::Ui, tone: Tone, icon: Option<icons::Icon>, colors: &design::Palette) {
	if tone == Tone::Danger {
		let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(32.0), egui::Sense::hover());
		ui.painter()
			.rect_filled(rect, 8, colors.danger.gamma_multiply(0.16));
		icons::paint(
			ui.painter(),
			icons::Icon::ShieldWarning,
			rect.shrink(7.0),
			colors.danger,
		);
		ui.add_space(4.0);
	}
	if let Some(icon) = icon.filter(|_| tone != Tone::Danger) {
		let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(32.0), egui::Sense::hover());
		icons::paint(ui.painter(), icon, rect.shrink(4.0), colors.muted);
		ui.add_space(6.0);
	}
}

/// Title, optional subtitle and the round close control. Returns whether close was clicked.
fn header(
	ui: &mut egui::Ui,
	title: &str,
	subtitle: Option<&str>,
	tone: Tone,
	icon: Option<icons::Icon>,
) -> bool {
	let title = crate::i18n::translate_if_key(title);
	let subtitle = subtitle.map(crate::i18n::translate_if_key);
	let colors = design::palette(ui);
	let mut close = false;
	egui::Frame::new()
		.inner_margin(egui::Margin {
			left: PAD as i8,
			right: PAD as i8 - 4,
			top: PAD as i8,
			bottom: 4,
		})
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			ui.horizontal_top(|ui| {
				header_icon(ui, tone, icon, &colors);
				let text_width = (ui.available_width() - 38.0).max(1.0);
				ui.allocate_ui_with_layout(
					egui::vec2(text_width, 0.0),
					egui::Layout::top_down(egui::Align::Min),
					|ui| {
						ui.set_width(text_width);
						ui.spacing_mut().item_spacing.y = 3.0;
						if let Some(subtitle) = subtitle {
							ui.add(
								egui::Label::new(
									design::semibold(ui, title, 18.0).color(colors.text_strong),
								)
								.wrap(),
							);
							ui.add(
								egui::Label::new(
									RichText::new(subtitle).size(13.5).color(colors.muted),
								)
								.wrap(),
							);
						} else {
							let font = egui::FontId::new(18.0, design::semibold_family(ui.ctx()));
							let galley = ui.painter().layout(
								title.to_owned(),
								font,
								colors.text_strong,
								text_width,
							);
							if galley.rows.len() <= 1 && galley.size().y < 32.0 {
								let slot = egui::Rect::from_min_size(
									egui::Pos2::ZERO,
									egui::vec2(text_width, 32.0),
								);
								let top_pad =
									design::centered_text_origin(slot, &galley).y.max(0.0);
								if top_pad > 0.0 {
									ui.add_space(top_pad);
								}
							}
							ui.add(egui::Label::new(galley));
						}
					},
				);
				ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
					close = close_button(ui).clicked();
				});
			});
		});
	ui.add_space(8.0);
	close
}

/// Small confirmation dialog: one message and one confirming action.
pub struct Confirm {
	dialog: Dialog,
	message: String,
	confirm: String,
	cancel: String,
	tone: Tone,
	enabled: bool,
	note: Option<(Level, String)>,
}

/// What the user chose in a [`Confirm`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
	Confirmed,
	Cancelled,
}

impl Confirm {
	pub fn new(
		id: impl std::hash::Hash + std::fmt::Debug,
		title: impl Into<String>,
		message: impl Into<String>,
	) -> Self {
		Self {
			dialog: Dialog::new(id, title).width(420.0),
			message: message.into(),
			confirm: "components-field-confirm".to_owned(),
			cancel: "dialog-module-cancel".to_owned(),
			tone: Tone::Neutral,
			enabled: true,
			note: None,
		}
	}
	/// Label of the confirming action.
	pub fn confirm_label(mut self, label: impl Into<String>) -> Self {
		self.confirm = label.into();
		self
	}
	pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
		self.cancel = label.into();
		self
	}
	/// Style the confirming action as destructive.
	pub fn danger(mut self) -> Self {
		self.tone = Tone::Danger;
		self.dialog = self.dialog.danger();
		self
	}
	/// Disable the confirming action, e.g. while a save is still in flight.
	pub fn enabled(mut self, enabled: bool) -> Self {
		self.enabled = enabled;
		self
	}
	/// Extra callout under the message.
	pub fn note(mut self, level: Level, text: impl Into<String>) -> Self {
		self.note = Some((level, text.into()));
		self
	}
	/// Returns the choice once the user makes one, otherwise `None`.
	pub fn show(self, ctx: &egui::Context) -> Option<Choice> {
		let Self {
			dialog,
			message,
			confirm,
			cancel,
			tone,
			enabled,
			note,
		} = self;
		let message = crate::i18n::translate_if_key(&message);
		let dialog_id = dialog.id;
		let mut choice = None;
		let response = dialog.show(ctx, |d| {
			d.content(|ui| {
				let colors = design::palette(ui);
				ui.add(
					egui::Label::new(RichText::new(&message).size(14.0).color(colors.text)).wrap(),
				);
				if let Some((level, text)) = &note {
					ui.add_space(12.0);
					notice(ui, *level, text);
				}
			});
			d.footer(|ui| {
				let kind = if tone == Tone::Danger {
					Action::Danger
				} else {
					Action::Primary
				};
				ui.add_enabled_ui(enabled, |ui| {
					if action(ui, &confirm, kind).clicked() {
						choice = Some(Choice::Confirmed);
					}
				});
				if action(ui, &cancel, Action::Neutral).clicked() {
					choice = Some(Choice::Cancelled);
				}
			});
		});
		if response.close {
			choice.get_or_insert(Choice::Cancelled);
		}
		enter_after_shown_frame(ctx, dialog_id, enabled, &mut choice);
		choice
	}
}

fn enter_after_shown_frame(
	ctx: &egui::Context,
	dialog_id: egui::Id,
	enabled: bool,
	choice: &mut Option<Choice>,
) {
	let key = dialog_id.with("shown-committed-frame");
	let frame = ctx.cumulative_frame_nr();
	let shown_committed_frame = ctx
		.data(|data| data.get_temp::<u64>(key))
		.is_some_and(|previous| previous + 1 == frame);
	if enabled
		&& shown_committed_frame
		&& choice.is_none()
		&& ctx.input_mut(|input| {
			let pressed = input.events.iter().any(|event| {
				matches!(
					event,
					egui::Event::Key {
						key: egui::Key::Enter,
						pressed: true,
						repeat: false,
						modifiers,
						..
					} if *modifiers == egui::Modifiers::NONE
				)
			});
			pressed && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
		}) {
		*choice = Some(Choice::Confirmed);
	}
	if choice.is_some() {
		ctx.data_mut(|data| data.remove_temp::<u64>(key));
	} else if !ctx.will_discard() {
		ctx.data_mut(|data| data.insert_temp(key, frame));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn collect_shapes(
		shape: &egui::epaint::Shape,
		badges: &mut Vec<egui::Rect>,
		title_y: &mut Option<f32>,
	) {
		match shape {
			egui::epaint::Shape::Vec(items) => {
				for item in items {
					collect_shapes(item, badges, title_y);
				}
			}
			egui::epaint::Shape::Rect(rect)
				if (rect.rect.width() - 32.0).abs() < 0.5
					&& (rect.rect.height() - 32.0).abs() < 0.5 =>
			{
				badges.push(rect.rect);
			}
			egui::epaint::Shape::Text(text) if text.galley.text() == "Delete message?" => {
				let bounds = if text.galley.mesh_bounds.is_positive() {
					text.galley.mesh_bounds
				} else {
					text.galley.rect
				};
				let baseline =
					text.galley.rows.first().and_then(|placed| {
						placed.row.glyphs.first().map(|g| placed.pos.y + g.pos.y)
					});
				let optical_center = match baseline {
					Some(base) if bounds.min.y < base && bounds.max.y > base => {
						0.5 * (bounds.min.y + base + (bounds.max.y - base) * 0.25)
					}
					_ => bounds.center().y,
				};
				*title_y = Some(text.pos.y + optical_center);
			}
			_ => {}
		}
	}

	#[test]
	fn single_line_dialog_title_centers_against_header_badge() {
		let ctx = egui::Context::default();
		design::set_reduced_motion(&ctx, true);
		let mut badges = Vec::new();
		let mut title_y = None;
		for step in 0..2 {
			badges.clear();
			title_y = None;
			let mut output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 480.0),
					)),
					time: Some(f64::from(step)),
					..Default::default()
				},
				|_| {
					let _ = Confirm::new(
						"delete-title-center-test",
						"Delete message?",
						"This permanently removes the selected message.",
					)
					.danger()
					.show(&ctx);
				},
			);
			for clipped in &output.shapes {
				collect_shapes(&clipped.shape, &mut badges, &mut title_y);
			}
			output.textures_delta.clear();
		}
		let badge = badges.first().expect("32x32 danger header badge");
		let title_center_y = title_y.expect("rendered dialog title");
		assert!(
			(title_center_y - badge.center().y).abs() <= 2.0,
			"title optical center {title_center_y} should align with badge center {}",
			badge.center().y
		);
	}
}
