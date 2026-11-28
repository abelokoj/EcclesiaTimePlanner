// Ecclesia Time Planner — iOS Native Extension Bridge Scaffolding
// Dual-path alarm scheduling (iOS 26+ AlarmKit with iOS 16–18 UNUserNotificationCenter fallback),
// ActivityKit Dynamic Island Live Activity state, and WidgetKit Today/Timer widget entry.
//
// Privacy invariant: Rust's `ecclesia_time_platform::scheduler::redact_alert` MUST redact sensitive
// titles BEFORE serializing payloads across FFI or App Group storage whenever `RedactedWhenLocked`
// + locked or `AlwaysPrivate` is active.

import Foundation
import SwiftUI
import UserNotifications

#if canImport(ActivityKit)
import ActivityKit
#endif

#if canImport(AppIntents)
import AppIntents
#endif

#if canImport(WidgetKit)
import WidgetKit
#endif

#if canImport(AlarmKit)
import AlarmKit
#endif

// MARK: - Shared FFI / App Group Payload Models

/// Mirrors `ecclesia_time_platform::os::ios::IosActivityKitState`.
public struct EcclesiaActivityStateDTO: Codable, Hashable, Sendable {
    public let modeLabel: String
    public let displayTitle: String
    public let targetEpochSeconds: Int64?
    public let isPaused: Bool
    public let progressPerMille: UInt16
    public let accentHex: String

    enum CodingKeys: String, CodingKey {
        case modeLabel = "mode_label"
        case displayTitle = "display_title"
        case targetEpochSeconds = "target_epoch_seconds"
        case isPaused = "is_paused"
        case progressPerMille = "progress_per_mille"
        case accentHex = "accent_hex"
    }
}

/// Mirrors `ecclesia_time_platform::os::ios::IosAlarmKitPayload`.
public struct EcclesiaAlarmPayloadDTO: Codable, Hashable, Sendable {
    public let alarmId: String
    public let fireAtUtcMs: Int64
    public let title: String
    public let snoozeMinutes: UInt16?
    public let tintHex: String

    enum CodingKeys: String, CodingKey {
        case alarmId = "alarm_id"
        case fireAtUtcMs = "fire_at_utc_ms"
        case title
        case snoozeMinutes = "snooze_minutes"
        case tintHex = "tint_hex"
    }
}

// MARK: - App Intents for AlarmKit & Live Activity Controls

#if canImport(AppIntents)
@available(iOS 16.0, *)
public struct StopEcclesiaAlarmIntent: LiveActivityIntent {
    public static var title: LocalizedStringResource = "Stop Ecclesia Alarm"
    public static var openAppWhenRun: Bool = false

    @Parameter(title: "Alarm Identifier")
    public var alarmId: String

    public init() {
        self.alarmId = ""
    }

    public init(alarmId: String) {
        self.alarmId = alarmId
    }

    public func perform() async throws -> some IntentResult {
        NotificationCenter.default.post(
            name: Notification.Name("dev.ecclesia.timeplanner.alarmStopped"),
            object: nil,
            userInfo: ["alarm_id": alarmId]
        )
        return .result()
    }
}

@available(iOS 16.0, *)
public struct SnoozeEcclesiaAlarmIntent: LiveActivityIntent {
    public static var title: LocalizedStringResource = "Snooze Ecclesia Alarm"
    public static var openAppWhenRun: Bool = false

    @Parameter(title: "Alarm Identifier")
    public var alarmId: String

    @Parameter(title: "Snooze Minutes")
    public var snoozeMinutes: Int

    public init() {
        self.alarmId = ""
        self.snoozeMinutes = 9
    }

    public init(alarmId: String, snoozeMinutes: Int) {
        self.alarmId = alarmId
        self.snoozeMinutes = snoozeMinutes
    }

    public func perform() async throws -> some IntentResult {
        NotificationCenter.default.post(
            name: Notification.Name("dev.ecclesia.timeplanner.alarmSnoozed"),
            object: nil,
            userInfo: ["alarm_id": alarmId, "snooze_minutes": snoozeMinutes]
        )
        return .result()
    }
}
#endif

// MARK: - ActivityKit Dynamic Island Live Activity Attributes

#if canImport(ActivityKit)
@available(iOS 16.1, *)
public struct EcclesiaCountdownAttributes: ActivityAttributes {
    public struct ContentState: Codable, Hashable {
        public var modeLabel: String
        public var displayTitle: String
        public var targetDate: Date?
        public var isPaused: Bool
        public var progress: Double
        public var accentHex: String
    }

    public var sessionId: String
}
#endif

// MARK: - Dual-Path AlarmKit / UNUserNotificationCenter Bridge

public final class EcclesiaAlarmKitBridge: @unchecked Sendable {
    public static let shared = EcclesiaAlarmKitBridge()
    public static let unNotificationSlotCap = 64

    private init() {}

    /// Schedules a pre-redacted alert using iOS 26+ AlarmKit when available, falling back cleanly
    /// to UNUserNotificationCenter (`.timeSensitive`, <= 30 s `.caf`) on iOS 16–18.
    public func scheduleAlert(_ payload: EcclesiaAlarmPayloadDTO, soundCafName: String) async throws {
        if #available(iOS 26, *) {
            #if canImport(AlarmKit)
            try await scheduleWithAlarmKit(payload)
            return
            #endif
        }
        try await scheduleFallbackUserNotification(payload, soundCafName: soundCafName)
    }

    #if canImport(AlarmKit)
    @available(iOS 26, *)
    private func scheduleWithAlarmKit(_ payload: EcclesiaAlarmPayloadDTO) async throws {
        let alarmUUID = UUID(uuidString: payload.alarmId) ?? UUID()
        let fireDate = Date(timeIntervalSince1970: TimeInterval(payload.fireAtUtcMs) / 1000.0)

        let stopButton = AlarmButton(
            text: LocalizedStringResource(stringLiteral: "Dismiss"),
            textColor: .white,
            systemImageName: "xmark.circle.fill"
        )
        let snoozeButton = AlarmButton(
            text: LocalizedStringResource(stringLiteral: "Snooze"),
            textColor: .white,
            systemImageName: "zzz"
        )

        let alertPresentation = AlarmPresentation.Alert(
            title: LocalizedStringResource(stringLiteral: payload.title),
            stopButton: stopButton,
            secondaryButton: payload.snoozeMinutes != nil ? snoozeButton : nil,
            secondaryButtonBehavior: payload.snoozeMinutes != nil ? .countdown : nil
        )

        let presentation = AlarmPresentation(alert: alertPresentation)
        let attributes = AlarmAttributes<EcclesiaAlarmMetadata>(
            presentation: presentation,
            metadata: EcclesiaAlarmMetadata(alarmId: payload.alarmId),
            tintColor: .orange
        )

        let countdownDuration: Alarm.CountdownDuration? = payload.snoozeMinutes.map { minutes in
            Alarm.CountdownDuration(preAlert: nil, postAlert: TimeInterval(minutes) * 60.0)
        }

        let configuration = AlarmManager.AlarmConfiguration(
            countdownDuration: countdownDuration,
            schedule: .fixed(fireDate),
            attributes: attributes,
            stopIntent: StopEcclesiaAlarmIntent(alarmId: payload.alarmId),
            secondaryIntent: payload.snoozeMinutes.map {
                SnoozeEcclesiaAlarmIntent(alarmId: payload.alarmId, snoozeMinutes: Int($0))
            }
        )

        _ = try await AlarmManager.shared.schedule(id: alarmUUID, configuration: configuration)
    }

    @available(iOS 26, *)
    public struct EcclesiaAlarmMetadata: AlarmMetadata {
        public let alarmId: String
    }
    #endif

    private func scheduleFallbackUserNotification(
        _ payload: EcclesiaAlarmPayloadDTO,
        soundCafName: String
    ) async throws {
        let center = UNUserNotificationCenter.current()
        let content = UNMutableNotificationContent()
        content.title = payload.title
        content.categoryIdentifier = "ECCLESIA_ALARM_CATEGORY"
        content.interruptionLevel = .timeSensitive
        content.sound = UNNotificationSound(named: UNNotificationSoundName(rawValue: soundCafName))

        let fireDate = Date(timeIntervalSince1970: TimeInterval(payload.fireAtUtcMs) / 1000.0)
        let components = Calendar.current.dateComponents(
            [.year, .month, .day, .hour, .minute, .second],
            from: fireDate
        )
        let trigger = UNCalendarNotificationTrigger(dateMatching: components, repeats: false)
        let request = UNNotificationRequest(
            identifier: payload.alarmId,
            content: content,
            trigger: trigger
        )
        try await center.add(request)
    }

    /// Updates or starts the Dynamic Island Live Activity from Rust-redacted JSON state.
    #if canImport(ActivityKit)
    @available(iOS 16.1, *)
    public func upsertLiveActivity(sessionId: String, stateJson: Data) async throws {
        let dto = try JSONDecoder().decode(EcclesiaActivityStateDTO.self, from: stateJson)
        let contentState = EcclesiaCountdownAttributes.ContentState(
            modeLabel: dto.modeLabel,
            displayTitle: dto.displayTitle,
            targetDate: dto.targetEpochSeconds.map { Date(timeIntervalSince1970: TimeInterval($0)) },
            isPaused: dto.isPaused,
            progress: Double(dto.progressPerMille) / 1000.0,
            accentHex: dto.accentHex
        )

        if let existing = Activity<EcclesiaCountdownAttributes>.activities.first(where: {
            $0.attributes.sessionId == sessionId
        }) {
            await existing.update(ActivityContent(state: contentState, staleDate: nil))
        } else if ActivityAuthorizationInfo().areActivitiesEnabled {
            let attributes = EcclesiaCountdownAttributes(sessionId: sessionId)
            _ = try Activity.request(
                attributes: attributes,
                content: ActivityContent(state: contentState, staleDate: nil),
                pushType: nil
            )
        }
    }
    #endif
}

// MARK: - WidgetKit Today & Timer Widget

#if canImport(WidgetKit)
public struct EcclesiaTodayWidgetEntry: TimelineEntry {
    public let date: Date
    public let modeLabel: String
    public let displayTitle: String
    public let countdownTarget: Date?
    public let isRedacted: Bool
}

public struct EcclesiaTodayTimelineProvider: TimelineProvider {
    public func placeholder(in context: Context) -> EcclesiaTodayWidgetEntry {
        EcclesiaTodayWidgetEntry(
            date: Date(),
            modeLabel: "Focus",
            displayTitle: "Ecclesia Timer",
            countdownTarget: Date().addingTimeInterval(25 * 60),
            isRedacted: true
        )
    }

    public func getSnapshot(
        in context: Context,
        completion: @escaping (EcclesiaTodayWidgetEntry) -> Void
    ) {
        completion(placeholder(in: context))
    }

    public func getTimeline(
        in context: Context,
        completion: @escaping (Timeline<EcclesiaTodayWidgetEntry>) -> Void
    ) {
        let entry = placeholder(in: context)
        let nextRefresh = Calendar.current.date(byAdding: .minute, value: 15, to: Date()) ?? Date()
        completion(Timeline(entries: [entry], policy: .after(nextRefresh)))
    }
}

public struct EcclesiaTodayWidgetView: View {
    public let entry: EcclesiaTodayWidgetEntry

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(entry.modeLabel.uppercased())
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.secondary)
            Text(entry.displayTitle)
                .font(.headline)
                .lineLimit(1)
            if let target = entry.countdownTarget {
                Text(target, style: .timer)
                    .font(.system(.title2, design: .monospaced).weight(.semibold))
            }
        }
        .padding(12)
        .containerBackground(.fill.tertiary, for: .widget)
    }
}

public struct EcclesiaTodayTimerWidget: Widget {
    public let kind: String = "EcclesiaTodayTimerWidget"

    public init() {}

    public var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: EcclesiaTodayTimelineProvider()) { entry in
            EcclesiaTodayWidgetView(entry: entry)
        }
        .configurationDisplayName("Ecclesia Today & Timer")
        .description("Shows your active countdown or next alarm with lock-screen privacy support.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular])
    }
}
#endif
