//! Voice Soundboard popover: browse, search, preview locally, send to voice channel, and adjust volume.
use crate::{design, icons};
use client_core::{Command, State};
use egui::RichText;
use model::{Id, soundboard::Sound};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct SoundboardUi {
	pub open: bool,
	filter: String,
	opened_frame: u64,
	requested_guilds: BTreeSet<Id>,
	favorites: BTreeSet<Id>,
	last_played: Option<(Id, f64)>,
}

impl SoundboardUi {
	pub fn toggle(&mut self, ctx: &egui::Context) {
		self.open = !self.open;
		if self.open {
			self.opened_frame = ctx.cumulative_frame_nr();
		}
	}

	pub fn reset(&mut self) {
		self.open = false;
		self.requested_guilds.clear();
		self.favorites.clear();
		self.filter.clear();
		self.last_played = None;
	}

	#[allow(clippy::too_many_arguments)]
	pub fn show(
		&mut self,
		ctx: &egui::Context,
		anchor: egui::Rect,
		state: &mut State,
		soundboard_volume: &mut Option<u16>,
		soundboard_muted: &mut bool,
		preview_request: &mut Option<(Id, f32)>,
		commands: &mut Vec<Command>,
	) {
		if !self.open {
			return;
		}
		if !egui::Popup::is_any_open(ctx)
			&& ctx.memory(|m| m.top_modal_layer()).is_none()
			&& ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
		{
			self.open = false;
			return;
		}
		let Some(call) = state.voice.active.as_ref() else {
			self.reset();
			return;
		};
		let call_channel = call.channel;
		let call_guild = state.channel(call_channel).and_then(|c| c.guild);
		if !state.demo && state.gateway_connected {
			if !state.default_soundboard_loaded && !state.soundboard_loading {
				commands.push(state.request_soundboard(None));
			} else if let Some(guild) = call_guild
				&& !state.guild_soundboard_sounds.contains_key(&guild)
				&& !self.requested_guilds.contains(&guild)
				&& !state.soundboard_loading
			{
				self.requested_guilds.insert(guild);
				commands.push(state.request_soundboard(Some(guild)));
			}
		}

		let viewport = ctx.content_rect();
		let width = 340.0_f32.min((viewport.width() - 24.0).max(240.0));
		let height = 400.0_f32.min((viewport.height() - 48.0).max(240.0));
		let min_x = viewport.left() + 12.0;
		let max_x = (viewport.right() - width - 12.0).max(min_x);
		let min_y = viewport.top() + 12.0;
		let max_y = (viewport.bottom() - height - 12.0).max(min_y);
		let pos = egui::pos2(
			anchor.left().clamp(min_x, max_x),
			(anchor.top() - height - 8.0).clamp(min_y, max_y),
		);
		let colors = design::palette_for(ctx);
		let area_id = egui::Id::unique("voice-soundboard-popover");
		let (opacity, y_offset) = design::popout_entrance(ctx, area_id);
		let resp = egui::Area::new(area_id)
			.order(egui::Order::Foreground)
			.fixed_pos(pos + egui::vec2(0.0, y_offset))
			.show(ctx, |ui| {
				ui.multiply_opacity(opacity);
				egui::Frame::NONE
					.fill(colors.raised)
					.stroke(design::hairline(ui))
					.corner_radius(12)
					.shadow(ui.style().visuals.popup_shadow)
					.inner_margin(egui::Margin::same(14))
					.show(ui, |ui| {
						ui.set_width(width - 28.0);
						ui.set_min_height(height - 28.0);
						ui.set_max_height(height - 28.0);
						self.contents(
							ui,
							state,
							call_channel,
							call_guild,
							soundboard_volume,
							soundboard_muted,
							preview_request,
							commands,
						);
					});
			})
			.response;

		let just_opened = ctx.cumulative_frame_nr() <= self.opened_frame + 1;
		if !just_opened
			&& ctx.input(|i| i.pointer.primary_clicked())
			&& let Some(pointer) = ctx.input(|i| i.pointer.interact_pos())
			&& !resp.rect.contains(pointer)
			&& !anchor.contains(pointer)
		{
			self.open = false;
		}
	}

	#[allow(clippy::too_many_arguments)]
	fn contents(
		&mut self,
		ui: &mut egui::Ui,
		state: &mut State,
		call_channel: Id,
		call_guild: Option<Id>,
		soundboard_volume: &mut Option<u16>,
		soundboard_muted: &mut bool,
		preview_request: &mut Option<(Id, f32)>,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		ui.horizontal(|ui| {
			ui.add(
				egui::Label::new(
					design::semibold(ui, "Soundboard", 15.5).color(colors.text_strong),
				)
				.selectable(false),
			);
			ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
				ui.spacing_mut().item_spacing.x = 6.0;
				if icons::button(ui, icons::Icon::Close, 24.0, "Close soundboard (Esc)").clicked() {
					self.open = false;
				}
				let can_refresh = !state.demo && state.gateway_connected;
				if ui
					.add_enabled_ui(can_refresh, |ui| {
						icons::button(ui, icons::Icon::Reload, 24.0, "Refresh soundboard")
					})
					.inner
					.on_disabled_hover_text(if state.demo {
						"Soundboard refresh is unavailable in offline preview"
					} else {
						"Connect to refresh server soundboard sounds"
					})
					.clicked()
				{
					if let Some(guild) = call_guild {
						self.requested_guilds.insert(guild);
						commands.push(state.request_soundboard(Some(guild)));
					} else {
						commands.push(state.request_soundboard(None));
					}
				}
			});
		});
		ui.add_space(6.0);
		ui.horizontal(|ui| {
			let clearable = !self.filter.is_empty();
			let input_w = (ui.available_width() - if clearable { 34.0 } else { 0.0 }).max(80.0);
			ui.allocate_ui(egui::vec2(input_w, 0.0), |ui| {
				design::input(
					ui,
					egui::TextEdit::singleline(&mut self.filter)
						.align(egui::Align2::LEFT_CENTER)
						.hint_text("Search sounds…"),
				);
			});
			if clearable && icons::button(ui, icons::Icon::Close, 26.0, "Clear filter").clicked() {
				self.filter.clear();
			}
		});
		ui.add_space(6.0);

		let demo_sounds = if state.demo {
			vec![
				Sound {
					id: Id(91001),
					guild_id: None,
					name: "Airhorn".into(),
					volume: 0.7,
					emoji_name: Some("📯".into()),
					emoji_id: None,
					available: true,
				},
				Sound {
					id: Id(91002),
					guild_id: None,
					name: "Quack".into(),
					volume: 0.8,
					emoji_name: Some("🦆".into()),
					emoji_id: None,
					available: true,
				},
				Sound {
					id: Id(91003),
					guild_id: None,
					name: "Rimshot".into(),
					volume: 0.8,
					emoji_name: Some("🥁".into()),
					emoji_id: None,
					available: true,
				},
				Sound {
					id: Id(91004),
					guild_id: None,
					name: "Cricket".into(),
					volume: 0.65,
					emoji_name: Some("🦗".into()),
					emoji_id: None,
					available: true,
				},
				Sound {
					id: Id(91005),
					guild_id: None,
					name: "Sad Trombone".into(),
					volume: 0.75,
					emoji_name: Some("🎺".into()),
					emoji_id: None,
					available: true,
				},
				Sound {
					id: Id(91006),
					guild_id: None,
					name: "Golf Clap".into(),
					volume: 0.75,
					emoji_name: Some("👏".into()),
					emoji_id: None,
					available: true,
				},
			]
		} else {
			Vec::new()
		};

		let guild_sounds: Vec<Sound> = call_guild
			.and_then(|g| state.guild_soundboard_sounds.get(&g))
			.cloned()
			.unwrap_or_default();
		let defaults: Vec<Sound> = if state.demo {
			demo_sounds
		} else {
			state.default_soundboard_sounds.clone()
		};

		let query = self.filter.trim().to_lowercase();
		let matches_query = |s: &Sound| query.is_empty() || s.name.to_lowercase().contains(&query);
		let guild_filtered: Vec<Sound> = guild_sounds.into_iter().filter(matches_query).collect();
		let default_filtered: Vec<Sound> = defaults.into_iter().filter(matches_query).collect();

		let list_height = (ui.available_height() - 48.0).max(80.0);
		egui::ScrollArea::vertical()
			.id_salt("voice-soundboard-scroll")
			.max_height(list_height)
			.auto_shrink([false, false])
			.show(ui, |ui| {
				let layout = *ui.layout();
				design::scroll_gutter(ui, "soundboard-scroll-body", 12.0, 80.0, layout, |ui| {
					if state.soundboard_loading
						&& guild_filtered.is_empty()
						&& default_filtered.is_empty()
					{
						ui.add_space(28.0);
						ui.vertical_centered(|ui| {
							ui.spinner();
							ui.label(
								RichText::new("Loading sounds…")
									.size(12.5)
									.color(colors.muted),
							);
						});
					} else if let Some(err) = state.soundboard_error
						&& guild_filtered.is_empty()
						&& default_filtered.is_empty()
					{
						design::notice(ui, design::Level::Warning, err);
					} else if guild_filtered.is_empty() && default_filtered.is_empty() {
						design::empty_state(
							ui,
							icons::Icon::Soundboard,
							"No sounds found",
							"Try clearing the filter or joining another server voice channel.",
						);
					} else {
						if !guild_filtered.is_empty() {
							let server_name = call_guild
								.and_then(|g| state.guild(g))
								.map_or("This Server", |g| g.name.as_str());
							self.render_group(
								ui,
								server_name,
								&guild_filtered,
								state.demo,
								call_channel,
								preview_request,
								commands,
							);
							ui.add_space(8.0);
						}
						let favs: Vec<Sound> = guild_filtered
							.iter()
							.chain(default_filtered.iter())
							.filter(|s| self.favorites.contains(&s.id))
							.cloned()
							.collect();
						if !favs.is_empty() {
							self.render_group(
								ui,
								"Favorites",
								&favs,
								state.demo,
								call_channel,
								preview_request,
								commands,
							);
							ui.add_space(8.0);
						}
						if !default_filtered.is_empty() {
							self.render_group(
								ui,
								"Default Sounds",
								&default_filtered,
								state.demo,
								call_channel,
								preview_request,
								commands,
							);
						}
					}
				});
			});

		design::card_divider(ui);
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 8.0;
			let mute_btn = icons::button(
				ui,
				icons::Icon::Speaker,
				26.0,
				if *soundboard_muted {
					"Unmute soundboard"
				} else {
					"Mute soundboard"
				},
			);
			let slash_t = ui.ctx().animate_bool_with_time(
				mute_btn.id.with("sb-muted-slash"),
				*soundboard_muted,
				design::motion_time(ui, 0.14),
			);
			if slash_t > 0.01 {
				let r = mute_btn.rect.shrink(5.0);
				let end = r.left_bottom().lerp(r.right_top(), slash_t);
				ui.painter().line_segment(
					[r.left_bottom(), end],
					egui::Stroke::new(1.8, colors.danger.gamma_multiply(slash_t)),
				);
			}
			if mute_btn.clicked() {
				*soundboard_muted = !*soundboard_muted;
			}
			let vol_color = if *soundboard_muted {
				colors.muted.gamma_multiply(0.5)
			} else {
				colors.muted
			};
			ui.label(RichText::new("Volume").size(12.0).color(vol_color));
			let vol = soundboard_volume.get_or_insert(100);
			ui.add_enabled_ui(!*soundboard_muted, |ui| {
				design::slider(ui, vol, 0..=200, "%");
			});
		});
	}

	#[allow(clippy::too_many_arguments)]
	fn render_group(
		&mut self,
		ui: &mut egui::Ui,
		heading: &str,
		sounds: &[Sound],
		demo: bool,
		call_channel: Id,
		preview_request: &mut Option<(Id, f32)>,
		commands: &mut Vec<Command>,
	) {
		let colors = design::palette(ui);
		ui.label(design::semibold(ui, heading.to_uppercase(), 10.5).color(colors.muted));
		ui.add_space(4.0);
		let col_w = ((ui.available_width() - 8.0) * 0.5).max(80.0);
		for pair in sounds.chunks(2) {
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				for sound in pair {
					ui.allocate_ui_with_layout(
						egui::vec2(col_w, 40.0),
						egui::Layout::top_down(egui::Align::LEFT),
						|ui| {
							let tile_id =
								ui.make_persistent_id(("soundboard-tile", heading, sound.id));
							let prev_hot = ui
								.ctx()
								.data(|d| d.get_temp::<bool>(tile_id).unwrap_or(false));
							let hot_t = ui.ctx().animate_bool_with_time(
								tile_id.with("hot-t"),
								prev_hot,
								if prev_hot {
									0.0
								} else {
									ui.style().animation_time
								},
							);
							let now = ui.input(|i| i.time);
							let pulse = self
								.last_played
								.filter(|(played_id, _)| *played_id == sound.id)
								.map_or(0.0, |(_, at)| {
									if design::reduced_motion(ui.ctx()) || now <= 0.0 {
										0.0
									} else {
										let age = (now - at).max(0.0) as f32;
										if age < 0.28 {
											ui.ctx().request_repaint();
											(1.0 - age / 0.28).powi(3)
										} else {
											0.0
										}
									}
								});
							let inner_w = (col_w - 16.0).max(40.0);
							let actions_w = 42.0;
							let body_w = (inner_w - actions_w - 4.0).max(32.0);
							let mut preview_clicked = false;
							let mut preview_resp = None;
							let mut fav_resp = None;
							let mut tile_resp = None;
							let base_fill = colors.base.lerp_to_gamma(colors.hover, hot_t);
							let fill =
								base_fill.lerp_to_gamma(colors.accent.gamma_multiply(0.24), pulse);
							let hairline = design::hairline(ui);
							let stroke_color = hairline
								.color
								.lerp_to_gamma(colors.accent.gamma_multiply(0.7), hot_t.max(pulse));
							let frame = egui::Frame::NONE
								.fill(fill)
								.stroke(egui::Stroke::new(1.0, stroke_color))
								.corner_radius(8)
								.inner_margin(egui::Margin::symmetric(8, 6))
								.show(ui, |ui| {
									ui.set_width(inner_w);
									ui.horizontal(|ui| {
										ui.spacing_mut().item_spacing.x = 4.0;
										let body_resp = ui.allocate_ui_with_layout(
											egui::vec2(body_w, 26.0),
											egui::Layout::left_to_right(egui::Align::Center),
											|ui| {
												ui.set_width(body_w);
												ui.spacing_mut().item_spacing.x = 5.0;
												if let Some(emoji) = &sound.emoji_name {
													ui.add(
														egui::Label::new(
															RichText::new(emoji).size(14.0),
														)
														.selectable(false),
													);
												}
												ui.add(
													egui::Label::new(
														design::medium(ui, &sound.name, 12.0)
															.color(if sound.available {
																colors.text_strong
															} else {
																colors.muted
															}),
													)
													.truncate()
													.selectable(false),
												);
											},
										);
										let resp = ui
											.interact(
												body_resp.response.rect,
												tile_id,
												if sound.available {
													egui::Sense::click()
												} else {
													egui::Sense::hover()
												},
											)
											.on_hover_cursor(if sound.available {
												egui::CursorIcon::PointingHand
											} else {
												egui::CursorIcon::Default
											});
										resp.widget_info(|| {
											egui::WidgetInfo::labeled(
												egui::Role::Button,
												sound.available,
												&sound.name,
											)
										});
										if !sound.available {
											resp.clone().on_hover_text(
												"This sound isn't available in the current channel",
											);
										}
										tile_resp = Some(resp);

										let starred = self.favorites.contains(&sound.id);
										let preview = ui
											.scope(|ui| {
												ui.multiply_opacity(egui::lerp(0.55..=1.0, hot_t));
												icons::button(
													ui,
													icons::Icon::Speaker,
													20.0,
													"Preview locally",
												)
											})
											.inner;
										if preview.clicked() {
											preview_clicked = true;
											self.last_played = Some((sound.id, now));
											*preview_request = Some((sound.id, sound.volume));
										}
										preview_resp = Some(preview);

										let fav = {
											let fav_label = if starred {
												"Remove favorite"
											} else {
												"Favorite sound"
											};
											let (rect, response) = ui.allocate_exact_size(
												egui::Vec2::splat(18.0),
												egui::Sense::click(),
											);
											let fav_hot =
												response.hovered() || response.has_focus();
											let fav_hot_t = ui.ctx().animate_bool_with_time(
												response.id.with("fav-hot"),
												fav_hot,
												if fav_hot {
													0.0
												} else {
													ui.style().animation_time
												},
											);
											if response.is_pointer_button_down_on() {
												ui.painter().rect_filled(rect, 5, colors.selected);
											} else if fav_hot_t > 0.01 {
												ui.painter().rect_filled(
													rect,
													5,
													colors.hover.gamma_multiply(fav_hot_t),
												);
											}
											if response.has_focus() {
												design::paint_focus_ring(ui, rect, 5);
											}
											let icon_color = if starred {
												colors.warning
											} else {
												colors
													.muted
													.gamma_multiply(egui::lerp(0.55..=1.0, hot_t))
													.lerp_to_gamma(colors.text_strong, fav_hot_t)
											};
											icons::paint(
												ui.painter(),
												if starred {
													icons::Icon::StarFill
												} else {
													icons::Icon::Star
												},
												egui::Rect::from_center_size(
													rect.center(),
													egui::Vec2::splat(icons::button_glyph_size(
														18.0,
													)),
												),
												icon_color,
											);
											response.widget_info(|| {
												egui::WidgetInfo::selected(
													egui::Role::Button,
													true,
													starred,
													fav_label,
												)
											});
											icons::immediate_tooltip(
												response.on_hover_cursor(
													egui::CursorIcon::PointingHand,
												),
												fav_label,
											)
										};
										if fav.clicked() {
											preview_clicked = true;
											if !self.favorites.remove(&sound.id)
												&& self.favorites.len() < 32
											{
												self.favorites.insert(sound.id);
											}
										}
										fav_resp = Some(fav);
									});
								});
							let tile_resp = tile_resp.expect("soundboard tile body");
							if tile_resp.has_focus() {
								design::paint_focus_ring(ui, frame.response.rect, 8);
							}
							let preview_resp = preview_resp.expect("soundboard preview button");
							let fav_resp = fav_resp.expect("soundboard favorite button");
							let tile_hot = tile_resp.hovered()
								|| tile_resp.has_focus()
								|| preview_resp.hovered()
								|| preview_resp.has_focus()
								|| fav_resp.hovered()
								|| fav_resp.has_focus()
								|| frame.response.contains_pointer();
							ui.ctx().data_mut(|d| d.insert_temp(tile_id, tile_hot));
							if !preview_clicked && sound.available && tile_resp.clicked() {
								self.last_played = Some((sound.id, now));
								if demo {
									*preview_request = Some((sound.id, sound.volume));
								} else {
									commands.push(Command::SendSoundboardSound {
										channel: call_channel,
										sound_id: sound.id,
										source_guild_id: sound.guild_id,
									});
								}
							}
						},
					);
				}
			});
			ui.add_space(4.0);
		}
	}
}
