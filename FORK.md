# Kayzel's changes to trove

This is [kurenn/trove](https://github.com/kurenn/trove) with the changes below. `main` here carries them. The last upstream version in it is `2ea389264f7c1b39561b8ebc27b8c216609c0b47`.

This file is for whoever brings in upstream's updates. Keep it under 2,500 words. Longer notes go in `docs/fork/<topic>.md`, linked from their row.

## What must survive a sync

Each row names what fails when the change is lost: a test, or `picture: <name>` for looks. `none: <reason>` is allowed where neither can work.

| What a person sees | Where | Test |
| --- | --- | --- |
| | `path/to/our_file` and one line in `path/to/their_file` | `name_of_the_test` |
| Quick Find follows the app theme | `src/Launcher.tsx`, `src/lib/store.ts`, `src/styles/launcher.css` | `reads %s tweaks on show`, `follows theme and accent changes from another window`, picture: quickfind-dark |

## Where upstream changed the same thing

| Upstream | Which wins, and why |
| --- | --- |

## Checks before every release

The commands are in fleet's `adopted.json`. Here: what each one catches, and failures that upstream has too.

## Release

How the version is numbered, how it is published, how to read it back, and how to take a bad one back.
