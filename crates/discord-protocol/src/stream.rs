//! Unofficial normal-user screen-stream Gateway dispatch payloads.
use model::Id;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Key {
	pub stream_key: String,
}
impl Key {
	/// The server, channel and user this stream key names.
	///
	/// Keys this client has seen are `guild:<guild>:<channel>:<user>` for a server channel and
	/// `call:<channel>:<user>` for a private call. Any other shape names nothing.
	pub fn target(&self) -> Option<(Option<Id>, Id, Id)> {
		if self.stream_key.len() > 128 {
			return None;
		}
		let mut parts = self.stream_key.split(':');
		let guild = match parts.next()? {
			"guild" => Some(parse_id(parts.next()?)?),
			"call" => None,
			_ => return None,
		};
		let channel = parse_id(parts.next()?)?;
		let user = parse_id(parts.next()?)?;
		parts.next().is_none().then_some((guild, channel, user))
	}
}
fn parse_id(value: &str) -> Option<Id> {
	value.parse::<u64>().ok().filter(|id| *id != 0).map(Id)
}

#[derive(Deserialize)]
pub struct Created {
	pub stream_key: String,
	pub rtc_server_id: Id,
	/// Viewer payloads have been seen without it; the RTC server then stands in.
	#[serde(default)]
	pub rtc_channel_id: Option<Id>,
}

#[derive(Deserialize)]
pub struct ServerUpdate {
	pub stream_key: String,
	pub token: String,
	pub endpoint: Option<String>,
}

#[derive(Deserialize)]
pub struct Deleted {
	pub stream_key: String,
	/// Why Discord ended the stream, for example `user_requested` or `stream_ended`.
	#[serde(default)]
	pub reason: Option<String>,
}

pub const MAX_VIEWER_IDS: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Viewers {
	pub count: u16,
	pub ids: Vec<Id>,
}

#[derive(Deserialize)]
pub struct Update {
	pub stream_key: String,
	#[serde(
		default,
		rename = "viewer_ids",
		deserialize_with = "deserialize_viewers"
	)]
	pub viewers: Viewers,
}

struct ViewerId(Option<Id>);

impl<'de> Deserialize<'de> for ViewerId {
	fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Visitor;
		impl<'de> serde::de::Visitor<'de> for Visitor {
			type Value = ViewerId;
			fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
				f.write_str("a Discord user ID or ignored placeholder")
			}
			fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
				Ok(ViewerId(value.parse().ok()))
			}
			fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
				Ok(ViewerId((value != 0).then_some(Id(value))))
			}
			fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
				Ok(ViewerId(
					u64::try_from(value).ok().filter(|&v| v != 0).map(Id),
				))
			}
			fn visit_unit<E>(self) -> Result<Self::Value, E> {
				Ok(ViewerId(None))
			}
			fn visit_none<E>(self) -> Result<Self::Value, E> {
				Ok(ViewerId(None))
			}
			fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
				Ok(ViewerId(None))
			}
			fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
				Ok(ViewerId(None))
			}
			fn visit_seq<A: serde::de::SeqAccess<'de>>(
				self,
				mut seq: A,
			) -> Result<Self::Value, A::Error> {
				while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
				Ok(ViewerId(None))
			}
			fn visit_map<A: serde::de::MapAccess<'de>>(
				self,
				mut map: A,
			) -> Result<Self::Value, A::Error> {
				while map
					.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
					.is_some()
				{}
				Ok(ViewerId(None))
			}
		}
		deserializer.deserialize_any(Visitor)
	}
}

fn deserialize_viewers<'de, D: serde::Deserializer<'de>>(
	deserializer: D,
) -> Result<Viewers, D::Error> {
	struct ViewerList;
	impl<'de> serde::de::Visitor<'de> for ViewerList {
		type Value = Viewers;
		fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
			f.write_str("a viewer ID list or null")
		}
		fn visit_unit<E>(self) -> Result<Viewers, E> {
			Ok(Viewers::default())
		}
		fn visit_none<E>(self) -> Result<Viewers, E> {
			Ok(Viewers::default())
		}
		fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Viewers, A::Error> {
			let cap = seq.size_hint().unwrap_or(0).min(MAX_VIEWER_IDS);
			let mut ids = Vec::with_capacity(cap);
			let mut count = 0u16;
			while let Some(ViewerId(maybe_id)) = seq.next_element()? {
				if let Some(id) = maybe_id
					&& !ids.contains(&id)
				{
					if ids.len() < MAX_VIEWER_IDS {
						ids.push(id);
					}
					count = count.saturating_add(1);
				}
			}
			Ok(Viewers { count, ids })
		}
	}
	deserializer.deserialize_any(ViewerList)
}

#[cfg(test)]
mod tests {
	use super::{Key, Update};
	use model::Id;

	#[test]
	fn stream_keys_name_their_server_or_call_channel_and_user() {
		let target = |key: &str| {
			Key {
				stream_key: key.to_owned(),
			}
			.target()
		};
		assert_eq!(target("guild:1:2:3"), Some((Some(Id(1)), Id(2), Id(3))));
		assert_eq!(target("call:2:3"), Some((None, Id(2), Id(3))));
		for invalid in [
			"",
			"guild:1:2",
			"guild:1:2:3:4",
			"call:2",
			"call:2:3:4",
			"guild:0:2:3",
			"call:2:0",
			"guild:1:2:x",
			"guild:-1:2:3",
			"dm:2:3",
		] {
			assert_eq!(target(invalid), None, "{invalid}");
		}
		let long = format!("guild:1:2:{}", "3".repeat(120));
		assert_eq!(target(&long), None, "overlong keys name nothing");
	}

	#[test]
	fn viewer_ids_are_bounded_deduped_and_tolerate_malformed_or_null() {
		let update: Update = serde_json::from_str(
			r#"{"stream_key":"guild:1:2:3","viewer_ids":["4","5","4"],"paused":false}"#,
		)
		.unwrap();
		assert_eq!(update.stream_key, "guild:1:2:3");
		assert_eq!(update.viewers.count, 2);
		assert_eq!(update.viewers.ids, vec![Id(4), Id(5)]);

		let mixed: Update = serde_json::from_str(
			r#"{"stream_key":"guild:1:2:3","viewer_ids":["0","bad",null,{},[],"7"]}"#,
		)
		.unwrap();
		assert_eq!(mixed.viewers.count, 1);
		assert_eq!(mixed.viewers.ids, vec![Id(7)]);

		let many_ids: Vec<String> = (1..=80).map(|id| format!(r#""{id}""#)).collect();
		let capped: Update = serde_json::from_str(&format!(
			r#"{{"stream_key":"guild:1:2:3","viewer_ids":[{}]}}"#,
			many_ids.join(",")
		))
		.unwrap();
		assert_eq!(capped.viewers.count, 80);
		assert_eq!(capped.viewers.ids.len(), super::MAX_VIEWER_IDS);
		assert_eq!(capped.viewers.ids[0], Id(1));
		assert_eq!(capped.viewers.ids[super::MAX_VIEWER_IDS - 1], Id(64));

		for data in [
			r#"{"stream_key":"k","viewer_ids":null}"#,
			r#"{"stream_key":"k"}"#,
		] {
			let empty: Update = serde_json::from_str(data).unwrap();
			assert_eq!(empty.viewers.count, 0);
			assert!(empty.viewers.ids.is_empty());
		}
	}
}
