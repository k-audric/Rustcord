//! Synthetic input checks for account notification controls; no service requests are sent.
use crate::{MessagingUi, design};
use client_core::{
	Command, Envelope, Event, State,
	server_actions::{Action, NotificationOptions},
};
use egui::{Pos2, Rect};
use model::Id;

struct Harness {
	ctx: egui::Context,
	view: MessagingUi,
	state: State,
	commands: Vec<Command>,
	size: egui::Vec2,
}

fn labels(shape: &egui::Shape, clip: Rect, output: &mut Vec<(String, Rect)>) {
	match shape {
		egui::Shape::Text(text) => {
			let rect = text.visual_bounding_rect();
			if clip.intersects(rect) {
				output.push((text.galley.job.text.clone(), rect));
			}
		}
		egui::Shape::Vec(shapes) => {
			for shape in shapes {
				labels(shape, clip, output);
			}
		}
		_ => {}
	}
}

impl Harness {
	fn new(width: f32, height: f32, light: bool) -> Self {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		ctx.set_visuals(if light {
			egui::Visuals::light()
		} else {
			egui::Visuals::dark()
		});
		let mut state = test_support::chat_demo_state();
		let mut snapshot = test_support::permission_snapshot(&state);
		for guild in &mut snapshot.guilds {
			guild.owner = Some(Id(u64::MAX));
			for role in guild.roles.iter_mut().flatten() {
				role.bits = model::permissions::VIEW_CHANNEL;
			}
		}
		state.apply(Envelope {
			generation: state.generation,
			event: Event::Permissions(client_core::permissions::Event::Snapshot(snapshot)),
		});
		assert!(!state.can_manage_guild(Id(10)));
		state.guild_folders = Some(model::guild_folders::Settings {
			folders: vec![model::guild_folders::Folder {
				guild_ids: vec![Id(10)],
				..Default::default()
			}],
			..Default::default()
		});
		state.folders_pending = false;
		state.folders_stale = false;
		Self {
			ctx,
			state,
			commands: vec![],
			size: egui::vec2(width, height),
			view: MessagingUi {
				guild: Some(Id(10)),
				..Default::default()
			},
		}
	}

	fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
		let mut text = vec![];
		let output = self.ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
				events,
				focused: true,
				..Default::default()
			},
			|ui| {
				self.view.server_menu.header(
					ui,
					&mut self.state,
					Id(10),
					"Synthetic server",
					false,
				);
				self.view.server_menu.show(
					ui.ctx(),
					&mut self.state,
					self.view.guild,
					&mut self.commands,
					&mut self.view.avatars,
				);
			},
		);
		for shape in &output.shapes {
			labels(&shape.shape, shape.clip_rect, &mut text);
		}
		output.drop_without_applying_deltas();
		text
	}

	fn settle(&mut self) -> Vec<(String, Rect)> {
		self.frame(vec![]);
		self.frame(vec![])
	}

	fn point(&mut self, label: &str) -> Pos2 {
		let text = self.settle();
		text.iter()
			.rev()
			.find(|(text, _)| text == label)
			.unwrap_or_else(|| panic!("missing visible control {label}: {text:?}"))
			.1
			.center()
	}

	fn click_at(&mut self, point: Pos2, button: egui::PointerButton) {
		for pressed in [true, false] {
			self.frame(vec![
				egui::Event::PointerMoved(point),
				egui::Event::PointerButton {
					pos: point,
					button,
					pressed,
					modifiers: egui::Modifiers::NONE,
				},
			]);
		}
	}

	fn click(&mut self, label: &str) {
		let point = self.point(label);
		self.click_at(point, egui::PointerButton::Primary);
	}

	fn open(&mut self) {
		self.view
			.server_menu
			.open_notifications(&mut self.state, Id(10));
		self.settle();
	}

	fn shown(&mut self) -> bool {
		self.settle()
			.iter()
			.any(|(text, _)| text == "Use server default")
	}
}

#[test]
fn notification_edits_require_save_and_submit_one_sparse_write() {
	let mut h = Harness::new(900.0, 900.0, false);
	let original = h.state.server_notification_settings(Id(10));
	h.open();
	h.click("Only mentions");
	h.click("Suppress role mentions");
	assert!(h.commands.is_empty());
	assert_eq!(h.state.server_notification_settings(Id(10)), original);
	h.click("Save changes");
	assert_eq!(h.commands.len(), 1);
	let Command::ServerAction { action, request } = h.commands[0] else {
		panic!("expected account settings write");
	};
	assert_eq!(
		action,
		Action::Notifications {
			guild: Id(10),
			options: NotificationOptions {
				level: Some(1),
				suppress_roles: Some(!original.suppress_roles.unwrap_or(false)),
				..Default::default()
			},
		}
	);
	assert!(h.state.server_action_pending());
	h.click("Saving…");
	h.click("All messages");
	assert_eq!(
		h.commands.len(),
		1,
		"pending controls cannot enqueue a second write"
	);
	h.state.apply(Envelope {
		generation: h.state.generation,
		event: Event::ServerAction(client_core::server_actions::Event::Written {
			action,
			request,
			result: Ok(None),
		}),
	});
	h.settle();
	assert!(!h.state.server_action_pending());
	assert_eq!(h.state.server_notification_settings(Id(10)).level, Some(1));
	h.click("Save changes");
	assert_eq!(h.commands.len(), 1, "acknowledged draft is clean");
}

#[test]
fn closing_or_changing_context_discards_unsaved_notification_edits() {
	for reason in 0..4 {
		let mut h = Harness::new(900.0, 900.0, false);
		h.open();
		h.click("Nothing");
		match reason {
			0 => h.click("Close"),
			1 => {
				h.state.generation += 1;
			}
			2 => {
				h.view.guild = None;
			}
			_ => {
				h.state.guilds.retain(|guild| guild.id != Id(10));
			}
		}
		assert!(!h.shown());
		assert!(h.commands.is_empty());
		if reason != 3 {
			h.view.guild = Some(Id(10));
			h.open();
			h.click("Save changes");
			assert!(
				h.commands.is_empty(),
				"reopening must not save an old draft"
			);
		}
	}
}

#[test]
fn rail_context_menu_supports_inline_controls_and_non_active_privacy_modal() {
	let mut h = Harness::new(1000.0, 900.0, false);
	let target = Id(200);
	h.state.guilds.push(model::Guild {
		id: target,
		name: "Beta server".into(),
		icon: None,
		emojis: None,
		stickers: None,
		banner: None,
		default_message_notifications: Some(1),
	});
	h.state.guild_folders = Some(model::guild_folders::Settings {
		folders: vec![
			model::guild_folders::Folder {
				guild_ids: vec![target],
				..Default::default()
			},
			model::guild_folders::Folder {
				guild_ids: vec![Id(10)],
				..Default::default()
			},
		],
		..Default::default()
	});
	h.state
		.apply_notification_preferences(client_core::notifications::Event::Settings {
			entries: vec![client_core::notifications::Setting {
				guild: Some(target),
				overrides_known: true,
				muted: Some(false),
				level: Some(3),
				hide_muted_channels: Some(false),
				notify_highlights: Some(0),
				mute_scheduled_events: Some(false),
				mobile_push: Some(true),
				..Default::default()
			}],
			replace: false,
		})
		.unwrap();
	h.state.messaging_permissions.snapshot =
		Some(model::messaging_permissions::Snapshot::default());
	h.view.rail_cache.sync(&h.state);

	let run = |h: &mut Harness, events: Vec<egui::Event>| {
		let mut text = vec![];
		let output = h.ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
				events,
				focused: true,
				..Default::default()
			},
			|ui| {
				ui.set_width(72.0);
				h.view.server_folders(ui, &mut h.state, &mut h.commands);
				if let Some((guild, options)) =
					h.view.server_menu.notification_write_requested.take()
					&& let Some(command) = h.state.update_server_notifications(guild, options)
				{
					h.commands.push(command);
				}
				if let Some((guild, hide)) = h.view.server_menu.hide_muted_requested.take()
					&& let Some(command) = h.state.update_server_notifications(
						guild,
						NotificationOptions {
							hide_muted_channels: Some(hide),
							..Default::default()
						},
					) {
					h.commands.push(command);
				}
				h.view.server_menu.show(
					ui.ctx(),
					&mut h.state,
					h.view.guild,
					&mut h.commands,
					&mut h.view.avatars,
				);
			},
		);
		for shape in &output.shapes {
			labels(&shape.shape, shape.clip_rect, &mut text);
		}
		output.drop_without_applying_deltas();
		text
	};

	let click_at = |h: &mut Harness, pos: Pos2, button: egui::PointerButton| {
		for pressed in [true, false] {
			run(
				h,
				vec![
					egui::Event::PointerMoved(pos),
					egui::Event::PointerButton {
						pos,
						button,
						pressed,
						modifiers: egui::Modifiers::NONE,
					},
				],
			);
		}
		run(h, vec![]);
		run(h, vec![])
	};

	let text = run(&mut h, vec![]);
	let tile_pos = text
		.iter()
		.find(|(label, _)| label == "Bs")
		.unwrap_or_else(|| panic!("missing Beta server rail tile: {text:?}"))
		.1
		.center();

	let menu_text = click_at(&mut h, tile_pos, egui::PointerButton::Secondary);
	for expected in [
		"Mark As Read",
		"Mute Server",
		"Notification Settings",
		"Only @mentions",
		"Hide Muted Channels",
		"Privacy Settings",
		"Edit Per-server Profile",
		"Move to...",
		"Copy Server Info",
	] {
		assert!(
			menu_text
				.iter()
				.any(|(label, _)| label.lines().any(|line| line == expected)),
			"missing rail menu item {expected}: {menu_text:?}"
		);
	}

	let mute_pos = menu_text
		.iter()
		.find(|(label, _)| label == "Mute Server")
		.unwrap()
		.1
		.center();
	let sub_text = {
		run(&mut h, vec![egui::Event::PointerMoved(mute_pos)]);
		run(&mut h, vec![]);
		run(&mut h, vec![])
	};
	let hour_pos = sub_text
		.iter()
		.find(|(label, _)| label == "For 1 Hour")
		.unwrap_or_else(|| panic!("missing Mute Server submenu items: {sub_text:?}"))
		.1
		.center();
	click_at(&mut h, hour_pos, egui::PointerButton::Primary);
	assert_eq!(h.view.guild, Some(Id(10)), "rail mute keeps active server");
	assert_eq!(h.commands.len(), 1);
	let Command::ServerAction { action, request } = h.commands.pop().unwrap() else {
		panic!("expected mute ServerAction");
	};
	assert_eq!(
		action,
		Action::Notifications {
			guild: target,
			options: NotificationOptions {
				muted: Some(true),
				mute_for: Some(3600),
				..Default::default()
			},
		}
	);
	h.state.apply(Envelope {
		generation: h.state.generation,
		event: Event::ServerAction(client_core::server_actions::Event::Written {
			action,
			request,
			result: Ok(None),
		}),
	});
	assert_eq!(
		h.state.server_notification_settings(target).muted,
		Some(true)
	);

	let menu_text = click_at(&mut h, tile_pos, egui::PointerButton::Secondary);
	let notif_pos = menu_text
		.iter()
		.find(|(label, _)| label.starts_with("Notification Settings"))
		.unwrap()
		.1
		.center();
	let notif_sub_text = {
		run(&mut h, vec![egui::Event::PointerMoved(notif_pos)]);
		run(&mut h, vec![]);
		run(&mut h, vec![])
	};
	let highlights_pos = notif_sub_text
		.iter()
		.find(|(label, _)| label == "Suppress Highlights")
		.unwrap_or_else(|| {
			panic!("missing Notification Settings submenu items: {notif_sub_text:?}")
		})
		.1
		.center();
	let menu_after_toggle = click_at(&mut h, highlights_pos, egui::PointerButton::Primary);
	assert_eq!(h.commands.len(), 1);
	let Command::ServerAction { action, request } = h.commands.pop().unwrap() else {
		panic!("expected highlights ServerAction");
	};
	assert_eq!(
		action,
		Action::Notifications {
			guild: target,
			options: NotificationOptions {
				notify_highlights: Some(1),
				..Default::default()
			},
		}
	);
	h.state.apply(Envelope {
		generation: h.state.generation,
		event: Event::ServerAction(client_core::server_actions::Event::Written {
			action,
			request,
			result: Ok(None),
		}),
	});
	assert_eq!(
		h.state
			.server_notification_settings(target)
			.notify_highlights,
		Some(1)
	);

	let privacy_pos = menu_after_toggle
		.iter()
		.find(|(label, _)| label == "Privacy Settings")
		.unwrap_or_else(|| panic!("parent menu should stay open: {menu_after_toggle:?}"))
		.1
		.center();
	let modal_text = click_at(&mut h, privacy_pos, egui::PointerButton::Primary);
	assert_eq!(
		h.view.guild,
		Some(Id(10)),
		"opening rail Privacy Settings must not switch active server"
	);
	assert!(
		modal_text
			.iter()
			.any(|(label, _)| label == "Privacy Settings — Beta server"),
		"privacy modal must open for right-clicked server: {modal_text:?}"
	);

	let dm_pos = modal_text
		.iter()
		.find(|(label, _)| label == "Direct Messages")
		.unwrap()
		.1
		.center();
	let modal_text = click_at(&mut h, dm_pos, egui::PointerButton::Primary);
	let snapshot = h.state.messaging_permissions.snapshot.as_ref().unwrap();
	assert!(!snapshot.allow_dms(Some(target)));

	let requests_pos = modal_text
		.iter()
		.find(|(label, _)| label == "Message requests")
		.unwrap()
		.1
		.center();
	click_at(&mut h, requests_pos, egui::PointerButton::Primary);
	assert!(
		h.state
			.messaging_permissions
			.snapshot
			.as_ref()
			.unwrap()
			.filter_requests(Some(target)),
		"disabled Message requests cannot toggle while Direct Messages is off"
	);

	for (label, check) in [
		(
			"Share my activity",
			model::messaging_permissions::Snapshot::share_activity
				as fn(&model::messaging_permissions::Snapshot, Id) -> bool,
		),
		(
			"Activity joining",
			model::messaging_permissions::Snapshot::allow_activity_joining,
		),
	] {
		let pos = modal_text
			.iter()
			.find(|(t, _)| t == label)
			.unwrap()
			.1
			.center();
		click_at(&mut h, pos, egui::PointerButton::Primary);
		assert!(
			!check(
				h.state.messaging_permissions.snapshot.as_ref().unwrap(),
				target
			),
			"{label} must persist for target guild"
		);
	}

	let done_pos = run(&mut h, vec![])
		.iter()
		.find(|(label, _)| label == "Done")
		.unwrap()
		.1
		.center();
	let after_close = click_at(&mut h, done_pos, egui::PointerButton::Primary);
	assert!(
		!after_close
			.iter()
			.any(|(label, _)| label == "Privacy Settings — Beta server")
	);
}

#[test]
fn hydrated_privacy_modal_opens_without_fetching_or_saving_banner_and_rolls_back() {
	let mut h = Harness::new(1000.0, 900.0, false);
	let target = Id(200);
	h.state.demo = false;
	h.state.auth = client_core::auth::AuthState::Authenticated;
	h.state.gateway_connected = true;
	h.state.guilds.push(model::Guild {
		id: target,
		name: "Beta server".into(),
		icon: None,
		emojis: None,
		stickers: None,
		banner: None,
		default_message_notifications: Some(1),
	});
	h.state
		.hydrate_messaging_permissions(model::messaging_permissions::Snapshot::default());
	h.view.server_menu.open_privacy(&mut h.state, target);

	let run = |h: &mut Harness, events: Vec<egui::Event>| {
		let mut text = vec![];
		let output = h.ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
				events,
				focused: true,
				..Default::default()
			},
			|ui| {
				h.view.server_menu.show(
					ui.ctx(),
					&mut h.state,
					Some(target),
					&mut h.commands,
					&mut h.view.avatars,
				);
			},
		);
		for shape in &output.shapes {
			labels(&shape.shape, shape.clip_rect, &mut text);
		}
		output.drop_without_applying_deltas();
		text
	};

	let modal_text = run(&mut h, vec![]);
	assert!(
		h.commands.is_empty(),
		"warm hydrated state must not trigger a settings-proto read on open"
	);
	assert!(!modal_text.iter().any(|(label, _)| label == "Saving…"));

	let dm_pos = modal_text
		.iter()
		.find(|(label, _)| label == "Direct Messages")
		.unwrap()
		.1
		.center();
	for pressed in [true, false] {
		run(
			&mut h,
			vec![
				egui::Event::PointerMoved(dm_pos),
				egui::Event::PointerButton {
					pos: dm_pos,
					button: egui::PointerButton::Primary,
					pressed,
					modifiers: egui::Modifiers::NONE,
				},
			],
		);
	}
	let after_toggle = run(&mut h, vec![]);
	assert!(!after_toggle.iter().any(|(label, _)| label == "Saving…"));
	assert_eq!(h.commands.len(), 1);
	assert!(
		!h.state
			.messaging_permissions
			.visible()
			.unwrap()
			.allow_dms(Some(target))
	);
	assert!(
		h.state
			.messaging_permissions
			.snapshot
			.as_ref()
			.unwrap()
			.allow_dms(Some(target))
	);

	let command = h.commands.pop().unwrap();
	h.state.command_rejected(command);
	let after_reject = run(&mut h, vec![]);
	assert!(
		h.state
			.messaging_permissions
			.visible()
			.unwrap()
			.allow_dms(Some(target))
	);
	assert!(
		after_reject
			.iter()
			.any(|(label, _)| label.contains("not queued"))
	);
}
