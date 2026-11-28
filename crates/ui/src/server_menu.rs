//! Server actions start from explicit menu choices, with one session-scoped dialog.
use crate::{avatars::Avatars, design, dialog, icons, server_invite::InviteDialog};
use client_core::{Command, State};
use model::Id;

#[derive(Clone, Copy)]
enum Dialog {
	Invite { guild: Id, channel: Option<Id> },
	Leave(Id),
	Notifications(Id),
	Privacy(Id),
}

impl Dialog {
	fn guild(self) -> Id {
		match self {
			Self::Invite { guild, .. }
			| Self::Leave(guild)
			| Self::Notifications(guild)
			| Self::Privacy(guild) => guild,
		}
	}
}

/// The state a cached invite channel was found for, and that channel.
type InviteTarget = ((Id, Option<Id>, u64), Option<Id>);

#[derive(Default)]
pub(super) struct ServerMenu {
	pub settings_requested: Option<Id>,
	pub events_requested: Option<Id>,
	pub edit_profile_requested: Option<Id>,
	pub create_channel_requested: Option<(Id, Id)>,
	pub create_category_requested: Option<(Id, Id)>,
	pub hide_muted_requested: Option<(Id, bool)>,
	pub notification_write_requested:
		Option<(Id, client_core::server_actions::NotificationOptions)>,
	pub mark_read_requested: Option<Id>,
	pub mark_all_read_requested: bool,
	pub mark_read_folder_requested: Option<Vec<Id>>,
	/// Browse Channels was chosen for this server.
	pub browse_requested: Option<Id>,
	pub channel_list_requested: Option<(Id, client_core::channel_list::Change)>,
	dialog: Option<Dialog>,
	generation: u64,
	/// Where the header's invite shortcut creates its invite, found once per state revision.
	invite_target: Option<InviteTarget>,
	invite: InviteDialog,
	notifications: crate::server_notifications::Editor,
	privacy: crate::server_privacy::PrivacyDialog,
}

impl ServerMenu {
	pub fn open_notifications(&mut self, state: &mut State, guild: Id) {
		state.clear_server_action_result(guild);
		self.dialog = Some(Dialog::Notifications(guild));
		self.generation = state.generation;
		self.notifications = crate::server_notifications::Editor::default();
	}
	pub fn open_privacy(&mut self, state: &mut State, guild: Id) {
		self.dialog = Some(Dialog::Privacy(guild));
		self.generation = state.generation;
		self.privacy = crate::server_privacy::PrivacyDialog::default();
	}
	pub fn open_leave(&mut self, state: &mut State, guild: Id) {
		state.clear_server_action_result(guild);
		self.dialog = Some(Dialog::Leave(guild));
		self.generation = state.generation;
	}
	pub fn has_settings(state: &State, guild: Id) -> bool {
		state.can_manage_guild(guild)
			|| state.can_open_role_settings(guild)
			|| state.can_open_emoji_settings(guild)
			|| state.can_open_sticker_settings(guild)
			|| state.can_open_integration_settings(guild)
			|| state.can_open_ban_settings(guild)
			|| state.can_open_audit_log_settings(guild)
			|| state.can_open_member_settings(guild)
	}
	pub fn privacy_item(&mut self, ui: &mut egui::Ui, state: &mut State, guild: Id) -> bool {
		if menu_row(
			ui,
			icons::Icon::Lock,
			"Privacy Settings",
			design::palette(ui).text,
		)
		.clicked()
		{
			self.open_privacy(state, guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn notifications_item(&mut self, ui: &mut egui::Ui, state: &mut State, guild: Id) -> bool {
		if menu_row(
			ui,
			icons::Icon::Bell,
			"server-notifications-title",
			design::palette(ui).text,
		)
		.clicked()
		{
			self.open_notifications(state, guild);
			ui.close();
			return true;
		}
		false
	}
	/// "Show All Channels" and "Browse Channels", once the opt-in settings are known.
	pub fn channel_list_items(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		let Some(opt_in) = state.channel_list_opt_in(guild) else {
			return;
		};
		let colors = design::palette(ui);
		let show_all = !opt_in;
		let response = ui
			.add_enabled_ui(state.can_change_channel_list(guild), |ui| {
				checkbox_row(
					ui,
					icons::Icon::Hash,
					"channel-browser-show-all-channels",
					show_all,
				)
			})
			.inner;
		response.widget_info(|| {
			egui::WidgetInfo::selected(
				egui::Role::CheckBox,
				state.can_change_channel_list(guild),
				show_all,
				crate::i18n::translate("channel-browser-show-all-channels"),
			)
		});
		if response.clicked() {
			self.channel_list_requested =
				Some((guild, client_core::channel_list::Change::ShowAll(!show_all)));
			ui.close();
		}
		if menu_row(
			ui,
			icons::Icon::Search,
			"channel-browser-title",
			colors.text,
		)
		.clicked()
		{
			self.browse_requested = Some(guild);
			ui.close();
		}
	}
	pub fn read_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) -> bool {
		if ui
			.add_enabled_ui(state.can_mark_guild_read(guild), |ui| {
				menu_row(
					ui,
					icons::Icon::Check,
					&crate::i18n::translate("server-menu-read-item-mark-as-read"),
					design::palette(ui).text,
				)
			})
			.inner
			.clicked()
		{
			self.mark_read_requested = Some(guild);
			ui.close();
			return true;
		}
		false
	}
	/// Every server in a folder, as one bulk acknowledgement.
	pub fn folder_read_item(&mut self, ui: &mut egui::Ui, state: &State, guilds: &[Id]) {
		if ui
			.add_enabled_ui(state.can_mark_guilds_read(guilds), |ui| {
				menu_row(
					ui,
					icons::Icon::Check,
					"server-menu-read-item-mark-as-read",
					design::palette(ui).text,
				)
			})
			.inner
			.clicked()
		{
			self.mark_read_folder_requested = Some(guilds.to_vec());
			ui.close();
		}
	}
	/// Every server and direct message, from the home tile.
	pub fn all_read_item(&mut self, ui: &mut egui::Ui, state: &State) {
		if ui
			.add_enabled_ui(state.can_mark_all_read(), |ui| {
				menu_row(
					ui,
					icons::Icon::Check,
					"server-menu-all-read-item-mark-all-as-read",
					design::palette(ui).text,
				)
			})
			.inner
			.clicked()
		{
			self.mark_all_read_requested = true;
			ui.close();
		}
	}
	pub fn settings_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) -> bool {
		if Self::has_settings(state, guild)
			&& menu_row(
				ui,
				icons::Icon::Gear,
				&crate::i18n::translate("server-menu-settings-item-server-settings"),
				design::palette(ui).text,
			)
			.clicked()
		{
			self.settings_requested = Some(guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn mute_submenu_contents(&mut self, ui: &mut egui::Ui, guild: Id) {
		ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
		ui.spacing_mut().item_spacing.y = 2.0;
		ui.set_width(188.0);
		let color = design::palette(ui).text;
		for (label, seconds) in [
			("For 15 Minutes", 900u32),
			("For 1 Hour", 3600),
			("For 3 Hours", 10800),
			("For 8 Hours", 28800),
			("For 24 Hours", 86400),
		] {
			if plain_row(ui, label, color).clicked() {
				self.notification_write_requested = Some((
					guild,
					client_core::server_actions::NotificationOptions {
						muted: Some(true),
						mute_for: Some(seconds),
						..Default::default()
					},
				));
				ui.close();
			}
		}
		if plain_row(ui, "Until I turn it back on", color).clicked() {
			self.notification_write_requested = Some((
				guild,
				client_core::server_actions::NotificationOptions {
					muted: Some(true),
					..Default::default()
				},
			));
			ui.close();
		}
	}
	pub fn notifications_submenu_contents(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
	) -> bool {
		ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
		ui.spacing_mut().item_spacing.y = 2.0;
		ui.set_width(268.0);
		let current = state.server_notification_settings(guild);
		let available = state.can_update_server_notifications(guild);
		let effective = match current.level {
			Some(3) => state
				.guild(guild)
				.and_then(|g| g.default_message_notifications),
			other => other,
		};
		ui.add_enabled_ui(available, |ui| {
			for (value, label) in [(0u8, "All Messages"), (1, "Only @mentions"), (2, "Nothing")] {
				if radio_row(ui, label, effective == Some(value)).clicked() {
					self.notification_write_requested = Some((
						guild,
						client_core::server_actions::NotificationOptions {
							level: Some(value),
							..Default::default()
						},
					));
				}
			}
			ui.separator();
			for (label, checked, options) in [
				(
					"Suppress @everyone and @here",
					current.suppress_everyone == Some(true),
					client_core::server_actions::NotificationOptions {
						suppress_everyone: Some(current.suppress_everyone != Some(true)),
						..Default::default()
					},
				),
				(
					"Suppress All Role @mentions",
					current.suppress_roles == Some(true),
					client_core::server_actions::NotificationOptions {
						suppress_roles: Some(current.suppress_roles != Some(true)),
						..Default::default()
					},
				),
				(
					"Suppress Highlights",
					current.notify_highlights == Some(1),
					client_core::server_actions::NotificationOptions {
						notify_highlights: Some(if current.notify_highlights == Some(1) {
							2
						} else {
							1
						}),
						..Default::default()
					},
				),
				(
					"Mute New Events",
					current.mute_scheduled_events == Some(true),
					client_core::server_actions::NotificationOptions {
						mute_scheduled_events: Some(current.mute_scheduled_events != Some(true)),
						..Default::default()
					},
				),
			] {
				if plain_checkbox_row(ui, label, checked).clicked() {
					self.notification_write_requested = Some((guild, options));
				}
			}
			ui.separator();
			let mobile_push = current.mobile_push != Some(false);
			if plain_checkbox_row(ui, "Mobile Push Notifications", mobile_push).clicked() {
				self.notification_write_requested = Some((
					guild,
					client_core::server_actions::NotificationOptions {
						mobile_push: Some(!mobile_push),
						..Default::default()
					},
				));
			}
		});
		if current.level.is_some_and(|level| level != 3) {
			ui.separator();
			if ui
				.add_enabled_ui(available, |ui| {
					plain_row(ui, "Use Server Default", design::palette(ui).text)
				})
				.inner
				.clicked()
			{
				self.notification_write_requested = Some((
					guild,
					client_core::server_actions::NotificationOptions {
						level: Some(3),
						..Default::default()
					},
				));
			}
		}
		ui.separator();
		if plain_row(ui, "More Notification Settings…", design::palette(ui).muted).clicked() {
			self.open_notifications(state, guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn notification_level_subtitle(state: &State, guild: Id) -> Option<&'static str> {
		let current = state.server_notification_settings(guild);
		let effective = match current.level {
			Some(3) => state
				.guild(guild)
				.and_then(|g| g.default_message_notifications),
			other => other,
		};
		match effective {
			Some(0) => Some("All Messages"),
			Some(1) => Some("Only @mentions"),
			Some(2) => Some("Nothing"),
			_ => None,
		}
	}
	pub fn rail_read_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		if ui
			.add_enabled_ui(state.can_mark_guild_read(guild), |ui| {
				plain_row(
					ui,
					"server-menu-read-item-mark-as-read",
					design::palette(ui).text,
				)
			})
			.inner
			.clicked()
		{
			self.mark_read_requested = Some(guild);
			ui.close();
		}
	}
	pub fn rail_invite_item(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		channel: Id,
	) -> bool {
		let available = !state.server_action_pending()
			&& !state.server_invite_pending()
			&& (state.demo || state.gateway_connected);
		if ui
			.add_enabled_ui(available, |ui| {
				plain_row(ui, "Invite to Server", design::palette(ui).text)
			})
			.inner
			.clicked()
		{
			self.open_invite(state, guild, channel);
			ui.close();
			return true;
		}
		false
	}
	pub fn rail_mute_items(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		let current = state.server_notification_settings(guild);
		let available = state.can_update_server_notifications(guild);
		ui.add_enabled_ui(available, |ui| {
			if current.muted == Some(true)
				&& plain_row(ui, "Unmute Server", design::palette(ui).text).clicked()
			{
				self.notification_write_requested = Some((
					guild,
					client_core::server_actions::NotificationOptions {
						muted: Some(false),
						..Default::default()
					},
				));
				ui.close();
			}
			submenu_row(
				ui,
				"Mute Server",
				None,
				egui::PopupCloseBehavior::CloseOnClick,
				|ui| self.mute_submenu_contents(ui, guild),
			);
		});
	}
	pub fn rail_notifications_menu(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
	) -> bool {
		let mut opened_modal = false;
		let subtitle = Self::notification_level_subtitle(state, guild);
		submenu_row(
			ui,
			"Notification Settings",
			subtitle,
			egui::PopupCloseBehavior::CloseOnClickOutside,
			|ui| {
				opened_modal = self.notifications_submenu_contents(ui, state, guild);
			},
		);
		opened_modal
	}
	pub fn rail_hide_muted_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		let Some(hide_muted) = state.hides_muted_channels(guild) else {
			return;
		};
		let available = (Some(guild) == state.selected.and_then(|c| state.channel(c)?.guild)
			&& (state.demo || state.gateway_connected)
			&& !state.channel_action_pending())
			|| state.can_update_server_notifications(guild);
		let response = ui
			.add_enabled_ui(available, |ui| {
				plain_checkbox_row(
					ui,
					"channel-menu-sidebar-context-hide-muted-channels",
					hide_muted,
				)
			})
			.inner;
		response.widget_info(|| {
			egui::WidgetInfo::selected(
				egui::Role::CheckBox,
				available,
				hide_muted,
				crate::i18n::translate("channel-menu-sidebar-context-hide-muted-channels"),
			)
		});
		if response.clicked() {
			self.hide_muted_requested = Some((guild, !hide_muted));
			ui.close();
		}
	}
	pub fn rail_show_all_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		let Some(opt_in) = state.channel_list_opt_in(guild) else {
			return;
		};
		let show_all = !opt_in;
		let response = ui
			.add_enabled_ui(state.can_change_channel_list(guild), |ui| {
				plain_checkbox_row(ui, "channel-browser-show-all-channels", show_all)
			})
			.inner;
		response.widget_info(|| {
			egui::WidgetInfo::selected(
				egui::Role::CheckBox,
				state.can_change_channel_list(guild),
				show_all,
				crate::i18n::translate("channel-browser-show-all-channels"),
			)
		});
		if response.clicked() {
			self.channel_list_requested =
				Some((guild, client_core::channel_list::Change::ShowAll(!show_all)));
			ui.close();
		}
	}
	pub fn rail_settings_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) -> bool {
		if Self::has_settings(state, guild)
			&& plain_row(
				ui,
				"server-menu-settings-item-server-settings",
				design::palette(ui).text,
			)
			.clicked()
		{
			self.settings_requested = Some(guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn rail_privacy_item(&mut self, ui: &mut egui::Ui, state: &mut State, guild: Id) {
		if plain_row(ui, "Privacy Settings", design::palette(ui).text).clicked() {
			self.open_privacy(state, guild);
			ui.close();
		}
	}
	pub fn rail_edit_profile_item(&mut self, ui: &mut egui::Ui, state: &State, guild: Id) {
		if state.user.is_some()
			&& plain_row(ui, "Edit Per-server Profile", design::palette(ui).text).clicked()
		{
			self.edit_profile_requested = Some(guild);
			ui.close();
		}
	}
	pub fn rail_leave_item(&mut self, ui: &mut egui::Ui, state: &mut State, guild: Id) -> bool {
		if state.leave_server_reason(guild).is_some() {
			return false;
		}
		let available = !state.server_action_pending()
			&& !state.server_invite_pending()
			&& (state.demo || state.gateway_connected);
		if ui
			.add_enabled_ui(available, |ui| {
				plain_row(ui, "Leave Server", design::palette(ui).danger)
			})
			.inner
			.clicked()
		{
			self.open_leave(state, guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn rail_copy_info_menu(&self, ui: &mut egui::Ui, state: &State, guild: Id) {
		let name = state.guild(guild).map(|g| g.name.clone());
		submenu_row(
			ui,
			"Copy Server Info",
			None,
			egui::PopupCloseBehavior::CloseOnClick,
			|ui| {
				ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
				ui.spacing_mut().item_spacing.y = 2.0;
				ui.set_width(180.0);
				let color = design::palette(ui).text;
				if plain_row(ui, "Copy Server ID", color).clicked() {
					ui.ctx().copy_text(guild.0.to_string());
					ui.close();
				}
				if let Some(name) = name
					&& plain_row(ui, "Copy Server Name", color).clicked()
				{
					ui.ctx().copy_text(name);
					ui.close();
				}
			},
		);
	}
	pub fn copy_id_item(&self, ui: &mut egui::Ui, guild: Id) {
		if menu_row(
			ui,
			icons::Icon::Copy,
			"Copy Server ID",
			design::palette(ui).text,
		)
		.clicked()
		{
			ui.ctx().copy_text(guild.0.to_string());
			ui.close();
		}
	}
	pub fn leave_item(&mut self, ui: &mut egui::Ui, state: &mut State, guild: Id) -> bool {
		if state.leave_server_reason(guild).is_some() {
			return false;
		}
		let available = !state.server_action_pending()
			&& !state.server_invite_pending()
			&& (state.demo || state.gateway_connected);
		if ui
			.add_enabled_ui(available, |ui| {
				menu_row(
					ui,
					icons::Icon::ArrowRight,
					&crate::i18n::translate("server-menu-leave-item-leave-server"),
					design::palette(ui).danger,
				)
			})
			.inner
			.clicked()
		{
			self.open_leave(state, guild);
			ui.close();
			return true;
		}
		false
	}
	pub fn open_invite(&mut self, state: &mut State, guild: Id, channel: Id) {
		if !state.can_create_server_invite(guild, channel) {
			return;
		}
		state.clear_server_action_result(guild);
		self.dialog = Some(Dialog::Invite {
			guild,
			channel: Some(channel),
		});
		self.generation = state.generation;
		self.invite.open();
	}
	fn invite_target(&mut self, state: &State, guild: Id) -> Option<Id> {
		let key = (guild, state.selected, state.revision);
		match self.invite_target {
			Some((cached, channel)) if cached == key => channel,
			_ => {
				let channel = state.invite_channel(guild);
				self.invite_target = Some((key, channel));
				channel
			}
		}
	}
	/// Draws the server name header, its invite shortcut and its dropdown menu, including plugin
	/// server actions. `on_banner` lights them for the banner painted behind the header.
	pub fn header(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		title: &str,
		on_banner: bool,
	) -> egui::Response {
		ui.push_id(("server-menu", guild), |ui| {
			let colors = design::palette(ui);
			let (strong, muted, hover) = if on_banner {
				(
					egui::Color32::WHITE,
					egui::Color32::WHITE,
					egui::Color32::from_black_alpha(96),
				)
			} else {
				(colors.text_strong, colors.muted, colors.hover)
			};
			const INVITE: f32 = 28.0;
			let invite = self.invite_target(state, guild);
			let reserved = if invite.is_some() {
				INVITE + ui.spacing().item_spacing.x
			} else {
				0.0
			};
			let button = ui.add_sized(
				[(ui.available_width() - reserved).max(0.0), 40.0],
				egui::Button::new(()).frame(false),
			);
			let menu_open =
				egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button));
			let hover_t = ui.ctx().animate_bool_with_time(
				button.id.with("server-header-hot"),
				button.hovered() || button.has_focus() || menu_open,
				design::motion_time(
					ui,
					if button.hovered() || menu_open {
						0.08
					} else {
						0.14
					},
				),
			);
			if hover_t > 0.01 {
				ui.painter().rect_filled(
					button.rect.shrink2(egui::vec2(0.0, 4.0)),
					7,
					hover.gamma_multiply(hover_t * 0.7),
				);
			}
			let open_t = ui.ctx().animate_bool_with_time_and_easing(
				button.id.with("server-menu-chevron"),
				menu_open,
				design::motion_time(ui, if menu_open { 0.16 } else { 0.12 }),
				egui::emath::easing::cubic_out,
			);
			let chevron_color = muted.lerp_to_gamma(strong, open_t.max(hover_t * 0.6));
			egui::ContainerAtom::new((
				design::semibold(ui, title, 15.0),
				egui::Atom::paint(egui::Vec2::splat(14.0), |ui, args| {
					icons::paint_rotated(
						ui.painter(),
						icons::Icon::ChevronDown,
						args.rect,
						chevron_color,
						open_t * std::f32::consts::PI,
					);
				}),
			))
			.gap(5.0)
			.align2(egui::Align2::LEFT_CENTER)
			.wrap_mode(egui::TextWrapMode::Truncate)
			.fallback_text_color(strong)
			.measure(ui, button.rect.size())
			.paint_at(ui, button.rect);
			button.widget_info(|| {
				egui::WidgetInfo::labeled(
					egui::Role::Button,
					ui.is_enabled(),
					format!(
						"{}, {title}",
						crate::i18n::translate("server-menu-header-server-menu")
					),
				)
			});
			egui::Popup::menu(&button)
				.frame(
					egui::Frame::popup(ui.style())
						.fill(colors.chat)
						.inner_margin(6)
						.corner_radius(8),
				)
				.show(|ui| {
					let (fade, _) =
						design::popout_entrance(ui.ctx(), button.id.with("server-popup"));
					ui.multiply_opacity(fade);
					ui.set_width(232.0);
					ui.spacing_mut().item_spacing.y = 1.0;
					let available = !state.server_action_pending()
						&& !state.server_invite_pending()
						&& (state.demo || state.gateway_connected);
					crate::extensions_ui::context_menu_items(
						ui,
						extensions::MenuTarget::Server {
							guild_id: guild.to_string(),
						},
					);
					self.read_item(ui, state, guild);
					if menu_row(ui, icons::Icon::Calendar, "Events", colors.text).clicked() {
						self.events_requested = Some(guild);
						ui.close();
					}
					ui.separator();
					self.settings_item(ui, state, guild);
					let anchor = state
						.channels
						.iter()
						.find(|channel| {
							channel.guild == Some(guild) && state.can_manage_channel(channel.id)
						})
						.or_else(|| {
							state.can_manage_guild_channels(guild).then(|| {
								state.channels.iter().find(|channel| {
									channel.guild == Some(guild) && state.can_view(channel.id)
								})
							})?
						});
					if let Some(anchor) = anchor {
						let manage_available = available && !state.channel_action_pending();
						if ui
							.add_enabled_ui(manage_available, |ui| {
								menu_row(
									ui,
									icons::Icon::Plus,
									"channel-menu-context-create-channel",
									colors.text,
								)
							})
							.inner
							.clicked()
						{
							self.create_channel_requested = Some((guild, anchor.id));
							ui.close();
						}
						if ui
							.add_enabled_ui(manage_available, |ui| {
								menu_row(
									ui,
									icons::Icon::Folder,
									"channel-menu-context-create-category",
									colors.text,
								)
							})
							.inner
							.clicked()
						{
							self.create_category_requested = Some((guild, anchor.id));
							ui.close();
						}
					}
					if state.user.is_some()
						&& menu_row(ui, icons::Icon::Pencil, "Edit Server Profile", colors.text)
							.clicked()
					{
						self.edit_profile_requested = Some(guild);
						ui.close();
					}
					self.notifications_item(ui, state, guild);
					if state.can_update_server_notifications(guild) {
						if state.server_notification_settings(guild).muted == Some(true)
							&& menu_row(ui, icons::Icon::Bell, "Unmute Server", colors.text)
								.clicked()
						{
							self.notification_write_requested = Some((
								guild,
								client_core::server_actions::NotificationOptions {
									muted: Some(false),
									..Default::default()
								},
							));
							ui.close();
						}
						header_submenu_row(ui, icons::Icon::Bell, "Mute Server", |ui| {
							self.mute_submenu_contents(ui, guild);
						});
					}
					self.privacy_item(ui, state, guild);
					if let Some(hide_muted) = state.hides_muted_channels(guild) {
						let response = checkbox_row(
							ui,
							icons::Icon::EyeSlash,
							"channel-menu-sidebar-context-hide-muted-channels",
							hide_muted,
						);
						response.widget_info(|| {
							egui::WidgetInfo::selected(
								egui::Role::CheckBox,
								true,
								hide_muted,
								crate::i18n::translate(
									"channel-menu-sidebar-context-hide-muted-channels",
								),
							)
						});
						if response.clicked() {
							self.hide_muted_requested = Some((guild, !hide_muted));
							ui.close();
						}
					}
					self.channel_list_items(ui, state, guild);
					if ui
						.add_enabled_ui(available, |ui| {
							menu_row(
								ui,
								icons::Icon::AddPeople,
								&crate::i18n::translate("server-menu-header-create-invite"),
								colors.text,
							)
						})
						.inner
						.clicked()
					{
						state.clear_server_action_result(guild);
						self.dialog = Some(Dialog::Invite {
							guild,
							channel: state.invite_channel(guild),
						});
						self.generation = state.generation;
						self.invite.open();
						ui.close();
					}
					ui.separator();
					self.copy_id_item(ui, guild);
					self.leave_item(ui, state, guild);
					if !available {
						ui.small(crate::i18n::translate_if_key(
							if state.server_action_pending() {
								"server-menu-header-a-server-action-is-in-progress"
							} else {
								"server-menu-header-reconnect-to-manage-this-server"
							},
						));
					}
				});
			if let Some(channel) = invite {
				let label = crate::i18n::translate("server-menu-header-create-invite");
				let available = !state.server_action_pending()
					&& !state.server_invite_pending()
					&& (state.demo || state.gateway_connected);
				let (rect, response) =
					ui.allocate_exact_size(egui::Vec2::splat(INVITE), egui::Sense::click());
				let hot = available && (response.hovered() || response.has_focus());
				let hover_t = ui.ctx().animate_bool_with_time(
					response.id.with("server-invite-hot"),
					hot,
					design::motion_time(ui, if hot { 0.06 } else { 0.12 }),
				);
				if hover_t > 0.01 {
					ui.painter()
						.rect_filled(rect, 6, hover.gamma_multiply(hover_t));
				}
				if response.has_focus() {
					design::paint_focus_ring(ui, rect, 8);
				}
				icons::paint(
					ui.painter(),
					icons::Icon::AddPeople,
					egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
					if !available {
						muted.gamma_multiply(0.5)
					} else {
						muted.lerp_to_gamma(strong, hover_t)
					},
				);
				response.widget_info(|| {
					egui::WidgetInfo::labeled(egui::Role::Button, available, &label)
				});
				let response = icons::immediate_tooltip(response, &label);
				let response = if available {
					response.on_hover_cursor(egui::CursorIcon::PointingHand)
				} else {
					response
				};
				if response.clicked() && available {
					self.open_invite(state, guild, channel);
				}
			}
			button
		})
		.inner
	}

	pub fn show(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		active: Option<Id>,
		commands: &mut Vec<Command>,
		avatars: &mut Avatars,
	) {
		let Some(mut dialog) = self.dialog else {
			return;
		};
		let guild = dialog.guild();
		if self.generation != state.generation
			|| (!matches!(dialog, Dialog::Privacy(_)) && active != Some(guild))
		{
			self.dialog = None;
			self.invite = InviteDialog::default();
			self.notifications = crate::server_notifications::Editor::default();
			self.privacy = crate::server_privacy::PrivacyDialog::default();
			return;
		}
		let Some(name) = state
			.guilds
			.iter()
			.find(|g| g.id == guild)
			.map(|g| g.name.clone())
		else {
			self.dialog = None;
			self.invite = InviteDialog::default();
			self.notifications = crate::server_notifications::Editor::default();
			self.privacy = crate::server_privacy::PrivacyDialog::default();
			return;
		};
		if let Dialog::Invite { channel, .. } = &mut dialog {
			let close = self
				.invite
				.show(ctx, state, (guild, &name), channel, avatars, commands);
			self.dialog = if close { None } else { Some(dialog) };
			if close {
				self.invite = InviteDialog::default();
			}
			return;
		}
		if let Dialog::Notifications(_) = dialog {
			if self.notifications.show(ctx, state, guild, &name, commands) {
				self.dialog = None;
				self.notifications = crate::server_notifications::Editor::default();
			}
			return;
		}
		if let Dialog::Privacy(_) = dialog {
			if self.privacy.show(ctx, state, guild, &name, commands) {
				self.dialog = None;
				self.privacy = crate::server_privacy::PrivacyDialog::default();
			}
			return;
		}
		let pending = state.server_action_pending();
		let reason = state.leave_server_reason(guild);
		let mut leave = false;
		let mut close = false;
		let response = dialog::Dialog::new(
			"server-action-dialog",
			crate::i18n::translate("server-menu-show-leave-server"),
		)
		.danger()
		.width(440.0)
		.show(ctx, |d| {
			d.content(|ui| {
				let colors = design::palette(ui);
				ui.spacing_mut().item_spacing.y = 10.0;
				ui.add(
					egui::Label::new(
						egui::RichText::new(format!(
							"{} {name}? {}",
							crate::i18n::translate(
								"server-menu-show-are-you-sure-you-want-to-leave"
							),
							crate::i18n::translate(
								"server-menu-show-you-will-not-be-able-to-rejoin-this-server-unless"
							)
						))
						.size(14.0)
						.color(colors.text),
					)
					.wrap(),
				);
				if let Some(reason) = reason {
					dialog::notice(ui, dialog::Level::Warning, reason);
				}
				if let Some(status) = state.server_action_status(guild) {
					dialog::notice(ui, dialog::Level::Error, status);
				}
				if state.demo {
					dialog::hint(ui, "server-menu-show-offline-preview-no-server-changes");
				}
			});
			d.footer(|ui| {
				ui.add_enabled_ui(!pending && reason.is_none(), |ui| {
					leave = dialog::action(
						ui,
						if pending {
							"server-menu-show-leaving"
						} else {
							"server-menu-show-leave-server-2"
						},
						dialog::Action::Danger,
					)
					.clicked();
				});
				close |= dialog::action(
					ui,
					if pending {
						"server-menu-show-close"
					} else {
						"server-menu-show-cancel"
					},
					dialog::Action::Neutral,
				)
				.clicked();
			});
		});
		if leave && let Some(command) = state.leave_server(guild) {
			commands.push(command);
		}
		self.dialog = if close || response.close {
			None
		} else {
			Some(dialog)
		};
	}
}

fn paint_check_mark(ui: &mut egui::Ui, response: &egui::Response, checked: bool) {
	let colors = design::palette(ui);
	let mark = egui::Rect::from_center_size(
		egui::pos2(response.rect.right() - 16.0, response.rect.center().y),
		egui::Vec2::splat(18.0),
	);
	let stroke = if checked {
		egui::Stroke::new(1.0, colors.accent)
	} else {
		egui::Stroke::new(1.2, colors.muted.gamma_multiply(0.7))
	};
	ui.painter().rect(
		mark,
		4,
		if checked {
			colors.accent
		} else {
			egui::Color32::TRANSPARENT
		},
		stroke,
		egui::StrokeKind::Inside,
	);
	if checked {
		icons::paint(
			ui.painter(),
			icons::Icon::Check,
			mark.shrink(3.5),
			colors.accent_text,
		);
	}
}

fn checkbox_row(
	ui: &mut egui::Ui,
	icon: icons::Icon,
	label: &str,
	checked: bool,
) -> egui::Response {
	let colors = design::palette(ui);
	let response = menu_row(ui, icon, label, colors.text);
	paint_check_mark(ui, &response, checked);
	response
}

pub(super) fn plain_row(ui: &mut egui::Ui, label: &str, color: egui::Color32) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let color = if ui.is_enabled() {
		color
	} else {
		color.gamma_multiply(0.5)
	};
	ui.add_sized(
		[ui.available_width(), 29.0],
		egui::Button::new(())
			.left_text(design::medium(ui, label, 14.0).color(color))
			.frame_when_inactive(false)
			.corner_radius(6),
	)
}

fn plain_checkbox_row(ui: &mut egui::Ui, label: &str, checked: bool) -> egui::Response {
	let colors = design::palette(ui);
	let response = plain_row(ui, label, colors.text);
	paint_check_mark(ui, &response, checked);
	response
}

fn radio_row(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
	let colors = design::palette(ui);
	let response = plain_row(ui, label, colors.text);
	let center = egui::pos2(response.rect.right() - 16.0, response.rect.center().y);
	if selected {
		ui.painter().circle_filled(center, 9.0, colors.accent);
		ui.painter().circle_filled(center, 3.5, colors.accent_text);
	} else {
		ui.painter().circle_stroke(
			center,
			8.5,
			egui::Stroke::new(1.3, colors.muted.gamma_multiply(0.75)),
		);
	}
	response
}

pub(super) fn submenu_row(
	ui: &mut egui::Ui,
	label: &str,
	subtitle: Option<&str>,
	close_behavior: egui::PopupCloseBehavior,
	content: impl FnOnce(&mut egui::Ui),
) {
	let label = crate::i18n::translate_if_key(label);
	let colors = design::palette(ui);
	let enabled = ui.is_enabled();
	let text_color = if enabled {
		colors.text
	} else {
		colors.text.gamma_multiply(0.5)
	};
	let muted_color = if enabled {
		colors.muted
	} else {
		colors.muted.gamma_multiply(0.5)
	};
	let mut job = egui::text::LayoutJob::default();
	job.append(
		&label,
		0.0,
		egui::TextFormat {
			font_id: egui::FontId::new(14.0, design::medium_family(ui.ctx())),
			color: text_color,
			..Default::default()
		},
	);
	if let Some(subtitle) = subtitle {
		job.append(
			&format!("\n{subtitle}"),
			0.0,
			egui::TextFormat {
				font_id: egui::FontId::proportional(12.0),
				color: muted_color,
				..Default::default()
			},
		);
	}
	let height = if subtitle.is_some() { 42.0 } else { 29.0 };
	let button = egui::Button::new(job)
		.right_text(egui::containers::menu::SubMenuButton::arrow_atom(Some(
			muted_color,
		)))
		.frame_when_inactive(false)
		.corner_radius(6)
		.min_size(egui::vec2(ui.available_width(), height));
	egui::containers::menu::SubMenuButton::from_button(button)
		.config(egui::containers::menu::MenuConfig::new().close_behavior(close_behavior))
		.ui(ui, content);
}

fn menu_row(
	ui: &mut egui::Ui,
	icon: icons::Icon,
	label: &str,
	color: egui::Color32,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	ui.scope(|ui| {
		ui.spacing_mut().button_padding = egui::vec2(32.0, 5.0);
		let response = ui.add_sized(
			[ui.available_width(), 29.0],
			egui::Button::new(())
				.left_text(design::medium(ui, label, 14.0).color(color))
				.frame_when_inactive(false)
				.corner_radius(6),
		);
		icons::paint(
			ui.painter(),
			icon,
			egui::Rect::from_center_size(
				egui::pos2(response.rect.left() + 16.0, response.rect.center().y),
				egui::Vec2::splat(17.0),
			),
			if ui.is_enabled() {
				color
			} else {
				color.gamma_multiply(0.5)
			},
		);
		response
	})
	.inner
}

fn header_submenu_row(
	ui: &mut egui::Ui,
	icon: icons::Icon,
	label: &str,
	content: impl FnOnce(&mut egui::Ui),
) {
	let colors = design::palette(ui);
	let label = crate::i18n::translate_if_key(label);
	let color = if ui.is_enabled() {
		colors.text
	} else {
		colors.text.gamma_multiply(0.5)
	};
	ui.scope(|ui| {
		ui.spacing_mut().button_padding = egui::vec2(32.0, 5.0);
		let button = egui::Button::new(design::medium(ui, label, 14.0).color(color))
			.right_text(egui::containers::menu::SubMenuButton::arrow_atom(Some(
				if ui.is_enabled() {
					colors.muted
				} else {
					colors.muted.gamma_multiply(0.5)
				},
			)))
			.frame_when_inactive(false)
			.corner_radius(6)
			.min_size(egui::vec2(ui.available_width(), 29.0));
		let (response, _) = egui::containers::menu::SubMenuButton::from_button(button)
			.config(
				egui::containers::menu::MenuConfig::new()
					.close_behavior(egui::PopupCloseBehavior::CloseOnClick),
			)
			.ui(ui, content);
		icons::paint(
			ui.painter(),
			icon,
			egui::Rect::from_center_size(
				egui::pos2(response.rect.left() + 16.0, response.rect.center().y),
				egui::Vec2::splat(17.0),
			),
			color,
		);
	});
}

#[cfg(test)]
mod tests {
	use super::*;
	use egui::{Event, Pos2, Rect};

	fn labels(shape: &egui::Shape, text: &mut Vec<(String, Rect)>) {
		match shape {
			egui::Shape::Text(t) => text.push((
				t.galley.job.text.clone(),
				t.galley.rect.translate(t.pos.to_vec2()),
			)),
			egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| labels(s, text)),
			_ => {}
		}
	}
	fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
		vec![
			Event::PointerMoved(pos),
			Event::PointerButton {
				pos,
				button: egui::PointerButton::Primary,
				pressed,
				modifiers: egui::Modifiers::NONE,
			},
		]
	}
	fn frame(
		ctx: &egui::Context,
		width: f32,
		menu: &mut ServerMenu,
		state: &mut State,
		events: Vec<Event>,
		commands: &mut Vec<Command>,
	) -> (egui::Response, Vec<(String, Rect)>) {
		let copied_before = menu.invite.copied;
		let mut response = None;
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 550.0))),
				events,
				..Default::default()
			},
			|ui| {
				response = Some(menu.header(
					ui,
					state,
					Id(10),
					"A long synthetic server name for the narrow sidebar",
					false,
				));
				menu.show(
					ui.ctx(),
					state,
					Some(Id(10)),
					commands,
					&mut Avatars::default(),
				);
			},
		);
		let mut text = vec![];
		for shape in &output.shapes {
			labels(&shape.shape, &mut text);
		}
		if menu.invite.copied && !copied_before {
			assert!(output.platform_output.commands.iter().any(|command| {
				matches!(command, egui::OutputCommand::CopyText(link) if link == "https://discord.gg/synthetic-invite")
			}));
		}
		output.drop_without_applying_deltas();
		(response.unwrap(), text)
	}
	#[test]
	fn shared_server_items_hide_settings_without_access_and_leave_for_owners() {
		for (owner, known) in [(false, true), (true, true), (false, false)] {
			let ctx = egui::Context::default();
			design::apply(&ctx);
			let mut state = test_support::chat_demo_state();
			let guild = Id(10);
			let mut snapshot = test_support::permission_snapshot(&state);
			for permissions in &mut snapshot.guilds {
				permissions.owner = known.then_some(if owner {
					state.user.as_ref().unwrap().id
				} else {
					Id(u64::MAX)
				});
				if let Some(roles) = &mut permissions.roles {
					for role in roles {
						role.bits = 0;
					}
				}
			}
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::Permissions(client_core::permissions::Event::Snapshot(
					snapshot,
				)),
			});
			let mut menu = ServerMenu::default();
			let output = ctx.run_ui(egui::RawInput::default(), |ui| {
				ui.set_width(232.0);
				menu.settings_item(ui, &state, guild);
				menu.leave_item(ui, &mut state, guild);
			});
			let mut text = vec![];
			for shape in &output.shapes {
				labels(&shape.shape, &mut text);
			}
			assert_eq!(
				text.iter().any(|(label, _)| label == "Server Settings"),
				owner && known
			);
			assert_eq!(
				text.iter().any(|(label, _)| label == "Leave server"),
				!owner && known
			);
			assert!(menu.settings_requested.is_none() && menu.dialog.is_none());
			output.drop_without_applying_deltas();
		}
	}
	#[test]
	fn server_menu_requires_explicit_invite_and_leave_confirmation() {
		for (light, width) in [(false, 320.0), (true, 320.0), (false, 960.0), (true, 960.0)] {
			for action in ["Create invite", "Leave server"] {
				let ctx = egui::Context::default();
				design::apply(&ctx);
				ctx.set_visuals(if light {
					egui::Visuals::light()
				} else {
					egui::Visuals::dark()
				});
				let mut state = test_support::chat_demo_state();
				let mut menu = ServerMenu::default();
				let mut commands = vec![];
				let (button, _) = frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
				if light {
					button.request_focus();
					frame(
						&ctx,
						width,
						&mut menu,
						&mut state,
						vec![Event::Key {
							key: egui::Key::Enter,
							physical_key: None,
							pressed: true,
							repeat: false,
							modifiers: egui::Modifiers::NONE,
						}],
						&mut commands,
					);
				} else {
					for pressed in [true, false] {
						frame(
							&ctx,
							width,
							&mut menu,
							&mut state,
							pointer(button.rect.center(), pressed),
							&mut commands,
						);
					}
				}
				let (_, text) = frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
				assert!(commands.is_empty());
				let position = text
					.iter()
					.find(|(t, _)| t == action)
					.unwrap_or_else(|| panic!("Missing {action}: {text:?}"))
					.1
					.center();
				for pressed in [true, false] {
					frame(
						&ctx,
						width,
						&mut menu,
						&mut state,
						pointer(position, pressed),
						&mut commands,
					);
				}
				let (_, text) = frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
				assert_eq!(
					commands.len(),
					usize::from(action == "Create invite"),
					"Create invite is deliberate; Leave still requires confirmation"
				);
				if action == "Create invite" {
					assert!(
						text.iter()
							.any(|(t, _)| t.starts_with("Invite friends to "))
					);
					// The title sits beside the dialog icon; body sections share one left edge.
					let body = text
						.iter()
						.find(|(t, _)| t == "Recipients will land in")
						.unwrap()
						.1;
					let footer = text
						.iter()
						.find(|(t, _)| t == "OR, SEND A SERVER INVITE LINK TO A FRIEND")
						.unwrap()
						.1;
					assert!(
						(body.left() - footer.left()).abs() < 1.0,
						"body sections align left: {body:?} {footer:?}"
					);
				}
				if action == "Leave server" {
					let position = text
						.iter()
						.rev()
						.find(|(t, _)| t == "Leave Server")
						.unwrap()
						.1
						.center();
					for pressed in [true, false] {
						frame(
							&ctx,
							width,
							&mut menu,
							&mut state,
							pointer(position, pressed),
							&mut commands,
						);
					}
				}
				assert_eq!(
					commands.len(),
					1,
					"one explicit confirmation sends one command"
				);
				assert!(matches!(&commands[0], Command::ServerAction { .. }));
				frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
				assert_eq!(commands.len(), 1);
				if action == "Create invite" {
					let Command::ServerAction { action, request } = commands[0] else {
						unreachable!()
					};
					state.apply(client_core::Envelope {
						generation: state.generation,
						event: client_core::Event::ServerAction(
							client_core::server_actions::Event::Written {
								action,
								request,
								result: Ok(Some("synthetic-invite".into())),
							},
						),
					});
					let (_, text) =
						frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
					let copy = text.iter().find(|(t, _)| t == "Copy").unwrap().1;
					assert!(
						copy.left() >= 0.0 && copy.right() <= width,
						"copy stays inside the viewport"
					);
					for pressed in [true, false] {
						frame(
							&ctx,
							width,
							&mut menu,
							&mut state,
							pointer(copy.center(), pressed),
							&mut commands,
						);
					}
					assert!(menu.invite.copied);
					assert_eq!(commands.len(), 1, "copying does not create another invite");
				}
				state.generation += 1;
				frame(&ctx, width, &mut menu, &mut state, vec![], &mut commands);
				assert!(menu.dialog.is_none(), "old account dialogs close");
			}
		}
	}
}
