//! Shared user actions; rendering only records intent, dispatched after borrowed rows finish.
use crate::design;
use crate::shortcuts::{Intent, ShortcutView};
use client_core::{Command, State};
use model::{Shortcut, User};

/// The conversation a user row belongs to. Plugin user actions receive it with the user, so
/// a row outside the open conversation never reports that conversation's IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
	/// A row inside the open conversation, such as a message author or a member.
	Open,
	/// A row for a specific conversation, such as a sidebar DM or a voice channel.
	Conversation(model::Id),
	/// A row with no conversation, such as the friends list or your own account panel.
	Nowhere,
}

impl Place {
	/// The row's conversation, with `Open` resolved to the selected one.
	fn channel(self, state: &State) -> Option<model::Id> {
		match self {
			Self::Open => state.selected,
			Self::Conversation(id) => Some(id),
			Self::Nowhere => None,
		}
	}
}

#[derive(Clone, PartialEq, Eq)]
pub enum Action {
	Note(User),
	Nickname(User),
	Mention(User),
	Message(User),
	StartCall(User),
	AddFriend(User),
	RemoveFriend(model::Id),
	AcceptFriend(model::Id),
	MarkRead(model::Id),
	CloseDm(model::Id),
	Block {
		user: model::Id,
		blocked: bool,
	},
	Ignore {
		user: model::Id,
		ignored: bool,
	},
	Mute {
		channel: model::Id,
		muted: bool,
	},
	MessageRequest {
		channel: model::Id,
		accept: bool,
	},
	SetRole {
		guild: model::Id,
		user: model::Id,
		role: model::Id,
		assigned: bool,
	},
	Shortcut(Intent),
	RemoveFromGroup {
		channel: model::Id,
		user: model::Id,
	},
	/// Opens the timeout, kick or ban confirmation for a server member.
	Moderate {
		guild: model::Id,
		user: User,
		kind: crate::moderation::Kind,
	},
	AppCommand {
		command_id: model::Id,
		target_user: model::Id,
	},
}
impl std::fmt::Debug for Action {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str("User menu action")
	}
}

pub(super) fn prepare(action: Action, state: &mut State) -> Option<Command> {
	match action {
		Action::Note(_)
		| Action::Nickname(_)
		| Action::Shortcut(_)
		| Action::Mention(_)
		| Action::Message(_)
		| Action::StartCall(_)
		| Action::Moderate { .. }
		| Action::AppCommand { .. } => None,
		Action::AddFriend(user) => state.add_profile_friend(user.id),
		Action::RemoveFriend(user) => state.remove_friend(user),
		Action::AcceptFriend(user) => state.resolve_friend_request(user, true),
		Action::MarkRead(channel) => state.prepare_mark_channel_read(channel),
		Action::CloseDm(channel) => state.close_dm(channel),
		Action::RemoveFromGroup { channel, user } => state.remove_group_recipient(channel, user),
		Action::Block { user, blocked } => state.set_user_blocked(user, blocked),
		Action::Ignore { user, ignored } => state.set_user_ignored(user, ignored),
		Action::Mute { channel, muted } => state.set_dm_muted(channel, muted),
		Action::MessageRequest { channel, accept } => {
			state.resolve_message_request(channel, accept)
		}
		Action::SetRole {
			guild,
			user,
			role,
			assigned,
		} => state.request_server_admin(
			guild,
			model::server_admin::Action::SetRole {
				user,
				role,
				assigned,
			},
		),
	}
}

pub(super) fn popup(response: &egui::Response, id: egui::Id) -> egui::Popup<'_> {
	let keyboard = response.has_focus()
		&& response
			.ctx
			.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
	let passive = !response.sense.senses_click();
	let pointer_opened = if passive {
		response.container_secondary_clicked()
	} else {
		response.secondary_clicked()
	};
	let mut popup = if passive {
		egui::Popup::menu(response)
			.open_memory(if pointer_opened {
				Some(egui::SetOpenCommand::Bool(true))
			} else if response.container_clicked() {
				Some(egui::SetOpenCommand::Bool(false))
			} else {
				None
			})
			.at_pointer_fixed()
	} else {
		egui::Popup::context_menu(response)
	}
	.id(id);
	if keyboard {
		popup = popup
			.open_memory(Some(egui::SetOpenCommand::Bool(true)))
			.at_position(response.rect.right_bottom());
	} else if !pointer_opened && egui::Popup::position_of_id(&response.ctx, id).is_none() {
		// Keyboard-opened menus have no remembered pointer position.
		popup = popup.at_position(response.rect.right_bottom());
	}
	popup
}

/// Opens a user's context menu from `response`; `place` is the conversation of that row.
pub(super) fn show(
	response: &egui::Response,
	state: &State,
	user: &User,
	place: Place,
	profile: &mut crate::profiles::ProfileSession,
	action: &mut Option<Action>,
) {
	show_with_pin(response, state, user, place, profile, action, None);
}

/// `view` is `Some` only where the row is a direct message, so Pin DM stays off member lists.
pub(super) fn show_with_pin(
	response: &egui::Response,
	state: &State,
	user: &User,
	place: Place,
	profile: &mut crate::profiles::ProfileSession,
	action: &mut Option<Action>,
	view: Option<ShortcutView<'_>>,
) {
	crate::context_menu::style_popup(
		popup(response, egui::Popup::default_response_id(response)),
		&response.ctx,
	)
	.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
	.show(|ui| contents(ui, state, user, place, profile, action, view));
}

const VOICE_AVAILABLE: &str = "user-menu-voice-available";

/// Publishes this frame's voice availability so every menu caller reflects it without threading it.
pub(super) fn set_voice_available(ctx: &egui::Context, available: bool) {
	ctx.data_mut(|data| data.insert_temp(egui::Id::unique(VOICE_AVAILABLE), available));
}

fn voice_available(ui: &egui::Ui) -> bool {
	ui.data(|data| data.get_temp::<bool>(egui::Id::unique(VOICE_AVAILABLE))) == Some(true)
}

pub(crate) struct VoiceContext {
	pub(crate) guild: model::Id,
	pub(crate) channel: model::Id,
	pub(crate) participant: client_core::voice::Participant,
	pub(crate) is_self: bool,
	pub(crate) inactive_dm_recipient: Option<(bool, bool)>,
	pub(crate) can_watch_stream: bool,
	pub(crate) local_muted: bool,
	pub(crate) volume: u16,
	pub(crate) self_audio: Option<(bool, bool)>,
}

#[derive(Default)]
pub(crate) struct VoiceMenuOutcome {
	pub(crate) ring_toggle: Option<bool>,
	pub(crate) watch_stream: bool,
	pub(crate) local_mute: Option<bool>,
	pub(crate) volume: Option<u16>,
	pub(crate) self_toggle_deafen: Option<bool>,
	pub(crate) moderation: Option<(
		model::Id,
		model::Id,
		model::Id,
		model::server_admin::VoiceChange,
	)>,
}

/// Fills a user's context menu, including plugin user actions for non-webhook users. On a
/// one-to-one DM row, plugin channel actions for that DM are offered alongside them.
pub(super) fn contents(
	ui: &mut egui::Ui,
	state: &State,
	user: &User,
	place: Place,
	profile: &mut crate::profiles::ProfileSession,
	action: &mut Option<Action>,
	view: Option<ShortcutView<'_>>,
) {
	contents_with_voice(ui, state, user, place, profile, action, view, None, None);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn contents_with_voice(
	ui: &mut egui::Ui,
	state: &State,
	user: &User,
	place: Place,
	profile: &mut crate::profiles::ProfileSession,
	action: &mut Option<Action>,
	view: Option<ShortcutView<'_>>,
	voice: Option<&VoiceContext>,
	mut voice_outcome: Option<&mut VoiceMenuOutcome>,
) {
	use crate::context_menu::{self, Leading};
	use crate::icons::Icon;
	use model::server_admin::VoiceChange;

	crate::design::fade_popout(ui);
	context_menu::scroll_body(ui, 212.0, |ui| {
		let colors = crate::design::palette(ui);
		let channel = place.channel(state).and_then(|id| state.channel(id));
		let is_self = state.user.as_ref().is_some_and(|own| own.id == user.id);
		let mut has_section = false;

		if let Some(v) = voice {
			if let Some((stop, ring_enabled)) = v.inactive_dm_recipient {
				let label = crate::i18n::translate(if stop {
					"voice-recipient-stop-ringing"
				} else {
					"voice-recipient-ring"
				});
				let clicked = ui
					.add_enabled_ui(ring_enabled, |ui| {
						context_menu::action(ui, Leading::Icon(Icon::Phone), &label, false)
					})
					.inner
					.clicked();
				if ring_enabled && clicked {
					if let Some(out) = voice_outcome.as_deref_mut() {
						out.ring_toggle = Some(stop);
					}
					ui.close();
				}
				has_section = true;
			} else if v.can_watch_stream {
				if context_menu::action(
					ui,
					Leading::Icon(Icon::ScreenShare),
					&crate::i18n::translate_if_key("Watch Stream"),
					false,
				)
				.clicked()
				{
					if let Some(out) = voice_outcome.as_deref_mut() {
						out.watch_stream = true;
					}
					ui.close();
				}
				has_section = true;
			}
		}

		if let Place::Conversation(_) = place
			&& let Some(dm) = channel.filter(|c| c.guild.is_none() && c.kind == 1)
		{
			if has_section {
				context_menu::separator(ui);
			}
			let can_mark = state.can_mark_channel_read(dm.id);
			let clicked = ui
				.add_enabled_ui(can_mark, |ui| {
					context_menu::action(
						ui,
						Leading::None,
						&crate::i18n::translate("channel-menu-context-mark-as-read"),
						false,
					)
				})
				.inner
				.clicked();
			if can_mark && clicked {
				*action = Some(Action::MarkRead(dm.id));
				ui.close();
			}
			has_section = true;
		}

		let dm = state.channels.iter().find(|c| {
			c.guild.is_none() && c.kind == 1 && c.recipients.iter().any(|u| u.id == user.id)
		});
		let enabled = !state.user_action_pending()
			&& (state.demo
				|| (state.gateway_connected
					&& state.auth == client_core::auth::AuthState::Authenticated));
		let reachable = user.id.0 != 0
			&& !is_self
			&& state.user.is_some()
			&& state.user_blocked(user.id) == Some(false);

		if has_section {
			context_menu::separator(ui);
		}
		if context_menu::action(
			ui,
			Leading::None,
			&crate::i18n::translate("user-menu-contents-profile"),
			false,
		)
		.clicked()
		{
			profile.command_open(user.clone());
			ui.close();
		}
		if !user.webhook {
			if context_menu::action(
				ui,
				Leading::None,
				&crate::i18n::translate("profiles-view-full-profile"),
				false,
			)
			.clicked()
			{
				profile.open_full(user.clone());
				ui.close();
			}
			if state
				.selected
				.is_some_and(|id| state.channel(id).is_some_and(|c| c.supports_text()))
				&& context_menu::action(
					ui,
					Leading::None,
					&crate::i18n::translate("user-menu-contents-mention"),
					false,
				)
				.clicked()
			{
				*action = Some(Action::Mention(user.clone()));
				ui.close();
			}
			let username = crate::profiles::known_username(state, user.id);
			let copy_user = ui
				.add_enabled_ui(username.is_some(), |ui| {
					context_menu::action(
						ui,
						Leading::None,
						&crate::i18n::translate("profiles-copy-username"),
						false,
					)
				})
				.inner
				.on_disabled_hover_text(crate::i18n::translate("profiles-username-unavailable"));
			if copy_user.clicked()
				&& let Some(username) = username
			{
				design::copy_text(ui.ctx(), username, "Copied username");
				ui.close();
			}
		}
		if !user.webhook && !is_self {
			let can_dm = state.can_open_user_dm(user);
			let msg_clicked = ui
				.add_enabled_ui(can_dm, |ui| {
					context_menu::action(
						ui,
						Leading::None,
						&crate::i18n::translate("friends-message"),
						false,
					)
				})
				.inner
				.clicked();
			if can_dm && msg_clicked {
				*action = Some(Action::Message(user.clone()));
				ui.close();
			}
			let can_call = can_dm
				&& enabled
				&& !state.demo
				&& voice_available(ui)
				&& state
					.voice
					.active
					.as_ref()
					.is_none_or(|call| dm.is_none_or(|channel| call.channel != channel.id))
				&& dm.is_none_or(|channel| state.can_call(channel.id));
			let call_clicked = ui
				.add_enabled_ui(can_call, |ui| {
					context_menu::action(
						ui,
						Leading::None,
						&crate::i18n::translate("user-menu-contents-start-a-call"),
						false,
					)
				})
				.inner
				.clicked();
			if can_call && call_clicked {
				*action = Some(Action::StartCall(user.clone()));
				ui.close();
			}
			if user.kind == model::AccountKind::Human && state.friend(user.id).is_none() {
				let request = state
					.pending_friends()
					.find(|(person, _, _)| person.id == user.id);
				let (label, friend_action) = if let Some((_, _, incoming)) = request {
					if *incoming {
						(
							"profiles-friend-action-accept",
							Some(Action::AcceptFriend(user.id)),
						)
					} else {
						("profiles-friend-action-sent", None)
					}
				} else if !state.friends_known() || !state.friend_requests_known() {
					("profiles-friend-action-loading", None)
				} else {
					("friends-add", Some(Action::AddFriend(user.clone())))
				};
				let friend_enabled = enabled
					&& reachable
					&& state.friends_known()
					&& state.friend_requests_known()
					&& friend_action.is_some();
				let clicked = ui
					.add_enabled_ui(friend_enabled, |ui| {
						context_menu::action(
							ui,
							Leading::None,
							&crate::i18n::translate(label),
							false,
						)
					})
					.inner
					.clicked();
				if friend_enabled && clicked {
					*action = friend_action;
					ui.close();
				}
			}
			let note_clicked = ui
				.add_enabled_ui(enabled, |ui| {
					context_menu::action_with_subtitle(
						ui,
						Leading::None,
						&crate::i18n::translate("user-menu-contents-add-note"),
						Some(&crate::i18n::translate("profiles-show-note-only-you")),
						false,
					)
				})
				.inner
				.clicked();
			if enabled && note_clicked {
				*action = Some(Action::Note(user.clone()));
				ui.close();
			}
			let can_nick = enabled && state.friends().any(|friend| friend.id == user.id);
			let nick_label = if state.friend_nickname(user.id).is_some() {
				crate::i18n::translate("user-menu-contents-edit-friend-nickname")
			} else {
				crate::i18n::translate("user-menu-contents-add-friend-nickname")
			};
			let nick_resp = ui
				.add_enabled_ui(can_nick, |ui| {
					context_menu::action(ui, Leading::None, &nick_label, false)
				})
				.inner
				.on_disabled_hover_text(crate::i18n::translate(
					"user-menu-contents-private-nicknames-are-available-for-confirmed-friends",
				));
			if can_nick && nick_resp.clicked() {
				*action = Some(Action::Nickname(user.clone()));
				ui.close();
			}
		}

		if let Some(v) = voice {
			if !v.is_self && v.inactive_dm_recipient.is_none() {
				context_menu::separator(ui);
				egui::Frame::new()
					.inner_margin(egui::Margin::symmetric(8, 4))
					.show(ui, |ui| {
						ui.spacing_mut().item_spacing.y = 4.0;
						let mut vol = v.volume;
						let header = ui.horizontal(|ui| {
							let label = ui.label(
								egui::RichText::new(crate::i18n::translate(
									"voice-voice-participant-menu-user-volume",
								))
								.size(12.5)
								.color(colors.muted),
							);
							if vol != 100 {
								ui.with_layout(
									egui::Layout::right_to_left(egui::Align::Center),
									|ui| {
										if ui
											.add(
												egui::Button::new(
													egui::RichText::new(crate::i18n::translate(
														"design-save-bar-reset",
													))
													.size(12.0)
													.color(colors.accent),
												)
												.frame(false),
											)
											.on_hover_cursor(egui::CursorIcon::PointingHand)
											.clicked()
											&& let Some(out) = voice_outcome.as_deref_mut()
										{
											out.volume = Some(100);
										}
									},
								);
							}
							label
						});
						if crate::design::slider(ui, &mut vol, 0..=200, "%")
							.labelled_by(header.inner.id)
							.changed()
							&& let Some(out) = voice_outcome.as_deref_mut()
						{
							out.volume = Some(vol);
						}
					});
				context_menu::separator(ui);
				if context_menu::checkbox(
					ui,
					&crate::i18n::translate("voice-voice-participant-menu-mute"),
					v.local_muted,
					false,
				)
				.on_hover_text(crate::i18n::translate(
					"voice-voice-participant-menu-silence-this-person-on-this-device-only-nobody-else-is",
				))
				.clicked()
					&& let Some(out) = voice_outcome.as_deref_mut()
				{
					out.local_mute = Some(!v.local_muted);
				}
			} else if v.is_self
				&& let Some((self_muted, self_deafened)) = v.self_audio
			{
				context_menu::separator(ui);
				if context_menu::checkbox(
					ui,
					&crate::i18n::translate("voice-mute-toggle-mute"),
					self_muted,
					false,
				)
				.clicked()
					&& let Some(out) = voice_outcome.as_deref_mut()
				{
					out.self_toggle_deafen = Some(false);
				}
				if context_menu::checkbox(
					ui,
					&crate::i18n::translate("voice-mute-toggle-deafen"),
					self_deafened,
					false,
				)
				.clicked()
					&& let Some(out) = voice_outcome.as_deref_mut()
				{
					out.self_toggle_deafen = Some(true);
				}
			}
		}

		if user.webhook {
			return;
		}

		let role_guild = voice.map(|v| v.guild).or_else(|| {
			state
				.selected
				.and_then(|id| state.channel(id).and_then(|channel| channel.guild))
		});
		let has_roles =
			role_guild.is_some_and(|guild| !state.member_menu_roles(guild, user.id).is_empty());
		let apps = if !is_self {
			place
				.channel(state)
				.map(|ch| state.context_commands(ch, 2))
				.unwrap_or_default()
		} else {
			Vec::new()
		};
		let mut ext_targets = vec![extensions::MenuTarget::User {
			user_id: user.id.to_string(),
			guild_id: channel.and_then(|c| c.guild).map(|g| g.to_string()),
			channel_id: channel.map(|c| c.id.to_string()),
		}];
		if let Place::Conversation(_) = place
			&& let Some(dm) = channel.filter(|c| c.guild.is_none() && c.kind == 1)
		{
			ext_targets.push(extensions::MenuTarget::Channel {
				channel_id: dm.id.to_string(),
				guild_id: None,
			});
		}
		let has_ext = crate::extensions_ui::has_context_targets(ui.ctx(), &ext_targets);
		if has_roles || !apps.is_empty() || has_ext {
			context_menu::separator(ui);
			if let Some(guild) = role_guild {
				roles_menu(ui, state, guild, user.id, action);
			}
			if !apps.is_empty() {
				context_menu::submenu(ui, Leading::None, "Apps", |ui| {
					ui.set_min_width(170.0);
					for command in &apps {
						let label = if command.application_name.is_empty() {
							command.name.clone()
						} else {
							format!("{} · {}", command.name, command.application_name)
						};
						let clicked = ui
							.add_enabled_ui(enabled, |ui| {
								context_menu::action(ui, Leading::None, &label, false)
							})
							.inner
							.clicked();
						if enabled && clicked {
							*action = Some(Action::AppCommand {
								command_id: command.id,
								target_user: user.id,
							});
							ui.close();
						}
					}
				});
			}
			crate::extensions_ui::context_menu_targets_inline(ui, &ext_targets);
		}

		if !is_self {
			if !voice.is_some_and(|v| v.guild.0 != 0) {
				if let Some(dm) = dm {
					context_menu::separator(ui);
					if let Some(view) = view {
						let pinned = view.contains(Shortcut::Pinned, dm.id);
						let pin_label = if pinned {
							crate::i18n::translate("user-menu-contents-unpin-dm")
						} else {
							crate::i18n::translate("user-menu-contents-pin-dm")
						};
						let clicked = ui
							.add_enabled_ui(view.available(), |ui| {
								context_menu::action(ui, Leading::None, &pin_label, false)
							})
							.inner
							.on_hover_text(crate::i18n::translate(
								"user-menu-contents-pinned-direct-messages-are-saved-on-this-device",
							))
							.clicked();
						if view.available() && clicked {
							*action = Some(Action::Shortcut(view.toggle(Shortcut::Pinned, dm.id)));
							ui.close();
						}
					}
					let muted = state.dm_muted(dm.id) == Some(true);
					let mute_label = if muted {
						crate::i18n::translate("user-menu-contents-unmute-conversation")
					} else {
						crate::i18n::translate("user-menu-contents-mute-conversation")
					};
					let mute_clicked = ui
						.add_enabled_ui(enabled, |ui| {
							context_menu::action(ui, Leading::None, &mute_label, false)
						})
						.inner
						.on_hover_text(crate::i18n::translate(
							"user-menu-contents-mute-this-direct-message-s-notifications-until-you-unmute-it",
						))
						.clicked();
					if enabled && mute_clicked {
						*action = Some(Action::Mute {
							channel: dm.id,
							muted: !muted,
						});
						ui.close();
					}
					let close_clicked = ui
						.add_enabled_ui(enabled, |ui| {
							context_menu::action(
								ui,
								Leading::None,
								&crate::i18n::translate("user-menu-contents-close-dm"),
								false,
							)
						})
						.inner
						.on_hover_text(crate::i18n::translate(
							"user-menu-contents-remove-this-conversation-from-your-dm-list-messages-are-kept",
						))
						.clicked();
					if enabled && close_clicked {
						*action = Some(Action::CloseDm(dm.id));
						ui.close();
					}
				} else if voice.is_none() {
					context_menu::separator(ui);
					ui.add_enabled_ui(false, |ui| {
						context_menu::action(
							ui,
							Leading::None,
							&crate::i18n::translate("user-menu-contents-mute-conversation"),
							false,
						)
					})
					.inner
					.on_disabled_hover_text(crate::i18n::translate(
						"user-menu-contents-no-open-direct-message-with-this-user",
					));
				}
			}

			context_menu::separator(ui);
			if user.kind == model::AccountKind::Human && state.friend(user.id).is_some() {
				let rm_enabled = enabled && reachable;
				let clicked = ui
					.add_enabled_ui(rm_enabled, |ui| {
						context_menu::action(
							ui,
							Leading::None,
							&crate::i18n::translate("profiles-more-menu-remove-friend"),
							false,
						)
					})
					.inner
					.clicked();
				if rm_enabled && clicked {
					*action = Some(Action::RemoveFriend(user.id));
					ui.close();
				}
			}
			let ignored = state.user_ignored(user.id);
			let ignore_enabled =
				enabled && ignored.is_some() && state.user_blocked(user.id) == Some(false);
			let ignore_label = if ignored == Some(true) {
				"profiles-unignore"
			} else {
				"profiles-ignore"
			};
			let ignore_clicked = ui
				.add_enabled_ui(ignore_enabled, |ui| {
					context_menu::action(
						ui,
						Leading::None,
						&crate::i18n::translate(ignore_label),
						false,
					)
				})
				.inner
				.on_hover_text(crate::i18n::translate("profiles-ignore-hint"))
				.clicked();
			if ignore_enabled && ignore_clicked {
				*action = Some(Action::Ignore {
					user: user.id,
					ignored: ignored != Some(true),
				});
				ui.close();
			}
			let blocked = state.user_blocked(user.id) == Some(true);
			let block_label = crate::i18n::translate_if_key(if blocked {
				"user-menu-contents-unblock"
			} else {
				"user-menu-contents-block"
			});
			let block_clicked = ui
				.add_enabled_ui(enabled, |ui| {
					context_menu::action(ui, Leading::None, &block_label, true)
				})
				.inner
				.clicked();
			if enabled && block_clicked {
				*action = Some(Action::Block {
					user: user.id,
					blocked: !blocked,
				});
				ui.close();
			}
			if context_menu::action(
				ui,
				Leading::None,
				&crate::i18n::translate("profiles-report-user-profile"),
				true,
			)
			.on_hover_text(crate::i18n::translate("profiles-report-hint"))
			.clicked()
			{
				design::copy_text(ui.ctx(), user.id.to_string(), "Copied user ID");
				ui.ctx()
					.open_url(egui::OpenUrl::new_tab(crate::profiles::REPORT_URL));
				ui.close();
			}
			if let Some(group) = place
				.channel(state)
				.filter(|id| state.selected == Some(*id))
				.and_then(|id| state.channel(id))
				.filter(|group| {
					group.guild.is_none()
						&& group.kind == 3
						&& group.recipients.iter().any(|member| member.id == user.id)
				})
				&& ui
					.add_enabled_ui(enabled && !state.group_action_pending(), |ui| {
						context_menu::action(
							ui,
							Leading::None,
							&crate::i18n::translate("user-menu-contents-remove-from-group"),
							true,
						)
					})
					.inner
					.clicked()
			{
				*action = Some(Action::RemoveFromGroup {
					channel: group.id,
					user: user.id,
				});
				ui.close();
			}
		}

		let voice_mod = voice.and_then(|v| {
			let server_muted = v.participant.server_muted;
			let server_deafened = v.participant.server_deafened;
			let can_mute = state.can_moderate_voice(
				v.guild,
				v.channel,
				v.participant.user,
				VoiceChange::Mute(!server_muted),
			);
			let can_deafen = state.can_moderate_voice(
				v.guild,
				v.channel,
				v.participant.user,
				VoiceChange::Deafen(!server_deafened),
			);
			let can_move = state.can_moderate_voice(
				v.guild,
				v.channel,
				v.participant.user,
				VoiceChange::Move(None),
			);
			(can_mute || can_deafen || can_move).then_some((v, can_mute, can_deafen, can_move))
		});
		// The row's own server: a DM or friends row never moderates in the selected server.
		let member_mod = if !is_self {
			place
				.channel(state)
				.and_then(|id| state.channel(id).and_then(|channel| channel.guild))
				.and_then(|guild| {
					let kinds = moderation_kinds(state, guild, user);
					(!kinds.is_empty()).then_some((guild, kinds))
				})
		} else {
			None
		};
		if voice_mod.is_some() || member_mod.is_some() {
			context_menu::separator(ui);
			if let Some((v, can_mute, can_deafen, can_move)) = voice_mod {
				let admin_enabled = !state.server_admin.pending
					&& (state.demo
						|| (state.gateway_connected
							&& state.auth == client_core::auth::AuthState::Authenticated));
				ui.add_enabled_ui(admin_enabled, |ui| {
					if can_mute
						&& context_menu::checkbox(
							ui,
							&crate::i18n::translate("voice-server-mute"),
							v.participant.server_muted,
							true,
						)
						.clicked()
					{
						if let Some(out) = voice_outcome.as_deref_mut() {
							out.moderation = Some((
								v.guild,
								v.channel,
								v.participant.user,
								VoiceChange::Mute(!v.participant.server_muted),
							));
						}
						ui.close();
					}
					if can_deafen
						&& context_menu::checkbox(
							ui,
							&crate::i18n::translate_if_key("Server deafen"),
							v.participant.server_deafened,
							true,
						)
						.clicked()
					{
						if let Some(out) = voice_outcome.as_deref_mut() {
							out.moderation = Some((
								v.guild,
								v.channel,
								v.participant.user,
								VoiceChange::Deafen(!v.participant.server_deafened),
							));
						}
						ui.close();
					}
					if can_move {
						context_menu::submenu(
							ui,
							Leading::None,
							&crate::i18n::translate("voice-move-to"),
							|ui| {
								ui.set_min_width(170.0);
								egui::ScrollArea::vertical()
									.max_height(240.0)
									.show(ui, |ui| {
										for target in state.channels.iter().filter(|target| {
											target.guild == Some(v.guild)
												&& target.kind == 2
												&& target.id != v.channel
										}) {
											let change = VoiceChange::Move(Some(target.id));
											if state.can_view(target.id)
												&& state.permission(
													target.id,
													model::permissions::CONNECT,
												) == Some(true)
												&& context_menu::action(
													ui,
													Leading::None,
													&target.name,
													false,
												)
												.clicked()
											{
												if let Some(out) = voice_outcome.as_deref_mut() {
													out.moderation = Some((
														v.guild,
														v.channel,
														v.participant.user,
														change,
													));
												}
												ui.close();
											}
										}
									});
							},
						);
						if context_menu::action(
							ui,
							Leading::None,
							&crate::i18n::translate("voice-disconnect-member"),
							true,
						)
						.clicked()
						{
							if let Some(out) = voice_outcome {
								out.moderation = Some((
									v.guild,
									v.channel,
									v.participant.user,
									VoiceChange::Move(None),
								));
							}
							ui.close();
						}
					}
				});
			}
			if let Some((guild, kinds)) = member_mod {
				for kind in kinds {
					let label =
						crate::i18n::translate_args(kind.menu_key(), &[("name", &user.name)]);
					if context_menu::action(ui, Leading::None, &label, true).clicked() {
						*action = Some(Action::Moderate {
							guild,
							user: user.clone(),
							kind,
						});
						ui.close();
					}
				}
			}
		}

		context_menu::separator(ui);
		if context_menu::action(
			ui,
			Leading::IdBadge,
			&crate::i18n::translate("server-admin-member-menu-copy-user-id"),
			false,
		)
		.clicked()
		{
			design::copy_text(ui.ctx(), user.id.to_string(), "Copied user ID");
			ui.close();
		}
	});
}

fn moderation_kinds(state: &State, guild: model::Id, user: &User) -> Vec<crate::moderation::Kind> {
	use crate::moderation::Kind;
	[Kind::Timeout, Kind::Kick, Kind::Ban]
		.into_iter()
		.filter(|kind| state.server_admin_action_allowed(guild, &kind.action(user.id, 0, None)))
		.collect()
}

/// Toggles assignable server roles on a member shown in the selected channel's live list.
fn roles_menu(
	ui: &mut egui::Ui,
	state: &State,
	guild: model::Id,
	user: model::Id,
	action: &mut Option<Action>,
) {
	let roles = state.member_menu_roles(guild, user);
	if roles.is_empty() {
		return;
	}
	let enabled = !state.server_admin.pending
		&& !state.server_settings.saving
		&& (state.demo
			|| (state.gateway_connected
				&& state.auth == client_core::auth::AuthState::Authenticated));
	let colors = crate::design::palette(ui);
	crate::context_menu::submenu(
		ui,
		crate::context_menu::Leading::None,
		&crate::i18n::translate("user-menu-contents-roles"),
		|ui| {
			ui.set_min_width(180.0);
			egui::ScrollArea::vertical()
				.max_height(320.0)
				.show(ui, |ui| {
					ui.spacing_mut().item_spacing.y = 2.0;
					for (role, assigned) in roles {
						let color = if role.color != 0 {
							crate::design::role_name_color(role.color, colors.raised, colors.text)
						} else {
							colors.text_strong
						};
						let row = ui
							.add_enabled_ui(enabled, |ui| {
								let r = crate::context_menu::row(
									ui,
									crate::context_menu::Leading::None,
									&role.name,
									None,
									color,
									false,
									18.0,
									|ui, rect, c| {
										crate::context_menu::paint_checkbox_box(
											ui, rect, c, assigned,
										);
									},
								);
								r.widget_info(|| {
									egui::WidgetInfo::selected(
										egui::Role::CheckBox,
										ui.is_enabled(),
										assigned,
										&role.name,
									)
								});
								r
							})
							.inner;
						if enabled && row.clicked() {
							*action = Some(Action::SetRole {
								guild,
								user,
								role: role.id,
								assigned: !assigned,
							});
							ui.close();
						}
					}
				});
		},
	);
}

#[cfg(test)]
mod tests {
	use super::*;
	use egui::{Event, Modifiers, PointerButton, Pos2, Rect};

	fn labels(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
		match shape {
			egui::Shape::Text(t) => out.push((
				t.galley.job.text.clone(),
				t.galley.rect.translate(t.pos.to_vec2()),
			)),
			egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| labels(s, out)),
			_ => {}
		}
	}
	fn pointer(pos: Pos2, button: PointerButton, pressed: bool) -> Vec<Event> {
		vec![
			Event::PointerMoved(pos),
			Event::PointerButton {
				pos,
				button,
				pressed,
				modifiers: Modifiers::NONE,
			},
		]
	}
	fn frame(
		ctx: &egui::Context,
		state: &State,
		user: &User,
		events: Vec<Event>,
		profile: &mut crate::profiles::ProfileSession,
		action: &mut Option<Action>,
	) -> (egui::Response, Vec<(String, Rect)>) {
		let mut response = None;
		let mut output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 420.0))),
				events,
				..Default::default()
			},
			|ui| {
				let row = ui.button(&user.name);
				show(&row, state, user, Place::Open, profile, action);
				response = Some(row);
			},
		);
		output.textures_delta.clear();
		let mut text = vec![];
		for shape in output.shapes {
			labels(&shape.shape, &mut text);
		}
		(response.unwrap(), text)
	}

	fn apply_user_event(state: &mut State, event: client_core::user_actions::Event) {
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::UserAction(event),
		});
	}

	fn menu_labels(state: &State, user: &User) -> Vec<String> {
		labels_at(state, user, Place::Open)
	}

	fn labels_at(state: &State, user: &User, place: Place) -> Vec<String> {
		let ctx = egui::Context::default();
		let (mut profile, mut action) = (crate::profiles::ProfileSession::default(), None);
		let output = ctx.run_ui(egui::RawInput::default(), |ui| {
			contents(ui, state, user, place, &mut profile, &mut action, None);
		});
		let mut text = vec![];
		for shape in &output.shapes {
			labels(&shape.shape, &mut text);
		}
		output.drop_without_applying_deltas();
		text.into_iter().map(|(text, _)| text).collect()
	}

	fn click_menu_action(
		state: &State,
		user: &User,
		label: &str,
		light: bool,
		keyboard: bool,
		voice: bool,
	) -> Option<Action> {
		let ctx = egui::Context::default();
		set_voice_available(&ctx, voice);
		ctx.set_visuals(if light {
			egui::Visuals::light()
		} else {
			egui::Visuals::dark()
		});
		let (mut profile, mut action) = (crate::profiles::ProfileSession::default(), None);
		let (row, _) = frame(&ctx, state, user, vec![], &mut profile, &mut action);
		if keyboard {
			row.request_focus();
			frame(
				&ctx,
				state,
				user,
				vec![Event::Key {
					key: egui::Key::F10,
					physical_key: None,
					pressed: true,
					repeat: false,
					modifiers: Modifiers::SHIFT,
				}],
				&mut profile,
				&mut action,
			);
		} else {
			for pressed in [true, false] {
				frame(
					&ctx,
					state,
					user,
					pointer(row.rect.center(), PointerButton::Secondary, pressed),
					&mut profile,
					&mut action,
				);
			}
		}
		let (_, text) = frame(&ctx, state, user, vec![], &mut profile, &mut action);
		if let Some((_, rect)) = text.iter().find(|(text, _)| text == label) {
			for pressed in [true, false] {
				frame(
					&ctx,
					state,
					user,
					pointer(rect.center(), PointerButton::Primary, pressed),
					&mut profile,
					&mut action,
				);
			}
		}
		action
	}

	#[test]
	fn nonfriend_message_call_and_friend_actions_use_relationship_state() {
		use client_core::user_actions::Event as UserEvent;
		for light in [false, true] {
			for keyboard in [false, true] {
				let mut state = test_support::demo_state();
				let mut user = state
					.channels
					.iter()
					.find(|channel| channel.kind == 1)
					.unwrap()
					.recipients[0]
					.clone();
				user.id = model::Id(99001);
				assert!(state.friend(user.id).is_none());
				assert_eq!(
					click_menu_action(&state, &user, "Message", light, keyboard, true),
					Some(Action::Message(user.clone()))
				);
				assert_eq!(
					click_menu_action(&state, &user, "Start a Call", light, keyboard, true),
					None,
					"Demo never starts a call"
				);
				assert_eq!(
					click_menu_action(&state, &user, "Add Friend", light, keyboard, true),
					Some(Action::AddFriend(user.clone()))
				);
				apply_user_event(
					&mut state,
					UserEvent::Requests(Some(vec![(user.clone(), "synthetic".into(), true)])),
				);
				assert_eq!(
					click_menu_action(
						&state,
						&user,
						"Accept Friend Request",
						light,
						keyboard,
						true
					),
					Some(Action::AcceptFriend(user.id))
				);
				apply_user_event(
					&mut state,
					UserEvent::Requests(Some(vec![(user.clone(), "synthetic".into(), false)])),
				);
				assert_eq!(
					click_menu_action(&state, &user, "Friend Request Sent", light, keyboard, true),
					None
				);
				apply_user_event(&mut state, UserEvent::Requests(Some(vec![])));
				apply_user_event(&mut state, UserEvent::Relationships(Some(vec![])));
				state.demo = false;
				state.gateway_connected = true;
				state.auth = client_core::auth::AuthState::Authenticated;
				assert_eq!(
					click_menu_action(&state, &user, "Start a Call", light, keyboard, true),
					Some(Action::StartCall(user.clone()))
				);
				assert_eq!(
					click_menu_action(&state, &user, "Start a Call", light, keyboard, false),
					None,
					"Builds without voice never offer a call"
				);
				state.gateway_connected = false;
				for label in ["Message", "Start a Call", "Add Friend"] {
					assert_eq!(
						click_menu_action(&state, &user, label, light, keyboard, true),
						None
					);
				}
				state.gateway_connected = true;
				apply_user_event(
					&mut state,
					UserEvent::Relationships(Some(vec![(user.id, true)])),
				);
				for label in ["Message", "Start a Call", "Add Friend"] {
					assert_eq!(
						click_menu_action(&state, &user, label, light, keyboard, true),
						None
					);
				}
				apply_user_event(&mut state, UserEvent::Relationships(None));
				for label in ["Message", "Start a Call", "Add Friend"] {
					assert_eq!(
						click_menu_action(&state, &user, label, light, keyboard, true),
						None
					);
				}
				apply_user_event(&mut state, UserEvent::Relationships(Some(vec![])));
				assert!(prepare(Action::AddFriend(user.clone()), &mut state).is_some());
				for label in ["Message", "Start a Call", "Add Friend"] {
					assert_eq!(
						click_menu_action(&state, &user, label, light, keyboard, true),
						None
					);
				}
			}
		}
	}

	#[test]
	fn start_call_allows_switch_confirmation_but_disables_current_dm_call() {
		use client_core::voice::{Call, Phase};
		for light in [false, true] {
			for keyboard in [false, true] {
				let mut state = test_support::demo_state();
				apply_user_event(
					&mut state,
					client_core::user_actions::Event::Relationships(Some(vec![])),
				);
				state.demo = false;
				state.gateway_connected = true;
				state.auth = client_core::auth::AuthState::Authenticated;
				let dm = state
					.channels
					.iter()
					.find(|channel| channel.kind == 1)
					.unwrap();
				let channel = dm.id;
				let user = dm.recipients[0].clone();
				state.voice.active = Some(Call {
					channel: model::Id(99002),
					guild: None,
					connected_at: None,
					channel_started_at: None,
					server_muted: false,
					server_deafened: false,
					request: 1,
					phase: Phase::Connected,
					muted: true,
					deafened: true,
					participants: vec![],
					camera: false,
					watching: None,
					error: None,
					reconnecting: None,
				});
				assert_eq!(
					click_menu_action(&state, &user, "Start a Call", light, keyboard, true),
					Some(Action::StartCall(user.clone()))
				);
				state.voice.active.as_mut().unwrap().channel = channel;
				assert_eq!(
					click_menu_action(&state, &user, "Start a Call", light, keyboard, true),
					None
				);
			}
		}
	}

	#[test]
	fn moderation_rows_follow_the_clicked_rows_server_not_the_selected_one() {
		let (state, mika) = crate::moderation::tests::owned_server_with_member();
		let rows = |place| {
			labels_at(&state, &mika, place)
				.iter()
				.filter(|label| label.starts_with("Ban "))
				.count()
		};
		assert_eq!(rows(Place::Open), 1, "a member row of the open server");
		let dm = state
			.channels
			.iter()
			.find(|channel| channel.guild.is_none() && channel.kind == 1)
			.unwrap()
			.id;
		assert_eq!(rows(Place::Conversation(dm)), 0, "a DM row");
		assert_eq!(rows(Place::Nowhere), 0, "a row with no conversation");
	}

	#[test]
	fn friend_menu_excludes_add_friend_and_self_or_webhook_excludes_contact_actions() {
		for light in [false, true] {
			let state = test_support::demo_state();
			let friend = state.friends().next().unwrap();
			assert!(
				!menu_labels(&state, friend)
					.iter()
					.any(|label| matches!(label.as_str(), "Add Friend" | "Mark As Read"))
			);
			assert_eq!(
				click_menu_action(&state, friend, "Add Friend", light, false, true),
				None
			);
			let own = state.user.as_ref().unwrap();
			let mut webhook = friend.clone();
			webhook.webhook = true;
			for user in [own, &webhook] {
				let text = menu_labels(&state, user);
				for label in ["Message", "Start a Call", "Add Friend"] {
					assert!(!text.iter().any(|text| text == label));
					assert_eq!(
						click_menu_action(&state, user, label, light, false, true),
						None
					);
				}
			}
		}
	}

	#[test]
	fn dm_row_and_avatar_open_menu_without_navigation_and_dispatch_once() {
		for avatar in [false, true] {
			let ctx = egui::Context::default();
			let mut view = crate::MessagingUi::default();
			let mut state = test_support::demo_state();
			state.auth = client_core::auth::AuthState::Authenticated;
			state.gateway_connected = true;
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::Message(test_support::message(1003, model::Id(22))),
			});
			let selected = state.selected;
			let render = |view: &mut crate::MessagingUi, state: &mut State, events| {
				let mut commands = vec![];
				let mut output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(Rect::from_min_size(
							Pos2::ZERO,
							egui::vec2(1000.0, 800.0),
						)),
						events,
						..Default::default()
					},
					|ui| {
						view.channel_list(ui, state);
						if let Some(action) = view.user_action.take()
							&& let Some(command) = prepare(action, state)
						{
							commands.push(command);
						}
					},
				);
				output.textures_delta.clear();
				let mut text = vec![];
				for shape in output.shapes {
					labels(&shape.shape, &mut text);
				}
				(commands, text)
			};
			render(&mut view, &mut state, vec![]);
			let (_, text) = render(&mut view, &mut state, vec![]);
			let name = text
				.iter()
				.find(|(s, _)| s == "Robin (synthetic)")
				.unwrap()
				.1;
			let row_pos = if avatar {
				egui::pos2(name.left() - 28.0, name.center().y)
			} else {
				name.center()
			};
			for pressed in [true, false] {
				let (commands, _) = render(
					&mut view,
					&mut state,
					pointer(row_pos, PointerButton::Secondary, pressed),
				);
				assert!(commands.is_empty());
			}
			let (_, text) = render(&mut view, &mut state, vec![]);
			assert_eq!(state.selected, selected);
			assert!(view.profile.open_user().is_none());
			let read_pos = text
				.iter()
				.find(|(s, _)| s == "Mark As Read")
				.unwrap()
				.1
				.center();
			let mut read_request = None;
			for pressed in [true, false] {
				let (commands, _) = render(
					&mut view,
					&mut state,
					pointer(read_pos, PointerButton::Primary, pressed),
				);
				for command in commands {
					if let Command::MarkRead {
						channel: model::Id(22),
						message: model::Id(1003),
						request,
						..
					} = command
					{
						assert!(read_request.replace(request).is_none());
					}
				}
			}
			let request = read_request.expect("unread DM row emits MarkRead once");
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::ReadState(client_core::read_state::Event::Result {
					channel: model::Id(22),
					message: model::Id(1003),
					request,
					result: Ok(()),
				}),
			});
			assert_eq!(state.unread(model::Id(22)), Some(false));
			// Let egui retire the closed popup's foreground layer before reopening at row_pos.
			render(&mut view, &mut state, vec![]);
			for pressed in [true, false] {
				let (commands, _) = render(
					&mut view,
					&mut state,
					pointer(row_pos, PointerButton::Secondary, pressed),
				);
				assert!(commands.is_empty());
			}
			let (_, text) = render(&mut view, &mut state, vec![]);
			let read_pos = text
				.iter()
				.find(|(s, _)| s == "Mark As Read")
				.unwrap()
				.1
				.center();
			for pressed in [true, false] {
				let (commands, _) = render(
					&mut view,
					&mut state,
					pointer(read_pos, PointerButton::Primary, pressed),
				);
				assert!(commands.is_empty());
			}
			let (_, mut text) = render(&mut view, &mut state, vec![]);
			if !text.iter().any(|(s, _)| s == "Close DM") {
				render(&mut view, &mut state, vec![]);
				for pressed in [true, false] {
					let (commands, _) = render(
						&mut view,
						&mut state,
						pointer(row_pos, PointerButton::Secondary, pressed),
					);
					assert!(commands.is_empty());
				}
				text = render(&mut view, &mut state, vec![]).1;
			}
			let pos = text
				.iter()
				.find(|(s, _)| s == "Close DM")
				.unwrap()
				.1
				.center();
			let mut writes = 0;
			for pressed in [true, false] {
				let (commands, _) = render(
					&mut view,
					&mut state,
					pointer(pos, PointerButton::Primary, pressed),
				);
				writes += commands
					.iter()
					.filter(|c| {
						matches!(
							c,
							Command::UserAction {
								action: client_core::user_actions::Action::CloseDm(model::Id(22)),
								..
							}
						)
					})
					.count();
			}
			assert_eq!(writes, 1);
			assert!(
				state.channels.iter().any(|c| c.id == model::Id(22)),
				"Wait for transport confirmation"
			);
			assert!(render(&mut view, &mut state, vec![]).0.is_empty());
		}
	}
}
