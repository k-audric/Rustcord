use crate::{design, dialog};
use client_core::{Command, State};
use model::{Id, messaging_permissions::Change};

#[derive(Default)]
pub(super) struct PrivacyDialog {
	requested: bool,
}

impl PrivacyDialog {
	pub fn show(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		guild: Id,
		name: &str,
		commands: &mut Vec<Command>,
	) -> bool {
		if !self.requested && state.messaging_permissions.needs_load() {
			if let Some(command) = state.request_messaging_permissions() {
				commands.push(command);
			}
			self.requested = true;
		} else if !state.messaging_permissions.needs_load() {
			self.requested = false;
		}

		let mut done = false;
		let mut change = None;
		let response = dialog::Dialog::new(
			"server-privacy-settings",
			format!("Privacy Settings — {name}"),
		)
		.width(440.0)
		.show(ctx, |d| {
			d.content(|ui| {
				let busy = state.messaging_permissions.pending;
				if let Some(error) = state.messaging_permissions.error {
					dialog::notice(ui, dialog::Level::Error, error.label());
					if !busy
						&& design::text_action(ui, "Try again").clicked()
						&& let Some(command) = state.request_messaging_permissions()
					{
						commands.push(command);
					}
					ui.add_space(6.0);
				}
				match state.messaging_permissions.visible() {
					None => {
						if busy {
							for (title, detail) in [
								(
									"Direct Messages",
									"Allow DMs from other members in this server",
								),
								(
									"Message requests",
									"Filter messages from server members you may not know.",
								),
								(
									"Share my activity",
									"Share activity information from games and connected apps I use, including when and how I engage.",
								),
								(
									"Activity joining",
									"Allow users to join your activity in this server.",
								),
							] {
								crate::skeleton::form::switch(ui, "", title, Some(detail));
								ui.add_space(8.0);
							}
						}
					}
					Some(settings) => {
						let mut allow_dms = settings.allow_dms(Some(guild));
						let mut filter_requests = settings.filter_requests(Some(guild));
						let mut share_activity = settings.share_activity(guild);
						let mut allow_joining = settings.allow_activity_joining(guild);
						if design::switch(
							ui,
							"Direct Messages",
							Some("Allow DMs from other members in this server"),
							&mut allow_dms,
						)
						.changed()
						{
							change = Some(Change::AllowGuildDms(guild, allow_dms));
						}
						ui.add_space(10.0);
						ui.add_enabled_ui(allow_dms, |ui| {
							if design::switch(
								ui,
								"Message requests",
								Some("Filter messages from server members you may not know."),
								&mut filter_requests,
							)
							.changed()
							{
								change = Some(Change::FilterGuildRequests(guild, filter_requests));
							}
						});
						ui.add_space(10.0);
						if design::switch(
							ui,
							"Share my activity",
							Some(
								"Share activity information from games and connected apps I use, including when and how I engage.",
							),
							&mut share_activity,
						)
						.changed()
						{
							change = Some(Change::ShareGuildActivity(guild, share_activity));
						}
						ui.add_space(10.0);
						if design::switch(
							ui,
							"Activity joining",
							Some("Allow users to join your activity in this server."),
							&mut allow_joining,
						)
						.changed()
						{
							change = Some(Change::AllowGuildActivityJoining(guild, allow_joining));
						}
					}
				}
				if state.demo {
					ui.add_space(6.0);
					dialog::hint(ui, "server-menu-show-offline-preview-no-server-changes");
				}
			});
			d.footer(|ui| {
				done = dialog::action(ui, "Done", dialog::Action::Primary).clicked();
			});
		});

		if let Some(change) = change
			&& let Some(command) = state.update_messaging_permissions(change)
		{
			commands.push(command);
		}
		done || response.close
	}
}
