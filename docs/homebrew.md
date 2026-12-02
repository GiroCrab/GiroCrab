# Homebrew distribution

GiroCrab for macOS is distributed through one Homebrew tap,
[`GiroCrab/homebrew-tap`](https://github.com/GiroCrab/homebrew-tap). It installs the signed and
notarized app from the GitHub releases (Apple Silicon only). The casks, their update workflow and
the maintenance notes live there; this repository contains no casks.

```bash
brew tap girocrab/tap
brew trust girocrab/tap                             # newer Homebrew versions
brew install --cask girocrab/tap/girocrab
```

The required macOS version is the one of the released app (since v0.9.1: macOS 15). When a release
needs a newer macOS, `depends_on macos:` has to be raised in the tap by hand, in the same commit as
the new version (the audit rejects a minimum that does not match the app): until then the update stops.

## Switching from the old tap address

Until December 2026 the casks were in this repository, and the documented command was
`brew tap girocrab/tap https://github.com/GiroCrab/GiroCrab`. Such a tap still points here. It offers
no casks any more (`No casks found for girocrab`), and a plain `brew tap girocrab/tap` does not change
its address. Run once:

```bash
brew tap --custom-remote girocrab/tap https://github.com/GiroCrab/homebrew-tap
brew trust girocrab/tap
brew update
brew upgrade --cask --greedy girocrab/tap/girocrab
```

The app does not have to be uninstalled, and the vault is not touched. This matters most for
installations of the old cask 0.5.5: that release has no in-app updates yet.

## Channels: stable, beta, nightly

| Cask | Source | Version / checksum |
|---|---|---|
| `girocrab` | latest stable release | pinned |
| `girocrab@beta` | newest beta pre-release; the cask exists only while a beta is newer than stable | pinned |
| `girocrab@nightly` | rolling `nightly` release | `version :latest`, no checksum |

- The casks install the same `GiroCrab.app` and use the same vault, so they conflict with each other.
- A nightly can be **older** than the current stable release. Do not switch to an older build: it may
  be unable to open a vault that a newer build has already migrated.
- The app picks its update channel from the installed build (see [auto-updates.md](auto-updates.md)),
  so a beta or nightly installed through Homebrew keeps getting beta or nightly updates.
- To change the channel for good, back up the vault and switch the cask, without `--zap`:
  `brew uninstall --cask girocrab && brew install --cask girocrab/tap/girocrab@nightly`.
  After a switch inside the app only, `brew upgrade` can act on the version of the installed cask.

## Releasing

Nothing to do by hand: a workflow in the tap checks the published releases every hour and updates
stable and beta. Before it pushes, the audit must pass and the app must be notarized and signed by
GiroCrab's own Developer ID team. It can also be started by hand there (*Actions* › *Update casks*).
What to do for a newer macOS requirement or a faulty release is described in the README of the tap.

## Uninstall and `--zap`: the vault

| Command | Effect |
|---|---|
| `brew uninstall --cask girocrab` | removes `GiroCrab.app` only. The vault and settings stay. |
| `brew uninstall --cask --zap girocrab` | also moves app data, including the encrypted vault, to the **Trash** |

`trash:` moves files to the Trash, so they can be restored until it is emptied. The vault key in the
Keychain (service `de.girocrab.vault`) and the optional iCloud Drive sync folder are never touched.

## Official `homebrew/cask`

A submission is possible once the repository is 30 days old (created on 2026-11-09, so from about
2026-12-09) and was announced in GiroCrab/GiroCrab#464. After acceptance Homebrew updates the stable
cask itself; the tap then stays for beta and nightly.
