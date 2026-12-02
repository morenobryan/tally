# Icon appearance previews

Rendered from `assets/icons/Tally.icon` and `TallyDev.icon` with:

```sh
ictool <icon>.icon --export-image --output-file <out>.png \
  --platform macOS --rendition <Default|Dark|TintedLight|TintedDark> \
  --width 1024 --height 1024 --scale 1 --design-generation 27 \
  --tint-color 0.52 --tint-strength 0.8
```

The tint colour is a sample; macOS supplies the user's own tint at runtime.
