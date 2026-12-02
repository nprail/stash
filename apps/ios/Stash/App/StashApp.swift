import SwiftUI

@main
struct StashApp: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            Group {
                switch model.phase {
                case .launching:
                    ZStack { Color(.systemGroupedBackground).ignoresSafeArea(); StashLogo(size: 72) }
                case .signedOut:
                    LoginView()
                case .signedIn:
                    RootView()
                }
            }
            .environment(model)
            .tint(Theme.primary)
            .animation(.smooth, value: model.phase)
            .task { await model.restore() }
        }
    }
}
