package io.github.orphytype.glint

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.util.Log
import java.io.File
import java.io.FileInputStream

class GlintApp : Application() {
    private val mainHandler = Handler(Looper.getMainLooper())

    private var lastHandledDeepLink: String? = null

    override fun onCreate() {
        super.onCreate()
        System.loadLibrary("glint")
        nativeInitAndroidContext(this)
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {
                deliverIntentUrl(activity.intent)
            }
            override fun onActivityResumed(activity: Activity) {
                deliverIntentUrl(activity.intent)
            }
            override fun onActivityStarted(activity: Activity) {}
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivityStopped(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })
    }

    private fun deliverIntentUrl(intent: Intent?) {
        if (intent?.action != Intent.ACTION_VIEW) return
        val url = intent.dataString ?: return
        if (url == lastHandledDeepLink) return
        if (url.startsWith("https://music.yandex.ru/") || url.startsWith("https://music.yandex.com/")) {
            lastHandledDeepLink = url
            intent.data = null
            nativeOnDeepLink(url)
        }
    }

    fun installApk(apkPath: String): Boolean {
        val file = File(apkPath)
        if (!file.isFile) return false
        if (!packageManager.canRequestPackageInstalls()) {
            mainHandler.post {
                try {
                    val intent = Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:$packageName"),
                    ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    startActivity(intent)
                } catch (_: Throwable) {
                }
            }
            return true
        }
        var session: PackageInstaller.Session? = null
        return try {
            val installer = packageManager.packageInstaller
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            params.setSize(file.length())
            params.setAppPackageName(packageName)
            val sessionId = installer.createSession(params)
            session = installer.openSession(sessionId)
            session.openWrite("glint-update.apk", 0L, file.length()).use { out ->
                FileInputStream(file).use { input ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val read = input.read(buf)
                        if (read <= 0) break
                        out.write(buf, 0, read)
                    }
                }
                session.fsync(out)
            }
            val callback = Intent(this, GlintInstallReceiver::class.java)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val pending = PendingIntent.getBroadcast(this, sessionId, callback, flags)
            session.commit(pending.intentSender)
            session.close()
            session = null
            true
        } catch (_: Throwable) {
            try {
                session?.abandon()
            } catch (_: Throwable) {
            }
            false
        }
    }

    fun haptic(durationMs: Int, amplitude: Int) {
        try {
            val vib = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val vm = getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
                vm?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
            }
            if (vib != null && vib.hasVibrator()) {
                val ms = durationMs.coerceIn(1, 150).toLong()
                val amp = amplitude.coerceIn(1, 255)
                vib.vibrate(VibrationEffect.createOneShot(ms, amp))
            }
        } catch (_: Throwable) {
        }
    }

    fun mediaUpdateTrack(title: String, artist: String, album: String, durationMs: Long) {
        GlintMediaService.cachedTitle = title
        GlintMediaService.cachedArtist = artist
        GlintMediaService.cachedAlbum = album
        GlintMediaService.cachedDurationMs = durationMs.coerceAtLeast(0L)
        GlintMediaService.cachedCover = null
        syncMediaService(startIfStopped = true)
    }

    fun mediaUpdateCover(coverPng: ByteArray) {
        val bmp = GlintMediaService.decodeCover(coverPng) ?: return
        GlintMediaService.cachedCover = bmp
        syncMediaService(startIfStopped = false)
    }

    fun mediaUpdateState(playing: Boolean, positionMs: Long, canNext: Boolean, liked: Boolean, disliked: Boolean, repeat: Int) {
        GlintMediaService.cachedPlaying = playing
        GlintMediaService.cachedPositionMs = positionMs.coerceAtLeast(0L)
        GlintMediaService.cachedCanNext = canNext
        GlintMediaService.cachedLiked = liked
        GlintMediaService.cachedDisliked = disliked
        GlintMediaService.cachedRepeat = repeat.coerceIn(
            GlintMediaService.REPEAT_OFF,
            GlintMediaService.REPEAT_ONE
        )
        syncMediaService(startIfStopped = playing && GlintMediaService.cachedTitle.isNotEmpty())
    }

    fun mediaClear() {
        GlintMediaService.cachedTitle = ""
        GlintMediaService.cachedArtist = ""
        GlintMediaService.cachedAlbum = ""
        GlintMediaService.cachedDurationMs = 0L
        GlintMediaService.cachedCover = null
        GlintMediaService.cachedPlaying = false
        GlintMediaService.cachedPositionMs = 0L
        GlintMediaService.cachedLiked = false
        GlintMediaService.cachedDisliked = false
        GlintMediaService.cachedRepeat = GlintMediaService.REPEAT_OFF
        mainHandler.post {
            GlintMediaService.instance?.stopMedia()
        }
    }

    private fun syncMediaService(startIfStopped: Boolean) {
        mainHandler.post {
            val svc = GlintMediaService.instance
            if (svc != null) {
                svc.applyCurrent()
            } else if (startIfStopped) {
                try {
                    val intent = Intent(this, GlintMediaService::class.java)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        startForegroundService(intent)
                    } else {
                        startService(intent)
                    }
                } catch (e: Throwable) {
                    Log.w("GlintMedia", "failed to start media service", e)
                }
            }
        }
    }

    private external fun nativeInitAndroidContext(context: Context)
    private external fun nativeOnDeepLink(url: String)
}
