# Kayzel's changes to trove

This is [kurenn/trove](https://github.com/kurenn/trove) with the changes below. `main` here carries them. The last upstream version in it is `2ea389264f7c1b39561b8ebc27b8c216609c0b47`.

This file is for whoever brings in upstream's updates. Keep it under 2,500 words. Longer notes go in `docs/fork/<topic>.md`, linked from their row.

## What must survive a sync

Each row names what fails when the change is lost: a test, or `picture: <name>` for looks. `none: <reason>` is allowed where neither can work.

| What a person sees | Where | Test |
| --- | --- | --- |
| Slicer presets and first-found default | `src-tauri/src/launch.rs`, `src/screens/Settings.tsx`, `src/data/dataset.ts` | `slicer_preset_order_and_platform_paths`, `first_found_slicer_respects_stored_choice`, `versioned_folders_newest_first` |
| Drag a model out into a slicer | `src-tauri/src/drag_out.rs`, `src/lib/dragOut.ts`, cards, Detail and Quick Find | `drag_only_model_meshes`, `drag_checks_every_document`, `hands the prepared files to the OS once, as copies, and suppresses the click` |
| Quick Find follows the app theme | `src/Launcher.tsx`, `src/lib/store.ts`, `src/styles/launcher.css` | `reads %s tweaks on show`, `follows theme and accent changes from another window`, picture: quickfind-dark |
| Klipper printers through Moonraker | `src-tauri/src/printers/`, `src/printers/`, setup, schema, sidebar, route, settings and model detail | `only_gets_moonraker_data`, `poll_schedule`, `matches_unique_names`, `matches_indexed_part_stems`, `overrides_and_status_survive_refresh` |
| Our Trove replaces the official one. It keeps upstream's name and identifier, so its installer upgrades the official install and opens the same library, theme and settings. It updates only from our feed, and only to installers signed with our key. | `src-tauri/src/fork/mod.rs`, and the updater's settings in `src-tauri/tauri.conf.json` | `the_app_replaces_the_official_one_and_updates_only_from_our_feed_with_our_key` |

## Where upstream changed the same thing

| Upstream | Which wins, and why |
| --- | --- |
| The version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, `package.json` and both lock files | Theirs with our suffix: `<theirs>-kayzel.<build>`. All five files say the same. |
| `identifier`, `productName` | Theirs, always. A name of our own installs a second app beside the official one, with its own empty data. |
| `plugins.updater` | Ours. With theirs, the updater would install an official release over ours. |
| `CHANGELOG.md`, `.github/workflows/release.yml` | Theirs, unread. Our notes are below, and their release workflow is off here. |

## Checks before every release

One workflow in our private build repo takes a pushed commit of this repo and runs these:

| Check | What it catches |
| --- | --- |
| `npx tsc --noEmit` | Type errors in the interface |
| `npm test` | Filtering, search, splitting and the store |
| `cargo test --locked` on Linux | Scanning, grouping, previews, the database, printers, and the app's name and update feed |
| The Windows installer, cross-built on Linux with `cargo-xwin` | Code that does not compile for Windows, a version the installer refuses, missing notes |

No check starts the app. Install the exact file on Windows and open it before you publish. Look at the library, the 3D viewer, Quick Find and Settings.

- Back up `io.spoolr.trove` in `%APPDATA%` and in `%LOCALAPPDATA%` first, and keep the installer of the version you replace.
- Quit Trove before you install. The installer upgrades it in place.
- After the install, the library, theme and finished setup are the ones from before.
- To go back, run the older installer. Upstream ignores the tables our printers add.

## Release

The version is `<upstream version>-kayzel.<build>`. Raise the build number for each release on the same upstream version, in all five files: `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `package.json` and `package-lock.json`.

1. Replace the notes below with those of the new version. The heading must name the version, or the build stops.
2. Push, then run the workflow with the commit. Its summary links the installer and gives its SHA-256.
3. Try that installer on Windows.
4. Run the workflow again with the same commit and that SHA-256. It signs the file you tried, publishes it and downloads it again to compare.
5. Read https://releases.kayzel.com/trove/stable/latest.json. It names the new version. An installed copy offers the update from there.

To take a bad release back, remove it from the feed, which then names the one before it. A copy that already updated does not go back by itself, because the updater only installs a higher version. Publish the old code again under the next build number, or run the older installer by hand.

The updater key must not be lost. Without it, installed copies refuse every later update.

### What's new in 2.4.0-kayzel.2

- This is Trove 2.4.0 with Kayzel's changes. It installs over the official Trove and keeps your library, theme and settings.
- Drag a model card, a part on a model's page, or a Quick Find result into your slicer or a folder. A card brings its STL and OBJ files.
- Trove finds OrcaSlicer, Bambu Studio, PrusaSlicer, SuperSlicer, UltiMaker Cura, Creality Print, Anycubic Slicer Next, ElegooSlicer, Snapmaker Orca and QIDI Studio, and opens models in the first one installed, OrcaSlicer first, until you choose one in Settings.
- Quick Find follows the app's light or dark theme and accent, and windows behind it no longer show through.
- Settings → Printers connects Klipper printers through Moonraker. The sidebar shows what each printer is doing, and a model's page lists the prints that match it, with grams of filament. A finished print marks the model Printed. Trove only reads from the printer.
- Updates come from releases.kayzel.com.
