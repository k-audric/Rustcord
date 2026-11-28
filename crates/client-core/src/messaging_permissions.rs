//! Account messaging preferences, keeping an optimistic layer over confirmed state.
use crate::{
	Command, State,
	auth::{AuthState, Failure},
};
use model::messaging_permissions::{Change, Snapshot};
use std::collections::VecDeque;

const MAX_QUEUED_CHANGES: usize = 16;

#[derive(Default)]
pub struct Settings {
	pub snapshot: Option<Snapshot>,
	pub pending: bool,
	pub stale: bool,
	pub error: Option<Failure>,
	optimistic: Option<Snapshot>,
	queued: VecDeque<Change>,
	request: u64,
}

impl Settings {
	pub fn visible(&self) -> Option<&Snapshot> {
		self.optimistic.as_ref().or(self.snapshot.as_ref())
	}

	pub fn needs_load(&self) -> bool {
		!self.pending
			&& self.queued.is_empty()
			&& ((self.snapshot.is_none() && self.error.is_none()) || self.stale)
	}
}

impl State {
	pub fn hydrate_messaging_permissions(&mut self, snapshot: Snapshot) {
		if !snapshot.valid()
			|| self.messaging_permissions.pending
			|| !self.messaging_permissions.queued.is_empty()
		{
			return;
		}
		self.messaging_permissions.snapshot = Some(snapshot);
		self.messaging_permissions.stale = false;
		self.messaging_permissions.optimistic = None;
		self.messaging_permissions.error = None;
	}

	pub fn request_messaging_permissions(&mut self) -> Option<Command> {
		if self.messaging_permissions.pending {
			return None;
		}
		if !self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected) {
			self.messaging_permissions.error = Some(Failure::ProtocolAt(
				"Connect to Discord to update messaging permissions",
			));
			return None;
		}
		self.messaging_permissions.error = None;
		self.messaging_permissions.stale = false;
		if self.demo {
			self.messaging_permissions
				.snapshot
				.get_or_insert_with(Snapshot::default);
			return None;
		}
		self.messaging_permissions.request = self.messaging_permissions.request.wrapping_add(1);
		self.messaging_permissions.pending = true;
		Some(Command::MessagingPermissions {
			request: self.messaging_permissions.request,
			change: None,
		})
	}

	pub fn update_messaging_permissions(&mut self, change: Change) -> Option<Command> {
		let current = self.messaging_permissions.visible().cloned()?;
		if !change.valid() {
			return None;
		}
		if !self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected) {
			self.messaging_permissions.error = Some(Failure::ProtocolAt(
				"Connect to Discord to update messaging permissions",
			));
			return None;
		}
		let mut next = current;
		change.apply(&mut next);
		if !next.valid() {
			self.messaging_permissions.error = Some(Failure::Capacity);
			return None;
		}
		if self.demo {
			self.messaging_permissions.error = None;
			self.messaging_permissions.stale = false;
			self.messaging_permissions.snapshot = Some(next);
			self.messaging_permissions.optimistic = None;
			return None;
		}
		if self.messaging_permissions.pending {
			if self.messaging_permissions.queued.len() >= MAX_QUEUED_CHANGES {
				self.messaging_permissions.error = Some(Failure::Capacity);
				return None;
			}
			self.messaging_permissions.error = None;
			self.messaging_permissions.optimistic = Some(next);
			self.messaging_permissions.queued.push_back(change);
			return None;
		}
		self.messaging_permissions.error = None;
		self.messaging_permissions.optimistic = Some(next);
		self.messaging_permissions.request = self.messaging_permissions.request.wrapping_add(1);
		self.messaging_permissions.pending = true;
		Some(Command::MessagingPermissions {
			request: self.messaging_permissions.request,
			change: Some(change),
		})
	}

	pub fn flush_messaging_permissions(&mut self) -> Option<Command> {
		if self.messaging_permissions.pending || self.demo {
			return None;
		}
		let change = self.messaging_permissions.queued.front()?.clone();
		if self.auth != AuthState::Authenticated || !self.gateway_connected {
			self.messaging_permissions.queued.clear();
			self.messaging_permissions.optimistic = None;
			self.messaging_permissions.error = Some(Failure::ProtocolAt(
				"Connect to Discord to update messaging permissions",
			));
			return None;
		}
		self.messaging_permissions.queued.pop_front();
		self.messaging_permissions.error = None;
		self.messaging_permissions.request = self.messaging_permissions.request.wrapping_add(1);
		self.messaging_permissions.pending = true;
		Some(Command::MessagingPermissions {
			request: self.messaging_permissions.request,
			change: Some(change),
		})
	}

	pub fn apply_messaging_permissions(&mut self, request: u64, result: Result<Snapshot, Failure>) {
		if !self.messaging_permissions.pending || request != self.messaging_permissions.request {
			return;
		}
		self.messaging_permissions.pending = false;
		let result = result.and_then(|snapshot| {
			if snapshot.valid() {
				Ok(snapshot)
			} else {
				Err(Failure::Capacity)
			}
		});
		match result {
			Ok(snapshot) => {
				self.messaging_permissions.snapshot = Some(snapshot.clone());
				self.messaging_permissions.stale = false;
				self.messaging_permissions.error = None;
				if self.messaging_permissions.queued.is_empty() {
					self.messaging_permissions.optimistic = None;
				} else {
					let mut projected = snapshot;
					for pending_change in &self.messaging_permissions.queued {
						pending_change.apply(&mut projected);
					}
					if projected.valid() {
						self.messaging_permissions.optimistic = Some(projected);
					} else {
						self.messaging_permissions.queued.clear();
						self.messaging_permissions.optimistic = None;
						self.messaging_permissions.error = Some(Failure::Capacity);
					}
				}
			}
			Err(failure) => {
				self.messaging_permissions.queued.clear();
				self.messaging_permissions.optimistic = None;
				self.messaging_permissions.error = Some(failure);
				if failure.ends_session() && failure != Failure::Capacity {
					self.fail(failure);
				}
			}
		}
	}

	pub(crate) fn invalidate_messaging_permissions(&mut self, failure: Option<Failure>) {
		self.messaging_permissions.snapshot = None;
		self.messaging_permissions.pending = false;
		self.messaging_permissions.stale = false;
		self.messaging_permissions.optimistic = None;
		self.messaging_permissions.queued.clear();
		self.messaging_permissions.error = failure;
		self.messaging_permissions.request = self.messaging_permissions.request.wrapping_add(1);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{Envelope, Event};
	use model::Id;

	#[test]
	fn acknowledged_changes_reject_stale_responses_and_demo_stays_offline() {
		let mut state = State {
			auth: AuthState::Authenticated,
			gateway_connected: true,
			..State::default()
		};
		let Command::MessagingPermissions { request, .. } =
			state.request_messaging_permissions().unwrap()
		else {
			panic!()
		};
		state.apply_messaging_permissions(request + 1, Ok(Snapshot::default()));
		assert!(state.messaging_permissions.snapshot.is_none());
		state.apply_messaging_permissions(request, Ok(Snapshot::default()));
		let command = state
			.update_messaging_permissions(Change::DefaultAllowDms(false))
			.unwrap();
		assert!(
			state
				.messaging_permissions
				.snapshot
				.as_ref()
				.unwrap()
				.default_allow_dms
		);
		assert!(
			!state
				.messaging_permissions
				.visible()
				.unwrap()
				.default_allow_dms
		);
		state.command_rejected(command);
		assert!(!state.messaging_permissions.pending);
		assert!(state.messaging_permissions.error.is_some());
		assert!(
			state
				.messaging_permissions
				.visible()
				.unwrap()
				.default_allow_dms
		);
		let Command::MessagingPermissions { request, .. } =
			state.request_messaging_permissions().unwrap()
		else {
			panic!()
		};
		state.invalidate_messaging_permissions(None);
		state.apply_messaging_permissions(request, Ok(Snapshot::default()));
		assert!(state.messaging_permissions.snapshot.is_none());
		state.logout();
		state.demo = true;
		assert!(state.request_messaging_permissions().is_none());
		assert!(
			state
				.update_messaging_permissions(Change::DefaultAllowDms(false))
				.is_none()
		);
		assert!(
			!state
				.messaging_permissions
				.snapshot
				.unwrap()
				.default_allow_dms
		);
	}

	#[test]
	fn hydration_staleness_and_queued_optimistic_toggles_reconcile() {
		let mut state = State {
			auth: AuthState::Authenticated,
			gateway_connected: true,
			..State::default()
		};
		let generation = state.generation;
		assert!(state.messaging_permissions.needs_load());
		state.hydrate_messaging_permissions(Snapshot::default());
		assert!(!state.messaging_permissions.needs_load());
		state.apply(Envelope {
			generation,
			event: Event::AccountSettings {
				status: false,
				folders: false,
				messaging_permissions: true,
			},
		});
		assert!(state.messaging_permissions.needs_load());

		let guild = Id(42);
		let Command::MessagingPermissions {
			request: req1,
			change: Some(Change::AllowGuildDms(id1, false)),
		} = state
			.update_messaging_permissions(Change::AllowGuildDms(guild, false))
			.unwrap()
		else {
			panic!()
		};
		assert_eq!(id1, guild);
		assert!(
			state
				.update_messaging_permissions(Change::ShareGuildActivity(guild, false))
				.is_none()
		);
		let visible = state.messaging_permissions.visible().unwrap();
		assert!(!visible.allow_dms(Some(guild)));
		assert!(!visible.share_activity(guild));
		assert!(
			state
				.messaging_permissions
				.snapshot
				.as_ref()
				.unwrap()
				.allow_dms(Some(guild))
		);

		let mut ack1 = Snapshot::default();
		Change::AllowGuildDms(guild, false).apply(&mut ack1);
		state.apply_messaging_permissions(req1, Ok(ack1));
		let visible = state.messaging_permissions.visible().unwrap();
		assert!(!visible.allow_dms(Some(guild)));
		assert!(!visible.share_activity(guild));

		let Command::MessagingPermissions {
			request: req2,
			change: Some(Change::ShareGuildActivity(id2, false)),
		} = state.flush_messaging_permissions().unwrap()
		else {
			panic!()
		};
		assert_eq!(id2, guild);
		assert!(state.flush_messaging_permissions().is_none());

		let mut ack2 = state.messaging_permissions.snapshot.clone().unwrap();
		Change::ShareGuildActivity(guild, false).apply(&mut ack2);
		state.apply_messaging_permissions(req2, Ok(ack2));
		assert!(!state.messaging_permissions.needs_load());
		let ack = state.messaging_permissions.snapshot.as_ref().unwrap();
		assert!(!ack.allow_dms(Some(guild)));
		assert!(!ack.share_activity(guild));
	}
}
