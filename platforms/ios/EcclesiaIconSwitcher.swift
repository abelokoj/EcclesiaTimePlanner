import Foundation
#if canImport(UIKit)
import UIKit

/// Native iOS alternate app icon bridge paired with `ecclesia_time_platform::AppIconId`.
@MainActor
public enum EcclesiaIconSwitcher {
    /// Applies one of the 21 bundled alternate icon names (`nil` restores the default
    /// World Clock (Numbered) `AppIcon`).
    public static func setAlternateIcon(named iconName: String?) async throws {
        guard UIApplication.shared.supportsAlternateIcons else { return }
        if UIApplication.shared.alternateIconName == iconName { return }
        try await UIApplication.shared.setAlternateIconName(iconName)
    }
}
#endif
