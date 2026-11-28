//! Read-only badge catalog enrichment and the account's own badge settings write.
use crate::{DiscordApi, Failure};
use discord_protocol::badges;
use model::{
	Id,
	badges::{BadgeCatalog, BadgeSettings},
};
use std::{
	sync::Arc,
	time::{Duration, Instant},
};
use wreq::Method;

const BADGE_CACHE_ENTRIES: usize = 64;
const BADGE_CACHE_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(crate) struct BadgeCache {
	entries: Vec<((Id, bool), Instant, Arc<BadgeCatalog>)>,
}
impl BadgeCache {
	fn get(&mut self, user: Id, own: bool, now: Instant) -> Option<BadgeCatalog> {
		self.entries
			.retain(|(_, fetched, _)| now.saturating_duration_since(*fetched) < BADGE_CACHE_TTL);
		let index = self
			.entries
			.iter()
			.position(|(key, _, _)| *key == (user, own))?;
		let entry = self.entries.remove(index);
		let catalog = entry.2.as_ref().clone();
		self.entries.push(entry);
		Some(catalog)
	}
	fn insert(&mut self, user: Id, own: bool, catalog: Arc<BadgeCatalog>, now: Instant) {
		self.entries.retain(|(key, fetched, _)| {
			*key != (user, own) && now.saturating_duration_since(*fetched) < BADGE_CACHE_TTL
		});
		while self.entries.len() >= BADGE_CACHE_ENTRIES {
			self.entries.remove(0);
		}
		self.entries.push(((user, own), now, catalog));
	}
	fn invalidate_own(&mut self) {
		self.entries.retain(|((_, own), _, _)| !*own);
	}
}

impl DiscordApi {
	pub(super) fn peek_cached_badge_catalog(&self, user: Id, own: bool) -> Option<BadgeCatalog> {
		self.badge_cache
			.lock()
			.ok()
			.and_then(|mut cache| cache.get(user, own, Instant::now()))
	}

	/// Optional catalog beside a profile. Failures other than a lost session leave the
	/// profile with its own badge list.
	pub(super) async fn load_badge_catalog(
		&self,
		user: Id,
		own: bool,
	) -> Result<Option<BadgeCatalog>, Failure> {
		if let Some(cached) = self.peek_cached_badge_catalog(user, own) {
			return Ok(Some(cached));
		}
		match self
			.request_limited(
				Method::GET,
				&catalog_path(user, own),
				None,
				badges::MAX_CATALOG_WIRE,
			)
			.await
		{
			Ok(bytes) => {
				let catalog = badges::decode_catalog(&bytes).ok();
				if let Some(catalog) = &catalog
					&& let Ok(mut cache) = self.badge_cache.lock()
				{
					cache.insert(user, own, Arc::new(catalog.clone()), Instant::now());
				}
				Ok(catalog)
			}
			// An oversized optional response must not discard the already loaded profile.
			Err(Failure::Capacity) => Ok(None),
			Err(failure) if failure.ends_session() => Err(failure),
			Err(_) => Ok(None),
		}
	}

	/// One explicitly requested write, without retries.
	pub(super) async fn save_badge_settings(
		&self,
		settings: BadgeSettings,
	) -> Result<BadgeSettings, Failure> {
		let body = badges::encode_settings(&settings).map_err(|_| Failure::Protocol)?;
		self.request_limited(
			Method::PATCH,
			"/users/@me/badges/settings",
			Some(body),
			64 * 1024,
		)
		.await?;
		if let Ok(mut cache) = self.badge_cache.lock() {
			cache.invalidate_own();
		}
		Ok(settings)
	}
}

/// The official client reads the account's own catalog through `@me`.
fn catalog_path(user: Id, own: bool) -> String {
	if own {
		"/users/@me/badges".into()
	} else {
		format!("/users/{user}/badges")
	}
}
