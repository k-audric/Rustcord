//! Global Inbox overlay: Unreads, recent Mentions, and local Bookmarks.
use crate::{avatars::Avatars, design, icons};
use client_core::{Command, MentionsQuery, State};
use egui::{Color32, RichText};
use model::{Id, bookmarks::Bookmarks};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
	#[default]
	Unreads,
	Mentions,
	Bookmarks,
}

#[derive(Default)]
pub struct InboxUi {
	pub open: bool,
	tab: Tab,
	guild_only: bool,
	include_roles: bool,
	include_everyone: bool,
	filter: String,
	pub jump_target: Option<(Option<Id>, Id, Option<Id>)>,
	pub remove_bookmark: Option<Id>,
	/// Frame when Inbox opened, so the opening click doesn't trigger outside-click close.
	opened_frame: u64,
}

pub fn unread_counts(state: &State) -> (usize, u32) {
	let mut channels = 0usize;
	let mut mentions = 0u32;
	for channel in &state.channels {
		if !state.can_view(channel.id) {
			continue;
		}
		if state.channel_unread(channel) == Some(true) {
			channels = channels.saturating_add(1);
			mentions = mentions.saturating_add(state.mention_count(channel.id));
		}
	}
	(channels, mentions)
}

fn message_timestamp(id: Id) -> String {
	let millis = id.0 >> 22;
	if millis == 0 {
		return String::new();
	}
	let unix = (millis / 1000) as i64 + 1_420_070_400;
	time::OffsetDateTime::from_unix_timestamp(unix)
		.map(crate::local_time::header)
		.unwrap_or_default()
}

fn paint_card_divider(ui: &mut egui::Ui) {
	let colors = design::palette(ui);
	let (rect, _) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
	ui.painter().hline(
		rect.x_range(),
		rect.center().y,
		egui::Stroke::new(1.0, colors.border.gamma_multiply(0.55)),
	);
}

fn paint_context_eyebrow(
	ui: &mut egui::Ui,
	icon: icons::Icon,
	channel_name: &str,
	guild_name: Option<&str>,
	max_w: f32,
	height: f32,
) -> egui::Rect {
	let colors = design::palette(ui);
	ui.allocate_ui_with_layout(
		egui::vec2(max_w, height),
		egui::Layout::left_to_right(egui::Align::Center),
		|ui| {
			ui.set_width(max_w);
			ui.spacing_mut().item_spacing.x = 5.0;
			let (icon_rect, _) =
				ui.allocate_exact_size(egui::Vec2::splat(12.0), egui::Sense::hover());
			icons::paint(ui.painter(), icon, icon_rect, colors.muted);
			let mut job = egui::text::LayoutJob::default();
			job.append(
				channel_name,
				0.0,
				egui::TextFormat {
					font_id: egui::FontId::new(11.5, design::medium_family(ui.ctx())),
					color: colors.text,
					..Default::default()
				},
			);
			if let Some(guild) = guild_name.filter(|g| !g.is_empty()) {
				job.append(
					" · ",
					0.0,
					egui::TextFormat {
						font_id: egui::FontId::proportional(11.5),
						color: colors.muted,
						..Default::default()
					},
				);
				job.append(
					guild,
					0.0,
					egui::TextFormat {
						font_id: egui::FontId::proportional(11.5),
						color: colors.muted,
						..Default::default()
					},
				);
			}
			ui.add(egui::Label::new(job).truncate().selectable(false));
		},
	)
	.response
	.rect
}

fn paint_author_header(ui: &mut egui::Ui, author: &str, timestamp: &str, body_w: f32) {
	let colors = design::palette(ui);
	let author_font = egui::FontId::new(13.5, design::semibold_family(ui.ctx()));
	let ts_font = egui::FontId::proportional(11.5);
	let row_h = ui.fonts_mut(|f| f.row_height(&author_font));
	let ts_w = if timestamp.is_empty() {
		0.0
	} else {
		ui.painter()
			.layout_no_wrap(timestamp.to_owned(), ts_font.clone(), colors.muted)
			.size()
			.x
	};
	let author_w = ui
		.painter()
		.layout_no_wrap(author.to_owned(), author_font.clone(), colors.text_strong)
		.size()
		.x;
	let max_author = if timestamp.is_empty() {
		body_w
	} else {
		(body_w - ts_w - 8.0).max(60.0)
	};
	ui.horizontal(|ui| {
		ui.spacing_mut().item_spacing.x = 6.0;
		ui.allocate_ui_with_layout(
			egui::vec2((author_w + 2.0).min(max_author), row_h),
			egui::Layout::left_to_right(egui::Align::Center),
			|ui| {
				ui.add(
					egui::Label::new(
						RichText::new(author)
							.font(author_font)
							.color(colors.text_strong),
					)
					.truncate()
					.selectable(false),
				);
			},
		);
		if !timestamp.is_empty() {
			ui.add(
				egui::Label::new(RichText::new(timestamp).font(ts_font).color(colors.muted))
					.selectable(false),
			);
		}
	});
}

fn filter_chip(
	ui: &mut egui::Ui,
	id: impl std::hash::Hash + std::fmt::Debug,
	label: &str,
	active: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let font = egui::FontId::new(12.0, design::medium_family(ui.ctx()));
	let text_w = ui
		.painter()
		.layout_no_wrap(label.to_owned(), font.clone(), colors.text)
		.size()
		.x;
	let size = egui::vec2((text_w + 20.0).ceil(), 26.0);
	let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
	let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
	let chip_id = ui.make_persistent_id(id);
	let hot = response.hovered() || response.has_focus();
	let hover_t = ui.ctx().animate_bool_with_time(
		chip_id.with("hover-t"),
		hot && !active,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), active, label)
	});
	if ui.is_rect_visible(rect) {
		let (fill, stroke, text_color) = if active {
			(
				colors.accent,
				egui::Stroke::new(1.0, colors.accent),
				colors.accent_text,
			)
		} else {
			let base_stroke = design::hairline(ui);
			(
				colors.base.lerp_to_gamma(colors.hover, hover_t),
				egui::Stroke::new(
					base_stroke.width,
					base_stroke
						.color
						.lerp_to_gamma(colors.text_strong.gamma_multiply(0.28), hover_t),
				),
				colors.text,
			)
		};
		ui.painter()
			.rect(rect, 8, fill, stroke, egui::StrokeKind::Inside);
		if response.has_focus() {
			ui.painter().rect_stroke(
				rect.expand(2.0),
				10,
				egui::Stroke::new(2.0, colors.accent),
				egui::StrokeKind::Outside,
			);
		}
		design::paint_centered_text(ui.painter(), rect, label, font, text_color);
	}
	response
}

fn clickable_card(
	ui: &mut egui::Ui,
	id: impl std::hash::Hash + std::fmt::Debug,
	add: impl FnOnce(&mut egui::Ui, f32),
) -> egui::Response {
	let colors = design::palette(ui);
	let card_id = ui.make_persistent_id(id);
	let hovered_prev = ui
		.ctx()
		.data(|d| d.get_temp::<bool>(card_id).unwrap_or(false));
	let hover_t = ui.ctx().animate_bool_with_time(
		card_id.with("hover-t"),
		hovered_prev,
		if hovered_prev {
			0.0
		} else {
			ui.style().animation_time
		},
	);
	let base_stroke = design::hairline(ui);
	let frame = egui::Frame::new()
		.fill(colors.base.lerp_to_gamma(colors.hover, hover_t))
		.stroke(if hover_t > 0.01 {
			egui::Stroke::new(
				base_stroke.width,
				base_stroke
					.color
					.lerp_to_gamma(colors.accent.gamma_multiply(0.75), hover_t),
			)
		} else {
			base_stroke
		})
		.corner_radius(10)
		.inner_margin(egui::Margin {
			left: 12,
			right: 12,
			top: 9,
			bottom: 11,
		})
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			add(ui, hover_t);
		});
	let card_resp = ui
		.interact(frame.response.rect, card_id, egui::Sense::click())
		.on_hover_cursor(egui::CursorIcon::PointingHand);
	if card_resp.has_focus() {
		design::paint_focus_ring(ui, frame.response.rect, 10);
	}
	let card_hovered =
		card_resp.hovered() || card_resp.has_focus() || frame.response.contains_pointer();
	ui.ctx().data_mut(|d| d.insert_temp(card_id, card_hovered));
	card_resp
}

#[allow(clippy::too_many_arguments)]
fn bookmark_card(
	ui: &mut egui::Ui,
	id: impl std::hash::Hash + std::fmt::Debug,
	icon: icons::Icon,
	channel_name: &str,
	guild_name: Option<&str>,
	actions_width: f32,
	actions: impl FnOnce(&mut egui::Ui) -> bool,
	body: impl FnOnce(&mut egui::Ui, f32),
) -> (bool, bool) {
	let colors = design::palette(ui);
	let card_id = ui.make_persistent_id(id);
	let hovered_prev = ui
		.ctx()
		.data(|d| d.get_temp::<bool>(card_id).unwrap_or(false));
	let hover_t = ui.ctx().animate_bool_with_time(
		card_id.with("hover-t"),
		hovered_prev,
		if hovered_prev {
			0.0
		} else {
			ui.style().animation_time
		},
	);
	let base_stroke = design::hairline(ui);
	let mut action_clicked = false;
	let mut eyebrow_left_rect = egui::Rect::NOTHING;
	let mut body_rect = egui::Rect::NOTHING;
	let frame = egui::Frame::new()
		.fill(colors.base.lerp_to_gamma(colors.hover, hover_t))
		.stroke(if hover_t > 0.01 {
			egui::Stroke::new(
				base_stroke.width,
				base_stroke
					.color
					.lerp_to_gamma(colors.accent.gamma_multiply(0.75), hover_t),
			)
		} else {
			base_stroke
		})
		.corner_radius(10)
		.inner_margin(egui::Margin {
			left: 12,
			right: 12,
			top: 9,
			bottom: 11,
		})
		.show(ui, |ui| {
			let inner_w = ui.available_width();
			let left_w = (inner_w - actions_width - 8.0).max(60.0);
			ui.set_width(inner_w);
			ui.spacing_mut().item_spacing.y = 0.0;
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				eyebrow_left_rect =
					paint_context_eyebrow(ui, icon, channel_name, guild_name, left_w, 24.0);
				ui.allocate_ui_with_layout(
					egui::vec2(actions_width, 24.0),
					egui::Layout::right_to_left(egui::Align::Center),
					|ui| {
						action_clicked = actions(ui);
					},
				);
			});
			ui.add_space(6.0);
			paint_card_divider(ui);
			ui.add_space(8.0);
			body_rect = ui
				.allocate_ui_with_layout(
					egui::vec2(inner_w, 0.0),
					egui::Layout::top_down(egui::Align::LEFT),
					|ui| {
						ui.set_width(inner_w);
						body(ui, inner_w);
					},
				)
				.response
				.rect;
		});
	let hdr_resp = ui
		.interact(eyebrow_left_rect, card_id.with("hdr"), egui::Sense::click())
		.on_hover_cursor(egui::CursorIcon::PointingHand);
	let body_resp = ui
		.interact(body_rect, card_id.with("body"), egui::Sense::click())
		.on_hover_cursor(egui::CursorIcon::PointingHand);
	let card_hovered =
		frame.response.contains_pointer() || hdr_resp.has_focus() || body_resp.has_focus();
	ui.ctx().data_mut(|d| d.insert_temp(card_id, card_hovered));
	(hdr_resp.clicked() || body_resp.clicked(), action_clicked)
}

const UNREAD_ROW_HEIGHT: f32 = 54.0;
const UNREAD_ROW_GAP: f32 = 6.0;
const UNREAD_ROW_PITCH: f32 = UNREAD_ROW_HEIGHT + UNREAD_ROW_GAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UnreadEntry {
	idx: usize,
	id: Id,
	guild: Option<Id>,
	mentions: u32,
}

fn channel_scope_label<'a>(state: &'a State, channel: &model::Channel) -> &'a str {
	channel
		.guild
		.and_then(|g| state.guild(g))
		.map_or("Direct Message", |guild| guild.name.as_str())
}

fn unread_channel_label<'a>(state: &'a State, channel: &'a model::Channel) -> &'a str {
	if channel.guild.is_some() {
		channel.name.as_str()
	} else {
		state.conversation_name(channel)
	}
}

fn sorted_unread_indices(state: &State) -> Vec<UnreadEntry> {
	let mut items: Vec<UnreadEntry> = state
		.channels
		.iter()
		.enumerate()
		.filter(|(_, c)| state.can_view(c.id) && state.channel_unread(c) == Some(true))
		.map(|(idx, c)| UnreadEntry {
			idx,
			id: c.id,
			guild: c.guild,
			mentions: state.mention_count(c.id),
		})
		.collect();
	items.sort_by(|a, b| {
		let ca = &state.channels[a.idx];
		let cb = &state.channels[b.idx];
		b.mentions
			.cmp(&a.mentions)
			.then_with(|| channel_scope_label(state, ca).cmp(channel_scope_label(state, cb)))
			.then_with(|| unread_channel_label(state, ca).cmp(unread_channel_label(state, cb)))
			.then_with(|| a.id.0.cmp(&b.id.0))
	});
	items
}

enum PreviewContent {
	Formatted {
		job: egui::text::LayoutJob,
		emojis: Vec<crate::markdown::PreviewEmoji>,
	},
	Plain(String),
}

fn formatted_preview_from_text(
	ui: &egui::Ui,
	state: &State,
	channel: Id,
	content: &str,
	users: &[model::User],
	max_chars: usize,
) -> (egui::text::LayoutJob, Vec<crate::markdown::PreviewEmoji>) {
	let colors = design::palette(ui);
	let source = crate::mentions::MentionSource { state, channel };
	let mut job = egui::text::LayoutJob::default();
	let emojis = crate::markdown::Formatted::parse(content).append_inline_preview_styled(
		&mut job,
		ui,
		13.0,
		colors.text,
		max_chars,
		users,
		Some(&source),
		crate::mentions::known_roles(state, channel),
		&state.channels,
	);
	(job, emojis)
}

fn build_mention_preview(
	ui: &egui::Ui,
	state: &State,
	message: &model::Message,
	max_chars: usize,
) -> PreviewContent {
	if message.is_system() {
		let text: String = crate::i18n::message_text(message)
			.split_whitespace()
			.collect::<Vec<_>>()
			.join(" ")
			.chars()
			.take(max_chars)
			.collect();
		if !text.is_empty() {
			return PreviewContent::Plain(text);
		}
	} else {
		let (job, emojis) = formatted_preview_from_text(
			ui,
			state,
			message.channel,
			&message.content,
			&message.mentions,
			max_chars,
		);
		if !job.text.trim().is_empty() || !emojis.is_empty() {
			return PreviewContent::Formatted { job, emojis };
		}
	}
	if !message.attachments.is_empty() {
		PreviewContent::Plain("[Attachment]".to_owned())
	} else if let Some(sticker) = message.sticker_items.first() {
		PreviewContent::Plain(sticker.name.clone())
	} else {
		PreviewContent::Plain("[Rich message]".to_owned())
	}
}

fn paint_preview_content(ui: &mut egui::Ui, preview: PreviewContent) {
	let colors = design::palette(ui);
	match preview {
		PreviewContent::Formatted { job, emojis } => {
			let (pos, galley, _) = egui::Label::new(job)
				.wrap()
				.selectable(false)
				.sense(egui::Sense::hover())
				.layout_in_ui(ui);
			ui.painter().galley(pos, galley.clone(), colors.text);
			crate::markdown::Formatted::paint_inline_preview_emojis(ui, pos, &galley, &emojis);
		}
		PreviewContent::Plain(text) => {
			ui.add(
				egui::Label::new(RichText::new(text).size(13.0).color(colors.text))
					.wrap()
					.selectable(false),
			);
		}
	}
}

impl InboxUi {
	pub fn toggle(&mut self, ctx: &egui::Context) {
		self.open = !self.open;
		if self.open {
			self.opened_frame = ctx.cumulative_frame_nr();
		}
	}

	pub fn open_unreads(&mut self, ctx: &egui::Context) {
		self.open = true;
		self.tab = Tab::Unreads;
		self.opened_frame = ctx.cumulative_frame_nr();
	}

	pub fn open_bookmarks(&mut self, ctx: &egui::Context) {
		self.open = true;
		self.tab = Tab::Bookmarks;
		self.opened_frame = ctx.cumulative_frame_nr();
	}

	pub fn show(
		&mut self,
		ctx: &egui::Context,
		anchor: egui::Rect,
		state: &mut State,
		bookmarks: &Bookmarks,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		if !self.open {
			return;
		}
		if !egui::Popup::is_any_open(ctx)
			&& ctx.memory(|m| m.top_modal_layer()).is_none()
			&& ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
		{
			self.open = false;
			return;
		}
		let viewport = ctx.content_rect();
		let width = 420.0_f32.min((viewport.width() - 24.0).max(260.0));
		let height = 520.0_f32.min((viewport.height() - 64.0).max(260.0));
		let min_x = viewport.left() + 12.0;
		let max_x = (viewport.right() - width - 12.0).max(min_x);
		let min_y = viewport.top() + 12.0;
		let max_y = (viewport.bottom() - height - 12.0).max(min_y);
		let pos = egui::pos2(
			(anchor.right() - width).clamp(min_x, max_x),
			(anchor.bottom() + 8.0).clamp(min_y, max_y),
		);
		let colors = design::palette_for(ctx);
		let area_id = egui::Id::unique("global-inbox-popover");
		let (opacity, y_offset) = design::popout_entrance(ctx, area_id);
		let response = egui::Area::new(area_id)
			.order(egui::Order::Foreground)
			.fixed_pos(pos + egui::vec2(0.0, y_offset))
			.show(ctx, |ui| {
				ui.multiply_opacity(opacity);
				egui::Frame::NONE
					.fill(colors.raised)
					.stroke(design::hairline(ui))
					.corner_radius(12)
					.shadow(ui.style().visuals.popup_shadow)
					.inner_margin(egui::Margin::same(14))
					.show(ui, |ui| {
						ui.set_width(width - 28.0);
						ui.set_min_height(height - 28.0);
						ui.set_max_height(height - 28.0);
						self.contents(ui, state, bookmarks, avatars, commands);
					});
			})
			.response;
		let just_opened = ctx.cumulative_frame_nr() <= self.opened_frame + 1;
		if !just_opened
			&& ctx.input(|i| i.pointer.primary_clicked())
			&& let Some(pointer) = ctx.input(|i| i.pointer.interact_pos())
			&& !response.rect.contains(pointer)
			&& !anchor.contains(pointer)
		{
			self.open = false;
		}
	}

	fn current_guild(&self, state: &State) -> Option<Id> {
		self.guild_only
			.then(|| state.selected.and_then(|c| state.channel(c)?.guild))
			.flatten()
	}

	fn request_mentions_refresh(&self, state: &mut State, commands: &mut Vec<Command>) {
		commands.push(state.request_mentions(MentionsQuery {
			guild: self.current_guild(state),
			roles: self.include_roles,
			everyone: self.include_everyone,
			limit: 25,
		}));
	}

	fn contents(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		bookmarks: &Bookmarks,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let (unread_count, _) = unread_counts(state);
		ui.horizontal(|ui| {
			ui.add(
				egui::Label::new(design::semibold(ui, "Inbox", 16.0).color(colors.text_strong))
					.selectable(false),
			);
			ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
				ui.spacing_mut().item_spacing.x = 6.0;
				if icons::button(ui, icons::Icon::Close, 24.0, "Close Inbox (Esc)").clicked() {
					self.open = false;
				}
				match self.tab {
					Tab::Unreads => {
						let can_clear = state.can_mark_all_read();
						if ui
							.add_enabled_ui(can_clear, |ui| {
								design::text_action(ui, "Mark all read")
							})
							.inner
							.clicked()
							&& let Some(cmd) = state.prepare_mark_all_read()
						{
							commands.push(cmd);
						}
					}
					Tab::Mentions => {
						let can_refresh =
							!state.demo && !state.mentions_inbox.loading && state.gateway_connected;
						if ui
							.add_enabled_ui(can_refresh, |ui| {
								icons::button(ui, icons::Icon::Reload, 24.0, "Refresh mentions")
							})
							.inner
							.clicked()
						{
							self.request_mentions_refresh(state, commands);
						}
					}
					Tab::Bookmarks => {}
				}
			});
		});
		ui.add_space(8.0);
		let unreads_label = if unread_count > 0 {
			format!("Unreads ({unread_count})")
		} else {
			"Unreads".to_owned()
		};
		let bookmarks_label = if !bookmarks.items.is_empty() {
			format!("Bookmarks ({})", bookmarks.items.len())
		} else {
			"Bookmarks".to_owned()
		};
		let tab_idx = match self.tab {
			Tab::Unreads => 0,
			Tab::Mentions => 1,
			Tab::Bookmarks => 2,
		};
		if let Some(next) = design::segmented(
			ui,
			&[unreads_label.as_str(), "Mentions", bookmarks_label.as_str()],
			tab_idx,
		) {
			self.tab = match next {
				0 => Tab::Unreads,
				1 => Tab::Mentions,
				_ => Tab::Bookmarks,
			};
			if self.tab == Tab::Mentions
				&& !state.demo
				&& !state.mentions_inbox.loaded
				&& !state.mentions_inbox.loading
				&& state.gateway_connected
			{
				self.request_mentions_refresh(state, commands);
			}
		}
		ui.add_space(8.0);
		design::card_divider(ui);
		ui.add_space(8.0);
		match self.tab {
			Tab::Unreads => self.unreads_tab(ui, state, commands),
			Tab::Mentions => self.mentions_tab(ui, state, avatars, commands),
			Tab::Bookmarks => self.bookmarks_tab(ui, state, bookmarks),
		}
	}

	fn unreads_tab(&mut self, ui: &mut egui::Ui, state: &mut State, commands: &mut Vec<Command>) {
		let colors = design::palette(ui);
		let items = sorted_unread_indices(state);
		if items.is_empty() {
			design::empty_state(
				ui,
				icons::Icon::Inbox,
				"All caught up",
				"You have no unread channels or messages.",
			);
			return;
		}
		let mut mark_read_channel: Option<Id> = None;
		let title_font = egui::FontId::new(13.5, design::semibold_family(ui.ctx()));
		let scope_font = egui::FontId::proportional(11.5);
		let badge_font = egui::FontId::proportional(11.0);
		let (title_h, scope_h) =
			ui.fonts_mut(|f| (f.row_height(&title_font), f.row_height(&scope_font)));
		let title_row_h = title_h.max(16.0);
		let stack_h = title_row_h + 2.0 + scope_h;
		let anim_time = ui.style().animation_time;
		let base_stroke = design::hairline(ui);
		ui.scope(|ui| {
			ui.spacing_mut().item_spacing.y = 0.0;
			egui::ScrollArea::vertical()
				.id_salt("inbox-unreads-scroll")
				.auto_shrink([false, false])
				.show_rows(ui, UNREAD_ROW_PITCH, items.len(), |ui, range| {
					ui.spacing_mut().item_spacing.y = 0.0;
					for entry in &items[range] {
						let channel = &state.channels[entry.idx];
						let channel_id = entry.id;
						let guild_id = entry.guild;
						let scope = channel_scope_label(state, channel);
						let title = unread_channel_label(state, channel);
						let channel_icon = (channel.guild.is_some())
							.then(|| crate::channel_pill::icon(channel, &state.channels));
						let (row_rect, _) = ui.allocate_exact_size(
							egui::vec2(ui.available_width(), UNREAD_ROW_PITCH),
							egui::Sense::hover(),
						);
						let card_rect = egui::Rect::from_min_size(
							row_rect.min,
							egui::vec2((row_rect.width() - 12.0).max(80.0), UNREAD_ROW_HEIGHT),
						);
						let card_id = ui.make_persistent_id(("inbox-unread", channel_id));
						let bg_slot = ui.painter().add(egui::Shape::Noop);
						let stroke_slot = ui.painter().add(egui::Shape::Noop);
						let inner = card_rect.shrink2(egui::vec2(12.0, 8.0));
						let can_mark = state.can_mark_channel_read(channel_id);
						let mut right_edge = inner.right();
						let check_rect = can_mark.then(|| {
							let r = egui::Rect::from_center_size(
								egui::pos2(right_edge - 13.0, inner.center().y),
								egui::Vec2::splat(26.0),
							);
							right_edge = r.left() - 6.0;
							r
						});
						let badge = (entry.mentions > 0).then(|| {
							let label = if entry.mentions > 99 {
								"99+".to_owned()
							} else {
								entry.mentions.to_string()
							};
							let w = (ui
								.painter()
								.layout_no_wrap(label.clone(), badge_font.clone(), Color32::WHITE)
								.size()
								.x
								+ 12.0)
								.max(20.0);
							let r = egui::Rect::from_center_size(
								egui::pos2(right_edge - w * 0.5, inner.center().y),
								egui::vec2(w, 18.0),
							);
							right_edge = r.left() - 8.0;
							(r, label)
						});
						let click_rect = egui::Rect::from_min_max(
							card_rect.min,
							egui::pos2(
								check_rect.map_or(card_rect.right(), |r| r.left() - 4.0),
								card_rect.bottom(),
							),
						);
						let card_resp = ui
							.interact(click_rect, card_id, egui::Sense::click())
							.on_hover_cursor(egui::CursorIcon::PointingHand);
						card_resp.widget_info(|| {
							egui::WidgetInfo::labeled(egui::Role::Button, true, title)
						});
						if let Some(check_rect) = check_rect
							&& design::in_rect_builder(
								ui,
								egui::UiBuilder::new()
									.id_salt(("inbox-unread-read", channel_id))
									.max_rect(check_rect),
								|ui| icons::button(ui, icons::Icon::Check, 26.0, "Mark as read"),
							)
							.clicked()
						{
							mark_read_channel = Some(channel_id);
						}
						let card_hovered =
							ui.rect_contains_pointer(card_rect) || card_resp.has_focus();
						let hover_t = ui.ctx().animate_bool_with_time(
							card_id.with("hover-t"),
							card_hovered,
							if card_hovered { 0.0 } else { anim_time },
						);
						ui.painter().set(
							bg_slot,
							egui::Shape::rect_filled(
								card_rect,
								10,
								colors.base.lerp_to_gamma(colors.hover, hover_t),
							),
						);
						let edge = if hover_t > 0.01 {
							egui::Stroke::new(
								base_stroke.width,
								base_stroke
									.color
									.lerp_to_gamma(colors.accent.gamma_multiply(0.75), hover_t),
							)
						} else {
							base_stroke
						};
						ui.painter().set(
							stroke_slot,
							egui::Shape::rect_stroke(card_rect, 10, edge, egui::StrokeKind::Inside),
						);
						if let Some((badge_rect, label)) = badge {
							ui.painter().rect_filled(badge_rect, 9, colors.badge_fill());
							design::paint_centered_text(
								ui.painter(),
								badge_rect,
								label,
								badge_font.clone(),
								Color32::WHITE,
							);
						}
						let text_rect = egui::Rect::from_min_max(
							inner.min,
							egui::pos2((right_edge - 4.0).max(inner.left() + 60.0), inner.bottom()),
						);
						let top_pad = ((text_rect.height() - stack_h) * 0.5).max(0.0);
						design::in_rect_builder(
							ui,
							egui::UiBuilder::new()
								.max_rect(egui::Rect::from_min_max(
									egui::pos2(text_rect.left(), text_rect.top() + top_pad),
									text_rect.max,
								))
								.layout(egui::Layout::top_down(egui::Align::LEFT)),
							|ui| {
								ui.set_width(text_rect.width());
								ui.spacing_mut().item_spacing.y = 2.0;
								// Reset interact_size.y from global style (~32px) so single-line
								// horizontal rows stay within `title_row_h` inside fixed cards.
								ui.spacing_mut().interact_size.y = 0.0;
								ui.allocate_ui_with_layout(
									egui::vec2(text_rect.width(), title_row_h),
									egui::Layout::left_to_right(egui::Align::Center),
									|ui| {
										ui.spacing_mut().item_spacing.x = 5.0;
										if let Some(icon) = channel_icon {
											icons::inline(ui, icon, 14.0, colors.muted);
										}
										ui.add(
											egui::Label::new(
												RichText::new(title)
													.font(title_font.clone())
													.color(colors.text_strong),
											)
											.truncate()
											.selectable(false),
										);
									},
								);
								ui.add(
									egui::Label::new(
										RichText::new(scope)
											.font(scope_font.clone())
											.color(colors.muted),
									)
									.truncate()
									.selectable(false),
								);
							},
						);
						if mark_read_channel != Some(channel_id) && card_resp.clicked() {
							self.jump_target = Some((guild_id, channel_id, None));
							self.open = false;
						}
					}
				});
		});
		if let Some(channel_id) = mark_read_channel
			&& let Some(cmd) = state.prepare_mark_channel_read(channel_id)
		{
			commands.push(cmd);
		}
	}

	fn mentions_tab(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let mut filter_changed = false;
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 6.0;
			let mut toggle_pill = |id: &str, label: &str, value: &mut bool| {
				if filter_chip(ui, id, label, *value).clicked() {
					*value = !*value;
					filter_changed = true;
				}
			};
			if state
				.selected
				.and_then(|c| state.channel(c)?.guild)
				.is_some()
			{
				toggle_pill("inbox-filter-guild", "This server", &mut self.guild_only);
			}
			toggle_pill("inbox-filter-roles", "Roles", &mut self.include_roles);
			toggle_pill(
				"inbox-filter-everyone",
				"@everyone",
				&mut self.include_everyone,
			);
		});
		if filter_changed && !state.demo && state.gateway_connected {
			self.request_mentions_refresh(state, commands);
		}
		ui.add_space(10.0);
		if state.demo {
			design::empty_state(
				ui,
				icons::Icon::Inbox,
				"Offline preview",
				"Recent account mentions are unavailable in offline preview mode.",
			);
			return;
		}
		if state.mentions_inbox.loading {
			crate::skeleton::cards(
				ui,
				"Loading mentions…",
				crate::skeleton::Card {
					height: 88.0,
					avatar: 32.0,
					gap: 8.0,
					lines: 2,
				},
				3,
			);
			return;
		}
		if let Some(err) = state.mentions_inbox.error {
			design::notice(ui, design::Level::Warning, err);
			ui.add_space(6.0);
			if design::button(ui, "Retry", design::ButtonKind::Outline).clicked()
				&& state.gateway_connected
			{
				self.request_mentions_refresh(state, commands);
			}
			return;
		}
		if state.mentions_inbox.items.is_empty() {
			design::empty_state(
				ui,
				icons::Icon::Inbox,
				"No recent mentions",
				"Messages mentioning you will show up here.",
			);
			return;
		}
		let messages = &state.mentions_inbox.items;
		egui::ScrollArea::vertical()
			.id_salt("inbox-mentions-scroll")
			.auto_shrink([false, false])
			.show(ui, |ui| {
				ui.set_width((ui.available_width() - 12.0).max(120.0));
				ui.spacing_mut().item_spacing.y = 8.0;
				for message in messages {
					let channel = state.channel(message.channel);
					let guild_id = channel.and_then(|c| c.guild);
					let guild_name = guild_id
						.and_then(|g| state.guild(g))
						.map(|g| g.name.as_str());
					let channel_icon = channel.map_or(icons::Icon::Hash, |c| {
						crate::channel_pill::icon(c, &state.channels)
					});
					let channel_label = match channel {
						Some(c) if c.guild.is_some() => c.name.clone(),
						Some(c) if c.kind == 1 => "Direct Message".to_owned(),
						Some(c) => state.conversation_name(c).to_owned(),
						None => format!("Channel {}", message.channel),
					};
					let timestamp = message_timestamp(message.id);
					let preview = build_mention_preview(ui, state, message, 180);
					let author_name = state.message_author_name(message);
					let card = clickable_card(ui, ("inbox-mention", message.id), |ui, hover_t| {
						let inner_w = ui.available_width();
						ui.spacing_mut().item_spacing.y = 0.0;
						ui.horizontal(|ui| {
							ui.spacing_mut().item_spacing.x = 8.0;
							let right_w = 46.0;
							let left_w = (inner_w - right_w - 8.0).max(60.0);
							paint_context_eyebrow(
								ui,
								channel_icon,
								&channel_label,
								guild_name,
								left_w,
								20.0,
							);
							let (jump_rect, _) = ui.allocate_exact_size(
								egui::vec2(right_w, 20.0),
								egui::Sense::hover(),
							);
							if ui.is_rect_visible(jump_rect) {
								if hover_t < 0.98 {
									let chevron_rect = egui::Rect::from_center_size(
										egui::pos2(jump_rect.right() - 6.0, jump_rect.center().y),
										egui::Vec2::splat(12.0),
									);
									icons::paint(
										ui.painter(),
										icons::Icon::ChevronRight,
										chevron_rect,
										colors.muted.gamma_multiply((1.0 - hover_t) * 0.6),
									);
								}
								if hover_t > 0.02 {
									ui.painter().rect(
										jump_rect,
										6,
										colors.raised.gamma_multiply(hover_t),
										egui::Stroke::new(
											1.0,
											colors.border.gamma_multiply(hover_t),
										),
										egui::StrokeKind::Inside,
									);
									design::paint_centered_text(
										ui.painter(),
										jump_rect,
										"Jump",
										egui::FontId::new(11.0, design::medium_family(ui.ctx())),
										colors.text_strong.gamma_multiply(hover_t),
									);
								}
							}
						});
						ui.add_space(6.0);
						paint_card_divider(ui);
						ui.add_space(8.0);
						ui.horizontal_top(|ui| {
							ui.spacing_mut().item_spacing.x = 10.0;
							let (slot, _) = ui
								.allocate_exact_size(egui::vec2(32.0, 34.0), egui::Sense::hover());
							design::in_rect(
								ui,
								egui::Rect::from_min_size(
									slot.min + egui::vec2(0.0, 2.0),
									egui::Vec2::splat(32.0),
								),
								|ui| {
									avatars.show_plain(ui, &message.author, 32.0, state.demo);
								},
							);
							let body_w = ui.available_width().max(80.0);
							ui.allocate_ui_with_layout(
								egui::vec2(body_w, 0.0),
								egui::Layout::top_down(egui::Align::LEFT),
								|ui| {
									ui.set_width(body_w);
									ui.spacing_mut().item_spacing.y = 4.0;
									paint_author_header(ui, author_name, &timestamp, body_w);
									paint_preview_content(ui, preview);
								},
							);
						});
					});
					if card.clicked() {
						self.jump_target = Some((guild_id, message.channel, Some(message.id)));
						self.open = false;
					}
				}
			});
	}

	fn bookmarks_tab(&mut self, ui: &mut egui::Ui, state: &State, bookmarks: &Bookmarks) {
		ui.horizontal(|ui| {
			let clearable = !self.filter.is_empty();
			let input_w = (ui.available_width() - if clearable { 34.0 } else { 0.0 }).max(80.0);
			ui.allocate_ui(egui::vec2(input_w, 0.0), |ui| {
				design::input(
					ui,
					egui::TextEdit::singleline(&mut self.filter)
						.align(egui::Align2::LEFT_CENTER)
						.hint_text("Filter saved messages…"),
				);
			});
			if clearable && icons::button(ui, icons::Icon::Close, 26.0, "Clear filter").clicked() {
				self.filter.clear();
			}
		});
		ui.add_space(8.0);
		let query = self.filter.trim().to_lowercase();
		let filtered: Vec<&model::bookmarks::Bookmark> = bookmarks
			.items
			.iter()
			.filter(|b| {
				query.is_empty()
					|| b.author.to_lowercase().contains(&query)
					|| b.channel_name.to_lowercase().contains(&query)
					|| b.snippet.to_lowercase().contains(&query)
			})
			.collect();
		if filtered.is_empty() {
			design::empty_state(
				ui,
				icons::Icon::Star,
				if bookmarks.items.is_empty() {
					"No saved bookmarks"
				} else {
					"No matching bookmarks"
				},
				if bookmarks.items.is_empty() {
					"Right-click any message and choose Save to Bookmarks."
				} else {
					"Try a different filter keyword."
				},
			);
			return;
		}
		egui::ScrollArea::vertical()
			.id_salt("inbox-bookmarks-scroll")
			.auto_shrink([false, false])
			.show(ui, |ui| {
				ui.set_width((ui.available_width() - 12.0).max(120.0));
				ui.spacing_mut().item_spacing.y = 8.0;
				for entry in filtered {
					let preview = if entry.snippet.is_empty() {
						PreviewContent::Plain("[Attachment or embed]".to_owned())
					} else {
						let (job, emojis) = formatted_preview_from_text(
							ui,
							state,
							entry.channel,
							&entry.snippet,
							&[],
							model::bookmarks::MAX_SNIPPET_CHARS,
						);
						if job.text.trim().is_empty() && emojis.is_empty() {
							PreviewContent::Plain(entry.snippet.clone())
						} else {
							PreviewContent::Formatted { job, emojis }
						}
					};
					let channel = state.channel(entry.channel);
					let guild_id = entry.guild.or_else(|| channel.and_then(|c| c.guild));
					let guild_name = guild_id
						.and_then(|g| state.guild(g))
						.map(|g| g.name.as_str());
					let channel_icon = channel.map_or(icons::Icon::Hash, |c| {
						crate::channel_pill::icon(c, &state.channels)
					});
					let clean_channel_name = {
						let raw = entry.channel_name.as_str();
						let stripped = if channel_icon == icons::Icon::Hash || guild_id.is_some() {
							raw.strip_prefix('#').unwrap_or(raw)
						} else {
							raw
						};
						if stripped.is_empty() {
							"Saved message"
						} else {
							stripped
						}
					};
					let timestamp = message_timestamp(entry.message);
					let (card_clicked, action_clicked) = bookmark_card(
						ui,
						("inbox-bookmark", entry.message),
						channel_icon,
						clean_channel_name,
						guild_name,
						54.0,
						|ui| {
							let mut clicked = false;
							if icons::button(ui, icons::Icon::Close, 24.0, "Remove bookmark")
								.clicked()
							{
								clicked = true;
								self.remove_bookmark = Some(entry.message);
							}
							if icons::button(ui, icons::Icon::Copy, 24.0, "Copy message").clicked()
							{
								clicked = true;
								design::copy_text(
									ui.ctx(),
									entry.snippet.clone(),
									"Copied message",
								);
							}
							clicked
						},
						|ui, inner_w| {
							ui.spacing_mut().item_spacing.y = 4.0;
							paint_author_header(ui, &entry.author, &timestamp, inner_w);
							paint_preview_content(ui, preview);
						},
					);
					if !action_clicked && card_clicked {
						self.jump_target = Some((entry.guild, entry.channel, Some(entry.message)));
						self.open = false;
					}
				}
			});
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn mention_preview_resolves_user_role_and_everyone_mentions() {
		let mut state = test_support::demo_state();
		let channel_id = Id(20);
		let guild_id = state.channel(channel_id).unwrap().guild.unwrap();
		let mut snapshot = test_support::permission_snapshot(&state);
		if let Some(guild) = snapshot.guilds.iter_mut().find(|g| g.id == guild_id)
			&& let Some(mut role) = guild
				.roles
				.as_ref()
				.and_then(|roles| roles.first())
				.cloned()
		{
			role.id = Id(777);
			role.name = "Moderators".into();
			role.color = 0xe91e63;
			role.position = 5;
			guild.roles.get_or_insert_with(Vec::new).push(role);
		}
		state.permissions.replace(snapshot).unwrap();
		let base_msg = state.timeline.iter().next().unwrap().clone();
		let mentioned_user = model::User {
			id: Id(1_573_200_017_374_707_744),
			name: "Alex".into(),
			..base_msg.author.clone()
		};
		let message = model::Message {
			id: Id(9001),
			channel: channel_id,
			content: "hi <@1573200017374707744> check <@&777> and @everyone".into(),
			mentions: vec![mentioned_user],
			mention_roles: vec![Id(777)],
			mention_everyone: true,
			..base_msg
		};
		let ctx = egui::Context::default();
		let mut preview = None;
		ctx.run_ui(egui::RawInput::default(), |ui| {
			preview = Some(build_mention_preview(ui, &state, &message, 180));
		})
		.drop_without_applying_deltas();
		let PreviewContent::Formatted { job, .. } = preview.expect("formatted preview") else {
			panic!("expected formatted preview content");
		};
		assert!(
			!job.text.contains("<@"),
			"raw mention left in: {}",
			job.text
		);
		for expected in ["@Alex", "@Moderators", "@everyone"] {
			let byte_pos = job
				.text
				.find(expected)
				.unwrap_or_else(|| panic!("missing {expected} in {}", job.text));
			let section = job
				.sections
				.iter()
				.find(|section| usize::from(section.byte_range.start) == byte_pos)
				.unwrap_or_else(|| panic!("missing section for {expected}"));
			assert_ne!(
				section.format.background,
				Color32::TRANSPARENT,
				"expected pill background on {expected}"
			);
			assert!(
				section.format.background_margin.left > 0
					&& section.format.background_margin.right > 0,
				"expected horizontal pill padding on {expected}"
			);
		}
	}

	#[test]
	fn message_timestamp_skips_synthetic_small_ids() {
		assert!(message_timestamp(Id(9001)).is_empty());
		assert!(!message_timestamp(Id(1_300_000_000_000_000_000)).is_empty());
	}

	#[test]
	fn sorted_unread_indices_prioritizes_mentions_and_breaks_ties() {
		let mut state = test_support::demo_state();
		for channel in &mut state.channels {
			channel.last_message = Some(Id(1000));
		}
		state
			.apply_read_state(client_core::read_state::Event::Snapshot {
				partial: false,
				entries: Some(vec![
					(Id(20), Some(Id(500)), 0),
					(Id(21), Some(Id(500)), 3),
					(Id(22), Some(Id(500)), 1),
					(Id(29), Some(Id(500)), 0),
				]),
				version: None,
			})
			.unwrap();
		let ordered = sorted_unread_indices(&state);
		assert!(ordered.len() >= 4);
		assert_eq!(ordered[0].id, Id(21));
		assert_eq!(ordered[0].mentions, 3);
		assert_eq!(ordered[1].id, Id(22));
		assert_eq!(ordered[1].mentions, 1);
		for pair in ordered.windows(2) {
			let a = &pair[0];
			let b = &pair[1];
			assert!(a.mentions >= b.mentions);
			if a.mentions == b.mentions {
				let ca = &state.channels[a.idx];
				let cb = &state.channels[b.idx];
				let key_a = (
					channel_scope_label(&state, ca),
					unread_channel_label(&state, ca),
					a.id.0,
				);
				let key_b = (
					channel_scope_label(&state, cb),
					unread_channel_label(&state, cb),
					b.id.0,
				);
				assert!(key_a <= key_b);
			}
		}
	}

	#[test]
	fn unreads_tab_separates_cards_without_vertical_overlap() {
		let mut state = test_support::demo_state();
		for channel in &mut state.channels {
			channel.last_message = Some(Id(1000));
		}
		state
			.apply_read_state(client_core::read_state::Event::Snapshot {
				partial: false,
				entries: Some(vec![
					(Id(20), Some(Id(500)), 0),
					(Id(21), Some(Id(500)), 2),
					(Id(22), Some(Id(500)), 0),
					(Id(29), Some(Id(500)), 1),
				]),
				version: None,
			})
			.unwrap();
		let items = sorted_unread_indices(&state);
		let first_title = unread_channel_label(&state, &state.channels[items[0].idx]).to_owned();
		let first_scope = channel_scope_label(&state, &state.channels[items[0].idx]).to_owned();
		let second_title = unread_channel_label(&state, &state.channels[items[1].idx]).to_owned();
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut inbox = InboxUi::default();
		inbox.open_unreads(&ctx);
		let mut commands = Vec::new();
		let mut row_rects = Vec::new();
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(420.0, 520.0),
				)),
				..Default::default()
			},
			|ui| {
				ui.set_width(392.0);
				ui.set_min_height(400.0);
				inbox.unreads_tab(ui, &mut state, &mut commands);
			},
		);
		let mut first_title_bounds = None;
		let mut first_scope_bounds = None;
		for shape in &output.shapes {
			if let egui::epaint::Shape::Text(text) = &shape.shape {
				let content = text.galley.job.text.as_str();
				if content == first_title || content == second_title {
					row_rects.push((content.to_owned(), text.pos.y));
				}
				if content == first_title && first_title_bounds.is_none() {
					let size = text.galley.rect.size();
					first_title_bounds = Some((text.pos.y, text.pos.y + size.y));
				} else if content == first_scope && first_scope_bounds.is_none() {
					let size = text.galley.rect.size();
					first_scope_bounds = Some((text.pos.y, text.pos.y + size.y));
				}
			}
		}
		output.drop_without_applying_deltas();
		let first_y = row_rects
			.iter()
			.find(|(t, _)| t == &first_title)
			.expect("first unread card rendered")
			.1;
		let second_y = row_rects
			.iter()
			.find(|(t, _)| t == &second_title)
			.expect("second unread card rendered")
			.1;
		assert!(
			second_y - first_y >= UNREAD_ROW_HEIGHT + UNREAD_ROW_GAP - 1.0,
			"cards stacked/overlapped: first_y={first_y}, second_y={second_y}"
		);
		let (_, title_bottom) = first_title_bounds.expect("first title bounds");
		let (scope_top, scope_bottom) = first_scope_bounds.expect("first scope bounds");
		let card_bottom = first_y - 12.0 + UNREAD_ROW_HEIGHT;
		assert!(
			scope_top > title_bottom - 1.0
				&& scope_bottom <= card_bottom
				&& scope_bottom <= UNREAD_ROW_HEIGHT,
			"scope label must sit below title inside the unread card: title_bottom={title_bottom}, scope=({scope_top}..{scope_bottom}), card_height={UNREAD_ROW_HEIGHT}"
		);
	}
}
