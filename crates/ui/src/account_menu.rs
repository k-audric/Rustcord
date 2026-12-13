//! Session-scoped account menu; the host owns presence publication.
use crate::{MessagingUi, design, dialog, icons, profiles};
use client_core::{Command, State};
use egui::{RichText, vec2};
use model::PresenceStatus;

#[derive(Default)]
pub(super) struct AccountMenu {
	open: bool,
	/// Set inside the popout: the popup owns `open` until its frame finishes.
	close: bool,
	generation: u64,
	draft: String,
	draft_emoji_name: Option<String>,
	draft_emoji_id: Option<model::Id>,
	emoji_picker: crate::emoji_picker::Picker,
	custom_open: bool,
	/// Chosen while the editor is open; only Apply commits it to a deadline.
	clear_after: ClearAfter,
}

/// Discord's own "Clear after" choices. The deadline is absolute once applied, so a status
/// set for an hour still clears an hour later even if the editor is reopened meanwhile.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ClearAfter {
	#[default]
	Never,
	Minutes30,
	Hour,
	Hours4,
	Today,
}

impl ClearAfter {
	const ALL: [Self; 5] = [
		Self::Never,
		Self::Minutes30,
		Self::Hour,
		Self::Hours4,
		Self::Today,
	];
	fn label(self) -> String {
		crate::i18n::translate_if_key(match self {
			Self::Never => "account-menu-label-don-t-clear",
			Self::Minutes30 => "account-menu-label-30-minutes",
			Self::Hour => "account-menu-label-1-hour",
			Self::Hours4 => "account-menu-label-4-hours",
			Self::Today => "account-menu-label-today",
		})
	}
	/// Absolute deadline in milliseconds since the Unix epoch; `None` never clears.
	fn deadline(self) -> Option<u64> {
		let now = crate::local_time::now();
		let seconds = match self {
			Self::Never => return None,
			Self::Minutes30 => now.unix_timestamp() + 30 * 60,
			Self::Hour => now.unix_timestamp() + 60 * 60,
			Self::Hours4 => now.unix_timestamp() + 4 * 60 * 60,
			// End of the local day, which is what Discord means by "Today".
			Self::Today => {
				let midnight = now.replace_time(time::Time::MIDNIGHT);
				(midnight + time::Duration::days(1)).unix_timestamp()
			}
		};
		u64::try_from(seconds).ok().map(|seconds| seconds * 1000)
	}
	/// Plain-language moment this choice lands on, for the line under the dropdown.
	fn clears_at(self) -> Option<String> {
		if self == Self::Never {
			return None;
		}
		let now = crate::local_time::now();
		let at = match self {
			Self::Never => return None,
			Self::Minutes30 => now + time::Duration::minutes(30),
			Self::Hour => now + time::Duration::hours(1),
			Self::Hours4 => now + time::Duration::hours(4),
			Self::Today => now.replace_time(time::Time::MIDNIGHT) + time::Duration::days(1),
		};
		let clock = crate::local_time::clock(at);
		Some(if at.date() == now.date() {
			format!(
				"{} {clock}",
				crate::i18n::translate("account-menu-clears-at-at")
			)
		} else {
			format!(
				"{} {clock} {}",
				crate::i18n::translate("account-menu-clears-at-at"),
				crate::i18n::translate("account-menu-clears-at-tomorrow")
			)
		})
	}
	/// Nearest choice for an existing deadline, so reopening the editor shows what is set.
	fn nearest(expires: Option<u64>) -> Self {
		let Some(expires) = expires else {
			return Self::Never;
		};
		Self::ALL
			.into_iter()
			.skip(1)
			.find(|choice| {
				choice
					.deadline()
					.is_some_and(|deadline| expires <= deadline)
			})
			.unwrap_or(Self::Today)
	}
}

impl AccountMenu {
	pub(super) fn is_open(&self) -> bool {
		self.open
	}
	pub(super) fn close(&mut self) {
		self.open = false;
		self.close = false;
	}
	/// Fixture-only: show the popout on the first frame of a demo capture.
	#[cfg(any(test, feature = "demo"))]
	pub(super) fn preview(&mut self, generation: u64) {
		self.open = true;
		self.generation = generation;
	}
	/// Fixture-only: open the custom-status editor over the popout.
	#[cfg(any(test, feature = "demo"))]
	pub(super) fn preview_editor(&mut self, generation: u64, draft: String) {
		self.preview(generation);
		self.clear_after = ClearAfter::Hour;
		self.draft = draft;
		self.custom_open = true;
	}
}

impl MessagingUi {
	pub fn adopt_account_presence(&mut self, presence: model::OwnPresence) {
		if presence.has_custom_status() && !presence.valid() {
			return;
		}
		if self.account_menu.draft == self.own_presence.custom_status
			&& self.account_menu.draft_emoji_name == self.own_presence.emoji_name
			&& self.account_menu.draft_emoji_id == self.own_presence.emoji_id
		{
			self.account_menu.draft.clone_from(&presence.custom_status);
			self.account_menu
				.draft_emoji_name
				.clone_from(&presence.emoji_name);
			self.account_menu.draft_emoji_id = presence.emoji_id;
			self.account_menu.clear_after = ClearAfter::nearest(presence.expires_at_ms);
		}
		self.own_presence_expires = presence.expires_at_ms;
		self.own_presence.expires_at_ms = presence.expires_at_ms;
		self.own_presence.status = presence.status;
		self.own_presence.custom_status = presence.custom_status;
		self.own_presence.emoji_name = presence.emoji_name;
		self.own_presence.emoji_id = presence.emoji_id;
	}

	/// The status to show the owner: Idle while inactivity applies to an Online choice.
	pub fn shown_presence_status(&self) -> PresenceStatus {
		if self.auto_idle_active && self.own_presence.status == PresenceStatus::Online {
			PresenceStatus::Idle
		} else {
			self.own_presence.status
		}
	}

	pub(super) fn account_menu(
		&mut self,
		anchor: &egui::Response,
		card_rect: egui::Rect,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		if self.account_menu.generation != state.generation {
			self.account_menu = AccountMenu {
				generation: state.generation,
				..Default::default()
			};
		}
		let was_open = self.account_menu.open;
		if anchor.clicked() {
			self.account_menu.open = !self.account_menu.open;
			profiles::reset_effect_clock(&anchor.ctx, 3);
			if !self.account_menu.open {
				self.guild_tag.close();
			}
			if self.account_menu.open {
				self.account_menu.draft = self.own_presence.custom_status.clone();
				self.account_menu
					.draft_emoji_name
					.clone_from(&self.own_presence.emoji_name);
				self.account_menu.draft_emoji_id = self.own_presence.emoji_id;
				self.profile.hide();
				let missing_cosmetics = state.own_profile.data.as_ref().is_some_and(|p| {
					(self.cosmetics.effects && p.effect_sku.is_some() && p.effect.is_none())
						|| (self.cosmetics.frames && p.frame_sku.is_some() && p.frame.is_none())
				});
				if (state.own_profile.data.is_none() || missing_cosmetics)
					&& !state.own_profile.loading
					&& let Some(command) = state.load_own_profile()
				{
					commands.push(command);
				}
			}
		}
		let colors = design::palette_for(&anchor.ctx);
		let theme = profiles::Theme::new(
			&colors,
			state
				.own_profile
				.data
				.as_ref()
				.and_then(|d| profiles::shown_theme_colors(&anchor.ctx, d)),
		);
		let mut open = self.account_menu.open;
		let id = anchor.id.with("account-menu");
		let popup_anchor = egui::PopupAnchor::ParentRect(card_rect);
		const GAP: f32 = 8.0;
		let available_height = popup_anchor.rect(id, &anchor.ctx).map_or(620.0, |rect| {
			(rect.top() - anchor.ctx.content_rect().top() - GAP - 8.0).max(180.0)
		});
		let close_behavior = if self.guild_tag.is_open() {
			egui::PopupCloseBehavior::IgnoreClicks
		} else {
			egui::PopupCloseBehavior::CloseOnClickOutside
		};
		let (opacity, settle_y) =
			crate::design::popout_entrance(&anchor.ctx, egui::Id::unique("account-menu-popup"));
		egui::Popup::from_response(anchor)
			.id(id)
			.anchor(popup_anchor)
			.gap((GAP - settle_y).max(0.0))
			.open_bool(&mut open)
			.align(egui::RectAlign::TOP_START)
			.close_behavior(close_behavior)
			.width(340.0)
			.frame(
				egui::Frame::new()
					.fill(egui::Color32::TRANSPARENT)
					.stroke(egui::Stroke::NONE)
					.shadow(egui::epaint::Shadow::NONE)
					.inner_margin(0)
					.corner_radius(profiles::RADIUS),
			)
			.show(|ui| {
				ui.multiply_opacity(opacity);
				ui.set_width(340.0);
				// Back frame layers sit behind the card; front frame layers and effect cover it.
				let frame_back = ui.painter().add(egui::Shape::Noop);
				let background = ui.painter().add(egui::Shape::Noop);
				{
					let visuals = ui.visuals_mut();
					visuals.override_text_color = Some(theme.text);
					visuals.hyperlink_color = theme.link;
					let widgets = &mut visuals.widgets;
					for widget in [
						&mut widgets.noninteractive,
						&mut widgets.inactive,
						&mut widgets.hovered,
						&mut widgets.active,
						&mut widgets.open,
					] {
						widget.fg_stroke.color = theme.text;
						widget.bg_stroke = egui::Stroke::NONE;
					}
					widgets.inactive.weak_bg_fill = theme.chip;
					widgets.hovered.weak_bg_fill = theme.chip_hover;
					widgets.active.weak_bg_fill = theme.chip_hover;
				}
				egui::ScrollArea::vertical()
					.min_scrolled_height(available_height)
					.max_height(available_height)
					.auto_shrink([false, true])
					.show(ui, |ui| {
						let gutter_w = (ui.available_width() - 10.0).max(80.0);
						ui.set_max_width(gutter_w);
						self.account_menu_contents(ui, state, &theme, commands)
					});
				let card_rect = ui.min_rect();
				ui.painter().set(background, theme.background(card_rect));
				ui.painter().rect_stroke(
					card_rect,
					profiles::RADIUS,
					egui::Stroke::new(1.0, theme.border),
					egui::StrokeKind::Inside,
				);
				if let Some(profile) = &state.own_profile.data {
					profiles::paint_collectibles(
						ui,
						&mut self.avatars,
						profile,
						card_rect,
						frame_back,
						(false, None, 3),
						state.demo,
					);
				}
			});
		self.account_menu.open = open && !std::mem::take(&mut self.account_menu.close);
		if was_open && !self.account_menu.open {
			profiles::reset_effect_clock(&anchor.ctx, 3);
			self.guild_tag.close();
		}
		if self.account_menu.custom_open {
			let ctx = anchor.ctx.clone();
			let response = crate::dialog::Dialog::new(
				"custom-status-editor",
				crate::i18n::translate("account-menu-account-menu-custom-status"),
			)
			.subtitle(crate::i18n::translate(
				"account-menu-account-menu-shown-next-to-your-name-across-discord",
			))
			.width(420.0)
			.show(&ctx, |d| {
				d.content(|ui| self.custom_status_editor(ui, state));
				d.footer(|ui| self.custom_status_actions(ui));
			});
			if response.close {
				self.account_menu.custom_open = false;
			}
		}
	}

	fn account_menu_contents(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		theme: &profiles::Theme,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let (banner, _) =
			ui.allocate_exact_size(vec2(ui.available_width(), 96.0), egui::Sense::hover());
		let corner = egui::CornerRadius {
			nw: profiles::RADIUS,
			ne: profiles::RADIUS,
			sw: 0,
			se: 0,
		};
		if let Some(profile) = &state.own_profile.data {
			self.avatars
				.paint_banner(ui, profile, banner, corner, state.demo);
		} else {
			ui.painter().rect_filled(
				banner,
				corner,
				design::mix(colors.accent, colors.base, 0.55),
			);
		}
		if let Some(user) = &state.user {
			let avatar = egui::Rect::from_min_size(
				banner.left_bottom() + vec2(14.0, -40.0),
				vec2(76.0, 76.0),
			);
			// Thick card-coloured ring, as Discord punches the avatar out of the banner.
			ui.painter()
				.circle_filled(avatar.center(), 44.0, theme.card);
			design::in_rect(ui, avatar, |ui| {
				self.avatars.with_avatar_animation(true, |avatars| {
					if let Some(profile) = &state.own_profile.data {
						avatars.show_profile_avatar(ui, profile, 76.0, state.demo)
					} else {
						avatars.show(ui, user, 76.0, state.demo)
					}
				});
			});
			// Same 6 px ring as the avatar, so the dot is cut out of the banner alike.
			let dot = avatar.right_bottom() - egui::Vec2::splat(12.0);
			ui.painter().circle_filled(dot, 17.5, theme.card);
			presence_dot(
				ui.painter(),
				dot,
				11.5,
				self.shown_presence_status(),
				theme.card,
			);
			ui.add_space((avatar.bottom() + 8.0 - ui.cursor().top()).max(0.0));
		} else {
			ui.add_space(12.0);
		}
		egui::Frame::new()
			.inner_margin(egui::Margin {
				left: 14,
				right: 14,
				top: 0,
				bottom: 14,
			})
			.show(ui, |ui| {
				ui.set_width(ui.available_width());
				self.account_identity_card(ui, state, theme, commands);
				if let Some(user) = &state.user {
					let guild = state
						.selected
						.and_then(|id| state.channel(id))
						.and_then(|c| c.guild);
					let (_, _, activities, _) = profiles::presence(state, user.id, guild);
					if !activities.is_empty() {
						ui.add_space(10.0);
						profiles::activity_list(
							ui,
							egui::Id::unique(("account-activity", user.id)),
							activities,
							&mut self.avatars,
							state.demo,
							(theme.panel, theme.muted),
						);
					}
				}
				ui.add_space(10.0);
				let section_card = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
					egui::Frame::new()
						.fill(theme.panel)
						.stroke(egui::Stroke::new(1.0, theme.divider))
						.corner_radius(10)
						.inner_margin(4)
						.show(ui, |ui| {
							ui.set_width(ui.available_width());
							ui.spacing_mut().item_spacing.y = 2.0;
							add(ui);
						});
				};
				let section_divider = |ui: &mut egui::Ui| {
					let (slot, _) = ui
						.allocate_exact_size(vec2(ui.available_width(), 5.0), egui::Sense::hover());
					ui.painter().hline(
						(slot.left() + 8.0)..=(slot.right() - 8.0),
						slot.center().y,
						egui::Stroke::new(1.0, theme.divider),
					);
				};
				section_card(ui, &mut |ui| {
					self.account_edit_profile_row(ui, theme);
					section_divider(ui);
					self.account_status_row(ui, theme);
					section_divider(ui);
					self.account_custom_status_row(ui, theme);
				});
				ui.add_space(8.0);
				section_card(ui, &mut |ui| {
					self.account_switcher(ui, state, theme);
					if let Some(user) = &state.user {
						section_divider(ui);
						self.account_copy_id_row(ui, user.id, theme);
					}
				});
			});
	}

	fn account_edit_profile_row(&mut self, ui: &mut egui::Ui, theme: &profiles::Theme) {
		if account_action_row(
			ui,
			theme,
			icons::Icon::Pencil,
			crate::i18n::translate("profiles-show-edit-profile"),
			0.0,
		)
		.clicked()
		{
			self.open_profile_settings();
			self.account_menu.close = true;
		}
	}

	fn account_copy_id_row(
		&mut self,
		ui: &mut egui::Ui,
		user_id: model::Id,
		theme: &profiles::Theme,
	) {
		if account_action_row(
			ui,
			theme,
			icons::Icon::Copy,
			crate::i18n::translate("server-admin-member-menu-copy-user-id"),
			0.0,
		)
		.clicked()
		{
			design::copy_text(ui.ctx(), user_id.to_string(), "Copied user ID");
			self.account_menu.close = true;
		}
	}

	/// Other accounts remembered on this device, plus a row to remember one more.
	fn account_switcher(&mut self, ui: &mut egui::Ui, state: &State, theme: &profiles::Theme) {
		let current = state.user.as_ref().map(|user| user.id);
		// Bounded by MAX_SAVED_ACCOUNTS; cloned so the avatar cache stays mutably borrowable.
		let others: Vec<model::SavedAccount> = self
			.accounts
			.iter()
			.filter(|account| Some(account.id) != current)
			.cloned()
			.collect();
		ui.add_space(4.0);
		egui::Frame::new()
			.inner_margin(egui::Margin::symmetric(8, 0))
			.show(ui, |ui| {
				ui.label(design::eyebrow(
					ui,
					crate::i18n::translate("account-menu-account-switcher-switch-accounts"),
					theme.muted,
				));
			});
		ui.add_space(2.0);
		for account in &others {
			self.account_switcher_row(ui, account, state.demo);
		}
		if account_action_row(
			ui,
			theme,
			icons::Icon::Plus,
			crate::i18n::translate("account-menu-account-switcher-add-an-account"),
			0.0,
		)
		.clicked()
		{
			self.add_account_requested = true;
			self.account_menu.close = true;
		}
	}

	/// One saved account: click to switch, trailing bin to forget it on this device.
	fn account_switcher_row(
		&mut self,
		ui: &mut egui::Ui,
		account: &model::SavedAccount,
		demo: bool,
	) {
		let colors = design::palette(ui);
		let (rect, _) =
			ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::hover());
		let bin = egui::Rect::from_center_size(
			egui::pos2(rect.right() - 20.0, rect.center().y),
			egui::Vec2::splat(28.0),
		);
		let user = account.user();
		let avatar = egui::Rect::from_center_size(
			egui::pos2(rect.left() + 22.0, rect.center().y),
			egui::Vec2::splat(32.0),
		);
		let name_font = egui::FontId::new(14.0, design::medium_family(ui.ctx()));
		let handle_font = egui::FontId::proportional(12.0);
		let stack_h = ui.fonts_mut(|f| f.row_height(&name_font) + f.row_height(&handle_font));
		let top_pad = ((44.0 - stack_h) * 0.5).max(0.0);
		let text = egui::Rect::from_min_max(
			egui::pos2(rect.left() + 48.0, rect.top() + top_pad),
			egui::pos2(bin.left() - 8.0, rect.bottom()),
		);
		let row_id = ui.scope_id().with(("switch-account", account.id.0));
		let bin_id = ui.scope_id().with(("forget-account", account.id.0));
		let over_bin = ui.rect_contains_pointer(bin);
		let bin_t = ui.ctx().animate_bool_with_time(
			bin_id.with("hot"),
			over_bin,
			design::motion_time(ui, if over_bin { 0.06 } else { 0.11 }),
		);
		let row_hot = ui.rect_contains_pointer(rect);
		let row_t = ui.ctx().animate_bool_with_time(
			row_id.with("hot"),
			row_hot,
			design::motion_time(ui, if row_hot { 0.06 } else { 0.11 }),
		);
		let row_hover = ui.visuals().widgets.hovered.weak_bg_fill;
		let text_color = ui.visuals().text_color();
		if row_t > 0.01 {
			ui.painter()
				.rect_filled(rect, 8, row_hover.gamma_multiply(row_t));
		}
		design::in_rect(ui, avatar, |ui| {
			self.avatars.show_plain(ui, &user, 32.0, demo);
		});
		design::in_rect(ui, text, |ui| {
			ui.spacing_mut().item_spacing.y = 0.0;
			ui.add(
				egui::Label::new(
					RichText::new(account.label())
						.font(name_font.clone())
						.color(text_color),
				)
				.truncate()
				.selectable(false),
			);
			// The handle sits under the display name; the blank line keeps the row height when an
			// entry does not know it yet, instead of naming the account twice.
			ui.add(
				egui::Label::new(
					RichText::new(account.handle().unwrap_or_default())
						.font(handle_font.clone())
						.color(colors.muted),
				)
				.truncate()
				.selectable(false),
			);
		});
		if bin_t > 0.01 {
			ui.painter().circle_filled(
				bin.center(),
				14.0,
				colors.danger.gamma_multiply(0.16 * bin_t),
			);
		}
		// Same affordance as the sign-in screen's saved accounts.
		icons::paint(
			ui.painter(),
			icons::Icon::Close,
			bin.shrink(8.0),
			colors.muted.lerp_to_gamma(colors.danger, bin_t),
		);
		// Registered after the contents so the row, not a label, receives the click.
		let row = ui
			.interact(rect, row_id, egui::Sense::click())
			.on_hover_cursor(egui::CursorIcon::PointingHand);
		let forget = ui
			.interact(bin, bin_id, egui::Sense::click())
			.on_hover_cursor(egui::CursorIcon::PointingHand);
		if row.has_focus() {
			design::paint_focus_ring(ui, rect, 10);
		} else if forget.has_focus() {
			design::paint_focus_ring(ui, bin, 14);
		}
		row.widget_info(|| {
			egui::WidgetInfo::labeled(
				egui::Role::Button,
				true,
				format!(
					"{} {}",
					crate::i18n::translate("account-menu-account-switcher-row-switch-to"),
					account.label()
				),
			)
		});
		forget.widget_info(|| {
			egui::WidgetInfo::labeled(
				egui::Role::Button,
				true,
				format!(
					"{} {}",
					crate::i18n::translate("account-menu-account-switcher-row-forget"),
					account.label()
				),
			)
		});
		let forget = forget.on_hover_text(crate::i18n::translate(
			"account-menu-account-switcher-row-forget-this-account-on-this-device",
		));
		if forget.clicked() {
			self.forget_account_requested = Some(account.id);
			self.account_menu.close = true;
		} else if row.clicked() {
			self.switch_account_requested = Some(account.id);
			self.account_menu.close = true;
		}
	}

	fn account_identity_card(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		theme: &profiles::Theme,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		ui.spacing_mut().item_spacing.y = 4.0;
		let profile = state.own_profile.data.as_ref();
		let name = profile
			.and_then(|p| p.global_name.as_deref())
			.or_else(|| state.user.as_ref().map(|u| u.name.as_str()))
			.map(str::to_owned)
			.unwrap_or_else(|| crate::i18n::translate("your-account"));
		let styled_user = profile.map(|p| &p.user).or(state.user.as_ref());
		crate::name_styles::label(
			ui,
			styled_user.and_then(crate::name_styles::style),
			&name,
			egui::FontId::new(20.0, design::semibold_family(ui.ctx())),
			None,
			theme.card,
			theme.text,
			egui::Sense::hover(),
			true,
		);
		let clan = profile
			.and_then(|p| p.clan.as_ref())
			.or_else(|| state.user.as_ref().and_then(|u| u.primary_guild.as_deref()))
			.filter(|_| !self.avatars.cosmetics.hide_clan_tags)
			.cloned();
		let catalog = profile.and_then(|p| p.badge_catalog.as_deref());
		let icon_badges: Vec<_> = profile
			.map(|p| model::badges::displayed_badges(&p.badges, catalog))
			.unwrap_or_default()
			.into_iter()
			.filter(|b| b.icon_key().is_some())
			.collect();
		let mut clicked_clan = None;
		if let Some(profile) = profile {
			ui.scope(|ui| {
				ui.spacing_mut().interact_size.y = profiles::IDENTITY_CHIP_HEIGHT;
				ui.horizontal_wrapped(|ui| {
					ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
					let username = ui
						.add(
							egui::Label::new(
								design::medium(ui, &profile.username, 13.5).color(theme.muted),
							)
							.selectable(false)
							.sense(egui::Sense::click())
							.extend(),
						)
						.on_hover_cursor(egui::CursorIcon::PointingHand)
						.on_hover_text("Copy username");
					if username.clicked() {
						design::copy_text(ui.ctx(), profile.username.clone(), "Copied username");
					}
					if !profile.pronouns.is_empty() {
						ui.add(
							egui::Label::new(
								design::medium(ui, format!("• {}", profile.pronouns), 13.5)
									.color(theme.muted),
							)
							.selectable(false)
							.extend(),
						);
					}
					if let Some(clan) = &clan {
						let resp =
							profiles::clan_chip(ui, theme, &mut self.avatars, clan, state.demo);
						if resp.clicked() {
							clicked_clan = Some((clan.clone(), resp.rect));
						}
					}
					profiles::badges_pill(
						ui,
						theme,
						&mut self.avatars,
						&icon_badges,
						catalog,
						state.demo,
					);
				});
			});
		} else if state.own_profile.loading {
			// Keep the shown profile on reloads instead of flashing a skeleton.
			let font = egui::FontId::new(14.0, design::medium_family(ui.ctx()));
			let height = ui.fonts_mut(|fonts| fonts.row_height(&font).round());
			crate::skeleton::custom(
				ui,
				&crate::i18n::translate("account-menu-account-identity-card-loading-profile"),
				vec2(ui.available_width(), height),
				|painter, rect, fill| {
					crate::skeleton::bar(
						painter,
						fill,
						egui::pos2(rect.left(), rect.center().y - 5.0),
						vec2(96.0_f32.min(rect.width()), 10.0),
					);
				},
			);
		}
		if let Some((clan, rect)) = clicked_clan {
			self.open_guild_tag(ui.ctx(), clan, rect, state, commands);
		}
		if self.own_presence.has_custom_status() {
			ui.add_space(4.0);
			egui::Frame::new()
				.fill(theme.panel)
				.stroke(egui::Stroke::new(1.0, theme.divider))
				.corner_radius(8)
				.inner_margin(egui::Margin::symmetric(10, 6))
				.show(ui, |ui| {
					ui.set_width(ui.available_width());
					let status_text = self.own_presence.formatted_custom_status();
					if let Some(eid) = self.own_presence.emoji_id
						&& let Some(image) =
							self.avatars
								.custom_emoji(ui.ctx(), eid, true, 16.0, state.demo)
					{
						ui.horizontal(|ui| {
							ui.spacing_mut().item_spacing.x = 6.0;
							ui.add(image.fit_to_exact_size(egui::Vec2::splat(16.0)));
							if !self.own_presence.custom_status.is_empty() {
								ui.add(
									egui::Label::new(
										RichText::new(&self.own_presence.custom_status)
											.size(13.5)
											.color(theme.text),
									)
									.wrap(),
								);
							}
						});
					} else {
						ui.add(
							egui::Label::new(
								RichText::new(status_text).size(13.5).color(theme.text),
							)
							.wrap(),
						);
					}
				});
		}
		if let Some(error) = state.own_profile.error {
			ui.add_space(6.0);
			ui.add(egui::Label::new(RichText::new(error).size(12.0).color(colors.danger)).wrap());
			if ui
				.button(crate::i18n::translate(
					"account-menu-account-identity-card-reload-profile",
				))
				.clicked()
				&& let Some(command) = state.load_own_profile()
			{
				commands.push(command);
			}
		}
	}

	/// Presence row: status dot, label and a chevron opening the status menu.
	fn account_status_row(&mut self, ui: &mut egui::Ui, theme: &profiles::Theme) {
		let status = self.own_presence.status;
		let label = design::medium(
			ui,
			crate::i18n::translate_if_key(presence_status_key(status)),
			14.0,
		)
		.color(theme.text);
		let open_id = ui.scope_id().with("status-menu-open");
		let open_prev = ui
			.ctx()
			.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
		let (response, inner) = ui
			.scope(|ui| {
				let width = ui.available_width();
				ui.spacing_mut().button_padding = vec2(34.0, 9.0);
				ui.visuals_mut().widgets.open.weak_bg_fill = theme.chip_hover;
				egui::containers::menu::MenuButton::from_button(
					egui::Button::new(())
						.left_text(label)
						.frame_when_inactive(open_prev)
						.corner_radius(8)
						.min_size(vec2(width, 36.0)),
				)
				.ui(ui, |ui| self.presence_menu(ui))
			})
			.inner;
		ui.ctx()
			.data_mut(|d| d.insert_temp(open_id, inner.is_some()));
		let rect = response.rect;
		let hot = response.hovered() || response.has_focus() || inner.is_some();
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("status-row-hot"),
			hot,
			design::motion_time(ui, if hot { 0.06 } else { 0.11 }),
		);
		let background = theme.panel.lerp_to_gamma(theme.chip_hover, hover_t);
		presence_dot(
			ui.painter(),
			egui::pos2(rect.left() + 17.0, rect.center().y),
			5.0,
			status,
			background,
		);
		icons::paint(
			ui.painter(),
			icons::Icon::ChevronRight,
			egui::Rect::from_center_size(
				egui::pos2(rect.right() - 18.0, rect.center().y),
				egui::Vec2::splat(16.0),
			),
			theme.muted.lerp_to_gamma(theme.text, hover_t),
		);
		if response.has_focus() {
			design::paint_focus_ring(ui, rect, 10);
		}
		response.on_hover_cursor(egui::CursorIcon::PointingHand);
	}

	fn presence_menu(&mut self, ui: &mut egui::Ui) {
		let colors = design::palette(ui);
		design::fade_popout(ui);
		ui.set_width(260.0_f32.min(ui.ctx().content_rect().width() - 48.0));
		for status in PresenceStatus::ALL {
			let label = crate::i18n::translate_if_key(presence_status_key(status));
			let description = crate::i18n::translate_if_key(match status {
				PresenceStatus::DoNotDisturb => {
					"account-menu-presence-menu-you-will-not-receive-desktop-notifications"
				}
				PresenceStatus::Invisible => "account-menu-presence-menu-you-will-appear-offline",
				_ => "",
			});
			let height = if description.is_empty() { 40.0 } else { 62.0 };
			let (rect, response) =
				ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
			let active = status == self.own_presence.status;
			let hot = response.hovered() || response.has_focus();
			let hover_t = ui.ctx().animate_bool_with_time(
				response.id.with("presence-row-hot"),
				hot && !active,
				design::motion_time(ui, if hot { 0.06 } else { 0.11 }),
			);
			let fill = if active {
				Some(colors.selected)
			} else if hover_t > 0.01 {
				Some(
					ui.visuals()
						.widgets
						.hovered
						.weak_bg_fill
						.gamma_multiply(hover_t),
				)
			} else {
				None
			};
			if let Some(fill) = fill {
				ui.painter().rect_filled(rect, 8, fill);
			}
			if response.has_focus() {
				design::paint_focus_ring(ui, rect, 10);
			}
			response.widget_info(|| {
				egui::WidgetInfo::selected(egui::Role::Button, true, active, &label)
			});
			let x = rect.left() + 34.0;
			let y = rect.top() + if description.is_empty() { 11.0 } else { 10.0 };
			let background = if active {
				colors.selected
			} else {
				ui.visuals()
					.window_fill
					.lerp_to_gamma(ui.visuals().widgets.hovered.weak_bg_fill, hover_t)
			};
			presence_dot(
				ui.painter(),
				egui::pos2(rect.left() + 17.0, rect.center().y),
				5.0,
				status,
				background,
			);
			ui.painter().text(
				egui::pos2(x, y),
				egui::Align2::LEFT_TOP,
				&label,
				egui::FontId::new(14.0, design::medium_family(ui.ctx())),
				colors.text_strong,
			);
			if active {
				icons::paint(
					ui.painter(),
					icons::Icon::Check,
					egui::Rect::from_center_size(
						egui::pos2(rect.right() - 16.0, rect.center().y),
						egui::Vec2::splat(14.0),
					),
					colors.accent,
				);
			}
			if !description.is_empty() {
				let galley = ui.painter().layout(
					description,
					egui::FontId::proportional(12.0),
					colors.muted,
					(rect.width() - if active { 64.0 } else { 46.0 }).max(80.0),
				);
				ui.painter()
					.galley(egui::pos2(x, y + 22.0), galley, colors.muted);
			}
			if response
				.on_hover_cursor(egui::CursorIcon::PointingHand)
				.clicked()
			{
				if self.own_presence.status != status {
					self.own_presence.status = status;
					self.own_presence_changed = true;
				}
				ui.close();
			}
			if status == PresenceStatus::Online {
				ui.separator();
			}
		}
	}

	fn account_custom_status_row(&mut self, ui: &mut egui::Ui, theme: &profiles::Theme) {
		let set = self.own_presence.has_custom_status();
		let label = crate::i18n::translate_if_key(if set {
			"account-menu-custom-status-edit"
		} else {
			"account-menu-custom-status-set"
		});
		let icon = if set {
			icons::Icon::Pencil
		} else {
			icons::Icon::Smile
		};
		if !set {
			if account_action_row(ui, theme, icon, label, 0.0).clicked() {
				self.open_custom_status_editor();
			}
			return;
		}
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 4.0;
			if account_action_row(ui, theme, icon, label, 30.0).clicked() {
				self.open_custom_status_editor();
			}
			if icons::button(
				ui,
				icons::Icon::Close,
				26.0,
				&crate::i18n::translate("profiles-status-clear"),
			)
			.clicked()
			{
				self.clear_custom_status();
			}
		});
	}
	/// Opens the custom status dialog on the current status, as its pencil does.
	pub(super) fn open_custom_status_editor(&mut self) {
		self.account_menu
			.draft
			.clone_from(&self.own_presence.custom_status);
		self.account_menu
			.draft_emoji_name
			.clone_from(&self.own_presence.emoji_name);
		self.account_menu.draft_emoji_id = self.own_presence.emoji_id;
		self.account_menu.clear_after = ClearAfter::nearest(self.own_presence_expires);
		self.account_menu.custom_open = true;
	}
	/// Clears the custom status and its deadline; the presence update follows.
	pub(super) fn clear_custom_status(&mut self) {
		self.account_menu.draft.clear();
		self.account_menu.draft_emoji_name = None;
		self.account_menu.draft_emoji_id = None;
		self.account_menu.emoji_picker.reset();
		self.account_menu.clear_after = ClearAfter::Never;
		self.own_presence_expires = None;
		self.own_presence.expires_at_ms = None;
		if self.own_presence.has_custom_status() {
			self.own_presence.custom_status.clear();
			self.own_presence.emoji_name = None;
			self.own_presence.emoji_id = None;
			self.own_presence_changed = true;
		}
	}
	/// "Clear after" dropdown, matching the presence rows: value on the left, chevron right.
	fn clear_after_row(&mut self, ui: &mut egui::Ui) -> egui::Response {
		let colors = design::palette(ui);
		let chosen = self.account_menu.clear_after;
		let label = design::medium(ui, chosen.label(), 14.0).color(colors.text_strong);
		let bg = ui.painter().add(egui::Shape::Noop);
		let open_id = ui.scope_id().with("clear-after-open");
		let open_prev = ui
			.ctx()
			.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
		let (response, inner) = ui
			.scope(|ui| {
				let width = ui.available_width();
				ui.spacing_mut().button_padding = vec2(14.0, 10.0);
				egui::containers::menu::MenuButton::from_button(
					egui::Button::new(())
						.left_text(label)
						.frame_when_inactive(false)
						.corner_radius(8)
						.min_size(vec2(width, 44.0)),
				)
				.ui(ui, |ui| {
					design::fade_popout(ui);
					ui.set_width(220.0_f32.min(ui.ctx().content_rect().width() - 48.0));
					for choice in ClearAfter::ALL {
						let picked = choice == chosen;
						let response = ui.add_sized(
							[ui.available_width(), 36.0],
							egui::Button::new(())
								.left_text(
									design::medium(ui, choice.label(), 14.0)
										.color(colors.text_strong),
								)
								.frame_when_inactive(picked)
								.corner_radius(6),
						);
						if response.clicked() {
							self.account_menu.clear_after = choice;
							ui.close();
						}
					}
				})
			})
			.inner;
		let open = inner.is_some();
		ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
		let rect = response.rect;
		let hot = response.hovered() || response.has_focus() || open;
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("clear-after-hot"),
			hot,
			design::motion_time(ui, if hot { 0.06 } else { 0.11 }),
		);
		ui.painter().set(
			bg,
			egui::Shape::rect_filled(rect, 8, colors.base.lerp_to_gamma(colors.hover, hover_t)),
		);
		let rim = if open || response.has_focus() {
			egui::Stroke::new(1.25, colors.accent)
		} else {
			design::hairline(ui)
		};
		ui.painter()
			.rect_stroke(rect, 8, rim, egui::StrokeKind::Inside);
		let open_t = ui.ctx().animate_bool_with_time_and_easing(
			open_id.with("rot"),
			open || open_prev,
			design::motion_time(ui, if open { 0.16 } else { 0.12 }),
			egui::emath::easing::cubic_out,
		);
		icons::paint_rotated(
			ui.painter(),
			icons::Icon::ChevronDown,
			egui::Rect::from_center_size(
				egui::pos2(rect.right() - 18.0, rect.center().y),
				egui::Vec2::splat(14.0),
			),
			colors.muted.lerp_to_gamma(colors.text_strong, open_t),
			open_t * std::f32::consts::PI,
		);
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	}

	/// Live preview, bounded field and footer actions, styled like Discord's dialog.
	fn custom_status_editor(&mut self, ui: &mut egui::Ui, state: &mut State) {
		let colors = design::palette(ui);
		let draft = self.account_menu.draft.trim().to_owned();
		let draft_emoji_id = self.account_menu.draft_emoji_id;
		let draft_emoji_name = self.account_menu.draft_emoji_name.clone();
		let has_any = !draft.is_empty() || draft_emoji_id.is_some() || draft_emoji_name.is_some();
		egui::Frame::new()
			.fill(colors.base)
			.stroke(design::hairline(ui))
			.corner_radius(10)
			.inner_margin(12)
			.show(ui, |ui| {
				ui.set_width(ui.available_width());
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = 10.0;
					let name = if let Some(user) = &state.user {
						self.avatars.show(ui, user, 40.0, state.demo);
						state
							.own_profile
							.data
							.as_ref()
							.and_then(|p| p.global_name.as_deref())
							.unwrap_or(user.name.as_str())
							.to_owned()
					} else {
						design::avatar(ui, &crate::i18n::translate("pending-show-you"), 40.0);
						crate::i18n::translate("your-account")
					};
					let width = ui.available_width();
					ui.vertical(|ui| {
						ui.set_width(width);
						ui.spacing_mut().item_spacing.y = 2.0;
						ui.add(
							egui::Label::new(
								design::semibold(ui, &name, 15.0).color(colors.text_strong),
							)
							.truncate(),
						);
						if !has_any {
							ui.add(
								egui::Label::new(
									RichText::new(crate::i18n::translate(
										"account-menu-custom-status-editor-no-custom-status",
									))
									.size(13.0)
									.color(colors.muted),
								)
								.truncate(),
							);
						} else {
							ui.horizontal(|ui| {
								ui.spacing_mut().item_spacing.x = 5.0;
								if let Some(eid) = draft_emoji_id {
									if let Some(image) = self.avatars.custom_emoji(
										ui.ctx(),
										eid,
										true,
										16.0,
										state.demo,
									) {
										ui.add(image.fit_to_exact_size(egui::Vec2::splat(16.0)));
									} else if let Some(name) = draft_emoji_name.as_deref() {
										ui.label(
											RichText::new(format!(":{name}:"))
												.size(13.0)
												.color(colors.muted),
										);
									}
								} else if let Some(name) = draft_emoji_name.as_deref() {
									ui.label(RichText::new(name).size(14.0).color(colors.text));
								}
								if !draft.is_empty() {
									ui.add(
										egui::Label::new(
											RichText::new(draft.clone())
												.size(13.0)
												.color(colors.text),
										)
										.truncate(),
									);
								}
							});
						}
					});
				});
			});
		ui.add_space(16.0);
		let label = dialog::label(ui, "account-menu-custom-status-editor-status-text");
		let picker_channel = state.selected.unwrap_or(model::Id(0));
		let has_emoji = self.account_menu.draft_emoji_id.is_some()
			|| self.account_menu.draft_emoji_name.is_some();
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 8.0;
			let emoji_id = ui.make_persistent_id("custom-status-emoji-btn");
			let (emoji_rect, emoji_btn) =
				ui.allocate_exact_size(vec2(40.0, 38.0), egui::Sense::click());
			let emoji_btn = emoji_btn.on_hover_text("Choose status emoji");
			let emoji_hot = ui.ctx().animate_bool_with_time(
				emoji_id,
				emoji_btn.hovered() || emoji_btn.has_focus(),
				ui.style().animation_time,
			);
			ui.painter().rect(
				emoji_rect,
				8,
				colors.base.lerp_to_gamma(colors.hover, emoji_hot),
				if emoji_btn.has_focus() {
					egui::Stroke::new(1.5, colors.accent)
				} else {
					design::hairline(ui)
				},
				egui::StrokeKind::Inside,
			);
			let emoji_center = emoji_rect.center();
			if let Some(eid) = self.account_menu.draft_emoji_id {
				if let Some(image) =
					self.avatars
						.custom_emoji(ui.ctx(), eid, true, 20.0, state.demo)
				{
					image.paint_at(
						ui,
						egui::Rect::from_center_size(emoji_center, egui::Vec2::splat(20.0)),
					);
				} else if let Some(name) = self.account_menu.draft_emoji_name.as_deref() {
					ui.painter().text(
						emoji_center,
						egui::Align2::CENTER_CENTER,
						format!(":{}:", name.chars().take(2).collect::<String>()),
						egui::FontId::proportional(11.0),
						colors.text_strong,
					);
				}
			} else if let Some(unicode) = self.account_menu.draft_emoji_name.as_deref() {
				ui.painter().text(
					emoji_center,
					egui::Align2::CENTER_CENTER,
					unicode,
					egui::FontId::proportional(18.0),
					colors.text_strong,
				);
			} else {
				icons::paint(
					ui.painter(),
					icons::Icon::Smile,
					egui::Rect::from_center_size(emoji_center, egui::Vec2::splat(17.0)),
					colors.muted,
				);
			}
			if emoji_btn.clicked() {
				if self.account_menu.emoji_picker.choosing() {
					self.account_menu
						.emoji_picker
						.dismiss(state, &mut Vec::new());
				} else {
					self.account_menu.emoji_picker.open_choice(
						state,
						picker_channel,
						&emoji_btn,
						has_emoji,
					);
				}
			}
			if let Some(choice) = self.account_menu.emoji_picker.show_choice(
				ui,
				state,
				picker_channel,
				&mut self.avatars,
				&emoji_btn,
			) {
				match choice {
					Some(emoji) => {
						self.account_menu.draft_emoji_name = emoji.name;
						self.account_menu.draft_emoji_id = emoji.id;
					}
					None => {
						self.account_menu.draft_emoji_name = None;
						self.account_menu.draft_emoji_id = None;
					}
				}
			}
			ui.vertical(|ui| {
				ui.set_width(ui.available_width());
				dialog::input(
					ui,
					egui::TextEdit::singleline(&mut self.account_menu.draft)
						.align(egui::Align2::LEFT_CENTER)
						.id_salt(("account-custom-status", state.generation))
						.hint_text(crate::i18n::translate(
							"account-menu-custom-status-editor-what-s-on-your-mind",
						))
						.char_limit(128),
				)
				.labelled_by(label.id);
			});
		});
		let (_, valid, _) = self.custom_status_draft();
		ui.add_space(4.0);
		// A bounded row: a bare right-to-left layout here takes the dialog's whole remaining
		// height and the size never settles.
		ui.horizontal(|ui| {
			ui.set_height(14.0);
			ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
				let used = self.account_menu.draft.chars().count();
				ui.label(
					RichText::new(format!("{used}/128"))
						.size(12.0)
						.color(if used > 112 {
							colors.danger
						} else {
							colors.muted
						}),
				);
			});
		});
		ui.add_space(12.0);
		let label = dialog::label(ui, "account-menu-custom-status-editor-clear-after");
		self.clear_after_row(ui).labelled_by(label.id);
		// The deadline is local to this client, so name the moment rather than implying
		// Discord will clear it for you.
		if let Some(clears) = self.account_menu.clear_after.clears_at() {
			dialog::hint(
				ui,
				&format!(
					"{} {clears}.",
					crate::i18n::translate("account-menu-custom-status-editor-rustcord-clears-it")
				),
			);
		}
		if !valid {
			ui.add_space(8.0);
			dialog::notice(
				ui,
				dialog::Level::Error,
				"account-menu-custom-status-editor-use-up-to-128-characters-without-control-characters",
			);
		}
		if !self.own_presence_status.is_empty() {
			dialog::hint(ui, self.own_presence_status);
		}
	}

	/// Trimmed draft, whether it is publishable, and whether it differs from what is live.
	fn custom_status_draft(&self) -> (String, bool, bool) {
		let draft = self.account_menu.draft.trim().to_owned();
		let draft_emoji_name = self.account_menu.draft_emoji_name.clone();
		let draft_emoji_id = self.account_menu.draft_emoji_id;
		let has_any = !draft.is_empty() || draft_emoji_name.is_some() || draft_emoji_id.is_some();
		let valid = model::OwnPresence {
			status: self.own_presence.status,
			custom_status: draft.clone(),
			emoji_name: draft_emoji_name,
			emoji_id: draft_emoji_id,
			expires_at_ms: None,
		}
		.valid();
		let changed = draft != self.own_presence.custom_status
			|| self.account_menu.draft_emoji_name != self.own_presence.emoji_name
			|| self.account_menu.draft_emoji_id != self.own_presence.emoji_id
			|| (has_any
				&& ClearAfter::nearest(self.own_presence_expires) != self.account_menu.clear_after);
		(draft, valid, changed)
	}

	/// Footer actions: Apply publishes the draft, Clear removes the live status.
	fn custom_status_actions(&mut self, ui: &mut egui::Ui) {
		let (draft, valid, changed) = self.custom_status_draft();
		if ui
			.add_enabled_ui(valid && changed, |ui| {
				dialog::action(
					ui,
					"account-menu-custom-status-actions-apply",
					dialog::Action::Primary,
				)
			})
			.inner
			.clicked()
		{
			self.own_presence.custom_status = draft;
			self.own_presence
				.emoji_name
				.clone_from(&self.account_menu.draft_emoji_name);
			self.own_presence.emoji_id = self.account_menu.draft_emoji_id;
			self.account_menu
				.draft
				.clone_from(&self.own_presence.custom_status);
			self.own_presence_expires = self
				.own_presence
				.has_custom_status()
				.then(|| self.account_menu.clear_after.deadline())
				.flatten();
			self.own_presence.expires_at_ms = self.own_presence_expires;
			self.own_presence_changed = true;
		}
		let clearable = self.own_presence.has_custom_status()
			|| !self.account_menu.draft.is_empty()
			|| self.account_menu.draft_emoji_name.is_some()
			|| self.account_menu.draft_emoji_id.is_some();
		if ui
			.add_enabled_ui(clearable, |ui| {
				dialog::action(
					ui,
					"account-menu-custom-status-actions-clear",
					dialog::Action::Outline,
				)
			})
			.inner
			.clicked()
		{
			self.clear_custom_status();
		}
	}
}

pub(super) fn presence_status_key(status: PresenceStatus) -> &'static str {
	match status {
		PresenceStatus::Online => "status-online",
		PresenceStatus::Idle => "status-idle",
		PresenceStatus::DoNotDisturb => "status-dnd",
		PresenceStatus::Invisible => "account-menu-status-invisible",
	}
}

fn account_action_row(
	ui: &mut egui::Ui,
	theme: &profiles::Theme,
	icon: icons::Icon,
	label: String,
	right_reserve: f32,
) -> egui::Response {
	let width = (ui.available_width() - right_reserve).max(60.0);
	let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), egui::Sense::click());
	let hot = response.hovered() || response.has_focus();
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("acct-menu-hot"),
		hot,
		design::motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	if response.is_pointer_button_down_on() {
		ui.painter()
			.rect_filled(rect, 8, design::palette(ui).selected);
	} else if hover_t > 0.01 {
		ui.painter()
			.rect_filled(rect, 8, theme.chip_hover.gamma_multiply(hover_t));
	}
	if response.has_focus() {
		design::paint_focus_ring(ui, rect, 10);
	}
	icons::paint(
		ui.painter(),
		icon,
		egui::Rect::from_center_size(
			egui::pos2(rect.left() + 17.0, rect.center().y),
			egui::Vec2::splat(16.0),
		),
		theme.muted.lerp_to_gamma(theme.text, hover_t),
	);
	let text_x = rect.left() + 34.0;
	let max_w = (rect.right() - 10.0 - text_x).max(16.0);
	let mut job = egui::text::LayoutJob::simple_singleline(
		label.clone(),
		egui::FontId::new(14.0, design::medium_family(ui.ctx())),
		theme.text,
	);
	job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
	let galley = ui.painter().layout_job(job);
	ui.painter().galley(
		egui::pos2(text_x, rect.center().y - galley.size().y * 0.5),
		galley,
		theme.text,
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
	response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Presence dot with Discord's status glyphs punched out in the surface colour.
fn presence_dot(
	painter: &egui::Painter,
	center: egui::Pos2,
	radius: f32,
	status: PresenceStatus,
	background: egui::Color32,
) {
	profiles::paint_status(
		painter,
		center,
		radius,
		status.wire(),
		false,
		(background, 0.0),
	);
}

#[cfg(test)]
mod tests {
	use super::*;
	use egui::{Event, Pos2, Rect};

	fn frame(
		ctx: &egui::Context,
		view: &mut MessagingUi,
		state: &mut State,
		size: egui::Vec2,
		events: Vec<Event>,
	) -> Vec<(String, Rect)> {
		let mut text = vec![];
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
				events,
				..Default::default()
			},
			|ui| {
				egui::Panel::bottom("test-account-footer").show(ui, |ui| {
					let mut commands = vec![];
					view.account_card(ui, state, &mut commands);
					assert!(commands.is_empty());
				});
			},
		);
		fn collect(shape: &egui::Shape, labels: &mut Vec<(String, Rect)>) {
			match shape {
				egui::Shape::Text(t) => labels.push((
					t.galley.job.text.clone(),
					Rect::from_min_size(t.pos, t.galley.size()),
				)),
				egui::Shape::Vec(shapes) => {
					for shape in shapes {
						collect(shape, labels);
					}
				}
				_ => {}
			}
		}
		for shape in &output.shapes {
			collect(&shape.shape, &mut text);
		}
		assert!(output.platform_output.commands.is_empty());
		output.drop_without_applying_deltas();
		text
	}
	fn click(
		ctx: &egui::Context,
		view: &mut MessagingUi,
		state: &mut State,
		size: egui::Vec2,
		position: Pos2,
	) {
		for pressed in [true, false] {
			frame(
				ctx,
				view,
				state,
				size,
				vec![
					Event::PointerMoved(position),
					Event::PointerButton {
						pos: position,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: egui::Modifiers::NONE,
					},
				],
			);
		}
	}
	fn locate(text: &[(String, Rect)], label: &str) -> Pos2 {
		text.iter()
			.find(|(text, _)| text == label)
			.unwrap_or_else(|| panic!("Missing {label}: {text:?}"))
			.1
			.center()
	}
	fn alt_account() -> model::SavedAccount {
		model::SavedAccount {
			id: model::Id(424_242),
			name: "synthetic-alt".into(),
			display: Some("Synthetic Alt".into()),
			avatar: None,
			discriminator: 0,
			has_token: true,
		}
	}

	#[test]
	fn switcher_lists_other_accounts_without_the_signed_in_one() {
		let size = vec2(340.0, 900.0);
		for demo in [true, false] {
			let ctx = egui::Context::default();
			design::apply(&ctx);
			let mut state = test_support::demo_state();
			state.demo = demo;
			let own = state.user.as_ref().unwrap().clone();
			state.own_profile.data = Some(profiles::synthetic(&own, None));
			// The signed-in account is remembered too, and never offered as a switch target.
			let mut view = MessagingUi {
				accounts: vec![
					model::SavedAccount {
						id: own.id,
						name: own.name.clone(),
						display: Some("Signed in already".into()),
						avatar: None,
						discriminator: own.discriminator,
						has_token: true,
					},
					alt_account(),
					// Recorded before the handle was kept: the display name must not repeat.
					model::SavedAccount {
						id: model::Id(424_243),
						name: "Synthetic Stale".into(),
						display: Some("Synthetic Stale".into()),
						..alt_account()
					},
				],
				..Default::default()
			};
			view.preview_account_menu(state.generation);
			for _ in 0..3 {
				frame(&ctx, &mut view, &mut state, size, vec![]);
			}
			let text = frame(&ctx, &mut view, &mut state, size, vec![]);
			let listed = |label: &str| text.iter().any(|(value, _)| value == label);
			assert!(listed("SWITCH ACCOUNTS"));
			assert!(listed("Synthetic Alt"));
			assert!(listed("synthetic-alt"));
			assert!(listed("Add an account"));
			assert_eq!(
				text.iter()
					.filter(|(value, _)| value == "Synthetic Stale")
					.count(),
				1,
				"an entry without a known handle must not name the account twice"
			);
			assert!(
				locate(&text, "Add an account").y - locate(&text, "Synthetic Alt").y >= 36.0,
				"Add an account row overlapped saved account rows: {text:?}"
			);
			// The signed-in account is remembered but never listed as a switch target.
			assert!(!listed("Signed in already"));
			click(
				&ctx,
				&mut view,
				&mut state,
				size,
				locate(&text, "Add an account"),
			);
			assert!(view.add_account_requested);
			assert!(!view.account_menu.open);
			assert_eq!(view.switch_account_requested, None);
		}
	}

	#[test]
	fn switcher_row_separates_switching_from_forgetting() {
		let account = alt_account();
		let row = |view: &mut MessagingUi, ctx: &egui::Context, events: Vec<Event>| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 120.0))),
					events,
					..Default::default()
				},
				|ui| {
					ui.scope_builder(
						egui::UiBuilder::new()
							.max_rect(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 44.0))),
						|ui| view.account_switcher_row(ui, &account, false),
					);
				},
			);
			output.drop_without_applying_deltas();
		};
		// The row spans the full width; the trailing bin owns only its own corner.
		for (position, switches) in [
			(Pos2::new(120.0, 22.0), true),
			(Pos2::new(280.0, 22.0), false),
		] {
			let ctx = egui::Context::default();
			design::apply(&ctx);
			let mut view = MessagingUi::default();
			// The pointer lands on widgets registered by an earlier frame.
			row(&mut view, &ctx, vec![]);
			for pressed in [true, false] {
				row(
					&mut view,
					&ctx,
					vec![
						Event::PointerMoved(position),
						Event::PointerButton {
							pos: position,
							button: egui::PointerButton::Primary,
							pressed,
							modifiers: egui::Modifiers::NONE,
						},
					],
				);
			}
			assert_eq!(
				view.switch_account_requested,
				switches.then_some(account.id)
			);
			assert_eq!(
				view.forget_account_requested,
				(!switches).then_some(account.id)
			);
			// The popout owns `open`; rows only ask it to close.
			assert!(view.account_menu.close);
		}
	}

	#[test]
	fn account_menu_opens_applies_clears_and_closes_across_themes_and_sizes() {
		for light in [false, true] {
			for size in [vec2(340.0, 760.0), vec2(760.0, 520.0)] {
				let ctx = egui::Context::default();
				ctx.set_theme(if light {
					egui::ThemePreference::Light
				} else {
					egui::ThemePreference::Dark
				});
				design::apply(&ctx);
				let mut state = test_support::demo_state();
				let own = state.user.as_ref().unwrap().clone();
				state.own_profile.data = Some(profiles::synthetic(&own, None));
				let mut view = MessagingUi::default();
				frame(&ctx, &mut view, &mut state, size, vec![]);
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				if light {
					for key in [egui::Key::Tab, egui::Key::Enter] {
						frame(
							&ctx,
							&mut view,
							&mut state,
							size,
							vec![Event::Key {
								key,
								physical_key: None,
								pressed: true,
								repeat: false,
								modifiers: egui::Modifiers::NONE,
							}],
						);
					}
				} else {
					click(&ctx, &mut view, &mut state, size, locate(&text, &own.name));
				}
				for _ in 0..3 {
					frame(&ctx, &mut view, &mut state, size, vec![]);
				}
				assert!(view.account_menu.open);
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				click(&ctx, &mut view, &mut state, size, locate(&text, "Online"));
				for _ in 0..3 {
					frame(&ctx, &mut view, &mut state, size, vec![]);
				}
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				for status in PresenceStatus::ALL {
					let p = locate(&text, status.label());
					assert!(Rect::from_min_size(Pos2::ZERO, size).contains(p));
				}
				click(
					&ctx,
					&mut view,
					&mut state,
					size,
					locate(&text, "Invisible"),
				);
				assert_eq!(view.own_presence.status, PresenceStatus::Invisible);
				assert!(std::mem::take(&mut view.own_presence_changed));
				view.account_menu.open = true;
				for _ in 0..3 {
					frame(&ctx, &mut view, &mut state, size, vec![]);
				}
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				click(
					&ctx,
					&mut view,
					&mut state,
					size,
					locate(&text, "Set a custom status"),
				);
				assert!(view.account_menu.custom_open);
				// A bounded draft is separate from the value published by the host.
				view.account_menu.draft = "  Synthetic status 🌙  ".into();
				assert!(view.own_presence.custom_status.is_empty());
				// Tall viewport keeps the editor in view; narrow/short mode additionally checks scrolling above.
				let size = vec2(size.x, 900.0);
				for _ in 0..3 {
					frame(&ctx, &mut view, &mut state, size, vec![]);
				}
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				click(&ctx, &mut view, &mut state, size, locate(&text, "Apply"));
				assert_eq!(view.own_presence.custom_status, "Synthetic status 🌙");
				assert!(std::mem::take(&mut view.own_presence_changed));
				let text = frame(&ctx, &mut view, &mut state, size, vec![]);
				click(&ctx, &mut view, &mut state, size, locate(&text, "Clear"));
				assert!(view.own_presence.custom_status.is_empty());
				assert!(view.own_presence_changed);
				frame(
					&ctx,
					&mut view,
					&mut state,
					size,
					vec![Event::Key {
						key: egui::Key::Escape,
						physical_key: None,
						pressed: true,
						repeat: false,
						modifiers: egui::Modifiers::NONE,
					}],
				);
				assert!(!view.account_menu.custom_open);
				view.account_menu.open = true;
				view.account_menu.draft = "Old account draft".into();
				state.generation += 1;
				frame(&ctx, &mut view, &mut state, size, vec![]);
				assert!(!view.account_menu.open && view.account_menu.draft.is_empty());
				assert!(view.take_avatar_requests().is_empty());
			}
		}
	}

	#[test]
	fn account_menu_copy_id_edit_profile_and_card_nameplate() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::demo_state();
		state.demo = false;
		if let Some(user) = state.user.as_mut() {
			user.cosmetics = Some(Box::new(test_support::synthetic_cosmetics()));
		}
		let own = state.user.as_ref().unwrap().clone();
		let mut synthetic = profiles::synthetic(&own, None);
		synthetic.clan = Some(model::ClanTag {
			guild: model::Id(77),
			tag: "zz1".into(),
			badge: None,
		});
		state.own_profile.data = Some(synthetic);
		let size = vec2(340.0, 900.0);

		let mut view = MessagingUi::default();
		// Discovery splash banners (512 px) must be accepted rather than dropped at the 128 px floor.
		let splash_key = "discovery-splash-7-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned();
		let _ = view.avatars.take_requests();
		let splash_color = egui::Color32::from_rgb(0x20, 0x80, 0x60);
		let input = || egui::RawInput {
			screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
			..Default::default()
		};
		ctx.run_ui(input(), |ui| {
			view.avatars.paint_banner_key(
				ui,
				&splash_key,
				Rect::from_min_size(Pos2::ZERO, vec2(296.0, 84.0)),
				egui::CornerRadius::ZERO,
				false,
			);
		})
		.drop_without_applying_deltas();
		assert!(view.avatars.take_requests().contains(&splash_key));
		view.avatars.accept(
			&ctx,
			splash_key.clone(),
			Some(egui::ColorImage::filled([512, 256], splash_color)),
		);
		let output = ctx.run_ui(input(), |ui| {
			view.avatars.paint_banner_key(
				ui,
				&splash_key,
				Rect::from_min_size(Pos2::ZERO, vec2(296.0, 84.0)),
				egui::CornerRadius::ZERO,
				false,
			);
		});
		let splash_shown = output.shapes.iter().any(|s| match &s.shape {
			egui::Shape::Mesh(_) => true,
			egui::Shape::Rect(r) => r.brush.is_some(),
			_ => false,
		});
		output.drop_without_applying_deltas();
		assert!(
			splash_shown,
			"discovery splash texture should be accepted and painted at 512px"
		);
		view.avatars.cosmetics = model::CosmeticPreferences::default();
		frame(&ctx, &mut view, &mut state, size, vec![]);
		assert!(
			!view
				.take_avatar_requests()
				.iter()
				.any(|k| k.starts_with("nameplate-"))
		);

		view.avatars.cosmetics = model::CosmeticPreferences::SHOWN;
		frame(&ctx, &mut view, &mut state, size, vec![]);
		assert!(
			view.take_avatar_requests()
				.iter()
				.any(|k| k.starts_with("nameplate-"))
		);

		view.preview_account_menu(state.generation);
		for _ in 0..3 {
			frame(&ctx, &mut view, &mut state, size, vec![]);
		}
		let text = frame(&ctx, &mut view, &mut state, size, vec![]);
		let username_rect = text
			.iter()
			.find(|(t, _)| t.starts_with("rustcord.preview"))
			.map(|(_, r)| *r)
			.expect("username in account menu");
		let tag_rect = text
			.iter()
			.find(|(t, _)| t == "zz1")
			.map(|(_, r)| *r)
			.expect("clan tag in account menu");
		assert!(
			(username_rect.center().y - tag_rect.center().y).abs() <= 1.5,
			"username ({:?}) and clan tag ({:?}) must share one horizontal row center",
			username_rect,
			tag_rect
		);
		click(
			&ctx,
			&mut view,
			&mut state,
			size,
			locate(&text, "Edit profile"),
		);
		assert!(view.settings.open);
		assert!(!view.account_menu.open);

		view.settings.open = false;
		view.preview_account_menu(state.generation);
		for _ in 0..3 {
			frame(&ctx, &mut view, &mut state, size, vec![]);
		}
		let text = frame(&ctx, &mut view, &mut state, size, vec![]);
		let copy_pos = locate(&text, "Copy User ID");
		let mut copied = Vec::new();
		for pressed in [true, false] {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
					events: vec![
						Event::PointerMoved(copy_pos),
						Event::PointerButton {
							pos: copy_pos,
							button: egui::PointerButton::Primary,
							pressed,
							modifiers: egui::Modifiers::NONE,
						},
					],
					..Default::default()
				},
				|ui| {
					egui::Panel::bottom("test-account-footer").show(ui, |ui| {
						let mut commands = vec![];
						view.account_card(ui, &mut state, &mut commands);
					});
				},
			);
			for command in &output.platform_output.commands {
				if let egui::OutputCommand::CopyText(text) = command {
					copied.push(text.clone());
				}
			}
			output.drop_without_applying_deltas();
		}
		assert_eq!(copied, vec![own.id.to_string()]);
		assert!(!view.account_menu.open);
	}
}
