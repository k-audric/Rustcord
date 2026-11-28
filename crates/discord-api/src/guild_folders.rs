use crate::{DiscordApi, Failure};
use discord_protocol::{
	guild_folders::{self, Decoded, MAX_SETTINGS_RESPONSE},
	messaging_permissions,
};
use model::{guild_folders::Settings, messaging_permissions::Snapshot};
use wreq::Method;

fn decode_optional_permissions(bytes: &[u8]) -> Option<Snapshot> {
	messaging_permissions::decode_response(bytes)
		.ok()
		.map(|decoded| decoded.snapshot)
		.filter(Snapshot::valid)
}

impl DiscordApi {
	async fn read_guild_folders(&self) -> Result<(Decoded, Option<Snapshot>), Failure> {
		let bytes = self
			.request_limited(
				Method::GET,
				"/users/@me/settings-proto/1",
				None,
				MAX_SETTINGS_RESPONSE,
			)
			.await?;
		let permissions = decode_optional_permissions(&bytes);
		let decoded = guild_folders::decode_response(&bytes).map_err(|_| {
			Failure::ProtocolAt("Server folder settings are unavailable or unsupported")
		})?;
		Ok((decoded, permissions))
	}

	pub async fn guild_folders(&self) -> Result<(Settings, Option<Snapshot>), Failure> {
		self.read_guild_folders()
			.await
			.map(|(response, permissions)| (response.settings, permissions))
	}

	/// Saves only if Discord still has `base`'s folders. The data version also moves for
	/// status and every other account setting, so it only guards the read-to-write window.
	pub async fn save_guild_folders(
		&self,
		base: Settings,
		settings: Settings,
	) -> Result<(Settings, Option<Snapshot>), Failure> {
		if !settings.valid() {
			return Err(Failure::Protocol);
		}
		let (current, _) = self.read_guild_folders().await?;
		if current.settings.folders != base.folders {
			return Err(Failure::ProtocolAt(
				"Server folders changed elsewhere; refresh folders and try again",
			));
		}
		let patch =
			guild_folders::encode_patch(&current, &settings).map_err(|_| Failure::Protocol)?;
		let bytes = self
			.request_limited(
				Method::PATCH,
				"/users/@me/settings-proto/1",
				Some(
					serde_json::json!({"settings": patch, "required_data_version": current.settings.version}),
				),
				MAX_SETTINGS_RESPONSE,
			)
			.await?;
		let permissions = decode_optional_permissions(&bytes);
		let saved = guild_folders::decode_response(&bytes)
			.map_err(|_| {
				Failure::ProtocolAt(
					"Server folder save was not confirmed; refresh folders before retrying",
				)
			})?
			.settings;
		if saved.folders != settings.folders {
			return Err(Failure::ProtocolAt(
				"Server folder save was not confirmed; refresh folders before retrying",
			));
		}
		Ok((saved, permissions))
	}
}
