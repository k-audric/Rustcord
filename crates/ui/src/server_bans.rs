//! Server bans list, search, unban confirmation, and ban-by-ID modal.
use crate::{avatars::Avatars, design, dialog, icons};
use client_core::{Command, State};
use model::{Id, User, server_admin::Action};

const DELETE_HISTORY: [(u32, &str); 4] = [
	(0, "moderation-delete-none"),
	(3600, "moderation-delete-hour"),
	(86_400, "moderation-delete-day"),
	(604_800, "moderation-delete-week"),
];

#[derive(Default)]
pub(super) struct BansUi {
	guild: Option<Id>,
	search: String,
	ban_dialog_open: bool,
	ban_id: String,
	ban_delete_choice: usize,
	ban_reason: String,
	unban_target: Option<User>,
	unban_reason: String,
	reload_after_ban: bool,
}

impl BansUi {
	pub fn sync(&mut self, state: &State, guild: Id) {
		if self.guild != Some(guild) {
			*self = Self {
				guild: Some(guild),
				..Self::default()
			};
		}
		if self.reload_after_ban
			&& !state.server_admin.pending
			&& !matches!(state.server_admin.guild, Some(g) if g != guild)
		{
			// Kept armed until load() queues the refresh below.
		}
	}

	pub fn load(&mut self, state: &mut State, guild: Id) -> Option<Command> {
		if !state.can_open_ban_settings(guild) || state.server_admin.pending {
			return None;
		}
		let need_initial =
			state.server_admin.guild != Some(guild) || state.server_admin.bans.is_none();
		let need_reload = self.reload_after_ban && state.server_admin.error.is_none();
		if !need_initial && !need_reload {
			self.reload_after_ban = false;
			return None;
		}
		self.reload_after_ban = false;
		let query = self.search.trim().to_owned();
		state.request_server_admin(
			guild,
			Action::LoadBans {
				after: None,
				search: (!query.is_empty()).then_some(query),
			},
		)
	}

	pub fn overlay_open(&self) -> bool {
		self.ban_dialog_open || self.unban_target.is_some()
	}

	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let page = (state.server_admin.guild == Some(guild))
			.then(|| state.server_admin.bans.clone())
			.flatten();
		let first_load = crate::server_admin::first_load(state, page.is_some());
		ui.spacing_mut().item_spacing.y = 10.0;
		egui::Frame::new()
			.inner_margin(egui::Margin {
				right: dialog::SCROLL_GUTTER as i8,
				..Default::default()
			})
			.show(ui, |ui| {
				design::page_header(
					ui,
					"Bans",
					Some(
						"Review banned accounts, search bans, unban users, or ban a user by their ID.",
					),
					|ui| {
						if ui
							.add_enabled_ui(!state.server_admin.pending, |ui| {
								design::outline_icon_button(ui, icons::Icon::Reload, "Reload")
							})
							.inner
							.on_hover_text("Reload ban list")
							.clicked()
						{
							let query = self.search.trim().to_owned();
							if let Some(cmd) = state.request_server_admin(
								guild,
								Action::LoadBans {
									after: None,
									search: (!query.is_empty()).then_some(query),
								},
							) {
								commands.push(cmd);
							}
						}
						if ui
							.add_enabled_ui(!state.server_admin.pending, |ui| {
								design::button(ui, "Ban User by ID", design::ButtonKind::Danger)
							})
							.inner
							.clicked()
						{
							self.ban_dialog_open = true;
							self.ban_id.clear();
							self.ban_delete_choice = 0;
							self.ban_reason.clear();
						}
						if state.server_admin.pending && !first_load {
							design::header_status(
								ui,
								if state.server_admin.saving {
									"Saving…"
								} else {
									"Loading…"
								},
							);
						}
					},
				);
			});

		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 8.0;
			let search_w = (ui.available_width() - dialog::SCROLL_GUTTER - 96.0).max(160.0);
			let (search_changed, enter) = ui
				.allocate_ui(egui::vec2(search_w, design::BUTTON_HEIGHT), |ui| {
					let resp = design::search_input(
						ui,
						&mut self.search,
						"Search banned users by name or user ID…",
						100,
					);
					(
						resp.changed(),
						resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)),
					)
				})
				.inner;
			let cleared_to_empty = search_changed && self.search.is_empty();
			let trigger_search = enter
				|| cleared_to_empty
				|| ui
					.add_enabled_ui(!state.server_admin.pending, |ui| {
						design::button(ui, "Search", design::ButtonKind::Outline)
					})
					.inner
					.clicked();
			if trigger_search {
				let query = self.search.trim().to_owned();
				if let Some(cmd) = state.request_server_admin(
					guild,
					Action::LoadBans {
						after: None,
						search: (!query.is_empty()).then_some(query),
					},
				) {
					commands.push(cmd);
				}
			}
		});

		if let Some(error) = state.server_admin.error {
			egui::Frame::NONE
				.inner_margin(egui::Margin {
					right: dialog::SCROLL_GUTTER as i8,
					..Default::default()
				})
				.show(ui, |ui| {
					ui.set_width(ui.available_width());
					dialog::notice(ui, dialog::Level::Error, error);
				});
		}

		let Some(page) = page else {
			if first_load {
				egui::Frame::NONE
					.inner_margin(egui::Margin {
						right: dialog::SCROLL_GUTTER as i8,
						..Default::default()
					})
					.show(ui, |ui| {
						ui.set_width(ui.available_width());
						pending_bans(ui);
					});
			}
			return;
		};

		egui::ScrollArea::vertical()
			.id_salt(("server-bans-scroll", guild))
			.auto_shrink([false, false])
			.show(ui, |ui| {
				egui::Frame::NONE
					.inner_margin(egui::Margin {
						right: crate::dialog::SCROLL_GUTTER as i8,
						..Default::default()
					})
					.show(ui, |ui| {
						ui.set_width(ui.available_width());
						ui.spacing_mut().item_spacing.y = 8.0;
						if page.items.is_empty() {
							design::card(ui, |ui| {
								design::empty_state(
									ui,
									icons::Icon::ShieldWarning,
									if page.search.is_empty() {
										"No banned accounts in this server."
									} else {
										"No banned accounts matched your search."
									},
									"",
								);
							});
							return;
						}
						for entry in &page.items {
							design::card(ui, |ui| {
								ui.horizontal(|ui| {
									ui.spacing_mut().item_spacing.x = 10.0;
									avatars.show(ui, &entry.user, 32.0, state.demo);
									let action_w = 96.0;
									let text_w = (ui.available_width() - action_w - 10.0).max(80.0);
									let name_font =
										egui::FontId::new(14.0, design::semibold_family(ui.ctx()));
									let reason_font = egui::FontId::proportional(12.5);
									let stack_h = ui.fonts_mut(|f| {
										f.row_height(&name_font) + 2.0 + f.row_height(&reason_font)
									});
									let top_pad =
										((design::BUTTON_HEIGHT - stack_h) * 0.5).max(0.0);
									let (slot, _) = ui.allocate_exact_size(
										egui::vec2(text_w, design::BUTTON_HEIGHT),
										egui::Sense::hover(),
									);
									design::in_rect_builder(
										ui,
										egui::UiBuilder::new()
											.max_rect(egui::Rect::from_min_max(
												egui::pos2(slot.left(), slot.top() + top_pad),
												slot.max,
											))
											.layout(egui::Layout::top_down(egui::Align::LEFT)),
										|ui| {
											ui.set_width(text_w);
											ui.spacing_mut().item_spacing.y = 2.0;
											ui.horizontal(|ui| {
												ui.add(
													egui::Label::new(
														egui::RichText::new(&entry.user.name)
															.font(name_font)
															.color(colors.text_strong),
													)
													.truncate(),
												);
												ui.label(
													egui::RichText::new(format!(
														"({})",
														entry.user.id
													))
													.size(12.0)
													.color(colors.muted),
												);
											});
											let reason_text = entry
												.reason
												.as_deref()
												.unwrap_or("No reason provided");
											ui.add(
												egui::Label::new(
													egui::RichText::new(reason_text)
														.font(reason_font)
														.color(if entry.reason.is_some() {
															colors.text
														} else {
															colors.muted
														}),
												)
												.truncate(),
											);
										},
									);
									ui.allocate_ui_with_layout(
										egui::vec2(
											ui.available_width().max(action_w),
											design::BUTTON_HEIGHT,
										),
										egui::Layout::right_to_left(egui::Align::Center),
										|ui| {
											if ui
												.add_enabled_ui(!state.server_admin.pending, |ui| {
													design::button(
														ui,
														"Unban",
														design::ButtonKind::Outline,
													)
												})
												.inner
												.clicked()
											{
												self.unban_target = Some(entry.user.clone());
												self.unban_reason.clear();
											}
										},
									);
								});
							});
						}
						if page.has_more && page.search.is_empty() {
							let after = page.items.last().map(|r| r.user.id);
							if ui
								.add_enabled_ui(!state.server_admin.pending, |ui| {
									design::button(
										ui,
										"Load More Bans",
										design::ButtonKind::Outline,
									)
								})
								.inner
								.clicked()
								&& let Some(cmd) = state.request_server_admin(
									guild,
									Action::LoadBans {
										after,
										search: None,
									},
								) {
								commands.push(cmd);
							}
						}
					});
			});
	}

	pub fn overlays(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		guild: Id,
		commands: &mut Vec<Command>,
	) {
		if self.ban_dialog_open {
			let parsed_id = self
				.ban_id
				.trim()
				.parse::<u64>()
				.ok()
				.filter(|&v| v > 0)
				.map(Id);
			let delete_seconds = DELETE_HISTORY
				.get(self.ban_delete_choice)
				.map_or(0, |d| d.0);
			let reason_trimmed = self.ban_reason.trim().to_owned();
			let reason = (!reason_trimmed.is_empty()).then_some(reason_trimmed);
			let allowed = parsed_id.is_some_and(|user| {
				!state.server_admin.pending
					&& state.server_admin_action_allowed(
						guild,
						&Action::BanById {
							user,
							delete_seconds,
							reason: reason.clone(),
						},
					)
			});
			let mut confirmed = false;
			let mut cancelled = false;
			let response = dialog::Dialog::new("ban-user-by-id", "Ban User by ID")
				.subtitle(
					"Ban a Discord account by its numeric ID, even if they are not currently in the server.",
				)
				.width(440.0)
				.danger()
				.show(ctx, |d| {
					d.content(|ui| {
						ui.spacing_mut().item_spacing.y = 10.0;
						dialog::label(ui, "Discord User ID");
						dialog::input(
							ui,
							egui::TextEdit::singleline(&mut self.ban_id)
								.align(egui::Align2::LEFT_CENTER)
								.hint_text("e.g. 123456789012345678")
								.char_limit(32),
						);
						if !self.ban_id.trim().is_empty() && parsed_id.is_none() {
							dialog::notice(
								ui,
								dialog::Level::Warning,
								"Enter a valid positive numeric user ID.",
							);
						} else if let Some(uid) = parsed_id
							&& !state.can_ban_by_id(guild, uid)
						{
							dialog::notice(
								ui,
								dialog::Level::Warning,
								"You cannot ban yourself, the server owner, or a member with an equal or higher role.",
							);
						}
						dialog::label(ui, "moderation-delete-history");
						let selected_label = DELETE_HISTORY
							.get(self.ban_delete_choice)
							.map_or("", |d| d.1);
						design::Select::from_id_salt("ban-by-id-delete-history")
							.selected_text(crate::i18n::translate_if_key(selected_label))
							.width(ui.available_width())
							.show_ui(ui, |ui| {
								for (index, (_, key)) in DELETE_HISTORY.iter().enumerate() {
									ui.selectable_value(
										&mut self.ban_delete_choice,
										index,
										crate::i18n::translate_if_key(key),
									);
								}
							});
						dialog::label(ui, "Audit Log Reason (optional)");
						dialog::input(
							ui,
							egui::TextEdit::singleline(&mut self.ban_reason)
								.align(egui::Align2::LEFT_CENTER)
								.hint_text("Optional reason for the audit log")
								.char_limit(model::server_admin::MAX_AUDIT_REASON_CHARS),
						);
					});
					d.footer(|ui| {
						ui.add_enabled_ui(allowed, |ui| {
							confirmed =
								dialog::action(ui, "Ban User", dialog::Action::Danger).clicked();
						});
						cancelled = dialog::action(
							ui,
							"server-admin-dialog-cancel",
							dialog::Action::Neutral,
						)
						.clicked();
					});
				});
			if confirmed
				&& let Some(user) = parsed_id
				&& let Some(cmd) = state.request_server_admin(
					guild,
					Action::BanById {
						user,
						delete_seconds,
						reason,
					},
				) {
				commands.push(cmd);
				self.ban_dialog_open = false;
				self.reload_after_ban = true;
			} else if cancelled || response.close {
				self.ban_dialog_open = false;
			}
		}

		if let Some(target) = self.unban_target.clone() {
			let reason_trimmed = self.unban_reason.trim().to_owned();
			let reason = (!reason_trimmed.is_empty()).then_some(reason_trimmed);
			let reason_valid = reason
				.as_deref()
				.is_none_or(model::server_admin::valid_audit_reason);
			let mut confirmed = false;
			let mut cancelled = false;
			let response = dialog::Dialog::new("confirm-unban", format!("Unban {}?", target.name))
				.subtitle("Remove the ban so this user can rejoin this server.")
				.width(420.0)
				.danger()
				.show(ctx, |d| {
					d.content(|ui| {
						ui.spacing_mut().item_spacing.y = 8.0;
						dialog::label(ui, "Audit Log Reason (optional)");
						dialog::input(
							ui,
							egui::TextEdit::singleline(&mut self.unban_reason)
								.align(egui::Align2::LEFT_CENTER)
								.hint_text("Optional reason for the audit log")
								.char_limit(model::server_admin::MAX_AUDIT_REASON_CHARS),
						);
					});
					d.footer(|ui| {
						ui.add_enabled_ui(!state.server_admin.pending && reason_valid, |ui| {
							confirmed =
								dialog::action(ui, "Unban", dialog::Action::Danger).clicked();
						});
						cancelled = dialog::action(
							ui,
							"server-admin-dialog-cancel",
							dialog::Action::Neutral,
						)
						.clicked();
					});
				});
			if confirmed
				&& let Some(cmd) = state.request_server_admin(
					guild,
					Action::Unban {
						user: target.id,
						reason,
					},
				) {
				commands.push(cmd);
				self.unban_target = None;
			} else if cancelled || response.close {
				self.unban_target = None;
			}
		}
	}
}

fn pending_bans(ui: &mut egui::Ui) {
	use crate::skeleton::{bar, circle, custom, outline, visible_count, width_factor};
	for index in 0..visible_count(ui, design::BUTTON_HEIGHT + 36.0, 6) {
		let factor = width_factor(index);
		design::card(ui, |ui| {
			let card_w = ui.available_width();
			custom(
				ui,
				if index == 0 { "Loading…" } else { "" },
				egui::vec2(card_w, design::BUTTON_HEIGHT),
				|painter, rect, fill| {
					let left = rect.left();
					circle(
						painter,
						fill,
						egui::pos2(left + 16.0, rect.center().y),
						16.0,
					);
					let text_left = left + 42.0;
					let max_text = (rect.width() - 148.0).max(80.0);
					bar(
						painter,
						fill,
						egui::pos2(text_left, rect.top() + 5.0),
						egui::vec2((max_text * 0.42 * factor).max(76.0), 12.0),
					);
					bar(
						painter,
						fill,
						egui::pos2(text_left, rect.top() + 23.0),
						egui::vec2((max_text * 0.65 * factor).max(100.0), 10.0),
					);
					outline(
						painter,
						fill,
						egui::Rect::from_min_size(
							egui::pos2(rect.right() - 74.0, rect.top()),
							egui::vec2(74.0, design::BUTTON_HEIGHT),
						),
						8.0,
					);
				},
			);
		});
	}
}
