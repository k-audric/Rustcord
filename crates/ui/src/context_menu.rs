use crate::design;

pub(crate) const ROW_HEIGHT: f32 = 28.0;
const SUBTITLE_ROW_HEIGHT: f32 = 38.0;

#[derive(Clone, Copy)]
pub(crate) enum Leading {
	None,
	Icon(crate::icons::Icon),
	IdBadge,
}

pub(crate) fn frame(ctx: &egui::Context) -> egui::Frame {
	let colors = design::palette_for(ctx);
	let dark = design::effective_dark(ctx.theme() == egui::Theme::Dark);
	egui::Frame::popup(&ctx.style_of(ctx.theme()))
		.fill(colors.raised)
		.stroke(egui::Stroke::new(1.0, design::hairline_color(dark)))
		.inner_margin(6)
		.corner_radius(10)
}

pub(crate) fn style_popup<'a>(popup: egui::Popup<'a>, ctx: &egui::Context) -> egui::Popup<'a> {
	popup.style(|_: &mut egui::Style| {}).frame(frame(ctx))
}

fn submenu_config_with_close(
	ctx: &egui::Context,
	close_behavior: egui::PopupCloseBehavior,
) -> egui::containers::menu::MenuConfig {
	let colors = design::palette_for(ctx);
	let dark = design::effective_dark(ctx.theme() == egui::Theme::Dark);
	let fill = colors.raised;
	let stroke = egui::Stroke::new(1.0, design::hairline_color(dark));
	egui::containers::menu::MenuConfig::new()
		.close_behavior(close_behavior)
		.style(move |style: &mut egui::Style| {
			egui::containers::menu::menu_style(style);
			style.visuals.window_fill = fill;
			style.visuals.window_stroke = stroke;
			style.visuals.menu_corner_radius = 10.0.into();
			style.visuals.widgets.inactive.bg_fill = fill;
			style.spacing.menu_margin = egui::Margin::same(6);
			style.spacing.menu_spacing = 4.0;
		})
}

pub(crate) fn scroll_body(ui: &mut egui::Ui, width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
	ui.set_width(width);
	ui.spacing_mut().item_spacing.y = 2.0;
	if egui::containers::menu::is_in_menu(ui) {
		let max_height = (ui.ctx().content_rect().height() - 32.0).max(200.0);
		egui::ScrollArea::vertical()
			.max_height(max_height)
			.min_scrolled_height(max_height)
			.auto_shrink([false, true])
			.show(ui, |ui| {
				ui.spacing_mut().item_spacing.y = 2.0;
				add_contents(ui);
			});
	} else {
		add_contents(ui);
	}
}

pub(crate) fn section_header(ui: &mut egui::Ui, title: &str) {
	let title = crate::i18n::translate_if_key(title);
	let colors = design::palette(ui);
	ui.add_space(2.0);
	ui.horizontal(|ui| {
		ui.add_space(8.0);
		ui.label(design::semibold(ui, title, 12.0).color(colors.muted));
	});
}

pub(crate) fn separator(ui: &mut egui::Ui) {
	let colors = design::palette(ui);
	let (rect, _) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
	ui.painter().hline(
		(rect.left() + 6.0)..=(rect.right() - 6.0),
		rect.center().y,
		egui::Stroke::new(1.0, colors.border),
	);
}

pub(crate) fn paint_checkbox_box(
	ui: &egui::Ui,
	rect: egui::Rect,
	colors: &design::Palette,
	checked: bool,
) {
	if checked {
		ui.painter().rect_filled(rect, 4.0, colors.accent);
		crate::icons::paint(
			ui.painter(),
			crate::icons::Icon::Check,
			rect.shrink(3.0),
			colors.accent_text,
		);
	} else {
		ui.painter().rect_stroke(
			rect,
			4.0,
			egui::Stroke::new(1.5, colors.muted),
			egui::StrokeKind::Inside,
		);
	}
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn row(
	ui: &mut egui::Ui,
	leading: Leading,
	title: &str,
	subtitle: Option<&str>,
	text_color: egui::Color32,
	danger: bool,
	trailing_width: f32,
	paint_trailing: impl FnOnce(&egui::Ui, egui::Rect, &design::Palette),
) -> egui::Response {
	let subtitle = subtitle.map(crate::i18n::translate_if_key);
	let colors = design::palette(ui);
	let enabled = ui.is_enabled();
	let height = if subtitle.is_some() {
		SUBTITLE_ROW_HEIGHT
	} else {
		ROW_HEIGHT
	};
	let width = ui.available_width().max(120.0);
	let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
	let pressed = enabled && response.is_pointer_button_down_on();
	let hovered = enabled && (response.hovered() || response.has_focus());
	let hot = enabled && (hovered || pressed);
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("menu-row-hover"),
		hovered && !pressed,
		if hovered && !pressed {
			0.0
		} else {
			ui.style().animation_time
		},
	);
	if pressed {
		let fill = if danger {
			colors.danger.gamma_multiply(0.28)
		} else {
			colors.selected
		};
		ui.painter().rect_filled(rect, 6.0, fill);
	} else if hover_t > 0.01 {
		let fill = if danger {
			colors.danger.gamma_multiply(0.18 * hover_t)
		} else {
			colors.hover.gamma_multiply(hover_t)
		};
		ui.painter().rect_filled(rect, 6.0, fill);
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 6);
	}
	let fg = if enabled {
		text_color
	} else {
		text_color.gamma_multiply(0.5)
	};
	match leading {
		Leading::None => {}
		Leading::Icon(icon) => {
			let icon_color = if danger {
				fg
			} else if !enabled {
				colors.muted.gamma_multiply(0.5)
			} else if hot {
				fg
			} else {
				colors.muted
			};
			let icon_rect = egui::Rect::from_center_size(
				egui::pos2(rect.left() + 16.0, rect.center().y),
				egui::Vec2::splat(16.0),
			);
			crate::icons::paint(ui.painter(), icon, icon_rect, icon_color);
		}
		Leading::IdBadge => {
			let badge_color = if !enabled {
				colors.muted.gamma_multiply(0.5)
			} else if hot {
				colors.text
			} else {
				colors.muted
			};
			let badge = egui::Rect::from_center_size(
				egui::pos2(rect.left() + 16.0, rect.center().y),
				egui::vec2(16.0, 14.0),
			);
			ui.painter().rect_filled(badge, 3.0, badge_color);
			let galley = ui.painter().layout_no_wrap(
				"ID".to_owned(),
				egui::FontId::new(8.5, design::semibold_family(ui.ctx())),
				colors.raised,
			);
			ui.painter()
				.galley(badge.center() - galley.size() * 0.5, galley, colors.raised);
		}
	}
	let text_left = rect.left()
		+ if matches!(leading, Leading::None) {
			8.0
		} else {
			32.0
		};
	let text_right = rect.right()
		- if trailing_width > 0.0 {
			trailing_width + 14.0
		} else {
			8.0
		};
	let max_w = (text_right - text_left).max(40.0);
	let mut title_job = egui::text::LayoutJob::simple_singleline(
		title.to_owned(),
		egui::FontId::new(13.5, design::medium_family(ui.ctx())),
		fg,
	);
	title_job.wrap.max_width = max_w;
	title_job.wrap.max_rows = 1;
	title_job.wrap.break_anywhere = true;
	let title_galley = ui.painter().layout_job(title_job);
	if let Some(sub) = subtitle {
		let sub_color = if enabled {
			colors.muted
		} else {
			colors.muted.gamma_multiply(0.5)
		};
		let mut sub_job = egui::text::LayoutJob::simple_singleline(
			sub,
			egui::FontId::proportional(11.5),
			sub_color,
		);
		sub_job.wrap.max_width = max_w;
		sub_job.wrap.max_rows = 1;
		sub_job.wrap.break_anywhere = true;
		let sub_galley = ui.painter().layout_job(sub_job);
		let total_h = title_galley.size().y + sub_galley.size().y + 1.0;
		let top = rect.center().y - total_h * 0.5;
		let sub_top = top + title_galley.size().y + 1.0;
		ui.painter()
			.galley(egui::pos2(text_left, top), title_galley, fg);
		ui.painter()
			.galley(egui::pos2(text_left, sub_top), sub_galley, sub_color);
	} else {
		let top = rect.center().y - title_galley.size().y * 0.5;
		ui.painter()
			.galley(egui::pos2(text_left, top), title_galley, fg);
	}
	if trailing_width > 0.0 {
		let trailing_rect = egui::Rect::from_center_size(
			egui::pos2(rect.right() - 8.0 - trailing_width * 0.5, rect.center().y),
			egui::Vec2::splat(trailing_width),
		);
		paint_trailing(ui, trailing_rect, &colors);
	}
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

pub(crate) fn action(
	ui: &mut egui::Ui,
	leading: Leading,
	label: &str,
	danger: bool,
) -> egui::Response {
	action_with_subtitle(ui, leading, label, None, danger)
}

pub(crate) fn action_with_subtitle(
	ui: &mut egui::Ui,
	leading: Leading,
	label: &str,
	subtitle: Option<&str>,
	danger: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let color = if danger {
		colors.danger
	} else {
		colors.text_strong
	};
	let label = crate::i18n::translate_if_key(label);
	let response = row(
		ui,
		leading,
		&label,
		subtitle,
		color,
		danger,
		0.0,
		|_, _, _| {},
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	response
}

pub(crate) fn checkbox(
	ui: &mut egui::Ui,
	label: &str,
	checked: bool,
	danger: bool,
) -> egui::Response {
	checkbox_with_leading(ui, Leading::None, label, checked, danger)
}

pub(crate) fn checkbox_with_leading(
	ui: &mut egui::Ui,
	leading: Leading,
	label: &str,
	checked: bool,
	danger: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let color = if danger {
		colors.danger
	} else {
		colors.text_strong
	};
	let label = crate::i18n::translate_if_key(label);
	let response = row(
		ui,
		leading,
		&label,
		None,
		color,
		danger,
		18.0,
		|ui, rect, c| paint_checkbox_box(ui, rect, c, checked),
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), checked, &label)
	});
	response
}

pub(crate) fn radio(
	ui: &mut egui::Ui,
	label: &str,
	subtitle: Option<&str>,
	selected: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let label = crate::i18n::translate_if_key(label);
	let response = row(
		ui,
		Leading::None,
		&label,
		subtitle,
		colors.text_strong,
		false,
		18.0,
		|ui, rect, c| {
			let center = rect.center();
			let radius = rect.width() * 0.5;
			if selected {
				ui.painter().circle_filled(center, radius, c.accent);
				ui.painter().circle_filled(center, 3.5, c.accent_text);
			} else {
				ui.painter()
					.circle_stroke(center, radius - 0.75, egui::Stroke::new(1.5, c.muted));
			}
		},
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, &label)
	});
	response
}

pub(crate) fn submenu(
	ui: &mut egui::Ui,
	leading: Leading,
	label: &str,
	add_contents: impl FnOnce(&mut egui::Ui),
) {
	submenu_with_options(
		ui,
		leading,
		label,
		None,
		egui::PopupCloseBehavior::CloseOnClickOutside,
		add_contents,
	);
}

pub(crate) fn submenu_with_options(
	ui: &mut egui::Ui,
	leading: Leading,
	label: &str,
	subtitle: Option<&str>,
	close_behavior: egui::PopupCloseBehavior,
	add_contents: impl FnOnce(&mut egui::Ui),
) {
	let colors = design::palette(ui);
	let label = crate::i18n::translate_if_key(label);
	let response = row(
		ui,
		leading,
		&label,
		subtitle,
		colors.text_strong,
		false,
		14.0,
		|ui, rect, c| {
			crate::icons::paint(
				ui.painter(),
				crate::icons::Icon::ChevronRight,
				rect,
				c.muted,
			);
		},
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	if egui::containers::menu::is_in_menu(ui) {
		egui::containers::menu::SubMenu::new()
			.config(submenu_config_with_close(ui.ctx(), close_behavior))
			.show(ui, &response, |ui| {
				ui.spacing_mut().item_spacing.y = 2.0;
				add_contents(ui);
			});
	} else {
		style_popup(egui::Popup::menu(&response), ui.ctx())
			.close_behavior(close_behavior)
			.show(|ui| {
				ui.spacing_mut().item_spacing.y = 2.0;
				add_contents(ui);
			});
	}
}
