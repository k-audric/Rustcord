use crate::channel_marks::{self, Emphasis};
use crate::design::LazyHover;
use crate::{MessagingUi, design};
use client_core::{
	Command, State,
	auth::AuthState,
	voice::{Participant, Phase, RosterEntry},
};
use egui::RichText;
use model::{
	Id,
	server_admin::VoiceChange,
	voice_settings::{CameraFrameRate, InputProfile, NoiseSuppression},
};

/// Local mutes share the 64 per-user volume slots sent to the mixer.
const MAX_USER_MUTES: usize = 64;

pub(super) struct VoiceDrag(pub Id, pub Id, pub Id);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VoiceRowAction {
	None,
	OpenChat,
	Invite,
	Edit,
}

pub(super) struct CallSwitch {
	from: (Id, u64),
	channel: Id,
	ring: bool,
	generation: u64,
	confirmed_at: Option<std::time::Instant>,
	audio: Option<(bool, bool)>,
	/// Server whose voice channel opens once the switch starts the join (a profile's Join).
	open: Option<Id>,
}

const MAX_STAGE_MESSAGE_PREVIEWS: usize = 3;
const STAGE_MESSAGE_PREVIEW_TTL_SECS: f64 = 6.0;

#[derive(Clone)]
struct VoiceMessagePreview {
	author: String,
	text: String,
	expires_at: f64,
}

#[derive(Default)]
pub(super) struct MessagePreviews {
	channel: Option<Id>,
	last_seen: Option<Id>,
	items: Vec<VoiceMessagePreview>,
}
impl MessagePreviews {
	fn update(&mut self, state: &State, channel: Id, enabled: bool, now: f64) {
		self.items.retain(|item| now < item.expires_at);
		if state.selected != Some(channel) {
			self.channel = None;
			self.last_seen = None;
			self.items.clear();
			return;
		}
		let latest = state.timeline.iter().next_back().map(|message| message.id);
		if self.channel != Some(channel) {
			self.channel = Some(channel);
			self.last_seen = latest;
			self.items.clear();
			return;
		}
		if !enabled {
			self.last_seen = latest;
			self.items.clear();
			return;
		}
		let own = state.user.as_ref().map(|user| user.id);
		let mut incoming = Vec::new();
		for message in state.timeline.iter().rev() {
			if self.last_seen.is_some_and(|seen| message.id <= seen) {
				break;
			}
			if own == Some(message.author.id) {
				continue;
			}
			let body = crate::i18n::message_text(message);
			let trimmed = body.trim();
			let text = if trimmed.is_empty() && !message.attachments.is_empty() {
				"Sent an attachment".to_owned()
			} else {
				trimmed.chars().take(96).collect()
			};
			if text.is_empty() {
				continue;
			}
			let author = message
				.author_nick
				.as_deref()
				.filter(|nick| !nick.is_empty())
				.unwrap_or(&message.author.name)
				.chars()
				.take(48)
				.collect();
			incoming.push(VoiceMessagePreview {
				author,
				text,
				expires_at: now + STAGE_MESSAGE_PREVIEW_TTL_SECS,
			});
			if incoming.len() >= MAX_STAGE_MESSAGE_PREVIEWS {
				break;
			}
		}
		incoming.reverse();
		self.items.extend(incoming);
		let excess = self.items.len().saturating_sub(MAX_STAGE_MESSAGE_PREVIEWS);
		if excess > 0 {
			self.items.drain(..excess);
		}
		if let Some(id) = latest {
			self.last_seen = Some(id);
		}
	}
}

/// One roster entry as the client shows it; see [`MessagingUi::voice_roster`].
pub struct VoiceRosterRow<'a> {
	pub entry: &'a RosterEntry,
	/// Display name when the member is loaded.
	pub name: Option<&'a str>,
	/// Mute and deafen flags as shown, including the own call's live state.
	pub shown: Participant,
	pub speaking: bool,
}

impl MessagingUi {
	pub(super) fn exit_voice_fullscreen(&mut self) {
		if let Some((_, ctx, previous, focus)) = self.voice_fullscreen.take() {
			self.voice_fullscreen_request = Some(previous);
			ctx.memory_mut(|memory| memory.request_focus(focus));
			ctx.request_repaint();
		}
	}

	pub(super) fn is_voice_fullscreen(&self) -> bool {
		self.voice_fullscreen.is_some()
	}

	/// The fullscreen share's call channel, while it is still the tile the stage would show.
	fn voice_fullscreen_channel(&self, state: &State) -> Option<Id> {
		let (focus, _, _, _) = self.voice_fullscreen.as_ref()?;
		state
			.voice
			.active
			.as_ref()
			.filter(|call| {
				call.phase != Phase::Failed
					&& match focus {
						StageFocus::LocalScreen => {
							self.screen.context
								== Some((state.generation, call.channel, call.request))
								&& self.screen.busy && (self.screen.preview.is_some()
								|| self.screen.preview_paused)
						}
						StageFocus::Stream(user) => call.watching == Some(*user),
						StageFocus::Participant(_) => false,
					}
			})
			.map(|call| call.channel)
	}

	pub(super) fn show_fullscreen_voice(&mut self, ctx: &egui::Context, state: &mut State) -> bool {
		let Some((focus, _, _, _)) = self.voice_fullscreen else {
			return false;
		};
		let Some(channel) = self.voice_fullscreen_channel(state) else {
			self.exit_voice_fullscreen();
			return false;
		};
		let screen = ctx.content_rect();
		let id = egui::Id::unique("voice-fullscreen");
		let mut exit =
			ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
		let overlay = egui::Modal::new(id)
			.area(
				egui::Modal::default_area(id)
					.anchor(egui::Align2::LEFT_TOP, egui::Vec2::ZERO)
					.fade_in(false),
			)
			.backdrop_color(egui::Color32::BLACK)
			.frame(egui::Frame::NONE)
			.show(ctx, |ui| {
				ui.set_min_size(screen.size());
				let rect = egui::Rect::from_min_size(screen.min, screen.size());
				ui.painter().rect_filled(rect, 0, STAGE_FILL);
				match focus {
					StageFocus::LocalScreen => {
						let guild = state.voice.active.as_ref().and_then(|call| call.guild);
						let _ = self.screen_tile(ui, state, channel, guild, rect, false);
					}
					StageFocus::Stream(user) => {
						self.stream_tile(ui, state, rect, channel, user, true)
					}
					StageFocus::Participant(_) => unreachable!("validated screen share"),
				}
				let button = ui.put(
					egui::Rect::from_min_size(
						rect.right_top() + egui::vec2(-52.0, 12.0),
						egui::Vec2::splat(40.0),
					),
					egui::Button::new("")
						.fill(egui::Color32::from_black_alpha(180))
						.corner_radius(8),
				);
				crate::icons::paint(
					ui.painter(),
					crate::icons::Icon::Close,
					button.rect.shrink(9.0),
					egui::Color32::WHITE,
				);
				button.widget_info(|| {
					egui::WidgetInfo::labeled(egui::Role::Button, true, "Exit fullscreen")
				});
				exit |= button.on_hover_text("Exit fullscreen (Esc)").clicked();
			});
		// "Stop watching" inside the fullscreen tile applies now, not after leaving fullscreen.
		self.apply_watch_request(state);
		exit |= overlay.should_close() || self.voice_fullscreen_channel(state).is_none();
		if exit {
			self.exit_voice_fullscreen();
		}
		true
	}

	/// Effective screen-share audio level, independent of participant voice levels.
	pub fn voice_stream_volume(&self) -> u16 {
		if self.voice_stream_muted {
			0
		} else {
			self.voice_stream_volume.unwrap_or(100).min(200)
		}
	}

	/// Fixed session overrides; zero IDs are unused slots. A locally muted speaker is mixed at
	/// zero gain, so unmuting restores the volume chosen for them.
	pub fn voice_user_volumes(&self) -> [(u64, u16); 64] {
		let mut values = self
			.voice_user_volumes
			.as_deref()
			.copied()
			.unwrap_or([(0, 100); 64]);
		for user in self.voice_user_muted.iter().copied() {
			if let Some(slot) = values.iter_mut().find(|(id, _)| *id == user) {
				slot.1 = 0;
			} else if let Some(index) = values.iter().position(|(id, _)| *id == 0).or_else(|| {
				values
					.iter()
					.rposition(|(id, _)| !self.voice_user_muted.contains(id))
			}) {
				values[index] = (user, 0);
			}
		}
		values
	}

	/// Locally muted speakers, for persistence to device settings.
	pub fn voice_user_mutes(&self) -> &[u64] {
		&self.voice_user_muted
	}

	/// Restore persisted local mutes, e.g. at startup.
	pub fn set_voice_user_mutes(&mut self, values: &[u64]) {
		self.voice_user_muted = values
			.iter()
			.copied()
			.filter(|user| *user != 0)
			.take(MAX_USER_MUTES)
			.collect();
	}

	pub(super) fn voice_user_locally_muted(&self, user: Id) -> bool {
		self.voice_user_muted.contains(&user.0)
	}

	pub(super) fn set_voice_user_locally_muted(&mut self, user: Id, muted: bool) {
		self.voice_user_muted.retain(|id| *id != user.0);
		if muted && self.voice_user_muted.len() < MAX_USER_MUTES {
			self.voice_user_muted.push(user.0);
		}
	}

	/// Non-default volume overrides, for persistence to device settings.
	pub fn voice_user_volume_overrides(&self) -> Vec<(u64, u16)> {
		self.voice_user_volumes
			.as_deref()
			.into_iter()
			.flatten()
			.filter(|(id, volume)| *id != 0 && *volume != 100)
			.copied()
			.collect()
	}

	/// Restore persisted per-user volume overrides, e.g. at startup.
	pub fn set_voice_user_volume_overrides(&mut self, values: &[(u64, u16)]) {
		if values.is_empty() {
			self.voice_user_volumes = None;
			return;
		}
		let mut array = [(0u64, 100u16); 64];
		for (slot, value) in array.iter_mut().zip(values.iter().take(64)) {
			*slot = *value;
		}
		self.voice_user_volumes = Some(Box::new(array));
	}

	pub(super) fn set_voice_user_volume(&mut self, user: Id, volume: u16) {
		if volume == 100 {
			if let Some(slot) = self
				.voice_user_volumes
				.as_deref_mut()
				.and_then(|values| values.iter_mut().find(|(id, _)| *id == user.0))
			{
				*slot = (0, 100);
			}
			return;
		}
		let values = self
			.voice_user_volumes
			.get_or_insert_with(|| Box::new([(0, 100); 64]));
		let index = values
			.iter()
			.position(|(id, _)| *id == user.0)
			.or_else(|| values.iter().position(|(id, _)| *id == 0))
			.unwrap_or_else(|| {
				values.rotate_left(1);
				63
			});
		values[index] = (user.0, volume);
	}

	fn voice_participant_menu(
		&mut self,
		response: &egui::Response,
		state: &State,
		entry: &RosterEntry,
	) {
		crate::context_menu::style_popup(
			crate::user_menu::popup(response, egui::Popup::default_response_id(response)),
			&response.ctx,
		)
		.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
		.show(|ui| {
			let shown = shown_participant(state, entry);
			let id = shown.user;
			let is_self = state.user.as_ref().is_some_and(|own| own.id == id);
			let inactive_dm_recipient = state
				.voice
				.active
				.as_ref()
				.filter(|call| call.channel == entry.channel && call.guild.is_none())
				.filter(|call| !is_self && !call.participants.iter().any(|p| p.user == id))
				.map(|call| {
					let stop = state.voice.ringing(call.channel).contains(&id);
					let ring_enabled = state
						.ring_recipient(call.channel, call.request, id, stop)
						.is_some();
					(stop, ring_enabled)
				});
			let in_call = state
				.voice
				.active
				.as_ref()
				.filter(|call| call.channel == entry.channel && call.phase != Phase::Failed);
			let can_watch_stream = !is_self
				&& inactive_dm_recipient.is_none()
				&& shown.streaming
				&& in_call.is_some_and(|call| call.watching != Some(id));
			let volume = self
				.voice_user_volumes
				.as_deref()
				.and_then(|values| values.iter().find(|(user, _)| *user == id.0))
				.map_or(100, |(_, volume)| *volume);
			let self_audio = if is_self {
				in_call.map(|call| (call.self_muted(), call.deafened))
			} else {
				None
			};
			let voice_ctx = crate::user_menu::VoiceContext {
				guild: entry.guild,
				channel: entry.channel,
				participant: shown,
				is_self,
				inactive_dm_recipient,
				can_watch_stream,
				local_muted: self.voice_user_locally_muted(id),
				volume,
				self_audio,
			};
			let (resolved, name) = resolve_member(state, entry);
			let fallback;
			let user = match resolved {
				Some(user) => user,
				None => {
					fallback = model::User {
						kind: model::AccountKind::Human,
						webhook: false,
						id,
						name: name.to_owned(),
						avatar: None,
						discriminator: 0,
						primary_guild: None,
						cosmetics: Default::default(),
					};
					&fallback
				}
			};
			let mut outcome = crate::user_menu::VoiceMenuOutcome::default();
			crate::user_menu::contents_with_voice(
				ui,
				state,
				user,
				crate::user_menu::Place::Conversation(entry.channel),
				&mut self.profile,
				&mut self.user_action,
				None,
				Some(&voice_ctx),
				Some(&mut outcome),
			);
			if let Some(stop) = outcome.ring_toggle
				&& let Some(call) = state
					.voice
					.active
					.as_ref()
					.filter(|call| call.channel == entry.channel && call.guild.is_none())
			{
				self.ring_request = Some((call.channel, call.request, id, stop));
			}
			if outcome.watch_stream {
				self.stream_preview_watch = Some((entry.channel, id));
			}
			if let Some(muted) = outcome.local_mute {
				self.set_voice_user_locally_muted(id, muted);
			}
			if let Some(vol) = outcome.volume {
				self.set_voice_user_volume(id, vol);
			}
			if outcome.self_toggle_deafen.is_some() {
				self.voice_self_toggle = outcome.self_toggle_deafen;
			}
			if outcome.moderation.is_some() {
				self.voice_moderation = outcome.moderation;
			}
		});
	}

	pub(super) fn is_speaking(
		&self,
		state: &State,
		channel: Id,
		participant: &Participant,
	) -> bool {
		!inactive_recipient(state, channel, participant.user)
			&& !self.voice_user_locally_muted(participant.user)
			&& !participant.muted
			&& !participant.server_muted
			&& state.voice.active.as_ref().is_some_and(|call| {
				call.channel == channel
					&& matches!(call.phase, Phase::Connected | Phase::Waiting)
					&& !call.deafened
					&& (!call.server_deafened
						|| state
							.user
							.as_ref()
							.is_some_and(|own| own.id == participant.user))
			}) && self.voice_speaking.contains(&participant.user)
	}

	/// Everyone in a voice channel the account can view, as the client shows them: the
	/// resolved display name when the member is loaded, the shown mute and deafen flags,
	/// and whether the speaking indicator is lit. Channels without a positive view grant
	/// are left out, like the directory. For plugin snapshots; no audio data leaves this
	/// summary.
	pub fn voice_roster<'a>(
		&'a self,
		state: &'a State,
	) -> impl Iterator<Item = VoiceRosterRow<'a>> + 'a {
		// Snapshots and the change key walk every row each frame, so rows needing the
		// member fallback share one index of the loaded list. It is built on first use:
		// rows filtered out or already carrying their member never pay for it.
		let mut index = None;
		state.voice.roster.iter().filter_map(move |entry| {
			if !state.can_view(entry.channel) {
				return None;
			}
			let shown = shown_participant(state, entry);
			let identity = entry
				.member
				.as_ref()
				.map(|member| (&member.user, member.nick.as_deref()))
				.or_else(|| {
					index
						.get_or_insert_with(|| MemberIndex::build(state))
						.get(entry.guild, entry.participant.user)
						.map(|member| (&member.user, member.nick.as_deref()))
				});
			let (user, name) = resolve_member_with(state, identity, entry);
			Some(VoiceRosterRow {
				entry,
				name: user.map(|_| name),
				speaking: self.is_speaking(state, entry.channel, &shown),
				shown,
			})
		})
	}

	pub(super) fn voice_channel_button(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: &model::Channel,
		selected: bool,
		draggable: bool,
	) -> (egui::Response, VoiceRowAction) {
		let colors = design::palette(ui);
		let call = state
			.voice
			.active
			.as_ref()
			.filter(|c| c.channel == channel.id);
		let connected = call.is_some_and(|c| matches!(c.phase, Phase::Waiting | Phase::Connected));
		let elapsed = active_channel_elapsed(state, channel.id);
		let access = state.channel_access(channel.id);
		let viewable = !access.hidden();
		let (rect, response) = ui
			.push_id(channel.id, |ui| {
				ui.allocate_exact_size(
					egui::vec2(ui.available_width(), 34.0),
					if viewable {
						if draggable {
							egui::Sense::click_and_drag()
						} else {
							egui::Sense::click()
						}
					} else {
						egui::Sense::hover()
					},
				)
			})
			.inner;
		let row = rect.shrink2(egui::vec2(0.0, 1.0));
		let channel_dragging =
			egui::DragAndDrop::has_payload_of_type::<crate::categories::ChannelDrag>(ui.ctx());
		let pointer_over = !channel_dragging && ui.rect_contains_pointer(rect);
		let hovered = viewable && !channel_dragging && (pointer_over || response.has_focus());
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("voice-hover-t"),
			hovered && !selected,
			design::motion_time(ui, if hovered { 0.08 } else { 0.14 }),
		);
		if selected {
			ui.painter().rect(
				row,
				6,
				colors.selected,
				design::hairline(ui),
				egui::StrokeKind::Inside,
			);
		} else if hover_t > 0.01 {
			ui.painter()
				.rect_filled(row, 6, design::row_highlight(ui, colors.hover, hover_t));
		}
		let (unread, count) = crate::notifications::row_activity(state, channel, viewable);
		let unread_while_connected = unread && connected;
		let text_color = channel_marks::tint(
			&colors,
			access,
			if !viewable {
				Emphasis::Unavailable
			} else if connected {
				Emphasis::Connected
			} else if selected || hovered {
				Emphasis::Focused
			} else {
				Emphasis::Idle
			},
		);
		if unread_while_connected && !selected && !access.muted() {
			ui.painter().rect_filled(
				egui::Rect::from_center_size(
					egui::pos2(row.left() - 6.0, row.center().y),
					egui::vec2(4.0, 8.0),
				),
				2,
				colors.text_strong,
			);
		}
		let glyph = egui::Rect::from_center_size(
			row.left_center() + egui::vec2(18.0, 0.0),
			egui::Vec2::splat(20.0),
		);
		let locked = voice_channel_locked(state, channel);
		let icon = if locked {
			crate::icons::Icon::Lock
		} else {
			crate::icons::Icon::Speaker
		};
		if locked {
			// A full lock replaces the speaker, so no cutout or small corner badge is needed.
			crate::icons::paint(ui.painter(), icon, glyph, text_color);
		} else {
			channel_marks::paint_glyph(ui.painter(), access, icon, glyph, text_color);
		}
		channel_marks::paint(ui.painter(), access, row, glyph, text_color, !locked);
		let marks = channel_marks::trailing(access);
		let can_open_chat = viewable && channel.supports_text();
		let can_invite = viewable
			&& channel
				.guild
				.is_some_and(|guild| state.can_create_server_invite(guild, channel.id));
		let can_edit =
			viewable && channel.guild.is_some() && state.can_open_channel_settings(channel.id);
		let action_count =
			usize::from(can_open_chat) + usize::from(can_invite) + usize::from(can_edit);
		let show_actions = !channel_dragging && action_count > 0 && (selected || hovered);
		let action_t = ui.ctx().animate_bool_with_time(
			response.id.with("voice-act-t"),
			show_actions,
			design::motion_time(ui, if show_actions { 0.12 } else { 0.09 }),
		);
		let action_width = if show_actions || action_t > 0.01 {
			action_count as f32 * 22.0 + 4.0
		} else {
			0.0
		};
		let occupancy = channel.user_limit.map(|limit| {
			let people = state
				.voice
				.roster
				.iter()
				.filter(|r| r.channel == channel.id)
				.count();
			(people, limit)
		});
		let show_occupancy = occupancy.is_some() && (action_width == 0.0 || row.width() >= 280.0);
		let limit_width = if show_occupancy { 56.0 } else { 0.0 };
		let elapsed_width = if elapsed.is_some() { 64.0 } else { 0.0 };
		let badge_width = if count > 0 { 34.0 } else { 0.0 };
		let name_width =
			(row.width() - 40.0 - limit_width - elapsed_width - badge_width - marks - action_width)
				.max(10.0);
		let mut name_job = egui::text::LayoutJob::simple_singleline(
			channel.name.clone(),
			egui::FontId::new(15.0, design::medium_family(ui.ctx())),
			text_color,
		);
		name_job.wrap.max_width = name_width;
		name_job.wrap.max_rows = 1;
		name_job.wrap.break_anywhere = true;
		let name = ui.painter().layout_job(name_job);
		let name_rect = egui::Rect::from_min_size(
			egui::pos2(row.left() + 34.0, row.center().y - name.size().y * 0.5),
			egui::vec2(name_width, name.size().y),
		);
		ui.painter()
			.with_clip_rect(name_rect)
			.galley(name_rect.min, name, text_color);
		if show_occupancy && let Some((people, limit)) = occupancy {
			user_limit_pill(
				ui,
				row.right_center() - egui::vec2(8.0 + marks + action_width, 0.0),
				people,
				limit,
			);
		}
		if let Some(elapsed) = &elapsed {
			let elapsed_color = if connected || access.dim() {
				text_color
			} else {
				colors.positive
			};
			ui.painter().text(
				row.right_center() - egui::vec2(8.0 + marks + action_width + limit_width, 0.0),
				egui::Align2::RIGHT_CENTER,
				elapsed,
				egui::FontId::monospace(11.0),
				elapsed_color,
			);
		}
		if count > 0 {
			crate::notifications::badge(
				ui,
				row.right_center()
					- egui::vec2(
						20.0 + marks + action_width + limit_width + elapsed_width,
						0.0,
					),
				count,
				if selected {
					colors.selected
				} else if hover_t > 0.5 {
					colors.hover
				} else {
					colors.sidebar
				},
			);
		}
		if elapsed.is_some() && ui.is_rect_visible(response.rect) {
			ui.ctx()
				.request_repaint_after(std::time::Duration::from_secs(1));
		}
		response.widget_info(|| {
			egui::WidgetInfo::selected(
				egui::Role::Button,
				viewable,
				selected,
				format!(
					"{} {}{}{}{}{}{}; {} {}",
					channel.name,
					crate::i18n::translate("voice-voice-channel-button-voice-channel"),
					occupancy.map_or(String::new(), |(people, limit)| format!(
						", {people}/{limit}"
					)),
					if locked {
						format!(
							", {}",
							crate::i18n::translate("profiles-in-voice-unavailable")
						)
					} else {
						String::new()
					},
					channel_marks::label(access),
					if connected {
						crate::i18n::translate("voice-voice-channel-button-connected")
					} else {
						String::new()
					},
					if unread_while_connected {
						crate::i18n::translate("categories-channel-list-unread")
					} else {
						String::new()
					},
					count,
					crate::i18n::translate("categories-channel-list-notifications")
				),
			)
		});
		let mut action_hot = false;
		let mut voice_action = VoiceRowAction::None;
		if (show_actions || action_t > 0.01) && action_count > 0 {
			let mut x = row.right() - 14.0 - marks;
			if can_edit {
				let edit = crate::categories::row_icon_button(
					ui,
					response.id.with("edit-channel"),
					egui::pos2(x, row.center().y),
					22.0,
					crate::icons::Icon::Gear,
					action_t,
					true,
					false,
					&crate::i18n::translate("channel-menu-context-edit-channel"),
				);
				action_hot |= edit.hovered()
					|| edit.has_focus()
					|| edit.clicked()
					|| edit.is_pointer_button_down_on();
				if edit.clicked() {
					voice_action = VoiceRowAction::Edit;
				}
				x -= 22.0;
			}
			if can_invite && channel.guild.is_some() {
				let invite = crate::categories::row_icon_button(
					ui,
					response.id.with("invite-channel"),
					egui::pos2(x, row.center().y),
					22.0,
					crate::icons::Icon::AddPeople,
					action_t,
					true,
					false,
					&crate::i18n::translate("channel-permissions-add-create-invite"),
				);
				action_hot |= invite.hovered()
					|| invite.has_focus()
					|| invite.clicked()
					|| invite.is_pointer_button_down_on();
				if invite.clicked() {
					voice_action = VoiceRowAction::Invite;
				}
				x -= 22.0;
			}
			if can_open_chat {
				let open_chat = crate::categories::row_icon_button(
					ui,
					response.id.with("open-voice-chat"),
					egui::pos2(x, row.center().y),
					22.0,
					crate::icons::Icon::Forum,
					action_t,
					true,
					false,
					&crate::i18n::translate("profiles-message-open-chat"),
				);
				if !(selected && self.voice_chat_open)
					&& state.channel_unread(channel) == Some(true)
					&& action_t > 0.01
				{
					let dot_center = open_chat.rect.right_top() + egui::vec2(-4.0, 4.0);
					let cut_fill = if selected {
						colors.selected
					} else {
						colors.hover
					};
					ui.painter()
						.circle_filled(dot_center, 3.5, cut_fill.gamma_multiply(action_t));
					ui.painter().circle_filled(
						dot_center,
						2.5,
						colors.accent.gamma_multiply(action_t),
					);
				}
				action_hot |= open_chat.hovered()
					|| open_chat.has_focus()
					|| open_chat.clicked()
					|| open_chat.is_pointer_button_down_on();
				if open_chat.clicked() {
					voice_action = VoiceRowAction::OpenChat;
				}
			}
		}
		let suppress_row_tooltip = channel_dragging
			|| action_hot
			|| voice_action != VoiceRowAction::None
			|| self.channel_menu.is_open()
			|| self.channel_menu.invite_requested.is_some();
		let response = if !suppress_row_tooltip {
			response.on_hover_text_with(|| {
				format!(
					"{} · View voice channel{}{}{}{}",
					channel.name,
					occupancy.map_or(String::new(), |(people, limit)| format!(
						" · {people} of {limit} people"
					)),
					if locked {
						format!(
							" · {}",
							crate::i18n::translate("profiles-in-voice-unavailable")
						)
					} else {
						String::new()
					},
					channel_marks::label(access),
					if connected { " · Connected" } else { "" }
				)
			})
		} else {
			response
		};
		(response, voice_action)
	}

	pub(super) fn voice_participant(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		entry: &RosterEntry,
	) {
		let colors = design::palette(ui);
		let (user, name) = resolve_member(state, entry);
		ui.push_id(
			("voice-participant", entry.channel, entry.participant.user),
			|ui| {
				let draggable = !state.server_admin.pending
					&& (state.demo
						|| (state.gateway_connected && state.auth == AuthState::Authenticated))
					&& state.can_moderate_voice(
						entry.guild,
						entry.channel,
						entry.participant.user,
						VoiceChange::Move(None),
					);
				let (rect, row) = ui.allocate_exact_size(
					egui::vec2(ui.available_width(), 34.0),
					if draggable {
						egui::Sense::click_and_drag()
					} else {
						egui::Sense::click()
					},
				);
				if draggable && row.drag_started_by(egui::PointerButton::Primary) {
					row.dnd_set_drag_payload(VoiceDrag(
						entry.guild,
						entry.channel,
						entry.participant.user,
					));
				}
				row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
				let channel_dragging = egui::DragAndDrop::has_payload_of_type::<
					crate::categories::ChannelDrag,
				>(ui.ctx());
				let hovered = !channel_dragging && (row.contains_pointer() || row.has_focus());
				let hover_t = ui.ctx().animate_bool_with_time(
					row.id.with("voice-part-hot"),
					hovered,
					design::motion_time(ui, if hovered { 0.08 } else { 0.14 }),
				);
				if hover_t > 0.01 {
					ui.painter().rect_filled(
						rect.shrink2(egui::vec2(0.0, 1.0)),
						6,
						crate::design::row_highlight(ui, colors.hover, hover_t),
					);
				}
				let name_color = if hovered {
					colors.text_strong
				} else {
					colors.muted
				};
				// Keep the avatar and LIVE pill clear of the row's rounded hover edge while
				// the row itself still spans the full width for hit testing.
				let content = rect.shrink2(egui::vec2(8.0, 0.0));
				let mut inner = ui.new_child(
					egui::UiBuilder::new()
						.max_rect(content)
						.layout(egui::Layout::left_to_right(egui::Align::Center)),
				);
				inner.spacing_mut().item_spacing.x = 6.0;
				// The name label carries the row's only tooltip.
				let avatar = match user {
					Some(user) => self.avatars.show_quiet(&mut inner, user, 28.0, state.demo),
					None => {
						let (r, response) = inner
							.allocate_exact_size(egui::Vec2::splat(28.0), egui::Sense::hover());
						design::paint_avatar(&inner, name, 28.0, r);
						response
					}
				};
				let shown = shown_participant(state, entry);
				speaking_avatar(
					&inner,
					avatar
						.id
						.with(("voice-row-speaking", entry.participant.user)),
					&avatar,
					name,
					self.is_speaking(state, entry.channel, &shown),
				);
				let locally_muted = self.voice_user_locally_muted(entry.participant.user);
				inner.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
					ui.spacing_mut().item_spacing.x = 4.0;
					let mut has_badges = false;
					if entry.participant.streaming {
						let (galley, live_width) = live_badge_layout(ui);
						if ui.available_width() >= live_width {
							paint_live_badge(ui, galley, live_width);
							has_badges = true;
						}
					}
					if shown.video && ui.available_width() >= VOICE_STATUS_ICON_SIZE {
						status_icon(ui, crate::icons::Icon::Video, colors.muted, "Camera on");
						has_badges = true;
					}
					if (shown.deafened || shown.server_deafened)
						&& ui.available_width() >= VOICE_STATUS_ICON_SIZE
					{
						status_icon(
							ui,
							crate::icons::Icon::HeadphonesSlash,
							if shown.server_deafened {
								colors.danger
							} else {
								colors.muted
							},
							if shown.server_deafened {
								"voice-voice-participant-deafened-by-server"
							} else {
								"voice-voice-participant-deafened"
							},
						);
						has_badges = true;
					}
					if (shown.muted || shown.server_muted)
						&& ui.available_width() >= VOICE_STATUS_ICON_SIZE
					{
						status_icon(
							ui,
							crate::icons::Icon::MicrophoneSlash,
							if shown.server_muted {
								colors.danger
							} else {
								colors.muted
							},
							if shown.server_muted {
								"voice-voice-participant-muted-by-server"
							} else {
								"voice-voice-participant-microphone-muted"
							},
						);
						has_badges = true;
					}
					if locally_muted && ui.available_width() >= VOICE_STATUS_ICON_SIZE {
						status_icon(
							ui,
							crate::icons::Icon::Speaker,
							colors.danger,
							"voice-voice-participant-muted-for-you-on-this-device",
						);
						has_badges = true;
					}
					if has_badges && ui.available_width() > 2.0 {
						ui.add_space(2.0);
					}
					let name_width = ui.available_width().max(0.0);
					if name_width >= 1.0 {
						ui.allocate_ui_with_layout(
							egui::vec2(name_width, 28.0),
							egui::Layout::left_to_right(egui::Align::Center),
							|ui| {
								let mut clip = ui.clip_rect();
								let bounds = ui.max_rect();
								clip.min.x = clip.min.x.max(bounds.left());
								clip.max.x = clip.max.x.min(bounds.right());
								ui.set_clip_rect(clip);
								crate::name_styles::in_row(hovered, || {
									crate::name_styles::label(
										ui,
										user.and_then(crate::name_styles::style),
										name,
										egui::TextStyle::Body.resolve(ui.style()),
										None,
										if hovered {
											colors.hover
										} else {
											colors.sidebar
										},
										name_color,
										egui::Sense::hover(),
										false,
									)
								});
							},
						);
					}
				});
				self.voice_participant_menu(&row, state, entry);
				if !channel_dragging && entry.participant.streaming {
					self.stream_preview_popup(ui, &row, state, entry);
				}
				if let Some(user) = user {
					self.profile.person_click(ui, &row, None, user);
				}
			},
		);
	}

	/// Shows the hover preview of a participant's live stream with a Watch button, requesting the
	/// preview image when the popup opens and sizing it for the large-preview tweak.
	fn stream_preview_popup(
		&mut self,
		ui: &mut egui::Ui,
		row: &egui::Response,
		state: &State,
		entry: &RosterEntry,
	) {
		let target = (entry.guild, entry.channel, entry.participant.user);
		// A large-preview tweak doubles the image; the popup grows around it.
		let scale: f32 = if crate::interface_tweaks::on(
			ui.ctx(),
			extensions::InterfaceTweak::LargeStreamPreview,
		) {
			2.0
		} else {
			1.0
		};
		// The popup opens beside the row and keeps that anchor. Fit the image to the space
		// below the row instead of letting a too-tall card flip above it after the first
		// measurement; the tweak still doubles the image when the window has room.
		let viewport = ui.ctx().content_rect();
		let fit = ((viewport.right() - row.rect.right() - 8.0 - 24.0) / 300.0)
			.min((viewport.bottom() - row.rect.top() - 8.0 - 110.0) / 169.0)
			.max(0.4);
		let image = egui::vec2(300.0, 169.0)
			* if scale > 1.0 {
				scale.min(fit)
			} else {
				fit.min(1.0)
			};
		// Keep the card at a position computed from its known height. A popup area would
		// otherwise re-clamp after measuring the content, visibly shifting the card after it
		// first appears. The top is clamped once so the whole card stays on screen.
		let height = image.y + 110.0;
		let top = row.rect.top().clamp(
			viewport.top() + 8.0,
			(viewport.bottom() - height - 8.0).max(viewport.top() + 8.0),
		);
		// Stream previews are a direct roster interaction, so don't wait for the general tooltip
		// delay. Keep the popup open while the pointer crosses the gap from the row into its
		// contents.
		let pointer = ui.ctx().pointer_hover_pos();
		let over_popup = pointer.is_some_and(|pointer| {
			self.stream_preview_hover.is_some_and(|(previous, rect)| {
				previous == target && rect.expand(8.0).contains(pointer)
			})
		});
		let everything_visible = ui.ctx().memory(|memory| memory.everything_is_visible());
		let open = everything_visible || row.contains_pointer() || over_popup;
		if open {
			let frame = ui.ctx().cumulative_frame_nr();
			if !self
				.stream_preview_open
				.is_some_and(|(previous, last_frame)| {
					previous == target && frame <= last_frame.saturating_add(1)
				}) {
				self.stream_preview_request = Some(target);
			}
			self.stream_preview_open = Some((target, frame));
		}
		let colors = design::palette(ui);
		let mut watch_clicked = false;
		let shown = open.then(|| {
			egui::Area::new(egui::Id::unique(("stream-preview", target)))
				.order(egui::Order::Tooltip)
				.fixed_pos(egui::pos2(row.rect.right() + 8.0, top))
				// The position is already clamped above; disabling the area's own constraint
				// keeps the card from moving once its measured size is known.
				.constrain(false)
				.interactable(true)
				.sense(egui::Sense::click())
				.accessibility_parent(row.id)
				.accessible_name("Stream preview")
				.show(ui.ctx(), |ui| {
					egui::Frame::popup(&row.ctx.style_of(row.ctx.theme()))
						.fill(colors.raised)
						.inner_margin(12)
						.corner_radius(10)
						.show(ui, |ui| {
							ui.set_width(image.x);
							ui.spacing_mut().item_spacing.y = 10.0;
							ui.horizontal(|ui| {
								ui.label(
									design::semibold(ui, "Streaming Now", 15.0)
										.color(colors.text_strong),
								);
								live_badge(ui);
							});
							let watching = state.voice.active.as_ref().is_some_and(|call| {
								call.channel == entry.channel
									&& call.watching == Some(entry.participant.user)
							});
							let connected = state.voice.active.as_ref().is_some_and(|call| {
								call.channel == entry.channel
									&& matches!(call.phase, Phase::Connected | Phase::Waiting)
							});
							let is_own = state
								.user
								.as_ref()
								.is_some_and(|user| user.id == entry.participant.user);
							let can_watch = !is_own
								&& !watching && (connected
								|| (state.voice.active.is_none() && state.can_call(entry.channel)));
							let url = state
								.voice
								.preview
								.as_ref()
								.filter(|preview| {
									(preview.guild, preview.channel, preview.user) == target
								})
								.and_then(|preview| preview.url.clone())
								.or_else(|| {
									state.demo.then(|| {
										format!(
											"https://cdn.discordapp.com/streams/guild:{}:{}:{}/0123456789abcdef.png",
											entry.guild, entry.channel, entry.participant.user
										)
									})
								});
							let image_rect = if let Some(url) = url {
								self.avatars
									.show_media(
										ui,
										&model::EmbedMedia {
											url: Some(url),
											width: 512,
											height: 288,
											..Default::default()
										},
										image,
										state.demo,
										crate::avatars::Surface::Banner,
									)
									.response
									.rect
							} else {
								let (rect, _) = ui.allocate_exact_size(image, egui::Sense::hover());
								ui.painter().rect_filled(rect, 8, colors.canvas);
								let preview = state.voice.preview.as_ref().filter(|preview| {
									(preview.guild, preview.channel, preview.user) == target
								});
								if preview.is_some_and(|preview| preview.loading) {
									design::brand_loader_in(
										ui,
										egui::Rect::from_center_size(
											rect.center(),
											egui::Vec2::splat(32.0),
										),
									);
								} else {
									ui.painter().text(
										rect.center(),
										egui::Align2::CENTER_CENTER,
										preview
											.and_then(|preview| preview.error)
											.unwrap_or("Preview hidden or unavailable"),
										egui::FontId::proportional(13.0),
										colors.muted,
									);
								}
								rect
							};
							// The preview frame itself is a second watch target. Its hover overlay makes the
							// action explicit without relying on the button below it.
							let preview_response = ui.interact(
								image_rect,
								ui.scope_id().with("stream-preview-click"),
								if can_watch {
									egui::Sense::click()
								} else {
									egui::Sense::hover()
								},
							);
							let overlay = if is_own {
								Some("You're streaming")
							} else if watching {
								Some("Watching")
							} else if can_watch {
								Some("Watch Stream")
							} else {
								None
							};
							if let Some(label) = overlay
								&& preview_response.hovered()
							{
								ui.painter().rect_filled(
									image_rect,
									8,
									egui::Color32::from_black_alpha(150),
								);
								ui.painter().text(
									image_rect.center(),
									egui::Align2::CENTER_CENTER,
									label,
									egui::FontId::new(16.0, design::medium_family(ui.ctx())),
									egui::Color32::WHITE,
								);
								if can_watch {
									ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
								}
							}
							if can_watch && preview_response.clicked() {
								self.stream_preview_watch =
									Some((entry.channel, entry.participant.user));
								watch_clicked = true;
							}
							let button_label = if is_own {
								"You're streaming"
							} else if watching {
								"Watching"
							} else {
								"Watch Stream"
							};
							let button = ui
								.add_enabled_ui(can_watch, |ui| {
									design::positive_icon_button(
										ui,
										crate::icons::Icon::ScreenShare,
										button_label,
									)
								})
								.inner
								.on_disabled_hover_text(if is_own {
									"You are already streaming in this channel"
								} else if watching {
									"Already watching this stream"
								} else {
									"Join this voice channel before watching"
								});
							if button.clicked() {
								self.stream_preview_watch =
									Some((entry.channel, entry.participant.user));
								watch_clicked = true;
							}
						})
						.inner
				})
		});
		if watch_clicked {
			// The watch action closes the preview instead of reopening it under the pointer.
			self.stream_preview_hover = None;
			self.stream_preview_open = None;
		} else if open {
			self.stream_preview_hover = shown.as_ref().map(|shown| (target, shown.response.rect));
		} else if self
			.stream_preview_hover
			.is_some_and(|(previous, _)| previous == target)
		{
			// A later streaming row must not clear the card owned by the row under the pointer.
			self.stream_preview_hover = None;
		}
		if !open
			&& self
				.stream_preview_open
				.is_some_and(|(previous, _)| previous == target)
		{
			self.stream_preview_open = None;
		}
	}

	pub(super) fn apply_stream_preview_watch(
		&mut self,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		let Some((channel, user)) = self.stream_preview_watch else {
			return;
		};
		// DM calls have no guild roster entry; their live shares come from the call itself.
		let live = state.voice.roster.iter().any(|entry| {
			entry.channel == channel
				&& entry.participant.user == user
				&& entry.participant.streaming
		}) || state.voice.active.as_ref().is_some_and(|call| {
			call.channel == channel
				&& call.guild.is_none()
				&& matches!(call.phase, Phase::Connected | Phase::Waiting)
				&& call
					.participants
					.iter()
					.any(|participant| participant.user == user && participant.streaming)
		});
		if !live {
			self.stream_preview_watch = None;
			state.status = "This stream is no longer live";
			return;
		}
		let mut open_stage = false;
		match state
			.voice
			.active
			.as_ref()
			.map(|call| (call.channel, call.phase))
		{
			None => {
				if self
					.request_call_audio(state, channel, false, None, commands)
					.is_err()
				{
					self.stream_preview_watch = None;
					state.status = "Could not join this stream's voice channel";
				} else {
					open_stage = true;
				}
			}
			Some((active, _)) if active != channel => {
				self.stream_preview_watch = None;
				state.status = "Leave the current call before watching this stream";
			}
			Some((_, Phase::Connected | Phase::Waiting)) => {
				self.stream_preview_watch = None;
				if state.voice.active.as_ref().and_then(|call| call.watching) == Some(user)
					|| state.watch_stream(user).is_some()
				{
					self.voice_focus = Some(StageFocus::Stream(user));
					open_stage = true;
				} else {
					state.status = "This stream is not available in the connected voice channel";
				}
			}
			Some((_, Phase::Failed)) => {
				self.stream_preview_watch = None;
			}
			Some((_, _)) => {}
		}
		// Watching from the sidebar preview must bring its stage into view instead of leaving
		// the user reading another conversation while the share starts behind it.
		if open_stage && let Some(command) = state.select(channel) {
			commands.push(command);
		}
	}

	/// Guild voice channel: Discord-style black stage with participant tiles and, when
	/// connected, the call control bar; otherwise a Join Voice button.
	pub(super) fn voice_channel(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		channel: Id,
		commands: &mut Vec<Command>,
	) {
		let connected = state
			.voice
			.active
			.as_ref()
			.is_some_and(|call| call.channel == channel);
		let stage = ui.available_rect_before_wrap();
		ui.painter().rect_filled(stage, 0, STAGE_FILL);
		let (rect, _) = ui.allocate_exact_size(stage.size(), egui::Sense::hover());
		let notices = self.stage_notices(state, channel, connected);
		let bottom = CONTROL_HEIGHT + 2.0 * STAGE_MARGIN;
		// In the call, the bar fades in on hover and an enlarged video fills the stage.
		let reveal = if connected {
			chrome_reveal(ui, rect, "voice-stage-chrome")
		} else {
			1.0
		};
		let full = connected && self.voice_focus.is_some() && !self.voice_focus_participants;
		let body = if full {
			rect
		} else {
			egui::Rect::from_min_max(
				rect.left_top() + egui::vec2(STAGE_MARGIN, STAGE_MARGIN),
				egui::pos2(rect.right() - STAGE_MARGIN, rect.bottom() - bottom),
			)
		};
		let mut body_ui = ui.new_child(
			egui::UiBuilder::new()
				.max_rect(body)
				.layout(egui::Layout::top_down(egui::Align::Min)),
		);
		// A short stage clips notices and tiles instead of drawing them over the call bar.
		body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
		stage_notices(&mut body_ui, &notices);
		call_failure(
			&mut body_ui,
			state
				.voice
				.active
				.as_ref()
				.filter(|c| c.channel == channel)
				.and_then(|c| c.error),
			STAGE_TEXT,
		);

		let entries = stage_participants(state, channel);
		let is_stage = state.channel(channel).is_some_and(|c| c.kind == 13);
		if is_stage {
			let topic = state
				.stage_instance(channel)
				.map(|s| s.topic.as_str())
				.filter(|t| !t.is_empty())
				.unwrap_or("Stage Channel · No active topic");
			let speakers_count = entries.iter().filter(|e| !e.participant.suppressed).count();
			let audience_count = entries.iter().filter(|e| e.participant.suppressed).count();
			let colors = design::palette(&body_ui);
			egui::Frame::new()
				.fill(TILE_FILL.gamma_multiply(0.92))
				.stroke(egui::Stroke::new(1.0, design::hairline_color(true)))
				.corner_radius(10)
				.inner_margin(egui::Margin::symmetric(14, 10))
				.show(&mut body_ui, |ui| {
					ui.horizontal(|ui| {
						egui::Frame::new()
							.fill(colors.positive.gamma_multiply(0.18))
							.corner_radius(6)
							.inner_margin(egui::Margin::symmetric(7, 2))
							.show(ui, |ui| {
								ui.label(
									design::semibold(ui, "LIVE STAGE", 11.0).color(colors.positive),
								);
							});
						ui.add_space(6.0);
						ui.add(
							egui::Label::new(design::semibold(ui, topic, 14.0).color(STAGE_TEXT))
								.truncate(),
						);
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							ui.label(
								RichText::new(format!(
									"{speakers_count} speaking · {audience_count} audience"
								))
								.size(12.0)
								.color(STAGE_MUTED),
							);
						});
					});
				});
			body_ui.add_space(8.0);
		}
		if entries.is_empty() {
			body_ui.add_space((body_ui.available_height() * 0.4).max(0.0));
			body_ui.vertical_centered(|ui| {
				ui.label(
					design::semibold(
						ui,
						crate::i18n::translate_if_key(if !state.demo && !state.gateway_connected {
							"voice-voice-channel-participant-list-unavailable-while-disconnected"
						} else {
							"voice-voice-channel-no-one-s-here-yet"
						}),
						18.0,
					)
					.color(STAGE_TEXT),
				);
			});
		} else {
			if !state.demo && !state.gateway_connected {
				body_ui.label(
					RichText::new(crate::i18n::translate(
						"voice-voice-channel-last-known-participants-a-reconnect-to-refresh",
					))
					.small()
					.color(STAGE_MUTED),
				);
			}
			self.voice_chrome_hidden = 1.0 - reveal;
			if is_stage {
				let (speakers, audience): (Vec<_>, Vec<_>) = entries
					.iter()
					.cloned()
					.partition(|e| !e.participant.suppressed);
				if speakers.is_empty() {
					body_ui.add_space(16.0);
					body_ui.vertical_centered(|ui| {
						ui.label(
							design::medium(ui, "No active speakers on stage yet.", 15.0)
								.color(STAGE_MUTED),
						);
					});
					body_ui.add_space(16.0);
				} else {
					let audience_reserve = if audience.is_empty() { 0.0 } else { 126.0 };
					let speakers_height =
						(body_ui.available_height() - audience_reserve).max(120.0);
					let speakers_rect = egui::Rect::from_min_size(
						body_ui.cursor().min,
						egui::vec2(body_ui.available_width(), speakers_height),
					);
					body_ui.allocate_ui_with_layout(
						speakers_rect.size(),
						egui::Layout::top_down(egui::Align::Min),
						|ui| {
							self.participant_tiles(ui, state, channel, &speakers, false);
						},
					);
				}
				if !audience.is_empty() {
					let colors = design::palette(&body_ui);
					body_ui.add_space(8.0);
					body_ui.label(
						design::semibold(ui, format!("AUDIENCE — {}", audience.len()), 11.5)
							.color(STAGE_MUTED),
					);
					body_ui.add_space(4.0);
					egui::ScrollArea::vertical()
						.id_salt(("stage-audience", channel))
						.max_height(96.0)
						.show(&mut body_ui, |ui| {
							ui.horizontal_wrapped(|ui| {
								ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
								for entry in &audience {
									let (user, name) = resolve_member(state, entry);
									let name = name.to_owned();
									let hand = entry.participant.requesting_to_speak;
									egui::Frame::new()
										.fill(TILE_FILL)
										.stroke(if hand {
											egui::Stroke::new(1.0, colors.accent)
										} else {
											egui::Stroke::new(1.0, design::hairline_color(true))
										})
										.corner_radius(8)
										.inner_margin(egui::Margin::symmetric(8, 4))
										.show(ui, |ui| {
											ui.horizontal(|ui| {
												ui.spacing_mut().item_spacing.x = 6.0;
												if let Some(user) = user {
													self.avatars
														.show_quiet(ui, user, 20.0, state.demo);
												} else {
													let (r, _) = ui.allocate_exact_size(
														egui::Vec2::splat(20.0),
														egui::Sense::hover(),
													);
													design::paint_avatar(ui, &name, 20.0, r);
												}
												ui.label(
													design::medium(ui, &name, 12.5)
														.color(STAGE_TEXT),
												);
												if hand {
													ui.label(
														design::semibold(ui, "Hand raised", 11.0)
															.color(colors.accent),
													);
												}
											});
										});
								}
							});
						});
				}
			} else {
				self.participant_tiles(&mut body_ui, state, channel, &entries, false);
			}
			self.voice_chrome_hidden = 0.0;
		}

		self.apply_watch_request(state);
		let now = ui.input(|input| input.time);
		let show_previews =
			connected && !self.voice_chat_open && self.voice_show_new_message_previews;
		self.voice_message_previews
			.update(state, channel, show_previews, now);
		if show_previews && !self.voice_message_previews.items.is_empty() {
			self.show_voice_message_previews(ui, rect, bottom);
			ui.ctx()
				.request_repaint_after(std::time::Duration::from_millis(250));
		}
		let bar = egui::Rect::from_min_max(
			egui::pos2(rect.left(), rect.bottom() - bottom),
			rect.right_bottom(),
		);
		if full {
			chrome_shade(ui, rect, 96.0, false, reveal);
		}
		let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(
			egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
		));
		if connected {
			bar_ui.set_opacity(reveal);
			self.call_controls(&mut bar_ui, state, channel, commands);
		} else {
			bar_ui.horizontal_centered(|ui| {
				ui.add_space((ui.available_width() - 160.0).max(0.0) * 0.5);
				self.call_button(ui, state, channel, commands);
			});
		}
	}

	/// Which stage tiles a channel would show, in stage order.
	fn stage_tiles<'a>(
		&self,
		state: &State,
		channel: Id,
		entries: &'a [RosterEntry],
	) -> Vec<Tile<'a>> {
		let call = state
			.voice
			.active
			.as_ref()
			.filter(|call| call.channel == channel && call.phase != Phase::Failed);
		let mut tiles = Vec::with_capacity(entries.len() + 2);
		if call.is_some_and(|call| {
			self.screen.context == Some((state.generation, channel, call.request))
				&& self.screen.busy
				&& (self.screen.preview.is_some() || self.screen.preview_paused)
		}) {
			tiles.push(Tile::LocalScreen);
		}
		// Like Discord, every remote share gets its own box beside its streamer's tile; the
		// watched one leads, the rest stay previews until someone clicks to watch.
		let watching = call.and_then(|call| call.watching);
		if let Some(streamer) = watching {
			tiles.push(Tile::Stream(streamer));
		}
		let own = state.user.as_ref().map(|user| user.id);
		tiles.extend(
			entries
				.iter()
				.map(|entry| entry.participant.user)
				.filter(|user| Some(*user) != watching && Some(*user) != own)
				.filter(|user| {
					entries
						.iter()
						.any(|entry| entry.participant.user == *user && entry.participant.streaming)
				})
				.map(Tile::Stream),
		);
		tiles.extend(entries.iter().map(Tile::Participant));
		tiles
	}

	/// True once any stage tile carries video or a live share, so the direct-message stage
	/// can grow.
	pub(super) fn stage_shows_video(&self, state: &State, channel: Id) -> bool {
		let entries = stage_participants(state, channel);
		self.stage_tiles(state, channel, &entries)
			.iter()
			.any(|tile| {
				matches!(tile, Tile::Stream(_)) || self.tile_has_video(state, channel, tile)
			})
	}

	/// Stage tiles: a best-fit grid, or one enlarged video with the rest in a strip below.
	///
	/// `dm` drops the tile plates while no one shares video, matching Discord's
	/// direct-message calls where idle participants are avatars on the stage.
	fn participant_tiles(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: Id,
		entries: &[RosterEntry],
		dm: bool,
	) {
		let mut tiles = self.stage_tiles(state, channel, entries);
		if self.voice_hide_non_video_participants {
			let has_video = tiles.iter().any(|tile| {
				matches!(tile, Tile::Stream(_) | Tile::LocalScreen)
					|| self.tile_has_video(state, channel, tile)
			});
			if has_video {
				tiles.retain(|tile| {
					matches!(tile, Tile::Stream(_) | Tile::LocalScreen)
						|| self.tile_has_video(state, channel, tile)
				});
			}
		}
		if tiles.is_empty() {
			return;
		}
		// Focus survives only while that tile still shows video; Escape restores the grid.
		let focus = self.voice_focus.filter(|focus| {
			tiles
				.iter()
				.any(|tile| tile.focus() == *focus && self.tile_has_video(state, channel, tile))
		});
		let focus = focus.filter(|_| !ui.input(|input| input.key_pressed(egui::Key::Escape)));
		self.voice_focus = focus;
		// A live share turns the avatar-only DM stage into boxed tiles, as in Discord.
		let video = tiles.iter().any(|tile| {
			matches!(tile, Tile::Stream(_) | Tile::LocalScreen)
				|| self.tile_has_video(state, channel, tile)
		});
		let frameless = dm && !video && !state.is_group_dm(channel);
		let area = ui.available_rect_before_wrap();
		if area.width() < 40.0 || area.height() < 40.0 {
			return;
		}
		let mut toggle = None;
		if let Some(focus) = focus {
			let index = tiles
				.iter()
				.position(|tile| tile.focus() == focus)
				.expect("validated focus");
			// The enlarged tile keeps the stage; everyone else becomes a small strip below it,
			// only when the pill-bar toggle asks for them.
			// A short stage drops the strip instead of squeezing the enlarged tile.
			let strip = if tiles.len() > 1
				&& self.voice_focus_participants
				&& area.height() >= MIN_STRIP + TILE_GAP + MIN_FOCUS
			{
				(area.height() * 0.18).clamp(MIN_STRIP, 124.0)
			} else {
				0.0
			};
			let main = egui::Rect::from_min_size(
				area.min,
				egui::vec2(
					area.width(),
					area.height() - strip - if strip > 0.0 { TILE_GAP } else { 0.0 },
				),
			);
			toggle = self.tile(ui, state, channel, &tiles[index], main, false, true);
			if strip > 0.0 {
				// Narrow stages show as many square-or-wider tiles as fit, never clipped ones.
				let fits = ((area.width() + TILE_GAP) / (strip + TILE_GAP)).floor() as usize;
				let shown = (tiles.len() - 1).min(fits.max(1));
				let width = ((area.width() - TILE_GAP * (shown as f32 - 1.0)) / shown as f32)
					.min(strip * 16.0 / 9.0);
				let size = egui::vec2(width, strip);
				let row = size.x * shown as f32 + TILE_GAP * (shown as f32 - 1.0);
				let mut x = area.center().x - row * 0.5;
				let top = main.bottom() + TILE_GAP;
				for (_, tile) in tiles
					.iter()
					.enumerate()
					.filter(|(position, _)| *position != index)
					.take(shown)
				{
					let rect = egui::Rect::from_min_size(egui::pos2(x, top), size);
					x += size.x + TILE_GAP;
					if let Some(focus) = self.tile(ui, state, channel, tile, rect, false, false) {
						toggle = Some(focus);
					}
				}
			}
		} else {
			// Pick the column count that makes the tiles largest inside the stage, so two
			// participants fill the width instead of sitting in a corner. Frameless DM avatars
			// instead keep Discord's tight spacing and shrink to fit a short panel.
			let (columns, size) = if frameless {
				frameless_fit(tiles.len(), area.size())
			} else {
				best_fit(tiles.len(), area.size(), 620.0)
			};
			if size.x < 24.0 || size.y < 24.0 {
				return;
			}
			let rows = tiles.len().div_ceil(columns);
			let content = size.y * rows as f32 + TILE_GAP * (rows as f32 - 1.0);
			let top = area.top() + ((area.height() - content) * 0.5).max(0.0);
			for row in 0..rows {
				let first = row * columns;
				let in_row = (tiles.len() - first).min(columns);
				let width = size.x * in_row as f32 + TILE_GAP * (in_row as f32 - 1.0);
				let mut x = area.center().x - width * 0.5;
				let y = top + (size.y + TILE_GAP) * row as f32;
				for tile in &tiles[first..first + in_row] {
					let rect = egui::Rect::from_min_size(egui::pos2(x, y), size);
					x += size.x + TILE_GAP;
					if let Some(focus) = self.tile(ui, state, channel, tile, rect, frameless, false)
					{
						toggle = Some(focus);
					}
				}
			}
		}
		if let Some(focus) = toggle {
			self.voice_focus = (self.voice_focus != Some(focus)).then_some(focus);
		}
	}

	fn watching(&self, state: &State, channel: Id, streamer: Id) -> bool {
		state.voice.active.as_ref().is_some_and(|call| {
			call.channel == channel
				&& call.phase != Phase::Failed
				&& call.watching == Some(streamer)
		})
	}

	fn remote_texture(&self, user: Id) -> Option<&egui::load::SizedTexture> {
		self.voice_remote_video
			.iter()
			.find(|(id, _)| *id == user)
			.map(|(_, texture)| texture)
	}

	fn tile_has_video(&self, state: &State, channel: Id, tile: &Tile<'_>) -> bool {
		match tile {
			Tile::LocalScreen => self.screen.preview.is_some() || self.screen.preview_paused,
			Tile::Stream(streamer) => self.watching(state, channel, *streamer),
			Tile::Participant(entry) => {
				let own = state
					.user
					.as_ref()
					.is_some_and(|user| user.id == entry.participant.user);
				if own {
					!self.voice_hide_own_camera
						&& self.voice_camera_preview.is_some()
						&& state.voice.active.as_ref().is_some_and(|call| {
							call.channel == channel && call.camera && call.phase != Phase::Failed
						})
				} else {
					entry.participant.video && self.remote_texture(entry.participant.user).is_some()
				}
			}
		}
	}

	/// One stage tile. Returns its focus key when a video tile is clicked to enlarge or restore.
	#[allow(clippy::too_many_arguments)] // Placement and framing flags of one tile.
	fn tile(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: Id,
		tile: &Tile<'_>,
		rect: egui::Rect,
		frameless: bool,
		focused: bool,
	) -> Option<StageFocus> {
		let has_video = self.tile_has_video(state, channel, tile);
		let response = ui.interact(
			rect,
			ui.scope_id().with(("voice-tile", tile.key())),
			if has_video || matches!(tile, Tile::Participant(_) | Tile::Stream(_)) {
				egui::Sense::click()
			} else {
				egui::Sense::hover()
			},
		);
		if !ui.is_rect_visible(rect) {
			return None;
		}
		let compact = rect.height() < 132.0;
		let mut suppress_hover = false;
		let hint = match tile {
			Tile::LocalScreen => {
				let guild = state
					.voice
					.active
					.as_ref()
					.and_then(|call| call.guild)
					.or_else(|| state.channel(channel).and_then(|ch| ch.guild));
				suppress_hover = self.screen_tile(ui, state, channel, guild, rect, compact);
				self.screen
					.capture_status
					.unwrap_or("Your screen · local preview")
			}
			Tile::Stream(streamer) if has_video => {
				self.stream_tile(ui, state, rect, channel, *streamer, false);
				egui::Popup::context_menu(&response)
					.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
					.show(|ui| {
						crate::design::fade_popout(ui);
						self.stream_audio_controls(ui);
						ui.separator();
						if ui.button("Stop watching").clicked() {
							self.watch_request = Some(None);
							ui.close();
						}
					});
				"Screen share you are watching"
			}
			Tile::Stream(streamer) => {
				let watch = self.stream_invite_tile(ui, state, rect, channel, *streamer, compact);
				let can_watch = self.can_watch(state, channel, *streamer);
				response.widget_info(|| {
					egui::WidgetInfo::labeled(egui::Role::Button, can_watch, "Watch Stream")
				});
				if can_watch && (watch || response.clicked()) {
					// In the call, watch directly (DM calls have no guild roster entry);
					// otherwise join the channel first, like the hover preview's button.
					if state
						.voice
						.active
						.as_ref()
						.is_some_and(|call| call.channel == channel)
					{
						self.watch_request = Some(Some(*streamer));
					} else {
						self.stream_preview_watch = Some((channel, *streamer));
					}
				}
				if can_watch {
					response.on_hover_cursor(egui::CursorIcon::PointingHand);
					return None;
				}
				"Join this voice channel before watching"
			}
			Tile::Participant(entry) => {
				self.participant_tile(ui, state, entry, rect, frameless, compact);
				self.voice_participant_menu(&response, state, entry);
				""
			}
		};
		if has_video {
			let label = if focused {
				"Click or press Escape to return to the grid"
			} else {
				"Click to enlarge"
			};
			response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
			let hover = if hint.is_empty() {
				label.to_owned()
			} else {
				format!("{hint} · {label}")
			};
			if response.clicked() {
				return Some(tile.focus());
			}
			if !suppress_hover {
				response.on_hover_text(hover);
			}
		} else if !hint.is_empty() && !suppress_hover {
			response.on_hover_text(hint);
		}
		None
	}

	fn screen_tile(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: Id,
		guild: Option<Id>,
		rect: egui::Rect,
		compact: bool,
	) -> bool {
		if self.screen.preview_paused {
			Self::paint_paused_preview(ui, rect);
			return false;
		}
		let content = self
			.screen
			.preview
			.as_ref()
			.map(|texture| {
				let content = fit_rect(rect, texture.resolution_vec2());
				ui.put(
					content,
					egui::Image::from_texture((texture.id(), content.size())).corner_radius(12),
				);
				content
			})
			.unwrap_or(rect);
		ui.painter().rect_stroke(
			content,
			12,
			egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
			egui::StrokeKind::Inside,
		);
		if !compact {
			let opacity = self.badge_opacity();
			if let Some(name_rect) = name_badge(ui, content, "Your screen", &[], opacity) {
				let viewer_count = self.screen.viewer_count;
				let count_text = viewer_count.to_string();
				let font = egui::FontId::new(13.0, design::medium_family(ui.ctx()));
				let text_color = if viewer_count > 0 {
					STAGE_TEXT
				} else {
					STAGE_MUTED
				};
				let galley = ui.painter().layout_no_wrap(count_text, font, text_color);
				let badge_w = 8.0 + 13.0 + 5.0 + galley.size().x + 8.0;
				let left = name_rect.right() + 6.0;
				if left + badge_w <= content.right() - 8.0 {
					let badge = egui::Rect::from_min_size(
						egui::pos2(left, name_rect.top()),
						egui::vec2(badge_w, 24.0),
					);
					let mut painter = ui.painter().clone();
					painter.multiply_opacity(opacity);
					painter.rect(
						badge,
						8,
						egui::Color32::from_black_alpha(178),
						egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
						egui::StrokeKind::Inside,
					);
					crate::icons::paint(
						&painter,
						crate::icons::Icon::People,
						egui::Rect::from_center_size(
							egui::pos2(badge.left() + 8.0 + 6.5, badge.center().y),
							egui::Vec2::splat(13.0),
						),
						text_color,
					);
					painter.galley(
						egui::pos2(
							badge.left() + 8.0 + 13.0 + 5.0,
							badge.center().y - galley.size().y * 0.5,
						),
						galley,
						text_color,
					);
					let accessible = if viewer_count == 1 {
						"1 viewer".to_owned()
					} else {
						format!("{viewer_count} viewers")
					};
					let badge_response = ui.interact(
						badge,
						ui.scope_id().with("screen-viewers-badge"),
						egui::Sense::hover(),
					);
					badge_response.widget_info(|| {
						egui::WidgetInfo::labeled(egui::Role::Label, true, &accessible)
					});
					let badge_hovered = badge_response.hovered() || ui.rect_contains_pointer(badge);
					if (badge_hovered || badge_response.has_focus())
						&& !ui.ctx().input(|input| input.pointer.any_down())
						&& !egui::Popup::is_any_open(ui.ctx())
					{
						egui::Tooltip::for_widget(&badge_response).show(|ui| {
							paint_viewer_tooltip(
								ui,
								&mut self.avatars,
								state,
								channel,
								guild,
								viewer_count,
								&self.screen.viewers,
							);
						});
					}
					return badge_hovered;
				}
			}
		}
		false
	}

	fn paint_paused_preview(ui: &egui::Ui, rect: egui::Rect) {
		ui.painter().rect(
			rect,
			12,
			TILE_FILL,
			egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
			egui::StrokeKind::Inside,
		);
		let width = (rect.width() - 48.0).max(40.0);
		let title_size = if rect.height() < 160.0 { 16.0 } else { 22.0 };
		let body_size = if rect.height() < 160.0 { 13.0 } else { 16.0 };
		let title = ui.painter().layout(
			crate::i18n::translate("screen-preview-paused-title"),
			egui::FontId::new(title_size, design::semibold_family(ui.ctx())),
			egui::Color32::WHITE,
			width,
		);
		let body = ui.painter().layout(
			crate::i18n::translate("screen-preview-paused-body"),
			egui::FontId::proportional(body_size),
			STAGE_MUTED,
			width,
		);
		let gap = 8.0;
		let top = rect.center().y - (title.size().y + gap + body.size().y) / 2.0;
		let title_height = title.size().y;
		ui.painter().galley(
			egui::pos2(rect.center().x - title.size().x / 2.0, top),
			title,
			egui::Color32::WHITE,
		);
		ui.painter().galley(
			egui::pos2(
				rect.center().x - body.size().x / 2.0,
				top + title_height + gap,
			),
			body,
			STAGE_MUTED,
		);
	}

	/// The screen share this device chose to watch: the latest decoded picture or a status.
	fn stream_tile(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		rect: egui::Rect,
		channel: Id,
		streamer: Id,
		overlay: bool,
	) {
		let name = participant_user(state, channel, streamer)
			.map_or_else(|| "Participant".to_owned(), |user| user.name.clone());
		let content = match &self.voice_stream_view {
			Some(texture) => {
				let content = fit_rect(rect, texture.size);
				ui.put(
					content,
					egui::Image::from_texture((texture.id, content.size())).corner_radius(12),
				);
				ui.painter().rect_stroke(
					content,
					12,
					egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
					egui::StrokeKind::Inside,
				);
				content
			}
			None => {
				ui.painter().rect(
					rect,
					12,
					TILE_FILL,
					egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
					egui::StrokeKind::Inside,
				);
				if rect.height() >= 132.0 {
					let status = if self.voice_stream_status.is_empty() {
						"Connecting to the stream…"
					} else {
						self.voice_stream_status
					};
					let spinner = egui::Rect::from_center_size(
						rect.center() - egui::vec2(0.0, 20.0),
						egui::Vec2::splat(36.0),
					);
					design::brand_loader_in(ui, spinner);
					ui.painter().text(
						rect.center() + egui::vec2(0.0, 18.0),
						egui::Align2::CENTER_CENTER,
						status,
						egui::FontId::proportional(13.0),
						STAGE_MUTED,
					);
				}
				rect
			}
		};
		// Even a small strip-sized share names whose screen it is.
		if content.height() >= 72.0 {
			name_badge(
				ui,
				content,
				&format!("{name}'s screen"),
				&[],
				self.badge_opacity(),
			);
		}
		// Fullscreen has no call bar, so it keeps its own small audio and stop actions.
		if overlay {
			self.stream_overlay_controls(ui, content);
		}
	}

	/// Bottom-right actions over a fullscreen share: stream audio and Stop watching.
	fn stream_overlay_controls(&mut self, ui: &mut egui::Ui, content: egui::Rect) {
		let height = 40.0;
		let stop_label = "Stop watching";
		let font = egui::FontId::new(13.0, design::medium_family(ui.ctx()));
		let galley = ui
			.painter()
			.layout_no_wrap(stop_label.to_owned(), font, egui::Color32::WHITE);
		let stop = egui::Rect::from_min_size(
			content.right_bottom() - egui::vec2(16.0 + galley.size().x + 24.0, 16.0 + height),
			egui::vec2(galley.size().x + 24.0, height),
		);
		let audio = egui::Rect::from_min_size(
			stop.left_top() - egui::vec2(8.0 + height, 0.0),
			egui::Vec2::splat(height),
		);
		let danger = design::palette(ui).danger;
		let response = ui.allocate_rect(audio, egui::Sense::click());
		ui.painter().rect_filled(
			audio,
			8,
			egui::Color32::from_black_alpha(if response.hovered() { 220 } else { 170 }),
		);
		crate::icons::paint(
			ui.painter(),
			crate::icons::Icon::Speaker,
			audio.shrink(10.0),
			if self.voice_stream_volume() == 0 {
				danger
			} else {
				egui::Color32::WHITE
			},
		);
		response
			.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Stream audio"));
		egui::Popup::menu(&response)
			.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
			.show(|ui| {
				crate::design::fade_popout(ui);
				self.stream_audio_controls(ui);
			});
		let response = ui.allocate_rect(stop, egui::Sense::click());
		ui.painter().rect_filled(
			stop,
			8,
			if response.hovered() {
				danger
			} else {
				egui::Color32::from_black_alpha(170)
			},
		);
		ui.painter().galley(
			stop.center() - galley.size() * 0.5,
			galley,
			egui::Color32::WHITE,
		);
		response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, stop_label));
		if response
			.on_hover_text("Stop receiving this screen share")
			.clicked()
		{
			self.watch_request = Some(None);
		}
	}

	/// Whether a click on a live share's box may start watching it (joining if needed).
	fn can_watch(&self, state: &State, channel: Id, streamer: Id) -> bool {
		let connected = state.voice.active.as_ref().is_some_and(|call| {
			call.channel == channel && matches!(call.phase, Phase::Connected | Phase::Waiting)
		});
		(connected || (state.voice.active.is_none() && state.can_call(channel)))
			&& state.user.as_ref().is_none_or(|user| user.id != streamer)
	}

	/// A live share nobody here watches yet: a dark box with a LIVE pill,
	/// the streamer's name and a Watch Stream button. Returns true when the box is clicked.
	fn stream_invite_tile(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		rect: egui::Rect,
		channel: Id,
		streamer: Id,
		compact: bool,
	) -> bool {
		let colors = design::palette(ui);
		ui.painter().rect(
			rect,
			12,
			PILL_FILL,
			egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
			egui::StrokeKind::Inside,
		);
		let name = participant_user(state, channel, streamer)
			.map_or("Participant", |user| user.name.as_str());
		let (pill, font, margin) = if compact {
			(egui::vec2(30.0, 15.0), 9.0, 5.0)
		} else {
			(egui::vec2(40.0, 20.0), 11.0, 8.0)
		};
		let live = egui::Rect::from_min_size(rect.left_top() + egui::Vec2::splat(margin), pill);
		ui.painter().rect_filled(live, 4, colors.badge_fill());
		ui.painter().text(
			live.center(),
			egui::Align2::CENTER_CENTER,
			"LIVE",
			egui::FontId::new(font, design::medium_family(ui.ctx())),
			egui::Color32::WHITE,
		);
		let enabled = self.can_watch(state, channel, streamer);
		if !compact {
			self.watch_stream_button(ui, rect, name, enabled);
		}
		// One click target over the whole box, button included.
		let response = ui.interact(
			rect,
			ui.scope_id().with(("voice-watch-stream", streamer)),
			if enabled {
				egui::Sense::click()
			} else {
				egui::Sense::hover()
			},
		);
		enabled && response.clicked()
	}

	fn watch_stream_button(&self, ui: &mut egui::Ui, rect: egui::Rect, name: &str, enabled: bool) {
		let opacity = self.badge_opacity();
		name_badge(ui, rect, &format!("{name}'s screen"), &[], opacity);
		let font = egui::FontId::new(14.0, design::medium_family(ui.ctx()));
		let label = "Watch Stream";
		let galley = ui
			.painter()
			.layout_no_wrap(label.to_owned(), font, egui::Color32::WHITE);
		let icon = 18.0;
		let size = egui::vec2(galley.size().x + icon + 8.0 + 32.0, 36.0);
		let button = egui::Rect::from_center_size(rect.center(), size);
		if !rect.contains_rect(button) {
			return;
		}
		let fill = if !enabled {
			egui::Color32::from_white_alpha(24)
		} else if ui.rect_contains_pointer(button) {
			egui::Color32::from_white_alpha(56)
		} else {
			egui::Color32::from_white_alpha(36)
		};
		ui.painter().rect_filled(button, 8, fill);
		let text = if enabled {
			egui::Color32::WHITE
		} else {
			STAGE_MUTED
		};
		let left = button.center().x - (galley.size().x + icon + 8.0) * 0.5;
		crate::icons::paint(
			ui.painter(),
			crate::icons::Icon::ScreenShare,
			egui::Rect::from_min_size(
				egui::pos2(left, button.center().y - icon * 0.5),
				egui::Vec2::splat(icon),
			),
			text,
		);
		ui.painter().galley(
			egui::pos2(left + icon + 8.0, button.center().y - galley.size().y * 0.5),
			galley,
			text,
		);
	}

	fn stream_audio_controls(&mut self, ui: &mut egui::Ui) {
		ui.set_width(232.0);
		ui.spacing_mut().item_spacing.y = 8.0;
		design::switch(
			ui,
			"voice-stream-audio-controls-mute-stream-audio",
			None,
			&mut self.voice_stream_muted,
		);
		gain_slider(
			ui,
			self.voice_stream_volume.get_or_insert(100),
			"voice-stream-audio-controls-stream-volume",
		);
		design::card_divider(ui);
		let colors = design::palette(ui);
		let mut attenuation = self.voice_processing.stream_attenuation.min(80);
		ui.label(design::medium(ui, "Stream attenuation", 13.0).color(colors.text_strong));
		if design::slider(ui, &mut attenuation, 0..=80, "%").changed() {
			self.voice_processing.stream_attenuation = attenuation;
		}
		design::hint(ui, "Lowers watched stream audio while teammates speak");
	}

	/// Apply a tile's watch click once the stage has mutable state again.
	pub(super) fn apply_watch_request(&mut self, state: &mut State) {
		match self.watch_request.take() {
			// Like Discord, a share opens enlarged as soon as you choose to watch it.
			Some(Some(user)) => {
				if state.watch_stream(user).is_some() {
					self.voice_focus = Some(StageFocus::Stream(user));
				}
			}
			Some(None) => state.stop_watching(),
			None => {}
		}
	}
	pub(super) fn apply_ring_request(&mut self, state: &mut State, commands: &mut Vec<Command>) {
		if let Some((channel, request, recipient, stop)) = self.ring_request.take()
			&& let Some(command) = state.ring_recipient(channel, request, recipient, stop)
		{
			state.voice.ring_error = None;
			commands.push(command);
		}
	}

	fn participant_tile(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		entry: &RosterEntry,
		rect: egui::Rect,
		frameless: bool,
		compact: bool,
	) {
		let size = rect.size();
		let (user, name) = resolve_member(state, entry);
		let colors = design::palette(ui);
		let own = state
			.user
			.as_ref()
			.is_some_and(|user| user.id == entry.participant.user);
		let call = state
			.voice
			.active
			.as_ref()
			.filter(|call| call.channel == entry.channel && call.phase != Phase::Failed);
		let inactive = inactive_recipient(state, entry.channel, entry.participant.user);
		// The local preview is mirrored like a webcam; remote cameras fill the tile edge to edge.
		let video = if own && !self.voice_hide_own_camera && call.is_some_and(|call| call.camera) {
			self.voice_camera_preview
				.as_ref()
				.map(|texture| (texture.id(), texture.resolution_vec2(), true))
		} else if entry.participant.video {
			self.remote_texture(entry.participant.user)
				.map(|texture| (texture.id, texture.size, false))
		} else {
			None
		};
		if !frameless {
			ui.painter().rect(
				rect,
				12,
				TILE_FILL,
				egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
				egui::StrokeKind::Inside,
			);
		}
		if let Some((id, image, mirror)) = video {
			cover_image(ui, rect, id, image, mirror);
		}
		let shown = shown_participant(state, entry);
		let speaking = self.is_speaking(state, entry.channel, &shown);
		let avatar_size = tile_avatar(size, frameless);
		let ringing = inactive
			&& state
				.voice
				.ringing(entry.channel)
				.contains(&entry.participant.user);
		let offset = if compact {
			0.0
		} else if frameless {
			14.0
		} else {
			10.0
		};
		let avatar_rect = egui::Rect::from_center_size(
			rect.center() - egui::vec2(0.0, offset),
			egui::Vec2::splat(avatar_size),
		);
		let mut avatar_ui = ui.new_child(egui::UiBuilder::new().max_rect(avatar_rect));
		if video.is_some() {
			avatar_ui.set_opacity(0.0);
		} else if ringing {
			// Only a ringing recipient keeps a faded seat before joining.
			avatar_ui.set_opacity(0.45);
		}
		if ringing && video.is_none() {
			ringing_pulse(ui, avatar_rect);
		}
		let avatar = if let Some(user) = user {
			self.avatars
				.show(&mut avatar_ui, user, avatar_size, state.demo)
		} else {
			design::avatar(&mut avatar_ui, name, avatar_size)
		};
		// Mute state reads as Discord's red ring plus the matching slashed glyph.
		let silenced = if inactive {
			None
		} else if shown.deafened || shown.server_deafened {
			Some(crate::icons::Icon::HeadphonesSlash)
		} else if shown.muted || shown.server_muted {
			Some(crate::icons::Icon::MicrophoneSlash)
		} else if self.voice_user_locally_muted(entry.participant.user) {
			// Silenced on this device only; the speaker glyph separates it from a microphone mute.
			Some(crate::icons::Icon::Speaker)
		} else {
			None
		};
		let tile_speaking = speaking;
		if let Some(icon) = silenced
			&& video.is_none()
		{
			if !tile_speaking {
				ui.painter().circle_stroke(
					avatar.rect.center(),
					avatar.rect.width() * 0.5 + 2.0,
					egui::Stroke::new(2.0, colors.danger),
				);
			}
			// The badge scales down with small avatars so it never hides the face.
			let radius = (avatar_size * 0.2).clamp(7.0, 12.0);
			let badge = avatar.rect.right_bottom() - egui::Vec2::splat(avatar_size * 0.14);
			ui.painter().circle_filled(badge, radius, STAGE_FILL);
			ui.painter()
				.circle_filled(badge, radius - 2.0, colors.badge_fill());
			crate::icons::paint(
				ui.painter(),
				icon,
				egui::Rect::from_center_size(badge, egui::Vec2::splat(radius)),
				egui::Color32::WHITE,
			);
		}
		if video.is_none() && frameless {
			speaking_avatar(
				ui,
				avatar.id.with(("stage-speaking", entry.participant.user)),
				&avatar,
				name,
				tile_speaking,
			);
		}
		let tile_level = speaking_level(
			ui.ctx(),
			avatar
				.id
				.with(("stage-tile-speaking", entry.participant.user)),
			tile_speaking && !frameless,
		);
		if !frameless && tile_level > 0.005 {
			ui.painter().rect_stroke(
				rect.shrink(1.0),
				12,
				egui::Stroke::new(2.0, colors.positive.gamma_multiply(tile_level)),
				egui::StrokeKind::Inside,
			);
		}
		self.voice_participant_menu(&avatar, state, entry);
		if inactive {
			let label = crate::i18n::translate(if ringing {
				"voice-recipient-ringing"
			} else {
				"voice-recipient-not-in-call"
			});
			let status = format!("{name} · {label}");
			avatar.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &status));
			avatar.clone().on_hover_text(status);
			// Plates keep a small corner status; the frameless DM stage relies on the ring.
			if !frameless && !compact {
				ui.put(
					egui::Rect::from_min_size(
						rect.left_top() + egui::vec2(8.0, 6.0),
						egui::vec2((size.x - 16.0).max(16.0), 18.0),
					),
					egui::Label::new(RichText::new(label).size(11.0).color(STAGE_MUTED)).truncate(),
				);
			}
		}
		if let Some(user) = user {
			self.profile.person_click(ui, &avatar, None, user);
		}
		// Discord's LIVE pill marks a streamer on every tile size; strip tiles get a small one
		// so it never covers the avatar.
		if entry.participant.streaming {
			let (pill, font) = if compact {
				(egui::vec2(30.0, 15.0), 9.0)
			} else {
				(egui::vec2(40.0, 20.0), 11.0)
			};
			let margin = if compact { 5.0 } else { 8.0 };
			let live = egui::Rect::from_min_size(rect.left_top() + egui::Vec2::splat(margin), pill);
			ui.painter().rect_filled(live, 4, colors.badge_fill());
			ui.painter().text(
				live.center(),
				egui::Align2::CENTER_CENTER,
				"LIVE",
				egui::FontId::new(font, design::medium_family(ui.ctx())),
				egui::Color32::WHITE,
			);
		}
		if compact {
			return;
		}
		// Name label with the mute glyph: a bottom-left badge on plates, centred under the
		// avatar once the plates are gone.
		if frameless {
			// One truncated line: tight avatar spacing must not wrap long names into the bar.
			let mut job = egui::text::LayoutJob::simple_singleline(
				name.to_owned(),
				egui::FontId::new(13.0, design::medium_family(ui.ctx())),
				STAGE_TEXT,
			);
			job.wrap = egui::text::TextWrapping::truncate_at_width((size.x - 8.0).max(20.0));
			let galley = ui.painter().layout_job(job);
			ui.painter().galley(
				egui::pos2(
					rect.center().x - galley.size().x * 0.5,
					avatar_rect.bottom() + 24.0 - galley.size().y * 0.5,
				),
				galley,
				STAGE_TEXT,
			);
		} else {
			let mut badge_icons = Vec::new();
			if video.is_some() && !inactive {
				if self.voice_user_locally_muted(entry.participant.user) {
					badge_icons.push((crate::icons::Icon::Speaker, colors.danger));
				}
				if shown.muted || shown.server_muted {
					badge_icons.push((
						crate::icons::Icon::MicrophoneSlash,
						if shown.server_muted {
							colors.danger
						} else {
							STAGE_MUTED
						},
					));
				}
				if shown.deafened || shown.server_deafened {
					badge_icons.push((
						crate::icons::Icon::HeadphonesSlash,
						if shown.server_deafened {
							colors.danger
						} else {
							STAGE_MUTED
						},
					));
				}
			}
			name_badge(ui, rect, name, &badge_icons, self.badge_opacity());
		}
	}

	fn stage_notices(&self, state: &State, channel: Id, connected: bool) -> Vec<(String, bool)> {
		let mut notices = Vec::new();
		if let Some(call) = state.voice.active.as_ref().filter(|c| c.channel == channel) {
			if let Some((_, _, error)) = state
				.voice
				.ring_error
				.filter(|(id, request, _)| *id == channel && *request == call.request)
			{
				notices.push((error.into(), true));
			}
			// Screen-share and stream outcomes arrive as toasts; progress lives in the
			// tiles and control tooltips, so the stage carries no status line for them.
			if !self.voice_camera_status.is_empty() {
				notices.push((self.voice_camera_status.into(), false));
			}
			if call.server_muted && call.server_deafened {
				notices.push(("Muted and deafened by the server".into(), false));
			} else if call.server_deafened {
				notices.push(("Deafened by the server".into(), false));
			} else if call.server_muted {
				notices.push(("Muted by the server".into(), false));
			}
			if !state.demo && !state.can_speak(channel) {
				notices.push((
					"Speaking is unavailable in this channel. You can still listen.".into(),
					false,
				));
			} else if !state.demo
				&& state.permission(channel, model::permissions::USE_VAD) != Some(true)
			{
				notices.push((
					"Push-to-talk is required to speak here. Enable it in Voice settings.".into(),
					false,
				));
			}
		} else if !connected {
			if state.demo {
				notices.push((
					"Synthetic participants · microphone and speakers are off.".into(),
					false,
				));
			} else if let Some(reason) = self.call_unavailable(state, channel) {
				notices.push((reason.to_owned(), false));
			}
		}
		notices
	}

	pub(crate) fn call_unavailable(&self, state: &State, channel: Id) -> Option<&'static str> {
		self.calls_unavailable(state).or_else(|| {
			if state
				.voice
				.active
				.as_ref()
				.is_some_and(|call| call.channel == channel)
			{
				Some("You are already in this call.")
			} else if !state.can_call(channel) {
				Some("Joining this channel is unavailable with current permission information.")
			} else {
				// Refused here, before any switch leaves the current call for a full room.
				state.call_full(channel)
			}
		})
	}

	/// Why no call can start right now, whichever channel: the part of [`Self::call_unavailable`]
	/// that profile cards receive each frame, as they cannot see this view.
	pub(crate) fn calls_unavailable(&self, state: &State) -> Option<&'static str> {
		if state.demo {
			Some("Calls are unavailable in the offline preview. No microphone is accessed.")
		} else if !self.voice_available {
			Some("Voice is unavailable in this session.")
		} else if state.auth != AuthState::Authenticated || !state.gateway_connected {
			Some("Reconnect to Discord before calling.")
		} else if self
			.voice_switch
			.as_ref()
			.is_some_and(|switch| switch.confirmed_at.is_some())
		{
			Some("Waiting for the previous call to disconnect.")
		} else {
			None
		}
	}

	/// Device-free membership check with a synthetic connected DM call.
	#[cfg(all(debug_assertions, feature = "demo"))]
	pub fn debug_call_membership_check(mut state: State) {
		state.demo = false;
		let call = state.voice.active.as_ref().unwrap();
		let channel = call.channel;
		let own = state.user.as_ref().unwrap().id;
		let peer = call
			.participants
			.iter()
			.find(|p| p.user != own)
			.unwrap()
			.user;
		assert!(
			stage_participants(&state, channel)
				.iter()
				.any(|p| p.participant.user == peer)
		);
		state.apply_voice(client_core::voice::Event::State {
			guild: None,
			member: None,
			server_muted: false,
			server_deafened: false,
			request: None,
			channel: None,
			user: peer,
			session: None,
			own_session: false,
			negotiation_revision: None,
			muted: false,
			deafened: false,
			video: false,
			streaming: false,
			suppressed: false,
			requesting_to_speak: false,
		});
		assert!(
			!stage_participants(&state, channel)
				.iter()
				.any(|p| p.participant.user == peer)
		);
		for ringing in [vec![peer], vec![]] {
			let expected = !ringing.is_empty();
			state.apply_voice(client_core::voice::Event::Call {
				channel,
				ringing: Some(ringing),
				participants: None,
				unavailable: false,
			});
			assert_eq!(
				stage_participants(&state, channel)
					.iter()
					.any(|p| p.participant.user == peer),
				expected
			);
		}
	}

	/// Device-free check; the caller supplies an offline synthetic call fixture.
	#[cfg(all(debug_assertions, feature = "demo"))]
	pub fn debug_call_switch_check(mut state: State) {
		state.demo = false;
		state.gateway_connected = true;
		assert!(state.start_call(Id(25), false).is_some());
		let mut view = Self {
			voice_available: true,
			..Default::default()
		};
		let mut commands = Vec::new();
		view.request_call(&mut state, Id(22), false, &mut commands);
		assert!(commands.is_empty());
		let from = view
			.voice_switch
			.as_ref()
			.expect("switch requires confirmation")
			.from;
		assert_eq!(state.voice.active.as_ref().unwrap().channel, from.0);
		assert!(state.leave_call().is_some());
		view.voice_switch.as_mut().unwrap().confirmed_at = Some(std::time::Instant::now());
		let ctx = egui::Context::default();
		state.apply_voice(client_core::voice::Event::Departed {
			channel: from.0,
			request: from.1 + 1,
		});
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(commands.is_empty());
		state.apply_voice(client_core::voice::Event::Departed {
			channel: from.0,
			request: from.1,
		});
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(commands.is_empty(), "audio teardown must complete too");
		view.voice_switch_ready = true;
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(matches!(
			commands.as_slice(),
			[Command::Voice(client_core::voice::Command::Join {
				channel: Id(22),
				ring: false,
				..
			})]
		));
		assert!(view.voice_switch.is_none());
		view.request_call(&mut state, Id(25), false, &mut commands);
		assert!(view.voice_switch.is_some());
		state.gateway_connected = false;
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(view.voice_switch.is_none());
	}

	pub(super) fn apply_voice_join(&mut self, state: &mut State, commands: &mut Vec<Command>) {
		if let Some(channel) = self.voice_join.take() {
			self.request_call(state, channel, false, commands);
			// A double-clicked row has no disabled button to explain why nothing joined.
			if let Some(full) = state.call_full(channel) {
				self.toasts.push(crate::design::Level::Error, full);
			}
		}
	}

	pub(crate) fn request_call(
		&mut self,
		state: &mut State,
		channel: Id,
		ring: bool,
		commands: &mut Vec<Command>,
	) {
		let _ = self.request_call_audio(state, channel, ring, None, commands);
	}

	pub(crate) fn request_call_with_audio(
		&mut self,
		state: &mut State,
		channel: Id,
		ring: bool,
		muted: bool,
		deafened: bool,
		commands: &mut Vec<Command>,
	) -> Result<(), String> {
		self.request_call_audio(state, channel, ring, Some((muted, deafened)), commands)
	}

	pub(crate) fn request_call_audio(
		&mut self,
		state: &mut State,
		channel: Id,
		ring: bool,
		audio: Option<(bool, bool)>,
		commands: &mut Vec<Command>,
	) -> Result<(), String> {
		if let Some(reason) = self.call_unavailable(state, channel) {
			return Err(reason.into());
		}
		if let Some(call) = &state.voice.active {
			// A failed call has nothing left to keep, so it is ended without asking.
			let failed = call.phase == Phase::Failed;
			self.voice_switch = Some(CallSwitch {
				from: (call.channel, call.request),
				channel,
				ring,
				generation: state.generation,
				confirmed_at: None,
				audio,
				open: None,
			});
			if failed && let Some(command) = state.leave_call() {
				self.voice_switch
					.as_mut()
					.expect("pending switch")
					.confirmed_at = Some(std::time::Instant::now());
				commands.push(command);
			}
		} else {
			let (muted, deafened) = audio.unwrap_or((self.voice_muted, self.voice_deafened));
			let command = state.try_start_call(channel, ring, muted, deafened)?;
			if audio.is_some() {
				self.voice_muted = muted;
				self.voice_deafened = deafened;
			}
			commands.push(command);
		}
		Ok(())
	}

	/// A profile's Join: a non-ringing join that opens the channel once it starts. When another
	/// call must be left first, the channel opens only after that switch is confirmed, so
	/// "Stay in call" leaves the user where they were. A refused join says why and goes nowhere.
	pub(crate) fn join_from_profile(
		&mut self,
		state: &mut State,
		guild: Id,
		channel: Id,
		commands: &mut Vec<Command>,
	) -> Result<(), String> {
		self.request_call_audio(state, channel, false, None, commands)?;
		if let Some(switch) = self
			.voice_switch
			.as_mut()
			.filter(|switch| switch.channel == channel)
		{
			switch.open = Some(guild);
		} else if state
			.voice
			.active
			.as_ref()
			.is_some_and(|call| call.channel == channel)
		{
			self.open_voice_channel(state, guild, channel, commands);
		}
		Ok(())
	}

	fn open_voice_channel(
		&mut self,
		state: &mut State,
		guild: Id,
		channel: Id,
		commands: &mut Vec<Command>,
	) {
		if self.server_settings.navigate_away(state) {
			self.guild = Some(guild);
			if let Some(command) = state.select(channel) {
				commands.push(command);
			}
		}
	}

	pub(super) fn show_call_switch(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		let Some(switch) = &self.voice_switch else {
			return;
		};
		if switch.generation != state.generation
			|| !self.voice_available
			|| !state.can_call(switch.channel)
		{
			self.voice_switch = None;
			return;
		}
		if let Some(started) = switch.confirmed_at {
			if state.voice.active.is_some() {
				self.voice_switch = None;
			} else if (state.voice.departed == Some(switch.from)
				|| state.voice.abandoned == Some(switch.from))
				&& self.voice_switch_ready
			{
				let switch = self.voice_switch.take().expect("pending switch");
				let (muted, deafened) = switch
					.audio
					.unwrap_or((self.voice_muted, self.voice_deafened));
				match state.try_start_call(switch.channel, switch.ring, muted, deafened) {
					Ok(command) => {
						if switch.audio.is_some() {
							self.voice_muted = muted;
							self.voice_deafened = deafened;
						}
						commands.push(command);
						if let Some(guild) = switch.open {
							self.open_voice_channel(state, guild, switch.channel, commands);
						}
					}
					// The room filled while the old call ended: say why nothing joined.
					Err(reason) => self.toasts.push(crate::design::Level::Error, reason),
				}
			} else if started.elapsed() >= std::time::Duration::from_secs(12) {
				self.voice_switch = None;
				state.status = "Call switch cancelled: previous call did not finish disconnecting. Try joining again.";
			} else {
				ctx.request_repaint_after(std::time::Duration::from_millis(100));
			}
			return;
		}
		if state
			.voice
			.active
			.as_ref()
			.map(|call| (call.channel, call.request))
			!= Some(switch.from)
		{
			self.voice_switch = None;
			return;
		}
		let name = state
			.channel(switch.channel)
			.map_or("the selected channel", |channel| channel.name.as_str());
		match crate::dialog::Confirm::new(
			"switch-call",
			"Switch calls?",
			format!("You are already in another call. Leave it and join {name}?"),
		)
		.confirm_label("Switch call")
		.cancel_label("Stay in call")
		.show(ctx)
		{
			Some(crate::dialog::Choice::Confirmed) => {
				if let Some(command) = state.leave_call() {
					self.voice_switch
						.as_mut()
						.expect("pending switch")
						.confirmed_at = Some(std::time::Instant::now());
					commands.push(command);
				}
			}
			Some(crate::dialog::Choice::Cancelled) => self.voice_switch = None,
			None => {}
		}
	}

	pub(super) fn call_button(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		channel: Id,
		commands: &mut Vec<Command>,
	) -> egui::Response {
		let unavailable = self.call_unavailable(state, channel);
		let incoming = state.voice.incoming == Some(channel);
		let guild = state
			.channels
			.iter()
			.any(|c| c.id == channel && c.kind == 2);
		let label = if guild {
			"Join Voice"
		} else if incoming {
			"Answer call"
		} else if state.voice.has_dm_call(channel) {
			"Join call"
		} else {
			"Start voice call"
		};
		let hint = unavailable.unwrap_or(if state.can_speak(channel) {
			"Join audio. Your microphone starts after the call is secured."
		} else {
			"Join to listen. Speaking is unavailable in this channel."
		});
		let label = crate::i18n::translate_if_key(label);
		let hint = crate::i18n::translate_if_key(hint);
		// Guild channels keep Discord's green Join Voice button; DM headers use an icon.
		let response = if guild {
			let colors = design::palette(ui);
			let fg = design::contrast_text(colors.positive);
			ui.add_enabled(
				unavailable.is_none(),
				egui::Button::new(design::medium(ui, &label, 15.0).color(fg))
					.fill(colors.positive)
					.stroke(egui::Stroke::NONE)
					.corner_radius(8)
					.min_size(egui::vec2(160.0, 40.0)),
			)
		} else {
			ui.add_enabled_ui(unavailable.is_none(), |ui| {
				crate::icons::button(ui, crate::icons::Icon::Phone, 32.0, &label)
			})
			.inner
		}
		.on_hover_text(&hint)
		.on_disabled_hover_text(hint);
		if response.clicked() {
			self.request_call(state, channel, !guild && !incoming, commands);
		}
		response
	}

	pub(super) fn voice_settings(&mut self, ui: &mut egui::Ui, demo: bool, active: bool) {
		let trigger = crate::icons::button(
			ui,
			crate::icons::Icon::Headphones,
			32.0,
			&crate::i18n::translate("voice-voice-settings-output-settings"),
		);
		self.voice_settings_popup(&trigger, demo, active, VoiceMenuMode::DockOutput);
	}

	fn active_stream_popup(&mut self, trigger: &egui::Response, state: &State) {
		let id = trigger.id.with("active-stream-open");
		let mut open = trigger
			.ctx
			.data_mut(|data| *data.get_temp_mut_or_default::<bool>(id));
		if trigger.clicked() {
			open = !open;
		}
		egui::Popup::menu(trigger)
			.open_bool(&mut open)
			.style(|_: &mut egui::Style| {})
			.width(228.0)
			.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
			.frame(crate::context_menu::frame(&trigger.ctx))
			.show(|ui| {
				design::fade_popout(ui);
				ui.set_width(212.0);
				ui.spacing_mut().item_spacing.y = 2.0;
				if voice_menu_action_row(
					ui,
					Some(crate::icons::Icon::StopScreenShare),
					"Stop Streaming",
					true,
				)
				.clicked()
				{
					self.screen.request = Some(crate::screen::Request::Stop);
					ui.close();
				}
				let can_update = !state.demo
					&& self.screen.supported
					&& self.screen.active_settings.is_some()
					&& state.voice.active.as_ref().is_some_and(|call| {
						matches!(call.phase, Phase::Connected | Phase::Waiting)
							&& state.can_stream(call.channel)
					});
				ui.add_enabled_ui(can_update, |ui| {
					if voice_menu_action_row(
						ui,
						Some(crate::icons::Icon::ScreenShare),
						"Change Stream",
						false,
					)
					.clicked()
					{
						self.screen.open_change(state);
						ui.close();
					}
					let quality_row = voice_menu_submenu_row(ui, "Stream Quality", None);
					egui::containers::menu::SubMenu::new()
						.config(crate::context_menu::submenu_config(ui.ctx()))
						.show(ui, &quality_row, |ui| {
							ui.set_width(184.0);
							ui.spacing_mut().item_spacing.y = 2.0;
							let active = self.screen.active_settings;
							let (src_w, src_h, refresh_hz) = self.screen.active_source_geometry();
							let active_res = self.screen.active_resolution();
							let after_pick = active.is_some_and(|s| s.source.sized_after_pick());
							voice_menu_section_header(ui, "Frame Rate");
							for fps in client_core::screen::offered_frame_rates(refresh_hz) {
								let selected = active.is_some_and(|s| s.fps == fps);
								if voice_menu_radio_row(ui, &format!("{fps} FPS"), None, selected)
									.clicked()
								{
									self.screen.request_live_update(None, Some(fps), None);
								}
							}
							design::card_divider(ui);
							voice_menu_section_header(ui, "Resolution");
							for res in
								client_core::screen::offered_resolutions(src_w, src_h, after_pick)
							{
								let label = match res {
									client_core::screen::Resolution::Source => "Source".to_owned(),
									client_core::screen::Resolution::Preset { height, .. } => {
										format!("{height}p")
									}
								};
								let selected = active_res == Some(res);
								if voice_menu_radio_row(ui, &label, None, selected).clicked() {
									self.screen.request_live_update(Some(res), None, None);
								}
							}
						});
					let audio_on = self.screen.active_settings.is_some_and(|s| s.audio);
					if voice_menu_checkbox_row(ui, "Share Stream Audio", audio_on).clicked() {
						self.screen.request_live_update(None, None, Some(!audio_on));
					}
				});
			});
		trigger.ctx.data_mut(|data| data.insert_temp(id, open));
	}

	fn voice_settings_popup(
		&mut self,
		trigger: &egui::Response,
		demo: bool,
		active: bool,
		mode: VoiceMenuMode,
	) -> bool {
		let id = trigger.id.with("voice-settings-open");
		let mut open = trigger
			.ctx
			.data_mut(|data| *data.get_temp_mut_or_default::<bool>(id));
		if trigger.clicked() {
			open = !open;
		}
		let mut deafen_toggled = false;
		egui::Popup::menu(trigger)
			.open_bool(&mut open)
			.style(|_: &mut egui::Style| {})
			.width(276.0)
			.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
			.frame(crate::context_menu::frame(&trigger.ctx))
			.show(|ui| {
				design::fade_popout(ui);
				ui.set_width(260.0);
				ui.spacing_mut().item_spacing.y = 4.0;
				let colors = design::palette(ui);
				let show_input =
					matches!(mode, VoiceMenuMode::DockInput | VoiceMenuMode::CallCombined);
				let show_output =
					matches!(mode, VoiceMenuMode::DockOutput | VoiceMenuMode::CallCombined);
				if show_input {
					self.voice_input_meter_visible = true;
				}
				if !demo && !self.voice_available {
					design::notice(
						ui,
						design::Level::Info,
						&crate::i18n::translate(
							"voice-voice-popup-content-install-a-voice-enabled-build-to-use-these-controls",
						),
					);
				}
				ui.add_enabled_ui(!demo && self.voice_available, |ui| {
					if ui.is_enabled() && self.voice_device_status.is_empty() {
						self.voice_device_status = VOICE_DEVICES_LOOKING;
						self.voice_refresh_devices = true;
						ui.ctx().request_repaint();
					}
					if show_input {
						let current_input =
							device_display_name(&self.voice_inputs, self.voice_input.as_deref());
						let input_row =
							voice_menu_submenu_row(ui, "Input Device", Some(&current_input));
						egui::containers::menu::SubMenu::new()
							.config(crate::context_menu::submenu_config(ui.ctx()))
							.show(ui, &input_row, |ui| {
								ui.set_width(248.0);
								ui.spacing_mut().item_spacing.y = 2.0;
								if voice_menu_radio_row(
									ui,
									"System default",
									self.voice_inputs
										.first()
										.map(|(_, name)| name.as_str()),
									self.voice_input.is_none(),
								)
								.clicked()
								{
									self.voice_input = None;
								}
								for (dev_id, name) in &self.voice_inputs {
									let selected = self.voice_input.as_deref() == Some(dev_id.as_str());
									if voice_menu_radio_row(ui, name, None, selected).clicked() {
										self.voice_input = Some(dev_id.clone());
									}
								}
								design::card_divider(ui);
								if voice_menu_action_row(
									ui,
									Some(crate::icons::Icon::Reload),
									"Refresh devices",
									false,
								)
								.clicked()
								{
									self.voice_refresh_devices = true;
								}
							});
						let profile_label = input_profile_label(self.voice_processing.profile);
						let profile_row =
							voice_menu_submenu_row(ui, "Input Profile", Some(profile_label));
						egui::containers::menu::SubMenu::new()
							.config(crate::context_menu::submenu_config(ui.ctx()))
							.show(ui, &profile_row, |ui| {
								ui.set_width(224.0);
								ui.spacing_mut().item_spacing.y = 2.0;
								for (profile, title, desc) in [
									(
										InputProfile::VoiceIsolation,
										"Voice Isolation",
										"Filter background noise",
									),
									(InputProfile::Studio, "Studio", "Raw microphone signal"),
									(InputProfile::Custom, "Custom", "Manual audio settings"),
								] {
									if voice_menu_radio_row(
										ui,
										title,
										Some(desc),
										self.voice_processing.profile == profile,
									)
									.clicked()
									{
										self.voice_processing.profile = profile;
									}
								}
							});
					}
					if show_output {
						let current_output =
							device_display_name(&self.voice_outputs, self.voice_output.as_deref());
						let output_row =
							voice_menu_submenu_row(ui, "Output Device", Some(&current_output));
						egui::containers::menu::SubMenu::new()
							.config(crate::context_menu::submenu_config(ui.ctx()))
							.show(ui, &output_row, |ui| {
								ui.set_width(248.0);
								ui.spacing_mut().item_spacing.y = 2.0;
								if voice_menu_radio_row(
									ui,
									"System default",
									self.voice_outputs
										.first()
										.map(|(_, name)| name.as_str()),
									self.voice_output.is_none(),
								)
								.clicked()
								{
									self.voice_output = None;
								}
								for (dev_id, name) in &self.voice_outputs {
									let selected =
										self.voice_output.as_deref() == Some(dev_id.as_str());
									if voice_menu_radio_row(ui, name, None, selected).clicked() {
										self.voice_output = Some(dev_id.clone());
									}
								}
								design::card_divider(ui);
								if voice_menu_action_row(
									ui,
									Some(crate::icons::Icon::Speaker),
									"Test output",
									false,
								)
								.clicked()
								{
									self.notification_preview =
										Some(model::notification_preferences::Sound::UserJoin);
								}
								if voice_menu_action_row(
									ui,
									Some(crate::icons::Icon::Reload),
									"Refresh devices",
									false,
								)
								.clicked()
								{
									self.voice_refresh_devices = true;
								}
							});
					}
					design::card_divider(ui);
					if show_input {
						voice_menu_section_header(ui, "Input Volume");
						design::slider(ui, &mut self.voice_gain.input_percent, 0..=200, "%");
						voice_menu_section_header(ui, "Input Level");
						voice_input_level_meter(
							ui,
							self.voice_preview_level,
							self.voice_processing.effective().sensitivity_db,
							colors,
						);
					}
					if show_output {
						if show_input {
							ui.add_space(4.0);
						}
						voice_menu_section_header(ui, "Output Volume");
						design::slider(ui, &mut self.voice_gain.output_percent, 0..=200, "%");
					}
				});
				if show_input && self.voice_microphone_unavailable {
					ui.label(
						RichText::new(crate::i18n::translate(
							"voice-voice-popup-content-microphone-unavailable-a-choose-another-input-you-are-still-connected",
						))
						.size(12.0)
						.color(colors.warning),
					);
				}
				if let Some(problem) = device_problem(self.voice_device_status) {
					ui.label(
						RichText::new(crate::i18n::translate_if_key(problem))
							.size(12.0)
							.color(colors.warning),
					);
				}
				if active
					&& mode == VoiceMenuMode::DockOutput
					&& let Some(code) = &self.voice_privacy_code
				{
					let open_id = egui::Id::unique("voice-popup-privacy-code-open");
					let mut priv_open = ui
						.ctx()
						.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
					if design::disclosure(
						ui,
						&crate::i18n::translate("voice-voice-popup-content-voice-privacy-code"),
						priv_open,
					)
					.clicked()
					{
						priv_open = !priv_open;
						ui.ctx().data_mut(|d| d.insert_temp(open_id, priv_open));
					}
					if priv_open {
						design::card(ui, |ui| {
							ui.add(
								egui::Label::new(RichText::new(code).monospace())
									.selectable(true)
									.wrap(),
							);
						});
					}
				}
				design::card_divider(ui);
				if show_input {
					ui.add_enabled_ui(!demo && self.voice_available, |ui| {
						if voice_menu_checkbox_row(ui, "Push to Talk", self.voice_push_to_talk)
							.clicked()
						{
							self.voice_push_to_talk = !self.voice_push_to_talk;
						}
					});
				}
				if mode == VoiceMenuMode::CallCombined {
					let can_deafen = self.controls_enabled_demo(demo);
					ui.add_enabled_ui(can_deafen, |ui| {
						if voice_menu_checkbox_row(ui, "Deafen", self.voice_deafened).clicked() {
							deafen_toggled = true;
						}
					});
				}
				if voice_menu_action_row(
					ui,
					Some(crate::icons::Icon::Gear),
					"Voice Settings",
					false,
				)
				.clicked()
				{
					self.open_voice_settings();
					ui.close();
				}
			});
		trigger.ctx.data_mut(|data| data.insert_temp(id, open));
		deafen_toggled
	}

	fn controls_enabled_demo(&self, demo: bool) -> bool {
		demo || self.voice_available
	}

	fn microphone_preview_controls(&mut self, ui: &mut egui::Ui, active: bool) {
		let colors = design::palette(ui);
		ui.label(design::medium(
			ui,
			crate::i18n::translate("voice-microphone-preview-controls-microphone-test"),
			15.0,
		));
		ui.label(
			RichText::new(crate::i18n::translate_if_key(if active {
				"voice-microphone-preview-controls-leave-the-call-to-test-your-microphone-locally"
			} else {
				"voice-microphone-preview-controls-hear-yourself-through-your-selected-speakers-use-headphones-to-avoid"
			}))
			.size(13.0)
			.color(colors.muted),
		);
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 12.0;
			ui.add_enabled_ui(!active, |ui| {
				if design::button(
					ui,
					&crate::i18n::translate_if_key(if self.voice_preview_requested {
						"voice-microphone-preview-controls-stop-testing"
					} else {
						"voice-microphone-preview-controls-start-testing"
					}),
					if self.voice_preview_requested {
						design::ButtonKind::Outline
					} else {
						design::ButtonKind::Primary
					},
				)
				.clicked()
				{
					self.voice_preview_requested = !self.voice_preview_requested;
					self.voice_preview_status = "";
					self.voice_preview_level = None;
					ui.ctx().request_repaint();
				}
			});
			if self.voice_preview_requested || active {
				let db = self.voice_preview_level.unwrap_or(-100.0);
				ui.label(
					RichText::new(format!(
						"{} {db:.0} dBFS",
						crate::i18n::translate("voice-microphone-preview-controls-input-level")
					))
					.size(13.0)
					.color(colors.muted),
				);
			}
		});
		let (rect, _) =
			ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
		let level = ((self.voice_preview_level.unwrap_or(-100.0) + 80.0) / 80.0).clamp(0.0, 1.0);
		let bars = (rect.width() / 9.0).floor().max(1.0) as usize;
		for index in 0..bars {
			let fraction = index as f32 / bars as f32;
			let color = if fraction < level {
				if fraction > 0.9 {
					colors.danger
				} else if fraction > 0.7 {
					colors.warning
				} else {
					colors.positive
				}
			} else {
				colors.border
			};
			let left = rect.left() + index as f32 * rect.width() / bars as f32;
			ui.painter().rect_filled(
				egui::Rect::from_min_size(
					egui::pos2(left, rect.top()),
					egui::vec2((rect.width() / bars as f32 - 3.0).max(1.0), rect.height()),
				),
				2.0,
				color,
			);
		}
		if !self.voice_preview_status.is_empty() {
			ui.label(
				RichText::new(crate::i18n::translate_if_key(self.voice_preview_status))
					.size(13.0)
					.color(colors.muted),
			);
		}
	}

	pub(super) fn voice_settings_content(
		&mut self,
		ui: &mut egui::Ui,
		demo: bool,
		active: bool,
		compact: bool,
	) {
		let colors = design::palette(ui);
		ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
		ui.spacing_mut().item_spacing.y = if compact { 6.0 } else { 12.0 };
		if !demo && !self.voice_available {
			design::notice(
				ui,
				design::Level::Info,
				&crate::i18n::translate(
					"voice-voice-settings-content-install-a-voice-enabled-build-to-use-these-controls",
				),
			);
		}
		ui.add_enabled_ui(!demo && self.voice_available, |ui| {
			if compact {
				self.voice_audio_controls(ui);
				let proc_id = egui::Id::unique("voice-settings-processing-open");
				let mut proc_open = ui
					.ctx()
					.data(|d| d.get_temp::<bool>(proc_id).unwrap_or(false));
				if design::disclosure(
					ui,
					&crate::i18n::translate(
						"voice-voice-settings-content-voice-processing-input-mode",
					),
					proc_open,
				)
				.clicked()
				{
					proc_open = !proc_open;
					ui.ctx().data_mut(|d| d.insert_temp(proc_id, proc_open));
				}
				if proc_open {
					design::card(ui, |ui| self.voice_processing_controls(ui));
				}
			} else {
				design::group(
					ui,
					&crate::i18n::translate("voice-voice-settings-content-devices-levels"),
					|ui| {
						self.voice_audio_controls(ui);
						design::card_divider(ui);
						self.microphone_preview_controls(ui, active);
					},
				);
				design::group(
					ui,
					&crate::i18n::translate("voice-voice-settings-content-voice-processing"),
					|ui| self.voice_processing_controls(ui),
				);
			}
		});
		if !compact {
			crate::keybinds::show_voice(
				ui,
				&mut self.keybinds,
				&mut self.keybind_capture,
				self.global_keybind_status,
			);
		}
		design::group(
			ui,
			&crate::i18n::translate("voice-voice-settings-content-camera"),
			|ui| self.camera_settings_content(ui, demo),
		);
		if active && let Some(code) = &self.voice_privacy_code {
			let priv_id = egui::Id::unique("voice-settings-privacy-code-open");
			let mut priv_open = ui
				.ctx()
				.data(|d| d.get_temp::<bool>(priv_id).unwrap_or(false));
			if design::disclosure(
				ui,
				&crate::i18n::translate("voice-voice-settings-content-voice-privacy-code"),
				priv_open,
			)
			.clicked()
			{
				priv_open = !priv_open;
				ui.ctx().data_mut(|d| d.insert_temp(priv_id, priv_open));
			}
			if priv_open {
				design::card(ui, |ui| {
					ui.add(
						egui::Label::new(RichText::new(code).monospace())
							.selectable(true)
							.wrap(),
					);
					ui.label(
						RichText::new(crate::i18n::translate(
							"voice-voice-settings-content-compare-with-the-other-participants-this-code-changes-with-the",
						))
						.size(12.0)
						.color(colors.muted),
					);
				});
			}
		}
	}

	fn camera_settings_content(&mut self, ui: &mut egui::Ui, demo: bool) {
		let colors = design::palette(ui);
		ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
		if !cfg!(any(
			target_os = "windows",
			target_os = "macos",
			target_os = "linux"
		)) {
			ui.label(crate::i18n::translate(
				"voice-camera-settings-content-camera-capture-is-unavailable-on-this-platform",
			));
			return;
		}
		if demo && self.voice_cameras.is_empty() {
			self.voice_cameras = vec![
				(
					"synthetic-integrated".into(),
					"Integrated Camera (preview)".into(),
				),
				("synthetic-usb".into(), "USB Camera (preview)".into()),
			];
		}
		if ui.is_enabled()
			&& !demo && self.voice_camera_device_status.is_empty()
			&& !self.voice_camera_devices_loading
		{
			self.voice_camera_device_status = "Looking for cameras...";
			self.voice_refresh_cameras = true;
			ui.ctx().request_repaint();
		}
		let label = ui.label(design::medium(
			ui,
			crate::i18n::translate("voice-camera-settings-content-camera-device"),
			15.0,
		));
		device_combo(
			ui,
			"voice-camera",
			crate::icons::Icon::Video,
			&self.voice_cameras,
			&mut self.voice_camera_device,
		)
		.labelled_by(label.id);
		ui.add_space(8.0);
		ui.label(design::medium(
			ui,
			crate::i18n::translate("screen-body-frame-rate"),
			15.0,
		));
		let selected = usize::from(self.voice_camera_rate == CameraFrameRate::Fps30);
		if let Some(selected) = design::segmented(ui, &["15 fps", "30 fps"], selected) {
			self.voice_camera_rate = if selected == 0 {
				CameraFrameRate::Fps15
			} else {
				CameraFrameRate::Fps30
			};
		}
		ui.horizontal_wrapped(|ui| {
			ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
			ui.add_enabled_ui(!demo && !self.voice_camera_devices_loading, |ui| {
				if design::text_action(
					ui,
					&crate::i18n::translate("voice-camera-settings-content-refresh-cameras"),
				)
				.clicked()
				{
					self.voice_refresh_cameras = true;
				}
			});
			if !self.voice_camera_device_status.is_empty() && !demo {
				ui.label(
					RichText::new(crate::i18n::translate_if_key(
						self.voice_camera_device_status,
					))
					.size(12.0)
					.color(colors.muted),
				);
			}
		});
		if !demo {
			design::hint(
				ui,
				&crate::i18n::translate(
					"voice-camera-settings-content-changing-devices-stops-your-camera-and-takes-effect-the-next",
				),
			);
		}
		if self.voice_settings_open() {
			design::card_divider(ui);
			let width = ui.available_width();
			let (rect, _) = ui.allocate_exact_size(
				egui::vec2(width, (width * 9.0 / 16.0).clamp(160.0, 300.0)),
				egui::Sense::hover(),
			);
			ui.painter().rect_filled(rect, 12, colors.base);
			let texture = self
				.camera_test_texture
				.as_ref()
				.or(self.voice_camera_preview.as_ref());
			let has_picture = texture.is_some();
			if let Some(texture) = texture {
				let size = texture.resolution_vec2();
				let scale = (rect.width() / size.x).min(rect.height() / size.y);
				egui::Image::new(texture)
					.uv(egui::Rect::from_min_max(
						egui::pos2(1.0, 0.0),
						egui::pos2(0.0, 1.0),
					))
					.corner_radius(12)
					.paint_at(
						ui,
						egui::Rect::from_center_size(rect.center(), size * scale),
					);
			}
			if !has_picture || self.camera_test_requested {
				let center = if has_picture {
					egui::pos2(rect.center().x, rect.bottom() - 34.0)
				} else {
					rect.center()
				};
				let button_rect =
					egui::Rect::from_center_size(center, egui::vec2(184.0_f32.min(width), 44.0));
				crate::design::in_rect(ui, button_rect, |ui| {
					ui.add_enabled_ui(!demo && self.camera_test_available, |ui| {
						let (icon, label) = if self.camera_test_requested {
							(crate::icons::Icon::VideoSlash, "Stop preview")
						} else {
							(crate::icons::Icon::Video, "Preview camera")
						};
						let mut response = design::primary_icon_button(ui, icon, label);
						if !self.camera_test_blocked.is_empty() {
							response = response.on_disabled_hover_text(self.camera_test_blocked);
						}
						if response.clicked() {
							self.camera_test_requested = !self.camera_test_requested;
							self.camera_test_status = "";
						}
					});
				});
			}
			if !self.camera_test_status.is_empty() {
				design::hint(ui, self.camera_test_status);
			}
		}
	}

	fn camera_settings_popup(&mut self, trigger: &egui::Response, demo: bool) {
		if demo && self.voice_cameras.is_empty() {
			self.voice_cameras = vec![
				(
					"synthetic-integrated".into(),
					"Integrated Camera (preview)".into(),
				),
				("synthetic-usb".into(), "USB Camera (preview)".into()),
			];
		}
		let id = trigger.id.with("camera-settings-open");
		let mut open = trigger
			.ctx
			.data_mut(|data| *data.get_temp_mut_or_default::<bool>(id));
		if trigger.clicked() {
			open = !open;
		}
		egui::Popup::menu(trigger)
			.open_bool(&mut open)
			.style(|_: &mut egui::Style| {})
			.width(232.0)
			.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
			.frame(crate::context_menu::frame(&trigger.ctx))
			.show(|ui| {
				design::fade_popout(ui);
				ui.set_width(216.0);
				ui.spacing_mut().item_spacing.y = 2.0;
				if !demo
					&& self.voice_camera_device_status.is_empty()
					&& !self.voice_camera_devices_loading
				{
					self.voice_camera_device_status = "Looking for cameras...";
					self.voice_refresh_cameras = true;
					ui.ctx().request_repaint();
				}
				let current_camera =
					device_display_name(&self.voice_cameras, self.voice_camera_device.as_deref());
				let camera_row = voice_menu_submenu_row(ui, "Camera", Some(&current_camera));
				egui::containers::menu::SubMenu::new()
					.config(crate::context_menu::submenu_config(ui.ctx()))
					.show(ui, &camera_row, |ui| {
						ui.set_width(240.0);
						ui.spacing_mut().item_spacing.y = 2.0;
						if !cfg!(any(
							target_os = "windows",
							target_os = "macos",
							target_os = "linux"
						)) {
							ui.label(crate::i18n::translate(
								"voice-camera-settings-content-camera-capture-is-unavailable-on-this-platform",
							));
							return;
						}
						if voice_menu_radio_row(
							ui,
							"System default",
							None,
							self.voice_camera_device.is_none(),
						)
						.clicked()
						{
							self.voice_camera_device = None;
						}
						for (dev_id, name) in &self.voice_cameras {
							let selected =
								self.voice_camera_device.as_deref() == Some(dev_id.as_str());
							if voice_menu_radio_row(ui, name, None, selected).clicked() {
								self.voice_camera_device = Some(dev_id.clone());
							}
						}
						design::card_divider(ui);
						voice_menu_section_header(ui, "Frame Rate");
						for (rate, label) in [
							(CameraFrameRate::Fps15, "15 FPS"),
							(CameraFrameRate::Fps30, "30 FPS"),
						] {
							if voice_menu_radio_row(ui, label, None, self.voice_camera_rate == rate)
								.clicked()
							{
								self.voice_camera_rate = rate;
							}
						}
						design::card_divider(ui);
						ui.add_enabled_ui(!demo && !self.voice_camera_devices_loading, |ui| {
							if voice_menu_action_row(
								ui,
								Some(crate::icons::Icon::Reload),
								"Refresh cameras",
								false,
							)
							.clicked()
							{
								self.voice_refresh_cameras = true;
							}
						});
					});
				design::card_divider(ui);
				if voice_menu_action_row(
					ui,
					Some(crate::icons::Icon::Video),
					"Preview Camera",
					false,
				)
				.clicked()
				{
					self.open_camera_preview_modal(demo);
					ui.close();
				}
				if voice_menu_action_row(
					ui,
					Some(crate::icons::Icon::Gear),
					"Video Settings",
					false,
				)
				.clicked()
				{
					self.open_voice_settings();
					ui.close();
				}
			});
		trigger.ctx.data_mut(|data| data.insert_temp(id, open));
	}

	fn open_camera_preview_modal(&mut self, demo: bool) {
		self.camera_preview_modal_open = true;
		self.camera_test_requested = !demo;
		self.camera_test_status = "";
		if demo && self.voice_cameras.is_empty() {
			self.voice_cameras = vec![
				(
					"synthetic-integrated".into(),
					"Integrated Camera (preview)".into(),
				),
				("synthetic-usb".into(), "USB Camera (preview)".into()),
			];
		} else if !demo
			&& self.voice_camera_device_status.is_empty()
			&& !self.voice_camera_devices_loading
		{
			self.voice_refresh_cameras = true;
		}
	}

	fn toggle_call_camera(
		&mut self,
		state: &mut State,
		commands: &mut Vec<Command>,
		currently_on: bool,
	) {
		if !currently_on && self.voice_always_preview_video {
			self.open_camera_preview_modal(state.demo);
			return;
		}
		if let Some(command) = state.set_call_camera(!currently_on) {
			self.voice_camera_status = "";
			commands.push(command);
		}
	}

	pub(super) fn show_camera_preview_modal(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		if !self.camera_preview_modal_open {
			return;
		}
		let colors = design::palette_for(ctx);
		let can_turn_on = !state.demo
			&& self.controls_enabled(state)
			&& self.voice_camera_available
			&& state.voice.active.as_ref().is_some_and(|call| {
				!call.camera
					&& state.can_camera(call.channel)
					&& matches!(call.phase, Phase::Connected | Phase::Waiting)
			});
		let mut cancel = false;
		let mut turn_on = false;
		let response = crate::dialog::Dialog::new("camera-preview-modal", "Ready to video chat?")
			.icon(crate::icons::Icon::Video)
			.width(480.0)
			.show(ctx, |d| {
				d.content(|ui| {
					ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
					let width = ui.available_width();
					let (rect, _) = ui.allocate_exact_size(
						egui::vec2(width, (width * 9.0 / 16.0).clamp(180.0, 260.0)),
						egui::Sense::hover(),
					);
					ui.painter().rect_filled(rect, 12, colors.base);
					let texture = self
						.camera_test_texture
						.as_ref()
						.or(self.voice_camera_preview.as_ref());
					if let Some(texture) = texture {
						let size = texture.resolution_vec2();
						let scale = (rect.width() / size.x).min(rect.height() / size.y);
						egui::Image::new(texture)
							.uv(egui::Rect::from_min_max(
								egui::pos2(1.0, 0.0),
								egui::pos2(0.0, 1.0),
							))
							.corner_radius(12)
							.paint_at(
								ui,
								egui::Rect::from_center_size(rect.center(), size * scale),
							);
					} else {
						let message = if !self.camera_test_status.is_empty() {
							self.camera_test_status
						} else if !self.camera_test_blocked.is_empty() {
							self.camera_test_blocked
						} else if state.demo {
							"Camera preview is unavailable in the offline preview."
						} else {
							"Starting camera preview…"
						};
						design::in_rect(ui, rect.shrink(20.0), |ui| {
							ui.vertical_centered(|ui| {
								let inner = ui.available_height();
								ui.add_space(((inner - 64.0) * 0.5).max(0.0));
								let (icon_rect, _) = ui.allocate_exact_size(
									egui::Vec2::splat(32.0),
									egui::Sense::hover(),
								);
								crate::icons::paint(
									ui.painter(),
									crate::icons::Icon::VideoSlash,
									icon_rect,
									colors.muted,
								);
								ui.add_space(10.0);
								ui.label(RichText::new(message).size(13.0).color(colors.muted));
							});
						});
					}
					ui.add_space(10.0);
					let label = ui.label(design::medium(ui, "Camera", 13.0).color(colors.muted));
					let previous_device = self.voice_camera_device.clone();
					device_combo(
						ui,
						"camera-preview-modal-device",
						crate::icons::Icon::Video,
						&self.voice_cameras,
						&mut self.voice_camera_device,
					)
					.labelled_by(label.id);
					if self.voice_camera_device != previous_device && !state.demo {
						self.camera_test_requested = true;
						self.camera_test_status = "";
					}
				});
				d.footer(|ui| {
					ui.add_enabled_ui(can_turn_on, |ui| {
						turn_on = crate::dialog::action(
							ui,
							"Turn On Camera",
							crate::dialog::Action::Primary,
						)
						.clicked();
					});
					cancel |= crate::dialog::action(ui, "Cancel", crate::dialog::Action::Neutral)
						.clicked();
					ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
						voice_dialog_checkbox(
							ui,
							"Always preview video",
							&mut self.voice_always_preview_video,
						);
					});
				});
			});
		cancel |= response.close;
		if turn_on {
			self.camera_preview_modal_open = false;
			self.camera_test_requested = false;
			self.camera_test_status = "";
			if let Some(command) = state.set_call_camera(true) {
				self.voice_camera_status = "";
				commands.push(command);
			}
		} else if cancel {
			self.camera_preview_modal_open = false;
			self.camera_test_requested = false;
			self.camera_test_status = "";
		}
	}

	pub(super) fn show_hide_own_camera_dialog(&mut self, ctx: &egui::Context) {
		if !self.voice_hide_own_camera_dialog {
			return;
		}
		let mut cancel = false;
		let mut confirm = false;
		let response = crate::dialog::Dialog::new("hide-own-camera-confirm", "Are you sure?")
			.width(440.0)
			.show(ctx, |d| {
				d.content(|ui| {
					ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
					ui.label(
						RichText::new(
							"Unchecking \"Show My Own Camera\" doesn't end your video, it just hides it from your own personal view. Others in this voice channel will still see your camera. If that's what you wanted, confirm below.",
						)
						.size(14.0),
					);
				});
				d.footer(|ui| {
					confirm =
						crate::dialog::action(ui, "Okay", crate::dialog::Action::Primary).clicked();
					cancel |=
						crate::dialog::action(ui, "Cancel", crate::dialog::Action::Neutral)
							.clicked();
					ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
						voice_dialog_checkbox(
							ui,
							"Don't ask again",
							&mut self.voice_hide_own_camera_dont_ask,
						);
					});
				});
			});
		cancel |= response.close;
		if confirm {
			self.voice_hide_own_camera = true;
			if self.voice_hide_own_camera_dont_ask {
				self.voice_hide_own_camera_confirmed = true;
			}
			self.voice_hide_own_camera_dialog = false;
		} else if cancel {
			self.voice_hide_own_camera_dialog = false;
		}
	}

	fn show_voice_message_previews(&mut self, ui: &mut egui::Ui, rect: egui::Rect, bottom: f32) {
		let colors = design::palette(ui);
		let width = 300.0_f32.min((rect.width() - 2.0 * STAGE_MARGIN).max(160.0));
		let preview_rect = egui::Rect::from_min_max(
			egui::pos2(
				rect.right() - STAGE_MARGIN - width,
				rect.top() + STAGE_MARGIN,
			),
			egui::pos2(
				rect.right() - STAGE_MARGIN,
				(rect.bottom() - bottom - 8.0).max(rect.top() + STAGE_MARGIN + 40.0),
			),
		);
		let mut child = ui.new_child(
			egui::UiBuilder::new()
				.max_rect(preview_rect)
				.layout(egui::Layout::bottom_up(egui::Align::Max)),
		);
		child.spacing_mut().item_spacing.y = 6.0;
		let mut open_chat = false;
		for item in self.voice_message_previews.items.iter().rev() {
			let card = egui::Frame::new()
				.fill(TILE_FILL.gamma_multiply(0.95))
				.stroke(egui::Stroke::new(1.0, design::hairline_color(true)))
				.corner_radius(10)
				.inner_margin(egui::Margin::symmetric(12, 8))
				.show(&mut child, |ui| {
					ui.set_width((width - 24.0).max(120.0));
					ui.vertical(|ui| {
						ui.spacing_mut().item_spacing.y = 2.0;
						ui.add(
							egui::Label::new(
								design::semibold(ui, &item.author, 12.5).color(colors.accent),
							)
							.truncate()
							.selectable(false),
						);
						ui.add(
							egui::Label::new(
								RichText::new(&item.text).size(12.5).color(STAGE_TEXT),
							)
							.truncate()
							.selectable(false),
						);
					});
				});
			let response = card
				.response
				.interact(egui::Sense::click())
				.on_hover_cursor(egui::CursorIcon::PointingHand);
			if response.clicked() {
				open_chat = true;
			}
		}
		if open_chat {
			self.voice_chat_open = true;
			self.focus_switched_composer = true;
			self.voice_message_previews.items.clear();
		}
	}

	fn voice_audio_controls(&mut self, ui: &mut egui::Ui) {
		// Both settings surfaces use this path. Queue discovery once, without opening streams.
		if ui.is_enabled() && self.voice_device_status.is_empty() {
			self.voice_device_status = VOICE_DEVICES_LOOKING;
			self.voice_refresh_devices = true;
			ui.ctx().request_repaint();
		}
		let colors = design::palette(ui);
		let mut device = |ui: &mut egui::Ui, input: bool| {
			let label = ui.label(design::medium(
				ui,
				crate::i18n::translate_if_key(if input {
					"voice-voice-audio-controls-microphone"
				} else {
					"voice-voice-audio-controls-speakers"
				}),
				15.0,
			));
			if input {
				device_combo(
					ui,
					"voice-input",
					crate::icons::Icon::Microphone,
					&self.voice_inputs,
					&mut self.voice_input,
				)
				.labelled_by(label.id);
			} else {
				device_combo(
					ui,
					"voice-output",
					crate::icons::Icon::Headphones,
					&self.voice_outputs,
					&mut self.voice_output,
				)
				.labelled_by(label.id);
			}
		};
		if ui.available_width() >= 480.0 {
			ui.columns(2, |columns| {
				device(&mut columns[0], true);
				device(&mut columns[1], false);
			});
		} else {
			device(ui, true);
			device(ui, false);
		}
		gain_controls(ui, &mut self.voice_gain);
		ui.horizontal_wrapped(|ui| {
			ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
			if design::text_action(
				ui,
				&crate::i18n::translate("voice-voice-audio-controls-refresh-devices"),
			)
			.clicked()
			{
				self.voice_refresh_devices = true;
			}
			if design::text_action(ui, "Test output").clicked() {
				self.notification_preview = Some(model::notification_preferences::Sound::UserJoin);
			}
			if self.voice_gain != crate::VoiceGain::default()
				&& design::text_action(
					ui,
					&crate::i18n::translate("voice-voice-audio-controls-reset-levels"),
				)
				.clicked()
			{
				self.voice_gain = crate::VoiceGain::default();
			}
			if let Some(problem) = device_problem(self.voice_device_status) {
				ui.label(
					RichText::new(crate::i18n::translate_if_key(problem))
						.size(12.0)
						.color(colors.warning),
				);
			}
		});
		design::card_divider(ui);
		let mut attenuation = self.voice_processing.stream_attenuation.min(80);
		design::row(
			ui,
			"Stream attenuation",
			Some("Lowers watched stream audio while teammates speak"),
			|ui| {
				if design::slider(ui, &mut attenuation, 0..=80, "%").changed() {
					self.voice_processing.stream_attenuation = attenuation;
				}
			},
		);
		design::card_divider(ui);
		let sb_vol = self.soundboard_volume.get_or_insert(100);
		design::row(
			ui,
			"Soundboard volume",
			Some("Controls soundboard clips played in voice channels"),
			|ui| {
				design::slider(ui, sb_vol, 0..=200, "%");
			},
		);
		if self.voice_microphone_unavailable {
			design::notice(
				ui,
				design::Level::Warning,
				&crate::i18n::translate(
					"voice-voice-audio-controls-microphone-unavailable-a-choose-another-input-you-are-still-connected",
				),
			);
		}
	}

	fn voice_processing_controls(&mut self, ui: &mut egui::Ui) {
		let colors = design::palette(ui);
		design::section(
			ui,
			&crate::i18n::translate("voice-voice-processing-controls-input-profile"),
			Some(&crate::i18n::translate(
				"voice-voice-processing-controls-applies-to-calls-and-your-local-microphone-test",
			)),
		);
		for (profile, label, detail) in [
			(
				InputProfile::VoiceIsolation,
				"Voice Isolation",
				"Automatic noise suppression, echo cancellation and automatic gain for speech.",
			),
			(
				InputProfile::Studio,
				"Studio",
				"Open microphone without suppression, echo cancellation or automatic gain.",
			),
			(
				InputProfile::Custom,
				"Custom",
				"Choose your noise suppression, sensitivity and processing.",
			),
		] {
			if design::radio_row(
				ui,
				self.voice_processing.profile == profile,
				label,
				Some(detail),
			)
			.clicked()
			{
				self.voice_processing.profile = profile;
			}
		}
		let fell_back = "RNNoise is active: this device is too busy for DeepFilterNet.";
		if self.voice_processing.profile == InputProfile::VoiceIsolation
			&& self.voice_suppression_fell_back
		{
			design::hint(ui, fell_back);
		}
		if self.voice_processing.profile == InputProfile::Custom {
			design::card_divider(ui);
			let processing = &mut self.voice_processing.custom;
			let mut sensitivity = processing.sensitivity_db.is_some();
			if design::switch(
				ui,
				"voice-voice-processing-controls-input-threshold",
				Some(if sensitivity {
					"voice-voice-processing-controls-only-transmit-sound-above-this-level-lower-values-pick-up"
				} else {
					"voice-voice-processing-controls-open-microphone-mute-and-push-to-talk-still-apply"
				}),
				&mut sensitivity,
			)
			.changed()
			{
				processing.sensitivity_db = sensitivity.then_some(-55);
			}
			if let Some(db) = &mut processing.sensitivity_db {
				ui.add_space(4.0);
				design::slider(ui, db, -80..=0, " dBFS");
			}
			if let Some(level) = self.voice_preview_level {
				ui.add(
					egui::ProgressBar::new(((level + 80.0) / 80.0).clamp(0.0, 1.0))
						.text(format!("Input level: {level:.0} dBFS"))
						.fill(
							if processing
								.sensitivity_db
								.is_none_or(|threshold| level >= f32::from(threshold))
							{
								colors.positive
							} else {
								colors.warning
							},
						),
				);
			} else {
				design::hint(
					ui,
					&crate::i18n::translate(
						"voice-voice-processing-controls-start-the-microphone-test-or-join-a-call-to-see",
					),
				);
			}
			design::card_divider(ui);
			let choices = [
				(NoiseSuppression::Auto, "Automatic"),
				(NoiseSuppression::Off, "Off"),
				(NoiseSuppression::RnNoise, "RNNoise"),
				(NoiseSuppression::WebRtc, "WebRTC"),
				(NoiseSuppression::DeepFilterNet, "DeepFilterNet"),
			];
			design::row(
				ui,
				"voice-voice-processing-controls-noise-suppression",
				Some(
					"voice-voice-processing-controls-removes-keyboard-fan-and-room-noise-from-your-microphone",
				),
				|ui| {
					crate::design::Select::from_id_salt("voice-noise-suppression")
						.selected_text(crate::i18n::translate_if_key(
							choices
								.iter()
								.find(|(value, _)| *value == processing.suppression)
								.map_or("voice-voice-processing-controls-off", |(_, label)| *label),
						))
						.width(ui.available_width().min(160.0))
						.show_ui(ui, |ui| {
							for (value, label) in choices {
								ui.selectable_value(
									&mut processing.suppression,
									value,
									crate::i18n::translate_if_key(label),
								);
							}
						});
				},
			);
			if processing.suppression == NoiseSuppression::Auto {
				design::hint(
					ui,
					if self.voice_suppression_fell_back {
						fell_back
					} else {
						"Uses DeepFilterNet, and RNNoise when this device is too busy for it."
					},
				);
			}
			// RNNoise has no strength, so the control waits while it stands in.
			if match processing.suppression {
				NoiseSuppression::WebRtc | NoiseSuppression::DeepFilterNet => true,
				NoiseSuppression::Auto => !self.voice_suppression_fell_back,
				NoiseSuppression::Off | NoiseSuppression::RnNoise => false,
			} {
				ui.add_space(6.0);
				let strength = ["Low", "Moderate", "High", "Very high"];
				design::row(
					ui,
					"voice-voice-processing-controls-suppression-strength",
					None,
					|ui| {
						crate::design::Select::from_id_salt("voice-suppression-strength")
							.selected_text(crate::i18n::translate_if_key(
								strength[usize::from(processing.suppression_level.min(3))],
							))
							.width(ui.available_width().min(160.0))
							.show_ui(ui, |ui| {
								for (index, label) in strength.iter().enumerate() {
									ui.selectable_value(
										&mut processing.suppression_level,
										index as u8,
										crate::i18n::translate_if_key(label),
									);
								}
							});
					},
				);
			}
			design::card_divider(ui);
			design::switch(
				ui,
				"voice-voice-processing-controls-echo-cancellation",
				Some(
					"voice-voice-processing-controls-reduce-speaker-audio-picked-up-by-your-microphone",
				),
				&mut processing.echo_cancellation,
			);
			design::card_divider(ui);
			design::switch(
				ui,
				"voice-voice-processing-controls-automatic-gain-control",
				Some("voice-voice-processing-controls-adjust-microphone-loudness-automatically"),
				&mut processing.automatic_gain,
			);
		}
		design::card_divider(ui);
		design::switch(
			ui,
			"voice-voice-processing-controls-push-to-talk",
			Some(
				"voice-voice-processing-controls-hold-your-configured-shortcut-when-you-want-to-speak",
			),
			&mut self.voice_push_to_talk,
		)
		.on_hover_text(crate::i18n::translate(
			"voice-voice-processing-controls-mute-and-deafen-always-take-priority",
		));
	}

	/// Whether the local mute/deafen controls may emit commands for the active call.
	fn controls_enabled(&self, state: &State) -> bool {
		self.voice_available
			&& !state.demo
			&& state
				.voice
				.active
				.as_ref()
				.is_some_and(|call| call.phase != Phase::Failed)
	}

	fn queue_voice_toggle_cue(&mut self, deafen: bool, active: bool) {
		let cue = match (deafen, active) {
			(true, true) => model::notification_preferences::Sound::Deafen,
			(true, false) => model::notification_preferences::Sound::Undeafen,
			(false, true) => model::notification_preferences::Sound::Mute,
			(false, false) => model::notification_preferences::Sound::Unmute,
		};
		if self.notification_options.allows(cue) {
			self.notification_preview = Some(cue);
		}
	}

	/// Applies one mute (`deafen == false`) or deafen toggle to the newest local choice and
	/// queues its cue. Deafening implies muted; undeafening restores the earlier microphone.
	pub fn toggle_voice(&mut self, deafen: bool) -> (bool, bool) {
		let before = (self.voice_muted, self.voice_deafened);
		let after = client_core::voice::toggle_self_voice(before.0, before.1, deafen);
		(self.voice_muted, self.voice_deafened) = after;
		if after.1 != before.1 {
			self.queue_voice_toggle_cue(true, after.1);
		} else {
			self.queue_voice_toggle_cue(false, after.0);
		}
		after
	}

	/// Mute or deafen toggle: red slashed glyph while active, like Discord's user area.
	/// A held push-to-mute on an otherwise live microphone shows the slashed
	/// microphone in the neutral tone instead, so a momentary hold reads
	/// differently from a latched mute.
	pub(super) fn mute_toggle(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		commands: &mut Vec<Command>,
		deafen: bool,
		size: f32,
	) -> egui::Response {
		let colors = design::palette(ui);
		let Some(call) = state.voice.active.as_ref() else {
			let active = if deafen {
				self.voice_deafened
			} else {
				self.voice_muted || self.voice_deafened
			};
			let label = crate::i18n::translate_if_key(match (deafen, active) {
				(true, true) => "voice-mute-toggle-undeafen",
				(true, false) => "voice-mute-toggle-deafen",
				(false, true) => "voice-mute-toggle-unmute",
				(false, false) => "voice-mute-toggle-mute",
			});
			let response =
				paint_mute_toggle(ui, size, true, active, false, deafen, &label, &colors);
			if response.clicked() {
				self.toggle_voice(deafen);
			}
			return response.on_hover_text(format!(
				"{label}; {}",
				crate::i18n::translate("voice-mute-toggle-applies-to-your-next-call")
			));
		};
		let channel = call.channel;
		let can_speak = state.can_speak(channel);
		let server_enforced = if deafen {
			call.server_deafened
		} else {
			call.server_muted
		};
		let active = if deafen {
			self.voice_deafened || call.server_deafened
		} else {
			self.voice_muted || self.voice_deafened || call.server_muted || !can_speak
		};
		// A momentary push-to-mute stays neutral unless mute/deafen is latched.
		let ptm = !deafen && !active && self.voice_ptm_active;
		let enabled =
			(self.controls_enabled(state) || state.demo) && (deafen || can_speak || state.demo);
		let label = crate::i18n::translate_if_key(match (deafen, active) {
			(true, true) => "voice-mute-toggle-undeafen",
			(true, false) => "voice-mute-toggle-deafen",
			(false, true) => "voice-mute-toggle-unmute",
			(false, false) => "voice-mute-toggle-mute",
		});
		let response = ui
			.add_enabled_ui(enabled, |ui| {
				paint_mute_toggle(ui, size, enabled, active, ptm, deafen, &label, &colors)
			})
			.inner
			.on_hover_text(crate::i18n::translate_if_key(
				&(if !enabled {
					if !can_speak && !deafen {
						crate::i18n::translate(
							"voice-mute-toggle-speaking-is-unavailable-in-this-channel",
						)
					} else {
						crate::i18n::translate(
							"voice-mute-toggle-controls-are-unavailable-in-this-build-or-preview",
						)
					}
				} else if server_enforced {
					crate::i18n::translate(if deafen {
						"voice-voice-participant-deafened-by-server"
					} else {
						"voice-voice-participant-muted-by-server"
					})
				} else {
					label.clone()
				}),
			));
		if response.clicked() {
			let (muted, deafened) = self.toggle_voice(deafen);
			if let Some(command) = state.set_call_mute(muted, deafened) {
				commands.push(command);
			}
		}
		response
	}

	/// Discord's call control bar: one media pill and the red hang-up button.
	fn call_controls(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		channel: Id,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let Some(call) = state.voice.active.as_ref() else {
			return;
		};
		let phase = call.phase;
		let camera = call.camera;
		let can_camera = self.voice_camera_available
			&& state.can_camera(channel)
			&& matches!(phase, Phase::Connected | Phase::Waiting);
		let can_speak = state.can_speak(channel);
		let server_muted = call.server_muted;
		let deafened = self.voice_deafened;
		let muted = self.voice_muted || deafened || server_muted || !can_speak;
		let controls = self.controls_enabled(state);
		let voice_toggles = controls || state.demo;
		let focused = self.voice_focus.is_some();
		let screen_focused = matches!(
			self.voice_focus,
			Some(StageFocus::LocalScreen | StageFocus::Stream(_))
		);
		// Discord's call bar: microphone and camera with their device menus, then share and
		// more, then the red action; view actions sit at the right edge.
		let watched = match self.voice_focus {
			Some(StageFocus::Stream(user)) if call.watching == Some(user) => Some(user),
			_ => None,
		};
		let bar = ui.max_rect();
		// A narrow stage sheds secondary controls (view toggles, device chevrons, then
		// share/more) before anything overlaps; mute, camera and hang-up always stay.
		let actions = 3.0 * 48.0;
		let essential = 2.0 * 48.0 + BAR_GAP + HANG_UP;
		let side = [watched.is_some(), focused, screen_focused]
			.iter()
			.filter(|shown| **shown)
			.count() as f32
			* 44.0;
		let side_shown = bar.width() - 2.0 * STAGE_MARGIN >= essential + BAR_GAP + side;
		let side = if side_shown { side } else { 0.0 };
		let room = bar.width() - 2.0 * STAGE_MARGIN - if side > 0.0 { side + BAR_GAP } else { 0.0 };
		let chevrons = room >= 2.0 * 28.0 + actions + BAR_GAP + essential;
		let media = if chevrons {
			2.0 * (48.0 + 28.0)
		} else {
			2.0 * 48.0
		};
		let actions_shown = room >= media + BAR_GAP + actions + BAR_GAP + HANG_UP;
		let width = media
			+ BAR_GAP + if actions_shown {
			actions + BAR_GAP
		} else {
			0.0
		} + HANG_UP;
		let left = (bar.center().x - width * 0.5)
			.min(bar.right() - STAGE_MARGIN - side - BAR_GAP - width)
			.max(bar.left() + STAGE_MARGIN);
		let mut camera_clicked = false;
		let mut mute_clicked = false;
		let mut deafen_clicked = false;
		let mut leave = false;
		let mut stop_watching = false;
		let mut row = ui.new_child(
			egui::UiBuilder::new()
				.max_rect(egui::Rect::from_min_size(
					egui::pos2(left, bar.center().y - CONTROL_HEIGHT * 0.5),
					egui::vec2(width, CONTROL_HEIGHT),
				))
				.layout(egui::Layout::left_to_right(egui::Align::Center)),
		);
		row.spacing_mut().item_spacing.x = BAR_GAP;
		pill(&mut row, media, |ui| {
			let mic = control(
				ui,
				if muted {
					crate::icons::Icon::MicrophoneSlash
				} else {
					crate::icons::Icon::Microphone
				},
				48.0,
				voice_toggles && (can_speak || state.demo),
				if muted { colors.danger } else { STAGE_TEXT },
				if muted { "Unmute" } else { "Mute" },
				if !can_speak {
					"Speaking is unavailable in this channel."
				} else if server_muted && !self.voice_muted && !deafened {
					"Muted by server"
				} else if muted {
					"Turn on microphone"
				} else {
					"Turn off microphone"
				},
			);
			mute_clicked = mic.clicked();
			if chevrons {
				let (rect, settings, color) = chevron_trigger(
					ui,
					28.0,
					true,
					"Voice settings",
					"Microphone and speaker settings",
				);
				deafen_clicked |= self.voice_settings_popup(
					&settings,
					state.demo,
					true,
					VoiceMenuMode::CallCombined,
				);
				paint_settings_chevron(ui, rect, 14.0, color, settings.id, "voice-settings-open");
			}
			camera_clicked = control(
				ui,
				if camera {
					crate::icons::Icon::Video
				} else {
					crate::icons::Icon::VideoSlash
				},
				48.0,
				controls && (camera || can_camera),
				if camera { colors.positive } else { STAGE_TEXT },
				if camera {
					"Turn off camera"
				} else {
					"Turn on camera"
				},
				if camera {
					"Stop sharing your camera"
				} else if state.demo {
					"Camera is off in the offline preview"
				} else if !cfg!(any(
					target_os = "macos",
					target_os = "windows",
					target_os = "linux"
				)) {
					"Camera capture is unavailable on this platform"
				} else if !self.voice_camera_available {
					"Camera requires H264 support from the voice server"
				} else if !state.can_camera(channel) {
					"Camera is unavailable with current channel permissions"
				} else {
					"Share your selected camera with this call"
				},
			)
			.clicked();
			if chevrons {
				let (rect, camera_settings, color) =
					chevron_trigger(ui, 28.0, true, "Camera settings", "Choose a camera");
				self.camera_settings_popup(&camera_settings, state.demo);
				paint_settings_chevron(
					ui,
					rect,
					14.0,
					color,
					camera_settings.id,
					"camera-settings-open",
				);
			}
		});
		let is_stage = state.channel(channel).is_some_and(|c| c.kind == 13);
		let (own_suppressed, own_requesting) = state
			.user
			.as_ref()
			.and_then(|own| {
				state
					.voice
					.roster
					.iter()
					.find(|r| r.channel == channel && r.participant.user == own.id)
					.map(|r| (r.participant.suppressed, r.participant.requesting_to_speak))
					.or_else(|| {
						call.participants
							.iter()
							.find(|p| p.user == own.id)
							.map(|p| (p.suppressed, p.requesting_to_speak))
					})
			})
			.unwrap_or((is_stage && call.server_muted, false));
		let guild_for_channel = call
			.guild
			.or_else(|| state.channel(channel).and_then(|c| c.guild));
		let can_invite =
			guild_for_channel.is_some_and(|guild| state.can_create_server_invite(guild, channel));
		let mut stage_command: Option<Command> = None;
		let stage_pill_width = if is_stage && bar.width() >= width + 180.0 + 2.0 * STAGE_MARGIN {
			148.0
		} else {
			0.0
		};
		if stage_pill_width > 0.0 {
			let stage_rect = egui::Rect::from_min_size(
				egui::pos2(
					bar.left() + STAGE_MARGIN,
					bar.center().y - CONTROL_HEIGHT * 0.5,
				),
				egui::vec2(stage_pill_width, CONTROL_HEIGHT),
			);
			let mut stage_ui = ui.new_child(
				egui::UiBuilder::new()
					.max_rect(stage_rect)
					.layout(egui::Layout::left_to_right(egui::Align::Center)),
			);
			let (label, fill, text_color) = if !own_suppressed {
				("Move to Audience", TILE_FILL, STAGE_TEXT)
			} else if own_requesting {
				let bg = colors.badge_fill();
				("Cancel Request", bg, design::contrast_text(bg))
			} else {
				("Request to Speak", colors.accent, colors.accent_text)
			};
			if stage_ui
				.add(
					egui::Button::new(design::semibold(&stage_ui, label, 12.5).color(text_color))
						.fill(fill)
						.stroke(egui::Stroke::new(1.0, design::hairline_color(true)))
						.min_size(egui::vec2(stage_pill_width, CONTROL_HEIGHT - 4.0))
						.corner_radius(PILL_RADIUS),
				)
				.clicked()
			{
				stage_command = if !own_suppressed {
					state.stage_move_to_audience(channel)
				} else {
					state.stage_speak_request(channel, !own_requesting)
				};
			}
		}
		if actions_shown {
			pill(&mut row, actions, |ui| {
				self.screen_share_control(ui, state);
				let sb_btn = control(
					ui,
					crate::icons::Icon::Soundboard,
					48.0,
					true,
					if self.soundboard.open {
						colors.accent
					} else {
						STAGE_TEXT
					},
					"Soundboard",
					"Open soundboard",
				);
				if sb_btn.clicked() {
					self.soundboard_anchor = Some(sb_btn.rect);
					self.soundboard.toggle(ui.ctx());
				}
				let more = control(
					ui,
					crate::icons::Icon::More,
					48.0,
					true,
					STAGE_TEXT,
					"More options",
					"More call options",
				);
				egui::Popup::menu(&more)
					.style(|_: &mut egui::Style| {})
					.width(236.0)
					.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
					.frame(crate::context_menu::frame(ui.ctx()))
					.show(|ui| {
						crate::design::fade_popout(ui);
						ui.set_width(220.0);
						ui.spacing_mut().item_spacing.y = 2.0;
						if can_invite {
							if voice_menu_action_row(
								ui,
								Some(crate::icons::Icon::AddPeople),
								"Invite to Voice",
								false,
							)
							.clicked()
							{
								if let Some(guild) = guild_for_channel {
									self.server_menu.open_invite(state, guild, channel);
								}
								ui.close();
							}
							design::card_divider(ui);
						}
						let grid_view = self.voice_focus.is_none();
						if voice_menu_checkbox_row(ui, "Grid View", grid_view).clicked() {
							if grid_view {
								let entries = stage_participants(state, channel);
								let focus = self
									.stage_tiles(state, channel, &entries)
									.into_iter()
									.find(|tile| {
										matches!(tile, Tile::Stream(_) | Tile::LocalScreen)
											|| self.tile_has_video(state, channel, tile)
									})
									.map(|tile| tile.focus());
								if let Some(focus) = focus {
									self.voice_focus = Some(focus);
								}
							} else {
								self.voice_focus = None;
							}
						}
						if voice_menu_checkbox_row(
							ui,
							"Show My Own Camera",
							!self.voice_hide_own_camera,
						)
						.clicked()
						{
							if self.voice_hide_own_camera {
								self.voice_hide_own_camera = false;
							} else if self.voice_hide_own_camera_confirmed {
								self.voice_hide_own_camera = true;
							} else {
								self.voice_hide_own_camera_dont_ask = false;
								self.voice_hide_own_camera_dialog = true;
								ui.close();
							}
						}
						if voice_menu_checkbox_row(
							ui,
							"Show Non-Video Participants",
							!self.voice_hide_non_video_participants,
						)
						.clicked()
						{
							self.voice_hide_non_video_participants =
								!self.voice_hide_non_video_participants;
						}
						if voice_menu_checkbox_row(
							ui,
							"Show New Message Previews",
							self.voice_show_new_message_previews,
						)
						.clicked()
						{
							self.voice_show_new_message_previews =
								!self.voice_show_new_message_previews;
						}
						if !chevrons {
							ui.add_enabled_ui(voice_toggles, |ui| {
								if voice_menu_checkbox_row(ui, "Deafen", deafened).clicked() {
									deafen_clicked = true;
								}
							});
						}
						if is_stage && stage_pill_width == 0.0 {
							design::card_divider(ui);
							let stage_label = if !own_suppressed {
								"Move to Audience"
							} else if own_requesting {
								"Cancel Speak Request"
							} else {
								"Request to Speak"
							};
							if voice_menu_action_row(ui, None, stage_label, false).clicked() {
								stage_command = if !own_suppressed {
									state.stage_move_to_audience(channel)
								} else {
									state.stage_speak_request(channel, !own_requesting)
								};
								ui.close();
							}
						}
						design::card_divider(ui);
						if voice_menu_action_row(
							ui,
							Some(crate::icons::Icon::Gear),
							"Voice & Video Settings",
							false,
						)
						.clicked()
						{
							self.open_voice_settings();
							ui.close();
						}
					});
			});
		}
		// While a watched share is enlarged, the red action stops watching, as in Discord.
		let hang_up = {
			let (rect, response) =
				row.allocate_exact_size(egui::vec2(HANG_UP, CONTROL_HEIGHT), egui::Sense::click());
			let enabled = watched.is_some() || !state.demo;
			let hot = enabled && (response.hovered() || response.has_focus());
			let hover_t = row.ctx().animate_bool_with_time(
				response.id.with("hang-up-hot"),
				hot,
				if hot { 0.0 } else { row.style().animation_time },
			);
			let fill = if !enabled {
				colors.danger.gamma_multiply(0.45)
			} else {
				colors
					.danger
					.lerp_to_gamma(colors.danger.gamma_multiply(0.85), hover_t)
			};
			row.painter().rect_filled(rect, PILL_RADIUS, fill);
			crate::icons::paint(
				row.painter(),
				if watched.is_some() {
					crate::icons::Icon::Close
				} else {
					crate::icons::Icon::HangUp
				},
				egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
				egui::Color32::WHITE,
			);
			let label = if watched.is_some() {
				"Stop watching".to_owned()
			} else {
				crate::i18n::translate_if_key(if phase == Phase::Failed {
					"voice-call-controls-dismiss-call"
				} else {
					"voice-call-controls-disconnect"
				})
			};
			response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
			response.on_hover_text(if enabled {
				label.clone()
			} else {
				crate::i18n::translate(
					"voice-call-controls-leaving-is-unavailable-in-the-offline-preview",
				)
			})
		};
		if hang_up.clicked() {
			if watched.is_some() {
				stop_watching = true;
			} else {
				leave = !state.demo;
			}
		}
		let mut view = ui.new_child(
			egui::UiBuilder::new()
				.max_rect(egui::Rect::from_min_max(
					egui::pos2(bar.right() - STAGE_MARGIN - side, bar.top()),
					egui::pos2(bar.right() - STAGE_MARGIN, bar.bottom()),
				))
				.layout(egui::Layout::right_to_left(egui::Align::Center)),
		);
		view.spacing_mut().item_spacing.x = 4.0;
		if screen_focused && side_shown {
			let fullscreen = fullscreen_control(&mut view, STAGE_TEXT);
			if fullscreen.clicked() {
				let previous = view.input(|input| input.viewport().fullscreen.unwrap_or(false));
				self.voice_fullscreen = self
					.voice_focus
					.map(|focus| (focus, view.ctx().clone(), previous, fullscreen.id));
				self.voice_fullscreen_request = Some(true);
			}
		}
		if focused && side_shown {
			let shown = self.voice_focus_participants;
			if control(
				&mut view,
				crate::icons::Icon::People,
				40.0,
				true,
				if shown { colors.accent } else { STAGE_TEXT },
				if shown {
					"Hide participants"
				} else {
					"Show participants"
				},
				if shown {
					"Hide the participant strip under the enlarged video"
				} else {
					"Show the other participants under the enlarged video"
				},
			)
			.clicked()
			{
				self.voice_focus_participants = !shown;
			}
		}
		if watched.is_some() && side_shown {
			let volume = control(
				&mut view,
				crate::icons::Icon::Speaker,
				40.0,
				true,
				if self.voice_stream_volume() == 0 {
					colors.danger
				} else {
					STAGE_TEXT
				},
				"Stream volume",
				"Stream audio",
			);
			egui::Popup::menu(&volume)
				.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
				.show(|ui| {
					crate::design::fade_popout(ui);
					self.stream_audio_controls(ui);
				});
		}
		if let Some(cmd) = stage_command {
			commands.push(cmd);
		}
		if stop_watching {
			self.watch_request = Some(None);
			self.voice_focus = None;
		}
		if camera_clicked {
			self.toggle_call_camera(state, commands, camera);
		}
		// Each toggle reads the newest choice, so two in one frame never undo each other.
		for (clicked, deafen) in [(mute_clicked, false), (deafen_clicked, true)] {
			if clicked {
				let (muted, deafened) = self.toggle_voice(deafen);
				if let Some(command) = state.set_call_mute(muted, deafened) {
					commands.push(command);
				}
			}
		}
		if leave && let Some(command) = state.leave_call() {
			commands.push(command);
		}
	}

	fn screen_share_control(&mut self, ui: &mut egui::Ui, state: &State) {
		let enabled = self.screen.busy
			|| state.demo
			|| (self.screen.supported
				&& state.voice.active.as_ref().is_some_and(|call| {
					matches!(call.phase, Phase::Connected | Phase::Waiting)
						&& state.can_stream(call.channel)
				}));
		let label = if self.screen.busy {
			"Stream options"
		} else {
			"Share your screen"
		};
		let color = if self.screen.busy {
			egui::Color32::WHITE
		} else {
			STAGE_TEXT
		};
		// While sharing, the button sits on a filled accent plate like Discord's live state.
		let plate = ui.painter().add(egui::Shape::Noop);
		let response = control(
			ui,
			if self.screen.busy {
				crate::icons::Icon::StopScreenShare
			} else {
				crate::icons::Icon::ScreenShare
			},
			48.0,
			enabled,
			color,
			label,
			if enabled {
				self.screen
					.capture_status
					.unwrap_or(if self.screen.status.is_empty() {
						label
					} else {
						&*self.screen.status
					})
			} else {
				"Screen sharing requires a connected call and video permission on a supported desktop."
			},
		);
		if self.screen.busy {
			let accent = design::palette(ui).accent;
			let fill = if response.hovered() || response.has_focus() {
				accent.gamma_multiply(1.15)
			} else {
				accent
			};
			let (plate_rect, corners) = pill_control_plate(response.rect, ui.max_rect());
			ui.painter()
				.set(plate, egui::Shape::rect_filled(plate_rect, corners, fill));
		}
		if self.screen.busy {
			self.active_stream_popup(&response, state);
		} else if response.clicked() {
			self.screen.launch(state);
		}
	}

	fn badge_opacity(&self) -> f32 {
		1.0 - self.voice_chrome_hidden
	}

	/// The DM call this conversation shows as a stage, if any.
	pub(super) fn dm_call_stage(&self, state: &State) -> Option<Id> {
		state
			.voice
			.active
			.as_ref()
			.filter(|call| call.guild.is_none() && Some(call.channel) == state.selected)
			.map(|call| call.channel)
	}

	/// DM call stage above the conversation, plus the incoming-call banner. `header` carries
	/// the conversation header's flags when the stage draws that header itself.
	pub(super) fn call_bar(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		commands: &mut Vec<Command>,
		header: Option<(bool, bool, bool)>,
	) {
		let colors = design::palette(ui);
		let selected = state.selected;
		if let Some(channel) = state
			.voice
			.active
			.as_ref()
			.filter(|call| call.guild.is_none() && Some(call.channel) == selected)
			.map(|call| call.channel)
		{
			let stage = self.stage_shows_video(state, channel) || state.is_group_dm(channel);
			// The stage also carries the conversation header when it draws one.
			let height = if stage {
				(ui.available_height() * 0.74).clamp(320.0, 900.0)
			} else {
				(ui.available_height() * 0.36).clamp(240.0, 320.0)
					+ if header.is_some() { 48.0 } else { 0.0 }
			};
			// Dragging the bottom edge resizes the call; video and voice-only keep separate sizes.
			// The conversation and composer below always keep at least 160 points.
			let maximum = (ui.available_height() - 160.0).max(180.0);
			let id = if stage {
				"dm-call-video"
			} else {
				"dm-call-voice"
			};
			egui::Panel::top(id)
				.resizable(true)
				.default_size(height)
				.size_range(180.0..=maximum)
				.show_separator_line(false)
				.frame(egui::Frame::new().fill(STAGE_FILL))
				.show(ui, |ui| {
					let rect = ui.max_rect();
					// The children below do not grow this Ui; claim the whole panel so its
					// background follows a resize and egui keeps the dragged size.
					ui.expand_to_include_rect(rect);
					let reveal = chrome_reveal(ui, rect, "dm-call-chrome");
					let top = rect.top() + if header.is_some() { 48.0 } else { 0.0 };
					let notices = self.stage_notices(state, channel, true);
					let error = state.voice.active.as_ref().and_then(|c| c.error);
					let bar_top = rect.bottom() - CONTROL_HEIGHT - STAGE_MARGIN - TILE_GAP;
					let notice_rect = egui::Rect::from_min_max(
						egui::pos2(rect.left() + STAGE_MARGIN, top + STAGE_MARGIN),
						egui::pos2(rect.right() - STAGE_MARGIN, bar_top),
					);
					let mut notice_ui = ui.new_child(
						egui::UiBuilder::new()
							.max_rect(notice_rect)
							.layout(egui::Layout::top_down(egui::Align::Min)),
					);
					notice_ui.set_clip_rect(notice_rect.intersect(ui.clip_rect()));
					stage_notices(&mut notice_ui, &notices);
					call_failure(&mut notice_ui, error, STAGE_TEXT);
					// Without notices the avatars may use the whole height of a shrunken panel.
					let body_top = if notices.is_empty() && error.is_none() {
						top + TILE_GAP
					} else {
						notice_ui.cursor().top() + TILE_GAP
					};
					// An enlarged video fills the whole stage under the hover chrome, like
					// Discord; the grid keeps clear of the header and the call bar.
					let body = if self.voice_focus.is_some() {
						egui::Rect::from_min_max(
							rect.min,
							egui::pos2(
								rect.right(),
								if self.voice_focus_participants {
									bar_top
								} else {
									rect.bottom()
								},
							),
						)
					} else {
						egui::Rect::from_min_max(
							egui::pos2(rect.left() + STAGE_MARGIN, body_top),
							egui::pos2(rect.right() - STAGE_MARGIN, bar_top.max(body_top)),
						)
					};
					let mut body_ui = ui.new_child(
						egui::UiBuilder::new()
							.max_rect(body)
							.layout(egui::Layout::top_down(egui::Align::Min)),
					);
					body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
					self.voice_chrome_hidden = 1.0 - reveal;
					self.participant_tiles(
						&mut body_ui,
						state,
						channel,
						&stage_participants(state, channel),
						true,
					);
					self.voice_chrome_hidden = 0.0;
					if self.voice_focus.is_some() {
						chrome_shade(ui, rect, 72.0, true, reveal);
						chrome_shade(ui, rect, 96.0, false, reveal);
					}
					if let Some((selected_voice, show_members, wide_members)) = header {
						let mut header_ui = ui.new_child(
							egui::UiBuilder::new()
								.max_rect(egui::Rect::from_min_max(
									egui::pos2(rect.left() + 16.0, rect.top()),
									egui::pos2(rect.right() - 16.0, top),
								))
								.layout(egui::Layout::left_to_right(egui::Align::Center)),
						);
						// The stage stays black in every theme, so its header reads as dark.
						header_ui.visuals_mut().dark_mode = true;
						header_ui.set_opacity(reveal);
						self.channel_header_row(
							&mut header_ui,
							state,
							selected_voice,
							show_members,
							wide_members,
							commands,
						);
					}
					let bar = egui::Rect::from_min_max(
						egui::pos2(rect.left(), rect.bottom() - CONTROL_HEIGHT - STAGE_MARGIN),
						egui::pos2(rect.right(), rect.bottom() - STAGE_MARGIN),
					);
					let mut bar_ui = ui.new_child(
						egui::UiBuilder::new()
							.max_rect(bar)
							.layout(egui::Layout::left_to_right(egui::Align::Center)),
					);
					bar_ui.set_opacity(reveal);
					self.call_controls(&mut bar_ui, state, channel, commands);
				});
			self.apply_watch_request(state);
		}
		let existing = selected.filter(|channel| {
			state.voice.has_dm_call(*channel)
				&& state.can_view(*channel)
				&& state
					.voice
					.active
					.as_ref()
					.is_none_or(|call| call.channel != *channel)
		});
		if let Some(channel) = state.voice.incoming.or(existing) {
			let incoming = state.voice.incoming == Some(channel);
			let conversation = state.channel(channel).cloned();
			let name = state
				.channels
				.iter()
				.find(|c| c.id == channel)
				.map_or("Direct message", |c| c.name.as_str())
				.to_owned();
			let unavailable = self.call_unavailable(state, channel);
			let bar = egui::Panel::top("dm-incoming")
				.show_separator_line(false)
				.frame(
					egui::Frame::new()
						.fill(colors.raised)
						.inner_margin(egui::Margin::symmetric(16, 10)),
				)
				.show(ui, |ui| {
					ui.horizontal(|ui| {
						ui.spacing_mut().item_spacing.x = 12.0;
						match conversation.as_ref() {
							Some(group) if group.kind == 3 => {
								self.avatars.show_group(ui, group, 40.0, state.demo);
							}
							Some(dm) if dm.kind == 1 && !dm.recipients.is_empty() => {
								let user = &dm.recipients[0];
								self.avatars.show(ui, user, 40.0, state.demo);
							}
							_ => {
								design::avatar(ui, &name, 40.0);
							}
						}
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							ui.spacing_mut().item_spacing.x = 8.0;
							if incoming {
								let decline = round_action(
									ui,
									crate::icons::Icon::HangUp,
									colors.danger,
									!state.demo,
									"Decline",
								);
								if decline.clicked()
									&& let Some(command) = state.decline_call()
								{
									commands.push(command);
								}
							}
							let answer = if incoming {
								round_action(
									ui,
									crate::icons::Icon::Phone,
									colors.positive,
									unavailable.is_none(),
									"Answer",
								)
							} else {
								let join_fg = design::contrast_text(colors.positive);
								ui.add_enabled(
									unavailable.is_none(),
									egui::Button::new(
										design::medium(
											ui,
											crate::i18n::translate("voice-call-bar-join-call"),
											13.0,
										)
										.color(join_fg),
									)
									.fill(colors.positive)
									.min_size(egui::vec2(84.0, 36.0)),
								)
							}
							.on_disabled_hover_text(unavailable.unwrap_or(""));
							if answer.clicked() {
								self.request_call(state, channel, false, commands);
							}
							ui.with_layout(
								egui::Layout::left_to_right(egui::Align::Center),
								|ui| {
									ui.vertical(|ui| {
										ui.spacing_mut().item_spacing.y = 2.0;
										ui.add(
											egui::Label::new(
												design::semibold(ui, &name, 15.0)
													.color(colors.text_strong),
											)
											.truncate(),
										);
										let call_elapsed = (!incoming && state.gateway_connected)
											.then(|| active_channel_elapsed(state, channel))
											.flatten();
										if call_elapsed.is_some() {
											ui.ctx().request_repaint_after(
												std::time::Duration::from_secs(1),
											);
										}
										let status_text = if incoming {
											crate::i18n::translate_if_key(
												unavailable
													.unwrap_or("voice-call-bar-incoming-call"),
											)
										} else if !state.gateway_connected {
											crate::i18n::translate(
												"voice-call-bar-reconnect-to-refresh-call",
											)
										} else if let Some(elapsed) = call_elapsed {
											format!(
												"{} · {elapsed}",
												crate::i18n::translate(
													"voice-call-bar-call-in-progress"
												)
											)
										} else {
											crate::i18n::translate(
												"voice-call-bar-call-in-progress",
											)
										};
										ui.label(
											RichText::new(status_text)
												.size(13.0)
												.color(colors.muted),
										);
									});
								},
							);
						});
					});
				});
			ui.painter().hline(
				bar.response.rect.x_range(),
				bar.response.rect.bottom(),
				design::hairline(ui),
			);
		}
	}

	/// Discord's live strip above "Voice Connected" while this device's own share is
	/// capturing: source, chosen quality and a stop control. Returns whether it drew.
	pub(super) fn voice_stream_section(&mut self, ui: &mut egui::Ui, state: &State) -> bool {
		let Some(call) = state
			.voice
			.active
			.as_ref()
			.filter(|call| call.phase != Phase::Failed)
		else {
			return false;
		};
		if !self.screen.sharing
			|| !self.screen.busy
			|| self.screen.context != Some((state.generation, call.channel, call.request))
		{
			return false;
		}
		let Some(share) = self.screen.started.clone() else {
			return false;
		};
		let (channel, guild) = (call.channel, call.guild);
		let viewer_count = self.screen.viewer_count;
		let colors = design::palette(ui);
		let title = share.title.as_deref().unwrap_or("Your screen");
		let quality = format!("{}p {}FPS", share.height, share.fps);
		let mut stop = false;
		egui::Frame::new()
			.inner_margin(egui::Margin::symmetric(10, 8))
			.show(ui, |ui| {
				ui.set_width(ui.available_width());
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = 10.0;
					let (tile, _) =
						ui.allocate_exact_size(egui::Vec2::splat(40.0), egui::Sense::hover());
					ui.painter().rect(
						tile,
						10,
						colors.base,
						design::hairline(ui),
						egui::StrokeKind::Inside,
					);
					crate::icons::paint(
						ui.painter(),
						crate::icons::Icon::ScreenShare,
						tile.shrink(10.0),
						colors.text_strong,
					);
					ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
						stop = crate::icons::button(
							ui,
							crate::icons::Icon::StopScreenShare,
							32.0,
							"Stop streaming",
						)
						.clicked();
						ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
							ui.vertical(|ui| {
								ui.spacing_mut().item_spacing.y = 2.0;
								ui.add(
									egui::Label::new(
										design::semibold(ui, title, 15.0).color(colors.text_strong),
									)
									.truncate()
									.selectable(false),
								);
								ui.horizontal(|ui| {
									ui.spacing_mut().item_spacing.x = 6.0;
									ui.add(
										egui::Label::new(
											RichText::new(quality).size(12.0).color(colors.accent),
										)
										.truncate()
										.selectable(false),
									);
									let viewer_label = viewer_count.to_string();
									let tint = if viewer_count > 0 {
										colors.text_strong
									} else {
										colors.muted
									};
									let pill_font =
										egui::FontId::new(11.5, design::semibold_family(ui.ctx()));
									let pill_galley =
										ui.painter().layout_no_wrap(viewer_label, pill_font, tint);
									let pill_width = 6.0 + 12.0 + 4.0 + pill_galley.size().x + 6.0;
									let (pill_rect, pill_response) = ui.allocate_exact_size(
										egui::vec2(pill_width, 18.0),
										egui::Sense::hover(),
									);
									let fill = if viewer_count > 0 {
										colors.base
									} else {
										egui::Color32::TRANSPARENT
									};
									ui.painter().rect(
										pill_rect,
										9,
										fill,
										design::hairline(ui),
										egui::StrokeKind::Inside,
									);
									crate::icons::paint(
										ui.painter(),
										crate::icons::Icon::People,
										egui::Rect::from_center_size(
											egui::pos2(
												pill_rect.left() + 6.0 + 6.0,
												pill_rect.center().y,
											),
											egui::Vec2::splat(12.0),
										),
										tint,
									);
									ui.painter().galley(
										egui::pos2(
											pill_rect.left() + 6.0 + 12.0 + 4.0,
											pill_rect.center().y - pill_galley.size().y * 0.5,
										),
										pill_galley,
										tint,
									);
									let accessible = if viewer_count == 1 {
										"1 viewer".to_owned()
									} else {
										format!("{viewer_count} viewers")
									};
									pill_response.widget_info(|| {
										egui::WidgetInfo::labeled(
											egui::Role::Label,
											true,
											&accessible,
										)
									});
									pill_response.on_hover_ui(|ui| {
										paint_viewer_tooltip(
											ui,
											&mut self.avatars,
											state,
											channel,
											guild,
											viewer_count,
											&self.screen.viewers,
										);
									});
								});
							});
						});
					});
				});
			});
		if stop {
			self.screen.launch(state);
		}
		true
	}

	/// Call details drawn inside the account card while connected: Discord's "Voice
	/// Connected" header, then a row of quick actions above the identity row.
	pub(super) fn voice_card_section(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		let Some(call) = state.voice.active.as_ref() else {
			return;
		};
		let colors = design::palette(ui);
		let phase = call.phase;
		let channel_id = call.channel;
		let guild_id = call.guild;
		let camera = call.camera;
		let connected = matches!(phase, Phase::Connected | Phase::Waiting);
		let error = call.error;
		let reconnecting = call.reconnecting;
		let reconnecting_title =
			reconnecting.map(|_| crate::i18n::translate("voice-voice-card-section-reconnecting"));
		let channel = state
			.channel(call.channel)
			.map_or("Direct message", |c| c.name.as_str())
			.to_owned();
		let guild = call
			.guild
			.and_then(|id| state.guild(id))
			.map(|g| g.name.clone());
		let detail = match guild {
			Some(guild) => format!("{channel} / {guild}"),
			None => channel,
		};
		let title = if state.demo && phase != Phase::Failed {
			"Voice preview"
		} else if phase == Phase::Failed {
			"Call failed"
		} else if connected {
			"Voice Connected"
		} else if let Some(title) = &reconnecting_title {
			title.as_str()
		} else {
			"Connecting…"
		};
		let color = if phase == Phase::Failed {
			colors.danger
		} else if connected || state.demo {
			colors.positive
		} else {
			colors.warning
		};
		egui::Frame::new()
			.inner_margin(egui::Margin {
				left: 10,
				right: 10,
				top: 8,
				bottom: 8,
			})
			.show(ui, |ui| {
				ui.set_width(ui.available_width());
				ui.spacing_mut().item_spacing.y = 8.0;
				if self.voice_microphone_unavailable {
					ui.label(
						RichText::new(crate::i18n::translate(
							"voice-voice-card-section-microphone-unavailable-a-still-connected-choose-another-input-in-audio",
						))
						.size(12.0)
						.color(colors.warning),
					);
				}
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = 10.0;
					// Square status tile like Discord's, tinted with the connection colour.
					let sense = if connected { egui::Sense::click() } else { egui::Sense::hover() };
					let (tile, connection) = ui.allocate_exact_size(egui::Vec2::splat(40.0), sense);
					let highlighted = connected && (connection.hovered() || connection.has_focus());
					ui.painter().rect(
						tile,
						10,
						if highlighted { colors.hover } else { colors.base },
						design::hairline(ui),
						egui::StrokeKind::Inside,
					);
					crate::icons::paint(
						ui.painter(),
						crate::icons::Icon::InCall,
						tile.shrink(10.0),
						color,
					);
					if connected {
						connection.widget_info(|| egui::WidgetInfo::labeled(
							egui::Role::Button,
							true,
							crate::i18n::translate("voice-connection-title"),
						));
						self.voice_latency.popup(
							connection.on_hover_cursor(egui::CursorIcon::PointingHand),
							crate::voice_latency::ConnectionMeta {
								endpoint: self.voice_endpoint.as_deref(),
								privacy_code: self.voice_privacy_code.as_deref(),
							},
						);
					}
					ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
						ui.spacing_mut().item_spacing.x = 2.0;
						let leave = ui
							.add_enabled_ui(!state.demo, |ui| {
								crate::icons::button(
									ui,
									crate::icons::Icon::HangUp,
									32.0,
									&crate::i18n::translate_if_key(if phase == Phase::Failed {
										"voice-voice-card-section-dismiss-call"
									} else {
										"voice-voice-card-section-disconnect"
									}),
								)
							})
							.inner;
						if leave.clicked()
							&& let Some(command) = state.leave_call()
						{
							commands.push(command);
						}
						ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
							ui.vertical(|ui| {
								ui.spacing_mut().item_spacing.y = 0.0;
								ui.add(
									egui::Label::new(
										design::semibold(ui, title, 15.0).color(color),
									)
									.truncate()
									.selectable(false),
								);
								let response = ui.add(
								    egui::Label::new(
        								RichText::new(detail).size(12.0).color(colors.muted),
    								)
  									.truncate()
   									.selectable(false)
   									.sense(egui::Sense::click()),
								);

								if response.clicked() {
    								self.guild = guild_id;

    								if state.selected != Some(channel_id)
        								&& let Some(command) = state.select(channel_id)
    								{
        								commands.push(command);
    								}

    									self.navigation_channel = Some(channel_id);
								}

								response
   									.on_hover_cursor(egui::CursorIcon::PointingHand)
    								.on_hover_text("Switch to this voice channel");
							});
						});
					});
				});
				call_failure(ui, error, colors.text_strong);
				if let Some(call) = state.voice.active.as_ref()
					&& state.selected != Some(channel_id)
					&& self.pip_dismissed == Some((channel_id, call.watching))
					&& self
						.active_pip_source(state, channel_id, call.watching, camera)
						.is_some()
					&& design::button(ui, "Show preview", design::ButtonKind::Outline).clicked()
				{
					self.pip_dismissed = None;
				}
				if let Some((attempt, reason)) = reconnecting {
					ui.add(
						egui::Label::new(
							RichText::new(reconnect_detail(reason, attempt))
								.size(12.0)
								.color(colors.muted),
						)
						.wrap()
						.selectable(true),
					);
				}
				let controls = self.controls_enabled(state);
				let can_camera = self.voice_camera_available
					&& state.can_camera(channel_id)
					&& matches!(phase, Phase::Connected | Phase::Waiting);
				let can_share = self.screen.busy
					|| state.demo || (self.screen.supported
					&& matches!(phase, Phase::Connected | Phase::Waiting)
					&& state.can_stream(channel_id));
				let processing = !state.demo && self.voice_available;
				let mut camera_clicked = false;
				let mut share_response = None;
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = 6.0;
					let width = ((ui.available_width() - 4.0 * 6.0 - 24.0) / 4.0).max(24.0);
					camera_clicked = card_action(
						ui,
						width,
						if camera {
							crate::icons::Icon::Video
						} else {
							crate::icons::Icon::VideoSlash
						},
						controls && (camera || can_camera),
						camera,
						if camera {
							"Turn off camera"
						} else {
							"Turn on camera"
						},
						if camera {
							"Stop sharing your camera"
						} else if state.demo {
							"Camera is off in the offline preview"
						} else if !self.voice_camera_available {
							"Camera requires H264 support from the voice server"
						} else if !state.can_camera(channel_id) {
							"Camera is unavailable with current channel permissions"
						} else {
							"Share your selected camera with this call"
						},
					)
					.clicked();
					let (rect, camera_settings, color) = chevron_trigger(
						ui,
						24.0,
						false,
						"voice-voice-card-section-camera-settings",
						"voice-voice-card-section-camera-settings",
					);
					self.camera_settings_popup(&camera_settings, state.demo);
					paint_settings_chevron(
						ui,
						rect,
						crate::icons::button_glyph_size(24.0),
						color,
						camera_settings.id,
						"camera-settings-open",
					);
					let share_btn = card_action(
						ui,
						width,
						if self.screen.busy {
							crate::icons::Icon::StopScreenShare
						} else {
							crate::icons::Icon::ScreenShare
						},
						can_share,
						self.screen.busy,
						if self.screen.busy {
							"Stream options"
						} else {
							"Share your screen"
						},
						if can_share {
							if let Some(status) = self.screen.capture_status {
								status
							} else if self.screen.busy {
								"Stream options and quality"
							} else {
								"Share a screen or window"
							}
						} else {
							"Screen sharing requires a connected call and video permission on a supported desktop."
						},
					);
					share_response = Some(share_btn);
					let soundboard_enabled =
						matches!(phase, Phase::Connected | Phase::Waiting);
					let sb_card_btn = card_action(
						ui,
						width,
						crate::icons::Icon::Soundboard,
						soundboard_enabled,
						self.soundboard.open,
						"Soundboard",
						if soundboard_enabled {
							"Play soundboard clips in this voice channel"
						} else {
							"Connect to the voice channel to use the soundboard"
						},
					);
					if sb_card_btn.clicked() {
						self.soundboard_anchor = Some(sb_card_btn.rect);
						self.soundboard.toggle(ui.ctx());
					}
					if card_action(
						ui,
						width,
						crate::icons::Icon::Sliders,
						processing,
						self.voice_processing.effective().suppression != NoiseSuppression::Off,
						if self.voice_processing.effective().suppression != NoiseSuppression::Off {
							"Turn off noise suppression"
						} else {
							"Turn on noise suppression"
						},
						if processing {
							"Noise suppression reduces keyboard noise, breathing and fans locally."
						} else {
							"Noise suppression is unavailable in this build or preview."
						},
					)
					.clicked()
					{
						let enabled =
							self.voice_processing.effective().suppression != NoiseSuppression::Off;
						self.voice_processing.edit().suppression = if enabled {
							NoiseSuppression::Off
						} else {
							NoiseSuppression::default()
						};
					}
				});
				if camera_clicked {
					self.toggle_call_camera(state, commands, camera);
				}
				if let Some(share_btn) = share_response {
					if self.screen.busy {
						self.active_stream_popup(&share_btn, state);
					} else if share_btn.clicked() {
						self.screen.launch(state);
					}
				}
			});
		if connected && ui.is_rect_visible(ui.max_rect()) {
			ui.ctx()
				.request_repaint_after(std::time::Duration::from_secs(1));
		}
	}

	/// Mic or headphones toggle followed by Discord's small chevron opening voice settings.
	pub(super) fn mute_toggle_with_settings(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		commands: &mut Vec<Command>,
		deafen: bool,
	) {
		let settings_label = if deafen {
			"voice-mute-toggle-with-settings-output-settings"
		} else {
			"voice-mute-toggle-with-settings-input-settings"
		};
		let (rect, chevron, color) =
			chevron_trigger(ui, 20.0, false, settings_label, settings_label);
		self.voice_settings_popup(
			&chevron,
			state.demo,
			state.voice.active.is_some(),
			if deafen {
				VoiceMenuMode::DockOutput
			} else {
				VoiceMenuMode::DockInput
			},
		);
		paint_settings_chevron(
			ui,
			rect,
			crate::icons::button_glyph_size(20.0),
			color,
			chevron.id,
			"voice-settings-open",
		);
		self.mute_toggle(ui, state, commands, deafen, 32.0);
	}

	fn active_pip_source(
		&self,
		state: &State,
		channel: Id,
		watching: Option<Id>,
		camera: bool,
	) -> Option<(Option<egui::load::SizedTexture>, String, bool)> {
		if let Some(streamer) = watching {
			let name = participant_user(state, channel, streamer)
				.map_or_else(|| "Screen share".to_owned(), |user| user.name.clone());
			return Some((self.voice_stream_view, name, true));
		}
		if let Some((user_id, texture)) = self.voice_remote_video.first() {
			let name = participant_user(state, channel, *user_id)
				.map_or_else(|| "Camera".to_owned(), |user| user.name.clone());
			return Some((Some(*texture), name, false));
		}
		if camera && let Some(handle) = &self.voice_camera_preview {
			return Some((
				Some(egui::load::SizedTexture::from_handle(handle)),
				"Your Camera".to_owned(),
				false,
			));
		}
		None
	}

	pub(super) fn show_pip_overlay(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		if self.voice_fullscreen.is_some() {
			return;
		}
		let Some(call) = state.voice.active.as_ref() else {
			return;
		};
		if call.phase == Phase::Failed || state.selected == Some(call.channel) {
			return;
		}
		let (call_channel, call_watching, call_camera, call_guild) = (
			call.channel,
			call.watching,
			call.camera,
			state.channel(call.channel).and_then(|c| c.guild),
		);
		let Some((texture, label, is_stream)) =
			self.active_pip_source(state, call_channel, call_watching, call_camera)
		else {
			return;
		};
		let dismiss_key = (call_channel, call_watching);
		if self.pip_dismissed == Some(dismiss_key) {
			return;
		}
		if self.pip_dismissed.is_some() {
			self.pip_dismissed = None;
		}

		let size = egui::vec2(288.0, 162.0);
		let viewport = ctx.content_rect();
		let max_pos = (viewport.max - size - egui::vec2(12.0, 12.0))
			.max(viewport.min + egui::vec2(12.0, 12.0));
		let bounds = egui::Rect::from_min_max(viewport.min + egui::vec2(12.0, 12.0), max_pos);
		let default_pos = egui::pos2(bounds.right(), (bounds.bottom() - 64.0).max(bounds.top()));
		let mut pos = self.pip_pos.unwrap_or(default_pos);
		pos.x = pos.x.clamp(bounds.left(), bounds.right());
		pos.y = pos.y.clamp(bounds.top(), bounds.bottom());

		let mut jump_to_call = false;
		let colors = design::palette_for(ctx);
		egui::Area::new(egui::Id::unique("voice-pip-overlay"))
			.order(egui::Order::Foreground)
			.fixed_pos(pos)
			.show(ctx, |ui| {
				let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
				let painter = ui.painter_at(rect);
				painter.rect(
					rect,
					12,
					TILE_FILL,
					egui::Stroke::NONE,
					egui::StrokeKind::Inside,
				);
				if let Some(tex) = texture {
					let content = fit_rect(rect.shrink(1.0), tex.size);
					ui.put(
						content,
						egui::Image::from_texture((tex.id, content.size())).corner_radius(11),
					);
				} else {
					let status = if self.voice_stream_status.is_empty() {
						"Connecting…"
					} else {
						self.voice_stream_status
					};
					painter.text(
						rect.center(),
						egui::Align2::CENTER_CENTER,
						status,
						egui::FontId::proportional(12.0),
						STAGE_MUTED,
					);
				}
				painter.rect_stroke(
					rect,
					12,
					egui::Stroke::new(1.0, egui::Color32::from_white_alpha(32)),
					egui::StrokeKind::Inside,
				);

				let drag_resp = ui
					.interact(
						rect,
						egui::Id::unique("voice-pip-surface"),
						egui::Sense::click_and_drag(),
					)
					.on_hover_cursor(egui::CursorIcon::Grab);
				if drag_resp.dragged() {
					pos += drag_resp.drag_delta();
					pos.x = pos.x.clamp(bounds.left(), bounds.right());
					pos.y = pos.y.clamp(bounds.top(), bounds.bottom());
					self.pip_pos = Some(pos);
				}
				if drag_resp.drag_stopped() {
					let center = pos + size * 0.5;
					let snap_x = if center.x < viewport.center().x {
						bounds.left()
					} else {
						bounds.right()
					};
					let top_snap = (bounds.top() + 36.0).min(bounds.bottom());
					let bottom_snap = (bounds.bottom() - 64.0).max(bounds.top());
					let snap_y = if center.y < viewport.center().y {
						top_snap
					} else {
						bottom_snap
					};
					self.pip_pos = Some(egui::pos2(snap_x, snap_y));
				}
				if drag_resp.double_clicked() {
					jump_to_call = true;
				}

				let pill_rect = egui::Rect::from_min_max(
					rect.left_top() + egui::vec2(8.0, 8.0),
					rect.right_top() + egui::vec2(-8.0, 32.0),
				);
				let mut top_ui = ui.new_child(
					egui::UiBuilder::new()
						.max_rect(pill_rect)
						.layout(egui::Layout::left_to_right(egui::Align::Center)),
				);
				egui::Frame::NONE
					.fill(egui::Color32::from_black_alpha(175))
					.corner_radius(10)
					.inner_margin(egui::Margin::symmetric(8, 3))
					.show(&mut top_ui, |ui| {
						ui.spacing_mut().item_spacing.x = 6.0;
						if is_stream {
							ui.label(design::semibold(ui, "LIVE", 10.0).color(colors.danger));
						}
						ui.add(
							egui::Label::new(design::medium(ui, &label, 11.5).color(STAGE_TEXT))
								.truncate()
								.selectable(false),
						);
					});

				let hovered = ui.rect_contains_pointer(rect) || drag_resp.dragged();
				let hover_t = ui.ctx().animate_bool_with_time(
					egui::Id::unique("voice-pip-hover"),
					hovered,
					crate::design::anim_time(ui.ctx(), 0.12),
				);
				if hover_t > 0.05 {
					let bar_rect = egui::Rect::from_min_max(
						egui::pos2(rect.left() + 8.0, rect.bottom() - 40.0),
						egui::pos2(rect.right() - 8.0, rect.bottom() - 8.0),
					);
					let mut bar_ui =
						ui.new_child(egui::UiBuilder::new().max_rect(bar_rect).layout(
							egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
						));
					bar_ui.multiply_opacity(hover_t);
					egui::Frame::NONE
						.fill(egui::Color32::from_black_alpha(190))
						.stroke(egui::Stroke::new(1.0, egui::Color32::from_white_alpha(28)))
						.corner_radius(10)
						.inner_margin(egui::Margin::symmetric(8, 3))
						.show(&mut bar_ui, |ui| {
							ui.horizontal_centered(|ui| {
								ui.spacing_mut().item_spacing.x = 4.0;
								if crate::icons::button(
									ui,
									crate::icons::Icon::InCall,
									24.0,
									"Return to call",
								)
								.clicked()
								{
									jump_to_call = true;
								}
								if is_stream {
									let muted = self.voice_stream_muted;
									let mute_btn = crate::icons::button(
										ui,
										crate::icons::Icon::Speaker,
										24.0,
										if muted {
											"Unmute stream"
										} else {
											"Mute stream"
										},
									);
									if muted {
										let r = mute_btn.rect.shrink(5.0);
										ui.painter().line_segment(
											[r.left_bottom(), r.right_top()],
											egui::Stroke::new(1.8, colors.danger),
										);
									}
									if mute_btn.clicked() {
										self.voice_stream_muted = !muted;
									}
									let fs = crate::icons::button(
										ui,
										crate::icons::Icon::Fullscreen,
										24.0,
										"Fullscreen",
									);
									if fs.clicked() {
										let target = call_watching.map(StageFocus::Stream);
										self.voice_focus = target;
										let previous =
											ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
										self.voice_fullscreen = target.map(|focus| {
											(focus, ui.ctx().clone(), previous, fs.id)
										});
										self.voice_fullscreen_request = Some(true);
									}
									if crate::icons::button(
										ui,
										crate::icons::Icon::StopScreenShare,
										24.0,
										"Stop watching",
									)
									.clicked()
									{
										self.watch_request = Some(None);
										self.voice_focus = None;
									}
								}
								if crate::icons::button(
									ui,
									crate::icons::Icon::Close,
									24.0,
									"Hide PiP preview",
								)
								.clicked()
								{
									self.pip_dismissed = Some(dismiss_key);
								}
							});
						});
				}
			});

		if jump_to_call {
			self.guild = call_guild;
			if state.selected != Some(call_channel)
				&& let Some(command) = state.select(call_channel)
			{
				commands.push(command);
			}
			self.navigation_channel = Some(call_channel);
		}
	}
}

/// Quick action in the in-call account card: filled cell, accent glyph while the feature is on.
fn card_action(
	ui: &mut egui::Ui,
	width: f32,
	icon: crate::icons::Icon,
	enabled: bool,
	active: bool,
	label: &str,
	hint: &str,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let hint = crate::i18n::translate_if_key(hint);
	let colors = design::palette(ui);
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2(width, 40.0),
		if enabled {
			egui::Sense::click()
		} else {
			egui::Sense::hover()
		},
	);
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("voice-card-hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	let fill = colors.hover.lerp_to_gamma(colors.selected, hover_t);
	ui.painter().rect(
		rect,
		10,
		fill,
		design::hairline(ui),
		egui::StrokeKind::Inside,
	);
	let color = if !enabled {
		colors.muted.gamma_multiply(0.5)
	} else if active {
		colors.accent
	} else {
		colors.text_strong
	};
	crate::icons::paint(
		ui.painter(),
		icon,
		egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
		color,
	);
	response
		.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, &label));
	response.on_hover_text(hint)
}

/// Discord's call stage is black in every appearance; pills and tiles sit on it in fixed greys.
const STAGE_FILL: egui::Color32 = egui::Color32::from_rgb(0x0d, 0x0e, 0x12);
const TILE_FILL: egui::Color32 = egui::Color32::from_rgb(0x1d, 0x1f, 0x25);
const PILL_FILL: egui::Color32 = egui::Color32::from_rgb(0x18, 0x1a, 0x20);
const STAGE_TEXT: egui::Color32 = egui::Color32::from_rgb(0xdb, 0xde, 0xe1);
const STAGE_MUTED: egui::Color32 = egui::Color32::from_rgb(0x9a, 0x9b, 0xa1);
const STAGE_MARGIN: f32 = 16.0;
const TILE_GAP: f32 = 8.0;
/// Frameless DM tile height and the horizontal room beside each avatar for its name.
const FRAMELESS_HEIGHT: f32 = 132.0;
const FRAMELESS_MARGIN: f32 = 20.0;
/// Below these, the enlarged view hides its participant strip instead of overlapping it.
const MIN_STRIP: f32 = 64.0;
const MIN_FOCUS: f32 = 80.0;
/// Height shared by every control, pill and the hang-up button in the call bar.
const CONTROL_HEIGHT: f32 = 48.0;
const PILL_RADIUS: u8 = 16;
const PILL_INSET: f32 = 4.0;
const PILL_INNER_GAP: f32 = 2.0;
const HANG_UP: f32 = 64.0;
const BAR_GAP: f32 = 12.0;

/// Green ring like Discord's speaking indicator; the accessible label still names the state.
/// Which stage tile is enlarged; cleared automatically when it stops showing video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageFocus {
	LocalScreen,
	Stream(Id),
	Participant(Id),
}

enum Tile<'a> {
	LocalScreen,
	Stream(Id),
	Participant(&'a RosterEntry),
}
impl Tile<'_> {
	fn focus(&self) -> StageFocus {
		match self {
			Self::LocalScreen => StageFocus::LocalScreen,
			Self::Stream(streamer) => StageFocus::Stream(*streamer),
			Self::Participant(entry) => StageFocus::Participant(entry.participant.user),
		}
	}
	/// Stable interaction identity, so a tile keeps its hover while the layout changes.
	fn key(&self) -> (u8, u64) {
		match self.focus() {
			StageFocus::LocalScreen => (0, 0),
			StageFocus::Stream(user) => (1, user.0),
			StageFocus::Participant(user) => (2, user.0),
		}
	}
}

/// Avatar diameter for a stage tile, never larger than the tile itself.
fn tile_avatar(size: egui::Vec2, frameless: bool) -> f32 {
	let avatar = if size.y < 132.0 {
		(size.y * 0.5).clamp(28.0, 48.0)
	} else if frameless {
		(size.y * 0.58).clamp(56.0, 112.0)
	} else {
		(size.y * 0.42).clamp(48.0, 128.0)
	};
	avatar.min(size.x - 8.0).min(size.y - 8.0).max(12.0)
}

/// Frameless DM avatars: Discord-tight columns (avatar plus a small name margin), wrapping
/// and shrinking so every row stays inside `area`.
fn frameless_fit(count: usize, area: egui::Vec2) -> (usize, egui::Vec2) {
	let count = count.max(1);
	let mut height = area.y.min(FRAMELESS_HEIGHT);
	loop {
		let width = tile_avatar(egui::vec2(f32::INFINITY, height), true) + FRAMELESS_MARGIN;
		let columns = (((area.x + TILE_GAP) / (width + TILE_GAP)).floor() as usize).clamp(1, count);
		let rows = count.div_ceil(columns);
		let needed = height * rows as f32 + TILE_GAP * (rows as f32 - 1.0);
		if needed <= area.y || height <= 24.0 {
			let fitted = ((area.y - TILE_GAP * (rows as f32 - 1.0)) / rows as f32).min(height);
			return (columns, egui::vec2(width.min(area.x), fitted));
		}
		height = (height - 8.0).max(24.0);
	}
}

/// Column count and tile size that make the tiles largest inside `area`, at 16:9.
fn best_fit(count: usize, area: egui::Vec2, cap: f32) -> (usize, egui::Vec2) {
	let mut best = (1, egui::Vec2::ZERO);
	for columns in 1..=count.max(1) {
		let rows = count.div_ceil(columns);
		let width = (area.x - TILE_GAP * (columns - 1) as f32) / columns as f32;
		let height = (area.y - TILE_GAP * (rows - 1) as f32) / rows as f32;
		if width <= 0.0 || height <= 0.0 {
			continue;
		}
		let width = width.min(height * 16.0 / 9.0).min(cap);
		// Prefer side-by-side tiles when the size cap makes multiple layouts tie.
		if width >= best.1.x {
			best = (columns, egui::vec2(width, width * 9.0 / 16.0));
		}
	}
	if best.1.x <= 0.0 {
		best = (count.max(1), egui::Vec2::ZERO);
	}
	best
}

/// The largest centred rectangle of the image's aspect ratio inside `rect`.
fn fit_rect(rect: egui::Rect, image: egui::Vec2) -> egui::Rect {
	if image.x <= 0.0 || image.y <= 0.0 {
		return rect;
	}
	let size = image * (rect.width() / image.x).min(rect.height() / image.y);
	egui::Rect::from_center_size(rect.center(), size)
}

/// Fill the tile edge to edge, cropping the overflow (Discord's camera framing).
fn cover_image(
	ui: &mut egui::Ui,
	rect: egui::Rect,
	id: egui::TextureId,
	image: egui::Vec2,
	mirror: bool,
) {
	if image.x <= 0.0 || image.y <= 0.0 {
		return;
	}
	let scale = (rect.width() / image.x).max(rect.height() / image.y);
	let shown = egui::vec2(
		(rect.width() / (image.x * scale)).min(1.0),
		(rect.height() / (image.y * scale)).min(1.0),
	);
	let mut uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), shown);
	if mirror {
		std::mem::swap(&mut uv.min.x, &mut uv.max.x);
	}
	ui.put(
		rect,
		egui::Image::from_texture((id, rect.size()))
			.uv(uv)
			.corner_radius(12),
	);
}

/// Bottom-left translucent name plate, optionally with status glyphs.
fn name_badge(
	ui: &mut egui::Ui,
	rect: egui::Rect,
	name: &str,
	icons: &[(crate::icons::Icon, egui::Color32)],
	opacity: f32,
) -> Option<egui::Rect> {
	if opacity <= 0.0 {
		return None;
	}
	let mut painter = ui.painter().clone();
	painter.multiply_opacity(opacity);
	let font = egui::FontId::new(13.0, design::medium_family(ui.ctx()));
	let icon_width = if icons.is_empty() {
		0.0
	} else {
		icons.len() as f32 * 18.0 + 2.0
	};
	// One line, truncated with an ellipsis; the tile hover text carries the full name.
	let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font, STAGE_TEXT);
	job.wrap.max_width = (rect.width() * 0.6 - icon_width).max(20.0);
	job.wrap.max_rows = 1;
	job.wrap.break_anywhere = true;
	let galley = ui.painter().layout_job(job);
	let badge = egui::Rect::from_min_size(
		rect.left_bottom() + egui::vec2(8.0, -8.0 - 24.0),
		egui::vec2(galley.size().x + 16.0 + icon_width, 24.0),
	);
	painter.rect(
		badge,
		8,
		egui::Color32::from_black_alpha(178),
		egui::Stroke::new(1.0, egui::Color32::from_white_alpha(20)),
		egui::StrokeKind::Inside,
	);
	painter.galley(
		egui::pos2(badge.left() + 8.0, badge.center().y - galley.size().y * 0.5),
		galley,
		STAGE_TEXT,
	);
	if !icons.is_empty() {
		let start_x = badge.right() - 8.0 - (icons.len() as f32 * 18.0 - 4.0);
		let top = badge.center().y - 7.0;
		for (index, &(icon, color)) in icons.iter().enumerate() {
			crate::icons::paint(
				&painter,
				icon,
				egui::Rect::from_min_size(
					egui::pos2(start_x + index as f32 * 18.0, top),
					egui::Vec2::splat(14.0),
				),
				color,
			);
		}
	}
	Some(badge)
}

/// Call chrome fades in while the pointer is over the stage or one of its menus is open.
fn chrome_reveal(ui: &egui::Ui, stage: egui::Rect, id: &str) -> f32 {
	let shown = ui.rect_contains_pointer(stage) || egui::Popup::is_any_open(ui.ctx());
	ui.ctx().animate_bool_with_time(
		egui::Id::unique(id),
		shown,
		crate::design::anim_time(ui.ctx(), 0.15),
	)
}

/// A dark gradient behind the header (`top`) or the call bar over an enlarged video.
fn chrome_shade(ui: &egui::Ui, stage: egui::Rect, height: f32, top: bool, reveal: f32) {
	if reveal <= 0.0 {
		return;
	}
	let dark = egui::Color32::from_black_alpha((170.0 * reveal) as u8);
	let rect = if top {
		egui::Rect::from_min_size(stage.min, egui::vec2(stage.width(), height))
	} else {
		egui::Rect::from_min_max(egui::pos2(stage.left(), stage.bottom() - height), stage.max)
	};
	let (start, end) = if top {
		(dark, egui::Color32::TRANSPARENT)
	} else {
		(egui::Color32::TRANSPARENT, dark)
	};
	let mut mesh = egui::Mesh::default();
	mesh.colored_vertex(rect.left_top(), start);
	mesh.colored_vertex(rect.right_top(), start);
	mesh.colored_vertex(rect.left_bottom(), end);
	mesh.colored_vertex(rect.right_bottom(), end);
	mesh.add_triangle(0, 1, 2);
	mesh.add_triangle(1, 2, 3);
	ui.painter().add(mesh);
}

/// Discord's ringing seat: a grey ring breathing outward from the avatar.
fn ringing_pulse(ui: &egui::Ui, avatar: egui::Rect) {
	if crate::design::reduced_motion(ui.ctx()) {
		ui.painter().circle_stroke(
			avatar.center(),
			avatar.width() * 0.5 + 6.0,
			egui::Stroke::new(2.5, STAGE_MUTED.gamma_multiply(0.75)),
		);
		return;
	}
	const PERIOD: f64 = 1.6;
	let phase = (ui.input(|input| input.time) % PERIOD / PERIOD) as f32;
	ui.painter().circle_stroke(
		avatar.center(),
		avatar.width() * 0.5 + 4.0 + phase * 14.0,
		egui::Stroke::new(3.0, STAGE_MUTED.gamma_multiply(0.9 * (1.0 - phase))),
	);
	// The pulse only needs a smooth 30 fps while someone is being rung.
	ui.ctx()
		.request_repaint_after(std::time::Duration::from_millis(33));
}

fn speaking_level(ctx: &egui::Context, id: egui::Id, speaking: bool) -> f32 {
	if crate::design::reduced_motion(ctx) || ctx.input(|i| i.time) <= 0.0 {
		return f32::from(speaking);
	}
	let anim_time = if speaking { 0.075 } else { 0.140 };
	ctx.animate_bool_with_time_and_easing(id, speaking, anim_time, egui::emath::easing::cubic_out)
}

fn speaking_avatar(
	ui: &egui::Ui,
	id: egui::Id,
	avatar: &egui::Response,
	name: &str,
	speaking: bool,
) {
	let level = speaking_level(ui.ctx(), id, speaking);
	if level <= 0.005 {
		return;
	}
	let colors = design::palette(ui);
	// Inset the centered stroke so the ring stays inside the avatar.
	ui.painter().circle_stroke(
		avatar.rect.center(),
		avatar.rect.width() * 0.5 - 1.5,
		egui::Stroke::new(3.0, colors.positive.gamma_multiply(level)),
	);
	let now = ui.input(|i| i.time);
	if !crate::design::reduced_motion(ui.ctx()) && now > 0.0 {
		if speaking {
			let breath = 0.5 + 0.5 * (now * 3.8).sin() as f32;
			ui.painter().circle_stroke(
				avatar.rect.center(),
				avatar.rect.width() * 0.5 + 1.5 * breath,
				egui::Stroke::new(2.0, colors.positive.gamma_multiply(0.24 * level)),
			);
		}
		ui.ctx()
			.request_repaint_after(std::time::Duration::from_millis(33));
	}
	if speaking {
		let label = format!("{name} · Speaking");
		// Callers own the avatar's tooltip; a second one here would stack under it.
		avatar.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
	}
}

/// Why media dropped and how far the automatic rejoin is; transport advice to rejoin by
/// hand does not apply while the client is already doing it.
fn reconnect_detail(reason: &str, attempt: u8) -> String {
	crate::i18n::translate_args(
		"voice-voice-card-section-reconnect-attempt",
		&[
			("reason", reason.trim_end_matches("; rejoin the call")),
			("attempt", &attempt.to_string()),
			(
				"total",
				&client_core::voice::MAX_REJOIN_ATTEMPTS.to_string(),
			),
		],
	)
}

fn call_failure(ui: &mut egui::Ui, error: Option<&str>, color: egui::Color32) {
	let Some(error) = error else { return };
	ui.horizontal_top(|ui| {
		ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
			if crate::icons::button(
				ui,
				crate::icons::Icon::Copy,
				28.0,
				&crate::i18n::translate("voice-call-failure-copy-failure-reason"),
			)
			.clicked()
			{
				ui.ctx()
					.copy_text(format!("Rustcord call failed\nReason: {error}"));
			}
			ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
				ui.add(
					egui::Label::new(RichText::new(error).size(12.0).color(color))
						.wrap()
						.selectable(true),
				);
			});
		});
	});
}

fn stage_notices(ui: &mut egui::Ui, notices: &[(String, bool)]) {
	ui.spacing_mut().item_spacing.y = 2.0;
	for (text, strong) in notices {
		ui.add(
			egui::Label::new(
				RichText::new(text)
					.size(if *strong { 13.0 } else { 12.0 })
					.color(if *strong { STAGE_TEXT } else { STAGE_MUTED }),
			)
			.truncate()
			.selectable(false),
		);
	}
	if !notices.is_empty() {
		ui.add_space(6.0);
	}
	ui.spacing_mut().item_spacing.y = 8.0;
}

/// `ptm_held` is push-to-mute on a live mic (neutral slash), whereas a latched mute stays red.
fn mute_toggle_icon(deafen: bool, muted: bool, ptm_held: bool) -> crate::icons::Icon {
	match (deafen, muted) {
		(true, true) => crate::icons::Icon::HeadphonesSlash,
		(true, false) => crate::icons::Icon::Headphones,
		(false, _) if muted || ptm_held => crate::icons::Icon::MicrophoneSlash,
		(false, _) => crate::icons::Icon::Microphone,
	}
}

#[allow(clippy::too_many_arguments)]
fn paint_mute_toggle(
	ui: &mut egui::Ui,
	size: f32,
	enabled: bool,
	active: bool,
	ptm: bool,
	deafen: bool,
	label: &str,
	colors: &design::Palette,
) -> egui::Response {
	let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("mute-toggle-hot"),
		hot,
		design::motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let active_t = ui.ctx().animate_bool_with_time(
		response.id.with("mute-toggle-on"),
		active,
		design::motion_time(ui, 0.12),
	);
	if enabled && response.is_pointer_button_down_on() {
		ui.painter().rect_filled(rect, 7, colors.selected);
	} else if active_t > 0.01 || hover_t > 0.01 {
		let base = design::row_highlight(ui, colors.hover, hover_t);
		let danger = colors
			.danger
			.gamma_multiply((0.15 + 0.09 * hover_t) * active_t);
		ui.painter()
			.rect_filled(rect, 7, base.lerp_to_gamma(danger, active_t));
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 9);
	}
	let icon = mute_toggle_icon(deafen, active, ptm);
	let color = if !enabled {
		colors.muted.gamma_multiply(0.5)
	} else if active {
		colors.danger
	} else if ptm {
		colors.muted
	} else {
		colors.muted.lerp_to_gamma(colors.text_strong, hover_t)
	};
	crate::icons::paint(ui.painter(), icon, rect.shrink(size * 0.2), color);
	response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, label));
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

fn pill_control_plate(rect: egui::Rect, container: egui::Rect) -> (egui::Rect, egui::CornerRadius) {
	if (container.height() - CONTROL_HEIGHT).abs() < 1.0 {
		let at_left = (rect.left() - container.left()).abs() < 1.5;
		let at_right = (rect.right() - container.right()).abs() < 1.5;
		let left_inset = if at_left { PILL_INSET } else { PILL_INNER_GAP };
		let right_inset = if at_right { PILL_INSET } else { PILL_INNER_GAP };
		let plate = egui::Rect::from_min_max(
			egui::pos2(rect.left() + left_inset, rect.top() + PILL_INSET),
			egui::pos2(rect.right() - right_inset, rect.bottom() - PILL_INSET),
		);
		// Keep inner radius smaller on 28px chevrons so outer corners don't clamp.
		let inner_r = if plate.width() < 26.0 { 6 } else { 8 };
		let corners =
			design::pill_item_corners(PILL_RADIUS, PILL_INSET as u8, inner_r, at_left, at_right);
		(plate, corners)
	} else {
		(
			rect.shrink(PILL_INSET),
			egui::CornerRadius::same(design::concentric_radius(PILL_RADIUS, PILL_INSET as u8)),
		)
	}
}

/// Rounded dark group holding several call controls. Every pill is exactly `CONTROL_HEIGHT`
/// tall and `width` wide so the groups and the hang-up button share one baseline.
fn pill<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
	let (rect, _) = ui.allocate_exact_size(egui::vec2(width, CONTROL_HEIGHT), egui::Sense::hover());
	ui.painter().add(
		egui::epaint::Shadow {
			offset: [0, 6],
			blur: 18,
			spread: 0,
			color: egui::Color32::from_black_alpha(96),
		}
		.as_shape(rect, PILL_RADIUS),
	);
	ui.painter().rect_filled(rect, PILL_RADIUS, PILL_FILL);
	ui.painter().rect_stroke(
		rect,
		PILL_RADIUS,
		egui::Stroke::new(1.0, egui::Color32::from_white_alpha(24)),
		egui::StrokeKind::Inside,
	);
	let mut inner = ui.new_child(
		egui::UiBuilder::new()
			.max_rect(rect)
			.layout(egui::Layout::left_to_right(egui::Align::Center)),
	);
	inner.spacing_mut().item_spacing.x = 0.0;
	add(&mut inner)
}

/// One control inside a pill; disabled controls stay visible but inert, like Discord's.
fn chevron_trigger(
	ui: &mut egui::Ui,
	size: f32,
	pill: bool,
	label: &str,
	hint: &str,
) -> (egui::Rect, egui::Response, egui::Color32) {
	let label = crate::i18n::translate_if_key(label);
	let (paint_rect, corners, response, hover_fill, color) = if pill {
		let (rect, response) =
			ui.allocate_exact_size(egui::vec2(size, CONTROL_HEIGHT), egui::Sense::click());
		let (plate, corners) = pill_control_plate(rect, ui.max_rect());
		let hot = response.hovered() || response.has_focus();
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("voice-ctl-hot"),
			hot,
			if hot { 0.0 } else { ui.style().animation_time },
		);
		(
			plate,
			corners,
			response,
			(hover_t > 0.01).then_some(egui::Color32::from_white_alpha((32.0 * hover_t) as u8)),
			STAGE_TEXT,
		)
	} else {
		let colors = design::palette(ui);
		let (rect, response) =
			ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
		let hot = ui.is_enabled() && (response.hovered() || response.has_focus());
		let t = ui.ctx().animate_bool_with_time(
			response.id.with("icon-hot"),
			hot,
			if hot { 0.0 } else { ui.style().animation_time },
		);
		let color = if !ui.is_enabled() {
			colors.muted.gamma_multiply(0.5)
		} else {
			colors.muted.lerp_to_gamma(colors.text_strong, t)
		};
		(
			rect,
			egui::CornerRadius::same(7),
			response,
			(t > 0.01).then_some(colors.hover.gamma_multiply(t)),
			color,
		)
	};
	if let Some(fill) = hover_fill {
		ui.painter().rect_filled(paint_rect, corners, fill);
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, paint_rect, 9);
	}
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let response = if hint.is_empty() {
		response
	} else {
		response.on_hover_text(crate::i18n::translate_if_key(hint))
	};
	let response = if ui.is_enabled() {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	};
	(paint_rect, response, color)
}

fn paint_settings_chevron(
	ui: &egui::Ui,
	paint_rect: egui::Rect,
	glyph_size: f32,
	color: egui::Color32,
	trigger_id: egui::Id,
	open_key: &str,
) {
	let open = ui.ctx().data(|data| {
		data.get_temp::<bool>(trigger_id.with(open_key))
			.unwrap_or(false)
	});
	let open_t = ui.ctx().animate_bool_with_time_and_easing(
		trigger_id.with("chevron-rot"),
		open,
		design::motion_time(ui, if open { 0.16 } else { 0.12 }),
		egui::emath::easing::cubic_out,
	);
	crate::icons::paint_rotated(
		ui.painter(),
		crate::icons::Icon::ChevronDown,
		egui::Rect::from_center_size(paint_rect.center(), egui::Vec2::splat(glyph_size)),
		color,
		std::f32::consts::PI * open_t,
	);
}

fn control(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	width: f32,
	enabled: bool,
	color: egui::Color32,
	label: &str,
	hint: &str,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let hint = crate::i18n::translate_if_key(hint);
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2(width, CONTROL_HEIGHT),
		if enabled {
			egui::Sense::click()
		} else {
			egui::Sense::hover()
		},
	);
	let (plate, corners) = pill_control_plate(rect, ui.max_rect());
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("voice-ctl-hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if hover_t > 0.01 {
		ui.painter().rect_filled(
			plate,
			corners,
			egui::Color32::from_white_alpha((32.0 * hover_t) as u8),
		);
	}
	let size = if width < 40.0 { 14.0 } else { 22.0 };
	crate::icons::paint(
		ui.painter(),
		icon,
		egui::Rect::from_center_size(plate.center(), egui::Vec2::splat(size)),
		if enabled {
			color
		} else {
			STAGE_MUTED.gamma_multiply(0.45)
		},
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
	response.on_hover_text(hint)
}

fn fullscreen_control(ui: &mut egui::Ui, color: egui::Color32) -> egui::Response {
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(48.0, CONTROL_HEIGHT), egui::Sense::click());
	let hot = response.hovered() || response.has_focus();
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("voice-fullscreen-hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if hover_t > 0.01 {
		ui.painter().rect_filled(
			rect.shrink(PILL_INSET),
			design::concentric_radius(PILL_RADIUS, PILL_INSET as u8),
			egui::Color32::from_white_alpha((32.0 * hover_t) as u8),
		);
	}
	crate::icons::paint(
		ui.painter(),
		crate::icons::Icon::Fullscreen,
		egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
		color,
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Fullscreen"));
	response.on_hover_text("View this screen share in fullscreen")
}

/// Circular filled action (answer/decline) used by the incoming-call banner.
fn round_action(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	fill: egui::Color32,
	enabled: bool,
	label: &str,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let (rect, response) = ui.allocate_exact_size(
		egui::Vec2::splat(40.0),
		if enabled {
			egui::Sense::click()
		} else {
			egui::Sense::hover()
		},
	);
	let fill = if !enabled {
		fill.gamma_multiply(0.45)
	} else if response.hovered() || response.has_focus() {
		fill.gamma_multiply(0.85)
	} else {
		fill
	};
	ui.painter().circle_filled(rect.center(), 20.0, fill);
	crate::icons::paint(
		ui.painter(),
		icon,
		egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
		egui::Color32::WHITE,
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
	response.on_hover_text(label)
}

/// Resolve the display name and user for a roster entry from the entry, member list or self.
/// Include the local call participant before its gateway roster update arrives.
fn stage_participants(state: &State, channel: Id) -> Vec<RosterEntry> {
	let call = state
		.voice
		.active
		.as_ref()
		.filter(|call| call.channel == channel);
	let mut entries: Vec<_> = if let Some(call) = call.filter(|call| call.guild.is_none()) {
		call.participants
			.iter()
			.map(|participant| RosterEntry {
				guild: Id(0),
				channel,
				participant: *participant,
				member: None,
			})
			.collect()
	} else {
		state
			.voice
			.roster
			.iter()
			.filter(|entry| entry.channel == channel)
			.cloned()
			.collect()
	};
	if call.is_some_and(|call| call.guild.is_none() && call.phase != Phase::Failed)
		&& let Some(conversation) = state.channel(channel)
	{
		for user in conversation
			.recipients
			.iter()
			.take(client_core::voice::MAX_PARTICIPANTS - 1)
		{
			if state.voice.ringing(channel).contains(&user.id)
				&& entries.len() < client_core::voice::MAX_PARTICIPANTS
				&& !entries
					.iter()
					.any(|entry| entry.participant.user == user.id)
			{
				entries.push(RosterEntry {
					guild: Id(0),
					channel,
					member: None,
					participant: Participant {
						user: user.id,
						muted: false,
						deafened: false,
						server_muted: false,
						server_deafened: false,
						video: false,
						streaming: false,
						suppressed: false,
						requesting_to_speak: false,
					},
				});
			}
		}
	}
	if let Some(call) = call.filter(|call| call.phase != Phase::Failed)
		&& let Some(user) = &state.user
	{
		if let Some(index) = entries
			.iter()
			.position(|entry| entry.participant.user == user.id)
		{
			entries.swap(0, index);
		} else {
			entries.insert(
				0,
				RosterEntry {
					guild: call.guild.unwrap_or(Id(0)),
					channel,
					participant: Participant {
						user: user.id,
						muted: call.muted,
						deafened: call.deafened,
						server_muted: call.server_muted,
						server_deafened: call.server_deafened,
						video: call.camera,
						streaming: false,
						suppressed: false,
						requesting_to_speak: false,
					},
					member: None,
				},
			);
		}
	}
	entries
}

/// The local participant follows this device's toggles at once instead of waiting for the
/// gateway echo, so a deafen shows the deafened glyph immediately (and in the offline preview).
pub(super) fn shown_participant(state: &State, entry: &RosterEntry) -> Participant {
	let mut participant = entry.participant;
	if let Some(call) = state
		.voice
		.active
		.as_ref()
		.filter(|call| call.channel == entry.channel && call.phase != Phase::Failed)
		&& state
			.user
			.as_ref()
			.is_some_and(|own| own.id == participant.user)
	{
		participant.server_muted |= call.server_muted;
		participant.server_deafened |= call.server_deafened;
		participant.deafened = call.deafened || participant.server_deafened;
		participant.muted = call.self_muted() || participant.server_muted;
		participant.video = call.camera;
	}
	participant
}

fn inactive_recipient(state: &State, channel: Id, user: Id) -> bool {
	state.voice.active.as_ref().is_some_and(|call| {
		call.channel == channel
			&& call.guild.is_none()
			&& state.user.as_ref().is_some_and(|own| own.id != user)
			&& !call
				.participants
				.iter()
				.any(|participant| participant.user == user)
	})
}

pub(crate) fn resolve_member<'a>(
	state: &'a State,
	entry: &'a RosterEntry,
) -> (Option<&'a model::User>, &'a str) {
	let identity = entry
		.member
		.as_ref()
		.map(|member| (&member.user, member.nick.as_deref()))
		.or_else(|| {
			state
				.members
				.as_ref()
				.filter(|list| list.guild == Some(entry.guild))
				.and_then(|list| {
					list.slots
						.iter()
						.flatten()
						.filter_map(|slot| match slot {
							model::MemberSlot::Person(m) => Some(m),
							_ => None,
						})
						.find(|m| m.user.id == entry.participant.user)
						.map(|member| (&member.user, member.nick.as_deref()))
				})
		});
	resolve_member_with(state, identity, entry)
}

/// [`resolve_member`] with the member already resolved, so a roster walker can share one
/// [`MemberIndex`] instead of rescanning the member list per row.
fn resolve_member_with<'a>(
	state: &'a State,
	identity: Option<(&'a model::User, Option<&'a str>)>,
	entry: &'a RosterEntry,
) -> (Option<&'a model::User>, &'a str) {
	let user = identity
		.map(|(user, _)| user)
		.or_else(|| participant_user(state, entry.channel, entry.participant.user));
	let name = identity
		.and_then(|(_, nick)| nick)
		.or_else(|| user.map(|u| u.name.as_str()))
		.unwrap_or("Participant");
	(user, name)
}

/// The loaded member list indexed by user, so a whole roster resolves names without
/// rescanning the slots per row. Only the guild the list was loaded for resolves, like
/// the per-row scan it replaces.
struct MemberIndex<'a> {
	guild: Option<Id>,
	members: std::collections::HashMap<Id, &'a model::Member>,
}

impl<'a> MemberIndex<'a> {
	fn build(state: &'a State) -> Self {
		let Some(list) = state.members.as_ref() else {
			return Self {
				guild: None,
				members: std::collections::HashMap::new(),
			};
		};
		// The first matching slot wins, as the per-row scan did.
		let mut members = std::collections::HashMap::with_capacity(list.slots.len());
		for member in list.slots.iter().flatten().filter_map(|slot| match slot {
			model::MemberSlot::Person(member) => Some(member),
			_ => None,
		}) {
			members.entry(member.user.id).or_insert(member);
		}
		Self {
			guild: list.guild,
			members,
		}
	}

	fn get(&self, guild: Id, user: Id) -> Option<&'a model::Member> {
		if self.guild != Some(guild) {
			return None;
		}
		self.members.get(&user).copied()
	}
}

const MAX_SHOWN_VIEWERS: usize = 16;

fn resolve_viewer(
	state: &State,
	channel: Id,
	guild: Option<Id>,
	user_id: Id,
) -> (Option<&model::User>, &str) {
	let identity = state
		.voice
		.roster
		.iter()
		.find(|entry| entry.channel == channel && entry.participant.user == user_id)
		.and_then(|entry| entry.member.as_ref())
		.map(|member| (&member.user, member.nick.as_deref()))
		.or_else(|| {
			guild.and_then(|guild| {
				state
					.members
					.as_ref()
					.filter(|list| list.guild == Some(guild))
					.and_then(|list| {
						list.slots
							.iter()
							.flatten()
							.filter_map(|slot| match slot {
								model::MemberSlot::Person(member) => Some(member),
								_ => None,
							})
							.find(|member| member.user.id == user_id)
							.map(|member| (&member.user, member.nick.as_deref()))
					})
			})
		})
		.or_else(|| {
			state
				.voice
				.roster
				.iter()
				.find(|entry| entry.participant.user == user_id && entry.member.is_some())
				.and_then(|entry| {
					let member = entry.member.as_ref()?;
					let nick = (Some(entry.guild) == guild)
						.then_some(member.nick.as_deref())
						.flatten();
					Some((&member.user, nick))
				})
		});
	let user = identity
		.map(|(user, _)| user)
		.or_else(|| participant_user(state, channel, user_id))
		.or_else(|| state.friend(user_id))
		.or_else(|| {
			state
				.channels
				.iter()
				.flat_map(|c| c.recipients.iter())
				.find(|u| u.id == user_id)
		});
	let name = identity
		.and_then(|(_, nick)| nick)
		.filter(|nick| !nick.is_empty())
		.or_else(|| {
			guild
				.and_then(|guild| state.guild_nicknames.get(guild, user_id).flatten())
				.filter(|nick| !nick.is_empty())
		})
		.or_else(|| user.map(|u| u.name.as_str()).filter(|n| !n.is_empty()))
		.unwrap_or("Participant");
	(user, name)
}

fn paint_viewer_tooltip(
	ui: &mut egui::Ui,
	avatars: &mut crate::avatars::Avatars,
	state: &State,
	channel: Id,
	guild: Option<Id>,
	count: u16,
	viewer_ids: &[Id],
) {
	let colors = design::palette(ui);
	ui.set_min_width(140.0);
	ui.set_max_width(240.0);
	ui.spacing_mut().item_spacing.y = 6.0;
	if count == 0 {
		ui.label(
			RichText::new("No viewers yet")
				.size(12.5)
				.color(colors.muted),
		);
		return;
	}
	let header = if count == 1 {
		"1 Viewer".to_owned()
	} else {
		format!("{count} Viewers")
	};
	ui.label(design::semibold(ui, &header, 12.5).color(colors.text_strong));
	if viewer_ids.is_empty() {
		return;
	}
	let mut shown = 0usize;
	for viewer_id in viewer_ids.iter().take(MAX_SHOWN_VIEWERS) {
		shown += 1;
		let (user, name) = resolve_viewer(state, channel, guild, *viewer_id);
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 8.0;
			let (avatar_rect, _) =
				ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
			if let Some(user) = user {
				avatars.paint_user(ui, user, 20.0, avatar_rect, state.demo);
			} else {
				design::paint_avatar(ui, name, 20.0, avatar_rect);
			}
			ui.add(
				egui::Label::new(RichText::new(name).size(13.0).color(colors.text))
					.truncate()
					.selectable(false),
			);
		});
	}
	let total = usize::from(count);
	if total > shown {
		ui.label(
			RichText::new(format!("+{} more", total - shown))
				.size(12.0)
				.color(colors.muted),
		);
	}
}

/// Find a call participant's user from self, DM recipients or the roster.
pub(super) fn participant_user(state: &State, channel: Id, user: Id) -> Option<&model::User> {
	state
		.user
		.as_ref()
		.filter(|u| u.id == user)
		.or_else(|| {
			state
				.channels
				.iter()
				.find(|c| c.id == channel)
				.and_then(|c| c.recipients.iter().find(|u| u.id == user))
		})
		.or_else(|| {
			state
				.voice
				.roster
				.iter()
				.find(|e| e.channel == channel && e.participant.user == user)
				.and_then(|e| e.member.as_ref())
				.map(|m| &m.user)
		})
}

/// Labelled percentage slider shared by the voice popout and the settings page.
fn gain_slider(ui: &mut egui::Ui, value: &mut u16, title: &str) -> egui::Response {
	let title = crate::i18n::translate_if_key(title);
	ui.scope(|ui| {
		let colors = design::palette(ui);
		ui.spacing_mut().item_spacing.y = 4.0;
		let label = ui.label(RichText::new(title).size(13.0).color(colors.muted));
		design::slider(ui, value, 0..=200, "%").labelled_by(label.id)
	})
	.inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceMenuMode {
	DockInput,
	DockOutput,
	CallCombined,
}

fn device_display_name(devices: &[(String, String)], selected: Option<&str>) -> String {
	selected
		.and_then(|id| devices.iter().find(|(dev_id, _)| dev_id == id))
		.or_else(|| devices.first())
		.map_or_else(|| "System default".to_owned(), |(_, name)| name.clone())
}

fn input_profile_label(profile: InputProfile) -> &'static str {
	match profile {
		InputProfile::VoiceIsolation => "Voice Isolation",
		InputProfile::Studio => "Studio",
		InputProfile::Custom => "Custom",
	}
}

fn voice_menu_section_header(ui: &mut egui::Ui, title: &str) {
	let colors = design::palette(ui);
	ui.add_space(2.0);
	ui.horizontal(|ui| {
		ui.add_space(8.0);
		ui.label(design::semibold(ui, title, 12.0).color(colors.muted));
	});
}

fn voice_menu_row(
	ui: &mut egui::Ui,
	icon: Option<crate::icons::Icon>,
	title: &str,
	subtitle: Option<&str>,
	text_color: egui::Color32,
	trailing_width: f32,
	paint_trailing: impl FnOnce(&egui::Ui, egui::Rect, &design::Palette),
) -> egui::Response {
	let colors = design::palette(ui);
	let enabled = ui.is_enabled();
	let height = if subtitle.is_some() { 42.0 } else { 32.0 };
	let width = ui.available_width().max(120.0);
	let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
	if enabled && (response.hovered() || response.has_focus()) {
		ui.painter().rect_filled(rect, 6.0, colors.hover);
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 6);
	}
	let fg = if enabled {
		text_color
	} else {
		text_color.gamma_multiply(0.5)
	};
	if let Some(icon) = icon {
		let icon_rect = egui::Rect::from_center_size(
			egui::pos2(rect.left() + 16.0, rect.center().y),
			egui::Vec2::splat(16.0),
		);
		crate::icons::paint(ui.painter(), icon, icon_rect, fg);
	}
	let text_left = rect.left() + if icon.is_some() { 34.0 } else { 8.0 };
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
		let mut sub_job = egui::text::LayoutJob::simple_singleline(
			sub.to_owned(),
			egui::FontId::proportional(11.5),
			if enabled {
				colors.muted
			} else {
				colors.muted.gamma_multiply(0.5)
			},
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
			.galley(egui::pos2(text_left, sub_top), sub_galley, colors.muted);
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

fn voice_menu_action_row(
	ui: &mut egui::Ui,
	icon: Option<crate::icons::Icon>,
	label: &str,
	danger: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let color = if danger {
		colors.danger
	} else {
		colors.text_strong
	};
	let response = voice_menu_row(ui, icon, label, None, color, 0.0, |_, _, _| {});
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
	response
}

fn voice_dialog_checkbox(ui: &mut egui::Ui, label: &str, checked: &mut bool) -> egui::Response {
	let colors = design::palette(ui);
	let font = egui::FontId::new(13.5, design::medium_family(ui.ctx()));
	let galley = ui
		.painter()
		.layout_no_wrap(label.to_owned(), font, colors.muted);
	let box_size = 18.0;
	let gap = 8.0;
	let width = (box_size + gap + galley.size().x).min(ui.available_width());
	let height = box_size.max(galley.size().y).max(24.0);
	let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
	if response.has_focus() {
		design::paint_focus_ring(ui, rect.expand(2.0), 5);
	}
	let box_rect = egui::Rect::from_min_size(
		egui::pos2(rect.left(), rect.center().y - box_size * 0.5),
		egui::Vec2::splat(box_size),
	);
	crate::context_menu::paint_checkbox_box(ui, box_rect, &colors, *checked);
	let text_color = if *checked || response.hovered() {
		colors.text_strong
	} else {
		colors.muted
	};
	ui.painter().galley(
		egui::pos2(
			box_rect.right() + gap,
			rect.center().y - galley.size().y * 0.5,
		),
		galley,
		text_color,
	);
	if response.clicked() {
		*checked = !*checked;
	}
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, label)
	});
	response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn voice_menu_checkbox_row(ui: &mut egui::Ui, label: &str, checked: bool) -> egui::Response {
	let colors = design::palette(ui);
	let response = voice_menu_row(
		ui,
		None,
		label,
		None,
		colors.text_strong,
		18.0,
		|ui, rect, c| crate::context_menu::paint_checkbox_box(ui, rect, c, checked),
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), checked, label)
	});
	response
}

fn voice_menu_radio_row(
	ui: &mut egui::Ui,
	label: &str,
	subtitle: Option<&str>,
	selected: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let response = voice_menu_row(
		ui,
		None,
		label,
		subtitle,
		colors.text_strong,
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
		egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, label)
	});
	response
}

fn voice_menu_submenu_row(
	ui: &mut egui::Ui,
	title: &str,
	subtitle: Option<&str>,
) -> egui::Response {
	let colors = design::palette(ui);
	let response = voice_menu_row(
		ui,
		None,
		title,
		subtitle,
		colors.text_strong,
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
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title));
	response
}

fn voice_input_level_meter(
	ui: &mut egui::Ui,
	level_db: Option<f32>,
	threshold_db: Option<i16>,
	colors: design::Palette,
) {
	let (rect, _) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::hover());
	let level = ((level_db.unwrap_or(-100.0) + 80.0) / 80.0).clamp(0.0, 1.0);
	let bars = 24usize;
	let step = rect.width() / bars as f32;
	let bar_w = (step - 3.0).max(2.0);
	for index in 0..bars {
		let fraction = index as f32 / bars as f32;
		let color = if fraction < level {
			if fraction > 0.9 {
				colors.danger
			} else if fraction > 0.7 {
				colors.warning
			} else {
				colors.positive
			}
		} else {
			colors.border
		};
		let left = rect.left() + index as f32 * step;
		ui.painter().rect_filled(
			egui::Rect::from_min_size(
				egui::pos2(left, rect.top() + 2.0),
				egui::vec2(bar_w, rect.height() - 4.0),
			),
			2.0,
			color,
		);
	}
	if let Some(db) = threshold_db {
		let tx = rect.left() + ((f32::from(db) + 80.0) / 80.0).clamp(0.0, 1.0) * rect.width();
		ui.painter().line_segment(
			[egui::pos2(tx, rect.top()), egui::pos2(tx, rect.bottom())],
			egui::Stroke::new(2.0, colors.text_strong),
		);
	}
}

fn gain_controls(ui: &mut egui::Ui, gain: &mut crate::VoiceGain) -> [egui::Response; 2] {
	let slider = gain_slider;
	if ui.available_width() >= 480.0 {
		ui.columns(2, |columns| {
			[
				slider(&mut columns[0], &mut gain.input_percent, "Microphone gain"),
				slider(&mut columns[1], &mut gain.output_percent, "Speaker volume"),
			]
		})
	} else {
		[
			slider(ui, &mut gain.input_percent, "Microphone gain"),
			slider(ui, &mut gain.output_percent, "Speaker volume"),
		]
	}
}

pub(crate) fn format_elapsed_seconds(seconds: u64) -> String {
	if seconds < 600 {
		format!("{:01}:{:02}", seconds / 60, seconds % 60)
	} else if seconds < 3600 {
		format!("{:02}:{:02}", seconds / 60, seconds % 60)
	} else {
		format!(
			"{:02}:{:02}:{:02}",
			seconds / 3600,
			seconds / 60 % 60,
			seconds % 60
		)
	}
}

pub(crate) fn active_channel_elapsed(state: &State, channel: Id) -> Option<String> {
	if let Some(call) = state.voice.active.as_ref().filter(|c| c.channel == channel) {
		return elapsed_label(call);
	}
	if state.channel_access(channel).hidden() {
		return None;
	}
	let occupied =
		state.voice.roster.iter().any(|r| r.channel == channel) || state.voice.has_dm_call(channel);
	occupied
		.then(|| state.voice.channel_started_at(channel))
		.flatten()
		.map(|started| format_elapsed_seconds(started.elapsed().as_secs()))
}

fn elapsed_label(call: &client_core::voice::Call) -> Option<String> {
	if !matches!(call.phase, Phase::Waiting | Phase::Connected) {
		return None;
	}
	let seconds = call
		.channel_started_at
		.or(call.connected_at)?
		.elapsed()
		.as_secs();
	Some(format_elapsed_seconds(seconds))
}

const VOICE_STATUS_ICON_SIZE: f32 = 16.0;

fn status_icon(ui: &mut egui::Ui, icon: crate::icons::Icon, color: egui::Color32, label: &str) {
	let label = crate::i18n::translate_if_key(label);
	let (rect, response) = ui.allocate_exact_size(
		egui::Vec2::splat(VOICE_STATUS_ICON_SIZE),
		egui::Sense::hover(),
	);
	crate::icons::paint(ui.painter(), icon, rect, color);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
	response.on_hover_text(label);
}

fn live_badge_layout(ui: &egui::Ui) -> (std::sync::Arc<egui::Galley>, f32) {
	let text = crate::i18n::translate("voice-live-badge-live");
	let font_id = egui::FontId::new(9.0, design::medium_family(ui.ctx()));
	let galley = ui
		.painter()
		.layout_no_wrap(text, font_id, egui::Color32::WHITE);
	let width = (galley.size().x + 8.0).max(32.0);
	(galley, width)
}

fn paint_live_badge(ui: &mut egui::Ui, galley: std::sync::Arc<egui::Galley>, width: f32) {
	let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 16.0), egui::Sense::hover());
	let colors = design::palette(ui);
	let now = ui.input(|i| i.time);
	if !crate::design::reduced_motion(ui.ctx()) && now > 0.0 {
		let pulse = (0.5 + 0.5 * (now * 3.2).sin()) as f32;
		ui.painter().rect_filled(
			rect.expand(1.0 + 1.5 * pulse),
			5,
			colors
				.badge_fill()
				.gamma_multiply(0.18 + 0.12 * (1.0 - pulse)),
		);
		ui.ctx()
			.request_repaint_after(std::time::Duration::from_millis(33));
	}
	ui.painter().rect_filled(rect, 4, colors.badge_fill());
	ui.painter().galley(
		rect.center() - galley.size() * 0.5,
		galley,
		egui::Color32::WHITE,
	);
	response.widget_info(|| {
		egui::WidgetInfo::labeled(
			egui::Role::Label,
			true,
			crate::i18n::translate("voice-live-badge-live-2"),
		)
	});
	response.on_hover_text(crate::i18n::translate("voice-live-badge-streaming"));
}

/// Discord's LIVE pill, sized for the channel list row rather than a stage tile.
fn live_badge(ui: &mut egui::Ui) {
	let (galley, width) = live_badge_layout(ui);
	paint_live_badge(ui, galley, width);
}

/// Device discovery is underway; shown only as the select's contents, never as text.
pub const VOICE_DEVICES_LOOKING: &str = "Looking for audio devices…";
/// Devices are listed; the selects say everything this would.
pub const VOICE_DEVICES_LOADED: &str = "Audio devices loaded";

/// A device status worth showing: a failure, not routine discovery progress.
fn device_problem(status: &'static str) -> Option<&'static str> {
	(!status.is_empty() && status != VOICE_DEVICES_LOOKING && status != VOICE_DEVICES_LOADED)
		.then_some(status)
}

fn device_combo(
	ui: &mut egui::Ui,
	id: &str,
	icon: crate::icons::Icon,
	devices: &[(String, String)],
	selected: &mut Option<String>,
) -> egui::Response {
	let label = match selected.as_ref() {
		None => crate::i18n::translate("voice-device-default"),
		Some(id) => devices.iter().find(|(key, _)| key == id).map_or_else(
			|| crate::i18n::translate("voice-device-combo-device-unavailable"),
			|(_, label)| label.clone(),
		),
	};
	crate::design::Select::from_id_salt(id)
		.icon(icon)
		.selected_text(&label)
		.width(ui.available_width())
		.truncate()
		.height(220.0)
		.show_ui(ui, |ui| {
			ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
			ui.selectable_value(
				selected,
				None,
				crate::i18n::translate("voice-device-default"),
			);
			for (id, label) in devices.iter().take(32) {
				ui.selectable_value(selected, Some(id.clone()), label)
					.on_hover_text(label);
			}
		})
		.response
		.on_hover_text(&label)
}

/// Discord replaces a voice channel's speaker with a full lock when this account cannot connect.
/// Unknown permissions leave the normal icon alone; only a proven denial locks it.
pub(super) fn voice_channel_locked(state: &State, channel: &model::Channel) -> bool {
	channel.guild.is_some()
		&& state.permission(channel.id, model::permissions::CONNECT) == Some(false)
}

/// Discord's two-part occupancy pill, people then limit, right-aligned to `right`.
fn user_limit_pill(ui: &egui::Ui, right: egui::Pos2, people: usize, limit: u16) {
	let colors = design::palette(ui);
	let pill = egui::Rect::from_min_size(right - egui::vec2(48.0, 10.0), egui::vec2(48.0, 20.0));
	let (left, right) = pill.split_left_right_at_fraction(0.5);
	let painter = ui.painter();
	painter.rect_filled(
		left,
		egui::CornerRadius {
			nw: 10,
			sw: 10,
			ne: 0,
			se: 0,
		},
		colors.base,
	);
	painter.rect_filled(
		right,
		egui::CornerRadius {
			nw: 0,
			sw: 0,
			ne: 10,
			se: 10,
		},
		colors.raised,
	);
	for (rect, value) in [(left, people.min(99)), (right, usize::from(limit.min(99)))] {
		painter.text(
			rect.center(),
			egui::Align2::CENTER_CENTER,
			format!("{value:02}"),
			egui::FontId::monospace(11.0),
			colors.text,
		);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn profile_join_opens_its_channel_only_once_a_switch_starts_the_join() {
		let mut state = test_support::call_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let before = state.selected;
		assert_ne!(before, Some(Id(25)));
		let mut view = MessagingUi {
			voice_available: true,
			voice_switch_ready: true,
			..Default::default()
		};
		let mut commands = Vec::new();
		// A full room is refused before the live call is left for it.
		let base = state.voice.roster.len();
		state
			.voice
			.roster
			.extend((1000..1064).map(|user| client_core::voice::RosterEntry {
				guild: Id(10),
				channel: Id(25),
				participant: client_core::voice::Participant {
					user: Id(user),
					muted: false,
					deafened: false,
					server_muted: false,
					server_deafened: false,
					video: false,
					streaming: false,
					suppressed: false,
					requesting_to_speak: false,
				},
				member: None,
			}));
		assert_eq!(
			view.join_from_profile(&mut state, Id(10), Id(25), &mut commands),
			Err(client_core::voice::CALL_FULL.to_owned())
		);
		assert!(view.voice_switch.is_none() && commands.is_empty());
		assert!(state.voice.active.is_some(), "the live call is kept");
		state.voice.roster.truncate(base);
		view.join_from_profile(&mut state, Id(10), Id(25), &mut commands)
			.unwrap();
		assert!(commands.is_empty(), "the live call asks first");
		assert_eq!(state.selected, before, "nothing opens before the switch");
		// "Stay in call" drops the switch, and with it the channel it would have opened.
		let pending = view.voice_switch.take();
		view.show_call_switch(&egui::Context::default(), &mut state, &mut commands);
		assert!(commands.is_empty());
		assert_eq!(state.selected, before);
		// Confirming leaves the old call, joins without ringing, then opens the channel.
		view.voice_switch = pending;
		let origin = view.voice_switch.as_ref().unwrap().from;
		assert!(state.leave_call().is_some());
		view.voice_switch.as_mut().unwrap().confirmed_at = Some(std::time::Instant::now());
		// While the old call finishes leaving, a card's Join says so instead of being offered.
		assert!(
			crate::profiles::join_blocked(&state, Id(25), view.calls_unavailable(&state)).is_some()
				&& view.call_unavailable(&state, Id(25)).is_some()
		);
		state.apply_voice(client_core::voice::Event::Departed {
			channel: origin.0,
			request: origin.1,
		});
		view.show_call_switch(&egui::Context::default(), &mut state, &mut commands);
		assert!(matches!(
			commands.first(),
			Some(Command::Voice(client_core::voice::Command::Join {
				channel: Id(25),
				ring: false,
				..
			}))
		));
		assert_eq!((view.guild, state.selected), (Some(Id(10)), Some(Id(25))));
	}

	#[test]
	fn explicit_join_audio_waits_for_call_switch_and_survives_teardown() {
		let mut state = test_support::call_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let mut view = MessagingUi {
			voice_available: true,
			..Default::default()
		};
		let before = (view.voice_muted, view.voice_deafened);
		let mut commands = Vec::new();
		view.request_call_with_audio(&mut state, Id(25), false, true, true, &mut commands)
			.unwrap();
		assert_eq!((view.voice_muted, view.voice_deafened), before);
		assert!(commands.is_empty());
		let origin = view.voice_switch.as_ref().unwrap().from;
		assert!(state.leave_call().is_some());
		view.voice_switch.as_mut().unwrap().confirmed_at = Some(std::time::Instant::now());
		state.apply_voice(client_core::voice::Event::Departed {
			channel: origin.0,
			request: origin.1,
		});
		let ctx = egui::Context::default();
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(commands.is_empty());
		assert_eq!((view.voice_muted, view.voice_deafened), before);
		view.voice_switch_ready = true;
		view.show_call_switch(&ctx, &mut state, &mut commands);
		assert!(matches!(
			&commands[..],
			[Command::Voice(client_core::voice::Command::Join {
				channel: Id(25),
				mute: true,
				deaf: true,
				..
			})]
		));
		assert_eq!((view.voice_muted, view.voice_deafened), (true, true));
		commands.clear();
		assert!(
			view.request_call_with_audio(
				&mut state,
				Id(999999),
				false,
				false,
				false,
				&mut commands
			)
			.is_err()
		);
		assert_eq!((view.voice_muted, view.voice_deafened), (true, true));
		assert!(commands.is_empty());
	}

	#[test]
	fn deafening_mutes_and_undeafening_restores_the_microphone() {
		let mut view = MessagingUi::default();
		assert_eq!(view.toggle_voice(true), (false, true));
		assert_eq!(
			view.notification_preview,
			Some(model::notification_preferences::Sound::Deafen)
		);
		assert_eq!(view.toggle_voice(true), (false, false));
		view.toggle_voice(false);
		assert_eq!(view.toggle_voice(true), (true, true));
		assert_eq!(view.toggle_voice(true), (true, false));
		view.toggle_voice(true);
		// The microphone button while deafened clears both, with Discord's undeafen cue.
		assert_eq!(view.toggle_voice(false), (false, false));
		assert_eq!(
			view.notification_preview,
			Some(model::notification_preferences::Sound::Undeafen)
		);
	}

	#[test]
	fn local_mutes_zero_one_speaker_and_keep_their_stored_volume() {
		let mut view = MessagingUi::default();
		view.set_voice_user_volume_overrides(&[(7, 150)]);
		assert!(!view.voice_user_locally_muted(Id(7)));
		view.set_voice_user_locally_muted(Id(7), true);
		assert_eq!(view.voice_user_mutes(), [7]);
		assert!(view.voice_user_volumes().contains(&(7, 0)));
		// Muting is device-local and never rewrites the volume chosen for that speaker.
		assert_eq!(view.voice_user_volume_overrides(), vec![(7, 150)]);
		view.set_voice_user_locally_muted(Id(9), true);
		assert!(view.voice_user_volumes().contains(&(9, 0)));
		view.set_voice_user_locally_muted(Id(7), false);
		assert!(view.voice_user_volumes().contains(&(7, 150)));
		assert_eq!(view.voice_user_mutes(), [9]);
		view.set_voice_user_mutes(&(0..200).collect::<Vec<u64>>());
		assert_eq!(view.voice_user_mutes().len(), MAX_USER_MUTES);
		assert!(!view.voice_user_mutes().contains(&0));
	}

	#[test]
	fn voice_moderation_checks_permissions_source_and_reconciles_demo_actions() {
		use model::{
			permissions as p,
			server_admin::{Action, Result as Outcome},
		};
		let mut state = test_support::voice_demo_state();
		let guild = Id(10);
		let metadata = state.permissions.guilds.get_mut(&guild).unwrap();
		metadata.owner = Some(Id(99));
		metadata
			.roles
			.as_mut()
			.unwrap()
			.iter_mut()
			.find(|role| role.id == guild)
			.unwrap()
			.bits = p::VIEW_CHANNEL | p::CONNECT | p::MUTE_MEMBERS | p::DEAFEN_MEMBERS | p::MOVE_MEMBERS;
		for id in [Id(25), Id(37)] {
			state.permissions.channels.insert(
				id,
				p::Channel {
					id,
					guild,
					overwrites: Some(vec![]),
				},
			);
		}
		state.permissions.clear_cache();
		assert!(state.can_moderate_voice(guild, Id(25), Id(2), VoiceChange::Move(Some(Id(37)))));
		assert!(state.can_moderate_voice(guild, Id(25), Id(1), VoiceChange::Mute(true)));
		assert!(state.can_moderate_voice(guild, Id(25), Id(1), VoiceChange::Deafen(true)));
		assert!(!state.can_moderate_voice(guild, Id(25), Id(1), VoiceChange::Move(None)));
		assert!(!state.can_moderate_voice(guild, Id(25), Id(2), VoiceChange::Move(Some(Id(25)))));
		assert!(!state.can_moderate_voice(guild, Id(25), Id(2), VoiceChange::Move(Some(Id(20)))));
		state
			.permissions
			.channels
			.get_mut(&Id(37))
			.unwrap()
			.overwrites = Some(vec![p::Overwrite {
			id: guild,
			kind: 0,
			allow: 0,
			deny: p::CONNECT,
		}]);
		state.permissions.clear_cache();
		assert!(!state.can_moderate_voice(guild, Id(25), Id(2), VoiceChange::Move(Some(Id(37)))));
		state
			.permissions
			.channels
			.get_mut(&Id(37))
			.unwrap()
			.overwrites = Some(vec![]);
		state.permissions.clear_cache();
		for change in [
			VoiceChange::Mute(true),
			VoiceChange::Mute(false),
			VoiceChange::Deafen(true),
			VoiceChange::Deafen(false),
			VoiceChange::Move(Some(Id(37))),
			VoiceChange::Move(None),
		] {
			let channel = state
				.voice
				.roster
				.iter()
				.find(|entry| entry.participant.user == Id(2))
				.unwrap()
				.channel;
			let action = Action::Voice {
				user: Id(2),
				channel,
				change,
			};
			let Command::ServerAdmin { request, .. } =
				state.request_server_admin(guild, action.clone()).unwrap()
			else {
				panic!()
			};
			assert!(
				state.request_server_admin(guild, action.clone()).is_none(),
				"one outstanding mutation"
			);
			assert!(state.server_admin_command_allowed(guild, request, &action));
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::ServerAdmin(client_core::server_admin::Event {
					guild,
					request,
					result: Ok(Outcome::VoiceUpdated(Id(2))),
				}),
			});
			assert!(!state.server_admin.pending);
			match change {
				VoiceChange::Mute(muted) => assert_eq!(
					state
						.voice
						.roster
						.iter()
						.find(|entry| entry.participant.user == Id(2))
						.unwrap()
						.participant
						.server_muted,
					muted
				),
				VoiceChange::Deafen(deafened) => assert_eq!(
					state
						.voice
						.roster
						.iter()
						.find(|entry| entry.participant.user == Id(2))
						.unwrap()
						.participant
						.server_deafened,
					deafened
				),
				VoiceChange::Move(to) => assert_eq!(
					state
						.voice
						.roster
						.iter()
						.find(|entry| entry.participant.user == Id(2))
						.map(|entry| entry.channel),
					to
				),
			}
		}
		assert!(
			!state.can_moderate_voice(guild, Id(37), Id(2), VoiceChange::Mute(true)),
			"departed source cannot be moderated"
		);
	}

	#[test]
	fn voice_moderation_menu_click_records_server_action() {
		for (label, change) in [
			("Server mute", VoiceChange::Mute(true)),
			("Server deafen", VoiceChange::Deafen(true)),
			("Disconnect", VoiceChange::Move(None)),
		] {
			let mut state = test_support::voice_demo_state();
			state.permissions.guilds.get_mut(&Id(10)).unwrap().owner =
				Some(state.user.as_ref().unwrap().id);
			state.permissions.clear_cache();
			let entry = state
				.voice
				.roster
				.iter()
				.find(|entry| entry.participant.user == Id(2))
				.unwrap()
				.clone();
			let ctx = egui::Context::default();
			crate::design::apply(&ctx);
			let mut view = MessagingUi::default();
			let frame = |view: &mut MessagingUi, events| {
				let output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(600.0, 700.0),
						)),
						events,
						..Default::default()
					},
					|ui| view.voice_participant(ui, &state, &entry),
				);
				let button = output.shapes.iter().find_map(|shape| match &shape.shape {
					egui::Shape::Text(text) if text.galley.job.text == label => {
						Some(text.galley.rect.translate(text.pos.to_vec2()).center())
					}
					_ => None,
				});
				output.drop_without_applying_deltas();
				button
			};
			frame(&mut view, vec![]);
			let point = egui::pos2(100.0, 17.0);
			let click = |point, button, pressed| {
				vec![
					egui::Event::PointerMoved(point),
					egui::Event::PointerButton {
						pos: point,
						button,
						pressed,
						modifiers: egui::Modifiers::NONE,
					},
				]
			};
			for pressed in [true, false] {
				frame(
					&mut view,
					click(point, egui::PointerButton::Secondary, pressed),
				);
			}
			let point = frame(&mut view, vec![]).expect("moderation menu item");
			for pressed in [true, false] {
				frame(
					&mut view,
					click(point, egui::PointerButton::Primary, pressed),
				);
			}
			assert_eq!(view.voice_moderation, Some((Id(10), Id(25), Id(2), change)));
			assert!(
				view.voice_user_mutes().is_empty(),
				"server mute is distinct from local mute"
			);
		}
	}

	#[test]
	fn voice_participant_menu_shows_self_and_admin_actions_by_permissions() {
		fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
			match shape {
				egui::Shape::Text(text) => out.push(text.galley.job.text.clone()),
				egui::Shape::Vec(shapes) => {
					for shape in shapes {
						collect_texts(shape, out);
					}
				}
				_ => {}
			}
		}
		for admin in [false, true] {
			for self_target in [false, true] {
				let mut state = test_support::voice_demo_state();
				let own_id = state.user.as_ref().unwrap().id;
				let metadata = state.permissions.guilds.get_mut(&Id(10)).unwrap();
				if admin {
					metadata.owner = Some(own_id);
				} else {
					metadata.owner = Some(Id(99));
					metadata
						.roles
						.as_mut()
						.unwrap()
						.iter_mut()
						.find(|role| role.id == Id(10))
						.unwrap()
						.bits = model::permissions::VIEW_CHANNEL | model::permissions::CONNECT;
				}
				state.permissions.clear_cache();
				let target_id = if self_target { own_id } else { Id(2) };
				let entry = state
					.voice
					.roster
					.iter()
					.find(|entry| entry.participant.user == target_id)
					.cloned()
					.unwrap();
				let ctx = egui::Context::default();
				crate::design::apply(&ctx);
				let mut view = MessagingUi::default();
				let mut run = |events| {
					let output = ctx.run_ui(
						egui::RawInput {
							screen_rect: Some(egui::Rect::from_min_size(
								egui::Pos2::ZERO,
								egui::vec2(600.0, 900.0),
							)),
							events,
							..Default::default()
						},
						|ui| view.voice_participant(ui, &state, &entry),
					);
					let mut texts = Vec::new();
					for shape in &output.shapes {
						collect_texts(&shape.shape, &mut texts);
					}
					output.drop_without_applying_deltas();
					texts
				};
				run(vec![]);
				let point = egui::pos2(100.0, 17.0);
				for pressed in [true, false] {
					run(vec![
						egui::Event::PointerMoved(point),
						egui::Event::PointerButton {
							pos: point,
							button: egui::PointerButton::Secondary,
							pressed,
							modifiers: egui::Modifiers::NONE,
						},
					]);
				}
				let texts = run(vec![]);
				assert!(texts.iter().any(|t| t == "Copy User ID"));
				assert_eq!(texts.iter().any(|t| t == "User volume"), !self_target);
				assert_eq!(texts.iter().any(|t| t == "Deafen"), self_target);
				assert_eq!(texts.iter().any(|t| t == "Block"), !self_target);
				assert_eq!(texts.iter().any(|t| t == "Server mute"), admin);
				assert_eq!(texts.iter().any(|t| t == "Server deafen"), admin);
				assert_eq!(
					texts.iter().any(|t| t == "Disconnect"),
					admin && !self_target
				);
			}
		}
	}

	#[test]
	fn voice_move_controls_dispatch_and_reject_denied_destinations() {
		use model::{permissions as p, server_admin::Action};
		for dragging in [false, true] {
			for denied in [false, true] {
				let mut state = test_support::voice_demo_state();
				let guild = Id(10);
				let metadata = state.permissions.guilds.get_mut(&guild).unwrap();
				metadata.owner = Some(Id(99));
				metadata
					.roles
					.as_mut()
					.unwrap()
					.iter_mut()
					.find(|role| role.id == guild)
					.unwrap()
					.bits = p::VIEW_CHANNEL | p::CONNECT | p::MOVE_MEMBERS;
				for id in [Id(25), Id(37)] {
					state.permissions.channels.insert(
						id,
						p::Channel {
							id,
							guild,
							overwrites: Some(vec![]),
						},
					);
				}
				if denied {
					state
						.permissions
						.channels
						.get_mut(&Id(37))
						.unwrap()
						.overwrites = Some(vec![p::Overwrite {
						id: guild,
						kind: 0,
						allow: 0,
						deny: p::CONNECT,
					}]);
				}
				state.permissions.clear_cache();
				let entry = state
					.voice
					.roster
					.iter()
					.find(|e| e.participant.user == Id(2))
					.unwrap()
					.clone();
				let ctx = egui::Context::default();
				crate::design::apply(&ctx);
				let mut view = MessagingUi {
					guild: Some(guild),
					..Default::default()
				};
				let frame = |view: &mut MessagingUi, state: &mut State, events| {
					let output = ctx.run_ui(
						egui::RawInput {
							screen_rect: Some(egui::Rect::from_min_size(
								egui::Pos2::ZERO,
								egui::vec2(600.0, 900.0),
							)),
							events,
							..Default::default()
						},
						|ui| {
							if dragging {
								view.channel_list(ui, state);
							} else {
								view.voice_participant(ui, state, &entry);
							}
						},
					);
					let text: Vec<_> = output
						.shapes
						.iter()
						.filter_map(|shape| match &shape.shape {
							egui::Shape::Text(t) => Some((
								t.galley.job.text.clone(),
								t.galley.rect.translate(t.pos.to_vec2()).center(),
							)),
							_ => None,
						})
						.collect();
					output.drop_without_applying_deltas();
					text
				};
				let click = |pos, button, pressed| {
					vec![
						egui::Event::PointerMoved(pos),
						egui::Event::PointerButton {
							pos,
							button,
							pressed,
							modifiers: egui::Modifiers::NONE,
						},
					]
				};
				let text = frame(&mut view, &mut state, vec![]);
				if dragging {
					let source = text
						.iter()
						.find(|(text, _)| text.starts_with("Robin"))
						.expect("participant row")
						.1;
					let target = text
						.iter()
						.find(|(text, _)| text == "Quiet room")
						.expect("destination channel")
						.1;
					frame(
						&mut view,
						&mut state,
						click(source, egui::PointerButton::Primary, true),
					);
					frame(
						&mut view,
						&mut state,
						vec![egui::Event::PointerMoved(source + egui::vec2(16.0, 0.0))],
					);
					assert!(
						egui::DragAndDrop::has_payload_of_type::<super::VoiceDrag>(&ctx),
						"participant begins voice drag"
					);
					frame(
						&mut view,
						&mut state,
						vec![egui::Event::PointerMoved(target)],
					);
					frame(
						&mut view,
						&mut state,
						click(target, egui::PointerButton::Primary, false),
					);
				} else {
					for pressed in [true, false] {
						frame(
							&mut view,
							&mut state,
							click(
								egui::pos2(100.0, 17.0),
								egui::PointerButton::Secondary,
								pressed,
							),
						);
					}
					let text = frame(&mut view, &mut state, vec![]);
					let submenu = text
						.iter()
						.find(|(text, _)| text == "Move to")
						.expect("move submenu")
						.1;
					for pressed in [true, false] {
						frame(
							&mut view,
							&mut state,
							click(submenu, egui::PointerButton::Primary, pressed),
						);
					}
					let text = frame(&mut view, &mut state, vec![]);
					let destination = text.iter().find(|(text, _)| text == "Quiet room");
					if denied {
						assert!(destination.is_none(), "denied destination is excluded");
					} else {
						for pressed in [true, false] {
							frame(
								&mut view,
								&mut state,
								click(
									destination.unwrap().1,
									egui::PointerButton::Primary,
									pressed,
								),
							);
						}
					}
				}
				let expected =
					(!denied).then_some((guild, Id(25), Id(2), VoiceChange::Move(Some(Id(37)))));
				assert_eq!(
					view.voice_moderation, expected,
					"dragging={dragging}, denied={denied}"
				);
				let mut commands = Vec::new();
				ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(1000.0, 900.0),
						)),
						..Default::default()
					},
					|ui| commands = view.show(ui, &mut state),
				)
				.drop_without_applying_deltas();
				let actions: Vec<_> = commands
					.into_iter()
					.filter_map(|command| match command {
						client_core::Command::ServerAdmin { action, .. } => match *action {
							Action::Voice {
								user,
								channel,
								change,
							} => Some((user, channel, change)),
							_ => None,
						},
						_ => None,
					})
					.collect();
				assert_eq!(
					actions,
					if denied {
						vec![]
					} else {
						vec![(Id(2), Id(25), VoiceChange::Move(Some(Id(37))))]
					}
				);
			}
		}
	}

	#[test]
	fn camera_settings_bound_layout_and_only_request_discovery_once() {
		let mut disabled = MessagingUi::default();
		egui::Context::default()
			.run_ui(Default::default(), |ui| {
				ui.add_enabled_ui(false, |ui| disabled.camera_settings_content(ui, false));
			})
			.drop_without_applying_deltas();
		assert!(!disabled.voice_refresh_cameras);
		assert!(disabled.voice_camera_device_status.is_empty());
		for demo in [false, true] {
			for theme in [egui::Theme::Dark, egui::Theme::Light] {
				let ctx = egui::Context::default();
				ctx.set_theme(theme);
				let mut messaging = MessagingUi {
					voice_cameras: vec![(
						"synthetic-camera".into(),
						"Long synthetic camera name ".repeat(20),
					)],
					voice_camera_device: Some("synthetic-camera".into()),
					..Default::default()
				};
				for width in [240.0, 640.0] {
					for frame in 0..2 {
						let mut output = ctx.run_ui(
							egui::RawInput {
								screen_rect: Some(egui::Rect::from_min_size(
									egui::Pos2::ZERO,
									egui::vec2(width, 600.0),
								)),
								..Default::default()
							},
							|ui| {
								let available = ui.available_width();
								let content =
									ui.scope(|ui| messaging.camera_settings_content(ui, demo));
								assert!(content.response.rect.width() <= available + 1.0);
							},
						);
						output.textures_delta.clear();
						assert_eq!(
							messaging.voice_camera_device.as_deref(),
							Some("synthetic-camera")
						);
						assert_eq!(
							messaging.voice_refresh_cameras,
							!demo
								&& cfg!(any(
									target_os = "windows",
									target_os = "macos",
									target_os = "linux"
								)) && width == 240.0 && frame == 0
						);
						assert!(messaging.voice_camera_preview.is_none());
						messaging.voice_refresh_cameras = false;
					}
				}
			}
		}
	}

	#[test]
	fn camera_popup_selects_second_device_without_starting_capture() {
		fn labels(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
			match shape {
				egui::Shape::Text(text) => out.push((
					text.galley.job.text.clone(),
					text.galley.rect.translate(text.pos.to_vec2()),
				)),
				egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| labels(shape, out)),
				_ => {}
			}
		}
		let ctx = egui::Context::default();
		let frame = |messaging: &mut MessagingUi, events: Vec<egui::Event>| {
			let mut output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 600.0),
					)),
					events,
					..Default::default()
				},
				|ui| {
					let trigger = ui.button(crate::i18n::translate("voice-labels-choose-camera"));
					messaging.camera_settings_popup(&trigger, true);
				},
			);
			output.textures_delta.clear();
			let mut text = vec![];
			for shape in output.shapes {
				labels(&shape.shape, &mut text);
			}
			text
		};
		let click = |messaging: &mut MessagingUi, pos: egui::Pos2| {
			for pressed in [true, false] {
				frame(
					messaging,
					vec![
						egui::Event::PointerMoved(pos),
						egui::Event::PointerButton {
							pos,
							button: egui::PointerButton::Primary,
							pressed,
							modifiers: egui::Modifiers::NONE,
						},
					],
				);
			}
		};
		let mut messaging = MessagingUi::default();
		for label in [
			"Choose camera",
			"Camera",
			"System default",
			"USB Camera (preview)",
		] {
			frame(&mut messaging, vec![]);
			let text = frame(&mut messaging, vec![]);
			let pos = text
				.iter()
				.find(|(text, _)| text == label)
				.unwrap_or_else(|| panic!("Missing control: {label}"))
				.1
				.center();
			click(&mut messaging, pos);
		}
		assert_eq!(
			messaging.voice_camera_device.as_deref(),
			Some("synthetic-usb")
		);
		assert!(!messaging.voice_refresh_cameras);
		assert!(messaging.voice_camera_preview.is_none());
		assert!(
			frame(&mut messaging, vec![])
				.iter()
				.any(|(text, _)| text == "Preview Camera"),
			"Selecting a device keeps the parent camera popup open"
		);
		let text = frame(&mut messaging, vec![]);
		let fifteen = text
			.iter()
			.find(|(text, _)| text == "15 FPS")
			.expect("Missing 15 FPS option")
			.1
			.center();
		click(&mut messaging, fifteen);
		assert_eq!(messaging.voice_camera_rate, CameraFrameRate::Fps15);
		assert!(messaging.voice_camera_preview.is_none());
		let text = frame(&mut messaging, vec![]);
		let thirty = text
			.iter()
			.find(|(text, _)| text == "30 FPS")
			.expect("Missing 30 FPS option")
			.1
			.center();
		click(&mut messaging, thirty);
		assert_eq!(messaging.voice_camera_rate, CameraFrameRate::Fps30);
	}

	#[test]
	fn existing_call_can_offer_recipient_action_after_prejoin_metadata_and_confirmation() {
		let mut state = test_support::existing_call_demo_state();
		state.demo = false;
		state.apply_voice(client_core::voice::Event::Call {
			channel: Id(22),
			ringing: Some(vec![]),
			participants: Some(vec![]),
			unavailable: false,
		});
		assert!(state.start_call(Id(22), false).is_some());
		let call = state.voice.active.as_mut().unwrap();
		let request = call.request;
		// Synthetic confirmed media phase; this test never starts a transport/device.
		call.phase = Phase::Waiting;
		let mut view = MessagingUi {
			voice_available: true,
			..Default::default()
		};
		view.ring_request = Some((Id(22), request, Id(2), false));
		let mut commands = vec![];
		view.apply_ring_request(&mut state, &mut commands);
		assert!(matches!(
			commands.as_slice(),
			[Command::Voice(client_core::voice::Command::RingRecipient {
				channel: Id(22),
				recipient: Id(2),
				stop: false,
				..
			})]
		));
		assert!(inactive_recipient(&state, Id(22), Id(2)));
	}

	#[test]
	fn dm_stage_includes_only_ringing_absent_recipients_without_speaking_or_mute_state() {
		let mut state = test_support::call_demo_state();
		let call = state.voice.active.as_mut().unwrap();
		let channel = call.channel;
		let request = call.request;
		call.participants.retain(|p| p.user == Id(1));
		assert_eq!(stage_participants(&state, channel).len(), 1);
		state.demo = false;
		state.apply_voice(client_core::voice::Event::Call {
			channel,
			ringing: Some(vec![Id(2)]),
			participants: None,
			unavailable: false,
		});
		let entries = stage_participants(&state, channel);
		assert_eq!(entries.len(), 2);
		assert_eq!(entries[0].participant.user, Id(1));
		let peer = entries
			.iter()
			.find(|entry| entry.participant.user == Id(2))
			.unwrap();
		assert!(inactive_recipient(&state, channel, Id(2)));
		assert!(!peer.participant.muted);
		let mut view = MessagingUi::default();
		view.voice_speaking.push(Id(2));
		assert!(!view.is_speaking(&state, channel, &peer.participant));
		state.voice.ring_error = Some((channel, request, "Synthetic recipient error"));
		assert!(
			view.stage_notices(&state, channel, true)
				.contains(&("Synthetic recipient error".into(), true))
		);
		state.voice.ring_error = Some((channel, request + 1, "Stale recipient error"));
		assert!(
			!view
				.stage_notices(&state, channel, true)
				.iter()
				.any(|(text, _)| text == "Stale recipient error")
		);
		view.ring_request = Some((channel, request + 1, Id(2), false));
		let mut commands = vec![];
		view.apply_ring_request(&mut state, &mut commands);
		assert!(commands.is_empty());
		assert!(view.ring_request.is_none());
	}

	#[test]
	fn existing_dm_call_banner_joins_without_ringing_and_disables_unavailable_actions() {
		fn frame(
			ctx: &egui::Context,
			messaging: &mut MessagingUi,
			state: &mut State,
			width: f32,
			events: Vec<egui::Event>,
		) -> (Vec<(String, egui::Rect)>, Vec<Command>) {
			fn labels(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
				match shape {
					egui::Shape::Text(text) => out.push((
						text.galley.job.text.clone(),
						text.galley.rect.translate(text.pos.to_vec2()),
					)),
					egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| labels(shape, out)),
					_ => {}
				}
			}
			let mut commands = vec![];
			let mut output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(width, 480.0),
					)),
					events,
					..Default::default()
				},
				|ui| messaging.call_bar(ui, state, &mut commands, None),
			);
			output.textures_delta.clear();
			let mut text = vec![];
			for shape in output.shapes {
				labels(&shape.shape, &mut text);
			}
			(text, commands)
		}
		for width in [320.0, 900.0] {
			for dark in [false, true] {
				for mode in 0..5 {
					let mut state = test_support::existing_call_demo_state();
					state.demo = mode == 1;
					state.gateway_connected = mode != 2;
					if mode == 4 {
						assert!(state.start_call(Id(25), false).is_some());
					}
					state
						.channels
						.iter_mut()
						.find(|c| c.id == Id(22))
						.unwrap()
						.name = "A long synthetic caller name ".repeat(8);
					let mut messaging = MessagingUi {
						voice_available: mode != 3,
						..Default::default()
					};
					let ctx = egui::Context::default();
					ctx.set_visuals(if dark {
						egui::Visuals::dark()
					} else {
						egui::Visuals::light()
					});
					frame(&ctx, &mut messaging, &mut state, width, vec![]);
					let (text, commands) = frame(&ctx, &mut messaging, &mut state, width, vec![]);
					assert!(
						commands.is_empty(),
						"Showing an ongoing call must never join"
					);
					let join = text
						.iter()
						.find(|(label, _)| label == "Join call")
						.expect("Visible Join call button")
						.1;
					assert!(
						join.left() >= 0.0 && join.right() <= width,
						"Join must fit narrow layouts"
					);
					assert!(text.iter().any(|(label, _)| label
						== if mode == 2 {
							"Reconnect to refresh call"
						} else {
							"Call in progress"
						}));
					let mut sent = vec![];
					for pressed in [true, false] {
						let (_, commands) = frame(
							&ctx,
							&mut messaging,
							&mut state,
							width,
							vec![
								egui::Event::PointerMoved(join.center()),
								egui::Event::PointerButton {
									pos: join.center(),
									button: egui::PointerButton::Primary,
									pressed,
									modifiers: egui::Modifiers::NONE,
								},
							],
						);
						sent.extend(commands);
					}
					if mode == 0 {
						assert!(matches!(
							sent.as_slice(),
							[Command::Voice(client_core::voice::Command::Join {
								channel: Id(22),
								ring: false,
								..
							})]
						));
					} else {
						assert!(
							sent.is_empty(),
							"Demo, offline, voice-unavailable and busy states cannot join"
						);
					}
					state.apply_voice(client_core::voice::Event::Deleted { channel: Id(22) });
					let (text, _) = frame(&ctx, &mut messaging, &mut state, width, vec![]);
					assert!(
						!text
							.iter()
							.any(|(label, _)| label == "Join call" || label == "Call in progress")
					);
				}
			}
		}
	}

	#[test]
	fn guild_voice_requires_explicit_keyboard_join_and_demo_never_emits_media() {
		let mut state = test_support::demo_state();
		state.demo = false;
		assert!(matches!(
			state.select(Id(25)),
			Some(client_core::Command::History {
				channel: Id(25),
				..
			})
		));
		assert_eq!(state.selected, Some(Id(25)));
		assert!(state.voice.active.is_none());
		let mut messaging = MessagingUi {
			voice_available: true,
			..Default::default()
		};
		let context = egui::Context::default();
		let mut commands = vec![];
		context
			.run_ui(Default::default(), |ui| {
				messaging
					.call_button(ui, &mut state, Id(25), &mut commands)
					.request_focus();
			})
			.drop_without_applying_deltas();
		assert!(commands.is_empty());
		assert!(state.voice.active.is_none());
		let enter = egui::RawInput {
			events: vec![egui::Event::Key {
				key: egui::Key::Enter,
				physical_key: None,
				pressed: true,
				repeat: false,
				modifiers: egui::Modifiers::NONE,
			}],
			..Default::default()
		};
		context
			.run_ui(enter, |ui| {
				messaging.call_button(ui, &mut state, Id(25), &mut commands);
			})
			.drop_without_applying_deltas();
		assert!(matches!(
			commands.as_slice(),
			[Command::Voice(client_core::voice::Command::Join {
				channel: Id(25),
				ring: false,
				..
			})]
		));
		let call = state.voice.active.as_mut().unwrap();
		assert!(elapsed_label(call).is_none());
		call.connected_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(3663));
		call.phase = Phase::Waiting;
		assert_eq!(elapsed_label(call).as_deref(), Some("01:01:03"));
		call.connected_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(65));
		assert_eq!(elapsed_label(call).as_deref(), Some("1:05"));
		call.connected_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(3599));
		assert_eq!(elapsed_label(call).as_deref(), Some("59:59"));
		call.connected_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(3600));
		assert_eq!(elapsed_label(call).as_deref(), Some("01:00:00"));
		call.channel_started_at =
			Some(std::time::Instant::now() - std::time::Duration::from_secs(7540));
		assert_eq!(elapsed_label(call).as_deref(), Some("02:05:40"));
		call.phase = Phase::Failed;
		assert!(elapsed_label(call).is_none());
		state.demo = true;
		for width in [640.0, 1120.0] {
			let mut output = context.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(width, 480.0),
					)),
					..Default::default()
				},
				|ui| {
					assert!(
						messaging
							.show(ui, &mut state)
							.iter()
							.all(|c| !matches!(c, Command::Voice(_) | Command::History { .. }))
					);
				},
			);
			output.textures_delta.clear();
		}
		assert!(messaging.take_avatar_requests().is_empty());
		state.voice.active = None;
		assert!(messaging.call_unavailable(&state, Id(25)).is_some());
		state.demo = false;
		messaging.voice_available = false;
		assert!(
			messaging
				.call_unavailable(&state, Id(25))
				.unwrap()
				.contains("Voice is unavailable")
		);
	}

	/// Checks that the large-stream-preview tweak doubles the hover preview image.
	#[test]
	fn large_stream_preview_tweak_doubles_the_preview() {
		let mut state = test_support::demo_state();
		state.voice.roster = vec![RosterEntry {
			guild: Id(10),
			channel: Id(25),
			participant: client_core::voice::Participant {
				user: Id(2),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: true,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: None,
		}];
		// The image area: a tile of the preview's exact size.
		let preview = |large: bool| {
			let mut messaging = MessagingUi::default();
			if large {
				messaging
					.set_interface_tweaks([extensions::InterfaceTweak::LargeStreamPreview].into());
			}
			let ctx = egui::Context::default();
			ctx.memory_mut(|memory| memory.set_everything_is_visible(true));
			let mut sizes = Vec::new();
			for _ in 0..2 {
				let output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(1400.0, 900.0),
						)),
						..Default::default()
					},
					|ui| {
						crate::interface_tweaks::publish(ui.ctx(), &messaging.interface_tweaks);
						ui.set_width(190.0);
						messaging.voice_participant(ui, &state, &state.voice.roster[0]);
					},
				);
				sizes.clear();
				let mut stack: Vec<_> =
					output.shapes.iter().map(|clipped| &clipped.shape).collect();
				while let Some(shape) = stack.pop() {
					match shape {
						egui::Shape::Vec(shapes) => stack.extend(shapes),
						egui::Shape::Rect(rect) => sizes.push(rect.rect.size()),
						_ => {}
					}
				}
				output.drop_without_applying_deltas();
			}
			sizes
		};
		// The popup frame is the largest rectangle; media never upscales past its 512 px source.
		let frame = |sizes: &[egui::Vec2]| {
			sizes
				.iter()
				.copied()
				.max_by(|a, b| (a.x * a.y).total_cmp(&(b.x * b.y)))
				.unwrap()
		};
		let normal = preview(false);
		assert!(
			normal
				.iter()
				.any(|size| (*size - egui::vec2(300.0, 169.0)).length() < 2.0),
			"{normal:?}"
		);
		let large = preview(true);
		assert!(
			frame(&large).x > frame(&normal).x * 1.8,
			"{normal:?} -> {large:?}"
		);
		assert!(
			large
				.iter()
				.any(|size| size.x >= 511.0 && size.y >= 287.0 && size.y < 400.0),
			"preview image at full source size: {large:?}"
		);
	}

	#[test]
	fn streaming_roster_hover_requests_preview_without_delay() {
		let mut state = test_support::demo_state();
		state.voice.roster = vec![RosterEntry {
			guild: Id(10),
			channel: Id(25),
			participant: client_core::voice::Participant {
				user: Id(2),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: true,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: None,
		}];
		let mut messaging = MessagingUi::default();
		let ctx = egui::Context::default();
		fn render(
			ctx: &egui::Context,
			messaging: &mut MessagingUi,
			state: &State,
			pointer: egui::Pos2,
			time: f64,
		) {
			ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 420.0),
					)),
					events: vec![egui::Event::PointerMoved(pointer)],
					time: Some(time),
					..Default::default()
				},
				|ui| {
					ui.set_width(190.0);
					messaging.voice_participant(ui, state, &state.voice.roster[0]);
				},
			)
			.drop_without_applying_deltas();
		}
		// The first pass only establishes the pointer position.
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 17.0), 0.0);
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 17.0), 0.01);
		assert!(
			messaging.stream_preview_open.is_some(),
			"hovering the row opens the preview without waiting for a tooltip delay"
		);
		assert_eq!(
			messaging.stream_preview_request,
			Some((Id(10), Id(25), Id(2)))
		);
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 17.0), 0.02);
		assert_eq!(
			messaging.stream_preview_request.take(),
			Some((Id(10), Id(25), Id(2))),
			"An uninterrupted hover requests only once"
		);
		render(&ctx, &mut messaging, &state, egui::pos2(620.0, 400.0), 0.03);
		assert!(
			messaging.stream_preview_open.is_none(),
			"the preview must close once the pointer leaves the row"
		);
		assert!(
			messaging.stream_preview_hover.is_none(),
			"a closed preview must not claim the pointer is still over it"
		);
	}

	#[test]
	fn stream_preview_keeps_its_anchor_near_the_window_bottom() {
		let mut state = test_support::demo_state();
		state.voice.roster = vec![RosterEntry {
			guild: Id(10),
			channel: Id(25),
			participant: client_core::voice::Participant {
				user: Id(2),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: true,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: None,
		}];
		let mut messaging = MessagingUi::default();
		let ctx = egui::Context::default();
		fn render(
			ctx: &egui::Context,
			messaging: &mut MessagingUi,
			state: &State,
			pointer: egui::Pos2,
			time: f64,
		) {
			ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 400.0),
					)),
					events: vec![egui::Event::PointerMoved(pointer)],
					time: Some(time),
					..Default::default()
				},
				|ui| {
					ui.set_width(190.0);
					ui.add_space(300.0);
					messaging.voice_participant(ui, state, &state.voice.roster[0]);
				},
			)
			.drop_without_applying_deltas();
		}
		let pointer = egui::pos2(20.0, 317.0);
		let mut tops = Vec::new();
		for frame in 0..5 {
			render(
				&ctx,
				&mut messaging,
				&state,
				pointer,
				f64::from(frame) * 0.01,
			);
			tops.push(messaging.stream_preview_hover.map(|(_, rect)| rect.top()));
		}
		assert!(tops[1].is_some(), "hovering near the bottom opens the card");
		assert!(
			tops[1..].iter().all(|top| *top == tops[1]),
			"the card must not move after its first visible frame: {tops:?}"
		);
	}

	#[test]
	fn stream_preview_cards_stay_open_with_two_streamers_in_one_channel() {
		let participant = |user| RosterEntry {
			guild: Id(10),
			channel: Id(25),
			participant: client_core::voice::Participant {
				user,
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: true,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: None,
		};
		let mut state = test_support::demo_state();
		state.voice.roster = vec![participant(Id(2)), participant(Id(3))];
		let mut messaging = MessagingUi::default();
		let ctx = egui::Context::default();
		fn render(
			ctx: &egui::Context,
			messaging: &mut MessagingUi,
			state: &State,
			pointer: egui::Pos2,
			time: f64,
		) {
			ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 800.0),
					)),
					events: vec![egui::Event::PointerMoved(pointer)],
					time: Some(time),
					..Default::default()
				},
				|ui| {
					ui.set_width(190.0);
					ui.add_space(300.0);
					for entry in &state.voice.roster {
						messaging.voice_participant(ui, state, entry);
					}
				},
			)
			.drop_without_applying_deltas();
		}
		let first = (Id(10), Id(25), Id(2));
		let second = (Id(10), Id(25), Id(3));
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 317.0), 0.0);
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 317.0), 0.01);
		assert_eq!(
			messaging.stream_preview_hover.map(|(target, _)| target),
			Some(first),
			"the first card owns the hover after its row"
		);
		// Move into the first card without crossing the second row.
		render(&ctx, &mut messaging, &state, egui::pos2(210.0, 310.0), 0.02);
		assert_eq!(
			messaging.stream_preview_hover.map(|(target, _)| target),
			Some(first),
			"the second streaming row must not clear the open card's hover"
		);
		// Switching to the second row and then into its card still works.
		render(&ctx, &mut messaging, &state, egui::pos2(20.0, 351.0), 0.03);
		assert_eq!(
			messaging.stream_preview_hover.map(|(target, _)| target),
			Some(second)
		);
		render(&ctx, &mut messaging, &state, egui::pos2(210.0, 344.0), 0.04);
		assert_eq!(
			messaging.stream_preview_hover.map(|(target, _)| target),
			Some(second),
			"the second card stays open once the pointer enters it"
		);
	}

	#[test]
	fn live_stream_section_shows_only_this_devices_capturing_share_in_the_active_call() {
		let mut state = test_support::voice_demo_state();
		state.demo = false;
		let call = state.voice.active.as_ref().unwrap();
		let context = (state.generation, call.channel, call.request);
		let mut messaging = MessagingUi::default();
		messaging.screen.context = Some(context);
		messaging.screen.busy = true;
		messaging.screen.sharing = true;
		messaging.screen.started = Some(crate::screen::LiveShare {
			title: None,
			height: 720,
			fps: 60,
		});
		let ctx = egui::Context::default();
		let drawn = |messaging: &mut MessagingUi| {
			let mut shown = false;
			ctx.run_ui(egui::RawInput::default(), |ui| {
				shown = messaging.voice_stream_section(ui, &state);
			})
			.textures_delta
			.clear();
			shown
		};
		assert!(drawn(&mut messaging));
		// Capture has not produced a frame yet, e.g. the system picker is still open.
		messaging.screen.sharing = false;
		assert!(!drawn(&mut messaging));
		messaging.screen.sharing = true;
		// A share left over from an earlier call never labels this one.
		messaging.screen.context = Some((context.0, context.1, context.2 + 1));
		assert!(!drawn(&mut messaging));
		messaging.screen.context = Some(context);
		messaging.screen.busy = false;
		assert!(!drawn(&mut messaging));
	}

	#[test]
	fn stream_preview_watch_clears_rejected_and_completed_intents() {
		for phase in [Phase::Connected, Phase::Waiting] {
			for present in [false, true] {
				let mut state = test_support::voice_demo_state();
				// Watching from the sidebar while another conversation is open.
				state.selected = Some(Id(20));
				let call = state.voice.active.as_mut().unwrap();
				call.phase = phase;
				if !present {
					call.participants
						.retain(|participant| participant.user != Id(3));
				}
				let mut messaging = MessagingUi {
					stream_preview_watch: Some((Id(25), Id(3))),
					..Default::default()
				};
				let mut commands = vec![];
				messaging.apply_stream_preview_watch(&mut state, &mut commands);
				assert!(messaging.stream_preview_watch.is_none());
				assert_eq!(
					state.voice.active.as_ref().unwrap().watching,
					present.then_some(Id(3))
				);
				assert_eq!(
					state.selected,
					Some(if present { Id(25) } else { Id(20) }),
					"a successful watch opens its stage; a rejected one leaves navigation alone"
				);
				assert_eq!(
					messaging.voice_focus,
					present.then_some(StageFocus::Stream(Id(3)))
				);
				if !present {
					assert!(commands.is_empty());
					assert_eq!(
						state.status,
						"This stream is not available in the connected voice channel"
					);
				} else {
					state.status = "";
					state.selected = Some(Id(20));
					messaging.voice_focus = None;
					messaging.stream_preview_watch = Some((Id(25), Id(3)));
					messaging.apply_stream_preview_watch(&mut state, &mut commands);
					assert!(messaging.stream_preview_watch.is_none());
					assert!(state.status.is_empty());
					assert_eq!(state.selected, Some(Id(25)));
					assert_eq!(messaging.voice_focus, Some(StageFocus::Stream(Id(3))));
				}
			}
		}
	}

	#[test]
	fn viewing_an_incoming_call_never_answers_and_preview_cannot_call() {
		let mut state = State {
			demo: true,
			selected: Some(Id(1)),
			auth: AuthState::Authenticated,
			gateway_connected: true,
			channels: vec![model::Channel {
				user_limit: None,
				slowmode: 0,
				last_message: None,
				id: Id(1),
				guild: None,
				parent_id: None,
				position: 0,
				name: "Synthetic DM".into(),
				kind: 1,
				recipients: vec![model::User {
					id: Id(2),
					name: "Synthetic peer".into(),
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
			}],
			..Default::default()
		};
		state.voice.incoming = Some(Id(1));
		let mut messaging = MessagingUi {
			voice_available: true,
			..Default::default()
		};
		let context = egui::Context::default();
		let output = context.run_ui(Default::default(), |ui| {
			let commands = messaging.show(ui, &mut state);
			assert!(
				commands
					.iter()
					.all(|command| !matches!(command, Command::Voice(_)))
			);
		});
		output.drop_without_applying_deltas();
		assert!(state.voice.active.is_none());
		assert_eq!(state.voice.incoming, Some(Id(1)));
		assert!(messaging.call_unavailable(&state, Id(1)).is_some());
		state.demo = false;
		let output = context.run_ui(Default::default(), |ui| {
			let commands = messaging.show(ui, &mut state);
			assert!(
				commands
					.iter()
					.all(|command| !matches!(command, Command::Voice(_)))
			);
		});
		output.drop_without_applying_deltas();
		assert!(
			state.voice.active.is_none(),
			"Incoming calls require an explicit answer"
		);
		messaging.voice_available = false;
		assert!(
			messaging
				.call_unavailable(&state, Id(1))
				.unwrap()
				.contains("Voice is unavailable")
		);
		messaging.voice_available = true;
		assert!(messaging.call_unavailable(&state, Id(1)).is_none());
	}

	#[test]
	fn live_badge_expands_to_fit_multilingual_label() {
		let prev_lang = crate::i18n::current();
		crate::i18n::set_current(crate::i18n::Language::Spanish);
		let ctx = egui::Context::default();
		let text = crate::i18n::translate("voice-live-badge-live");
		let font_id = egui::FontId::new(9.0, design::medium_family(&ctx));
		let mut expected_width = 0.0;
		let output = ctx.run_ui(Default::default(), |ui| {
			let galley =
				ui.painter()
					.layout_no_wrap(text.clone(), font_id.clone(), egui::Color32::WHITE);
			expected_width = (galley.size().x + 8.0).max(32.0);
		});
		output.drop_without_applying_deltas();
		assert!(expected_width > 32.0);
		let mut badge_width = 0.0;
		let output = ctx.run_ui(Default::default(), |ui| {
			live_badge(ui);
			badge_width = ui.min_rect().width();
		});
		output.drop_without_applying_deltas();
		assert_eq!(badge_width, expected_width);
		crate::i18n::set_current(prev_lang);
	}

	#[test]
	fn inaccessible_voice_channels_use_a_lock_instead_of_the_speaker() {
		use model::permissions as p;
		let mut state = test_support::voice_demo_state();
		let channel = state.channel(Id(26)).unwrap().clone();
		// An unknown permission is not a denial: the speaker stays.
		let known = std::mem::take(&mut state.permissions);
		assert_eq!(state.permission(channel.id, p::CONNECT), None);
		assert!(!voice_channel_locked(&state, &channel));
		state.permissions = known;
		let guild = Id(10);
		let metadata = state.permissions.guilds.get_mut(&guild).unwrap();
		metadata.owner = Some(Id(99));
		metadata
			.roles
			.as_mut()
			.unwrap()
			.iter_mut()
			.find(|role| role.id == guild)
			.unwrap()
			.bits = p::VIEW_CHANNEL | p::CONNECT;
		state.permissions.channels.insert(
			channel.id,
			p::Channel {
				id: channel.id,
				guild,
				overwrites: Some(vec![]),
			},
		);
		state.permissions.clear_cache();
		assert!(!voice_channel_locked(&state, &channel));
		state
			.permissions
			.channels
			.get_mut(&channel.id)
			.unwrap()
			.overwrites = Some(vec![p::Overwrite {
			id: guild,
			kind: 0,
			allow: 0,
			deny: p::CONNECT,
		}]);
		state.permissions.clear_cache();
		assert!(voice_channel_locked(&state, &channel));
	}

	#[test]
	fn locked_voice_row_paints_the_lock_without_the_corner_badge() {
		use model::permissions as p;
		let mut state = test_support::voice_demo_state();
		let channel = state.channel(Id(26)).unwrap().clone();
		let guild = Id(10);
		let member = state.user.as_ref().unwrap().id;
		let metadata = state.permissions.guilds.get_mut(&guild).unwrap();
		metadata.owner = Some(Id(99));
		metadata
			.roles
			.as_mut()
			.unwrap()
			.iter_mut()
			.find(|role| role.id == guild)
			.unwrap()
			.bits = p::VIEW_CHANNEL | p::CONNECT;
		state.permissions.channels.insert(
			channel.id,
			p::Channel {
				id: channel.id,
				guild,
				overwrites: Some(vec![]),
			},
		);
		state.permissions.clear_cache();

		// Capture the atlas UV of each glyph by painting it on its own.
		let icon_uv = |icon: crate::icons::Icon| {
			let ctx = egui::Context::default();
			let output = ctx.run_ui(Default::default(), |ui| {
				crate::icons::paint(
					ui.painter(),
					icon,
					egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(20.0, 20.0)),
					egui::Color32::WHITE,
				);
			});
			let uv = output
				.shapes
				.iter()
				.find_map(|shape| match &shape.shape {
					egui::Shape::Mesh(mesh) => Some(mesh.vertices[0].uv),
					_ => None,
				})
				.expect("reference icon mesh");
			output.drop_without_applying_deltas();
			uv
		};
		let lock_uv = icon_uv(crate::icons::Icon::Lock);
		let speaker_uv = icon_uv(crate::icons::Icon::Speaker);
		// Both lock sizes share one atlas UV, so keep each mesh's bounds with it.
		let row_meshes = |state: &State| {
			let ctx = egui::Context::default();
			let mut view = MessagingUi::default();
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(280.0, 40.0),
					)),
					..Default::default()
				},
				|ui| {
					view.voice_channel_button(ui, state, &channel, false, false);
				},
			);
			let meshes: Vec<_> = output
				.shapes
				.iter()
				.filter_map(|shape| match &shape.shape {
					egui::Shape::Mesh(mesh) => Some((mesh.vertices[0].uv, mesh.calc_bounds())),
					_ => None,
				})
				.collect();
			output.drop_without_applying_deltas();
			meshes
		};

		let allowed = row_meshes(&state);
		let speaker = allowed
			.iter()
			.find(|(uv, _)| *uv == speaker_uv)
			.expect("allowed row keeps the speaker");
		assert!(
			!allowed.iter().any(|(uv, _)| *uv == lock_uv),
			"allowed row has no lock"
		);

		// Deny both to @everyone so the row qualifies for the corner badge, then give
		// this member VIEW_CHANNEL back so the row stays viewable but CONNECT stays denied.
		state
			.permissions
			.channels
			.get_mut(&channel.id)
			.unwrap()
			.overwrites = Some(vec![
			p::Overwrite {
				id: guild,
				kind: 0,
				allow: 0,
				deny: p::VIEW_CHANNEL | p::CONNECT,
			},
			p::Overwrite {
				id: member,
				kind: 1,
				allow: p::VIEW_CHANNEL,
				deny: 0,
			},
		]);
		state.permissions.clear_cache();
		let access = state.channel_access(channel.id);
		assert!(
			access.limited() && !access.hidden() && voice_channel_locked(&state, &channel),
			"the denied fixture must be limited, viewable and locked"
		);
		let denied = row_meshes(&state);
		let locks: Vec<_> = denied.iter().filter(|(uv, _)| *uv == lock_uv).collect();
		assert_eq!(
			locks.len(),
			1,
			"the corner lock is suppressed under the full lock"
		);
		assert!(
			!denied.iter().any(|(uv, _)| *uv == speaker_uv),
			"denied row drops the speaker"
		);
		let lock = locks[0].1;
		let size_gap = (lock.width() - speaker.1.width())
			.abs()
			.max((lock.height() - speaker.1.height()).abs());
		let center_gap = (lock.center().x - speaker.1.center().x)
			.abs()
			.max((lock.center().y - speaker.1.center().y).abs());
		assert!(
			size_gap < 1.0 && center_gap < 1.0,
			"the lock must fill the speaker slot: {lock:?} vs {:?}",
			speaker.1
		);
	}

	#[test]
	fn unjoined_voice_channel_shows_elapsed_time_when_visible_and_hides_when_empty() {
		fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
			match shape {
				egui::Shape::Text(text) => out.push(text.galley.job.text.clone()),
				egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, out)),
				_ => {}
			}
		}
		let mut state = test_support::voice_demo_state();
		state.voice.active = None;
		let channel = state.channel(Id(25)).unwrap().clone();
		let ctx = egui::Context::default();
		let mut view = MessagingUi::default();
		let render = |state: &State, view: &mut MessagingUi| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(280.0, 40.0),
					)),
					..Default::default()
				},
				|ui| {
					view.voice_channel_button(ui, state, &channel, false, false);
				},
			);
			let mut labels = Vec::new();
			output
				.shapes
				.iter()
				.for_each(|s| texts(&s.shape, &mut labels));
			output.drop_without_applying_deltas();
			labels
		};

		let labels = render(&state, &mut view);
		let expected = active_channel_elapsed(&state, Id(25)).expect("unjoined active timer");
		assert!(expected.starts_with("01:01:"));
		assert!(labels.iter().any(|text| text == &expected));

		state.voice.roster.retain(|entry| entry.channel != Id(25));
		assert!(active_channel_elapsed(&state, Id(25)).is_none());
		let empty_labels = render(&state, &mut view);
		assert!(!empty_labels.iter().any(|text| text == &expected));
	}

	#[test]
	fn resolve_viewer_prefers_roster_nick_then_member_recipient_friend_and_falls_back() {
		let mut state = State::default();
		let channel = Id(20);
		let guild = Id(10);
		let make_user = |id: u64, name: &str| model::User {
			kind: model::AccountKind::Human,
			webhook: false,
			id: Id(id),
			name: name.to_owned(),
			avatar: None,
			discriminator: 0,
			primary_guild: None,
			cosmetics: None,
		};
		let friend_user = make_user(4, "FriendName");
		let recipient_user = make_user(3, "RecipientName");
		let member_user = make_user(2, "MemberBase");
		let roster_user = make_user(1, "RosterBase");
		let other_guild_user = make_user(5, "OtherBase");

		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::UserAction(client_core::user_actions::Event::Relationships(
				Some(vec![]),
			)),
		});
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::UserAction(client_core::user_actions::Event::Friends(Some(
				vec![(friend_user.clone(), "FriendName".to_owned())],
			))),
		});
		state.channels.push(model::Channel {
			icon: None,
			last_message: None,
			id: Id(99),
			guild: None,
			parent_id: None,
			position: 0,
			name: "dm".to_owned(),
			kind: 1,
			recipients: vec![recipient_user.clone()],
			member_list_id: None,
			message_count: None,
			user_limit: None,
			slowmode: 0,
			tags: None,
		});
		state.members = Some(model::MemberList {
			guild: Some(guild),
			channel: Id(98),
			request: 0,
			start: 0,
			slots: vec![Some(model::MemberSlot::Person(model::Member {
				roles: vec![],
				user: member_user.clone(),
				nick: Some("ListNick".to_owned()),
				status: None,
				custom_status: None,
				activities: vec![],
				clients: model::ClientPlatforms::default(),
			}))],
			total: 1,
			lazy: false,
			freshness: model::Freshness::Fresh,
			groups: vec![],
			ranges: vec![],
		});
		state.voice.roster.push(client_core::voice::RosterEntry {
			guild,
			channel,
			participant: client_core::voice::Participant {
				user: Id(1),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: false,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: Some(client_core::voice::VoiceMember {
				user: roster_user.clone(),
				nick: Some("RosterNick".to_owned()),
			}),
		});
		state.voice.roster.push(client_core::voice::RosterEntry {
			guild: Id(20),
			channel: Id(21),
			participant: client_core::voice::Participant {
				user: Id(5),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: false,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: Some(client_core::voice::VoiceMember {
				user: other_guild_user.clone(),
				nick: Some("OtherGuildNick".to_owned()),
			}),
		});
		state
			.guild_nicknames
			.record(guild, Id(3), Some("CachedNick"));

		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(1))
				.0
				.map(|u| u.id),
			Some(roster_user.id)
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(1)).1,
			"RosterNick"
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(2))
				.0
				.map(|u| u.id),
			Some(member_user.id)
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(2)).1,
			"ListNick"
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(3))
				.0
				.map(|u| u.id),
			Some(recipient_user.id)
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(3)).1,
			"CachedNick"
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(4))
				.0
				.map(|u| u.id),
			Some(friend_user.id)
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(4)).1,
			"FriendName"
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(5))
				.0
				.map(|u| u.id),
			Some(other_guild_user.id)
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(5)).1,
			"OtherBase"
		);
		assert!(
			resolve_viewer(&state, channel, Some(guild), Id(999))
				.0
				.is_none()
		);
		assert_eq!(
			resolve_viewer(&state, channel, Some(guild), Id(999)).1,
			"Participant"
		);
	}

	#[test]
	fn stage_hide_own_camera_and_non_video_filter() {
		fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
			match shape {
				egui::Shape::Text(text) => out.push(text.galley.job.text.clone()),
				egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
				_ => {}
			}
		}
		let ctx = egui::Context::default();
		let mut state = test_support::demo_state();
		state.demo = false;
		let channel = Id(22);
		state.start_call(channel, false).unwrap();
		{
			let active = state.voice.active.as_mut().unwrap();
			active.camera = true;
			active.participants = vec![
				Participant {
					user: Id(1),
					muted: false,
					deafened: false,
					server_muted: false,
					server_deafened: false,
					video: true,
					streaming: false,
					suppressed: false,
					requesting_to_speak: false,
				},
				Participant {
					user: Id(999),
					muted: false,
					deafened: false,
					server_muted: false,
					server_deafened: false,
					video: false,
					streaming: false,
					suppressed: false,
					requesting_to_speak: false,
				},
			];
		}
		let mut messaging = MessagingUi::default();
		let image = egui::ColorImage::filled([2, 2], egui::Color32::WHITE);
		messaging.voice_camera_preview =
			Some(ctx.load_texture("own-cam-test", image, egui::TextureOptions::LINEAR));
		let entries = stage_participants(&state, channel);
		let own_tile = Tile::Participant(&entries[0]);
		let peer_tile = Tile::Participant(&entries[1]);
		assert!(messaging.tile_has_video(&state, channel, &own_tile));
		assert!(!messaging.tile_has_video(&state, channel, &peer_tile));

		let mut rendered_names = |hide_non_video: bool| {
			messaging.voice_hide_non_video_participants = hide_non_video;
			let mut output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(640.0, 480.0),
					)),
					..Default::default()
				},
				|ui| {
					messaging.participant_tiles(ui, &state, channel, &entries, false);
				},
			);
			output.textures_delta.clear();
			let mut names = Vec::new();
			for shape in output.shapes {
				collect_text(&shape.shape, &mut names);
			}
			names
		};
		assert!(rendered_names(false).iter().any(|t| t == "Participant"));
		assert!(!rendered_names(true).iter().any(|t| t == "Participant"));

		messaging.voice_hide_own_camera = true;
		assert!(!messaging.tile_has_video(&state, channel, &own_tile));
	}

	#[test]
	fn stage_message_previews_seed_cap_and_expire() {
		let mut state = test_support::demo_state();
		let channel = Id(22);
		state.selected = Some(channel);
		let template = state.timeline.iter().next().unwrap().clone();
		state.timeline.clear();
		let make_message = |id: u64, author_id: u64, content: &str| {
			let mut message = template.clone();
			message.id = Id(id);
			message.channel = channel;
			message.author.id = Id(author_id);
			message.author.name = format!("User {author_id}");
			message.content = content.to_owned();
			message
		};
		state
			.timeline
			.insert(make_message(10, 2, "existing message"), false, false)
			.unwrap();
		let mut previews = MessagePreviews::default();
		previews.update(&state, channel, true, 1.0);
		assert!(previews.items.is_empty());

		previews.update(&state, channel, true, 1.5);
		state
			.timeline
			.insert(make_message(11, 1, "own message"), false, false)
			.unwrap();
		for id in 12..=15 {
			state
				.timeline
				.insert(make_message(id, 2, &format!("msg {id}")), false, false)
				.unwrap();
		}
		previews.update(&state, channel, true, 2.0);
		assert_eq!(previews.items.len(), MAX_STAGE_MESSAGE_PREVIEWS);
		assert_eq!(previews.items[0].text, "msg 13");
		assert_eq!(previews.items[2].text, "msg 15");

		previews.update(&state, channel, true, 9.0);
		assert!(previews.items.is_empty());
	}

	#[test]
	fn voice_participant_camera_and_status_badges_never_overlap() {
		fn collect_shapes(
			shape: &egui::Shape,
			clip: egui::Rect,
			texts: &mut Vec<(String, egui::Rect)>,
			meshes: &mut Vec<(egui::Rect, egui::Color32)>,
		) {
			match shape {
				egui::Shape::Text(text) => texts.push((
					text.galley.job.text.clone(),
					text.galley
						.rect
						.translate(text.pos.to_vec2())
						.intersect(clip),
				)),
				egui::Shape::Mesh(mesh) => {
					if let Some(first) = mesh.vertices.first() {
						meshes.push((mesh.calc_bounds(), first.color));
					}
				}
				egui::Shape::Vec(shapes) => shapes
					.iter()
					.for_each(|s| collect_shapes(s, clip, texts, meshes)),
				_ => {}
			}
		}
		let mut state = test_support::voice_demo_state();
		state.voice.active.as_mut().unwrap().camera = true;
		assert!(
			shown_participant(&state, &state.voice.roster[0]).video,
			"local call camera should appear in sidebar before gateway echo"
		);

		let ctx = egui::Context::default();
		ctx.enable_accesskit();
		crate::design::apply(&ctx);
		let palette = crate::design::palette_for(&ctx);
		let mut messaging = MessagingUi::default();

		messaging.voice_speaking.push(Id(2));
		{
			let peer = &mut state.voice.roster[1].participant;
			peer.muted = false;
			peer.server_muted = false;
			peer.deafened = true;
			peer.server_deafened = true;
		}
		assert!(
			messaging.is_speaking(&state, Id(25), &state.voice.roster[1].participant),
			"server-deafened participant without mute can still speak"
		);
		{
			let peer = &mut state.voice.roster[1].participant;
			peer.muted = true;
			peer.server_deafened = false;
		}
		assert!(
			!messaging.is_speaking(&state, Id(25), &state.voice.roster[1].participant),
			"self-deafened participant is also muted and not speaking"
		);
		messaging.voice_speaking.clear();

		let render_badges = |messaging: &mut MessagingUi,
		                     state: &State,
		                     width: f32,
		                     known_labels: &[&'static str]| {
			let mut output: Option<egui::FullOutput> = None;
			for _ in 0..2 {
				let current = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(width, 80.0),
						)),
						..Default::default()
					},
					|ui| {
						ui.set_width(width);
						messaging.voice_participant(ui, state, &state.voice.roster[1]);
					},
				);
				if let Some(previous) = output.replace(current) {
					previous.drop_without_applying_deltas();
				}
			}
			let output = output.unwrap();
			let mut badges: Vec<(&'static str, egui::Rect)> = Vec::new();
			if let Some(update) = &output.platform_output.accesskit_update {
				for (_, node) in &update.nodes {
					let text = node.label().or_else(|| node.value());
					if let Some(label) =
						text.and_then(|t| known_labels.iter().copied().find(|k| *k == t))
						&& let Some(bounds) = node.bounds()
					{
						badges.push((
							label,
							egui::Rect::from_min_max(
								egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
								egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
							),
						));
					}
				}
			}
			badges.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
			let mut text_rects = Vec::new();
			let mut meshes = Vec::new();
			for clipped in &output.shapes {
				collect_shapes(
					&clipped.shape,
					clipped.clip_rect,
					&mut text_rects,
					&mut meshes,
				);
			}
			output.drop_without_applying_deltas();
			(badges, text_rects, meshes)
		};

		let known = [
			"Muted for you on this device",
			"Muted by server",
			"Microphone muted",
			"Deafened by server",
			"Deafened",
			"Camera on",
			"Live",
		];
		struct BadgeCase<'a> {
			name: &'static str,
			muted: bool,
			deafened: bool,
			server_muted: bool,
			server_deafened: bool,
			video: bool,
			streaming: bool,
			local_mute: bool,
			expected: &'a [(&'static str, Option<egui::Color32>)],
		}
		let mute_camera = [
			("Microphone muted", Some(palette.muted)),
			("Camera on", Some(palette.muted)),
		];
		let self_deafen_camera_stream = [
			("Microphone muted", Some(palette.muted)),
			("Deafened", Some(palette.muted)),
			("Camera on", Some(palette.muted)),
			("Live", None),
		];
		let server_deafen_only = [("Deafened by server", Some(palette.danger))];
		let server_muted_self_deafen = [
			("Muted by server", Some(palette.danger)),
			("Deafened", Some(palette.muted)),
		];
		let server_deafen_self_muted = [
			("Microphone muted", Some(palette.muted)),
			("Deafened by server", Some(palette.danger)),
		];
		let all_badges = [
			("Muted for you on this device", Some(palette.danger)),
			("Muted by server", Some(palette.danger)),
			("Deafened by server", Some(palette.danger)),
			("Camera on", Some(palette.muted)),
			("Live", None),
		];
		let cases = [
			BadgeCase {
				name: "mute + camera",
				muted: true,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: true,
				streaming: false,
				local_mute: false,
				expected: &mute_camera,
			},
			BadgeCase {
				name: "self-deafen + camera + stream",
				muted: true,
				deafened: true,
				server_muted: false,
				server_deafened: false,
				video: true,
				streaming: true,
				local_mute: false,
				expected: &self_deafen_camera_stream,
			},
			BadgeCase {
				name: "server-deafen only",
				muted: false,
				deafened: true,
				server_muted: false,
				server_deafened: true,
				video: false,
				streaming: false,
				local_mute: false,
				expected: &server_deafen_only,
			},
			BadgeCase {
				name: "server-muted + self-deafened",
				muted: true,
				deafened: true,
				server_muted: true,
				server_deafened: false,
				video: false,
				streaming: false,
				local_mute: false,
				expected: &server_muted_self_deafen,
			},
			BadgeCase {
				name: "server-deafened + self-muted",
				muted: true,
				deafened: true,
				server_muted: false,
				server_deafened: true,
				video: false,
				streaming: false,
				local_mute: false,
				expected: &server_deafen_self_muted,
			},
			BadgeCase {
				name: "local mute + server-muted + server-deafened + camera + stream",
				muted: true,
				deafened: true,
				server_muted: true,
				server_deafened: true,
				video: true,
				streaming: true,
				local_mute: true,
				expected: &all_badges,
			},
		];
		let row_width = 240.0;
		for case in cases {
			let participant = &mut state.voice.roster[1].participant;
			participant.muted = case.muted;
			participant.deafened = case.deafened;
			participant.server_muted = case.server_muted;
			participant.server_deafened = case.server_deafened;
			participant.video = case.video;
			participant.streaming = case.streaming;
			messaging.set_voice_user_locally_muted(Id(2), case.local_mute);
			let name = case.name;

			let (badges, text_rects, meshes) =
				render_badges(&mut messaging, &state, row_width, &known);
			let labels: Vec<_> = badges.iter().map(|(label, _)| *label).collect();
			let expected_labels: Vec<_> = case.expected.iter().map(|(label, _)| *label).collect();
			assert_eq!(labels, expected_labels, "{name}: {badges:?}");
			for ((label, rect), (_, expected_color)) in badges.iter().zip(case.expected.iter()) {
				if let Some(expected_color) = expected_color {
					let painted_color = meshes
						.iter()
						.find(|(mesh_rect, _)| {
							(mesh_rect.center() - rect.center()).length() < 2.0
								&& mesh_rect.width() <= 24.0
						})
						.map(|(_, color)| *color)
						.unwrap_or_else(|| panic!("{name}: missing icon mesh for {label}"));
					assert_eq!(
						painted_color, *expected_color,
						"{name}: wrong color for {label}"
					);
				}
			}
			assert!(
				badges.first().unwrap().1.left() >= 36.0,
				"{name}: leftmost badge overlapped avatar: {badges:?}"
			);
			assert!(
				badges.last().unwrap().1.right() <= row_width,
				"{name}: rightmost badge overflowed row: {badges:?}"
			);
			for pair in badges.windows(2) {
				assert!(
					pair[0].1.right() < pair[1].1.left(),
					"{name}: badges overlapped: {pair:?}"
				);
			}
			let leftmost_badge = badges.first().unwrap().1.left();
			let name_texts: Vec<_> = text_rects
				.iter()
				.filter(|(text, _)| text != "LIVE")
				.collect();
			assert!(!name_texts.is_empty(), "{name}: missing username text");
			for (text, rect) in name_texts {
				assert!(
					rect.right() <= leftmost_badge + 0.5,
					"{name}: text {text:?} ({rect:?}) overlapped badge at {leftmost_badge}"
				);
			}
		}

		let tight_width = 120.0;
		let (badges, text_rects, _) = render_badges(&mut messaging, &state, tight_width, &known);
		assert!(!badges.is_empty(), "tight row should keep trailing badges");
		assert!(badges.first().unwrap().1.left() >= 36.0, "{badges:?}");
		assert!(
			badges.last().unwrap().1.right() <= tight_width,
			"{badges:?}"
		);
		for pair in badges.windows(2) {
			assert!(
				pair[0].1.right() < pair[1].1.left(),
				"tight badges overlapped: {pair:?}"
			);
		}
		let leftmost_badge = badges.first().unwrap().1.left();
		for (text, rect) in text_rects.iter().filter(|(text, _)| text != "LIVE") {
			assert!(
				rect.right() <= leftmost_badge + 0.5,
				"tight text {text:?} ({rect:?}) overlapped badge at {leftmost_badge}"
			);
		}
	}
}
