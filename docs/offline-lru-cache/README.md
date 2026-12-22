# Audio cache limit

Lets you choose how much disk space the audio cache can use. Downloaded offline tracks are kept apart and are never evicted by this limit.

Before this change the cover and metadata cache had a fixed 128 MiB cap. The cache now also stores audio metadata, so the cap is a setting and can be raised or turned off.

## Settings

Open **Settings -> Storage** and find the **Audio cache limit** row under **Storage**. The segmented control offers:

- **Unlimited** (default): keeps every cached file.
- **512 MB**
- **1 GB**
- **2 GB**
- **4 GB**

The helper text under the row says that downloaded offline tracks are never removed. Changes apply immediately, without restarting the app. If the saved value is not one of the presets, it is shown as an extra option so it is not lost.

## How it works

- `crates/ym-audio/src/cache.rs`: `DiskCache` takes a runtime-adjustable limit through `set_max_bytes`. Writing past the limit schedules a background eviction thread that removes the least recently used files until usage drops to 7/8 of the limit. `0` means unlimited. Files owned by the offline download store (`audio-*`, `art-*`, `track-*`, `.dl-*`) are skipped when indexing and clearing the cache directory.
- `crates/glint/src/store/settings.rs`: adds `audio_cache_limit_mb: u64`, stored in MiB, with a default of `0` (unlimited). The field uses `#[serde(default)]`, so existing settings files load as Unlimited.
- `crates/glint/src/app/mod.rs` and `crates/glint/src/app/runtime.rs`: opens the cache with the saved limit and applies changes from `mark_settings_dirty` and `sync_settings_fields`.
- `crates/glint/src/ui/settings/storage.rs`: renders the segmented control. The size is shown in MB, or in GB for whole-gigabyte values.
- `crates/glint/src/i18n.rs`: English and Russian strings for the setting, its note, and the Unlimited option.

The limit is enforced in the background, so a large write only triggers eviction and returns. Memory use stays small: the directory index is loaded once on the first write or query and holds only path, size, and timestamp per file.

## Screenshots

![Audio cache limit in Storage settings](./screenshot.png)

![Audio cache limit in Storage settings in Russian](./screenshot-ru.png)
