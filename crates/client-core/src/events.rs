//! Bounded session store for guild scheduled events and stage instances.
use crate::{
	Command, State,
	auth::{AuthState, Failure},
};
use model::{
	Id,
	events::{MAX_GUILD_EVENTS, MAX_STAGE_INSTANCES, ScheduledEvent, StageInstance},
};
use std::collections::BTreeMap;

pub const MAX_TOTAL_EVENTS: usize = 500;

pub enum Event {
	Snapshot {
		guild: Id,
		events: Vec<ScheduledEvent>,
	},
	Upsert(ScheduledEvent),
	Delete {
		guild: Id,
		id: Id,
	},
	UserInterest {
		guild: Id,
		event: Id,
		user: Id,
		added: bool,
	},
	Loaded {
		guild: Id,
		request: u64,
		result: Result<Vec<ScheduledEvent>, Failure>,
	},
	InterestSaved {
		guild: Id,
		event: Id,
		interested: bool,
		request: u64,
		result: Result<(), Failure>,
	},
	StageSnapshot {
		guild: Id,
		instances: Vec<StageInstance>,
	},
	StageUpsert(StageInstance),
	StageDelete {
		guild: Id,
		channel: Id,
	},
	StageSpeakSaved(Result<(), Failure>),
}

#[derive(Default)]
pub struct Store {
	pub events: BTreeMap<Id, Vec<ScheduledEvent>>,
	pub stage_instances: BTreeMap<Id, StageInstance>,
	pub loading_guild: Option<Id>,
	pub load_request: u64,
	pub error: Option<&'static str>,
	pub toggling: Option<(Id, u64)>,
	sequence: u64,
}

impl Store {
	pub fn clear(&mut self) {
		*self = Self::default();
	}

	fn total_events(&self) -> usize {
		self.events.values().map(Vec::len).sum()
	}

	fn trim_total(&mut self, keep_guild: Id) {
		while self.total_events() > MAX_TOTAL_EVENTS {
			let Some(evict_guild) = self
				.events
				.keys()
				.copied()
				.find(|guild| *guild != keep_guild && !self.events[guild].is_empty())
			else {
				break;
			};
			if let Some(list) = self.events.get_mut(&evict_guild) {
				list.pop();
				if list.is_empty() {
					self.events.remove(&evict_guild);
				}
			}
		}
	}

	pub fn set_guild_events(&mut self, guild: Id, mut list: Vec<ScheduledEvent>) {
		list.retain(|e| e.guild_id == guild && e.valid());
		list.truncate(MAX_GUILD_EVENTS);
		if let Some(existing) = self.events.get(&guild) {
			for ev in &mut list {
				if let Some(old) = existing.iter().find(|o| o.id == ev.id) {
					ev.interested |= old.interested;
				}
			}
		}
		if list.is_empty() {
			self.events.remove(&guild);
		} else {
			self.events.insert(guild, list);
		}
		self.trim_total(guild);
	}

	pub fn upsert_event(&mut self, mut event: ScheduledEvent) {
		if !event.valid() {
			return;
		}
		let guild = event.guild_id;
		let list = self.events.entry(guild).or_default();
		if let Some(existing) = list.iter_mut().find(|e| e.id == event.id) {
			event.interested |= existing.interested;
			*existing = event;
		} else if list.len() < MAX_GUILD_EVENTS {
			list.push(event);
		}
		self.trim_total(guild);
	}

	pub fn set_guild_stages(&mut self, guild: Id, instances: Vec<StageInstance>) {
		self.stage_instances.retain(|_, s| s.guild_id != guild);
		for instance in instances {
			if instance.guild_id == guild
				&& instance.valid()
				&& self.stage_instances.len() < MAX_STAGE_INSTANCES
			{
				self.stage_instances.insert(instance.channel_id, instance);
			}
		}
	}
}

impl State {
	pub fn guild_events(&self, guild: Id) -> &[ScheduledEvent] {
		self.scheduled_events
			.events
			.get(&guild)
			.map_or(&[], Vec::as_slice)
	}

	pub fn active_or_upcoming_event_count(&self, guild: Id) -> usize {
		self.guild_events(guild)
			.iter()
			.filter(|e| matches!(e.status, 1 | 2))
			.count()
	}

	pub fn live_event_count(&self, guild: Id) -> usize {
		self.guild_events(guild)
			.iter()
			.filter(|e| e.is_live())
			.count()
	}

	pub fn stage_instance(&self, channel: Id) -> Option<&StageInstance> {
		self.scheduled_events.stage_instances.get(&channel)
	}

	pub fn request_scheduled_events(&mut self, guild: Id) -> Option<Command> {
		if (!self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected))
			|| !self.guilds.iter().any(|g| g.id == guild)
		{
			return None;
		}
		self.scheduled_events.sequence = self.scheduled_events.sequence.wrapping_add(1);
		let request = self.scheduled_events.sequence;
		self.scheduled_events.loading_guild = Some(guild);
		self.scheduled_events.load_request = request;
		self.scheduled_events.error = None;
		Some(Command::LoadScheduledEvents { guild, request })
	}

	pub fn toggle_event_interest(&mut self, guild: Id, event: Id) -> Option<Command> {
		if (!self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected))
			|| self.scheduled_events.toggling.is_some()
		{
			return None;
		}
		let current = self
			.guild_events(guild)
			.iter()
			.find(|e| e.id == event)
			.map(|e| e.interested)?;
		let next = !current;
		self.scheduled_events.sequence = self.scheduled_events.sequence.wrapping_add(1);
		let request = self.scheduled_events.sequence;
		self.scheduled_events.toggling = Some((event, request));
		self.scheduled_events.error = None;
		Some(Command::ToggleEventInterest {
			guild,
			event,
			interested: next,
			request,
		})
	}

	pub fn stage_speak_request(&mut self, channel: Id, request_to_speak: bool) -> Option<Command> {
		let guild = self
			.channel(channel)
			.filter(|c| c.kind == 13)
			.and_then(|c| c.guild)?;
		if !self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected) {
			return None;
		}
		if self
			.voice
			.active
			.as_ref()
			.is_none_or(|c| c.channel != channel)
		{
			return None;
		}
		Some(Command::StageSpeak {
			guild,
			channel,
			request_to_speak,
			move_to_audience: false,
		})
	}

	pub fn stage_move_to_audience(&mut self, channel: Id) -> Option<Command> {
		let guild = self
			.channel(channel)
			.filter(|c| c.kind == 13)
			.and_then(|c| c.guild)?;
		if !self.demo && (self.auth != AuthState::Authenticated || !self.gateway_connected) {
			return None;
		}
		if self
			.voice
			.active
			.as_ref()
			.is_none_or(|c| c.channel != channel)
		{
			return None;
		}
		Some(Command::StageSpeak {
			guild,
			channel,
			request_to_speak: false,
			move_to_audience: true,
		})
	}

	pub(crate) fn apply_event_update(&mut self, event: Event) {
		let known = |guild| self.guilds.iter().any(|g| g.id == guild);
		match event {
			Event::Snapshot { guild, events } => {
				if known(guild) {
					self.scheduled_events.set_guild_events(guild, events);
				}
			}
			Event::Upsert(ev) => {
				if known(ev.guild_id) {
					self.scheduled_events.upsert_event(ev);
				}
			}
			Event::Delete { guild, id } => {
				if let Some(list) = self.scheduled_events.events.get_mut(&guild) {
					list.retain(|e| e.id != id);
					if list.is_empty() {
						self.scheduled_events.events.remove(&guild);
					}
				}
			}
			Event::UserInterest {
				guild,
				event,
				user,
				added,
			} => {
				let own = self.user.as_ref().is_some_and(|u| u.id == user);
				if let Some(list) = self.scheduled_events.events.get_mut(&guild)
					&& let Some(item) = list.iter_mut().find(|e| e.id == event)
				{
					if added {
						item.user_count = item.user_count.saturating_add(1);
					} else {
						item.user_count = item.user_count.saturating_sub(1);
					}
					if own {
						item.interested = added;
					}
				}
			}
			Event::Loaded {
				guild,
				request,
				result,
			} => {
				if self.scheduled_events.loading_guild != Some(guild)
					|| self.scheduled_events.load_request != request
				{
					return;
				}
				self.scheduled_events.loading_guild = None;
				match result {
					Ok(events) => {
						if known(guild) {
							self.scheduled_events.set_guild_events(guild, events);
						}
						self.scheduled_events.error = None;
					}
					Err(failure) => {
						self.scheduled_events.error = Some(failure.label());
						if failure.ends_session() {
							self.fail(failure);
						}
					}
				}
			}
			Event::InterestSaved {
				guild,
				event,
				interested,
				request,
				result,
			} => {
				if self.scheduled_events.toggling != Some((event, request)) {
					return;
				}
				self.scheduled_events.toggling = None;
				match result {
					Ok(()) => {
						if let Some(list) = self.scheduled_events.events.get_mut(&guild)
							&& let Some(item) = list.iter_mut().find(|e| e.id == event)
							&& item.interested != interested
						{
							if interested {
								item.user_count = item.user_count.saturating_add(1);
							} else {
								item.user_count = item.user_count.saturating_sub(1);
							}
							item.interested = interested;
						}
						self.scheduled_events.error = None;
					}
					Err(failure) => {
						self.scheduled_events.error = Some(failure.label());
						if failure.ends_session() {
							self.fail(failure);
						}
					}
				}
			}
			Event::StageSnapshot { guild, instances } => {
				if known(guild) {
					self.scheduled_events.set_guild_stages(guild, instances);
				}
			}
			Event::StageUpsert(stage) => {
				if known(stage.guild_id) && stage.valid() {
					if self.scheduled_events.stage_instances.len() >= MAX_STAGE_INSTANCES
						&& !self
							.scheduled_events
							.stage_instances
							.contains_key(&stage.channel_id)
					{
						return;
					}
					self.scheduled_events
						.stage_instances
						.insert(stage.channel_id, stage);
				}
			}
			Event::StageDelete { guild, channel } => {
				if self
					.scheduled_events
					.stage_instances
					.get(&channel)
					.is_some_and(|s| s.guild_id == guild)
				{
					self.scheduled_events.stage_instances.remove(&channel);
				}
			}
			Event::StageSpeakSaved(result) => {
				if let Err(failure) = result {
					self.scheduled_events.error = Some(failure.label());
					if failure.ends_session() {
						self.fail(failure);
					}
				}
			}
		}
		self.revision = self.revision.wrapping_add(1);
	}
}
