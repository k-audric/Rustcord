//! Bounded, session-only composer and visible-author member lookups.
use crate::{Command, State, auth::Failure};
use model::{Id, Member};

pub const SLOTS: usize = 3;
pub const LIMIT: usize = 100;
pub const MAX_BYTES: usize = 128 * 1024;
const MAX_QUERIED: usize = 256;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
	pub guild: Id,
	pub channel: Id,
	pub query: String,
	pub users: Vec<Id>,
	pub nonce: u64,
	pub slot: usize,
}
impl Request {
	pub fn valid(&self) -> bool {
		self.guild.0 != 0
			&& self.channel.0 != 0
			&& match self.slot {
				0 | 2 => {
					self.users.is_empty()
						&& !self.query.is_empty()
						&& self.query.len() <= 256
						&& self.query.chars().count() <= 64
						&& !self.query.chars().any(char::is_control)
				}
				1 => {
					self.query.is_empty()
						&& !self.users.is_empty()
						&& self.users.len() <= LIMIT
						&& self.users.iter().all(|id| id.0 != 0)
						&& self.users.windows(2).all(|ids| ids[0] < ids[1])
				}
				_ => false,
			}
	}
}
#[derive(Default)]
pub struct View {
	pub request: Option<Request>,
	pub rows: Vec<Member>,
	pub finished: bool,
	pub error: Option<&'static str>,
	queried: Vec<Id>,
}
impl State {
	pub fn search_members(&mut self, channel: Id, query: &str, slot: usize) -> Option<Command> {
		let guild = self.channel(channel)?.guild?;
		if !matches!(slot, 0 | 2)
			|| !self.gateway_connected
			|| !self.can_view(channel)
			|| self.selected != Some(channel)
		{
			return None;
		}
		self.member_search_nonce = self.member_search_nonce.wrapping_add(1);
		let request = Request {
			guild,
			channel,
			query: query.to_owned(),
			users: vec![],
			nonce: self.member_search_nonce,
			slot,
		};
		if !request.valid() {
			return None;
		}
		self.member_search[slot] = View {
			request: Some(request.clone()),
			..Default::default()
		};
		Some(Command::MemberSearch(request))
	}
	pub fn request_author_members(&mut self, users: &[Id]) -> Option<Command> {
		let channel = self.selected?;
		let guild = self.channel(channel)?.guild?;
		if self.demo || !self.gateway_connected || !self.can_view(channel) {
			return None;
		}
		let view = &self.member_search[1];
		let same_scope = view
			.request
			.as_ref()
			.is_some_and(|request| request.channel == channel && request.guild == guild);
		if same_scope && !view.finished {
			return None;
		}
		let already_queried_len = if same_scope { view.queried.len() } else { 0 };
		let remaining = MAX_QUERIED.saturating_sub(already_queried_len);
		if remaining == 0 {
			return None;
		}
		let mut next_users: Vec<_> = users
			.iter()
			.copied()
			.filter(|id| {
				id.0 != 0
					&& (!same_scope
						|| (!view.queried.contains(id)
							&& view
								.request
								.as_ref()
								.is_none_or(|request| !request.users.contains(id))))
			})
			.collect();
		next_users.sort_unstable();
		next_users.dedup();
		next_users.truncate(LIMIT.min(remaining));
		if next_users.is_empty() {
			return None;
		}
		self.member_search_nonce = self.member_search_nonce.wrapping_add(1);
		let request = Request {
			guild,
			channel,
			query: String::new(),
			users: next_users.clone(),
			nonce: self.member_search_nonce,
			slot: 1,
		};
		let (rows, mut queried) = if same_scope {
			(
				std::mem::take(&mut self.member_search[1].rows),
				std::mem::take(&mut self.member_search[1].queried),
			)
		} else {
			(vec![], vec![])
		};
		queried.extend(next_users);
		self.member_search[1] = View {
			rows,
			queried,
			request: Some(request.clone()),
			..Default::default()
		};
		Some(Command::MemberSearch(request))
	}
	pub(crate) fn searched_members(
		&mut self,
		request: Request,
		result: Result<Vec<Member>, Failure>,
	) {
		if !request.valid()
			|| self.selected != Some(request.channel)
			|| !self.gateway_connected
			|| !self.can_view(request.channel)
			|| self.channel(request.channel).and_then(|c| c.guild) != Some(request.guild)
			|| self.member_search[request.slot].request.as_ref() != Some(&request)
		{
			return;
		}
		self.member_search[request.slot].finished = true;
		match result {
			Ok(rows)
				if rows.len() <= LIMIT
					&& rows.iter().all(Member::valid)
					&& (request.users.is_empty()
						|| rows
							.iter()
							.all(|member| request.users.contains(&member.user.id)))
					&& rows.iter().map(Member::bytes).sum::<usize>() <= MAX_BYTES =>
			{
				if request.slot == 1 {
					// Record missing/departed users as known-absent so repeated frames never re-query them.
					for &user_id in &request.users {
						self.guild_nicknames.record(request.guild, user_id, None);
					}
				}
				for member in &rows {
					self.guild_nicknames.record(
						request.guild,
						member.user.id,
						member.nick.as_deref(),
					);
				}
				if request.slot == 1 {
					for member in &rows {
						self.timeline.apply_author_membership(
							member.user.id,
							&member.roles,
							member.nick.as_deref(),
						);
					}
					let stored = &mut self.member_search[1].rows;
					for member in rows {
						if let Some(existing) =
							stored.iter_mut().find(|m| m.user.id == member.user.id)
						{
							*existing = member;
						} else {
							stored.push(member);
						}
					}
					let mut total_bytes: usize = stored.iter().map(Member::bytes).sum();
					while stored.len() > LIMIT || total_bytes > MAX_BYTES {
						let removed = stored.remove(0);
						total_bytes = total_bytes.saturating_sub(removed.bytes());
					}
				} else {
					self.member_search[request.slot].rows = rows;
				}
			}
			Ok(_) => {
				self.member_search[request.slot].error =
					Some("Member search exceeded its safety limit");
			}
			Err(error) => self.member_search[request.slot].error = Some(error.label()),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::Envelope;

	fn sample_member(id: u64, nick: Option<&str>) -> Member {
		Member {
			user: model::User {
				id: Id(id),
				name: format!("User {id}"),
				kind: model::AccountKind::Human,
				webhook: false,
				avatar: None,
				discriminator: 0,
				primary_guild: None,
				cosmetics: None,
			},
			roles: vec![],
			nick: nick.map(str::to_owned),
			status: None,
			custom_status: None,
			clients: model::ClientPlatforms::default(),
			activities: vec![],
		}
	}

	#[test]
	fn author_member_lookups_record_missing_and_respect_per_channel_budget() {
		let mut state = State {
			gateway_connected: true,
			user: Some(model::User {
				id: Id(1),
				name: "Owner".into(),
				kind: model::AccountKind::Human,
				webhook: false,
				avatar: None,
				discriminator: 0,
				primary_guild: None,
				cosmetics: None,
			}),
			..Default::default()
		};
		let channel = Id(20);
		let guild = Id(10);
		state.guilds.push(model::Guild {
			default_message_notifications: None,
			id: guild,
			name: "Synthetic".into(),
			icon: None,
			banner: None,
			emojis: None,
			stickers: None,
		});
		state.channels.push(model::Channel {
			user_limit: None,
			slowmode: 0,
			id: channel,
			guild: Some(guild),
			kind: 0,
			recipients: vec![],
			name: "general".into(),
			parent_id: None,
			position: 0,
			last_message: None,
			icon: None,
			member_list_id: None,
			tags: None,
			message_count: None,
		});
		state.selected = Some(channel);
		crate::tests::grant_permissions(&mut state);

		let Some(Command::MemberSearch(req1)) = state.request_author_members(&[Id(10), Id(11)])
		else {
			panic!("first author lookup should fire");
		};
		assert_eq!(req1.users, vec![Id(10), Id(11)]);
		state.apply(Envelope {
			generation: state.generation,
			event: crate::Event::MemberSearch {
				request: req1,
				result: Ok(vec![sample_member(10, Some("NickTen"))]),
			},
		});
		assert_eq!(
			state.guild_member_nick_state(guild, Id(10)),
			Some(Some("NickTen"))
		);
		assert_eq!(state.guild_member_nick_state(guild, Id(11)), Some(None));
		assert!(state.request_author_members(&[Id(10), Id(11)]).is_none());

		let Some(Command::MemberSearch(req2)) =
			state.request_author_members(&[Id(10), Id(11), Id(12)])
		else {
			panic!("new user should still trigger lookup");
		};
		assert_eq!(req2.users, vec![Id(12)]);
		state.apply(Envelope {
			generation: state.generation,
			event: crate::Event::MemberSearch {
				request: req2,
				result: Ok(vec![sample_member(12, None)]),
			},
		});
		assert_eq!(state.member_search[1].rows.len(), 2);

		for batch_start in [100u64, 200u64, 300u64] {
			let ids: Vec<_> = (batch_start..batch_start + 100).map(Id).collect();
			if let Some(Command::MemberSearch(req)) = state.request_author_members(&ids) {
				state.apply(Envelope {
					generation: state.generation,
					event: crate::Event::MemberSearch {
						request: req,
						result: Ok(vec![]),
					},
				});
			}
		}
		assert!(
			state
				.request_author_members(&(500u64..520).map(Id).collect::<Vec<_>>())
				.is_none(),
			"queries past MAX_QUERIED in one channel must stop"
		);
	}
}
