//! Bounded guild scheduled events and stage instances.
use crate::Id;

pub const MAX_GUILD_EVENTS: usize = 100;
pub const MAX_STAGE_INSTANCES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledEvent {
	pub id: Id,
	pub guild_id: Id,
	pub channel_id: Option<Id>,
	pub creator_id: Option<Id>,
	pub name: String,
	pub description: Option<String>,
	pub scheduled_start_time: String,
	pub scheduled_end_time: Option<String>,
	/// 1 = Scheduled, 2 = Active, 3 = Completed, 4 = Canceled.
	pub status: u8,
	/// 1 = Stage Instance, 2 = Voice, 3 = External.
	pub entity_type: u8,
	pub location: Option<String>,
	pub image: Option<String>,
	pub user_count: u32,
	pub interested: bool,
}

impl ScheduledEvent {
	pub fn valid(&self) -> bool {
		self.id.0 != 0
			&& self.guild_id.0 != 0
			&& !self.name.is_empty()
			&& self.name.len() <= 400
			&& !self.name.chars().any(char::is_control)
			&& self.description.as_deref().is_none_or(|d| d.len() <= 4000)
			&& !self.scheduled_start_time.is_empty()
			&& self.scheduled_start_time.len() <= 64
			&& self
				.scheduled_end_time
				.as_deref()
				.is_none_or(|t| t.len() <= 64)
			&& self.location.as_deref().is_none_or(|l| l.len() <= 400)
			&& self.image.as_deref().is_none_or(crate::valid_avatar_hash)
	}

	pub fn is_live(&self) -> bool {
		self.status == 2
	}

	pub fn bytes(&self) -> usize {
		size_of::<Self>()
			+ self.name.capacity()
			+ self.description.as_ref().map_or(0, String::capacity)
			+ self.scheduled_start_time.capacity()
			+ self.scheduled_end_time.as_ref().map_or(0, String::capacity)
			+ self.location.as_ref().map_or(0, String::capacity)
			+ self.image.as_ref().map_or(0, String::capacity)
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageInstance {
	pub id: Id,
	pub guild_id: Id,
	pub channel_id: Id,
	pub topic: String,
	pub privacy_level: u8,
}

impl StageInstance {
	pub fn valid(&self) -> bool {
		self.id.0 != 0
			&& self.guild_id.0 != 0
			&& self.channel_id.0 != 0
			&& self.topic.len() <= 480
			&& !self.topic.chars().any(char::is_control)
	}

	pub fn bytes(&self) -> usize {
		size_of::<Self>() + self.topic.capacity()
	}
}
