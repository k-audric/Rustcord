//! On-demand Gateway member queries; never requests a complete guild directory.
use client_core::{
	Event,
	auth::Failure,
	member_search::{LIMIT, MAX_BYTES, Request, SLOTS},
};
use discord_protocol::{MemberDto, MemberItem};
use model::Id;
use serde::Deserialize;
use std::collections::BTreeMap;
use tokio::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message as Frame;

const INTERACTIVE_GAP: Duration = Duration::from_millis(1500);
const BACKGROUND_GAP: Duration = Duration::from_secs(3);
const GUILD_BACKGROUND_COOLDOWN: Duration = Duration::from_secs(5);
const MAX_GUILD_COOLDOWNS: usize = 64;

#[derive(Deserialize)]
struct Chunk {
	guild_id: Id,
	nonce: Option<String>,
	chunk_index: usize,
	chunk_count: usize,
	members: Vec<MemberDto>,
}
pub(super) struct Search {
	pub queued: [Option<Request>; SLOTS],
	active: [Option<(Request, Instant)>; SLOTS],
	next_send: Instant,
	seen: [Option<u64>; SLOTS],
	guild_cooldowns: BTreeMap<Id, Instant>,
}
impl Default for Search {
	fn default() -> Self {
		Self {
			queued: Default::default(),
			active: Default::default(),
			seen: [None; SLOTS],
			next_send: Instant::now(),
			guild_cooldowns: BTreeMap::new(),
		}
	}
}
impl Search {
	pub fn update(&mut self, requests: &[Option<Request>; SLOTS]) {
		for (slot, request) in requests.iter().enumerate() {
			if let Some(request) = request
				&& self.seen[slot] != Some(request.nonce)
			{
				self.seen[slot] = Some(request.nonce);
				self.queued[slot] = Some(request.clone());
			}
		}
	}

	pub fn timeout_deadline(&self) -> Option<Instant> {
		self.active
			.iter()
			.flatten()
			.map(|(_, deadline)| *deadline)
			.min()
	}

	pub fn expire(
		&mut self,
		now: Instant,
		emit: &impl Fn(Event) -> Result<(), Failure>,
	) -> Result<(), Failure> {
		for active in &mut self.active {
			if active
				.as_ref()
				.is_some_and(|(_, deadline)| now >= *deadline)
			{
				let (request, _) = active.take().unwrap();
				emit(Event::MemberSearch {
					request,
					result: Err(Failure::ProtocolAt("Member search timed out; try again")),
				})?;
			}
		}
		Ok(())
	}

	pub fn send_deadline(&self) -> Option<Instant> {
		let mut earliest: Option<Instant> = None;
		for slot in 0..SLOTS {
			let Some(request) = &self.queued[slot] else {
				continue;
			};
			let mut ready_at = self.next_send;
			if slot == 1
				&& let Some(&until) = self.guild_cooldowns.get(&request.guild)
			{
				ready_at = ready_at.max(until);
			}
			earliest = Some(earliest.map_or(ready_at, |min| min.min(ready_at)));
		}
		earliest
	}

	pub fn next_ready_slot(&self, now: Instant) -> Option<usize> {
		if now < self.next_send {
			return None;
		}
		[0usize, 2, 1].into_iter().find(|&slot| {
			let Some(request) = &self.queued[slot] else {
				return false;
			};
			if slot == 1 {
				self.guild_cooldowns
					.get(&request.guild)
					.is_none_or(|&until| now >= until)
			} else {
				true
			}
		})
	}

	pub fn take_packet(&mut self, slot: usize, now: Instant) -> Option<Frame> {
		let request = self.queued.get_mut(slot)?.take()?;
		if !request.valid() {
			return None;
		}
		let mut data = serde_json::json!({"guild_id": request.guild.to_string(), "limit": LIMIT, "nonce": request.nonce.to_string()});
		if !request.users.is_empty() {
			data["user_ids"] = serde_json::json!(
				request
					.users
					.iter()
					.map(ToString::to_string)
					.collect::<Vec<_>>()
			);
		} else if let Ok(id) = request.query.parse::<u64>()
			&& id != 0
		{
			data["user_ids"] = serde_json::json!([id.to_string()]);
		} else {
			data["query"] = serde_json::json!(request.query);
		}
		let guild = request.guild;
		self.active[slot] = Some((request, now + Duration::from_secs(15)));
		if slot == 1 {
			self.next_send = now + BACKGROUND_GAP;
			self.guild_cooldowns.retain(|_, &mut until| until > now);
			if self.guild_cooldowns.len() >= MAX_GUILD_COOLDOWNS
				&& !self.guild_cooldowns.contains_key(&guild)
				&& let Some(&earliest_guild) = self
					.guild_cooldowns
					.iter()
					.min_by_key(|(_, until)| *until)
					.map(|(g, _)| g)
			{
				self.guild_cooldowns.remove(&earliest_guild);
			}
			self.guild_cooldowns
				.insert(guild, now + GUILD_BACKGROUND_COOLDOWN);
		} else {
			self.next_send = now + INTERACTIVE_GAP;
		}
		Some(Frame::Text(
			serde_json::json!({"op":8,"d":data}).to_string().into(),
		))
	}
	pub fn chunk(&mut self, bytes: &[u8]) -> Option<Event> {
		if bytes.len() > 512 * 1024 {
			return None;
		}
		let chunk: Chunk = discord_protocol::decode(bytes).ok()?;
		let slot = self.active.iter().position(|active| {
			active.as_ref().is_some_and(|(request, _)| {
				request.guild == chunk.guild_id
					&& chunk.nonce.as_deref() == Some(request.nonce.to_string().as_str())
			})
		})?;
		let (request, _) = self.active[slot].take()?;
		let result = (|| {
			if chunk.chunk_index != 0 || chunk.chunk_count != 1 || chunk.members.len() > LIMIT {
				return Err(Failure::Protocol);
			}
			let rows: Vec<_> = chunk
				.members
				.into_iter()
				.filter_map(|member| {
					MemberItem::Member {
						presence: model::Patch::Absent,
						member: Box::new(member),
					}
					.into_model()
				})
				.collect();
			if rows.iter().any(|m| !m.valid())
				|| rows.iter().map(model::Member::bytes).sum::<usize>() > MAX_BYTES
			{
				return Err(Failure::Capacity);
			}
			Ok(rows)
		})();
		Some(Event::MemberSearch { request, result })
	}
}

#[cfg(debug_assertions)]
pub fn debug_check(request: Request) -> Event {
	let mut search = Search::default();
	let now = Instant::now();
	search.queued[request.slot] = Some(request.clone());
	search.expire(now, &|_| Ok(())).unwrap();
	let slot = search.next_ready_slot(now).unwrap();
	let frame = search.take_packet(slot, now).unwrap();
	let packet: serde_json::Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
	assert_eq!(packet["op"], 8);
	if request.users.is_empty() {
		assert_eq!(packet["d"]["query"], request.query);
	} else {
		assert_eq!(
			packet["d"]["user_ids"],
			serde_json::json!(
				request
					.users
					.iter()
					.map(ToString::to_string)
					.collect::<Vec<_>>()
			)
		);
		assert!(packet["d"].get("query").is_none());
	}
	assert_eq!(packet["d"]["limit"], 100);
	let mut chunk = serde_json::json!({"guild_id":request.guild.to_string(),"nonce":"wrong","chunk_index":0,"chunk_count":1,"members":[{"user":{"id":"987654321","username":"remote-person"},"nick":"OutsideFirstHundred","roles":[]}]});
	assert!(search.chunk(&serde_json::to_vec(&chunk).unwrap()).is_none());
	chunk["nonce"] = serde_json::json!(request.nonce.to_string());
	let event = search.chunk(&serde_json::to_vec(&chunk).unwrap()).unwrap();
	assert!(
		matches!(&event, Event::MemberSearch { result: Ok(rows), .. } if rows.len() == 1 && rows[0].user.id == Id(987654321))
	);
	assert!(search.chunk(&serde_json::to_vec(&chunk).unwrap()).is_none());
	let later = Instant::now();
	search.next_send = later;
	search.guild_cooldowns.clear();
	search.queued[request.slot] = Some(request.clone());
	let slot = search.next_ready_slot(later).unwrap();
	let _ = search.take_packet(slot, later).unwrap();
	chunk["members"] = serde_json::Value::Array(vec![chunk["members"][0].clone(); LIMIT + 1]);
	assert!(matches!(
		search.chunk(&serde_json::to_vec(&chunk).unwrap()),
		Some(Event::MemberSearch { result: Err(_), .. })
	));
	event
}

#[cfg(test)]
mod tests {
	use super::*;

	fn query_request(guild: u64, slot: usize, nonce: u64, query: &str) -> Request {
		Request {
			guild: Id(guild),
			channel: Id(guild * 10 + 1),
			query: query.into(),
			users: vec![],
			nonce,
			slot,
		}
	}

	fn author_request(guild: u64, nonce: u64, users: Vec<u64>) -> Request {
		Request {
			guild: Id(guild),
			channel: Id(guild * 10 + 1),
			query: String::new(),
			users: users.into_iter().map(Id).collect(),
			nonce,
			slot: 1,
		}
	}

	#[test]
	fn slot_two_interactive_preempts_and_slot_one_respects_guild_cooldown() {
		let start = Instant::now();
		let mut search = Search {
			next_send: start,
			..Default::default()
		};
		let requests = [
			None,
			Some(author_request(1, 10, vec![101, 102])),
			Some(query_request(1, 2, 11, "alice")),
		];
		search.update(&requests);

		assert_eq!(search.next_ready_slot(start), Some(2));
		let frame = search.take_packet(2, start).expect("slot 2 packet");
		let packet: serde_json::Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
		assert_eq!(packet["op"], 8);
		assert_eq!(packet["d"]["query"], "alice");
		assert_eq!(packet["d"]["nonce"], "11");

		assert_eq!(
			search.next_ready_slot(start + Duration::from_millis(1499)),
			None
		);
		let after_interactive = start + Duration::from_millis(1500);
		assert_eq!(search.next_ready_slot(after_interactive), Some(1));
		let _ = search
			.take_packet(1, after_interactive)
			.expect("slot 1 packet");

		let requests = [None, Some(author_request(1, 12, vec![103])), None];
		search.update(&requests);
		let after_bg_gap = after_interactive + Duration::from_secs(3);
		assert_eq!(search.next_ready_slot(after_bg_gap), None);
		assert_eq!(
			search.send_deadline(),
			Some(after_interactive + Duration::from_secs(5))
		);

		let requests = [None, Some(author_request(2, 13, vec![201])), None];
		search.update(&requests);
		assert_eq!(search.next_ready_slot(after_bg_gap), Some(1));
	}
}
