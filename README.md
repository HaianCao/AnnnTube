<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="96" alt="">

# AnnnTube

### Your own place to watch

Videos online and movies on your drive, together in one calm, good-looking player.

[![Release](https://img.shields.io/github/v/release/HaianCao/AnnnTube?include_prereleases&style=flat-square&label=version&color=ff2e63)](https://github.com/HaianCao/AnnnTube/releases) [![CI](https://img.shields.io/github/actions/workflow/status/HaianCao/AnnnTube/ci.yml?branch=main&style=flat-square&label=checks)](https://github.com/HaianCao/AnnnTube/actions/workflows/ci.yml) [![License](https://img.shields.io/badge/license-GPL--3.0-22c55e?style=flat-square)](LICENSE)

**[Download](https://github.com/HaianCao/AnnnTube/releases)** · **[Website](https://haiancao.github.io/AnnnTube/)** · **[Extensions](https://github.com/HaianCao/annntube-extensions)** · **[Tiếng Việt](README.vi.md)**

<a href="https://haiancao.github.io/AnnnTube/video/annntube-en.mp4"><img src=".github/assets/film-en.webp" width="860" alt="AnnnTube in motion: the home page, a video resuming, playing on in the corner, in a small window, in new colours"></a>

<sub>▶ Click for the whole film, just over two minutes, with sound</sub>

</div>

## Why you will like it

### Never lose your place

Close it halfway and come back next week. Every video, online or on your drive, waits where you left it.

<img src=".github/assets/continue-en.webp" width="720" alt="A row of videos to continue, each with how far it got">

### Do two things at once

Browse on and the video keeps playing in the corner. Switch to your work and it floats above in a small window you can put anywhere.

<img src=".github/assets/mini-en.webp" width="720" alt="The small window, playing">

### A sharper picture, by itself

Older and smaller videos come out crisper. AnnnTube finds what your computer can do and does not ask you a thing.

<img src=".github/assets/sharper.webp" width="720" alt="One picture, before on the left and enhanced on the right">

### Make it yours

Five looks built in, day and night, and more to add. The interface speaks English and Vietnamese, and language packs bring others.

<img src=".github/assets/themes-en.webp" width="720" alt="The home page in several colour themes">

### And also

- Shorts with one key to the next
- Subtitles in several styles, or your own way
- Sound only when you do not need the picture
- Recommendations worked out on your computer
- Playlists, channels and series that go on to the next one
- Watch Later: set videos aside and watch them one after another
- Follow channels, playlists and series with no account, their new videos on one page

## Sources are up to you

AnnnTube knows no site by itself. You add the ones you watch from the built-in marketplace, in one click, and it searches them
together. YouTube, Bilibili, SoundCloud, Niconico, Internet Archive and others are there today, next to themes and languages.
Your site is missing? [Write an extension](https://github.com/HaianCao/annntube-extensions#write-your-own): often it is one small file.

## Your things stay yours

- No AnnnTube account, and no server of ours in between.
- History, progress, what you follow and your library are kept on your computer.
- Sources see what any visitor shows them: your searches (as you type them, unless you turn that off in Settings), the topics Home looks up for you, the channels
  you follow in the app and the videos you open. The app also asks GitHub for updates, extensions and yt-dlp.
- The code is all here, under the [GPL-3.0](LICENSE).

## Install

AnnnTube is in **beta**: made to be used every day, with corners still being rounded off.

| System | File | Updates |
|---|---|---|
| Windows 10 / 11 (x64) | `.exe` | Inside the app |
| macOS (Intel and Apple Silicon) | `.dmg` | From the [releases page](https://github.com/HaianCao/AnnnTube/releases) |
| Linux (x86_64) | `.AppImage`, `.deb`, `.rpm` | From the [releases page](https://github.com/HaianCao/AnnnTube/releases) |

**[Get the newest version](https://github.com/HaianCao/AnnnTube/releases)**. The installers do not carry a paid certificate from
Microsoft or Apple yet, so the system may warn you the first time. Signing in to a source inside the app works on Windows for now.

<details>
<summary><b>Keyboard shortcuts</b></summary>

| Key | Does |
|---|---|
| `Space` / `K` | Play, pause |
| `J` / `L` | Back, forward 10 s |
| `←` / `→` | Back, forward 5 s |
| `0` to `9` | Jump to 0% to 90% |
| `↑` / `↓` | Volume |
| `M` | Mute |
| `F` | Full screen |
| `I` | Small window above other apps, on and off |
| `Esc` | Close the menu, leave the small or full window |
| Double click left / right / middle | Back 10 s / forward 10 s / full screen |

In Shorts: `↓` / `J` next, `↑` / `K` previous, `←` / `→` back, forward 5 s, `Space` pause, `Esc` close.

</details>

---

# For developers

[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app) [![Rust](https://img.shields.io/badge/Rust-2021-CE422B?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org) [![React 19](https://img.shields.io/badge/React-19-61DAFB?style=flat-square&logo=react&logoColor=black)](https://react.dev) [![TypeScript](https://img.shields.io/badge/TypeScript-strict-3178C6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)

A Rust core in a Tauri 2 shell, SQLite for what it remembers, React for what you see. No backend service, no telemetry.

```mermaid
flowchart LR
  UI["Interface<br/>React + TypeScript"] -->|commands| Core["Core<br/>Rust + SQLite"]
  UI -->|video| Server["Local server<br/>127.0.0.1"]
  Core --> Files[("Your files")]
  Core --> Ext["Extensions<br/>yt-dlp or sandboxed JS"]
  Server --> Files
  Server --> Web(("Sites you added"))
  Ext --> Web
```

## Run it

You need **Node.js 22.13+**, stable **Rust**, the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) of your
system, and **FFmpeg** in `PATH`.

```bash
git clone https://github.com/HaianCao/AnnnTube.git
cd AnnnTube
npm install
npm run tauri dev        # the app, reloading as you edit
npm run tauri build      # installers for the system you are on
```

Installed AnnnTube too? [CONTRIBUTING](CONTRIBUTING.md#setting-up) shows how to keep its data apart from your tests.
`tauri build` puts the FFmpeg programs found in `src-tauri/binaries/` into the installer.

## Check it

```bash
npm run typecheck && npm run lint && npm test && npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib
```

## What does the work

| Part | How |
|---|---|
| Enhancing the picture | WebGL2 shaders, and Anime4K networks on WebGPU. "Auto" starts at the best level and steps down until this computer keeps up; without either, a CSS filter |
| Making files smaller | AV1 on NVIDIA, AMD, Intel or Direct3D 12 encoders, else on the processor; can be paused and goes on after a restart, and the original goes to the trash |
| Online sources | yt-dlp guided by the extension's manifest, or its own script in a QuickJS sandbox that reaches only the domains it declares |
| Recommendations | Ranked on the device from what you watch; a site's own feed when its extension offers one |
| Trust | Updates and the default registry are accepted only when signed (Ed25519) |

## Find your way

| Read | For |
|---|---|
| [ARCHITECTURE](ARCHITECTURE.md) | How the parts fit together and where things are |
| [CONTRIBUTING](CONTRIBUTING.md) | Setting up, the checks, how changes are made and released |
| [annntube-extensions](https://github.com/HaianCao/annntube-extensions) | Writing a source, theme or language pack |
| [SECURITY](SECURITY.md) | Reporting a vulnerability, and what the app relies on |
| [CHANGELOG](CHANGELOG.md) | What changed in each version |

Issues and pull requests are welcome, in English or Vietnamese.

## License

[GPL-3.0](LICENSE). AnnnTube plays what the sources you add offer; please respect their terms and the people who made the videos.
