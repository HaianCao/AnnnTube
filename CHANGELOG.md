# Changelog

What users notice in each version. Versions follow
[Semantic Versioning](https://semver.org/).

## 0.5.1 (beta) - 2027-01-02

### Fixed

- Subtitles made while you watch no longer stop part of the way through a long video. When the sound breaks off, the app takes it up again from there, and no longer takes it for the end of the video. Videos where that happened get the rest of their subtitles.
- Subtitles made while you watch keep their time in streams put together from pieces.
- A stream whose connection breaks off goes on from where it was.
- A download that lost a part on the way is no longer saved as if it were whole. The app says so, and you can try again.
- Saving a Short while watching it no longer switches to another one.
- The Extensions page and the Shorts player no longer scroll on past their end.

## 0.5.0 (beta) - 2027-01-02

### Added

- Extensions can make subtitles while a video plays, translated or as spoken, for videos that have none. The first one uses Google's Gemini with the user's own key. The app asks before the sound of a video is sent anywhere, and keeps what was made. It can also have the translation read aloud over the video, and works with live streams, which then play a little later so that the lines come in time. Lines are whole sentences; one that is not complete within three seconds is shown word by word.
- The search box suggests as you type: what you searched for before, words the sources offer (YouTube, Bilibili and Niconico for now) and videos you have or watched, which open right away. Clicking the empty box shows your last searches. Up, Down, Enter and Escape work in the list. Settings can turn off keeping searches and asking the sources.
- The name of a video's channel is a link on cards, on Shorts and under the player, when its source lists channels. Channels now open in the app, and can be followed, on Twitch, Vimeo, Dailymotion, Niconico, NASA and the Internet Archive too.
- A channel's page shows its picture and what it is about when the source gives them, and loads more videos as you scroll.
- Home also shows what is new from the channels you follow.
- Playlists of your own, with videos of the library and of any source. Save on a video shows the lists it is in and makes new ones. A list plays in order or shuffled, and its videos are dragged into any order, in Watch Later too, as are the lists themselves. A video that cannot be opened is passed over.
- Settings can save your playlists, follows, history, progress and preferences to a file and restore them, on another computer too. Restoring adds to what is there and can install the extensions you had. A backup can also be made by itself, every day or week, into a folder you choose. Sign-ins, API keys and videos are not part of it.
- Two computers on the same network can bring their data together: one shows a QR code, the other reads it from a picture, and the first one agrees. It goes from one to the other directly, encrypted. API keys can go along; sign-ins do not.
- A sleep timer in the player's settings: playback stops after 15 to 90 minutes, or when the video ends. The sound fades out at the end, and a note half a minute before lets you add time. It also stops Shorts and the video in the corner or the small window.

### Changed

- Newer videos come first on Home among those that suit you equally, also on YouTube, whose lists now tell when a video came out.
- Shorts slide from one to the next, by wheel, keys or finger.
- The app cleans up after itself: leftovers of interrupted downloads and conversions, old engine versions and logs go by themselves, and the browser cache is kept small.
- Searching your library finds titles without their accents and with the words in any order: "son tung" finds "Sơn Tùng".
- The guide for new users shows how to follow a channel and to set a video aside in Watch Later.

### Fixed

- Turning on Audio-only no longer stops the sound of videos that have it apart from the picture, as on YouTube.
- The notes over a video (where it resumed, what plays next) no longer cover each other, and the player's menu fits a small picture.
- A link that leads straight to a channel's live video opens with the name of the channel, and the video plays.
- Results stay in place when more of them load, and Home is no longer empty when a source first answers with few videos and many Shorts.
- Shorts whose sound comes apart from the picture start on slow connections too.
- History, Following and Extensions are searched without accents as well.
- The installer of an update is removed once the update is in.
- A file dropped on the window while a dialog is open no longer opens another dialog over it.
- The guide for new users no longer sets out for one place and turns to another while a page loads.
- Importing several videos together with their subtitles adds the subtitles too, each to the video it is named after.
- Home shows your library when only this device is chosen as the source.
- Online videos with automatic subtitles in many languages offer those in your language.
- Compressing can also be cancelled while the parts are joined, and no longer holds up the queue when that step hangs.
- Setting the volume in Settings turns the sound back on when it was muted.
- The message of a failure stays long enough to read.
- yt-dlp is checked against the checksum its makers publish before it is used.

## 0.4.0 (beta) - 2026-12-24

### Added

- Watch Later: set a video aside from its card or its page, online or your own. One played from there goes on to the next, and the watched ones can be removed together.
- Following: follow a channel, playlist or series of any source that lists them, with no account needed. One page gathers their videos and the menu tells how many are new.
- Themes can do more than colours: things that fall, pictures in the menu and on the logo, pictures that fly by and, on Windows, pictures that reach out over the corners of the window. They stop while a video fills the window, follow the system's setting for less movement, and can be turned off in Settings.
- A source that opens videos by link only says so on its page in Extensions.
- The themes of extensions stand beside the app's own in Settings, which shows the one in use. Removing an extension takes its theme away.
- Subtitles have styles, chosen in Settings or in the player: three of the app, and those extensions bring. A theme can come with subtitles to match, and each can be used without the other.
- Pasting a link anywhere in the app opens it.
- Shorts have a bar to go to another place, and the left and right arrows go 5 seconds back or on.

### Changed

- On Windows, videos, searches and Home start sooner: yt-dlp is kept unpacked, so it no longer unpacks itself each time it runs. It is downloaded once more for this (24 MB).
- The app takes about half the space, to download and on the disk: it no longer brings ffprobe, only ffmpeg.
- Add Video and Rescan moved from the top bar to a box at the bottom of the menu.
- Cards have no Watch, Download or Open buttons any more: the picture opens the video or list, and downloading is on the page of the video.
- A video longer than 10 minutes opens in the usual player, even when its link is that of a Short or a reel.

### Fixed

- A channel is shown by its name alone, without the name of a tab in your language ("NASA - Video").
- After installing a language, the note that it is installed is in that language too.
- When many extensions are updated at once, their notes no longer cover the window.
- Settings shows what extensions add: the languages to choose, beside the app's own like the themes, and the installed sources, to turn on or off and set up there.
- Words left in English in the Vietnamese interface are translated, the "Short" mark on a card follows the language, and extensions can describe themselves in several languages.
- A page opens at its top instead of as far down as the one before it, and Home is where you left it after a video or a list.
- The window can be moved by any free part of the top bar, also next to the logo and the buttons.
- A theme in use that was updated by itself kept its old look until it was applied again.
- Choosing one source on Home shows its videos much sooner: only that source is asked.
- Videos that would not play or download while signed in to a source ("Requested format is not available", mostly YouTube) are now opened without the account.
- When a site gives nothing for your account any more, the app has it renew the sign-in once and asks again.
- The log of an extension tells when the site lists nothing for your account.
- Searching with three sources or more shows everything they found; part of it was left out.
- Clearing the history also forgets the names and links of online videos watched to the end.
- When a library folder is on a drive that is not connected, the app says so, and does not have to read every video again once it is back.
- Adding a video whose title could not be saved no longer copies the file a second time.
- Topics to explore on Home all get their turn; half of them hardly came up.
- The next video stays the same while something else is searched.
- A playlist with videos that are no longer available loads to its end.
- Updating a language or theme no longer switches to it.
- A source that reaches more sites than before waits for you to update it.
- Downloads from sources that offer a video in many sizes and languages start at once; they could take minutes (TED).
- Many waiting downloads scroll in the corner instead of running off the window.
- Buttons in the middle of an edge, like the arrow in the menu, stay in place while pressed.

## 0.3.0 (beta) - 2026-12-23

### Added

- A new user is welcomed and, if they want, shown around step by step: adding a source, watching, Shorts, their own files. Settings opens the guide again.
- A small window that stays above other apps, for videos and Shorts, from a button or with I. It can be moved and resized; a double click or Esc goes back.
- Going back, to another page or to a search keeps the video playing in the corner, from where it opens again or is closed.
- Shorts are enhanced like other videos.

### Changed

- The picture is enhanced from the start. "Auto", the new default, takes the best level the computer keeps up with, and leaves a picture above 1440p as it is. A level chosen before stays chosen.
- A playlist or series goes on to its next entry after its page is closed.

### Fixed

- A link to a video pasted while Shorts are open shows that video.
- Closing a video while the next page of its playlist loads no longer starts another one.
- Resetting the data no longer keeps the place reached in the video that is playing.
- Deleting a video no longer closes another one that started while the app was asking.

## 0.2.1 (beta) - 2026-12-23

### Added

- On Windows, sign in to a source in a window of the app that closes by itself once you are done, and sign out again. The app never sees the password, and the session stays on the computer.
- Signed in to a source with recommendations of its own, Home's row of playlists follows what it recommends to you. Searches the app makes on its own are sent without your account, unless the source refuses them that way.
- Downloads wait in a queue, show their progress, and check first that the disk has room.
- Extensions can have their own settings and a log, and ask to use the account you signed in to without seeing its cookies; the list of extensions is trusted only when signed.
- Menus, cards and controls work from the keyboard and are named for screen readers.
- Installers for macOS and Linux include FFmpeg.
- Opening AnnnTube again shows the window already open.
- Subtitles saved in UTF-16 or Windows-1252 are read correctly.

### Changed

- Clearing the history and uninstalling an extension ask first.
- A search or filter that finds nothing says so, and a filter can be cleared from there.
- Continue Watching shows what was watched last first.
- Home shows its videos without waiting for Shorts and playlists; the row of playlists is under the first videos and shows the last one at once.
- Recommendations favor the sources you watch most, topic by topic, learn from how much of a video you watch rather than only from opening it, and keep trying other sources and new topics.
- Uninstalling a theme or language extension goes back to the look or language used before it.

### Fixed

- Searches that were stopped no longer leave files behind in the system's temporary folder.
- Compressing never overwrites a file, keeps the original unless the copy lasts as long, and resumes after a crash; cancelling one video leaves the others alone.
- The place reached in a video is saved under that video when switching to another.
- A Short no longer starts over when more are loaded behind it.
- Shortcuts with Ctrl, Alt or Cmd no longer trigger the player.
- A cancelled download stays cancelled while its source is still being asked.
- Some descriptions could freeze the page, and some dates could close the app.
- A compressed video keeps its subtitles, chapters and every audio track, and a video that would not get smaller is left as it is.
- An online video whose link expires goes on from the same place.
- A damaged video file says so instead of showing nothing.
- A subtitle that is replaced goes to the trash, and a subtitle turned off stays off.
- A search or another page closes what is playing instead of opening behind it.
- The window's buttons stay in reach at the smallest window size.
- Updating never offers to delete your videos.
- Home no longer takes far longer to load, or stays empty, after some refreshes.
- Sources whose streams need cookies or are encrypted, such as Niconico, play.
- A browser whose cookies cannot be read no longer stops public videos from playing, and Settings says why it cannot.
- Public Vimeo videos play without an account, unless they are copy-protected.

## 0.2.0 (beta) - 2026-12-20

First public beta.
