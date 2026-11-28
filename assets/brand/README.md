# Rustcord brand assets

Rustcord's own application mark: interlocking rust-orange and steel ribbons forming a linked
conversation emblem. These files are Rustcord design assets, not Apple, Discord or any other
vendor's branding, and no third-party font is embedded in them.

- `rustcord.svg` — full-colour gradient mark on its graphite plate; the master vector source.
- `rustcord-flat.svg` — flat (non-gradient) variant for small or low-colour contexts.
- `rustcord-mark.svg` — solid white silhouette, view box trimmed to the mark's bounding box.
  `tools/generate-icons.py` rasterizes this one into the shared icon atlas as `rustcord-mark`,
  which the interface tints at draw time.
- `rustcord-1024.png` — 1024×1024 sRGB RGBA preview render of the full-colour mark.
- `rustcord-tray.png` — 72×72 black-on-transparent render of `rustcord-mark.svg`, embedded by
  `crates/platform` as the macOS menu bar template image; macOS tints it per appearance, so only
  its alpha is used. Regenerate with:

  ```sh
  sed 's/fill="#FFFFFF"/fill="#000"/g' assets/brand/rustcord-mark.svg |
    rsvg-convert -w 72 -h 72 -o assets/brand/rustcord-tray.png
  ```

The packaged platform icons built from the same artwork live in `packaging/` (`macos/Rustcord.icns`,
`windows/Rustcord.ico`, `windows/rustcord.png`, `linux/hicolor/*`).

Brand palette: `#171A22` graphite plate (with `#1F242D` / `#101319` shading in flat renders), `#FF7845` → `#F36030` → `#D84923` rust-orange ribbon, and `#C6D0DA` → `#8895A5` steel link.
The default UI accent (`design::DEFAULT_PRIMARY_RGB`, `#1a72e8`) is tuned separately so white text on it keeps a 4.5:1 contrast ratio.
