//! Server Scheduled Events sheet: live/upcoming events list, RSVP toggles, and channel jumps.
use crate::{design, dialog, icons};
use client_core::{Command, State};
use model::{Id, events::ScheduledEvent};

#[derive(Default)]
pub(super) struct EventsSheet {
	guild: Option<Id>,
}

fn format_event_time(raw: &str) -> String {
	if let Some((date, time)) = raw.split_once('T') {
		let hhmm: String = time.chars().take(5).collect();
		format!("{date} · {hhmm} UTC")
	} else {
		raw.to_owned()
	}
}

fn entity_label(state: &State, event: &ScheduledEvent) -> String {
	if let Some(channel_id) = event.channel_id
		&& let Some(channel) = state.channel(channel_id)
	{
		return format!("#{}", channel.name);
	}
	if let Some(location) = &event.location {
		return location.clone();
	}
	match event.entity_type {
		1 => "Stage Channel".into(),
		2 => "Voice Channel".into(),
		_ => "External Location".into(),
	}
}

impl EventsSheet {
	pub fn open(&mut self, guild: Id) {
		self.guild = Some(guild);
	}

	pub fn close(&mut self) {
		self.guild = None;
	}

	pub fn show(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		commands: &mut Vec<Command>,
	) -> Option<Id> {
		let guild = self.guild?;
		let Some(guild_name) = state.guild(guild).map(|g| g.name.clone()) else {
			self.guild = None;
			return None;
		};
		let mut jump_channel = None;
		let mut close = false;
		let colors = design::palette_for(ctx);
		let loading = state.scheduled_events.loading_guild == Some(guild);
		let error = state.scheduled_events.error;
		let toggling = state.scheduled_events.toggling;

		let mut events = state.guild_events(guild).to_vec();
		events.sort_by_key(|ev| (if ev.is_live() { 0 } else { ev.status }, ev.id.0));

		let title = format!("{guild_name} — Events");
		let response = dialog::Dialog::new(("server-events", guild), title)
			.icon(icons::Icon::Calendar)
			.width(560.0)
			.show(ctx, |d| {
				d.content(|ui| {
					ui.horizontal(|ui| {
						let live_count = events.iter().filter(|e| e.is_live()).count();
						let upcoming = events.iter().filter(|e| e.status == 1).count();
						let summary = if live_count > 0 {
							format!("{live_count} live · {upcoming} upcoming")
						} else {
							format!("{upcoming} upcoming")
						};
						ui.label(egui::RichText::new(summary).size(12.5).color(colors.muted));
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							if ui
								.add_enabled(!loading, egui::Button::new("Refresh").small())
								.clicked()
								&& let Some(cmd) = state.request_scheduled_events(guild)
							{
								commands.push(cmd);
							}
							if loading {
								ui.add(egui::Spinner::new().size(14.0));
							}
						});
					});
					ui.add_space(8.0);
					if let Some(error) = error {
						ui.label(egui::RichText::new(error).size(12.5).color(colors.danger));
						ui.add_space(6.0);
					}
					if events.is_empty() && !loading {
						ui.add_space(16.0);
						ui.vertical_centered(|ui| {
							ui.label(
								design::medium(ui, "No scheduled events yet.", 14.0)
									.color(colors.muted),
							);
						});
						ui.add_space(16.0);
						return;
					}
					egui::ScrollArea::vertical()
						.max_height(380.0)
						.show(ui, |ui| {
							for ev in &events {
								design::glass_frame(ui, colors.raised, egui::Margin::same(14))
									.corner_radius(10)
									.show(ui, |ui| {
										ui.horizontal(|ui| {
											if ev.is_live() {
												egui::Frame::new()
													.fill(colors.positive.gamma_multiply(0.18))
													.corner_radius(6)
													.inner_margin(egui::Margin::symmetric(8, 3))
													.show(ui, |ui| {
														ui.label(
															design::semibold(ui, "LIVE NOW", 11.0)
																.color(colors.positive),
														);
													});
											} else {
												ui.label(
													design::medium(
														ui,
														format_event_time(&ev.scheduled_start_time),
														12.0,
													)
													.color(colors.accent),
												);
											}
											ui.with_layout(
												egui::Layout::right_to_left(egui::Align::Center),
												|ui| {
													let busy =
														toggling.is_some_and(|(id, _)| id == ev.id);
													let label = if ev.interested {
														"Interested ✓"
													} else {
														"Interested"
													};
													let btn = if ev.interested {
														egui::Button::new(
															egui::RichText::new(label)
																.size(12.5)
																.color(colors.accent_text),
														)
														.fill(colors.accent)
														.corner_radius(8)
													} else {
														egui::Button::new(
															egui::RichText::new(label)
																.size(12.5)
																.color(colors.text_strong),
														)
														.corner_radius(8)
													};
													if ui.add_enabled(!busy, btn).clicked()
														&& let Some(cmd) = state
															.toggle_event_interest(guild, ev.id)
													{
														commands.push(cmd);
													}
													ui.label(
														egui::RichText::new(format!(
															"{} interested",
															ev.user_count
														))
														.size(12.0)
														.color(colors.muted),
													);
												},
											);
										});
										ui.add_space(6.0);
										ui.label(
											design::semibold(ui, &ev.name, 15.0)
												.color(colors.text_strong),
										);
										if let Some(desc) = &ev.description {
											ui.add_space(4.0);
											ui.add(
												egui::Label::new(
													egui::RichText::new(desc)
														.size(13.0)
														.color(colors.muted),
												)
												.wrap(),
											);
										}
										ui.add_space(8.0);
										let place = entity_label(state, ev);
										if let Some(ch_id) = ev.channel_id
											&& state.can_view(ch_id)
										{
											if ui
												.add(
													egui::Button::new(
														egui::RichText::new(format!(
															"Open {place}"
														))
														.size(12.0)
														.color(colors.text),
													)
													.corner_radius(6),
												)
												.clicked()
											{
												jump_channel = Some(ch_id);
												close = true;
											}
										} else {
											ui.label(
												egui::RichText::new(place)
													.size(12.0)
													.color(colors.muted),
											);
										}
									});
								ui.add_space(8.0);
							}
						});
				});
				d.footer(|ui| {
					if ui.button("Close").clicked() {
						close = true;
					}
				});
			});
		if close || response.close {
			self.close();
		}
		jump_channel
	}
}
