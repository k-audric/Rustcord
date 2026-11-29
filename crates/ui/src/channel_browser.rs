//! Browse Channels: Discord's opt-in channel list, one checkbox per channel and category.
use crate::{design, dialog, icons};
use client_core::{Command, State, channel_list::Change};
use model::{Channel, Id};

#[derive(Default)]
pub(super) struct ChannelBrowser {
	guild: Option<Id>,
	generation: u64,
	query: String,
}

impl ChannelBrowser {
	pub fn open(&mut self, state: &State, guild: Id) {
		self.guild = Some(guild);
		self.generation = state.generation;
		self.query.clear();
	}

	pub fn show(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		active: Option<Id>,
		commands: &mut Vec<Command>,
	) {
		let Some(guild) = self.guild else { return };
		if self.generation != state.generation
			|| active != Some(guild)
			|| state.guild(guild).is_none()
		{
			*self = Self::default();
			return;
		}
		let mut change = None;
		let response = dialog::Dialog::new(
			"browse-channels",
			crate::i18n::translate("channel-browser-title"),
		)
		.subtitle(crate::i18n::translate("channel-browser-subtitle"))
		.icon(icons::Icon::Hash)
		.width(520.0)
		.show(ctx, |body| {
			let enabled = state.can_change_channel_list(guild);
			body.content(|ui| {
				let show_all = state.channel_list_opt_in(guild) != Some(true);
				let mut toggled = show_all;
				ui.add_enabled_ui(enabled, |ui| {
					if crate::channel_menu::toggle_row(
						ui,
						"channel-browser-show-all-channels",
						&mut toggled,
					)
					.changed()
					{
						change = Some(Change::ShowAll(toggled));
					}
				});
				design::input(
					ui,
					egui::TextEdit::singleline(&mut self.query)
						.align(egui::Align2::LEFT_CENTER)
						.hint_text(crate::i18n::translate("channel-browser-search")),
				);
				if let Some(status) = state.channel_list_status(guild) {
					ui.add_space(6.0);
					design::notice(
						ui,
						design::Level::Error,
						&crate::i18n::translate_if_key(status),
					);
				} else if !enabled {
					ui.add_space(6.0);
					design::notice(
						ui,
						design::Level::Warning,
						&crate::i18n::translate("channel-browser-unavailable"),
					);
				}
			});
			body.scroll(220.0, |ui| {
				ui.add_enabled_ui(enabled, |ui| {
					let groups_list = groups(state, guild, &self.query);
					if groups_list.is_empty() {
						design::empty_state(
							ui,
							icons::Icon::Search,
							if self.query.trim().is_empty() {
								"No channels available"
							} else {
								"No matching channels"
							},
							"",
						);
					}
					for (category, channels) in groups_list {
						if let Some(category) = category
							&& let Some(listed) = category_row(ui, state, category)
						{
							change = Some(Change::List {
								channel: category.id,
								listed,
							});
						}
						for channel in channels {
							if let Some(listed) = channel_row(ui, state, channel) {
								change = Some(Change::List {
									channel: channel.id,
									listed,
								});
							}
						}
					}
				});
			});
		});
		if let Some(change) = change
			&& let Some(command) = state.change_channel_list(guild, change)
		{
			commands.push(command);
		}
		if response.close {
			*self = Self::default();
		}
	}
}

/// Viewable channels grouped like the sidebar: uncategorized first, then each category. A
/// query keeps matching channels and categories whose name matches.
fn groups<'a>(
	state: &'a State,
	guild: Id,
	query: &str,
) -> Vec<(Option<&'a Channel>, Vec<&'a Channel>)> {
	let query = query.trim().to_lowercase();
	let rank = |c: &&Channel| (matches!(c.kind, 2 | 13), c.position, c.id);
	let mut categories: Vec<_> = state
		.channels
		.iter()
		.filter(|c| c.guild == Some(guild) && c.kind == 4 && state.can_view(c.id))
		.collect();
	categories.sort_unstable_by_key(|c| (c.position, c.id));
	let matches = |c: &Channel| query.is_empty() || c.name.to_lowercase().contains(&query);
	let children = |parent: Option<Id>, all: bool| {
		let mut list: Vec<_> = state
			.channels
			.iter()
			.filter(|c| {
				c.guild == Some(guild)
					&& !matches!(c.kind, 4 | 10..=12)
					&& state.can_view(c.id)
					&& match parent {
						Some(parent) => c.parent_id == Some(parent),
						None => c
							.parent_id
							.is_none_or(|id| !categories.iter().any(|cat| cat.id == id)),
					} && (all || matches(c))
			})
			.collect();
		list.sort_unstable_by_key(rank);
		list
	};
	let mut groups = vec![(None, children(None, false))];
	for category in &categories {
		let list = children(Some(category.id), matches(category));
		if !list.is_empty() || (state.can_manage_channel(category.id) && matches(category)) {
			groups.push((Some(*category), list));
		}
	}
	groups.retain(|(category, list)| category.is_some() || !list.is_empty());
	groups
}

fn checkbox(ui: &egui::Ui, rect: egui::Rect, on: bool) {
	let colors = design::palette(ui);
	let mark = egui::Rect::from_center_size(
		egui::pos2(rect.right() - 16.0, rect.center().y),
		egui::Vec2::splat(22.0),
	);
	ui.painter().rect(
		mark,
		4,
		if on { colors.accent } else { colors.base },
		crate::design::hairline(ui),
		egui::StrokeKind::Inside,
	);
	if on {
		icons::paint(
			ui.painter(),
			icons::Icon::Check,
			mark.shrink(4.0),
			colors.accent_text,
		);
	}
}

/// Returns the new listed state when the row was clicked.
fn category_row(ui: &mut egui::Ui, state: &State, category: &Channel) -> Option<bool> {
	let colors = design::palette(ui);
	let on = state.channel_followed(category);
	ui.add_space(8.0);
	let mut job = egui::text::LayoutJob::simple_singleline(
		category.name.to_uppercase(),
		egui::FontId::new(12.0, design::semibold_family(ui.ctx())),
		if on { colors.text_strong } else { colors.muted },
	);
	job.wrap = egui::text::TextWrapping::truncate_at_width((ui.available_width() - 48.0).max(16.0));
	let response = ui.add(
		egui::Button::new(())
			.left_text(job)
			.wrap_mode(egui::TextWrapMode::Truncate)
			.min_size(egui::vec2(ui.available_width(), 32.0))
			.frame_when_inactive(false)
			.corner_radius(6),
	);
	let label = crate::i18n::translate("channel-browser-follow-category");
	response.widget_info(|| {
		egui::WidgetInfo::selected(
			egui::Role::CheckBox,
			ui.is_enabled(),
			on,
			format!("{label}, {}", category.name),
		)
	});
	checkbox(ui, response.rect, on);
	response.on_hover_text(label).clicked().then_some(!on)
}

fn channel_row(ui: &mut egui::Ui, state: &State, channel: &Channel) -> Option<bool> {
	let colors = design::palette(ui);
	let on = state.channel_followed(channel);
	let ch_color = if on { colors.text } else { colors.muted };
	let mut ch_job = egui::text::LayoutJob::simple_singleline(
		channel.name.clone(),
		egui::TextStyle::Body.resolve(ui.style()),
		ch_color,
	);
	ch_job.wrap =
		egui::text::TextWrapping::truncate_at_width((ui.available_width() - 72.0).max(16.0));
	let response = ui
		.scope(|ui| {
			ui.spacing_mut().button_padding = egui::vec2(36.0, 8.0);
			ui.add(
				egui::Button::new(())
					.left_text(ch_job)
					.wrap_mode(egui::TextWrapMode::Truncate)
					.min_size(egui::vec2(ui.available_width(), 34.0))
					.frame_when_inactive(false)
					.corner_radius(6),
			)
		})
		.inner;
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, &channel.name)
	});
	icons::paint(
		ui.painter(),
		icons::channel(channel.kind),
		egui::Rect::from_center_size(
			egui::pos2(response.rect.left() + 18.0, response.rect.center().y),
			egui::Vec2::splat(18.0),
		),
		colors.muted,
	);
	checkbox(ui, response.rect, on);
	response.clicked().then_some(!on)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn channel(id: u64, kind: u8, name: &str, parent_id: Option<Id>) -> Channel {
		Channel {
			user_limit: None,
			slowmode: 0,
			last_message: None,
			id: Id(id),
			guild: Some(Id(100)),
			parent_id,
			position: id as i32,
			name: name.into(),
			kind,
			recipients: vec![],
			member_list_id: None,
			tags: None,
			message_count: None,
			icon: None,
		}
	}

	#[test]
	fn empty_categories_stay_hidden_from_non_managers() {
		let mut state = test_support::demo_state();
		state.guilds[0].id = Id(100);
		state.channels = vec![
			channel(4, 4, "Staff Area", None),
			channel(5, 4, "General Area", None),
			channel(6, 0, "general-chat", Some(Id(5))),
		];
		state.invalidate_navigation();
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			if let Some(roles) = &mut guild.roles {
				for role in roles {
					role.bits &= !model::permissions::MANAGE_CHANNELS;
				}
			}
		}
		state.permissions.replace(permissions).unwrap();
		assert!(!state.can_manage_channel(Id(4)));

		let cat_ids = |state: &State, query: &str| -> Vec<u64> {
			groups(state, Id(100), query)
				.into_iter()
				.filter_map(|(cat, _)| cat.map(|c| c.id.0))
				.collect()
		};
		assert_eq!(cat_ids(&state, ""), [5]);
		assert!(cat_ids(&state, "staff").is_empty());

		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		assert!(state.can_manage_channel(Id(4)));
		assert_eq!(cat_ids(&state, ""), [4, 5]);
		assert_eq!(cat_ids(&state, "staff"), [4]);
	}
}
