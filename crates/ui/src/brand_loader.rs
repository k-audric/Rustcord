use crate::design;
use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};
use std::sync::OnceLock;

const SVG: &str = include_str!("../../../assets/brand/rustcord-loading.svg");
const CYCLE_SECS: f64 = 2.4;
const CURVE_STEPS: usize = 14;

struct LinkContour {
	points: Vec<Pos2>,
	colors: Vec<Color32>,
	cum_len: Vec<f32>,
	triangles: Vec<u32>,
	stroke: Color32,
}

struct LoaderGeometry {
	steel: LinkContour,
	orange: LinkContour,
	stroke_ratio: f32,
}

struct LinkState {
	drawn: f32,
	stroke_alpha: f32,
	fill_alpha: f32,
}

struct FrameState {
	steel: LinkState,
	orange: LinkState,
}

pub fn brand_loader(ui: &mut Ui, size: f32) -> Response {
	let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
	brand_loader_in(ui, rect);
	response
}

pub fn brand_loader_in(ui: &mut Ui, rect: Rect) {
	let side = rect.width().min(rect.height());
	if side <= 0.0 || !ui.is_rect_visible(rect) {
		return;
	}
	let square = Rect::from_center_size(rect.center(), Vec2::splat(side));
	let geo = geometry();
	let painter = ui.painter();

	if design::reduced_motion(ui.ctx()) {
		paint_fill(painter, &geo.steel, square, 1.0);
		paint_fill(painter, &geo.orange, square, 1.0);
		return;
	}

	let time = ui.input(|i| i.time);
	let phase = (time / CYCLE_SECS).rem_euclid(1.0) as f32;
	let frame = evaluate_frame(phase);
	let stroke_w = (geo.stroke_ratio * side).max(1.1);

	paint_link(painter, &geo.steel, square, &frame.steel, stroke_w);
	paint_link(painter, &geo.orange, square, &frame.orange, stroke_w);
	ui.ctx().request_repaint();
}

fn geometry() -> &'static LoaderGeometry {
	static GEO: OnceLock<LoaderGeometry> = OnceLock::new();
	GEO.get_or_init(parse_svg)
}

fn paint_link(
	painter: &egui::Painter,
	link: &LinkContour,
	rect: Rect,
	state: &LinkState,
	stroke_w: f32,
) {
	if state.fill_alpha > 0.004 {
		paint_fill(painter, link, rect, state.fill_alpha);
	}
	if state.stroke_alpha > 0.004 && state.drawn > 0.001 {
		paint_stroke(
			painter,
			link,
			rect,
			state.drawn,
			stroke_w,
			state.stroke_alpha,
		);
	}
}

fn paint_fill(painter: &egui::Painter, link: &LinkContour, rect: Rect, alpha: f32) {
	let alpha = alpha.clamp(0.0, 1.0);
	let mut mesh = egui::Mesh::default();
	mesh.vertices.reserve(link.points.len());
	for (&pt, &color) in link.points.iter().zip(&link.colors) {
		let pos = Pos2::new(
			rect.left() + pt.x * rect.width(),
			rect.top() + pt.y * rect.height(),
		);
		mesh.colored_vertex(pos, color.gamma_multiply(alpha));
	}
	mesh.indices = link.triangles.clone();
	painter.add(Shape::mesh(mesh));
}

fn paint_stroke(
	painter: &egui::Painter,
	link: &LinkContour,
	rect: Rect,
	drawn: f32,
	stroke_w: f32,
	alpha: f32,
) {
	let drawn = drawn.clamp(0.0, 1.0);
	let map = |pt: Pos2| {
		Pos2::new(
			rect.left() + pt.x * rect.width(),
			rect.top() + pt.y * rect.height(),
		)
	};
	let n = link.points.len();
	let mut pts = Vec::with_capacity(n + 1);
	pts.push(map(link.points[0]));
	for i in 0..n {
		let start = link.cum_len[i];
		let end = link.cum_len[i + 1];
		let next_pt = link.points[(i + 1) % n];
		if drawn >= end {
			pts.push(map(next_pt));
		} else {
			if drawn > start {
				let span = (end - start).max(1e-6);
				let u = ((drawn - start) / span).clamp(0.0, 1.0);
				pts.push(map(link.points[i].lerp(next_pt, u)));
			}
			break;
		}
	}
	if pts.len() < 2 {
		return;
	}
	let color = link.stroke.gamma_multiply(alpha.clamp(0.0, 1.0));
	let first = pts[0];
	let last = pts[pts.len() - 1];
	painter.add(Shape::Path(egui::epaint::PathShape::line(
		pts,
		Stroke::new(stroke_w, color),
	)));
	let cap_r = stroke_w * 0.5;
	painter.circle_filled(first, cap_r, color);
	painter.circle_filled(last, cap_r, color);
}

fn evaluate_frame(phase: f32) -> FrameState {
	let p = phase.rem_euclid(1.0);
	let draw_ease = |t: f32| cubic_bezier(0.65, 0.0, 0.35, 1.0, t);
	let fade_ease = |t: f32| cubic_bezier(0.42, 0.0, 0.58, 1.0, t);

	let global_fade = if p < 0.85 {
		1.0
	} else if p < 0.98 {
		1.0 - fade_ease((p - 0.85) / 0.13)
	} else {
		0.0
	};

	let orange_drawn = if p < 0.34 { draw_ease(p / 0.34) } else { 1.0 };
	let orange_stroke_alpha = if p < 0.05 {
		draw_ease(p / 0.05)
	} else if p < 0.34 {
		1.0
	} else if p < 0.47 {
		1.0 - draw_ease((p - 0.34) / 0.13)
	} else {
		0.0
	};
	let orange_fill_alpha = if p < 0.34 {
		0.0
	} else if p < 0.47 {
		draw_ease((p - 0.34) / 0.13)
	} else {
		1.0
	};

	let steel_drawn = if p < 0.18 {
		0.0
	} else if p < 0.53 {
		draw_ease((p - 0.18) / 0.35)
	} else {
		1.0
	};
	let steel_stroke_alpha = if p < 0.18 {
		0.0
	} else if p < 0.23 {
		draw_ease((p - 0.18) / 0.05)
	} else if p < 0.53 {
		1.0
	} else if p < 0.66 {
		1.0 - draw_ease((p - 0.53) / 0.13)
	} else {
		0.0
	};
	let steel_fill_alpha = if p < 0.53 {
		0.0
	} else if p < 0.66 {
		draw_ease((p - 0.53) / 0.13)
	} else {
		1.0
	};

	FrameState {
		steel: LinkState {
			drawn: steel_drawn,
			stroke_alpha: steel_stroke_alpha * global_fade,
			fill_alpha: steel_fill_alpha * global_fade,
		},
		orange: LinkState {
			drawn: orange_drawn,
			stroke_alpha: orange_stroke_alpha * global_fade,
			fill_alpha: orange_fill_alpha * global_fade,
		},
	}
}

fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
	let t = t.clamp(0.0, 1.0);
	let mut u = t;
	for _ in 0..6 {
		let x = sample_bezier_1d(x1, x2, u) - t;
		let dx = sample_bezier_deriv(x1, x2, u);
		if dx.abs() < 1e-6 {
			break;
		}
		u = (u - x / dx).clamp(0.0, 1.0);
	}
	sample_bezier_1d(y1, y2, u).clamp(0.0, 1.0)
}

fn sample_bezier_1d(c1: f32, c2: f32, u: f32) -> f32 {
	let inv = 1.0 - u;
	3.0 * inv * inv * u * c1 + 3.0 * inv * u * u * c2 + u * u * u
}

fn sample_bezier_deriv(c1: f32, c2: f32, u: f32) -> f32 {
	let inv = 1.0 - u;
	3.0 * inv * inv * c1 + 6.0 * inv * u * (c2 - c1) + 3.0 * u * u * (1.0 - c2)
}

fn parse_svg() -> LoaderGeometry {
	let (vx, vy, vw, vh) = parse_view_box(SVG).unwrap_or((157.0, 196.0, 710.0, 710.0));
	let steel_d = extract_path_d(SVG, "rustcord-loading-steel").expect("steel path in svg");
	let orange_d = extract_path_d(SVG, "rustcord-loading-orange").expect("orange path in svg");

	let steel_stops: &[(f32, [u8; 3])] = &[(0.0, [0xC6, 0xD0, 0xDA]), (1.0, [0x88, 0x95, 0xA5])];
	let orange_stops: &[(f32, [u8; 3])] = &[
		(0.0, [0xFF, 0x78, 0x45]),
		(0.52, [0xF3, 0x60, 0x30]),
		(1.0, [0xD8, 0x49, 0x23]),
	];

	let steel = build_contour(
		steel_d,
		(vx, vy, vw, vh),
		Pos2::new(780.0, 390.0),
		Pos2::new(409.0, 624.0),
		steel_stops,
		Color32::from_rgb(0xC6, 0xD0, 0xDA),
	);
	let orange = build_contour(
		orange_d,
		(vx, vy, vw, vh),
		Pos2::new(705.0, 354.0),
		Pos2::new(226.0, 697.0),
		orange_stops,
		Color32::from_rgb(0xFF, 0x78, 0x45),
	);

	LoaderGeometry {
		steel,
		orange,
		stroke_ratio: 12.0 / vw.max(1.0),
	}
}

fn build_contour(
	d: &str,
	vb: (f32, f32, f32, f32),
	grad_from: Pos2,
	grad_to: Pos2,
	stops: &[(f32, [u8; 3])],
	stroke: Color32,
) -> LinkContour {
	let svg_pts = flatten_svg_path(d);
	let (vx, vy, vw, vh) = vb;
	let points: Vec<Pos2> = svg_pts
		.iter()
		.map(|pt| Pos2::new((pt.x - vx) / vw, (pt.y - vy) / vh))
		.collect();
	let grad_dir = grad_to - grad_from;
	let grad_len_sq = grad_dir.length_sq().max(1e-6);
	let colors = svg_pts
		.iter()
		.map(|pt| {
			let t = ((*pt - grad_from).dot(grad_dir) / grad_len_sq).clamp(0.0, 1.0);
			sample_stops(stops, t)
		})
		.collect();
	let cum_len = cumulative_lengths(&points);
	let triangles = ear_clip(&points);
	LinkContour {
		points,
		colors,
		cum_len,
		triangles,
		stroke,
	}
}

fn sample_stops(stops: &[(f32, [u8; 3])], t: f32) -> Color32 {
	if t <= stops[0].0 {
		let [r, g, b] = stops[0].1;
		return Color32::from_rgb(r, g, b);
	}
	for win in stops.windows(2) {
		let (t0, c0) = win[0];
		let (t1, c1) = win[1];
		if t <= t1 {
			let u = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
			return Color32::from_rgb(
				(c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * u).round() as u8,
				(c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * u).round() as u8,
				(c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * u).round() as u8,
			);
		}
	}
	let [r, g, b] = stops[stops.len() - 1].1;
	Color32::from_rgb(r, g, b)
}

fn parse_view_box(svg: &str) -> Option<(f32, f32, f32, f32)> {
	let start = svg.find("viewBox=\"")? + "viewBox=\"".len();
	let end = start + svg[start..].find('"')?;
	let mut nums = svg[start..end]
		.split(|c: char| c.is_ascii_whitespace() || c == ',')
		.filter(|s| !s.is_empty())
		.filter_map(|s| s.parse::<f32>().ok());
	Some((nums.next()?, nums.next()?, nums.next()?, nums.next()?))
}

fn extract_path_d<'a>(svg: &'a str, marker: &str) -> Option<&'a str> {
	let mut search_from = 0;
	while let Some(tag_rel) = svg[search_from..].find("<path") {
		let tag_start = search_from + tag_rel;
		let tag_end = tag_start + svg[tag_start..].find("/>")?;
		let tag = &svg[tag_start..tag_end];
		if tag.contains(marker) {
			let d_rel = tag.find(" d=\"")? + " d=\"".len();
			let d_end = d_rel + tag[d_rel..].find('"')?;
			return Some(&tag[d_rel..d_end]);
		}
		search_from = tag_end + 2;
	}
	None
}

fn next_f32<'a>(iter: &mut impl Iterator<Item = &'a str>) -> Option<f32> {
	iter.next().and_then(|s| s.parse::<f32>().ok())
}

fn flatten_svg_path(d: &str) -> Vec<Pos2> {
	let mut pts: Vec<Pos2> = Vec::new();
	let push_pt = |pts: &mut Vec<Pos2>, pt: Pos2| {
		if pts
			.last()
			.is_none_or(|prev| (*prev - pt).length_sq() > 1e-4)
		{
			pts.push(pt);
		}
	};

	let mut tokens = d
		.split(|c: char| c.is_ascii_whitespace() || c == ',')
		.filter(|s| !s.is_empty())
		.peekable();
	let mut cmd = ' ';
	let mut cur = Pos2::ZERO;
	let mut start = Pos2::ZERO;

	while let Some(&tok) = tokens.peek() {
		if tok.len() == 1 && tok.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
			cmd = tok.chars().next().unwrap();
			tokens.next();
			if matches!(cmd, 'Z' | 'z') {
				cur = start;
				continue;
			}
		}
		let relative = cmd.is_ascii_lowercase();
		let rel = |x: f32, y: f32, cur: Pos2| -> Pos2 {
			if relative {
				Pos2::new(cur.x + x, cur.y + y)
			} else {
				Pos2::new(x, y)
			}
		};
		match cmd {
			'M' | 'm' => {
				let (Some(x), Some(y)) = (next_f32(&mut tokens), next_f32(&mut tokens)) else {
					break;
				};
				cur = rel(x, y, cur);
				start = cur;
				push_pt(&mut pts, cur);
				cmd = if relative { 'l' } else { 'L' };
			}
			'L' | 'l' => {
				let (Some(x), Some(y)) = (next_f32(&mut tokens), next_f32(&mut tokens)) else {
					break;
				};
				cur = rel(x, y, cur);
				push_pt(&mut pts, cur);
			}
			'H' | 'h' => {
				let Some(x) = next_f32(&mut tokens) else {
					break;
				};
				cur.x = if relative { cur.x + x } else { x };
				push_pt(&mut pts, cur);
			}
			'V' | 'v' => {
				let Some(y) = next_f32(&mut tokens) else {
					break;
				};
				cur.y = if relative { cur.y + y } else { y };
				push_pt(&mut pts, cur);
			}
			'Q' | 'q' => {
				let (Some(x1), Some(y1), Some(x), Some(y)) = (
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
				) else {
					break;
				};
				let p0 = cur;
				let p1 = rel(x1, y1, p0);
				let p2 = rel(x, y, p0);
				for step in 1..=CURVE_STEPS {
					let t = step as f32 / CURVE_STEPS as f32;
					let inv = 1.0 - t;
					let q = Pos2::new(
						inv * inv * p0.x + 2.0 * inv * t * p1.x + t * t * p2.x,
						inv * inv * p0.y + 2.0 * inv * t * p1.y + t * t * p2.y,
					);
					push_pt(&mut pts, q);
				}
				cur = p2;
			}
			'C' | 'c' => {
				let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
					next_f32(&mut tokens),
				) else {
					break;
				};
				let p0 = cur;
				let p1 = rel(x1, y1, p0);
				let p2 = rel(x2, y2, p0);
				let p3 = rel(x, y, p0);
				for step in 1..=CURVE_STEPS {
					let t = step as f32 / CURVE_STEPS as f32;
					let inv = 1.0 - t;
					let inv2 = inv * inv;
					let t2 = t * t;
					let c = Pos2::new(
						inv2 * inv * p0.x
							+ 3.0 * inv2 * t * p1.x
							+ 3.0 * inv * t2 * p2.x
							+ t2 * t * p3.x,
						inv2 * inv * p0.y
							+ 3.0 * inv2 * t * p1.y
							+ 3.0 * inv * t2 * p2.y
							+ t2 * t * p3.y,
					);
					push_pt(&mut pts, c);
				}
				cur = p3;
			}
			_ => break,
		}
	}

	if pts.len() > 2 && (pts[pts.len() - 1] - pts[0]).length_sq() < 1e-4 {
		pts.pop();
	}
	pts
}

fn cumulative_lengths(points: &[Pos2]) -> Vec<f32> {
	let n = points.len();
	let mut cum = Vec::with_capacity(n + 1);
	cum.push(0.0);
	let mut total = 0.0;
	for i in 0..n {
		total += (points[(i + 1) % n] - points[i]).length();
		cum.push(total);
	}
	let inv = if total > 0.0 { 1.0 / total } else { 0.0 };
	for len in &mut cum {
		*len *= inv;
	}
	cum
}

fn signed_area2(points: &[Pos2]) -> f64 {
	let n = points.len();
	let mut area = 0.0f64;
	for i in 0..n {
		let a = points[i];
		let b = points[(i + 1) % n];
		area += f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y);
	}
	area
}

fn cross_f64(a: Pos2, b: Pos2, c: Pos2) -> f64 {
	(f64::from(b.x) - f64::from(a.x)) * (f64::from(c.y) - f64::from(a.y))
		- (f64::from(b.y) - f64::from(a.y)) * (f64::from(c.x) - f64::from(a.x))
}

fn point_in_tri(p: Pos2, a: Pos2, b: Pos2, c: Pos2) -> bool {
	cross_f64(a, b, p) >= 0.0 && cross_f64(b, c, p) >= 0.0 && cross_f64(c, a, p) >= 0.0
}

fn ear_clip(points: &[Pos2]) -> Vec<u32> {
	let n = points.len();
	if n < 3 {
		return Vec::new();
	}
	let mut ring: Vec<usize> = (0..n).collect();
	if signed_area2(points) < 0.0 {
		ring.reverse();
	}
	let mut indices = Vec::with_capacity((n - 2) * 3);
	while ring.len() > 3 {
		let m = ring.len();
		let mut clipped = None;
		for min_cross in [1e-12, 0.0, -1e-12] {
			for k in 0..m {
				let prev = ring[(k + m - 1) % m];
				let curr = ring[k];
				let next = ring[(k + 1) % m];
				let (a, b, c) = (points[prev], points[curr], points[next]);
				if cross_f64(a, b, c) <= min_cross {
					continue;
				}
				let empty = (0..m).all(|j| {
					let idx = ring[j];
					idx == prev || idx == curr || idx == next || !point_in_tri(points[idx], a, b, c)
				});
				if empty {
					clipped = Some((k, prev, curr, next));
					break;
				}
			}
			if clipped.is_some() {
				break;
			}
		}
		let Some((k, prev, curr, next)) = clipped else {
			break;
		};
		indices.push(prev as u32);
		indices.push(curr as u32);
		indices.push(next as u32);
		ring.remove(k);
	}
	if ring.len() == 3 {
		indices.push(ring[0] as u32);
		indices.push(ring[1] as u32);
		indices.push(ring[2] as u32);
	}
	indices
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn svg_links_triangulate_cleanly_within_viewbox() {
		let geo = geometry();
		for link in [&geo.steel, &geo.orange] {
			assert!(link.points.len() >= 12);
			assert_eq!(link.colors.len(), link.points.len());
			assert_eq!(link.cum_len.len(), link.points.len() + 1);
			assert!((link.cum_len[0]).abs() < 1e-6);
			assert!((*link.cum_len.last().unwrap() - 1.0).abs() < 1e-4);
			assert_eq!(link.triangles.len(), (link.points.len() - 2) * 3);
			let tri_area: f64 = link
				.triangles
				.as_chunks::<3>()
				.0
				.iter()
				.map(|tri| {
					cross_f64(
						link.points[tri[0] as usize],
						link.points[tri[1] as usize],
						link.points[tri[2] as usize],
					)
				})
				.sum();
			assert!(
				(tri_area - signed_area2(&link.points).abs()).abs() < 1e-5,
				"triangulated area diverged from contour area"
			);
			for pt in &link.points {
				assert!(
					(0.0..=1.0).contains(&pt.x) && (0.0..=1.0).contains(&pt.y),
					"vertex out of unit square: {pt:?}"
				);
			}
		}
	}

	#[test]
	fn keyframe_phases_match_svg_choreography_and_reduced_motion_is_static() {
		let early = evaluate_frame(0.10);
		assert!(early.orange.stroke_alpha > 0.9);
		assert!(early.orange.drawn > 0.0 && early.orange.drawn < 1.0);
		assert_eq!(early.steel.stroke_alpha, 0.0);
		assert_eq!(early.steel.fill_alpha, 0.0);

		let mid = evaluate_frame(0.75);
		assert!((mid.orange.fill_alpha - 1.0).abs() < 1e-4);
		assert!((mid.steel.fill_alpha - 1.0).abs() < 1e-4);
		assert_eq!(mid.orange.stroke_alpha, 0.0);
		assert_eq!(mid.steel.stroke_alpha, 0.0);

		let end = evaluate_frame(0.99);
		assert_eq!(end.orange.fill_alpha, 0.0);
		assert_eq!(end.steel.fill_alpha, 0.0);

		let ctx = egui::Context::default();
		design::set_reduced_motion(&ctx, true);
		let run = |time: f64| {
			let mut requested = false;
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(120.0, 120.0))),
					..Default::default()
				},
				|ui| {
					brand_loader(ui, 72.0);
					requested = ui.ctx().has_requested_repaint();
				},
			);
			let meshes = output
				.shapes
				.iter()
				.filter(|s| matches!(s.shape, Shape::Mesh(_)))
				.count();
			output.drop_without_applying_deltas();
			(meshes, requested)
		};
		let _ = run(0.0);
		let _ = run(0.2);
		let (mesh_count, reduced_repaint) = run(0.5);
		assert_eq!(mesh_count, 2);
		assert!(!reduced_repaint);

		design::set_reduced_motion(&ctx, false);
		let (_, anim_repaint) = run(0.6);
		assert!(anim_repaint);
	}
}
