# Tally Icon Appearances Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship an appearance-aware Tally icon (Light, Dark, Tinted, Clear) for macOS 26/27 while keeping an `.icns` fallback for older macOS.

**Architecture:** Two Icon Composer packages (`Tally.icon`, `TallyDev.icon`) hold SVG layers and an `icon.json` that switches artwork by appearance. `scripts/package.sh` compiles them with `actool` into `Assets.car` and a fallback `.icns`, then writes both `CFBundleIconName` and `CFBundleIconFile`.

**Tech Stack:** Icon Composer package format, `actool`/`ictool` from Xcode 26+, macOS shell packaging.

**Spec:** `docs/superpowers/specs/2026-12-02-tally-icon-appearance-design.md`

## Global Constraints

- No new Rust dependencies and no Rust source changes.
- Icon canvas is 1024 × 1024; the system supplies the rounded enclosure, so backgrounds are full-bleed.
- Mark geometry is unchanged: strokes at x = 372, 466, 560, 654, width 54, round caps; slash (316, 424) → (712, 620).
- Palette and gradient stops are exactly those in the spec.
- Group order in `icon.json` is front-to-back: Mark first, Background last.
- Appearance switching uses `hidden-specializations`; `image-name-specializations` is ignored by the current renderer.
- Keep the macOS 13 deployment floor; older systems use the generated `.icns`.
- `./scripts/check.sh` must stay green.
- Do not launch, install, push, or merge in this plan; package locally and report the bundle path.

## Review Focus

- Tinted contrast at 16 px: the white mark must read against the system-tinted background.
- Dark-mode contrast: the cream mark and sage slash must not blend into the graphite gradient.
- Small sizes: the four strokes and slash must remain distinct at 16 and 32 px.
- `actool` on a clean build with no Development Team: the ad-hoc signature must still verify.
- Fallback: macOS 13–15 must still show the `.icns`; both Info.plist keys must be present.
- Dev icon: the amber slash and corner band stay visible and are not clipped by the enclosure.
- Package hygiene: no absolute paths, no build artifacts, no temporary `target` symlink committed.

---

### Task 1: Build the two `.icon` packages

**Files:**
- Create: `assets/icons/Tally.icon/icon.json`
- Create: `assets/icons/Tally.icon/Assets/background-light.svg`
- Create: `assets/icons/Tally.icon/Assets/background-dark.svg`
- Create: `assets/icons/Tally.icon/Assets/strokes-light.svg`
- Create: `assets/icons/Tally.icon/Assets/strokes-dark.svg`
- Create: `assets/icons/Tally.icon/Assets/strokes-tinted.svg`
- Create: `assets/icons/Tally.icon/Assets/slash-light.svg`
- Create: `assets/icons/Tally.icon/Assets/slash-dark.svg`
- Create: `assets/icons/Tally.icon/Assets/slash-tinted.svg`
- Create: `assets/icons/TallyDev.icon/` with the same layout plus `band.svg`

**Interfaces:**
- Produces: `.icon` packages accepted by `ictool` and `actool`, with Default, Dark, TintedLight/TintedDark, and Clear renditions.

- [ ] **Step 1: Create the stable package**

The background is a full-canvas three-stop gradient layer. `hidden-specializations` values are `{default, dark, tinted}`:

- Light background: `[false, true, true]`
- Dark background: `[true, false, true]`
- Light strokes/slash: `[false, true, true]`
- Dark strokes/slash: `[true, false, true]`
- Tinted strokes/slash: `[true, true, false]`

The top-level `fill` is the paper gradient; `fill-specializations` adds dark graphite and tinted `solid #CCCCCC`.

- [ ] **Step 2: Create the dev package**

Use the same layers and appearance map, with the sage slash replaced by amber `#E8A33D`, a graphite background in both default and dark, and the corner band path `M924 100 L924 300 L724 100 Z` visible in default and dark but hidden in tinted.

- [ ] **Step 3: Render every rendition**

Run for both packages:

```sh
ictool <pkg>.icon --export-image --output-file <out>.png \
  --platform macOS --rendition <Default|Dark|TintedLight|TintedDark|ClearLight|ClearDark> \
  --width 1024 --height 1024 --scale 1 --design-generation 27 \
  --tint-color 0.52 --tint-strength 0.8
```

Expected: six PNGs per package; Default and Dark show the mark clearly; Tinted shows a white mark on a tinted background.

- [ ] **Step 4: Commit**

```bash
git add assets/icons/Tally.icon assets/icons/TallyDev.icon
git commit -m "feat(icons): layered appearance-aware app icons"
```

---

### Task 2: Compile icons during packaging

**Files:**
- Modify: `scripts/package.sh`
- Modify: `README.md` (the appearance/install note)

**Interfaces:**
- Consumes: `assets/icons/$icon.icon` from Task 1.
- Produces: `Contents/Resources/Assets.car`, `Contents/Resources/$icon.icns`, and Info.plist keys `CFBundleIconName` and `CFBundleIconFile` equal to `$icon`.

- [ ] **Step 1: Replace the single `.icns` copy**

After `cargo build`, run:

```sh
icon_src="assets/icons/$icon.icon"
xcrun actool "$icon_src" \
  --compile "$bundle/Contents/Resources" \
  --platform macosx \
  --minimum-deployment-target 13.0 \
  --app-icon "$icon" \
  --output-partial-info-plist "$bundle/icon-partial.plist"
```

Then read the partial plist's `CFBundleIconName` and `CFBundleIconFile` into the generated Info.plist. Remove the partial plist from the bundle after writing. Keep `Assets.car`, `$icon.icns`, and the existing `NSHighResolutionCapable` keys.

- [ ] **Step 2: Verify a local bundle**

```sh
scripts/package.sh
plutil -p build/Tally.app/Contents/Info.plist | grep -E 'CFBundleIcon'
test -f build/Tally.app/Contents/Resources/Assets.car
codesign --verify --strict --verbose=2 build/Tally.app
```

Expected: both keys present, `Assets.car` exists, signature valid.

- [ ] **Step 3: Document the behavior**

Add one line to the README’s design/install area: the icon now follows macOS Light, Dark, Tinted, and Clear appearances on macOS 26+, with the static fallback on older systems.

- [ ] **Step 4: Commit**

```bash
git add scripts/package.sh README.md
git commit -m "build: compile layered icon during packaging"
```

---

### Task 3: Final verification and review

- [ ] **Step 1:** Run `./scripts/check.sh` with `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target`; require exit 0.
- [ ] **Step 2:** Render the final Default, Dark, TintedLight, and TintedDark previews into `docs/design/icon-previews/` and commit them.
- [ ] **Step 3:** Ask GPT-6.2 Sol to review the branch diff, the design spec, and the rendered previews; apply any Critical/Important fixes with Terra.
- [ ] **Step 4:** Rebuild `build/Tally.app`, verify the signature, and report the path. Do not install, launch, push, or merge without a separate request.
