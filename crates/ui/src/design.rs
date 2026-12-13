//! Rustcord theme tokens, presets and typography shared by every native view.
//!
//! The palette is resolved from egui's light/dark mode plus a process-wide [`Variant`]
//! (the cool Rustcord neutrals, deep black, blue-grey, or a gradient recolour). Gradient
//! variants paint a backdrop under translucent surfaces; see [`paint_backdrop`].
use egui::{
	Color32, FontFamily, FontId, RichText, Stroke, emath::GuiRounding,
	epaint::FontColorTransferFunction,
};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

/// Tooltip text that is only formatted while the tooltip is actually shown.
///
/// `Response::on_hover_text(format!(..))` evaluates its argument every frame for every widget;
/// lists of messages, reactions and channels otherwise allocate a string per row per frame.
pub trait LazyHover {
	fn on_hover_text_with(self, text: impl FnOnce() -> String) -> Self;
}
impl LazyHover for egui::Response {
	fn on_hover_text_with(self, text: impl FnOnce() -> String) -> Self {
		self.on_hover_ui(|ui| {
			// Same layout as `on_hover_text`: keep dynamic tooltips from shrinking (egui #5167).
			ui.set_max_width(ui.spacing().tooltip_width);
			ui.label(text());
		})
	}
}

pub fn rail_name(response: &egui::Response, name: impl AsRef<str>) {
	let name = name.as_ref();
	if name.is_empty() {
		return;
	}
	let dragging = response
		.ctx
		.input(|input| input.pointer.is_decidedly_dragging());
	// The right-click menu replaces the name card; both would cover the same spot.
	if dragging || response.context_menu_opened() {
		return;
	}
	if !response.contains_pointer() && !response.hovered() && !response.has_focus() {
		return;
	}
	let ctx = &response.ctx;
	let (fade, slide) = popout_entrance(ctx, response.id.with("rail-name-enter"));
	if fade < 0.01 {
		return;
	}
	let style = ctx.style_of(ctx.theme());
	let painter = ctx.layer_painter(egui::LayerId::new(
		egui::Order::Tooltip,
		response.id.with("rail-name"),
	));
	let font_id = egui::TextStyle::Body.resolve(style.as_ref());
	let text_color = style
		.visuals
		.widgets
		.noninteractive
		.fg_stroke
		.color
		.gamma_multiply(fade);
	let galley = painter.layout(
		name.to_owned(),
		font_id,
		text_color,
		style.spacing.tooltip_width,
	);
	let margin = style.spacing.menu_margin;
	let size = galley.size() + margin.sum();
	let screen = ctx.content_rect();
	let slide_offset = slide * 0.75;
	let mut on_right = true;
	let mut min = egui::pos2(
		response.rect.right() + 9.0 - slide_offset,
		response.rect.center().y - size.y * 0.5,
	);
	if min.x + size.x > screen.right() {
		on_right = false;
		min.x = (response.rect.left() - 9.0 - size.x + slide_offset).max(screen.left());
	}
	min.y = min
		.y
		.clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
	let rect = egui::Rect::from_min_size(min, size);
	let mut shadow = style.visuals.popup_shadow;
	shadow.color = shadow.color.gamma_multiply(fade);
	painter.add(shadow.as_shape(rect, 8));
	let fill = style.visuals.window_fill().gamma_multiply(fade);
	let rim_color =
		hairline_color(effective_dark(ctx.theme() == egui::Theme::Dark)).gamma_multiply(fade);
	painter.rect(
		rect,
		8,
		fill,
		Stroke::new(1.0, rim_color),
		egui::StrokeKind::Inside,
	);
	let caret_y = response
		.rect
		.center()
		.y
		.clamp(rect.top() + 8.0, rect.bottom() - 8.0);
	let caret = if on_right {
		vec![
			egui::pos2(rect.left() + 0.5, caret_y - 4.5),
			egui::pos2(rect.left() - 4.5, caret_y),
			egui::pos2(rect.left() + 0.5, caret_y + 4.5),
		]
	} else {
		vec![
			egui::pos2(rect.right() - 0.5, caret_y - 4.5),
			egui::pos2(rect.right() + 4.5, caret_y),
			egui::pos2(rect.right() - 0.5, caret_y + 4.5),
		]
	};
	painter.add(egui::Shape::convex_polygon(caret, fill, Stroke::NONE));
	painter.galley(rect.min + margin.left_top(), galley, text_color);
}

/// Recolour preset layered over the light/dark preference.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Variant {
	/// The house palette: neutral grey surfaces, following the light/dark preference.
	#[default]
	Standard = 0,
	/// Deep black surfaces for OLED displays.
	Eclipse = 1,
	/// Lighter blue-grey surfaces.
	Slate = 2,
	Nightfall = 3,
	Ember = 4,
	Verdant = 5,
	Afterglow = 6,
	Graphite = 7,
	Frost = 8,
	Sakura = 9,
}
impl Variant {
	pub const ALL: [Variant; 10] = [
		Variant::Standard,
		Variant::Eclipse,
		Variant::Slate,
		Variant::Graphite,
		Variant::Frost,
		Variant::Sakura,
		Variant::Nightfall,
		Variant::Ember,
		Variant::Verdant,
		Variant::Afterglow,
	];
	pub fn label(self) -> &'static str {
		match self {
			Variant::Standard => "Rustcord",
			Variant::Eclipse => "Eclipse",
			Variant::Slate => "Slate",
			Variant::Graphite => "Graphite",
			Variant::Frost => "Frost",
			Variant::Sakura => "Sakura",
			Variant::Nightfall => "Nightfall",
			Variant::Ember => "Ember",
			Variant::Verdant => "Verdant",
			Variant::Afterglow => "Afterglow",
		}
	}
	/// Stable identifier for persistence.
	pub fn key(self) -> &'static str {
		match self {
			Variant::Standard => "standard",
			Variant::Eclipse => "eclipse",
			Variant::Slate => "slate",
			Variant::Graphite => "graphite",
			Variant::Frost => "frost",
			Variant::Sakura => "sakura",
			Variant::Nightfall => "nightfall",
			Variant::Ember => "ember",
			Variant::Verdant => "verdant",
			Variant::Afterglow => "afterglow",
		}
	}
	/// Keys written by builds that shipped the previous theme names.
	fn legacy_key(self) -> &'static str {
		match self {
			Variant::Standard => "standard",
			Variant::Eclipse => "onyx",
			Variant::Slate => "ash",
			Variant::Graphite => "macos-dark",
			Variant::Frost => "macos-light",
			Variant::Sakura => "sakura",
			Variant::Nightfall => "midnight-blurple",
			Variant::Ember => "crimson-moon",
			Variant::Verdant => "forest",
			Variant::Afterglow => "sunset",
		}
	}
	pub fn from_key(key: &str) -> Option<Variant> {
		Variant::ALL
			.into_iter()
			.find(|v| v.key() == key || v.legacy_key() == key)
	}
	pub fn is_light(self) -> bool {
		matches!(self, Variant::Frost)
	}
	/// Gradient variants ignore the light/dark preference and always use dark text.
	pub fn is_gradient(self) -> bool {
		matches!(
			self,
			Variant::Nightfall | Variant::Ember | Variant::Verdant | Variant::Afterglow
		)
	}
	fn from_u8(value: u8) -> Variant {
		Variant::ALL
			.into_iter()
			.find(|v| *v as u8 == value)
			.unwrap_or_default()
	}
}

fn effective_dark_for(variant: Variant, dark: bool) -> bool {
	if variant.is_light() {
		false
	} else if variant != Variant::Standard {
		true
	} else {
		dark
	}
}

/// Keeps fixed-polarity presets matched to their own border/shadow polarity regardless of OS theme.
pub fn effective_dark(dark: bool) -> bool {
	effective_dark_for(variant(), dark)
}
static VARIANT: AtomicU8 = AtomicU8::new(0);
static PRIMARY_COLOR: AtomicU32 = AtomicU32::new(0);
static MINIMIZE_AVAILABLE: AtomicBool = AtomicBool::new(true);

/// Whether the window manager can minimize; the title bar drops its Minimize button otherwise.
pub fn set_minimize_available(available: bool) {
	MINIMIZE_AVAILABLE.store(available, Ordering::Relaxed);
}

pub fn primary_color() -> Option<[u8; 3]> {
	let value = PRIMARY_COLOR.load(Ordering::Relaxed);
	(value != 0).then_some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}
pub fn set_primary_color(primary: Option<[u8; 3]>) {
	// The high byte distinguishes custom black from the default accent.
	PRIMARY_COLOR.store(
		primary.map_or(0, |[r, g, b]| u32::from_be_bytes([1, r, g, b])),
		Ordering::Relaxed,
	);
}
/// Shared swatch and direct #RRGGBB input for app, profile and folder colors.
pub fn color_edit(ui: &mut egui::Ui, color: &mut [u8; 3]) -> egui::Response {
	let swatch = ui.color_edit_button_srgb(color);
	let mut value = u32::from_be_bytes([0, color[0], color[1], color[2]]);
	let hex = ui
		.add(
			egui::DragValue::new(&mut value)
				.clip_text(true)
				.range(0..=0xFFFFFF)
				.hexadecimal(6, false, true)
				.prefix("#")
				.custom_parser(|text| parse_hex_color(text).map(f64::from))
				.update_while_editing(false),
		)
		.on_hover_text(crate::i18n::translate(
			"design-color-edit-hex-color-rrggbb-click-to-type-or-paste",
		));
	if hex.changed() {
		let [_, r, g, b] = value.to_be_bytes();
		*color = [r, g, b];
	}
	swatch | hex
}
fn parse_hex_color(text: &str) -> Option<u32> {
	let text = text.trim();
	let text = text.strip_prefix('#').unwrap_or(text);
	if text.len() != 6 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
		return None;
	}
	u32::from_str_radix(text, 16).ok()
}
pub fn variant() -> Variant {
	Variant::from_u8(VARIANT.load(Ordering::Relaxed))
}
/// Select a variant; call [`apply`] afterwards so egui's own widgets follow it.
pub fn set_variant(variant: Variant) {
	VARIANT.store(variant as u8, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
	/// Window frame: title bar and server rail.
	pub base: Color32,
	/// Channel and member lists.
	pub sidebar: Color32,
	/// Conversation area.
	pub chat: Color32,
	/// Composer, cards, inputs and popovers.
	pub raised: Color32,
	pub hover: Color32,
	pub selected: Color32,
	pub border: Color32,
	/// Headings and author names.
	pub text_strong: Color32,
	pub text: Color32,
	pub muted: Color32,
	pub link: Color32,
	pub accent: Color32,
	pub accent_text: Color32,
	pub positive: Color32,
	pub warning: Color32,
	pub danger: Color32,
	pub mention_bg: Color32,
	pub mention_text: Color32,
	/// Two-stop backdrop gradient (top-left to bottom-right) under translucent surfaces.
	pub backdrop: Option<[Color32; 2]>,
	/// Alias of `chat`, kept for older call sites.
	pub canvas: Color32,
	/// Alias of `sidebar`, kept for older call sites.
	pub surface: Color32,
}
/// Dark themes' default danger red, tuned for red text and outlines on dark surfaces.
const DARK_DANGER: Color32 = rgb(0xef5561);
/// Discord's solid count-badge and LIVE-pill red, deeper so white text stays crisp.
const BADGE_RED: Color32 = rgb(0xd22d39);
impl Palette {
	/// Fill for solid badges and pills carrying white text. A theme's own danger color is
	/// kept; the dark default text red would read washed out as a fill.
	pub fn badge_fill(&self) -> Color32 {
		if self.danger == DARK_DANGER {
			BADGE_RED
		} else {
			self.danger
		}
	}
}
const fn rgb(value: u32) -> Color32 {
	Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}
const fn rgba(value: u32, alpha: u8) -> Color32 {
	Color32::from_rgba_premultiplied(
		((value >> 16) as u8 as u32 * alpha as u32 / 255) as u8,
		((value >> 8) as u8 as u32 * alpha as u32 / 255) as u8,
		(value as u8 as u32 * alpha as u32 / 255) as u8,
		alpha,
	)
}
/// Rustcord azure: the house accent, packed for call sites that speak in integer colours.
pub const DEFAULT_PRIMARY_RGB: u32 = 0x1a72e8;
pub const DEFAULT_PRIMARY_COLOR: [u8; 3] = [
	(DEFAULT_PRIMARY_RGB >> 16) as u8,
	(DEFAULT_PRIMARY_RGB >> 8) as u8,
	DEFAULT_PRIMARY_RGB as u8,
];
const PRIMARY: Color32 = Color32::from_rgb(
	DEFAULT_PRIMARY_COLOR[0],
	DEFAULT_PRIMARY_COLOR[1],
	DEFAULT_PRIMARY_COLOR[2],
);
const MENTION_BG: Color32 = rgba(DEFAULT_PRIMARY_RGB, 76);
fn dark_common(
	base: Color32,
	sidebar: Color32,
	chat: Color32,
	raised: Color32,
	hover: Color32,
	selected: Color32,
	border: Color32,
) -> Palette {
	Palette {
		base,
		sidebar,
		chat,
		raised,
		hover,
		selected,
		border,
		text_strong: rgb(0xf2f3f5),
		text: rgb(0xd8dae0),
		muted: rgb(0x989ba6),
		link: rgb(0x54abff),
		accent: PRIMARY,
		accent_text: Color32::WHITE,
		positive: rgb(0x2fb87a),
		warning: rgb(0xe8a33d),
		danger: DARK_DANGER,
		mention_bg: MENTION_BG,
		mention_text: rgb(0xbcd9ff),
		backdrop: None,
		canvas: chat,
		surface: sidebar,
	}
}
/// Gradient preset with an opaque border, like the flat presets, for stable fractional-scale edges.
fn gradient(stops: [u32; 2], border: u32) -> Palette {
	let mut p = dark_common(
		Color32::from_black_alpha(140),
		Color32::from_black_alpha(90),
		Color32::from_black_alpha(90),
		Color32::from_black_alpha(120),
		Color32::from_white_alpha(18),
		Color32::from_white_alpha(34),
		rgb(border),
	);
	p.text = rgb(0xe6eaf2);
	p.muted = rgb(0xafb6c4);
	p.backdrop = Some([rgb(stops[0]), rgb(stops[1])]);
	p
}
/// Resolve a built-in preset with the current accent, before extension overrides or surface blending.
pub fn builtin_colors(dark: bool, variant: Variant) -> Palette {
	let palette = match variant {
		Variant::Standard if dark => dark_common(
			rgb(0x111215),
			rgb(0x16171a),
			rgb(0x1c1d21),
			rgb(0x25272c),
			rgb(0x2b2d34),
			rgb(0x333640),
			rgb(0x2b2e35),
		),
		Variant::Standard => Palette {
			base: rgb(0xeceef2),
			sidebar: rgb(0xf5f6f8),
			chat: Color32::WHITE,
			raised: rgb(0xf0f1f5),
			hover: rgb(0xe8ebf0),
			selected: rgb(0xdce0e8),
			border: rgb(0xe0e3ea),
			text_strong: rgb(0x111215),
			text: rgb(0x2a2c33),
			muted: rgb(0x5c606c),
			link: rgb(0x0b63d6),
			accent: PRIMARY,
			accent_text: Color32::WHITE,
			positive: rgb(0x1c9c63),
			warning: rgb(0xc8860f),
			danger: rgb(0xd23742),
			mention_bg: MENTION_BG,
			mention_text: rgb(0x14508f),
			backdrop: None,
			canvas: Color32::WHITE,
			surface: rgb(0xf5f6f8),
		},
		Variant::Eclipse => dark_common(
			Color32::BLACK,
			rgb(0x070708),
			rgb(0x070708),
			rgb(0x141416),
			rgb(0x17171a),
			rgb(0x222226),
			rgb(0x1c1c20),
		),
		Variant::Slate => dark_common(
			rgb(0x1b1f2a),
			rgb(0x262b38),
			rgb(0x2c3140),
			rgb(0x343a4b),
			rgb(0x3a4052),
			rgb(0x41485c),
			rgb(0x3a4152),
		),
		Variant::Graphite => Palette {
			base: rgb(0x161618),
			sidebar: rgb(0x1e1e20),
			chat: rgb(0x242426),
			raised: rgb(0x2e2e32),
			hover: rgb(0x38383d),
			selected: rgb(0x424248),
			border: rgb(0x38383c),
			text_strong: rgb(0xf5f5f7),
			text: rgb(0xe5e5ea),
			muted: rgb(0x98989d),
			link: rgb(0x409cff),
			accent: rgb(0x0071e3),
			accent_text: Color32::WHITE,
			positive: rgb(0x30d158),
			warning: rgb(0xff9f0a),
			danger: DARK_DANGER,
			mention_bg: rgba(0x0071e3, 76),
			mention_text: rgb(0xa6d1ff),
			backdrop: None,
			canvas: rgb(0x242426),
			surface: rgb(0x1e1e20),
		},
		Variant::Frost => Palette {
			base: rgb(0xe4e6eb),
			sidebar: rgb(0xf2f3f7),
			chat: Color32::WHITE,
			raised: rgb(0xf4f5f8),
			hover: rgb(0xe9ecf2),
			selected: rgb(0xdce1ec),
			border: rgb(0xd8dce4),
			text_strong: rgb(0x1d1d1f),
			text: rgb(0x2c2c2e),
			muted: rgb(0x5b5e66),
			link: rgb(0x0066cc),
			accent: rgb(0x0071e3),
			accent_text: Color32::WHITE,
			positive: rgb(0x1f9d55),
			warning: rgb(0xc87a00),
			danger: rgb(0xd70015),
			mention_bg: rgba(0x0071e3, 38),
			mention_text: rgb(0x0051a8),
			backdrop: None,
			canvas: Color32::WHITE,
			surface: rgb(0xf2f3f7),
		},
		Variant::Sakura => Palette {
			base: rgb(0x151315),
			sidebar: rgb(0x1b181b),
			chat: rgb(0x201c20),
			raised: rgb(0x282328),
			hover: rgb(0x312a31),
			selected: rgb(0x3a313a),
			border: rgb(0x322a32),
			text_strong: rgb(0xf0e9ec),
			text: rgb(0xdad1d6),
			muted: rgb(0x9e9199),
			link: rgb(0xd696ad),
			accent: rgb(0xc77d97),
			accent_text: rgb(0x181014),
			positive: rgb(0x6ec29a),
			warning: rgb(0xdfb26d),
			danger: DARK_DANGER,
			mention_bg: rgba(0xc77d97, 36),
			mention_text: rgb(0xebc6d3),
			backdrop: None,
			canvas: rgb(0x201c20),
			surface: rgb(0x1b181b),
		},
		Variant::Nightfall => gradient([0x35519f, 0x1b1440], 0x2f3451),
		Variant::Ember => gradient([0x8c2340, 0x140609], 0x41262e),
		Variant::Verdant => gradient([0x2b6350, 0x081a15], 0x283934),
		Variant::Afterglow => gradient([0xd9663c, 0x35205e], 0x5b3b40),
	};
	customize(palette, primary_color())
}
#[derive(Clone, Copy)]
struct ExtensionPalette {
	colors: [Option<Color32>; 18],
	backdrop: Option<[Color32; 2]>,
	background: Option<extensions::Background>,
}
thread_local! {
	static EXTENSION_THEME: std::cell::Cell<Option<[ExtensionPalette; 2]>> = const { std::cell::Cell::new(None) };
	static EXTENSION_STYLE: std::cell::Cell<extensions::ThemeStyle> = std::cell::Cell::new(extensions::ThemeStyle::default());
	static WINDOW_EFFECTS: std::cell::Cell<(bool, u8, u8)> = const { std::cell::Cell::new((false, 15, 50)) };
	static BACKGROUND_IMAGE: std::cell::RefCell<Option<(std::sync::Arc<egui::ColorImage>, egui::TextureHandle)>> = const { std::cell::RefCell::new(None) };
}

/// Transparency always covers every surface: rail, sidebars, headers, chat and composer.
pub fn set_window_effects(enabled: bool, transparency: u8, blur: u8) {
	WINDOW_EFFECTS.set((enabled, transparency.min(100), blur.min(100)));
}

pub fn default_window_effects() -> (bool, u8, u8) {
	WINDOW_EFFECTS.get()
}

/// Relative glyph scale shared by standard icon controls. Custom paint/layout geometry is unchanged.
pub fn icon_scale() -> f32 {
	f32::from(EXTENSION_STYLE.get().icon_size.unwrap_or(20)) / 20.0
}

pub fn window_effects() -> (bool, u8, u8) {
	let defaults = default_window_effects();
	if !defaults.0 {
		return defaults;
	}
	let style = EXTENSION_STYLE.get();
	(
		defaults.0 && style.transparency_blur.unwrap_or(true),
		style.transparency.unwrap_or(defaults.1),
		style.blur.unwrap_or(defaults.2),
	)
}
const THEME_FIELDS: [&str; 18] = [
	"base",
	"sidebar",
	"chat",
	"raised",
	"hover",
	"selected",
	"border",
	"text_strong",
	"text",
	"muted",
	"link",
	"accent",
	"accent_text",
	"positive",
	"warning",
	"danger",
	"mention_bg",
	"mention_text",
];
fn extension_palette(theme: &extensions::ThemePalette) -> Option<ExtensionPalette> {
	let color = |text: &str| {
		extensions::parse_color(text)
			.ok()
			.map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
	};
	let mut colors = [None; 18];
	for (name, value) in &theme.colors {
		let index = THEME_FIELDS.iter().position(|field| *field == name)?;
		colors[index] = Some(color(value)?);
	}
	let backdrop = match &theme.backdrop {
		Some([a, b]) => Some([color(a)?, color(b)?]),
		None => None,
	};
	Some(ExtensionPalette {
		colors,
		backdrop,
		background: theme.background,
	})
}
/// Install color and native control overrides; malformed themes reset to built-in appearance.
/// Call [`apply`] after changing this value. No parsing or allocation runs while drawing.
pub fn set_extension_theme(theme: Option<&extensions::Theme>) {
	let theme = theme.filter(|theme| theme.validate().is_ok());
	let palettes = theme.and_then(|theme| {
		Some([
			extension_palette(&theme.light)?,
			extension_palette(&theme.dark)?,
		])
	});
	EXTENSION_THEME.set(palettes);
	EXTENSION_STYLE.set(theme.map_or_else(extensions::ThemeStyle::default, |theme| theme.style));
	if theme.is_none() {
		BACKGROUND_IMAGE.with(|image| *image.borrow_mut() = None);
	}
}

/// Upload only a changed worker-decoded image; slider changes reuse the texture.
pub fn set_background_image(ctx: &egui::Context, image: Option<std::sync::Arc<egui::ColorImage>>) {
	BACKGROUND_IMAGE.with(|current| {
		let mut current = current.borrow_mut();
		if let Some(image) = image {
			if image
				.resolution()
				.iter()
				.any(|side| *side > ctx.input(|input| input.max_texture_side))
			{
				*current = None;
				return;
			}
			if current
				.as_ref()
				.is_some_and(|(old, _)| std::sync::Arc::ptr_eq(old, &image))
			{
				return;
			}
			let texture = ctx.load_texture(
				"theme-background",
				image.clone(),
				egui::TextureOptions::LINEAR,
			);
			*current = Some((image, texture));
		} else {
			*current = None;
		}
	});
}

pub fn has_window_background(ui: &egui::Ui) -> bool {
	BACKGROUND_IMAGE.with(|image| image.borrow().is_some())
		&& EXTENSION_THEME.get().is_some_and(|palettes| {
			palettes[usize::from(ui.visuals().dark_mode)]
				.background
				.unwrap_or_default()
				.target
				== extensions::BackgroundTarget::Window
		})
}

#[derive(Clone, Copy)]
pub enum ImageSection {
	TopBar,
	ServerList,
	ChannelList,
	MessageList,
	MemberList,
	Composer,
}

/// Cover one window image with a section surface. Only the surface changes opacity.
pub fn section_surface(ui: &egui::Ui, color: Color32, section: ImageSection) -> Color32 {
	let (enabled, transparency, _) = window_effects();
	if !has_window_background(ui) {
		return color;
	}
	let Some(sections) = EXTENSION_THEME.get().and_then(|palettes| {
		palettes[usize::from(ui.visuals().dark_mode)]
			.background?
			.sections
	}) else {
		return color;
	};
	let mut opacity = match section {
		ImageSection::TopBar => sections.top_bar,
		ImageSection::ServerList => sections.server_list,
		ImageSection::ChannelList => sections.channel_list,
		ImageSection::MessageList => sections.message_list,
		ImageSection::MemberList => sections.member_list,
		ImageSection::Composer => sections.composer,
	};
	if enabled {
		opacity = (u16::from(opacity) * u16::from(100 - transparency) / 100) as u8;
	}
	let [r, g, b, _] = color.to_srgba_unmultiplied();
	Color32::from_rgba_unmultiplied(r, g, b, (u16::from(opacity) * 255 / 100) as u8)
}

/// Opacity of the conversation surface; below 255 the desktop or an image shows through.
pub fn chat_alpha(ui: &egui::Ui) -> u8 {
	section_surface(ui, window_palette(ui).chat, ImageSection::MessageList).a()
}

/// Message cards sit on an already-painted chat surface. Opaque chat lifts the card a step
/// away from the conversation. Translucent chat gets a thin frosted coat instead, so nested
/// cards and answer rows stay distinguishable without covering the background again.
pub fn message_card_fill(ui: &egui::Ui, color: Color32) -> Color32 {
	let alpha = chat_alpha(ui);
	let dark = effective_dark(ui.visuals().dark_mode);
	if alpha == 255 {
		return card_lift(dark, color);
	}
	let [r, g, b, _] = color.to_srgba_unmultiplied();
	let tone = if dark {
		mix(Color32::from_rgb(r, g, b), Color32::WHITE, 0.55)
	} else {
		Color32::from_rgb(r, g, b)
	};
	tone.gamma_multiply(f32::from(16 + u16::from(alpha) * 8 / 255) / 255.0)
}

/// Moves an opaque card fill slightly away from the conversation colour.
fn card_lift(dark: bool, color: Color32) -> Color32 {
	if dark {
		mix(color, Color32::WHITE, 0.03)
	} else {
		mix(color, Color32::BLACK, 0.015)
	}
}

/// Opaque card fill for containers that must not let translucent chat show through.
pub fn opaque_card_fill(ui: &egui::Ui, color: Color32) -> Color32 {
	card_lift(effective_dark(ui.visuals().dark_mode), color)
}

/// Edge for message cards: the palette border on opaque chat, a hairline on glass.
pub fn message_card_stroke(ui: &egui::Ui) -> Stroke {
	if chat_alpha(ui) == 255 {
		Stroke::new(1.0, palette(ui).border)
	} else {
		hairline(ui)
	}
}

/// Surface underneath a message card or fenced code block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MessageCardSurface {
	Opaque,
	Conversation,
	CompactConversation,
}

impl MessageCardSurface {
	pub(crate) fn fill(self, ui: &egui::Ui, color: Color32) -> Color32 {
		match self {
			Self::Opaque => color,
			Self::Conversation | Self::CompactConversation => message_card_fill(ui, color),
		}
	}
}

/// Controls floating on a see-through conversation become frosted glass with a hairline
/// edge: always denser than the surface behind them, so text stays legible at any setting.
pub fn glass(ui: &egui::Ui, color: Color32) -> (Color32, Stroke) {
	let behind = u16::from(chat_alpha(ui));
	if behind == 255 {
		return (color, Stroke::NONE);
	}
	let alpha = behind + (255 - behind) * 9 / 20;
	let [r, g, b, _] = color.to_srgba_unmultiplied();
	(
		Color32::from_rgba_unmultiplied(r, g, b, alpha as u8),
		hairline(ui),
	)
}

pub fn hairline_color(dark: bool) -> Color32 {
	if dark {
		Color32::from_white_alpha(20)
	} else {
		Color32::from_black_alpha(18)
	}
}

pub fn hairline(ui: &egui::Ui) -> Stroke {
	Stroke::new(1.0, hairline_color(effective_dark(ui.visuals().dark_mode)))
}

/// A [`glass`] frame whose hairline sits inside `margin`, so see-through and opaque surfaces
/// keep the same size and the composer stays level with the account card.
pub fn glass_frame(ui: &egui::Ui, color: Color32, margin: egui::Margin) -> egui::Frame {
	let (fill, edge) = glass(ui, color);
	let inset = edge.width as i8;
	egui::Frame::new()
		.fill(fill)
		.stroke(edge)
		.inner_margin(egui::Margin {
			left: margin.left - inset,
			right: margin.right - inset,
			top: margin.top - inset,
			bottom: margin.bottom - inset,
		})
}

/// Whether every chrome section must paint only its own surface. Translucent coats stack, so
/// under a window image or desktop transparency no shared column fill may sit beneath them;
/// otherwise the title bar, rail and account strip would each show a different opacity.
pub fn layered_sections(ui: &egui::Ui) -> bool {
	let (enabled, transparency, _) = window_effects();
	has_window_background(ui) || (enabled && transparency > 0)
}

/// Fill the notches outside a rounded corner at `corner`, for surfaces that cannot paint a
/// shared coat underneath. `inward` points from the corner into the rounded rect.
pub fn paint_corner_notch(
	painter: &egui::Painter,
	corner: egui::Pos2,
	inward: egui::Vec2,
	radius: f32,
	color: Color32,
) {
	const STEPS: usize = 8;
	let center = corner + inward * radius;
	// A fan from the square corner covers the concave notch without overlapping the arc.
	let mut points = vec![corner];
	points.extend((0..=STEPS).map(|step| {
		let angle = std::f32::consts::FRAC_PI_2 * step as f32 / STEPS as f32;
		center - egui::vec2(inward.x * angle.cos(), inward.y * angle.sin()) * radius
	}));
	painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Fill and edge of the account card. With layered sections a second coat would make the card
/// denser than the rail beside it, so it adds none and is outlined by a hairline instead;
/// opaque chrome keeps the raised card.
pub fn account_card_surface(ui: &egui::Ui) -> (Color32, Stroke) {
	if layered_sections(ui) {
		(Color32::TRANSPARENT, hairline(ui))
	} else {
		(palette(ui).raised, hairline(ui))
	}
}

pub fn has_section_background(ui: &egui::Ui) -> bool {
	has_window_background(ui)
		&& EXTENSION_THEME.get().is_some_and(|palettes| {
			palettes[usize::from(ui.visuals().dark_mode)]
				.background
				.is_some_and(|background| background.sections.is_some())
		})
}

/// Keep large hover rows translucent over a shared background image.
pub fn row_highlight(ui: &egui::Ui, color: Color32, strength: f32) -> Color32 {
	if has_section_background(ui) {
		let [r, g, b, _] = color.to_srgba_unmultiplied();
		Color32::from_rgba_unmultiplied(r, g, b, 48)
	} else {
		color.gamma_multiply(strength)
	}
}

/// A message-area image sits above the chat surface and below message content.
pub fn paint_chat_background(ui: &egui::Ui, rect: egui::Rect) {
	let background = EXTENSION_THEME
		.get()
		.and_then(|palettes| palettes[usize::from(ui.visuals().dark_mode)].background)
		.unwrap_or_default();
	if background.target != extensions::BackgroundTarget::Chat {
		return;
	}
	BACKGROUND_IMAGE.with(|image| {
		if let Some((_, texture)) = image.borrow().as_ref() {
			paint_background_image(
				ui.painter(),
				rect,
				texture,
				translucent_background(background),
			);
		}
	});
}

// Only app backgrounds follow desktop transparency; editor thumbnails stay unchanged.
fn translucent_background(mut background: extensions::Background) -> extensions::Background {
	let (enabled, transparency, _) = window_effects();
	if enabled {
		background.opacity =
			(u16::from(background.opacity) * u16::from(100 - transparency) / 100) as u8;
	}
	background
}

/// Draw a centered static image without changing its aspect ratio.
pub fn paint_background_image(
	painter: &egui::Painter,
	rect: egui::Rect,
	texture: &egui::TextureHandle,
	background: extensions::Background,
) {
	if rect.width() <= 0.0 || rect.height() <= 0.0 || background.opacity == 0 {
		return;
	}
	let size = texture.resolution_vec2();
	let ratio = rect.size() / size;
	let scale = match background.fit {
		extensions::BackgroundFit::Cover => ratio.x.max(ratio.y),
		extensions::BackgroundFit::Contain => ratio.x.min(ratio.y),
	};
	let image_rect = egui::Rect::from_center_size(rect.center(), size * scale);
	painter
		.with_clip_rect(rect.intersect(painter.clip_rect()))
		.image(
			texture.id(),
			image_rect,
			egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
			Color32::from_white_alpha((u16::from(background.opacity) * 255 / 100) as u8),
		);
}
fn recolor(mut palette: Palette, theme: ExtensionPalette) -> Palette {
	for (destination, color) in [
		&mut palette.base,
		&mut palette.sidebar,
		&mut palette.chat,
		&mut palette.raised,
		&mut palette.hover,
		&mut palette.selected,
		&mut palette.border,
		&mut palette.text_strong,
		&mut palette.text,
		&mut palette.muted,
		&mut palette.link,
		&mut palette.accent,
		&mut palette.accent_text,
		&mut palette.positive,
		&mut palette.warning,
		&mut palette.danger,
		&mut palette.mention_bg,
		&mut palette.mention_text,
	]
	.into_iter()
	.zip(theme.colors)
	{
		if let Some(color) = color {
			*destination = color;
		}
	}
	palette.backdrop = theme.backdrop;
	palette.canvas = palette.chat;
	palette.surface = palette.sidebar;
	palette
}
/// Index of `accent` in [`THEME_FIELDS`].
const ACCENT_FIELD: usize = 11;
/// Whether the active community theme brings its own accent for this mode. Such a theme
/// replaces the user's primary colour instead of being tinted by it.
pub fn theme_sets_accent(dark: bool) -> bool {
	EXTENSION_THEME
		.get()
		.is_some_and(|palettes| palettes[usize::from(dark)].colors[ACCENT_FIELD].is_some())
}
/// Resolve theme and accent colors before applying desktop opacity.
fn resolved_colors(dark: bool, variant: Variant) -> Palette {
	let mut palette = builtin_colors(dark, variant);
	let mut themed_accent = false;
	if let Some(palettes) = EXTENSION_THEME.get() {
		let theme = palettes[usize::from(dark)];
		themed_accent = theme.colors[ACCENT_FIELD].is_some();
		palette = recolor(palette, theme);
	}
	if themed_accent {
		palette
	} else {
		customize(palette, primary_color())
	}
}
pub fn colors(dark: bool, variant: Variant) -> Palette {
	let mut palette = resolved_colors(dark, variant);
	let (enabled, transparency, _) = window_effects();
	if enabled && transparency > 0 {
		let alpha = 100 - u16::from(transparency);
		for surface in [
			&mut palette.base,
			&mut palette.sidebar,
			&mut palette.chat,
			&mut palette.raised,
			&mut palette.canvas,
			&mut palette.surface,
		] {
			let [r, g, b, a] = surface.to_srgba_unmultiplied();
			*surface = Color32::from_rgba_unmultiplied(r, g, b, (u16::from(a) * alpha / 100) as u8);
		}
		palette.backdrop = palette.backdrop.map(|stops| {
			stops.map(|color| {
				let [r, g, b, a] = color.to_srgba_unmultiplied();
				Color32::from_rgba_unmultiplied(r, g, b, (u16::from(a) * alpha / 100) as u8)
			})
		});
	}
	palette
}

fn customize(mut palette: Palette, primary: Option<[u8; 3]>) -> Palette {
	if let Some([r, g, b]) = primary {
		palette.accent = Color32::from_rgb(r, g, b);
		palette.accent_text = if contrast(Color32::WHITE, palette.accent) >= 4.5 {
			Color32::WHITE
		} else {
			Color32::BLACK
		};
		// Mention pills tint with the user's accent too, not just the default house colour.
		palette.mention_bg = palette.accent.gamma_multiply(76.0 / 255.0);
		palette.mention_text = readable_tint(palette.accent, palette.chat);
	}
	palette
}
/// Whichever of a light or dark tint of `base` reads better against `background`.
fn readable_tint(base: Color32, background: Color32) -> Color32 {
	let light = base.lerp_to_gamma(Color32::WHITE, 0.55);
	let dark = base.lerp_to_gamma(Color32::BLACK, 0.45);
	if contrast(light, background) >= contrast(dark, background) {
		light
	} else {
		dark
	}
}
pub(crate) fn theme_preview_palette(ui: &egui::Ui, theme: &extensions::Theme) -> Palette {
	let base = builtin_colors(ui.visuals().dark_mode, variant());
	let theme = if ui.visuals().dark_mode {
		&theme.dark
	} else {
		&theme.light
	};
	match extension_palette(theme) {
		Some(overrides) if overrides.colors[ACCENT_FIELD].is_some() => {
			opaque_surfaces(recolor(base, overrides))
		}
		Some(overrides) => opaque_surfaces(customize(recolor(base, overrides), primary_color())),
		None => opaque_surfaces(customize(base, primary_color())),
	}
}
pub fn palette(ui: &egui::Ui) -> Palette {
	control_colors(ui.visuals().dark_mode, variant())
}
pub fn palette_for(ctx: &egui::Context) -> Palette {
	control_colors(ctx.theme() == egui::Theme::Dark, variant())
}
/// Controls and popouts retain the theme's composited colors at every window opacity.
/// Resolve them before desktop transparency: fully transparent premultiplied colors
/// have already lost their RGB, so restoring their alpha would create black controls.
pub(crate) fn control_colors(dark: bool, variant: Variant) -> Palette {
	opaque_surfaces(resolved_colors(dark, variant))
}
/// Main surfaces preserve gradient presets; widgets and popouts use opaque surfaces.
pub fn window_palette(ui: &egui::Ui) -> Palette {
	colors(ui.visuals().dark_mode, variant())
}
/// Composite surface fills while preserving theme tokens for each consumer's own background.
fn opaque_surfaces(mut palette: Palette) -> Palette {
	let backdrop = palette
		.backdrop
		.map_or(palette.chat.to_opaque(), |[top, bottom]| {
			mix(top, bottom, 0.5).to_opaque()
		});
	for surface in [
		&mut palette.base,
		&mut palette.sidebar,
		&mut palette.chat,
		&mut palette.raised,
		&mut palette.canvas,
		&mut palette.surface,
	] {
		*surface = backdrop.blend(*surface);
	}
	palette
}
/// Paint the gradient backdrop behind every panel; a no-op for opaque variants.
pub fn paint_backdrop(ctx: &egui::Context) {
	let dark = ctx.theme() == egui::Theme::Dark;
	let palette = colors(dark, variant());
	let has_image = BACKGROUND_IMAGE.with(|image| image.borrow().is_some());
	if palette.backdrop.is_none() && !has_image {
		return;
	}
	let [top, bottom] = palette.backdrop.unwrap_or_else(|| {
		let (enabled, transparency, _) = window_effects();
		let mut base = resolved_colors(dark, variant()).base.to_opaque();
		if enabled {
			base = base.gamma_multiply(f32::from(100 - transparency) / 100.0);
		}
		[base; 2]
	});
	let rect = ctx.content_rect();
	let mut mesh = egui::Mesh::default();
	let mid = Color32::from_rgba_premultiplied(
		((top.r() as u16 + bottom.r() as u16) / 2) as u8,
		((top.g() as u16 + bottom.g() as u16) / 2) as u8,
		((top.b() as u16 + bottom.b() as u16) / 2) as u8,
		((top.a() as u16 + bottom.a() as u16) / 2) as u8,
	);
	mesh.colored_vertex(rect.left_top(), top);
	mesh.colored_vertex(rect.right_top(), mid);
	mesh.colored_vertex(rect.right_bottom(), bottom);
	mesh.colored_vertex(rect.left_bottom(), mid);
	mesh.add_triangle(0, 1, 2);
	mesh.add_triangle(0, 2, 3);
	ctx.layer_painter(egui::LayerId::background())
		.add(egui::Shape::mesh(mesh));
	BACKGROUND_IMAGE.with(|image| {
		if let Some((_, texture)) = image.borrow().as_ref() {
			let background = EXTENSION_THEME
				.get()
				.and_then(|palettes| palettes[usize::from(dark)].background)
				.unwrap_or_default();
			if background.target != extensions::BackgroundTarget::Window {
				return;
			}
			paint_background_image(
				&ctx.layer_painter(egui::LayerId::background()),
				rect,
				texture,
				translucent_background(background),
			);
		}
	});
}

pub const SEMIBOLD: &str = "semibold";
pub const MEDIUM: &str = "medium";
const WEIGHTS_KEY: &str = "rustcord-font-weights";
// Called by `fonts::install` for one context; until then the weight families resolve to
// the default face so headless contexts (tests) never reference an unknown family.
thread_local! {
	// One context per UI thread, compared by egui's Arc identity; headless contexts stay isolated.
	static WEIGHT_CONTEXT: std::cell::RefCell<Option<(egui::Context, bool)>> = const { std::cell::RefCell::new(None) };
}
pub fn weights_installed(ctx: &egui::Context) {
	ctx.data_mut(|d| d.insert_temp(egui::Id::unique(WEIGHTS_KEY), true));
	WEIGHT_CONTEXT.with(|cache| *cache.borrow_mut() = Some((ctx.clone(), true)));
}
fn weight(ctx: &egui::Context, name: &str) -> FontFamily {
	let installed = WEIGHT_CONTEXT.with(|cache| {
		let mut cache = cache.borrow_mut();
		if let Some((cached, installed)) = &*cache
			&& cached == ctx
		{
			return *installed;
		}
		let installed =
			ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(WEIGHTS_KEY))) == Some(true);
		*cache = Some((ctx.clone(), installed));
		installed
	});
	if installed {
		{
			static MEDIUM_NAME: std::sync::OnceLock<std::sync::Arc<str>> =
				std::sync::OnceLock::new();
			static SEMIBOLD_NAME: std::sync::OnceLock<std::sync::Arc<str>> =
				std::sync::OnceLock::new();
			let cached = if name == MEDIUM {
				&MEDIUM_NAME
			} else {
				&SEMIBOLD_NAME
			};
			FontFamily::Name(cached.get_or_init(|| name.into()).clone())
		}
	} else {
		FontFamily::Proportional
	}
}
pub fn semibold_family(ctx: &egui::Context) -> FontFamily {
	weight(ctx, SEMIBOLD)
}
pub fn medium_family(ctx: &egui::Context) -> FontFamily {
	weight(ctx, MEDIUM)
}
pub fn semibold(ui: &egui::Ui, text: impl Into<String>, size: f32) -> RichText {
	RichText::new(text).font(FontId::new(size, semibold_family(ui.ctx())))
}
pub fn medium(ui: &egui::Ui, text: impl Into<String>, size: f32) -> RichText {
	RichText::new(text).font(FontId::new(size, medium_family(ui.ctx())))
}
/// Emoji-only messages: Discord paints their artwork at about three times the body size.
/// Scaling the body style grows every inline emoji slot with it, text included.
pub(crate) fn jumbo_emoji(ui: &mut egui::Ui) {
	if let Some(font) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
		font.size *= 1.875;
	}
}
/// Scale factor of the current `Body` text style relative to the configured base size.
pub(crate) fn chat_scale(ui: &egui::Ui) -> f32 {
	let base = f32::from(EXTENSION_STYLE.get().body_size.unwrap_or(15)).max(1.0);
	(egui::TextStyle::Body.resolve(ui.style()).size / base).clamp(0.5, 3.0)
}
/// Scales chat message and composer text styles locally without resizing window chrome.
pub(crate) fn with_chat_font_scale<R>(
	ui: &mut egui::Ui,
	percent: u16,
	add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
	if percent == 100 {
		return add(ui);
	}
	let factor = (f32::from(percent) / 100.0).clamp(0.75, 1.5);
	ui.scope(|ui| {
		let styles = &mut ui.style_mut().text_styles;
		for key in [egui::TextStyle::Body, egui::TextStyle::Monospace] {
			if let Some(font) = styles.get_mut(&key) {
				font.size *= factor;
			}
		}
		add(ui)
	})
	.inner
}
/// Uppercase section heading used above channel categories and member groups.
pub fn eyebrow(ui: &egui::Ui, text: impl Into<String>, color: Color32) -> RichText {
	let text = text.into();
	semibold(
		ui,
		crate::i18n::translate_if_key(&text).to_uppercase(),
		12.0,
	)
	.color(color)
}

fn is_activate_target(sense: egui::Sense) -> bool {
	sense.senses_click() && (!sense.senses_drag() || sense.is_focusable())
}

pub(crate) fn menu_anchor_sense() -> egui::Sense {
	egui::Sense::focusable_noninteractive()
}

// Registered once per context, including when appearance settings reapply the theme.
struct ClickableCursor;
impl egui::Plugin for ClickableCursor {
	fn debug_name(&self) -> &'static str {
		"Clickable cursor"
	}
	fn on_end_pass(&mut self, ui: &mut egui::Ui) {
		let ctx = ui.ctx();
		if ctx.output(|output| output.cursor_icon) != egui::CursorIcon::Default {
			return;
		}
		let hovered = ctx.interaction_snapshot(|snapshot| snapshot.hovered.clone());
		if hovered.into_iter().any(|id| {
			ctx.read_response(id).is_some_and(|response| {
				response.enabled() && response.hovered() && is_activate_target(response.sense)
			})
		}) {
			ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
		}
	}
}

pub fn apply(ctx: &egui::Context) {
	ctx.options_mut(|options| {
		let settle = std::num::NonZeroUsize::new(3).unwrap();
		if options.max_passes < settle {
			options.max_passes = settle;
		}
		options.zoom_with_keyboard = false;
	});
	ctx.add_plugin(ClickableCursor);
	crate::select::install(ctx);
	let variant = variant();
	let metrics = EXTENSION_STYLE.get();
	let item_spacing = metrics.item_spacing.unwrap_or([8, 6]);
	let button_padding = metrics.button_padding.unwrap_or([10, 6]);
	for theme in [egui::Theme::Dark, egui::Theme::Light] {
		let dark = theme == egui::Theme::Dark;
		let eff_dark = effective_dark_for(variant, dark);
		let p = control_colors(dark, variant);
		let rim = hairline_color(eff_dark);
		let mut style = (*ctx.style_of(theme)).clone();
		style.text_styles.insert(
			egui::TextStyle::Heading,
			FontId::new(
				f32::from(metrics.heading_size.unwrap_or(20)),
				semibold_family(ctx),
			),
		);
		style.text_styles.insert(
			egui::TextStyle::Body,
			FontId::proportional(f32::from(metrics.body_size.unwrap_or(15))),
		);
		style.text_styles.insert(
			egui::TextStyle::Button,
			FontId::new(
				f32::from(metrics.button_size.unwrap_or(14)),
				medium_family(ctx),
			),
		);
		style.text_styles.insert(
			egui::TextStyle::Small,
			FontId::proportional(f32::from(metrics.small_size.unwrap_or(12))),
		);
		style.text_styles.insert(
			egui::TextStyle::Monospace,
			FontId::monospace(f32::from(metrics.monospace_size.unwrap_or(14))),
		);
		style.spacing.item_spacing =
			egui::vec2(f32::from(item_spacing[0]), f32::from(item_spacing[1]));
		style.spacing.button_padding =
			egui::vec2(f32::from(button_padding[0]), f32::from(button_padding[1]));
		style.spacing.interact_size.y = f32::from(metrics.control_height.unwrap_or(34));
		style.spacing.window_margin = egui::Margin::same(14);
		style.spacing.menu_margin = egui::Margin::symmetric(10, 6);
		let mut scroll = egui::style::ScrollStyle::floating();
		scroll.bar_width = 7.0;
		scroll.floating_width = 4.0;
		scroll.floating_allocated_width = 0.0;
		scroll.handle_min_length = 28.0;
		scroll.dormant_background_opacity = 0.0;
		scroll.active_background_opacity = 0.0;
		scroll.interact_background_opacity = 0.10;
		scroll.dormant_handle_opacity = 0.0;
		scroll.active_handle_opacity = 0.42;
		scroll.interact_handle_opacity = 0.78;
		style.spacing.scroll = scroll;
		style.visuals.panel_fill = p.chat;
		style.visuals.text_options.font_hinting = false;
		style.visuals.text_options.subpixel_binning = true;
		style.visuals.text_options.color_transfer_function = if eff_dark {
			FontColorTransferFunction::Gamma(0.5)
		} else {
			FontColorTransferFunction::Off
		};
		style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
		style.visuals.window_fill = p.raised.to_opaque();
		style.visuals.window_corner_radius = metrics.window_radius.unwrap_or(12).into();
		style.visuals.menu_corner_radius = metrics.menu_radius.unwrap_or(10).into();
		style.visuals.window_stroke = Stroke::new(1.0, rim);
		style.visuals.window_shadow = egui::epaint::Shadow {
			offset: [0, 14],
			blur: 36,
			spread: 0,
			color: Color32::from_black_alpha(if p.backdrop.is_some() || eff_dark {
				145
			} else {
				48
			}),
		};
		style.visuals.popup_shadow = egui::epaint::Shadow {
			offset: [0, 8],
			blur: 24,
			spread: 0,
			color: Color32::from_black_alpha(if p.backdrop.is_some() || eff_dark {
				130
			} else {
				40
			}),
		};
		style.visuals.override_text_color = Some(p.text);
		style.visuals.weak_text_color = Some(p.muted);
		style.visuals.hyperlink_color = p.link;
		style.visuals.extreme_bg_color = p.raised;
		style.visuals.text_edit_bg_color = Some(p.raised);
		style.visuals.code.bg_color = p.raised;
		style.visuals.faint_bg_color = p.hover;
		style.visuals.selection.bg_fill = p.accent.gamma_multiply(0.35);
		style.visuals.selection.stroke = Stroke::new(1.0, p.accent);
		style.visuals.text_cursor.stroke = Stroke::new(2.0, p.text);
		for widget in [
			&mut style.visuals.widgets.noninteractive,
			&mut style.visuals.widgets.inactive,
			&mut style.visuals.widgets.hovered,
			&mut style.visuals.widgets.active,
			&mut style.visuals.widgets.open,
		] {
			widget.corner_radius = metrics.widget_radius.unwrap_or(8).into();
			widget.fg_stroke = Stroke::new(1.0, p.text);
			widget.bg_stroke = Stroke::NONE;
			widget.expansion = 0.0;
		}
		style.visuals.widgets.noninteractive.bg_fill = p.sidebar;
		style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, rim);
		style.visuals.widgets.inactive.bg_fill = p.raised;
		style.visuals.widgets.inactive.weak_bg_fill = p.raised;
		style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
		style.visuals.widgets.hovered.bg_fill = p.selected;
		style.visuals.widgets.hovered.weak_bg_fill = p.hover;
		style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_strong);
		style.visuals.widgets.active.bg_fill = p.selected;
		style.visuals.widgets.active.weak_bg_fill = p.selected;
		style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_strong);
		style.visuals.widgets.open.bg_fill = p.selected;
		style.visuals.widgets.open.weak_bg_fill = p.selected;
		style.visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_strong);
		style.animation_time = if reduced_motion(ctx) { 0.0 } else { 1.0 / 12.0 };
		style.interaction.tooltip_delay = 0.25;
		style.interaction.tooltip_grace_time = 0.15;
		ctx.set_style_of(theme, style);
	}
	ctx.options_mut(|options| {
		options.input_options.line_scroll_speed = crate::scroll::DISCORD_LINE_SCROLL_SPEED;
		// egui times double clicks release to release with 0.3 s, shorter than the 0.5 s
		// macOS and Windows default, so ordinary double clicks fell back to caret placement
		// instead of selecting a word.
		options.input_options.max_double_click_delay = 0.5;
	});
}
const WINDOWS_CONTROLS_KEY: &str = "rustcord-windows-window-controls";
const REDUCED_MOTION_KEY: &str = "rustcord-reduced-motion";
const COPY_FEEDBACK_KEY: &str = "rustcord-copy-feedback";

pub fn copy_text(ctx: &egui::Context, text: impl Into<String>, feedback: impl Into<String>) {
	ctx.copy_text(text.into());
	let feedback = crate::i18n::translate_if_key(&feedback.into());
	ctx.data_mut(|data| data.insert_temp(egui::Id::unique(COPY_FEEDBACK_KEY), feedback));
}

pub(crate) fn take_copy_feedback(ctx: &egui::Context) -> Option<String> {
	ctx.data_mut(|data| data.remove_temp(egui::Id::unique(COPY_FEEDBACK_KEY)))
}

pub fn windows_window_controls(ctx: &egui::Context) -> bool {
	ctx.data(|data| data.get_temp::<bool>(egui::Id::unique(WINDOWS_CONTROLS_KEY))) == Some(true)
}

pub fn set_windows_window_controls(ctx: &egui::Context, enabled: bool) {
	ctx.data_mut(|data| data.insert_temp(egui::Id::unique(WINDOWS_CONTROLS_KEY), enabled));
}

pub fn reduced_motion(ctx: &egui::Context) -> bool {
	ctx.data(|data| data.get_temp::<bool>(egui::Id::unique(REDUCED_MOTION_KEY))) == Some(true)
}

pub fn set_reduced_motion(ctx: &egui::Context, enabled: bool) {
	ctx.data_mut(|data| data.insert_temp(egui::Id::unique(REDUCED_MOTION_KEY), enabled));
}

pub fn anim_time(ctx: &egui::Context, seconds: f32) -> f32 {
	if reduced_motion(ctx) { 0.0 } else { seconds }
}

pub fn motion_time(ui: &egui::Ui, seconds: f32) -> f32 {
	if ui.style().animation_time <= 0.0 || reduced_motion(ui.ctx()) {
		0.0
	} else {
		seconds
	}
}

fn entrance_progress(ctx: &egui::Context, key: egui::Id, duration: f64, max_gap: u64) -> f32 {
	let now = ctx.input(|i| i.time);
	let frame = ctx.cumulative_frame_nr();
	if reduced_motion(ctx) || now <= 0.0 {
		ctx.data_mut(|data| data.insert_temp(key, (frame, now)));
		return 1.0;
	}
	let opened_at = ctx.data_mut(|data| {
		let entry = data.get_temp::<(u64, f64)>(key);
		let started = match entry {
			Some((last_frame, opened_at)) if frame <= last_frame + max_gap => opened_at,
			_ => now,
		};
		data.insert_temp(key, (frame, started));
		started
	});
	let raw = ((now - opened_at) / duration).clamp(0.0, 1.0) as f32;
	if raw < 1.0 {
		ctx.request_repaint();
	}
	1.0 - (1.0 - raw).powi(3)
}

pub fn popout_entrance(ctx: &egui::Context, id: egui::Id) -> (f32, f32) {
	let eased = entrance_progress(ctx, id.with("popout-entrance"), 0.11, 1);
	(eased, (1.0 - eased) * 4.0)
}

pub fn fade_popout(ui: &mut egui::Ui) {
	let layer_id = ui.layer_id();
	let (fade, slide) = popout_entrance(ui.ctx(), ui.scope_id());
	if fade < 0.999 {
		ui.multiply_opacity(egui::lerp(0.35..=1.0, fade));
		if matches!(
			layer_id.order,
			egui::Order::Foreground | egui::Order::Tooltip
		) && !ui.ctx().will_discard()
		{
			ui.ctx().set_transform_layer(
				layer_id,
				egui::emath::TSTransform::from_translation(egui::vec2(0.0, -slide * 0.6)),
			);
		}
	} else if ui.ctx().layer_transform_to_global(layer_id).is_some() {
		ui.ctx()
			.set_transform_layer(layer_id, egui::emath::TSTransform::IDENTITY);
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalMotion {
	pub eased: f32,
	pub opacity: f32,
}

impl ModalMotion {
	pub fn is_active(self) -> bool {
		self.eased < 0.999
	}
}

pub fn modal_motion(ctx: &egui::Context, id: egui::Id) -> ModalMotion {
	let eased = entrance_progress(ctx, id.with("modal-motion"), 0.18, 2);
	ModalMotion {
		eased,
		opacity: if reduced_motion(ctx) {
			1.0
		} else {
			egui::lerp(0.25..=1.0, eased)
		},
	}
}

pub fn apply_modal_transform(
	ctx: &egui::Context,
	layer_id: egui::LayerId,
	rect: egui::Rect,
	motion: ModalMotion,
) {
	if !motion.is_active() || reduced_motion(ctx) || ctx.will_discard() || !rect.is_positive() {
		return;
	}
	let scale = egui::lerp(0.97..=1.0, motion.eased);
	let y_offset = (1.0 - motion.eased) * 6.0;
	let center = rect.center().to_vec2();
	let transform = egui::emath::TSTransform::from_translation(center + egui::vec2(0.0, y_offset))
		* egui::emath::TSTransform::from_scaling(scale)
		* egui::emath::TSTransform::from_translation(-center);
	ctx.transform_layer_shapes_after_rounding(layer_id, transform);
}

pub fn fade_frame(mut frame: egui::Frame, alpha: f32) -> egui::Frame {
	if alpha < 1.0 {
		frame.fill = frame.fill.gamma_multiply(alpha);
		frame.stroke.color = frame.stroke.color.gamma_multiply(alpha);
		frame.shadow.color = frame.shadow.color.gamma_multiply(alpha);
	}
	frame
}

pub fn paint_focus_ring(ui: &egui::Ui, rect: egui::Rect, radius: impl Into<egui::CornerRadius>) {
	ui.painter().rect_stroke(
		rect.expand(2.0),
		radius,
		Stroke::new(2.0, palette(ui).accent),
		egui::StrokeKind::Outside,
	);
}

pub fn animate_drawer_width(
	ctx: &egui::Context,
	id: egui::Id,
	open: bool,
	target_width: f32,
) -> (f32, f32) {
	let instant = reduced_motion(ctx) || ctx.input(|i| i.time) <= 0.0;
	let target = if open { 1.0 } else { 0.0 };
	let anim_time = if instant { 0.0 } else { 0.135 };
	let t = ctx.animate_value_with_time(id.with("drawer-open"), target, anim_time);
	let eased = 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
	if eased < 0.005 {
		(0.0, 0.0)
	} else {
		((target_width * eased).round(), eased)
	}
}

pub const TITLE_BAR_HEIGHT: f32 = 40.0;
pub const WINDOWS_CAPTION_WIDTH: f32 = 3.0 * 46.0;
pub const WINDOW_CAPTION_HEIGHT: f32 = TITLE_BAR_HEIGHT;

pub fn traffic_light_inset(ctx: &egui::Context) -> f32 {
	if cfg!(target_os = "macos") || (cfg!(target_os = "windows") && !windows_window_controls(ctx)) {
		76.0
	} else {
		0.0
	}
}

pub fn window_controls_width(ctx: &egui::Context) -> f32 {
	if cfg!(target_os = "windows") && windows_window_controls(ctx) {
		WINDOWS_CAPTION_WIDTH
	} else {
		0.0
	}
}

/// Make `rect` behave like a native title bar: drag moves the window and a double click
/// toggles maximize.
pub fn window_drag(ui: &mut egui::Ui, rect: egui::Rect) {
	// The OS owns dragging. Sensing only clicks lets child caption buttons win hit testing.
	let response = ui.interact(
		rect,
		ui.scope_id().with("window-drag"),
		egui::Sense::click(),
	);
	// StartDrag must reach the window backend on the press, before egui's drag threshold.
	if !response.is_pointer_button_down_on()
		|| !ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
	{
		return;
	}
	// The OS drag loop swallows the release on macOS and Linux, so egui never reports a
	// double click there; pair consecutive presses instead.
	let press_id = response.id.with("last-press");
	let (time, pos, maximized) = ui.input(|i| {
		(
			i.time,
			i.pointer.interact_pos(),
			i.viewport().maximized.unwrap_or(false),
		)
	});
	let (delay, distance) = ui.ctx().options(|options| {
		(
			options.input_options.max_double_click_delay,
			options.input_options.max_click_dist,
		)
	});
	let last = ui.data_mut(|data| data.remove_temp::<(f64, egui::Pos2)>(press_id));
	let double = last.zip(pos).is_some_and(|((last_time, last_pos), pos)| {
		time - last_time < delay && last_pos.distance(pos) <= distance
	});
	if double {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
		return;
	}
	if let Some(pos) = pos {
		ui.data_mut(|data| data.insert_temp(press_id, (time, pos)));
	}
	ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
}

/// Exclude the top-right caption box when `windows_right` is true so Close keeps hit-testing priority.
pub(crate) fn resize_handles(
	rect: egui::Rect,
	windows_right: bool,
) -> [(egui::Rect, egui::ResizeDirection, egui::CursorIcon); 8] {
	use egui::{CursorIcon as C, ResizeDirection as D};
	let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
	let edge = 5.0;
	let corner = 10.0;
	let (north_end, east_start) = if windows_right {
		(WINDOWS_CAPTION_WIDTH, WINDOW_CAPTION_HEIGHT)
	} else {
		(corner, corner)
	};
	let rect_at = |min: [f32; 2], max: [f32; 2]| egui::Rect::from_min_max(min.into(), max.into());
	[
		(
			rect_at([l, t], [l + corner, t + corner]),
			D::NorthWest,
			C::ResizeNwSe,
		),
		(
			rect_at([l, b - corner], [l + corner, b]),
			D::SouthWest,
			C::ResizeNeSw,
		),
		(
			rect_at([r - corner, b - corner], [r, b]),
			D::SouthEast,
			C::ResizeNwSe,
		),
		(
			rect_at([l + corner, t], [r - north_end, t + edge]),
			D::North,
			C::ResizeVertical,
		),
		(
			rect_at([l + corner, b - edge], [r - corner, b]),
			D::South,
			C::ResizeVertical,
		),
		(
			rect_at([l, t + corner], [l + edge, b - corner]),
			D::West,
			C::ResizeHorizontal,
		),
		(
			rect_at([r - edge, t + east_start], [r, b - corner]),
			D::East,
			C::ResizeHorizontal,
		),
		(
			if windows_right {
				egui::Rect::NOTHING
			} else {
				rect_at([r - corner, t], [r, t + corner])
			},
			D::NorthEast,
			C::ResizeNeSw,
		),
	]
}

/// Excludes the top-right caption area when Windows caption buttons are enabled.
pub fn window_resize(ctx: &egui::Context) {
	window_resize_if(ctx, cfg!(target_os = "windows"));
}

/// [`window_resize`] when `active`; Linux enables it for the custom GTK 4 style title bar.
pub fn window_resize_if(ctx: &egui::Context, active: bool) {
	if !active
		|| ctx.input(|i| {
			i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
		}) {
		return;
	}
	let rect = ctx.viewport_rect();
	let windows_right = cfg!(target_os = "windows") && windows_window_controls(ctx);
	let handles = resize_handles(rect, windows_right).into_iter().enumerate();
	for (index, (handle, direction, cursor)) in
		handles.filter(|(_, (handle, ..))| handle.is_positive())
	{
		egui::Area::new(egui::Id::unique(("window-resize", index)))
			.order(egui::Order::Foreground)
			.fixed_pos(handle.min)
			.constrain(false)
			.default_size(handle.size())
			.movable(false)
			.show(ctx, |ui| {
				let (_, response) = ui.allocate_exact_size(handle.size(), egui::Sense::click());
				let response = response.on_hover_cursor(cursor);
				if response.is_pointer_button_down_on()
					&& ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
				{
					ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
				}
			});
	}
}

/// Must run after [`window_drag`] so the circular buttons win hit-testing.
pub fn traffic_light_controls(ui: &mut egui::Ui, strip_rect: egui::Rect) {
	if !cfg!(target_os = "windows") || windows_window_controls(ui.ctx()) {
		return;
	}
	let dark = effective_dark(ui.visuals().dark_mode);
	let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
	let focused = ui.input(|i| i.focused);
	let cy = strip_rect.center().y;
	let centers = [
		egui::pos2(strip_rect.left() + 20.0, cy),
		egui::pos2(strip_rect.left() + 40.0, cy),
		egui::pos2(strip_rect.left() + 60.0, cy),
	];
	let labels = [
		"Close",
		"Minimize",
		if maximized { "Restore" } else { "Maximize" },
	];
	let responses = std::array::from_fn::<egui::Response, 3, _>(|idx| {
		let hit = egui::Rect::from_center_size(centers[idx], egui::Vec2::splat(16.0));
		let response = ui.interact(
			hit,
			ui.scope_id().with(("traffic-light", idx)),
			egui::Sense::click(),
		);
		response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, labels[idx]));
		response
	});
	let group_rect = egui::Rect::from_min_max(
		egui::pos2(strip_rect.left() + 12.0, cy - 10.0),
		egui::pos2(strip_rect.left() + 68.0, cy + 10.0),
	);
	let group_hovered = ui.rect_contains_pointer(group_rect)
		|| responses
			.iter()
			.any(|r| r.hovered() || r.has_focus() || r.is_pointer_button_down_on());
	let glyph_alpha = ui.ctx().animate_bool_with_time(
		ui.scope_id().with("traffic-glyphs"),
		group_hovered,
		anim_time(ui.ctx(), 0.10),
	);
	let colored = focused || group_hovered;
	let specs = [
		(rgb(0xff5f57), rgb(0xe0443e), rgb(0x4d0000)),
		(rgb(0xfebc2e), rgb(0xd89e24), rgb(0x7a4600)),
		(rgb(0x28c840), rgb(0x1aab29), rgb(0x005200)),
	];
	let dormant_fill = if dark {
		Color32::from_white_alpha(38)
	} else {
		Color32::from_black_alpha(28)
	};
	let dormant_rim = if dark {
		Color32::from_white_alpha(24)
	} else {
		Color32::from_black_alpha(24)
	};
	let painter = ui.painter();
	for (idx, (response, &center)) in responses.iter().zip(&centers).enumerate() {
		let (base_fill, base_rim, glyph_base) = specs[idx];
		let mut fill = if colored { base_fill } else { dormant_fill };
		let rim = if colored { base_rim } else { dormant_rim };
		if response.is_pointer_button_down_on() {
			fill = fill.gamma_multiply(0.80);
		}
		painter.circle(center, 6.0, fill, Stroke::new(0.5, rim));
		if glyph_alpha > 0.02 {
			let glyph_color = glyph_base.gamma_multiply(glyph_alpha);
			let stroke = Stroke::new(1.3, glyph_color);
			match idx {
				0 => {
					painter.line_segment(
						[
							center + egui::vec2(-2.5, -2.5),
							center + egui::vec2(2.5, 2.5),
						],
						stroke,
					);
					painter.line_segment(
						[
							center + egui::vec2(-2.5, 2.5),
							center + egui::vec2(2.5, -2.5),
						],
						stroke,
					);
				}
				1 => {
					painter.line_segment(
						[
							center + egui::vec2(-3.0, 0.0),
							center + egui::vec2(3.0, 0.0),
						],
						stroke,
					);
				}
				_ => {
					if maximized {
						painter.add(egui::Shape::convex_polygon(
							vec![
								center + egui::vec2(0.5, -0.5),
								center + egui::vec2(3.2, -0.5),
								center + egui::vec2(0.5, -3.2),
							],
							glyph_color,
							Stroke::NONE,
						));
						painter.add(egui::Shape::convex_polygon(
							vec![
								center + egui::vec2(-0.5, 0.5),
								center + egui::vec2(-3.2, 0.5),
								center + egui::vec2(-0.5, 3.2),
							],
							glyph_color,
							Stroke::NONE,
						));
					} else {
						painter.add(egui::Shape::convex_polygon(
							vec![
								center + egui::vec2(-0.6, -2.7),
								center + egui::vec2(2.7, -2.7),
								center + egui::vec2(2.7, 0.6),
							],
							glyph_color,
							Stroke::NONE,
						));
						painter.add(egui::Shape::convex_polygon(
							vec![
								center + egui::vec2(-2.7, -0.6),
								center + egui::vec2(-2.7, 2.7),
								center + egui::vec2(0.6, 2.7),
							],
							glyph_color,
							Stroke::NONE,
						));
					}
				}
			}
		}
	}
	if responses[0].clicked() {
		ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
	}
	if responses[1].clicked() {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
	}
	if responses[2].clicked() {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
	}
}

pub fn window_controls(ui: &mut egui::Ui) {
	if cfg!(target_os = "linux") {
		gtk_window_controls(ui);
	} else if cfg!(target_os = "windows") && windows_window_controls(ui.ctx()) {
		windows_caption_controls(ui);
	}
}

/// Must be called inside a right-to-left `Ui` layout.
fn windows_caption_controls(ui: &mut egui::Ui) {
	let p = palette(ui);
	let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
	let height = ui.available_height().max(TITLE_BAR_HEIGHT);
	let saved_spacing = ui.spacing().item_spacing.x;
	ui.spacing_mut().item_spacing.x = 0.0;
	let caption =
		|ui: &mut egui::Ui, label: &str, danger: bool| -> (egui::Response, egui::Rect, Color32) {
			let (rect, response) =
				ui.allocate_exact_size(egui::vec2(46.0, height), egui::Sense::click());
			response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
			let hovered = response.hovered() || response.has_focus();
			let active = response.is_pointer_button_down_on();
			if active && danger {
				ui.painter().rect_filled(rect, 0.0, rgb(0x8b0a14));
			} else if hovered && danger {
				ui.painter().rect_filled(rect, 0.0, rgb(0xc42b1c));
			} else if active {
				ui.painter().rect_filled(rect, 0.0, p.selected);
			} else if hovered {
				ui.painter().rect_filled(rect, 0.0, p.hover);
			}
			let color = if (hovered || active) && danger {
				Color32::WHITE
			} else if hovered || active {
				p.text_strong
			} else {
				p.text
			};
			(response, rect, color)
		};

	let (close, rect, color) = caption(ui, "Close", true);
	let c = rect.center();
	let stroke = Stroke::new(1.0, color);
	ui.painter().line_segment(
		[c + egui::vec2(-5.0, -5.0), c + egui::vec2(5.0, 5.0)],
		stroke,
	);
	ui.painter().line_segment(
		[c + egui::vec2(-5.0, 5.0), c + egui::vec2(5.0, -5.0)],
		stroke,
	);
	if close.clicked() {
		ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
	}

	let (toggle, rect, color) = caption(ui, if maximized { "Restore" } else { "Maximize" }, false);
	let c = rect.center();
	let stroke = Stroke::new(1.0, color);
	if maximized {
		// Draw only the exposed back-window segments so hovered/active button fills stay clean.
		let back_top_left = c + egui::vec2(-2.0, -5.0);
		let back_top_right = c + egui::vec2(5.0, -5.0);
		let back_bottom_right = c + egui::vec2(5.0, 2.0);
		ui.painter()
			.line_segment([back_top_left, back_top_right], stroke);
		ui.painter()
			.line_segment([back_top_right, back_bottom_right], stroke);
		ui.painter()
			.line_segment([c + egui::vec2(3.0, 2.0), back_bottom_right], stroke);
		ui.painter()
			.line_segment([back_top_left, c + egui::vec2(-2.0, -3.0)], stroke);

		let front = egui::Rect::from_min_max(c + egui::vec2(-5.0, -2.0), c + egui::vec2(3.0, 6.0));
		ui.painter()
			.rect_stroke(front, 0.0, stroke, egui::StrokeKind::Middle);
	} else {
		let square = egui::Rect::from_center_size(c, egui::Vec2::splat(10.0));
		ui.painter()
			.rect_stroke(square, 0.0, stroke, egui::StrokeKind::Middle);
	}
	if toggle.clicked() {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
	}

	let (minimize, rect, color) = caption(ui, "Minimize", false);
	let c = rect.center();
	ui.painter().line_segment(
		[c + egui::vec2(-5.0, 0.0), c + egui::vec2(5.0, 0.0)],
		Stroke::new(1.0, color),
	);
	if minimize.clicked() {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
	}
	ui.spacing_mut().item_spacing.x = saved_spacing;
	ui.add_space(12.0);
}

/// GTK 4 / libadwaita style header bar buttons: round 24 pt buttons with a soft fill that
/// darkens on hover, symbolic glyphs, close on the far right. Lay out in a right-to-left `ui`.
fn gtk_window_controls(ui: &mut egui::Ui) {
	let p = palette(ui);
	let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
	let saved_spacing = ui.spacing().item_spacing.x;
	ui.spacing_mut().item_spacing.x = 6.0;
	ui.add_space(8.0);
	let button = |ui: &mut egui::Ui, label: &str| -> (egui::Response, egui::Rect, Color32) {
		let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
		response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
		let active = response.is_pointer_button_down_on();
		let hovered = response.hovered() || response.has_focus();
		let fill = if active {
			p.selected
		} else if hovered {
			p.hover
		} else {
			p.hover.gamma_multiply(0.55)
		};
		ui.painter().circle_filled(rect.center(), 12.0, fill);
		let color = if hovered || active {
			p.text_strong
		} else {
			p.text
		};
		(response, rect, color)
	};
	let (close, rect, color) = button(ui, "Close");
	let (c, stroke) = (rect.center(), Stroke::new(1.6, color));
	ui.painter().line_segment(
		[c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)],
		stroke,
	);
	ui.painter().line_segment(
		[c + egui::vec2(-3.5, 3.5), c + egui::vec2(3.5, -3.5)],
		stroke,
	);
	if close.clicked() {
		ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
	}
	let (toggle, rect, color) = button(ui, if maximized { "Restore" } else { "Maximize" });
	let (c, stroke) = (rect.center(), Stroke::new(1.6, color));
	if maximized {
		// The back window shows only where the front one does not cover it; the button fill
		// is translucent, so it cannot mask the overlap.
		let back = [
			(-2.0, -2.0),
			(-2.0, -4.5),
			(4.5, -4.5),
			(4.5, 2.0),
			(2.0, 2.0),
		]
		.map(|(x, y)| c + egui::vec2(x, y));
		ui.painter().add(egui::Shape::line(back.to_vec(), stroke));
		let front = egui::Rect::from_min_max(c + egui::vec2(-4.5, -2.0), c + egui::vec2(2.0, 4.5));
		ui.painter()
			.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Middle);
	} else {
		let square = egui::Rect::from_center_size(c, egui::Vec2::splat(8.0));
		ui.painter()
			.rect_stroke(square, 1.5, stroke, egui::StrokeKind::Middle);
	}
	if toggle.clicked() {
		ui.ctx()
			.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
	}
	if MINIMIZE_AVAILABLE.load(Ordering::Relaxed) {
		let (minimize, rect, color) = button(ui, "Minimize");
		let c = rect.center();
		ui.painter().line_segment(
			[c + egui::vec2(-4.0, 3.0), c + egui::vec2(4.0, 3.0)],
			Stroke::new(1.6, color),
		);
		if minimize.clicked() {
			ui.ctx()
				.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
		}
	}
	ui.spacing_mut().item_spacing.x = saved_spacing;
}

/// Full-width accent call to action with centred text and an optional leading icon.
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
	let p = palette(ui);
	wide_button(ui, label, None, p.accent, Stroke::NONE, p.accent_text)
}
pub fn primary_icon_button(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	label: &str,
) -> egui::Response {
	let p = palette(ui);
	wide_button(ui, label, Some(icon), p.accent, Stroke::NONE, p.accent_text)
}
pub fn positive_icon_button(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	label: &str,
) -> egui::Response {
	let p = palette(ui);
	wide_button(
		ui,
		label,
		Some(icon),
		p.positive,
		Stroke::NONE,
		contrast_text(p.positive),
	)
}
/// Outlined companion to `primary_icon_button`, for the quieter of two full-width actions.
pub fn secondary_icon_button(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	label: &str,
) -> egui::Response {
	let p = palette(ui);
	wide_button(
		ui,
		label,
		Some(icon),
		Color32::TRANSPARENT,
		Stroke::new(1.0, p.border),
		p.text_strong,
	)
}
/// Full-width neutral companion to [`primary_button`].
pub fn secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
	let p = palette(ui);
	wide_button(
		ui,
		label,
		None,
		p.raised,
		Stroke::new(1.0, p.border),
		p.text_strong,
	)
}
fn wide_button(
	ui: &mut egui::Ui,
	label: &str,
	icon: Option<crate::icons::Icon>,
	fill: Color32,
	stroke: Stroke,
	text: Color32,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("wide-btn-hot"),
		hot,
		motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let hover_fill = if fill == Color32::TRANSPARENT || fill == p.raised {
		p.hover
	} else {
		fill.linear_multiply(1.12)
	};
	let fill = if !enabled {
		fill.gamma_multiply(0.5)
	} else if response.is_pointer_button_down_on() {
		if fill == Color32::TRANSPARENT || fill == p.raised {
			p.selected
		} else {
			fill.gamma_multiply(0.84)
		}
	} else {
		fill.lerp_to_gamma(hover_fill, hover_t)
	};
	let text = if enabled {
		text
	} else {
		text.gamma_multiply(0.6)
	};
	if response.has_focus() {
		paint_focus_ring(ui, rect, 10);
	}
	let painter = ui.painter();
	painter.rect(rect, 8, fill, stroke, egui::StrokeKind::Inside);
	let galley = painter.layout_no_wrap(
		label.to_owned(),
		FontId::new(15.0, medium_family(ui.ctx())),
		text,
	);
	let icon_size = if icon.is_some() { 20.0 } else { 0.0 };
	let gap = if icon.is_some() { 10.0 } else { 0.0 };
	let total = icon_size + gap + galley.size().x;
	let mut x = rect.center().x - total * 0.5;
	if let Some(icon) = icon {
		let icon_rect = egui::Rect::from_center_size(
			egui::pos2(x + icon_size * 0.5, rect.center().y),
			egui::Vec2::splat(icon_size),
		);
		crate::icons::paint(painter, icon, icon_rect, text);
		x += icon_size + gap;
	}
	painter.galley(
		egui::pos2(x, rect.center().y - galley.size().y * 0.5),
		galley,
		text,
	);
	if enabled && response.hovered() {
		ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
	}
	response
}
/// Deterministic fallback avatar colours drawn from the Rustcord palette, keyed by the display name.
fn fallback_avatar_color(name: &str) -> Color32 {
	const COLORS: [u32; 5] = [DEFAULT_PRIMARY_RGB, 0x6b7a94, 0x2fb87a, 0xe8a33d, 0xef5561];
	let hash = name
		.bytes()
		.fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
	rgb(COLORS[(hash % COLORS.len() as u32) as usize])
}
pub fn avatar(ui: &mut egui::Ui, name: &str, size: f32) -> egui::Response {
	let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
	paint_avatar(ui, name, size, rect);
	response.on_hover_text(name)
}
pub fn in_rect<R>(ui: &mut egui::Ui, rect: egui::Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
	in_rect_builder(ui, egui::UiBuilder::new().max_rect(rect), add)
}

pub fn in_rect_builder<R>(
	ui: &mut egui::Ui,
	builder: egui::UiBuilder,
	add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
	let mut child = ui.new_child(builder);
	add(&mut child)
}

/// Weights descenders below the baseline at 25% so tails (e.g. `"ps"`) don't push text upward.
pub(crate) fn centered_text_origin(rect: egui::Rect, galley: &egui::Galley) -> egui::Pos2 {
	let bounds = if galley.mesh_bounds.is_positive() {
		galley.mesh_bounds
	} else {
		galley.rect
	};
	let baseline_y = galley
		.rows
		.first()
		.and_then(|placed| placed.row.glyphs.first().map(|g| placed.pos.y + g.pos.y));
	let optical_center_y = match baseline_y {
		Some(baseline) if bounds.min.y < baseline && bounds.max.y > baseline => {
			let optical_bottom = baseline + (bounds.max.y - baseline) * 0.25;
			0.5 * (bounds.min.y + optical_bottom)
		}
		_ => bounds.center().y,
	};
	egui::pos2(
		rect.center().x - bounds.center().x,
		rect.center().y - optical_center_y,
	)
}

pub fn paint_centered_text(
	painter: &egui::Painter,
	rect: egui::Rect,
	text: impl Into<String>,
	font: FontId,
	color: Color32,
) {
	let text = text.into();
	if text.is_empty() {
		return;
	}
	let galley = painter.layout_no_wrap(text, font, color);
	let origin = centered_text_origin(rect, &galley).round_to_pixels(painter.pixels_per_point());
	painter.galley(origin, galley, color);
}

pub const fn concentric_radius(outer: u8, inset: u8) -> u8 {
	outer.saturating_sub(inset)
}

pub fn pill_item_corners(
	outer: u8,
	inset: u8,
	inner_corner: u8,
	at_left: bool,
	at_right: bool,
) -> egui::CornerRadius {
	let outer_edge = concentric_radius(outer, inset);
	let left = if at_left { outer_edge } else { inner_corner };
	let right = if at_right { outer_edge } else { inner_corner };
	egui::CornerRadius {
		nw: left,
		sw: left,
		ne: right,
		se: right,
	}
}

/// The initials avatar painted into `rect`, for a place the layout does not allocate.
pub fn paint_avatar(ui: &egui::Ui, name: &str, size: f32, rect: egui::Rect) {
	let initials: String = name
		.split_whitespace()
		.take(2)
		.filter_map(|part| part.chars().find(|c| c.is_alphanumeric()))
		.flat_map(char::to_uppercase)
		.take(2)
		.collect();
	ui.painter()
		.circle_filled(rect.center(), size * 0.5, fallback_avatar_color(name));
	paint_centered_text(
		ui.painter(),
		rect,
		initials,
		FontId::new(size * 0.36, semibold_family(ui.ctx())),
		Color32::WHITE,
	);
}
/// One selectable identity: initials avatar, name, handle and a trailing chevron.
/// Painted from local data only, so the sign-in screen never fetches before a session exists.
pub fn account_row(ui: &mut egui::Ui, name: &str, handle: &str) -> egui::Response {
	account_row_with_remove(ui, name, handle, false).0
}

/// `account_row` with an optional trailing remove control in place of the chevron. The
/// second response is that control; it is registered after the row so it wins the click.
pub fn account_row_with_remove(
	ui: &mut egui::Ui,
	name: &str,
	handle: &str,
	removable: bool,
) -> (egui::Response, Option<egui::Response>) {
	account_row_with_avatar_and_remove(ui, name, handle, None, removable)
}

pub fn account_row_with_avatar_and_remove(
	ui: &mut egui::Ui,
	name: &str,
	handle: &str,
	avatar_texture: Option<&egui::TextureHandle>,
	removable: bool,
) -> (egui::Response, Option<egui::Response>) {
	let p = palette(ui);
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 54.0), egui::Sense::click());
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hot_t = ui.ctx().animate_bool_with_time(
		response.id.with("acct-hot"),
		hot,
		motion_time(ui, if hot { 0.08 } else { 0.12 }),
	);
	if ui.is_rect_visible(rect) {
		let fill = if response.is_pointer_button_down_on() && enabled {
			p.selected
		} else {
			p.raised
				.lerp_to_gamma(row_highlight(ui, p.raised, 1.0), hot_t)
		};
		let border = hairline(ui)
			.color
			.lerp_to_gamma(p.accent.gamma_multiply(0.7), hot_t);
		ui.painter().rect(
			rect,
			12,
			if enabled {
				fill
			} else {
				fill.gamma_multiply(0.6)
			},
			Stroke::new(1.0, border),
			egui::StrokeKind::Inside,
		);
		let avatar = egui::Rect::from_center_size(
			egui::pos2(rect.left() + 30.0, rect.center().y),
			egui::Vec2::splat(34.0),
		);
		if let Some(texture) = avatar_texture {
			let avatar = avatar.round_to_pixels(ui.pixels_per_point());
			let source = texture.resolution_vec2();
			let scale = (avatar.width() / source.x).max(avatar.height() / source.y);
			let uv_size = avatar.size() / (source * scale);
			let tint = if enabled {
				Color32::WHITE
			} else {
				Color32::WHITE.gamma_multiply(0.6)
			};
			egui::Image::new(texture)
				.uv(egui::Rect::from_center_size(egui::pos2(0.5, 0.5), uv_size))
				.tint(tint)
				.corner_radius(17)
				.paint_at(ui, avatar);
		} else {
			paint_avatar(ui, name, 34.0, avatar);
		}
		let name_font = FontId::new(15.0, medium_family(ui.ctx()));
		let handle_font = FontId::proportional(12.5);
		let stack_h = ui.fonts_mut(|f| f.row_height(&name_font) + 1.0 + f.row_height(&handle_font));
		let top_pad = ((54.0 - stack_h) * 0.5).max(0.0);
		let text = egui::Rect::from_min_max(
			egui::pos2(rect.left() + 58.0, rect.top() + top_pad),
			egui::pos2(rect.right() - 34.0, rect.bottom()),
		);
		in_rect(ui, text, |ui| {
			ui.spacing_mut().item_spacing.y = 1.0;
			ui.add(
				egui::Label::new(
					RichText::new(name)
						.font(name_font.clone())
						.color(p.text_strong),
				)
				.truncate()
				.selectable(false),
			);
			ui.add(
				egui::Label::new(
					RichText::new(handle)
						.font(handle_font.clone())
						.color(p.muted),
				)
				.truncate()
				.selectable(false),
			);
		});
		if !removable {
			crate::icons::paint(
				ui.painter(),
				crate::icons::Icon::ChevronRight,
				egui::Rect::from_center_size(
					egui::pos2(rect.right() - 22.0, rect.center().y),
					egui::Vec2::splat(16.0),
				),
				p.muted.lerp_to_gamma(p.text, hot_t),
			);
		}
		if response.has_focus() {
			paint_focus_ring(ui, rect, 14);
		}
	}
	response.widget_info(|| {
		egui::WidgetInfo::labeled(egui::Role::Button, enabled, format!("{name} {handle}"))
	});
	let remove = removable.then(|| {
		let bin = egui::Rect::from_center_size(
			egui::pos2(rect.right() - 22.0, rect.center().y),
			egui::Vec2::splat(28.0),
		);
		let remove = ui.interact(bin, response.id.with("remove"), egui::Sense::click());
		if ui.is_rect_visible(rect) {
			let over = enabled && (remove.hovered() || remove.has_focus());
			let over_t = ui.ctx().animate_bool_with_time(
				remove.id.with("acct-rm-hot"),
				over,
				motion_time(ui, if over { 0.08 } else { 0.12 }),
			);
			if over_t > 0.01 {
				ui.painter().circle_filled(
					bin.center(),
					14.0,
					p.danger.gamma_multiply(0.16 * over_t),
				);
			}
			crate::icons::paint(
				ui.painter(),
				crate::icons::Icon::Close,
				bin.shrink(8.0),
				p.muted.lerp_to_gamma(p.danger, over_t),
			);
			if remove.has_focus() {
				paint_focus_ring(ui, bin, 14);
			}
		}
		remove.widget_info(|| {
			egui::WidgetInfo::labeled(
				egui::Role::Button,
				enabled,
				format!(
					"{} {name}",
					crate::i18n::translate("design-account-row-with-remove-forget")
				),
			)
		});
		let remove = remove.on_hover_text(crate::i18n::translate(
			"design-account-row-with-remove-forget-this-account-on-this-device",
		));
		if enabled {
			remove.on_hover_cursor(egui::CursorIcon::PointingHand)
		} else {
			remove
		}
	});
	let response = if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	};
	(response, remove)
}

/// Quiet expander row: a chevron and a label, for secondary panels that stay folded away.
pub fn disclosure(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
	if ui.is_rect_visible(rect) {
		let hot = ui.is_enabled() && (response.hovered() || response.has_focus());
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("disclosure-hot"),
			hot,
			ui.style().animation_time,
		);
		if hover_t > 0.01 {
			ui.painter()
				.rect_filled(rect, 8, p.hover.gamma_multiply(hover_t));
		}
		if response.has_focus() {
			ui.painter().rect_stroke(
				rect.expand(1.0),
				9,
				Stroke::new(2.0, p.accent),
				egui::StrokeKind::Outside,
			);
		}
		let open_t = ui.ctx().animate_bool_with_time_and_easing(
			response.id.with("disclosure-open"),
			open,
			motion_time(ui, if open { 0.16 } else { 0.12 }),
			egui::emath::easing::cubic_out,
		);
		let angle = egui::lerp(-std::f32::consts::FRAC_PI_2..=0.0, open_t);
		crate::icons::paint_rotated(
			ui.painter(),
			crate::icons::Icon::ChevronDown,
			egui::Rect::from_center_size(
				egui::pos2(rect.left() + 13.0, rect.center().y),
				egui::Vec2::splat(14.0),
			),
			p.muted.lerp_to_gamma(p.text_strong, hover_t * 0.6),
			angle,
		);
		ui.painter().text(
			egui::pos2(rect.left() + 30.0, rect.center().y),
			egui::Align2::LEFT_CENTER,
			&label,
			FontId::new(13.0, medium_family(ui.ctx())),
			p.text.lerp_to_gamma(p.text_strong, hover_t),
		);
	}
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), open, &label)
	});
	response
}

/// Discord's status glyph with a surface-coloured ring, bottom-right of an avatar `rect`.
pub fn presence_dot(ui: &egui::Ui, rect: egui::Rect, status: &str, ring: Color32) {
	let radius = (rect.width() * 0.16).clamp(4.0, 8.0);
	let center = rect.right_bottom() - egui::vec2(radius + 0.5, radius + 0.5);
	crate::profiles::paint_status(ui.painter(), center, radius, status, false, (ring, 2.0));
}

/// Role mentions paint the role color at this alpha. The text sits on that tint
/// composited over the panel, not on the panel alone.
const ROLE_MENTION_ALPHA: u8 = 38;

/// Translucent role-mention fill, and the opaque color that fill paints over `panel`.
pub(crate) fn role_mention_fill(rgb: u32, panel: Color32) -> (Color32, Color32) {
	let tint = Color32::from_rgba_unmultiplied(
		(rgb >> 16) as u8,
		(rgb >> 8) as u8,
		rgb as u8,
		ROLE_MENTION_ALPHA,
	);
	(tint, panel.blend(tint))
}

/// Keep the role hue. Lighten or darken along that hue until the name clears WCAG AA
/// on `background`. Desaturate only when the extreme value still fails.
pub fn role_name_color(rgb: u32, background: Color32, fallback: Color32) -> Color32 {
	let role = Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
	if contrast(role, background) >= 4.5 {
		return role;
	}
	let hsva = egui::ecolor::Hsva::from_srgb([role.r(), role.g(), role.b()]);
	let lighten = luminance(fallback) >= luminance(background);
	let paint = |value: f32, saturation: f32| {
		let [r, g, b] = egui::ecolor::Hsva {
			h: hsva.h,
			s: saturation,
			v: value,
			a: 1.0,
		}
		.to_srgb();
		Color32::from_rgb(r, g, b)
	};
	let found = if lighten {
		closest_readable(hsva.v, 1.0, false, background, |value| paint(value, hsva.s))
			.or_else(|| closest_readable(0.0, hsva.s, true, background, |sat| paint(1.0, sat)))
	} else {
		// Value 0 is black at every saturation, so a light background only moves value.
		closest_readable(0.0, hsva.v, true, background, |value| paint(value, hsva.s))
	};
	found.unwrap_or(fallback)
}

/// Binary search for the sample closest to the original that still clears contrast.
/// `keep_high` keeps the largest passing input (darken, or desaturate as little as possible).
/// Otherwise the search keeps the smallest passing input (lighten as little as possible).
fn closest_readable(
	mut low: f32,
	mut high: f32,
	keep_high: bool,
	background: Color32,
	mut sample: impl FnMut(f32) -> Color32,
) -> Option<Color32> {
	let passes = |color: Color32| contrast(color, background) >= 4.5;
	let extreme = sample(if keep_high { low } else { high });
	if !passes(extreme) {
		return None;
	}
	for _ in 0..12 {
		let mid = (low + high) * 0.5;
		if keep_high {
			if passes(sample(mid)) {
				low = mid;
			} else {
				high = mid;
			}
		} else if passes(sample(mid)) {
			high = mid;
		} else {
			low = mid;
		}
	}
	let chosen = sample(if keep_high { low } else { high });
	if passes(chosen) {
		Some(chosen)
	} else {
		Some(extreme)
	}
}
pub(crate) fn luminance(c: Color32) -> f32 {
	let channel = |v: u8| {
		let v = v as f32 / 255.0;
		if v <= 0.03928 {
			v / 12.92
		} else {
			((v + 0.055) / 1.055).powf(2.4)
		}
	};
	0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}
fn contrast(a: Color32, b: Color32) -> f32 {
	let (l1, l2) = (luminance(a) + 0.05, luminance(b) + 0.05);
	l1.max(l2) / l1.min(l2)
}

pub fn contrast_text(bg: Color32) -> Color32 {
	let dark_ink = Color32::from_rgb(0x18, 0x10, 0x14);
	if contrast(Color32::WHITE, bg) >= contrast(dark_ink, bg) {
		Color32::WHITE
	} else {
		dark_ink
	}
}

pub use crate::brand_loader::{brand_loader, brand_loader_in};

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn role_name_color_keeps_hue_while_meeting_contrast() {
		let chat = Color32::from_rgb(0x16, 0x16, 0x17);
		let text = Color32::from_rgb(0xED, 0xED, 0xEF);
		let hsv = |color: Color32| egui::ecolor::Hsva::from_srgb([color.r(), color.g(), color.b()]);
		let hue_delta = |left: f32, right: f32| {
			let delta = (left - right).abs();
			delta.min(1.0 - delta)
		};

		// A dark red that fails on the chat surface stays red instead of mixing toward white.
		let raw_red = Color32::from_rgb(0xBD, 0x20, 0x2A);
		let red = role_name_color(0x00BD_202A, chat, text);
		assert!(super::contrast(red, chat) >= 4.5);
		let (raw, lifted) = (hsv(raw_red), hsv(red));
		assert!(
			lifted.s + 0.05 >= raw.s,
			"saturation {:.3} fell away from {:.3}",
			lifted.s,
			raw.s
		);
		assert!(hue_delta(lifted.h, raw.h) < 0.03);

		// An already readable pink is left alone, so it does not collapse into the red.
		assert_eq!(
			role_name_color(0x00FF_7C7C, chat, text),
			Color32::from_rgb(0xFF, 0x7C, 0x7C)
		);

		// Full-value blue cannot clear a dark surface. Desaturate, but stay blue.
		let blue = role_name_color(0x0000_00FF, chat, text);
		assert!(super::contrast(blue, chat) >= 4.5);
		let blue_hsv = hsv(blue);
		assert!(hue_delta(blue_hsv.h, hsv(Color32::BLUE).h) < 0.03);
		assert!(blue_hsv.s > 0.2, "blue saturation {:.3}", blue_hsv.s);
		assert!(blue.b() > blue.r() && blue.b() > blue.g());

		// Light surfaces darken along the same hue.
		let pale = role_name_color(0x00FF_7C7C, Color32::WHITE, Color32::BLACK);
		assert!(super::contrast(pale, Color32::WHITE) >= 4.5);
		let (pink, darkened) = (hsv(Color32::from_rgb(0xFF, 0x7C, 0x7C)), hsv(pale));
		assert!(darkened.v < pink.v);
		assert!(darkened.s + 0.08 >= pink.s);
		assert!(hue_delta(darkened.h, pink.h) < 0.03);
	}

	#[test]
	fn role_mention_text_needs_the_composited_pill() {
		let panel = Color32::from_rgb(0x18, 0x18, 0x1b);
		let fallback = Color32::from_rgb(0xBC, 0xD9, 0xFF);
		let rgb = 0x00BD_202A;
		let (tint, surface) = role_mention_fill(rgb, panel);
		assert!(tint.a() < 255);
		assert_ne!(surface, panel);
		let on_pill = role_name_color(rgb, surface, fallback);
		let on_panel = role_name_color(rgb, panel, fallback);
		assert!(super::contrast(on_pill, surface) >= 4.5);
		assert!(
			super::contrast(on_panel, surface) < 4.5,
			"checking the bare panel already cleared the pill"
		);
	}

	#[test]
	fn solid_badges_use_discord_red_unless_the_theme_changed_danger() {
		for variant in Variant::ALL {
			let dark = builtin_colors(true, variant);
			if variant.is_light() {
				assert_eq!(dark.badge_fill(), dark.danger, "{variant:?}");
			} else {
				assert_eq!(dark.badge_fill(), BADGE_RED, "{variant:?}");
				// Red text keeps its lighter, readable shade.
				assert_eq!(dark.danger, DARK_DANGER);
			}
		}
		let light = builtin_colors(false, Variant::Standard);
		assert_eq!(light.badge_fill(), light.danger);
		let mut custom = builtin_colors(true, Variant::Standard);
		custom.danger = rgb(0x00ff00);
		assert_eq!(custom.badge_fill(), custom.danger);
	}

	#[test]
	fn compositing_surfaces_preserves_custom_border_alpha() {
		let authored = extensions::ThemePalette {
			colors: [
				("base".into(), "#0c3658".into()),
				("raised".into(), "#762438".into()),
				("border".into(), "#ffffff60".into()),
			]
			.into(),
			..Default::default()
		};
		let themed = recolor(
			builtin_colors(true, Variant::Ember),
			extension_palette(&authored).unwrap(),
		);
		let border = themed.border;
		assert_eq!(opaque_surfaces(themed).border, border);
	}

	#[test]
	fn opaque_presets_keep_readable_text_and_keys_round_trip() {
		for variant in Variant::ALL {
			assert_eq!(Variant::from_key(variant.key()), Some(variant));
			for dark in [true, false] {
				let p = colors(dark, variant);
				assert_eq!(p.canvas, p.chat);
				assert_eq!(p.surface, p.sidebar);
				if p.backdrop.is_none() {
					assert!(contrast(p.text, p.chat) >= 7.0, "{variant:?} body text");
					assert!(
						contrast(p.muted, p.sidebar) >= 4.5,
						"{variant:?} muted text"
					);
					assert!(
						contrast(p.accent_text, p.accent) >= 4.5,
						"{variant:?} accent text"
					);
				} else {
					assert!(variant.is_gradient());
				}
			}
		}
		assert_eq!(Variant::from_key("nonsense"), None);
		assert_eq!(Variant::from_u8(200), Variant::Standard);

		{
			for variant in Variant::ALL {
				for dark in [false, true] {
					let base = colors(dark, variant);
					let popup = opaque_surfaces(base);
					for surface in [
						popup.base,
						popup.sidebar,
						popup.chat,
						popup.raised,
						popup.canvas,
						popup.surface,
					] {
						assert_eq!(surface.a(), 255);
					}
					assert_eq!(popup.text, base.text);
				}
			}
		}
	}
}

/// Release channel shown in the title bar; stable builds show nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
	#[default]
	Stable,
	Nightly,
	Dev,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Build {
	pub channel: Channel,
	pub version: &'static str,
}
pub fn build_badge(ui: &mut egui::Ui, build: Build) -> Option<egui::Response> {
	if build.version.is_empty() {
		return None;
	}
	let text = format!("v{}", build.version);
	let color = palette(ui).muted.gamma_multiply(0.55);
	let font = FontId::new(11.0, medium_family(ui.ctx()));
	let galley = ui.painter().layout_no_wrap(text, font, color);
	let size = galley.size() + egui::vec2(4.0, 4.0);
	let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
	ui.painter().galley(
		egui::pos2(
			rect.center().x - galley.size().x * 0.5,
			rect.center().y - galley.size().y * 0.5,
		),
		galley,
		color,
	);
	Some(response)
}

/// Discord-style settings row with a pill switch on the right. Clicking anywhere on the row
/// toggles `enabled`; the accessible label is `label`.
/// Blur control. Every compositor Rustcord targets (macOS, DWM acrylic, KDE and Wayland blur)
/// only turns its own fixed blur on or off, so a strength slider would promise control that
/// does not exist. The stored percentage stays for themes: zero is off, anything else on.
pub fn blur_control(ui: &mut egui::Ui, label: &str, hint: &str, blur: &mut u8) -> egui::Response {
	let mut on = *blur > 0;
	let response = switch(ui, label, Some(hint), &mut on);
	if response.changed() {
		*blur = if on { 50 } else { 0 };
	}
	response
}

pub fn switch(
	ui: &mut egui::Ui,
	label: &str,
	description: Option<&str>,
	enabled: &mut bool,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let description = description.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	let interactive = ui.is_enabled();
	let title_color = if interactive {
		p.text_strong
	} else {
		p.text_strong.gamma_multiply(0.55)
	};
	let detail_color = if interactive {
		p.muted
	} else {
		p.muted.gamma_multiply(0.55)
	};
	let width = ui.available_width();
	let text_width = (width - 64.0).max(80.0);
	let title = ui.painter().layout(
		label.to_owned(),
		FontId::new(15.0, medium_family(ui.ctx())),
		title_color,
		text_width,
	);
	let detail = description.map(|text| {
		ui.painter().layout(
			text.to_owned(),
			FontId::proportional(13.0),
			detail_color,
			text_width,
		)
	});
	let text_height = title.size().y + detail.as_ref().map_or(0.0, |d| d.size().y + 2.0);
	let (rect, mut response) = ui.allocate_exact_size(
		egui::vec2(width, text_height.max(24.0) + 4.0),
		egui::Sense::click(),
	);
	if response.clicked() {
		*enabled = !*enabled;
		response.mark_changed();
	}
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *enabled, &label)
	});
	let painter = ui.painter();
	let mut y = rect.center().y - text_height * 0.5;
	painter.galley(egui::pos2(rect.left(), y), title.clone(), title_color);
	y += title.size().y + 2.0;
	if let Some(detail) = detail {
		painter.galley(egui::pos2(rect.left(), y), detail, detail_color);
	}
	let pill = egui::Rect::from_center_size(
		egui::pos2(rect.right() - 20.0, rect.center().y),
		egui::vec2(40.0, 24.0),
	);
	paint_switch_pill(ui, pill, &response, *enabled);
	if interactive {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

pub fn switch_pill(ui: &mut egui::Ui, enabled: &mut bool, label: &str) -> egui::Response {
	let interactive = ui.is_enabled();
	let (pill, mut response) = ui.allocate_exact_size(egui::vec2(40.0, 24.0), egui::Sense::click());
	if response.clicked() {
		*enabled = !*enabled;
		response.mark_changed();
	}
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *enabled, label)
	});
	paint_switch_pill(ui, pill, &response, *enabled);
	if interactive {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

fn paint_switch_pill(ui: &egui::Ui, pill: egui::Rect, response: &egui::Response, enabled: bool) {
	let p = palette(ui);
	let interactive = ui.is_enabled();
	// The knob slides and the track tints over `animation_time`; settled switches are static.
	let on = ui.ctx().animate_bool_with_time_and_easing(
		response.id.with("switch"),
		enabled,
		ui.style().animation_time * 1.25,
		egui::emath::easing::cubic_out,
	);
	let hot = interactive && (response.hovered() || response.has_focus());
	let hover_t =
		ui.ctx()
			.animate_bool_with_time(response.id.with("switch-hot"), hot, motion_time(ui, 0.10));
	let pressed = interactive && response.is_pointer_button_down_on() && !reduced_motion(ui.ctx());
	let press_t = ui.ctx().animate_bool_with_time(
		response.id.with("switch-press"),
		pressed,
		motion_time(ui, 0.08),
	);
	let off_fill = p.base.lerp_to_gamma(p.hover, 0.7 * hover_t);
	let on_fill = p
		.accent
		.lerp_to_gamma(p.accent.linear_multiply(1.10), hover_t);
	let mut fill = off_fill.lerp_to_gamma(on_fill, on);
	if !interactive {
		fill = fill.gamma_multiply(0.4);
	}
	let painter = ui.painter();
	painter.rect_filled(pill, 12, fill);
	painter.rect_stroke(
		pill,
		12,
		Stroke::new(1.0, p.border.lerp_to_gamma(fill, on)),
		egui::StrokeKind::Inside,
	);
	let knob_x = egui::lerp((pill.left() + 12.0)..=(pill.right() - 12.0), on);
	let stretch = 3.0 * press_t;
	let stretch_dir = 1.0 - 2.0 * on;
	let knob_rect = egui::Rect::from_center_size(
		egui::pos2(knob_x + stretch_dir * stretch * 0.5, pill.center().y),
		egui::vec2(18.0 + stretch, 18.0),
	);
	let knob_fill = if interactive {
		Color32::WHITE
	} else {
		Color32::WHITE.gamma_multiply(0.65)
	};
	painter.rect_filled(knob_rect, 9.0, knob_fill);
	if !effective_dark(ui.visuals().dark_mode) {
		painter.rect_stroke(
			knob_rect,
			9.0,
			Stroke::new(0.75, Color32::from_black_alpha(32)),
			egui::StrokeKind::Outside,
		);
	}
	if response.has_focus() {
		painter.rect_stroke(
			pill.expand(3.0),
			15,
			Stroke::new(2.0, p.accent),
			egui::StrokeKind::Outside,
		);
	}
}

/// Height of every [`button`]; dialog footers size their action row from it.
pub const BUTTON_HEIGHT: f32 = 38.0;
/// Height of every [`Select`] picker.
pub const SELECT_HEIGHT: f32 = 40.0;

/// Visual weight of an inline [`button`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
	/// Accent-filled confirming action. One per surface.
	Primary,
	/// Destructive confirming action.
	Danger,
	/// Borderless companion, used for "Cancel".
	Neutral,
	/// Bordered companion for a secondary but non-dismissing action.
	Outline,
}

/// Compact inline button. Sizes, radius, focus ring and disabled styling are identical
/// everywhere: dialog footers, settings toolbars and page headers all use this.
pub fn button(ui: &mut egui::Ui, label: &str, kind: ButtonKind) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let (fill, stroke, text) = match kind {
		ButtonKind::Primary => (p.accent, Stroke::NONE, p.accent_text),
		ButtonKind::Danger => {
			let fill = p.badge_fill();
			(fill, Stroke::NONE, contrast_text(fill))
		}
		ButtonKind::Neutral => (Color32::TRANSPARENT, Stroke::NONE, p.text),
		ButtonKind::Outline => (
			Color32::TRANSPARENT,
			Stroke::new(1.0, p.border),
			p.text_strong,
		),
	};
	let font = FontId::new(14.0, medium_family(ui.ctx()));
	let galley = ui
		.painter()
		.layout_no_wrap(label.to_owned(), font, Color32::WHITE);
	let width = (galley.size().x + 32.0).max(if kind == ButtonKind::Neutral {
		72.0
	} else {
		92.0
	});
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(width, BUTTON_HEIGHT), egui::Sense::click());
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("btn-hot"),
		hot,
		motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let fill = if !enabled {
		fill.gamma_multiply(0.4)
	} else if response.is_pointer_button_down_on() {
		match kind {
			ButtonKind::Neutral | ButtonKind::Outline => p.selected,
			ButtonKind::Primary | ButtonKind::Danger => fill.gamma_multiply(0.84),
		}
	} else {
		match kind {
			ButtonKind::Neutral | ButtonKind::Outline => {
				Color32::TRANSPARENT.lerp_to_gamma(p.hover, hover_t)
			}
			ButtonKind::Primary | ButtonKind::Danger => {
				fill.lerp_to_gamma(fill.linear_multiply(1.12), hover_t)
			}
		}
	};
	let eff_dark = effective_dark(ui.visuals().dark_mode);
	let stroke = match kind {
		ButtonKind::Primary | ButtonKind::Danger if enabled && eff_dark => {
			Stroke::new(1.0, Color32::from_white_alpha(26))
		}
		ButtonKind::Outline if enabled => Stroke::new(
			1.0,
			hairline_color(eff_dark).lerp_to_gamma(p.muted, hover_t * 0.5),
		),
		_ => stroke,
	};
	let text = if !enabled {
		text.gamma_multiply(0.5)
	} else if kind == ButtonKind::Neutral {
		p.text.lerp_to_gamma(p.text_strong, hover_t)
	} else {
		text
	};
	if response.has_focus() {
		paint_focus_ring(ui, rect, 10);
	}
	let painter = ui.painter();
	painter.rect(rect, 8, fill, stroke, egui::StrokeKind::Inside);
	painter.galley_with_override_text_color(
		rect.center() - galley.size() * 0.5,
		galley.clone(),
		text,
	);
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

pub fn outline_icon_button(
	ui: &mut egui::Ui,
	icon: crate::icons::Icon,
	label: &str,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let font = FontId::new(13.5, medium_family(ui.ctx()));
	let galley = ui
		.painter()
		.layout_no_wrap(label.to_owned(), font, Color32::WHITE);
	let icon_size = 14.0;
	let gap = 6.0;
	let width = galley.size().x + icon_size + gap + 24.0;
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(width, BUTTON_HEIGHT), egui::Sense::click());
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("outline-icon-hot"),
		hot,
		ui.style().animation_time,
	);
	let fill = if !enabled {
		p.raised.gamma_multiply(0.55)
	} else if response.is_pointer_button_down_on() {
		p.selected
	} else {
		p.raised.lerp_to_gamma(p.hover, hover_t)
	};
	let rim = hairline_color(effective_dark(ui.visuals().dark_mode));
	let stroke = Stroke::new(
		1.0,
		if enabled {
			rim.lerp_to_gamma(p.border, hover_t)
		} else {
			rim.gamma_multiply(0.5)
		},
	);
	let text = if enabled {
		if hot { p.text_strong } else { p.text }
	} else {
		p.text.gamma_multiply(0.5)
	};
	let painter = ui.painter();
	painter.rect(rect, 8, fill, stroke, egui::StrokeKind::Inside);
	if response.has_focus() {
		painter.rect_stroke(
			rect.expand(2.0),
			10,
			Stroke::new(2.0, p.accent),
			egui::StrokeKind::Outside,
		);
	}
	let icon_rect = egui::Rect::from_min_size(
		egui::pos2(rect.left() + 12.0, rect.center().y - icon_size * 0.5),
		egui::Vec2::splat(icon_size),
	);
	crate::icons::paint(painter, icon, icon_rect, text);
	painter.galley_with_override_text_color(
		egui::pos2(
			icon_rect.right() + gap,
			rect.center().y - galley.size().y * 0.5,
		),
		galley,
		text,
	);
	response
}

/// Uppercase label above a form control.
pub fn label(ui: &mut egui::Ui, text: &str) -> egui::Response {
	let text = crate::i18n::translate_if_key(text);
	let colors = palette(ui);
	let response = ui.label(eyebrow(ui, text, colors.muted));
	ui.add_space(6.0);
	response
}

/// Small muted explanation under a form control.
pub fn hint(ui: &mut egui::Ui, text: &str) {
	let text = crate::i18n::translate_if_key(text);
	let colors = palette(ui);
	ui.add_space(4.0);
	ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors.muted)).wrap());
}

pub fn input(ui: &mut egui::Ui, edit: egui::TextEdit<'_>) -> egui::Response {
	let colors = palette(ui);
	let response = ui.add(
		edit.desired_width(f32::INFINITY)
			.background_color(colors.base)
			.frame(
				egui::Frame::new()
					.fill(colors.base)
					.corner_radius(8)
					.inner_margin(egui::Margin::symmetric(12, 10)),
			),
	);
	let enabled = ui.is_enabled();
	let focused_t = ui.ctx().animate_bool_with_time(
		response.id.with("input-focus"),
		enabled && response.has_focus(),
		ui.style().animation_time,
	);
	let hovered = enabled && !response.has_focus() && response.hovered();
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("input-hot"),
		hovered,
		motion_time(ui, if hovered { 0.06 } else { 0.11 }),
	);
	let rim = hairline_color(effective_dark(ui.visuals().dark_mode));
	let hovered_rim = rim.lerp_to_gamma(colors.muted, hover_t * 0.55);
	let stroke = Stroke::new(
		egui::lerp(1.0..=1.5, focused_t),
		hovered_rim.lerp_to_gamma(colors.accent, focused_t),
	);
	ui.painter()
		.rect_stroke(response.rect, 8, stroke, egui::StrokeKind::Inside);
	response
}

pub fn search_input(
	ui: &mut egui::Ui,
	text: &mut String,
	hint: &str,
	char_limit: usize,
) -> egui::Response {
	let colors = palette(ui);
	let hint = crate::i18n::translate_if_key(hint);
	let width = ui.available_width();
	let height = BUTTON_HEIGHT;
	let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
	let focused_id = ui.scope_id().with(("search-input", &hint));
	let enabled = ui.is_enabled();
	let had_focus = enabled
		&& ui
			.ctx()
			.data(|d| d.get_temp::<bool>(focused_id).unwrap_or(false));
	let focused_t = ui.ctx().animate_bool_with_time(
		focused_id.with("search-focus"),
		had_focus,
		ui.style().animation_time,
	);
	let hovered = enabled && !had_focus && ui.rect_contains_pointer(rect);
	let hover_t = ui.ctx().animate_bool_with_time(
		focused_id.with("search-hot"),
		hovered,
		motion_time(ui, if hovered { 0.06 } else { 0.11 }),
	);
	let rim = hairline_color(effective_dark(ui.visuals().dark_mode));
	let hovered_rim = rim.lerp_to_gamma(colors.muted, hover_t * 0.55);
	let stroke = Stroke::new(
		egui::lerp(1.0..=1.5, focused_t),
		hovered_rim.lerp_to_gamma(colors.accent, focused_t),
	);
	ui.painter()
		.rect(rect, 8, colors.base, stroke, egui::StrokeKind::Inside);
	let icon_rect = egui::Rect::from_center_size(
		egui::pos2(rect.left() + 18.0, rect.center().y),
		egui::Vec2::splat(15.0),
	);
	crate::icons::paint(
		ui.painter(),
		crate::icons::Icon::Search,
		icon_rect,
		colors.muted.lerp_to_gamma(colors.text_strong, focused_t),
	);
	let clear_space = if text.is_empty() { 10.0 } else { 32.0 };
	let input_rect = egui::Rect::from_min_max(
		egui::pos2(rect.left() + 34.0, rect.top() + 2.0),
		egui::pos2(
			(rect.right() - clear_space).max(rect.left() + 60.0),
			rect.bottom() - 2.0,
		),
	);
	let mut edit_resp = in_rect_builder(
		ui,
		egui::UiBuilder::new()
			.max_rect(input_rect)
			.layout(egui::Layout::left_to_right(egui::Align::Center)),
		|ui| {
			ui.set_width(input_rect.width());
			ui.add(
				egui::TextEdit::singleline(text)
					.frame(egui::Frame::NONE)
					.background_color(colors.base)
					.align(egui::Align2::LEFT_CENTER)
					.hint_text(hint)
					.char_limit(char_limit)
					.desired_width(input_rect.width()),
			)
		},
	);
	if !text.is_empty() {
		let clear_rect = egui::Rect::from_center_size(
			egui::pos2(rect.right() - 16.0, rect.center().y),
			egui::Vec2::splat(22.0),
		);
		let clear_resp = in_rect_builder(
			ui,
			egui::UiBuilder::new().max_rect(clear_rect).layout(
				egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
			),
			|ui| crate::icons::button(ui, crate::icons::Icon::Close, 22.0, "Clear search"),
		);
		if clear_resp.clicked() {
			text.clear();
			edit_resp.mark_changed();
		}
	}
	let has_focus = edit_resp.has_focus();
	ui.ctx().data_mut(|d| d.insert_temp(focused_id, has_focus));
	edit_resp
}

/// Severity of a [`notice`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
	Info,
	Success,
	Warning,
	Error,
}

/// Tinted callout used for dialog status, permission and failure messages. Replaces the bare
/// coloured labels these dialogs used to print.
pub fn notice(ui: &mut egui::Ui, level: Level, text: &str) {
	let text = crate::i18n::translate_if_key(text);
	let colors = palette(ui);
	let (tint, icon) = match level {
		Level::Info => (colors.accent, crate::icons::Icon::Help),
		Level::Success => (colors.positive, crate::icons::Icon::Check),
		Level::Warning => (colors.warning, crate::icons::Icon::ShieldWarning),
		Level::Error => (colors.danger, crate::icons::Icon::ShieldWarning),
	};
	egui::Frame::new()
		.fill(tint.gamma_multiply(0.11))
		.stroke(Stroke::new(1.0, tint.gamma_multiply(0.28)))
		.corner_radius(10)
		.inner_margin(egui::Margin::symmetric(12, 10))
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			ui.horizontal_top(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				let line_height = ui.fonts_mut(|f| f.row_height(&FontId::proportional(13.0)));
				let (slot, _) = ui.allocate_exact_size(
					egui::vec2(16.0, line_height.max(16.0)),
					egui::Sense::hover(),
				);
				let icon_rect =
					egui::Rect::from_center_size(slot.center(), egui::Vec2::splat(16.0));
				crate::icons::paint(ui.painter(), icon, icon_rect, tint);
				ui.add(
					egui::Label::new(RichText::new(text).size(13.0).color(colors.text_strong))
						.wrap(),
				);
			});
		});
}

/// Horizontal rule between settings sections. One spacing rhythm everywhere.
pub fn divider(ui: &mut egui::Ui) {
	ui.add_space(24.0);
	ui.separator();
	ui.add_space(24.0);
}

/// Top of a settings page: title and supporting line on the left, optional `actions` laid out
/// right-to-left on the same row. Every server and channel settings page opens with this.
pub fn page_header(
	ui: &mut egui::Ui,
	title: &str,
	subtitle: Option<&str>,
	actions: impl FnOnce(&mut egui::Ui),
) {
	let title = crate::i18n::translate_if_key(title);
	let subtitle = subtitle.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	// Actions take only their natural width from the right; with none, the title and
	// subtitle get the whole row.
	ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
		ui.spacing_mut().item_spacing.x = 8.0;
		actions(ui);
		let actions_height = ui.min_rect().height();
		let width = ui.available_width();
		ui.allocate_ui_with_layout(
			egui::vec2(width, 0.0),
			egui::Layout::top_down(egui::Align::Min),
			|ui| {
				ui.set_width(width);
				ui.spacing_mut().item_spacing.y = 4.0;
				if let Some(subtitle) = subtitle {
					ui.add(egui::Label::new(semibold(ui, title, 20.0).color(p.text_strong)).wrap());
					ui.add(
						egui::Label::new(RichText::new(subtitle).size(14.0).color(p.muted)).wrap(),
					);
				} else {
					let font = FontId::new(20.0, semibold_family(ui.ctx()));
					let galley = ui
						.painter()
						.layout(title.to_owned(), font, p.text_strong, width);
					if galley.rows.len() <= 1 && actions_height > galley.size().y {
						let slot = egui::Rect::from_min_size(
							egui::Pos2::ZERO,
							egui::vec2(width, actions_height),
						);
						let top_pad = centered_text_origin(slot, &galley).y.max(0.0);
						if top_pad > 0.0 {
							ui.add_space(top_pad);
						}
					}
					ui.add(egui::Label::new(galley));
				}
			},
		);
	});
	ui.add_space(20.0);
}

/// Compact spinner + muted label sized to sit inline inside [`page_header`]'s actions strip
/// without pushing the page body down.
pub fn header_status(ui: &mut egui::Ui, label: &str) {
	let text = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let height = ui.min_rect().height().max(24.0);
	if ui.available_width() < 220.0 {
		let (rect, response) =
			ui.allocate_exact_size(egui::vec2(18.0, height), egui::Sense::hover());
		egui::Spinner::new().size(14.0).color(p.muted).paint_at(
			ui,
			egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(14.0)),
		);
		response.on_hover_text(text);
		return;
	}
	let galley = ui
		.painter()
		.layout_no_wrap(text, FontId::proportional(13.0), p.muted);
	let width = 20.0 + galley.size().x;
	let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
	egui::Spinner::new().size(14.0).color(p.muted).paint_at(
		ui,
		egui::Rect::from_center_size(
			egui::pos2(rect.left() + 7.0, rect.center().y),
			egui::Vec2::splat(14.0),
		),
	);
	ui.painter().galley(
		egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
		galley,
		p.muted,
	);
}

/// Title of a settings group, with an optional supporting line under it.
pub fn section(ui: &mut egui::Ui, title: &str, help: Option<&str>) {
	let title = crate::i18n::translate_if_key(title);
	let help = help.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	ui.label(medium(ui, title, 16.0).color(p.text_strong));
	if let Some(help) = help {
		ui.add(egui::Label::new(RichText::new(help).size(13.0).color(p.muted)).wrap());
	}
	ui.add_space(6.0);
}

/// Height for a virtualized list that fills the rest of a settings page, leaving `reserved`
/// pixels for the controls below it. Keeps every list scrolling against the page instead of
/// guessing a height from the window size.
pub fn list_height(ui: &egui::Ui, reserved: f32) -> f32 {
	(ui.available_height() - reserved).max(160.0)
}

/// Rounded settings card that groups related rows on the raised surface.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
	let p = palette(ui);
	egui::Frame::new()
		.fill(p.raised)
		.stroke(hairline(ui))
		.corner_radius(10)
		.inner_margin(egui::Margin::symmetric(16, 14))
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			ui.spacing_mut().item_spacing.y = 8.0;
			add(ui)
		})
		.inner
}

/// Shared chrome for clickable cards; callers retain their own layout and response.
pub fn interactive_card_frame(ui: &egui::Ui, response: &egui::Response) -> egui::Frame {
	let p = palette(ui);
	let hot = ui.is_enabled() && (response.hovered() || response.has_focus());
	let hot_t = ui.ctx().animate_bool_with_time(
		response.id.with("card-hot"),
		hot,
		if hot { 0.0 } else { ui.style().animation_time },
	);
	if response.has_focus() {
		paint_focus_ring(ui, response.rect, 12);
	}
	egui::Frame::new()
		.fill(p.raised.lerp_to_gamma(p.hover, hot_t))
		.stroke(Stroke::new(
			1.0,
			hairline(ui)
				.color
				.lerp_to_gamma(p.accent.gamma_multiply(0.85), hot_t),
		))
		.corner_radius(10)
}

/// Centered icon, title and explanation for empty, idle and loading views.
pub fn empty_state(ui: &mut egui::Ui, icon: crate::icons::Icon, title: &str, detail: &str) {
	let title = crate::i18n::translate_if_key(title);
	let detail = crate::i18n::translate_if_key(detail);
	let p = palette(ui);
	egui::Frame::new()
		.inner_margin(egui::Margin::symmetric(24, 40))
		.show(ui, |ui| {
			ui.set_width(ui.available_width());
			ui.vertical_centered(|ui| {
				ui.spacing_mut().item_spacing.y = 6.0;
				let (rect, _) =
					ui.allocate_exact_size(egui::Vec2::splat(56.0), egui::Sense::hover());
				ui.painter()
					.circle_filled(rect.center(), 28.0, p.muted.gamma_multiply(0.3));
				crate::icons::paint(ui.painter(), icon, rect.shrink(16.0), p.text);
				ui.add_space(8.0);
				ui.add(egui::Label::new(semibold(ui, title, 15.0).color(p.text_strong)).wrap());
				ui.add(egui::Label::new(RichText::new(detail).size(13.0).color(p.muted)).wrap());
			});
		});
}

/// Unsaved-change status and actions. Returns `(save_clicked, reset_clicked)`.
pub fn save_bar(
	ui: &mut egui::Ui,
	saving: Option<&str>,
	can_save: bool,
	can_reset: bool,
) -> (bool, bool) {
	let saving = saving.map_or_else(
		|| crate::i18n::translate("design-save-bar-careful-you-have-unsaved-changes"),
		crate::i18n::translate,
	);
	let p = palette(ui);
	ui.horizontal(|ui| {
		ui.spacing_mut().item_spacing.x = 8.0;
		ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
			let save = ui
				.add_enabled_ui(can_save, |ui| {
					button(ui, "design-save-bar-save-changes", ButtonKind::Primary)
				})
				.inner
				.clicked();
			let reset = ui
				.add_enabled_ui(can_reset, |ui| {
					button(ui, "design-save-bar-reset", ButtonKind::Neutral)
				})
				.inner
				.clicked();
			ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
				ui.add(egui::Label::new(medium(ui, &saving, 14.0).color(p.text_strong)).truncate());
			});
			(save, reset)
		})
		.inner
	})
	.inner
}

/// Exclusive choice drawn as one connected group of segments on an inset track. For a small
/// set of short labels: editor tabs, dark/light pickers. Returns the index clicked this frame.
pub fn segmented(ui: &mut egui::Ui, labels: &[&str], selected: usize) -> Option<usize> {
	if labels.is_empty() {
		return None;
	}
	let labels: Vec<_> = labels
		.iter()
		.map(|label| crate::i18n::translate_if_key(label))
		.collect();
	let p = palette(ui);
	let font = FontId::new(13.0, medium_family(ui.ctx()));
	let widths: Vec<f32> = labels
		.iter()
		.map(|label| {
			ui.painter()
				.layout_no_wrap(label.clone(), font.clone(), p.text)
				.size()
				.x
				+ 28.0
		})
		.collect();
	const TRACK_RADIUS: u8 = 11;
	const TRACK_INSET: f32 = 3.0;
	let seg_radius = concentric_radius(TRACK_RADIUS, TRACK_INSET as u8);
	let height = 32.0;
	let total = widths.iter().sum::<f32>() + 2.0 * TRACK_INSET;
	let (rect, base) = ui.allocate_exact_size(
		egui::vec2(total.min(ui.available_width()), height + 2.0 * TRACK_INSET),
		egui::Sense::hover(),
	);
	let inner_budget = (rect.width() - 2.0 * TRACK_INSET).max(1.0);
	let seg_sum: f32 = widths.iter().sum();
	let scale = if seg_sum > inner_budget {
		inner_budget / seg_sum.max(1.0)
	} else {
		1.0
	};
	// Interact before painting so the whole group can be drawn in one pass.
	let mut x = rect.left() + TRACK_INSET;
	let segments: Vec<(egui::Rect, egui::Response)> = widths
		.iter()
		.enumerate()
		.map(|(index, width)| {
			let seg_w = *width * scale;
			let segment = egui::Rect::from_min_size(
				egui::pos2(x, rect.top() + TRACK_INSET),
				egui::vec2(seg_w, height),
			);
			x += seg_w;
			let response = ui.interact(segment, base.id.with(index), egui::Sense::click());
			(segment, response)
		})
		.collect();
	let enabled = ui.is_enabled();
	let track_stroke = hairline(ui);
	let dark = effective_dark(ui.visuals().dark_mode);
	let anim = ui.style().animation_time;
	let ctx = ui.ctx().clone();
	let painter = ui.painter();
	let cap_galley = painter.layout_no_wrap("H".into(), font.clone(), p.text);
	let cap_bounds = if cap_galley.mesh_bounds.is_positive() {
		cap_galley.mesh_bounds
	} else {
		cap_galley.rect
	};
	painter.rect(
		rect,
		TRACK_RADIUS,
		p.base.gamma_multiply(if enabled { 1.0 } else { 0.5 }),
		track_stroke,
		egui::StrokeKind::Inside,
	);
	if let Some((active_seg, _)) = segments.get(selected) {
		let slide_time = motion_time(ui, 0.16);
		let pill_left =
			ctx.animate_value_with_time(base.id.with("seg-pill-x"), active_seg.left(), slide_time);
		let pill_w =
			ctx.animate_value_with_time(base.id.with("seg-pill-w"), active_seg.width(), slide_time);
		let min_x = rect.left() + TRACK_INSET;
		let max_x = rect.right() - TRACK_INSET;
		let left = pill_left.clamp(min_x, max_x);
		let right = (pill_left + pill_w).clamp(left, max_x);
		let pill = egui::Rect::from_min_max(
			egui::pos2(left, active_seg.top()),
			egui::pos2(right, active_seg.bottom()),
		);
		painter.rect_filled(pill, seg_radius, p.selected);
		if dark {
			painter.rect_stroke(
				pill,
				seg_radius,
				Stroke::new(1.0, Color32::from_white_alpha(20)),
				egui::StrokeKind::Inside,
			);
		}
	}
	let mut clicked = None;
	for (index, (segment, response)) in segments.iter().enumerate() {
		let active = index == selected;
		let hot = enabled && (response.hovered() || response.has_focus());
		let hover_t = ctx.animate_bool_with_time(
			response.id.with("seg-hot"),
			hot && !active,
			if hot { 0.0 } else { anim },
		);
		if !active && hover_t > 0.01 {
			painter.rect_filled(*segment, seg_radius, p.hover.gamma_multiply(hover_t));
		}
		if response.has_focus() {
			painter.rect_stroke(
				segment.shrink(1.0),
				concentric_radius(seg_radius, 1),
				Stroke::new(1.0, p.accent),
				egui::StrokeKind::Inside,
			);
		}
		let color = if !enabled {
			p.muted.gamma_multiply(0.5)
		} else if active {
			p.text_strong
		} else {
			p.muted.lerp_to_gamma(p.text_strong, hover_t)
		};
		let mut job =
			egui::text::LayoutJob::simple_singleline(labels[index].clone(), font.clone(), color);
		job.wrap = egui::text::TextWrapping::truncate_at_width((segment.width() - 8.0).max(8.0));
		let galley = painter.layout_job(job);
		let bounds = if galley.mesh_bounds.is_positive() {
			galley.mesh_bounds
		} else {
			galley.rect
		};
		let origin = egui::pos2(
			segment.center().x - bounds.center().x,
			segment.center().y - cap_bounds.center().y,
		)
		.round_to_pixels(painter.pixels_per_point());
		painter.galley(origin, galley, color);
		let label = labels[index].to_owned();
		response.widget_info(|| {
			egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, active, &label)
		});
		if response.clicked() && !active {
			clicked = Some(index);
		}
	}
	clicked
}

/// Discord-style select: a filled field with the current choice, an optional leading icon and a
/// chevron, whose options open in a matching popup. Mirrors `egui::ComboBox`, so options are
/// added with `selectable_value` or `selectable_label`.
pub struct Select {
	id_salt: egui::IdSalt,
	text: egui::WidgetText,
	width: Option<f32>,
	height: f32,
	icon: Option<crate::icons::Icon>,
}

impl Select {
	pub fn from_id_salt(id_salt: impl egui::AsIdSalt) -> Self {
		Self {
			id_salt: egui::IdSalt::new(id_salt),
			text: egui::WidgetText::default(),
			width: None,
			height: 300.0,
			icon: None,
		}
	}
	pub fn selected_text(mut self, text: impl Into<egui::WidgetText>) -> Self {
		self.text = text.into();
		self
	}
	pub fn width(mut self, width: f32) -> Self {
		self.width = Some(width);
		self
	}
	/// Most the option list grows before it scrolls.
	pub fn height(mut self, height: f32) -> Self {
		self.height = height;
		self
	}
	/// The field always truncates its single line; kept for `ComboBox` call sites.
	pub fn truncate(self) -> Self {
		self
	}
	pub fn icon(mut self, icon: crate::icons::Icon) -> Self {
		self.icon = Some(icon);
		self
	}
	pub fn show_ui<R>(
		self,
		ui: &mut egui::Ui,
		add_contents: impl FnOnce(&mut egui::Ui) -> R,
	) -> egui::InnerResponse<Option<R>> {
		let p = palette(ui);
		let width = self
			.width
			.unwrap_or(ui.spacing().combo_width)
			.min(ui.available_width())
			.max(48.0);
		let id = ui.make_persistent_id(self.id_salt);
		let (rect, _) =
			ui.allocate_exact_size(egui::vec2(width, SELECT_HEIGHT), egui::Sense::hover());
		let response = ui.interact(rect, id, egui::Sense::click());
		let label = self.text.text().to_owned();
		response.widget_info(|| {
			egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), &label)
		});
		let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
		let enabled = ui.is_enabled();
		let focus_t = ui.ctx().animate_bool_with_time(
			response.id.with("select-focus"),
			enabled && (open || response.has_focus()),
			motion_time(ui, 0.11),
		);
		let hover_t = ui.ctx().animate_bool_with_time(
			response.id.with("select-hot"),
			enabled && response.hovered() && !open && !response.has_focus(),
			motion_time(ui, if response.hovered() { 0.06 } else { 0.11 }),
		);
		if ui.is_rect_visible(rect) {
			let rim = hairline_color(effective_dark(ui.visuals().dark_mode));
			let stroke = if !enabled {
				Stroke::new(1.0, rim.gamma_multiply(0.6))
			} else {
				let hovered_rim = rim.lerp_to_gamma(p.muted, hover_t);
				Stroke::new(
					egui::lerp(1.0..=1.25, focus_t),
					hovered_rim.lerp_to_gamma(p.accent, focus_t),
				)
			};
			let fill = if !enabled {
				p.base.gamma_multiply(0.6)
			} else if response.is_pointer_button_down_on() {
				p.selected
			} else {
				p.base.lerp_to_gamma(p.hover, hover_t * 0.45)
			};
			if response.has_focus() && !open {
				paint_focus_ring(ui, rect, 10);
			}
			ui.painter()
				.rect(rect, 8, fill, stroke, egui::StrokeKind::Inside);
			let ink = if ui.is_enabled() {
				p.text_strong
			} else {
				p.muted
			};
			let mut left = rect.left() + 14.0;
			if let Some(icon) = self.icon {
				crate::icons::paint(
					ui.painter(),
					icon,
					egui::Rect::from_center_size(
						egui::pos2(left + 10.0, rect.center().y),
						egui::Vec2::splat(20.0),
					),
					ink,
				);
				left += 30.0;
			}
			let chevron = egui::Rect::from_center_size(
				rect.right_center() - egui::vec2(20.0, 0.0),
				egui::Vec2::splat(16.0),
			);
			let galley = self.text.into_galley(
				ui,
				Some(egui::TextWrapMode::Truncate),
				(chevron.left() - 8.0 - left).max(0.0),
				egui::TextStyle::Body,
			);
			ui.painter().galley(
				egui::pos2(left, rect.center().y - galley.size().y / 2.0),
				galley,
				ink,
			);
			let open_t = ui.ctx().animate_bool_with_time_and_easing(
				response.id.with("select-chevron"),
				open,
				motion_time(ui, if open { 0.16 } else { 0.12 }),
				egui::emath::easing::cubic_out,
			);
			crate::icons::paint_rotated(
				ui.painter(),
				crate::icons::Icon::ChevronDown,
				chevron,
				p.muted.lerp_to_gamma(p.text_strong, open_t),
				open_t * std::f32::consts::PI,
			);
		}
		let response = if enabled {
			response.on_hover_cursor(egui::CursorIcon::PointingHand)
		} else {
			response
		};
		let inner = egui::Popup::menu(&response)
			.width(width)
			.gap(6.0)
			.frame(
				egui::Frame::popup(ui.style())
					.fill(p.raised.to_opaque())
					.stroke(hairline(ui))
					.shadow(ui.style().visuals.popup_shadow)
					.inner_margin(6)
					.corner_radius(10),
			)
			.show(|ui| {
				fade_popout(ui);
				ui.set_min_width(width - 12.0);
				let visuals = ui.visuals_mut();
				visuals.selection.bg_fill = p.selected;
				visuals.selection.stroke = Stroke::new(1.0, p.text_strong);
				for (state, fill) in [
					(&mut visuals.widgets.inactive, Color32::TRANSPARENT),
					(&mut visuals.widgets.hovered, p.hover),
					(&mut visuals.widgets.active, p.selected),
				] {
					state.weak_bg_fill = fill;
					state.bg_stroke = Stroke::NONE;
					state.corner_radius = egui::CornerRadius::same(6);
					// Highlights stay inside their row instead of bleeding past its neighbours.
					state.expansion = 0.0;
				}
				visuals.widgets.inactive.fg_stroke.color = p.text;
				visuals.widgets.hovered.fg_stroke.color = p.text_strong;
				visuals.widgets.active.fg_stroke.color = p.text_strong;
				ui.spacing_mut().button_padding = egui::vec2(10.0, 8.0);
				ui.spacing_mut().item_spacing.y = 2.0;
				let scroll_id = id.with("select-scroll");
				let needs_gutter = ui.data(|d| d.get_temp::<bool>(scroll_id).unwrap_or(false));
				let gutter = if needs_gutter { 10.0 } else { 0.0 };
				let scroll = egui::ScrollArea::vertical()
					.max_height(self.height)
					.auto_shrink([false, true])
					.show(ui, |ui| {
						scroll_gutter(
							ui,
							"select-options",
							gutter,
							40.0,
							egui::Layout::top_down_justified(egui::Align::LEFT),
							add_contents,
						)
					});
				let overflows = scroll.content_size.y > self.height + 0.5;
				if overflows != needs_gutter {
					ui.data_mut(|d| d.insert_temp(scroll_id, overflows));
					ui.ctx().request_repaint();
				}
				scroll.inner
			})
			.map(|inner| inner.inner);
		egui::InnerResponse::new(inner, response)
	}
}

pub fn scroll_gutter<R>(
	ui: &mut egui::Ui,
	id_salt: impl std::hash::Hash + std::fmt::Debug,
	gutter: f32,
	min_width: f32,
	layout: egui::Layout,
	add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
	let full_width = ui.available_width();
	let content_width = (full_width - gutter).max(min_width);
	let mut rect = ui.available_rect_before_wrap();
	rect.set_width(content_width);
	let mut child = ui.new_child(
		egui::UiBuilder::new()
			.id_salt(id_salt)
			.max_rect(rect)
			.layout(layout),
	);
	child.set_width(content_width);
	let inner = add(&mut child);
	ui.advance_cursor_after_rect(egui::Rect::from_min_size(
		rect.min,
		egui::vec2(full_width, child.min_rect().height()),
	));
	inner
}

/// Compact multi-select row with a leading image, two text lines and an outlined checkbox.
/// The entire row is one keyboard-accessible target; `leading` only paints inside its rect.
pub fn selection_row(
	ui: &mut egui::Ui,
	selected: bool,
	title: &str,
	detail: &str,
	leading: impl FnOnce(&mut egui::Ui, egui::Rect),
) -> egui::Response {
	let p = palette(ui);
	let (rect, response) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::click());
	response.widget_info(|| {
		egui::WidgetInfo::selected(
			egui::Role::CheckBox,
			ui.is_enabled(),
			selected,
			format!("{title}, {detail}"),
		)
	});
	if !ui.is_rect_visible(rect) {
		return response;
	}
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("sel-row-hot"),
		hot && !selected,
		motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let sel_t = ui.ctx().animate_bool_with_time(
		response.id.with("sel-row-on"),
		selected,
		motion_time(ui, 0.12),
	);
	let row_fill = Color32::TRANSPARENT
		.lerp_to_gamma(p.hover, hover_t)
		.lerp_to_gamma(p.selected, sel_t);
	if hover_t > 0.01 || sel_t > 0.01 {
		ui.painter().rect_filled(rect, 8, row_fill);
	}
	if response.has_focus() {
		paint_focus_ring(ui, rect, 10);
	}
	leading(
		ui,
		egui::Rect::from_center_size(
			egui::pos2(rect.left() + 26.0, rect.center().y),
			egui::Vec2::splat(32.0),
		),
	);
	let marker = egui::Rect::from_center_size(
		egui::pos2(rect.right() - 20.0, rect.center().y),
		egui::Vec2::splat(20.0),
	);
	ui.painter()
		.rect_filled(marker, 5, p.base.lerp_to_gamma(p.accent, sel_t));
	ui.painter().rect_stroke(
		marker,
		5,
		Stroke::new(1.5, p.muted.lerp_to_gamma(p.accent, sel_t)),
		egui::StrokeKind::Inside,
	);
	if sel_t > 0.05 {
		crate::icons::paint(
			ui.painter(),
			crate::icons::Icon::Check,
			marker.shrink(3.0),
			p.accent_text.gamma_multiply(sel_t),
		);
	}
	let left = rect.left() + 52.0;
	let right = marker.left() - 12.0;
	let text_width = (right - left).max(40.0);
	let title_color = if enabled { p.text_strong } else { p.muted };
	let mut title_job = egui::text::LayoutJob::simple_singleline(
		title.to_owned(),
		FontId::new(15.0, semibold_family(ui.ctx())),
		title_color,
	);
	title_job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
	let title = ui.painter().layout_job(title_job);
	let mut detail_job = egui::text::LayoutJob::simple_singleline(
		detail.to_owned(),
		FontId::proportional(12.0),
		p.muted,
	);
	detail_job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
	let detail = ui.painter().layout_job(detail_job);
	ui.painter()
		.galley(egui::pos2(left, rect.top() + 9.0), title, title_color);
	ui.painter()
		.galley(egui::pos2(left, rect.top() + 30.0), detail, p.muted);
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

/// Below this width a settings row puts its control under the text.
const NARROW_ROW: f32 = 440.0;

/// Settings row: title and optional detail on the left, `control` laid out right-to-left on
/// the right. Combo boxes, colour wells and buttons all sit on the same baseline this way.
pub fn row<R>(
	ui: &mut egui::Ui,
	title: &str,
	detail: Option<&str>,
	control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
	let title = crate::i18n::translate_if_key(title);
	let detail = detail.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	let width = ui.available_width();
	// Too narrow for text and control side by side: a pair of buttons would overlap the text.
	if width < NARROW_ROW {
		return ui
			.vertical(|ui| {
				ui.spacing_mut().item_spacing.y = 2.0;
				ui.add(egui::Label::new(medium(ui, &title, 15.0).color(p.text_strong)).wrap());
				if let Some(detail) = detail {
					ui.add(
						egui::Label::new(RichText::new(detail).size(13.0).color(p.muted)).wrap(),
					);
				}
				let control_top = ui.cursor().min.y + 6.0;
				let mut control_ui = ui.new_child(
					egui::UiBuilder::new()
						.max_rect(egui::Rect::from_min_size(
							egui::pos2(ui.cursor().min.x, control_top),
							egui::vec2(width, 0.0),
						))
						.layout(egui::Layout::right_to_left(egui::Align::Center)),
				);
				control_ui.spacing_mut().item_spacing.x = 12.0;
				let result = control(&mut control_ui);
				let control_rect = control_ui.min_rect();
				if control_rect.height() > 0.0 {
					let control_height =
						(control_rect.bottom() - control_top).max(control_rect.height());
					ui.allocate_space(egui::vec2(width, 6.0 + control_height));
				}
				result
			})
			.inner;
	}
	let gap = 12.0;
	let text_width = (width * 0.55).max(120.0);
	let control_width = (width - text_width - gap).max(0.0);
	let title_galley = ui.painter().layout(
		title.clone(),
		FontId::new(15.0, medium_family(ui.ctx())),
		p.text_strong,
		text_width,
	);
	let detail_galley = detail.as_ref().map(|text| {
		ui.painter().layout(
			text.clone(),
			FontId::proportional(13.0),
			p.muted,
			text_width,
		)
	});
	let text_height =
		title_galley.size().y + detail_galley.as_ref().map_or(0.0, |d| d.size().y + 2.0);
	let origin = ui.cursor().min;
	let mut control_ui = ui.new_child(
		egui::UiBuilder::new()
			.max_rect(egui::Rect::from_min_size(
				egui::pos2(origin.x + text_width + gap, origin.y),
				egui::vec2(control_width, text_height.max(1.0)),
			))
			.layout(egui::Layout::right_to_left(egui::Align::Center)),
	);
	control_ui.spacing_mut().item_spacing.x = 12.0;
	let result = control(&mut control_ui);
	let control_rect = control_ui.min_rect();
	let control_height = if control_rect.height() > 0.0 {
		(control_rect.bottom() - origin.y).max(control_rect.height())
	} else {
		0.0
	};
	let row_height = text_height.max(control_height);
	let text_top = origin.y + ((row_height - text_height) * 0.5).max(0.0);
	let mut text_ui = ui.new_child(
		egui::UiBuilder::new()
			.max_rect(egui::Rect::from_min_size(
				egui::pos2(origin.x, text_top),
				egui::vec2(text_width, row_height.max(1.0)),
			))
			.layout(egui::Layout::top_down(egui::Align::Min)),
	);
	text_ui.spacing_mut().item_spacing.y = 2.0;
	text_ui.add(egui::Label::new(medium(ui, &title, 15.0).color(p.text_strong)).wrap());
	if let Some(detail) = detail {
		text_ui.add(egui::Label::new(RichText::new(detail).size(13.0).color(p.muted)).wrap());
	}
	let final_height = row_height.max((text_ui.min_rect().bottom() - origin.y).max(0.0));
	ui.allocate_space(egui::vec2(width, final_height));
	result
}

/// Quiet inline action for secondary verbs such as "Reset" or "Try again": muted text that
/// brightens and underlines on hover instead of a full button.
pub fn text_action(ui: &mut egui::Ui, label: &str) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let p = palette(ui);
	let galley = ui.painter().layout_no_wrap(
		label.to_owned(),
		FontId::new(13.0, medium_family(ui.ctx())),
		p.muted,
	);
	let (rect, response) =
		ui.allocate_exact_size(galley.size() + egui::vec2(12.0, 12.0), egui::Sense::click());
	response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("txt-act-hot"),
		hot,
		motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let color = if !enabled {
		p.muted.gamma_multiply(0.5)
	} else {
		p.muted.lerp_to_gamma(p.text_strong, hover_t)
	};
	if response.has_focus() {
		paint_focus_ring(ui, rect, 8);
	}
	let painter = ui.painter();
	if hover_t > 0.01 {
		painter.rect_filled(rect, 6, p.hover.gamma_multiply(hover_t));
	}
	let pos = rect.center() - galley.size() * 0.5;
	painter.galley_with_override_text_color(pos, galley.clone(), color);
	if hover_t > 0.01 {
		painter.line_segment(
			[
				egui::pos2(pos.x, rect.bottom() - 5.0),
				egui::pos2(pos.x + galley.size().x, rect.bottom() - 5.0),
			],
			Stroke::new(1.0, color.gamma_multiply(hover_t)),
		);
	}
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

/// One choice in an exclusive group: the whole row toggles, with a radio marker at the left
/// and an optional explanation under the label.
pub fn radio_row(
	ui: &mut egui::Ui,
	selected: bool,
	label: &str,
	detail: Option<&str>,
) -> egui::Response {
	let label = crate::i18n::translate_if_key(label);
	let detail = detail.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	let width = ui.available_width();
	let text_width = (width - 44.0).max(80.0);
	let title = ui.painter().layout(
		label.to_owned(),
		FontId::new(15.0, medium_family(ui.ctx())),
		p.text_strong,
		text_width,
	);
	let detail = detail.map(|text| {
		ui.painter().layout(
			text.to_owned(),
			FontId::proportional(13.0),
			p.muted,
			text_width,
		)
	});
	let text_height = title.size().y + detail.as_ref().map_or(0.0, |d| d.size().y + 2.0);
	let (rect, response) = ui.allocate_exact_size(
		egui::vec2(width, text_height.max(20.0) + 10.0),
		egui::Sense::click(),
	);
	response.widget_info(|| {
		egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, &label)
	});
	let enabled = ui.is_enabled();
	let hot = enabled && (response.hovered() || response.has_focus());
	let hover_t = ui.ctx().animate_bool_with_time(
		response.id.with("radio-hot"),
		hot,
		motion_time(ui, if hot { 0.06 } else { 0.11 }),
	);
	let sel_t = ui.ctx().animate_bool_with_time_and_easing(
		response.id.with("radio-sel"),
		selected,
		motion_time(ui, 0.12),
		egui::emath::easing::cubic_out,
	);
	let pill_rect = rect.expand2(egui::vec2(8.0, 0.0));
	if response.has_focus() {
		paint_focus_ring(ui, pill_rect, 10);
	}
	let painter = ui.painter();
	if hover_t > 0.01 {
		painter.rect_filled(pill_rect, 8, p.hover.gamma_multiply(hover_t));
	}
	let marker = egui::pos2(rect.left() + 10.0, rect.center().y);
	let ring = p
		.muted
		.lerp_to_gamma(p.text, hover_t)
		.lerp_to_gamma(p.accent, sel_t);
	let alpha = if enabled { 1.0 } else { 0.4 };
	painter.circle_stroke(marker, 9.0, Stroke::new(2.0, ring.gamma_multiply(alpha)));
	let dot_r = 4.5 * sel_t;
	if dot_r > 0.25 {
		painter.circle_filled(marker, dot_r, ring.gamma_multiply(alpha));
	}
	let text_color = if enabled {
		p.text_strong
	} else {
		p.text_strong.gamma_multiply(0.5)
	};
	let mut y = rect.center().y - text_height * 0.5;
	painter.galley(egui::pos2(rect.left() + 32.0, y), title.clone(), text_color);
	y += title.size().y + 2.0;
	if let Some(detail) = detail {
		painter.galley(egui::pos2(rect.left() + 32.0, y), detail, p.muted);
	}
	if enabled {
		response.on_hover_cursor(egui::CursorIcon::PointingHand)
	} else {
		response
	}
}

/// Continuous value with a thin track, accent fill and a round grab. Dragging anywhere on the
/// track moves the value; arrow keys nudge it while focused. Click the value to type an exact
/// number, committed on Enter or focus loss so intermediate digits do not change settings.
pub fn slider<T: egui::emath::Numeric>(
	ui: &mut egui::Ui,
	value: &mut T,
	range: std::ops::RangeInclusive<T>,
	suffix: &str,
) -> egui::Response {
	let p = palette(ui);
	let (min, max) = (range.start().to_f64(), range.end().to_f64());
	let span = (max - min).max(f64::EPSILON);
	let width = ui.available_width();
	let readout_width = 64.0;
	let (id, rect) = ui.allocate_space(egui::vec2(width, 28.0));
	let mut response = ui.interact(
		rect.with_max_x(rect.right() - readout_width),
		id,
		egui::Sense::click_and_drag(),
	);
	let track = egui::Rect::from_min_max(
		egui::pos2(rect.left() + 9.0, rect.center().y - 3.0),
		egui::pos2(rect.right() - readout_width - 9.0, rect.center().y + 3.0),
	);
	let enabled = ui.is_enabled();
	let mut current = value.to_f64();
	if enabled {
		if (response.dragged() || response.clicked() || response.drag_started())
			&& let Some(pointer) = response.interact_pointer_pos()
		{
			let t = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
			current = min + t * span;
		}
		if response.has_focus() {
			let step = if T::INTEGRAL { 1.0 } else { span / 100.0 };
			let mut delta = 0.0;
			ui.input(|input| {
				if input.key_pressed(egui::Key::ArrowLeft)
					|| input.key_pressed(egui::Key::ArrowDown)
				{
					delta -= step;
				}
				if input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowUp)
				{
					delta += step;
				}
			});
			current += delta;
		}
	}
	if T::INTEGRAL {
		current = current.round();
	}
	current = current.clamp(min, max);
	if current != value.to_f64() {
		*value = T::from_f64(current);
		response.mark_changed();
	}
	let readout = if T::INTEGRAL {
		format!("{}{suffix}", current as i64)
	} else {
		format!("{current:.1}{suffix}")
	};
	response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), current, readout.clone()));
	let t = ((current - min) / span) as f32;
	let knob = egui::pos2(track.left() + track.width() * t, track.center().y);
	let hot = enabled && (response.hovered() || response.dragged() || response.has_focus());
	let alpha = if enabled { 1.0 } else { 0.4 };
	let painter = ui.painter();
	painter.rect_filled(track, 3, p.border.gamma_multiply(alpha));
	painter.rect_filled(
		track.with_max_x(knob.x.max(track.left())),
		3,
		p.accent.gamma_multiply(alpha),
	);
	if hot {
		painter.circle_filled(knob, 13.0, p.accent.gamma_multiply(0.18));
	}
	painter.circle(
		knob,
		if response.dragged() { 9.0 } else { 8.0 },
		Color32::WHITE.gamma_multiply(alpha),
		Stroke::new(
			1.0,
			Color32::from_black_alpha(if enabled { 40 } else { 15 }),
		),
	);
	let pill = egui::Rect::from_center_size(
		egui::pos2(rect.right() - readout_width * 0.5, track.center().y),
		egui::vec2(readout_width, 20.0),
	);
	let fmt_suffix = suffix.to_string();
	let parse_suffix = fmt_suffix.clone();
	let editor = in_rect_builder(
		ui,
		egui::UiBuilder::new().max_rect(pill).layout(
			egui::Layout::top_down(egui::Align::Max)
				.with_main_justify(true)
				.with_cross_justify(true),
		),
		|ui| {
			ui.spacing_mut().interact_size.y = 20.0;
			ui.spacing_mut().button_padding.y = 0.0;
			ui.spacing_mut().button_padding.x = 4.0;
			ui.add(
				egui::DragValue::new(value)
					.clip_text(true)
					.range(range)
					.speed(if T::INTEGRAL { 1.0 } else { span / 100.0 })
					.fixed_decimals(if T::INTEGRAL { 0 } else { 1 })
					.custom_formatter(move |n, _| {
						if T::INTEGRAL {
							format!("{}{fmt_suffix}", n.round() as i64)
						} else {
							format!("{n:.1}{fmt_suffix}")
						}
					})
					.custom_parser(move |text| {
						let trimmed = text.trim().trim_end_matches(&parse_suffix).trim();
						trimmed.parse::<f64>().ok()
					})
					.update_while_editing(false),
			)
		},
	);
	if enabled && (response.hovered() || response.dragged()) {
		ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
	}
	response | editor
}

/// Offline pointer/keyboard check for the shared settings control.
#[cfg(debug_assertions)]
#[cfg_attr(test, test)]
pub fn debug_slider_check() {
	let ctx = egui::Context::default();
	apply(&ctx);
	let mut value = 94u16;
	let mut frame = |events| {
		let mut rect = egui::Rect::NOTHING;
		let mut changed = false;
		ctx.run_ui(
			egui::RawInput {
				screen_rect: Some(egui::Rect::from_min_size(
					egui::Pos2::ZERO,
					egui::vec2(500.0, 100.0),
				)),
				events,
				..Default::default()
			},
			|ui| {
				let response = slider(ui, &mut value, 80..=150, "%");
				rect = response.rect;
				changed = response.changed();
			},
		)
		.drop_without_applying_deltas();
		(value, changed, rect)
	};
	frame(vec![]);
	let (_, _, rect) = frame(vec![]);
	let pointer = |pos, pressed| {
		vec![
			egui::Event::PointerMoved(pos),
			egui::Event::PointerButton {
				pos,
				button: egui::PointerButton::Primary,
				pressed,
				modifiers: egui::Modifiers::NONE,
			},
		]
	};
	let edit = rect.right_center() - egui::vec2(32.0, 0.0);
	for input in ["110", "999", "invalid"] {
		let before = frame(vec![]).0;
		frame(pointer(edit, true));
		assert_eq!(
			frame(pointer(edit, false)).0,
			before,
			"clicking the value must not move the track"
		);
		frame(vec![]);
		assert_eq!(
			frame(vec![egui::Event::Text(input.into())]).0,
			before,
			"typing must wait for commit"
		);
		let (value, changed, _) = frame(vec![egui::Event::Key {
			key: egui::Key::Enter,
			physical_key: None,
			pressed: true,
			repeat: false,
			modifiers: egui::Modifiers::NONE,
		}]);
		assert_eq!(
			value,
			match input {
				"110" => 110,
				"999" => 150,
				_ => before,
			}
		);
		assert_eq!(changed, value != before);
		frame(vec![]);
	}
	let left = rect.left_center() + egui::vec2(9.0, 0.0);
	frame(pointer(left, true));
	assert_eq!(frame(pointer(left, false)).0, 80, "track clicks still work");
	println!(
		"Settings slider debug check passed: click to edit, deferred commit, range bounds, invalid input, and track clicks."
	);
}

/// Titled [`slider`] with an optional explanation, for settings pages.
pub fn slider_row<T: egui::emath::Numeric>(
	ui: &mut egui::Ui,
	title: &str,
	detail: Option<&str>,
	value: &mut T,
	range: std::ops::RangeInclusive<T>,
	suffix: &str,
) -> egui::Response {
	let title = crate::i18n::translate_if_key(title);
	let detail = detail.map(crate::i18n::translate_if_key);
	let p = palette(ui);
	ui.scope(|ui| {
		ui.spacing_mut().item_spacing.y = 4.0;
		ui.add(egui::Label::new(medium(ui, &title, 15.0).color(p.text_strong)).wrap());
		if let Some(detail) = detail {
			ui.add(egui::Label::new(RichText::new(detail).size(13.0).color(p.muted)).wrap());
		}
		slider(ui, value, range, suffix)
	})
	.inner
}

/// Hairline between rows inside a [`card`], with the card's vertical rhythm.
pub fn card_divider(ui: &mut egui::Ui) {
	let (rect, _) =
		ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), egui::Sense::hover());
	ui.painter()
		.hline(rect.x_range(), rect.center().y, hairline(ui));
}

/// Card body with a group title above it, the way every settings page introduces a group.
pub fn group<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
	let title = crate::i18n::translate_if_key(title);
	let p = palette(ui);
	ui.add_space(4.0);
	ui.vertical(|ui| {
		ui.spacing_mut().item_spacing.y = 6.0;
		ui.label(eyebrow(ui, title, p.muted));
		card(ui, add)
	})
	.inner
}

/// Syntax colours for fenced code blocks: one dark and one light set, tuned to stay legible
/// on the `raised` surface every preset uses as its code background.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CodeColors {
	pub keyword: Color32,
	pub type_name: Color32,
	pub function: Color32,
	pub string: Color32,
	pub comment: Color32,
	pub number: Color32,
	pub constant: Color32,
	pub attribute: Color32,
	pub tag: Color32,
	pub punctuation: Color32,
	pub added: Color32,
	pub removed: Color32,
}
impl CodeColors {
	pub fn color(&self, token: crate::highlight::Token, plain: Color32) -> Color32 {
		use crate::highlight::Token;
		match token {
			Token::Plain => plain,
			Token::Keyword => self.keyword,
			Token::Type => self.type_name,
			Token::Function => self.function,
			Token::String => self.string,
			Token::Comment => self.comment,
			Token::Number => self.number,
			Token::Constant => self.constant,
			Token::Attribute => self.attribute,
			Token::Tag => self.tag,
			Token::Punctuation => self.punctuation,
			Token::Added => self.added,
			Token::Removed => self.removed,
		}
	}
}
pub fn code_colors(ui: &egui::Ui) -> CodeColors {
	code_colors_for(variant(), ui.visuals().dark_mode, palette(ui))
}

fn code_colors_for(variant: Variant, dark_mode: bool, p: Palette) -> CodeColors {
	if effective_dark_for(variant, dark_mode) {
		CodeColors {
			keyword: rgb(0xc792ea),
			type_name: rgb(0xffcb6b),
			function: rgb(0x82aaff),
			string: rgb(0xa5d97a),
			comment: p.muted,
			number: rgb(0xf78c6c),
			constant: rgb(0xf07178),
			attribute: rgb(0x89ddff),
			tag: rgb(0xf07178),
			punctuation: mix(p.text, p.muted, 0.5),
			added: p.positive,
			removed: p.danger,
		}
	} else {
		CodeColors {
			keyword: rgb(0x7c3aed),
			type_name: rgb(0xb45309),
			function: rgb(0x1d4ed8),
			string: rgb(0x15803d),
			comment: p.muted,
			number: rgb(0xc2410c),
			constant: rgb(0xbe185d),
			attribute: rgb(0x0e7490),
			tag: rgb(0xbe123c),
			punctuation: mix(p.text, p.muted, 0.5),
			added: p.positive,
			removed: p.danger,
		}
	}
}

/// Linear blend of two colours in premultiplied space; `t` = 0 keeps `a`, 1 gives `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
	let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
	Color32::from_rgba_premultiplied(
		lerp(a.r(), b.r()),
		lerp(a.g(), b.g()),
		lerp(a.b(), b.b()),
		lerp(a.a(), b.a()),
	)
}

#[cfg(test)]
mod sign_in_widget_tests {
	use super::*;
	#[test]
	fn custom_themes_follow_the_resolved_system_appearance() {
		let mut theme = extensions::Theme::default();
		theme.light.colors.insert("chat".into(), "#fafaf0".into());
		theme.dark.colors.insert("chat".into(), "#101820".into());
		set_extension_theme(Some(&theme));
		let ctx = egui::Context::default();
		apply(&ctx);
		ctx.set_theme(egui::ThemePreference::System);
		for (detected, chat) in [
			(egui::Theme::Light, rgb(0xfafaf0)),
			(egui::Theme::Dark, rgb(0x101820)),
		] {
			// Wayland and X11 report no system theme; the desktop's detected preference lands here.
			ctx.options_mut(|options| options.fallback_theme = detected);
			ctx.run_ui(egui::RawInput::default(), |ui| {
				assert_eq!(ui.ctx().theme(), detected);
				assert_eq!(palette(ui).chat, chat);
			})
			.drop_without_applying_deltas();
		}
		set_extension_theme(None);
	}

	#[test]
	fn concentric_radius_and_pill_item_corners_match_outer_and_inner_edges() {
		assert_eq!(concentric_radius(16, 4), 12);
		assert_eq!(concentric_radius(11, 3), 8);
		assert_eq!(concentric_radius(2, 6), 0);
		assert_eq!(
			pill_item_corners(16, 4, 8, true, false),
			egui::CornerRadius {
				nw: 12,
				sw: 12,
				ne: 8,
				se: 8,
			}
		);
		assert_eq!(
			pill_item_corners(16, 4, 8, false, false),
			egui::CornerRadius::same(8)
		);
		assert_eq!(
			pill_item_corners(16, 4, 6, false, true),
			egui::CornerRadius {
				nw: 6,
				sw: 6,
				ne: 12,
				se: 12,
			}
		);
		assert_eq!(
			pill_item_corners(16, 4, 8, true, true),
			egui::CornerRadius::same(12)
		);
	}

	#[test]
	fn centered_text_origin_centers_ink_bounds_for_descenders() {
		let ctx = egui::Context::default();
		let rect = egui::Rect::from_min_size(egui::pos2(20.0, 40.0), egui::vec2(44.0, 44.0));
		ctx.run_ui(egui::RawInput::default(), |ui| {
			let ps = ui.painter().layout_no_wrap(
				"ps".to_owned(),
				FontId::proportional(16.0),
				Color32::WHITE,
			);
			let origin = centered_text_origin(rect, &ps);
			let bounds = if ps.mesh_bounds.is_positive() {
				ps.mesh_bounds
			} else {
				ps.rect
			};
			assert!(((origin.x + bounds.center().x) - rect.center().x).abs() < 0.01);
			let baseline = ps
				.rows
				.first()
				.and_then(|placed| placed.row.glyphs.first().map(|g| placed.pos.y + g.pos.y))
				.expect("baseline glyph");
			assert!(bounds.max.y > baseline, "expected descender below baseline");
			let optical_bottom = baseline + (bounds.max.y - baseline) * 0.25;
			let expected_center_y = 0.5 * (bounds.min.y + optical_bottom);
			assert!(((origin.y + expected_center_y) - rect.center().y).abs() < 0.01);
			assert!(
				origin.y > rect.center().y - bounds.center().y,
				"descender weighting should place ps lower than raw mesh center"
			);
			assert!(
				origin.y < rect.center().y - ps.rect.center().y,
				"descender weighting should still sit higher than full line-box center"
			);

			let caps = ui.painter().layout_no_wrap(
				"AB".to_owned(),
				FontId::proportional(16.0),
				Color32::WHITE,
			);
			let caps_origin = centered_text_origin(rect, &caps);
			let caps_bounds = caps.mesh_bounds;
			let painted_center = caps_origin + caps_bounds.center().to_vec2();
			assert!((painted_center.x - rect.center().x).abs() < 0.01);
			assert!((painted_center.y - rect.center().y).abs() < 0.01);
		})
		.drop_without_applying_deltas();
	}

	#[test]
	fn in_rect_preserves_parent_cursor_after_slot_allocation() {
		let ctx = egui::Context::default();
		ctx.run_ui(egui::RawInput::default(), |ui| {
			ui.spacing_mut().item_spacing.y = 6.0;
			let (first_rect, _) =
				ui.allocate_exact_size(egui::vec2(200.0, 60.0), egui::Sense::hover());
			let inner = egui::Rect::from_min_size(first_rect.min, egui::vec2(180.0, 20.0));
			in_rect(ui, inner, |ui| {
				ui.allocate_exact_size(egui::vec2(120.0, 16.0), egui::Sense::hover());
			});
			let (next_rect, _) =
				ui.allocate_exact_size(egui::vec2(200.0, 40.0), egui::Sense::hover());
			assert!(
				next_rect.top() >= first_rect.bottom(),
				"cursor rewound: next top {} < first bottom {}",
				next_rect.top(),
				first_rect.bottom()
			);
		})
		.drop_without_applying_deltas();
	}

	#[test]
	fn settings_row_and_card_divider_stay_vertically_centered_and_symmetrical() {
		fn collect_shapes(
			shape: &egui::epaint::Shape,
			texts: &mut Vec<(String, egui::Rect)>,
			rects: &mut Vec<egui::Rect>,
			hlines: &mut Vec<f32>,
		) {
			match shape {
				egui::epaint::Shape::Vec(items) => {
					for item in items {
						collect_shapes(item, texts, rects, hlines);
					}
				}
				egui::epaint::Shape::Text(text) => {
					let min = text.pos;
					let rect = egui::Rect::from_min_size(min, text.galley.size());
					texts.push((text.galley.text().to_owned(), rect));
				}
				egui::epaint::Shape::Rect(rect) => {
					rects.push(rect.rect);
				}
				egui::epaint::Shape::LineSegment { points, .. }
					if (points[0].y - points[1].y).abs() < 0.5
						&& (points[1].x - points[0].x).abs() > 100.0 =>
				{
					hlines.push(points[0].y);
				}
				_ => {}
			}
		}

		let ctx = egui::Context::default();
		apply(&ctx);

		let mut two_line_card = egui::Rect::NOTHING;
		let mut two_line_control = egui::Rect::NOTHING;
		let mut tall_card = egui::Rect::NOTHING;
		let mut tall_control = egui::Rect::NOTHING;
		let mut empty_card = egui::Rect::NOTHING;
		let mut empty_row_height = 0.0;
		let mut slider_val = 50u8;
		let mut sw1_enabled = true;
		let mut sw2_enabled = false;
		let mut card_spacing_after_slider = 0.0;
		let mut sw1_rect = egui::Rect::NOTHING;
		let mut sw2_rect = egui::Rect::NOTHING;
		let mut slider_bottom = 0.0;
		let mut interact_y = 0.0;

		let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
			egui::CentralPanel::default().show(ui, |ui| {
				ui.set_width(640.0);
				ui.spacing_mut().item_spacing.y = 12.0;
				interact_y = ui.spacing().interact_size.y;

				two_line_card = ui
					.scope(|ui| {
						card(ui, |ui| {
							row(ui, "Two Line Title", Some("Two Line Detail"), |ui| {
								two_line_control = text_action(ui, "Reset").rect;
							});
						});
					})
					.response
					.rect;

				tall_card = ui
					.scope(|ui| {
						card(ui, |ui| {
							row(ui, "Single Line Row", None, |ui| {
								tall_control = button(ui, "Action", ButtonKind::Outline).rect;
							});
						});
					})
					.response
					.rect;

				empty_card = ui
					.scope(|ui| {
						card(ui, |ui| {
							let top = ui.cursor().min.y;
							row(ui, "Empty Control Row", None, |_ui| {});
							empty_row_height = ui.min_rect().bottom() - top;
						});
					})
					.response
					.rect;

				card(ui, |ui| {
					slider_bottom =
						slider_row(ui, "Slider Label", None, &mut slider_val, 0..=100, "%")
							.rect
							.bottom();
					card_spacing_after_slider = ui.spacing().item_spacing.y;
					card_divider(ui);
					sw1_rect = switch(
						ui,
						"Switch One",
						Some("Switch One Detail"),
						&mut sw1_enabled,
					)
					.rect;
					card_divider(ui);
					sw2_rect = switch(
						ui,
						"Switch Two",
						Some("Switch Two Detail"),
						&mut sw2_enabled,
					)
					.rect;
				});
			});
		});
		let mut texts = Vec::new();
		let mut rects = Vec::new();
		let mut hlines = Vec::new();
		for clipped in &output.shapes {
			collect_shapes(&clipped.shape, &mut texts, &mut rects, &mut hlines);
		}
		output.textures_delta.clear();

		let text_rect = |needle: &str| -> egui::Rect {
			texts
				.iter()
				.find(|(s, _)| s == needle)
				.unwrap_or_else(|| panic!("missing painted text {needle:?} in {texts:?}"))
				.1
		};

		let t2 = text_rect("Two Line Title");
		let d2 = text_rect("Two Line Detail");
		let top_margin_2 = t2.top() - two_line_card.top();
		let bot_margin_2 = two_line_card.bottom() - d2.bottom();
		assert!(
			(top_margin_2 - bot_margin_2).abs() <= 1.0,
			"two-line card margins differ: top={top_margin_2}, bottom={bot_margin_2}"
		);
		assert!(
			(two_line_control.center().y - two_line_card.center().y).abs() <= 1.5,
			"two-line control not vertically centered: control={}, card={}",
			two_line_control.center().y,
			two_line_card.center().y
		);

		let t_tall = text_rect("Single Line Row");
		let top_margin_tall = tall_control.top() - tall_card.top();
		let bot_margin_tall = tall_card.bottom() - tall_control.bottom();
		assert!(
			(top_margin_tall - bot_margin_tall).abs() <= 1.0,
			"tall-control card margins differ: top={top_margin_tall}, bottom={bot_margin_tall}"
		);
		assert!(
			(t_tall.center().y - tall_control.center().y).abs() <= 1.5,
			"single-line title not centered against button: title={}, button={}",
			t_tall.center().y,
			tall_control.center().y
		);

		let t_empty = text_rect("Empty Control Row");
		assert!(
			empty_row_height < interact_y - 4.0,
			"empty control row inflated height {empty_row_height} near interact_y {interact_y}"
		);
		let top_margin_empty = t_empty.top() - empty_card.top();
		let bot_margin_empty = empty_card.bottom() - t_empty.bottom();
		assert!(
			(top_margin_empty - bot_margin_empty).abs() <= 1.0,
			"empty-control card margins differ: top={top_margin_empty}, bottom={bot_margin_empty}"
		);

		assert!(
			(card_spacing_after_slider - 8.0).abs() < 0.01,
			"slider_row leaked item_spacing.y={card_spacing_after_slider}"
		);
		let div_after_slider = *hlines
			.iter()
			.find(|&&y| y > slider_bottom && y < sw1_rect.top())
			.expect("divider hairline after slider_row");
		assert!(
			((div_after_slider - slider_bottom) - (sw1_rect.top() - div_after_slider)).abs() <= 1.0,
			"post-slider divider asymmetrical: above={}, below={}",
			div_after_slider - slider_bottom,
			sw1_rect.top() - div_after_slider
		);
		let div_between_switches = *hlines
			.iter()
			.find(|&&y| y > sw1_rect.bottom() && y < sw2_rect.top())
			.expect("divider hairline between switches");
		let gap_above = div_between_switches - sw1_rect.bottom();
		let gap_below = sw2_rect.top() - div_between_switches;
		assert!(
			(gap_above - gap_below).abs() <= 1.0,
			"card_divider not centered between switches: above={gap_above}, below={gap_below}"
		);
		let pill = rects
			.iter()
			.find(|r| {
				(r.width() - 40.0).abs() < 0.5
					&& (r.height() - 24.0).abs() < 0.5
					&& sw1_rect.contains(r.center())
			})
			.expect("switch 1 pill rect");
		assert!(
			(pill.center().y - sw1_rect.center().y).abs() <= 0.5,
			"switch pill not centered in row: pill={}, row={}",
			pill.center().y,
			sw1_rect.center().y
		);
	}

	#[test]
	fn resize_handles_clear_windows_caption_area_when_enabled() {
		let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
		let caption = egui::Rect::from_min_max(
			egui::pos2(rect.right() - WINDOWS_CAPTION_WIDTH, rect.top()),
			egui::pos2(rect.right(), rect.top() + WINDOW_CAPTION_HEIGHT),
		);
		let with_windows = resize_handles(rect, true);
		for (handle, dir, _) in with_windows {
			match dir {
				egui::ResizeDirection::NorthEast => assert!(!handle.is_positive()),
				egui::ResizeDirection::North | egui::ResizeDirection::East => {
					assert!(handle.is_positive());
					assert!(
						!handle.intersect(caption).is_positive(),
						"{dir:?} overlapped Windows caption area: {handle:?}"
					);
				}
				_ => {}
			}
		}
		let with_traffic_lights = resize_handles(rect, false);
		let (_, ne) = (
			with_traffic_lights[7].0,
			with_traffic_lights
				.iter()
				.find(|(_, dir, _)| *dir == egui::ResizeDirection::NorthEast)
				.unwrap()
				.0,
		);
		assert!(ne.is_positive());
		assert!(ne.contains(egui::pos2(rect.right() - 1.0, rect.top() + 1.0)));
	}

	#[test]
	fn reduced_motion_disables_animation_time_and_snaps_transitions() {
		let ctx = egui::Context::default();
		set_reduced_motion(&ctx, true);
		apply(&ctx);
		assert_eq!(ctx.style_of(egui::Theme::Dark).animation_time, 0.0);
		assert_eq!(ctx.style_of(egui::Theme::Light).animation_time, 0.0);
		let output = ctx.run_ui(
			egui::RawInput {
				time: Some(1.0),
				..Default::default()
			},
			|ui| {
				let id = egui::Id::unique("reduced-motion-test");
				assert_eq!(popout_entrance(ui.ctx(), id), (1.0, 0.0));
				assert_eq!(
					animate_drawer_width(ui.ctx(), id, true, 320.0),
					(320.0, 1.0)
				);
				assert_eq!(animate_drawer_width(ui.ctx(), id, false, 320.0), (0.0, 0.0));
			},
		);
		output.drop_without_applying_deltas();
	}

	#[test]
	fn popout_entrance_ramps_over_110ms_and_resets_after_closing() {
		let ctx = egui::Context::default();
		let id = egui::Id::unique("popout-ramp-test");
		let run_at = |time: f64, sample: bool| -> Option<(f32, f32)> {
			let mut out = None;
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					..Default::default()
				},
				|ui| {
					if sample {
						out = Some(popout_entrance(ui.ctx(), id));
					}
				},
			);
			output.drop_without_applying_deltas();
			out
		};
		assert_eq!(run_at(0.0, true), Some((1.0, 0.0)));
		run_at(0.5, false);
		let (op0, off0) = run_at(1.0, true).unwrap();
		assert!(op0.abs() < 0.001 && (off0 - 4.0).abs() < 0.01);
		let (op_mid, off_mid) = run_at(1.055, true).unwrap();
		assert!(op_mid > 0.5 && op_mid < 1.0 && off_mid > 0.0 && off_mid < 4.0);
		let (op_end, off_end) = run_at(1.12, true).unwrap();
		assert!((op_end - 1.0).abs() < 0.001 && off_end.abs() < 0.001);
		run_at(1.5, false);
		let (reopened_op, reopened_off) = run_at(2.0, true).unwrap();
		assert!(reopened_op.abs() < 0.001 && (reopened_off - 4.0).abs() < 0.01);
	}

	#[test]
	fn modal_motion_ramps_over_180ms_and_snaps_under_reduced_motion() {
		let ctx = egui::Context::default();
		let id = egui::Id::unique("modal-motion-test");
		let run_at = |ctx: &egui::Context, time: f64, sample: bool| -> (ModalMotion, bool) {
			let mut out = ModalMotion {
				eased: 1.0,
				opacity: 1.0,
			};
			let output = ctx.run_ui(
				egui::RawInput {
					time: Some(time),
					..Default::default()
				},
				|ui| {
					if sample {
						out = modal_motion(ui.ctx(), id);
					}
				},
			);
			let repainted = output
				.viewport_output
				.values()
				.any(|v| v.repaint_delay.is_zero());
			output.drop_without_applying_deltas();
			(out, repainted)
		};
		for t in [0.1, 0.2, 0.3] {
			run_at(&ctx, t, false);
		}
		let (start, repainted) = run_at(&ctx, 1.0, true);
		assert!(start.is_active());
		assert!(start.eased.abs() < 0.001 && (start.opacity - 0.25).abs() < 0.001);
		assert!(repainted);

		let (mid, repainted_mid) = run_at(&ctx, 1.09, true);
		assert!(mid.is_active() && mid.eased > 0.7 && mid.eased < 1.0);
		assert!(repainted_mid);

		let (done, _) = run_at(&ctx, 1.2, true);
		let (_, repainted_settled) = run_at(&ctx, 1.22, true);
		assert!(!done.is_active() && (done.eased - 1.0).abs() < 0.001);
		assert!(!repainted_settled);

		let reduced_ctx = egui::Context::default();
		set_reduced_motion(&reduced_ctx, true);
		for t in [0.1, 0.2, 0.3] {
			run_at(&reduced_ctx, t, false);
		}
		let (snapped, repainted_reduced) = run_at(&reduced_ctx, 2.0, true);
		assert!(!snapped.is_active());
		assert_eq!(snapped.opacity, 1.0);
		assert!(!repainted_reduced);
	}

	#[test]
	fn code_colors_respect_effective_polarity() {
		let light_p = builtin_colors(true, Variant::Frost);
		let light_code = code_colors_for(Variant::Frost, true, light_p);
		assert!(contrast(light_code.keyword, light_p.raised) >= 4.5);

		let dark_p = builtin_colors(false, Variant::Eclipse);
		let dark_code = code_colors_for(Variant::Eclipse, false, dark_p);
		assert!(contrast(dark_code.keyword, dark_p.raised) >= 4.5);
	}

	#[test]
	fn copy_text_queues_clipboard_and_drains_feedback_once() {
		let ctx = egui::Context::default();
		let output = ctx.run_ui(egui::RawInput::default(), |ui| {
			copy_text(ui.ctx(), "copied-value", "Copied value");
		});
		let copied = output.platform_output.commands.iter().any(
			|cmd| matches!(cmd, egui::OutputCommand::CopyText(text) if text == "copied-value"),
		);
		output.drop_without_applying_deltas();
		assert!(copied);
		assert_eq!(take_copy_feedback(&ctx).as_deref(), Some("Copied value"));
		assert_eq!(take_copy_feedback(&ctx), None);
	}
}
