// Ecclesia Time Planner — Android Native Alarm, Recovery, Live Updates & Glance Widget Scaffolding
// Implements AlarmManager.setAlarmClock(), BOOT_COMPLETED / TIME_SET / TIMEZONE_CHANGED /
// ApplicationStartInfo.wasForceStopped() recovery, Android 16 Notification.ProgressStyle
// promoted Live Updates, and a Jetpack Glance AppWidget stub.
//
// Privacy invariant: Rust's `ecclesia_time_platform::scheduler::redact_alert` redacts sensitive
// titles BEFORE passing payloads into Android PendingIntents, notifications, or widgets whenever
// `RedactedWhenLocked` + locked or `AlwaysPrivate` is active.

package dev.ecclesia.timeplanner.platform

import android.app.ActivityManager
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Column
import androidx.glance.layout.padding
import androidx.glance.text.Text
import androidx.glance.unit.dp

object EcclesiaAlarmConstants {
    const val ACTION_FIRE_ALARM = "dev.ecclesia.timeplanner.ACTION_FIRE_ALARM"
    const val ACTION_SNOOZE_ALARM = "dev.ecclesia.timeplanner.ACTION_SNOOZE_ALARM"
    const val ACTION_DISMISS_ALARM = "dev.ecclesia.timeplanner.ACTION_DISMISS_ALARM"

    const val EXTRA_ALERT_ID = "alert_id"
    const val EXTRA_ALERT_KIND = "kind"
    const val EXTRA_TITLE = "title"
    const val EXTRA_BODY = "body"
    const val EXTRA_SNOOZE_MINUTES = "snooze_minutes"
    const val EXTRA_REDACTED = "redacted"

    const val CHANNEL_ALARM = "ecclesia_exact_alarms"
    const val CHANNEL_LIVE_FOCUS = "ecclesia_live_focus"
    const val LIVE_UPDATE_NOTIFICATION_ID = 41001
}

/**
 * Mirrors `ecclesia_time_platform::os::android::AndroidAlarmClockSpec`.
 */
data class AlarmClockPayload(
    val requestCode: Int,
    val triggerAtUtcMs: Long,
    val alertId: String,
    val kind: String,
    val title: String,
    val body: String?,
    val snoozeMinutes: Int?,
    val isRedacted: Boolean,
    val deepLink: String
)

/**
 * Mirrors `ecclesia_time_platform::os::android::AndroidProgressSegment`.
 */
data class ProgressSegmentSpec(
    val label: String,
    val length: Int,
    val colorHex: String
)

/**
 * Mirrors `ecclesia_time_platform::os::android::AndroidProgressStyleUpdate`.
 */
data class LiveUpdatePayload(
    val shortCriticalText: String,
    val title: String,
    val subText: String,
    val progress: Int,
    val maxProgress: Int,
    val segments: List<ProgressSegmentSpec>
)

/**
 * Schedules exact alarms using `AlarmManager.setAlarmClock()` which bypasses Doze and displays
 * the system alarm icon on the lock screen.
 */
object EcclesiaAlarmScheduler {
    fun scheduleExactAlarmClock(context: Context, spec: AlarmClockPayload): Boolean {
        val alarmManager = context.getSystemService(AlarmManager::class.java) ?: return false

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && !alarmManager.canScheduleExactAlarms()) {
            return false
        }

        val fireIntent = Intent(context, EcclesiaAlarmReceiver::class.java).apply {
            action = EcclesiaAlarmConstants.ACTION_FIRE_ALARM
            putExtra(EcclesiaAlarmConstants.EXTRA_ALERT_ID, spec.alertId)
            putExtra(EcclesiaAlarmConstants.EXTRA_ALERT_KIND, spec.kind)
            putExtra(EcclesiaAlarmConstants.EXTRA_TITLE, spec.title)
            putExtra(EcclesiaAlarmConstants.EXTRA_BODY, spec.body ?: "")
            putExtra(EcclesiaAlarmConstants.EXTRA_SNOOZE_MINUTES, spec.snoozeMinutes ?: 0)
            putExtra(EcclesiaAlarmConstants.EXTRA_REDACTED, spec.isRedacted)
        }

        val firePending = PendingIntent.getBroadcast(
            context,
            spec.requestCode,
            fireIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val showIntent = Intent(Intent.ACTION_VIEW, Uri.parse(spec.deepLink)).apply {
            setPackage(context.packageName)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }

        val showPending = PendingIntent.getActivity(
            context,
            spec.requestCode,
            showIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val info = AlarmManager.AlarmClockInfo(spec.triggerAtUtcMs, showPending)
        alarmManager.setAlarmClock(info, firePending)
        return true
    }

    fun cancelExactAlarmClock(context: Context, requestCode: Int) {
        val alarmManager = context.getSystemService(AlarmManager::class.java) ?: return
        val intent = Intent(context, EcclesiaAlarmReceiver::class.java).apply {
            action = EcclesiaAlarmConstants.ACTION_FIRE_ALARM
        }
        val pending = PendingIntent.getBroadcast(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE
        )
        if (pending != null) {
            alarmManager.cancel(pending)
            pending.cancel()
        }
    }

    /**
     * Checks Android 15+ (API 35) `ApplicationStartInfo.wasForceStopped()` so the app can
     * immediately re-arm its exact alarm horizon after a user force-stop and inform the user.
     */
    fun wasRecentlyForceStopped(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            return false
        }
        val activityManager = context.getSystemService(ActivityManager::class.java) ?: return false
        val startInfos = activityManager.getHistoricalProcessStartReasons(1)
        return startInfos.firstOrNull()?.wasForceStopped() == true
    }
}

/**
 * Handles fired exact alarms and system lifecycle broadcasts (`BOOT_COMPLETED`, `TIME_SET`,
 * `TIMEZONE_CHANGED`) to trigger Rust horizon reconciliation.
 */
class EcclesiaAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        when (action) {
            EcclesiaAlarmConstants.ACTION_FIRE_ALARM -> {
                val alertId = intent.getStringExtra(EcclesiaAlarmConstants.EXTRA_ALERT_ID) ?: return
                val title = intent.getStringExtra(EcclesiaAlarmConstants.EXTRA_TITLE) ?: "Ecclesia Alarm"
                val body = intent.getStringExtra(EcclesiaAlarmConstants.EXTRA_BODY).orEmpty()
                postAlarmNotification(context, alertId, title, body)
            }

            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_TIME_CHANGED,
            Intent.ACTION_TIMEZONE_CHANGED -> {
                // Hand off to the Rust core FFI entrypoint to run `plan_android_recovery`
                // and re-register all upcoming AlarmManager.setAlarmClock() entries.
                dispatchRustRecoveryBridge(context, action)
            }
        }
    }

    private fun postAlarmNotification(
        context: Context,
        alertId: String,
        title: String,
        body: String
    ) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        ensureAlarmChannel(manager)

        val notification = NotificationCompat.Builder(context, EcclesiaAlarmConstants.CHANNEL_ALARM)
            .setSmallIcon(android.R.drawable.ic_lock_idle_alarm)
            .setContentTitle(title)
            .setContentText(body)
            .setCategory(NotificationCompat.CATEGORY_ALARM)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .build()

        manager.notify(alertId.hashCode(), notification)
    }

    private fun ensureAlarmChannel(manager: NotificationManager) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                EcclesiaAlarmConstants.CHANNEL_ALARM,
                "Ecclesia Alarms",
                NotificationManager.IMPORTANCE_HIGH
            ).apply {
                description = "Exact wake-up alarms and critical timer alerts."
                setBypassDnd(true)
            }
            manager.createNotificationChannel(channel)
        }
    }

    private fun dispatchRustRecoveryBridge(context: Context, broadcastAction: String) {
        // JNI bridge hook implemented by the mobile shell target:
        // EcclesiaNativeBridge.onAndroidRecoveryBroadcast(context.filesDir.absolutePath, broadcastAction)
        val _ = Pair(context.packageName, broadcastAction)
    }
}

/**
 * Builds Android 16 (API 36) `Notification.ProgressStyle` Promoted Live Updates for active
 * countdowns, Pomodoro blocks, and routines, with graceful fallback on earlier Android versions.
 */
object EcclesiaLiveUpdateBuilder {
    private const val ANDROID_16_API_LEVEL = 36

    fun postLiveCountdown(context: Context, payload: LiveUpdatePayload) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        ensureLiveChannel(manager)

        val notification = if (Build.VERSION.SDK_INT >= ANDROID_16_API_LEVEL) {
            buildAndroid16ProgressStyleNotification(context, payload)
        } else {
            NotificationCompat.Builder(context, EcclesiaAlarmConstants.CHANNEL_LIVE_FOCUS)
                .setSmallIcon(android.R.drawable.ic_menu_recent_history)
                .setContentTitle(payload.title)
                .setContentText(payload.subText)
                .setProgress(payload.maxProgress, payload.progress, false)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .build()
        }

        manager.notify(EcclesiaAlarmConstants.LIVE_UPDATE_NOTIFICATION_ID, notification)
    }

    private fun buildAndroid16ProgressStyleNotification(
        context: Context,
        payload: LiveUpdatePayload
    ): Notification {
        val style = Notification.ProgressStyle()
            .setProgress(payload.progress)
            .setStyledByProgress(true)

        val segments = payload.segments.map { segment ->
            Notification.ProgressStyle.Segment(segment.length)
                .setColor(Color.parseColor(segment.colorHex))
        }
        if (segments.isNotEmpty()) {
            style.setProgressSegments(segments)
        }

        return Notification.Builder(context, EcclesiaAlarmConstants.CHANNEL_LIVE_FOCUS)
            .setSmallIcon(android.R.drawable.ic_menu_recent_history)
            .setContentTitle(payload.title)
            .setContentText(payload.subText)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setRequestPromotedOngoing(true)
            .setShortCriticalText(payload.shortCriticalText)
            .setStyle(style)
            .build()
    }

    private fun ensureLiveChannel(manager: NotificationManager) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                EcclesiaAlarmConstants.CHANNEL_LIVE_FOCUS,
                "Ecclesia Live Countdown",
                NotificationManager.IMPORTANCE_DEFAULT
            ).apply {
                description = "Live promoted countdown progress for focus timers and routines."
            }
            manager.createNotificationChannel(channel)
        }
    }
}

/**
 * Jetpack Glance AppWidget stub rendering today's redacted/visible next timer or alarm.
 */
class EcclesiaTodayGlanceWidget : GlanceAppWidget() {
    override suspend fun provideGlance(context: Context, id: GlanceId) {
        provideContent {
            Column(modifier = GlanceModifier.padding(12.dp)) {
                Text(text = "ECCLESIA TIMER")
                Text(text = "Open Ecclesia Time Planner to sync active focus state.")
            }
        }
    }
}
