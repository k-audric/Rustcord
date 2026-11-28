//! Host-owned proxy credentials; never added to plugin form values.
use zeroize::{Zeroize, Zeroizing};

pub struct Request {
	pub endpoint: String,
	pub credentials: Option<(Zeroizing<String>, Zeroizing<String>)>,
}
#[derive(Default)]
pub struct Form {
	username: Zeroizing<String>,
	password: Zeroizing<String>,
	pub request: Option<Request>,
	pub status: String,
	pub busy: bool,
}
impl Form {
	pub fn clear_draft(&mut self) {
		self.username.zeroize();
		self.password.zeroize();
	}
	fn queue_save(&mut self, endpoint: &str) {
		self.request = Some(Request {
			endpoint: endpoint.into(),
			credentials: Some((self.username.clone(), self.password.clone())),
		});
	}

	pub fn show(&mut self, ui: &mut egui::Ui, endpoint: &str, manual: bool) {
		let open_id = ui.make_persistent_id("proxy-auth-open");
		let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
		if crate::design::disclosure(ui, "Proxy authentication", open).clicked() {
			open = !open;
			ui.data_mut(|d| d.insert_temp(open_id, open));
		}
		if !open {
			return;
		}
		crate::design::card(ui, |ui| {
			crate::design::hint(
				ui,
				"Credentials stay in Rustcord's OS credential store and are never shared with the plugin. Apply the proxy URL before saving credentials.",
			);
			ui.add_enabled_ui(manual && !self.busy, |ui| {
				if url::Url::parse(endpoint).is_ok_and(|url| url.scheme() == "http") {
					crate::design::notice(
						ui,
						crate::design::Level::Warning,
						"HTTP proxy authentication is unencrypted: anyone observing the connection to the proxy can recover these credentials. Use an HTTPS proxy for encrypted authentication.",
					);
				}
				credential_input(ui, "Username", &mut self.username, false, 256);
				credential_input(ui, "Password", &mut self.password, true, 1024);
				ui.add_space(6.0);
				ui.horizontal(|ui| {
					if crate::design::button(
						ui,
						"Save credentials",
						crate::design::ButtonKind::Primary,
					)
					.clicked()
					{
						self.queue_save(endpoint);
					}
					if crate::design::button(
						ui,
						"Remove saved credentials",
						crate::design::ButtonKind::Outline,
					)
					.clicked()
					{
						self.clear_draft();
						self.request = Some(Request {
							endpoint: endpoint.into(),
							credentials: None,
						});
					}
				});
			});
			if !manual {
				crate::design::notice(
					ui,
					crate::design::Level::Info,
					"Choose URL mode to configure proxy authentication.",
				);
			}
			if !self.status.is_empty() {
				crate::design::notice(ui, crate::design::Level::Info, &self.status);
			}
		});
	}
}

fn credential_input(
	ui: &mut egui::Ui,
	label: &str,
	value: &mut Zeroizing<String>,
	password: bool,
	limit: usize,
) -> egui::Id {
	let colors = crate::design::palette(ui);
	let label = crate::design::label(ui, label);
	let mut edit = egui::TextEdit::singleline(&mut **value)
		.align(egui::Align2::LEFT_CENTER)
		.id_salt(("host-proxy-credential", password))
		.password(password)
		.char_limit(limit)
		.desired_width(f32::INFINITY)
		.background_color(colors.base)
		.frame(
			egui::Frame::new()
				.fill(colors.base)
				.corner_radius(8)
				.inner_margin(egui::Margin::symmetric(12, 10)),
		)
		.show(ui);
	let focused_t = ui.ctx().animate_bool_with_time(
		edit.response.id.with("input-focus"),
		edit.response.has_focus(),
		ui.style().animation_time,
	);
	let rim = crate::design::hairline_color(crate::design::effective_dark(ui.visuals().dark_mode));
	let stroke = egui::Stroke::new(
		egui::lerp(1.0..=1.5, focused_t),
		rim.lerp_to_gamma(colors.accent, focused_t),
	);
	ui.painter()
		.rect_stroke(edit.response.rect, 8, stroke, egui::StrokeKind::Inside);
	// Password masking still records raw text in egui's persistent undo history.
	edit.state.clear_undoer();
	edit.state.store(ui.ctx(), edit.response.id);
	let id = edit.response.id;
	edit.response.response.labelled_by(label.id);
	id
}
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn rejected_save_keeps_the_draft_until_host_acceptance() {
		let mut form = Form {
			username: Zeroizing::new("owner".into()),
			password: Zeroizing::new("synthetic-password".into()),
			..Default::default()
		};
		form.queue_save("http://not-yet-applied.invalid/");
		// The host rejects the request without starting credential IO.
		drop(form.request.take());
		assert_eq!(form.username.as_str(), "owner");
		assert_eq!(form.password.as_str(), "synthetic-password");
		form.queue_save("http://applied.invalid/");
		form.clear_draft();
		assert!(form.username.is_empty() && form.password.is_empty());
		let (username, password) = form.request.take().unwrap().credentials.unwrap();
		assert_eq!(username.as_str(), "owner");
		assert_eq!(password.as_str(), "synthetic-password");
	}

	#[test]
	fn clearing_password_cannot_restore_it_from_widget_undo_history() {
		let ctx = egui::Context::default();
		let mut password = Zeroizing::new("synthetic-password".into());
		let mut id = None;
		let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
			id = Some(credential_input(ui, "Password", &mut password, true, 1024));
		});
		output.textures_delta.clear();
		password.zeroize();
		let state = egui::text_edit::TextEditState::load(&ctx, id.unwrap()).unwrap();
		let current = (
			egui::text::CCursorRange::one(egui::text::CCursor::new(0)),
			String::new(),
		);
		assert!(!state.undoer().has_undo(&current));
		assert!(password.is_empty());
	}
}
