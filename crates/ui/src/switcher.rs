use crate::{avatars::Avatars, design, icons};
use client_core::State;
use model::{Channel, Id};
use std::collections::{HashSet, VecDeque};

const QUERY_CHARS: usize = 128;
const QUERY_BYTES: usize = QUERY_CHARS * 4;
const RESULTS: usize = 20;
const RECENT_CAP: usize = 16;

#[derive(Default)]
pub(super) struct Switcher {
	open: bool,
	query: String,
	selected: usize,
	focus: bool,
	previous_focus: Option<egui::Id>,
	composing: bool,
	/// Results for `searched`, rebuilt when the query changes and at most once a second otherwise.
	choices: Vec<Candidate>,
	searched: Option<(String, f64)>,
	recent: VecDeque<Id>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
	Text,
	Forum,
	Voice,
	Direct,
	Group,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueryFilter {
	Text,
	Voice,
	Direct,
}

fn parse_query_filter(query: &str) -> (Option<QueryFilter>, &str) {
	let trimmed = query.trim_start();
	if let Some(rest) = trimmed.strip_prefix('#') {
		(Some(QueryFilter::Text), rest)
	} else if let Some(rest) = trimmed.strip_prefix('@') {
		(Some(QueryFilter::Direct), rest)
	} else if let Some(rest) = trimmed.strip_prefix('!') {
		(Some(QueryFilter::Voice), rest)
	} else {
		(None, query)
	}
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Target {
	Channel(Id),
	Friend(Id),
}

struct Candidate {
	target: Target,
	kind: Kind,
	stage: bool,
	name: String,
	scope: String,
	current: bool,
	recent: bool,
	unread: bool,
	mentions: u32,
	voice_count: usize,
	user: Option<model::User>,
}

impl Candidate {
	/// Full accessible label; also what tests and screen readers see.
	fn label(&self) -> String {
		let kind = match self.kind {
			Kind::Text => "#",
			Kind::Forum => "Forum",
			Kind::Voice => "switcher-kind-voice-roster",
			Kind::Direct | Kind::Group => "",
		};
		let prefix = crate::i18n::translate_if_key(kind);
		if prefix.is_empty() {
			format!("{} · {}", self.name, self.scope)
		} else {
			format!("{prefix} {} · {}", self.name, self.scope)
		}
	}
}

pub(super) fn bounded(value: &str) -> String {
	value.chars().take(QUERY_CHARS).collect()
}

pub(super) struct ModalKeys {
	pub blocked: bool,
	pub up: bool,
	pub down: bool,
	pub enter: bool,
	pub escape: bool,
}

pub(super) fn restore_modal_focus(
	ctx: &egui::Context,
	modal_name: &'static str,
	previous_focus: &mut Option<egui::Id>,
) {
	let modal = ctx.memory(|memory| memory.top_modal_layer());
	if modal.is_none() {
		if let Some(id) = previous_focus.take() {
			ctx.memory_mut(|memory| memory.request_focus(id));
		}
	} else if modal
		== Some(egui::LayerId::new(
			egui::Order::Foreground,
			egui::Id::unique(modal_name),
		)) {
		// Finish the modal's closing pass before restoring or changing focus.
		ctx.request_repaint();
	}
}

pub(super) fn modal_nav_keys(
	ctx: &egui::Context,
	query_id: egui::Id,
	composing: &mut bool,
) -> (ModalKeys, bool) {
	// Idle Wayland/Fcitx emits empty preedits; only real composition or its dismissal
	// frame should block navigation or Enter.
	let ime_frame =
		*composing || ctx.input(|input| input.events.iter().any(crate::ime_updates_text));
	ctx.input(|input| {
		for event in &input.events {
			match event {
				egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
					*composing = !text.is_empty();
				}
				egui::Event::Ime(egui::ImeEvent::Commit(_)) => *composing = false,
				_ => {}
			}
		}
	});
	let blocked = *composing || ime_frame;
	let query_focused = ctx.memory(|memory| memory.focused()) == Some(query_id);
	let (up, down, enter, escape) = ctx.input_mut(|input| {
		if blocked {
			input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
			return (false, false, false, false);
		}
		(
			query_focused && input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
			query_focused && input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
			query_focused && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
			input.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
		)
	});
	// Cancel directional focus scheduled by egui before widgets consume this frame's keys.
	if up || down {
		ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
	}
	(
		ModalKeys {
			blocked,
			up,
			down,
			enter,
			escape,
		},
		query_focused,
	)
}

pub(super) fn modal_shell(
	ctx: &egui::Context,
	modal_name: &'static str,
) -> (egui::Modal, design::ModalMotion, bool, i8) {
	let narrow = ctx.content_rect().width() < 420.0;
	let margin: i8 = if narrow { 12 } else { 16 };
	let modal_id = egui::Id::unique(modal_name);
	let motion = design::modal_motion(ctx, modal_id);
	let modal = egui::Modal::new(modal_id)
		.backdrop_color(crate::dialog::backdrop_faded(ctx, motion.eased))
		.frame(design::fade_frame(
			crate::dialog::frame(ctx).inner_margin(margin),
			motion.opacity,
		));
	(modal, motion, narrow, margin)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn modal_query_bar(
	ui: &mut egui::Ui,
	modal_id: egui::Id,
	query_id: egui::Id,
	query: &mut String,
	focus: &mut bool,
	query_focused: bool,
	height: f32,
	font_size: f32,
	hint: &str,
	accessible_name: &str,
	max_chars: usize,
	max_bytes: usize,
) -> bool {
	let colors = design::palette(ui);
	let focus_t = ui.ctx().animate_bool_with_time(
		modal_id.with("query-focus-t"),
		query_focused,
		design::anim_time(ui.ctx(), 0.1),
	);
	let hairline = design::hairline(ui);
	let mut changed = false;
	egui::Frame::new()
		.fill(colors.raised)
		.stroke(egui::Stroke::new(
			egui::lerp(hairline.width..=1.5, focus_t),
			hairline
				.color
				.lerp_to_gamma(colors.accent.gamma_multiply(0.85), focus_t),
		))
		.corner_radius(10)
		.inner_margin(egui::Margin::symmetric(12, 0))
		.show(ui, |ui| {
			ui.set_height(height);
			ui.horizontal_centered(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				icons::inline(
					ui,
					icons::Icon::Search,
					18.0,
					colors.muted.lerp_to_gamma(colors.text_strong, focus_t),
				);
				let input = ui.add(
					egui::TextEdit::singleline(query)
						.align(egui::Align2::LEFT_CENTER)
						.id(query_id)
						.event_filter(egui::EventFilter {
							horizontal_arrows: true,
							vertical_arrows: true,
							escape: true,
							..Default::default()
						})
						.frame(egui::Frame::NONE)
						.font(egui::FontId::proportional(font_size))
						.hint_text(hint)
						.char_limit(max_chars)
						.desired_width(ui.available_width().max(60.0)),
				);
				let input = input.accessible_name(accessible_name);
				if *focus {
					input.request_focus();
					*focus = false;
				}
				changed = input.changed();
			});
		});
	if query.chars().count() > max_chars {
		*query = query.chars().take(max_chars).collect();
	}
	if query.capacity() > max_bytes {
		*query = std::mem::take(query).into_boxed_str().into_string();
	}
	changed
}

pub(super) fn step_selection(selected: &mut usize, len: usize, up: bool, down: bool) {
	*selected = (*selected).min(len.saturating_sub(1));
	if len > 0 {
		if down {
			*selected = (*selected + 1) % len;
		}
		if up {
			*selected = (*selected + len - 1) % len;
		}
	}
}

/// Writes `bounded(value).to_lowercase()` into `buffer`, allocating only for non-ASCII text.
fn lowercase_bounded_into(buffer: &mut String, value: &str) {
	buffer.clear();
	if value.is_ascii() {
		buffer.push_str(&value[..value.len().min(QUERY_CHARS)]);
		buffer.make_ascii_lowercase();
	} else {
		let end = value
			.char_indices()
			.nth(QUERY_CHARS)
			.map_or(value.len(), |(index, _)| index);
		buffer.push_str(&value[..end].to_lowercase());
	}
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
	let mut chars = needle.chars();
	let Some(mut expected) = chars.next() else {
		return true;
	};
	for ch in haystack.chars() {
		if ch == expected {
			match chars.next() {
				Some(next) => expected = next,
				None => return true,
			}
		}
	}
	false
}

pub(super) fn word_match_score(label: &str, word: &str) -> u32 {
	if label.starts_with(word)
		|| label
			.split(|ch: char| !ch.is_alphanumeric())
			.any(|part| !part.is_empty() && part.starts_with(word))
	{
		3
	} else if label.contains(word) {
		2
	} else if is_subsequence(label, word) {
		1
	} else {
		0
	}
}

fn labels_match_score<'a>(
	labels: impl Iterator<Item = &'a str>,
	words: &[&str],
	label: &mut String,
	matched: &mut [u32],
) -> Option<u32> {
	if words.is_empty() {
		return Some(0);
	}
	matched.fill(0);
	for (index, value) in labels.enumerate() {
		lowercase_bounded_into(label, value);
		let primary_bonus = u32::from(index == 0);
		for (word, best) in words.iter().zip(matched.iter_mut()) {
			let base = word_match_score(label, word);
			if base > 0 {
				*best = (*best).max(base + primary_bonus);
			}
		}
	}
	matched
		.iter()
		.all(|&score| score > 0)
		.then(|| matched.iter().sum())
}

pub(super) fn highlight_spans(name: &str, words: &[&str]) -> Vec<(usize, usize)> {
	if words.is_empty() || name.is_empty() {
		return Vec::new();
	}
	let mut lower_chars = Vec::with_capacity(name.len().min(QUERY_CHARS));
	for (byte_start, ch) in name.char_indices() {
		let byte_end = byte_start + ch.len_utf8();
		for lower in ch.to_lowercase() {
			lower_chars.push((byte_start, byte_end, lower));
		}
	}
	let mut spans = Vec::new();
	for word in words {
		let needle: Vec<char> = word.chars().collect();
		if needle.is_empty() || needle.len() > lower_chars.len() {
			continue;
		}
		if let Some(pos) = lower_chars
			.windows(needle.len())
			.position(|window| window.iter().zip(&needle).all(|(entry, &n)| entry.2 == n))
		{
			let start = lower_chars[pos].0;
			let end = lower_chars[pos + needle.len() - 1].1;
			spans.push((start, end));
			continue;
		}
		let mut sub = Vec::with_capacity(needle.len());
		let mut cursor = 0usize;
		for &(start, end, ch) in &lower_chars {
			if ch == needle[cursor] {
				sub.push((start, end));
				cursor += 1;
				if cursor == needle.len() {
					break;
				}
			}
		}
		if cursor == needle.len() {
			spans.extend(sub);
		}
	}
	spans.sort_unstable();
	let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
	for (start, end) in spans {
		if let Some(last) = merged.last_mut()
			&& start <= last.1
		{
			last.1 = last.1.max(end);
		} else {
			merged.push((start, end));
		}
	}
	merged
}

/// Whether every lowercase query word appears in the conversation, server or recipient names.
pub(super) fn channel_matches(
	state: &State,
	channel: &Channel,
	words: &[&str],
	label: &mut String,
	matched: &mut [bool],
) -> bool {
	let mut scores = vec![0u32; matched.len()];
	let ok = channel_match_score(state, channel, words, label, &mut scores).is_some();
	for (hit, score) in matched.iter_mut().zip(scores) {
		*hit = score > 0;
	}
	ok
}

fn channel_match_score(
	state: &State,
	channel: &Channel,
	words: &[&str],
	label: &mut String,
	matched: &mut [u32],
) -> Option<u32> {
	let guild = channel
		.guild
		.and_then(|id| state.guild(id))
		.map(|guild| guild.name.as_str());
	let recipients = channel.guild.is_none().then(|| {
		channel.recipients.iter().take(64).flat_map(|user| {
			[
				Some(user.name.as_str()),
				state.friend(user.id).map(|friend| friend.name.as_str()),
				state.friend_nickname(user.id),
				state.friend_username(user.id),
			]
			.into_iter()
			.flatten()
		})
	});
	let labels = std::iter::once(channel.name.as_str())
		.chain(guild)
		.chain(recipients.into_iter().flatten());
	labels_match_score(labels, words, label, matched)
}

#[cfg(test)]
fn candidates(state: &State, query: &str) -> Vec<Candidate> {
	let recent = VecDeque::new();
	candidates_with_recent(state, query, &recent)
}

fn voice_participant_count(state: &State, channel: Id) -> usize {
	let roster_count = state
		.voice
		.roster
		.iter()
		.filter(|entry| entry.channel == channel)
		.count();
	let active_count = state
		.voice
		.active
		.as_ref()
		.filter(|call| call.channel == channel)
		.map_or(0, |call| call.participants.len());
	roster_count.max(active_count)
}

fn candidates_with_recent(state: &State, query: &str, recent: &VecDeque<Id>) -> Vec<Candidate> {
	let query = bounded(query).to_lowercase();
	let (filter, search_text) = parse_query_filter(&query);
	let words: Vec<_> = search_text.split_whitespace().collect();
	// One reused buffer instead of a lowercase copy of every label per keystroke.
	let mut label = String::new();
	let mut matched = vec![0u32; words.len()];
	let mut found: Vec<(u32, &Channel)> = state
		.channels
		.iter()
		.filter(|c| {
			client_core::navigable(c)
				&& state.can_view(c.id)
				&& match filter {
					None => true,
					Some(QueryFilter::Text) => c.guild.is_some() && !matches!(c.kind, 2 | 13),
					Some(QueryFilter::Voice) => matches!(c.kind, 2 | 13),
					Some(QueryFilter::Direct) => c.guild.is_none(),
				}
		})
		.filter_map(|c| {
			channel_match_score(state, c, &words, &mut label, &mut matched).map(|score| (score, c))
		})
		.collect();
	// Current conversation first when browsing; otherwise score, current, MRU, activity.
	recent_first(&mut found, RESULTS, |(score, c)| {
		let recent_rank = recent
			.iter()
			.position(|id| *id == c.id)
			.map_or(0, |idx| RECENT_CAP - idx);
		if words.is_empty() {
			(0u32, Some(c.id) == state.selected, recent_rank, activity(c))
		} else {
			(
				*score,
				Some(c.id) == state.selected,
				recent_rank,
				activity(c),
			)
		}
	});
	let mut choices: Vec<_> = found
		.into_iter()
		.map(|(_, channel)| {
			let name = state.conversation_name(channel);
			let name = if name.is_empty() && channel.guild.is_none() {
				channel.recipients.first().map_or_else(
					|| crate::i18n::translate("switcher-kind-direct-message"),
					|user| state.user_display_name(user).to_owned(),
				)
			} else {
				name.to_owned()
			};
			let scope = channel.guild.and_then(|id| state.guild(id)).map_or_else(
				|| {
					crate::i18n::translate(if channel.guild.is_some() {
						"switcher-kind-server"
					} else if channel.kind == 3 {
						"switcher-kind-group-direct-message"
					} else {
						"switcher-kind-direct-message"
					})
				},
				|g| g.name.clone(),
			);
			let stage = channel.kind == 13;
			let kind = if matches!(channel.kind, 2 | 13) {
				Kind::Voice
			} else if matches!(channel.kind, 15 | 16) {
				Kind::Forum
			} else if channel.guild.is_some() {
				Kind::Text
			} else if channel.kind == 3 {
				Kind::Group
			} else {
				Kind::Direct
			};
			let (unread, mentions) = crate::notifications::row_activity(state, channel, true);
			let voice_count = if kind == Kind::Voice {
				voice_participant_count(state, channel.id)
			} else {
				0
			};
			Candidate {
				target: Target::Channel(channel.id),
				kind,
				stage,
				name: bounded(&name),
				scope: bounded(&scope),
				current: Some(channel.id) == state.selected,
				recent: recent.contains(&channel.id),
				unread,
				mentions,
				voice_count,
				user: if kind == Kind::Direct {
					channel.recipients.first().cloned()
				} else {
					None
				},
			}
		})
		.collect();
	if choices.len() == RESULTS || !matches!(filter, None | Some(QueryFilter::Direct)) {
		return choices;
	}
	// Only one-to-one DMs suppress friend rows; at most the retained 4,000 friend IDs.
	let direct_friends: HashSet<_> = state
		.channels
		.iter()
		.filter(|channel| channel.guild.is_none() && channel.kind == 1)
		.flat_map(|channel| channel.recipients.iter().take(64))
		.filter(|user| state.friend(user.id).is_some())
		.map(|user| user.id)
		.collect();
	let mut matched_friends: Vec<(u32, &model::User)> = Vec::new();
	for user in state.friends() {
		if direct_friends.contains(&user.id) {
			continue;
		}
		let labels = [
			Some(user.name.as_str()),
			state.friend_nickname(user.id),
			state.friend_username(user.id),
		]
		.into_iter()
		.flatten();
		if let Some(score) = labels_match_score(labels, &words, &mut label, &mut matched) {
			matched_friends.push((score, user));
		}
	}
	let remaining = RESULTS - choices.len();
	recent_first(&mut matched_friends, remaining, |(score, user)| {
		(*score, user.id)
	});
	for (_, user) in matched_friends {
		choices.push(Candidate {
			target: Target::Friend(user.id),
			kind: Kind::Direct,
			stage: false,
			name: bounded(state.user_display_name(user)),
			scope: bounded(state.friend_username(user.id).unwrap_or("Friend")),
			current: false,
			recent: false,
			unread: false,
			mentions: 0,
			voice_count: 0,
			user: Some(user.clone()),
		});
		if choices.len() == RESULTS {
			break;
		}
	}
	choices
}

fn keep_order(mut found: Vec<Candidate>, shown: Option<&[Target]>) -> Vec<Candidate> {
	if let Some(shown) = shown {
		found.sort_by_key(|c| {
			shown
				.iter()
				.position(|target| *target == c.target)
				.unwrap_or(usize::MAX)
		});
	}
	found
}

/// Snowflake of the latest known activity; a channel's own ID when it has no messages yet.
pub(super) fn activity(channel: &Channel) -> Id {
	channel.last_message.unwrap_or(channel.id).max(channel.id)
}

/// Keeps the `limit` highest-ranked items, highest first.
pub(super) fn recent_first<T, K: Ord>(items: &mut Vec<T>, limit: usize, rank: impl Fn(&T) -> K) {
	if items.len() > limit {
		items.select_nth_unstable_by(limit, |a, b| rank(b).cmp(&rank(a)));
		items.truncate(limit);
	}
	items.sort_by_key(|item| std::cmp::Reverse(rank(item)));
}

/// Small rounded chip that names a key in the footer legend.
pub(super) fn key_hint(ui: &mut egui::Ui, keys: &str, colors: design::Palette) {
	egui::Frame::new()
		.fill(colors.raised)
		.stroke(egui::Stroke::new(1.0, colors.border))
		.corner_radius(4)
		.inner_margin(egui::Margin::symmetric(5, 1))
		.show(ui, |ui| {
			ui.label(
				egui::RichText::new(keys)
					.size(11.0)
					.color(colors.text)
					.family(design::medium_family(ui.ctx())),
			);
		});
}

pub(super) fn layout_highlighted(
	painter: &egui::Painter,
	text: &str,
	words: &[&str],
	font_id: egui::FontId,
	color: egui::Color32,
	accent: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
	let spans = highlight_spans(text, words);
	if spans.is_empty() {
		return painter.layout(text.to_owned(), font_id, color, f32::INFINITY);
	}
	let mut job = egui::text::LayoutJob::default();
	job.wrap.max_width = f32::INFINITY;
	let base_fmt = egui::TextFormat {
		font_id: font_id.clone(),
		color,
		..Default::default()
	};
	let hi_fmt = egui::TextFormat {
		font_id,
		color: accent,
		..Default::default()
	};
	let mut cursor = 0usize;
	for (start, end) in spans {
		if start > cursor {
			job.append(&text[cursor..start], 0.0, base_fmt.clone());
		}
		job.append(&text[start..end], 0.0, hi_fmt.clone());
		cursor = end;
	}
	if cursor < text.len() {
		job.append(&text[cursor..], 0.0, base_fmt);
	}
	painter.layout_job(job)
}

fn result_row(
	ui: &mut egui::Ui,
	choice: &Candidate,
	words: &[&str],
	selected: bool,
	enabled: bool,
	avatars: &mut Avatars,
	demo: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let height = 46.0;
	let width = ui.available_width();
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2(width, height),
		if enabled {
			egui::Sense::click()
		} else {
			egui::Sense::hover()
		},
	);
	let response = if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	};
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, choice.label())
	});
	if !ui.is_rect_visible(rect) {
		return response;
	}
	{
		let painter = ui.painter();
		let hovered = enabled && (response.hovered() || response.has_focus());
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("switcher-row-hover"),
			hovered && !selected,
			if hovered && !selected {
				0.0
			} else {
				ui.style().animation_time
			},
		);
		if selected || (enabled && response.is_pointer_button_down_on()) {
			painter.rect_filled(rect, 8, colors.selected);
		} else if hover_t > 0.01 {
			painter.rect_filled(rect, 8, colors.hover.gamma_multiply(hover_t));
		}
		if response.has_focus() {
			design::paint_focus_ring(ui, rect, 8);
		}
	}
	let text = if enabled {
		colors.text_strong
	} else {
		colors.muted
	};
	let dim = if enabled {
		colors.muted
	} else {
		colors.muted.gamma_multiply(0.7)
	};
	let icon_size = 32.0;
	let icon_rect = egui::Rect::from_center_size(
		egui::pos2(rect.left() + 10.0 + icon_size / 2.0, rect.center().y),
		egui::Vec2::splat(icon_size),
	);
	match choice.kind {
		Kind::Direct => {
			if let Some(user) = &choice.user {
				avatars.paint_user(ui, user, icon_size, icon_rect, demo);
			} else {
				design::paint_avatar(ui, &choice.name, icon_size, icon_rect);
			}
		}
		Kind::Group => {
			let painter = ui.painter();
			painter.circle_filled(icon_rect.center(), icon_size / 2.0, colors.accent);
			icons::paint(
				painter,
				icons::Icon::People,
				icon_rect.shrink(8.0),
				colors.accent_text,
			);
		}
		Kind::Text | Kind::Forum | Kind::Voice => {
			let painter = ui.painter();
			painter.rect_filled(icon_rect, 8, colors.raised);
			let icon = match choice.kind {
				Kind::Voice if choice.stage => icons::Icon::Megaphone,
				Kind::Voice => icons::Icon::Speaker,
				Kind::Forum => icons::Icon::Forum,
				_ => icons::Icon::Hash,
			};
			icons::paint(
				painter,
				icon,
				icon_rect.shrink(7.0),
				if selected { text } else { dim },
			);
		}
	}
	let painter = ui.painter();
	let mut right = rect.right() - 10.0;
	let pill_tag = |right: &mut f32,
	                label: String,
	                fill: egui::Color32,
	                fg: egui::Color32,
	                stroke: Option<egui::Stroke>| {
		let font = egui::FontId::new(10.0, design::semibold_family(ui.ctx()));
		let galley = painter.layout_no_wrap(label, font, fg);
		let size = galley.size();
		let tag = egui::Rect::from_center_size(
			egui::pos2(*right - size.x / 2.0 - 6.0, rect.center().y),
			size + egui::vec2(12.0, 6.0),
		);
		painter.rect_filled(tag, 4, fill);
		if let Some(stroke) = stroke {
			painter.rect_stroke(tag, 4, stroke, egui::StrokeKind::Inside);
		}
		painter.galley(tag.min + egui::vec2(6.0, 3.0), galley, fg);
		*right = tag.left() - 6.0;
	};
	if choice.current {
		pill_tag(
			&mut right,
			"CURRENT".to_owned(),
			colors.accent,
			colors.accent_text,
			None,
		);
	} else if choice.recent && choice.mentions == 0 {
		pill_tag(
			&mut right,
			"RECENT".to_owned(),
			colors.raised,
			dim,
			Some(design::hairline(ui)),
		);
	}
	if choice.mentions > 0 {
		let label = if choice.mentions > 99 {
			"99+".to_owned()
		} else {
			choice.mentions.to_string()
		};
		pill_tag(
			&mut right,
			label,
			colors.badge_fill(),
			egui::Color32::WHITE,
			None,
		);
	} else if choice.unread && !choice.current {
		let dot = egui::pos2(right - 4.0, rect.center().y);
		painter.circle_filled(dot, 3.5, colors.accent);
		right = dot.x - 10.0;
	}
	if choice.kind == Kind::Voice && choice.voice_count > 0 {
		let count_label = choice.voice_count.to_string();
		let font = egui::FontId::new(11.0, design::semibold_family(ui.ctx()));
		let galley = painter.layout_no_wrap(count_label, font, dim);
		let pill_w = galley.size().x + 24.0;
		let pill_rect = egui::Rect::from_center_size(
			egui::pos2(right - pill_w / 2.0, rect.center().y),
			egui::vec2(pill_w, 20.0),
		);
		painter.rect_filled(pill_rect, 6, colors.raised);
		painter.rect_stroke(pill_rect, 6, design::hairline(ui), egui::StrokeKind::Inside);
		let icon_rect = egui::Rect::from_center_size(
			egui::pos2(pill_rect.left() + 10.0, pill_rect.center().y),
			egui::Vec2::splat(12.0),
		);
		icons::paint(painter, icons::Icon::People, icon_rect, dim);
		painter.galley(
			egui::pos2(
				icon_rect.right() + 4.0,
				pill_rect.center().y - galley.size().y / 2.0,
			),
			galley,
			dim,
		);
		right = pill_rect.left() - 6.0;
	}
	let text_left = icon_rect.right() + 10.0;
	let text_width = (right - text_left).max(1.0);
	let name_font = egui::FontId::new(15.0, design::semibold_family(ui.ctx()));
	let name = layout_highlighted(painter, &choice.name, words, name_font, text, colors.accent);
	let scope_text = if choice.stage {
		format!("{} · Stage", choice.scope)
	} else if choice.kind == Kind::Voice {
		format!("{} · Voice", choice.scope)
	} else {
		choice.scope.clone()
	};
	let scope = painter.layout(
		scope_text,
		egui::FontId::proportional(12.0),
		dim,
		f32::INFINITY,
	);
	let name_height = name.size().y;
	let total = name_height + scope.size().y + 1.0;
	let top = rect.center().y - total / 2.0;
	let clip = egui::Rect::from_min_size(
		egui::pos2(text_left, rect.top()),
		egui::vec2(text_width, height),
	);
	let clipped = painter.with_clip_rect(clip);
	clipped.galley(egui::pos2(text_left, top), name, text);
	clipped.galley(egui::pos2(text_left, top + name_height + 1.0), scope, dim);
	response
}

impl Switcher {
	pub(super) fn is_open(&self) -> bool {
		self.open
	}

	pub(super) fn is_composing(&self) -> bool {
		self.composing
	}

	pub(super) fn dismiss(&mut self, ctx: &egui::Context, restore: bool) {
		if self.open {
			self.close(ctx, restore);
		}
	}

	pub(super) fn record_recent(&mut self, channel: Id) {
		if self.recent.front().copied() == Some(channel) {
			return;
		}
		self.recent.retain(|id| *id != channel);
		self.recent.push_front(channel);
		self.recent.truncate(RECENT_CAP);
		self.searched = None;
	}

	pub(super) fn open(&mut self, ctx: &egui::Context) {
		if self.open {
			return;
		}
		self.open = true;
		self.query.clear();
		self.selected = 0;
		self.focus = true;
		self.composing = false;
		self.searched = None;
		self.previous_focus = ctx.memory(|memory| memory.focused());
	}

	fn close(&mut self, ctx: &egui::Context, restore: bool) {
		self.open = false;
		self.query.clear();
		self.composing = false;
		self.choices = Vec::new();
		self.searched = None;
		if !restore {
			self.previous_focus = None;
		}
		ctx.request_repaint();
	}

	pub(super) fn show(
		&mut self,
		ctx: &egui::Context,
		state: &State,
		avatars: &mut Avatars,
	) -> Option<Target> {
		if !self.open {
			restore_modal_focus(ctx, "conversation-switcher", &mut self.previous_focus);
			return None;
		}
		let query_id = egui::Id::unique("conversation-switcher-query");
		let (keys, query_focused) = modal_nav_keys(ctx, query_id, &mut self.composing);
		let blocked = keys.blocked;
		let (up, down, enter) = (keys.up, keys.down, keys.enter);
		let mut target = None;
		let mut cancel = keys.escape;
		let colors = design::palette_for(ctx);
		let modal_id = egui::Id::unique("conversation-switcher");
		let (modal, motion, narrow, margin) = modal_shell(ctx, "conversation-switcher");
		let response = modal.show(ctx, |ui| {
			ui.multiply_opacity(motion.opacity);
			ui.set_width(
				(ctx.content_rect().width() - f32::from(margin) * 2.0 - 32.0).clamp(200.0, 560.0),
			);
			ui.spacing_mut().item_spacing.y = 8.0;
			let changed = modal_query_bar(
				ui,
				modal_id,
				query_id,
				&mut self.query,
				&mut self.focus,
				query_focused,
				48.0,
				16.0,
				&crate::i18n::translate("switcher-show-where-would-you-like-to-go"),
				&crate::i18n::translate("find-conversation"),
				QUERY_CHARS,
				QUERY_BYTES,
			);
			if changed {
				self.selected = 0;
			}
			if blocked {
				ui.label(
					egui::RichText::new(crate::i18n::translate(
						"switcher-show-finish-composing-text-before-opening-or-closing",
					))
					.size(12.0)
					.color(colors.warning),
				);
			}
			let now = ui.input(|input| input.time);
			if self
				.searched
				.as_ref()
				.is_none_or(|(query, at)| *query != self.query || !(0.0..1.0).contains(&(now - at)))
			{
				let same_query = self
					.searched
					.as_ref()
					.is_some_and(|(query, _)| *query == self.query);
				let shown: Vec<Target> = self.choices.iter().map(|c| c.target).collect();
				let highlighted = self.choices.get(self.selected).map(|c| c.target);
				self.choices = keep_order(
					candidates_with_recent(state, &self.query, &self.recent),
					same_query.then_some(shown.as_slice()),
				);
				if let Some(index) = highlighted
					.filter(|_| same_query)
					.and_then(|target| self.choices.iter().position(|c| c.target == target))
				{
					self.selected = index;
				}
				self.searched = Some((self.query.clone(), now));
			}
			let query_lower = bounded(&self.query).to_lowercase();
			let (_, search_text) = parse_query_filter(&query_lower);
			let query_words: Vec<_> = search_text.split_whitespace().collect();
			let choices = &self.choices;
			step_selection(&mut self.selected, choices.len(), up, down);
			if !choices.is_empty() && enter {
				target = Some(choices[self.selected].target);
			}
			ui.add_space(2.0);
			ui.label(design::eyebrow(
				ui,
				crate::i18n::translate_if_key(if self.query.trim().is_empty() {
					"switcher-show-conversations-and-friends"
				} else {
					"switcher-show-results"
				}),
				colors.muted,
			));
			ui.spacing_mut().item_spacing.y = 2.0;
			if choices.is_empty() {
				egui::Frame::new()
					.inner_margin(egui::Margin::symmetric(0, 18))
					.show(ui, |ui| {
						ui.vertical_centered(|ui| {
							icons::inline(ui, icons::Icon::Search, 28.0, colors.muted);
							ui.add_space(6.0);
							ui.label(
								design::semibold(
									ui,
									crate::i18n::translate(
										"switcher-show-no-conversations-or-friends-match",
									),
									14.0,
								)
								.color(colors.text),
							);
							ui.label(
								egui::RichText::new(crate::i18n::translate(
									"switcher-show-try-a-channel-server-or-person-name",
								))
								.size(12.0)
								.color(colors.muted),
							);
						});
					});
			}
			egui::ScrollArea::vertical()
				.max_height((ctx.content_rect().height() - 220.0).clamp(88.0, 400.0))
				.show(ui, |ui| {
					let layout = *ui.layout();
					design::scroll_gutter(ui, "switcher-results", 12.0, 80.0, layout, |ui| {
						for (index, choice) in choices.iter().enumerate() {
							let selected = self.selected == index;
							let row = ui
								.push_id(choice.target, |ui| {
									result_row(
										ui,
										choice,
										&query_words,
										selected,
										!blocked,
										avatars,
										state.demo,
									)
								})
								.inner;
							if selected && (up || down || changed) {
								row.scroll_to_me(Some(egui::Align::Center));
							}
							if row.has_focus() {
								self.selected = index;
								if row.gained_focus() {
									row.scroll_to_me(Some(egui::Align::Center));
								}
							}
							if row.clicked() {
								target = Some(choice.target);
							}
						}
					});
				});
			ui.add_space(6.0);
			ui.spacing_mut().item_spacing.y = 8.0;
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 4.0;
				if !narrow {
					for (keys, action) in [
						("↑↓", "switcher-footer-choose"),
						("↵", "switcher-footer-open"),
						("Esc", "switcher-show-close"),
					] {
						key_hint(ui, keys, colors);
						ui.label(
							egui::RichText::new(crate::i18n::translate(action))
								.size(12.0)
								.color(colors.muted),
						);
						ui.add_space(6.0);
					}
				}
				ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
					ui.add_enabled_ui(!blocked, |ui| {
						if design::button(ui, "switcher-show-close", design::ButtonKind::Outline)
							.clicked()
						{
							cancel = true;
						}
					});
				});
			});
		});
		design::apply_modal_transform(
			ctx,
			response.response.layer_id,
			response.response.rect,
			motion,
		);
		if !blocked && response.backdrop_response.clicked() {
			cancel = true;
		}
		if cancel || target.is_some() {
			self.close(ctx, cancel);
		}
		if cancel { None } else { target }
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn state() -> State {
		let mut state = test_support::demo_state();
		state.channels = (1..=30)
			.map(|id| Channel {
				user_limit: None,
				slowmode: 0,
				id: Id(id),
				guild: None,
				parent_id: None,
				position: 0,
				name: format!("Room {id}"),
				kind: 1,
				recipients: vec![model::User {
					id: Id(90),
					name: "Žofie Example".into(),
					avatar: None,
					webhook: false,
					kind: Default::default(),
					discriminator: 0,
					primary_guild: None,
					cosmetics: None,
				}],
				member_list_id: None,
				tags: None,
				message_count: None,
				icon: None,
				last_message: None,
			})
			.collect();
		state.selected = Some(Id(25));
		state
	}

	#[test]
	fn search_is_bounded_scoped_and_matches_words_across_labels() {
		let mut state = state();
		assert_eq!(candidates(&state, "").len(), RESULTS);
		assert_eq!(candidates(&state, "")[0].target, Target::Channel(Id(25)));
		assert_eq!(
			candidates(&state, "ROOM 17 ŽOFIE")[0].target,
			Target::Channel(Id(17))
		);
		state.channels[16].kind = 4;
		assert!(candidates(&state, "room 17").is_empty());
		state.channels[16].kind = 0;
		state.channels[16].guild = Some(Id(999));
		assert!(candidates(&state, "room 17").is_empty());
		let guild = state.guilds[0].id;
		state.guilds[0].name = "Synthetic Server".into();
		state.channels[16].guild = Some(guild);
		state.channels[16].kind = 2;
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		let voice = candidates(&state, "SERVER ROOM 17");
		assert_eq!(voice.len(), 1);
		assert_eq!(voice[0].target, Target::Channel(Id(17)));
		assert!(voice[0].label().contains("Voice · roster"));
		state.channels[0].name = "🦀".repeat(1000);
		assert!(bounded(&state.channels[0].name).len() <= 512);
		assert!(
			candidates(&state, "")
				.iter()
				.all(|c| c.label().len() <= 1100)
		);
	}

	#[test]
	fn a_refresh_keeps_the_shown_order_while_new_activity_arrives() {
		let mut state = state();
		let shown: Vec<Target> = candidates(&state, "").iter().map(|c| c.target).collect();
		state.channels[0].last_message = Some(Id(10_000));
		assert_eq!(
			candidates(&state, "")[1].target,
			Target::Channel(Id(1)),
			"a fresh ranking moves the active room"
		);
		let refreshed: Vec<Target> = keep_order(candidates(&state, ""), Some(&shown))
			.iter()
			.map(|c| c.target)
			.collect();
		let kept: Vec<Target> = refreshed
			.iter()
			.copied()
			.filter(|target| shown.contains(target))
			.collect();
		let expected: Vec<Target> = shown
			.iter()
			.copied()
			.filter(|target| kept.contains(target))
			.collect();
		assert_eq!(kept, expected);
		assert_eq!(refreshed.last(), Some(&Target::Channel(Id(1))));
	}

	fn key(key: egui::Key) -> egui::Event {
		egui::Event::Key {
			key,
			physical_key: None,
			pressed: true,
			repeat: false,
			modifiers: egui::Modifiers::NONE,
		}
	}

	#[test]
	fn idle_ime_events_do_not_block_navigation() {
		let ctx = egui::Context::default();
		let state = state();
		let mut switcher = Switcher::default();
		let mut avatars = Avatars::default();
		switcher.open(&ctx);
		let mut frame = |events| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(340.0, 480.0),
					)),
					events,
					..Default::default()
				},
				|_ui| {
					switcher.show(&ctx, &state, &mut avatars);
				},
			);
			output.drop_without_applying_deltas();
		};
		frame(vec![]);
		for idle in [
			egui::Event::Ime(egui::ImeEvent::Preedit {
				text: String::new(),
				active_range_chars: None,
			}),
			egui::Event::Ime(egui::ImeEvent::Preedit {
				text: String::new(),
				active_range_chars: Some(0..0),
			}),
			egui::Event::Ime(egui::ImeEvent::Commit(String::new())),
		] {
			switcher.open(&ctx);
			let mut target = None;
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(340.0, 480.0),
					)),
					events: vec![idle, key(egui::Key::Enter)],
					..Default::default()
				},
				|_ui| target = switcher.show(&ctx, &state, &mut avatars),
			);
			output.drop_without_applying_deltas();
			assert!(
				target.is_some() && !switcher.is_open(),
				"idle IME events must not block Enter (the source of the flicker)"
			);
		}
	}

	#[test]
	fn ime_dismissal_frame_does_not_open_a_conversation() {
		let ctx = egui::Context::default();
		let state = state();
		let mut switcher = Switcher::default();
		let mut avatars = Avatars::default();
		switcher.open(&ctx);
		let mut frame = |events, switcher: &mut Switcher, target: &mut Option<Target>| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(340.0, 480.0),
					)),
					events,
					..Default::default()
				},
				|_ui| *target = switcher.show(&ctx, &state, &mut avatars),
			);
			output.drop_without_applying_deltas();
		};
		let mut target = None;
		frame(vec![], &mut switcher, &mut target);
		assert!(!candidates(&state, &switcher.query).is_empty());
		frame(
			vec![egui::Event::Ime(egui::ImeEvent::Preedit {
				text: "Ž".into(),
				active_range_chars: None,
			})],
			&mut switcher,
			&mut target,
		);
		assert!(switcher.composing);
		for dismissal in [
			egui::Event::Ime(egui::ImeEvent::Preedit {
				text: String::new(),
				active_range_chars: None,
			}),
			egui::Event::Ime(egui::ImeEvent::Commit(String::new())),
		] {
			switcher.composing = true;
			let mut target = None;
			frame(
				vec![dismissal, key(egui::Key::Enter)],
				&mut switcher,
				&mut target,
			);
			assert!(
				target.is_none() && switcher.is_open(),
				"the frame ending a composition must swallow Enter, not open a result"
			);
		}
	}

	#[test]
	fn keyboard_selection_composition_and_cancel_restore_focus() {
		for dark in [false, true] {
			let ctx = egui::Context::default();
			ctx.set_visuals(if dark {
				egui::Visuals::dark()
			} else {
				egui::Visuals::light()
			});
			let state = state();
			let mut switcher = Switcher::default();
			let mut avatars = Avatars::default();
			let prior = egui::Id::unique("previous-input");
			ctx.memory_mut(|memory| memory.request_focus(prior));
			switcher.open(&ctx);
			let mut previous_text = String::from("Unsent draft");
			let mut frame = |switcher: &mut Switcher, events| {
				let mut result = None;
				let output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(340.0, 480.0),
						)),
						events,
						..Default::default()
					},
					|ui| {
						result = switcher.show(&ctx, &state, &mut avatars);
						ui.add(egui::TextEdit::singleline(&mut previous_text).id(prior));
					},
				);
				output.drop_without_applying_deltas();
				result
			};
			assert_eq!(frame(&mut switcher, vec![]), None);
			assert_eq!(frame(&mut switcher, vec![key(egui::Key::ArrowDown)]), None);
			assert_eq!(
				ctx.memory(|m| m.focused()),
				Some(egui::Id::unique("conversation-switcher-query"))
			);
			assert_eq!(
				frame(&mut switcher, vec![key(egui::Key::Enter)]),
				Some(Target::Channel(Id(30)))
			);
			assert!(!switcher.is_open());
			ctx.memory_mut(|memory| memory.request_focus(prior));
			switcher.open(&ctx);
			frame(&mut switcher, vec![]);
			assert_eq!(
				frame(
					&mut switcher,
					vec![
						egui::Event::Ime(egui::ImeEvent::Preedit {
							text: "Ž".into(),
							active_range_chars: None
						}),
						key(egui::Key::Enter)
					]
				),
				None
			);
			assert!(switcher.is_open());
			assert_eq!(frame(&mut switcher, vec![key(egui::Key::Enter)]), None);
			assert!(switcher.is_open());
			let outside = egui::pos2(2.0, 2.0);
			frame(
				&mut switcher,
				vec![
					egui::Event::PointerMoved(outside),
					egui::Event::PointerButton {
						pos: outside,
						button: egui::PointerButton::Primary,
						pressed: true,
						modifiers: egui::Modifiers::NONE,
					},
					egui::Event::PointerButton {
						pos: outside,
						button: egui::PointerButton::Primary,
						pressed: false,
						modifiers: egui::Modifiers::NONE,
					},
				],
			);
			assert!(
				switcher.is_open(),
				"Backdrop must not send a later IME commit to the composer"
			);
			assert_eq!(
				frame(
					&mut switcher,
					vec![
						egui::Event::Ime(egui::ImeEvent::Commit("Ž".into())),
						key(egui::Key::Enter)
					]
				),
				None
			);
			assert!(switcher.is_open());
			assert!(!candidates(&state, &switcher.query).is_empty());
			frame(&mut switcher, vec![key(egui::Key::Escape)]);
			assert!(!switcher.is_open());
			for _ in 0..3 {
				if switcher.previous_focus.is_none() {
					break;
				}
				frame(&mut switcher, vec![]);
			}
			assert!(
				switcher.previous_focus.is_none(),
				"Closed modal must release pending focus restoration"
			);
			assert_eq!(ctx.memory(|m| m.focused()), Some(prior));
			switcher.open(&ctx);
			frame(&mut switcher, vec![]);
			frame(&mut switcher, vec![key(egui::Key::Tab)]);
			frame(&mut switcher, vec![key(egui::Key::Tab)]);
			assert_eq!(
				frame(&mut switcher, vec![key(egui::Key::Enter)]),
				Some(Target::Channel(Id(30))),
				"Enter must activate the focused result"
			);
			switcher.open(&ctx);
			switcher.query = "Room 17".into();
			frame(&mut switcher, vec![]);
			frame(&mut switcher, vec![key(egui::Key::Tab)]);
			frame(&mut switcher, vec![key(egui::Key::Tab)]);
			assert_eq!(
				frame(&mut switcher, vec![key(egui::Key::Enter)]),
				None,
				"Focused Close must never open a result"
			);
			assert!(!switcher.is_open());
			switcher.open(&ctx);
			frame(&mut switcher, vec![]);
			frame(&mut switcher, vec![egui::Event::Paste("🦀".repeat(10_000))]);
			assert_eq!(switcher.query.chars().count(), QUERY_CHARS);
			assert!(switcher.query.len() <= QUERY_BYTES);
			assert!(switcher.query.capacity() <= QUERY_BYTES);
			frame(
				&mut switcher,
				vec![egui::Event::Ime(egui::ImeEvent::Preedit {
					text: "Ž".into(),
					active_range_chars: None,
				})],
			);
			assert!(switcher.composing);
			let dismissed = egui::Event::Ime(egui::ImeEvent::Preedit {
				text: String::new(),
				active_range_chars: None,
			});
			assert_eq!(
				frame(&mut switcher, vec![dismissed, key(egui::Key::Enter)]),
				None
			);
			assert!(!switcher.composing);
			assert!(switcher.is_open());
			frame(&mut switcher, vec![key(egui::Key::Escape)]);
			assert!(!switcher.is_open());
		}
	}

	#[test]
	fn stage_channels_fuzzy_ranking_mru_cap_and_unicode_highlights() {
		let mut state = state();
		let guild = state.guilds[0].id;
		state.guilds[0].name = "Town Hall".into();
		state.channels[16].guild = Some(guild);
		state.channels[16].kind = 13;
		state.channels[16].name = "Town Stage".into();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();

		let fuzzy = candidates(&state, "twnstg");
		assert_eq!(
			fuzzy.first().map(|c| c.target),
			Some(Target::Channel(Id(17)))
		);
		assert!(fuzzy[0].stage);

		let spans = highlight_spans("Žofie Room 17", &["žf", "rm"]);
		for (start, end) in &spans {
			assert!("Žofie Room 17".is_char_boundary(*start));
			assert!("Žofie Room 17".is_char_boundary(*end));
		}
		assert!(!spans.is_empty());

		let mut switcher = Switcher::default();
		for id in 1..=25u64 {
			switcher.record_recent(Id(id));
		}
		assert_eq!(switcher.recent.len(), RECENT_CAP);
		assert_eq!(switcher.recent.front().copied(), Some(Id(25)));
	}

	#[test]
	fn prefix_filters_forum_channels_and_dm_labels() {
		let mut state = state();
		let guild = state.guilds[0].id;
		state.guilds[0].name = "Town Hall".into();
		state.channels[16].guild = Some(guild);
		state.channels[16].kind = 0;
		state.channels[16].name = "announcements".into();
		state.channels[17].guild = Some(guild);
		state.channels[17].kind = 15;
		state.channels[17].name = "help-forum".into();
		state.channels[18].guild = Some(guild);
		state.channels[18].kind = 2;
		state.channels[18].name = "lounge".into();
		state.channels[19].guild = Some(guild);
		state.channels[19].kind = 13;
		state.channels[19].name = "town-stage".into();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();

		let text_only = candidates(&state, "#");
		assert!(!text_only.is_empty());
		assert!(
			text_only
				.iter()
				.all(|c| matches!(c.kind, Kind::Text | Kind::Forum))
		);
		let forum = text_only
			.iter()
			.find(|c| c.target == Target::Channel(Id(18)))
			.expect("forum channel included under #");
		assert!(forum.kind == Kind::Forum);

		let voice_only = candidates(&state, "!");
		assert_eq!(voice_only.len(), 2);
		assert!(voice_only.iter().all(|c| c.kind == Kind::Voice));

		let direct_only = candidates(&state, "@");
		assert!(!direct_only.is_empty());
		assert!(direct_only.iter().all(|c| c.kind == Kind::Direct));
		assert!(!direct_only[0].label().starts_with(char::is_whitespace));
	}
}
