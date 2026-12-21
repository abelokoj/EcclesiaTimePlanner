package org.ecclesiasoftlabs.timeplanner

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager

/**
 * Native Android launcher icon switcher toggling the 21 `<activity-alias>` entries
 * matching `ecclesia_time_platform::AppIconId::android_activity_alias()`.
 */
object EcclesiaIconSwitcher {
    private val ALL_ALIASES = listOf(
        ".LauncherWorldClockNumbered",
        ".LauncherDayPlannerNumbered",
        ".LauncherTimerNumbered",
        ".LauncherClassicHourglass",
        ".LauncherClassicAlarmClock",
        ".LauncherClassicFlipClock",
        ".LauncherConstellationsHourglass",
        ".LauncherSunriseAlarmClock",
        ".LauncherSpeedwayFlipClock",
        ".LauncherPaperChronometer",
        ".LauncherObsidianChronometer",
        ".LauncherFocusArcChronometer",
        ".LauncherTitaniumNavyChronometer",
        ".LauncherSandstoneEmeraldChronometer",
        ".LauncherBrassVaultHourglass",
        ".LauncherMeridianHourglass",
        ".LauncherClassicClockCalendar",
        ".LauncherClassicFocusChronometer",
        ".LauncherClassicHourglassCheck",
        ".LauncherClassicWorldClock",
        ".LauncherClassicSolarArch",
    )

    fun switchLauncherIcon(context: Context, targetAlias: String) {
        require(targetAlias in ALL_ALIASES) { "Unknown launcher alias: $targetAlias" }
        val pm = context.packageManager
        val pkg = context.packageName
        for (alias in ALL_ALIASES) {
            val state = if (alias == targetAlias) {
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED
            } else {
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED
            }
            pm.setComponentEnabledSetting(
                ComponentName(pkg, pkg + alias),
                state,
                PackageManager.DONT_KILL_APP,
            )
        }
    }
}
