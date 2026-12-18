# Lyrics priority

Before this branch, Glint asked a fixed set of lyrics sources, with lrc.red tied to the word-by-word highlight setting. This branch adds a **Lyrics priority** section to Playback settings where you choose which sources are asked and in what order. The first source with lyrics wins.

## Where to find it

Open Settings, switch to the **Player** tab, and scroll to **Lyrics priority**. The section note says "The first source with lyrics wins".

Each source is a row with an on/off switch and buttons to move it up or down:

- **Yandex Music**
- **lrc.red**
- **Spicy Lyrics**
- **Musixmatch**
- **LRCLIB**

All sources are on by default, in the order listed above. Turning a source off removes it from the search. The up and down buttons reorder the list, and the first row cannot move up and the last cannot move down. Changing a switch or the order reloads lyrics for the current track right away.

lrc.red is skipped while **Word-by-word highlight** is off, as it was before this branch. Turning lrc.red on in the list does not make it load word-timed lyrics when that setting is off.

## How sources are queried

Enabled sources are asked in the saved order. Glint still runs Yandex Music (or LRCLIB, when you put it ahead of Yandex Music) alongside the word-synced sources, so one blocked foreign host does not delay the rest. Answers are read in priority order:

1. A word-synced answer stops the search as soon as it arrives.
2. Otherwise the first synced answer is kept for later.
3. Plain lyrics are kept as a last resort, with the first plain answer in order winning if nothing synced is found.

A disabled source is not asked at all, so it sends no requests.

## Technical overview

- `crates/ym-api/src/lrc.rs` adds the `LyricsProvider` enum (`Yandex`, `Lrclib`, `LrcRed`, `SpicyLyrics`, `Musixmatch`) and `DEFAULT_ORDER`.
- `crates/ym-api/src/client/mod.rs` stores the active provider list on `Client` (`set_lyrics_providers`, `lyrics_providers`). It defaults to `DEFAULT_ORDER`.
- `crates/ym-api/src/client/lyrics.rs` reads lyrics using the configured providers and order. Yandex Music's LRC and TEXT endpoints and LRCLIB timeouts are factored into helpers, and disabled providers are skipped.
- `crates/glint/src/store/settings.rs` adds `lyrics_providers: Vec<LyricsProviderPref>`, where each entry holds a provider and whether it is enabled. The default list enables every provider. On load, duplicate providers are dropped, and older settings files without the field fall back to the full default list. `Settings::lyrics_provider_order` returns the enabled providers in order and keeps lrc.red gated on `word_lyrics`, matching the previous behavior.
- `crates/glint/src/app/runtime.rs` and `crates/glint/src/app/session.rs` push the settings list to the API client when settings apply, after login, and when restoring a session.
- `crates/glint/src/ui/settings/playback.rs` and `crates/glint/src/ui/settings/mod.rs` draw the new section and its labels. Translations are in `crates/glint/src/i18n.rs`.

There are no new dependencies or background tasks. Disabling a source only removes its request.

## Screenshots

English, in the Player settings tab:

![Lyrics priority section in Player settings](./screenshot.png)

Russian:

![Раздел «Приоритет источников текста» в настройках плеера](./screenshot.ru.png)
