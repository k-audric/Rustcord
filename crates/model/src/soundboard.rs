//! Bounded voice soundboard metadata shared between protocol decoders, state, and UI.
use crate::Id;

pub const MAX_SOUNDS: usize = 256;
pub const MAX_NAME_CHARS: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
	pub id: Id,
	pub guild_id: Option<Id>,
	pub name: String,
	pub volume: f32,
	pub emoji_name: Option<String>,
	pub emoji_id: Option<Id>,
	pub available: bool,
}

impl Sound {
	pub fn bytes(&self) -> usize {
		size_of::<Self>()
			+ self.name.capacity()
			+ self.emoji_name.as_ref().map_or(0, String::capacity)
	}
}
