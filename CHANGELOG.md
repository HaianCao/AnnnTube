# Changelog

What users notice in each version. Versions follow
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Downloads wait in a queue, show their progress, and check first that the disk has room.
- Extensions can have their own settings and a log; the list of extensions is trusted only when signed.
- Menus, cards and controls work from the keyboard and are named for screen readers.
- Installers for macOS and Linux include FFmpeg.
- Opening AnnnTube again shows the window already open.
- Subtitles saved in UTF-16 or Windows-1252 are read correctly.

### Changed

- Clearing the history and uninstalling an extension ask first.
- A search that finds nothing says so.

### Fixed

- Compressing never overwrites a file, keeps the original unless the copy lasts as long, and resumes after a crash; cancelling one video leaves the others alone.
- The place reached in a video is saved under that video when switching to another.
- A Short no longer starts over when more are loaded behind it.
- Shortcuts with Ctrl, Alt or Cmd no longer trigger the player.
- A cancelled download stays cancelled while its source is still being asked.
- Some descriptions could freeze the page, and some dates could close the app.
- A compressed video keeps its subtitles.
- Sources whose streams need cookies or are encrypted, such as Niconico, play.

## 0.2.0 (beta) - 2026-12-20

First public beta.
