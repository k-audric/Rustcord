//! Compact server card popover shown when clicking a user's server (clan) tag chip.
use crate::{avatars::Avatars, design, icons};
use client_core::State;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use model::{ClanTag, GuildTagProfile, Id};

const CARD_WIDTH: f32 = 296.0;
const BANNER_HEIGHT: f32 = 84.0;
const ICON_SIZE: f32 = 54.0;
const CARD_RADIUS: u8 = 12;

pub(crate) enum GuildTagAction {
	GoToServer(Id),
}

fn open_flag_id() -> egui::Id {
	egui::Id::unique("guild-tag-popup-open")
}

pub(crate) fn is_open_in_ctx(ctx: &egui::Context) -> bool {
	ctx.data(|d| d.get_temp::<bool>(open_flag_id()))
		.unwrap_or(false)
}

#[derive(Default)]
pub(crate) struct GuildTagPopup {
	open: Option<OpenTag>,
}

struct OpenTag {
	clan: ClanTag,
	anchor: Rect,
	generation: u64,
	// Skip outside-click dismissal on the frame the chip itself was clicked.
	opened_frame: u64,
}

impl GuildTagPopup {
	pub(crate) fn is_open(&self) -> bool {
		self.open.is_some()
	}

	pub(crate) fn open(
		&mut self,
		ctx: &egui::Context,
		clan: ClanTag,
		anchor: Rect,
		generation: u64,
	) -> bool {
		if self
			.open
			.as_ref()
			.is_some_and(|open| open.clan.guild == clan.guild && open.generation == generation)
		{
			self.open = None;
			return false;
		}
		self.open = Some(OpenTag {
			clan,
			anchor,
			generation,
			opened_frame: ctx.cumulative_frame_nr(),
		});
		true
	}

	pub(crate) fn close(&mut self) {
		self.open = None;
	}

	pub(crate) fn show(
		&mut self,
		ctx: &egui::Context,
		state: &State,
		avatars: &mut Avatars,
	) -> Option<GuildTagAction> {
		let Some(open) = self.open.as_ref() else {
			ctx.data_mut(|d| d.insert_temp(open_flag_id(), false));
			return None;
		};
		if open.generation != state.generation {
			self.open = None;
			ctx.data_mut(|d| d.insert_temp(open_flag_id(), false));
			return None;
		}
		let clan = open.clan.clone();
		let anchor = open.anchor;
		let opened_frame = open.opened_frame;
		let colors = design::palette_for(ctx);
		let viewport = ctx.content_rect().shrink(12.0);
		let estimated_height = 290.0_f32.min(viewport.height());
		// Open to the right of the tag chip when it fits, flipping left if cramped.
		let x = if anchor.right() + 10.0 + CARD_WIDTH <= viewport.right() {
			anchor.right() + 10.0
		} else if anchor.left() - 10.0 - CARD_WIDTH >= viewport.left() {
			anchor.left() - 10.0 - CARD_WIDTH
		} else {
			(viewport.right() - CARD_WIDTH).max(viewport.left())
		};
		let y = anchor.top().clamp(
			viewport.top(),
			(viewport.bottom() - estimated_height).max(viewport.top()),
		);

		let view = state.guild_tag.as_ref().filter(|v| v.guild == clan.guild);
		let profile = view.and_then(|v| v.data.as_ref());
		let joined = state.guild(clan.guild);
		let loading = view.is_some_and(|v| v.loading);

		let mut action = None;
		let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

		let (opacity, y_offset) =
			crate::design::popout_entrance(ctx, egui::Id::unique(("guild-tag-popup", clan.guild)));
		let area = egui::Area::new(egui::Id::unique(("guild-tag-popup", clan.guild)))
			.order(egui::Order::Foreground)
			.fixed_pos(Pos2::new(x, y + y_offset))
			.constrain_to(viewport)
			.show(ctx, |ui| {
				ui.multiply_opacity(opacity);
				egui::Frame::new()
					.fill(colors.chat)
					.stroke(Stroke::new(1.0, colors.border))
					.corner_radius(CARD_RADIUS)
					.shadow(ui.visuals().popup_shadow)
					.inner_margin(0)
					.show(ui, |ui| {
						ui.set_width(CARD_WIDTH);
						ui.set_max_width(CARD_WIDTH);
						action = paint_card(
							ui, &clan, profile, joined, loading, avatars, state.demo, &mut close,
						);
					});
			});

		let just_opened = ctx.cumulative_frame_nr() <= opened_frame;
		if !just_opened
			&& ctx.input(|i| i.pointer.any_pressed())
			&& ctx
				.input(|i| i.pointer.interact_pos())
				.is_some_and(|pos| !area.response.rect.contains(pos) && !anchor.contains(pos))
		{
			close = true;
		}
		if close || action.is_some() {
			self.open = None;
		}
		ctx.data_mut(|d| d.insert_temp(open_flag_id(), self.open.is_some()));
		action
	}
}

#[allow(clippy::too_many_arguments)]
fn paint_card(
	ui: &mut egui::Ui,
	clan: &ClanTag,
	profile: Option<&GuildTagProfile>,
	joined: Option<&model::Guild>,
	loading: bool,
	avatars: &mut Avatars,
	demo: bool,
	close: &mut bool,
) -> Option<GuildTagAction> {
	let colors = design::palette(ui);
	let banner_key = profile
		.and_then(GuildTagProfile::banner_key)
		.or_else(|| joined.and_then(model::Guild::banner_key));
	let icon_key = profile
		.and_then(GuildTagProfile::icon_key)
		.or_else(|| joined.and_then(model::Guild::icon_key));
	let name = profile
		.map(|p| p.name.as_str())
		.or_else(|| joined.map(|g| g.name.as_str()));
	let accent_rgb = profile.and_then(|p| p.brand_color);
	let banner_fill = accent_rgb.map_or_else(
		|| design::mix(colors.accent, colors.base, 0.55),
		|rgb| {
			Color32::from_rgb(
				((rgb >> 16) & 0xff) as u8,
				((rgb >> 8) & 0xff) as u8,
				(rgb & 0xff) as u8,
			)
		},
	);

	let (banner_rect, _) = ui.allocate_exact_size(vec2(CARD_WIDTH, BANNER_HEIGHT), Sense::hover());
	let banner_corner = egui::CornerRadius {
		nw: CARD_RADIUS,
		ne: CARD_RADIUS,
		sw: 0,
		se: 0,
	};
	ui.painter()
		.rect_filled(banner_rect, banner_corner, banner_fill);
	if let Some(key) = banner_key {
		avatars.paint_banner_key(ui, &key, banner_rect, banner_corner, demo);
	}

	let icon_rect = Rect::from_min_size(
		banner_rect.left_bottom() + vec2(14.0, -ICON_SIZE * 0.55),
		Vec2::splat(ICON_SIZE),
	);
	ui.painter()
		.rect_filled(icon_rect.expand(4.0), 16, colors.chat);
	ui.painter().rect_filled(icon_rect, 13, colors.raised);
	let painted_icon = icon_key
		.as_deref()
		.is_some_and(|key| avatars.paint_guild_icon_key(ui, key, icon_rect, 13, demo));
	if !painted_icon {
		let initial = name
			.and_then(|n| n.chars().next())
			.unwrap_or('#')
			.to_uppercase()
			.to_string();
		ui.painter().text(
			icon_rect.center(),
			egui::Align2::CENTER_CENTER,
			initial,
			egui::FontId::new(20.0, design::semibold_family(ui.ctx())),
			colors.text_strong,
		);
	}
	ui.add_space((icon_rect.bottom() + 8.0 - ui.cursor().top()).max(0.0));

	let mut action = None;
	egui::Frame::new()
		.inner_margin(egui::Margin {
			left: 14,
			right: 14,
			top: 0,
			bottom: 14,
		})
		.show(ui, |ui| {
			let content_width = CARD_WIDTH - 28.0;
			ui.set_width(content_width);
			ui.set_max_width(content_width);
			ui.spacing_mut().item_spacing.y = 6.0;

			ui.scope(|ui| {
				ui.spacing_mut().interact_size.y = 22.0;
				ui.horizontal_wrapped(|ui| {
					ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
					let title = name.unwrap_or(&clan.tag);
					ui.add(
						egui::Label::new(
							design::semibold(ui, title, 16.0).color(colors.text_strong),
						)
						.selectable(false)
						.extend(),
					);
					let tag = profile.and_then(|p| p.tag.as_deref()).unwrap_or(&clan.tag);
					let tag_galley = ui.painter().layout_no_wrap(
						tag.to_owned(),
						egui::FontId::new(12.0, design::semibold_family(ui.ctx())),
						colors.text,
					);
					const TAG_PAD_X: f32 = 6.0;
					const TAG_ICON: f32 = 14.0;
					const TAG_GAP: f32 = 4.0;
					let tag_w = TAG_PAD_X * 2.0 + TAG_ICON + TAG_GAP + tag_galley.size().x;
					let (tag_rect, _) = ui.allocate_exact_size(vec2(tag_w, 22.0), Sense::hover());
					ui.painter().rect_filled(tag_rect, 6, colors.raised);
					let icon_rect = Rect::from_center_size(
						pos2(
							tag_rect.left() + TAG_PAD_X + TAG_ICON * 0.5,
							tag_rect.center().y,
						),
						Vec2::splat(TAG_ICON),
					);
					design::in_rect(ui, icon_rect, |ui| {
						avatars.show_icon(
							ui,
							profile
								.and_then(GuildTagProfile::badge_key)
								.or_else(|| clan.badge_key()),
							TAG_ICON,
							demo,
							"Server tag badge",
						);
					});
					ui.painter().galley(
						pos2(
							icon_rect.right() + TAG_GAP,
							tag_rect.center().y - tag_galley.size().y * 0.5,
						),
						tag_galley,
						colors.text,
					);
				});
			});

			let has_counts =
				profile.is_some_and(|p| p.online_count.is_some() || p.member_count.is_some());
			if has_counts && let Some(profile) = profile {
				ui.scope(|ui| {
					ui.spacing_mut().interact_size.y = 16.0;
					ui.horizontal_wrapped(|ui| {
						ui.spacing_mut().item_spacing = vec2(10.0, 2.0);
						if let Some(online) = profile.online_count {
							stat_dot(
								ui,
								Color32::from_rgb(0x23, 0xA5, 0x5A),
								&format!("{} Online", format_count(online)),
								colors.muted,
							);
						}
						if let Some(members) = profile.member_count {
							stat_dot(
								ui,
								colors.muted,
								&format!("{} Members", format_count(members)),
								colors.muted,
							);
						}
					});
				});
			}
			if let Some((month, year)) = model::snowflake_month_year(clan.guild) {
				ui.label(
					RichText::new(format!("Est. {month} {year}"))
						.size(12.5)
						.color(colors.muted),
				);
			}

			if let Some(profile) = profile {
				if !profile.description.is_empty() {
					ui.add_space(2.0);
					ui.add(
						egui::Label::new(
							RichText::new(&profile.description)
								.size(13.0)
								.color(colors.text),
						)
						.wrap(),
					);
				}
				if !profile.traits.is_empty() {
					ui.add_space(2.0);
					paint_traits(ui, &profile.traits, content_width, &colors);
				}
			} else if loading {
				crate::skeleton::custom(
					ui,
					"Loading server details",
					vec2(content_width, 28.0),
					|painter, rect, fill| {
						crate::skeleton::bar(
							painter,
							fill,
							rect.min + vec2(0.0, 2.0),
							vec2(rect.width() * 0.85, 10.0),
						);
						crate::skeleton::bar(
							painter,
							fill,
							rect.min + vec2(0.0, 16.0),
							vec2(rect.width() * 0.55, 10.0),
						);
					},
				);
			}

			ui.add_space(4.0);
			if joined.is_some() {
				let button = ui.add(
					egui::Button::new(
						design::semibold(ui, "Go to Server", 14.0).color(Color32::WHITE),
					)
					.fill(Color32::from_rgb(0x24, 0x80, 0x46))
					.stroke(Stroke::NONE)
					.corner_radius(8)
					.min_size(vec2(content_width, 36.0)),
				);
				if button
					.on_hover_cursor(egui::CursorIcon::PointingHand)
					.clicked()
				{
					action = Some(GuildTagAction::GoToServer(clan.guild));
				}
			} else {
				let button = ui.add(
					egui::Button::new(
						design::medium(ui, "Copy Server ID", 13.5).color(colors.text),
					)
					.fill(colors.raised)
					.stroke(Stroke::new(1.0, colors.border))
					.corner_radius(8)
					.min_size(vec2(content_width, 34.0)),
				);
				if button
					.on_hover_cursor(egui::CursorIcon::PointingHand)
					.clicked()
				{
					design::copy_text(ui.ctx(), clan.guild.to_string(), "Copied server ID");
					*close = true;
				}
			}
		});

	let close_rect = Rect::from_min_size(
		pos2(banner_rect.right() - 32.0, banner_rect.top() + 8.0),
		Vec2::splat(24.0),
	);
	let close_resp = ui.interact(
		close_rect,
		ui.scope_id().with("guild-tag-close"),
		Sense::click(),
	);
	ui.painter().circle_filled(
		close_rect.center(),
		12.0,
		Color32::from_black_alpha(if close_resp.hovered() { 150 } else { 100 }),
	);
	icons::paint(
		ui.painter(),
		icons::Icon::Close,
		close_rect.shrink(6.0),
		Color32::WHITE,
	);
	if close_resp.clicked() {
		*close = true;
	}

	action
}

fn trait_parts(item: &model::server_settings::Trait) -> (Option<&str>, &str) {
	let emoji = match item.emoji.as_deref() {
		Some(raw) if !raw.is_ascii() => Some(raw),
		Some(shortcode) => crate::emoji_picker::unicode_for_shortcode(shortcode),
		None => None,
	};
	(emoji, item.label.as_str())
}

fn paint_traits(
	ui: &mut egui::Ui,
	traits: &[model::server_settings::Trait],
	max_width: f32,
	colors: &design::Palette,
) {
	let font = egui::FontId::new(12.0, design::medium_family(ui.ctx()));
	const GAP: f32 = 6.0;
	const EMOJI_SIZE: f32 = 14.0;
	const EMOJI_GAP: f32 = 5.0;
	const PILL_HEIGHT: f32 = 24.0;
	const PAD_X: f32 = 8.0;
	struct TraitPill {
		image: Option<egui::Image<'static>>,
		galley: std::sync::Arc<egui::Galley>,
		width: f32,
	}
	let mut rows: Vec<Vec<TraitPill>> = Vec::new();
	let mut current_row: Vec<TraitPill> = Vec::new();
	let mut current_width = 0.0_f32;
	for item in traits {
		let (emoji, label) = trait_parts(item);
		let image = emoji.and_then(|text| crate::emoji::image(ui.ctx(), text, EMOJI_SIZE));
		let label = match (emoji, &image) {
			(Some(text), None) => format!("{text} {label}"),
			_ => label.to_owned(),
		};
		let galley = ui
			.painter()
			.layout_no_wrap(label, font.clone(), colors.text);
		let icon_width = if image.is_some() {
			EMOJI_SIZE + EMOJI_GAP
		} else {
			0.0
		};
		let pill_width = PAD_X * 2.0 + icon_width + galley.size().x + 2.0;
		let needed = if current_row.is_empty() {
			pill_width
		} else {
			GAP + pill_width
		};
		let pill = TraitPill {
			image,
			galley,
			width: pill_width,
		};
		if !current_row.is_empty() && current_width + needed > max_width {
			rows.push(std::mem::take(&mut current_row));
			current_width = pill_width;
			current_row.push(pill);
		} else {
			current_width += needed;
			current_row.push(pill);
		}
	}
	if !current_row.is_empty() {
		rows.push(current_row);
	}
	ui.scope(|ui| {
		ui.spacing_mut().item_spacing.y = GAP;
		ui.spacing_mut().interact_size.y = PILL_HEIGHT;
		for row in rows {
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = GAP;
				for pill in row {
					let (rect, _) =
						ui.allocate_exact_size(vec2(pill.width, PILL_HEIGHT), Sense::hover());
					ui.painter().rect(
						rect,
						8,
						colors.raised,
						Stroke::new(1.0, colors.border),
						StrokeKind::Inside,
					);
					let text_x = if let Some(image) = pill.image {
						let icon_rect = Rect::from_center_size(
							pos2(rect.left() + PAD_X + EMOJI_SIZE * 0.5, rect.center().y),
							Vec2::splat(EMOJI_SIZE),
						);
						image.paint_at(ui, icon_rect);
						icon_rect.right() + EMOJI_GAP
					} else {
						rect.left() + PAD_X
					};
					ui.painter().galley(
						pos2(text_x, rect.center().y - pill.galley.size().y * 0.5),
						pill.galley,
						colors.text,
					);
				}
			});
		}
	});
}

fn stat_dot(ui: &mut egui::Ui, dot: Color32, text: &str, color: Color32) {
	let galley =
		ui.painter()
			.layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.5), color);
	let height = galley.size().y.max(16.0);
	let (rect, _) =
		ui.allocate_exact_size(vec2(8.0 + 5.0 + galley.size().x, height), Sense::hover());
	ui.painter()
		.circle_filled(pos2(rect.left() + 4.0, rect.center().y), 4.0, dot);
	ui.painter().galley(
		pos2(rect.left() + 13.0, rect.center().y - galley.size().y * 0.5),
		galley,
		color,
	);
}

fn format_count(n: u64) -> String {
	let digits = n.to_string();
	let mut out = String::with_capacity(digits.len() + digits.len() / 3);
	for (i, ch) in digits.chars().rev().enumerate() {
		if i > 0 && i % 3 == 0 {
			out.push(',');
		}
		out.push(ch);
	}
	out.chars().rev().collect()
}
