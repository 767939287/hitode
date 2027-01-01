package org.hitode.launcher

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder

/** Keeps the current player process eligible for playback while the screen is locked. */
class LockscreenPlaybackService : Service() {
    companion object {
        const val STOP = "org.hitode.launcher.STOP_LOCKSCREEN_PLAYBACK"
        const val READY = "org.hitode.launcher.LOCKSCREEN_PLAYBACK_READY"
        const val FAILED = "org.hitode.launcher.LOCKSCREEN_PLAYBACK_FAILED"
        const val CHANNEL = "lockscreen_playback"
        private const val NOTIFICATION = 7301
        var running = false
            private set
        // Game-scoped, not Activity-scoped: Android can recreate the UI while the game survives.
        var armedForGame = false
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) {
            armedForGame = false
            sendBroadcast(Intent(STOP).setPackage(packageName))
            stopSelf()
            return START_NOT_STICKY
        }
        try {
            val manager = getSystemService(NotificationManager::class.java)
            manager.createNotificationChannel(NotificationChannel(
                CHANNEL, getString(R.string.lockscreen_playback), NotificationManager.IMPORTANCE_LOW,
            ))
            val stop = PendingIntent.getService(this, 0, Intent(this, javaClass).setAction(STOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val notification = Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle(getString(R.string.lockscreen_playback))
                .setContentText(getString(R.string.lockscreen_playback_notification))
                .setOnlyAlertOnce(true)
                .setOngoing(true)
                .setDeleteIntent(stop)
                .addAction(Notification.Action.Builder(null, getString(R.string.stop_lockscreen_playback), stop).build())
                .build()
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            check((foregroundServiceType and ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK) != 0)
            running = true
            sendBroadcast(Intent(READY).setPackage(packageName))
        } catch (error: RuntimeException) {
            android.util.Log.w("Hitode", "Cannot promote lock screen playback service", error)
            sendBroadcast(Intent(FAILED).setPackage(packageName))
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        armedForGame = false
        sendBroadcast(Intent(STOP).setPackage(packageName))
        stopSelf()
    }

    override fun onDestroy() {
        running = false
        super.onDestroy()
    }
}
