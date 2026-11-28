use crate::{DiscordApi, Failure};
use discord_protocol::{server_admin as members_wire, server_roles as wire};
use model::{
	Id,
	server_roles::{Action, Catalog, Result as Outcome},
};
use serde_json::json;
use wreq::Method;
impl DiscordApi {
	async fn load_guild_catalog(&self, guild: Id) -> Result<Catalog, Failure> {
		let bytes = self
			.request_limited(
				Method::GET,
				&format!("/guilds/{guild}"),
				None,
				members_wire::MAX_WIRE,
			)
			.await?;
		wire::catalog(&bytes, guild)
			.map_err(|_| Failure::ProtocolAt("Role catalog is unavailable or unsupported"))
	}
	async fn load_role_catalog(&self, guild: Id) -> Result<Catalog, Failure> {
		let counts_path = format!("/guilds/{guild}/roles/member-counts");
		let (catalog, counts) = tokio::join!(
			self.load_guild_catalog(guild),
			self.request_limited(Method::GET, &counts_path, None, 64 * 1024),
		);
		let mut catalog = catalog?;
		match counts {
			Ok(bytes) => {
				let _ = wire::counts(&bytes, &mut catalog);
			}
			Err(failure) if failure.ends_session() => return Err(failure),
			Err(_) => {} // Missing counts are unknown, never an invented zero or a scraped directory.
		}
		Ok(catalog)
	}
	pub(super) async fn server_role_action(
		&self,
		guild: Id,
		action: &Action,
	) -> Result<Outcome, Failure> {
		if guild.0 == 0 || !action.valid() {
			return Err(Failure::Protocol);
		}
		match action {
			Action::Members { role, query } => {
				let now = std::time::SystemTime::now()
					.duration_since(std::time::UNIX_EPOCH)
					.map_or(0, |value| value.as_millis().min(i64::MAX as u128) as i64);
				let mut body = members_wire::query(query, now).map_err(|_| Failure::Protocol)?;
				if let Some(role) = role.filter(|role| *role != guild) {
					if body.get("and_query").is_none() {
						body["and_query"] = json!({});
					}
					body["and_query"]["role_ids"] = json!({"and_query":[role]});
				}
				let search_path = format!("/guilds/{guild}/members-search");
				let (bytes, metadata) = tokio::try_join!(
					self.request_limited(
						Method::POST,
						&search_path,
						Some(body),
						members_wire::MAX_WIRE,
					),
					self.admin_metadata(guild),
				)?;
				let page = members_wire::members(&bytes, guild, metadata).map_err(|_| {
					Failure::ProtocolAt("Role member search is unavailable or still indexing")
				})?;
				if role.is_some_and(|role| {
					role != guild
						&& page
							.items
							.iter()
							.any(|member| !member.roles.contains(&role))
				}) {
					return Err(Failure::Protocol);
				}
				Ok(Outcome::Members { role: *role, page })
			}
			Action::Load => Ok(Outcome::Catalog {
				catalog: self.load_role_catalog(guild).await?,
				selected: None,
			}),
			Action::Create(edit) => {
				let body = wire::encode_edit(edit, None).map_err(|_| Failure::Protocol)?;
				let bytes = self
					.request_limited(
						Method::POST,
						&format!("/guilds/{guild}/roles"),
						Some(body),
						64 * 1024,
					)
					.await
					.map_err(write_failure)?;
				let mut created = wire::role(&bytes).map_err(|_| Failure::Ambiguous)?;
				if !wire::matches_edit(edit, &created, true) {
					return Err(Failure::Ambiguous);
				}
				created.member_count = Some(0);
				Ok(Outcome::Role {
					guild,
					selected: Some(created.id),
					role: created,
				})
			}
			Action::Edit { id, edit } => {
				if *id == guild && !edit.only_permissions() {
					return Err(Failure::Forbidden);
				}
				let body = if edit.permissions.is_some() {
					let latest = self.load_guild_catalog(guild).await?;
					let existing = latest
						.items
						.iter()
						.find(|role| role.id == *id)
						.ok_or(Failure::Forbidden)?;
					if existing.managed {
						return Err(Failure::Forbidden);
					}
					wire::encode_edit(edit, Some(existing)).map_err(|_| Failure::Protocol)?
				} else {
					wire::encode_edit(edit, None).map_err(|_| Failure::Protocol)?
				};
				let bytes = self
					.request_limited(
						Method::PATCH,
						&format!("/guilds/{guild}/roles/{id}"),
						Some(body),
						64 * 1024,
					)
					.await
					.map_err(write_failure)?;
				let saved = wire::role(&bytes).map_err(|_| Failure::Ambiguous)?;
				if saved.id != *id || !wire::matches_edit(edit, &saved, false) {
					return Err(Failure::Ambiguous);
				}
				Ok(Outcome::Role {
					guild,
					role: saved,
					selected: Some(*id),
				})
			}
			Action::Delete(id) => {
				if *id == guild {
					return Err(Failure::Forbidden);
				}
				let bytes = self
					.request_limited(
						Method::DELETE,
						&format!("/guilds/{guild}/roles/{id}"),
						None,
						4096,
					)
					.await
					.map_err(write_failure)?;
				if !bytes.is_empty() {
					return Err(Failure::Ambiguous);
				}
				Ok(Outcome::Deleted { guild, id: *id })
			}
			Action::Move { id, position } => {
				if *id == guild {
					return Err(Failure::Forbidden);
				}
				let bytes = self
					.request_limited(
						Method::PATCH,
						&format!("/guilds/{guild}/roles"),
						Some(json!([{"id":id,"position":position}])),
						members_wire::MAX_WIRE,
					)
					.await
					.map_err(write_failure)?;
				let roles = wire::roles(&bytes, guild).map_err(|_| Failure::Ambiguous)?;
				if !roles
					.iter()
					.find(|role| role.id == *id)
					.is_some_and(|role| role.position == *position)
				{
					return Err(Failure::Ambiguous);
				}
				Ok(Outcome::Reordered {
					guild,
					roles,
					selected: *id,
				})
			}
		}
	}
}
fn write_failure(failure: Failure) -> Failure {
	if failure == Failure::Capacity {
		Failure::Ambiguous
	} else {
		failure
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::SessionSecret;
	use std::{sync::Arc, time::Duration};
	use tokio::{
		io::{AsyncReadExt, AsyncWriteExt},
		net::TcpListener,
	};
	#[tokio::test]
	async fn role_edit_http_preserves_fresh_unknown_bits_and_reconciles() {
		tokio::time::timeout(Duration::from_secs(10), async {
			let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
			let mut api = DiscordApi::new(Arc::new(SessionSecret::from_owner_input("SYNTHETIC_ROLE_TOKEN".into()).unwrap())).unwrap();
			api.base = format!("http://{}", listener.local_addr().unwrap());
			let unknown = 1_u128 << 110;
			let role = |id: &str, name: &str, bits: u128, position: i32| json!({"id":id,"name":name,"permissions":bits.to_string(),"position":position,"color":123,"hoist":false,"mentionable":false,"managed":false});
			let before = role("4", "Member", unknown | 1024, 1);
			let after = role("4", "Renamed", unknown | 2048, 1);
			let after_display = role("4", "Renamed Display", unknown | 2048, 1);
			let initial = json!({"id":"2","roles":[role("2","@everyone",0,0),before],"features":[]});
			let server = tokio::spawn(async move {
				for (method, path, expected, status, response) in [
					("GET", "/guilds/2", None, "200 OK", Some(initial)),
					("PATCH", "/guilds/2/roles/4", Some(json!({"name":"Renamed","permissions":(unknown | 2048).to_string()})), "200 OK", Some(after)),
					("PATCH", "/guilds/2/roles/4", Some(json!({"name":"Renamed Display"})), "200 OK", Some(after_display)),
					("DELETE", "/guilds/2/roles/4", None, "204 No Content", None),
				] {
					let (mut stream, _) = listener.accept().await.unwrap();
					let mut bytes = Vec::new();
					let header_end = loop {
						let mut chunk = [0; 4096]; let n = stream.read(&mut chunk).await.unwrap(); assert!(n > 0); bytes.extend_from_slice(&chunk[..n]); assert!(bytes.len() <= 16384);
						if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") { break end + 4; }
					};
					let headers = std::str::from_utf8(&bytes[..header_end]).unwrap();
					assert!(headers.starts_with(&format!("{method} {path} HTTP/1.1\r\n")));
					let length = headers.lines().find_map(|line| { let (name, value) = line.split_once(':')?; name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap()) }).unwrap_or(0);
					assert!(length <= 4096);
					while bytes.len() < header_end + length { let mut chunk = [0;4096]; let n = stream.read(&mut chunk).await.unwrap(); assert!(n > 0); bytes.extend_from_slice(&chunk[..n]); }
					if let Some(expected) = expected { assert_eq!(serde_json::from_slice::<serde_json::Value>(&bytes[header_end..header_end + length]).unwrap(), expected); } else { assert_eq!(length, 0); }
					let body = response.map_or_else(String::new, |v| v.to_string());
					stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
				}
			});
			let result = api.server_role_action(Id(2), &Action::Edit { id: Id(4), edit: model::server_roles::Edit { name: Some("Renamed".into()), permissions: Some(2048), permission_mask: 1024 | 2048, ..Default::default() } }).await.unwrap();
			let Outcome::Role { guild, role: saved, selected } = result else { panic!() };
			assert_eq!(guild, Id(2));
			assert_eq!(selected, Some(Id(4)));
			assert_eq!(saved.permissions, unknown | 2048);
			assert_eq!(saved.member_count, None);
			assert_eq!(saved.colors.primary, 123);

			let display_result = api.server_role_action(Id(2), &Action::Edit { id: Id(4), edit: model::server_roles::Edit { name: Some("Renamed Display".into()), ..Default::default() } }).await.unwrap();
			assert!(matches!(display_result, Outcome::Role { guild: Id(2), selected: Some(Id(4)), .. }));

			let delete_result = api.server_role_action(Id(2), &Action::Delete(Id(4))).await.unwrap();
			assert!(matches!(delete_result, Outcome::Deleted { guild: Id(2), id: Id(4) }));
			server.await.unwrap();
		}).await.unwrap();
	}
}
