package io.github.orphytype.glint

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.os.SystemClock
import android.util.Log

/**
 * Foreground playback service exposing Glint to Android's system media controls
 * (notification shade, lockscreen player, Quick Settings, and Bluetooth/headset buttons).
 */
class GlintMediaService : Service() {

    private var mediaSession: MediaSession? = null

    private val audio by lazy { getSystemService(AudioManager::class.java) }
    private var hasFocus = false
    private var resumeOnGain = false
    private val focus by lazy {
        AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build())
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener { change -> onFocusChange(change) }
            .build()
    }

    private val outputs = object : AudioDeviceCallback() {
        private var initial = true

        override fun onAudioDevicesAdded(devices: Array<out AudioDeviceInfo>) {
            // Registration first delivers an inventory of devices already connected.
            if (initial) {
                initial = false
                return
            }
            if (devices.any { it.isSink }) sendCommand(CMD_REFRESH_OUTPUT, 0L)
        }

        override fun onAudioDevicesRemoved(devices: Array<out AudioDeviceInfo>) {
            if (devices.any { it.isSink }) sendCommand(CMD_REFRESH_OUTPUT, 0L)
        }
    }

    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                pausePlayback(false)
            }
        }
    }

    private fun abandonFocus() {
        val requested = hasFocus || resumeOnGain
        hasFocus = false
        resumeOnGain = false
        if (requested) audio?.abandonAudioFocusRequest(focus)
    }

    private fun requestFocus(): Boolean {
        if (!hasFocus) {
            hasFocus = audio?.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        }
        return hasFocus
    }

    private fun sendCommand(code: Int, arg: Long = 0L) {
        try {
            nativeOnCommand(code, arg)
        } catch (e: Throwable) {
            Log.w("GlintMedia", "nativeOnCommand($code) failed", e)
        }
    }

    private fun playPlayback() {
        if (!requestFocus()) return
        resumeOnGain = false
        cachedPlaying = true
        sendCommand(CMD_PLAY, 0L)
        applyCurrent()
    }

    private fun pausePlayback(transient: Boolean) {
        if (transient) {
            resumeOnGain = cachedPlaying || resumeOnGain
            hasFocus = false
        } else {
            abandonFocus()
        }
        cachedPlaying = false
        sendCommand(CMD_PAUSE, 0L)
        applyCurrent()
    }

    private fun onFocusChange(change: Int) {
        if (instance !== this) return
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> if (resumeOnGain) {
                hasFocus = true
                playPlayback()
            }
            AudioManager.AUDIOFOCUS_LOSS -> pausePlayback(false)
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT,
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> pausePlayback(true)
        }
    }

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
        val session = MediaSession(this, "GlintMediaSession")
        session.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = playPlayback()
            override fun onPause() = pausePlayback(false)
            override fun onSkipToNext() = sendCommand(CMD_NEXT, 0L)
            override fun onSkipToPrevious() = sendCommand(CMD_PREV, 0L)
            override fun onStop() {
                cachedPlaying = false
                abandonFocus()
                sendCommand(CMD_STOP, 0L)
            }
            override fun onSeekTo(pos: Long) = sendCommand(CMD_SEEK, pos.coerceAtLeast(0L))
            override fun onCustomAction(action: String, extras: Bundle?) {
                when (action) {
                    ACTION_DISLIKE -> sendCommand(CMD_DISLIKE, 0L)
                    ACTION_LIKE -> sendCommand(CMD_LIKE, 0L)
                    ACTION_REPEAT -> sendCommand(CMD_REPEAT, 0L)
                    else -> Log.w("GlintMedia", "unhandled custom action: $action")
                }
            }
        })
        session.isActive = true
        mediaSession = session
        instance = this
        audio?.registerAudioDeviceCallback(outputs, null)
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(noisy, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(noisy, filter)
        }
        applyCurrent()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_PLAY -> playPlayback()
            ACTION_PAUSE -> pausePlayback(false)
            ACTION_NEXT -> sendCommand(CMD_NEXT, 0L)
            ACTION_PREV -> sendCommand(CMD_PREV, 0L)
            ACTION_DISLIKE -> sendCommand(CMD_DISLIKE, 0L)
            ACTION_LIKE -> sendCommand(CMD_LIKE, 0L)
            ACTION_REPEAT -> sendCommand(CMD_REPEAT, 0L)
            ACTION_STOP -> {
                sendCommand(CMD_STOP, 0L)
                stopMedia()
                return START_NOT_STICKY
            }
            else -> applyCurrent()
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        instance = null
        audio?.unregisterAudioDeviceCallback(outputs)
        unregisterReceiver(noisy)
        abandonFocus()
        mediaSession?.isActive = false
        mediaSession?.release()
        mediaSession = null
        super.onDestroy()
    }

    private fun likeIconRes(): Int = if (cachedLiked) R.drawable.ic_heart_filled else R.drawable.ic_heart_outline

    private fun likeLabel(): String = if (cachedLiked) "Unlike" else "Like"

    private fun dislikeIconRes(): Int = R.drawable.ic_media_dislike

    private fun dislikeLabel(): String = if (cachedDisliked) "Undislike" else "Dislike"

    fun applyCurrent() {
        val session = mediaSession ?: return
        val title = cachedTitle
        if (title.isEmpty()) {
            postNotification("Glint", "", false, null)
            return
        }
        val meta = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, cachedArtist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, cachedAlbum)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, cachedDurationMs)
        val bmp = cachedCover
        if (bmp != null) {
            meta.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, bmp)
            meta.putBitmap(MediaMetadata.METADATA_KEY_ART, bmp)
        }
        session.setMetadata(meta.build())

        var actions = PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SEEK_TO or
            PlaybackState.ACTION_STOP
        if (cachedCanNext) {
            actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
        }
        val pbState = when {
            cachedPlaying -> PlaybackState.STATE_PLAYING
            else -> PlaybackState.STATE_PAUSED
        }
        val dislikeAction = PlaybackState.CustomAction.Builder(
            ACTION_DISLIKE,
            dislikeLabel(),
            dislikeIconRes()
        ).build()
        val likeAction = PlaybackState.CustomAction.Builder(
            ACTION_LIKE,
            likeLabel(),
            likeIconRes()
        ).build()
        val state = PlaybackState.Builder()
            .setActions(actions)
            .addCustomAction(dislikeAction)
            .addCustomAction(likeAction)
            .setState(
                pbState,
                cachedPositionMs,
                if (cachedPlaying) 1.0f else 0.0f,
                SystemClock.elapsedRealtime()
            )
            .build()
        session.setPlaybackState(state)
        postNotification(title, cachedArtist, cachedPlaying, bmp)
        // Android 15+ requires a foreground service before a background focus request.
        if (cachedPlaying) {
            resumeOnGain = false
            if (!requestFocus()) pausePlayback(false)
        } else if (!resumeOnGain) {
            abandonFocus()
        }
    }

    fun stopMedia() {
        abandonFocus()
        try {
            mediaSession?.setPlaybackState(
                PlaybackState.Builder()
                    .setState(PlaybackState.STATE_STOPPED, 0L, 0.0f, SystemClock.elapsedRealtime())
                    .build()
            )
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (e: Throwable) {
            Log.w("GlintMedia", "stopMedia failed", e)
        }
        stopSelf()
    }

    private fun actionIntent(action: String, reqCode: Int): PendingIntent {
        val intent = Intent(this, GlintMediaService::class.java).setAction(action)
        return PendingIntent.getService(
            this,
            reqCode,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
    }

    @Suppress("DEPRECATION")
    private fun postNotification(title: String, artist: String, isPlaying: Boolean, cover: Bitmap?) {
        val session = mediaSession ?: return
        val launch = packageManager.getLaunchIntentForPackage(packageName)
        val contentIntent = launch?.let {
            PendingIntent.getActivity(
                this,
                0,
                it,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            )
        }
        val dislikeAction = Notification.Action.Builder(
            dislikeIconRes(),
            dislikeLabel(),
            actionIntent(ACTION_DISLIKE, 0)
        ).build()
        val prevAction = Notification.Action.Builder(
            R.drawable.ic_media_prev,
            "Previous",
            actionIntent(ACTION_PREV, 1)
        ).build()
        val playPauseAction = if (isPlaying) {
            Notification.Action.Builder(
                R.drawable.ic_media_pause,
                "Pause",
                actionIntent(ACTION_PAUSE, 2)
            ).build()
        } else {
            Notification.Action.Builder(
                R.drawable.ic_media_play,
                "Play",
                actionIntent(ACTION_PLAY, 2)
            ).build()
        }
        val nextAction = Notification.Action.Builder(
            R.drawable.ic_media_next,
            "Next",
            actionIntent(ACTION_NEXT, 3)
        ).build()
        val likeAction = Notification.Action.Builder(
            likeIconRes(),
            likeLabel(),
            actionIntent(ACTION_LIKE, 4)
        ).build()

        val smallIcon = R.drawable.ic_stat_glint
        val builder = Notification.Builder(this, CHANNEL_ID)
            .setContentTitle(title)
            .setContentText(artist)
            .setSmallIcon(smallIcon)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(isPlaying)
            .addAction(dislikeAction)
            .addAction(prevAction)
            .addAction(playPauseAction)
            .addAction(nextAction)
            .addAction(likeAction)
            .setStyle(
                Notification.MediaStyle()
                    .setMediaSession(session.sessionToken)
                    .setShowActionsInCompactView(1, 2, 3)
            )
        if (cover != null) {
            builder.setLargeIcon(cover)
        }
        if (contentIntent != null) {
            builder.setContentIntent(contentIntent)
        }
        val notif = builder.build()
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notif,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                )
            } else {
                startForeground(NOTIFICATION_ID, notif)
            }
        } catch (e: Throwable) {
            Log.w("GlintMedia", "startForeground failed", e)
            try {
                val nm = getSystemService(NotificationManager::class.java)
                nm?.notify(NOTIFICATION_ID, notif)
            } catch (fallbackError: Throwable) {
                Log.w("GlintMedia", "notification fallback failed", fallbackError)
            }
        }
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java) ?: return
            if (nm.getNotificationChannel(CHANNEL_ID) == null) {
                val ch = NotificationChannel(CHANNEL_ID, "Playback", NotificationManager.IMPORTANCE_LOW)
                ch.setShowBadge(false)
                ch.lockscreenVisibility = Notification.VISIBILITY_PUBLIC
                nm.createNotificationChannel(ch)
            }
        }
    }

    companion object {
        private const val CHANNEL_ID = "glint_playback"
        private const val NOTIFICATION_ID = 1001

        private const val ACTION_PLAY = "io.github.orphytype.glint.ACTION_PLAY"
        private const val ACTION_PAUSE = "io.github.orphytype.glint.ACTION_PAUSE"
        private const val ACTION_NEXT = "io.github.orphytype.glint.ACTION_NEXT"
        private const val ACTION_PREV = "io.github.orphytype.glint.ACTION_PREV"
        private const val ACTION_DISLIKE = "io.github.orphytype.glint.ACTION_DISLIKE"
        private const val ACTION_LIKE = "io.github.orphytype.glint.ACTION_LIKE"
        private const val ACTION_REPEAT = "io.github.orphytype.glint.ACTION_REPEAT"
        private const val ACTION_STOP = "io.github.orphytype.glint.ACTION_STOP"

        private const val CMD_PLAY = 1
        private const val CMD_PAUSE = 2
        private const val CMD_TOGGLE = 3
        private const val CMD_NEXT = 4
        private const val CMD_PREV = 5
        private const val CMD_STOP = 6
        private const val CMD_SEEK = 7
        private const val CMD_REFRESH_OUTPUT = 8
        private const val CMD_LIKE = 9
        private const val CMD_REPEAT = 10
        private const val CMD_DISLIKE = 11

        const val REPEAT_OFF = 0
        const val REPEAT_ALL = 1
        const val REPEAT_ONE = 2

        @Volatile
        var instance: GlintMediaService? = null
            private set

        @Volatile
        var cachedTitle: String = ""

        @Volatile
        var cachedArtist: String = ""

        @Volatile
        var cachedAlbum: String = ""

        @Volatile
        var cachedDurationMs: Long = 0L

        @Volatile
        var cachedCover: Bitmap? = null

        @Volatile
        var cachedPlaying: Boolean = false

        @Volatile
        var cachedPositionMs: Long = 0L

        @Volatile
        var cachedCanNext: Boolean = true

        @Volatile
        var cachedLiked: Boolean = false

        @Volatile
        var cachedDisliked: Boolean = false

        @Volatile
        var cachedRepeat: Int = REPEAT_OFF

        fun decodeCover(png: ByteArray?): Bitmap? {
            if (png == null || png.isEmpty()) return null
            return try {
                BitmapFactory.decodeByteArray(png, 0, png.size)
            } catch (e: Throwable) {
                Log.w("GlintMedia", "cover decode failed", e)
                null
            }
        }

        @JvmStatic
        external fun nativeOnCommand(code: Int, arg: Long)
    }
}
