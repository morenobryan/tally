# Tally icon appearances — design

Date: 2026-12-02
Status: proposed — awaiting approval.

## Intent

Tally's icon is a single flat `Tally.icns`: four cream tally strokes crossed by a
sage slash on a graphite squircle. macOS 26 and 27 can show an app icon in
Light, Dark, Tinted, and Clear appearances, but `.icns` carries no appearance
variants. The app therefore looks the same in every mode and cannot follow the
system tint.

This adds an appearance-aware Icon Composer package for the stable and dev
icons, compiled into the app at package time, while keeping the existing mark.

## Goals

- Keep the four-stroke tally mark and its sage slash, unchanged in geometry.
- Provide a designed Light, Dark, and Tinted rendition; let macOS derive Clear.
- Ship both `Tally` and `Tally Dev` icons with the same treatment.
- Keep the macOS 13 floor: older systems still get a static `.icns` fallback.
- No new dependencies. Packaging stays in `scripts/package.sh`.

## Non-goals

- A new logo, wordmark, or mark geometry.
- Animation, iOS, iPadOS, or watchOS icon sets.
- Changing the in-app Paper & Ink palette, or recolouring the app.
- Replacing the current ad-hoc signing or notarisation flow.

## Approaches considered

1. **Layered `.icon` package (chosen).** One Icon Composer document per variant,
   compiled with `actool` into `Assets.car` plus a fallback `.icns`. This is the
   only route that gives the real system Light/Dark/Tinted/Clear treatment with
   Liquid Glass lighting and user tinting.
2. **Three flat PNGs in an asset catalog.** A `Contents.json` app icon set with
   `dark` and `tinted` appearances can also compile through `actool`, but it
   produces flat images with no layered glass and duplicates artwork per mode.
   It is the fallback if Icon Composer's package format fights the build.
3. **Keep `.icns` only.** No appearance support at all. Rejected: that is the
   problem being solved.

## Design

Canvas is 1024 × 1024. The system supplies the rounded enclosure, so the
background layer is full-bleed with no baked-in corner radius. The mark keeps
its current geometry: four vertical strokes at x = 372, 466, 560, 654, and the
slash from (316, 424) to (712, 620); stroke width 54, round caps.

| Rendition | Background | Strokes | Slash |
| --- | --- | --- | --- |
| Default (Light) | paper gradient `#FDFAF4` → `#F5EEE2` (52%) → `#E7DCC9` | ink `#1F2426` | sage `#6F8A68` |
| Dark | graphite gradient `#2A3D4A` → `#16232C` (50%) → `#0A1015` | cream `#F3EDE2` | sage `#BBD4B4` |
| Tinted | neutral `#CCCCCC`, system-tinted | white `#FFFFFF` | white `#FFFFFF` |
| Clear | derived by macOS from the layers | — | — |

The background is a full-canvas SVG layer with a three-stop vertical
gradient, so the top reads as a smooth falloff into the paper or graphite
rather than a flat fill. It sits behind the mark. A separate white sheen
overlay was tried and rejected: it washed out the dark rendition. The light
and dark backgrounds swap with `hidden-specializations`; the tinted rendition
hides both and uses the neutral fill so the system can apply the user's tint.

The Tinted rendition is deliberately monochrome: the system paints the user's
tint over the neutral background, and the mark stays white for contrast. The
clear appearance is left to the system rather than hand-authored.

**Dev icon.** Same layout and layers, with the sage slash replaced by amber
`#E8A33D` and the existing amber corner band (path `M924 100 L924 300 L724 100
Z`) retained in Default and Dark. The band is hidden in Tinted; the slash stays
white so the mark survives tinting. The dev background is graphite in both
Default and Dark with cream strokes, so a dev build is distinguishable at a
glance.

## Packaging

- Add `assets/icons/Tally.icon/` and `assets/icons/TallyDev.icon/`. Each package
  holds `icon.json` and `Assets/` SVGs for the appearance layers.
- The layer switch uses `hidden-specializations` per appearance because
  `image-name-specializations` is not honoured by the current renderer; this was
  verified with `ictool`. Group order is front-to-back: the mark is first, the
  background last.
- `scripts/package.sh` runs, after the release build:

  ```sh
  xcrun actool "assets/icons/$icon.icon" \
    --compile "$bundle/Contents/Resources" \
    --platform macosx \
    --minimum-deployment-target 13.0 \
    --app-icon "$icon" \
    --output-partial-info-plist "$partial"
  ```

  `actool` writes `Assets.car` and the fallback `$icon.icns`; the partial plist
  supplies `CFBundleIconName` and `CFBundleIconFile`.
- `Info.plist` sets both `CFBundleIconName` and `CFBundleIconFile` to `$icon`,
  so macOS 26+ uses the compiled layered icon and older systems use the `.icns`.
- The committed `Tally.icns`/`TallyDev.icns` stop being copied directly; the
  `.icon` package and `actool` are the source of truth. The old `.icns` files
  may stay in the tree as a reference until the branch is merged.

## Verification

- `ictool` renders Default, Dark, TintedLight, TintedDark, ClearLight, and
  ClearDark at 1024 with `--design-generation 27`; visually inspect each.
- `actool` exits 0 and produces `Assets.car` plus the `.icns`.
- `scripts/package.sh` builds a bundle whose `Info.plist` has both icon keys and
  whose signature verifies.
- Launch the installed build and confirm the Dock/Finder icon follows Light,
  Dark, and Tinted; then switch macOS appearance and tint.
- `./scripts/check.sh` stays green; no Rust code changes are expected.

## What is left to the builder

- Exact gradient stops and any glass/shadow settings inside the Icon Composer
  document, within the colours above.
- The precise `actool` flags if Xcode's version needs an extra argument.
- Small optic adjustments (stroke weight or mark scale) if a rendition reads
  poorly at 16 px, without changing the mark's identity.
