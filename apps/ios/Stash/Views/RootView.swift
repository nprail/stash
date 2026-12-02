import SwiftUI

struct RootView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        // iPhone: a tab bar. iPad (and any regular-width window): the same tabs as a sidebar, with the library
        // pages (shared links, trash) promoted to their own entries instead of living under Account.
        TabView {
            Tab("Files", systemImage: "folder.fill") { FilesTab() }
            Tab("Recent", systemImage: "clock.fill") { RecentView() }
            Tab("Search", systemImage: "magnifyingglass", role: .search) { SearchView() }
            if sizeClass == .regular {
                TabSection("Library") {
                    Tab("Shared with Me", systemImage: "person.2") { NavigationStack { SharedWithMeView() } }
                    Tab("Shared Links", systemImage: "link") { NavigationStack { SharesView() } }
                    Tab("Trash", systemImage: "trash.fill") { NavigationStack { TrashView() } }
                }
            }
            Tab("Account", systemImage: "person.crop.circle.fill") { AccountView(showLibrary: sizeClass != .regular) }
        }
        .tabViewStyle(.sidebarAdaptable)
    }
}

struct FilesTab: View {
    var body: some View {
        NavigationStack {
            BrowserView(path: "/", title: "Files")
                .navigationDestination(for: Entry.self) { e in BrowserView(path: e.path, title: e.name) }
        }
    }
}
