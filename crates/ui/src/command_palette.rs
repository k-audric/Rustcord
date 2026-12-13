//! Spotlight-style Command Palette (`Ctrl+Shift+P` / `Cmd+Shift+P`) for theme presets,
//! navigation, layout toggles, voice controls, and notification actions.
use crate::{design, icons, switcher};
use client_core::State;
use model::Id;

const QUERY_CHARS: usize = 96;
const QUERY_BYTES: usize = QUERY_CHARS * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
	ThemeVariant(design::Variant),
	OpenSwitcher,
	OpenInbox,
	OpenBookmarks,
	OpenSettings,
	OpenProfileSettings,
	OpenEvents,
	OpenThreads,
	ToggleMemberList,
	ToggleCompactMode,
	ToggleVoiceMute,
	ToggleVoiceDeafen,
	DisconnectVoice,
	OpenSoundboard,
	MarkServerRead,
	MarkAllRead,
}

#[derive(Default)]
pub(super) struct CommandPalette {
	open: bool,
	query: String,
	selected: usize,
	focus: bool,
	previous_focus: Option<egui::Id>,
	composing: bool,
}

struct Entry {
	action: Action,
	category: &'static str,
	label: &'static str,
	keywords: &'static str,
	shortcut: Option<&'static str>,
	badge: Option<String>,
	active: bool,
	icon: icons::Icon,
}

fn bounded(value: &str) -> String {
	value.chars().take(QUERY_CHARS).collect()
}

fn entries(
	state: &State,
	guild: Option<Id>,
	compact_messages: bool,
	custom_theme_active: bool,
) -> Vec<Entry> {
	let active_variant = (!custom_theme_active).then(design::variant);
	let mut items = Vec::with_capacity(20);
	for (variant, label, keywords) in [
		(
			design::Variant::Graphite,
			"Theme: Graphite",
			"appearance preset color dark graphite",
		),
		(
			design::Variant::Frost,
			"Theme: Frost",
			"appearance preset color light frost",
		),
		(
			design::Variant::Sakura,
			"Theme: Sakura",
			"appearance preset color pink blossom sakura",
		),
		(
			design::Variant::Standard,
			"Theme: Rustcord Dark",
			"appearance preset color dark default rustcord",
		),
		(
			design::Variant::Eclipse,
			"Theme: Eclipse OLED",
			"appearance preset color dark black oled eclipse",
		),
		(
			design::Variant::Slate,
			"Theme: Slate",
			"appearance preset color dark blue grey slate",
		),
		(
			design::Variant::Nightfall,
			"Theme: Nightfall",
			"appearance preset color dark gradient blue purple nightfall",
		),
		(
			design::Variant::Ember,
			"Theme: Ember",
			"appearance preset color dark gradient red crimson ember",
		),
		(
			design::Variant::Verdant,
			"Theme: Verdant",
			"appearance preset color dark gradient green forest verdant",
		),
		(
			design::Variant::Afterglow,
			"Theme: Afterglow",
			"appearance preset color dark gradient orange sunset afterglow",
		),
	] {
		let current = active_variant == Some(variant);
		items.push(Entry {
			action: Action::ThemeVariant(variant),
			category: "Theme",
			label,
			keywords,
			shortcut: None,
			badge: current.then(|| "ACTIVE".to_owned()),
			active: current,
			icon: icons::Icon::Sparkle,
		});
	}
	items.push(Entry {
		action: Action::OpenSwitcher,
		category: "Navigate",
		label: "Quick Switcher — Jump to Channel or DM",
		keywords: "switch channel dm search go",
		shortcut: Some(if cfg!(target_os = "macos") {
			"Cmd+K"
		} else {
			"Ctrl+K"
		}),
		badge: None,
		active: false,
		icon: icons::Icon::Search,
	});
	items.push(Entry {
		action: Action::OpenInbox,
		category: "Navigate",
		label: "Open Global Inbox (Unreads & Mentions)",
		keywords: "notifications unread mentions messages",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::Inbox,
	});
	items.push(Entry {
		action: Action::OpenBookmarks,
		category: "Navigate",
		label: "Open Saved Bookmarks",
		keywords: "bookmarks saved messages pins",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::Star,
	});
	items.push(Entry {
		action: Action::OpenSettings,
		category: "Navigate",
		label: "Open Settings",
		keywords: "preferences config audio appearance",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::Gear,
	});
	items.push(Entry {
		action: Action::OpenProfileSettings,
		category: "Account",
		label: "Edit Global & Server Profile",
		keywords: "avatar banner bio nickname server profile",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::Profile,
	});
	if guild.is_some() {
		items.push(Entry {
			action: Action::OpenEvents,
			category: "Server",
			label: "Open Server Scheduled Events",
			keywords: "events schedule rsvp stage calendar",
			shortcut: None,
			badge: None,
			active: false,
			icon: icons::Icon::Calendar,
		});
	}
	let supports_threads = state
		.selected
		.and_then(|id| state.channel(id))
		.is_some_and(|channel| {
			channel.guild.is_some()
				&& matches!(channel.kind, 0 | 5 | 15 | 16)
				&& state.can_archive(channel.id, model::archives::Kind::Public)
		});
	if supports_threads {
		items.push(Entry {
			action: Action::OpenThreads,
			category: "Navigate",
			label: "Open Thread Browser",
			keywords: "threads archived active drawer",
			shortcut: None,
			badge: None,
			active: false,
			icon: icons::Icon::Threads,
		});
	}
	items.push(Entry {
		action: Action::ToggleMemberList,
		category: "View",
		label: "Toggle Member List / Profile Sidebar",
		keywords: "members sidebar panel hide show",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::People,
	});
	items.push(Entry {
		action: Action::ToggleCompactMode,
		category: "View",
		label: "Toggle Compact / Cozy Message Density",
		keywords: "density spacing chat compact cozy layout",
		shortcut: None,
		badge: Some(if compact_messages {
			"COMPACT".to_owned()
		} else {
			"COZY".to_owned()
		}),
		active: compact_messages,
		icon: icons::Icon::Hash,
	});
	if let Some(call) = state.voice.active.as_ref() {
		let self_muted = call.self_muted();
		items.push(Entry {
			action: Action::ToggleVoiceMute,
			category: "Voice",
			label: "Toggle Microphone Mute",
			keywords: "mic mute unmute voice audio call",
			shortcut: None,
			badge: Some(if self_muted {
				"MUTED".to_owned()
			} else {
				"LIVE".to_owned()
			}),
			active: self_muted,
			icon: if self_muted {
				icons::Icon::MicrophoneSlash
			} else {
				icons::Icon::Microphone
			},
		});
		items.push(Entry {
			action: Action::ToggleVoiceDeafen,
			category: "Voice",
			label: "Toggle Voice Deafen",
			keywords: "deafen audio headphones voice call",
			shortcut: None,
			badge: call.deafened.then(|| "DEAFENED".to_owned()),
			active: call.deafened,
			icon: if call.deafened {
				icons::Icon::HeadphonesSlash
			} else {
				icons::Icon::Headphones
			},
		});
		items.push(Entry {
			action: Action::OpenSoundboard,
			category: "Voice",
			label: "Open Voice Soundboard",
			keywords: "soundboard audio clips effects",
			shortcut: None,
			badge: None,
			active: false,
			icon: icons::Icon::Soundboard,
		});
		items.push(Entry {
			action: Action::DisconnectVoice,
			category: "Voice",
			label: "Disconnect from Voice Call",
			keywords: "leave hangup call disconnect",
			shortcut: None,
			badge: None,
			active: false,
			icon: icons::Icon::HangUp,
		});
	}
	if guild.is_some() {
		items.push(Entry {
			action: Action::MarkServerRead,
			category: "Notifications",
			label: "Mark Current Server Read",
			keywords: "ack clear unread server guild",
			shortcut: None,
			badge: None,
			active: false,
			icon: icons::Icon::Check,
		});
	}
	items.push(Entry {
		action: Action::MarkAllRead,
		category: "Notifications",
		label: "Mark All Servers & DMs Read",
		keywords: "ack clear all unread notifications",
		shortcut: None,
		badge: None,
		active: false,
		icon: icons::Icon::Check,
	});
	items
}

fn match_entries(items: Vec<Entry>, words: &[&str]) -> Vec<Entry> {
	if words.is_empty() {
		return items;
	}
	let mut scored: Vec<(u32, Entry)> = items
		.into_iter()
		.filter_map(|entry| {
			let label_low = entry.label.to_lowercase();
			let category_low = entry.category.to_lowercase();
			let keywords_low = entry.keywords.to_lowercase();
			let mut total = 0u32;
			for word in words {
				let label_score = switcher::word_match_score(&label_low, word);
				let cat_score = if category_low.contains(word) { 2 } else { 0 };
				let kw_score = if keywords_low
					.split_whitespace()
					.any(|kw| kw.starts_with(word) || kw.contains(word))
				{
					2
				} else {
					0
				};
				let best = [
					if label_score > 0 { label_score + 2 } else { 0 },
					cat_score,
					kw_score,
				]
				.into_iter()
				.max()
				.unwrap_or(0);
				if best == 0 {
					return None;
				}
				total = total.saturating_add(best);
			}
			Some((total, entry))
		})
		.collect();
	scored.sort_by_key(|a| std::cmp::Reverse(a.0));
	scored.into_iter().map(|(_, entry)| entry).collect()
}

fn entry_row(
	ui: &mut egui::Ui,
	entry: &Entry,
	words: &[&str],
	selected: bool,
	enabled: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let height = 42.0;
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
		egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, entry.label)
	});
	if !ui.is_rect_visible(rect) {
		return response;
	}
	let hovered = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("palette-row-hover"),
		hovered && !selected,
		if hovered && !selected {
			0.0
		} else {
			ui.style().animation_time
		},
	);
	let painter = ui.painter();
	if selected || (enabled && response.is_pointer_button_down_on()) {
		painter.rect_filled(rect, 8, colors.selected);
	} else if hover_t > 0.01 {
		painter.rect_filled(rect, 8, colors.hover.gamma_multiply(hover_t));
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 8);
	}
	let icon_size = 28.0;
	let icon_rect = egui::Rect::from_center_size(
		egui::pos2(rect.left() + 10.0 + icon_size / 2.0, rect.center().y),
		egui::Vec2::splat(icon_size),
	);
	painter.rect_filled(
		icon_rect,
		7,
		colors.raised.lerp_to_gamma(colors.hover, hover_t),
	);
	icons::paint(
		painter,
		entry.icon,
		icon_rect.shrink(6.0),
		if entry.active || selected {
			colors.accent
		} else {
			colors.muted
		},
	);

	let mut right = rect.right() - 10.0;
	if let Some(shortcut) = entry.shortcut {
		let font = egui::FontId::new(11.0, design::medium_family(ui.ctx()));
		let galley = painter.layout_no_wrap(shortcut.to_owned(), font, colors.muted);
		let tag = egui::Rect::from_center_size(
			egui::pos2(right - galley.size().x / 2.0 - 6.0, rect.center().y),
			galley.size() + egui::vec2(12.0, 6.0),
		);
		painter.rect_filled(tag, 4, colors.raised);
		painter.rect_stroke(tag, 4, design::hairline(ui), egui::StrokeKind::Inside);
		painter.galley(tag.min + egui::vec2(6.0, 3.0), galley, colors.muted);
		right = tag.left() - 6.0;
	}
	if let Some(badge) = &entry.badge {
		let font = egui::FontId::new(10.0, design::semibold_family(ui.ctx()));
		let (fill, fg, stroke) = if entry.active {
			(colors.accent, colors.accent_text, None)
		} else {
			(colors.raised, colors.muted, Some(design::hairline(ui)))
		};
		let galley = painter.layout_no_wrap(badge.clone(), font, fg);
		let tag = egui::Rect::from_center_size(
			egui::pos2(right - galley.size().x / 2.0 - 6.0, rect.center().y),
			galley.size() + egui::vec2(12.0, 6.0),
		);
		painter.rect_filled(tag, 4, fill);
		if let Some(stroke) = stroke {
			painter.rect_stroke(tag, 4, stroke, egui::StrokeKind::Inside);
		}
		painter.galley(tag.min + egui::vec2(6.0, 3.0), galley, fg);
		right = tag.left() - 6.0;
	}
	let cat_font = egui::FontId::new(11.0, design::medium_family(ui.ctx()));
	let cat_galley = painter.layout_no_wrap(entry.category.to_owned(), cat_font, colors.muted);
	let cat_pos = egui::pos2(
		right - cat_galley.size().x,
		rect.center().y - cat_galley.size().y / 2.0,
	);
	painter.galley(cat_pos, cat_galley.clone(), colors.muted);
	right = cat_pos.x - 10.0;

	let text_left = icon_rect.right() + 10.0;
	let text_width = (right - text_left).max(1.0);
	let text_color = if enabled {
		colors.text_strong
	} else {
		colors.muted
	};
	let label = switcher::layout_highlighted(
		painter,
		entry.label,
		words,
		egui::FontId::new(14.0, design::semibold_family(ui.ctx())),
		text_color,
		colors.accent,
	);
	let clip = egui::Rect::from_min_size(
		egui::pos2(text_left, rect.top()),
		egui::vec2(text_width, height),
	);
	let clipped = painter.with_clip_rect(clip);
	clipped.galley(
		egui::pos2(text_left, rect.center().y - label.size().y / 2.0),
		label,
		text_color,
	);
	response
}

impl CommandPalette {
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

	pub(super) fn open(&mut self, ctx: &egui::Context) {
		if self.open {
			return;
		}
		self.open = true;
		self.query.clear();
		self.selected = 0;
		self.focus = true;
		self.composing = false;
		self.previous_focus = ctx.memory(|memory| memory.focused());
	}

	fn close(&mut self, ctx: &egui::Context, restore: bool) {
		self.open = false;
		self.query.clear();
		self.composing = false;
		if !restore {
			self.previous_focus = None;
		}
		ctx.request_repaint();
	}

	pub(super) fn show(
		&mut self,
		ctx: &egui::Context,
		state: &State,
		guild: Option<Id>,
		compact_messages: bool,
		custom_theme_active: bool,
	) -> Option<Action> {
		if !self.open {
			let modal = ctx.memory(|memory| memory.top_modal_layer());
			if modal.is_none() {
				if let Some(id) = self.previous_focus.take() {
					ctx.memory_mut(|memory| memory.request_focus(id));
				}
			} else if modal
				== Some(egui::LayerId::new(
					egui::Order::Foreground,
					egui::Id::unique("command-palette"),
				)) {
				ctx.request_repaint();
			}
			return None;
		}
		// Idle Wayland/Fcitx emits empty preedits; only real composition or a dismiss
		// of one should block navigation. Capture the prior composing state before updating
		// `self.composing` so Enter in the dismissal frame does not activate a row.
		let ime_frame =
			self.composing || ctx.input(|input| input.events.iter().any(crate::ime_updates_text));
		ctx.input(|input| {
			for event in &input.events {
				match event {
					egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
						self.composing = !text.is_empty();
					}
					egui::Event::Ime(egui::ImeEvent::Commit(_)) => self.composing = false,
					_ => {}
				}
			}
		});
		let blocked = self.composing || ime_frame;
		let query_id = egui::Id::unique("command-palette-query");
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
		if up || down {
			ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
		}
		let mut action = None;
		let mut cancel = escape;
		let colors = design::palette_for(ctx);
		let narrow = ctx.content_rect().width() < 420.0;
		let margin: i8 = if narrow { 12 } else { 16 };
		let modal_id = egui::Id::unique("command-palette");
		let motion = design::modal_motion(ctx, modal_id);
		let modal = egui::Modal::new(modal_id)
			.backdrop_color(crate::dialog::backdrop_faded(ctx, motion.eased))
			.frame(design::fade_frame(
				crate::dialog::frame(ctx).inner_margin(margin),
				motion.opacity,
			));
		let response = modal.show(ctx, |ui| {
			ui.multiply_opacity(motion.opacity);
			ui.set_width(
				(ctx.content_rect().width() - f32::from(margin) * 2.0 - 32.0).clamp(240.0, 540.0),
			);
			ui.spacing_mut().item_spacing.y = 8.0;
			let mut changed = false;
			let focus_t = ctx.animate_bool_with_time(
				modal_id.with("query-focus-t"),
				query_focused,
				design::anim_time(ctx, 0.1),
			);
			let hairline = design::hairline(ui);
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
					ui.set_height(46.0);
					ui.horizontal_centered(|ui| {
						ui.spacing_mut().item_spacing.x = 8.0;
						icons::inline(
							ui,
							icons::Icon::Search,
							18.0,
							colors.muted.lerp_to_gamma(colors.text_strong, focus_t),
						);
						let input = ui.add(
							egui::TextEdit::singleline(&mut self.query)
								.align(egui::Align2::LEFT_CENTER)
								.id(query_id)
								.event_filter(egui::EventFilter {
									horizontal_arrows: true,
									vertical_arrows: true,
									escape: true,
									..Default::default()
								})
								.frame(egui::Frame::NONE)
								.font(egui::FontId::proportional(15.5))
								.hint_text("Run a command or switch theme…")
								.char_limit(QUERY_CHARS)
								.desired_width(ui.available_width().max(60.0)),
						);
						let input = input.accessible_name("Command palette search");
						if self.focus {
							input.request_focus();
							self.focus = false;
						}
						changed = input.changed();
					});
				});
			if self.query.chars().count() > QUERY_CHARS {
				self.query = bounded(&self.query);
			}
			if self.query.capacity() > QUERY_BYTES {
				self.query = std::mem::take(&mut self.query)
					.into_boxed_str()
					.into_string();
			}
			if changed {
				self.selected = 0;
			}
			let query_low = bounded(&self.query).to_lowercase();
			let words: Vec<_> = query_low.split_whitespace().collect();
			let items = match_entries(
				entries(state, guild, compact_messages, custom_theme_active),
				&words,
			);
			self.selected = self.selected.min(items.len().saturating_sub(1));
			if !items.is_empty() {
				if down {
					self.selected = (self.selected + 1) % items.len();
				}
				if up {
					self.selected = (self.selected + items.len() - 1) % items.len();
				}
				if enter {
					action = Some(items[self.selected].action);
				}
			}
			ui.label(design::eyebrow(
				ui,
				if words.is_empty() {
					"COMMANDS & THEMES"
				} else {
					"MATCHING COMMANDS"
				},
				colors.muted,
			));
			ui.spacing_mut().item_spacing.y = 2.0;
			if items.is_empty() {
				egui::Frame::new()
					.inner_margin(egui::Margin::symmetric(0, 18))
					.show(ui, |ui| {
						ui.vertical_centered(|ui| {
							icons::inline(ui, icons::Icon::Search, 26.0, colors.muted);
							ui.add_space(6.0);
							ui.label(
								design::semibold(ui, "No matching commands", 14.0)
									.color(colors.text),
							);
							ui.label(
								egui::RichText::new(
									"Try \"theme\", \"sakura\", \"inbox\", \"compact\", or \"mute\".",
								)
								.size(12.0)
								.color(colors.muted),
							);
						});
					});
			}
			egui::ScrollArea::vertical()
				.max_height((ctx.content_rect().height() - 220.0).clamp(88.0, 380.0))
				.show(ui, |ui| {
					let layout = *ui.layout();
					crate::design::scroll_gutter(ui, "palette-entries", 12.0, 80.0, layout, |ui| {
						for (index, entry) in items.iter().enumerate() {
							let selected = self.selected == index;
							let row = ui
								.push_id(entry.label, |ui| {
									entry_row(ui, entry, &words, selected, !blocked)
								})
								.inner;
							if selected && (up || down || changed) {
								row.scroll_to_me(Some(egui::Align::Center));
							}
							if row.has_focus() {
								self.selected = index;
							}
							if row.clicked() {
								action = Some(entry.action);
							}
						}
					});
				});
			ui.add_space(4.0);
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 4.0;
				if !narrow {
					let palette_shortcut = if cfg!(target_os = "macos") {
						"Cmd+Shift+P"
					} else {
						"Ctrl+Shift+P"
					};
					for (keys, desc) in [
						("↑↓", "Choose"),
						("↵", "Run"),
						(palette_shortcut, "Command Palette"),
						("Esc", "Close"),
					] {
						switcher::key_hint(ui, keys, colors);
						ui.label(egui::RichText::new(desc).size(12.0).color(colors.muted));
						ui.add_space(4.0);
					}
				}
				ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
					ui.add_enabled_ui(!blocked, |ui| {
						if design::button(ui, "Close", design::ButtonKind::Outline).clicked() {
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
		if cancel || action.is_some() {
			self.close(ctx, cancel);
		}
		if cancel { None } else { action }
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn palette_filters_themes_and_context_actions() {
		let mut state = test_support::demo_state();
		state.voice.active = None;
		let without_call = match_entries(entries(&state, None, false, false), &["mute"]);
		assert!(without_call.is_empty());

		let sakura = match_entries(entries(&state, None, false, false), &["sakura"]);
		assert_eq!(sakura.len(), 1);
		assert_eq!(
			sakura[0].action,
			Action::ThemeVariant(design::Variant::Sakura)
		);

		let events = match_entries(entries(&state, Some(Id(1)), false, false), &["events"]);
		assert!(
			events
				.iter()
				.any(|entry| entry.action == Action::OpenEvents)
		);
	}
}
