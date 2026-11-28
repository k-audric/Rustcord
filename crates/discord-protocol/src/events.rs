//! Bounded scheduled-event and stage-instance wire decoding.
use crate::{DecodeError, permissions::List};
use model::{
	Id,
	events::{MAX_GUILD_EVENTS, MAX_STAGE_INSTANCES, ScheduledEvent, StageInstance},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct EntityMetadataDto {
	#[serde(default)]
	location: Option<String>,
}

#[derive(Deserialize)]
pub struct ScheduledEventDto {
	id: Id,
	guild_id: Id,
	#[serde(default)]
	channel_id: Option<Id>,
	#[serde(default)]
	creator_id: Option<Id>,
	#[serde(default)]
	name: String,
	#[serde(default)]
	description: Option<String>,
	#[serde(default)]
	scheduled_start_time: String,
	#[serde(default)]
	scheduled_end_time: Option<String>,
	#[serde(default)]
	status: u8,
	#[serde(default)]
	entity_type: u8,
	#[serde(default)]
	entity_metadata: Option<EntityMetadataDto>,
	#[serde(default)]
	image: Option<String>,
	#[serde(default)]
	user_count: Option<u32>,
}

impl ScheduledEventDto {
	pub fn into_model(self) -> Option<ScheduledEvent> {
		let clean = |s: String, max: usize| -> String {
			s.chars()
				.filter(|c| !c.is_control() || *c == '\n')
				.take(max)
				.collect()
		};
		let name: String = self
			.name
			.chars()
			.filter(|c| !c.is_control())
			.take(100)
			.collect();
		let description = self
			.description
			.map(|d| clean(d, 1000))
			.filter(|d| !d.is_empty());
		let location = self
			.entity_metadata
			.and_then(|m| m.location)
			.map(|l| {
				l.chars()
					.filter(|c| !c.is_control())
					.take(100)
					.collect::<String>()
			})
			.filter(|l| !l.is_empty());
		let start: String = self.scheduled_start_time.chars().take(64).collect();
		let end = self
			.scheduled_end_time
			.map(|t| t.chars().take(64).collect())
			.filter(|t: &String| !t.is_empty());
		let image = self.image.filter(|h| model::valid_avatar_hash(h));
		let event = ScheduledEvent {
			id: self.id,
			guild_id: self.guild_id,
			channel_id: self.channel_id.filter(|id| id.0 != 0),
			creator_id: self.creator_id.filter(|id| id.0 != 0),
			name,
			description,
			scheduled_start_time: start,
			scheduled_end_time: end,
			status: self.status,
			entity_type: self.entity_type,
			location,
			image,
			user_count: self.user_count.unwrap_or(0),
			interested: false,
		};
		event.valid().then_some(event)
	}
}

#[derive(Deserialize)]
pub struct ScheduledEventUserDto {
	pub guild_scheduled_event_id: Id,
	pub user_id: Id,
	pub guild_id: Id,
}

#[derive(Deserialize)]
pub struct StageInstanceDto {
	id: Id,
	guild_id: Id,
	channel_id: Id,
	#[serde(default)]
	topic: String,
	#[serde(default)]
	privacy_level: u8,
}

impl StageInstanceDto {
	pub fn into_model(self) -> Option<StageInstance> {
		let topic: String = self
			.topic
			.chars()
			.filter(|c| !c.is_control())
			.take(120)
			.collect();
		let stage = StageInstance {
			id: self.id,
			guild_id: self.guild_id,
			channel_id: self.channel_id,
			topic,
			privacy_level: self.privacy_level,
		};
		stage.valid().then_some(stage)
	}
}

pub fn decode_scheduled_events(bytes: &[u8]) -> Result<Vec<ScheduledEvent>, DecodeError> {
	let list: List<ScheduledEventDto, MAX_GUILD_EVENTS> = crate::decode(bytes)?;
	Ok(list
		.0
		.into_iter()
		.filter_map(ScheduledEventDto::into_model)
		.collect())
}

pub fn decode_scheduled_event(bytes: &[u8]) -> Result<Option<ScheduledEvent>, DecodeError> {
	let dto: ScheduledEventDto = crate::decode(bytes)?;
	Ok(dto.into_model())
}

pub fn decode_scheduled_event_user(bytes: &[u8]) -> Result<ScheduledEventUserDto, DecodeError> {
	let dto: ScheduledEventUserDto = crate::decode(bytes)?;
	if dto.guild_id.0 == 0 || dto.guild_scheduled_event_id.0 == 0 || dto.user_id.0 == 0 {
		return Err(DecodeError);
	}
	Ok(dto)
}

pub fn decode_stage_instance(bytes: &[u8]) -> Result<Option<StageInstance>, DecodeError> {
	let dto: StageInstanceDto = crate::decode(bytes)?;
	Ok(dto.into_model())
}

pub fn cap_stage_instances(items: Vec<StageInstanceDto>) -> Vec<StageInstance> {
	items
		.into_iter()
		.take(MAX_STAGE_INSTANCES)
		.filter_map(StageInstanceDto::into_model)
		.collect()
}

pub fn cap_scheduled_events(items: Vec<ScheduledEventDto>) -> Vec<ScheduledEvent> {
	items
		.into_iter()
		.take(MAX_GUILD_EVENTS)
		.filter_map(ScheduledEventDto::into_model)
		.collect()
}
