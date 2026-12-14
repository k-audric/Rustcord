//! One bounded role draft backed by the existing server administration request lane.
use crate::{avatars::Avatars, design, dialog, emoji_picker::Picker, icons};
use client_core::{Command, State};
use egui::{Color32, RichText};
use model::{
	Id, Patch, permissions as p, server_admin,
	server_roles::{Action, Colors, Edit, Role},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
	#[default]
	Display,
	Permissions,
	Members,
}
#[derive(Clone, Copy)]
struct DragRole {
	generation: u64,
	guild: Id,
	role: Id,
}
#[derive(Default)]
pub(super) struct RolesUi {
	selected: Option<Id>,
	draft: Option<Role>,
	baseline: Option<Role>,
	revision: u64,
	search: String,
	permission_search: String,
	tab: Tab,
	submitted: bool,
	creating: bool,
	delete: Option<Id>,
	deleting: bool,
	switch_to: Option<Option<Id>>,
	error: Option<&'static str>,
	icon: Patch<String>,
	icon_texture: Option<egui::TextureHandle>,
	icon_pending: bool,
	icon_requested: bool,
	pub icon_request: u64,
	emoji_picker: Picker,
	member_query: server_admin::Query,
	member_search_changed: Option<f64>,
	members_requested: bool,
	adding_members: bool,
	preview_tab: Option<Tab>,
}
impl RolesUi {
	pub fn preview_editor(&mut self, permissions: bool) {
		self.preview_tab = Some(if permissions {
			Tab::Permissions
		} else {
			Tab::Display
		});
	}
	pub fn editing(&self) -> bool {
		self.selected.is_some()
	}
	pub fn has_changes(&self) -> bool {
		self.draft != self.baseline
			|| !matches!(self.icon, Patch::Absent)
			|| self.icon_pending
			|| self.submitted
	}
	pub fn select(&mut self, role: Option<Id>, guild: Id) {
		self.selected = role;
		self.draft = None;
		self.baseline = None;
		self.tab = if role == Some(guild) {
			Tab::Permissions
		} else {
			Tab::Display
		};
		self.icon = Patch::Absent;
		self.icon_texture = None;
		self.icon_pending = false;
		self.icon_requested = false;
		self.error = None;
		self.member_query = server_admin::Query::default();
		self.members_requested = false;
		self.adding_members = false;
	}
	fn switch(&mut self, role: Option<Id>, guild: Id) {
		if role == self.selected {
			return;
		}
		if self.has_changes() {
			self.switch_to = Some(role);
		} else {
			self.select(role, guild);
		}
	}
	pub fn load(&mut self, state: &mut State, guild: Id) -> Option<Command> {
		if state.server_admin.pending
			|| (state.server_admin.guild == Some(guild)
				&& (state.server_admin.roles.is_some() || state.server_admin.error.is_some()))
		{
			return None;
		}
		state.request_server_admin(guild, server_admin::Action::Roles(Action::Load))
	}
	pub fn take_icon_request(&mut self) -> Option<Id> {
		if !std::mem::take(&mut self.icon_requested) {
			return None;
		}
		self.selected
	}
	pub fn accept_icon(
		&mut self,
		ctx: &egui::Context,
		role: Id,
		request: u64,
		result: Result<Option<(String, egui::ColorImage)>, &'static str>,
	) {
		if self.selected != Some(role) || self.icon_request != request || !self.icon_pending {
			return;
		}
		self.icon_pending = false;
		match result {
			Ok(Some((data, image)))
				if data.len() <= server_admin::MAX_IMAGE_URI
					&& (1..=128).contains(&image.resolution()[0])
					&& (1..=128).contains(&image.resolution()[1])
					&& image.pixels().len() == image.resolution()[0] * image.resolution()[1] =>
			{
				self.icon = Patch::Value(data);
				self.icon_texture =
					Some(ctx.load_texture("role-icon-draft", image, egui::TextureOptions::LINEAR));
				if let Some(draft) = &mut self.draft {
					draft.unicode_emoji = None;
				}
				self.error = None;
			}
			Ok(None) => {}
			Ok(Some(_)) => self.error = Some("The prepared role icon exceeds its image limits."),
			Err(error) => self.error = Some(error),
		}
	}
	fn dispatch(state: &mut State, guild: Id, action: Action, commands: &mut Vec<Command>) -> bool {
		if let Some(command) =
			state.request_server_admin(guild, server_admin::Action::Roles(action))
		{
			commands.push(command);
			true
		} else {
			false
		}
	}
	fn sync(&mut self, state: &State, guild: Id) {
		if let Some(tab) = self.preview_tab
			&& let Some(role) = state.server_admin.roles.as_ref().and_then(|catalog| {
				catalog
					.items
					.iter()
					.find(|role| role.id != guild && state.can_edit_guild_role(guild, role.id))
			}) {
			self.select(Some(role.id), guild);
			self.tab = tab;
			self.preview_tab = None;
		}
		if self.creating && !state.server_admin.pending {
			self.creating = false;
			if state.server_admin.error.is_none() {
				self.select(state.server_admin.selected_role, guild);
			}
		}
		if self.deleting && !state.server_admin.pending {
			self.deleting = false;
			if state.server_admin.error.is_none() {
				self.delete = None;
			}
		}
		if self.submitted && !state.server_admin.pending {
			self.submitted = false;
			if state.server_admin.error.is_none() {
				self.draft = None;
				self.baseline = None;
				self.icon = Patch::Absent;
				self.icon_texture = None;
			}
		}
		let Some(role) = self.selected else {
			return;
		};
		let Some(catalog) = &state.server_admin.roles else {
			return;
		};
		let Some(fresh) = catalog.items.iter().find(|entry| entry.id == role) else {
			self.select(None, guild);
			return;
		};
		if !state.can_edit_guild_role(guild, role) {
			self.draft = Some(fresh.clone());
			self.baseline = Some(fresh.clone());
			self.icon = Patch::Absent;
			self.icon_texture = None;
			self.icon_pending = false;
			self.icon_requested = false;
		}
		if self.draft.is_none() || self.revision != state.server_admin.revision {
			let changes = self
				.baseline
				.as_ref()
				.zip(self.draft.as_ref())
				.map(|(before, after)| Edit::between(before, after));
			let mut draft = fresh.clone();
			if let Some(changes) = changes {
				changes.apply(&mut draft);
			}
			self.baseline = Some(fresh.clone());
			self.draft = Some(draft);
			self.revision = state.server_admin.revision;
		}
		if !state.can_edit_role_icon(guild, role) {
			self.icon = Patch::Absent;
			self.icon_texture = None;
			self.icon_pending = false;
			self.icon_requested = false;
			if let Some(draft) = &mut self.draft {
				draft.icon.clone_from(&fresh.icon);
				draft.unicode_emoji.clone_from(&fresh.unicode_emoji);
			}
		}
	}
	pub fn navigation(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
		let width = ui.available_width();
		let create_enabled = state.can_create_guild_role(guild);
		let can_create_now = create_enabled
			&& !state.server_admin.pending
			&& !state.server_admin.needs_refresh
			&& !self.has_changes();
		let (hdr_rect, _) = ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::hover());
		let create_size = 28.0;
		let back_rect = egui::Rect::from_min_max(
			hdr_rect.min,
			egui::pos2(
				if create_enabled {
					(hdr_rect.right() - create_size - 4.0).max(hdr_rect.left() + 60.0)
				} else {
					hdr_rect.right()
				},
				hdr_rect.bottom(),
			),
		);
		let back_resp = ui
			.interact(
				back_rect,
				ui.scope_id().with("roles-back"),
				egui::Sense::click(),
			)
			.on_hover_cursor(egui::CursorIcon::PointingHand);
		let back_hot = back_resp.hovered() || back_resp.has_focus();
		if back_hot {
			ui.painter().rect_filled(back_rect, 8, colors.hover);
		}
		if back_resp.has_focus() {
			design::paint_focus_ring(ui, back_rect, 8);
		}
		let back_color = if back_hot {
			colors.text_strong
		} else {
			colors.text
		};
		icons::paint(
			ui.painter(),
			icons::Icon::ArrowLeft,
			egui::Rect::from_center_size(
				egui::pos2(back_rect.left() + 14.0, back_rect.center().y),
				egui::Vec2::splat(16.0),
			),
			back_color,
		);
		let back_galley = ui.painter().layout_no_wrap(
			"Back".to_owned(),
			egui::FontId::new(14.5, design::semibold_family(ui.ctx())),
			back_color,
		);
		ui.painter().galley(
			egui::pos2(
				back_rect.left() + 28.0,
				back_rect.center().y - back_galley.size().y * 0.5,
			),
			back_galley,
			back_color,
		);
		back_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Back"));
		if back_resp.clicked() {
			self.switch(None, guild);
		}
		if create_enabled {
			let plus_rect = egui::Rect::from_center_size(
				egui::pos2(hdr_rect.right() - create_size * 0.5, hdr_rect.center().y),
				egui::Vec2::splat(create_size),
			);
			let plus_resp = ui
				.interact(
					plus_rect,
					ui.scope_id().with("roles-nav-create"),
					if can_create_now {
						egui::Sense::click()
					} else {
						egui::Sense::hover()
					},
				)
				.on_hover_text(crate::i18n::translate(
					"server-roles-navigation-create-role",
				));
			let plus_hot = can_create_now && (plus_resp.hovered() || plus_resp.has_focus());
			if plus_hot {
				ui.painter().rect_filled(plus_rect, 8, colors.hover);
			}
			icons::paint(
				ui.painter(),
				icons::Icon::Plus,
				plus_rect.shrink(6.0),
				if !can_create_now {
					colors.muted.gamma_multiply(0.45)
				} else if plus_hot {
					colors.text_strong
				} else {
					colors.muted
				},
			);
			if plus_resp.clicked() && can_create_now {
				self.creating = Self::dispatch(
					state,
					guild,
					Action::Create(Edit {
						name: Some("new role".into()),
						..Edit::default()
					}),
					commands,
				);
			}
		}
		ui.add_space(12.0);
		if let Some(catalog) = &state.server_admin.roles {
			ui.spacing_mut().item_spacing.y = 3.0;
			for role in &catalog.items {
				let selected = self.selected == Some(role.id);
				let has_custom_color = role.id != guild && role.colors.primary != 0;
				let color = rgb(role.colors.primary);
				let (rect, response) =
					ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::click());
				let hot = response.hovered() || response.has_focus();
				let hover_t = ui.ctx().animate_bool_with_time(
					response.id.with("role-nav-hot"),
					hot && !selected,
					if hot { 0.0 } else { ui.style().animation_time },
				);
				let fill = if selected {
					if has_custom_color {
						colors.selected.lerp_to_gamma(color, 0.14)
					} else {
						colors.selected
					}
				} else if hover_t > 0.01 {
					let target = if has_custom_color {
						colors.hover.lerp_to_gamma(color, 0.08)
					} else {
						colors.hover
					};
					target.gamma_multiply(hover_t)
				} else {
					Color32::TRANSPARENT
				};
				if selected || hover_t > 0.01 {
					ui.painter().rect_filled(rect, 8, fill);
				}
				if selected {
					let stroke_color = if has_custom_color {
						color.gamma_multiply(0.32)
					} else {
						design::hairline(ui).color
					};
					ui.painter().rect_stroke(
						rect,
						8,
						egui::Stroke::new(1.0, stroke_color),
						egui::StrokeKind::Inside,
					);
				} else if response.has_focus() {
					design::paint_focus_ring(ui, rect, 8);
				}
				let dot_center = rect.left_center() + egui::vec2(14.0, 0.0);
				if has_custom_color {
					ui.painter()
						.circle_filled(dot_center, 7.5, color.gamma_multiply(0.22));
				}
				ui.painter().circle_filled(dot_center, 4.5, color);
				let name = crate::role_names::galley(
					ui,
					&role.name,
					egui::FontId::new(14.0, design::medium_family(ui.ctx())),
					Some(role.colors),
					if selected || hover_t > 0.01 {
						fill
					} else {
						colors.base
					},
					if selected || hot {
						colors.text_strong
					} else {
						colors.text
					},
					(width - 36.0).max(16.0),
				);
				ui.painter().galley(
					egui::pos2(rect.left() + 27.0, rect.center().y - name.size().y * 0.5),
					name,
					if selected || hot {
						colors.text_strong
					} else {
						colors.text
					},
				);
				response.widget_info(|| {
					egui::WidgetInfo::selected(egui::Role::Button, true, selected, &role.name)
				});
				if response.clicked() {
					self.switch(Some(role.id), guild);
				}
			}
		}
	}
	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		self.sync(state, guild);
		ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
		let first_load = crate::server_admin::first_load(
			state,
			state.server_admin.guild == Some(guild) && state.server_admin.roles.is_some(),
		) && self.selected.is_none();
		let busy_status =
			(state.server_admin.pending && !first_load).then_some(if state.server_admin.saving {
				"server-roles-show-saving"
			} else {
				"server-roles-show-loading-roles"
			});
		if self.selected.is_none() {
			design::page_header(
				ui,
				"server-roles-list-roles",
				Some(
					"server-roles-list-use-roles-to-group-your-server-members-and-assign-permissions",
				),
				|ui| {
					if state.can_create_guild_role(guild)
						&& ui
							.add_enabled_ui(
								!state.server_admin.pending && !state.server_admin.needs_refresh,
								|ui| {
									design::button(
										ui,
										"server-roles-list-create-role",
										design::ButtonKind::Primary,
									)
								},
							)
							.inner
							.clicked()
					{
						self.creating = Self::dispatch(
							state,
							guild,
							Action::Create(Edit {
								name: Some("new role".into()),
								..Edit::default()
							}),
							commands,
						);
					}
					if let Some(status) = busy_status {
						design::header_status(ui, status);
					}
				},
			);
		}
		if let Some(error) = state.server_admin.error.or(self.error) {
			design::notice(ui, design::Level::Error, error);
			if ui
				.add_enabled_ui(!state.server_admin.pending, |ui| {
					design::button(
						ui,
						"server-roles-show-reload-roles",
						design::ButtonKind::Outline,
					)
				})
				.inner
				.clicked()
			{
				Self::dispatch(state, guild, Action::Load, commands);
				self.error = None;
				self.members_requested = false;
			}
		}
		if self.selected.is_some() {
			self.editor(ui, state, guild, avatars, commands);
		} else {
			self.list(ui, state, guild, first_load, commands);
		}
		self.confirmations(ui.ctx(), state, guild, commands);
	}
	/// The role list; `first_load` sketches it while the roles first load.
	fn list(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		first_load: bool,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		let width = ui.available_width();
		if default_permissions_card(ui, width).clicked() {
			self.switch(Some(guild), guild);
		}
		ui.add_space(20.0);
		design::search_input(ui, &mut self.search, "server-roles-list-search-roles", 100);
		design::hint(
			ui,
			"server-roles-list-members-use-the-color-of-the-highest-role-they-have",
		);
		ui.add_space(16.0);
		let Some(catalog) = &state.server_admin.roles else {
			if first_load {
				pending_roles(ui, width);
			}
			return;
		};
		let query = self.search.to_lowercase();
		let count = catalog.items.iter().filter(|role| role.id != guild).count();
		ui.horizontal(|ui| {
			fixed_label(
				ui,
				&format!(
					"{} — {count}",
					crate::i18n::translate("server-roles-list-roles-2")
				),
				width * 0.52,
				true,
			);
			fixed_label(
				ui,
				&crate::i18n::translate("server-roles-list-members"),
				members_heading_width(width),
				true,
			);
		});
		ui.separator();
		let mut action = None;
		let mut shown = 0usize;
		for role in catalog.items.iter().filter(|role| {
			role.id != guild && (query.is_empty() || role.name.to_lowercase().contains(&query))
		}) {
			shown += 1;
			ui.push_id(role.id, |ui| {
				let row = ui
					.horizontal(|ui| {
						let color = if role.colors.primary == 0 {
							colors.muted
						} else {
							rgb(role.colors.primary)
						};
						let name_width = width * 0.52;
						let (rect, response) = ui.allocate_exact_size(
							egui::vec2(name_width, ROLE_ROW),
							egui::Sense::click_and_drag(),
						);
						let name = crate::role_names::galley(
							ui,
							&role.name,
							egui::FontId::proportional(16.0),
							Some(role.colors),
							colors.base,
							colors.text,
							name_width - 32.0,
						);
						ui.painter().circle_filled(
							rect.left_center() + egui::vec2(9.0, 0.0),
							8.0,
							color,
						);
						ui.painter().galley(
							rect.left_center() + egui::vec2(28.0, -name.size().y / 2.0),
							name,
							colors.text,
						);
						response.widget_info(|| {
							egui::WidgetInfo::labeled(
								egui::Role::Button,
								true,
								format!(
									"{} {}",
									crate::i18n::translate("server-roles-list-edit-role"),
									role.name
								),
							)
						});
						if response.clicked() {
							self.switch(Some(role.id), guild);
						}
						if state.can_edit_guild_role(guild, role.id)
							&& !state.server_admin.pending
							&& self.search.is_empty()
						{
							response.dnd_set_drag_payload(DragRole {
								generation: state.generation,
								guild,
								role: role.id,
							});
						}
						fixed_label(
							ui,
							&role.member_count.map_or_else(
								|| crate::i18n::translate("server-roles-list-unknown"),
								|count| count.to_string(),
							),
							member_count_width(width),
							false,
						);
						if boxed_icon(ui, icons::Icon::Pencil, "server-roles-list-edit-role-2")
							.clicked()
						{
							self.switch(Some(role.id), guild);
						}
						let menu =
							boxed_icon(ui, icons::Icon::More, "server-roles-list-role-actions");
						crate::context_menu::style_popup(egui::Popup::menu(&menu), ui.ctx()).show(
							|ui| {
								design::fade_popout(ui);
								ui.set_width(180.0);
								ui.spacing_mut().item_spacing.y = 2.0;
								if crate::context_menu::action(
									ui,
									crate::context_menu::Leading::Icon(icons::Icon::Pencil),
									"server-roles-list-edit-role-2",
									false,
								)
								.clicked()
								{
									self.switch(Some(role.id), guild);
									ui.close();
								}
								if state.can_move_guild_role(guild, role.id, role.position + 1)
									&& crate::context_menu::action(
										ui,
										crate::context_menu::Leading::Icon(icons::Icon::ArrowUp),
										"server-roles-list-move-up",
										false,
									)
									.clicked()
								{
									action = Some(Action::Move {
										id: role.id,
										position: role.position + 1,
									});
									ui.close();
								}
								if state.can_move_guild_role(guild, role.id, role.position - 1)
									&& crate::context_menu::action(
										ui,
										crate::context_menu::Leading::Icon(icons::Icon::ArrowDown),
										"server-roles-list-move-down",
										false,
									)
									.clicked()
								{
									action = Some(Action::Move {
										id: role.id,
										position: role.position - 1,
									});
									ui.close();
								}
								if state.can_delete_guild_role(guild, role.id) {
									crate::context_menu::separator(ui);
									if crate::context_menu::action(
										ui,
										crate::context_menu::Leading::Icon(icons::Icon::Trash),
										"server-roles-list-delete-role",
										true,
									)
									.clicked()
									{
										self.delete = Some(role.id);
										ui.close();
									}
								}
							},
						);
					})
					.response;
				if let Some(source) = row.dnd_hover_payload::<DragRole>()
					&& source.generation == state.generation
					&& source.guild == guild
					&& source.role != role.id
					&& state.can_move_guild_role(guild, source.role, role.position)
				{
					ui.painter().hline(
						row.rect.x_range(),
						row.rect.top(),
						egui::Stroke::new(2.0, colors.accent),
					);
				}
				if let Some(source) = row.dnd_release_payload::<DragRole>()
					&& source.generation == state.generation
					&& source.guild == guild
					&& source.role != role.id
					&& self.search.is_empty()
					&& state.can_move_guild_role(guild, source.role, role.position)
				{
					action = Some(Action::Move {
						id: source.role,
						position: role.position,
					});
				}
				ui.separator();
			});
		}
		if shown == 0 {
			design::empty_state(
				ui,
				icons::Icon::Search,
				if query.is_empty() {
					"No roles configured yet."
				} else {
					"No matching roles."
				},
				"",
			);
		}
		if let Some(action) = action
			&& !Self::dispatch(state, guild, action, commands)
		{
			self.error =
				Some("This role cannot be moved. Reload the roles and check your permissions.");
		}
	}
	fn editor(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		if ui.ctx().content_rect().width() < 752.0 {
			let mut selected = self.selected;
			ui.horizontal_wrapped(|ui| {
				if design::button(
					ui,
					"server-roles-editor-back-to-roles",
					design::ButtonKind::Outline,
				)
				.clicked()
				{
					selected = None;
				}
				crate::design::Select::from_id_salt("compact-role-navigation")
					.selected_text(crate::i18n::translate("server-roles-editor-choose-role"))
					.show_ui(ui, |ui| {
						if let Some(catalog) = &state.server_admin.roles {
							for role in &catalog.items {
								let name = crate::role_names::galley(
									ui,
									&role.name,
									egui::FontId::proportional(14.0),
									Some(role.colors),
									ui.visuals().extreme_bg_color,
									design::palette(ui).text,
									ui.available_width(),
								);
								ui.selectable_value(&mut selected, Some(role.id), name);
							}
						}
					});
			});
			if selected != self.selected {
				self.switch(selected, guild);
			}
		}
		let Some(draft) = &self.draft else {
			return;
		};
		let role = draft.id;
		design::page_header(
			ui,
			&format!(
				"{} — {}",
				crate::i18n::translate("server-roles-editor-edit-role"),
				draft.name
			),
			None,
			|ui| {
				if state.can_delete_guild_role(guild, role) {
					let button = icons::button(
						ui,
						icons::Icon::More,
						28.0,
						&crate::i18n::translate("server-roles-editor-role-actions"),
					);
					crate::context_menu::style_popup(egui::Popup::menu(&button), ui.ctx()).show(
						|ui| {
							design::fade_popout(ui);
							ui.set_width(180.0);
							if crate::context_menu::action(
								ui,
								crate::context_menu::Leading::Icon(icons::Icon::Trash),
								"server-roles-editor-delete-role",
								true,
							)
							.clicked()
							{
								self.delete = Some(role);
								ui.close();
							}
						},
					);
				}
				if state.server_admin.pending && !state.server_admin.saving {
					design::header_status(ui, "server-roles-show-loading-roles");
				}
			},
		);
		let mut tab_defs: Vec<(Tab, String)> = Vec::new();
		if role != guild {
			tab_defs.push((
				Tab::Display,
				crate::i18n::translate("server-roles-editor-display"),
			));
		}
		tab_defs.push((
			Tab::Permissions,
			crate::i18n::translate("server-roles-editor-permissions"),
		));
		if role != guild && state.can_open_member_settings(guild) {
			tab_defs.push((
				Tab::Members,
				format!(
					"Manage Members ({})",
					draft
						.member_count
						.map_or_else(|| "?".into(), |count| count.to_string())
				),
			));
		}
		let labels: Vec<&str> = tab_defs.iter().map(|(_, label)| label.as_str()).collect();
		let current = tab_defs
			.iter()
			.position(|(tab, _)| *tab == self.tab)
			.unwrap_or(0);
		if let Some(index) = design::segmented(ui, &labels, current) {
			self.tab = tab_defs[index].0;
		}
		design::card_divider(ui);
		ui.add_space(10.0);
		if !state.can_edit_guild_role(guild, role) {
			design::notice(
				ui,
				design::Level::Info,
				&crate::i18n::translate_if_key(if draft.managed {
					"server-roles-editor-this-role-is-managed-by-an-integration"
				} else {
					"server-roles-editor-this-role-is-above-your-highest-role-and-is-read"
				}),
			);
		}
		if self.tab == Tab::Members {
			if state.can_open_member_settings(guild) {
				self.members(ui, state, guild, role, avatars, commands);
			} else {
				self.tab = Tab::Display;
			}
			return;
		}
		let editable = state.can_edit_guild_role(guild, role)
			&& !state.server_admin.pending
			&& !state.server_admin.needs_refresh;
		if self.tab == Tab::Display {
			ui.add_enabled_ui(editable, |ui| self.display(ui, state, guild, avatars));
		} else if let Some(draft) = &mut self.draft {
			permissions(
				ui,
				state,
				guild,
				draft,
				&mut self.permission_search,
				editable,
			);
		}
	}
	fn display(&mut self, ui: &mut egui::Ui, state: &State, guild: Id, avatars: &mut Avatars) {
		let Self {
			draft: Some(draft),
			icon,
			icon_texture,
			icon_pending,
			icon_requested,
			emoji_picker,
			..
		} = self
		else {
			return;
		};
		let colors = design::palette(ui);
		design::card(ui, |ui| {
			let label = design::label(
				ui,
				&crate::i18n::translate("server-roles-display-role-name"),
			);
			design::input(
				ui,
				egui::TextEdit::singleline(&mut draft.name)
					.align(egui::Align2::LEFT_CENTER)
					.char_limit(100),
			)
			.labelled_by(label.id);
		});
		ui.add_space(16.0);
		let enhanced = state.can_use_enhanced_role_colors(guild);
		let style = if draft.colors.tertiary.is_some() {
			2
		} else if draft.colors.secondary.is_some() {
			1
		} else {
			0
		};
		design::section(ui, "Role Style", None);
		design::card(ui, |ui| {
			let card_width = ((ui.available_width() - 16.0)
				/ if enhanced || style != 0 { 3.0 } else { 1.0 })
			.min(180.0);
			ui.horizontal(|ui| {
				for (choice, name) in [(0, "Solid"), (1, "Gradient"), (2, "Holographic")] {
					if choice != 0 && !enhanced && choice != style {
						continue;
					}
					let sample = match choice {
						1 => Colors {
							primary: if draft.colors.primary == 0 {
								design::DEFAULT_PRIMARY_RGB
							} else {
								draft.colors.primary
							},
							secondary: Some(0x9b59b6),
							tertiary: None,
						},
						2 => Colors {
							primary: 11127295,
							secondary: Some(16759788),
							tertiary: Some(16761760),
						},
						_ => Colors {
							primary: draft.colors.primary,
							secondary: None,
							tertiary: None,
						},
					};
					let response = ui
						.add_enabled_ui(choice == 0 || enhanced, |ui| {
							let frame = egui::Frame::new()
								.fill(colors.base)
								.stroke(egui::Stroke::new(
									if style == choice { 2.0 } else { 1.0 },
									if style == choice {
										colors.accent
									} else {
										colors.border
									},
								))
								.corner_radius(8)
								.inner_margin(12)
								.show(ui, |ui| {
									ui.vertical(|ui| {
										ui.set_width((card_width - 24.0).max(30.0));
										ui.set_min_height(66.0);
										ui.horizontal(|ui| {
											let (rect, _) = ui.allocate_exact_size(
												egui::vec2(12.0, 12.0),
												egui::Sense::hover(),
											);
											ui.painter().circle_filled(
												rect.center(),
												5.0,
												rgb(sample.primary),
											);
											ui.add(
												egui::Label::new(design::semibold(
													ui,
													crate::i18n::translate(
														"server-roles-display-preview",
													),
													14.0,
												))
												.truncate(),
											);
										});
										ui.add(
											egui::Label::new(
												RichText::new(crate::i18n::translate(
													"server-roles-display-sample-message",
												))
												.small(),
											)
											.truncate(),
										);
										ui.add_space(8.0);
										ui.add(egui::Label::new(name).truncate());
									});
								});
							ui.interact(
								frame.response.rect,
								ui.scope_id().with(("role-style", choice)),
								egui::Sense::click(),
							)
						})
						.inner;
					response.widget_info(|| {
						egui::WidgetInfo::selected(
							egui::Role::RadioButton,
							choice == 0 || enhanced,
							style == choice,
							name,
						)
					});
					if response.clicked() {
						draft.colors = match choice {
							2 => Colors {
								primary: 11127295,
								secondary: Some(16759788),
								tertiary: Some(16761760),
							},
							1 => Colors {
								primary: if draft.colors.primary == 0 {
									design::DEFAULT_PRIMARY_RGB
								} else {
									draft.colors.primary
								},
								secondary: Some(0x9b59b6),
								tertiary: None,
							},
							_ => Colors {
								primary: draft.colors.primary,
								secondary: None,
								tertiary: None,
							},
						};
					}
				}
			});
			design::card_divider(ui);
			ui.label(design::semibold(ui, "Role color", 14.5).color(colors.text_strong));
			ui.weak(crate::i18n::translate(
				"server-roles-display-members-use-the-color-of-their-highest-role-on-the",
			));
			let palette = [
				0x1abc9c, 0x2ecc71, 0x3498db, 0x9b59b6, 0xe91e63, 0xf1c40f, 0xe67e22, 0xe74c3c,
				0x95a5a6, 0x607d8b, 0x11806a, 0x1f8b4c, 0x206694, 0x71368a, 0xad1457, 0xc27c0e,
				0xa84300, 0x992d22, 0x979c9f, 0x546e7a,
			];
			let palette_columns = (((ui.available_width() - 208.0) / 32.0) as usize).clamp(1, 10);
			ui.add_enabled_ui(
				style != 2 && (enhanced || draft.colors.secondary.is_none()),
				|ui| {
					ui.horizontal_top(|ui| {
						let (rect, response) =
							ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::click());
						ui.painter().rect_filled(rect, 8.0, colors.muted);
						if draft.colors.primary == 0 {
							icons::paint(
								ui.painter(),
								icons::Icon::Check,
								rect.shrink(15.0),
								design::contrast_text(colors.muted),
							);
						}
						if response
							.on_hover_text(crate::i18n::translate(
								"server-roles-display-default-role-color",
							))
							.clicked()
						{
							draft.colors.primary = 0;
						}
						let mut color = [
							(draft.colors.primary >> 16) as u8,
							(draft.colors.primary >> 8) as u8,
							draft.colors.primary as u8,
						];
						if design::color_edit(ui, &mut color)
							.on_hover_text(crate::i18n::translate(
								"server-roles-display-custom-role-color",
							))
							.changed()
						{
							draft.colors.primary = (u32::from(color[0]) << 16)
								| (u32::from(color[1]) << 8)
								| u32::from(color[2]);
						}
						ui.vertical(|ui| {
							for row in palette.chunks(palette_columns) {
								ui.horizontal(|ui| {
									for &color in row {
										let (rect, response) = ui.allocate_exact_size(
											egui::vec2(24.0, 24.0),
											egui::Sense::click(),
										);
										ui.painter().circle_filled(rect.center(), 12.0, rgb(color));
										if draft.colors.primary == color {
											icons::paint(
												ui.painter(),
												icons::Icon::Check,
												rect.shrink(5.0),
												design::contrast_text(rgb(color)),
											);
										}
										if response.on_hover_text(format!("#{color:06X}")).clicked()
										{
											draft.colors.primary = color;
										}
									}
								});
							}
						});
					});
				},
			);
			if enhanced
				&& draft.colors.tertiary.is_none()
				&& let Some(secondary) = &mut draft.colors.secondary
			{
				ui.horizontal(|ui| {
					ui.label(crate::i18n::translate(
						"server-roles-display-second-gradient-color",
					));
					let mut color = [
						(*secondary >> 16) as u8,
						(*secondary >> 8) as u8,
						*secondary as u8,
					];
					if design::color_edit(ui, &mut color).changed() {
						*secondary = (u32::from(color[0]) << 16)
							| (u32::from(color[1]) << 8)
							| u32::from(color[2]);
					}
				});
			}
			if state.can_edit_role_icon(guild, draft.id) {
				design::card_divider(ui);
				ui.label(design::semibold(ui, "Role icon", 14.5).color(colors.text_strong));
				ui.weak(crate::i18n::translate(
					"server-roles-display-upload-an-image-under-256-kib-or-choose-a-unicode",
				));
				ui.horizontal(|ui| {
					if ui
						.add_enabled_ui(!*icon_pending, |ui| {
							design::button(
								ui,
								if *icon_pending {
									"server-roles-display-preparing"
								} else {
									"server-roles-display-choose-image"
								},
								design::ButtonKind::Outline,
							)
						})
						.inner
						.clicked()
					{
						*icon_pending = true;
						*icon_requested = true;
					}
					let before = draft.unicode_emoji.clone();
					emoji_picker.unicode_button(ui, &mut draft.unicode_emoji);
					if before != draft.unicode_emoji {
						*icon = Patch::Null;
						*icon_texture = None;
						*icon_pending = false;
						*icon_requested = false;
						draft.icon = None;
					}
					if (draft.icon.is_some()
						|| draft.unicode_emoji.is_some()
						|| !matches!(*icon, Patch::Absent))
						&& design::button(
							ui,
							"server-roles-display-remove-icon",
							design::ButtonKind::Outline,
						)
						.clicked()
					{
						draft.icon = None;
						draft.unicode_emoji = None;
						*icon = Patch::Null;
						*icon_texture = None;
						*icon_pending = false;
						*icon_requested = false;
					}
				});
			}
		});
		ui.add_space(16.0);
		design::section(ui, "Preview", None);
		for background in [colors.raised, colors.sidebar, colors.chat] {
			egui::Frame::new()
				.fill(background)
				.stroke(design::hairline(ui))
				.corner_radius(8)
				.inner_margin(16)
				.show(ui, |ui| {
					ui.set_width(ui.available_width());
					ui.horizontal_top(|ui| {
						if let Some(user) = &state.user {
							avatars.show(ui, user, 40.0, state.demo);
						}
						ui.vertical(|ui| {
							ui.horizontal(|ui| {
								colored_name(
									ui,
									state
										.user
										.as_ref()
										.map_or("Preview", |user| user.name.as_str()),
									draft.colors,
									background,
									14.0,
								);
								if let Some(texture) = icon_texture.as_ref() {
									ui.add(
										egui::Image::from_texture(texture)
											.fit_to_exact_size(egui::Vec2::splat(18.0)),
									);
								} else if let Some(emoji) = &draft.unicode_emoji {
									if let Some(image) = crate::emoji::image(ui.ctx(), emoji, 18.0)
									{
										ui.add(image);
									}
								} else if let Some(hash) = draft
									.icon
									.as_ref()
									.filter(|_| !matches!(*icon, Patch::Null))
								{
									avatars.show_icon(
										ui,
										Some(format!("role-icon-{}-{hash}", draft.id)),
										18.0,
										state.demo,
										"Role icon",
									);
								}
							});
							ui.label(crate::i18n::translate(
								"server-roles-display-this-is-how-members-with-this-role-appear",
							));
						});
					});
				});
		}
		ui.add_space(16.0);
		design::card(ui, |ui| {
			design::switch(
				ui,
				"server-roles-display-display-role-members-separately-from-online-members",
				None,
				&mut draft.hoist,
			);
			design::card_divider(ui);
			design::switch(
				ui,
				"server-roles-display-allow-anyone-to-mention-this-role",
				Some(
					"server-roles-display-members-with-permission-to-mention-all-roles-can-always-mention",
				),
				&mut draft.mentionable,
			);
		});
	}
	pub fn save_bar(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		commands: &mut Vec<Command>,
	) {
		let (save, reset) = design::save_bar(
			ui,
			self.submitted
				.then_some("server-roles-save-bar-saving-role"),
			!state.server_admin.pending && !state.server_admin.needs_refresh && !self.icon_pending,
			!state.server_admin.pending,
		);
		if reset {
			self.draft.clone_from(&self.baseline);
			self.icon = Patch::Absent;
			self.icon_texture = None;
			self.icon_pending = false;
			self.icon_requested = false;
			self.error = None;
		}
		if save && let (Some(before), Some(draft)) = (&self.baseline, &self.draft) {
			let mut edit = Edit::between(before, draft);
			if !matches!(self.icon, Patch::Absent) {
				edit.icon = self.icon.clone();
			}
			self.submitted =
				Self::dispatch(state, guild, Action::Edit { id: draft.id, edit }, commands);
			if !self.submitted {
				self.error = Some(
					"Could not save this role. Check the name, permissions, and your role hierarchy.",
				);
			}
		}
	}
	fn members(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		guild: Id,
		role: Id,
		avatars: &mut Avatars,
		commands: &mut Vec<Command>,
	) {
		let filter = (!self.adding_members).then_some(role);
		let mut load = (!self.members_requested || state.server_admin.member_role_filter != filter)
			&& state.server_admin.error.is_none()
			&& self.error.is_none();
		ui.horizontal_wrapped(|ui| {
			if ui
				.allocate_ui(egui::vec2(220.0, design::BUTTON_HEIGHT), |ui| {
					design::search_input(
						ui,
						&mut self.member_query.search,
						"server-roles-members-search-members",
						100,
					)
				})
				.inner
				.changed()
			{
				self.member_query.after = None;
				self.member_search_changed = Some(ui.input(|input| input.time));
			}
			if ui
				.add_enabled_ui(!state.server_admin.pending, |ui| {
					design::button(
						ui,
						if self.adding_members {
							"server-roles-members-back-to-role-members"
						} else {
							"server-roles-members-add-members"
						},
						design::ButtonKind::Outline,
					)
				})
				.inner
				.clicked()
			{
				self.adding_members = !self.adding_members;
				self.member_query.after = None;
				load = true;
			}
		});
		if !state.server_admin.pending
			&& self
				.member_search_changed
				.is_some_and(|at| ui.input(|input| input.time) - at > 0.3)
		{
			self.member_search_changed = None;
			load = true;
		}
		if self.member_search_changed.is_some() {
			ui.ctx()
				.request_repaint_after(std::time::Duration::from_millis(300));
		}
		if load && !state.server_admin.pending {
			self.members_requested = true;
			if Self::dispatch(
				state,
				guild,
				Action::Members {
					role: (!self.adding_members).then_some(role),
					query: self.member_query.clone(),
				},
				commands,
			) {
				self.error = None;
			} else {
				self.error = Some(
					"Role members could not be loaded. Reload or change the search to try again.",
				);
			}
		}
		let mut action = None;
		if !state.server_admin.pending
			&& let Some(members) = &state.server_admin.members
		{
			let mut shown_members = 0usize;
			for member in &members.items {
				if !self.adding_members && !member.roles.contains(&role) {
					continue;
				}
				shown_members += 1;
				let assigned = member.roles.contains(&role);
				let width = ui.available_width();
				ui.horizontal(|ui| {
					avatars.show(ui, &member.user, 32.0, state.demo);
					fixed_label(
						ui,
						member.nick.as_deref().unwrap_or(&member.user.name),
						(width - 140.0).max(70.0),
						false,
					);
					if state.can_edit_member_role(guild, member.user.id, role)
						&& ui
							.add_enabled_ui(
								!state.server_admin.pending && !state.server_admin.needs_refresh,
								|ui| {
									design::button(
										ui,
										if assigned {
											"server-roles-members-remove"
										} else {
											"server-roles-members-add"
										},
										design::ButtonKind::Outline,
									)
								},
							)
							.inner
							.clicked()
					{
						action = Some(server_admin::Action::SetRole {
							user: member.user.id,
							role,
							assigned: !assigned,
						});
					}
				});
				ui.separator();
			}
			if shown_members == 0 {
				design::empty_state(
					ui,
					icons::Icon::People,
					if self.member_query.search.trim().is_empty() {
						"No members assigned to this role."
					} else {
						"No matching members."
					},
					"",
				);
			}
			ui.horizontal(|ui| {
				ui.weak(format!(
					"{} {} {}",
					crate::i18n::translate("server-roles-members-showing"),
					members.items.len(),
					crate::i18n::translate("members")
				));
				if self.member_query.after.is_some()
					&& ui
						.add_enabled_ui(!state.server_admin.pending, |ui| {
							design::button(
								ui,
								"server-roles-members-first-page",
								design::ButtonKind::Outline,
							)
						})
						.inner
						.clicked()
				{
					self.member_query.after = None;
					self.members_requested = false;
				}
				if let Some(next) = members.next
					&& ui
						.add_enabled_ui(!state.server_admin.pending, |ui| {
							design::button(
								ui,
								"server-roles-members-next-page",
								design::ButtonKind::Outline,
							)
						})
						.inner
						.clicked()
				{
					self.member_query.after = Some(next);
					self.members_requested = false;
				}
			});
		}
		if let Some(action) = action
			&& let Some(command) = state.request_server_admin(guild, action)
		{
			commands.push(command);
		}
	}
	fn confirmations(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		guild: Id,
		commands: &mut Vec<Command>,
	) {
		if let Some(target) = self.switch_to {
			match dialog::Confirm::new(
				"discard-role-draft",
				"Discard role changes?",
				"Your unsaved changes to this role will be lost.",
			)
			.danger()
			.confirm_label("Discard Changes")
			.cancel_label("Keep Editing")
			.enabled(!state.server_admin.saving)
			.show(ctx)
			{
				Some(dialog::Choice::Confirmed) => {
					self.switch_to = None;
					self.select(target, guild);
				}
				Some(dialog::Choice::Cancelled) => self.switch_to = None,
				None => {}
			}
		}
		if let Some(role) = self.delete {
			let name = state
				.server_admin
				.roles
				.as_ref()
				.and_then(|catalog| catalog.items.iter().find(|known| known.id == role))
				.map_or("this role", |role| role.name.as_str());
			let mut confirm = dialog::Confirm::new(
				"delete-server-role",
				"Delete role?",
				format!("Members will lose every permission {name} grants. This cannot be undone."),
			)
			.danger()
			.confirm_label("Delete Role")
			.enabled(
				!state.server_admin.pending
					&& !state.server_admin.needs_refresh
					&& state.can_delete_guild_role(guild, role),
			);
			if let Some(error) = state.server_admin.error {
				confirm = confirm.note(dialog::Level::Error, error);
			}
			let choice = confirm.show(ctx);
			if choice == Some(dialog::Choice::Cancelled) && !state.server_admin.saving {
				self.delete = None;
			}
			if choice == Some(dialog::Choice::Confirmed) {
				self.deleting = Self::dispatch(state, guild, Action::Delete(role), commands);
			}
		}
	}
}
fn rgb(color: u32) -> Color32 {
	if color == 0 {
		Color32::from_rgb(153, 170, 181)
	} else {
		Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
	}
}
/// Height of a role row, of a table heading or count cell, and of a row's square buttons.
const ROLE_ROW: f32 = 58.0;
const LABEL_ROW: f32 = 36.0;
const BOXED_ICON: f32 = 36.0;

/// The role table while roles load: the real Members heading beside a placeholder for the
/// role count, then rows of colour dot, name, member count and the edit and actions buttons.
fn pending_roles(ui: &mut egui::Ui, width: f32) {
	use crate::skeleton::{bar, circle, control, custom, visible_count, width_factor};
	use egui::{pos2, vec2};
	let label = crate::i18n::translate("server-roles-show-loading-roles");
	let gap = ui.spacing().item_spacing;
	ui.horizontal(|ui| {
		custom(
			ui,
			&label,
			vec2(width * 0.52, LABEL_ROW),
			|painter, rect, fill| {
				bar(
					painter,
					fill,
					pos2(rect.left(), rect.center().y - 6.0),
					vec2(88.0, 12.0),
				);
			},
		);
		fixed_label(
			ui,
			&crate::i18n::translate("server-roles-list-members"),
			members_heading_width(width),
			true,
		);
	});
	ui.separator();
	let count_left = width * 0.52 + gap.x;
	let buttons = count_left + member_count_width(width) + gap.x;
	// Each row sits over a 6px separator, one item spacing either side.
	for index in 0..visible_count(ui, ROLE_ROW + 6.0 + 2.0 * gap.y, 12) {
		custom(ui, "", vec2(width, ROLE_ROW), |painter, rect, fill| {
			let middle = rect.center().y;
			circle(painter, fill, pos2(rect.left() + 9.0, middle), 8.0);
			bar(
				painter,
				fill,
				pos2(rect.left() + 28.0, middle - 6.0),
				vec2(
					((width * 0.52 - 60.0) * 0.5 * width_factor(index)).max(48.0),
					12.0,
				),
			);
			bar(
				painter,
				fill,
				pos2(rect.left() + count_left, middle - 6.0),
				vec2(16.0, 12.0),
			);
			for offset in [0.0, BOXED_ICON + gap.x] {
				control(
					painter,
					fill,
					egui::Rect::from_min_size(
						pos2(rect.left() + buttons + offset, middle - BOXED_ICON * 0.5),
						vec2(BOXED_ICON, BOXED_ICON),
					),
					8.0,
				);
			}
		});
		ui.separator();
	}
}
fn boxed_icon(ui: &mut egui::Ui, icon: icons::Icon, label: &str) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let colors = design::palette(ui);
	let response = ui.add_sized(
		[BOXED_ICON, BOXED_ICON],
		egui::Button::new(()).fill(colors.raised).corner_radius(8),
	);
	icons::paint(ui.painter(), icon, response.rect.shrink(9.0), colors.text);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	response.on_hover_text(label)
}
fn colored_name(ui: &mut egui::Ui, text: &str, colors: Colors, background: Color32, size: f32) {
	let palette = design::palette(ui);
	let galley = crate::role_names::galley(
		ui,
		text,
		egui::FontId::new(size, design::semibold_family(ui.ctx())),
		Some(colors),
		background,
		palette.text,
		ui.available_width(),
	);
	ui.add(egui::Label::new(galley).truncate());
}
/// Width of the Members heading over a role list `width` wide.
fn members_heading_width(width: f32) -> f32 {
	(width * 0.48 - 108.0).max(48.0)
}
/// Width of a role row's member count, before its edit and menu buttons.
fn member_count_width(width: f32) -> f32 {
	(width * 0.48 - 116.0).max(48.0)
}
fn fixed_label(ui: &mut egui::Ui, text: &str, width: f32, strong: bool) {
	ui.allocate_ui_with_layout(
		egui::vec2(width, LABEL_ROW),
		egui::Layout::left_to_right(egui::Align::Center),
		|ui| {
			ui.set_width(width);
			ui.add(
				egui::Label::new(if strong {
					design::semibold(ui, text, 14.0)
				} else {
					RichText::new(text).size(14.0)
				})
				.truncate(),
			)
			.on_hover_text(text);
		},
	);
}
pub(crate) type PermissionEntry = (u128, &'static str, &'static str);

pub(crate) fn filter_permissions(values: &[PermissionEntry], query: &str) -> Vec<PermissionEntry> {
	values
		.iter()
		.copied()
		.filter(|&(_, label, detail)| {
			if query.is_empty() {
				return true;
			}
			let label = crate::i18n::translate_if_key(label).to_lowercase();
			let detail = crate::i18n::translate_if_key(detail).to_lowercase();
			label.contains(query) || detail.contains(query)
		})
		.collect()
}

pub(crate) const TEXT_THREAD_PERMISSIONS: &[PermissionEntry] = &[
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
];

pub(crate) const TEXT_HISTORY_PERMISSIONS: &[PermissionEntry] = &[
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
];

pub(crate) const VOICE_PERMISSIONS: &[PermissionEntry] = &[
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
];

fn permissions(
	ui: &mut egui::Ui,
	state: &State,
	guild: Id,
	role: &mut Role,
	search: &mut String,
	editable: bool,
) {
	let colors = design::palette(ui);
	design::search_input(
		ui,
		search,
		"server-roles-permissions-search-permissions",
		64,
	);
	ui.add_space(16.0);
	let query = search.trim().to_lowercase();
	let mut first_group = true;
	let mut any_match = false;
	let text_permissions: Vec<PermissionEntry> = [(
		p::SEND_MESSAGES,
		"channel-permissions-add-send-messages",
		"Allows members to send messages in text channels.",
	)]
	.into_iter()
	.chain(TEXT_THREAD_PERMISSIONS.iter().copied())
	.chain(std::iter::once((
		p::BYPASS_SLOWMODE,
		"Bypass Slowmode",
		"Allows members to send messages without being affected by slowmode.",
	)))
	.chain(TEXT_HISTORY_PERMISSIONS.iter().copied())
	.chain([
		(
			p::SEND_VOICE_MESSAGES,
			"Send Voice Messages",
			"Allows members to send voice messages. Requires \"Attach Files\" as well.",
		),
		(
			p::SEND_POLLS,
			"Create Polls",
			"Allows members to create polls in text channels.",
		),
	])
	.collect();
	for (group, values) in [
		(
			"server-roles-permissions-general-server",
			&[
				(
					p::VIEW_CHANNEL,
					"channel-permissions-add-view-channels",
					"Allows members to view channels by default (excluding private channels).",
				),
				(
					p::MANAGE_CHANNELS,
					"channel-permissions-add-manage-channels",
					"Allows members to create, edit, or delete channels.",
				),
				(
					p::MANAGE_ROLES,
					"server-roles-permissions-manage-roles",
					"Allows members to create new roles and edit or delete roles lower than their highest role. Also allows members to change permissions of individual channels that they have access to.",
				),
				(
					p::CREATE_GUILD_EXPRESSIONS,
					"server-roles-permissions-create-expressions",
					"Allows members to add custom emoji, stickers, and sounds in this server.",
				),
				(
					p::MANAGE_GUILD_EXPRESSIONS,
					"server-roles-permissions-manage-expressions",
					"Allows members to edit or remove custom emoji, stickers, and sounds in this server.",
				),
				(
					p::VIEW_AUDIT_LOG,
					"View Audit Log",
					"Allows members to view a record of who made which changes in this server.",
				),
				(
					p::MANAGE_WEBHOOKS,
					"channel-permissions-add-manage-webhooks",
					"Allows members to create, edit, or delete webhooks, which can post messages from other apps or sites into this server.",
				),
				(
					p::MANAGE_GUILD,
					"server-roles-permissions-manage-server",
					"Allows members to change this server's name, region, invites, and general settings.",
				),
			][..],
		),
		(
			"channel-permissions-add-membership-permissions",
			&[
				(
					p::CREATE_INSTANT_INVITE,
					"channel-permissions-add-create-invite",
					"channel-permissions-add-allows-members-to-invite-people-to-this-server",
				),
				(
					p::CHANGE_NICKNAME,
					"server-admin-member-menu-change-nickname",
					"Allows members to change their own nickname, a custom name for just this server.",
				),
				(
					p::MANAGE_NICKNAMES,
					"server-roles-permissions-manage-nicknames",
					"Allows members to change the nicknames of other members.",
				),
				(
					p::KICK_MEMBERS,
					"server-roles-permissions-kick-members",
					"Allows members to remove other members from this server.",
				),
				(
					p::BAN_MEMBERS,
					"Ban Members",
					"Allows members to permanently ban other members from this server.",
				),
				(
					p::MODERATE_MEMBERS,
					"server-roles-permissions-timeout-members",
					"Allows members to temporarily put other members in timeout so they cannot send messages or join voice.",
				),
			][..],
		),
		(
			"channel-permissions-add-text-channel-permissions",
			text_permissions.as_slice(),
		),
		(
			"Apps Permissions",
			&[
				(
					p::USE_APPLICATION_COMMANDS,
					"Use Application Commands",
					"Allows members to use commands from applications, including slash commands and context menu commands.",
				),
				(
					p::USE_EMBEDDED_ACTIVITIES,
					"Use Activities",
					"Allows members to use Activities in channels.",
				),
				(
					p::USE_EXTERNAL_APPS,
					"Use External Apps",
					"Allows apps that members have added to their account to post messages. When disabled, responses stay private.",
				),
			][..],
		),
		(
			"channel-permissions-add-voice-channel-permissions",
			VOICE_PERMISSIONS,
		),
		(
			"channel-permissions-show-advanced-permissions",
			&[(
				p::ADMINISTRATOR,
				"server-roles-permissions-administrator",
				"server-roles-permissions-administrator-detail",
			)][..],
		),
	] {
		let filtered = filter_permissions(values, &query);
		if filtered.is_empty() {
			continue;
		}
		any_match = true;
		if !first_group {
			ui.add_space(18.0);
		}
		ui.horizontal(|ui| {
			ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
				if first_group {
					let can_clear = editable && role.permissions != 0;
					let tint = if can_clear {
						colors.accent
					} else {
						colors.muted.gamma_multiply(0.55)
					};
					let clear_resp = ui.add_enabled(
						can_clear,
						egui::Button::new(
							RichText::new("Clear permissions")
								.font(egui::FontId::new(13.0, design::medium_family(ui.ctx())))
								.color(tint),
						)
						.frame(false),
					);
					let clear_resp = if can_clear {
						clear_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
					} else {
						clear_resp
					};
					if can_clear && clear_resp.hovered() {
						ui.painter().hline(
							clear_resp.rect.x_range(),
							clear_resp.rect.bottom() - 2.0,
							egui::Stroke::new(1.0, colors.accent),
						);
					}
					if can_clear && clear_resp.clicked() {
						role.permissions = 0;
					}
				}
				ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
					ui.label(
						design::medium(ui, crate::i18n::translate_if_key(group), 16.0)
							.color(colors.text_strong),
					);
				});
			});
		});
		first_group = false;
		ui.add_space(6.0);
		design::card(ui, |ui| {
			ui.spacing_mut().item_spacing.y = 0.0;
			for (row_index, &(bit, label, detail)) in filtered.iter().enumerate() {
				if row_index > 0 {
					ui.add_space(6.0);
					design::card_divider(ui);
					ui.add_space(6.0);
				}
				let mut enabled = role.permissions & bit != 0;
				ui.add_enabled_ui(
					editable && (enabled || state.can_grant_role_permission(guild, bit)),
					|ui| {
						if design::switch(ui, label, Some(detail), &mut enabled).changed() {
							if enabled {
								role.permissions |= bit;
							} else {
								role.permissions &= !bit;
							}
						}
					},
				);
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
}

/// The @everyone entry above the role list: a raised card with a title, muted detail and a
/// chevron, clickable as one button.
fn default_permissions_card(ui: &mut egui::Ui, width: f32) -> egui::Response {
	let text = crate::i18n::translate(
		"server-roles-list-default-permissions-everyone-applies-to-all-server-members",
	);
	let (title, detail) = text
		.split_once('\n')
		.map_or((text.trim(), ""), |(title, detail)| {
			(title.trim(), detail.trim())
		});
	let p = design::palette(ui);
	let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 68.0), egui::Sense::click());
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &text));
	let hot = response.hovered() || response.has_focus();
	let painter = ui.painter();
	painter.rect(
		rect,
		8,
		if hot { p.hover } else { p.raised },
		egui::Stroke::new(1.0, if hot { p.accent } else { p.border }),
		egui::StrokeKind::Inside,
	);
	let icon = egui::Rect::from_center_size(
		rect.left_center() + egui::vec2(32.0, 0.0),
		egui::Vec2::splat(20.0),
	);
	icons::paint(painter, icons::Icon::People, icon, p.muted);
	let text_width = (width - 112.0).max(40.0);
	let title = painter.layout(
		title.to_owned(),
		egui::FontId::new(15.0, design::medium_family(ui.ctx())),
		p.text_strong,
		text_width,
	);
	let detail = painter.layout(
		detail.to_owned(),
		egui::FontId::proportional(13.0),
		p.muted,
		text_width,
	);
	let top = rect.center().y - (title.size().y + 2.0 + detail.size().y) / 2.0;
	let left = rect.left() + 60.0;
	let title_height = title.size().y;
	painter.galley(egui::pos2(left, top), title, p.text_strong);
	painter.galley(egui::pos2(left, top + title_height + 2.0), detail, p.muted);
	let chevron = egui::Rect::from_center_size(
		rect.right_center() - egui::vec2(28.0, 0.0),
		egui::Vec2::splat(16.0),
	);
	icons::paint(painter, icons::Icon::ChevronRight, chevron, p.muted);
	response
}

#[cfg(test)]
mod tests {
	use super::*;
	fn fixture() -> State {
		let mut state = test_support::demo_state();
		state.auth = client_core::auth::AuthState::Authenticated;
		state.gateway_connected = true;
		let guild = state.guilds[0].id;
		let roles = vec![
			Role {
				id: Id(900),
				name: "Manager".into(),
				position: 3,
				permissions: p::MANAGE_ROLES | p::VIEW_CHANNEL,
				..Default::default()
			},
			Role {
				id: Id(901),
				name: "Member".into(),
				position: 1,
				permissions: 1 << 110,
				..Default::default()
			},
			Role {
				id: guild,
				name: "@everyone".into(),
				..Default::default()
			},
		];
		state.permissions.guilds.insert(
			guild,
			p::Guild {
				id: guild,
				owner: Some(Id(9999)),
				roles: Some(roles.iter().map(Role::permission_role).collect()),
				member: Some(p::Member {
					roles: vec![Id(900)],
					timeout_until: None,
				}),
			},
		);
		state.permissions.clear_cache();
		state.server_admin.guild = Some(guild);
		state.server_admin.roles = Some(model::server_roles::Catalog {
			guild,
			items: roles,
			features: vec![],
		});
		state
	}
	fn find_text(shape: &egui::Shape, target: &str) -> Option<egui::Pos2> {
		match shape {
			egui::Shape::Text(text) if text.galley.job.text == target => {
				Some(text.pos + text.galley.rect.size() / 2.0)
			}
			egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_text(shape, target)),
			_ => None,
		}
	}
	fn frame(
		ctx: &egui::Context,
		editor: &mut RolesUi,
		state: &mut State,
		commands: &mut Vec<Command>,
		events: Vec<egui::Event>,
		save: bool,
		target: &str,
	) -> Option<egui::Pos2> {
		let guild = state.guilds[0].id;
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(850.0, 1600.0),
				)),
				events,
				..Default::default()
			},
			|ui| {
				ui.set_width(800.0);
				if save {
					editor.save_bar(ui, state, guild, commands);
				} else {
					editor.show(ui, state, guild, &mut Avatars::default(), commands);
				}
			},
		);
		let point = output
			.shapes
			.iter()
			.find_map(|shape| find_text(&shape.shape, target));
		output.drop_without_applying_deltas();
		point
	}
	fn click(point: egui::Pos2) -> Vec<egui::Event> {
		vec![
			egui::Event::PointerMoved(point),
			egui::Event::PointerButton {
				pos: point,
				button: egui::PointerButton::Primary,
				pressed: true,
				modifiers: Default::default(),
			},
			egui::Event::PointerButton {
				pos: point,
				button: egui::PointerButton::Primary,
				pressed: false,
				modifiers: Default::default(),
			},
		]
	}
	#[test]
	fn role_list_selection_saves_partial_edit_and_revocation_discards_draft() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = fixture();
		let guild = state.guilds[0].id;
		let mut editor = RolesUi::default();
		let mut commands = vec![];
		let member = frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			vec![],
			false,
			"Member",
		)
		.unwrap();
		frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			click(member),
			false,
			"",
		);
		assert_eq!(editor.selected, Some(Id(901)));
		frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			vec![],
			false,
			"",
		);
		editor.draft.as_mut().unwrap().name = "Renamed".into();
		let save = frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			vec![],
			true,
			"Save Changes",
		)
		.unwrap();
		frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			click(save),
			true,
			"",
		);
		let Command::ServerAdmin { action, .. } = commands.pop().unwrap() else {
			panic!("expected role edit");
		};
		let server_admin::Action::Roles(Action::Edit { id, edit }) = *action else {
			panic!("expected role edit");
		};
		assert_eq!(id, Id(901));
		assert_eq!(edit.name.as_deref(), Some("Renamed"));
		assert_eq!(edit.permissions, None);
		assert_eq!(edit.permission_mask, 0);
		assert!(matches!(edit.icon, Patch::Absent));
		state.server_admin.pending = false;
		state.server_admin.error = Some("synthetic failed save");
		state.permissions.guilds.get_mut(&guild).unwrap().member = None;
		state.permissions.clear_cache();
		editor.sync(&state, guild);
		assert!(!editor.has_changes());
		assert_eq!(editor.draft.as_ref().unwrap().name, "Member");
		assert_eq!(editor.draft.as_ref().unwrap().permissions, 1 << 110);
	}

	#[test]
	fn clear_permissions_action_zeroes_editable_role_bits_and_saves_cleanly() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = fixture();
		let guild = state.guilds[0].id;
		let mut editor = RolesUi::default();
		let mut commands = vec![];
		state.server_admin.roles.as_mut().unwrap().items[1].permissions =
			p::VIEW_CHANNEL | p::SEND_MESSAGES;
		editor.select(Some(Id(901)), guild);
		editor.tab = Tab::Permissions;
		let clear_pos = frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			vec![],
			false,
			"Clear permissions",
		)
		.expect("Clear permissions action must render on editable role");
		frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			click(clear_pos),
			false,
			"",
		);
		assert_eq!(editor.draft.as_ref().unwrap().permissions, 0);
		assert!(editor.has_changes());
		let save_pos = frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			vec![],
			true,
			"Save Changes",
		)
		.unwrap();
		frame(
			&ctx,
			&mut editor,
			&mut state,
			&mut commands,
			click(save_pos),
			true,
			"",
		);
		assert!(matches!(commands.pop(), Some(Command::ServerAdmin { .. })));
	}
}
