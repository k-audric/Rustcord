//! Rules screening and onboarding questions a server asks before a new member can talk.
use crate::{
	design, dialog,
	i18n::{translate, translate_args},
};
use client_core::{Command, State};
use model::{
	Id,
	onboarding::{Answer, Field, FieldKind, Form, Outcome, Prompt, Submission, Verification},
};

#[derive(Default)]
pub struct OnboardingUi {
	key: Option<(Id, u64)>,
	seeded: bool,
	chosen: Vec<Id>,
	answers: Vec<Answer>,
}

enum Footer {
	Finish,
	Retry,
	Close,
}

impl OnboardingUi {
	fn seed(&mut self, form: &Form) {
		self.chosen = form
			.onboarding
			.as_ref()
			.map(|o| o.responses.clone())
			.unwrap_or_default();
		self.answers = form
			.verification
			.as_ref()
			.map(|v| {
				v.fields
					.iter()
					.map(|f| match f.kind {
						FieldKind::Terms => Answer::Terms(false),
						FieldKind::MultipleChoice => Answer::Choice(None),
						_ => Answer::Text(String::new()),
					})
					.collect()
			})
			.unwrap_or_default();
		self.seeded = true;
	}
	fn submission(&self, form: &Form) -> Submission {
		Submission {
			onboarding: form.onboarding.as_ref().map(|_| self.chosen.clone()),
			verification: form.verification.as_ref().map(|_| self.answers.clone()),
		}
	}
	fn complete(&self, form: &Form) -> bool {
		form.onboarding
			.as_ref()
			.is_none_or(|o| o.complete(&self.chosen))
			&& form
				.verification
				.as_ref()
				.is_none_or(|v| v.complete(&self.answers))
	}

	pub(super) fn show(
		&mut self,
		ctx: &egui::Context,
		state: &mut State,
		commands: &mut Vec<Command>,
	) {
		let Some(guild) = state.onboarding.flow.as_ref().map(|f| f.guild) else {
			*self = Self::default();
			return;
		};
		if self.key != Some((guild, state.generation)) {
			*self = Self {
				key: Some((guild, state.generation)),
				..Self::default()
			};
		}
		if let Some(command) = state.load_onboarding() {
			commands.push(command);
		}
		let Some(flow) = state.onboarding.flow.as_ref() else {
			return;
		};
		if !self.seeded
			&& let Some(form) = &flow.form
		{
			self.seed(form);
		}
		let name = server_name(state, guild);
		let finished = flow.outcome.is_some() || flow.form.as_ref().is_some_and(Form::is_empty);
		let footer = if flow.error.is_some() {
			Footer::Retry
		} else if finished {
			Footer::Close
		} else {
			Footer::Finish
		};
		let ready = !flow.loading
			&& !flow.submitting
			&& flow.form.as_ref().is_some_and(|f| self.complete(f));
		let busy = flow.loading || flow.submitting;
		let mut action = None;
		let mut close = false;
		let response = dialog::Dialog::new(
			"server-onboarding",
			translate_args("onboarding-show-title", &[("server", &name)]),
		)
		.subtitle(translate("onboarding-show-subtitle"))
		.icon(crate::icons::Icon::Sparkle)
		.width(540.0)
		.show(ctx, |d| {
			d.scroll(190.0, |ui| self.body(ui, flow));
			d.footer(|ui| {
				let (label, enabled) = match footer {
					Footer::Retry => ("onboarding-show-try-again", !busy),
					Footer::Close => ("onboarding-show-close", true),
					Footer::Finish if busy => ("onboarding-show-please-wait", false),
					Footer::Finish => ("onboarding-show-finish", ready),
				};
				ui.add_enabled_ui(enabled, |ui| {
					if dialog::action(ui, label, dialog::Action::Primary).clicked() {
						action = Some(());
					}
				});
				if !finished
					&& dialog::action(ui, "onboarding-show-not-now", dialog::Action::Neutral)
						.clicked()
				{
					close = true;
				}
			});
		});
		if action.is_some() {
			match footer {
				Footer::Retry => state.retry_onboarding(),
				Footer::Close => close = true,
				Footer::Finish => {
					let submission = state
						.onboarding
						.flow
						.as_ref()
						.and_then(|f| f.form.as_ref())
						.map(|form| self.submission(form));
					if let Some(command) = submission.and_then(|s| state.submit_onboarding(s)) {
						commands.push(command);
					}
				}
			}
		}
		if close || response.close {
			state.close_onboarding();
		}
	}

	fn body(&mut self, ui: &mut egui::Ui, flow: &client_core::onboarding::Flow) {
		ui.spacing_mut().item_spacing.y = 8.0;
		if let Some(error) = flow.error {
			design::notice(ui, design::Level::Error, error);
			return;
		}
		match flow.outcome {
			Some(Outcome::Submitted) => {
				design::notice(ui, design::Level::Success, "onboarding-body-submitted");
				return;
			}
			Some(Outcome::Rejected) => {
				design::notice(ui, design::Level::Error, "onboarding-body-rejected");
				return;
			}
			_ => {}
		}
		let Some(form) = flow.form.as_ref().filter(|_| !flow.loading) else {
			pending_form(ui);
			return;
		};
		if form.is_empty() {
			design::notice(ui, design::Level::Success, "onboarding-body-all-set");
			return;
		}
		ui.add_enabled_ui(!flow.submitting, |ui| {
			if let Some(onboarding) = &form.onboarding {
				for prompt in &onboarding.prompts {
					self.prompt(ui, prompt);
					ui.add_space(8.0);
				}
			}
			if let Some(verification) = &form.verification {
				self.verification(ui, verification);
			}
		});
	}

	fn prompt(&mut self, ui: &mut egui::Ui, prompt: &Prompt) {
		let colors = design::palette(ui);
		ui.horizontal_wrapped(|ui| {
			ui.label(design::semibold(ui, &prompt.title, 16.0).color(colors.text_strong));
			if prompt.required {
				ui.label(egui::RichText::new("*").color(colors.danger));
			}
		});
		ui.label(
			egui::RichText::new(translate(if prompt.single_select {
				"onboarding-prompt-pick-one"
			} else {
				"onboarding-prompt-pick-any"
			}))
			.size(12.5)
			.color(colors.muted),
		);
		for option in &prompt.options {
			let selected = self.chosen.contains(&option.id);
			if option_card(
				ui,
				selected,
				option.emoji.as_deref(),
				&option.title,
				option.description.as_deref(),
			)
			.clicked()
			{
				if selected {
					self.chosen.retain(|id| *id != option.id);
				} else {
					if prompt.single_select {
						self.chosen
							.retain(|id| !prompt.options.iter().any(|o| o.id == *id));
					}
					self.chosen.push(option.id);
				}
			}
		}
	}

	fn verification(&mut self, ui: &mut egui::Ui, form: &Verification) {
		let colors = design::palette(ui);
		ui.label(
			design::semibold(ui, translate("onboarding-rules-heading"), 16.0)
				.color(colors.text_strong),
		);
		if let Some(description) = &form.description {
			ui.label(egui::RichText::new(description).color(colors.muted));
		}
		if form.needs_review() {
			design::notice(ui, design::Level::Info, "onboarding-rules-review");
		}
		for (index, field) in form.fields.iter().enumerate() {
			let Some(answer) = self.answers.get_mut(index) else {
				break;
			};
			ui.add_space(4.0);
			ui.push_id(("onboarding-field", index), |ui| {
				field_ui(ui, field, answer)
			});
		}
	}
}

fn field_ui(ui: &mut egui::Ui, field: &Field, answer: &mut Answer) {
	let colors = design::palette(ui);
	if field.kind == FieldKind::Unknown {
		if field.required {
			design::notice(ui, design::Level::Warning, "onboarding-field-unsupported");
		}
		return;
	}
	if !field.label.is_empty() {
		ui.horizontal_wrapped(|ui| {
			ui.label(design::medium(ui, &field.label, 14.5).color(colors.text_strong));
			if field.required && field.kind != FieldKind::Terms {
				ui.label(egui::RichText::new("*").color(colors.danger));
			}
		});
	}
	if let Some(description) = &field.description {
		ui.label(
			egui::RichText::new(description)
				.size(12.5)
				.color(colors.muted),
		);
	}
	match (&field.kind, answer) {
		(FieldKind::Terms, Answer::Terms(agreed)) => {
			design::card(ui, |ui| {
				for (index, rule) in field.rules.iter().enumerate() {
					ui.horizontal_top(|ui| {
						ui.label(
							egui::RichText::new(format!("{}.", index + 1))
								.strong()
								.color(colors.muted),
						);
						ui.add(
							egui::Label::new(egui::RichText::new(rule).color(colors.text)).wrap(),
						);
					});
				}
			});
			design::switch(ui, &translate("onboarding-field-agree"), None, agreed);
		}
		(FieldKind::TextInput | FieldKind::Paragraph, Answer::Text(text)) => {
			let editor = if field.kind == FieldKind::Paragraph {
				egui::TextEdit::multiline(text).desired_rows(4)
			} else {
				egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER)
			};
			dialog::input(
				ui,
				editor
					.char_limit(field.max_chars())
					.hint_text(field.placeholder.as_deref().unwrap_or_default()),
			);
		}
		(FieldKind::MultipleChoice, Answer::Choice(choice)) => {
			for (index, label) in field.choices.iter().enumerate() {
				if design::radio_row(ui, *choice == Some(index), label, None).clicked() {
					*choice = Some(index);
				}
			}
		}
		_ => {}
	}
}

/// The form while it loads. Whether it opens with a question, the server rules or nothing to
/// answer is unknown until it arrives, so this is the one heading every form has, in the
/// title size questions and the rules share, over a few lines of body text.
fn pending_form(ui: &mut egui::Ui) {
	use crate::skeleton::{bar, width_factor};
	use egui::{pos2, vec2};
	const LINES: usize = 3;
	let spacing = ui.spacing().item_spacing.y;
	let control = ui.spacing().interact_size.y;
	let body = ui.text_style_height(&egui::TextStyle::Body);
	let title = ui.fonts_mut(|fonts| {
		fonts.row_height(&egui::FontId::new(16.0, design::semibold_family(ui.ctx())))
	});
	// A question's title shares a wrapped row with its required marker: one control tall.
	let title = title.max(control);
	let height = title + LINES as f32 * (spacing + body);
	crate::skeleton::custom(
		ui,
		&translate("onboarding-body-loading"),
		vec2(ui.available_width(), height),
		|painter, rect, fill| {
			let width = rect.width().min(440.0);
			bar(
				painter,
				fill,
				pos2(rect.left(), rect.top() + (title - 12.0) * 0.5),
				vec2(width * 0.45, 12.0),
			);
			for line in 0..LINES {
				let top = rect.top() + title + spacing + line as f32 * (spacing + body);
				bar(
					painter,
					fill,
					pos2(rect.left(), top + (body - 10.0) * 0.5),
					vec2(width * width_factor(line), 10.0),
				);
			}
		},
	);
}

/// One selectable onboarding answer: emoji, title and optional detail in an outlined row.
fn option_card(
	ui: &mut egui::Ui,
	selected: bool,
	emoji: Option<&str>,
	title: &str,
	detail: Option<&str>,
) -> egui::Response {
	let colors = design::palette(ui);
	let enabled = ui.is_enabled();
	let bg_slot = ui.painter().add(egui::Shape::Noop);
	let stroke_slot = ui.painter().add(egui::Shape::Noop);
	let frame = egui::Frame::new()
		.fill(egui::Color32::TRANSPARENT)
		.stroke(egui::Stroke::NONE)
		.corner_radius(8)
		.inner_margin(egui::Margin::symmetric(12, 10))
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			ui.horizontal(|ui| {
				if let Some(image) = emoji.and_then(|e| crate::emoji::image(ui.ctx(), e, 22.0)) {
					ui.add(image);
				}
				let text_max = (ui.available_width() - 24.0).max(40.0);
				ui.allocate_ui_with_layout(
					egui::vec2(text_max, 0.0),
					egui::Layout::top_down(egui::Align::LEFT),
					|ui| {
						ui.spacing_mut().item_spacing.y = 2.0;
						ui.add(
							egui::Label::new(
								design::medium(ui, title, 14.5).color(colors.text_strong),
							)
							.wrap(),
						);
						if let Some(detail) = detail {
							ui.add(
								egui::Label::new(
									egui::RichText::new(detail).size(12.5).color(colors.muted),
								)
								.wrap(),
							);
						}
					},
				);
				ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
					let (check_slot, _) =
						ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
					if selected {
						crate::icons::paint(
							ui.painter(),
							crate::icons::Icon::Check,
							check_slot,
							colors.accent,
						);
					}
				});
			});
		});
	let response = ui.interact(
		frame.response.rect,
		frame.response.id.with("option"),
		if enabled {
			egui::Sense::click()
		} else {
			egui::Sense::hover()
		},
	);
	let hovered = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("hover"),
		hovered,
		if hovered {
			0.0
		} else {
			ui.style().animation_time
		},
	);
	let base_fill = if selected {
		colors.accent.gamma_multiply(0.14)
	} else {
		colors.raised
	};
	let hot_fill = if selected {
		colors.accent.gamma_multiply(0.20)
	} else {
		colors.hover
	};
	ui.painter().set(
		bg_slot,
		egui::Shape::rect_filled(
			frame.response.rect,
			8,
			base_fill.lerp_to_gamma(hot_fill, hover_t),
		),
	);
	let stroke = if selected || response.has_focus() {
		egui::Stroke::new(if response.has_focus() { 1.5 } else { 1.0 }, colors.accent)
	} else {
		egui::Stroke::new(
			1.0,
			colors
				.border
				.lerp_to_gamma(colors.accent.gamma_multiply(0.45), hover_t),
		)
	};
	ui.painter().set(
		stroke_slot,
		egui::Shape::rect_stroke(frame.response.rect, 8, stroke, egui::StrokeKind::Inside),
	);
	response
		.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, selected, title));
	if response.hovered() && enabled {
		ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
	}
	response
}

fn server_name(state: &State, guild: Id) -> String {
	state
		.guild(guild)
		.map(|g| g.name.clone())
		.or_else(|| {
			state
				.invites
				.values()
				.filter_map(|(_, preview)| preview.as_ref()?.as_ref().ok())
				.find(|preview| preview.guild == Some(guild))
				.and_then(|preview| preview.embed.title.clone())
		})
		.unwrap_or_else(|| translate("onboarding-show-this-server"))
}

#[cfg(test)]
mod tests {
	use client_core::{Envelope, Event, onboarding::Event as OnboardingEvent};
	use model::{
		Id,
		onboarding::{BYPASSES_VERIFICATION, Features, GuildGate, MemberGate},
		permissions as p,
	};

	fn painted_texts(shape: &egui::Shape, out: &mut Vec<String>) {
		match shape {
			egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
			egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| painted_texts(s, out)),
			_ => {}
		}
	}

	#[test]
	fn read_only_channels_do_not_show_onboarding_gate_for_admitted_members() {
		let mut state = test_support::demo_state();
		let mut snapshot = test_support::permission_snapshot(&state);
		snapshot
			.channels
			.iter_mut()
			.find(|channel| channel.id == Id(20))
			.unwrap()
			.overwrites = Some(vec![p::Overwrite {
			id: Id(10),
			kind: 0,
			allow: 0,
			deny: p::SEND_MESSAGES,
		}]);
		state.permissions.replace(snapshot).unwrap();
		assert!(!state.can_compose(Id(20)));

		let ctx = egui::Context::default();
		crate::design::apply(&ctx);
		let mut view = crate::MessagingUi::default();
		let render_composer = |view: &mut crate::MessagingUi, state: &mut client_core::State| {
			let mut commands = Vec::new();
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(720.0, 200.0),
					)),
					..Default::default()
				},
				|ui| {
					view.composer(ui, state, Id(20), &ctx, &mut commands);
				},
			);
			let mut texts = Vec::new();
			for shape in &output.shapes {
				painted_texts(&shape.shape, &mut texts);
			}
			output.drop_without_applying_deltas();
			texts
		};

		for member in [
			MemberGate {
				pending: false,
				flags: 0,
			},
			MemberGate {
				pending: true,
				flags: BYPASSES_VERIFICATION,
			},
		] {
			state.apply(Envelope {
				generation: state.generation,
				event: Event::Onboarding(OnboardingEvent::Gates {
					snapshot: true,
					gates: vec![GuildGate {
						guild: Id(10),
						features: Some(Features {
							verification: true,
							onboarding: true,
							suppress_join_replies: false,
						}),
						member: Some(member),
					}],
				}),
			});
			let texts = render_composer(&mut view, &mut state);
			assert!(
				texts
					.iter()
					.any(|t| t == "You don't have permission to send messages in this channel."),
				"{member:?}: {texts:?}"
			);
			assert!(
				!texts
					.iter()
					.any(|t| t == &crate::i18n::translate("lib-composer-onboarding-complete")),
				"{member:?}: {texts:?}"
			);
		}

		state.apply(Envelope {
			generation: state.generation,
			event: Event::Onboarding(OnboardingEvent::Gates {
				snapshot: true,
				gates: vec![GuildGate {
					guild: Id(10),
					features: Some(Features {
						verification: true,
						onboarding: true,
						suppress_join_replies: false,
					}),
					member: Some(MemberGate {
						pending: true,
						flags: 0,
					}),
				}],
			}),
		});
		let texts = render_composer(&mut view, &mut state);
		assert!(
			texts
				.iter()
				.any(|t| { t == &crate::i18n::translate("lib-composer-onboarding-rules-pending") })
		);
		assert!(
			texts
				.iter()
				.any(|t| { t == &crate::i18n::translate("lib-composer-onboarding-complete") })
		);
	}
}
