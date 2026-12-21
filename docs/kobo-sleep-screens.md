# Experimental Kobo sleep screens

Nothing in this feature is hardware-tested. No Kobo model or firmware combination is claimed as supported. Please beta test one black-and-white model and one Colour model before making compatibility claims.

Open eReader → Sleep screens. Choose one of ten original Folio designs or import your own PNG/JPEG with the file input or by dropping it into the panel. Images stay in memory. Choose the screen's pixel dimensions and Fit (white margins) or Crop (centered clipping). The preview and exported PNG use the same 16-level greyscale pixels. Dimensions are choices, not automatic model detection; check your device specifications.

A connected registered eReader supplies its mount path. The current eReader module only checks that a registered mount exists; this is not reliable Kobo identification. Export additionally requires a non-symlink `.kobo` directory and creates only `.kobo/screensaver` if absent. Generic readers are not supported. The visible destination lets you check the selected device. Manual export lets you choose an existing folder instead.

Existing files are preserved by default. A same-name conflict opens a confirmation with Replace, Choose another name and Cancel. Only Replace authorizes overwriting that single image with the frozen preview. The exporter writes and flushes a uniquely named temporary file in the same folder, then renames it over the regular target file. Symlinks and non-regular targets are refused, including on replacement; other files remain untouched. Letters, digits, hyphens and underscores are accepted in filenames. Book covers, the Library database and device settings are never read or changed by this exporter. Safely eject USB before testing sleep/wake. A failed write can leave a partial new file; inspect it and choose a new name before retrying.

The [community workflow](https://github.com/nicoverbruggen/kobo-config/blob/main/README.md#screensaver) describes PNG/JPEG files in `.kobo/screensaver` and requires **More → Settings → Energy saving and privacy → Show current read** to be enabled. That repository also describes optional NickelMenu configuration: Folio installs no patches, firmware changes or menu tools. Setting names and behaviour can differ by firmware. Folder presence does not prove that custom sleep images work. Colour and monochrome panels may render greyscale differently from the monitor preview.

For beta results, record model, firmware, required settings, exported PNG dimensions, built-in versus imported image, Fit/Crop choice, sleep/wake after safe eject, preview accuracy, and preservation of an existing custom image. Until those results exist, the compatibility table is empty. Other eReader brands require separate research and hardware validation.

Local validation uses temporary folders and a mock `.kobo` directory only. Run `pnpm test:ereader` and `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml sleep_screens::tests`.

## Original gallery regeneration

`apps/desktop/src/features/ereader/sleep-screen-designs.ts` is the committed deterministic SVG generator. It uses no random numbers, fonts, external assets or third-party artwork. `generateSleepDesign(index, width, height)` reproduces each of the ten designs. The gallery includes light/dark concentric rings, topographic contours, a botanical stem, bookshelves, night reading, architectural arches, woven arcs, a bookmark and a night crescent. Source artwork uses pure black and white; tone is created with spaced crisp lines rather than gradients. Export quantizes greyscale to 16 levels.

Run `pnpm -C apps/desktop exec tsx --test src/features/ereader/sleep-screen-designs.test.ts` to regenerate and rasterize every design at all seven size presets (including 1680 × 2240), check pixel dimensions and non-empty ink/paper content, and verify deterministic, compact, self-contained SVG output. The SVG rasterizer is a development-only dependency.
