# Experimental Kobo sleep screens

Nothing in this feature is hardware-tested. No Kobo model or firmware combination is claimed as supported. Please beta test one black-and-white model and one Colour model before making compatibility claims.

Open eReader → Sleep screens. Choose an original Folio geometric design or import your own PNG/JPEG with the file input or by dropping it into the panel. Images stay in memory. Choose the screen's pixel dimensions and Fit (white margins) or Crop (centered clipping). The preview and exported PNG use the same greyscale pixels. Dimensions are choices, not automatic model detection; check your device specifications.

A connected registered eReader supplies its mount path. The current eReader module only checks that a registered mount exists; this is not reliable Kobo identification. Export additionally requires a non-symlink `.kobo` directory and creates only `.kobo/screensaver` if absent. Generic readers are not supported. The visible destination lets you check the selected device. Manual export lets you choose an existing folder instead.

Existing files are never replaced or deleted: a same-name conflict asks you to choose another name. This first version deliberately has no overwrite path. Letters, digits, hyphens and underscores are accepted in filenames. Book covers, the Library database and device settings are never read or changed by this exporter. Safely eject USB before testing sleep/wake. A failed write can leave a partial new file; inspect it and choose a new name before retrying.

The [community workflow](https://github.com/nicoverbruggen/kobo-config/blob/main/README.md#screensaver) describes PNG/JPEG files in `.kobo/screensaver` and requires **More → Settings → Energy saving and privacy → Show current read** to be enabled. That repository also describes optional NickelMenu configuration: Folio installs no patches, firmware changes or menu tools. Setting names and behaviour can differ by firmware. Folder presence does not prove that custom sleep images work. Colour and monochrome panels may render greyscale differently from the monitor preview.

For beta results, record model, firmware, required settings, exported PNG dimensions, built-in versus imported image, Fit/Crop choice, sleep/wake after safe eject, preview accuracy, and preservation of an existing custom image. Until those results exist, the compatibility table is empty. Other eReader brands require separate research and hardware validation.

Local validation uses temporary folders and a mock `.kobo` directory only. Run `pnpm test:ereader` and `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml sleep_screens::tests`.
