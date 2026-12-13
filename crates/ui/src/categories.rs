use crate::channel_marks::{self, Emphasis};
use crate::design::LazyHover;
use crate::shortcuts::{Heading, Roster, Scope, ShortcutView};
use crate::{MessagingUi, design};
use client_core::State;
use egui::RichText;
use model::{Channel, Id, Shortcut};
use std::collections::{BTreeMap, BTreeSet};

/// Voice and stage channels keep a separate position list, drawn below other channels.
pub(super) fn voice_lane(kind: u8) -> bool {
	matches!(kind, 2 | 13)
}

fn sidebar_rank(channel: &Channel) -> (bool, i32, Id) {
	(voice_lane(channel.kind), channel.position, channel.id)
}

/// Where a channel row came from. A mirrored guild channel differs from its tree copy by slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
	Tree,
	Roster(Shortcut),
	/// A pending message request in the home list's collapsible requests section.
	Request,
}

enum Row<'a> {
	Heading(Heading),
	Requests(usize, bool),
	Category(&'a Channel, usize),
	Channel(&'a Channel, Slot, bool),
	Participant(&'a client_core::voice::RosterEntry),
}

#[derive(Clone, Copy)]
enum CachedRow {
	Heading(Heading),
	Requests(usize, bool),
	Category(usize, usize),
	Channel(usize, Slot, bool),
	Participant(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
	generation: u64,
	revision: u64,
	category_activity: u64,
	gateway_connected: bool,
	guild: Option<Id>,
	selected: Option<Id>,
	show_hidden: bool,
	hide_muted: bool,
	relationships: u64,
	requests_collapsed: bool,
	/// Threads leave the list once their archive window passes, without any event.
	minute: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChannelDrag(Id);

const MAX_DRAG_ANIM_ROWS: usize = 256;
const MAX_COMMITTED_ORDER_ROWS: usize = 512;
const DRAG_LIFT_SECS: f32 = 0.12;
const DRAG_SETTLE_SECS: f64 = 0.13;
const MAX_SHIFT_UPDATES: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKey {
	Heading(Heading),
	Requests,
	Category(Id),
	Channel(Id, Slot, bool),
	Participant(Id, Id),
	Placeholder,
}

#[derive(Clone, Copy)]
enum PreviewRow {
	Row(CachedRow),
	Placeholder { kind: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragSlot {
	parent: Option<Id>,
	before: Option<Id>,
	after: Option<Id>,
	collapsed_category: bool,
	placeholder_index: usize,
}

#[derive(Clone, Debug)]
enum DragPhase {
	Dragging,
	Returning {
		started_at: f64,
		from_y: f32,
	},
	Committing {
		started_at: f64,
		from_y: f32,
		release_frame: u64,
		pending_cleared_at: Option<f64>,
		expected_parent: Option<Id>,
		expected_position: i32,
		expected_shifts: Vec<(Id, i32)>,
		committed_order: Vec<RowKey>,
		carried_keys: Vec<RowKey>,
	},
}

#[derive(Clone, Debug)]
struct DragState {
	guild: Id,
	source: Id,
	grab_offset_y: f32,
	last_pointer_y: f32,
	last_time: f64,
	initial_slot: usize,
	current_slot: usize,
	phase: DragPhase,
	row_positions: Vec<(RowKey, f32)>,
}

impl DragState {
	fn settled(&self, now: f64, motion_scale: f32) -> bool {
		match &self.phase {
			DragPhase::Dragging => false,
			DragPhase::Returning { started_at, .. } | DragPhase::Committing { started_at, .. } => {
				motion_scale <= 0.0 || (now - *started_at) >= DRAG_SETTLE_SECS
			}
		}
	}

	fn settle_progress(&self, now: f64, reduced: bool) -> f32 {
		match &self.phase {
			DragPhase::Dragging => 0.0,
			DragPhase::Returning { started_at, .. } | DragPhase::Committing { started_at, .. } => {
				if reduced || DRAG_SETTLE_SECS <= 0.0 {
					1.0
				} else {
					((now - *started_at).max(0.0) / DRAG_SETTLE_SECS).clamp(0.0, 1.0) as f32
				}
			}
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChannelMove {
	parent: Option<Id>,
	position: i32,
	lock_permissions: bool,
	shifts: Vec<(Id, i32)>,
}

struct ChannelUnit {
	channel: Id,
	head: CachedRow,
	carried: Vec<CachedRow>,
}

struct TreeSection {
	category: Option<(Id, CachedRow)>,
	regular: Vec<ChannelUnit>,
	voice: Vec<ChannelUnit>,
}

struct DragPlan {
	prefix_rows: Vec<CachedRow>,
	tree_rows: Vec<CachedRow>,
	source_row: CachedRow,
	source_kind: u8,
	carried: Vec<CachedRow>,
	slots: Vec<DragSlot>,
	initial_slot: usize,
}

fn cached_row_key(state: &State, row: CachedRow) -> RowKey {
	match row {
		CachedRow::Heading(heading) => RowKey::Heading(heading),
		CachedRow::Requests(..) => RowKey::Requests,
		CachedRow::Category(idx, _) => RowKey::Category(state.channels[idx].id),
		CachedRow::Channel(idx, slot, nested) => {
			RowKey::Channel(state.channels[idx].id, slot, nested)
		}
		CachedRow::Participant(idx) => {
			let entry = &state.voice.roster[idx];
			RowKey::Participant(entry.channel, entry.participant.user)
		}
	}
}

fn preview_row_key(state: &State, row: PreviewRow) -> RowKey {
	match row {
		PreviewRow::Row(row) => cached_row_key(state, row),
		PreviewRow::Placeholder { .. } => RowKey::Placeholder,
	}
}

fn cached_row_height(state: &State, row: CachedRow, base_row_height: f32) -> f32 {
	match row {
		CachedRow::Participant(_) => 34.0,
		CachedRow::Channel(idx, _, _) if matches!(state.channels[idx].kind, 2 | 13) => 34.0,
		_ => base_row_height,
	}
}

fn preview_row_height(state: &State, row: PreviewRow, base_row_height: f32) -> f32 {
	match row {
		PreviewRow::Row(row) => cached_row_height(state, row, base_row_height),
		PreviewRow::Placeholder { kind } => {
			if voice_lane(kind) {
				34.0
			} else {
				base_row_height
			}
		}
	}
}

fn prefix_len_for_drag(cache_rows: &[CachedRow]) -> usize {
	cache_rows
		.iter()
		.position(|row| {
			matches!(
				row,
				CachedRow::Category(..) | CachedRow::Channel(_, Slot::Tree, _)
			)
		})
		.unwrap_or(cache_rows.len())
}

fn slot_move(
	state: &State,
	source: &Channel,
	slot: DragSlot,
	is_initial: bool,
) -> Option<ChannelMove> {
	if is_initial || matches!(source.kind, 10..=12) {
		return None;
	}
	if source.kind == 4 {
		let mut categories: Vec<_> = state
			.channels
			.iter()
			.filter(|c| c.guild == source.guild && c.kind == 4)
			.collect();
		categories.sort_unstable_by_key(|c| (c.position, c.id));
		let orig_idx = categories.iter().position(|c| c.id == source.id)?;
		categories.remove(orig_idx);
		let new_idx = if let Some(before_id) = slot.before {
			categories
				.iter()
				.position(|c| c.id == before_id)
				.unwrap_or(categories.len())
		} else if let Some(after_id) = slot.after {
			categories
				.iter()
				.position(|c| c.id == after_id)
				.map_or(categories.len(), |idx| idx + 1)
		} else {
			categories.len()
		};
		if orig_idx == new_idx {
			return None;
		}
		categories.insert(new_idx, source);
		let mut shifts = Vec::new();
		for (idx, cat) in categories.iter().enumerate() {
			let pos = idx as i32;
			if cat.id != source.id && cat.position != pos {
				shifts.push((cat.id, pos));
			}
		}
		return Some(ChannelMove {
			parent: None,
			position: new_idx as i32,
			lock_permissions: false,
			shifts,
		});
	}
	let mut siblings: Vec<_> = state
		.channels
		.iter()
		.filter(|c| {
			c.guild == source.guild
				&& c.parent_id == slot.parent
				&& voice_lane(c.kind) == voice_lane(source.kind)
				&& !matches!(c.kind, 4 | 10..=12)
		})
		.collect();
	siblings.sort_unstable_by_key(|c| sidebar_rank(c));
	let orig_idx = (slot.parent == source.parent_id)
		.then(|| siblings.iter().position(|c| c.id == source.id))
		.flatten();
	if let Some(pos) = siblings.iter().position(|c| c.id == source.id) {
		siblings.remove(pos);
	}
	let new_idx = if let Some(before_id) = slot.before {
		siblings
			.iter()
			.position(|c| c.id == before_id)
			.unwrap_or(siblings.len())
	} else if let Some(after_id) = slot.after {
		siblings
			.iter()
			.position(|c| c.id == after_id)
			.map_or(siblings.len(), |idx| idx + 1)
	} else if slot.collapsed_category {
		0
	} else {
		siblings.len()
	};
	if orig_idx == Some(new_idx) {
		return None;
	}
	siblings.insert(new_idx, source);
	let mut shifts = Vec::new();
	for (idx, c) in siblings.iter().enumerate() {
		let pos = idx as i32;
		if c.id != source.id && c.position != pos {
			shifts.push((c.id, pos));
		}
	}
	Some(ChannelMove {
		parent: slot.parent,
		position: new_idx as i32,
		lock_permissions: source.parent_id != slot.parent && slot.parent.is_some(),
		shifts,
	})
}

fn push_unit_rows(unit: &ChannelUnit, out: &mut Vec<CachedRow>) {
	out.push(unit.head);
	out.extend_from_slice(&unit.carried);
}

fn slot_allowed(state: &State, source: &Channel, slot: DragSlot, is_initial: bool) -> bool {
	if is_initial {
		return true;
	}
	let Some(mv) = slot_move(state, source, slot, false) else {
		return false;
	};
	mv.shifts.len() <= MAX_SHIFT_UPDATES
		&& mv
			.shifts
			.iter()
			.all(|(id, _)| state.can_manage_channel(*id))
}

fn build_drag_plan(
	state: &State,
	cache_rows: &[CachedRow],
	preferences: &model::ChannelPreferences,
	source: &Channel,
) -> Option<DragPlan> {
	if matches!(source.kind, 10..=12) || source.guild.is_none() {
		return None;
	}
	let prefix_len = prefix_len_for_drag(cache_rows);
	let prefix_rows = cache_rows[..prefix_len].to_vec();
	let mut sections = vec![TreeSection {
		category: None,
		regular: Vec::new(),
		voice: Vec::new(),
	}];
	let mut last_unit: Option<(usize, bool, usize)> = None;
	for &row in &cache_rows[prefix_len..] {
		match row {
			CachedRow::Category(cat_idx, _) => {
				let cat_id = state.channels[cat_idx].id;
				sections.push(TreeSection {
					category: Some((cat_id, row)),
					regular: Vec::new(),
					voice: Vec::new(),
				});
				last_unit = None;
			}
			CachedRow::Channel(chan_idx, Slot::Tree, false) => {
				let ch = &state.channels[chan_idx];
				let is_voice = voice_lane(ch.kind);
				let sec_idx = sections.len() - 1;
				let lane = if is_voice {
					&mut sections[sec_idx].voice
				} else {
					&mut sections[sec_idx].regular
				};
				let unit_idx = lane.len();
				lane.push(ChannelUnit {
					channel: ch.id,
					head: row,
					carried: Vec::new(),
				});
				last_unit = Some((sec_idx, is_voice, unit_idx));
			}
			CachedRow::Channel(_, Slot::Tree, true) | CachedRow::Participant(_) => {
				if let Some((sec_idx, is_voice, unit_idx)) = last_unit {
					let lane = if is_voice {
						&mut sections[sec_idx].voice
					} else {
						&mut sections[sec_idx].regular
					};
					lane[unit_idx].carried.push(row);
				}
			}
			_ => {}
		}
	}

	if source.kind == 4 {
		let src_sec_idx = sections
			.iter()
			.position(|sec| sec.category.is_some_and(|(id, _)| id == source.id))?;
		let removed = sections.remove(src_sec_idx);
		let (_, source_row) = removed.category?;
		let mut carried = Vec::new();
		for unit in &removed.regular {
			push_unit_rows(unit, &mut carried);
		}
		for unit in &removed.voice {
			push_unit_rows(unit, &mut carried);
		}
		let rem_cats = &sections[1..];
		let orig_cat_pos = src_sec_idx - 1;
		let mut tree_rows = Vec::new();
		for unit in &sections[0].regular {
			push_unit_rows(unit, &mut tree_rows);
		}
		for unit in &sections[0].voice {
			push_unit_rows(unit, &mut tree_rows);
		}
		let mut slots = Vec::new();
		let mut initial_slot = None;
		for k in 0..=rem_cats.len() {
			let slot = DragSlot {
				parent: None,
				before: rem_cats.get(k).and_then(|s| s.category.map(|(id, _)| id)),
				after: k
					.checked_sub(1)
					.and_then(|j| rem_cats.get(j))
					.and_then(|s| s.category.map(|(id, _)| id)),
				collapsed_category: false,
				placeholder_index: tree_rows.len(),
			};
			let is_initial = k == orig_cat_pos;
			if slot_allowed(state, source, slot, is_initial) {
				if is_initial {
					initial_slot = Some(slots.len());
				}
				slots.push(slot);
			}
			if let Some(sec) = rem_cats.get(k) {
				if let Some((_, cat_row)) = sec.category {
					tree_rows.push(cat_row);
				}
				for unit in &sec.regular {
					push_unit_rows(unit, &mut tree_rows);
				}
				for unit in &sec.voice {
					push_unit_rows(unit, &mut tree_rows);
				}
			}
		}
		let initial_slot = initial_slot?;
		return Some(DragPlan {
			prefix_rows,
			tree_rows,
			source_row,
			source_kind: source.kind,
			carried,
			slots,
			initial_slot,
		});
	}

	let is_voice = voice_lane(source.kind);
	let mut found = None;
	for (sec_idx, sec) in sections.iter_mut().enumerate() {
		let lane = if is_voice {
			&mut sec.voice
		} else {
			&mut sec.regular
		};
		if let Some(pos) = lane.iter().position(|u| u.channel == source.id) {
			let removed = lane.remove(pos);
			found = Some((sec_idx, pos, removed));
			break;
		}
	}
	let (orig_sec_idx, orig_lane_idx, removed) = found?;
	let mut tree_rows = Vec::new();
	let mut slots = Vec::new();
	let mut initial_slot = None;
	for (sec_idx, sec) in sections.iter().enumerate() {
		if let Some((_, cat_row)) = sec.category {
			tree_rows.push(cat_row);
		}
		let manageable = sec
			.category
			.is_none_or(|(cat_id, _)| state.can_manage_channel(cat_id));
		let collapsed_cat = sec
			.category
			.is_some_and(|(cat_id, _)| preferences.category_collapsed(cat_id));
		let parent = sec.category.map(|(cat_id, _)| cat_id);

		if !is_voice && manageable {
			for k in 0..=sec.regular.len() {
				let slot = DragSlot {
					parent,
					before: sec.regular.get(k).map(|u| u.channel),
					after: k
						.checked_sub(1)
						.and_then(|j| sec.regular.get(j))
						.map(|u| u.channel),
					collapsed_category: collapsed_cat,
					placeholder_index: tree_rows.len(),
				};
				let is_initial = sec_idx == orig_sec_idx && k == orig_lane_idx;
				if slot_allowed(state, source, slot, is_initial) {
					if is_initial {
						initial_slot = Some(slots.len());
					}
					slots.push(slot);
				}
				if let Some(unit) = sec.regular.get(k) {
					push_unit_rows(unit, &mut tree_rows);
				}
			}
		} else {
			for unit in &sec.regular {
				push_unit_rows(unit, &mut tree_rows);
			}
		}

		if is_voice && manageable {
			for k in 0..=sec.voice.len() {
				let slot = DragSlot {
					parent,
					before: sec.voice.get(k).map(|u| u.channel),
					after: k
						.checked_sub(1)
						.and_then(|j| sec.voice.get(j))
						.map(|u| u.channel),
					collapsed_category: collapsed_cat,
					placeholder_index: tree_rows.len(),
				};
				let is_initial = sec_idx == orig_sec_idx && k == orig_lane_idx;
				if slot_allowed(state, source, slot, is_initial) {
					if is_initial {
						initial_slot = Some(slots.len());
					}
					slots.push(slot);
				}
				if let Some(unit) = sec.voice.get(k) {
					push_unit_rows(unit, &mut tree_rows);
				}
			}
		} else {
			for unit in &sec.voice {
				push_unit_rows(unit, &mut tree_rows);
			}
		}
	}
	let initial_slot = initial_slot?;
	Some(DragPlan {
		prefix_rows,
		tree_rows,
		source_row: removed.head,
		source_kind: source.kind,
		carried: removed.carried,
		slots,
		initial_slot,
	})
}

fn assemble_preview_rows(
	plan: &DragPlan,
	slot_idx: usize,
	show_settled_source: bool,
) -> Vec<PreviewRow> {
	let insert_at = plan.slots[slot_idx].placeholder_index;
	let inserted = if show_settled_source {
		1 + plan.carried.len()
	} else {
		1
	};
	let mut rows = Vec::with_capacity(plan.prefix_rows.len() + plan.tree_rows.len() + inserted);
	rows.extend(plan.prefix_rows.iter().copied().map(PreviewRow::Row));
	rows.extend(
		plan.tree_rows[..insert_at]
			.iter()
			.copied()
			.map(PreviewRow::Row),
	);
	if show_settled_source {
		rows.push(PreviewRow::Row(plan.source_row));
		rows.extend(plan.carried.iter().copied().map(PreviewRow::Row));
	} else {
		rows.push(PreviewRow::Placeholder {
			kind: plan.source_kind,
		});
	}
	rows.extend(
		plan.tree_rows[insert_at..]
			.iter()
			.copied()
			.map(PreviewRow::Row),
	);
	rows
}

fn step_pivot_in_tree(
	source_kind: u8,
	tree_rows: &[CachedRow],
	tree_cum_y: &[f32],
	from_pos: usize,
	to_pos: usize,
) -> f32 {
	if source_kind != 4
		&& let Some(cat_rel) = tree_rows[from_pos..to_pos]
			.iter()
			.rposition(|row| matches!(row, CachedRow::Category(..)))
	{
		let idx = from_pos + cat_rel;
		let h = tree_cum_y[idx + 1] - tree_cum_y[idx];
		return tree_cum_y[idx] + h * 0.5;
	}
	0.5 * (tree_cum_y[from_pos] + tree_cum_y[to_pos])
}

fn seed_rest_positions(
	state: &State,
	cache_rows: &[CachedRow],
	prefix_total_h: f32,
	prefix_len: usize,
	row_height: f32,
) -> Vec<(RowKey, f32)> {
	let mut out = Vec::with_capacity(
		cache_rows
			.len()
			.saturating_sub(prefix_len)
			.min(MAX_DRAG_ANIM_ROWS),
	);
	let mut y = prefix_total_h;
	for row in &cache_rows[prefix_len..] {
		if out.len() < MAX_DRAG_ANIM_ROWS {
			out.push((cached_row_key(state, *row), y));
		}
		y += cached_row_height(state, *row, row_height);
	}
	out
}

struct CommittedPreview {
	rows: Vec<PreviewRow>,
	prefix_len: usize,
	dest_preview_idx: usize,
	source_row: CachedRow,
	carried: Vec<CachedRow>,
}

fn move_reflected_in_state(
	state: &State,
	source_id: Id,
	expected_parent: Option<Id>,
	expected_position: i32,
	expected_shifts: &[(Id, i32)],
) -> bool {
	let source_ok = state.channel(source_id).is_none_or(|c| {
		c.position == expected_position && (c.kind == 4 || c.parent_id == expected_parent)
	});
	source_ok
		&& expected_shifts
			.iter()
			.all(|(id, pos)| state.channel(*id).is_none_or(|c| c.position == *pos))
}

fn build_committed_preview_rows(
	state: &State,
	cache_rows: &[CachedRow],
	source: &Channel,
	committed_order: &[RowKey],
	carried_keys: &[RowKey],
	show_settled_source: bool,
) -> Option<CommittedPreview> {
	let prefix_len = prefix_len_for_drag(cache_rows);
	let source_key = if source.kind == 4 {
		RowKey::Category(source.id)
	} else {
		RowKey::Channel(source.id, Slot::Tree, false)
	};
	let mut pool: Vec<(RowKey, CachedRow, bool)> = cache_rows
		.iter()
		.map(|&row| (cached_row_key(state, row), row, false))
		.collect();
	let source_row = pool.iter().find(|(k, _, _)| *k == source_key)?.1;
	let mut carried = Vec::with_capacity(carried_keys.len().min(pool.len()));
	for &ck in carried_keys {
		if let Some((_, row, _)) = pool.iter().find(|(k, _, _)| *k == ck) {
			carried.push(*row);
		}
	}
	let take_row = |key: RowKey, pool: &mut [(RowKey, CachedRow, bool)]| -> Option<CachedRow> {
		let entry = pool.iter_mut().find(|(k, _, used)| !*used && *k == key)?;
		entry.2 = true;
		Some(entry.1)
	};

	let mut rows = Vec::with_capacity(cache_rows.len());
	let mut dest_preview_idx = None;
	for &key in committed_order {
		if key == source_key {
			let _ = take_row(source_key, &mut pool);
			dest_preview_idx = Some(rows.len());
			if show_settled_source {
				rows.push(PreviewRow::Row(source_row));
			} else {
				rows.push(PreviewRow::Placeholder { kind: source.kind });
			}
		} else if carried_keys.contains(&key) {
			if let Some(row) = take_row(key, &mut pool)
				&& show_settled_source
			{
				rows.push(PreviewRow::Row(row));
			}
		} else if let Some(row) = take_row(key, &mut pool) {
			rows.push(PreviewRow::Row(row));
		}
	}
	let mut dest_preview_idx = dest_preview_idx?;
	// Keep rows inserted after release (e.g. a voice join) beside their predecessor.
	for i in 0..pool.len() {
		if pool[i].2 {
			continue;
		}
		pool[i].2 = true;
		let row = pool[i].1;
		let insert_pos = (i > 0)
			.then(|| {
				let prev_key = pool[i - 1].0;
				rows.iter()
					.position(
						|r| matches!(r, PreviewRow::Row(cr) if cached_row_key(state, *cr) == prev_key),
					)
					.map(|pos| pos + 1)
			})
			.flatten()
			.unwrap_or(rows.len());
		if insert_pos <= dest_preview_idx {
			dest_preview_idx += 1;
		}
		rows.insert(insert_pos, PreviewRow::Row(row));
	}
	Some(CommittedPreview {
		rows,
		prefix_len,
		dest_preview_idx,
		source_row,
		carried,
	})
}

#[allow(clippy::too_many_arguments)]
fn sync_drag_positions(
	ctx: &egui::Context,
	drag: &mut DragState,
	state: &State,
	preview_rows: &[PreviewRow],
	total_header_rows: usize,
	prefix_len: usize,
	cum_heights: &[f32],
	source_and_carried: Option<(CachedRow, &[CachedRow])>,
	row_height: f32,
	now: f64,
	instant: bool,
) -> bool {
	let dt = (now - drag.last_time).clamp(0.0, 0.05) as f32;
	let factor = if instant {
		1.0
	} else if dt > 0.0 {
		1.0 - (-dt * 24.0).exp()
	} else {
		0.0
	};
	drag.last_time = now;
	let mut animating = false;
	for (row_idx, row) in preview_rows.iter().enumerate().skip(prefix_len) {
		if matches!(row, PreviewRow::Placeholder { .. }) {
			if let Some((source_row, carried)) = source_and_carried {
				let mut y = cum_heights[total_header_rows + row_idx];
				for &carried_row in std::iter::once(&source_row).chain(carried.iter()) {
					let key = cached_row_key(state, carried_row);
					if let Some((_, visual_y)) =
						drag.row_positions.iter_mut().find(|(k, _)| *k == key)
					{
						*visual_y = y;
					} else if drag.row_positions.len() < MAX_DRAG_ANIM_ROWS {
						drag.row_positions.push((key, y));
					}
					y += cached_row_height(state, carried_row, row_height);
				}
			}
			continue;
		}
		let key = preview_row_key(state, *row);
		let target_y = cum_heights[total_header_rows + row_idx];
		if let Some((_, visual_y)) = drag.row_positions.iter_mut().find(|(k, _)| *k == key) {
			if instant || (*visual_y - target_y).abs() <= 0.35 {
				*visual_y = target_y;
			} else if factor > 0.0 {
				*visual_y += (target_y - *visual_y) * factor;
				if (*visual_y - target_y).abs() > 0.25 {
					animating = true;
				} else {
					*visual_y = target_y;
				}
			} else {
				animating = true;
			}
		} else if drag.row_positions.len() < MAX_DRAG_ANIM_ROWS {
			drag.row_positions.push((key, target_y));
		}
	}
	if animating {
		ctx.request_repaint();
	}
	animating
}

struct MentionScroll {
	guild: Option<Id>,
	from_y: f32,
	target_y: f32,
	started_at: f64,
}

#[derive(Clone, Copy)]
struct MentionTarget {
	row_y: f32,
	row_bottom: f32,
	child_offset: f32,
	expand_category: Option<Id>,
}

struct OffViewportMentions {
	above_count: u32,
	above_target: Option<MentionTarget>,
	below_count: u32,
	below_target: Option<MentionTarget>,
}

fn channel_mention_count(state: &State, channel: &Channel) -> u32 {
	if channel.guild.is_some() {
		crate::notifications::row_activity(state, channel, state.can_view(channel.id)).1
	} else if state.dm_muted(channel.id) == Some(true) || state.message_request(channel.id) {
		0
	} else {
		state.mention_count(channel.id)
	}
}

fn mention_pill(
	ui: &mut egui::Ui,
	id: egui::Id,
	x_range: egui::Rangef,
	y: f32,
	count: u32,
	up: bool,
	interactive: bool,
) -> bool {
	let colors = design::palette(ui);
	let label = if count == 1 {
		"1 NEW MENTION".to_owned()
	} else if count > 99 {
		"99+ NEW MENTIONS".to_owned()
	} else {
		format!("{count} NEW MENTIONS")
	};
	let font = egui::FontId::new(11.5, design::semibold_family(ui.ctx()));
	let fill_base = colors.badge_fill();
	let ink = design::contrast_text(fill_base);
	let galley = ui.painter().layout_no_wrap(label.clone(), font, ink);
	let icon_sz = 11.0;
	let gap = 5.0;
	let pad_x = 12.0;
	let height = 24.0;
	let width =
		(pad_x * 2.0 + galley.size().x + gap + icon_sz).min((x_range.span() - 12.0).max(80.0));
	let pill_rect = egui::Rect::from_min_size(
		egui::pos2(x_range.center() - width * 0.5, y),
		egui::vec2(width, height),
	);
	let sense = if interactive {
		egui::Sense::click()
	} else {
		egui::Sense::hover()
	};
	let response = ui.interact(pill_rect, id, sense);
	let hot = interactive && (response.hovered() || response.has_focus());
	let pressed = interactive && response.is_pointer_button_down_on();
	let hover_t =
		ui.ctx()
			.animate_bool_with_time(id.with("hot"), hot, design::motion_time(ui, 0.12));
	let fill = if pressed {
		fill_base.gamma_multiply(0.88)
	} else {
		fill_base.lerp_to_gamma(colors.text_strong, 0.12 * hover_t)
	};
	if hot {
		ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
	}
	let shadow = egui::Shadow {
		offset: [0, 2],
		blur: 8,
		spread: 0,
		color: egui::Color32::from_black_alpha(100),
	};
	ui.painter().add(shadow.as_shape(pill_rect, 12));
	ui.painter().rect(
		pill_rect,
		12,
		fill,
		egui::Stroke::new(1.0, ink.gamma_multiply(0.16)),
		egui::StrokeKind::Inside,
	);
	if response.has_focus() {
		design::paint_focus_ring(ui, pill_rect, 12);
	}
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, interactive, &label));
	let total_w = galley.size().x + gap + icon_sz;
	let start_x = (pill_rect.center().x - total_w * 0.5).max(pill_rect.left() + 8.0);
	let icon_x = start_x + galley.size().x + gap + icon_sz * 0.5;
	let text_clip = pill_rect.shrink2(egui::vec2(6.0, 0.0));
	ui.painter().with_clip_rect(text_clip).galley(
		egui::pos2(start_x, pill_rect.center().y - galley.size().y * 0.5),
		galley,
		ink,
	);
	crate::icons::paint(
		&ui.painter().with_clip_rect(text_clip),
		if up {
			crate::icons::Icon::ArrowUp
		} else {
			crate::icons::Icon::ArrowDown
		},
		egui::Rect::from_center_size(
			egui::pos2(icon_x, pill_rect.center().y),
			egui::Vec2::splat(icon_sz),
		),
		ink,
	);
	interactive && response.clicked()
}

#[derive(Default)]
pub(super) struct Cache {
	key: Option<CacheKey>,
	rows: Vec<CachedRow>,
	/// Listed text conversations in sidebar order, for previous/next channel shortcuts.
	order: Vec<Id>,
	events_height: Option<f32>,
	browse_height: Option<f32>,
	drag: Option<DragState>,
	mention_scroll: Option<MentionScroll>,
}
impl Cache {
	pub(super) fn invalidate(&mut self) {
		self.key = None;
		self.drag = None;
		self.mention_scroll = None;
	}

	/// The listed conversation before or after `from` that passes `wanted`, wrapping around.
	/// From outside the list, the first or last one.
	pub(super) fn step(
		&self,
		from: Option<Id>,
		forward: bool,
		wanted: impl Fn(Id) -> bool,
	) -> Option<Id> {
		let len = self.order.len();
		let start = from.and_then(|id| self.order.iter().position(|current| *current == id));
		(1..=len)
			.map(|offset| match (start, forward) {
				(Some(start), true) => (start + offset) % len,
				(Some(start), false) => (start + len - offset) % len,
				(None, true) => offset - 1,
				(None, false) => len - offset,
			})
			.map(|index| self.order[index])
			.find(|id| Some(*id) != from && wanted(*id))
	}
}

#[cfg(any(test, feature = "demo"))]
fn rows<'a>(
	state: &'a State,
	scope: Scope,
	roster: &Roster<'a>,
	collapsed: &BTreeSet<Id>,
	show_hidden: bool,
	requests_collapsed: bool,
) -> Vec<Row<'a>> {
	rows_at(
		state,
		scope,
		roster,
		collapsed,
		show_hidden,
		requests_collapsed,
		ThreadRules {
			now: now_ms(),
			hide_muted: false,
		},
	)
}

fn now_ms() -> i64 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// Inputs to Discord's thread listing that are not part of the session state.
#[derive(Clone, Copy)]
struct ThreadRules {
	/// Unix milliseconds, for archive windows and timed mutes.
	now: i64,
	hide_muted: bool,
}

fn focused_channel_parent(state: &State) -> Option<Id> {
	state
		.selected
		.and_then(|id| state.channel(id))
		.map(|selected| {
			if matches!(selected.kind, 10..=12) {
				selected.parent_id.unwrap_or(selected.id)
			} else {
				selected.id
			}
		})
}

fn channel_hidden_by_mute(
	state: &State,
	channel: &Channel,
	focus: Option<Id>,
	hide_muted: bool,
) -> bool {
	if !hide_muted || channel.guild.is_none() {
		return false;
	}
	if focus == Some(channel.id)
		|| state.mention_count(channel.id) > 0
		|| state
			.voice
			.active
			.as_ref()
			.is_some_and(|call| call.channel == channel.id)
	{
		return false;
	}
	state.guild_channel_muted(channel.id) == Some(true)
		|| channel
			.parent_id
			.is_some_and(|parent| state.guild_channel_muted(parent) == Some(true))
}

fn rows_at<'a>(
	state: &'a State,
	scope: Scope,
	roster: &Roster<'a>,
	collapsed: &BTreeSet<Id>,
	show_hidden: bool,
	requests_collapsed: bool,
	rules: ThreadRules,
) -> Vec<Row<'a>> {
	let guild = scope.guild();
	let channels = &state.channels;
	let focus = focused_channel_parent(state);
	let mut categories: Vec<_> = channels
		.iter()
		.filter(|c| guild.is_some() && c.guild == guild && c.kind == 4)
		.collect();
	categories.sort_unstable_by_key(|c| (c.position, c.id));
	let category_ids: BTreeSet<_> = categories.iter().map(|c| c.id).collect();
	let mut groups: BTreeMap<Option<Id>, Vec<&Channel>> = BTreeMap::new();
	let admitted_base = |c: &Channel| {
		scope.admits(c, state)
			&& (show_hidden || state.can_view(c.id))
			&& !roster.lifted(c.id)
			&& state.channel_listed(c)
	};
	// Threads appear only beneath their parents, following Discord's relevance rules.
	let mut threads = guild.map_or_else(BTreeMap::new, |guild| {
		state.sidebar_threads(guild, rules.now, rules.hide_muted)
	});
	for list in threads.values_mut() {
		list.retain(|c| admitted_base(c));
	}
	let hidden_by_mute = |c: &Channel| {
		channel_hidden_by_mute(state, c, focus, rules.hide_muted)
			&& !threads
				.get(&c.id)
				.is_some_and(|list| list.iter().any(|t| state.mention_count(t.id) > 0))
	};
	let mut muted_child_categories: BTreeSet<Id> = BTreeSet::new();
	for channel in channels
		.iter()
		.filter(|c| !matches!(c.kind, 10..=12) && admitted_base(c))
	{
		let parent = channel.parent_id.filter(|id| category_ids.contains(id));
		if hidden_by_mute(channel) {
			if let Some(cat_id) = parent {
				muted_child_categories.insert(cat_id);
			}
			continue;
		}
		groups.entry(parent).or_default().push(channel);
	}
	for group in groups.values_mut() {
		if guild.is_some() {
			group.sort_unstable_by_key(|c| sidebar_rank(c));
		} else {
			group.sort_unstable_by_key(|c| std::cmp::Reverse((state.channel_activity(c), c.id)));
		}
	}
	let append = |channel: &'a Channel, slot: Slot, rows: &mut Vec<Row<'a>>| {
		rows.push(Row::Channel(channel, slot, false));
		rows.extend(
			threads
				.get(&channel.id)
				.into_iter()
				.flatten()
				.map(|c| Row::Channel(c, slot, true)),
		);
	};
	let count = |channels: &[&Channel]| {
		channels
			.iter()
			.map(|c| 1 + threads.get(&c.id).map_or(0, Vec::len))
			.sum::<usize>()
	};
	let mut rows = Vec::new();
	if guild.is_none() {
		let mut requests: Vec<_> = channels
			.iter()
			.filter(|c| c.guild.is_none() && state.message_request(c.id))
			.collect();
		if !requests.is_empty() {
			requests.sort_unstable_by_key(|c| std::cmp::Reverse((state.channel_activity(c), c.id)));
			rows.push(Row::Requests(requests.len(), requests_collapsed));
			if !requests_collapsed {
				rows.extend(
					requests
						.into_iter()
						.map(|c| Row::Channel(c, Slot::Request, false)),
				);
			}
		}
	}
	for section in roster.sections() {
		let section_channels: Vec<_> = section
			.channels
			.iter()
			.copied()
			.filter(|channel| !hidden_by_mute(channel))
			.collect();
		if section_channels.is_empty() {
			continue;
		}
		rows.push(Row::Heading(section.heading));
		for channel in section_channels {
			append(channel, Slot::Roster(section.kind), &mut rows);
		}
	}
	let occupied_voice: BTreeSet<Id> = guild
		.map(|g| {
			state
				.voice
				.roster
				.iter()
				.filter(|entry| entry.guild == g)
				.map(|entry| entry.channel)
				.chain(
					state
						.voice
						.active
						.as_ref()
						.filter(|call| {
							state
								.channel(call.channel)
								.is_some_and(|c| c.guild == Some(g))
						})
						.map(|call| call.channel),
				)
				.collect()
		})
		.unwrap_or_default();
	let mut tree = Vec::new();
	for channel in groups.remove(&None).unwrap_or_default() {
		append(channel, Slot::Tree, &mut tree);
	}
	for category in categories {
		let children = groups.remove(&Some(category.id)).unwrap_or_default();
		let muted_out = rules.hide_muted
			&& (state.guild_channel_muted(category.id) == Some(true)
				|| muted_child_categories.contains(&category.id));
		if children.is_empty()
			&& !(state.can_manage_channel(category.id)
				&& state.channel_listed(category)
				&& !muted_out)
		{
			continue;
		}
		tree.push(Row::Category(category, count(&children)));
		let cat_collapsed = collapsed.contains(&category.id);
		for channel in children {
			let stay_visible =
				matches!(channel.kind, 2 | 13) && occupied_voice.contains(&channel.id);
			if !cat_collapsed || stay_visible {
				append(channel, Slot::Tree, &mut tree);
			} else if matches!(channel.kind, 0 | 5 | 15 | 16)
				&& state.can_view(channel.id)
				&& !state.muted_for_guild_rail(channel)
				&& crate::notifications::row_activity(state, channel, true).0
			{
				tree.push(Row::Channel(channel, Slot::Tree, false));
			}
		}
	}
	// Home keeps its heading even with no unpinned DMs: it carries the New Message action.
	if let Some(heading) = scope.remainder_heading() {
		rows.push(Row::Heading(heading));
	}
	rows.extend(tree);
	rows
}

#[allow(clippy::too_many_arguments)]
pub(super) fn row_icon_button(
	ui: &mut egui::Ui,
	id: egui::Id,
	center: egui::Pos2,
	size: f32,
	icon: crate::icons::Icon,
	opacity: f32,
	enabled: bool,
	focusable: bool,
	label: &str,
) -> egui::Response {
	let colors = design::palette(ui);
	let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(size));
	let sense = if !enabled {
		egui::Sense::hover()
	} else if focusable {
		egui::Sense::click()
	} else {
		egui::Sense::CLICK
	};
	let response = ui.interact(rect, id, sense);
	let channel_dragging = egui::DragAndDrop::has_payload_of_type::<ChannelDrag>(ui.ctx());
	let hot = enabled && !channel_dragging && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		id.with("hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if opacity > 0.01 {
		if hover_t > 0.01 {
			ui.painter()
				.rect_filled(rect, 6, colors.hover.gamma_multiply(hover_t * opacity));
		}
		if response.has_focus() {
			ui.painter().rect_stroke(
				rect,
				6,
				egui::Stroke::new(1.5, colors.accent.gamma_multiply(opacity)),
				egui::StrokeKind::Inside,
			);
		}
		let glyph_color = if !enabled {
			colors.muted.gamma_multiply(0.45 * opacity)
		} else {
			colors
				.muted
				.lerp_to_gamma(colors.text_strong, hover_t)
				.gamma_multiply(opacity)
		};
		crate::icons::paint(
			ui.painter(),
			icon,
			egui::Rect::from_center_size(center, egui::Vec2::splat(size * 0.68)),
			glyph_color,
		);
	}
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
	if enabled && !channel_dragging {
		crate::icons::immediate_tooltip(response, label)
	} else {
		response
	}
}

/// Collapsible category chrome. Real categories and shortcut headings share this painter.
#[allow(clippy::too_many_arguments)]
fn category_header(
	ui: &mut egui::Ui,
	id: impl egui::AsIdSalt,
	name: &str,
	// `None` leaves the count out of the tooltip and accessible label.
	count: Option<usize>,
	has_badge: bool,
	collapsed: bool,
	row_height: f32,
	draggable: bool,
	can_create: bool,
	create_enabled: bool,
) -> (egui::Response, bool) {
	let colors = design::palette(ui);
	let (row_id, rect, response) = ui
		.push_id(id, |ui| {
			let (full_rect, _) = ui.allocate_exact_size(
				egui::vec2(ui.available_width(), row_height),
				egui::Sense::hover(),
			);
			let toggle_rect = if can_create {
				full_rect.with_max_x((full_rect.right() - 26.0).max(full_rect.left() + 20.0))
			} else {
				full_rect
			};
			let sense = if draggable {
				egui::Sense::click_and_drag()
			} else {
				egui::Sense::click()
			};
			let row_id = ui.scope_id().with("header");
			let response = ui.interact(toggle_rect, row_id, sense);
			(row_id, full_rect, response)
		})
		.inner;
	let channel_dragging = egui::DragAndDrop::has_payload_of_type::<ChannelDrag>(ui.ctx());
	let hover_t = ui.ctx().animate_bool_with_time(
		row_id.with("cat-hot"),
		!channel_dragging && (response.hovered() || response.has_focus()),
		design::motion_time(ui, 0.12),
	);
	let color = colors.muted.lerp_to_gamma(colors.text_strong, hover_t);
	let mut job = egui::text::LayoutJob::simple_singleline(
		crate::emoji::presentation(name).into_owned(),
		egui::FontId::new(12.5, crate::design::semibold_family(ui.ctx())),
		color,
	);
	let trailing = if can_create {
		38.0
	} else if has_badge {
		52.0
	} else {
		20.0
	};
	let max_label_width = (rect.width() - 8.0 - trailing).max(10.0);
	job.wrap.max_width = max_label_width;
	job.wrap.max_rows = 1;
	job.wrap.break_anywhere = true;
	let label = ui.painter().layout_job(job);
	let label_width = label.size().x;
	let label_rect = egui::Rect::from_min_size(
		egui::pos2(rect.left() + 8.0, rect.bottom() - 6.0 - label.size().y),
		egui::vec2(max_label_width, label.size().y),
	);
	ui.painter()
		.with_clip_rect(label_rect)
		.galley(label_rect.min, label, color);
	let chevron_x = (label_rect.left() + label_width + 9.0).min(
		rect.right()
			- if can_create {
				31.0
			} else if has_badge {
				44.0
			} else {
				8.0
			},
	);
	let open_t = ui.ctx().animate_bool_with_time_and_easing(
		row_id.with("cat-open"),
		!collapsed,
		design::motion_time(ui, if !collapsed { 0.16 } else { 0.12 }),
		egui::emath::easing::cubic_out,
	);
	let angle = egui::lerp(-std::f32::consts::FRAC_PI_2..=0.0, open_t);
	crate::icons::paint_rotated(
		ui.painter(),
		crate::icons::Icon::ChevronDown,
		egui::Rect::from_center_size(
			egui::pos2(chevron_x, label_rect.center().y),
			egui::Vec2::splat(11.0),
		),
		color,
		angle,
	);
	let mut create_clicked = false;
	let mut plus_hot = false;
	if can_create {
		let create_label = crate::i18n::translate("channel-menu-context-create-channel");
		let plus = row_icon_button(
			ui,
			row_id.with("create-channel"),
			egui::pos2(rect.right() - 13.0, label_rect.center().y),
			22.0,
			crate::icons::Icon::Plus,
			1.0,
			create_enabled,
			true,
			&create_label,
		);
		plus_hot = plus.hovered()
			|| plus.has_focus()
			|| plus.clicked()
			|| plus.is_pointer_button_down_on();
		create_clicked = plus.clicked() && create_enabled;
	}
	let counted = |separator: &str| {
		count.map_or_else(String::new, |count| {
			format!(
				"{separator}{count} {}",
				crate::i18n::translate("categories-category-header-channels")
			)
		})
	};
	let response = if !plus_hot && !channel_dragging {
		response.on_hover_text_with(|| {
			format!(
				"{name} {}{} · {}",
				crate::i18n::translate("categories-category-header-category"),
				counted(" · "),
				crate::i18n::translate_if_key(if collapsed {
					"categories-category-header-expand"
				} else {
					"categories-category-header-collapse"
				})
			)
		})
	} else {
		response
	};
	response.widget_info(|| {
		egui::WidgetInfo::labeled(
			egui::Role::Button,
			true,
			format!(
				"{name} {}, {}{}",
				crate::i18n::translate("categories-category-header-category"),
				crate::i18n::translate_if_key(if collapsed {
					"categories-category-header-collapsed"
				} else {
					"categories-category-header-expanded"
				}),
				counted(", ")
			),
		)
	});
	(response, create_clicked)
}

fn eyebrow_row(
	ui: &mut egui::Ui,
	label: &str,
	row_height: f32,
	trailing: bool,
) -> (egui::Rect, bool) {
	let label = crate::i18n::translate_if_key(label);
	let colors = design::palette(ui);
	let mut clicked = false;
	let row_id = ui.scope_id().with(("eyebrow-row", &label));
	let prev_hot = ui
		.ctx()
		.data(|d| d.get_temp::<bool>(row_id).unwrap_or(false));
	let hover_t = ui.ctx().animate_bool_with_time(
		row_id.with("hot"),
		prev_hot,
		design::motion_time(ui, if prev_hot { 0.08 } else { 0.14 }),
	);
	let response = ui.allocate_ui_with_layout(
		egui::vec2(ui.available_width(), row_height),
		egui::Layout::left_to_right(egui::Align::Center),
		|ui| {
			// The row spans the list even though its contents are a short caption.
			ui.set_width(ui.available_width());
			ui.add_space(8.0);
			let ink = colors.muted.lerp_to_gamma(colors.text, hover_t);
			ui.add(egui::Label::new(design::eyebrow(ui, label, ink)).selectable(false));
			if trailing {
				// Discord's New Message action sits at the right end of the DM list heading.
				ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
					ui.add_space(4.0);
					clicked = crate::icons::button(
						ui,
						crate::icons::Icon::Plus,
						24.0,
						&crate::i18n::translate("new-message-title"),
					)
					.clicked();
				});
			}
		},
	);
	let hot = trailing && ui.rect_contains_pointer(response.response.rect);
	ui.ctx().data_mut(|d| d.insert_temp(row_id, hot));
	(response.response.rect, clicked)
}

fn shelf_row(rows: &[CachedRow], index: usize) -> bool {
	match rows.get(index).copied() {
		Some(CachedRow::Heading(heading)) => heading.shelf(),
		Some(CachedRow::Requests(..)) => true,
		Some(CachedRow::Channel(_, Slot::Roster(_) | Slot::Request, _)) => true,
		Some(CachedRow::Participant(_)) => rows[..index]
			.iter()
			.rev()
			.find_map(|row| match row {
				CachedRow::Participant(_) => None,
				CachedRow::Channel(_, slot, _) => Some(matches!(slot, Slot::Roster(_))),
				_ => Some(false),
			})
			.unwrap_or(false),
		_ => false,
	}
}

/// Thread rows start after the spine's elbow, aligned under their parent's name.
const THREAD_INDENT: f32 = 26.0;
/// Height of a server channel row; a server banner holds whole rows of it.
pub(super) const CHANNEL_ROW: f32 = 36.0;
/// Right inset reserved inside the scroll area so the floating scrollbar clears row highlights.
const SCROLLBAR_GUTTER: f32 = 8.0;

/// The tree line from the parent's icon: a rounded elbow into this thread, continuing
/// down when another thread follows.
fn paint_thread_spine(ui: &egui::Ui, rect: egui::Rect, continues: bool, color: egui::Color32) {
	let stroke = egui::Stroke::new(1.5, color.gamma_multiply(0.8));
	// Parent icons are centred 18 points in; the spine also bridges the row gap above.
	let x = rect.left() + 18.0;
	let y = rect.center().y;
	let radius = 8.0;
	let top = rect.top() - ui.spacing().item_spacing.y;
	let painter = ui.painter();
	painter.line_segment([egui::pos2(x, top), egui::pos2(x, y - radius)], stroke);
	painter.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
		[
			egui::pos2(x, y - radius),
			egui::pos2(x, y),
			egui::pos2(x + radius, y),
		],
		false,
		egui::Color32::TRANSPARENT,
		stroke,
	));
	painter.line_segment(
		[
			egui::pos2(x + radius, y),
			egui::pos2(rect.left() + THREAD_INDENT - 2.0, y),
		],
		stroke,
	);
	if continues {
		painter.line_segment(
			[egui::pos2(x, y - radius), egui::pos2(x, rect.bottom())],
			stroke,
		);
	}
}

fn paint_shelf_rule_with(
	ui: &egui::Ui,
	rect: egui::Rect,
	is_shelf: bool,
	next_is_shelf: Option<bool>,
) {
	if !is_shelf || !matches!(next_is_shelf, Some(false)) {
		return;
	}
	let colors = design::palette(ui);
	ui.painter().hline(
		rect.x_range().shrink(8.0),
		rect.bottom() + 7.5,
		egui::Stroke::new(1.0, colors.border),
	);
}

fn kind_label(kind: u8) -> &'static str {
	match kind {
		0 => "categories-paint-shelf-rule-text-channel",
		1 => "categories-paint-shelf-rule-direct-message",
		2 => "categories-paint-shelf-rule-server-voice-channel",
		3 => "categories-paint-shelf-rule-group-direct-message",
		5 => "categories-paint-shelf-rule-announcement-channel",
		10..=12 => "categories-paint-shelf-rule-thread",
		13 => "categories-paint-shelf-rule-stage-channel",
		14 => "categories-paint-shelf-rule-directory-not-implemented",
		15 => "categories-paint-shelf-rule-forum-loaded-posts",
		16 => "categories-paint-shelf-rule-media-loaded-posts",
		_ => "categories-paint-shelf-rule-unknown-channel-type-not-implemented",
	}
}

#[allow(clippy::too_many_arguments)]
fn paint_drag_card(
	ui: &egui::Ui,
	state: &State,
	source: &Channel,
	carried_children: usize,
	collapsed: bool,
	x_range: egui::Rangef,
	card_top_y: f32,
	height: f32,
	lift_strength: f32,
	clip_rect: egui::Rect,
) {
	let colors = design::palette(ui);
	let base_row = egui::Rect::from_min_max(
		egui::pos2(x_range.min, card_top_y + 1.0),
		egui::pos2(x_range.max, card_top_y + height - 1.0),
	);
	let expand = egui::vec2(
		base_row.width() * 0.0075 * lift_strength,
		base_row.height() * 0.0075 * lift_strength,
	);
	let card_rect = base_row.expand2(expand);
	let layer = egui::LayerId::new(
		egui::Order::Tooltip,
		egui::Id::unique(("chan-drag-card", source.id)),
	);
	let painter = ui.ctx().layer_painter(layer).with_clip_rect(clip_rect);
	let mut shadow = ui.style().visuals.popup_shadow;
	shadow.color = shadow.color.gamma_multiply(0.9 * lift_strength);
	painter.add(shadow.as_shape(card_rect, 6));
	let selected = state.selected == Some(source.id) && source.kind != 4;
	let selected_fill = design::opaque_card_fill(ui, colors.selected);
	let fill = if selected {
		colors.selected.lerp_to_gamma(selected_fill, lift_strength)
	} else {
		selected_fill.gamma_multiply(lift_strength)
	};
	let rim_color = design::hairline_color(design::effective_dark(ui.visuals().dark_mode))
		.lerp_to_gamma(
			colors.accent.gamma_multiply(0.65),
			0.35 + 0.35 * lift_strength,
		);
	let rim = if selected {
		design::hairline_color(design::effective_dark(ui.visuals().dark_mode))
			.lerp_to_gamma(rim_color, lift_strength)
	} else {
		rim_color.gamma_multiply(lift_strength)
	};
	painter.rect(
		card_rect,
		6,
		fill,
		egui::Stroke::new(1.0, rim),
		egui::StrokeKind::Inside,
	);

	let count_galley = (carried_children > 0).then(|| {
		painter.layout_no_wrap(
			format!("+{carried_children}"),
			egui::FontId::new(11.5, design::medium_family(ui.ctx())),
			colors.muted,
		)
	});
	let count_width = count_galley.as_ref().map_or(0.0, |g| g.size().x + 18.0);
	if let Some(galley) = count_galley {
		let pill_w = galley.size().x + 10.0;
		let pill = egui::Rect::from_center_size(
			egui::pos2(card_rect.right() - 8.0 - pill_w * 0.5, card_rect.center().y),
			egui::vec2(pill_w, 18.0),
		);
		painter.rect_filled(pill, 9, colors.base.gamma_multiply(0.85 * lift_strength));
		painter.galley(
			pill.center() - galley.size() * 0.5,
			galley,
			colors.muted.gamma_multiply(lift_strength),
		);
	}

	if source.kind == 4 {
		let ink = colors
			.muted
			.lerp_to_gamma(colors.text_strong, lift_strength);
		let max_label_width = (card_rect.width() - 32.0 - count_width).max(10.0);
		let mut job = egui::text::LayoutJob::simple_singleline(
			crate::emoji::presentation(&source.name).into_owned(),
			egui::FontId::new(12.5, design::semibold_family(ui.ctx())),
			ink,
		);
		job.wrap.max_width = max_label_width;
		job.wrap.max_rows = 1;
		job.wrap.break_anywhere = true;
		let label = painter.layout_job(job);
		let label_width = label.size().x;
		let label_rect = egui::Rect::from_min_size(
			egui::pos2(
				card_rect.left() + 10.0,
				card_rect.center().y - label.size().y * 0.5,
			),
			egui::vec2(max_label_width, label.size().y),
		);
		painter
			.with_clip_rect(label_rect)
			.galley(label_rect.min, label, ink);
		let chevron_x =
			(label_rect.left() + label_width + 9.0).min(card_rect.right() - 10.0 - count_width);
		let angle = if collapsed {
			-std::f32::consts::FRAC_PI_2
		} else {
			0.0
		};
		crate::icons::paint_rotated(
			&painter,
			crate::icons::Icon::ChevronDown,
			egui::Rect::from_center_size(
				egui::pos2(chevron_x, card_rect.center().y),
				egui::Vec2::splat(11.0),
			),
			ink,
			angle,
		);
	} else {
		let access = state.channel_access(source.id);
		let rest_tint = if selected {
			colors.text_strong
		} else {
			channel_marks::tint(&colors, access, Emphasis::Idle)
		};
		let ink = rest_tint.lerp_to_gamma(colors.text_strong, lift_strength);
		let icon = match source.kind {
			2 | 13 => {
				if crate::voice::voice_channel_locked(state, source) {
					crate::icons::Icon::Lock
				} else {
					crate::icons::Icon::Speaker
				}
			}
			5 => crate::icons::Icon::Megaphone,
			15 | 16 => crate::icons::Icon::Forum,
			10..=12 => crate::icons::Icon::Thread,
			_ => crate::icons::Icon::Hash,
		};
		let glyph = egui::Rect::from_center_size(
			card_rect.left_center() + egui::vec2(18.0, 0.0),
			egui::Vec2::splat(20.0),
		);
		channel_marks::paint_glyph(&painter, access, icon, glyph, ink);
		let name_width = (card_rect.width() - 42.0 - count_width).max(10.0);
		let mut job = egui::text::LayoutJob::simple_singleline(
			crate::emoji::presentation(state.conversation_name(source)).into_owned(),
			egui::FontId::new(15.0, design::medium_family(ui.ctx())),
			ink,
		);
		job.wrap.max_width = name_width;
		job.wrap.max_rows = 1;
		job.wrap.break_anywhere = true;
		let label = painter.layout_job(job);
		let name_rect = egui::Rect::from_min_size(
			egui::pos2(
				card_rect.left() + 34.0,
				card_rect.center().y - label.size().y * 0.5,
			),
			egui::vec2(name_width, label.size().y),
		);
		painter
			.with_clip_rect(name_rect)
			.galley(name_rect.min, label, ink);
	}
}

fn channel_grab_offset_y(ui: &egui::Ui, rect: egui::Rect) -> f32 {
	let press_y = ui
		.input(|i| i.pointer.press_origin().map(|p| p.y))
		.or_else(|| ui.input(|i| i.pointer.latest_pos().map(|p| p.y)))
		.or_else(|| ui.ctx().pointer_hover_pos().map(|p| p.y))
		.unwrap_or_else(|| rect.center().y);
	(press_y - rect.top()).clamp(4.0, (rect.height() - 4.0).max(4.0))
}

impl MessagingUi {
	/// Draws the conversation or channel sidebar for the current server or Home, with its
	/// categories, request groups and voice participants, and returns a channel to open.
	pub(super) fn channel_list(&mut self, ui: &mut egui::Ui, state: &mut State) -> Option<Id> {
		let voice_users = crate::profiles::voice_users(state);
		let language = self.language;
		let hide_muted = self
			.guild
			.is_some_and(|guild| state.hides_muted_channels(guild) == Some(true));
		let scope = Scope::of(self.guild);
		let shortcuts_available = self.shortcuts_available(state);
		let now_time = ui.input(|i| i.time);
		let reduced = design::motion_time(ui, 1.0) == 0.0;
		let frame_nr = ui.ctx().cumulative_frame_nr();
		if let Some(drag) = &mut self.channel_cache.drag {
			let base_ok = self.guild == Some(drag.guild) && state.channel(drag.source).is_some();
			let keep = if !base_ok {
				false
			} else {
				let settled = drag.settled(now_time, if reduced { 0.0 } else { 1.0 });
				let pending = state.channel_action_pending();
				let can_manage = state.can_manage_channel(drag.source);
				let source_id = drag.source;
				match &mut drag.phase {
					DragPhase::Dragging => {
						can_manage
							&& !pending
							&& egui::DragAndDrop::payload::<ChannelDrag>(ui.ctx())
								.is_some_and(|p| p.0 == source_id)
					}
					DragPhase::Returning { .. } => can_manage,
					DragPhase::Committing {
						release_frame,
						pending_cleared_at,
						expected_parent,
						expected_position,
						expected_shifts,
						..
					} => {
						if frame_nr > *release_frame && !pending && pending_cleared_at.is_none() {
							*pending_cleared_at = Some(now_time);
						}
						let done = settled
							&& pending_cleared_at.is_some_and(|cleared_at| {
								!state.channel_action_succeeded(source_id)
									|| move_reflected_in_state(
										state,
										source_id,
										*expected_parent,
										*expected_position,
										expected_shifts,
									)
									|| (now_time - cleared_at) >= 0.25
							});
						if settled && !done {
							ui.ctx()
								.request_repaint_after(std::time::Duration::from_millis(24));
						}
						!done
					}
				}
			};
			if !keep {
				if egui::DragAndDrop::has_payload_of_type::<ChannelDrag>(ui.ctx()) {
					egui::DragAndDrop::clear_payload(ui.ctx());
				}
				self.channel_cache.drag = None;
			}
		}
		let now = now_ms();
		let key = CacheKey {
			generation: state.generation,
			revision: state.channel_list_revision(),
			category_activity: if self.guild.is_some()
				&& !self.channel_preferences.collapsed_categories.is_empty()
			{
				state.category_activity_revision()
			} else {
				0
			},
			gateway_connected: state.gateway_connected,
			guild: self.guild,
			selected: state.selected,
			show_hidden: self.show_hidden_channels,
			hide_muted,
			relationships: state.relationship_view(),
			requests_collapsed: self.message_requests_collapsed,
			minute: now / 60_000,
		};
		if self.channel_cache.key != Some(key) {
			let categories: BTreeSet<_> = state
				.channels
				.iter()
				.filter(|c| c.kind == 4)
				.map(|c| c.id)
				.collect();
			let before = self.channel_preferences.collapsed_categories.len();
			self.channel_preferences
				.collapsed_categories
				.retain(|id| categories.contains(id));
			self.channel_preferences_changed |=
				before != self.channel_preferences.collapsed_categories.len();
			let roster = Roster::build(
				state,
				&self.channel_preferences,
				scope,
				self.show_hidden_channels,
			);
			let collapsed: BTreeSet<_> = self
				.channel_preferences
				.collapsed_categories
				.iter()
				.copied()
				.collect();
			let channel_rows = rows_at(
				state,
				scope,
				&roster,
				&collapsed,
				self.show_hidden_channels,
				self.message_requests_collapsed,
				ThreadRules { now, hide_muted },
			);
			let mut participants = BTreeMap::<Id, Vec<_>>::new();
			for entry in &state.voice.roster {
				if Some(entry.guild) == self.guild {
					participants.entry(entry.channel).or_default().push(entry);
				}
			}
			let mut rows = Vec::with_capacity(channel_rows.len() + state.voice.roster.len());
			for row in channel_rows {
				let channel = match &row {
					Row::Channel(channel, _, _) if matches!(channel.kind, 2 | 13) => {
						Some(channel.id)
					}
					_ => None,
				};
				rows.push(row);
				if let Some(mut entries) = channel.and_then(|id| participants.remove(&id)) {
					entries.sort_by_key(|entry| !entry.participant.streaming);
					rows.extend(entries.into_iter().map(Row::Participant));
				}
			}
			// Rosters lift their channels out of the tree, so each id appears once.
			self.channel_cache.order.clear();
			self.channel_cache
				.order
				.extend(rows.iter().filter_map(|row| match row {
					Row::Channel(channel, ..) if !voice_lane(channel.kind) => Some(channel.id),
					_ => None,
				}));
			let participants: BTreeMap<_, _> = state
				.voice
				.roster
				.iter()
				.enumerate()
				.map(|(i, p)| ((p.channel, p.participant.user), i))
				.collect();
			self.channel_cache.rows = rows
				.into_iter()
				.map(|row| match row {
					Row::Heading(heading) => CachedRow::Heading(heading),
					Row::Requests(count, collapsed) => CachedRow::Requests(count, collapsed),
					Row::Category(c, n) => CachedRow::Category(
						state.channel_index(c.id).expect("current channel row"),
						n,
					),
					Row::Channel(c, slot, nested) => CachedRow::Channel(
						state.channel_index(c.id).expect("current channel row"),
						slot,
						nested,
					),
					Row::Participant(p) => {
						CachedRow::Participant(participants[&(p.channel, p.participant.user)])
					}
				})
				.collect();
			self.channel_cache.key = Some(key);
		}
		if let Some(drag) = self.channel_cache.drag.as_mut()
			&& matches!(drag.phase, DragPhase::Dragging)
		{
			let cancel = ui
				.ctx()
				.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
				|| ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
			if cancel {
				egui::DragAndDrop::clear_payload(ui.ctx());
				if reduced {
					self.channel_cache.drag = None;
				} else {
					drag.current_slot = drag.initial_slot;
					drag.phase = DragPhase::Returning {
						started_at: now_time,
						from_y: drag.last_pointer_y - drag.grab_offset_y,
					};
					ui.ctx().request_repaint();
				}
			}
		}
		let is_committing = self
			.channel_cache
			.drag
			.as_ref()
			.is_some_and(|drag| matches!(drag.phase, DragPhase::Committing { .. }));
		let show_settled_source = self.channel_cache.drag.as_ref().is_some_and(|drag| {
			matches!(drag.phase, DragPhase::Committing { .. })
				&& drag.settled(now_time, if reduced { 0.0 } else { 1.0 })
		});
		let mut drag_plan = (!is_committing)
			.then(|| {
				self.channel_cache.drag.as_ref().and_then(|drag| {
					state.channel(drag.source).and_then(|source| {
						build_drag_plan(
							state,
							&self.channel_cache.rows,
							&self.channel_preferences,
							source,
						)
					})
				})
			})
			.flatten();
		let committed_preview = if is_committing {
			self.channel_cache.drag.as_ref().and_then(|drag| {
				let DragPhase::Committing {
					committed_order,
					carried_keys,
					..
				} = &drag.phase
				else {
					return None;
				};
				state.channel(drag.source).and_then(|source| {
					build_committed_preview_rows(
						state,
						&self.channel_cache.rows,
						source,
						committed_order,
						carried_keys,
						show_settled_source,
					)
				})
			})
		} else {
			None
		};
		if self.channel_cache.drag.is_some() && drag_plan.is_none() && committed_preview.is_none() {
			if egui::DragAndDrop::has_payload_of_type::<ChannelDrag>(ui.ctx()) {
				egui::DragAndDrop::clear_payload(ui.ctx());
			}
			self.channel_cache.drag = None;
		}
		if let (Some(drag), Some(plan)) = (self.channel_cache.drag.as_mut(), drag_plan.as_ref()) {
			drag.initial_slot = plan.initial_slot.min(plan.slots.len() - 1);
			drag.current_slot = drag.current_slot.min(plan.slots.len() - 1);
		}
		let colors = design::palette(ui);
		let mut selected = None;
		if self.guild.is_some() && self.channel_cache.rows.is_empty() {
			ui.label(RichText::new(language.text("no-conversations")).color(colors.muted));
		}
		let dm_list = self.guild.is_none();
		let row_height = if dm_list { 46.0 } else { CHANNEL_ROW };
		// An empty DM remainder still gets its "no conversations" line under the heading.
		let empty_dms = dm_list
			&& matches!(
				self.channel_cache.rows.last(),
				None | Some(CachedRow::Heading(Heading::DirectMessages))
			);
		// A server banner's rows and Browse Channels lead the list and scroll with it.
		let banner_rows = self.banner_rows;
		let events_guild = self
			.guild
			.filter(|guild| state.active_or_upcoming_event_count(*guild) > 0);
		let browse = self
			.guild
			.filter(|guild| state.channel_list_opt_in(*guild) == Some(true));
		let events_h = if events_guild.is_some() {
			self.channel_cache.events_height.unwrap_or(34.0)
		} else {
			0.0
		};
		let browse_h = if browse.is_some() {
			self.channel_cache.browse_height.unwrap_or(34.0)
		} else {
			0.0
		};
		let total_header_rows =
			banner_rows + usize::from(events_guild.is_some()) + usize::from(browse.is_some());
		let preview_count = if let Some(committed) = &committed_preview {
			committed.rows.len()
		} else if let Some(plan) = &drag_plan {
			plan.prefix_rows.len() + plan.tree_rows.len() + 1
		} else {
			self.channel_cache.rows.len()
		};
		let row_count = preview_count + usize::from(empty_dms) + total_header_rows;
		let previous_spacing = ui.spacing().item_spacing.y;
		ui.spacing_mut().item_spacing.y = 0.0;
		let channel_dragging = self
			.channel_cache
			.drag
			.as_ref()
			.is_some_and(|drag| !drag.settled(now_time, if reduced { 0.0 } else { 1.0 }))
			|| egui::DragAndDrop::has_payload_of_type::<ChannelDrag>(ui.ctx());
		let placeholder_alpha =
			self.channel_cache
				.drag
				.as_ref()
				.map_or(1.0, |drag| match &drag.phase {
					DragPhase::Dragging => 1.0,
					DragPhase::Returning { .. } | DragPhase::Committing { .. } => {
						1.0 - egui::emath::easing::cubic_out(
							drag.settle_progress(now_time, reduced),
						)
					}
				});
		let preview_prefix_len = committed_preview.as_ref().map_or_else(
			|| drag_plan.as_ref().map_or(0, |plan| plan.prefix_rows.len()),
			|committed| committed.prefix_len,
		);
		let can_start_drag = self.guild.is_some()
			&& !state.channel_action_pending()
			&& self.channel_cache.drag.is_none();
		let mut pending_drag_start: Option<(Id, f32, egui::Rect)> = None;
		let mut dest_screen_y: Option<f32> = None;
		let mut list_x_range: Option<egui::Rangef> = None;
		let mut siblings_animating = false;
		let mut rendered_range = 0..0usize;
		let mut rendered_bounds: Vec<(usize, f32, f32)> = Vec::new();
		if self.channel_cache.drag.is_some()
			|| self.scroll.holding()
			|| self
				.channel_cache
				.mention_scroll
				.as_ref()
				.is_some_and(|s| s.guild != self.guild)
			|| ui.input(|i| {
				i.smooth_scroll_delta.y.abs() > 0.1
					|| i.raw.events.iter().any(
						|e| matches!(e, egui::Event::MouseWheel { delta, .. } if delta.y.abs() > 0.1),
					)
			}) {
			self.channel_cache.mention_scroll = None;
		}
		let mut scroll_area = self.scroll.attach(
			ui,
			("channel-list", self.guild),
			egui::ScrollArea::vertical().auto_shrink([false, false]),
		);
		if let Some(anim) = &self.channel_cache.mention_scroll {
			let dur = f64::from(design::motion_time(ui, 0.18));
			let t = if dur <= 0.0 {
				1.0
			} else {
				((now_time - anim.started_at) / dur).clamp(0.0, 1.0) as f32
			};
			let y = egui::lerp(
				anim.from_y..=anim.target_y,
				egui::emath::easing::cubic_out(t),
			);
			scroll_area = scroll_area.vertical_scroll_offset(y);
			if t >= 1.0 {
				self.channel_cache.mention_scroll = None;
			} else {
				ui.ctx().request_repaint();
			}
		}
		let output = scroll_area.show_rows(ui, row_height, row_count, |ui, range| {
			let viewport = ui.clip_rect();
			let row_max_w = (ui.available_width() - SCROLLBAR_GUTTER).max(1.0);
			ui.set_max_width(row_max_w);
			list_x_range = Some(ui.max_rect().x_range());
			let build_cum = |rows: &[PreviewRow]| -> Vec<f32> {
				let mut cum = Vec::with_capacity(total_header_rows + rows.len() + 1);
				cum.push(0.0);
				let mut y = 0.0;
				for _ in 0..banner_rows {
					y += row_height;
					cum.push(y);
				}
				if events_guild.is_some() {
					y += events_h;
					cum.push(y);
				}
				if browse.is_some() {
					y += browse_h;
					cum.push(y);
				}
				for row in rows {
					y += preview_row_height(state, *row, row_height);
					cum.push(y);
				}
				cum
			};
			let preview_state: Option<(std::borrow::Cow<'_, [PreviewRow]>, Vec<f32>)> =
				if let Some(committed) = &committed_preview
					&& let Some(drag) = self.channel_cache.drag.as_mut()
				{
					let cum_heights = build_cum(&committed.rows);
					let range_cursor_y = ui.cursor().min.y;
					let base_y =
						range_cursor_y - cum_heights[range.start.min(cum_heights.len() - 1)];
					siblings_animating = sync_drag_positions(
						ui.ctx(),
						drag,
						state,
						&committed.rows,
						total_header_rows,
						committed.prefix_len,
						&cum_heights,
						(!show_settled_source)
							.then_some((committed.source_row, committed.carried.as_slice())),
						row_height,
						now_time,
						reduced,
					);
					dest_screen_y =
						Some(base_y + cum_heights[total_header_rows + committed.dest_preview_idx]);
					Some((
						std::borrow::Cow::Borrowed(committed.rows.as_slice()),
						cum_heights,
					))
				} else if let (Some(plan), Some(drag)) =
					(drag_plan.as_ref(), self.channel_cache.drag.as_mut())
				{
					let header_total_h = banner_rows as f32 * row_height + events_h + browse_h;
					let prefix_rows_h: f32 = plan
						.prefix_rows
						.iter()
						.map(|r| cached_row_height(state, *r, row_height))
						.sum();
					let prefix_total_h = header_total_h + prefix_rows_h;
					let mut tree_cum_y = Vec::with_capacity(plan.tree_rows.len() + 1);
					tree_cum_y.push(0.0);
					let mut tree_acc = 0.0;
					for row in &plan.tree_rows {
						tree_acc += cached_row_height(state, *row, row_height);
						tree_cum_y.push(tree_acc);
					}
					let mut preview_rows = assemble_preview_rows(plan, drag.current_slot, false);
					let mut cum_heights = build_cum(&preview_rows);
					let range_cursor_y = ui.cursor().min.y;
					let mut base_y =
						range_cursor_y - cum_heights[range.start.min(cum_heights.len() - 1)];
					if matches!(drag.phase, DragPhase::Dragging) {
						if let Some(pointer_y) = ui
							.input(|i| i.pointer.latest_pos().map(|p| p.y))
							.or_else(|| ui.ctx().pointer_hover_pos().map(|p| p.y))
						{
							drag.last_pointer_y = pointer_y;
						}
						let direction = if drag.last_pointer_y < viewport.top() + 28.0 {
							((viewport.top() + 28.0 - drag.last_pointer_y) / 28.0).clamp(0.0, 1.0)
						} else if drag.last_pointer_y > viewport.bottom() - 28.0 {
							-((drag.last_pointer_y - (viewport.bottom() - 28.0)) / 28.0)
								.clamp(0.0, 1.0)
						} else {
							0.0
						};
						if direction != 0.0 {
							ui.scroll_with_delta(egui::vec2(0.0, direction * 8.0));
							ui.ctx()
								.request_repaint_after(std::time::Duration::from_millis(16));
						}
						let source_h = if voice_lane(plan.source_kind) {
							34.0
						} else {
							row_height
						};
						let drag_center_rel_y =
							(drag.last_pointer_y - base_y) - drag.grab_offset_y + source_h * 0.5;
						let prev_slot = drag.current_slot;
						while drag.current_slot + 1 < plan.slots.len() {
							let pivot = prefix_total_h
								+ step_pivot_in_tree(
									plan.source_kind,
									&plan.tree_rows,
									&tree_cum_y,
									plan.slots[drag.current_slot].placeholder_index,
									plan.slots[drag.current_slot + 1].placeholder_index,
								);
							if drag_center_rel_y > pivot + source_h {
								drag.current_slot += 1;
							} else {
								break;
							}
						}
						while drag.current_slot > 0 {
							let pivot = prefix_total_h
								+ step_pivot_in_tree(
									plan.source_kind,
									&plan.tree_rows,
									&tree_cum_y,
									plan.slots[drag.current_slot - 1].placeholder_index,
									plan.slots[drag.current_slot].placeholder_index,
								);
							if drag_center_rel_y < pivot {
								drag.current_slot -= 1;
							} else {
								break;
							}
						}
						if drag.current_slot != prev_slot {
							preview_rows = assemble_preview_rows(plan, drag.current_slot, false);
							cum_heights = build_cum(&preview_rows);
							base_y = range_cursor_y
								- cum_heights[range.start.min(cum_heights.len() - 1)];
						}
					}
					siblings_animating = sync_drag_positions(
						ui.ctx(),
						drag,
						state,
						&preview_rows,
						total_header_rows,
						plan.prefix_rows.len(),
						&cum_heights,
						Some((plan.source_row, plan.carried.as_slice())),
						row_height,
						now_time,
						reduced,
					);
					let dest_slot = match &drag.phase {
						DragPhase::Returning { .. } => drag.initial_slot,
						_ => drag.current_slot,
					};
					let dest_preview_idx =
						plan.prefix_rows.len() + plan.slots[dest_slot].placeholder_index;
					dest_screen_y =
						Some(base_y + cum_heights[total_header_rows + dest_preview_idx]);
					Some((std::borrow::Cow::Owned(preview_rows), cum_heights))
				} else {
					None
				};
			rendered_range = range.clone();
			for index in range {
				let list_index = index;
				let Some(mut index) = index.checked_sub(banner_rows) else {
					ui.allocate_exact_size(
						egui::vec2(ui.available_width(), row_height),
						egui::Sense::hover(),
					);
					continue;
				};
				if let Some(guild) = events_guild {
					if index == 0 {
						let live = state.live_event_count(guild);
						let count = state.active_or_upcoming_event_count(guild);
						let label = if live > 0 {
							format!("{live} Live Event{}", if live == 1 { "" } else { "s" })
						} else {
							format!("{count} Event{}", if count == 1 { "" } else { "s" })
						};
						let text_color = if live > 0 {
							colors.positive
						} else {
							colors.muted
						};
						let response = ui
							.scope(|ui| {
								ui.spacing_mut().button_padding = egui::vec2(36.0, 8.0);
								ui.add(
									egui::Button::new(())
										.left_text(
											design::medium(ui, label, 15.0).color(text_color),
										)
										.min_size(egui::vec2(ui.available_width(), 34.0))
										.frame_when_inactive(false)
										.corner_radius(6),
								)
							})
							.inner;
						self.channel_cache.events_height = Some(response.rect.height());
						crate::icons::paint(
							ui.painter(),
							crate::icons::Icon::Calendar,
							egui::Rect::from_center_size(
								egui::pos2(response.rect.left() + 18.0, response.rect.center().y),
								egui::Vec2::splat(17.0),
							),
							text_color,
						);
						if !channel_dragging && response.clicked() {
							self.events_sheet.open(guild);
							self.events_refresh_guild = Some(guild);
						}
						continue;
					}
					index -= 1;
				}
				if let Some(guild) = browse {
					if index == 0 {
						let response = ui
							.scope(|ui| {
								ui.spacing_mut().button_padding = egui::vec2(36.0, 8.0);
								ui.add(
									egui::Button::new(())
										.left_text(
											design::medium(
												ui,
												crate::i18n::translate("channel-browser-title"),
												15.0,
											)
											.color(colors.muted),
										)
										.min_size(egui::vec2(ui.available_width(), 34.0))
										.frame_when_inactive(false)
										.corner_radius(6),
								)
							})
							.inner;
						self.channel_cache.browse_height = Some(response.rect.height());
						crate::icons::paint(
							ui.painter(),
							crate::icons::Icon::Search,
							egui::Rect::from_center_size(
								egui::pos2(response.rect.left() + 18.0, response.rect.center().y),
								egui::Vec2::splat(18.0),
							),
							colors.muted,
						);
						if !channel_dragging && response.clicked() {
							self.channel_browser.open(state, guild);
						}
						continue;
					}
					index -= 1;
				}
				let (row, next_row, is_shelf_row, next_is_shelf, dy) =
					if let Some((preview_rows, cum_heights)) = &preview_state {
						let Some(p_row) = preview_rows.get(index).copied() else {
							ui.label(
								RichText::new(language.text("no-conversations"))
									.color(colors.muted),
							);
							continue;
						};
						let row = match p_row {
							PreviewRow::Placeholder { kind } => {
								let ph_h = if voice_lane(kind) { 34.0 } else { row_height };
								let (slot_rect, _) = ui.allocate_exact_size(
									egui::vec2(ui.available_width(), ph_h),
									egui::Sense::hover(),
								);
								if placeholder_alpha > 0.01 {
									let slot = slot_rect.shrink2(egui::vec2(2.0, 2.0));
									ui.painter().rect(
										slot,
										6,
										colors.accent.gamma_multiply(0.10 * placeholder_alpha),
										egui::Stroke::new(
											1.0,
											colors.accent.gamma_multiply(0.45 * placeholder_alpha),
										),
										egui::StrokeKind::Inside,
									);
								}
								continue;
							}
							PreviewRow::Row(row) => row,
						};
						let next_row = match preview_rows.get(index + 1).copied() {
							Some(PreviewRow::Row(next)) => Some(next),
							_ => None,
						};
						let is_shelf = index < preview_prefix_len
							&& shelf_row(&self.channel_cache.rows, index);
						let next_is_shelf = preview_rows.get(index + 1).map(|_| {
							index + 1 < preview_prefix_len
								&& shelf_row(&self.channel_cache.rows, index + 1)
						});
						let target_rel_y = cum_heights[total_header_rows + index];
						let key = cached_row_key(state, row);
						let visual_rel_y = self
							.channel_cache
							.drag
							.as_ref()
							.and_then(|d| {
								d.row_positions
									.iter()
									.find(|(k, _)| *k == key)
									.map(|(_, y)| *y)
							})
							.unwrap_or(target_rel_y);
						(
							row,
							next_row,
							is_shelf,
							next_is_shelf,
							visual_rel_y - target_rel_y,
						)
					} else {
						let Some(row) = self.channel_cache.rows.get(index).copied() else {
							ui.label(
								RichText::new(language.text("no-conversations"))
									.color(colors.muted),
							);
							continue;
						};
						let next_row = self.channel_cache.rows.get(index + 1).copied();
						let is_shelf = shelf_row(&self.channel_cache.rows, index);
						let next_is_shelf =
							next_row.map(|_| shelf_row(&self.channel_cache.rows, index + 1));
						(row, next_row, is_shelf, next_is_shelf, 0.0)
					};
				let actual_row_h = cached_row_height(state, row, row_height);
				let mut shifted_ui;
				let ui: &mut egui::Ui = if dy.abs() > 0.25 {
					let (slot_rect, _) = ui.allocate_exact_size(
						egui::vec2(ui.available_width(), actual_row_h),
						egui::Sense::hover(),
					);
					shifted_ui = ui.new_child(
						egui::UiBuilder::new()
							.scope_id(ui.scope_id())
							.max_rect(slot_rect.translate(egui::vec2(0.0, dy)))
							.layout(egui::Layout::top_down(egui::Align::Min)),
					);
					shifted_ui.spacing_mut().item_spacing.y = 0.0;
					shifted_ui.set_clip_rect(viewport.intersect(ui.clip_rect()));
					&mut shifted_ui
				} else {
					ui
				};
				match row {
					CachedRow::Heading(heading) => {
						let (rect, new_message) = eyebrow_row(
							ui,
							&crate::i18n::translate_if_key(heading.key()),
							row_height,
							dm_list && heading == Heading::DirectMessages,
						);
						paint_shelf_rule_with(ui, rect, is_shelf_row, next_is_shelf);
						if !channel_dragging && new_message {
							self.new_message.open(state);
						}
					}
					CachedRow::Requests(count, collapsed) => {
						// A plugin may hide request counts: badge, tooltip and label alike.
						let hidden = crate::interface_tweaks::on(
							ui.ctx(),
							extensions::InterfaceTweak::HiddenRequestCounts,
						);
						let (response, _) = category_header(
							ui,
							"message-requests",
							&crate::i18n::translate(Heading::MessageRequests.key()),
							(!hidden).then_some(count),
							!hidden,
							collapsed,
							row_height,
							false,
							false,
							false,
						);
						// The count stays visible while folded, so a hidden list still reports,
						// unless a plugin hides request counts.
						if !hidden {
							crate::notifications::badge(
								ui,
								egui::pos2(
									response.rect.right() - 16.0,
									response.rect.bottom() - 13.0,
								),
								u32::try_from(count).unwrap_or(u32::MAX),
								colors.sidebar,
							);
						}
						if !channel_dragging && response.clicked() {
							self.message_requests_collapsed = !collapsed;
							self.channel_cache.key = None;
						}
						paint_shelf_rule_with(ui, response.rect, is_shelf_row, next_is_shelf);
					}
					CachedRow::Participant(entry) => {
						let entry = &state.voice.roster[entry];
						let response = ui.horizontal(|ui| {
							ui.add_space(28.0);
							self.voice_participant(ui, state, entry);
						});
						paint_shelf_rule_with(
							ui,
							response.response.rect,
							is_shelf_row,
							next_is_shelf,
						);
					}
					CachedRow::Category(category, count) => {
						let category = &state.channels[category];
						let draggable = can_start_drag && state.can_manage_channel(category.id);
						let collapsed = self.channel_preferences.category_collapsed(category.id);
						let can_create = state.can_manage_channel(category.id);
						let create_enabled = (state.demo || state.gateway_connected)
							&& !state.channel_action_pending();
						let (response, create_clicked) = category_header(
							ui,
							category.id,
							&category.name,
							Some(count),
							false,
							collapsed,
							row_height,
							draggable,
							can_create,
							create_enabled,
						);
						if !channel_dragging && create_clicked {
							self.channel_menu.open_create(state, category.id, false);
						}
						if draggable && response.drag_started_by(egui::PointerButton::Primary) {
							let offset_y = channel_grab_offset_y(ui, response.rect);
							response.dnd_set_drag_payload(ChannelDrag(category.id));
							pending_drag_start = Some((category.id, offset_y, response.rect));
						}
						if !channel_dragging && response.clicked() && !create_clicked {
							self.channel_cache.key = None;
							match self
								.channel_preferences
								.set_category_collapsed(category.id, !collapsed)
							{
								model::PreferenceEdit::Changed => {
									self.channel_preferences_changed = true;
								}
								model::PreferenceEdit::CapacityReached => {
									self.channel_menu.report_capacity(state.generation)
								}
								model::PreferenceEdit::Unchanged => {}
							}
						}
						if preview_state.is_none() {
							rendered_bounds.push((
								list_index,
								response.rect.top(),
								response.rect.bottom(),
							));
						}
						if !channel_dragging {
							self.channel_menu.context(
								&response,
								state,
								category,
								ShortcutView::new(&self.channel_preferences, shortcuts_available),
							);
						}
					}
					CachedRow::Channel(channel, slot, nested) => {
						let channel = &state.channels[channel];
						let draggable = can_start_drag
							&& slot == Slot::Tree
							&& !nested
							&& state.can_manage_channel(channel.id);
						let active = state.selected == Some(channel.id);
						if matches!(channel.kind, 2 | 13) {
							let (response, voice_action) = ui
								.push_id(slot, |ui| {
									self.voice_channel_button(ui, state, channel, active, draggable)
								})
								.inner;
							if !channel_dragging {
								match voice_action {
									crate::voice::VoiceRowAction::OpenChat => {
										selected = Some(channel.id);
										self.voice_chat_open = true;
										self.focus_switched_composer = true;
									}
									crate::voice::VoiceRowAction::Invite => {
										if let Some(guild) = channel.guild {
											self.channel_menu.invite_requested =
												Some((guild, channel.id));
										}
									}
									crate::voice::VoiceRowAction::Edit => {
										if channel.guild.is_some() {
											self.channel_menu.open_edit(state, channel.id);
										}
									}
									crate::voice::VoiceRowAction::None => {}
								}
							}
							if draggable && response.drag_started_by(egui::PointerButton::Primary) {
								let offset_y = channel_grab_offset_y(ui, response.rect);
								response.dnd_set_drag_payload(ChannelDrag(channel.id));
								pending_drag_start = Some((channel.id, offset_y, response.rect));
							}
							if let Some(source) =
								response.dnd_hover_payload::<crate::voice::VoiceDrag>()
								&& state.can_moderate_voice(
									source.0,
									source.1,
									source.2,
									model::server_admin::VoiceChange::Move(Some(channel.id)),
								) {
								ui.painter().rect_stroke(
									response.rect.shrink(1.0),
									6,
									(2.0, colors.positive),
									egui::StrokeKind::Inside,
								);
								if response
									.dnd_release_payload::<crate::voice::VoiceDrag>()
									.is_some()
								{
									self.voice_moderation = Some((
										source.0,
										source.1,
										source.2,
										model::server_admin::VoiceChange::Move(Some(channel.id)),
									));
								}
							}
							if !channel_dragging {
								self.channel_menu.context(
									&response,
									state,
									channel,
									ShortcutView::new(
										&self.channel_preferences,
										shortcuts_available,
									),
								);
								self.preload.conversation(&response, || Some(channel.id));
								if voice_action == crate::voice::VoiceRowAction::None {
									if response.clicked() {
										selected = Some(channel.id);
									}
									if response.double_clicked() {
										self.voice_join = Some(channel.id);
									}
								}
							}
							if preview_state.is_none() {
								rendered_bounds.push((
									list_index,
									response.rect.top(),
									response.rect.bottom(),
								));
							}
							paint_shelf_rule_with(ui, response.rect, is_shelf_row, next_is_shelf);
							continue;
						}
						let access = state.channel_access(channel.id);
						let visible = !access.hidden();
						// Forum containers open their post list; Discord lists them as browsable rows.
						let forum = channel.guild.is_some() && matches!(channel.kind, 15 | 16);
						let (unread, count) =
							crate::notifications::row_activity(state, channel, visible);
						let new_posts = if visible && forum {
							state.forum_new_count(channel.id)
						} else {
							0
						};
						let enabled = visible && (channel.supports_text() || forum);
						// Kinds Rustcord cannot render keep Discord's own destination.
						let external = (!channel.supports_text() && !forum)
							.then(|| crate::markdown::discord_url(channel, None))
							.flatten()
							.filter(|_| visible);
						let (rect, response) = ui
							.push_id((channel.id, slot), |ui| {
								ui.allocate_exact_size(
									egui::vec2(ui.available_width(), row_height),
									if enabled || channel.guild.is_some() {
										if draggable {
											egui::Sense::click_and_drag()
										} else {
											egui::Sense::click()
										}
									} else {
										egui::Sense::hover()
									},
								)
							})
							.inner;
						let row = rect.shrink2(egui::vec2(0.0, 1.0));
						if preview_state.is_none() {
							rendered_bounds.push((list_index, rect.top(), rect.bottom()));
						}
						if draggable && response.drag_started_by(egui::PointerButton::Primary) {
							let offset_y = channel_grab_offset_y(ui, rect);
							response.dnd_set_drag_payload(ChannelDrag(channel.id));
							pending_drag_start = Some((channel.id, offset_y, rect));
						}
						// The avatar and action buttons are widgets on top; hovering them still highlights the row.
						let pointer_over = !channel_dragging && ui.rect_contains_pointer(rect);
						let hovered =
							!channel_dragging && enabled && (pointer_over || response.has_focus());
						// Threads hang off a spine below their parent's icon, as in Discord;
						// their highlight starts where the elbow ends.
						let highlight = if nested {
							let next_nested =
								matches!(next_row, Some(CachedRow::Channel(_, _, true)));
							paint_thread_spine(ui, rect, next_nested, colors.muted);
							row.with_min_x(row.left() + THREAD_INDENT)
						} else {
							row
						};
						let hover_t = ui.ctx().animate_bool_with_time(
							response.id.with("channel-hover"),
							hovered && !active,
							if hovered && !active {
								0.0
							} else {
								ui.style().animation_time
							},
						);
						if active {
							ui.painter().rect(
								highlight,
								6,
								colors.selected,
								crate::design::hairline(ui),
								egui::StrokeKind::Inside,
							);
						} else if hover_t > 0.01 {
							ui.painter().rect_filled(
								highlight,
								6,
								crate::design::row_highlight(ui, colors.hover, hover_t),
							);
						}
						if dm_list
							&& channel.kind == 1
							&& let Some(user) = channel.recipients.first()
						{
							self.avatars.paint_nameplate(
								ui,
								user,
								row,
								8,
								hovered,
								access.muted(),
								state.demo,
							);
						}
						if unread && !active && !access.muted() {
							ui.painter().rect_filled(
								egui::Rect::from_center_size(
									egui::pos2(row.left() - 6.0, row.center().y),
									egui::vec2(4.0, 8.0),
								),
								2,
								colors.text_strong,
							);
						}
						let name_color = channel_marks::tint(
							&colors,
							access,
							if !enabled {
								Emphasis::Unavailable
							} else if active || hovered {
								Emphasis::Focused
							} else if unread {
								Emphasis::Unread
							} else {
								Emphasis::Idle
							},
						);
						let new_label = (new_posts > 0).then(|| {
							ui.painter().layout_no_wrap(
								format!(
									"{} {}",
									if new_posts > 99 {
										"99+".to_owned()
									} else {
										new_posts.to_string()
									},
									language.text("new")
								),
								egui::FontId::proportional(12.0),
								colors.muted,
							)
						});
						let badge_width = new_label
							.as_ref()
							.map_or(if count > 0 { 34.0 } else { 0.0 }, |label| {
								label.size().x + 12.0
							});
						let request = slot == Slot::Request;
						let guild_actions = channel
							.guild
							.filter(|_| enabled && !nested && !matches!(channel.kind, 10..=12));
						let can_invite = guild_actions
							.is_some_and(|guild| state.can_create_server_invite(guild, channel.id));
						let can_edit = guild_actions
							.is_some_and(|_| state.can_open_channel_settings(channel.id));
						let show_channel_actions = !channel_dragging
							&& (can_invite || can_edit)
							&& (active || pointer_over || response.has_focus());
						let channel_action_t = ui.ctx().animate_bool_with_time(
							response.id.with("chan-act-t"),
							show_channel_actions,
							design::motion_time(ui, if show_channel_actions { 0.12 } else { 0.09 }),
						);
						let can_close_dm = dm_list && !request && matches!(channel.kind, 1 | 3);
						let show_dm_close = can_close_dm && (pointer_over || response.has_focus());
						let dm_close_t = ui.ctx().animate_bool_with_time(
							response.id.with("dm-close-t"),
							show_dm_close,
							design::motion_time(ui, if show_dm_close { 0.12 } else { 0.09 }),
						);
						let quick_action_width = if show_channel_actions || channel_action_t > 0.01
						{
							(usize::from(can_invite) + usize::from(can_edit)) as f32 * 22.0 + 4.0
						} else if show_dm_close || dm_close_t > 0.01 {
							26.0
						} else {
							0.0
						};
						let trailing = badge_width
							+ if external.is_some() || request {
								30.0
							} else {
								0.0
							}
							+ quick_action_width
							+ channel_marks::trailing(access);
						let content = egui::Rect::from_min_max(
							egui::pos2(highlight.left() + 8.0, row.top()),
							egui::pos2(row.right() - 8.0 - trailing, row.bottom()),
						);
						let mut inner = ui.new_child(
							egui::UiBuilder::new()
								.max_rect(content)
								.layout(egui::Layout::left_to_right(egui::Align::Center)),
						);
						inner.spacing_mut().item_spacing.x = if dm_list { 12.0 } else { 6.0 };
						let mut glyph = None;
						if channel.guild.is_none() {
							if channel.kind == 3 {
								let avatar = self
									.avatars
									.show_group(&mut inner, channel, 32.0, state.demo);
								if state.direct_typing(channel.id, std::time::Instant::now()) {
									crate::profiles::typing_badge(
										&mut inner,
										avatar.rect,
										None,
										colors.sidebar,
									);
								}
								self.group_menu.context(
									&avatar,
									state,
									channel,
									ShortcutView::new(
										&self.channel_preferences,
										shortcuts_available,
									),
								);
								if enabled {
									self.preload.conversation(&avatar, || Some(channel.id));
								}
								if enabled && avatar.clicked() {
									selected = Some(channel.id);
								}
							} else if let Some(user) = channel.recipients.first() {
								let avatar = self.avatars.show(&mut inner, user, 32.0, state.demo);
								let (status, _, _, clients) =
									crate::profiles::presence(state, user.id, None);
								let status = crate::profiles::shown_status(state, user.id, status);
								if channel.kind == 1
									&& state.direct_typing(channel.id, std::time::Instant::now())
								{
									crate::profiles::typing_badge(
										&mut inner,
										avatar.rect,
										status,
										colors.sidebar,
									);
								} else if channel.kind == 1
									&& let Some(status) = status
								{
									crate::profiles::presence_badge(
										&mut inner,
										avatar.rect,
										status,
										clients,
										colors.sidebar,
									);
								}
								if channel.kind == 1 {
									crate::user_menu::show_with_pin(
										&avatar,
										state,
										user,
										crate::user_menu::Place::Conversation(channel.id),
										&mut self.profile,
										&mut self.user_action,
										Some(ShortcutView::new(
											&self.channel_preferences,
											shortcuts_available,
										)),
									);
								}
								// The avatar is part of the row: clicking it opens the conversation,
								// the profile stays behind the context menu and the header avatar.
								if enabled {
									self.preload.conversation(&avatar, || Some(channel.id));
								}
								if enabled && avatar.clicked() {
									selected = Some(channel.id);
								}
							} else {
								design::avatar(&mut inner, &channel.name, 32.0);
							}
						} else if !nested {
							let icon = match channel.kind {
								13 => crate::icons::Icon::Speaker,
								5 => crate::icons::Icon::Megaphone,
								15 | 16 => crate::icons::Icon::Forum,
								10..=12 => crate::icons::Icon::Thread,
								_ => crate::icons::Icon::Hash,
							};
							let (rect, _) = inner
								.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
							glyph = Some(rect);
							channel_marks::paint_glyph(
								inner.painter(),
								access,
								icon,
								rect,
								name_color.gamma_multiply(
									if (active || hovered) && !access.dim() {
										1.0
									} else {
										0.85
									},
								),
							);
						}
						let mut label =
							crate::emoji::presentation(state.conversation_name(channel))
								.into_owned();
						if !enabled && visible {
							label.push_str(" · unavailable");
						}
						let subtitle = if dm_list && channel.kind == 1 {
							channel.recipients.first().and_then(|user| {
								let (_, custom, activities, _) =
									crate::profiles::presence(state, user.id, None);
								crate::profiles::subtitle(custom, activities)
							})
						} else {
							(dm_list && channel.kind == 3).then(|| {
								format!(
									"{} {}",
									channel.recipients.len() + 1,
									language.text("members-count")
								)
							})
						};
						let direct_user = (dm_list && channel.kind == 1)
							.then(|| channel.recipients.first())
							.flatten();
						let in_voice =
							direct_user.is_some_and(|user| voice_users.contains(&user.id));
						let mut show_name = |ui: &mut egui::Ui| {
							ui.allocate_ui_with_layout(
								egui::vec2(ui.available_width(), 18.0),
								egui::Layout::left_to_right(egui::Align::Center),
								|ui| {
									ui.spacing_mut().item_spacing.x = 5.0;
									if let Some(user) = direct_user {
										let server_tag = user
											.primary_guild
											.as_deref()
											.filter(|_| !self.avatars.cosmetics.hide_clan_tags);
										let trailing =
											crate::profiles::server_tag_width(ui, server_tag)
												+ if server_tag.is_some() { 5.0 } else { 0.0 };
										crate::name_styles::in_row(hovered, || {
											crate::account_badge::name(
												ui,
												user,
												&label,
												15.0,
												(name_color, None, colors.sidebar),
												egui::Sense::hover(),
												trailing,
											)
										});
										if let Some(tag) = server_tag {
											crate::profiles::server_tag(
												ui,
												tag,
												&mut self.avatars,
												state.demo,
											);
										}
									} else {
										ui.add(
											egui::Label::new(
												design::medium(ui, &label, 15.0).color(name_color),
											)
											.truncate()
											.selectable(false),
										);
									}
								},
							);
						};
						if subtitle.is_some() || in_voice {
							inner.allocate_ui_with_layout(
								egui::vec2(inner.available_width(), 32.0),
								egui::Layout::top_down(egui::Align::Min),
								|ui| {
									ui.spacing_mut().item_spacing.y = 0.0;
									ui.spacing_mut().interact_size.y = 14.0;
									show_name(ui);
									ui.horizontal(|ui| {
										ui.spacing_mut().item_spacing.x = 4.0;
										crate::profiles::voice_badge(
											ui,
											in_voice,
											subtitle.is_some(),
										);
										if let Some(subtitle) = subtitle {
											ui.add(
												egui::Label::new(
													RichText::new(subtitle)
														.size(12.0)
														.color(colors.muted),
												)
												.truncate()
												.selectable(false),
											);
										}
									});
								},
							);
						} else {
							show_name(&mut inner);
						}
						let lane = channel_marks::trailing(access);
						let mut action_hot = false;
						if let Some(url) = &external {
							let mut open = ui.new_child(
								egui::UiBuilder::new()
									.max_rect(egui::Rect::from_center_size(
										row.right_center() - egui::vec2(18.0 + lane, 0.0),
										egui::Vec2::splat(28.0),
									))
									.layout(egui::Layout::left_to_right(egui::Align::Center)),
							);
							let btn = crate::icons::button(
								&mut open,
								crate::icons::Icon::External,
								28.0,
								&language.text("open-in-discord"),
							);
							action_hot |= btn.hovered()
								|| btn.has_focus()
								|| btn.clicked()
								|| btn.is_pointer_button_down_on();
							if btn.clicked() {
								self.timeline.browser_opening = Some(url.clone());
							}
						}
						if request {
							let mut ignore = ui.new_child(
								egui::UiBuilder::new()
									.max_rect(egui::Rect::from_center_size(
										row.right_center() - egui::vec2(18.0 + lane, 0.0),
										egui::Vec2::splat(28.0),
									))
									.layout(egui::Layout::left_to_right(egui::Align::Center)),
							);
							let btn = crate::icons::button(
								&mut ignore,
								crate::icons::Icon::Close,
								28.0,
								&language.text("message-request-ignore-tooltip"),
							);
							action_hot |= btn.hovered()
								|| btn.has_focus()
								|| btn.clicked()
								|| btn.is_pointer_button_down_on();
							if btn.clicked() {
								self.user_action = Some(crate::user_menu::Action::MessageRequest {
									channel: channel.id,
									accept: false,
								});
							}
						}
						if let Some(label) = new_label {
							let pos = row.right_center()
								- egui::vec2(8.0 + lane + label.size().x, label.size().y * 0.5);
							ui.painter().galley(pos, label, colors.muted);
						}
						if count > 0 {
							crate::notifications::badge(
								ui,
								row.right_center()
									- egui::vec2(
										20.0 + lane
											+ quick_action_width
											+ if external.is_some() || request {
												30.0
											} else {
												0.0
											},
										0.0,
									),
								count,
								if active {
									colors.selected
								} else if hovered {
									colors.hover
								} else {
									colors.sidebar
								},
							);
						}
						let mut action_clicked = false;
						if (show_channel_actions || channel_action_t > 0.01)
							&& (can_invite || can_edit)
						{
							let mut x = row.right() - 14.0 - lane;
							if can_edit {
								let edit = row_icon_button(
									ui,
									response.id.with("edit-channel"),
									egui::pos2(x, row.center().y),
									22.0,
									crate::icons::Icon::Gear,
									channel_action_t,
									true,
									false,
									&crate::i18n::translate("channel-menu-context-edit-channel"),
								);
								action_hot |= edit.hovered()
									|| edit.has_focus()
									|| edit.clicked()
									|| edit.is_pointer_button_down_on();
								if edit.clicked() {
									self.channel_menu.open_edit(state, channel.id);
									action_clicked = true;
								}
								x -= 22.0;
							}
							if can_invite && let Some(guild) = channel.guild {
								let invite = row_icon_button(
									ui,
									response.id.with("invite-channel"),
									egui::pos2(x, row.center().y),
									22.0,
									crate::icons::Icon::AddPeople,
									channel_action_t,
									true,
									false,
									&crate::i18n::translate(
										"channel-permissions-add-create-invite",
									),
								);
								action_hot |= invite.hovered()
									|| invite.has_focus()
									|| invite.clicked()
									|| invite.is_pointer_button_down_on();
								if invite.clicked() {
									self.channel_menu.invite_requested = Some((guild, channel.id));
									action_clicked = true;
								}
							}
						}
						if show_dm_close || dm_close_t > 0.01 {
							let close_enabled = if channel.kind == 1 {
								(state.demo || state.gateway_connected)
									&& !state.user_action_pending()
							} else {
								(state.demo || state.gateway_connected)
									&& !state.group_action_pending()
									&& !state.user_action_pending()
							};
							let close_label = crate::i18n::translate_if_key(if channel.kind == 1 {
								"user-menu-contents-close-dm"
							} else {
								"group-menu-menu-leave-group"
							});
							let close = row_icon_button(
								ui,
								response.id.with("dm-close"),
								row.right_center() - egui::vec2(16.0 + lane, 0.0),
								22.0,
								crate::icons::Icon::Close,
								dm_close_t,
								close_enabled,
								false,
								&close_label,
							);
							action_hot |= close.hovered()
								|| close.has_focus()
								|| close.clicked()
								|| close.is_pointer_button_down_on();
							if close.clicked() && close_enabled {
								if channel.kind == 1 {
									self.user_action =
										Some(crate::user_menu::Action::CloseDm(channel.id));
								} else {
									self.group_menu.open(state, channel, false);
								}
								action_clicked = true;
							}
						}
						if let Some(glyph) = glyph {
							channel_marks::paint(
								ui.painter(),
								access,
								row,
								glyph,
								name_color,
								true,
							);
						}
						let suppress_row_tooltip = channel_dragging
							|| action_hot
							|| action_clicked
							|| self.channel_menu.is_open()
							|| self.channel_menu.invite_requested.is_some();
						let response = if !suppress_row_tooltip {
							response.on_hover_text_with(|| {
								format!(
									"{} · {}{}{}",
									channel.name,
									crate::i18n::translate_if_key(kind_label(channel.kind)),
									channel_marks::label(access),
									if unread && !forum && state.channel_unread(channel).is_none() {
										" · Session activity; read sync unavailable"
									} else if count > 0 {
										" · Notification count may be a lower bound"
									} else if !visible {
										" · Unavailable with current permission information"
									} else {
										""
									}
								)
							})
						} else {
							response
						};
						response.widget_info(|| {
							egui::WidgetInfo::labeled(
								egui::Role::Button,
								enabled,
								format!(
									"{}{}{}; {} {}",
									channel.name,
									channel_marks::label(access),
									if unread {
										crate::i18n::translate("categories-channel-list-unread")
									} else {
										String::new()
									},
									count,
									crate::i18n::translate("categories-channel-list-notifications")
								),
							)
						});
						if channel.kind == 1
							&& let Some(user) = channel.recipients.first()
						{
							crate::user_menu::show_with_pin(
								&response,
								state,
								user,
								crate::user_menu::Place::Conversation(channel.id),
								&mut self.profile,
								&mut self.user_action,
								Some(ShortcutView::new(
									&self.channel_preferences,
									shortcuts_available,
								)),
							);
						}
						let view =
							ShortcutView::new(&self.channel_preferences, shortcuts_available);
						if !channel_dragging {
							if channel.kind == 3 && channel.guild.is_none() {
								self.group_menu.context(&response, state, channel, view);
							}
							if channel.guild.is_some() {
								self.channel_menu.context(&response, state, channel, view);
							}
							if enabled {
								self.preload.conversation(&response, || Some(channel.id));
							}
							if enabled && response.clicked() && !action_clicked {
								selected = Some(channel.id);
							}
							if !enabled
								&& response.clicked()
								&& let Some(url) = external
							{
								self.timeline.browser_opening = Some(url);
							}
						}
						paint_shelf_rule_with(ui, rect, is_shelf_row, next_is_shelf);
					}
				}
			}
		});
		self.channel_list_view = Some((output.inner_rect, output.state.unclamped_offset().y));
		if let Some((source_id, grab_offset_y, row_rect)) = pending_drag_start {
			if let Some(source) = state.channel(source_id)
				&& let Some(plan) = build_drag_plan(
					state,
					&self.channel_cache.rows,
					&self.channel_preferences,
					source,
				) {
				let header_total_h = banner_rows as f32 * row_height + events_h + browse_h;
				let prefix_rows_h: f32 = plan
					.prefix_rows
					.iter()
					.map(|r| cached_row_height(state, *r, row_height))
					.sum();
				let row_positions = seed_rest_positions(
					state,
					&self.channel_cache.rows,
					header_total_h + prefix_rows_h,
					plan.prefix_rows.len(),
					row_height,
				);
				let pointer_y = ui
					.input(|i| i.pointer.latest_pos().map(|p| p.y))
					.or_else(|| ui.ctx().pointer_hover_pos().map(|p| p.y))
					.unwrap_or_else(|| row_rect.top() + grab_offset_y);
				let guild = source.guild.or(self.guild).unwrap_or(Id(0));
				self.channel_cache.drag = Some(DragState {
					guild,
					source: source_id,
					grab_offset_y,
					last_pointer_y: pointer_y,
					last_time: now_time,
					initial_slot: plan.initial_slot,
					current_slot: plan.initial_slot,
					phase: DragPhase::Dragging,
					row_positions,
				});
				dest_screen_y = Some(row_rect.top());
				drag_plan = Some(plan);
				ui.ctx().request_repaint();
			} else {
				egui::DragAndDrop::clear_payload(ui.ctx());
			}
		}
		let mut paint_card: Option<(f32, f32, usize)> = None;
		if let Some(drag) = self.channel_cache.drag.as_mut() {
			let source_kind = committed_preview
				.as_ref()
				.and_then(|_| state.channel(drag.source).map(|c| c.kind))
				.or_else(|| drag_plan.as_ref().map(|p| p.source_kind))
				.unwrap_or(0);
			let carried_count = committed_preview.as_ref().map_or_else(
				|| drag_plan.as_ref().map_or(0, |p| p.carried.len()),
				|c| c.carried.len(),
			);
			let source_h = if voice_lane(source_kind) {
				34.0
			} else {
				row_height
			};
			let min_card_y = output.inner_rect.top() - 6.0;
			let max_card_y = (output.inner_rect.bottom() - source_h + 6.0).max(min_card_y);
			match &drag.phase {
				DragPhase::Dragging => {
					ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
					let card_y =
						(drag.last_pointer_y - drag.grab_offset_y).clamp(min_card_y, max_card_y);
					if pending_drag_start.is_none() && ui.input(|i| i.pointer.any_released()) {
						egui::DragAndDrop::take_payload::<ChannelDrag>(ui.ctx());
						if let Some(plan) = drag_plan.as_ref() {
							let slot = plan.slots[drag.current_slot];
							let move_cmd = state.channel(drag.source).and_then(|source| {
								slot_move(
									state,
									source,
									slot,
									drag.current_slot == drag.initial_slot,
								)
							});
							if let Some(change) = move_cmd {
								self.channel_move = Some((
									drag.source,
									client_core::channel_actions::Action::Move {
										parent: change.parent,
										position: change.position,
										lock_permissions: change.lock_permissions,
										shifts: change.shifts.clone(),
									},
								));
								let committed_rows =
									assemble_preview_rows(plan, drag.current_slot, true);
								let committed_order: Vec<RowKey> = committed_rows
									.iter()
									.filter_map(|r| match r {
										PreviewRow::Row(cr) => Some(cached_row_key(state, *cr)),
										PreviewRow::Placeholder { .. } => None,
									})
									.take(MAX_COMMITTED_ORDER_ROWS)
									.collect();
								let carried_keys: Vec<RowKey> = plan
									.carried
									.iter()
									.map(|cr| cached_row_key(state, *cr))
									.take(MAX_DRAG_ANIM_ROWS)
									.collect();
								drag.phase = DragPhase::Committing {
									started_at: if reduced {
										now_time - DRAG_SETTLE_SECS
									} else {
										now_time
									},
									from_y: card_y,
									release_frame: frame_nr,
									pending_cleared_at: None,
									expected_parent: change.parent,
									expected_position: change.position,
									expected_shifts: change.shifts,
									committed_order,
									carried_keys,
								};
								let release_card_y = if reduced {
									dest_screen_y.unwrap_or(card_y)
								} else {
									card_y
								};
								paint_card = Some((
									release_card_y,
									if reduced { 0.0 } else { 1.0 },
									carried_count,
								));
								ui.ctx().request_repaint();
							} else if reduced && !siblings_animating {
								self.channel_cache.drag = None;
							} else {
								drag.current_slot = drag.initial_slot;
								drag.phase = DragPhase::Returning {
									started_at: now_time,
									from_y: card_y,
								};
								paint_card = Some((card_y, 1.0, carried_count));
								ui.ctx().request_repaint();
							}
						}
					} else {
						let lift_t = ui.ctx().animate_bool_with_time(
							egui::Id::unique(("chan-drag-lift", drag.guild)),
							true,
							design::motion_time(ui, DRAG_LIFT_SECS),
						);
						paint_card = Some((card_y, lift_t.max(0.2), carried_count));
					}
				}
				DragPhase::Returning { started_at, from_y } => {
					let elapsed = (now_time - *started_at).max(0.0);
					let settle_t = drag.settle_progress(now_time, reduced);
					let eased = egui::emath::easing::cubic_out(settle_t);
					let target_y = dest_screen_y.unwrap_or(*from_y);
					if settle_t >= 1.0 && (!siblings_animating || elapsed >= 0.35) {
						self.channel_cache.drag = None;
					} else {
						if settle_t < 1.0 {
							paint_card = Some((
								egui::lerp(*from_y..=target_y, eased),
								1.0 - eased,
								carried_count,
							));
						}
						ui.ctx().request_repaint();
					}
				}
				DragPhase::Committing { from_y, .. } => {
					let settle_t = drag.settle_progress(now_time, reduced);
					let eased = egui::emath::easing::cubic_out(settle_t);
					let target_y = dest_screen_y.unwrap_or(*from_y);
					if settle_t < 1.0 {
						paint_card = Some((
							egui::lerp(*from_y..=target_y, eased),
							1.0 - eased,
							carried_count,
						));
						ui.ctx().request_repaint();
					} else if siblings_animating {
						ui.ctx().request_repaint();
					}
				}
			}
		}
		if let (Some((card_top_y, lift_strength, carried_count)), Some(drag)) =
			(paint_card, self.channel_cache.drag.as_ref())
			&& let Some(source) = state.channel(drag.source)
		{
			let source_h = if voice_lane(source.kind) {
				34.0
			} else {
				row_height
			};
			let x_range = list_x_range.unwrap_or_else(|| output.inner_rect.x_range());
			paint_drag_card(
				ui,
				state,
				source,
				carried_count,
				self.channel_preferences.category_collapsed(source.id),
				x_range,
				card_top_y,
				source_h,
				lift_strength,
				output.inner_rect.expand2(egui::vec2(4.0, 6.0)),
			);
		} else if self.channel_cache.drag.is_none()
			&& let Some(guild) = self.guild
		{
			ui.ctx().animate_bool_with_time(
				egui::Id::unique(("chan-drag-lift", guild)),
				false,
				0.0,
			);
		}
		if let Some(guild) = self.guild {
			let content_bottom =
				output.inner_rect.top() - output.state.unclamped_offset().y + output.content_size.y;
			if content_bottom < output.inner_rect.bottom() {
				let empty = egui::Rect::from_min_max(
					egui::pos2(
						output.inner_rect.left(),
						content_bottom.max(output.inner_rect.top()),
					),
					output.inner_rect.max,
				);
				let response = ui.interact(
					empty,
					ui.scope_id().with(("server-channel-area", guild)),
					crate::design::menu_anchor_sense(),
				);
				let mut next = hide_muted;
				self.channel_menu
					.sidebar_context(&response, state, guild, &mut next);
				if next != hide_muted {
					if let Some(channel) = state
						.channels
						.iter()
						.find(|channel| channel.guild == Some(guild) && state.can_view(channel.id))
						.map(|channel| channel.id)
					{
						self.channel_move = Some((
							channel,
							client_core::channel_actions::Action::HideMuted(next),
						));
					}
					self.channel_cache.invalidate();
				}
			}
		}
		ui.spacing_mut().item_spacing.y = previous_spacing;
		if !channel_dragging && output.inner_rect.height() > 64.0 {
			let mentions = self.collect_off_viewport_mentions(
				state,
				output.inner_rect,
				&rendered_range,
				&rendered_bounds,
				total_header_rows,
				banner_rows as f32 * row_height + events_h + browse_h,
				row_height,
				hide_muted,
			);
			let x_range = list_x_range.unwrap_or_else(|| output.inner_rect.x_range());
			let interactive = !self.channel_menu.is_open() && !egui::Popup::is_any_open(ui.ctx());
			let max_scroll = (output.content_size.y - output.inner_rect.height()).max(0.0);
			let mut clicked_jump: Option<(MentionTarget, bool)> = None;
			if mentions.above_count > 0
				&& let Some(target) = mentions.above_target
				&& mention_pill(
					ui,
					ui.scope_id().with(("mention-pill-above", self.guild)),
					x_range,
					output.inner_rect.top() + 8.0,
					mentions.above_count,
					true,
					interactive,
				) {
				selected = None;
				clicked_jump = Some((target, true));
			}
			if mentions.below_count > 0
				&& let Some(target) = mentions.below_target
				&& mention_pill(
					ui,
					ui.scope_id().with(("mention-pill-below", self.guild)),
					x_range,
					output.inner_rect.bottom() - 32.0,
					mentions.below_count,
					false,
					interactive,
				) {
				selected = None;
				clicked_jump = Some((target, false));
			}
			if let Some((target, up)) = clicked_jump {
				if let Some(cat_id) = target.expand_category {
					if matches!(
						self.channel_preferences
							.set_category_collapsed(cat_id, false),
						model::PreferenceEdit::Changed
					) {
						self.channel_preferences_changed = true;
					}
					self.channel_cache.key = None;
				}
				let target_y = if up {
					(target.row_y + target.child_offset - row_height).max(0.0)
				} else {
					let desired = target.row_bottom + target.child_offset + row_height
						- output.inner_rect.height();
					if target.expand_category.is_some() {
						desired.max(0.0)
					} else {
						desired.clamp(0.0, max_scroll)
					}
				};
				self.channel_cache.mention_scroll = Some(MentionScroll {
					guild: self.guild,
					from_y: output.state.clamped_offset().y,
					target_y,
					started_at: now_time,
				});
				ui.ctx().request_repaint();
			}
		}
		selected
	}

	#[allow(clippy::too_many_arguments)]
	fn collect_off_viewport_mentions(
		&self,
		state: &State,
		inner: egui::Rect,
		rendered_range: &std::ops::Range<usize>,
		rendered_bounds: &[(usize, f32, f32)],
		total_header_rows: usize,
		header_y: f32,
		row_height: f32,
		hide_muted: bool,
	) -> OffViewportMentions {
		const EDGE_PAD: f32 = 8.0;
		#[derive(Clone, Copy, PartialEq, Eq)]
		enum RowPos {
			Above,
			Visible,
			Below,
		}
		let classify = |list_index: usize| {
			if let Some((_, top, bottom)) =
				rendered_bounds.iter().find(|(i, _, _)| *i == list_index)
			{
				if *bottom <= inner.top() + EDGE_PAD {
					RowPos::Above
				} else if *top >= inner.bottom() - EDGE_PAD {
					RowPos::Below
				} else {
					RowPos::Visible
				}
			} else if list_index < rendered_range.start {
				RowPos::Above
			} else {
				RowPos::Below
			}
		};
		let mut above_count = 0u32;
		let mut above_target = None;
		let mut below_count = 0u32;
		let mut below_target = None;
		let mut seen = BTreeSet::new();
		let focus = focused_channel_parent(state);
		let mut cur_y = header_y;
		for (r_idx, &row) in self.channel_cache.rows.iter().enumerate() {
			let h = cached_row_height(state, row, row_height);
			let row_y = cur_y;
			let row_bottom = cur_y + h;
			cur_y = row_bottom;
			let pos = classify(total_header_rows + r_idx);
			match row {
				CachedRow::Channel(idx, _, _) => {
					let ch = &state.channels[idx];
					if !seen.insert(ch.id) {
						continue;
					}
					let count = channel_mention_count(state, ch);
					if count == 0 {
						continue;
					}
					let target = MentionTarget {
						row_y,
						row_bottom,
						child_offset: 0.0,
						expand_category: None,
					};
					match pos {
						RowPos::Above => {
							above_count = above_count.saturating_add(count);
							above_target = Some(target);
						}
						RowPos::Below => {
							below_count = below_count.saturating_add(count);
							below_target.get_or_insert(target);
						}
						RowPos::Visible => {}
					}
				}
				CachedRow::Category(cat_idx, _) => {
					let cat = &state.channels[cat_idx];
					if !self.channel_preferences.category_collapsed(cat.id)
						|| pos == RowPos::Visible
					{
						continue;
					}
					let mut children: Vec<&Channel> = state
						.channels
						.iter()
						.filter(|c| {
							c.guild == cat.guild
								&& c.parent_id == Some(cat.id)
								&& !matches!(c.kind, 4 | 10..=12)
								&& (self.show_hidden_channels || state.can_view(c.id))
								&& state.channel_listed(c)
								&& !channel_hidden_by_mute(state, c, focus, hide_muted)
						})
						.collect();
					children.sort_unstable_by_key(|c| sidebar_rank(c));
					let mut cat_mentions = 0u32;
					let mut child_offset = 0.0f32;
					let mut found_child = false;
					let mut acc_y = 0.0f32;
					for ch in children {
						if !seen.insert(ch.id) {
							continue;
						}
						let child_h = if voice_lane(ch.kind) {
							34.0
						} else {
							row_height
						};
						let m = channel_mention_count(state, ch);
						if m > 0 {
							cat_mentions = cat_mentions.saturating_add(m);
							if !found_child {
								child_offset = acc_y + child_h;
								found_child = true;
							}
						}
						acc_y += child_h;
					}
					if cat_mentions == 0 {
						continue;
					}
					let target = MentionTarget {
						row_y,
						row_bottom,
						child_offset,
						expand_category: Some(cat.id),
					};
					match pos {
						RowPos::Above => {
							above_count = above_count.saturating_add(cat_mentions);
							above_target = Some(target);
						}
						RowPos::Below => {
							below_count = below_count.saturating_add(cat_mentions);
							below_target.get_or_insert(target);
						}
						RowPos::Visible => {}
					}
				}
				_ => {}
			}
		}
		OffViewportMentions {
			above_count,
			above_target,
			below_count,
			below_target,
		}
	}
}

/// Offline regression check for attachment permission and opened-thread ordering.
#[cfg(feature = "demo")]
pub fn debug_thread_navigation_check(state: &mut State) {
	let parent = Id(26);
	state.auth = client_core::auth::AuthState::Authenticated;
	state.gateway_connected = true;
	state.select(parent);
	let visible = |state: &State| {
		rows(
			state,
			Scope::Guild(Id(10)),
			&Roster::default(),
			&BTreeSet::new(),
			false,
			false,
		)
		.into_iter()
		.filter_map(|row| match row {
			Row::Channel(c, _, true) if c.parent_id == Some(parent) => Some(c.id),
			_ => None,
		})
		.collect::<Vec<_>>()
	};
	assert!(visible(state).is_empty(), "Loaded threads are not visits");
	let template = state.channel(Id(27)).unwrap().clone();
	for id in 1000..1005 {
		let client_core::Command::CreatePost {
			request,
			attachments,
			..
		} = state
			.create_post_with_attachments(parent, "Image post", "", &["synthetic.png"], &[])
			.unwrap()
		else {
			panic!("Expected post command")
		};
		assert_eq!(attachments, ["synthetic.png"]);
		assert!(
			!state.can_create_post(parent),
			"Duplicate submissions stay blocked"
		);
		assert!(
			state.can_attach_post(parent),
			"Pending post must allow its upload"
		);
		state.gateway_connected = false;
		assert!(!state.can_attach_post(parent));
		state.gateway_connected = true;
		let mut post = template.clone();
		post.id = Id(id);
		state.apply_post(parent, request, Ok(post));
		let created = state.posting.created.take().unwrap();
		assert!(
			state
				.forum_posts(parent)
				.iter()
				.any(|post| post.id == created)
		);
		state.select(created);
		assert_eq!(
			visible(state),
			[created],
			"The open post lists even unjoined"
		);
		state.select(parent);
	}
	assert!(visible(state).is_empty(), "Opening a post does not join it");
	let now = now_ms();
	let changes = (1000..1005)
		.map(|id| model::threads::Change {
			id: Id(id),
			member: model::Patch::Value(model::threads::Member {
				joined: now - 5_000 + id as i64,
				muted: false,
				mute_end: None,
			}),
			meta: Some(model::threads::Meta {
				auto_archive_minutes: 60,
				activity: now,
			}),
			pinned: Some(false),
		})
		.collect();
	state.apply(client_core::Envelope {
		generation: state.generation,
		event: client_core::Event::ThreadInfo {
			guild: Id(10),
			changes,
		},
	});
	let joined = [Id(1004), Id(1003), Id(1002), Id(1001), Id(1000)];
	assert_eq!(visible(state), joined);
	state.select(Id(1002));
	assert_eq!(
		visible(state),
		joined,
		"Selecting a joined post keeps its row"
	);
	state.select(Id(1000));
	assert_eq!(visible(state), joined);
	println!(
		"Thread debug check passed: image post dispatch permission, created posts, open and joined threads, newest join first."
	);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_direct_message_heading_offers_new_message_at_the_far_right() {
		const WIDTH: f32 = 320.0;
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let click = |pos: egui::Pos2| {
			let mut clicked = false;
			for (moved, pressed) in [(true, false), (false, true), (false, false)] {
				let mut events = vec![];
				if moved {
					events.push(egui::Event::PointerMoved(pos));
				} else {
					events.push(egui::Event::PointerButton {
						pos,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: egui::Modifiers::NONE,
					});
				}
				let output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(WIDTH, 44.0),
						)),
						events,
						..Default::default()
					},
					|ui| {
						let (rect, hit) = eyebrow_row(ui, "Direct Messages", 44.0, true);
						clicked = hit;
						assert!(
							(rect.width() - WIDTH).abs() < 1.0,
							"the heading row spans the list, not its caption: {}",
							rect.width()
						);
					},
				);
				output.drop_without_applying_deltas();
			}
			clicked
		};
		// The button is drawn at the right end of the row, not on top of the caption.
		assert!(
			click(egui::pos2(WIDTH - 12.0, 22.0)),
			"the plus is at the far right"
		);
		assert!(
			!click(egui::pos2(120.0, 22.0)),
			"the caption itself is not a button"
		);
	}

	#[test]
	fn channel_rows_reuse_guild_messages_and_invalidate_on_navigation_changes() {
		let mut state = test_support::demo_state();
		let selected = state.selected.unwrap();
		let mut view = MessagingUi {
			guild: state.channel(selected).unwrap().guild,
			..Default::default()
		};
		let ctx = egui::Context::default();
		let frame = |view: &mut MessagingUi, state: &mut State| {
			ctx.run_ui(egui::RawInput::default(), |ui| {
				view.channel_list(ui, state);
			})
			.drop_without_applying_deltas();
		};
		frame(&mut view, &mut state);
		let key = view.channel_cache.key;
		let rows = view.channel_cache.rows.as_ptr();
		assert!(!view.channel_cache.rows.is_empty());
		for id in 1_000_000..1_000_010 {
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::Message(test_support::message(id, selected)),
			});
			frame(&mut view, &mut state);
			assert!(view.channel_cache.key == key);
			assert_eq!(view.channel_cache.rows.as_ptr(), rows);
		}
		// Account navigation may be changed directly by local helpers or fixtures.
		state.channels.reverse();
		state.invalidate_navigation();
		frame(&mut view, &mut state);
		assert!(view.channel_cache.key != key);
		for row in &view.channel_cache.rows {
			if let CachedRow::Channel(index, ..) = row {
				assert_eq!(state.channels[*index].guild, view.guild);
			}
		}
		let key = view.channel_cache.key;
		state.gateway_connected = !state.gateway_connected;
		frame(&mut view, &mut state);
		assert!(view.channel_cache.key != key);
		let key = view.channel_cache.key;
		state.revision += 1;
		frame(&mut view, &mut state);
		assert!(view.channel_cache.key != key);
		let direct = state
			.channels
			.iter()
			.find(|c| c.guild.is_none())
			.unwrap()
			.id;
		view.guild = None;
		frame(&mut view, &mut state);
		let key = view.channel_cache.key;
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::Message(test_support::message(2_000_000, direct)),
		});
		frame(&mut view, &mut state);
		assert!(
			view.channel_cache.key != key,
			"DM activity changes row order"
		);
	}

	#[test]
	fn collapsed_category_reveals_only_the_unread_channel_until_acknowledged() {
		use client_core::{Envelope, Event, read_state};
		let mut state = test_support::demo_state();
		state.guilds[0].id = Id(100);
		state.channels = vec![
			channel(4, 4, 0, None),
			channel(7, 0, 0, Some(Id(4))),
			channel(9, 0, 1, Some(Id(4))),
		];
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		let apply = |state: &mut State, event| {
			state.apply(Envelope {
				generation: state.generation,
				event,
			})
		};
		apply(
			&mut state,
			Event::ReadState(read_state::Event::Snapshot {
				entries: Some(vec![(Id(7), Some(Id(1000)), 0), (Id(9), Some(Id(1000)), 0)]),
				version: Some(2),
				partial: false,
			}),
		);
		let mut view = MessagingUi {
			guild: Some(Id(100)),
			channel_preferences: model::ChannelPreferences {
				collapsed_categories: vec![Id(4)],
				..Default::default()
			},
			..Default::default()
		};
		let ctx = egui::Context::default();
		let frame = |view: &mut MessagingUi, state: &mut State| {
			ctx.run_ui(egui::RawInput::default(), |ui| {
				view.channel_list(ui, state);
			})
			.drop_without_applying_deltas();
		};
		frame(&mut view, &mut state);
		assert!(view.channel_cache.order.is_empty());
		apply(
			&mut state,
			Event::Message(test_support::message(1001, Id(7))),
		);
		frame(&mut view, &mut state);
		assert_eq!(view.channel_cache.order, [Id(7)]);
		let key = view.channel_cache.key;
		apply(
			&mut state,
			Event::Message(test_support::message(1003, Id(7))),
		);
		frame(&mut view, &mut state);
		assert!(
			view.channel_cache.key == key,
			"already-unread traffic keeps the row cache"
		);
		apply(
			&mut state,
			Event::ReadState(read_state::Event::Ack {
				channel: Id(7),
				message: Some(Id(1003)),
				manual: false,
				mention_count: Some(0),
				version: Some(3),
			}),
		);
		frame(&mut view, &mut state);
		assert!(view.channel_cache.order.is_empty());
		assert!(view.channel_preferences.category_collapsed(Id(4)));
	}

	#[test]
	fn shortcuts_survive_collapsed_categories_without_duplicates_or_orphan_threads() {
		let mut state = test_support::demo_state();
		state.guilds[0].id = Id(100);
		state.channels = vec![
			channel(4, 4, 0, None),
			channel(7, 0, 0, Some(Id(4))),
			channel(8, 11, 0, Some(Id(7))),
			channel(9, 0, 1, Some(Id(4))),
		];
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		state.select(Id(8));
		let preferences = model::ChannelPreferences {
			pinned: vec![Id(7)],
			favorites: vec![Id(7), Id(9)],
			..Default::default()
		};
		let scope = Scope::Guild(Id(100));
		let ids = |rows: &[Row<'_>]| {
			rows.iter()
				.filter_map(|row| match row {
					Row::Channel(channel, ..) => Some(channel.id),
					_ => None,
				})
				.collect::<Vec<_>>()
		};
		for collapsed in [BTreeSet::new(), BTreeSet::from([Id(4)])] {
			let roster = Roster::build(&state, &preferences, scope, false);
			let output = rows(&state, scope, &roster, &collapsed, false, false);
			let found = ids(&output);
			assert_eq!(found.iter().filter(|id| **id == Id(7)).count(), 1);
			assert_eq!(found.iter().filter(|id| **id == Id(9)).count(), 1);
			assert!(matches!(output[0], Row::Heading(Heading::Favorites)));
			assert!(matches!(
				output[2],
				Row::Channel(c, Slot::Roster(Shortcut::Favorite), true) if c.id == Id(8)
			));
			assert!(output.iter().all(|row| {
				!matches!(row, Row::Channel(c, Slot::Tree, _) if matches!(c.id, Id(7) | Id(9)))
			}));
		}
		// Favorites follow the opt-in channel list like the rest of the sidebar.
		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![client_core::notifications::Setting {
					overrides_known: true,
					guild: Some(Id(100)),
					channels: vec![(Id(7), None, None)],
					flags: Some(client_core::channel_list::OPT_IN_CHANNELS_ON),
					channel_flags: vec![(Id(7), client_core::channel_list::OPT_IN_ENABLED)],
					..Default::default()
				}],
				replace: true,
			})
			.unwrap();
		let roster = Roster::build(&state, &preferences, scope, false);
		assert_eq!(roster.sections()[0].channels.len(), 1);
		assert!(!roster.lifted(Id(9)));
		state.permissions = Default::default();
		assert!(
			Roster::build(&state, &preferences, scope, false)
				.sections()
				.is_empty()
		);
	}
	fn channel(id: u64, kind: u8, position: i32, parent_id: Option<Id>) -> Channel {
		Channel {
			user_limit: None,
			slowmode: 0,
			last_message: None,
			id: Id(id),
			guild: Some(Id(100)),
			parent_id,
			position,
			name: format!("Synthetic {id}"),
			kind,
			recipients: vec![],
			member_list_id: None,
			tags: None,
			message_count: None,
			icon: None,
		}
	}
	#[test]
	fn channel_drop_reorders_and_syncs_new_category_permissions() {
		let state = State {
			channels: vec![
				channel(1, 0, 1, Some(Id(10))),
				channel(2, 0, 0, Some(Id(20))),
				channel(3, 0, 1, Some(Id(20))),
			],
			..State::default()
		};
		let source = channel(1, 0, 1, Some(Id(10)));
		let between = DragSlot {
			parent: Some(Id(20)),
			before: Some(Id(3)),
			after: Some(Id(2)),
			collapsed_category: false,
			placeholder_index: 2,
		};
		let outcome = slot_move(&state, &source, between, false).unwrap();
		assert_eq!(outcome.parent, Some(Id(20)));
		assert_eq!(outcome.position, 1);
		assert!(outcome.lock_permissions);
		assert_eq!(outcome.shifts, vec![(Id(3), 2)]);

		let same_parent = channel(3, 0, 1, Some(Id(20)));
		let first_in_cat = DragSlot {
			parent: Some(Id(20)),
			before: Some(Id(2)),
			after: None,
			collapsed_category: false,
			placeholder_index: 1,
		};
		let reorder = slot_move(&state, &same_parent, first_in_cat, false).unwrap();
		assert_eq!(reorder.position, 0);
		assert!(!reorder.lock_permissions);
		assert_eq!(reorder.shifts, vec![(Id(2), 1)]);

		let first = channel(2, 0, 0, Some(Id(20)));
		let noop_slot = DragSlot {
			parent: Some(Id(20)),
			before: Some(Id(3)),
			after: None,
			collapsed_category: false,
			placeholder_index: 1,
		};
		assert!(slot_move(&state, &first, noop_slot, false).is_none());
		assert!(slot_move(&state, &same_parent, first_in_cat, true).is_none());
	}
	#[test]
	fn category_drop_reorders_sibling_categories() {
		let mut cat1 = channel(10, 4, 0, None);
		cat1.guild = Some(Id(100));
		let mut cat2 = channel(20, 4, 1, None);
		cat2.guild = Some(Id(100));
		let state = State {
			channels: vec![cat1.clone(), cat2.clone()],
			..State::default()
		};
		let after_cat2 = DragSlot {
			parent: None,
			before: None,
			after: Some(Id(20)),
			collapsed_category: false,
			placeholder_index: 1,
		};
		let outcome = slot_move(&state, &cat1, after_cat2, false).unwrap();
		assert_eq!(outcome.parent, None);
		assert_eq!(outcome.position, 1);
		assert!(!outcome.lock_permissions);
		assert_eq!(outcome.shifts, vec![(Id(20), 0)]);

		let before_cat2 = DragSlot {
			parent: None,
			before: Some(Id(20)),
			after: None,
			collapsed_category: false,
			placeholder_index: 0,
		};
		assert!(slot_move(&state, &cat1, before_cat2, false).is_none());
		assert!(slot_move(&state, &cat1, after_cat2, true).is_none());
	}
	#[test]
	fn live_channel_drag_reorders_preview_without_emitting_moves_until_release() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::chat_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let cat1 = Id(910);
		let cat2 = Id(911);
		let t1 = Id(920);
		let t2 = Id(921);
		let t3 = Id(922);
		let mk = |id, kind, pos, parent, name: &str| {
			let mut ch = channel(id, kind, pos, parent);
			ch.guild = Some(Id(10));
			ch.name = name.into();
			ch
		};
		state.channels = vec![
			mk(cat1.0, 4, 0, None, "First Category"),
			mk(t1.0, 0, 0, Some(cat1), "alpha"),
			mk(t2.0, 0, 1, Some(cat1), "beta"),
			mk(cat2.0, 4, 1, None, "Second Category"),
			mk(t3.0, 0, 0, Some(cat2), "gamma"),
		];
		state.invalidate_navigation();
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			guild.owner = state.user.as_ref().map(|u| u.id);
		}
		state.permissions.replace(permissions).unwrap();
		state.select(t1);

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let mut time = 1.0_f64;
		let mut frame = |view: &mut MessagingUi, state: &mut State, events: Vec<egui::Event>| {
			time += 0.03;
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(260.0, 600.0),
					)),
					events,
					..Default::default()
				},
				|ui| {
					view.channel_list(ui, state);
				},
			);
			output.drop_without_applying_deltas();
		};
		let move_btn = |pos, pressed| {
			vec![egui::Event::PointerButton {
				pos,
				button: egui::PointerButton::Primary,
				pressed,
				modifiers: egui::Modifiers::NONE,
			}]
		};

		frame(&mut view, &mut state, vec![]);
		let start_pos = egui::pos2(100.0, 54.0);
		frame(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(start_pos)],
		);
		frame(&mut view, &mut state, move_btn(start_pos, true));
		for y in [64.0, 96.0] {
			frame(
				&mut view,
				&mut state,
				vec![egui::Event::PointerMoved(egui::pos2(100.0, y))],
			);
			assert!(
				view.channel_move.is_none(),
				"dragging must never emit a channel move before mouse release"
			);
		}
		let drag = view
			.channel_cache
			.drag
			.as_ref()
			.expect("drag state active while holding channel");
		assert!(
			drag.current_slot > drag.initial_slot,
			"preview slot must advance past sibling while dragging"
		);

		frame(
			&mut view,
			&mut state,
			vec![egui::Event::Key {
				key: egui::Key::Escape,
				physical_key: None,
				pressed: true,
				repeat: false,
				modifiers: egui::Modifiers::NONE,
			}],
		);
		assert!(view.channel_move.is_none());
		assert!(egui::DragAndDrop::payload::<ChannelDrag>(&ctx).is_none());
		frame(
			&mut view,
			&mut state,
			move_btn(egui::pos2(100.0, 96.0), false),
		);
		for _ in 0..8 {
			frame(&mut view, &mut state, vec![]);
		}
		assert!(view.channel_move.is_none());

		frame(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(start_pos)],
		);
		frame(&mut view, &mut state, move_btn(start_pos, true));
		frame(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(egui::pos2(100.0, 62.0))],
		);
		assert!(view.channel_move.is_none());
		frame(
			&mut view,
			&mut state,
			move_btn(egui::pos2(100.0, 62.0), false),
		);
		assert!(view.channel_move.is_none());
		for _ in 0..8 {
			frame(&mut view, &mut state, vec![]);
		}

		frame(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(start_pos)],
		);
		frame(&mut view, &mut state, move_btn(start_pos, true));
		for y in [64.0, 96.0, 134.0] {
			frame(
				&mut view,
				&mut state,
				vec![egui::Event::PointerMoved(egui::pos2(100.0, y))],
			);
			assert!(view.channel_move.is_none());
		}
		frame(
			&mut view,
			&mut state,
			move_btn(egui::pos2(100.0, 134.0), false),
		);
		let (moved_id, action) = view
			.channel_move
			.take()
			.expect("valid drop must emit one move command on release");
		assert_eq!(moved_id, t1);
		assert_eq!(
			action,
			client_core::channel_actions::Action::Move {
				parent: Some(cat2),
				position: 0,
				lock_permissions: true,
				shifts: vec![(t3, 1)],
			}
		);
		let client_core::Command::ChannelAction {
			guild,
			channel: cmd_chan,
			request,
			..
		} = state
			.request_channel_action(moved_id, action)
			.expect("client-core accepts move action")
		else {
			panic!("expected ChannelAction command");
		};
		let t1_key = RowKey::Channel(t1, Slot::Tree, false);
		for _ in 0..8 {
			frame(&mut view, &mut state, vec![]);
			let drag = view
				.channel_cache
				.drag
				.as_ref()
				.expect("drag stays active while pending");
			let visual_y = drag
				.row_positions
				.iter()
				.find(|(k, _)| *k == t1_key)
				.map(|(_, y)| *y)
				.expect("moved channel keeps tracked visual position");
			assert!(
				(visual_y - 108.0).abs() < 0.5,
				"moved channel must stay at destination (108.0), got {visual_y}"
			);
		}
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::ChannelChanged(model::ChannelPatch {
				id: t3,
				user_limit: model::Patch::Absent,
				slowmode: model::Patch::Absent,
				name: model::Patch::Absent,
				icon: model::Patch::Absent,
				last_message: model::Patch::Absent,
				parent_id: model::Patch::Absent,
				position: model::Patch::Value(1),
				kind: model::Patch::Absent,
				message_count: model::Patch::Absent,
				tags: model::Patch::Absent,
			}),
		});
		frame(&mut view, &mut state, vec![]);
		assert!(
			view.channel_cache.drag.is_some(),
			"staggered sibling update must keep committed order pinned until move completes"
		);
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::ChannelAction(
				client_core::channel_actions::Event::Finished {
					guild,
					channel: cmd_chan,
					request,
					result: Ok(client_core::channel_actions::Outcome::Moved),
				},
			),
		});
		frame(&mut view, &mut state, vec![]);
		assert!(view.channel_cache.drag.is_none());
		assert_eq!(state.channel(t1).unwrap().parent_id, Some(cat2));
	}
	#[test]
	fn hidden_channels_are_opt_in() {
		let state = State {
			channels: vec![channel(1, 0, 0, None)],
			..State::default()
		};
		assert!(!MessagingUi::default().show_hidden_channels);
		let list = |show_hidden| {
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				show_hidden,
				false,
			)
		};
		assert!(list(false).is_empty());
		assert_eq!(list(true).len(), 1);
	}
	#[test]
	fn categories_without_visible_children_follow_hidden_visibility() {
		let mut state = test_support::demo_state();
		state.guilds[0].id = Id(100);
		state.channels = vec![channel(4, 4, 0, None), channel(7, 0, 0, Some(Id(4)))];
		state.invalidate_navigation();
		let mut permissions = test_support::permission_snapshot(&state);
		permissions.channels.retain(|c| c.id != Id(7));
		for guild in &mut permissions.guilds {
			if let Some(roles) = &mut guild.roles {
				for role in roles {
					role.bits &= !model::permissions::MANAGE_CHANNELS;
				}
			}
		}
		state.permissions.replace(permissions).unwrap();
		assert!(state.can_view(Id(4)));
		assert!(!state.can_manage_channel(Id(4)));
		assert!(!state.can_view(Id(7)));
		assert!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				false,
				false,
			)
			.is_empty()
		);
		assert_eq!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				true,
				false,
			)
			.len(),
			2
		);
		state.channels.retain(|c| c.id != Id(7));
		assert!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				false,
				false,
			)
			.is_empty()
		);
		assert!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				true,
				false,
			)
			.is_empty()
		);
		// Channel managers see empty categories even without Show hidden channels,
		// unless opt-in mode explicitly unlists the category.
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		assert!(state.can_manage_channel(Id(4)));
		assert!(matches!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				false,
				false,
			)
			.as_slice(),
			[Row::Category(_, 0)]
		));
		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![client_core::notifications::Setting {
					overrides_known: true,
					guild: Some(Id(100)),
					flags: Some(client_core::channel_list::OPT_IN_CHANNELS_ON),
					..Default::default()
				}],
				replace: true,
			})
			.unwrap();
		assert!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::new(),
				false,
				false,
			)
			.is_empty()
		);
		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![],
				replace: true,
			})
			.unwrap();
		state.channels.push(channel(7, 0, 0, Some(Id(4))));
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		assert!(matches!(
			rows(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&BTreeSet::from([Id(4)]),
				false,
				false,
			)
			.as_slice(),
			[Row::Category(_, 1)]
		));
	}

	/// Regression: the DM heading carries New Message, so it stays without unpinned DMs.
	#[test]
	fn the_direct_message_heading_stays_when_no_unpinned_dms_remain() {
		let mut state = test_support::demo_state();
		state.channels.retain(|c| c.guild.is_some());
		let heading_last = |state: &State, preferences: &model::ChannelPreferences| {
			let roster = Roster::build(state, preferences, Scope::Home, false);
			let output = rows(state, Scope::Home, &roster, &BTreeSet::new(), false, false);
			matches!(output.last(), Some(Row::Heading(Heading::DirectMessages)))
		};
		assert!(heading_last(&state, &Default::default()), "no DMs at all");
		let mut dm = channel(30, 1, 0, None);
		dm.guild = None;
		state.channels.push(dm);
		let pinned = model::ChannelPreferences {
			pinned: vec![Id(30)],
			..Default::default()
		};
		assert!(heading_last(&state, &pinned), "every DM is pinned");
	}

	#[test]
	fn direct_and_group_messages_follow_activity_together() {
		let mut state = test_support::demo_state();
		state.channels.retain(|c| c.guild.is_some());
		for (id, kind, latest) in [
			(30, 1, Some(100)),
			(31, 1, Some(300)),
			(32, 3, Some(200)),
			(33, 3, None),
			(34, 1, None),
			(35, 3, Some(300)),
		] {
			let mut dm = channel(id, kind, 0, None);
			dm.guild = None;
			dm.last_message = latest.map(Id);
			state.channels.push(dm);
		}
		let order = |state: &State| {
			rows(
				state,
				Scope::Home,
				&Roster::default(),
				&BTreeSet::new(),
				true,
				false,
			)
			.into_iter()
			.filter_map(|row| match row {
				Row::Channel(channel, ..) => Some(channel.id.0),
				_ => None,
			})
			.collect::<Vec<_>>()
		};
		assert_eq!(order(&state), [35, 31, 32, 30, 34, 33]);
		for latest in [model::Patch::Value(Id(90)), model::Patch::Null] {
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::ReadState(client_core::read_state::Event::Latest(vec![
					(Id(30), latest),
				])),
			});
			assert_eq!(order(&state), [35, 31, 32, 30, 34, 33]);
		}
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::Message(test_support::message(400, Id(32))),
		});
		assert_eq!(order(&state), [32, 35, 31, 30, 34, 33]);
		// Delayed older messages and deletion must not undo recent activity.
		for event in [
			client_core::Event::Message(test_support::message(150, Id(32))),
			client_core::Event::Delete {
				channel: Id(32),
				id: Id(400),
			},
			client_core::Event::Delete {
				channel: Id(35),
				id: Id(300),
			},
			client_core::Event::DeleteBulk {
				channel: Id(31),
				ids: vec![Id(300)],
			},
		] {
			state.apply(client_core::Envelope {
				generation: state.generation,
				event,
			});
			assert_eq!(order(&state), [32, 35, 31, 30, 34, 33]);
		}
		assert_eq!(state.selected, Some(Id(20)));
		let Some(client_core::Command::History { request, .. }) = state.select(Id(30)) else {
			panic!("Synthetic DM requests history");
		};
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::History {
				channel: Id(30),
				request,
				older: false,
				messages: vec![],
			},
		});
		state
			.drafts
			.insert(Id(30), "Synthetic outgoing activity".into());
		let Some(client_core::Command::Send { nonce, .. }) = state.prepare_send() else {
			panic!("Synthetic DM can send");
		};
		assert_eq!(order(&state), [32, 35, 31, 30, 34, 33]);
		let mut sent = test_support::message(600, Id(30));
		sent.nonce = Some(nonce.clone());
		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::SendResult {
				nonce,
				result: Ok(sent),
			},
		});
		assert_eq!(order(&state), [30, 32, 35, 31, 34, 33]);
		assert_eq!(state.selected, Some(Id(30)));
		state.channels.retain(|c| c.guild.is_some());
		assert!(order(&state).is_empty());
	}
	#[test]
	fn unsupported_channel_opens_confirmation_by_keyboard_without_selecting() {
		let mut state = State {
			user: Some(model::User {
				id: Id(2),
				name: "Synthetic".into(),
				avatar: None,
				webhook: false,
				kind: Default::default(),
				discriminator: 0,
				primary_guild: None,
				cosmetics: None,
			}),
			guilds: vec![model::Guild {
				banner: None,
				default_message_notifications: None,
				stickers: None,
				id: Id(100),
				name: "Synthetic".into(),
				icon: None,
				emojis: None,
			}],
			channels: vec![channel(9, 14, 0, None)],
			demo: true,
			..State::default()
		};
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		let mut view = MessagingUi {
			guild: Some(Id(100)),
			..Default::default()
		};
		for permitted in [true, false] {
			if !permitted {
				state.permissions = Default::default();
			}
			view.timeline.browser_opening = None;
			let ctx = egui::Context::default();
			for key in [egui::Key::Tab, egui::Key::Enter] {
				let output = ctx.run_ui(
					egui::RawInput {
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(240.0, 180.0),
						)),
						events: vec![egui::Event::Key {
							key,
							physical_key: None,
							pressed: true,
							repeat: false,
							modifiers: egui::Modifiers::NONE,
						}],
						..Default::default()
					},
					|ui| {
						assert!(view.channel_list(ui, &mut state).is_none());
						assert!(ui.min_rect().right() <= ui.max_rect().right() + 1.0);
					},
				);
				assert!(output.platform_output.commands.is_empty());
				output.drop_without_applying_deltas();
			}
			assert_eq!(
				view.timeline.browser_opening.as_deref(),
				permitted.then_some("https://discord.com/channels/100/9")
			);
			assert!(state.selected.is_none());
		}
		view.timeline.browser_opening = Some("https://discord.com/channels/100/9".into());
		view.clear();
		assert!(view.timeline.browser_opening.is_none());
	}

	#[test]
	fn collapsed_categories_follow_service_order_selection_and_buttons() {
		let channels = vec![
			channel(8, 0, 2, Some(Id(4))),
			channel(4, 4, 1, None),
			channel(7, 0, 2, Some(Id(4))),
			channel(9, 2, 0, Some(Id(5))),
			channel(5, 4, 2, None),
			channel(3, 0, 0, Some(Id(99))),
			channel(2, 0, 1, None),
		];
		let ids = |rows: Vec<Row<'_>>| {
			rows.into_iter()
				.map(|r| match r {
					Row::Channel(c, ..) | Row::Category(c, _) => c.id.0,
					Row::Participant(entry) => entry.participant.user.0,
					Row::Heading(..) | Row::Requests(..) => 0,
				})
				.collect::<Vec<_>>()
		};
		fn tree(state: &State, collapsed: BTreeSet<Id>) -> Vec<Row<'_>> {
			rows(
				state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&collapsed,
				true,
				false,
			)
		}
		let layout = State {
			channels: channels.clone(),
			..State::default()
		};
		assert_eq!(ids(tree(&layout, BTreeSet::new())), [3, 2, 4, 7, 8, 5, 9]);
		assert_eq!(ids(tree(&layout, BTreeSet::from([Id(4)]))), [3, 2, 4, 5, 9]);
		let mut hierarchy = vec![
			channel(4, 4, 0, None),
			channel(7, 15, 0, Some(Id(4))),
			channel(8, 11, 1, Some(Id(7))),
			channel(9, 12, 0, Some(Id(7))),
			channel(10, 0, 1, Some(Id(4))),
			channel(11, 10, 0, Some(Id(10))),
			channel(12, 16, 2, Some(Id(4))),
			channel(13, 11, 0, Some(Id(12))),
			channel(20, 11, 0, Some(Id(999))), // missing parent
			channel(21, 11, 0, Some(Id(4))),   // category is not a thread parent
			channel(22, 11, 0, Some(Id(23))),  // thread-parent cycle
			channel(23, 12, 0, Some(Id(22))),
			channel(24, 11, 0, Some(Id(24))), // self parent
			channel(25, 11, 0, Some(Id(26))), // other guild
			channel(26, 0, 0, None),
			channel(27, 11, 0, Some(Id(28))), // parent/child source cycle
			channel(28, 0, 0, Some(Id(27))),
		];
		hierarchy.iter_mut().find(|c| c.id == Id(26)).unwrap().guild = Some(Id(101));
		// Every thread is joined and pinned, so only the hierarchy decides where it lists;
		// 9 was joined after 8 and lists first.
		let thread_info = [9, 8, 11, 13, 20, 21, 22, 23, 24, 25, 27]
			.into_iter()
			.map(|id| {
				let info = model::threads::Info {
					member: Some(model::threads::Member {
						joined: i64::from(id == 9),
						muted: false,
						mute_end: None,
					}),
					meta: Some(model::threads::Meta {
						auto_archive_minutes: 60,
						activity: 0,
					}),
					pinned: true,
				};
				(Id(id), info)
			})
			.collect();
		let hierarchy_state = State {
			channels: hierarchy.clone(),
			thread_info,
			..State::default()
		};
		// Orphaned, cyclic and cross-server threads have no parent row to list beneath.
		let expanded = tree(&hierarchy_state, BTreeSet::new());
		assert_eq!(ids(expanded), [28, 4, 7, 9, 8, 10, 11, 12, 13]);
		let collapsed = tree(&hierarchy_state, BTreeSet::from([Id(4)]));
		assert_eq!(ids(collapsed), [28, 4]);
		assert!(!hierarchy[1].supports_text() && !hierarchy[6].supports_text());
		assert!(hierarchy[2].supports_text());
		assert_eq!(
			crate::i18n::Language::English.text(kind_label(16)),
			"Media · loaded posts"
		);
		assert!(!channels[1].supports_text());
		assert_eq!(
			crate::i18n::Language::English.text(kind_label(15)),
			"Forum · loaded posts"
		);
		let mut state = State {
			user: Some(model::User {
				id: Id(2),
				name: "Synthetic member".into(),
				avatar: None,
				webhook: false,
				kind: Default::default(),
				discriminator: 0,
				primary_guild: None,
				cosmetics: None,
			}),
			guilds: vec![model::Guild {
				banner: None,
				default_message_notifications: None,
				stickers: None,
				id: Id(100),
				name: "Synthetic guild".into(),
				icon: None,
				emojis: None,
			}],
			channels,
			demo: true,
			..State::default()
		};
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		assert!(state.select(Id(4)).is_none());
		let ctx = egui::Context::default();
		let mut view = MessagingUi {
			guild: Some(Id(100)),
			channel_preferences: model::ChannelPreferences {
				collapsed_categories: vec![Id(999)],
				..Default::default()
			},
			..MessagingUi::default()
		};
		let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
			assert!(view.channel_list(ui, &mut state).is_none());
		});
		output.textures_delta.clear();
		assert!(view.channel_preferences.collapsed_categories.is_empty());
		assert!(state.selected.is_none());
		// A category is a keyboard-operable button, never a history-selection command.
		state.channels = vec![channel(4, 4, 0, None), channel(8, 0, 0, Some(Id(4)))];
		state.selected = Some(Id(8));
		// Direct fixture replacement must invalidate derived views, as State::apply does.
		state.revision += 1;
		state.invalidate_navigation();
		let ctx = egui::Context::default();
		for key in [egui::Key::Tab, egui::Key::Enter] {
			let input = egui::RawInput {
				events: vec![egui::Event::Key {
					key,
					physical_key: None,
					pressed: true,
					repeat: false,
					modifiers: egui::Modifiers::NONE,
				}],
				..Default::default()
			};
			let mut output = ctx.run_ui(input, |ui| {
				assert!(view.channel_list(ui, &mut state).is_none());
			});
			output.textures_delta.clear();
		}
		assert!(view.channel_preferences.category_collapsed(Id(4)));
		assert_eq!(state.selected, Some(Id(8)));
		ctx.run_ui(egui::RawInput::default(), |ui| {
			assert!(view.channel_list(ui, &mut state).is_none());
		})
		.drop_without_applying_deltas();
		assert!(matches!(
			view.channel_cache.rows.as_slice(),
			[CachedRow::Category(_, 1)]
		));
		// Forum containers never request history; joined posts remain keyboard-selectable.
		state.channels = vec![channel(7, 15, 0, None), channel(8, 11, 0, Some(Id(7)))];
		state.thread_info.insert(
			Id(8),
			model::threads::Info {
				member: Some(model::threads::Member {
					joined: 0,
					muted: false,
					mute_end: None,
				}),
				meta: None,
				pinned: true,
			},
		);
		state.revision += 1;
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		state.selected = None;
		state.select(Id(8));
		assert!(state.select(Id(7)).is_none());
		assert_eq!(state.selected, Some(Id(7)));
		let ctx = egui::Context::default();
		let mut picked = None;
		// The forum row itself is a destination; the second Tab reaches the loaded post.
		for key in [egui::Key::Tab, egui::Key::Tab, egui::Key::Enter] {
			ctx.run_ui(
				egui::RawInput {
					events: vec![egui::Event::Key {
						key,
						physical_key: None,
						pressed: true,
						repeat: false,
						modifiers: egui::Modifiers::NONE,
					}],
					..Default::default()
				},
				|ui| {
					picked = view.channel_list(ui, &mut state).or(picked);
				},
			)
			.drop_without_applying_deltas();
		}
		assert_eq!(picked, Some(Id(8)));
		assert!(view.archive_parent.is_none());
	}
	#[test]
	fn issue_341_visible_children_keep_category_heading() {
		let mut state = test_support::chat_demo_state();
		state
			.channels
			.iter_mut()
			.find(|channel| channel.id == Id(23))
			.unwrap()
			.name = "lowercase".into();
		state.permissions.channels.remove(&Id(23));
		state.permissions.clear_cache();
		assert!(!state.can_view(Id(23)) && state.can_view(Id(20)));
		let rows = rows(
			&state,
			Scope::Guild(Id(10)),
			&Roster::default(),
			&BTreeSet::new(),
			false,
			false,
		);
		assert!(
			rows.iter().any(
				|row| matches!(row, Row::Category(category, _) if category.name == "lowercase")
			)
		);
	}

	#[test]
	fn voice_unread_marks_need_the_call_and_mentions_stay() {
		let mut state = test_support::demo_state();
		state.gateway_connected = true;
		for id in [Id(20), Id(25)] {
			state
				.channels
				.iter_mut()
				.find(|channel| channel.id == id)
				.unwrap()
				.last_message = Some(Id(800));
		}
		let mark = |state: &mut State, mentions: u32, version: u64| {
			state.apply(client_core::Envelope {
				generation: state.generation,
				event: client_core::Event::ReadState(client_core::read_state::Event::Snapshot {
					partial: false,
					entries: Some(vec![
						(Id(20), Some(Id(100)), 3),
						(Id(25), Some(Id(100)), mentions),
					]),
					version: Some(version),
				}),
			});
		};
		mark(&mut state, 3, 2);
		state.select(Id(22));
		assert_eq!(
			state.channel_unread(state.channel(Id(25)).unwrap()),
			Some(true)
		);
		assert_eq!(state.mention_count(Id(25)), 3);

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let ctx = egui::Context::default();
		ctx.enable_accesskit();
		design::apply(&ctx);
		let colors = design::palette_for(&ctx);
		let paint = |state: &mut State, view: &mut MessagingUi| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(280.0, 1600.0),
					)),
					..Default::default()
				},
				|ui| {
					assert!(view.channel_list(ui, state).is_none());
				},
			);
			fn walk(
				shape: &egui::Shape,
				texts: &mut Vec<(String, egui::Pos2, egui::Color32)>,
				rects: &mut Vec<(egui::Rect, egui::Color32)>,
			) {
				match shape {
					egui::Shape::Text(text) => {
						let color = text
							.galley
							.job
							.sections
							.first()
							.map(|section| section.format.color)
							.unwrap_or(text.fallback_color);
						texts.push((text.galley.job.text.clone(), text.pos, color));
					}
					egui::Shape::Rect(rect) => rects.push((rect.rect, rect.fill)),
					egui::Shape::Vec(children) => {
						for shape in children {
							walk(shape, texts, rects);
						}
					}
					_ => {}
				}
			}
			let (mut texts, mut rects) = (Vec::new(), Vec::new());
			for clipped in &output.shapes {
				walk(&clipped.shape, &mut texts, &mut rects);
			}
			let labels: Vec<String> = output
				.platform_output
				.accesskit_update
				.iter()
				.flat_map(|update| update.nodes.iter())
				.filter_map(|(_, node)| node.label().map(str::to_owned))
				.collect();
			let indicators = |name: &str| {
				let name_row = texts.iter().find(|(text, ..)| text == name);
				let (pos, color) = name_row
					.map(|(_, pos, color)| (*pos, *color))
					.unwrap_or((egui::Pos2::ZERO, egui::Color32::TRANSPARENT));
				let near = |rect: egui::Rect| (rect.center().y - pos.y).abs() < 20.0;
				let badge = rects.iter().any(|(rect, fill)| {
					*fill == colors.badge_fill() && near(*rect) && rect.height() >= 16.0
				});
				let pill = rects.iter().any(|(rect, fill)| {
					*fill == colors.text_strong
						&& near(*rect)
						&& rect.width() <= 6.0
						&& rect.height() <= 12.0
				});
				let label = labels.iter().find(|label| label.contains(name)).cloned();
				format!(
					"name={name} painted={} strong={} accent={} badge={badge} pill={pill} label={label:?}",
					name_row.is_some(),
					color == colors.text_strong,
					color == colors.accent,
				)
			};
			let painted = (indicators("getting-started"), indicators("hangout"));
			output.drop_without_applying_deltas();
			painted
		};
		let expect = |voice: &str, badge: bool, pill: bool, unread_label: bool, note: &str| {
			assert_eq!(voice.contains("badge=true"), badge, "{note}: {voice}");
			assert_eq!(voice.contains("pill=true"), pill, "{note}: {voice}");
			assert_eq!(voice.contains(", unread"), unread_label, "{note}: {voice}");
		};

		let (text, voice) = paint(&mut state, &mut view);
		assert!(
			text.contains("badge=true")
				&& text.contains("pill=true")
				&& text.contains("strong=true"),
			"text control must keep its mention badge and unread pill: {text}"
		);
		expect(
			&voice,
			true,
			false,
			false,
			"a mention shows outside the call, an unread mark does not",
		);
		assert!(
			voice.contains("strong=false"),
			"an unread voice name stays idle outside the call: {voice}"
		);

		mark(&mut state, 0, 3);
		assert_eq!(state.mention_count(Id(25)), 0);
		assert_eq!(
			state.channel_unread(state.channel(Id(25)).unwrap()),
			Some(true)
		);
		let (_, voice) = paint(&mut state, &mut view);
		expect(
			&voice,
			false,
			false,
			false,
			"plain unread stays hidden outside the call",
		);

		state.voice.active = Some(client_core::voice::Call {
			channel: Id(25),
			guild: Some(Id(10)),
			connected_at: None,
			channel_started_at: None,
			server_muted: false,
			server_deafened: false,
			request: 1,
			phase: client_core::voice::Phase::Connecting,
			muted: false,
			deafened: false,
			participants: vec![],
			camera: false,
			watching: None,
			error: None,
			reconnecting: None,
		});
		let (_, voice) = paint(&mut state, &mut view);
		expect(
			&voice,
			false,
			false,
			false,
			"joining is not yet connected, so unread stays hidden",
		);

		state.voice.active.as_mut().unwrap().phase = client_core::voice::Phase::Connected;
		let (_, voice) = paint(&mut state, &mut view);
		expect(
			&voice,
			false,
			true,
			true,
			"plain unread appears once the call is connected",
		);
		assert!(
			voice.contains("accent=true"),
			"the connected call keeps the accent name beside the unread pill: {voice}"
		);

		mark(&mut state, 3, 4);
		let (_, voice) = paint(&mut state, &mut view);
		expect(
			&voice,
			true,
			true,
			true,
			"a mention and the unread mark both show while connected",
		);
	}

	#[test]
	fn channel_row_highlights_when_hovering_avatar() {
		let mut state = test_support::demo_state();
		state.selected = None;
		let mut view = MessagingUi {
			guild: None,
			..Default::default()
		};
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let colors = design::palette_for(&ctx);

		fn walk(shape: &egui::Shape, rects: &mut Vec<(egui::Rect, egui::Color32)>) {
			match shape {
				egui::Shape::Rect(rect) => rects.push((rect.rect, rect.fill)),
				egui::Shape::Vec(children) => {
					for shape in children {
						walk(shape, rects);
					}
				}
				_ => {}
			}
		}

		// First frame with pointer outside: no row is hovered.
		let mut rects_idle = Vec::new();
		let output_idle = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(280.0, 1600.0),
				)),
				events: vec![egui::Event::PointerMoved(egui::pos2(-10.0, -10.0))],
				..Default::default()
			},
			|ui| {
				view.channel_list(ui, &mut state);
			},
		);
		for clipped in &output_idle.shapes {
			walk(&clipped.shape, &mut rects_idle);
		}
		output_idle.drop_without_applying_deltas();

		let hover_color = crate::design::row_highlight(
			&egui::Ui::new(ctx.clone(), egui::Id::NULL, egui::UiBuilder::new()),
			colors.hover,
			1.0,
		);

		assert!(
			!rects_idle.iter().any(|(_, fill)| *fill == hover_color),
			"no row highlight when pointer is outside"
		);

		// Second frame with pointer placed over the avatar area of the first row (e.g. x = 20, y = 20).
		let mut rects_hover = Vec::new();
		let output_hover = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(280.0, 1600.0),
				)),
				events: vec![egui::Event::PointerMoved(egui::pos2(20.0, 66.0))],
				..Default::default()
			},
			|ui| {
				view.channel_list(ui, &mut state);
			},
		);
		for clipped in &output_hover.shapes {
			walk(&clipped.shape, &mut rects_hover);
		}
		output_hover.drop_without_applying_deltas();

		assert!(
			rects_hover
				.iter()
				.any(|(rect, fill)| *fill == hover_color && rect.contains(egui::pos2(20.0, 66.0))),
			"row highlight must be painted when pointer hovers over the avatar widget"
		);
	}

	#[test]
	fn long_voice_channel_names_use_one_elided_row() {
		fn find<'a>(shape: &'a egui::Shape, text: &str) -> Option<&'a egui::Galley> {
			match shape {
				egui::Shape::Text(text_shape) if text_shape.galley.job.text == text => {
					Some(text_shape.galley.as_ref())
				}
				egui::Shape::Vec(children) => children.iter().find_map(|shape| find(shape, text)),
				_ => None,
			}
		}

		let long = "Quiet room with a deliberately long name that must not wrap";
		let mut state = test_support::voice_demo_state();
		state
			.channels
			.iter_mut()
			.find(|c| c.id == Id(25))
			.unwrap()
			.name = long.into();
		state.invalidate_navigation();
		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let ctx = egui::Context::default();
		let output = ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(180.0, 1600.0),
				)),
				..Default::default()
			},
			|ui| {
				view.channel_list(ui, &mut state);
			},
		);
		let galley = output
			.shapes
			.iter()
			.find_map(|shape| find(&shape.shape, long))
			.unwrap_or_else(|| {
				let texts: Vec<_> = output
					.shapes
					.iter()
					.filter_map(|shape| match &shape.shape {
						egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
						_ => None,
					})
					.collect();
				panic!("voice channel name missing; texts: {texts:?}");
			});
		let (elided, rows) = (galley.elided, galley.rows.len());
		output.drop_without_applying_deltas();
		assert!(elided, "long voice channel names should end in an ellipsis");
		assert_eq!(rows, 1, "voice channel rows hold a single line");
	}

	#[test]
	fn double_clicking_voice_row_joins_through_call_request() {
		fn walk(shape: &egui::Shape, rows: &mut BTreeMap<String, egui::Pos2>) {
			match shape {
				egui::Shape::Text(text) => {
					rows.insert(
						text.galley.job.text.clone(),
						text.pos + egui::vec2(4.0, 4.0),
					);
				}
				egui::Shape::Vec(children) => children.iter().for_each(|s| walk(s, rows)),
				_ => {}
			}
		}
		let mut state = test_support::voice_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let limit = |state: &mut State, limit| {
			let room = state.channels.iter_mut().find(|c| c.id == Id(37)).unwrap();
			room.user_limit = limit;
		};
		limit(&mut state, None);
		let mut view = MessagingUi {
			guild: Some(Id(10)),
			voice_available: true,
			..Default::default()
		};
		let ctx = egui::Context::default();
		let mut time = 0.0;
		// Returns the channel row picked, call commands and row positions after one frame.
		let mut frame = |view: &mut MessagingUi, state: &mut State, step, events| {
			time += step;
			let mut picked = None;
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(280.0, 1600.0),
					)),
					time: Some(time),
					events,
					..Default::default()
				},
				|ui| picked = view.channel_list(ui, state),
			);
			let mut rows = BTreeMap::new();
			for clipped in &output.shapes {
				walk(&clipped.shape, &mut rows);
			}
			output.drop_without_applying_deltas();
			let mut commands = Vec::new();
			view.apply_voice_join(state, &mut commands);
			(picked, commands, rows)
		};
		let mut click = |view: &mut MessagingUi, state: &mut State, name: &str, times| {
			// Separate scenarios fall outside egui's double-click window.
			let (_, _, rows) = frame(view, state, 1.0, vec![]);
			let pos = rows[name];
			frame(view, state, 0.05, vec![egui::Event::PointerMoved(pos)]);
			let mut picked = None;
			let mut commands = Vec::new();
			for _ in 0..times {
				for pressed in [true, false] {
					let (row, sent, _) = frame(
						view,
						state,
						0.05,
						vec![egui::Event::PointerButton {
							pos,
							button: egui::PointerButton::Primary,
							pressed,
							modifiers: egui::Modifiers::NONE,
						}],
					);
					picked = row.or(picked);
					commands.extend(sent);
				}
			}
			(picked, commands)
		};

		// A single click opens the channel without touching the call.
		let (picked, commands) = click(&mut view, &mut state, "Quiet room", 1);
		assert_eq!(picked, Some(Id(37)));
		assert!(commands.is_empty() && view.voice_switch.is_none());

		// From another call, a double-click still waits for the switch confirmation.
		let (picked, commands) = click(&mut view, &mut state, "Quiet room", 2);
		assert_eq!(picked, Some(Id(37)));
		assert!(commands.is_empty() && view.voice_switch.is_some());
		view.voice_switch = None;

		// A full room refuses before any switch would leave the current call.
		limit(&mut state, Some(2));
		let (_, commands) = click(&mut view, &mut state, "Quiet room", 2);
		assert!(commands.is_empty() && view.voice_switch.is_none());
		limit(&mut state, None);

		// Double-clicking the current call's channel is a no-op.
		let (_, commands) = click(&mut view, &mut state, "Room 3,5", 2);
		assert!(commands.is_empty() && view.voice_switch.is_none());

		// Unavailable voice never joins.
		view.voice_available = false;
		state.voice.active = None;
		let (_, commands) = click(&mut view, &mut state, "Quiet room", 2);
		assert!(commands.is_empty() && view.voice_switch.is_none());

		view.voice_available = true;
		let (_, commands) = click(&mut view, &mut state, "Quiet room", 2);
		assert!(matches!(
			commands.as_slice(),
			[client_core::Command::Voice(
				client_core::voice::Command::Join {
					channel: Id(37),
					ring: false,
					..
				}
			)]
		));
	}

	#[test]
	fn sidebar_quick_actions_create_in_category_edit_selected_and_close_hovered_dm() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::chat_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			guild.owner = state.user.as_ref().map(|u| u.id);
		}
		state.permissions.replace(permissions).unwrap();
		let cat_id = Id(910);
		state.channels.insert(
			0,
			Channel {
				id: cat_id,
				guild: Some(Id(10)),
				parent_id: None,
				position: 0,
				name: "Text Channels".into(),
				kind: 4,
				user_limit: None,
				slowmode: 0,
				last_message: None,
				recipients: vec![],
				member_list_id: None,
				tags: None,
				message_count: None,
				icon: None,
			},
		);
		let chan_id = Id(20);
		state
			.channels
			.iter_mut()
			.find(|c| c.id == chan_id)
			.unwrap()
			.parent_id = Some(cat_id);
		state.select(chan_id);
		state.invalidate_navigation();

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let run = |view: &mut MessagingUi, state: &mut State, events: Vec<egui::Event>| {
			let mut picked = None;
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(260.0, 600.0),
					)),
					events,
					..Default::default()
				},
				|ui| picked = view.channel_list(ui, state),
			);
			output.drop_without_applying_deltas();
			picked
		};
		let click = |view: &mut MessagingUi, state: &mut State, pos: egui::Pos2| {
			let mut picked = run(view, state, vec![egui::Event::PointerMoved(pos)]);
			for pressed in [true, false] {
				picked = run(
					view,
					state,
					vec![egui::Event::PointerButton {
						pos,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: egui::Modifiers::NONE,
					}],
				)
				.or(picked);
			}
			picked
		};

		assert!(click(&mut view, &mut state, egui::pos2(247.0, 18.0)).is_none());
		assert!(!view.channel_preferences.category_collapsed(cat_id));
		let mut commands = vec![];
		view.channel_menu.show(
			&ctx,
			&mut state,
			Some(Id(10)),
			&mut view.avatars,
			&mut commands,
		);
		assert!(
			view.channel_menu.is_open(),
			"category + should open create channel"
		);
		view.channel_menu.close_dialog(&mut state);

		assert!(click(&mut view, &mut state, egui::pos2(246.0, 54.0)).is_none());
		let mut commands = vec![];
		view.channel_menu.show(
			&ctx,
			&mut state,
			Some(Id(10)),
			&mut view.avatars,
			&mut commands,
		);
		assert!(
			view.channel_menu.is_open(),
			"channel gear should open channel settings"
		);
		view.channel_menu.close_dialog(&mut state);

		state.select(chan_id);
		view.guild = None;
		view.channel_cache.invalidate();
		view.user_action = None;
		run(&mut view, &mut state, vec![]);
		let (row_idx, dm_id) = view
			.channel_cache
			.rows
			.iter()
			.enumerate()
			.find_map(|(row_idx, row)| match row {
				CachedRow::Channel(idx, slot, _) if *slot != Slot::Request => state
					.channels
					.get(*idx)
					.filter(|c| c.guild.is_none() && c.kind == 1)
					.map(|c| (row_idx, c.id)),
				_ => None,
			})
			.unwrap();
		let dm_y = (row_idx as f32 + 0.5) * 46.0;
		let picked = click(&mut view, &mut state, egui::pos2(244.0, dm_y));
		assert!(picked.is_none(), "clicking DM close must not open the DM");
		assert_eq!(
			view.user_action,
			Some(crate::user_menu::Action::CloseDm(dm_id))
		);
	}

	#[test]
	fn hovering_or_clicking_channel_quick_action_suppresses_row_tooltip() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::chat_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			guild.owner = state.user.as_ref().map(|u| u.id);
		}
		state.permissions.replace(permissions).unwrap();
		state.select(Id(20));
		state.invalidate_navigation();

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let run =
			|view: &mut MessagingUi, state: &mut State, time: f64, events: Vec<egui::Event>| {
				let mut texts = Vec::new();
				let output = ctx.run_ui(
					egui::RawInput {
						time: Some(time),
						screen_rect: Some(egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(260.0, 600.0),
						)),
						events,
						..Default::default()
					},
					|ui| {
						view.channel_list(ui, state);
					},
				);
				fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
					match shape {
						egui::Shape::Text(text) => out.push(text.galley.job.text.clone()),
						egui::Shape::Vec(shapes) => {
							for child in shapes {
								collect(child, out);
							}
						}
						_ => {}
					}
				}
				for shape in &output.shapes {
					collect(&shape.shape, &mut texts);
				}
				output.drop_without_applying_deltas();
				texts
			};

		run(&mut view, &mut state, 1.0, vec![]);
		let gear_pos = egui::pos2(246.0, 16.0);
		run(
			&mut view,
			&mut state,
			1.1,
			vec![egui::Event::PointerMoved(gear_pos)],
		);
		let hovered_texts = run(
			&mut view,
			&mut state,
			2.5,
			vec![egui::Event::PointerMoved(gear_pos)],
		);
		assert!(
			!hovered_texts
				.iter()
				.any(|text| text.contains("Text channel")),
			"row tooltip must not appear while hovering quick action icon: {hovered_texts:?}"
		);
		run(
			&mut view,
			&mut state,
			2.6,
			vec![egui::Event::PointerButton {
				pos: gear_pos,
				button: egui::PointerButton::Primary,
				pressed: true,
				modifiers: egui::Modifiers::NONE,
			}],
		);
		let clicked_texts = run(
			&mut view,
			&mut state,
			2.7,
			vec![egui::Event::PointerButton {
				pos: gear_pos,
				button: egui::PointerButton::Primary,
				pressed: false,
				modifiers: egui::Modifiers::NONE,
			}],
		);
		assert!(view.channel_menu.is_open());
		assert!(
			!clicked_texts
				.iter()
				.any(|text| text.contains("Text channel")),
			"row tooltip must not flash when clicking quick action icon: {clicked_texts:?}"
		);
	}

	#[test]
	fn off_viewport_mention_pills_appear_and_scroll_to_target_channel() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		design::set_reduced_motion(&ctx, true);
		let mut state = test_support::chat_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let ids: Vec<Id> = (0..14).map(|i| Id(1200 + i)).collect();
		state.channels = ids
			.iter()
			.enumerate()
			.map(|(i, id)| {
				let mut ch = channel(id.0, 0, i as i32, None);
				ch.guild = Some(Id(10));
				ch.name = format!("room-{i:02}");
				ch
			})
			.collect();
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		state.select(ids[0]);
		let set_mentions = |state: &mut State, entries: Vec<(Id, u32)>, version: u64| {
			state
				.apply_read_state(client_core::read_state::Event::Snapshot {
					entries: Some(
						entries
							.into_iter()
							.map(|(id, count)| (id, None, count))
							.collect(),
					),
					version: Some(version),
					partial: false,
				})
				.unwrap();
		};
		set_mentions(&mut state, vec![(ids[12], 1), (ids[13], 2)], 1);

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			..Default::default()
		};
		let mut time = 1.0_f64;
		let mut step = |view: &mut MessagingUi, state: &mut State, events: Vec<egui::Event>| {
			time += 0.05;
			let mut texts = Vec::new();
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(240.0, 180.0),
					)),
					events,
					..Default::default()
				},
				|ui| {
					if let Some(clicked) = view.channel_list(ui, state) {
						state.select(clicked);
					}
				},
			);
			fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
				match shape {
					egui::Shape::Text(text) => out.push((
						text.galley.job.text.clone(),
						text.galley.rect.translate(text.pos.to_vec2()),
					)),
					egui::Shape::Vec(shapes) => {
						for child in shapes {
							collect(child, out);
						}
					}
					_ => {}
				}
			}
			for shape in &output.shapes {
				collect(&shape.shape, &mut texts);
			}
			output.drop_without_applying_deltas();
			texts
		};

		let texts = step(&mut view, &mut state, vec![]);
		let bot_pill = texts
			.iter()
			.find(|(t, _)| t == "3 NEW MENTIONS")
			.unwrap_or_else(|| panic!("expected bottom mention pill in {texts:?}"))
			.1
			.center();
		assert!(
			!texts
				.iter()
				.any(|(t, _)| t.contains("NEW MENTION") && t != "3 NEW MENTIONS"),
			"unexpected extra mention pill at top: {texts:?}"
		);

		step(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(bot_pill)],
		);
		for pressed in [true, false] {
			step(
				&mut view,
				&mut state,
				vec![egui::Event::PointerButton {
					pos: bot_pill,
					button: egui::PointerButton::Primary,
					pressed,
					modifiers: egui::Modifiers::NONE,
				}],
			);
		}
		step(&mut view, &mut state, vec![]);
		assert_eq!(
			state.selected,
			Some(ids[0]),
			"pill click must not select covered channel"
		);
		let after_down = step(&mut view, &mut state, vec![]);
		let scrolled_y = view.channel_list_view.map(|(_, y)| y).unwrap_or(0.0);
		assert!(
			scrolled_y > 200.0,
			"expected scroll down toward ids[12], got {scrolled_y}"
		);
		assert!(
			after_down.iter().any(|(t, _)| t == "room-12"),
			"target channel room-12 must now be visible: {after_down:?}"
		);

		set_mentions(&mut state, vec![(ids[1], 1), (ids[12], 1), (ids[13], 2)], 2);
		let with_top = step(&mut view, &mut state, vec![]);
		let top_pill = with_top
			.iter()
			.find(|(t, _)| t == "1 NEW MENTION")
			.unwrap_or_else(|| panic!("expected top mention pill in {with_top:?}"))
			.1
			.center();
		step(
			&mut view,
			&mut state,
			vec![egui::Event::PointerMoved(top_pill)],
		);
		for pressed in [true, false] {
			step(
				&mut view,
				&mut state,
				vec![egui::Event::PointerButton {
					pos: top_pill,
					button: egui::PointerButton::Primary,
					pressed,
					modifiers: egui::Modifiers::NONE,
				}],
			);
		}
		step(&mut view, &mut state, vec![]);
		let after_up = step(&mut view, &mut state, vec![]);
		let back_y = view.channel_list_view.map(|(_, y)| y).unwrap_or(999.0);
		assert!(
			back_y <= 36.0,
			"expected scroll up near ids[1], got {back_y}"
		);
		assert!(
			after_up.iter().any(|(t, _)| t == "room-01"),
			"target channel room-01 must now be visible: {after_up:?}"
		);
		assert!(
			!after_up.iter().any(|(t, _)| t == "1 NEW MENTION"),
			"top mention pill should vanish once target is visible: {after_up:?}"
		);
	}

	#[test]
	fn voice_row_open_chat_opens_chat_without_joining_and_clears_scrollbar_gutter() {
		fn walk(
			shape: &egui::Shape,
			texts: &mut Vec<(String, egui::Rect)>,
			rects: &mut Vec<(egui::Rect, egui::Color32)>,
		) {
			match shape {
				egui::Shape::Text(text) => texts.push((
					text.galley.job.text.clone(),
					text.galley.rect.translate(text.pos.to_vec2()),
				)),
				egui::Shape::Rect(rect) => rects.push((rect.rect, rect.fill)),
				egui::Shape::Vec(children) => children.iter().for_each(|s| walk(s, texts, rects)),
				_ => {}
			}
		}
		const WIDTH: f32 = 280.0;
		let ctx = egui::Context::default();
		design::apply(&ctx);
		design::set_reduced_motion(&ctx, true);
		let colors = design::palette_for(&ctx);
		let mut state = test_support::voice_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		let mut permissions = test_support::permission_snapshot(&state);
		for guild in &mut permissions.guilds {
			guild.owner = state.user.as_ref().map(|u| u.id);
		}
		state.permissions.replace(permissions).unwrap();
		state.select(Id(20));

		let mut view = MessagingUi {
			guild: Some(Id(10)),
			voice_available: true,
			..Default::default()
		};
		let mut time = 1.0_f64;
		let mut step = |view: &mut MessagingUi, state: &mut State, dt: f64, events| {
			time += dt;
			let mut picked = None;
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(WIDTH, 800.0),
					)),
					events,
					..Default::default()
				},
				|ui| picked = view.channel_list(ui, state),
			);
			let (mut texts, mut rects) = (Vec::new(), Vec::new());
			output
				.shapes
				.iter()
				.for_each(|s| walk(&s.shape, &mut texts, &mut rects));
			output.drop_without_applying_deltas();
			(picked, texts, rects)
		};

		let (_, texts, rects) = step(&mut view, &mut state, 0.05, vec![]);
		for (rect, fill) in &rects {
			if *fill == colors.selected && rect.height() >= 30.0 && rect.width() >= 100.0 {
				assert!(
					rect.right() <= WIDTH - SCROLLBAR_GUTTER + 0.5,
					"row background must clear scrollbar gutter: {rect:?}"
				);
			}
		}

		let row_center = texts
			.iter()
			.find(|(text, _)| text == "Quiet room")
			.expect("voice channel row")
			.1
			.center();
		// Edit (Gear) and Invite (AddPeople) sit at right - 14 and - 36; Open Chat sits at - 58.
		let open_chat_pos = egui::pos2(WIDTH - SCROLLBAR_GUTTER - 58.0, row_center.y);
		step(
			&mut view,
			&mut state,
			0.05,
			vec![egui::Event::PointerMoved(open_chat_pos)],
		);
		step(
			&mut view,
			&mut state,
			0.05,
			vec![egui::Event::PointerMoved(open_chat_pos)],
		);
		let (_, hovered_texts, hovered_rects) = step(
			&mut view,
			&mut state,
			1.5,
			vec![egui::Event::PointerMoved(open_chat_pos)],
		);
		let hover_fill = design::row_highlight(
			&egui::Ui::new(ctx.clone(), egui::Id::NULL, egui::UiBuilder::new()),
			colors.hover,
			1.0,
		);
		let row_highlight = hovered_rects
			.iter()
			.find(|(rect, fill)| {
				*fill == hover_fill && rect.height() >= 30.0 && rect.width() >= 100.0
			})
			.map(|(rect, _)| *rect)
			.expect("hovered voice row highlight");
		assert!(
			row_highlight.right() <= WIDTH - SCROLLBAR_GUTTER + 0.5,
			"hovered row highlight must clear scrollbar gutter: {row_highlight:?}"
		);
		let open_chat_label = crate::i18n::translate("profiles-message-open-chat");
		assert!(
			hovered_texts
				.iter()
				.any(|(text, _)| text == &open_chat_label),
			"Open Chat tooltip missing when hovering chat action: {hovered_texts:?}"
		);
		assert!(
			!hovered_texts
				.iter()
				.any(|(text, _)| text.contains("View voice channel")),
			"row tooltip must stay suppressed over Open Chat button: {hovered_texts:?}"
		);

		let mut picked = None;
		for _ in 0..2 {
			for pressed in [true, false] {
				let (row, _, _) = step(
					&mut view,
					&mut state,
					0.05,
					vec![egui::Event::PointerButton {
						pos: open_chat_pos,
						button: egui::PointerButton::Primary,
						pressed,
						modifiers: egui::Modifiers::NONE,
					}],
				);
				picked = row.or(picked);
			}
		}
		assert_eq!(picked, Some(Id(37)));
		assert!(view.voice_chat_open, "Open Chat must open voice text chat");
		assert!(
			view.focus_switched_composer,
			"Open Chat must focus the voice chat composer"
		);
		assert_eq!(
			view.voice_join, None,
			"clicking or double-clicking Open Chat must not join voice"
		);
		assert_eq!(state.voice.active.as_ref().unwrap().channel, Id(25));
	}

	#[test]
	fn voice_sidebar_sorts_live_participants_above_non_live_and_preserves_order() {
		fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, f32)>) {
			match shape {
				egui::Shape::Text(text) => {
					out.push((text.galley.job.text.clone(), text.pos.y));
				}
				egui::Shape::Vec(children) => {
					for child in children {
						collect_text(child, out);
					}
				}
				_ => {}
			}
		}
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::voice_demo_state();
		state.demo = false;
		state.gateway_connected = true;
		state.select(Id(20));
		let mut view = MessagingUi {
			guild: Some(Id(10)),
			voice_available: true,
			..Default::default()
		};
		let y_of = |view: &mut MessagingUi, state: &mut State| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(280.0, 800.0),
					)),
					..Default::default()
				},
				|ui| {
					let _ = view.channel_list(ui, state);
				},
			);
			let mut texts = Vec::new();
			for shape in &output.shapes {
				collect_text(&shape.shape, &mut texts);
			}
			output.drop_without_applying_deltas();
			let find = |needle: &str| {
				texts
					.iter()
					.find(|(text, _)| text.contains(needle))
					.map(|(_, y)| *y)
					.unwrap_or_else(|| panic!("missing {needle} in {texts:?}"))
			};
			(find("You"), find("Robin"), find("Fern"))
		};

		let (you_y, robin_y, fern_y) = y_of(&mut view, &mut state);
		assert!(fern_y < you_y && you_y < robin_y);

		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::Voice(client_core::voice::Event::ParticipantStream {
				channel: Id(25),
				user: Id(2),
				streaming: true,
			}),
		});
		let (you_y, robin_y, fern_y) = y_of(&mut view, &mut state);
		assert!(robin_y < fern_y && fern_y < you_y);

		state.apply(client_core::Envelope {
			generation: state.generation,
			event: client_core::Event::Voice(client_core::voice::Event::ParticipantStream {
				channel: Id(25),
				user: Id(3),
				streaming: false,
			}),
		});
		let (you_y, robin_y, fern_y) = y_of(&mut view, &mut state);
		assert!(robin_y < you_y && you_y < fern_y);
	}

	#[test]
	fn hide_muted_prunes_emptied_categories_and_keeps_active_or_mentioned_channels() {
		let mut state = test_support::demo_state();
		state.guilds[0].id = Id(100);
		state.channels = vec![
			channel(1, 4, 0, None),
			channel(2, 0, 0, Some(Id(1))),
			channel(3, 4, 1, None),
			channel(4, 0, 0, Some(Id(3))),
			channel(5, 2, 1, Some(Id(3))),
			channel(6, 0, 2, Some(Id(3))),
			channel(7, 4, 2, None),
			channel(8, 4, 3, None),
			channel(9, 0, 0, Some(Id(8))),
		];
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		assert!(state.can_manage_channel(Id(1)));
		assert!(state.can_manage_channel(Id(7)));
		assert!(state.can_manage_channel(Id(8)));

		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![client_core::notifications::Setting {
					overrides_known: true,
					guild: Some(Id(100)),
					hide_muted_channels: Some(true),
					channels: vec![
						(Id(2), Some(true), None),
						(Id(4), Some(true), None),
						(Id(5), Some(true), None),
						(Id(6), Some(true), None),
						(Id(8), Some(true), None),
					],
					..Default::default()
				}],
				replace: true,
			})
			.unwrap();

		let ids = |rows: Vec<Row<'_>>| -> Vec<u64> {
			rows.into_iter()
				.filter_map(|row| match row {
					Row::Category(c, _) | Row::Channel(c, ..) => Some(c.id.0),
					_ => None,
				})
				.collect()
		};
		let collapsed_none = BTreeSet::new();
		let collapsed_all = BTreeSet::from([Id(1), Id(3)]);
		let rules = ThreadRules {
			now: 0,
			hide_muted: true,
		};

		assert_eq!(
			ids(rows_at(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&collapsed_none,
				false,
				false,
				rules,
			)),
			[7]
		);
		assert_eq!(
			ids(rows_at(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&collapsed_all,
				false,
				false,
				rules,
			)),
			[7]
		);

		state.select(Id(4));
		state.voice.active = Some(client_core::voice::Call {
			channel: Id(5),
			guild: Some(Id(100)),
			connected_at: None,
			channel_started_at: None,
			server_muted: false,
			server_deafened: false,
			request: 1,
			phase: client_core::voice::Phase::Connected,
			muted: false,
			deafened: false,
			participants: vec![],
			camera: false,
			watching: None,
			error: None,
			reconnecting: None,
		});
		state
			.apply_read_state(client_core::read_state::Event::Snapshot {
				entries: Some(vec![(Id(6), None, 2)]),
				version: Some(1),
				partial: false,
			})
			.unwrap();

		assert_eq!(
			ids(rows_at(
				&state,
				Scope::Guild(Id(100)),
				&Roster::default(),
				&collapsed_none,
				false,
				false,
				rules,
			)),
			[3, 4, 6, 5, 7]
		);
	}

	#[test]
	fn occupied_voice_channels_stay_visible_in_opt_in_mode_and_collapsed_categories() {
		let ctx = egui::Context::default();
		design::apply(&ctx);
		let mut state = test_support::demo_state();
		state.demo = false;
		state.gateway_connected = true;
		state.guilds[0].id = Id(100);
		state.channels = vec![
			channel(4, 4, 0, None),
			channel(10, 0, 0, Some(Id(4))),
			channel(11, 2, 1, Some(Id(4))),
			channel(12, 2, 2, Some(Id(4))),
			channel(13, 2, 3, Some(Id(4))),
		];
		state.invalidate_navigation();
		state
			.permissions
			.replace(test_support::permission_snapshot(&state))
			.unwrap();
		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![client_core::notifications::Setting {
					overrides_known: true,
					guild: Some(Id(100)),
					flags: Some(client_core::channel_list::OPT_IN_CHANNELS_ON),
					channel_flags: vec![],
					..Default::default()
				}],
				replace: true,
			})
			.unwrap();
		state.voice.roster = vec![client_core::voice::RosterEntry {
			guild: Id(100),
			channel: Id(12),
			participant: client_core::voice::Participant {
				user: Id(77),
				muted: false,
				deafened: false,
				server_muted: false,
				server_deafened: false,
				video: false,
				streaming: false,
				suppressed: false,
				requesting_to_speak: false,
			},
			member: None,
		}];

		let mut view = MessagingUi {
			guild: Some(Id(100)),
			..Default::default()
		};
		let run_list = |view: &mut MessagingUi, state: &mut State| {
			let output = ctx.run_ui(
				egui::RawInput {
					screen_rect: Some(egui::Rect::from_min_size(
						egui::Pos2::ZERO,
						egui::vec2(260.0, 500.0),
					)),
					..Default::default()
				},
				|ui| {
					let _ = view.channel_list(ui, state);
				},
			);
			output.drop_without_applying_deltas();
			view.channel_cache
				.rows
				.iter()
				.map(|row| match *row {
					CachedRow::Category(idx, n) => format!("cat:{}:{n}", state.channels[idx].id.0),
					CachedRow::Channel(idx, ..) => format!("ch:{}", state.channels[idx].id.0),
					CachedRow::Participant(idx) => {
						format!("user:{}", state.voice.roster[idx].participant.user.0)
					}
					CachedRow::Heading(..) => "heading".into(),
					CachedRow::Requests(..) => "requests".into(),
				})
				.collect::<Vec<_>>()
		};

		assert_eq!(
			run_list(&mut view, &mut state),
			["cat:4:1", "ch:12", "user:77"]
		);

		state
			.apply_notification_preferences(client_core::notifications::Event::Settings {
				entries: vec![client_core::notifications::Setting {
					overrides_known: true,
					guild: Some(Id(100)),
					flags: Some(client_core::channel_list::OPT_IN_CHANNELS_OFF),
					channel_flags: vec![],
					..Default::default()
				}],
				replace: true,
			})
			.unwrap();
		assert!(matches!(
			view.channel_preferences.set_category_collapsed(Id(4), true),
			model::PreferenceEdit::Changed
		));
		state.voice.active = Some(client_core::voice::Call {
			channel: Id(13),
			guild: Some(Id(100)),
			connected_at: None,
			channel_started_at: None,
			server_muted: false,
			server_deafened: false,
			request: 1,
			phase: client_core::voice::Phase::Connected,
			muted: false,
			deafened: false,
			participants: vec![],
			camera: false,
			watching: None,
			error: None,
			reconnecting: None,
		});
		state.invalidate_navigation();
		view.channel_cache.invalidate();
		assert_eq!(
			run_list(&mut view, &mut state),
			["cat:4:4", "ch:12", "user:77", "ch:13"]
		);
	}
}
