import SwiftUI

struct RecentView: View {
    @Environment(AppModel.self) private var app
    @State private var items: [Entry] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var opener = Opener()

    var body: some View {
        NavigationStack {
            Group {
                if !loaded && error == nil { ProgressView() }
                else if let error, items.isEmpty { ContentUnavailableView("Couldn't load", systemImage: "wifi.exclamationmark", description: Text(error)) }
                else if items.isEmpty { ContentUnavailableView("Nothing recent", systemImage: "clock", description: Text("Files you add or change show up here.")) }
                else {
                    List(items) { e in
                        Button { opener.open(e, api: app.api) } label: {
                            HStack(spacing: 12) {
                                Thumb(entry: e)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(e.name).lineLimit(2)
                                    Text(((e.path as NSString).deletingLastPathComponent) + " · " + Fmt.subtitle(e)).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                                }
                                Spacer(minLength: 0)
                            }.contentShape(Rectangle())
                        }.buttonStyle(.plain)
                    }.listStyle(.plain)
                }
            }
            .navigationTitle("Recent")
            .fileViewer(opener)
            .task { await load() }
            .refreshable { await load() }
        }
    }

    private func load() async {
        do { let r: RecentResponse = try await app.api!.get("/recent", query: ["limit": "100"]); items = r.items.filter { !$0.isDir }; error = nil }
        catch is CancellationError {} catch { self.error = error.localizedDescription }
        loaded = true
    }
}
