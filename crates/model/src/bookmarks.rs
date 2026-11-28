//! Per-account local message bookmarks persisted in SQLite.
use crate::Id;
use serde::{Deserialize, Serialize};

pub const MAX_BOOKMARKS: usize = 128;
pub const MAX_LABEL_CHARS: usize = 64;
pub const MAX_SNIPPET_CHARS: usize = 240;
pub const MAX_JSON_BYTES: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
	pub message: Id,
	pub channel: Id,
	#[serde(default)]
	pub guild: Option<Id>,
	pub author: String,
	pub channel_name: String,
	pub snippet: String,
	pub saved_at_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmarks {
	#[serde(default)]
	pub items: Vec<Bookmark>,
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
	raw.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
		.chars()
		.filter(|ch| !ch.is_control())
		.take(max_chars)
		.collect()
}

impl Bookmarks {
	pub fn is_valid(&self) -> bool {
		if self.items.len() > MAX_BOOKMARKS {
			return false;
		}
		for (index, item) in self.items.iter().enumerate() {
			if item.message.0 == 0
				|| item.channel.0 == 0
				|| item.guild.is_some_and(|g| g.0 == 0)
				|| item.author.chars().count() > MAX_LABEL_CHARS
				|| item.channel_name.chars().count() > MAX_LABEL_CHARS
				|| item.snippet.chars().count() > MAX_SNIPPET_CHARS
				|| self.items[..index]
					.iter()
					.any(|prev| prev.message == item.message)
			{
				return false;
			}
		}
		true
	}

	pub fn contains(&self, message: Id) -> bool {
		message.0 != 0 && self.items.iter().any(|item| item.message == message)
	}

	/// Toggle a bookmark by message ID; returns `true` if added, `false` if removed or invalid.
	pub fn toggle(&mut self, mut entry: Bookmark) -> bool {
		if entry.message.0 == 0 || entry.channel.0 == 0 || entry.guild.is_some_and(|g| g.0 == 0) {
			return false;
		}
		if let Some(pos) = self
			.items
			.iter()
			.position(|item| item.message == entry.message)
		{
			self.items.remove(pos);
			return false;
		}
		entry.author = sanitize_text(&entry.author, MAX_LABEL_CHARS);
		if entry.author.is_empty() {
			entry.author = "Unknown".into();
		}
		entry.channel_name = sanitize_text(&entry.channel_name, MAX_LABEL_CHARS);
		entry.snippet = sanitize_text(&entry.snippet, MAX_SNIPPET_CHARS);
		self.items.insert(0, entry);
		if self.items.len() > MAX_BOOKMARKS {
			self.items.truncate(MAX_BOOKMARKS);
		}
		true
	}

	pub fn remove(&mut self, message: Id) -> bool {
		let before = self.items.len();
		self.items.retain(|item| item.message != message);
		self.items.len() != before
	}
}
