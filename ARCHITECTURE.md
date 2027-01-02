# Architecture

How AnnnTube is put together, for someone about to change it. The details live
in the comments at the top of each file; this page says which file to open.

## The big picture

```mermaid
flowchart LR
  subgraph App["One Tauri process"]
    UI["Interface<br/>src/"]
    Core["Core<br/>src-tauri/src/"]
    Server["Local server<br/>server.rs"]
    DB[("SQLite<br/>db.rs")]
  end
  UI -->|"commands, src/api.ts"| Core
  Core -->|events| UI
  UI -->|"video, pictures, subtitles"| Server
  Core --> DB
  Core -->|"ffmpeg"| Files[("Library folder")]
  Core -->|"yt-dlp or QuickJS"| Sites(("Sites"))
  Server --> Files
  Server --> Sites
```

- **The interface asks, the core does.** Every call to Rust goes through
  `src/api.ts`. Rust answers with data, or with an error code (`errors.rs`) the
  interface puts into words.
- **Media does not go through commands.** The web view plays from a small server
  on `127.0.0.1` (`server.rs`). It serves ranges of local files, passes on
  streams with the headers a site expects, and rewrites HLS playlists. Every
  address carries a secret made when the app starts, so other programs cannot
  use it.
- **No site is named in the app.** What is special about one is data in its
  extension's manifest, or code in its script.

## Rules the code keeps

- Work that touches files, the network or another process stays off the UI thread.
- The database lock is never held during such work.
- Local and online videos become one shape, `UnifiedMediaItem` (`src/media/adapter.ts`),
  before a component sees them.
- What depends on the operating system sits behind the traits in `platform/`.
  The interface asks `src/capabilities.ts` what this device can do.
- Text shown to people is in `src/i18n.ts`, in Vietnamese and English.

## Playing a video

1. A card is clicked. `App.tsx` opens a local file at once; a link goes to
   `plugin_resolve` in `plugins/play.rs`.
2. The source that found the link answers: a script's own `resolve()`, or yt-dlp
   run by `plugins/ytdlp.rs` with the options in the manifest.
3. The player gets addresses on the local server. When a site keeps picture and
   sound apart, `Player.tsx` plays both and holds them together.
4. `useEnhance` puts a canvas over the video when enhancement is on.
   `src/enhance.ts` picks the level, and "auto" steps down when frames are late.
5. The place reached is saved as it plays, for a file and a link alike.

The player element is never rebuilt while a video plays on: the corner, the
small window and the full page are the same element in another place.

## Filling Home

1. `plugins/topics.rs` finds what the user watches from their history, on this
   computer, and adds a topic to explore.
2. `plugins/feed.rs` asks every source turned on: its own feed when it has one,
   else a search for those topics and videos like the ones really watched.
3. `plugins/rank.rs` scores all of them on one scale and fills the page best
   first, keeping it varied.
4. `plugins/bandit.rs` learns from which suggestions were opened.
   `plugins/hidden.rs` leaves out what was watched or refused.

## Where things are

### `src/`: the interface

| Path | What |
|---|---|
| `App.tsx` | The frame: which page, what plays, the library |
| `components/` | `Player`, `ShortsPlayer`, `HomeFeed`, `ExtensionsPanel`, `SettingsPanel`, `Tour`… |
| `hooks/` | Search, recommendations, lists, enhancement, the small window |
| `media/adapter.ts` | One shape for local and online videos, and merging search results |
| `webglCas.ts`, `webgpuAnime4k.ts`, `enhance.ts` | Sharpening, upscaling, and choosing between them |
| `suggestions.ts`, `recentSearches.ts`, `textMatch.ts` | What the search box suggests, and matching without accents |
| `captions.ts`, `shownLine.ts`, `media/dub.ts`, `media/soundTap.ts` | Subtitles made while a video plays: having them made, which line to show, the voice, the sound of a live stream |
| `sleepTimer.ts` | When playback stops by itself, for the player and Shorts alike |
| `prefs.ts`, `theme.ts`, `i18n.ts` | Preferences, colours, texts |
| `__tests__/` | Logic, and whole screens over a pretend core (`ui/harness.tsx`) |

### `src-tauri/src/`: the core

| Path | What |
|---|---|
| `lib.rs` | Starting up, and the list of commands |
| `db.rs` | Progress, history, settings, and moving old databases forward |
| `playlists.rs` | The user's own lists of videos, Watch Later among them |
| `backup/` | The user's data in a file: writing it, adding one to what is there (`merge`), and making them by itself (`schedule`) |
| `pair/` | Two computers bringing their data together: the QR code (`code`), the encrypted link between them (`link`), and who agrees to what |
| `cleanup.rs` | Clearing away leftovers at every start |
| `scanner.rs` | Reading the library folder, thumbnails, adding and deleting files |
| `server.rs`, `hls.rs` | The local server; encrypted streams the web view cannot open |
| `compress/` | Choosing an AV1 encoder, progress, pausing and going on |
| `captions/` | Subtitles a service makes while a video plays: `sound` takes it out, `service` talks to it through the script of an extension, `session` decides what to make next and `stretch` makes it, `cues` turns words into lines, `voice` places the spoken translation, `live` and `live_session` find the player in a live stream |
| `plugins/` | Everything about sources, see below |
| `platform/` | What each operating system does its own way |
| `updater.rs` | Reading a signed announcement, checking and running the installer |

### `src-tauri/src/plugins/`: sources

| Files | What |
|---|---|
| `registry`, `manage` | The list of extensions, its signature, installing and updating |
| `ytdlp`, `engine`, `engine_temp` | Running yt-dlp and keeping it up to date |
| `js`, `jsutil`, `settings`, `logs` | The sandbox for scripts, their settings form and log |
| `signin`, `account` | The sign-in window, and using that session without showing it to a script |
| `play`, `download`, `dlsize`, `headers` | From a link to a stream or a file |
| `feed`, `topics`, `rank`, `bandit`, `source_taste`, `titles`, `hidden` | Recommendations |
| `suggest` | Words the sources offer while the user types a search |
| `collections`, `follows`, `details` | Channels, playlists and series, the ones followed and their new videos; a video's details |
| `decor`, `subtitle_style` | What a theme adds besides colours: pictures and movement, looks for subtitles |

### The rest

| Path | What |
|---|---|
| `scripts/` | Version check, texts for language packs, the update announcement |
| `update.json` | The signed announcement installed copies read. Written only by its script |
| `site/` | [The website](https://haiancao.github.io/AnnnTube/), plain HTML, published on each push to `main` |
| `.github/workflows/` | Checks, releases, the website |

## Where data is kept

In the system's folder for app data, under `com.annntube.desktop`: the database,
installed extensions and yt-dlp. Sign-in sessions are in the local data folder,
one browser profile per source. The library is a folder the user picks, holding
ordinary video files.

## Trust

| What comes in | Accepted when |
|---|---|
| An app update | `update.json` is signed by the release key and the installer has the SHA-256 it names |
| The default registry | `registry.json.sig` is the release key's signature of it |
| A script extension | It has the hash the registry gives, and then reaches only its declared domains, in QuickJS, with no files and no processes |
| Another registry | The user confirms it |

What counts as a vulnerability is in [SECURITY.md](SECURITY.md).
