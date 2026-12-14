//! Native file selection scoped to the current application modal, separate from the composer.
use crate::{Desktop, uploads::Uploads};
use client_core::{Command, auth::AuthState};
use model::Id;
#[derive(Default)]
pub(crate) struct Files {
	scope: Option<(u64, Id, Id)>,
	fields: Vec<(String, Uploads)>,
}
impl Files {
	fn sync_scope(&mut self, scope: Option<(u64, Id, Id)>) {
		if self.scope != scope {
			*self = Self {
				scope,
				..Default::default()
			};
		}
	}
	#[allow(clippy::too_many_arguments)]
	fn poll_fields(
		&mut self,
		generation: u64,
		selected: Option<Id>,
		allowed: bool,
		max_per_field: usize,
		ctx: &eframe::egui::Context,
		mut set_files: impl FnMut(&str, Vec<(usize, String)>),
		error_slot: &mut Option<&'static str>,
	) {
		let mut offset = 0;
		for (name, uploads) in &mut self.fields {
			uploads.poll(generation, selected, allowed, ctx);
			let files = uploads.files();
			let list: Vec<_> = files
				.into_iter()
				.take(max_per_field)
				.enumerate()
				.map(|(i, (file, _))| (offset + i, file))
				.collect();
			offset += list.len();
			set_files(name, list);
			if let Some(error) = uploads.take_notice() {
				*error_slot = Some(error);
			}
		}
	}
	#[allow(clippy::too_many_arguments)]
	fn choose_field(
		&mut self,
		key: &str,
		max_fields: usize,
		generation: u64,
		channel: Id,
		runtime: &tokio::runtime::Handle,
		ctx: &eframe::egui::Context,
		window: std::sync::Arc<winit::window::Window>,
		clear_ui: impl FnOnce(&str),
		error_slot: &mut Option<&'static str>,
	) {
		let index = if let Some(index) = self.fields.iter().position(|(name, _)| name == key) {
			index
		} else {
			if self.fields.len() == max_fields {
				return;
			}
			self.fields.push((key.to_owned(), Uploads::default()));
			self.fields.len() - 1
		};
		let uploads = &mut self.fields[index].1;
		if uploads.busy() {
			return;
		}
		uploads.remove();
		clear_ui(key);
		if let Err(error) = uploads.start_choose(generation, channel, runtime, ctx, window) {
			*error_slot = Some(error);
		}
	}
}
impl Desktop {
	pub(crate) fn poll_interaction_files(&mut self, ctx: &eframe::egui::Context) {
		let scope = self.state.interactions.modal.as_ref().and_then(|modal| {
			self.state
				.selected
				.map(|channel| (self.state.generation, modal.id, channel))
		});
		self.interaction_files.sync_scope(scope);
		let allowed = self.state.auth == AuthState::Authenticated && self.state.gateway_connected;
		if self
			.interaction_files
			.fields
			.iter()
			.any(|(_, files)| files.busy())
			&& let Some(pending) = &mut self.state.interactions.pending
		{
			pending.deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
		}
		let messaging = &mut self.messaging;
		self.interaction_files.poll_fields(
			self.state.generation,
			self.state.selected,
			allowed,
			10,
			ctx,
			|name, list| messaging.set_interaction_files(name, list),
			&mut self.state.interactions.error,
		);
	}
	pub(crate) fn choose_interaction_files(&mut self, ctx: &eframe::egui::Context) {
		let Some(custom_id) = self.messaging.interaction_file_request.take() else {
			return;
		};
		if self.state.demo || self.fixture_only || self.state.interactions.busy() {
			return;
		}
		let Some((generation, modal, channel)) = self.interaction_files.scope else {
			return;
		};
		if generation != self.state.generation
			|| self
				.state
				.interactions
				.modal
				.as_ref()
				.is_none_or(|m| m.id != modal)
			|| !self.state.can_view(channel)
		{
			return;
		}
		let messaging = &mut self.messaging;
		self.interaction_files.choose_field(
			&custom_id,
			5,
			generation,
			channel,
			self.runtime.handle(),
			ctx,
			self.window.clone(),
			|name| messaging.set_interaction_files(name, vec![]),
			&mut self.state.interactions.error,
		);
	}
	pub(crate) fn poll_slash_files(&mut self, ctx: &eframe::egui::Context) {
		if self.state.demo {
			return;
		}
		let scope = self.messaging.active_slash_command_id().and_then(|cmd_id| {
			self.state
				.selected
				.map(|channel| (self.state.generation, cmd_id, channel))
		});
		self.slash_files.sync_scope(scope);
		let allowed = self.state.auth == AuthState::Authenticated && self.state.gateway_connected;
		let messaging = &mut self.messaging;
		self.slash_files.poll_fields(
			self.state.generation,
			self.state.selected,
			allowed,
			1,
			ctx,
			|name, list| messaging.set_slash_files(name, list),
			&mut self.state.interactions.error,
		);
	}
	pub(crate) fn choose_slash_files(&mut self, ctx: &eframe::egui::Context) {
		if let Some(option_name) = self.messaging.slash_file_clear.take() {
			if let Some((_, uploads)) = self
				.slash_files
				.fields
				.iter_mut()
				.find(|(name, _)| *name == option_name)
			{
				uploads.remove();
			}
			self.messaging.set_slash_files(&option_name, vec![]);
		}
		let Some(option_name) = self.messaging.slash_file_request.take() else {
			return;
		};
		if self.state.demo {
			self.messaging
				.set_slash_files(&option_name, vec![(0, "synthetic-sample.txt".into())]);
			return;
		}
		if self.fixture_only || self.state.interactions.busy() {
			return;
		}
		let Some((generation, cmd_id, channel)) = self.slash_files.scope else {
			return;
		};
		if generation != self.state.generation
			|| self.messaging.active_slash_command_id() != Some(cmd_id)
			|| !self.state.can_view(channel)
		{
			return;
		}
		let messaging = &mut self.messaging;
		self.slash_files.choose_field(
			&option_name,
			10,
			generation,
			channel,
			self.runtime.handle(),
			ctx,
			self.window.clone(),
			|name| messaging.set_slash_files(name, vec![]),
			&mut self.state.interactions.error,
		);
	}
	pub(crate) fn dispatch_staged_upload(
		&mut self,
		command: Command,
		source: Vec<discord_api::upload::Source>,
		begin: impl FnOnce(
			&mut Uploads,
			tokio::sync::watch::Receiver<discord_api::upload::Status>,
			tokio::sync::watch::Sender<bool>,
		) -> bool,
	) -> Option<Command> {
		let (progress, receive) =
			tokio::sync::watch::channel(discord_api::upload::Status::Preparing);
		let (cancel, _) = tokio::sync::watch::channel(false);
		if !begin(&mut self.uploads, receive, cancel.clone()) {
			return Some(command);
		}
		self.messaging.attachment = None;
		let request = crate::uploads::UploadRequest {
			command,
			source,
			progress,
			cancel,
		};
		if let Err(error) = self.connection.as_ref().unwrap().uploads.try_send(request) {
			let request = error.into_inner();
			request
				.progress
				.send_replace(discord_api::upload::Status::Failed(
					"Upload queue full; reselect the file",
				));
			self.state.command_rejected(request.command);
		}
		None
	}
	pub(crate) fn interaction_upload(&mut self, command: Command) {
		let channel = self.state.selected;
		let is_slash = matches!(
			&command,
			Command::Interaction(client_core::interactions::Request {
				data: client_core::interactions::Data::ApplicationCommand { .. },
				..
			})
		);
		let fields = if is_slash {
			&mut self.slash_files.fields
		} else {
			&mut self.interaction_files.fields
		};
		let mut sources = vec![];
		if let Some(channel) = channel {
			for (_, uploads) in fields.iter_mut() {
				if let Some(mut selected) = uploads.take_source(self.state.generation, channel) {
					sources.extend(selected.drain(..).take(if is_slash { 1 } else { 10 }));
				}
			}
		}
		let allowed = !self.fixture_only
			&& !self.state.demo
			&& self.state.gateway_connected
			&& self.state.auth == AuthState::Authenticated;
		if !allowed
			|| sources.is_empty()
			|| sources.len() > 10
			|| sources
				.iter()
				.map(discord_api::upload::Source::size)
				.sum::<u64>()
				> discord_api::upload::MAX_TOTAL_BYTES
			|| self.connection.is_none()
		{
			self.state.command_rejected(command);
			self.state.interactions.error =
				Some("Files were not sent; select up to 10 files totaling at most 1 GB");
			return;
		}
		let (progress, receive) =
			tokio::sync::watch::channel(discord_api::upload::Status::Preparing);
		let (cancel, _) = tokio::sync::watch::channel(false);
		let began = fields
			.first_mut()
			.is_some_and(|(_, uploads)| uploads.begin_upload(receive, cancel.clone()).is_ok());
		if !began {
			self.state.command_rejected(command);
			return;
		}
		let request = crate::uploads::UploadRequest {
			command,
			source: sources,
			progress,
			cancel,
		};
		if let Err(error) = self.connection.as_ref().unwrap().uploads.try_send(request) {
			self.state.command_rejected(error.into_inner().command);
		}
	}
}
pub(crate) fn has_files(components: &[model::Component]) -> bool {
	components.iter().any(|c| {
		c.kind == 19 && !c.values.is_empty()
			|| has_files(&c.components)
			|| c.component
				.as_deref()
				.is_some_and(|c| has_files(std::slice::from_ref(c)))
	})
}
pub(crate) fn has_slash_files(invocation: &model::application_commands::Invocation) -> bool {
	!invocation.attachment_indices().is_empty()
}
