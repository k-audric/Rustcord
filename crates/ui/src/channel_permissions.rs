//! Channel and category overwrites share one bounded, unsaved settings draft.
use crate::{avatars::Avatars, design, dialog, icons};
use client_core::State;
use model::{Channel, Id, User, permissions as p};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct PermissionsUi {
	selected: Option<(u8, Id)>,
	search: String,
	permission_search: String,
	popup_opened: bool,
	advanced_collapsed: bool,
}

impl PermissionsUi {
	/// Render the channel permissions editor tabs and overwrite table.
	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: &Channel,
		avatars: &mut Avatars,
		rows: &mut Vec<p::Overwrite>,
	) {
		let Some(guild) = channel.guild else { return };
		let colors = design::palette(ui);
		let category = channel.kind == 4;
		if !category
			&& let Some((parent, parent_overwrites)) =
				state.category_permission_overwrites(channel.id)
		{
			let synced = p::overwrites_synced(rows, parent_overwrites);
			let diff_bits = overwrite_diff_bits(rows, parent_overwrites);
			let can_sync = !synced
				&& state.can_manage_channel_permissions(channel.id)
				&& parent_overwrites.len() <= p::MAX_OVERWRITES
				&& state.can_edit_channel_permission(channel.id, diff_bits);
			design::card(ui, |ui| {
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = 8.0;
					ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
						if !synced {
							let sync_btn = ui
								.add_enabled_ui(can_sync, |ui| {
									design::button(ui, "Sync Now", design::ButtonKind::Outline)
								})
								.inner;
							let sync_btn = if !can_sync {
								sync_btn.on_disabled_hover_text(
									"You lack permission to match every overwrite in this category.",
								)
							} else {
								sync_btn
							};
							if sync_btn.clicked() {
								rows.clear();
								rows.extend(
									parent_overwrites.iter().take(p::MAX_OVERWRITES).copied(),
								);
							}
						}
						ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
							ui.spacing_mut().item_spacing.x = 8.0;
							let (icon_rect, _) = ui
								.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
							let (icon, tint, prefix) = if synced {
								(
									icons::Icon::Check,
									colors.positive,
									"Permissions synced with category: ",
								)
							} else {
								(
									icons::Icon::ShieldWarning,
									colors.warning,
									"Permissions not synced with category: ",
								)
							};
							icons::paint(ui.painter(), icon, icon_rect, tint);
							let mut job = egui::text::LayoutJob::default();
							job.append(
								prefix,
								0.0,
								egui::TextFormat {
									font_id: egui::FontId::proportional(13.5),
									color: colors.text,
									..Default::default()
								},
							);
							job.append(
								&parent.name,
								0.0,
								egui::TextFormat {
									font_id: egui::FontId::new(
										13.5,
										design::semibold_family(ui.ctx()),
									),
									color: colors.text_strong,
									..Default::default()
								},
							);
							ui.add(egui::Label::new(job).wrap());
						});
					});
				});
			});
			ui.add_space(10.0);
		}
		let mut private = rows
			.iter()
			.any(|o| o.kind == 0 && o.id == guild && o.deny & p::VIEW_CHANNEL != 0);
		design::card(ui, |ui| {
			ui.add_enabled_ui(
				state.can_edit_channel_permission(channel.id, p::VIEW_CHANNEL)
					&& (rows.len() < p::MAX_OVERWRITES
						|| rows.iter().any(|o| o.kind == 0 && o.id == guild)),
				|ui| {
					if design::switch(
						ui,
						if category {
							"channel-permissions-show-private-category"
						} else {
							"channel-permissions-show-private-channel"
						},
						Some(if category {
							"channel-permissions-show-only-selected-members-and-roles-can-view-this-category-synced"
						} else {
							"channel-permissions-show-only-selected-members-and-roles-can-view-this-channel-administrators"
						}),
						&mut private,
					)
					.changed()
					{
						set_permission(rows, (0, guild), p::VIEW_CHANNEL, if private { -1 } else { 1 });
					}
				},
			);
		});
		if !state.can_manage_channel_permissions(channel.id) {
			dialog::hint(
				ui,
				"channel-permissions-show-you-need-manage-channels-and-manage-permissions-to-change-these",
			);
		}
		ui.add_space(16.0);
		if design::disclosure(
			ui,
			&crate::i18n::translate("channel-permissions-show-advanced-permissions"),
			!self.advanced_collapsed,
		)
		.clicked()
		{
			self.advanced_collapsed = !self.advanced_collapsed;
		}
		if self.advanced_collapsed {
			return;
		}
		ui.add_space(10.0);
		let selected = self.selected.get_or_insert((0, guild));
		if *selected != (0, guild) && !rows.iter().any(|o| (o.kind, o.id) == *selected) {
			*selected = (0, guild);
		}
		if ui.available_width() >= 600.0 {
			ui.horizontal_top(|ui| {
				ui.allocate_ui_with_layout(
					egui::vec2(204.0, 0.0),
					egui::Layout::top_down(egui::Align::Min),
					|ui| {
						ui.set_width(204.0);
						self.targets(ui, state, channel, avatars, rows, false);
					},
				);
				ui.add_space(18.0);
				let rem = ui.available_width().max(120.0);
				ui.allocate_ui_with_layout(
					egui::vec2(rem, 0.0),
					egui::Layout::top_down(egui::Align::Min),
					|ui| {
						ui.set_width(rem);
						self.permissions(ui, state, channel, rows);
					},
				);
			});
		} else {
			self.targets(ui, state, channel, avatars, rows, true);
			ui.add_space(16.0);
			self.permissions(ui, state, channel, rows);
		}
	}

	fn targets(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: &Channel,
		avatars: &mut Avatars,
		rows: &mut Vec<p::Overwrite>,
		stacked: bool,
	) {
		let guild = channel.guild.unwrap();
		let colors = design::palette(ui);
		let can_add_more =
			state.can_manage_channel_permissions(channel.id) && rows.len() < p::MAX_OVERWRITES;

		let (hdr_rect, _) =
			ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::empty());
		let label_galley = ui.painter().layout_no_wrap(
			"Roles/Members".to_owned(),
			egui::FontId::new(13.0, design::medium_family(ui.ctx())),
			colors.muted,
		);
		ui.painter().galley(
			egui::pos2(
				hdr_rect.left() + 8.0,
				hdr_rect.center().y - label_galley.size().y * 0.5,
			),
			label_galley,
			colors.muted,
		);

		let add_center = egui::pos2(hdr_rect.right() - 12.0, hdr_rect.center().y);
		let add_rect = egui::Rect::from_center_size(add_center, egui::Vec2::splat(24.0));
		let add_resp = ui
			.interact(
				add_rect,
				ui.scope_id().with("add-role-member"),
				if can_add_more {
					egui::Sense::click()
				} else {
					egui::Sense::hover()
				},
			)
			.on_hover_text("Add role or member");
		let add_resp = if can_add_more {
			add_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
		} else {
			add_resp
		};
		let add_hot = can_add_more && (add_resp.hovered() || add_resp.has_focus());
		let add_hover_t = ui.ctx().animate_bool_with_time(
			add_resp.id.with("hot"),
			add_hot,
			if add_hot {
				0.0
			} else {
				ui.style().animation_time
			},
		);
		let plus_color = if can_add_more {
			colors.muted.lerp_to_gamma(colors.text_strong, add_hover_t)
		} else {
			colors.muted.gamma_multiply(0.45)
		};
		if add_hover_t > 0.01 {
			ui.painter()
				.rect_filled(add_rect, 6, colors.hover.gamma_multiply(add_hover_t));
		}
		if add_resp.has_focus() {
			design::paint_focus_ring(ui, add_rect, 6);
		}
		icons::paint(
			ui.painter(),
			icons::Icon::Plus,
			egui::Rect::from_center_size(add_center, egui::Vec2::splat(13.0)),
			plus_color,
		);
		add_resp.widget_info(|| {
			egui::WidgetInfo::labeled(egui::Role::Button, can_add_more, "Add role or member")
		});

		let mut roles: Vec<&p::Role> = state
			.permissions
			.guilds
			.get(&guild)
			.and_then(|g| g.roles.as_deref())
			.unwrap_or_default()
			.iter()
			.filter(|r| r.id != guild)
			.collect();
		roles.sort_by(|a, b| b.cmp_hierarchy(a));

		let mut members: Vec<&User> = Vec::new();
		let mut seen_members = BTreeSet::new();
		for user in state
			.members
			.iter()
			.filter(|m| m.guild == Some(guild))
			.flat_map(|m| {
				m.slots.iter().flatten().filter_map(|slot| match slot {
					model::MemberSlot::Person(m) => Some(&m.user),
					_ => None,
				})
			})
			.chain(state.user.iter())
		{
			if seen_members.insert(user.id) {
				members.push(user);
			}
		}
		members.sort_by(|a, b| {
			a.name
				.to_lowercase()
				.cmp(&b.name.to_lowercase())
				.then_with(|| a.id.cmp(&b.id))
		});

		let mut pending_add = None;
		let popup_res = egui::Popup::menu(&add_resp)
			.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
			.show(|ui| {
				design::fade_popout(ui);
				ui.set_width(256.0);
				ui.spacing_mut().item_spacing.y = 4.0;
				ui.label(design::semibold(ui, "Add:", 14.5).color(colors.text_strong));
				let search_resp = design::input(
					ui,
					egui::TextEdit::singleline(&mut self.search)
						.align(egui::Align2::LEFT_CENTER)
						.hint_text("Role/Member")
						.char_limit(64)
						.desired_width(f32::INFINITY),
				);
				if !std::mem::replace(&mut self.popup_opened, true) {
					search_resp.request_focus();
				}
				let trimmed = self.search.trim().to_owned();
				let query = trimmed.to_lowercase();
				let parsed_id = trimmed.parse::<u64>().ok().filter(|id| {
					*id != 0
						&& Id(*id) != guild
						&& !roles.iter().any(|r| r.id == Id(*id))
						&& !rows.iter().any(|o| o.id == Id(*id))
				});
				if let Some(member_id) = parsed_id
					&& search_resp.lost_focus()
					&& ui.input(|i| i.key_pressed(egui::Key::Enter))
				{
					pending_add = Some((1, Id(member_id)));
					self.search.clear();
					ui.close();
				}
				ui.add_space(2.0);
				egui::ScrollArea::vertical()
					.id_salt("add-overwrite-list")
					.max_height(260.0)
					.show(ui, |ui| {
						ui.set_width(ui.available_width());
						ui.spacing_mut().item_spacing.y = 2.0;
						let mut shown = 0usize;
						if let Some(member_id) = parsed_id {
							shown += 1;
							let label = format!("Add Member ID {member_id}");
							let (rect, resp) = ui.allocate_exact_size(
								egui::vec2(ui.available_width(), 34.0),
								egui::Sense::click(),
							);
							if resp.hovered() || resp.has_focus() {
								ui.painter().rect_filled(rect, 7, colors.hover);
							}
							let galley = ui.painter().layout_no_wrap(
								label.clone(),
								egui::FontId::new(13.5, design::medium_family(ui.ctx())),
								colors.accent,
							);
							ui.painter().galley(
								egui::pos2(
									rect.left() + 10.0,
									rect.center().y - galley.size().y * 0.5,
								),
								galley,
								colors.accent,
							);
							if resp.clicked() {
								pending_add = Some((1, Id(member_id)));
								self.search.clear();
								ui.close();
							}
						}
						for role in roles.iter().filter(|r| {
							!rows.iter().any(|o| o.kind == 0 && o.id == r.id)
								&& r.name.to_lowercase().contains(&query)
						}) {
							shown += 1;
							let role_colors = role.colors();
							let dot_color = role_rgb(role_colors.primary);
							let (rect, _) = ui.allocate_exact_size(
								egui::vec2(ui.available_width(), 34.0),
								egui::Sense::hover(),
							);
							let row_id = ui.scope_id().with(("add-role-opt", role.id));
							let resp = ui.interact(rect, row_id, egui::Sense::click());
							let hot = resp.hovered() || resp.has_focus();
							let row_bg = if hot {
								if role_colors.primary != 0 {
									colors
										.hover
										.lerp_to_gamma(dot_color.gamma_multiply(0.16), 0.35)
								} else {
									colors.hover
								}
							} else {
								colors.base
							};
							if hot {
								ui.painter().rect_filled(rect, 7, row_bg);
							}
							let dot_center = egui::pos2(rect.left() + 15.0, rect.center().y);
							if role_colors.primary != 0 {
								ui.painter().circle_filled(
									dot_center,
									7.5,
									dot_color.gamma_multiply(0.22),
								);
							}
							ui.painter().circle_filled(dot_center, 4.5, dot_color);
							let galley = crate::role_names::galley(
								ui,
								&role.name,
								egui::FontId::new(14.0, design::medium_family(ui.ctx())),
								Some(role_colors),
								row_bg,
								colors.text_strong,
								(rect.width() - 32.0).max(20.0),
							);
							ui.painter().galley(
								egui::pos2(
									rect.left() + 28.0,
									rect.center().y - galley.size().y * 0.5,
								),
								galley,
								colors.text_strong,
							);
							resp.widget_info(|| {
								egui::WidgetInfo::labeled(egui::Role::Button, true, &role.name)
							});
							if resp.clicked() {
								pending_add = Some((0, role.id));
								self.search.clear();
								ui.close();
							}
						}
						for user in members.iter().filter(|u| {
							!rows.iter().any(|o| o.kind == 1 && o.id == u.id)
								&& u.name.to_lowercase().contains(&query)
						}) {
							shown += 1;
							let (rect, _) = ui.allocate_exact_size(
								egui::vec2(ui.available_width(), 36.0),
								egui::Sense::hover(),
							);
							let hovered_now = ui.rect_contains_pointer(rect);
							if hovered_now {
								ui.painter().rect_filled(rect, 7, colors.hover);
							}
							let avatar_rect = egui::Rect::from_center_size(
								egui::pos2(rect.left() + 18.0, rect.center().y),
								egui::Vec2::splat(24.0),
							);
							design::in_rect(ui, avatar_rect, |ui| {
								avatars.show_quiet(ui, user, 24.0, state.demo);
							});
							let galley = ui.painter().layout(
								user.name.clone(),
								egui::FontId::new(14.0, design::medium_family(ui.ctx())),
								colors.text_strong,
								(rect.width() - 42.0).max(20.0),
							);
							ui.painter().galley(
								egui::pos2(
									rect.left() + 36.0,
									rect.center().y - galley.size().y * 0.5,
								),
								galley,
								colors.text_strong,
							);
							let resp = ui.interact(
								rect,
								ui.scope_id().with(("add-member-opt", user.id)),
								egui::Sense::click(),
							);
							resp.widget_info(|| {
								egui::WidgetInfo::labeled(egui::Role::Button, true, &user.name)
							});
							if resp.clicked() {
								pending_add = Some((1, user.id));
								self.search.clear();
								ui.close();
							}
						}
						if shown == 0 {
							ui.add_space(6.0);
							ui.label(
								egui::RichText::new("No matching roles or members")
									.size(13.0)
									.color(colors.muted),
							);
						}
					});
			});
		if let Some(key) = pending_add {
			self.add(rows, key);
		}
		if popup_res.is_none() {
			self.popup_opened = false;
		}

		ui.add_space(6.0);
		let total_targets = 1 + rows.iter().filter(|o| (o.kind, o.id) != (0, guild)).count();
		let mut render_rows = |ui: &mut egui::Ui| {
			ui.set_width(ui.available_width());
			ui.spacing_mut().item_spacing.y = 3.0;
			let mut remove_key = None;
			for key in std::iter::once((0, guild)).chain(
				rows.iter()
					.map(|o| (o.kind, o.id))
					.filter(|key| *key != (0, guild)),
			) {
				let label = target_name(state, guild, key);
				let active = self.selected == Some(key);
				let role_colors = if key.0 == 0 {
					state
						.permissions
						.guilds
						.get(&guild)
						.and_then(|g| g.roles.as_deref())
						.and_then(|roles| roles.iter().find(|role| role.id == key.1))
						.map(|role| role.colors())
				} else {
					None
				};
				let member_user = (key.0 == 1)
					.then(|| find_loaded_user(state, guild, key.1))
					.flatten();
				let has_custom_role_color =
					key.0 == 0 && key.1 != guild && role_colors.is_some_and(|c| c.primary != 0);
				let glow = role_colors
					.filter(|_| has_custom_role_color)
					.map(|c| role_rgb(c.primary));

				let (rect, _) = ui.allocate_exact_size(
					egui::vec2(ui.available_width(), 36.0),
					egui::Sense::hover(),
				);
				let removable = key != (0, guild)
					&& rows
						.iter()
						.find(|o| (o.kind, o.id) == key)
						.is_some_and(|o| {
							state.can_edit_channel_permission(channel.id, o.allow | o.deny)
						});
				let pointer_over = ui.rect_contains_pointer(rect);
				let row_hover_t = ui.ctx().animate_bool_with_time(
					ui.scope_id().with(("target-hot", key)),
					pointer_over && !active,
					if pointer_over {
						0.0
					} else {
						ui.style().animation_time
					},
				);
				let row_fill = if active {
					if let Some(glow) = glow {
						colors.selected.lerp_to_gamma(glow, 0.14)
					} else {
						colors.selected
					}
				} else if row_hover_t > 0.01 {
					let target = if let Some(glow) = glow {
						colors.hover.lerp_to_gamma(glow, 0.09)
					} else {
						colors.hover
					};
					target.gamma_multiply(row_hover_t)
				} else {
					egui::Color32::TRANSPARENT
				};
				if active || row_hover_t > 0.01 {
					ui.painter().rect_filled(rect, 8, row_fill);
				}
				if active {
					let stroke_color = glow
						.map(|c| c.gamma_multiply(0.32))
						.unwrap_or_else(|| design::hairline(ui).color);
					ui.painter().rect_stroke(
						rect,
						8,
						egui::Stroke::new(1.0, stroke_color),
						egui::StrokeKind::Inside,
					);
				}

				let mut text_left = rect.left() + 10.0;
				if key.0 == 1 {
					let avatar_rect = egui::Rect::from_center_size(
						egui::pos2(rect.left() + 19.0, rect.center().y),
						egui::Vec2::splat(22.0),
					);
					if let Some(user) = member_user {
						design::in_rect(ui, avatar_rect, |ui| {
							avatars.show_quiet(ui, user, 22.0, state.demo);
						});
					} else {
						ui.painter()
							.circle_filled(avatar_rect.center(), 11.0, colors.base);
						icons::paint(
							ui.painter(),
							icons::Icon::Profile,
							avatar_rect.shrink(4.0),
							colors.muted,
						);
					}
					text_left = rect.left() + 36.0;
				} else if key.1 != guild {
					let dot_color = role_rgb(role_colors.map_or(0, |c| c.primary));
					let dot_center = egui::pos2(rect.left() + 16.0, rect.center().y);
					if has_custom_role_color {
						ui.painter()
							.circle_filled(dot_center, 7.5, dot_color.gamma_multiply(0.24));
					}
					ui.painter().circle_filled(dot_center, 4.5, dot_color);
					text_left = rect.left() + 28.0;
				}

				let show_remove = removable && (pointer_over || active);
				let right_reserve = if show_remove { 28.0 } else { 10.0 };
				let galley = crate::role_names::galley(
					ui,
					&label,
					egui::FontId::new(14.0, design::medium_family(ui.ctx())),
					role_colors,
					if active || row_hover_t > 0.01 {
						row_fill
					} else {
						colors.base
					},
					if active || pointer_over {
						colors.text_strong
					} else {
						colors.text
					},
					(rect.right() - right_reserve - text_left).max(16.0),
				);
				ui.painter().galley(
					egui::pos2(text_left, rect.center().y - galley.size().y * 0.5),
					galley,
					if active || pointer_over {
						colors.text_strong
					} else {
						colors.text
					},
				);

				let click_rect = if show_remove {
					rect.with_max_x((rect.right() - 26.0).max(rect.left() + 20.0))
				} else {
					rect
				};
				let response = ui.interact(
					click_rect,
					ui.scope_id().with(("target-row", key)),
					egui::Sense::click(),
				);
				if response.has_focus() {
					ui.painter().rect_stroke(
						rect.shrink(1.0),
						8,
						egui::Stroke::new(1.5, colors.accent),
						egui::StrokeKind::Inside,
					);
				}
				response.widget_info(|| {
					egui::WidgetInfo::selected(egui::Role::Button, true, active, &label)
				});
				if response.on_hover_text(&label).clicked() {
					self.selected = Some(key);
				}

				if show_remove {
					let close_rect = egui::Rect::from_center_size(
						egui::pos2(rect.right() - 14.0, rect.center().y),
						egui::Vec2::splat(20.0),
					);
					let close_resp = ui
						.interact(
							close_rect,
							ui.scope_id().with(("target-remove", key)),
							egui::Sense::click(),
						)
						.on_hover_text("Remove overwrite");
					if close_resp.hovered() || close_resp.has_focus() {
						ui.painter().circle_filled(
							close_rect.center(),
							9.0,
							colors.danger.gamma_multiply(0.18),
						);
					}
					icons::paint(
						ui.painter(),
						icons::Icon::Close,
						close_rect.shrink(4.0),
						if close_resp.hovered() || close_resp.has_focus() {
							colors.danger
						} else {
							colors.muted
						},
					);
					if close_resp.clicked() {
						remove_key = Some(key);
					}
				}
			}
			if let Some(key) = remove_key {
				rows.retain(|o| (o.kind, o.id) != key);
			}
		};
		if !stacked || total_targets <= 6 {
			render_rows(ui);
		} else {
			egui::ScrollArea::vertical()
				.id_salt("overwrite-targets")
				.min_scrolled_height(180.0)
				.max_height(240.0)
				.show(ui, render_rows);
		}
	}

	fn add(&mut self, rows: &mut Vec<p::Overwrite>, key: (u8, Id)) {
		if !rows.iter().any(|o| (o.kind, o.id) == key) && rows.len() < p::MAX_OVERWRITES {
			rows.reserve_exact(1);
			rows.push(p::Overwrite {
				id: key.1,
				kind: key.0,
				allow: 0,
				deny: 0,
			});
		}
		self.selected = Some(key);
	}

	fn permissions(
		&mut self,
		ui: &mut egui::Ui,
		state: &State,
		channel: &Channel,
		rows: &mut Vec<p::Overwrite>,
	) {
		let guild = channel.guild.unwrap();
		let key = self.selected.unwrap_or((0, guild));
		let can_add = rows.len() < p::MAX_OVERWRITES || rows.iter().any(|o| (o.kind, o.id) == key);
		let colors = design::palette(ui);

		design::search_input(
			ui,
			&mut self.permission_search,
			"server-roles-permissions-search-permissions",
			64,
		);
		ui.add_space(14.0);
		let query = self.permission_search.trim().to_lowercase();

		// Rows set their own rhythm; the dialog's item spacing doubled every gap.
		ui.spacing_mut().item_spacing.y = 0.0;
		let mut first_group = true;
		let mut any_match = false;
		for (group, values) in [
			(
				if channel.kind == 4 {
					"channel-permissions-add-general-category-permissions"
				} else {
					"channel-permissions-add-general-channel-permissions"
				},
				&[
					(
						p::VIEW_CHANNEL,
						"channel-permissions-add-view-channels",
						"channel-permissions-add-allows-members-to-view-these-channels",
					),
					(
						p::MANAGE_CHANNELS,
						"channel-permissions-add-manage-channels",
						"channel-permissions-add-allows-members-to-edit-channel-settings-and-delete-channels",
					),
					(
						p::MANAGE_ROLES,
						"channel-permissions-add-manage-permissions",
						"channel-permissions-add-allows-members-to-change-channel-permissions",
					),
					(
						p::MANAGE_WEBHOOKS,
						"channel-permissions-add-manage-webhooks",
						"channel-permissions-add-allows-members-to-create-edit-and-delete-webhooks",
					),
				][..],
			),
			(
				"channel-permissions-add-membership-permissions",
				&[(
					p::CREATE_INSTANT_INVITE,
					"channel-permissions-add-create-invite",
					"channel-permissions-add-allows-members-to-invite-people-to-this-server",
				)][..],
			),
			(
				"channel-permissions-add-text-channel-permissions",
				&[
					(
						p::SEND_MESSAGES,
						"channel-permissions-add-send-messages",
						"channel-permissions-add-allows-members-to-send-messages-in-these-channels",
					),
					(
						p::SEND_MESSAGES_IN_THREADS,
						"channel-permissions-add-send-messages-in-threads",
						"channel-permissions-add-allows-members-to-reply-in-threads",
					),
					(
						p::CREATE_PUBLIC_THREADS,
						"channel-permissions-add-create-public-threads",
						"channel-permissions-add-allows-members-to-start-public-threads",
					),
					(
						p::CREATE_PRIVATE_THREADS,
						"channel-permissions-add-create-private-threads",
						"channel-permissions-add-allows-members-to-start-private-threads",
					),
					(
						p::EMBED_LINKS,
						"channel-permissions-add-embed-links",
						"channel-permissions-add-shows-previews-for-links-members-send",
					),
					(
						p::ATTACH_FILES,
						"channel-permissions-add-attach-files",
						"channel-permissions-add-allows-members-to-upload-files-and-media",
					),
					(
						p::ADD_REACTIONS,
						"channel-permissions-add-add-reactions",
						"channel-permissions-add-allows-members-to-add-new-emoji-reactions",
					),
					(
						p::USE_EXTERNAL_EMOJIS,
						"channel-permissions-add-use-external-emoji",
						"channel-permissions-add-allows-emoji-from-other-servers",
					),
					(
						p::USE_EXTERNAL_STICKERS,
						"channel-permissions-add-use-external-stickers",
						"channel-permissions-add-allows-stickers-from-other-servers",
					),
					(
						p::MENTION_EVERYONE,
						"channel-permissions-add-mention-everyone-here-and-all-roles",
						"channel-permissions-add-allows-mentions-that-notify-everyone-or-entire-roles",
					),
					(
						p::MANAGE_MESSAGES,
						"channel-permissions-add-manage-messages",
						"channel-permissions-add-allows-members-to-delete-others-messages",
					),
					(
						p::PIN_MESSAGES,
						"channel-permissions-add-pin-messages",
						"channel-permissions-add-allows-members-to-pin-and-unpin-messages",
					),
					(
						p::BYPASS_SLOWMODE,
						"Bypass Slowmode",
						"Allows members to send messages in this channel without being affected by slowmode.",
					),
					(
						p::MANAGE_THREADS,
						"channel-permissions-add-manage-threads",
						"channel-permissions-add-allows-members-to-manage-and-delete-threads",
					),
					(
						p::READ_MESSAGE_HISTORY,
						"channel-permissions-add-read-message-history",
						"channel-permissions-add-allows-members-to-read-previous-messages",
					),
					(
						p::SEND_TTS_MESSAGES,
						"channel-permissions-add-send-text-to-speech-messages",
						"channel-permissions-add-allows-messages-read-aloud-with-text-to-speech",
					),
					(
						p::SEND_VOICE_MESSAGES,
						"Send Voice Messages",
						"Allows members to send voice messages in this channel. Requires the \"Attach Files\" permission as well.",
					),
					(
						p::SEND_POLLS,
						"Create Polls",
						"Allows members to create polls in this channel.",
					),
				][..],
			),
			(
				"Apps Permissions",
				&[
					(
						p::USE_APPLICATION_COMMANDS,
						"Use Application Commands",
						"Allows members to use commands from applications in this channel, including slash commands and context menu commands.",
					),
					(
						p::USE_EMBEDDED_ACTIVITIES,
						"Use Activities",
						"Allows members to use Activities in this channel.",
					),
					(
						p::USE_EXTERNAL_APPS,
						"Use External Apps",
						"Allows apps that members have added to their account to post messages in this channel. When disabled, the messages will be private.",
					),
				][..],
			),
			(
				"channel-permissions-add-voice-channel-permissions",
				&[
					(
						p::CONNECT,
						"channel-permissions-add-connect",
						"channel-permissions-add-allows-members-to-join-voice-channels",
					),
					(
						p::SPEAK,
						"channel-permissions-add-speak",
						"channel-permissions-add-allows-members-to-speak-in-voice-channels",
					),
					(
						p::STREAM,
						"channel-permissions-add-video",
						"channel-permissions-add-allows-members-to-share-video-and-their-screen",
					),
					(
						p::USE_VAD,
						"channel-permissions-add-use-voice-activity",
						"channel-permissions-add-allows-speaking-without-push-to-talk",
					),
					(
						p::MUTE_MEMBERS,
						"channel-permissions-add-mute-members",
						"channel-permissions-add-allows-members-to-mute-others-in-voice-channels",
					),
					(
						p::DEAFEN_MEMBERS,
						"channel-permissions-add-deafen-members",
						"channel-permissions-add-allows-members-to-deafen-others-in-voice-channels",
					),
					(
						p::MOVE_MEMBERS,
						"channel-permissions-add-move-members",
						"channel-permissions-add-allows-members-to-move-others-between-voice-channels",
					),
				][..],
			),
		] {
			if group == "channel-permissions-add-voice-channel-permissions"
				&& !matches!(channel.kind, 2 | 4 | 13)
			{
				continue;
			}
			let filtered: Vec<_> = values
				.iter()
				.copied()
				.filter(|&(_, label, help)| {
					if query.is_empty() {
						return true;
					}
					let label = crate::i18n::translate_if_key(label).to_lowercase();
					let help = crate::i18n::translate_if_key(help).to_lowercase();
					label.contains(&query) || help.contains(&query)
				})
				.collect();
			if filtered.is_empty() {
				continue;
			}
			any_match = true;
			if !first_group {
				ui.add_space(18.0);
			}
			first_group = false;
			design::section(ui, group, None);
			design::card(ui, |ui| {
				ui.spacing_mut().item_spacing.y = 0.0;
				let row_width = ui.available_width();
				for (row_index, &(bit, label, help)) in filtered.iter().enumerate() {
					if row_index > 0 {
						ui.add_space(6.0);
						design::card_divider(ui);
						ui.add_space(6.0);
					}
					ui.push_id(bit, |ui| {
						let label = crate::i18n::translate_if_key(label);
						let overwrite = rows.iter().find(|o| (o.kind, o.id) == key);
						let mut value = overwrite.map_or(0, |o| {
							if o.deny & bit != 0 {
								-1
							} else if o.allow & bit != 0 {
								1
							} else {
								0
							}
						});
						let before = value;
						let enabled = can_add && state.can_edit_channel_permission(channel.id, bit);
						let text_width = (row_width - TRI_STATE_WIDTH - 16.0).max(65.0);
						ui.horizontal_top(|ui| {
							ui.spacing_mut().item_spacing.x = 0.0;
							let text = ui.allocate_ui_with_layout(
								egui::vec2(text_width, 0.0),
								egui::Layout::top_down(egui::Align::Min),
								|ui| {
									ui.set_width(text_width);
									ui.spacing_mut().item_spacing.y = 2.0;
									ui.add(
										egui::Label::new(design::medium(ui, &label, 14.5).color(
											if enabled {
												colors.text_strong
											} else {
												colors.text_strong.gamma_multiply(0.55)
											},
										))
										.wrap(),
									);
									ui.add(
										egui::Label::new(
											egui::RichText::new(crate::i18n::translate_if_key(
												help,
											))
											.size(12.5)
											.color(
												if enabled {
													colors.muted
												} else {
													colors.muted.gamma_multiply(0.65)
												},
											),
										)
										.wrap(),
									);
								},
							);
							ui.add_space((row_width - text_width - TRI_STATE_WIDTH).max(0.0));
							let offset = ((text.response.rect.height() - TRI_STATE_CELL.y) / 2.0)
								.clamp(0.0, 8.0);
							ui.vertical(|ui| {
								ui.add_space(offset);
								ui.add_enabled_ui(enabled, |ui| tri_state(ui, &mut value, &label));
							});
						});
						if value != before {
							set_permission(rows, key, bit, value);
						}
					});
				}
			});
		}
		if !any_match {
			design::card(ui, |ui| {
				design::empty_state(
					ui,
					icons::Icon::Search,
					"No matching permissions",
					"Try a different permission name or keyword.",
				);
			});
		}
		if key != (0, guild) {
			ui.add_space(12.0);
			let editable = rows
				.iter()
				.find(|o| (o.kind, o.id) == key)
				.is_some_and(|o| state.can_edit_channel_permission(channel.id, o.allow | o.deny));
			if ui
				.add_enabled_ui(editable, |ui| {
					design::button(
						ui,
						"channel-permissions-permissions-remove-role-member",
						design::ButtonKind::Danger,
					)
				})
				.inner
				.clicked()
			{
				rows.retain(|o| (o.kind, o.id) != key);
			}
		}
	}
}

/// One cell of the deny / inherit / allow control.
const TRI_STATE_CELL: egui::Vec2 = egui::vec2(34.0, 28.0);
/// The whole control has a fixed width so every permission row lines it up on one edge.
const TRI_STATE_WIDTH: f32 = TRI_STATE_CELL.x * 3.0;

/// Discord-style connected deny / inherit / allow switch. The size never depends on the
/// glyphs' font metrics, so rows cannot drift apart.
fn tri_state(ui: &mut egui::Ui, value: &mut i8, label: &str) {
	let colors = design::palette(ui);
	let (group, _) = ui.allocate_exact_size(
		egui::vec2(TRI_STATE_WIDTH, TRI_STATE_CELL.y),
		egui::Sense::hover(),
	);
	let enabled = ui.is_enabled();
	let fade = |color: egui::Color32| {
		if enabled {
			color
		} else {
			color.gamma_multiply(0.45)
		}
	};
	ui.painter().rect_filled(group, 7, colors.base);
	for divider_x in [
		group.left() + TRI_STATE_CELL.x,
		group.left() + TRI_STATE_CELL.x * 2.0,
	] {
		ui.painter().vline(
			divider_x,
			(group.top() + 1.0)..=(group.bottom() - 1.0),
			design::hairline(ui),
		);
	}
	let mut focused_cell = None;
	for (index, (choice, name, active_fill, idle_tint)) in [
		(
			-1,
			"channel-permissions-add-deny",
			colors.danger,
			colors.danger,
		),
		(
			0,
			"channel-permissions-add-inherit",
			colors.selected,
			colors.muted,
		),
		(
			1,
			"channel-permissions-add-allow",
			colors.positive,
			colors.positive,
		),
	]
	.into_iter()
	.enumerate()
	{
		let cell = egui::Rect::from_min_size(
			group.min + egui::vec2(TRI_STATE_CELL.x * index as f32, 0.0),
			TRI_STATE_CELL,
		);
		let response = ui.interact(cell, ui.scope_id().with(choice), egui::Sense::click());
		let response = if enabled {
			response.on_hover_cursor(egui::CursorIcon::PointingHand)
		} else {
			response
		};
		let selected = *value == choice;
		let accessible = format!("{} {label}", crate::i18n::translate_if_key(name));
		response.widget_info(|| {
			egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, &accessible)
		});
		let radius = egui::CornerRadius {
			nw: if index == 0 { 6 } else { 0 },
			sw: if index == 0 { 6 } else { 0 },
			ne: if index == 2 { 6 } else { 0 },
			se: if index == 2 { 6 } else { 0 },
		};
		let fill = if selected {
			Some(fade(active_fill))
		} else if enabled && (response.hovered() || response.has_focus()) {
			Some(colors.hover)
		} else {
			None
		};
		if let Some(fill) = fill {
			let fill_rect = egui::Rect::from_min_max(
				egui::pos2(
					if index == 0 {
						cell.left() + 1.0
					} else {
						cell.left()
					},
					cell.top() + 1.0,
				),
				egui::pos2(
					if index == 2 {
						cell.right() - 1.0
					} else {
						cell.right()
					},
					cell.bottom() - 1.0,
				),
			);
			ui.painter().rect_filled(fill_rect, radius, fill);
		}
		if response.has_focus() {
			focused_cell = Some((cell, radius));
		}
		let color = if selected {
			if choice == 0 {
				fade(colors.text_strong)
			} else {
				fade(design::contrast_text(active_fill))
			}
		} else {
			fade(idle_tint)
		};
		match choice {
			-1 => {
				icons::paint(
					ui.painter(),
					icons::Icon::Close,
					egui::Rect::from_center_size(cell.center(), egui::Vec2::splat(13.0)),
					color,
				);
			}
			0 => {
				ui.painter().line_segment(
					[
						cell.center() + egui::vec2(-3.0, 5.0),
						cell.center() + egui::vec2(3.0, -5.0),
					],
					egui::Stroke::new(1.75, color),
				);
			}
			_ => {
				icons::paint(
					ui.painter(),
					icons::Icon::Check,
					egui::Rect::from_center_size(cell.center(), egui::Vec2::splat(14.0)),
					color,
				);
			}
		}
		if response.on_hover_text(accessible).clicked() {
			*value = choice;
		}
	}
	ui.painter().rect_stroke(
		group,
		7,
		crate::design::hairline(ui),
		egui::StrokeKind::Inside,
	);
	if let Some((cell, radius)) = focused_cell {
		ui.painter().rect_stroke(
			cell,
			radius,
			egui::Stroke::new(2.0, colors.accent),
			egui::StrokeKind::Inside,
		);
	}
}

fn find_loaded_user(state: &State, guild: Id, user_id: Id) -> Option<&User> {
	state
		.members
		.iter()
		.filter(|m| m.guild == Some(guild))
		.flat_map(|m| {
			m.slots.iter().flatten().filter_map(|slot| match slot {
				model::MemberSlot::Person(m) => Some(&m.user),
				_ => None,
			})
		})
		.chain(state.user.iter())
		.find(|u| u.id == user_id)
}

fn role_rgb(color: u32) -> egui::Color32 {
	if color == 0 {
		egui::Color32::from_rgb(153, 170, 181)
	} else {
		egui::Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
	}
}

fn overwrite_diff_bits(a: &[p::Overwrite], b: &[p::Overwrite]) -> u128 {
	let mut diff = 0_u128;
	for row in a.iter().chain(b) {
		let old = a.iter().find(|o| o.id == row.id && o.kind == row.kind);
		let new = b.iter().find(|o| o.id == row.id && o.kind == row.kind);
		diff |= (old.map_or(0, |o| o.allow) ^ new.map_or(0, |o| o.allow))
			| (old.map_or(0, |o| o.deny) ^ new.map_or(0, |o| o.deny));
	}
	diff
}

fn target_name(state: &State, guild: Id, key: (u8, Id)) -> String {
	if key == (0, guild) {
		return "@everyone".into();
	}
	if key.0 == 0 {
		return state
			.permissions
			.guilds
			.get(&guild)
			.and_then(|g| g.roles.as_ref())
			.and_then(|roles| roles.iter().find(|r| r.id == key.1))
			.map_or_else(|| format!("Role {}", key.1), |r| r.name.clone());
	}
	find_loaded_user(state, guild, key.1)
		.map_or_else(|| format!("Member {}", key.1), |u| u.name.clone())
}

fn set_permission(rows: &mut Vec<p::Overwrite>, key: (u8, Id), bit: u128, value: i8) {
	if !rows.iter().any(|o| (o.kind, o.id) == key) {
		if rows.len() >= p::MAX_OVERWRITES {
			return;
		}
		rows.reserve_exact(1);
		rows.push(p::Overwrite {
			id: key.1,
			kind: key.0,
			allow: 0,
			deny: 0,
		});
	}
	let row = rows.iter_mut().find(|o| (o.kind, o.id) == key).unwrap();
	row.allow = (row.allow & !bit) | if value == 1 { bit } else { 0 };
	row.deny = (row.deny & !bit) | if value == -1 { bit } else { 0 };
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn permission_search_filters_rows_and_category_sync_copies_parent_overwrites() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::chat_demo_state();
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			guild.owner = state.user.as_ref().map(|u| u.id);
		}
		state.permissions.replace(permissions).unwrap();

		let guild = Id(10);
		let cat_id = Id(900);
		let chan_id = Id(20);
		state.channels.push(Channel {
			id: cat_id,
			guild: Some(guild),
			parent_id: None,
			position: 0,
			name: "Text Channels".into(),
			kind: 4,
			user_limit: None,
			slowmode: 0,
			last_message: None,
			recipients: vec![],
			member_list_id: None,
			tags: None,
			message_count: None,
			icon: None,
		});
		state
			.channels
			.iter_mut()
			.find(|c| c.id == chan_id)
			.unwrap()
			.parent_id = Some(cat_id);
		let parent_overwrites = vec![p::Overwrite {
			id: guild,
			kind: 0,
			allow: 0,
			deny: p::VIEW_CHANNEL,
		}];
		state.permissions.channels.insert(
			cat_id,
			p::Channel {
				id: cat_id,
				guild,
				overwrites: Some(parent_overwrites.clone()),
			},
		);
		let channel = state.channel(chan_id).unwrap().clone();
		let mut rows = vec![
			p::Overwrite {
				id: Id(801),
				kind: 1,
				allow: p::VIEW_CHANNEL,
				deny: 0,
			},
			p::Overwrite {
				id: Id(802),
				kind: 1,
				allow: p::VIEW_CHANNEL,
				deny: 0,
			},
			p::Overwrite {
				id: Id(803),
				kind: 1,
				allow: p::VIEW_CHANNEL,
				deny: 0,
			},
		];
		let mut ui_state = PermissionsUi {
			permission_search: "external apps".into(),
			..Default::default()
		};

		let mut avatars = Avatars::default();
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(820.0, 720.0),
				)),
				..Default::default()
			},
			|ui| {
				ui.set_width(780.0);
				ui_state.show(ui, &state, &channel, &mut avatars, &mut rows);
			},
		);
		fn walk(
			shape: &egui::Shape,
			out: &mut Vec<(String, egui::Rect)>,
			tracks: &mut Vec<egui::Rect>,
		) {
			match shape {
				egui::Shape::Text(text) => {
					out.push((
						text.galley.job.text.clone(),
						egui::Rect::from_min_size(text.pos, text.galley.rect.size()),
					));
				}
				egui::Shape::Rect(rect_shape)
					if (rect_shape.rect.width() - 102.0).abs() < 0.5
						&& (rect_shape.rect.height() - 28.0).abs() < 0.5 =>
				{
					if !tracks
						.iter()
						.any(|r| (r.top() - rect_shape.rect.top()).abs() < 0.5)
					{
						tracks.push(rect_shape.rect);
					}
				}
				egui::Shape::Vec(shapes) => {
					for s in shapes {
						walk(s, out, tracks);
					}
				}
				_ => {}
			}
		}
		let mut texts = vec![];
		let mut tracks = vec![];
		for shape in &output.shapes {
			walk(&shape.shape, &mut texts, &mut tracks);
		}
		output.drop_without_applying_deltas();

		for expected_target in ["@everyone", "Member 801", "Member 802", "Member 803"] {
			assert!(
				texts
					.iter()
					.any(|(t, rect)| t == expected_target && rect.bottom() <= 720.0),
				"expected target row {expected_target} to render unclipped inside column"
			);
		}
		assert!(texts.iter().any(|(t, _)| t == "Use External Apps"));
		assert!(!texts.iter().any(|(t, _)| t == "Send Messages"));
		assert!(!texts.iter().any(|(t, _)| t == "×" || t == "✓"));
		let allow_track = tracks.first().copied().expect("filtered tri-state track");
		let allow_pos = egui::pos2(allow_track.right() - 17.0, allow_track.center().y);
		for pressed in [true, false] {
			ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(820.0, 720.0),
					)),
					events: vec![egui::Event::PointerButton {
						pos: allow_pos,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: Default::default(),
					}],
					..Default::default()
				},
				|ui| {
					ui.set_width(780.0);
					ui_state.show(ui, &state, &channel, &mut avatars, &mut rows);
				},
			)
			.drop_without_applying_deltas();
		}
		assert!(
			rows.iter()
				.any(|o| o.kind == 0 && o.id == guild && o.allow & p::USE_EXTERNAL_APPS != 0),
			"clicking Allow cell on filtered row must set USE_EXTERNAL_APPS"
		);
		let sync_pos = texts
			.iter()
			.find(|(t, _)| t == "Sync Now")
			.map(|(_, r)| r.center())
			.expect("unsynced category banner shows Sync Now");

		for pressed in [true, false] {
			ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(820.0, 720.0),
					)),
					events: vec![egui::Event::PointerButton {
						pos: sync_pos,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: Default::default(),
					}],
					..Default::default()
				},
				|ui| {
					ui.set_width(780.0);
					ui_state.show(ui, &state, &channel, &mut avatars, &mut rows);
				},
			)
			.drop_without_applying_deltas();
		}
		assert!(p::overwrites_synced(&rows, &parent_overwrites));
	}
}
