//! Server AutoMod rules list, enable toggle, keyword rule creation, and deletion.
use crate::{design, dialog, icons};
use client_core::{Command, State};
use model::{Id, server_admin::Action};

#[derive(Default)]
pub(super) struct AutoModUi {
	guild: Option<Id>,
	create_open: bool,
	rule_name: String,
	keywords_csv: String,
	block_message: bool,
	delete_target: Option<(Id, String)>,
	toggling: Option<(Id, bool)>,
}

impl AutoModUi {
	pub fn sync(&mut self, guild: Id) {
		if self.guild != Some(guild) {
			*self = Self {
				guild: Some(guild),
				block_message: true,
				..Self::default()
			};
		}
	}

	pub fn load(&mut self, state: &mut State, guild: Id) -> Option<Command> {
		if !state.can_manage_guild(guild) || state.server_admin.pending {
			return None;
		}
		if state.server_admin.guild == Some(guild) && state.server_admin.automod.is_some() {
			return None;
		}
		state.request_server_admin(guild, Action::LoadAutoMod)
	}

	pub fn overlay_open(&self) -> bool {
		self.create_open || self.delete_target.is_some()
	}

	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		commands: &mut Vec<Command>,
	) {
		if !state.server_admin.pending || !state.server_admin.saving {
			self.toggling = None;
		}
		let colors = design::palette(ui);
		let rules = (state.server_admin.guild == Some(guild))
			.then(|| state.server_admin.automod.clone())
			.flatten();
		let first_load = crate::server_admin::first_load(state, rules.is_some());
		ui.spacing_mut().item_spacing.y = 10.0;
		egui::Frame::new()
			.inner_margin(egui::Margin {
				right: dialog::SCROLL_GUTTER as i8,
				..Default::default()
			})
			.show(ui, |ui| {
				design::page_header(
					ui,
					"AutoMod",
					Some("Automatically filter spam, mention floods, and custom blocked keywords."),
					|ui| {
						if ui
							.add_enabled_ui(!state.server_admin.pending, |ui| {
								design::outline_icon_button(ui, icons::Icon::Reload, "Reload")
							})
							.inner
							.on_hover_text("Reload AutoMod rules")
							.clicked()
							&& let Some(cmd) =
								state.request_server_admin(guild, Action::LoadAutoMod)
						{
							commands.push(cmd);
						}
						if ui
							.add_enabled_ui(!state.server_admin.pending, |ui| {
								design::button(
									ui,
									"Create Keyword Rule",
									design::ButtonKind::Primary,
								)
							})
							.inner
							.clicked()
						{
							self.create_open = true;
							self.rule_name.clear();
							self.keywords_csv.clear();
							self.block_message = true;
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

		let Some(rules) = rules else {
			if first_load {
				egui::Frame::NONE
					.inner_margin(egui::Margin {
						right: dialog::SCROLL_GUTTER as i8,
						..Default::default()
					})
					.show(ui, |ui| {
						ui.set_width(ui.available_width());
						pending_automod(ui);
					});
			}
			return;
		};

		egui::ScrollArea::vertical()
			.id_salt(("server-automod-scroll", guild))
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
						if rules.is_empty() {
							design::card(ui, |ui| {
								design::empty_state(
									ui,
									icons::Icon::ShieldWarning,
									"No AutoMod rules configured yet.",
									"",
								);
							});
							return;
						}
						for rule in &rules {
							let trigger_label = match rule.trigger_type {
								1 => "Keyword",
								3 => "Spam",
								4 => "Presets",
								5 => "Mention Spam",
								6 => "Member Profile",
								_ => "Custom",
							};
							design::card(ui, |ui| {
								ui.horizontal(|ui| {
									let controls_w = 140.0;
									let text_w = (ui.available_width() - controls_w).max(100.0);
									ui.allocate_ui_with_layout(
										egui::vec2(text_w, 0.0),
										egui::Layout::top_down(egui::Align::Min),
										|ui| {
											ui.set_width(text_w);
											ui.horizontal_wrapped(|ui| {
												ui.spacing_mut().item_spacing.x = 8.0;
												ui.label(
													design::semibold(ui, &rule.name, 14.5)
														.color(colors.text_strong),
												);
												egui::Frame::new()
													.fill(colors.base)
													.stroke(design::hairline(ui))
													.corner_radius(6)
													.inner_margin(egui::Margin::symmetric(6, 2))
													.show(ui, |ui| {
														ui.label(
															egui::RichText::new(trigger_label)
																.size(11.0)
																.color(colors.muted),
														);
													});
											});
											ui.add(
												egui::Label::new(
													egui::RichText::new(format!(
														"Actions: {}",
														rule.action_summary
													))
													.size(12.5)
													.color(colors.muted),
												)
												.wrap(),
											);
											if let Some(limit) = rule.mention_limit {
												ui.label(
													egui::RichText::new(format!(
														"Mention limit: {limit}"
													))
													.size(12.0)
													.color(colors.text),
												);
											}
											if !rule.keywords.is_empty() {
												let preview: String = rule
													.keywords
													.iter()
													.take(6)
													.cloned()
													.collect::<Vec<_>>()
													.join(", ");
												let suffix = if rule.keywords.len() > 6 {
													format!(" (+{} more)", rule.keywords.len() - 6)
												} else {
													String::new()
												};
												ui.add(
													egui::Label::new(
														egui::RichText::new(format!(
															"Keywords: {preview}{suffix}"
														))
														.size(12.0)
														.color(colors.text),
													)
													.wrap(),
												);
											}
										},
									);
									ui.with_layout(
										egui::Layout::right_to_left(egui::Align::Center),
										|ui| {
											ui.spacing_mut().item_spacing.x = 10.0;
											if ui
												.add_enabled_ui(!state.server_admin.pending, |ui| {
													icons::button(
														ui,
														icons::Icon::Trash,
														26.0,
														"Delete rule",
													)
												})
												.inner
												.clicked()
											{
												self.delete_target =
													Some((rule.id, rule.name.clone()));
											}
											let mut enabled = match self.toggling {
												Some((id, val)) if id == rule.id => val,
												_ => rule.enabled,
											};
											ui.add_enabled_ui(!state.server_admin.pending, |ui| {
												if design::switch_pill(ui, &mut enabled, &rule.name)
													.changed()
													&& let Some(cmd) = state.request_server_admin(
														guild,
														Action::ToggleAutoMod {
															id: rule.id,
															enabled,
														},
													) {
													self.toggling = Some((rule.id, enabled));
													commands.push(cmd);
												}
											});
										},
									);
								});
							});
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
		if self.create_open {
			let keywords: Vec<String> = self
				.keywords_csv
				.split([',', '\n'])
				.map(str::trim)
				.filter(|s| !s.is_empty())
				.map(str::to_owned)
				.collect();
			let action = Action::CreateAutoMod {
				name: self.rule_name.trim().to_owned(),
				keywords,
				block_message: self.block_message,
			};
			let valid =
				!state.server_admin.pending && state.server_admin_action_allowed(guild, &action);
			let mut confirmed = false;
			let mut cancelled = false;
			let response = dialog::Dialog::new("create-automod-rule", "Create Keyword Rule")
				.subtitle(
					"Block or flag messages containing matching keywords or wildcard patterns.",
				)
				.width(440.0)
				.show(ctx, |d| {
					d.content(|ui| {
						ui.spacing_mut().item_spacing.y = 10.0;
						dialog::label(ui, "Rule Name");
						dialog::input(
							ui,
							egui::TextEdit::singleline(&mut self.rule_name)
								.align(egui::Align2::LEFT_CENTER)
								.hint_text("e.g. Block Scam Domains")
								.char_limit(100),
						);
						dialog::label(ui, "Keywords (comma or newline separated)");
						dialog::input(
							ui,
							egui::TextEdit::multiline(&mut self.keywords_csv)
								.hint_text("free-nitro.*, *airdrop*, badword")
								.desired_rows(3)
								.char_limit(2000),
						);
						design::switch(
							ui,
							"Block matching messages",
							Some(
								"When off, sends a moderation alert instead of blocking the message.",
							),
							&mut self.block_message,
						);
					});
					d.footer(|ui| {
						ui.add_enabled_ui(valid, |ui| {
							confirmed = dialog::action(ui, "Create Rule", dialog::Action::Primary)
								.clicked();
						});
						cancelled = dialog::action(
							ui,
							"server-admin-dialog-cancel",
							dialog::Action::Neutral,
						)
						.clicked();
					});
				});
			if confirmed && let Some(cmd) = state.request_server_admin(guild, action) {
				commands.push(cmd);
				self.create_open = false;
			} else if cancelled || response.close {
				self.create_open = false;
			}
		}

		if let Some((id, name)) = self.delete_target.clone() {
			match dialog::Confirm::new(
				"delete-automod-rule",
				format!("Delete \"{name}\"?"),
				"This AutoMod rule will stop moderating messages in this server.",
			)
			.danger()
			.confirm_label("Delete Rule")
			.cancel_label("Cancel")
			.enabled(!state.server_admin.pending)
			.show(ctx)
			{
				Some(dialog::Choice::Confirmed) => {
					if let Some(cmd) =
						state.request_server_admin(guild, Action::DeleteAutoMod { id })
					{
						commands.push(cmd);
					}
					self.delete_target = None;
				}
				Some(dialog::Choice::Cancelled) => {
					self.delete_target = None;
				}
				None => {}
			}
		}
	}
}

fn pending_automod(ui: &mut egui::Ui) {
	use crate::skeleton::{bar, block, custom, visible_count, width_factor};
	for index in 0..visible_count(ui, 82.0, 5) {
		let factor = width_factor(index);
		design::card(ui, |ui| {
			let card_w = ui.available_width();
			custom(
				ui,
				if index == 0 { "Loading…" } else { "" },
				egui::vec2(card_w, 46.0),
				|painter, rect, fill| {
					let left = rect.left();
					let top = rect.top();
					let controls_w = 110.0;
					let max_text = (rect.width() - controls_w).max(80.0);
					let title_w = (max_text * 0.42 * factor).max(72.0);
					bar(
						painter,
						fill,
						egui::pos2(left, top + 2.0),
						egui::vec2(title_w, 12.0),
					);
					block(
						painter,
						fill.gamma_multiply(0.6),
						egui::Rect::from_min_size(
							egui::pos2(left + title_w + 8.0, top),
							egui::vec2(56.0, 16.0),
						),
						6.0,
					);
					bar(
						painter,
						fill,
						egui::pos2(left, top + 24.0),
						egui::vec2((max_text * 0.72 * factor).max(110.0), 10.0),
					);
					block(
						painter,
						fill,
						egui::Rect::from_center_size(
							egui::pos2(rect.right() - 20.0, rect.center().y),
							egui::vec2(40.0, 22.0),
						),
						11.0,
					);
				},
			);
		});
	}
}
