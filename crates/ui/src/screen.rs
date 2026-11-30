//! Screen selection is a local intent; the desktop owns capture and stream credentials.
use client_core::{
	State,
	screen::{
		Resolution, Settings, Source, SourceId, offered_frame_rates, offered_resolutions, picture,
	},
	voice::Phase,
};
use model::Id;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug)]
pub enum Request {
	Start(Settings),
	Update(Settings),
	Stop,
}

/// The source and quality chosen when this device's share started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveShare {
	/// `None` when the platform picker exposes only a placeholder source name.
	pub title: Option<String>,
	pub height: u32,
	pub fps: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum SourceTab {
	#[default]
	All,
	Screens,
	Windows,
}

pub struct ScreenUi {
	pub context: Option<(u64, Id, u64)>,
	pub open: bool,
	pub sources: Vec<Source>,
	pub selected: Option<SourceId>,
	pub refresh_requested: bool,
	pub request: Option<Request>,
	pub busy: bool,
	/// Capture has produced a frame for this device's live share.
	pub sharing: bool,
	pub active_settings: Option<Settings>,
	pub changing: bool,
	pub viewer_count: u16,
	pub viewers: Vec<Id>,
	/// Kept apart from the dialog so later picker changes do not relabel a running share.
	pub(crate) started: Option<LiveShare>,
	/// Owned when it carries a run-time detail such as a Windows error code.
	pub status: Cow<'static, str>,
	pub capture_status: Option<&'static str>,
	pub supported: bool,
	pub preview: Option<egui::TextureHandle>,
	/// Bounded preview thumbnails for the source picker grid; dropped when the modal closes.
	thumbnails: Vec<(SourceId, egui::TextureHandle)>,
	/// The share is running and the local picture is intentionally not updating.
	pub preview_paused: bool,
	resolution: Resolution,
	/// Selection the current resolution was chosen for. `None` until sources arrive.
	quality_for: Option<SourceId>,
	source_geometry: Option<(SourceId, u32, u32, u32)>,
	fps: u32,
	cursor: bool,
	audio: bool,
	tab: SourceTab,
	tab_touched: bool,
	filter: String,
}
impl Default for ScreenUi {
	fn default() -> Self {
		Self {
			context: None,
			open: false,
			sources: Vec::new(),
			selected: None,
			refresh_requested: false,
			request: None,
			busy: false,
			sharing: false,
			active_settings: None,
			changing: false,
			viewer_count: 0,
			viewers: Vec::new(),
			started: None,
			status: Cow::Borrowed(""),
			capture_status: None,
			supported: false,
			preview: None,
			thumbnails: Vec::new(),
			preview_paused: false,
			resolution: Resolution::Source,
			quality_for: None,
			source_geometry: None,
			fps: 30,
			cursor: true,
			audio: cfg!(target_os = "macos"),
			tab: SourceTab::All,
			tab_touched: false,
			filter: String::new(),
		}
	}
}
impl ScreenUi {
	/// Drops all cached picker preview textures to free GPU memory as soon as picking ends.
	pub fn clear_thumbnails(&mut self) {
		self.thumbnails.clear();
	}

	fn thumbnail(&self, id: SourceId) -> Option<&egui::TextureHandle> {
		self.thumbnails
			.iter()
			.find(|(existing, _)| *existing == id)
			.map(|(_, tex)| tex)
	}

	/// Stores one bounded preview thumbnail (`<= 320×180` RGBA, max 24 slots) for `id`.
	pub fn accept_thumbnail(
		&mut self,
		ctx: &egui::Context,
		id: SourceId,
		width: u32,
		height: u32,
		rgba: &[u8],
	) {
		const MAX_THUMBS: usize = 24;
		let expected = (width as usize)
			.checked_mul(height as usize)
			.and_then(|px| px.checked_mul(4));
		let slot = self
			.thumbnails
			.iter()
			.position(|(existing, _)| *existing == id);
		if width == 0
			|| height == 0
			|| width > 320
			|| height > 180
			|| expected != Some(rgba.len())
			|| (slot.is_none() && self.thumbnails.len() >= MAX_THUMBS)
		{
			return;
		}
		let image =
			egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba);
		let tex = ctx.load_texture(
			format!("screen-thumb-{id:?}"),
			image,
			egui::TextureOptions::LINEAR,
		);
		match slot {
			Some(index) => self.thumbnails[index].1 = tex,
			None => self.thumbnails.push((id, tex)),
		}
	}

	pub(crate) fn launch(&mut self, state: &State) {
		let Some(call) = &state.voice.active else {
			return;
		};
		if self.busy {
			self.request = Some(Request::Stop);
			return;
		}
		self.context = Some((state.generation, call.channel, call.request));
		self.changing = false;
		self.open = true;
		self.selected = None;
		self.quality_for = None;
		self.tab = SourceTab::All;
		self.tab_touched = false;
		self.filter.clear();
		self.sources.clear();
		self.thumbnails.clear();
		self.prepare_sources(state, None);
	}

	pub(crate) fn open_change(&mut self, state: &State) {
		let (Some(call), Some(active)) = (&state.voice.active, self.active_settings) else {
			return;
		};
		self.context = Some((state.generation, call.channel, call.request));
		self.changing = true;
		self.open = true;
		self.selected = Some(active.source);
		self.resolution = self.active_resolution().unwrap_or(self.resolution);
		self.quality_for = Some(active.source);
		self.fps = active.fps;
		self.cursor = active.cursor;
		self.audio = active.audio;
		self.tab = SourceTab::All;
		self.tab_touched = false;
		self.filter.clear();
		self.sources.clear();
		self.thumbnails.clear();
		self.prepare_sources(state, Some(active.source));
	}

	fn prepare_sources(&mut self, state: &State, keep_selected: Option<SourceId>) {
		if state.demo {
			self.sources = if cfg!(target_os = "macos") {
				vec![Source {
					id: SourceId::SystemPicker,
					name: "Choose with the macOS system picker".into(),
					width: 0,
					height: 0,
					refresh_hz: 0,
				}]
			} else {
				vec![
					Source {
						id: SourceId::Display(1),
						name: "Display 1 · Synthetic preview".into(),
						width: 2560,
						height: 1440,
						refresh_hz: 165,
					},
					Source {
						id: SourceId::Window(2),
						name: "Project notes · Synthetic window".into(),
						width: 1280,
						height: 720,
						refresh_hz: 60,
					},
				]
			};
			self.selected = keep_selected
				.filter(|id| self.sources.iter().any(|source| source.id == *id))
				.or_else(|| self.sources.first().map(|source| source.id));
			self.status = "Offline preview · no screen is captured".into();
		} else {
			self.refresh_requested = true;
			self.status = "Looking for screens and windows…".into();
		}
	}

	pub fn sync_live(&mut self, settings: Option<Settings>) {
		self.active_settings = settings;
		if let Some(settings) = settings {
			if let Some(started) = &mut self.started {
				started.height = settings.height;
				started.fps = settings.fps;
			}
		} else {
			self.source_geometry = None;
			self.changing = false;
		}
	}

	pub(crate) fn active_source_geometry(&self) -> (u32, u32, u32) {
		let Some(active) = self.active_settings else {
			return (0, 0, 0);
		};
		if let Some((id, width, height, refresh_hz)) = self.source_geometry
			&& id == active.source
		{
			return (width, height, refresh_hz);
		}
		if let Some(source) = self
			.sources
			.iter()
			.find(|source| source.id == active.source)
		{
			return (source.width, source.height, source.refresh_hz);
		}
		(active.width, active.height, active.fps.max(60))
	}

	pub(crate) fn active_resolution(&self) -> Option<Resolution> {
		let active = self.active_settings?;
		let (width, height, _) = self.active_source_geometry();
		let after_pick = active.source.sized_after_pick();
		if picture(self.resolution, width, height, after_pick)
			== Some((active.width, active.height))
		{
			return Some(self.resolution);
		}
		offered_resolutions(width, height, after_pick)
			.find(|&res| {
				picture(res, width, height, after_pick) == Some((active.width, active.height))
			})
			.or_else(|| {
				offered_resolutions(width, height, after_pick).find(|&res| match res {
					Resolution::Preset { height, .. } => height == active.height,
					Resolution::Source => false,
				})
			})
			.or(Some(Resolution::Source))
	}

	pub(crate) fn request_live_update(
		&mut self,
		resolution: Option<Resolution>,
		fps: Option<u32>,
		audio: Option<bool>,
	) {
		let Some(active) = self.active_settings else {
			return;
		};
		let res = resolution.unwrap_or_else(|| self.active_resolution().unwrap_or(self.resolution));
		let (src_w, src_h, _) = self.active_source_geometry();
		let (width, height) = picture(res, src_w, src_h, active.source.sized_after_pick())
			.unwrap_or((active.width, active.height));
		let next = Settings {
			source: active.source,
			width,
			height,
			fps: fps.unwrap_or(active.fps),
			cursor: active.cursor,
			audio: audio.unwrap_or(active.audio),
		};
		if !next.valid() {
			return;
		}
		self.resolution = res;
		self.fps = next.fps;
		self.audio = next.audio;
		self.sync_live(Some(next));
		self.request = Some(Request::Update(next));
	}
	fn selected_source(&self) -> Option<&Source> {
		self.sources
			.iter()
			.find(|source| Some(source.id) == self.selected)
	}

	fn geometry(&self) -> (u32, u32, u32) {
		self.selected_source().map_or((0, 0, 0), |source| {
			(source.width, source.height, source.refresh_hz)
		})
	}

	/// Whether the selected source is sized only after the system picker.
	fn sized_after_pick(&self) -> bool {
		self.selected_source()
			.is_some_and(|source| source.id.sized_after_pick())
	}

	fn align_quality(&mut self) {
		let (width, height, refresh) = self.geometry();
		let offered: Vec<_> = offered_resolutions(width, height, self.sized_after_pick()).collect();
		if offered.is_empty() {
			return;
		}
		if self.quality_for.is_none() && self.quality_for != self.selected {
			self.resolution = preferred_resolution(&offered);
		}
		self.quality_for = self.selected;
		if !offered.contains(&self.resolution) {
			self.resolution = preferred_resolution(&offered);
		}
		let rates: Vec<_> = offered_frame_rates(refresh).collect();
		if !rates.contains(&self.fps) {
			self.fps = rates
				.into_iter()
				.rev()
				.find(|fps| *fps <= self.fps)
				.unwrap_or(30);
		}
	}

	fn settings(&self) -> Option<Settings> {
		let source = self.selected_source()?;
		let (width, height) = picture(
			self.resolution,
			source.width,
			source.height,
			source.id.sized_after_pick(),
		)?;
		let settings = Settings {
			source: source.id,
			width,
			height,
			fps: self.fps,
			cursor: self.cursor,
			audio: self.audio,
		};
		settings.valid().then_some(settings)
	}
	pub(super) fn show(&mut self, ctx: &egui::Context, state: &State) {
		let current = state
			.voice
			.active
			.as_ref()
			.filter(|c| c.phase != Phase::Failed)
			.map(|c| (state.generation, c.channel, c.request));
		if self.context.is_some() && current != self.context {
			self.preview = None;
			self.thumbnails.clear();
			self.open = false;
			self.sources.clear();
			self.selected = None;
			self.quality_for = None;
			self.tab = SourceTab::All;
			self.tab_touched = false;
			self.filter.clear();
			self.request = None;
			self.refresh_requested = false;
			self.sharing = false;
			self.active_settings = None;
			self.source_geometry = None;
			self.changing = false;
			self.started = None;
		}
		if !self.open {
			return;
		}
		let mut cancel = false;
		let mut share = false;
		let mut quick_share = false;
		let mut share_allowed = false;
		let response = crate::dialog::Dialog::new(
			"screen-share-settings",
			crate::i18n::translate("screen-show-share-your-screen"),
		)
		.icon(crate::icons::Icon::ScreenShare)
		.subtitle(crate::i18n::translate(
			"screen-show-choose-what-people-in-this-call-can-see",
		))
		.width(720.0)
		.show(ctx, |d| {
			if d.available_height() < 620.0 {
				d.scroll(160.0, |ui| quick_share |= self.body(ui, state));
			} else {
				d.content(|ui| quick_share |= self.body(ui, state));
			}
			d.footer(|ui| {
				share_allowed = !state.demo
					&& self.supported
					&& (!self.busy || self.changing)
					&& self.settings().is_some()
					&& state.voice.active.as_ref().is_some_and(|call| {
						matches!(call.phase, Phase::Connected | Phase::Waiting)
							&& state.can_stream(call.channel)
					});
				ui.add_enabled_ui(share_allowed, |ui| {
					let action_label = if self.changing {
						"Switch Stream"
					} else {
						"screen-show-share-screen"
					};
					share = crate::dialog::action(ui, action_label, crate::dialog::Action::Primary)
						.clicked();
				});
				cancel |=
					crate::dialog::action(ui, "screen-show-cancel", crate::dialog::Action::Neutral)
						.clicked();
			});
		});
		share |= quick_share && share_allowed;
		cancel |= response.close;
		if share
			&& !cancel
			&& let Some(settings) = self.settings()
		{
			self.source_geometry = self
				.selected_source()
				.map(|source| (source.id, source.width, source.height, source.refresh_hz));
			self.started = self.selected_source().map(|source| LiveShare {
				title: (!matches!(source.id, SourceId::SystemPicker | SourceId::Portal))
					.then(|| source.name.clone()),
				height: settings.height,
				fps: settings.fps,
			});
			self.active_settings = Some(settings);
			self.request = Some(if self.changing {
				Request::Update(settings)
			} else {
				Request::Start(settings)
			});
		}
		if cancel || share {
			self.open = false;
			self.changing = false;
			self.thumbnails.clear();
		}
	}

	fn body(&mut self, ui: &mut egui::Ui, state: &State) -> bool {
		let colors = crate::design::palette(ui);
		let screens = self.sources.iter().filter(|s| is_screen(s)).count();
		let windows = self.sources.iter().filter(|s| is_window(s)).count();
		if !self.tab_touched && screens > 0 && windows > 0 {
			self.tab = if self.selected_source().is_some_and(is_window) {
				SourceTab::Windows
			} else {
				SourceTab::Screens
			};
		}

		let can_refresh = !state.demo && !cfg!(target_os = "linux");
		let mut refreshed = false;
		let avail_w = ui.available_width();
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 8.0;
			if screens > 0 && windows > 0 {
				let bar_w = (avail_w - 46.0).max(200.0);
				egui::Frame::new()
					.fill(colors.base)
					.stroke(crate::design::hairline(ui))
					.corner_radius(10)
					.inner_margin(egui::Margin::same(3))
					.show(ui, |ui| {
						ui.set_width((bar_w - 8.0).max(160.0));
						let seg_w = ((bar_w - 11.0) * 0.5).max(80.0);
						ui.horizontal(|ui| {
							ui.spacing_mut().item_spacing.x = 3.0;
							for (tab, icon, title, count) in [
								(
									SourceTab::Windows,
									crate::icons::Icon::ScreenShare,
									"Applications",
									windows,
								),
								(
									SourceTab::Screens,
									crate::icons::Icon::Television,
									"Entire Screen",
									screens,
								),
							] {
								if top_tab_segment(
									ui,
									icon,
									title,
									count,
									self.tab == tab,
									egui::vec2(seg_w, 32.0),
								)
								.clicked()
								{
									self.tab = tab;
									self.tab_touched = true;
								}
							}
						});
					});
			} else {
				ui.allocate_ui_with_layout(
					egui::vec2((avail_w - 46.0).max(120.0), 38.0),
					egui::Layout::left_to_right(egui::Align::Center),
					|ui| {
						ui.label(crate::design::eyebrow(
							ui,
							crate::i18n::translate("screen-body-screen-or-window"),
							colors.muted,
						));
					},
				);
			}

			ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
				refreshed = ui
					.add_enabled_ui(can_refresh, refresh_icon_button)
					.inner
					.clicked();
			});
		});

		if refreshed {
			self.selected = None;
			self.quality_for = None;
			self.tab = SourceTab::All;
			self.tab_touched = false;
			self.filter.clear();
			self.sources.clear();
			self.thumbnails.clear();
			self.refresh_requested = true;
			self.status = "Looking for screens and windows…".into();
		}

		let tab_count = match self.tab {
			SourceTab::Screens => screens,
			SourceTab::Windows => windows,
			SourceTab::All => self.sources.len(),
		};
		if tab_count > 4 || !self.filter.trim().is_empty() {
			ui.add_space(8.0);
			source_filter_input(
				ui,
				&mut self.filter,
				match self.tab {
					SourceTab::Windows => "Filter applications…",
					SourceTab::Screens => "Filter screens…",
					SourceTab::All => "Filter sources…",
				},
			);
		}

		ui.add_space(10.0);
		let mut quick_share = false;
		egui::ScrollArea::vertical()
			.id_salt("screen-sources")
			.max_height(344.0)
			.auto_shrink([false, true])
			.show(ui, |ui| {
				egui::Frame::NONE
					.inner_margin(egui::Margin {
						right: 10,
						..Default::default()
					})
					.show(ui, |ui| {
						ui.set_width(ui.available_width());
						quick_share = self.source_list(ui);
					});
			});

		self.align_quality();
		let (width, height, refresh) = self.geometry();
		let live_summary = match self.settings() {
			Some(settings) => format!("{}×{} · {} fps", settings.width, settings.height, self.fps),
			None => {
				let res = match self.resolution {
					Resolution::Source => crate::i18n::translate("screen-body-source"),
					Resolution::Preset { height, .. } => format!("{height}p"),
				};
				format!("{res} · {} fps", self.fps)
			}
		};

		ui.add_space(12.0);
		egui::Frame::new()
			.fill(colors.raised)
			.stroke(crate::design::hairline(ui))
			.corner_radius(12)
			.inner_margin(egui::Margin::symmetric(14, 11))
			.show(ui, |ui| {
				ui.set_width(ui.available_width());
				let offered: Vec<_> =
					offered_resolutions(width, height, self.sized_after_pick()).collect();
				let rates: Vec<_> = offered_frame_rates(refresh).collect();
				if ui.available_width() >= 590.0 {
					ui.horizontal(|ui| {
						ui.spacing_mut().item_spacing.x = 12.0;
						self.resolution_selector(ui, &offered);
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							ui.spacing_mut().item_spacing.x = 6.0;
							self.fps_selector(ui, &rates);
						});
					});
				} else {
					self.resolution_selector(ui, &offered);
					ui.add_space(8.0);
					self.fps_selector(ui, &rates);
				}

				ui.add_space(8.0);
				let rule = ui.available_rect_before_wrap();
				ui.painter()
					.hline(rule.x_range(), rule.top(), crate::design::hairline(ui));
				ui.add_space(8.0);

				let draw_toggles =
					|ui: &mut egui::Ui, cursor: &mut bool, audio: &mut bool, supported: bool| {
						inline_toggle(
							ui,
							"screen-body-show-cursor",
							"screen-body-include-the-pointer-in-the-shared-video",
							cursor,
						);
						if supported {
							let audio_hint = if cfg!(target_os = "macos") {
								"screen-body-send-what-your-mac-plays-along-with-the-screen-rustcord"
							} else if cfg!(target_os = "windows") {
								"screen-body-share-the-shared-apps-sound-or-other-apps-for-a-screen"
							} else {
								"screen-body-share-sound-from-other-apps-even-when-sharing-one-window"
							};
							inline_toggle(ui, "screen-body-share-system-audio", audio_hint, audio);
						}
					};
				let draw_summary = |ui: &mut egui::Ui| {
					egui::Frame::new()
						.fill(colors.base)
						.stroke(crate::design::hairline(ui))
						.corner_radius(6)
						.inner_margin(egui::Margin::symmetric(9, 4))
						.show(ui, |ui| {
							ui.label(
								crate::design::medium(ui, &live_summary, 12.0)
									.color(colors.text_strong),
							);
						});
				};
				if ui.available_width() >= 460.0 {
					ui.horizontal(|ui| {
						ui.spacing_mut().item_spacing.x = 16.0;
						draw_toggles(ui, &mut self.cursor, &mut self.audio, self.supported);
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							draw_summary(ui);
						});
					});
				} else {
					ui.horizontal_wrapped(|ui| {
						ui.spacing_mut().item_spacing = egui::vec2(12.0, 6.0);
						draw_toggles(ui, &mut self.cursor, &mut self.audio, self.supported);
					});
					ui.add_space(6.0);
					draw_summary(ui);
				}
			});

		if !self.status.is_empty() && self.status != "Choose a screen or window" {
			ui.add_space(10.0);
			crate::design::notice(ui, crate::design::Level::Info, &self.status);
		}
		quick_share
	}

	fn resolution_selector(&mut self, ui: &mut egui::Ui, offered: &[Resolution]) {
		let colors = crate::design::palette(ui);
		let label = crate::i18n::translate("screen-body-quality");
		ui.horizontal(|ui| {
			ui.spacing_mut().item_spacing.x = 6.0;
			ui.label(crate::design::medium(ui, label, 12.0).color(colors.muted));
			egui::Frame::new()
				.fill(colors.base)
				.stroke(crate::design::hairline(ui))
				.corner_radius(8)
				.inner_margin(egui::Margin::same(2))
				.show(ui, |ui| {
					ui.horizontal(|ui| {
						ui.spacing_mut().item_spacing.x = 2.0;
						for &resolution in offered {
							let label = match resolution {
								Resolution::Source => "screen-body-source".to_owned(),
								Resolution::Preset { height, .. } => format!("{height}p"),
							};
							if segment(ui, &label, self.resolution == resolution).clicked() {
								self.resolution = resolution;
							}
						}
					});
				});
		});
	}

	fn fps_selector(&mut self, ui: &mut egui::Ui, rates: &[u32]) {
		let colors = crate::design::palette(ui);
		let rtl = ui.layout().horizontal_placement() == egui::Align::Max;
		let draw_track = |ui: &mut egui::Ui, fps: &mut u32| {
			egui::Frame::new()
				.fill(colors.base)
				.stroke(crate::design::hairline(ui))
				.corner_radius(8)
				.inner_margin(egui::Margin::same(2))
				.show(ui, |ui| {
					ui.horizontal(|ui| {
						ui.spacing_mut().item_spacing.x = 2.0;
						for &rate in rates {
							if segment(ui, &format!("{rate}"), *fps == rate).clicked() {
								*fps = rate;
							}
						}
					});
				});
		};
		if rtl {
			draw_track(ui, &mut self.fps);
			ui.label(crate::design::medium(ui, "FPS", 12.0).color(colors.muted));
		} else {
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 6.0;
				ui.label(crate::design::medium(ui, "FPS", 12.0).color(colors.muted));
				draw_track(ui, &mut self.fps);
			});
		}
	}

	fn source_list(&mut self, ui: &mut egui::Ui) -> bool {
		let colors = crate::design::palette(ui);
		let needle = self.filter.trim().to_lowercase();
		let mut matching: Vec<usize> = self
			.sources
			.iter()
			.enumerate()
			.filter(|(_, source)| {
				let tab_ok = match self.tab {
					SourceTab::All => true,
					SourceTab::Screens => is_screen(source),
					SourceTab::Windows => is_window(source),
				};
				if !tab_ok {
					return false;
				}
				if needle.is_empty() {
					return true;
				}
				source_display_name(source).to_lowercase().contains(&needle)
			})
			.map(|(index, _)| index)
			.collect();

		if matching.is_empty() {
			egui::Frame::new()
				.fill(colors.base)
				.stroke(crate::design::hairline(ui))
				.corner_radius(10)
				.inner_margin(egui::Margin::symmetric(16, 28))
				.show(ui, |ui| {
					ui.set_width(ui.available_width());
					ui.vertical_centered(|ui| {
						ui.spacing_mut().item_spacing.y = 8.0;
						crate::icons::inline(
							ui,
							crate::icons::Icon::ScreenShare,
							30.0,
							colors.muted,
						);
						let message = if !needle.is_empty() {
							format!("No sources match \"{}\"", self.filter.trim())
						} else {
							crate::i18n::translate(
								"screen-source-list-no-screens-or-windows-are-available-yet",
							)
						};
						ui.add(
							egui::Label::new(
								egui::RichText::new(message).size(13.0).color(colors.muted),
							)
							.wrap(),
						);
						if !needle.is_empty()
							&& crate::design::button(
								ui,
								"Clear filter",
								crate::design::ButtonKind::Outline,
							)
							.clicked()
						{
							self.filter.clear();
						}
					});
				});
			return false;
		}

		// Displays stay ahead of windows in All view without mutating `self.sources`.
		if self.tab == SourceTab::All {
			matching.sort_by_key(|&index| !is_screen(&self.sources[index]));
		}

		let avail = ui.available_width();
		let two_col = avail >= 460.0
			&& matching.len() >= 2
			&& !matching
				.iter()
				.all(|&index| self.sources[index].id.sized_after_pick());

		let mut picked = None;
		let mut double_clicked = false;
		if two_col {
			let gap = 14.0;
			let card_w = ((avail - gap) * 0.5).max(200.0);
			let preview_h = (card_w * 9.0 / 16.0).round().clamp(112.0, 178.0);
			let mut iter = matching.into_iter();
			while let Some(left_idx) = iter.next() {
				let right_idx = iter.next();
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = gap;
					let left = &self.sources[left_idx];
					let resp = source_card(
						ui,
						left,
						self.thumbnail(left.id),
						self.selected == Some(left.id),
						card_w,
						preview_h,
					);
					if resp.clicked() || resp.double_clicked() {
						picked = Some(left.id);
					}
					double_clicked |= resp.double_clicked();
					if let Some(right_idx) = right_idx {
						let right = &self.sources[right_idx];
						let resp = source_card(
							ui,
							right,
							self.thumbnail(right.id),
							self.selected == Some(right.id),
							card_w,
							preview_h,
						);
						if resp.clicked() || resp.double_clicked() {
							picked = Some(right.id);
						}
						double_clicked |= resp.double_clicked();
					}
				});
				ui.add_space(10.0);
			}
		} else {
			let single_system_picker =
				matching.len() == 1 && self.sources[matching[0]].id.sized_after_pick();
			let card_w = if single_system_picker {
				avail
			} else {
				avail.min(400.0)
			};
			let preview_h = if single_system_picker {
				84.0
			} else {
				(card_w * 9.0 / 16.0).round().clamp(112.0, 196.0)
			};
			let left_pad = ((avail - card_w) * 0.5).max(0.0);
			for index in matching {
				let source = &self.sources[index];
				ui.horizontal(|ui| {
					if left_pad > 0.5 {
						ui.add_space(left_pad);
					}
					let resp = source_card(
						ui,
						source,
						self.thumbnail(source.id),
						self.selected == Some(source.id),
						card_w,
						preview_h,
					);
					if resp.clicked() || resp.double_clicked() {
						picked = Some(source.id);
					}
					double_clicked |= resp.double_clicked();
				});
				ui.add_space(8.0);
			}
		}
		if let Some(id) = picked {
			self.selected = Some(id);
		}
		double_clicked
	}
}

fn is_screen(source: &Source) -> bool {
	matches!(source.id, SourceId::Display(_) | SourceId::X11Desktop)
}

fn is_window(source: &Source) -> bool {
	matches!(source.id, SourceId::Window(_))
}

fn source_display_name(source: &Source) -> Cow<'_, str> {
	if source.id == SourceId::SystemPicker {
		Cow::Owned(crate::i18n::translate("screen-macos-system-picker"))
	} else {
		Cow::Borrowed(source.name.as_str())
	}
}

fn fit_preview_rect(bounds: egui::Rect, image_size: egui::Vec2) -> egui::Rect {
	if image_size.x <= 0.0 || image_size.y <= 0.0 {
		return bounds;
	}
	let scale = (bounds.width() / image_size.x).min(bounds.height() / image_size.y);
	egui::Rect::from_center_size(bounds.center(), image_size * scale)
}

fn source_card(
	ui: &mut egui::Ui,
	source: &Source,
	thumbnail: Option<&egui::TextureHandle>,
	selected: bool,
	width: f32,
	preview_h: f32,
) -> egui::Response {
	let colors = crate::design::palette(ui);
	let caption_h = 24.0;
	let caption_gap = 6.0;
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2(width, preview_h + caption_gap + caption_h),
		egui::Sense::click(),
	);
	let hot = response.hovered() || response.has_focus();
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("screen-card-hot"),
		hot && !selected,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	let select_t = ui.ctx().animate_bool_with_time(
		response.id.with("screen-card-sel"),
		selected,
		if selected {
			0.0
		} else {
			ui.style().animation_time
		},
	);

	let preview_rect = egui::Rect::from_min_size(rect.min, egui::vec2(width, preview_h));
	let stage_fill = if crate::design::effective_dark(ui.visuals().dark_mode) {
		egui::Color32::from_rgb(0x0D, 0x0F, 0x14)
	} else {
		colors.base
	};
	ui.painter().rect_filled(preview_rect, 10, stage_fill);

	let kind_icon = if is_screen(source) {
		crate::icons::Icon::Television
	} else {
		crate::icons::Icon::ScreenShare
	};

	if let Some(tex) = thumbnail {
		let fit = fit_preview_rect(preview_rect, tex.resolution_vec2());
		let corner = if fit.width() + 2.0 >= preview_rect.width()
			&& fit.height() + 2.0 >= preview_rect.height()
		{
			10
		} else {
			7
		};
		egui::Image::from_texture((tex.id(), fit.size()))
			.corner_radius(corner)
			.paint_at(ui, fit);
	} else {
		let circle_bg = colors.raised.lerp_to_gamma(colors.hover, hover_t);
		let icon_center = preview_rect.center() - egui::vec2(0.0, 6.0);
		ui.painter().circle_filled(icon_center, 22.0, circle_bg);
		ui.painter()
			.circle_stroke(icon_center, 22.0, crate::design::hairline(ui));
		crate::icons::paint(
			ui.painter(),
			kind_icon,
			egui::Rect::from_center_size(icon_center, egui::Vec2::splat(20.0)),
			colors.muted.lerp_to_gamma(colors.text_strong, select_t),
		);
		let kind_hint = match source.id {
			SourceId::Display(_) | SourceId::X11Desktop => "Display",
			SourceId::Window(_) => "Application",
			SourceId::SystemPicker | SourceId::Portal => "System picker",
		};
		ui.painter().text(
			icon_center + egui::vec2(0.0, 32.0),
			egui::Align2::CENTER_CENTER,
			kind_hint,
			egui::FontId::new(11.5, crate::design::medium_family(ui.ctx())),
			colors.muted,
		);
	}

	if hover_t > 0.01 && !selected {
		ui.painter().rect_filled(
			preview_rect,
			10,
			egui::Color32::from_white_alpha((10.0 * hover_t) as u8),
		);
	}

	if source.width > 0 && source.height > 0 {
		let spec = if is_screen(source) && source.refresh_hz > 0 {
			format!(
				"{}×{} · {}Hz",
				source.width, source.height, source.refresh_hz
			)
		} else {
			format!("{}×{}", source.width, source.height)
		};
		let galley = ui.painter().layout_no_wrap(
			spec,
			egui::FontId::new(10.5, crate::design::medium_family(ui.ctx())),
			egui::Color32::WHITE,
		);
		let pill_size = egui::vec2(galley.size().x + 12.0, 19.0);
		let pill_rect = egui::Rect::from_min_size(
			preview_rect.right_bottom() - pill_size - egui::vec2(8.0, 8.0),
			pill_size,
		);
		ui.painter().rect(
			pill_rect,
			5,
			egui::Color32::from_black_alpha(182),
			egui::Stroke::new(1.0, egui::Color32::from_white_alpha(26)),
			egui::StrokeKind::Inside,
		);
		ui.painter().galley(
			egui::pos2(
				pill_rect.center().x - galley.size().x * 0.5,
				pill_rect.center().y - galley.size().y * 0.5,
			),
			galley,
			egui::Color32::WHITE,
		);
	}

	let rim = crate::design::hairline(ui).color;
	let stroke_color = rim
		.lerp_to_gamma(colors.muted.gamma_multiply(0.7), hover_t)
		.lerp_to_gamma(colors.accent, select_t);
	let stroke_w = egui::lerp(1.0..=2.0, select_t);
	ui.painter().rect_stroke(
		preview_rect,
		10,
		egui::Stroke::new(stroke_w, stroke_color),
		egui::StrokeKind::Inside,
	);

	if selected {
		let check_center = egui::pos2(preview_rect.right() - 16.0, preview_rect.top() + 16.0);
		ui.painter()
			.circle_filled(check_center, 11.5, egui::Color32::from_black_alpha(96));
		ui.painter()
			.circle_filled(check_center, 10.0, colors.accent);
		crate::icons::paint(
			ui.painter(),
			crate::icons::Icon::Check,
			egui::Rect::from_center_size(check_center, egui::Vec2::splat(11.0)),
			colors.accent_text,
		);
	}

	let caption_rect = egui::Rect::from_min_max(
		egui::pos2(rect.left() + 2.0, preview_rect.bottom() + caption_gap),
		egui::pos2(rect.right() - 2.0, rect.bottom()),
	);
	let icon_rect = egui::Rect::from_center_size(
		egui::pos2(caption_rect.left() + 8.0, caption_rect.center().y),
		egui::Vec2::splat(15.0),
	);
	crate::icons::paint(
		ui.painter(),
		kind_icon,
		icon_rect,
		colors.muted.lerp_to_gamma(colors.text_strong, select_t),
	);

	let source_name = source_display_name(source);
	let text_left = icon_rect.right() + 7.0;
	let text_width = (caption_rect.right() - text_left).max(40.0);
	let text_color = if selected {
		colors.text_strong
	} else {
		colors.text.lerp_to_gamma(colors.text_strong, hover_t)
	};
	let mut name_job = egui::text::LayoutJob::simple_singleline(
		source_name.clone().into_owned(),
		egui::FontId::new(13.5, crate::design::semibold_family(ui.ctx())),
		text_color,
	);
	name_job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
	let name_galley = ui.painter().layout_job(name_job);
	let truncated = name_galley.elided;
	ui.painter().galley(
		egui::pos2(
			text_left,
			caption_rect.center().y - name_galley.size().y * 0.5,
		),
		name_galley,
		text_color,
	);

	response.widget_info(|| {
		egui::WidgetInfo::selected(
			egui::Role::RadioButton,
			true,
			selected,
			source_name.as_ref(),
		)
	});
	if truncated {
		response.on_hover_text(source_name.as_ref())
	} else {
		response
	}
}

fn top_tab_segment(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	title: &str,
	count: usize,
	selected: bool,
	size: egui::Vec2,
) -> egui::Response {
	let colors = crate::design::palette(ui);
	let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
	let hot = response.hovered() || response.has_focus();
	let t = ui.ctx().animate_bool_with_time(
		response.id.with("top-tab-hot"),
		hot && !selected,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if selected {
		ui.painter().rect_filled(rect, 8, colors.raised);
		ui.painter().rect_stroke(
			rect,
			8,
			crate::design::hairline(ui),
			egui::StrokeKind::Inside,
		);
	} else if t > 0.01 {
		ui.painter()
			.rect_filled(rect, 8, colors.hover.gamma_multiply(t));
	}

	let ink = if selected {
		colors.text_strong
	} else {
		colors.muted.lerp_to_gamma(colors.text_strong, t)
	};
	let label_galley = ui.painter().layout_no_wrap(
		title.to_owned(),
		egui::FontId::new(13.0, crate::design::semibold_family(ui.ctx())),
		ink,
	);
	let count_galley = ui.painter().layout_no_wrap(
		count.to_string(),
		egui::FontId::new(11.0, crate::design::medium_family(ui.ctx())),
		colors.muted,
	);
	let badge_w = count_galley.size().x + 10.0;
	let total_w = 15.0 + 7.0 + label_galley.size().x + 7.0 + badge_w;
	let start_x = rect.center().x - total_w * 0.5;
	crate::icons::paint(
		ui.painter(),
		icon,
		egui::Rect::from_center_size(
			egui::pos2(start_x + 7.5, rect.center().y),
			egui::Vec2::splat(15.0),
		),
		ink,
	);
	ui.painter().galley(
		egui::pos2(
			start_x + 22.0,
			rect.center().y - label_galley.size().y * 0.5,
		),
		label_galley.clone(),
		ink,
	);
	let badge_rect = egui::Rect::from_center_size(
		egui::pos2(
			start_x + 22.0 + label_galley.size().x + 7.0 + badge_w * 0.5,
			rect.center().y,
		),
		egui::vec2(badge_w, 17.0),
	);
	ui.painter().rect_filled(
		badge_rect,
		8,
		if selected {
			colors.hover
		} else {
			colors.raised
		},
	);
	ui.painter().galley(
		egui::pos2(
			badge_rect.center().x - count_galley.size().x * 0.5,
			badge_rect.center().y - count_galley.size().y * 0.5,
		),
		count_galley,
		if selected { colors.text } else { colors.muted },
	);

	response.widget_info(|| {
		egui::WidgetInfo::selected(
			egui::Role::Tab,
			true,
			selected,
			format!("{title} ({count})"),
		)
	});
	response
}

fn refresh_icon_button(ui: &mut egui::Ui) -> egui::Response {
	let colors = crate::design::palette(ui);
	let label = crate::i18n::translate("screen-body-refresh");
	let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(38.0), egui::Sense::click());
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let t = ui.ctx().animate_bool_with_time(
		response.id.with("refresh-hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	let fill = colors.raised.lerp_to_gamma(colors.hover, t);
	ui.painter().rect(
		rect,
		10,
		if enabled {
			fill
		} else {
			fill.gamma_multiply(0.5)
		},
		crate::design::hairline(ui),
		egui::StrokeKind::Inside,
	);
	let ink = if enabled {
		colors.muted.lerp_to_gamma(colors.text_strong, t)
	} else {
		colors.muted.gamma_multiply(0.5)
	};
	crate::icons::paint(
		ui.painter(),
		crate::icons::Icon::Reload,
		egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)),
		ink,
	);
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
	response.on_hover_text(label)
}

fn source_filter_input(ui: &mut egui::Ui, filter: &mut String, hint: &str) {
	let colors = crate::design::palette(ui);
	let id = ui.make_persistent_id("screen-source-filter");
	let focused = ui.ctx().memory(|m| m.has_focus(id));
	egui::Frame::new()
		.fill(colors.base)
		.stroke(if focused {
			egui::Stroke::new(1.25, colors.accent.gamma_multiply(0.55))
		} else {
			crate::design::hairline(ui)
		})
		.corner_radius(9)
		.inner_margin(egui::Margin::symmetric(10, 0))
		.show(ui, |ui| {
			ui.set_height(32.0);
			ui.set_width(ui.available_width());
			ui.horizontal_centered(|ui| {
				ui.spacing_mut().item_spacing.x = 6.0;
				crate::icons::inline(ui, crate::icons::Icon::Search, 14.0, colors.muted);
				let input_w =
					(ui.available_width() - if filter.is_empty() { 4.0 } else { 24.0 }).max(40.0);
				ui.add(
					egui::TextEdit::singleline(filter)
						.id(id)
						.align(egui::Align2::LEFT_CENTER)
						.frame(egui::Frame::NONE)
						.hint_text(egui::RichText::new(hint).size(12.5).color(colors.muted))
						.font(egui::FontId::proportional(13.0))
						.desired_width(input_w),
				);
				if !filter.is_empty()
					&& crate::icons::button(ui, crate::icons::Icon::Close, 18.0, "Clear filter")
						.clicked()
				{
					filter.clear();
				}
			});
		});
}

fn inline_toggle(ui: &mut egui::Ui, label_key: &str, hint_key: &str, value: &mut bool) {
	let colors = crate::design::palette(ui);
	let label = crate::i18n::translate_if_key(label_key);
	let hint = crate::i18n::translate_if_key(hint_key);
	let galley = ui.painter().layout_no_wrap(
		label.clone(),
		egui::FontId::new(12.5, crate::design::medium_family(ui.ctx())),
		colors.text,
	);
	let track_w = 32.0;
	let track_h = 18.0;
	let total_w = track_w + 8.0 + galley.size().x;
	let (rect, response) = ui.allocate_exact_size(egui::vec2(total_w, 24.0), egui::Sense::click());
	if response.clicked() {
		*value = !*value;
	}
	let on_t =
		ui.ctx()
			.animate_bool_with_time(response.id.with("on"), *value, ui.style().animation_time);
	let hot = response.hovered() || response.has_focus();
	let track = egui::Rect::from_center_size(
		egui::pos2(rect.left() + track_w * 0.5, rect.center().y),
		egui::vec2(track_w, track_h),
	);
	let off_fill = if hot { colors.hover } else { colors.base };
	let track_fill = off_fill.lerp_to_gamma(colors.accent, on_t);
	ui.painter().rect(
		track,
		9,
		track_fill,
		if *value {
			egui::Stroke::NONE
		} else {
			crate::design::hairline(ui)
		},
		egui::StrokeKind::Inside,
	);
	let knob_x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, on_t);
	ui.painter().circle_filled(
		egui::pos2(knob_x, track.center().y),
		6.5,
		egui::Color32::WHITE,
	);
	ui.painter().galley(
		egui::pos2(track.right() + 8.0, rect.center().y - galley.size().y * 0.5),
		galley,
		if *value || hot {
			colors.text_strong
		} else {
			colors.text
		},
	);
	response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *value, &label));
	response.on_hover_text(hint);
}

fn preferred_resolution(offered: &[Resolution]) -> Resolution {
	if cfg!(target_os = "linux") {
		offered
			.iter()
			.copied()
			.find(|item| matches!(item, Resolution::Preset { height: 720, .. }))
			.unwrap_or(offered[offered.len() - 1])
	} else {
		// Source when the size is known, otherwise the largest preset (listed last).
		offered[offered.len() - 1]
	}
}

fn segment(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let colors = crate::design::palette(ui);
	let galley = ui.painter().layout_no_wrap(
		label.to_owned(),
		egui::FontId::new(12.0, crate::design::medium_family(ui.ctx())),
		colors.text_strong,
	);
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2((galley.size().x + 14.0).max(28.0), 26.0),
		egui::Sense::click(),
	);
	let hot = response.hovered() || response.has_focus();
	let t = ui.ctx().animate_bool_with_time(
		response.id.with("seg-hot"),
		hot && !selected,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if selected {
		ui.painter().rect_filled(rect, 6, colors.accent);
		if crate::design::effective_dark(ui.visuals().dark_mode) {
			ui.painter().rect_stroke(
				rect,
				6,
				egui::Stroke::new(1.0, egui::Color32::from_white_alpha(28)),
				egui::StrokeKind::Inside,
			);
		}
	} else if t > 0.01 {
		ui.painter()
			.rect_filled(rect, 6, colors.hover.gamma_multiply(t));
	}
	let color = if selected {
		colors.accent_text
	} else {
		colors.muted.lerp_to_gamma(colors.text_strong, t)
	};
	ui.painter().galley(
		egui::pos2(
			rect.center().x - galley.size().x * 0.5,
			rect.center().y - galley.size().y * 0.5,
		),
		galley,
		color,
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &label)
	});
	response
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stale_source_cannot_start_capture() {
		let mut picker = ScreenUi {
			selected: Some(SourceId::Window(7)),
			..Default::default()
		};
		assert!(picker.settings().is_none());
		picker.sources.push(Source {
			id: SourceId::Window(7),
			name: "Synthetic window".into(),
			width: 1920,
			height: 1080,
			refresh_hz: 60,
		});
		assert!(picker.settings().is_some());
		picker.sources.clear();
		assert!(picker.settings().is_none());
	}

	#[test]
	fn quality_row_runs_from_480p_to_source_for_any_source_size() {
		let heights = |offered: &[Resolution]| -> Vec<u32> {
			offered
				.iter()
				.map(|resolution| match resolution {
					Resolution::Source => 0,
					Resolution::Preset { height, .. } => *height,
				})
				.collect()
		};
		// Like Discord, every choice is offered even for a smaller source.
		let offered: Vec<_> = offered_resolutions(1280, 720, false).collect();
		assert_eq!(heights(&offered), [480, 720, 1080, 1440, 2160, 0]);
		assert_eq!(
			preferred_resolution(&offered),
			if cfg!(target_os = "linux") {
				Resolution::Preset {
					width: 1280,
					height: 720,
				}
			} else {
				Resolution::Source
			}
		);
		// The Linux portal is sized after the pick, so it offers them all too.
		let portal: Vec<_> = offered_resolutions(0, 0, true).collect();
		assert_eq!(heights(&portal), [480, 720, 1080, 1440, 2160, 0]);
		// Other unknown sizes (macOS picker, whole X11 desktop) keep the 1080p cap.
		let unknown: Vec<_> = offered_resolutions(0, 0, false).collect();
		assert_eq!(heights(&unknown), [480, 720, 1080]);
	}

	#[test]
	fn presets_bound_the_picture_without_upscaling() {
		let preset = |width, height| Resolution::Preset { width, height };
		// A 1080p window shared at 1440p or 2160p keeps its native size.
		assert_eq!(
			picture(preset(2560, 1440), 1920, 1080, false),
			Some((1920, 1080))
		);
		assert_eq!(
			picture(preset(3840, 2160), 1919, 1081, false),
			Some((1918, 1080))
		);
		// A larger source is scaled into the preset at its own aspect ratio, so neither an
		// ultrawide display nor a portrait window is letterboxed into 16:9.
		assert_eq!(
			picture(preset(1920, 1080), 2560, 1440, false),
			Some((1920, 1080))
		);
		assert_eq!(
			picture(preset(1920, 1080), 5120, 1440, false),
			Some((1920, 540))
		);
		assert_eq!(
			picture(preset(1920, 1080), 1080, 2400, false),
			Some((486, 1080))
		);
		// Scaled edges round to the nearest even pixel, and a sliver stays encodable.
		assert_eq!(
			picture(preset(854, 480), 1920, 1080, false),
			Some((854, 480))
		);
		assert_eq!(picture(preset(854, 480), 1024, 16, false), Some((854, 16)));
		assert_eq!(
			picture(Resolution::Source, 2560, 1440, false),
			Some((2560, 1440))
		);
		// The portal sends the bound; the worker narrows it to the picked display.
		assert_eq!(picture(Resolution::Source, 0, 0, true), Some((3840, 2160)));
		assert_eq!(picture(preset(2560, 1440), 0, 0, true), Some((2560, 1440)));
		assert_eq!(picture(preset(2560, 1440), 0, 0, false), None);
		assert_eq!(picture(Resolution::Source, 0, 0, false), None);
		let bound = Settings {
			source: SourceId::Portal,
			width: 3840,
			height: 2160,
			fps: 30,
			cursor: true,
			audio: false,
		};
		let picked = bound.fitted_to(2560, 1440);
		assert_eq!((picked.width, picked.height), (2560, 1440));
		assert!(picked.bit_rate() < bound.bit_rate());
		// A picked display larger than the bound keeps its shape; an unknown one keeps the bound.
		let ultrawide = bound.fitted_to(5120, 1440);
		assert_eq!((ultrawide.width, ultrawide.height), (3840, 1080));
		let full_hd = Settings {
			width: 1920,
			height: 1080,
			..bound
		};
		let fitted = full_hd.fitted_to(3440, 1440);
		assert_eq!((fitted.width, fitted.height), (1920, 804));
		assert_eq!(bound.fitted_to(0, 0).width, 3840);
	}

	#[test]
	fn system_picker_offers_every_choice_and_starts_with_the_bound() {
		let mut picker = ScreenUi {
			selected: Some(SourceId::Portal),
			sources: vec![Source {
				id: SourceId::Portal,
				name: "Choose in the system picker".into(),
				width: 0,
				height: 0,
				refresh_hz: 0,
			}],
			..Default::default()
		};
		picker.align_quality();
		picker.resolution = Resolution::Source;
		let settings = picker.settings().unwrap();
		assert_eq!((settings.width, settings.height), (3840, 2160));
		picker.resolution = Resolution::Preset {
			width: 2560,
			height: 1440,
		};
		let settings = picker.settings().unwrap();
		assert_eq!((settings.width, settings.height), (2560, 1440));
	}

	#[test]
	fn open_change_and_request_live_update_preserve_source_and_sync_started() {
		let mut state = test_support::demo_state();
		state.demo = false;
		state.start_call(Id(22), false).unwrap();
		let initial = Settings {
			source: SourceId::Display(1),
			width: 1280,
			height: 720,
			fps: 30,
			cursor: true,
			audio: false,
		};
		let mut ui = ScreenUi {
			busy: true,
			sharing: true,
			source_geometry: Some((SourceId::Display(1), 2560, 1440, 165)),
			started: Some(LiveShare {
				title: Some("Display 1".into()),
				height: 720,
				fps: 30,
			}),
			..Default::default()
		};
		ui.sync_live(Some(initial));

		ui.open_change(&state);
		assert!(ui.changing && ui.open);
		assert_eq!(ui.fps, 30);
		assert!(!ui.audio);
		assert_eq!(
			ui.active_resolution(),
			Some(Resolution::Preset {
				width: 1280,
				height: 720
			})
		);

		ui.request_live_update(
			Some(Resolution::Preset {
				width: 1920,
				height: 1080,
			}),
			Some(60),
			Some(true),
		);
		let Some(Request::Update(updated)) = ui.request else {
			panic!("expected Request::Update");
		};
		assert_eq!(
			(
				updated.source,
				updated.width,
				updated.height,
				updated.fps,
				updated.audio
			),
			(SourceId::Display(1), 1920, 1080, 60, true)
		);
		assert_eq!(
			ui.started.as_ref().map(|s| (s.height, s.fps)),
			Some((1080, 60))
		);

		ui.sync_live(None);
		assert!(ui.active_settings.is_none() && !ui.changing);
	}
}
