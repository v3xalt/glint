use std::ffi::{CString, c_void};
use std::os::raw::c_char;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use ym_api::Track;
use ym_audio::Engine;

use crate::platform::{Command, Status};
use crate::store::Repeat;

static ENGINE: Mutex<Weak<Engine>> = Mutex::new(Weak::new());

pub(crate) fn register_engine(engine: Engine) -> Arc<Engine> {
    let engine = Arc::new(engine);
    if let Ok(mut slot) = ENGINE.lock() {
        *slot = Arc::downgrade(&engine);
    }
    engine
}

type CommandSink = Arc<dyn Fn(Command) + Send + Sync>;

static SINK: OnceLock<Mutex<Option<CommandSink>>> = OnceLock::new();
static PENDING_DEEP_LINK: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn take_pending_deep_link() -> Option<String> {
    PENDING_DEEP_LINK.lock().ok().and_then(|mut slot| slot.take())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_orphytype_glint_GlintApp_nativeOnDeepLink(env: *mut jni_sys::JNIEnv, _obj: jni_sys::jobject, url: jni_sys::jstring) {
    if env.is_null() || url.is_null() {
        return;
    }
    let parsed = unsafe {
        let Some(get_utf) = (**env).GetStringUTFChars else { return };
        let Some(rel_utf) = (**env).ReleaseStringUTFChars else { return };
        let ptr = get_utf(env, url, std::ptr::null_mut());
        if ptr.is_null() {
            return;
        }
        let text = std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned();
        rel_utf(env, url, ptr);
        text
    };
    if parsed.trim().is_empty() {
        return;
    }
    let has_sink = sink_cell().lock().ok().is_some_and(|g| g.is_some());
    if has_sink {
        dispatch(Command::OpenUrl(parsed));
    } else if let Ok(mut slot) = PENDING_DEEP_LINK.lock() {
        *slot = Some(parsed);
    }
}

fn sink_cell() -> &'static Mutex<Option<CommandSink>> {
    SINK.get_or_init(|| Mutex::new(None))
}

fn dispatch(cmd: Command) {
    let cb = sink_cell().lock().ok().and_then(|g| g.clone());
    if let Some(cb) = cb {
        cb(cmd);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_orphytype_glint_GlintMediaService_nativeOnCommand(_env: *mut c_void, _class: *mut c_void, code: i32, arg: i64) {
    if let Some(engine) = ENGINE.lock().ok().and_then(|slot| slot.upgrade()) {
        match code {
            1 => engine.play(),
            2 | 6 => engine.pause(),
            8 => engine.refresh_output(),
            _ => {}
        }
    }
    let cmd = match code {
        1 => Command::Play,
        2 => Command::Pause,
        3 => Command::Toggle,
        4 => Command::Next,
        5 => Command::Prev,
        6 => Command::Stop,
        7 => Command::Seek(arg.max(0) as u64),
        9 => Command::Like,
        10 => Command::CycleRepeat,
        11 => Command::Dislike,
        _ => return,
    };
    dispatch(cmd);
}

unsafe fn log_warning(env: *mut jni_sys::JNIEnv, msg: &str) {
    unsafe {
        let Some(find_class) = (**env).FindClass else { return };
        let Some(get_static) = (**env).GetStaticMethodID else { return };
        let Some(new_utf) = (**env).NewStringUTF else { return };
        let Some(call_static_int) = (**env).CallStaticIntMethod else { return };
        let cls = find_class(env, b"android/util/Log\0".as_ptr().cast::<c_char>());
        if cls.is_null() {
            if let Some(exc_clear) = (**env).ExceptionClear {
                exc_clear(env);
            }
            return;
        }
        let mid = get_static(env, cls, b"w\0".as_ptr().cast::<c_char>(), b"(Ljava/lang/String;Ljava/lang/String;)I\0".as_ptr().cast::<c_char>());
        if !mid.is_null() {
            let tag = new_utf(env, b"GlintMedia\0".as_ptr().cast::<c_char>());
            let clean = msg.replace('\0', "");
            let text = match CString::new(clean) {
                Ok(cstr) => new_utf(env, cstr.as_ptr()),
                Err(_) => std::ptr::null_mut(),
            };
            if !tag.is_null() && !text.is_null() {
                let _ = call_static_int(env, cls, mid, tag, text);
            }
            if let Some(exc_check) = (**env).ExceptionCheck
                && exc_check(env) != 0
                && let Some(exc_clear) = (**env).ExceptionClear
            {
                exc_clear(env);
            }
            if let Some(del_local) = (**env).DeleteLocalRef {
                if !tag.is_null() {
                    del_local(env, tag as jni_sys::jobject);
                }
                if !text.is_null() {
                    del_local(env, text as jni_sys::jobject);
                }
            }
        } else if let Some(exc_clear) = (**env).ExceptionClear {
            exc_clear(env);
        }
        if let Some(del_local) = (**env).DeleteLocalRef {
            del_local(env, cls as jni_sys::jobject);
        }
    }
}

fn with_app_jni(f: impl FnOnce(*mut jni_sys::JNIEnv, jni_sys::jobject, jni_sys::jclass)) {
    let ctx = ndk_context::android_context();
    let vm = ctx.vm().cast::<jni_sys::JavaVM>();
    let app = ctx.context() as jni_sys::jobject;
    if vm.is_null() || app.is_null() {
        return;
    }
    unsafe {
        let Some(get_env) = (**vm).GetEnv else { return };
        let mut env_ptr: *mut c_void = std::ptr::null_mut();
        let mut attached = false;
        let status = get_env(vm, &mut env_ptr, jni_sys::JNI_VERSION_1_6);
        if status == jni_sys::JNI_EDETACHED {
            let Some(attach) = (**vm).AttachCurrentThread else { return };
            if attach(vm, &mut env_ptr, std::ptr::null_mut()) != jni_sys::JNI_OK {
                return;
            }
            attached = true;
        } else if status != jni_sys::JNI_OK {
            return;
        }
        let env = env_ptr.cast::<jni_sys::JNIEnv>();
        if !env.is_null()
            && let Some(get_cls) = (**env).GetObjectClass
        {
            let cls = get_cls(env, app);
            if !cls.is_null() {
                f(env, app, cls);
                if let Some(exc_check) = (**env).ExceptionCheck
                    && exc_check(env) != 0
                    && let Some(exc_clear) = (**env).ExceptionClear
                {
                    exc_clear(env);
                    log_warning(env, "JNI exception in Android media bridge");
                }
                if let Some(del_local) = (**env).DeleteLocalRef {
                    del_local(env, cls as jni_sys::jobject);
                }
            }
        }
        if attached && let Some(detach) = (**vm).DetachCurrentThread {
            let _ = detach(vm);
        }
    }
}

unsafe fn to_jstring(env: *mut jni_sys::JNIEnv, s: &str) -> jni_sys::jstring {
    let clean = s.replace('\0', "");
    let Ok(cstr) = CString::new(clean) else {
        return std::ptr::null_mut();
    };
    unsafe {
        let Some(new_utf) = (**env).NewStringUTF else {
            return std::ptr::null_mut();
        };
        new_utf(env, cstr.as_ptr())
    }
}

pub struct AndroidSession {
    current_id: Option<String>,
    playing: bool,
    pos_ms: u64,
    can_next: bool,
    liked: bool,
    disliked: bool,
    repeat: i32,
}

impl AndroidSession {
    pub fn start(on_command: CommandSink) -> Option<Self> {
        if let Ok(mut g) = sink_cell().lock() {
            *g = Some(on_command);
        }
        Some(Self { current_id: None, playing: false, pos_ms: 0, can_next: true, liked: false, disliked: false, repeat: 0 })
    }

    fn push_state(&self) {
        let playing: jni_sys::jint = i32::from(self.playing);
        let pos: jni_sys::jlong = self.pos_ms as jni_sys::jlong;
        let can_next: jni_sys::jint = i32::from(self.can_next);
        let liked: jni_sys::jint = i32::from(self.liked);
        let disliked: jni_sys::jint = i32::from(self.disliked);
        let repeat: jni_sys::jint = self.repeat;
        with_app_jni(|env, app, cls| unsafe {
            let Some(get_mid) = (**env).GetMethodID else { return };
            let Some(call_void) = (**env).CallVoidMethod else { return };
            let mid = get_mid(env, cls, b"mediaUpdateState\0".as_ptr().cast::<c_char>(), b"(ZJZZZI)V\0".as_ptr().cast::<c_char>());
            if mid.is_null() {
                log_warning(env, "mediaUpdateState method missing");
                return;
            }
            call_void(env, app, mid, playing, pos, can_next, liked, disliked, repeat);
        });
    }

    pub fn track(&mut self, t: &Track) {
        self.current_id = Some(t.id.clone());
        let title = t.full_title();
        let artist = t.artists_line();
        let album = t.albums.first().map(|a| a.title.as_str()).unwrap_or("");
        let dur_ms = t.duration_ms.unwrap_or(0) as jni_sys::jlong;
        with_app_jni(|env, app, cls| unsafe {
            let Some(get_mid) = (**env).GetMethodID else { return };
            let Some(call_void) = (**env).CallVoidMethod else { return };
            let mid = get_mid(env, cls, b"mediaUpdateTrack\0".as_ptr().cast::<c_char>(), b"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V\0".as_ptr().cast::<c_char>());
            if mid.is_null() {
                log_warning(env, "mediaUpdateTrack method missing");
                return;
            }
            let j_title = to_jstring(env, &title);
            let j_artist = to_jstring(env, &artist);
            let j_album = to_jstring(env, album);
            if !j_title.is_null() && !j_artist.is_null() && !j_album.is_null() {
                call_void(env, app, mid, j_title, j_artist, j_album, dur_ms);
            }
            if let Some(del_local) = (**env).DeleteLocalRef {
                if !j_title.is_null() {
                    del_local(env, j_title as jni_sys::jobject);
                }
                if !j_artist.is_null() {
                    del_local(env, j_artist as jni_sys::jobject);
                }
                if !j_album.is_null() {
                    del_local(env, j_album as jni_sys::jobject);
                }
            }
        });
    }

    pub fn clear(&mut self) {
        self.current_id = None;
        self.playing = false;
        self.pos_ms = 0;
        self.liked = false;
        self.disliked = false;
        self.repeat = 0;
        with_app_jni(|env, app, cls| unsafe {
            let Some(get_mid) = (**env).GetMethodID else { return };
            let Some(call_void) = (**env).CallVoidMethod else { return };
            let mid = get_mid(env, cls, b"mediaClear\0".as_ptr().cast::<c_char>(), b"()V\0".as_ptr().cast::<c_char>());
            if mid.is_null() {
                log_warning(env, "mediaClear method missing");
                return;
            }
            call_void(env, app, mid);
        });
    }

    pub fn status(&mut self, status: Status) {
        let playing = matches!(status, Status::Playing | Status::Changing);
        if self.playing != playing {
            self.playing = playing;
            self.push_state();
        }
    }

    pub fn buttons(&mut self, has_next: bool) {
        if self.can_next != has_next {
            self.can_next = has_next;
            self.push_state();
        }
    }

    pub fn like_repeat(&mut self, liked: bool, disliked: bool, repeat: Repeat) {
        let repeat = match repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        if self.liked != liked || self.disliked != disliked || self.repeat != repeat {
            self.liked = liked;
            self.disliked = disliked;
            self.repeat = repeat;
            self.push_state();
        }
    }

    pub fn timeline(&mut self, pos_ms: u64, _dur_ms: u64) {
        self.pos_ms = pos_ms;
        self.push_state();
    }

    pub fn cover(&mut self, track_id: &str, png: Vec<u8>) {
        if self.current_id.as_deref() != Some(track_id) || png.is_empty() {
            return;
        }
        with_app_jni(|env, app, cls| unsafe {
            let Some(get_mid) = (**env).GetMethodID else { return };
            let Some(call_void) = (**env).CallVoidMethod else { return };
            let Some(new_arr) = (**env).NewByteArray else { return };
            let Some(set_region) = (**env).SetByteArrayRegion else { return };
            let mid = get_mid(env, cls, b"mediaUpdateCover\0".as_ptr().cast::<c_char>(), b"([B)V\0".as_ptr().cast::<c_char>());
            if mid.is_null() {
                log_warning(env, "mediaUpdateCover method missing");
                return;
            }
            let len = png.len() as jni_sys::jsize;
            let arr = new_arr(env, len);
            if !arr.is_null() {
                set_region(env, arr, 0, len, png.as_ptr().cast::<jni_sys::jbyte>());
                call_void(env, app, mid, arr);
                if let Some(del_local) = (**env).DeleteLocalRef {
                    del_local(env, arr as jni_sys::jobject);
                }
            }
        });
    }
}

pub(crate) fn install_apk(path: &std::path::Path) -> bool {
    let Some(path_str) = path.to_str() else {
        return false;
    };
    let mut launched = false;
    with_app_jni(|env, app, cls| unsafe {
        let Some(get_mid) = (**env).GetMethodID else { return };
        let Some(call_bool) = (**env).CallBooleanMethod else { return };
        let mid = get_mid(env, cls, b"installApk\0".as_ptr().cast::<c_char>(), b"(Ljava/lang/String;)Z\0".as_ptr().cast::<c_char>());
        if mid.is_null() {
            return;
        }
        let j_path = to_jstring(env, path_str);
        if !j_path.is_null() {
            launched = call_bool(env, app, mid, j_path) != 0;
            if let Some(del_local) = (**env).DeleteLocalRef {
                del_local(env, j_path as jni_sys::jobject);
            }
        }
    });
    launched
}

impl Drop for AndroidSession {
    fn drop(&mut self) {
        self.clear();
        if let Ok(mut g) = sink_cell().lock() {
            *g = None;
        }
    }
}

pub fn init_android_context(env: *mut jni_sys::JNIEnv, context: jni_sys::jobject) {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if env.is_null() || context.is_null() {
            return;
        }
        unsafe {
            let mut vm: *mut jni_sys::JavaVM = std::ptr::null_mut();
            let Some(get_vm) = (**env).GetJavaVM else { return };
            if get_vm(env, &mut vm) != jni_sys::JNI_OK || vm.is_null() {
                return;
            }
            let Some(new_global) = (**env).NewGlobalRef else { return };
            let global_ctx = new_global(env, context);
            if !global_ctx.is_null() {
                ndk_context::initialize_android_context(vm.cast(), global_ctx.cast());
            }
        }
    });
}

pub fn vibrate(duration_ms: i32, amplitude: i32) {
    let ctx = ndk_context::android_context();
    let vm = ctx.vm().cast::<jni_sys::JavaVM>();
    let app = ctx.context() as jni_sys::jobject;
    if vm.is_null() || app.is_null() {
        return;
    }
    unsafe {
        let Some(get_env) = (**vm).GetEnv else { return };
        let mut env_ptr: *mut c_void = std::ptr::null_mut();
        let mut attached = false;
        let status = get_env(vm, &mut env_ptr, jni_sys::JNI_VERSION_1_6);
        if status == jni_sys::JNI_EDETACHED {
            let Some(attach) = (**vm).AttachCurrentThread else { return };
            if attach(vm, &mut env_ptr, std::ptr::null_mut()) != jni_sys::JNI_OK {
                return;
            }
            attached = true;
        } else if status != jni_sys::JNI_OK {
            return;
        }
        let env = env_ptr.cast::<jni_sys::JNIEnv>();
        if !env.is_null()
            && let Some(get_cls) = (**env).GetObjectClass
            && let Some(get_mid) = (**env).GetMethodID
            && let Some(call_void) = (**env).CallVoidMethod
        {
            let cls = get_cls(env, app);
            if !cls.is_null() {
                let mid = get_mid(env, cls, b"haptic\0".as_ptr().cast::<c_char>(), b"(II)V\0".as_ptr().cast::<c_char>());
                if !mid.is_null() {
                    call_void(env, app, mid, duration_ms as jni_sys::jint, amplitude as jni_sys::jint);
                }
                if let Some(exc_check) = (**env).ExceptionCheck
                    && exc_check(env) != 0
                    && let Some(exc_clear) = (**env).ExceptionClear
                {
                    exc_clear(env);
                }
                if let Some(del_local) = (**env).DeleteLocalRef {
                    del_local(env, cls as jni_sys::jobject);
                }
            }
        }
        if attached && let Some(detach) = (**vm).DetachCurrentThread {
            let _ = detach(vm);
        }
    }
}
