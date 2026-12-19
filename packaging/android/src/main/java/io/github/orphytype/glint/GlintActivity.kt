package io.github.orphytype.glint

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.util.Log
import dev.rune.RuneActivity

class GlintActivity : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestNotificationPermission()
    }

    private fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33) return
        try {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
                return
            }
            val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            if (prefs.getBoolean(KEY_NOTIFICATIONS_REQUESTED, false)) return
            prefs.edit().putBoolean(KEY_NOTIFICATIONS_REQUESTED, true).apply()
            requestPermissions(
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                REQUEST_POST_NOTIFICATIONS
            )
        } catch (e: Throwable) {
            Log.w("GlintMedia", "POST_NOTIFICATIONS request failed", e)
        }
    }

    companion object {
        private const val PREFS_NAME = "glint_permissions"
        private const val KEY_NOTIFICATIONS_REQUESTED = "post_notifications_requested"
        private const val REQUEST_POST_NOTIFICATIONS = 1001
    }
}
