use crate::{DiscordApi, Failure};
use discord_protocol::server_invites as wire;
use model::{
	Id,
	server_invites::{Action, Snapshot},
};
use wreq::Method;
impl DiscordApi {
	async fn invite_features(
		&self,
		guild: Id,
		channel_scoped: bool,
	) -> Result<Vec<String>, Failure> {
		let bytes = match self
			.request_limited(
				Method::GET,
				&format!("/guilds/{guild}"),
				None,
				wire::MAX_WIRE,
			)
			.await
		{
			Ok(bytes) => bytes,
			Err(Failure::Forbidden) if channel_scoped => return Ok(Vec::new()),
			Err(failure) => return Err(failure),
		};
		wire::features(&bytes, guild)
			.map_err(|_| Failure::ProtocolAt("Invite settings are unavailable or unsupported"))
	}
	async fn invite_list(&self, guild: Id, channel: Option<Id>) -> Result<Vec<u8>, Failure> {
		let path = match channel {
			Some(channel) => format!("/channels/{channel}/invites"),
			None => format!("/guilds/{guild}/invites"),
		};
		self.request_limited(Method::GET, &path, None, wire::MAX_WIRE)
			.await
	}
	async fn invite_snapshot(&self, guild: Id, channel: Option<Id>) -> Result<Snapshot, Failure> {
		let (features, bytes) = tokio::try_join!(
			self.invite_features(guild, channel.is_some()),
			self.invite_list(guild, channel),
		)?;
		wire::snapshot(&bytes, guild, channel, features).map_err(|_| {
			Failure::ProtocolAt(
				"Server invites exceeded safe bounds or used an unsupported response",
			)
		})
	}
	pub(super) async fn server_invite_action(
		&self,
		guild: Id,
		action: &Action,
	) -> Result<Snapshot, Failure> {
		if guild.0 == 0 || !action.valid() {
			return Err(Failure::Protocol);
		}
		let channel = action.scope();
		match action {
			Action::Load { .. } => self.invite_snapshot(guild, channel).await,
			Action::Revoke { code, .. } => {
				let list_bytes = self.invite_list(guild, channel).await?;
				let latest =
					wire::snapshot(&list_bytes, guild, channel, Vec::new()).map_err(|_| {
						Failure::ProtocolAt(
							"Server invites exceeded safe bounds or used an unsupported response",
						)
					})?;
				if !latest.items.iter().any(|invite| invite.code == *code) {
					let features = self.invite_features(guild, channel.is_some()).await?;
					return wire::snapshot(&list_bytes, guild, channel, features).map_err(|_| {
						Failure::ProtocolAt(
							"Server invites exceeded safe bounds or used an unsupported response",
						)
					});
				}
				let bytes = self
					.request_limited(Method::DELETE, &format!("/invites/{code}"), None, 64 * 1024)
					.await
					.map_err(write_failure)?;
				wire::revoked(&bytes, guild, channel, code).map_err(|_| Failure::Ambiguous)?;
				let page = self
					.invite_snapshot(guild, channel)
					.await
					.map_err(reconcile_failure)?;
				if page.items.iter().any(|invite| invite.code == *code) {
					return Err(Failure::Ambiguous);
				}
				Ok(page)
			}
			Action::SetPaused { paused, .. } => {
				let mut features = self.invite_features(guild, false).await?;
				if features
					.iter()
					.any(|feature| feature == model::server_invites::PAUSED_FEATURE)
					!= *paused
				{
					let body =
						wire::pause_body(features, *paused).map_err(|_| Failure::Protocol)?;
					let bytes = self
						.request_limited(
							Method::PATCH,
							&format!("/guilds/{guild}"),
							Some(body),
							wire::MAX_WIRE,
						)
						.await
						.map_err(write_failure)?;
					let saved = wire::features(&bytes, guild).map_err(|_| Failure::Ambiguous)?;
					if saved
						.iter()
						.any(|feature| feature == model::server_invites::PAUSED_FEATURE)
						!= *paused
					{
						return Err(Failure::Ambiguous);
					}
					features = saved;
				}
				let bytes = self
					.invite_list(guild, channel)
					.await
					.map_err(reconcile_failure)?;
				let page = wire::snapshot(&bytes, guild, channel, features)
					.map_err(|_| Failure::Ambiguous)?;
				if page.paused() != *paused {
					return Err(Failure::Ambiguous);
				}
				Ok(page)
			}
		}
	}
}
fn reconcile_failure(failure: Failure) -> Failure {
	if failure.ends_session() {
		failure
	} else {
		Failure::Ambiguous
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
	use serde_json::json;
	use std::{sync::Arc, time::Duration};
	use tokio::{
		io::{AsyncReadExt, AsyncWriteExt},
		net::TcpListener,
	};
	#[tokio::test]
	async fn invites_http_pause_preserves_features_and_revoke_reconciles_without_retry() {
		tokio::time::timeout(Duration::from_secs(10), async {
			let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
			let mut api = DiscordApi::new(Arc::new(SessionSecret::from_owner_input("SYNTHETIC_INVITES_TOKEN".into()).unwrap())).unwrap();
			api.base = format!("http://{}", listener.local_addr().unwrap());
			let initial = json!({"id":"2","features":["FUTURE_FEATURE","COMMUNITY"]});
			let paused = json!({"id":"2","features":["FUTURE_FEATURE","COMMUNITY","INVITES_DISABLED"]});
			let invite = json!({"code":"synthetic","guild":{"id":"2"},"channel":{"id":"3","name":"chat"},"uses":1});
			let server = tokio::spawn(async move {
				let stages = vec![
					vec![("GET","/guilds/2",200,initial)],
					vec![("PATCH","/guilds/2",200,paused.clone())],
					vec![("GET","/guilds/2/invites",200,json!([invite.clone()]))],
					vec![("GET","/guilds/2/invites",200,json!([invite.clone()]))],
					vec![("DELETE","/invites/synthetic",200,invite.clone())],
					vec![("GET","/guilds/2",200,paused.clone()),("GET","/guilds/2/invites",200,json!([]))],
					vec![("GET","/guilds/2/invites",200,json!([invite.clone()]))],
					vec![("DELETE","/invites/synthetic",500,json!({}))],
					vec![("GET","/guilds/2",403,json!({})),("GET","/channels/3/invites",200,json!([invite]))],
				];
				for mut pending in stages {
					while !pending.is_empty() {
						let (mut stream, _) = listener.accept().await.unwrap(); let mut bytes = Vec::new();
						let end = loop { let mut chunk = [0;4096]; let n=stream.read(&mut chunk).await.unwrap(); assert!(n>0); bytes.extend_from_slice(&chunk[..n]); assert!(bytes.len()<=16384); if let Some(end)=bytes.windows(4).position(|part|part==b"\r\n\r\n") {break end+4;} };
						let headers = std::str::from_utf8(&bytes[..end]).unwrap();
						let line = headers.lines().next().unwrap();
						let idx = pending.iter().position(|(m,p,..)| line.starts_with(&format!("{m} {p} HTTP/1.1"))).unwrap_or_else(|| panic!("unexpected request: {line}"));
						let (method, _path, status, response) = pending.remove(idx);
						let length=headers.lines().find_map(|line| { let (name,value)=line.split_once(':')?; name.eq_ignore_ascii_case("content-length").then(||value.trim().parse::<usize>().unwrap()) }).unwrap_or(0); assert!(length<=4096);
						while bytes.len()<end+length { let mut chunk=[0;4096];let n=stream.read(&mut chunk).await.unwrap();assert!(n>0);bytes.extend_from_slice(&chunk[..n]); }
						if method=="PATCH" { assert_eq!(serde_json::from_slice::<serde_json::Value>(&bytes[end..end+length]).unwrap(),json!({"features":["FUTURE_FEATURE","COMMUNITY","INVITES_DISABLED"]})); } else {assert_eq!(length,0);}
						let body=response.to_string();stream.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
					}
				}
				assert!(tokio::time::timeout(Duration::from_millis(80),listener.accept()).await.is_err());
			});
			let paused = api.server_invite_action(Id(2), &Action::SetPaused { channel: None, paused:true }).await.unwrap(); assert!(paused.paused()); assert_eq!(paused.items.len(),1);
			let revoked = api.server_invite_action(Id(2), &Action::Revoke { channel: None, code:"synthetic".into() }).await.unwrap(); assert!(revoked.items.is_empty());
			assert!(matches!(api.server_invite_action(Id(2), &Action::Revoke { channel: None, code:"synthetic".into() }).await,Err(Failure::Ambiguous)));
			let scoped = api.server_invite_action(Id(2), &Action::Load { channel: Some(Id(3)) }).await.unwrap();
			assert_eq!(scoped.channel, Some(Id(3)));
			assert_eq!(scoped.items.len(), 1);
			server.await.unwrap();
		}).await.unwrap();
	}
}
