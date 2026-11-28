//! Unofficial account command indexes; JSON schemas become bounded typed commands.
//! Reference: discord.py-self http.py application_command_index and commands.py.
use crate::{DecodeError, permissions::List};
use model::{
	Id,
	application_commands::{
		Choice, Command, CommandPermissions, MAX_CATALOG_BYTES, MAX_COMMANDS,
		MAX_PERMISSION_OVERWRITES, Value, valid_catalog,
	},
};
use serde::{
	Deserialize, Deserializer,
	de::{MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Bits(#[serde(deserialize_with = "crate::permissions::bits")] u128);

#[derive(Default, Deserialize)]
struct Permissions {
	#[serde(default)]
	user: Option<bool>,
	#[serde(default, deserialize_with = "permission_map")]
	roles: BTreeMap<Id, bool>,
	#[serde(default, deserialize_with = "permission_map")]
	channels: BTreeMap<Id, bool>,
}
impl Permissions {
	fn checked(self) -> Result<CommandPermissions, DecodeError> {
		let permissions = CommandPermissions {
			user: self.user,
			roles: self.roles,
			channels: self.channels,
		};
		permissions
			.valid()
			.then_some(permissions)
			.ok_or(DecodeError)
	}
}
fn permission_map<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<Id, bool>, D::Error> {
	struct PermissionMap;
	impl<'de> Visitor<'de> for PermissionMap {
		type Value = BTreeMap<Id, bool>;
		fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
			f.write_str("bounded command permission overrides")
		}
		fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
			let mut permissions = BTreeMap::new();
			while let Some((id, allowed)) = map.next_entry()? {
				if permissions.len() == MAX_PERMISSION_OVERWRITES
					|| permissions.insert(id, allowed).is_some()
				{
					return Err(serde::de::Error::custom(
						"Invalid command permission overrides",
					));
				}
			}
			Ok(permissions)
		}
	}
	d.deserialize_map(PermissionMap)
}

#[derive(Deserialize)]
struct Application {
	id: Id,
	name: String,
	#[serde(default)]
	icon: Option<String>,
	#[serde(default)]
	permissions: Option<Permissions>,
}
#[derive(Deserialize)]
struct Index {
	application_commands: List<Box<RawValue>, MAX_COMMANDS>,
	#[serde(default)]
	applications: Option<List<Application, MAX_COMMANDS>>,
}
#[derive(Deserialize)]
struct Header {
	#[serde(rename = "type")]
	kind: u8,
	#[serde(default)]
	guild_id: Option<Id>,
	#[serde(default)]
	contexts: Option<List<u8, 3>>,
	#[serde(default)]
	dm_permission: Option<bool>,
	#[serde(default)]
	nsfw: bool,
	#[serde(default)]
	default_member_permissions: Option<Bits>,
	#[serde(default)]
	permissions: Option<Permissions>,
}

pub fn decode(bytes: &[u8], guild: Option<Id>) -> Result<Vec<Command>, DecodeError> {
	let index: Index = crate::decode(bytes)?;
	let mut applications = BTreeMap::new();
	let mut application_bytes = 0;
	for application in index.applications.unwrap_or_default().0 {
		let permissions = application.permissions.unwrap_or_default().checked()?;
		application_bytes += application.name.capacity()
			+ application.icon.as_ref().map_or(0, String::capacity)
			+ permissions.bytes()
			+ 512;
		if application.name.is_empty()
			|| application.name.chars().count() > 100
			|| application_bytes > MAX_CATALOG_BYTES
			|| applications
				.insert(
					application.id,
					(
						application.name,
						application
							.icon
							.filter(|hash| model::valid_avatar_hash(hash)),
						permissions,
					),
				)
				.is_some()
		{
			return Err(DecodeError);
		}
	}
	let mut commands = Vec::new();
	let mut command_bytes = 0;
	for raw in index.application_commands.0 {
		let header: Header = serde_json::from_str(raw.get()).map_err(|_| DecodeError)?;
		// Account/channel age eligibility is not represented by this client yet.
		if !matches!(header.kind, 1..=3)
			|| header.nsfw
			|| header.guild_id.is_some_and(|id| Some(id) != guild)
			|| header
				.contexts
				.as_ref()
				.is_some_and(|contexts| !contexts.0.contains(&u8::from(guild.is_none())))
			|| (guild.is_none() && header.dm_permission == Some(false))
		{
			continue;
		}
		let mut command: Command = match serde_json::from_str(raw.get()) {
			Ok(command) => command,
			Err(_) if header.kind != 1 => continue,
			Err(_) => return Err(DecodeError),
		};
		command.default_member_permissions = header.default_member_permissions.map(|bits| bits.0);
		command.permissions = match header.permissions.unwrap_or_default().checked() {
			Ok(permissions) => permissions,
			Err(_) if header.kind != 1 => continue,
			Err(_) => return Err(DecodeError),
		};
		if let Some((name, icon, permissions)) = applications.get(&command.application_id) {
			command.application_name = name.clone();
			command.application_icon = icon.clone();
			command.application_permissions = permissions.clone();
		} else {
			command.application_name = command.application_id.to_string();
		}
		if header.kind != 1 && !command.valid() {
			continue;
		}
		command_bytes += command.bytes();
		if command_bytes > MAX_CATALOG_BYTES {
			return Err(DecodeError);
		}
		commands.push(command);
	}
	if !valid_catalog(&commands) {
		return Err(DecodeError);
	}
	commands.shrink_to_fit();
	Ok(commands)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AutocompleteNonce {
	Text(String),
	Number(u64),
}

#[derive(Deserialize)]
struct AutocompleteResponse {
	nonce: Option<AutocompleteNonce>,
	#[serde(default)]
	choices: Vec<Choice>,
}

pub fn decode_autocomplete_choices(bytes: &[u8]) -> Result<(String, Vec<Choice>), DecodeError> {
	if bytes.len() > 256 * 1024 {
		return Err(DecodeError);
	}
	let response: AutocompleteResponse = crate::decode(bytes)?;
	let nonce = match response.nonce {
		Some(AutocompleteNonce::Text(s)) => s,
		Some(AutocompleteNonce::Number(n)) => n.to_string(),
		None => return Err(DecodeError),
	};
	if nonce.is_empty() || nonce.len() > 64 || nonce.chars().any(char::is_control) {
		return Err(DecodeError);
	}
	let choices: Vec<Choice> = response
		.choices
		.into_iter()
		.filter(|c| {
			!c.name.is_empty()
				&& c.name.len() <= 400
				&& c.name.chars().count() <= 100
				&& !c.name.chars().any(char::is_control)
				&& match &c.value {
					Value::String(s) => s.len() <= 400 && s.chars().count() <= 100,
					Value::Integer(_) => true,
					Value::Number(n) => n.is_finite(),
					Value::Boolean(_) => false,
				}
		})
		.take(25)
		.collect();
	Ok((nonce, choices))
}
