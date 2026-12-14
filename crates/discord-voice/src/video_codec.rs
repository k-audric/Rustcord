//! Go Live codec selection. Payload numbers are our advertised assignments, not
//! fixed Discord constants. H.265 and AV1 are receive-only on capable Linux systems.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Codec {
	#[default]
	H264,
	H265,
	Av1,
}

impl Codec {
	pub fn from_name(name: &str) -> Option<Self> {
		if name.eq_ignore_ascii_case("H264") {
			Some(Self::H264)
		} else if name.eq_ignore_ascii_case("H265") {
			Some(Self::H265)
		} else if name.eq_ignore_ascii_case("AV1") || name.eq_ignore_ascii_case("AV1X") {
			Some(Self::Av1)
		} else {
			None
		}
	}
	pub fn payload(self) -> u8 {
		match self {
			Self::H264 => 101,
			Self::H265 => 103,
			Self::Av1 => 105,
		}
	}
	pub fn available_h265() -> bool {
		#[cfg(target_os = "linux")]
		return platform::video::live::H264Decoder::new_h265_timed(Box::new(|_, _| {})).is_ok();
		#[cfg(not(target_os = "linux"))]
		false
	}
	pub fn available_av1() -> bool {
		#[cfg(target_os = "linux")]
		return platform::video::live::H264Decoder::new_av1_timed(Box::new(|_, _| {})).is_ok();
		#[cfg(not(target_os = "linux"))]
		false
	}
	pub fn is_keyframe(self, frame: &[u8]) -> bool {
		if self == Self::Av1 {
			return crate::video_av1::inspect(frame).is_some_and(|info| info.keyframe);
		}
		self.nals(frame).any(|nal| match self {
			Self::H264 => nal[0] & 31 == 5,
			// BLA/IDR and CRA pictures are independently decodable recovery points.
			Self::H265 => (16..=21).contains(&((nal[0] >> 1) & 63)),
			Self::Av1 => false,
		})
	}
	pub fn has_parameter_sets(self, frame: &[u8]) -> bool {
		if self == Self::Av1 {
			return crate::video_av1::inspect(frame).is_some_and(|info| info.sequence);
		}
		let mut found = 0u8;
		for nal in self.nals(frame) {
			match (self, nal[0]) {
				(Self::H264, h) if h & 31 == 7 => found |= 1,
				(Self::H264, h) if h & 31 == 8 => found |= 2,
				(Self::H265, h) => match (h >> 1) & 63 {
					32 => found |= 4,
					33 => found |= 1,
					34 => found |= 2,
					_ => {}
				},
				_ => {}
			}
		}
		found == if self == Self::H265 { 7 } else { 3 }
	}
	pub fn bounded_parameters(self, frame: &[u8]) -> bool {
		if self == Self::Av1 {
			return crate::video_av1::inspect(frame).is_some();
		}
		self != Self::H265
			|| self
				.nals(frame)
				.filter(|nal| (nal[0] >> 1) & 63 == 33)
				.all(crate::video_hevc::bounded_sps)
	}
	pub(crate) fn nals(self, frame: &[u8]) -> impl Iterator<Item = &[u8]> {
		let mut at = 0;
		std::iter::from_fn(move || {
			while let Some((start, size)) = start_code(frame, at) {
				let nal = start + size;
				at = start_code(frame, nal).map_or(frame.len(), |(end, _)| end);
				if at - nal >= if self == Self::H265 { 2 } else { 1 } {
					return Some(&frame[nal..at]);
				}
			}
			None
		})
	}
}

#[derive(Clone, Copy)]
pub(crate) enum AnnexBError {
	NotAnnexB,
	TooManyNals,
}

/// Split an Annex-B frame starting at byte 0 into `(payload_start, payload_end)` spans.
pub(crate) fn annex_b_spans(
	frame: &[u8],
	max_nals: usize,
) -> Result<Vec<(usize, usize)>, AnnexBError> {
	let mut starts = Vec::new();
	let mut at = 0;
	while let Some((offset, size)) = start_code(frame, at) {
		if starts.len() >= max_nals {
			return Err(AnnexBError::TooManyNals);
		}
		starts.push((offset, offset + size));
		at = offset + size;
	}
	if starts.first().is_none_or(|&(offset, _)| offset != 0) {
		return Err(AnnexBError::NotAnnexB);
	}
	Ok(starts
		.iter()
		.enumerate()
		.map(|(index, &(_, start))| {
			let end = starts.get(index + 1).map_or(frame.len(), |&(next, _)| next);
			(start, end)
		})
		.collect())
}

fn h264_rtp_header(sequence: u16, timestamp: u32, ssrc: u32, marker: bool) -> [u8; 12] {
	let mut header = [0; 12];
	header[0] = 0x80;
	header[1] = 101 | if marker { 0x80 } else { 0 };
	header[2..4].copy_from_slice(&sequence.to_be_bytes());
	header[4..8].copy_from_slice(&timestamp.to_be_bytes());
	header[8..12].copy_from_slice(&ssrc.to_be_bytes());
	header
}

pub(crate) fn packetize_h264_nals(
	nals: &[&[u8]],
	max_payload: usize,
	sequence: &mut u16,
	timestamp: u32,
	ssrc: u32,
	mut emit: impl FnMut([u8; 12], &[u8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
	for (index, nal) in nals.iter().enumerate() {
		if nal.is_empty() {
			continue;
		}
		let last_nal = index + 1 == nals.len();
		if nal.len() <= max_payload {
			let header = h264_rtp_header(*sequence, timestamp, ssrc, last_nal);
			emit(header, nal)?;
			*sequence = sequence.wrapping_add(1);
			continue;
		}
		if nal.len() < 2 {
			return Err("Invalid H264 NAL unit");
		}
		let indicator = (nal[0] & 0xe0) | 28;
		let kind = nal[0] & 0x1f;
		let chunks = nal[1..].chunks(max_payload - 2);
		let count = chunks.len();
		for (i, chunk) in chunks.enumerate() {
			let mut payload = Vec::with_capacity(chunk.len() + 2);
			payload.push(indicator);
			payload
				.push(kind | if i == 0 { 0x80 } else { 0 } | if i + 1 == count { 0x40 } else { 0 });
			payload.extend_from_slice(chunk);
			let header = h264_rtp_header(*sequence, timestamp, ssrc, last_nal && i + 1 == count);
			emit(header, &payload)?;
			*sequence = sequence.wrapping_add(1);
		}
	}
	Ok(())
}

pub(crate) fn start_code(frame: &[u8], mut at: usize) -> Option<(usize, usize)> {
	while at + 3 <= frame.len() {
		if frame[at..].starts_with(&[0, 0, 0, 1]) {
			return Some((at, 4));
		}
		if frame[at..].starts_with(&[0, 0, 1]) {
			return Some((at, 3));
		}
		at += 1;
	}
	None
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn truncated_hevc_parameter_sets_cannot_read_into_following_nals() {
		let frame = [0, 0, 0, 1, 66, 1, 0, 0, 0, 1, 38, 1, 7, 7];
		let nals: Vec<_> = Codec::H265.nals(&frame).collect();
		assert_eq!(nals, [&[66, 1][..], &[38, 1, 7, 7]]);
		assert!(!Codec::H265.bounded_parameters(&frame));
		assert!(!Codec::H265.has_parameter_sets(&frame));
		assert!(Codec::H265.is_keyframe(&frame));
	}
}
