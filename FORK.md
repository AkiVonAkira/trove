# Kayzel's changes to trove

This is [kurenn/trove](https://github.com/kurenn/trove) with the changes below. `main` here carries them. The last upstream version in it is `2ea389264f7c1b39561b8ebc27b8c216609c0b47`.

This file is for whoever brings in upstream's updates. Keep it under 2,500 words. Longer notes go in `docs/fork/<topic>.md`, linked from their row.

## What must survive a sync

Each row names what fails when the change is lost: a test, or `picture: <name>` for looks. `none: <reason>` is allowed where neither can work.

| What a person sees | Where | Test |
| --- | --- | --- |
| Slicer presets and first-found default | `src-tauri/src/launch.rs`, `src/screens/Settings.tsx`, `src/data/dataset.ts` | `slicer_preset_order_and_platform_paths`, `first_found_slicer_respects_stored_choice`, `versioned_folders_newest_first` |
| Drag a model out into a slicer | `src-tauri/src/drag_out.rs`, `src/lib/dragOut.ts`, cards, Detail and Quick Find | `drag_only_model_meshes`, `drag_checks_every_document`, `drag threshold` |
| Quick Find follows the app theme | `src/Launcher.tsx`, `src/lib/store.ts`, `src/styles/launcher.css` | `reads %s tweaks on show`, `follows theme and accent changes from another window`, picture: quickfind-dark |
| Klipper printers through Moonraker | `src-tauri/src/printers/`, `src/printers/`, setup, schema, sidebar, route, settings and model detail | `only_gets_moonraker_data`, `poll_schedule`, `matches_unique_names`, `matches_indexed_part_stems`, `overrides_and_status_survive_refresh` |

## Where upstream changed the same thing

| Upstream | Which wins, and why |
| --- | --- |

## Checks before every release

The commands are in fleet's `adopted.json`. Here: what each one catches, and failures that upstream has too.

## Release

How the version is numbered, how it is published, how to read it back, and how to take a bad one back.
