//! Guild metadata uses the documented guild route; profile metadata is unofficial.
//! Observed profile schema: https://docs.discord.food/resources/discovery#guild-profile-object
use crate::DecodeError;
use model::{
	Id, Patch,
	server_settings::{ACTIVITY_DISABLED, ACTIVITY_ENABLED, Edit, Settings, Trait},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const MAX_SETTINGS_WIRE: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Guild {
	id: Id,
	system_channel_id: Option<Id>,
	system_channel_flags: u64,
	features: Vec<String>,
	default_message_notifications: u8,
	afk_channel_id: Option<Id>,
	afk_timeout: u32,
	#[serde(default)]
	verification_level: u8,
	#[serde(default)]
	explicit_content_filter: u8,
}
#[derive(Deserialize)]
struct Profile {
	id: Id,
	name: String,
	icon_hash: Option<String>,
	description: Option<String>,
	brand_color_primary: Option<String>,
	traits: Vec<ProfileTrait>,
	online_count: Option<u64>,
	member_count: Option<u64>,
}
#[derive(Deserialize)]
struct ProfileTrait {
	label: String,
	emoji_name: Option<String>,
	emoji_id: Option<Id>,
	emoji_animated: bool,
	position: u8,
}
pub fn decode_settings(
	guild: Id,
	guild_bytes: &[u8],
	profile_bytes: &[u8],
) -> Result<Settings, DecodeError> {
	if guild_bytes.len() > MAX_SETTINGS_WIRE || profile_bytes.len() > MAX_SETTINGS_WIRE {
		return Err(DecodeError);
	}
	let metadata: Guild = crate::decode(guild_bytes)?;
	let mut profile: Profile = crate::decode(profile_bytes)?;
	if metadata.id != guild
		|| profile.id != guild
		|| profile.traits.len() > 5
		|| metadata.features.len() > 256
	{
		return Err(DecodeError);
	}
	profile.traits.sort_by_key(|value| value.position);
	if profile.traits.iter().enumerate().any(|(position, value)| {
		usize::from(value.position) != position || value.emoji_id.is_some() || value.emoji_animated
	}) {
		return Err(DecodeError);
	}
	let banner_color = profile
		.brand_color_primary
		.map(|color| {
			let hex = color.strip_prefix('#').ok_or(DecodeError)?;
			if hex.len() != 6 {
				return Err(DecodeError);
			}
			u32::from_str_radix(hex, 16).map_err(|_| DecodeError)
		})
		.transpose()?;
	let enabled = metadata
		.features
		.iter()
		.any(|value| value == ACTIVITY_ENABLED);
	let disabled = metadata
		.features
		.iter()
		.any(|value| value == ACTIVITY_DISABLED);
	if enabled && disabled {
		return Err(DecodeError);
	}
	let settings = Settings {
		guild,
		name: profile.name,
		icon: profile.icon_hash,
		banner_color,
		traits: profile
			.traits
			.into_iter()
			.map(|value| Trait {
				label: value.label,
				emoji: value.emoji_name,
			})
			.collect(),
		description: profile.description.unwrap_or_default(),
		online_count: profile.online_count,
		member_count: profile.member_count,
		system_channel_id: metadata.system_channel_id,
		system_channel_flags: metadata.system_channel_flags,
		activity_feed: if enabled {
			Some(true)
		} else if disabled {
			Some(false)
		} else {
			None
		},
		default_message_notifications: metadata.default_message_notifications,
		afk_channel_id: metadata.afk_channel_id,
		afk_timeout: metadata.afk_timeout,
		verification_level: metadata.verification_level,
		explicit_content_filter: metadata.explicit_content_filter,
		features: metadata.features,
	};
	if !settings.valid() {
		return Err(DecodeError);
	}
	Ok(settings)
}

/// Both bodies are partial. Unknown guild flags and features come from a fresh GET.
pub fn encode_edit(edit: &Edit, latest: &Settings) -> Result<(Value, Value), DecodeError> {
	if !edit.valid() || !latest.valid() || !edit.keeps_community_requirements(latest) {
		return Err(DecodeError);
	}
	let mut profile = Map::new();
	let mut guild = Map::new();
	if let Some(name) = &edit.name {
		profile.insert("name".into(), json!(name));
	}
	match &edit.icon {
		Patch::Null => {
			profile.insert("icon".into(), Value::Null);
		}
		Patch::Value(uri) => {
			if !crate::group_actions::valid_icon_data_uri(uri) {
				return Err(DecodeError);
			}
			profile.insert("icon".into(), json!(uri));
		}
		Patch::Absent => {}
	}
	if let Some(color) = edit.banner_color {
		profile.insert("brand_color_primary".into(), json!(format!("#{color:06x}")));
	}
	if let Some(description) = &edit.description {
		profile.insert("description".into(), json!(description));
	}
	if let Some(traits) = &edit.traits {
		profile.insert("traits".into(), Value::Array(traits.iter().enumerate().map(|(position, value)| json!({"label":value.label,"emoji_name":value.emoji,"emoji_id":null,"emoji_animated":false,"position":position})).collect()));
	}
	insert_id(&mut guild, "system_channel_id", &edit.system_channel_id);
	insert_id(&mut guild, "afk_channel_id", &edit.afk_channel_id);
	if let Some(value) = edit.system_channel_flags {
		let mask = model::server_settings::SYSTEM_MESSAGE_MASK;
		guild.insert(
			"system_channel_flags".into(),
			json!((latest.system_channel_flags & !mask) | (value & mask)),
		);
	}
	if let Some(value) = edit.default_message_notifications {
		guild.insert("default_message_notifications".into(), json!(value));
	}
	if let Some(value) = edit.afk_timeout {
		guild.insert("afk_timeout".into(), json!(value));
	}
	if let Some(value) = edit.verification_level {
		guild.insert("verification_level".into(), json!(value));
	}
	if let Some(value) = edit.explicit_content_filter {
		guild.insert("explicit_content_filter".into(), json!(value));
	}
	if let Some(value) = edit.activity_feed {
		let mut features: Vec<&str> = latest
			.features
			.iter()
			.map(String::as_str)
			.filter(|value| *value != ACTIVITY_ENABLED && *value != ACTIVITY_DISABLED)
			.collect();
		features.push(if value {
			ACTIVITY_ENABLED
		} else {
			ACTIVITY_DISABLED
		});
		guild.insert("features".into(), json!(features));
	}
	Ok((Value::Object(profile), Value::Object(guild)))
}
fn insert_id(body: &mut Map<String, Value>, key: &str, patch: &Patch<Id>) {
	match patch {
		Patch::Value(id) => {
			body.insert(key.into(), json!(id));
		}
		Patch::Null => {
			body.insert(key.into(), Value::Null);
		}
		Patch::Absent => {}
	}
}
pub fn confirm_guild(bytes: &[u8], guild: Id) -> Result<(), DecodeError> {
	#[derive(Deserialize)]
	struct Identity {
		id: Id,
	}
	let response: Identity = crate::decode(bytes)?;
	if response.id != guild {
		return Err(DecodeError);
	}
	Ok(())
}

/// Decodes Discord's unofficial `GET /guilds/{guild}/profile` payload for server tag cards.
/// Tolerates optional or custom-emoji traits and malformed optional hashes by dropping them.
pub fn decode_guild_tag_profile(
	guild: Id,
	profile_bytes: &[u8],
) -> Result<model::GuildTagProfile, DecodeError> {
	if guild.0 == 0 || profile_bytes.len() > MAX_SETTINGS_WIRE {
		return Err(DecodeError);
	}
	#[derive(Deserialize)]
	struct WireTrait {
		#[serde(default)]
		label: String,
		#[serde(default)]
		emoji_name: Option<String>,
		#[serde(default)]
		position: u8,
	}
	#[derive(Deserialize)]
	struct WireProfile {
		id: Id,
		name: String,
		#[serde(default)]
		icon_hash: Option<String>,
		#[serde(default)]
		custom_banner_hash: Option<String>,
		#[serde(default)]
		description: Option<String>,
		#[serde(default)]
		brand_color_primary: Option<String>,
		#[serde(default)]
		online_count: Option<u64>,
		#[serde(default)]
		member_count: Option<u64>,
		#[serde(default)]
		tag: Option<String>,
		#[serde(default)]
		badge_hash: Option<String>,
		#[serde(default)]
		traits: Vec<WireTrait>,
	}
	let mut wire: WireProfile = crate::decode(profile_bytes)?;
	if wire.id != guild {
		return Err(DecodeError);
	}
	wire.traits.sort_by_key(|t| t.position);
	let brand_color = wire.brand_color_primary.as_deref().and_then(|color| {
		let hex = color.strip_prefix('#')?;
		(hex.len() == 6)
			.then(|| u32::from_str_radix(hex, 16).ok())
			.flatten()
	});
	let name = crate::clamp_utf8_bytes(wire.name.trim(), 200).0;
	let description =
		crate::clamp_utf8_bytes(wire.description.as_deref().unwrap_or_default().trim(), 1024).0;
	let traits: Vec<Trait> = wire
		.traits
		.into_iter()
		.filter_map(|t| {
			let label = crate::clamp_utf8_bytes(t.label.trim(), 64).0;
			if label.is_empty() {
				return None;
			}
			let emoji = t
				.emoji_name
				.map(|e| crate::clamp_utf8_bytes(e.trim(), 32).0)
				.filter(|e| !e.is_empty());
			Some(Trait { label, emoji })
		})
		.take(5)
		.collect();
	let profile = model::GuildTagProfile {
		guild,
		name,
		icon: wire.icon_hash.filter(|h| model::valid_avatar_hash(h)),
		banner: wire
			.custom_banner_hash
			.filter(|h| model::valid_avatar_hash(h)),
		brand_color,
		description,
		member_count: wire.member_count,
		online_count: wire.online_count,
		tag: wire
			.tag
			.map(|t| crate::clamp_utf8_bytes(t.trim(), 32).0)
			.filter(|t| !t.is_empty()),
		badge: wire.badge_hash.filter(|h| model::valid_avatar_hash(h)),
		traits,
	};
	if !profile.valid() {
		return Err(DecodeError);
	}
	Ok(profile)
}

#[cfg(test)]
mod tests {
	use super::*;

	const GUILD: &[u8] = br#"{"id":"10","system_channel_id":null,"system_channel_flags":0,"features":["COMMUNITY"],"default_message_notifications":1,"afk_channel_id":null,"afk_timeout":300,"verification_level":2,"explicit_content_filter":2}"#;
	const PROFILE: &[u8] = br#"{"id":"10","name":"Synthetic","icon_hash":null,"description":null,"brand_color_primary":null,"traits":[],"online_count":1,"member_count":2}"#;

	#[test]
	fn guild_tag_profile_decodes_valid_fields_and_drops_malformed_optionals() {
		let raw = r##"{
			"id":"1369000000000000000",
			"name":"Sleepin",
			"icon_hash":"0123456789abcdef0123456789abcdef",
			"custom_banner_hash":"../bad",
			"brand_color_primary":"#123456",
			"description":"A welcoming place",
			"online_count":67502,
			"member_count":303484,
			"tag":"zz1",
			"badge_hash":"fedcba9876543210fedcba9876543210",
			"traits":[
				{"label":"giveaways","emoji_name":null,"position":1},
				{"label":"friendly","emoji_name":"♡","position":0},
				{"label":"   ","emoji_name":null,"position":2}
			]
		}"##
		.as_bytes();
		let profile = decode_guild_tag_profile(Id(1_369_000_000_000_000_000), raw).unwrap();
		assert_eq!(profile.name, "Sleepin");
		assert!(profile.icon_key().is_some());
		assert!(profile.banner.is_none());
		assert_eq!(profile.brand_color, Some(0x123456));
		assert_eq!(profile.online_count, Some(67_502));
		assert_eq!(profile.member_count, Some(303_484));
		assert_eq!(profile.tag.as_deref(), Some("zz1"));
		assert!(profile.badge_key().is_some());
		assert_eq!(profile.traits.len(), 2);
		assert_eq!(profile.traits[0].label, "friendly");
		assert_eq!(profile.traits[1].label, "giveaways");
		assert_eq!(
			model::snowflake_month_year(Id(1_369_000_000_000_000_000)),
			Some(("May", 2025))
		);
		assert!(decode_guild_tag_profile(Id(99), raw).is_err());
	}

	#[test]
	fn safety_levels_round_trip_and_keep_community_requirements() {
		let settings = decode_settings(Id(10), GUILD, PROFILE).unwrap();
		assert_eq!(settings.verification_level, 2);
		assert_eq!(settings.explicit_content_filter, 2);
		assert!(settings.community());

		let mut draft = settings.clone();
		draft.verification_level = 4;
		let (profile, guild) = encode_edit(&Edit::between(&settings, &draft), &settings).unwrap();
		assert_eq!(profile, json!({}));
		assert_eq!(guild, json!({"verification_level": 4}));

		draft.verification_level = 0;
		assert!(encode_edit(&Edit::between(&settings, &draft), &settings).is_err());
		draft.verification_level = 1;
		draft.explicit_content_filter = 1;
		assert!(encode_edit(&Edit::between(&settings, &draft), &settings).is_err());

		let mut plain = settings.clone();
		plain.features.clear();
		let (_, guild) = encode_edit(&Edit::between(&plain, &draft), &plain).unwrap();
		assert_eq!(
			guild,
			json!({"verification_level": 1, "explicit_content_filter": 1})
		);
		draft.verification_level = 5;
		assert!(!Edit::between(&plain, &draft).valid());
	}
}
