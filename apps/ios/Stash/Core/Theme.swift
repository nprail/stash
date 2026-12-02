import SwiftUI
import UIKit

/// Stash brand colours, taken from the web app's design tokens (light and dark), wrapped as dynamic colours so
/// the app follows the system appearance like any other iOS app.
enum Theme {
    private static func dyn(_ light: (Double, Double, Double), _ dark: (Double, Double, Double)) -> Color {
        Color(UIColor { t in
            let c = t.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: c.0 / 255, green: c.1 / 255, blue: c.2 / 255, alpha: 1)
        })
    }
    static let primary = dyn((59, 91, 219), (76, 107, 232))
    static let primaryInk = dyn((47, 73, 184), (165, 180, 252))
    static let primarySoft = dyn((238, 242, 255), (30, 37, 71))
    static let teal = dyn((15, 118, 110), (45, 212, 191))
    static let danger = dyn((153, 27, 27), (252, 165, 165))
    static let ok = dyn((22, 101, 52), (134, 239, 172))
    static let warn = dyn((146, 64, 14), (252, 211, 77))
    /// The highlight behind search matches.
    static let mark = dyn((254, 240, 138), (113, 63, 18))
}

/// The Stash mark: three stacked layers on the brand blue, as on the web login page.
struct StashLogo: View {
    var size: CGFloat = 56
    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
            .fill(LinearGradient(colors: [Color(red: 84 / 255, green: 116 / 255, blue: 238 / 255), Color(red: 44 / 255, green: 68 / 255, blue: 176 / 255)], startPoint: .topLeading, endPoint: .bottomTrailing))
            .frame(width: size, height: size)
            .overlay(Image(systemName: "square.3.layers.3d").font(.system(size: size * 0.46, weight: .semibold)).foregroundStyle(.white))
            .shadow(color: Theme.primary.opacity(0.25), radius: size * 0.12, y: size * 0.06)
            .accessibilityHidden(true)
    }
}

extension View {
    /// Rounded filled button look used for the main call to action, in brand blue.
    func brandProminent() -> some View { self.buttonStyle(.borderedProminent).tint(Theme.primary).controlSize(.large) }
}
