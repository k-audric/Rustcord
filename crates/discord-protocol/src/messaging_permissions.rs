//! Unofficial settings-proto/1 interoperability; schema extracted by discord-userdoccers.
//! https://github.com/discord-userdoccers/discord-protos/blob/master/discord_protos/discord_users/v1/PreloadedUserSettings.proto
pub use crate::guild_folders::MAX_SETTINGS_RESPONSE;
use crate::{
	DecodeError,
	guild_folders::{fields, integer_wrapper, message},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use model::{
	Id,
	messaging_permissions::{Change, MAX_GUILDS, Snapshot},
};
use serde::Deserialize;
const MAX_SUBTREE: usize = 128 * 1024;
pub struct Settings {
	pub version: u64,
	pub snapshot: Snapshot,
	text: Vec<u8>,
	privacy: Vec<u8>,
}
pub fn decode_response(bytes: &[u8]) -> Result<Settings, DecodeError> {
	#[derive(Deserialize)]
	struct Response {
		settings: String,
		#[serde(default)]
		out_of_date: bool,
	}
	if bytes.len() > MAX_SETTINGS_RESPONSE {
		return Err(DecodeError);
	}
	let response: Response = serde_json::from_slice(bytes).map_err(|_| DecodeError)?;
	if response.out_of_date {
		return Err(DecodeError);
	}
	let wire = STANDARD
		.decode(response.settings)
		.map_err(|_| DecodeError)?;
	let (mut version, mut text, mut privacy) = (None, None, None);
	for field in fields(&wire)? {
		match field.number {
			1 => {
				if version.is_some() {
					return Err(DecodeError);
				}
				let mut data = None;
				for field in fields(field.message()?)? {
					if field.number == 3 {
						if data.is_some() {
							return Err(DecodeError);
						}
						data = Some(u32::try_from(field.integer()?).map_err(|_| DecodeError)?);
					}
				}
				version = Some(u64::from(data.unwrap_or_default()));
			}
			6 | 8 => {
				let target = if field.number == 6 {
					&mut text
				} else {
					&mut privacy
				};
				if target.is_some() {
					return Err(DecodeError);
				}
				let value = field.message()?;
				if value.len() > MAX_SUBTREE {
					return Err(DecodeError);
				}
				*target = Some(value);
			}
			_ => {}
		}
	}
	let text = text.unwrap_or_default();
	let privacy = privacy.unwrap_or_default();
	let mut snapshot = Snapshot::default();
	let mut seen = 0u64;
	for field in fields(text)? {
		if field.number == 27 {
			unique(&mut seen, field.number)?;
			snapshot.spam_filter = u32::try_from(field.integer()?).map_err(|_| DecodeError)?;
		}
	}
	seen = 0;
	let mut restricted_v2 = None;
	for field in fields(privacy)? {
		if matches!(field.number, 4 | 11 | 17 | 26 | 27 | 28 | 33) {
			unique(&mut seen, field.number)?;
		}
		// Unofficial PreloadedUserSettings.privacy fields 13 and 15.
		match field.number {
			3 | 13 | 15 | 16 => {
				let ids = match field.number {
					3 => &mut snapshot.restricted_guilds,
					13 => &mut snapshot.activity_restricted_guilds,
					15 => &mut snapshot.activity_joining_restricted_guilds,
					16 => &mut snapshot.unfiltered_guilds,
					_ => unreachable!(),
				};
				// Accept both packed and unpacked repeated fixed64 fields.
				let value = if field.raw[0] & 7 == 1 {
					&field.raw[field.raw.len() - 8..]
				} else {
					field.message()?
				};
				if value.len() % 8 != 0 || ids.len() + value.len() / 8 > MAX_GUILDS {
					return Err(DecodeError);
				}
				for bytes in value.as_chunks::<8>().0 {
					let id = Id(u64::from_le_bytes(*bytes));
					if id.0 == 0 {
						return Err(DecodeError);
					}
					ids.push(id);
				}
			}
			4 => snapshot.default_allow_dms = !boolean(field.integer()?)?,
			11 => snapshot.friend_source_flags = wrapper(field.message()?)?,
			17 => {
				snapshot.default_filter_requests = !boolean(u64::from(wrapper(field.message()?)?))?
			}
			26 => snapshot.game_friend_dms = boolean(u64::from(wrapper(field.message()?)?))?,
			27 => restricted_v2 = Some(boolean(u64::from(wrapper(field.message()?)?))?),
			28 => snapshot.game_dms = u32::try_from(field.integer()?).map_err(|_| DecodeError)?,
			33 => snapshot.personalized_requests = !boolean(u64::from(wrapper(field.message()?)?))?,
			_ => {}
		}
	}
	if let Some(restricted) = restricted_v2 {
		snapshot.default_allow_dms = !restricted;
	}
	for ids in [
		&mut snapshot.restricted_guilds,
		&mut snapshot.unfiltered_guilds,
		&mut snapshot.activity_restricted_guilds,
		&mut snapshot.activity_joining_restricted_guilds,
	] {
		ids.sort_unstable();
		ids.dedup();
		ids.shrink_to_fit();
	}
	if !snapshot.valid() {
		return Err(DecodeError);
	}
	Ok(Settings {
		version: version.ok_or(DecodeError)?,
		snapshot,
		text: text.to_vec(),
		privacy: privacy.to_vec(),
	})
}
fn unique(seen: &mut u64, number: u64) -> Result<(), DecodeError> {
	let bit = 1 << number;
	if *seen & bit != 0 {
		return Err(DecodeError);
	}
	*seen |= bit;
	Ok(())
}
fn wrapper(bytes: &[u8]) -> Result<u32, DecodeError> {
	let mut value = None;
	for field in fields(bytes)? {
		if field.number == 1 {
			if value.is_some() {
				return Err(DecodeError);
			}
			value = Some(u32::try_from(field.integer()?).map_err(|_| DecodeError)?);
		}
	}
	Ok(value.unwrap_or_default())
}
fn boolean(value: u64) -> Result<bool, DecodeError> {
	match value {
		0 => Ok(false),
		1 => Ok(true),
		_ => Err(DecodeError),
	}
}
fn integer(number: u64, value: u32, output: &mut Vec<u8>) {
	for mut value in [number << 3, u64::from(value)] {
		while value >= 128 {
			output.push(value as u8 | 0x80);
			value >>= 7;
		}
		output.push(value as u8);
	}
}
pub fn encode_patch(current: &Settings, change: &Change) -> Result<String, DecodeError> {
	if !change.valid() {
		return Err(DecodeError);
	}
	let mut wanted = current.snapshot.clone();
	change.apply(&mut wanted);
	if !wanted.valid() {
		return Err(DecodeError);
	}
	let numbers: &[u64] = match change {
		Change::SpamFilter(_) => &[27],
		Change::DefaultAllowDms(_) => &[4, 27],
		Change::AllowGuildDms(..) => &[3],
		Change::AllowAllDms { .. } => &[3, 4, 27],
		Change::DefaultFilterRequests(_) => &[17],
		Change::FilterGuildRequests(..) => &[16],
		Change::FilterAllRequests { .. } => &[16, 17],
		Change::ShareGuildActivity(..) => &[13],
		Change::AllowGuildActivityJoining(..) => &[15],
		Change::Everyone(_) | Change::FriendsOfFriends(_) | Change::ServerMembers(_) => &[11],
		Change::PersonalizedRequests(_) => &[33],
		Change::GameFriendDms(_) => &[26],
		Change::GameDms(_) => &[28],
	};
	let text = matches!(change, Change::SpamFilter(_));
	let mut subtree = Vec::new();
	for field in fields(if text {
		&current.text
	} else {
		&current.privacy
	})? {
		if !numbers.contains(&field.number) {
			subtree.extend_from_slice(field.raw);
		}
	}
	for &number in numbers {
		match number {
			3 | 13 | 15 | 16 => {
				let ids = match number {
					3 => &wanted.restricted_guilds,
					13 => &wanted.activity_restricted_guilds,
					15 => &wanted.activity_joining_restricted_guilds,
					16 => &wanted.unfiltered_guilds,
					_ => unreachable!(),
				};
				let packed: Vec<_> = ids.iter().flat_map(|id| id.0.to_le_bytes()).collect();
				message(number, &packed, &mut subtree);
			}
			4 => integer(number, u32::from(!wanted.default_allow_dms), &mut subtree),
			27 if text => integer(number, wanted.spam_filter, &mut subtree),
			28 => integer(number, wanted.game_dms, &mut subtree),
			_ => {
				let value = match number {
					11 => wanted.friend_source_flags,
					17 => u32::from(!wanted.default_filter_requests),
					26 => u32::from(wanted.game_friend_dms),
					27 => u32::from(!wanted.default_allow_dms),
					33 => u32::from(!wanted.personalized_requests),
					_ => return Err(DecodeError),
				};
				integer_wrapper(number, u64::from(value), &mut subtree);
			}
		}
	}
	if subtree.len() > MAX_SUBTREE {
		return Err(DecodeError);
	}
	let mut patch = Vec::new();
	message(if text { 6 } else { 8 }, &subtree, &mut patch);
	Ok(STANDARD.encode(patch))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::guild_folders::fixed64_field;

	#[test]
	fn per_server_privacy_roundtrips_packed_and_unpacked_fields_preserving_other_privacy() {
		let mut privacy = Vec::new();
		fixed64_field(3, 10, &mut privacy);
		privacy.extend_from_slice(&[4 << 3, 0]);
		fixed64_field(13, 10, &mut privacy);
		fixed64_field(13, 10, &mut privacy);
		let mut packed_joining = Vec::new();
		packed_joining.extend_from_slice(&30u64.to_le_bytes());
		packed_joining.extend_from_slice(&20u64.to_le_bytes());
		message(15, &packed_joining, &mut privacy);
		message(16, &10u64.to_le_bytes(), &mut privacy);
		message(99, b"preserve-me", &mut privacy);

		let mut version = Vec::new();
		integer(3, 7, &mut version);
		let mut wire = Vec::new();
		message(1, &version, &mut wire);
		let mut text = Vec::new();
		integer(27, 2, &mut text);
		message(6, &text, &mut wire);
		message(8, &privacy, &mut wire);

		let response = serde_json::json!({ "settings": STANDARD.encode(&wire) })
			.to_string()
			.into_bytes();
		let decoded = decode_response(&response).unwrap();
		assert_eq!(decoded.version, 7);
		assert_eq!(decoded.snapshot.spam_filter, 2);
		assert_eq!(decoded.snapshot.restricted_guilds, [Id(10)]);
		assert_eq!(decoded.snapshot.unfiltered_guilds, [Id(10)]);
		assert_eq!(decoded.snapshot.activity_restricted_guilds, [Id(10)]);
		assert_eq!(
			decoded.snapshot.activity_joining_restricted_guilds,
			[Id(20), Id(30)]
		);
		assert!(!decoded.snapshot.share_activity(Id(10)));
		assert!(decoded.snapshot.share_activity(Id(20)));
		assert!(!decoded.snapshot.allow_activity_joining(Id(20)));
		assert!(decoded.snapshot.allow_activity_joining(Id(10)));

		let patch = encode_patch(&decoded, &Change::ShareGuildActivity(Id(20), false)).unwrap();
		let mut saved_wire = Vec::new();
		message(1, &version, &mut saved_wire);
		message(6, &text, &mut saved_wire);
		saved_wire.extend_from_slice(&STANDARD.decode(patch).unwrap());
		let saved = decode_response(
			serde_json::json!({ "settings": STANDARD.encode(&saved_wire) })
				.to_string()
				.as_bytes(),
		)
		.unwrap();
		assert_eq!(saved.snapshot.activity_restricted_guilds, [Id(10), Id(20)]);
		assert_eq!(saved.snapshot.restricted_guilds, [Id(10)]);
		assert_eq!(
			saved.snapshot.activity_joining_restricted_guilds,
			[Id(20), Id(30)]
		);
		assert!(
			fields(&saved.privacy)
				.unwrap()
				.iter()
				.any(|f| f.number == 99)
		);

		let patch2 =
			encode_patch(&saved, &Change::AllowGuildActivityJoining(Id(20), true)).unwrap();
		let mut saved_wire2 = Vec::new();
		message(1, &version, &mut saved_wire2);
		saved_wire2.extend_from_slice(&STANDARD.decode(patch2).unwrap());
		let saved2 = decode_response(
			serde_json::json!({ "settings": STANDARD.encode(&saved_wire2) })
				.to_string()
				.as_bytes(),
		)
		.unwrap();
		assert_eq!(saved2.snapshot.activity_joining_restricted_guilds, [Id(30)]);
	}
}
