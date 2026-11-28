use crate::{design, i18n, icons};
use egui::{Align2, FontId, Pos2, Response, RichText, Sense, Shape, Stroke, Ui, vec2};
use std::time::Duration;

const SAMPLES: usize = 24;

#[derive(Clone, Copy, Default)]
pub struct ConnectionMeta<'a> {
	pub endpoint: Option<&'a str>,
	pub privacy_code: Option<&'a str>,
}

/// Recent voice signaling RTT samples for the current socket, oldest first.
#[derive(Clone, Copy, Default)]
pub struct VoiceLatency {
	millis: [u16; SAMPLES],
	len: usize,
}

impl VoiceLatency {
	pub fn push(&mut self, sample: Duration) {
		if self.len == SAMPLES {
			self.millis.copy_within(1.., 0);
		} else {
			self.len += 1;
		}
		self.millis[self.len - 1] = sample.as_millis().min(u128::from(u16::MAX)) as u16;
	}

	pub(crate) fn popup(&self, trigger: Response, meta: ConnectionMeta<'_>) {
		let samples = &self.millis[..self.len];
		let trigger = match samples.last() {
			Some(&last) => trigger.on_hover_ui(|ui| {
				ui.label(milliseconds(u32::from(last)));
			}),
			None => trigger.on_hover_text("Voice connection details"),
		};
		show_popup(&trigger, |ui| {
			let colors = design::palette(ui);
			ui.spacing_mut().item_spacing.y = 8.0;
			if let Some(&last) = samples.last() {
				graph(ui, samples);
				let sum: u32 = samples.iter().copied().map(u32::from).sum();
				let count = samples.len() as u32;
				let average = (sum + count / 2) / count;
				let peak = u32::from(*samples.iter().max().unwrap_or(&last));
				let jitter = if samples.len() >= 2 {
					let diffs: u32 = samples
						.windows(2)
						.map(|w| u32::from(w[0].abs_diff(w[1])))
						.sum();
					let pairs = (samples.len() - 1) as u32;
					(diffs + pairs / 2) / pairs
				} else {
					0
				};
				egui::Grid::new("voice-latency-metrics")
					.num_columns(2)
					.spacing([6.0, 6.0])
					.show(ui, |ui| {
						metric_cell(ui, "Last RTT", &format!("{last} ms"));
						metric_cell(ui, "Average", &format!("{average} ms"));
						ui.end_row();
						metric_cell(ui, "Jitter", &format!("{jitter} ms"));
						metric_cell(ui, "Peak", &format!("{peak} ms"));
						ui.end_row();
					});
			} else {
				ui.label(
					RichText::new(i18n::translate("voice-connection-ping-pending"))
						.size(12.5)
						.color(colors.muted),
				);
			}
			egui::Frame::NONE
				.fill(colors.base)
				.stroke(design::hairline(ui))
				.corner_radius(8)
				.inner_margin(egui::Margin::symmetric(10, 8))
				.show(ui, |ui| {
					ui.set_width(ui.available_width());
					ui.spacing_mut().item_spacing.y = 4.0;
					detail_row(ui, "Region", &parse_region(meta.endpoint));
					detail_row(ui, "Codec", "Opus 48 kHz · UDP");
					ui.horizontal(|ui| {
						ui.label(RichText::new("Security").size(12.0).color(colors.muted));
						ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
							let verified = meta.privacy_code.is_some();
							let tint = if verified {
								colors.positive
							} else {
								colors.warning
							};
							egui::Frame::NONE
								.fill(tint.gamma_multiply(0.16))
								.stroke(Stroke::new(1.0, tint.gamma_multiply(0.45)))
								.corner_radius(6)
								.inner_margin(egui::Margin::symmetric(6, 2))
								.show(ui, |ui| {
									ui.spacing_mut().item_spacing.x = 4.0;
									let (_, lock_rect) = ui.allocate_space(vec2(12.0, 12.0));
									icons::paint(ui.painter(), icons::Icon::Lock, lock_rect, tint);
									ui.label(
										design::semibold(
											ui,
											if verified {
												"DAVE E2EE Active"
											} else {
												"Negotiating E2EE…"
											},
											11.0,
										)
										.color(tint),
									);
								});
						});
					});
					if let Some(code) = meta.privacy_code {
						let open_id = egui::Id::unique("voice-latency-privacy-open");
						let mut open = ui
							.ctx()
							.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
						if design::disclosure(ui, "Privacy verification code", open).clicked() {
							open = !open;
							ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
						}
						if open {
							ui.add(
								egui::Label::new(
									RichText::new(code)
										.monospace()
										.size(11.5)
										.color(colors.text_strong),
								)
								.selectable(true)
								.wrap(),
							);
							let copy_id = egui::Id::unique("voice-latency-copied-at");
							let now = ui.input(|i| i.time);
							let copied = ui
								.ctx()
								.data(|d| d.get_temp::<f64>(copy_id))
								.is_some_and(|at| (now - at) < 2.0);
							let (icon, label) = if copied {
								(icons::Icon::Check, "server-invites-show-copied")
							} else {
								(icons::Icon::Copy, "Copy verification code")
							};
							if design::outline_icon_button(ui, icon, label).clicked() {
								ui.ctx().copy_text(code.to_owned());
								ui.ctx().data_mut(|d| d.insert_temp(copy_id, now));
							}
						}
					}
				});
		});
	}
}

fn parse_region(endpoint: Option<&str>) -> String {
	let Some(raw) = endpoint.map(str::trim).filter(|s| !s.is_empty()) else {
		return "Connected".into();
	};
	let host = raw
		.strip_prefix("wss://")
		.or_else(|| raw.strip_prefix("https://"))
		.unwrap_or(raw)
		.split(':')
		.next()
		.unwrap_or(raw);
	let prefix = host.split('.').next().unwrap_or(host);
	let clean = prefix.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
	if clean.is_empty() {
		prefix.to_owned()
	} else {
		clean.to_owned()
	}
}

fn metric_cell(ui: &mut Ui, label: &str, value: &str) {
	let colors = design::palette(ui);
	egui::Frame::NONE
		.fill(colors.base)
		.stroke(design::hairline(ui))
		.corner_radius(8)
		.inner_margin(egui::Margin::symmetric(10, 6))
		.show(ui, |ui| {
			ui.set_width(107.0);
			ui.spacing_mut().item_spacing.y = 1.0;
			ui.label(RichText::new(label).size(11.0).color(colors.muted));
			ui.label(design::semibold(ui, value, 13.5).color(colors.text_strong));
		});
}

fn detail_row(ui: &mut Ui, label: &str, value: &str) {
	let colors = design::palette(ui);
	ui.horizontal(|ui| {
		ui.label(RichText::new(label).size(12.0).color(colors.muted));
		ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
			ui.label(design::medium(ui, value, 12.0).color(colors.text_strong));
		});
	});
}

fn milliseconds(millis: u32) -> String {
	i18n::translate_args(
		"voice-connection-ping-value",
		&[("millis", &millis.to_string())],
	)
}

fn show_popup(trigger: &Response, contents: impl FnOnce(&mut Ui)) {
	let colors = design::palette_for(&trigger.ctx);
	egui::Popup::menu(trigger)
		.width(288.0)
		.frame(
			egui::Frame::popup(&trigger.ctx.style_of(trigger.ctx.theme()))
				.fill(colors.raised)
				.stroke(Stroke::new(
					1.0,
					design::hairline_color(design::effective_dark(
						trigger.ctx.theme() == egui::Theme::Dark,
					)),
				))
				.inner_margin(14)
				.corner_radius(12),
		)
		.show(|ui| {
			design::fade_popout(ui);
			ui.set_width(260.0);
			ui.add(
				egui::Label::new(
					design::semibold(ui, i18n::translate("voice-connection-title"), 14.5)
						.color(colors.text_strong),
				)
				.selectable(false),
			);
			design::card_divider(ui);
			contents(ui);
		});
}

fn graph(ui: &mut Ui, samples: &[u16]) {
	let colors = design::palette(ui);
	let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::hover());
	let painter = ui.painter_at(rect);
	painter.rect(
		rect,
		8,
		colors.base,
		design::hairline(ui),
		egui::StrokeKind::Inside,
	);
	let plot = rect.shrink(8.0);
	let right = plot.right() - 36.0;
	let max = u32::from(samples.iter().copied().max().unwrap_or(0)).max(100);
	let max = max.div_ceil(100) * 100;
	for (fraction, label) in [(0.0, max), (0.5, max / 2), (1.0, 0)] {
		let y = egui::lerp(plot.top()..=plot.bottom(), fraction);
		painter.hline(
			plot.left()..=right,
			y,
			Stroke::new(1.0, colors.muted.gamma_multiply(0.3)),
		);
		painter.text(
			Pos2::new(plot.right(), y),
			Align2::RIGHT_CENTER,
			label.to_string(),
			FontId::proportional(10.0),
			colors.muted,
		);
	}
	let points: Vec<_> = samples
		.iter()
		.enumerate()
		.map(|(index, &millis)| {
			let x = (SAMPLES - samples.len() + index) as f32 / (SAMPLES - 1) as f32;
			let y = f32::from(millis) / max as f32;
			Pos2::new(
				egui::lerp(plot.left()..=right, x),
				plot.bottom() - y * plot.height(),
			)
		})
		.collect();
	if let [point] = points.as_slice() {
		painter.circle_filled(*point, 2.5, colors.accent);
	} else {
		painter.add(Shape::line(points, Stroke::new(1.75, colors.accent)));
	}
}
