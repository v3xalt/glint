//! The HTTP client. Every network call the app makes lives under `client/`, so "what does this
//! app send where" is answered in one module:
//!
//! * the OAuth token is attached to requests for `api.music.yandex.net` (see [`Client::api`])
//!   and to one request to Yandex's own sign-in service, `login.yandex.ru/info`, which says which
//!   picture the account uses (see [`Client::avatar`]); audio, lyrics, artwork, LRCLIB and
//!   lrc.red requests never carry it;
//! * lrc.red is asked only when the person has given a contact for its User-Agent (its terms
//!   require one); the track's title and artist go in the search query, nothing else does;
//! * redirects are followed only to Yandex hosts, `lrclib.net`, `lrc.red` and
//!   `raw.githubusercontent.com`, and URLs that came out of a response are checked against
//!   [`cover::is_trusted_host`] before they are fetched;
//! * bodies are size-limited, ids that end up in a URL path are validated;
//! * responses are parsed leniently: the service omits fields freely, so one odd element never
//!   costs the whole page.

mod catalog;
mod home;
mod lyrics;
mod media;
mod parse;
mod types;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use reqwest::header::{ACCEPT_LANGUAGE, AUTHORIZATION, HeaderValue, USER_AGENT};
use reqwest::{Method, RequestBuilder};
use serde_json::Value;

use crate::lrc::{Lyrics, LyricsProvider};
use crate::lrcred;
use crate::{Error, Result, cover};

pub use media::AudioResponse;
pub use types::{Likeable, Quality, SearchKind, StreamInfo, WaveEvent};

pub(crate) use parse::{as_id, from_value, https, iso8601, seg, unix_millis};

const API: &str = "https://api.music.yandex.net";
/// What the service expects its desktop client to call itself; every open-source client sends it.
const CLIENT_ID: &str = "YandexMusicDesktopAppWindows/5.29.1";
/// What the signed file-info and desktop wheel/rotor-session endpoints expect to be talking to.
pub(crate) const FILE_INFO_CLIENT: &str = "YandexMusicDesktopAppWindows/5.126.1";
const DESKTOP_DEVICE: &str = "manufacturer=; model=; uuid=7f2c9a10-4b8d-4e3a-9c5f-1a2b3c4d5e6f; os=win32; os_version=; device_id=7f2c9a104b8d4e3a9c5f1a2b3c4d5e6f; clid=0";
pub(super) const APP_UA: &str = concat!("Glint/", env!("CARGO_PKG_VERSION"), " (unofficial client)");

const MAX_JSON_BYTES: u64 = 64 << 20;
pub(super) const MAX_AUDIO_BYTES: u64 = 4 << 30;
pub(super) const MAX_IMAGE_BYTES: u64 = 16 << 20;
pub(super) const MAX_TEXT_BYTES: u64 = 4 << 20;
/// How many ids one batch request carries.
pub(super) const BATCH: usize = 100;
/// How many lrc.red answers to remember.
pub(super) const LRCRED_SEEN_MAX: usize = 64;

pub(super) struct Inner {
    pub(super) http: reqwest::Client,
    /// Pre-built sensitive `OAuth <token>` header so API requests avoid formatting/parsing per call.
    auth_header: RwLock<Option<HeaderValue>>,
    lang: RwLock<String>,
    /// The User-Agent for lrc.red; `None` keeps lrc.red switched off.
    pub(super) lrcred_ua: RwLock<Option<String>>,
    /// What lrc.red said for a track id this session, so a track is asked about once.
    pub(super) lrcred_seen: Mutex<HashMap<String, Option<Lyrics>>>,
    /// Optional Bearer key for `api.spicylyrics.org/v1/*` (`SPICY_LYRICS_API_KEY`).
    pub(super) spicy_key: RwLock<Option<String>>,
    /// Cached Musixmatch desktop usertoken and expiry instant.
    pub(super) mxm_token: Mutex<Option<(String, std::time::Instant)>>,
    /// Cooldown expiry for external lyrics providers that timed out or failed transport (e.g. without VPN).
    pub(super) blocked_until: Mutex<HashMap<&'static str, std::time::Instant>>,
    /// Which lyrics sources to ask, in priority order. Empty means none.
    pub(super) lyrics_providers: RwLock<Vec<LyricsProvider>>,
}

/// Cheap to clone; clones share the connection pool, the token and the language.
#[derive(Clone)]
pub struct Client {
    pub(super) inner: Arc<Inner>,
}

impl Client {
    pub fn new() -> Result<Client> {
        #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
        let mut builder =
            reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30)).pool_idle_timeout(Duration::from_secs(60)).redirect(
                reqwest::redirect::Policy::custom(|attempt| {
                    let next = attempt.url();
                    let trusted = cover::is_trusted_host(next.as_str())
                        || matches!(
                            next.host_str(),
                            Some("lrclib.net" | "lrc.red" | "api.spicylyrics.org" | "apic-desktop.musixmatch.com" | "api.musixmatch.com" | "raw.githubusercontent.com")
                        );
                    if attempt.previous().len() >= 5 {
                        attempt.error("too many redirects")
                    } else if trusted {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }),
            );
        #[cfg(target_os = "android")]
        {
            let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().map(|cert| reqwest::Certificate::from_der(cert.as_ref())).collect::<reqwest::Result<Vec<_>>>()?;
            builder = builder.tls_certs_only(roots);
        }
        let http = builder.build()?;
        let spicy_key = std::env::var("SPICY_LYRICS_API_KEY").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Ok(Client {
            inner: Arc::new(Inner {
                http,
                auth_header: RwLock::new(None),
                lang: RwLock::new("ru".into()),
                lrcred_ua: RwLock::new(None),
                lrcred_seen: Mutex::new(HashMap::new()),
                spicy_key: RwLock::new(spicy_key),
                mxm_token: Mutex::new(None),
                blocked_until: Mutex::new(HashMap::new()),
                lyrics_providers: RwLock::new(LyricsProvider::DEFAULT_ORDER.to_vec()),
            }),
        })
    }

    /// Sets (or clears) the OAuth token. Pass it through [`crate::auth::extract_token`] first.
    pub fn set_token(&self, token: Option<String>) {
        let header = token.filter(|t| !t.is_empty()).and_then(|t| {
            let mut value = HeaderValue::from_str(&format!("OAuth {t}")).ok()?;
            value.set_sensitive(true);
            Some(value)
        });
        *self.inner.auth_header.write().unwrap_or_else(PoisonError::into_inner) = header;
    }

    pub fn has_token(&self) -> bool {
        self.inner.auth_header.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// `"ru"` or `"en"`: the language the service writes playlist titles and the like in.
    pub fn set_language(&self, lang: &str) {
        *self.inner.lang.write().unwrap_or_else(PoisonError::into_inner) = lang.to_owned();
    }

    /// Turns word-by-word lyrics from lrc.red on or off. Its terms ask every client to send a
    /// User-Agent with a way to reach whoever runs it, so it stays off until `contact` (a link, an
    /// address) is given; an unusable contact switches it off too.
    pub fn set_lrcred_contact(&self, contact: Option<&str>) {
        let ua = contact.and_then(|c| lrcred::user_agent(env!("CARGO_PKG_VERSION"), c));
        *self.inner.lrcred_ua.write().unwrap_or_else(PoisonError::into_inner) = ua;
        self.inner.lrcred_seen.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn lrcred_enabled(&self) -> bool {
        self.inner.lrcred_ua.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// Sets which lyrics sources to ask and in what order. The first one that has lyrics of the
    /// best available quality wins; sources missing from the list are not asked.
    pub fn set_lyrics_providers(&self, providers: Vec<LyricsProvider>) {
        *self.inner.lyrics_providers.write().unwrap_or_else(PoisonError::into_inner) = providers;
    }

    /// The lyrics sources that will be asked, in priority order.
    pub fn lyrics_providers(&self) -> Vec<LyricsProvider> {
        self.inner.lyrics_providers.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn auth_header(&self) -> Option<HeaderValue> {
        self.inner.auth_header.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn auth_string(&self) -> Option<String> {
        self.auth_header()?.to_str().ok().map(str::to_owned)
    }

    /// A request to the music API: the only place the token is attached.
    pub(crate) fn api(&self, method: Method, path: &str) -> RequestBuilder {
        let lang = self.inner.lang.read().unwrap_or_else(PoisonError::into_inner).clone();
        let mut rb = self
            .inner
            .http
            .request(method, format!("{API}{path}"))
            .header(USER_AGENT, CLIENT_ID)
            .header("X-Yandex-Music-Client", CLIENT_ID)
            .header(ACCEPT_LANGUAGE, lang)
            .timeout(Duration::from_secs(25));
        if let Some(value) = self.auth_header() {
            rb = rb.header(AUTHORIZATION, value);
        }
        rb
    }

    /// A request to the desktop-only music endpoints (`/wheel/new`, `/rotor/session/*`), carrying
    /// the desktop client and device headers the service expects.
    pub(crate) fn desktop_api(&self, method: Method, path: &str) -> RequestBuilder {
        let lang = self.inner.lang.read().unwrap_or_else(PoisonError::into_inner).clone();
        let mut rb = self
            .inner
            .http
            .request(method, format!("{API}{path}"))
            .header(USER_AGENT, FILE_INFO_CLIENT)
            .header("X-Yandex-Music-Client", FILE_INFO_CLIENT)
            .header("X-Yandex-Music-Device", DESKTOP_DEVICE)
            .header("X-Yandex-Music-Without-Invocation-Info", "1")
            .header(ACCEPT_LANGUAGE, lang)
            .timeout(Duration::from_secs(25));
        if let Some(value) = self.auth_header() {
            rb = rb.header(AUTHORIZATION, value);
        }
        rb
    }

    async fn call_flex_once(&self, rb: RequestBuilder) -> Result<Value> {
        let resp = rb.send().await?;
        let status = resp.status().as_u16();
        let body = read_limited(resp, MAX_JSON_BYTES, |_, _| {}).await?;
        parse::parse_maybe_envelope(status, &String::from_utf8_lossy(&body))
    }

    /// Sends a request to an endpoint that may omit the outer `result` envelope; transient
    /// failures get one retry.
    pub(crate) async fn call_flex(&self, rb: RequestBuilder) -> Result<Value> {
        let again = rb.try_clone();
        match self.call_flex_once(rb).await {
            Err(e) if e.is_transient() => match again {
                Some(rb) => {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    self.call_flex_once(rb).await
                }
                None => Err(e),
            },
            other => other,
        }
    }

    async fn call_once(&self, rb: RequestBuilder) -> Result<Value> {
        let resp = rb.send().await?;
        let status = resp.status().as_u16();
        let body = read_limited(resp, MAX_JSON_BYTES, |_, _| {}).await?;
        parse::parse_envelope(status, &String::from_utf8_lossy(&body))
    }

    /// Sends the request and returns the envelope's `result`; transient failures get one retry.
    pub(crate) async fn call(&self, rb: RequestBuilder) -> Result<Value> {
        let again = rb.try_clone();
        match self.call_once(rb).await {
            Err(e) if e.is_transient() => match again {
                Some(rb) => {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    self.call_once(rb).await
                }
                None => Err(e),
            },
            other => other,
        }
    }

    pub(crate) async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let rb = self.api(Method::GET, path);
        self.call(if query.is_empty() { rb } else { rb.query(query) }).await
    }

    pub(crate) async fn post_form(&self, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        self.call(self.api(Method::POST, path).form(form)).await
    }

    /// A plain GET of a (checked) absolute URL, without credentials. When `timeout_secs` is `None`,
    /// the transfer relies on the client's connect and per-chunk read timeouts so multi-hour audio
    /// downloads are not cut short while bytes keep arriving.
    pub(super) async fn fetch(&self, url: &str, max: u64, timeout_secs: Option<u64>, mut progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>> {
        let mut req = self.inner.http.get(url).header(USER_AGENT, CLIENT_ID);
        if let Some(secs) = timeout_secs {
            req = req.timeout(Duration::from_secs(secs));
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Http { status: status.as_u16(), body: String::new() });
        }
        read_limited(resp, max, &mut progress).await
    }

    /// Streams a (checked) absolute URL straight to `path` on disk using a small 64 KiB buffer,
    /// decrypting `encraw` chunks on the fly when `cipher` is provided, and returning
    /// `(total_bytes, head_bytes)` without ever holding the whole audio file in RAM.
    pub(super) async fn fetch_to_file(&self, url: &str, max: u64, path: &std::path::Path, cipher: Option<crate::aes_ctr::Aes128Ctr>) -> Result<(u64, Vec<u8>)> {
        use std::io::Write as _;

        let resp = self.inner.http.get(url).header(USER_AGENT, CLIENT_ID).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Http { status: status.as_u16(), body: String::new() });
        }
        let total = resp.content_length();
        if total.is_some_and(|t| t > max) {
            return Err(Error::Api("response is too large".into()));
        }
        let file = std::fs::File::create(path).map_err(|e| Error::Api(e.to_string()))?;
        let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
        let mut resp = resp;
        let mut written = 0u64;
        let mut head = Vec::with_capacity(4096);
        let mut scratch = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if written.saturating_add(chunk.len() as u64) > max {
                drop(writer);
                let _ = std::fs::remove_file(path);
                return Err(Error::Api("response is too large".into()));
            }
            let plain: &[u8] = if let Some(c) = cipher {
                scratch.clear();
                scratch.extend_from_slice(&chunk);
                c.apply_at(written, &mut scratch);
                &scratch
            } else {
                &chunk
            };
            if head.len() < 4096 {
                let take = (4096 - head.len()).min(plain.len());
                head.extend_from_slice(&plain[..take]);
            }
            if let Err(e) = writer.write_all(plain) {
                drop(writer);
                let _ = std::fs::remove_file(path);
                return Err(Error::Api(e.to_string()));
            }
            written += plain.len() as u64;
        }
        if let Err(e) = writer.flush() {
            let _ = std::fs::remove_file(path);
            return Err(Error::Api(e.to_string()));
        }
        Ok((written, head))
    }

    pub(crate) async fn fetch_text(&self, url: &str) -> Result<String> {
        let bytes = self.fetch(url, MAX_TEXT_BYTES, Some(20), |_, _| {}).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

pub(super) async fn read_limited(mut resp: reqwest::Response, max: u64, mut progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>> {
    let total = resp.content_length();
    if total.is_some_and(|t| t > max) {
        return Err(Error::Api("response is too large".into()));
    }
    let mut buf = Vec::with_capacity(total.unwrap_or(8 << 10).min(32 << 20) as usize);
    while let Some(chunk) = resp.chunk().await? {
        if buf.len() as u64 + chunk.len() as u64 > max {
            return Err(Error::Api("response is too large".into()));
        }
        buf.extend_from_slice(&chunk);
        progress(buf.len() as u64, total);
    }
    Ok(buf)
}
